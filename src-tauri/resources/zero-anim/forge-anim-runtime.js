/* Forge 零生图动画 · 运行时（forge-anim-runtime.js）
 * 零依赖、纯 Canvas 2D：预览播放、确定性逐帧自检（probe）、逐帧导出、互动模式桥接。
 *
 * 页面 → 引擎：ForgePaper.define(spec) / Craft.define(spec) 内部调用 ForgeAnim.define(spec)
 * spec = {
 *   width, height, duration, fps, title, style,
 *   renderFrame(t)              // 必填：把时间 t 秒的完整画面同步画到 #stage 画布上（必须是 t 的纯函数）
 *   explore: {                  // 可选：互动探索模式（如纸雕：方向键走路 / D 切昼夜）
 *     hint, enter(), exit(), update(dt), render(), onKey(key, down, ev), onPointer(x, y)
 *   }
 * }
 *
 * 父页 ↔ iframe 消息（全部带 source:"forge-anim" + token；token 取 iframe URL 的 #forge=<token>）：
 *   父页 → iframe：forge:play / forge:pause / forge:seek{t} / forge:setmode{mode} /
 *                  forge:probe{id} / forge:export{id} / forge:export-ack{id,batch}
 *   iframe → 父页：forge:ready / forge:state / forge:probe-result / forge:export-frames /
 *                  forge:export-progress / forge:export-ready / forge:export-error / forge:anim-error
 */
(function () {
  "use strict";
  if (window.__FORGE_ANIM_RUNTIME__) return;
  window.__FORGE_ANIM_RUNTIME__ = "1.0.0";

  var token = "";
  try {
    var mHash = /(?:^|[#&])forge=([^&]*)/.exec(String(location.hash || ""));
    if (mHash) token = decodeURIComponent(mHash[1]);
  } catch (e) {}

  var spec = null;
  var canvas = null;
  var defined = false;
  var ready = false;
  var playing = false;
  var mode = "film";
  var time = 0;
  var exporting = false;
  var lastTs = 0;
  var statePosted = 0;
  var errors = [];
  var pendingAcks = {};
  var pendingProbes = {};
  var lastErrorMsg = "";

  function post(msg) {
    try {
      var data = Object.assign({ source: "forge-anim", token: token }, msg);
      if (window.parent && window.parent !== window) window.parent.postMessage(data, "*");
      else window.postMessage(data, "*");
    } catch (e) {}
  }

  function errText(e) {
    if (!e) return "未知错误";
    if (typeof e === "string") return e;
    var msg = e.message || String(e);
    if (e.stack) {
      var atLine = String(e.stack).split("\n")[1] || "";
      atLine = atLine.trim().slice(0, 120);
      if (atLine && msg.indexOf("at ") < 0) msg = msg + "（" + atLine + "）";
    }
    return String(msg).slice(0, 600);
  }

  function reportError(e, where) {
    var text = (where ? where + "：" : "") + errText(e);
    if (text === lastErrorMsg) return;
    lastErrorMsg = text;
    if (errors.length < 12) errors.push(text);
    post({ type: "forge:anim-error", error: text });
  }

  function getCanvas() {
    if (canvas) return canvas;
    canvas = document.getElementById("stage");
    if (!canvas) {
      canvas = document.createElement("canvas");
      canvas.id = "stage";
      document.body.appendChild(canvas);
    }
    return canvas;
  }

  function clamp(n, a, b) {
    n = Number(n);
    if (!isFinite(n)) n = a;
    return Math.max(a, Math.min(b, n));
  }

  function layout() {
    if (!spec || !canvas) return;
    var vw = Math.max(1, window.innerWidth || 1280);
    var vh = Math.max(1, window.innerHeight || 720);
    var s = Math.min(vw / spec.width, vh / spec.height);
    var w = Math.max(1, Math.floor(spec.width * s));
    var h = Math.max(1, Math.floor(spec.height * s));
    canvas.style.width = w + "px";
    canvas.style.height = h + "px";
  }

  function postState(force) {
    if (!spec) return;
    var now = Date.now();
    if (!force && now - statePosted < 110) return;
    statePosted = now;
    post({
      type: "forge:state",
      t: Math.round(time * 1000) / 1000,
      duration: spec.duration,
      fps: spec.fps,
      width: spec.width,
      height: spec.height,
      playing: playing,
      mode: mode,
      exporting: exporting,
      ready: ready,
    });
  }

  function safeRender(t) {
    if (!spec || typeof spec.renderFrame !== "function") throw new Error("没有提供 renderFrame(t)");
    spec.renderFrame(t);
  }

  function tick(ts) {
    window.requestAnimationFrame(tick);
    if (!spec) return;
    var dt = lastTs ? Math.min(0.1, Math.max(0, (ts - lastTs) / 1000)) : 0;
    lastTs = ts;
    if (exporting) return;
    try {
      if (mode === "explore" && spec.explore) {
        if (typeof spec.explore.update === "function") spec.explore.update(dt);
        if (typeof spec.explore.render === "function") spec.explore.render();
      } else {
        if (playing) {
          time += dt;
          if (time >= spec.duration) time = time % spec.duration;
        }
        safeRender(time);
      }
      if (ready) postState(false);
    } catch (e) {
      playing = false;
      reportError(e, "渲染失败");
      postState(true);
    }
  }

  /* ---------- 画面统计 & 自检 ---------- */

  function pixelStats(px) {
    var n = px.length / 4;
    var sum = 0, sum2 = 0;
    var seen = {};
    var colors = 0;
    var step = n > 40000 ? 2 : 1;
    var count = 0;
    for (var i = 0; i < px.length; i += 4 * step) {
      var r = px[i], g = px[i + 1], b = px[i + 2];
      var lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
      sum += lum;
      sum2 += lum * lum;
      var key = (r >> 4) * 256 + (g >> 4) * 16 + (b >> 4);
      if (!seen[key]) {
        seen[key] = 1;
        colors += 1;
      }
      count += 1;
    }
    var mean = count ? sum / count : 0;
    var varr = count ? Math.max(0, sum2 / count - mean * mean) : 0;
    return { mean: mean, std: Math.sqrt(varr), colors: colors };
  }

  function pixelDiff(a, b) {
    var n = Math.min(a.length, b.length);
    var sum = 0, count = 0;
    for (var i = 0; i < n; i += 16) {
      sum += Math.abs(a[i] - b[i]) + Math.abs(a[i + 1] - b[i + 1]) + Math.abs(a[i + 2] - b[i + 2]);
      count += 3;
    }
    return count ? sum / count : 0;
  }

  function round2(n) {
    return Math.round(n * 100) / 100;
  }

  function runProbe(id) {
    var res = { type: "forge:probe-result", id: id };
    try {
      if (!spec) throw new Error("场景脚本还没有调用 ForgeAnim.define / ForgePaper.define / Craft.define");
      var d = spec.duration;
      var times = [0, d * 0.2, d * 0.4, d * 0.6, d * 0.8, Math.max(0, d - 1 / spec.fps)];
      var tw = 240;
      var th = Math.max(1, Math.round((240 * spec.height) / spec.width));
      var tc = document.createElement("canvas");
      tc.width = tw;
      tc.height = th;
      var tctx = tc.getContext("2d", { willReadFrequently: true });
      var samples = [];
      var prev = null;
      for (var i = 0; i < times.length; i++) {
        safeRender(times[i]);
        tctx.clearRect(0, 0, tw, th);
        tctx.drawImage(canvas, 0, 0, tw, th);
        var img = tctx.getImageData(0, 0, tw, th).data;
        var st = pixelStats(img);
        var diff = prev ? pixelDiff(prev, img) : 0;
        prev = img;
        samples.push({
          t: Math.round(times[i] * 1000) / 1000,
          std: round2(st.std),
          colors: st.colors,
          mean: round2(st.mean),
          diff: round2(diff),
          dataUrl: tc.toDataURL("image/jpeg", 0.82),
        });
      }
      // 恢复当前模式画面
      try {
        if (mode === "explore" && spec.explore && typeof spec.explore.render === "function") spec.explore.render();
        else safeRender(time);
      } catch (e2) {}
      res.ok = true;
      res.samples = samples;
      res.width = spec.width;
      res.height = spec.height;
      res.duration = spec.duration;
      res.fps = spec.fps;
      res.title = spec.title || "";
      res.style = spec.style || "";
      res.interactive = !!(spec.explore && spec.explore.hint);
      res.hint = spec.explore && spec.explore.hint ? String(spec.explore.hint) : "";
      res.errors = errors.slice();
    } catch (e) {
      res.ok = false;
      res.error = errText(e);
      res.errors = errors.slice();
    }
    post(res);
  }

  /* ---------- 逐帧导出 ---------- */

  function sleep(ms) {
    return new Promise(function (resolve) {
      setTimeout(resolve, ms || 0);
    });
  }

  function waitAck(key, timeoutMs) {
    return new Promise(function (resolve, reject) {
      var timer = setTimeout(function () {
        delete pendingAcks[key];
        reject(new Error("等待写入帧确认超时（" + key + "）"));
      }, timeoutMs || 30000);
      pendingAcks[key] = function (ok) {
        clearTimeout(timer);
        delete pendingAcks[key];
        if (ok) resolve();
        else reject(new Error("写入帧失败（" + key + "）"));
      };
    });
  }

  async function runExport(id) {
    if (exporting) {
      post({ type: "forge:export-error", id: id, error: "已经在导出中，请等待当前导出完成" });
      return;
    }
    if (!spec) {
      post({ type: "forge:export-error", id: id, error: "场景还没有准备好" });
      return;
    }
    exporting = true;
    var prevPlaying = playing;
    playing = false;
    postState(true);
    try {
      var fps = spec.fps;
      var total = Math.max(1, Math.round(spec.duration * fps));
      var batchSize = 8;
      var batch = 0;
      for (var start = 0; start < total; start += batchSize) {
        var frames = [];
        var end = Math.min(total, start + batchSize);
        for (var i = start; i < end; i++) {
          safeRender(i / fps);
          frames.push(canvas.toDataURL("image/jpeg", 0.92));
        }
        var key = id + ":" + batch;
        var ackPromise = waitAck(key, 60000);
        post({ type: "forge:export-frames", id: id, batch: batch, start: start, frames: frames, total: total, width: spec.width, height: spec.height, fps: fps });
        await ackPromise;
        post({ type: "forge:export-progress", id: id, frame: end, total: total });
        batch += 1;
        await sleep(0);
      }
      post({ type: "forge:export-ready", id: id, frames: total, width: spec.width, height: spec.height, fps: fps, duration: spec.duration });
    } catch (e) {
      post({ type: "forge:export-error", id: id, error: errText(e) });
      reportError(e, "导出失败");
    } finally {
      exporting = false;
      playing = prevPlaying === true;
      postState(true);
    }
  }

  /* ---------- 父页消息 ---------- */

  function onMessage(ev) {
    var d = ev && ev.data;
    if (!d || typeof d !== "object") return;
    var t = String(d.type || "");
    if (t.indexOf("forge:") !== 0) return;
    if (token && d.token && d.token !== token) return;
    if (t === "forge:play") {
      if (mode === "explore") setMode("film");
      playing = true;
      postState(true);
    } else if (t === "forge:pause") {
      playing = false;
      postState(true);
    } else if (t === "forge:seek") {
      if (mode === "explore") setMode("film");
      time = clamp(d.t, 0, spec ? spec.duration : 0);
      try {
        safeRender(time);
      } catch (e) {
        reportError(e, "渲染失败");
      }
      postState(true);
    } else if (t === "forge:setmode") {
      setMode(d.mode === "explore" ? "explore" : "film");
    } else if (t === "forge:probe") {
      // 延后一帧执行，确保渲染期间不会与播放循环相互打断
      var pid = String(d.id || "");
      pendingProbes[pid] = true;
      setTimeout(function () {
        delete pendingProbes[pid];
        runProbe(pid);
      }, 0);
    } else if (t === "forge:export") {
      void runExport(String(d.id || ""));
    } else if (t === "forge:export-ack") {
      var key = String(d.id || "") + ":" + String(d.batch);
      var fn = pendingAcks[key];
      if (fn) fn(d.ok !== false);
    }
  }

  function setMode(next) {
    if (next === "explore" && !(spec && spec.explore)) next = "film";
    if (next === mode) {
      postState(true);
      return;
    }
    try {
      if (mode === "explore" && spec && spec.explore && typeof spec.explore.exit === "function") spec.explore.exit();
    } catch (e) {}
    mode = next;
    try {
      if (mode === "explore" && spec && spec.explore) {
        playing = false;
        if (typeof spec.explore.enter === "function") spec.explore.enter();
      } else {
        playing = true;
      }
    } catch (e2) {
      reportError(e2, "切换互动模式失败");
    }
    postState(true);
  }

  /* ---------- 键盘 / 指针转发（仅互动模式） ---------- */

  function onKeyDown(ev) {
    if (!spec) return;
    if (mode === "explore" && spec.explore && typeof spec.explore.onKey === "function") {
      try {
        var handled = spec.explore.onKey(ev.key, true, ev);
        if (handled !== false) ev.preventDefault();
      } catch (e) {
        reportError(e, "互动输入失败");
      }
      return;
    }
    if (mode === "film" && (ev.key === " " || ev.key === "Spacebar")) {
      playing = !playing;
      ev.preventDefault();
      postState(true);
    }
  }

  function onKeyUp(ev) {
    if (!spec || mode !== "explore" || !spec.explore || typeof spec.explore.onKey !== "function") return;
    try {
      spec.explore.onKey(ev.key, false, ev);
    } catch (e) {}
  }

  function canvasPoint(ev) {
    var rect = canvas.getBoundingClientRect();
    if (!rect.width || !rect.height) return null;
    var x = Math.max(0, Math.min(1, (ev.clientX - rect.left) / rect.width));
    var y = Math.max(0, Math.min(1, (ev.clientY - rect.top) / rect.height));
    return { x: x, y: y };
  }

  function onPointerDown(ev) {
    if (!spec || mode !== "explore" || !spec.explore || typeof spec.explore.onPointer !== "function") return;
    var pt = canvasPoint(ev);
    if (!pt) return;
    try {
      spec.explore.onPointer(pt.x, pt.y);
    } catch (e) {
      reportError(e, "互动点击失败");
    }
  }

  /* ---------- 对外 API ---------- */

  function define(s) {
    if (defined) {
      reportError(new Error("ForgeAnim.define 只能调用一次（每个场景只保留一份定义）"));
      return null;
    }
    if (!s || typeof s !== "object") {
      reportError(new Error("ForgeAnim.define 需要一个对象参数"));
      return null;
    }
    var width = Math.round(Number(s.width) || 1280);
    var height = Math.round(Number(s.height) || 720);
    var fps = Math.round(Number(s.fps) || 24);
    var duration = Number(s.duration) || 10;
    spec = {
      width: Math.max(320, Math.min(1920, width - (width % 2))),
      height: Math.max(320, Math.min(1920, height - (height % 2))),
      fps: Math.max(12, Math.min(60, fps)),
      duration: Math.max(1, Math.min(60, duration)),
      title: s.title ? String(s.title).slice(0, 60) : "",
      style: s.style ? String(s.style).slice(0, 24) : "",
      renderFrame: s.renderFrame,
      explore: s.explore || null,
    };
    if (typeof s.renderFrame !== "function") {
      reportError(new Error("ForgeAnim.define 缺少 renderFrame(t) 函数"));
      return null;
    }
    canvas = getCanvas();
    canvas.width = spec.width;
    canvas.height = spec.height;
    layout();
    window.addEventListener("resize", layout);
    document.addEventListener("keydown", onKeyDown);
    document.addEventListener("keyup", onKeyUp);
    canvas.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("message", onMessage);
    window.addEventListener("error", function (ev) {
      reportError(ev && ev.message ? ev.message : "脚本错误", "脚本错误");
    });
    window.addEventListener("unhandledrejection", function (ev) {
      reportError(ev && ev.reason ? ev.reason : "未处理的异步错误", "脚本错误");
    });
    defined = true;
    try {
      safeRender(0);
    } catch (e) {
      reportError(e, "初始渲染失败");
      post({ type: "forge:ready", ok: false, error: errText(e) });
      postState(true);
      return spec;
    }
    ready = true;
    playing = true;
    post({
      type: "forge:ready",
      ok: true,
      width: spec.width,
      height: spec.height,
      duration: spec.duration,
      fps: spec.fps,
      title: spec.title,
      style: spec.style,
      interactive: !!(spec.explore && spec.explore.hint),
      hint: spec.explore && spec.explore.hint ? String(spec.explore.hint) : "",
      runtime: "1.0.0",
    });
    postState(true);
    window.requestAnimationFrame(tick);
    return spec;
  }

  window.ForgeAnim = {
    version: "1.0.0",
    define: define,
    // 供冒烟 / 调试读取（不参与渲染逻辑）
    debugState: function () {
      return {
        ready: ready,
        playing: playing,
        mode: mode,
        time: time,
        exporting: exporting,
        errors: errors.slice(),
        spec: spec ? { width: spec.width, height: spec.height, fps: spec.fps, duration: spec.duration, title: spec.title, style: spec.style } : null,
      };
    },
  };
})();
