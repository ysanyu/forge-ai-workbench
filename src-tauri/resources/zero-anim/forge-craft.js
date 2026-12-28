/* Forge 零生图动画 · 手作定格引擎（forge-craft.js）
 * 纯 Canvas 2D 程序化「手工材质」定格动画：黏土 / 纸艺 / 铁皮玩具 / 羊毛毡 / 硬纸壳 / 木偶 / 钩织 / 拼布。
 * 不用任何生图 / 视频模型：角色的材质纹理、手作抖动（boil）、逐格定格（12 步/秒）都是代码画的。
 *
 * 用法（scene.js）：
 *   Craft.define({
 *     title: "企鹅煎蛋", width: 1280, height: 720, fps: 24, duration: 8,
 *     material: "clay",            // clay | paper | tin | felt | cardboard | puppet | crochet | patchwork
 *     palette: "warm",             // warm | mint | candy | night | earthy
 *     backdrop: "kitchen",         // room | kitchen | sky | sea | forest | field | snow | night | space | stage
 *     actors: [
 *       { kind: "penguin", x: 0.48, y: 0.8, size: 1, color: "" },
 *       { kind: "chick", x: 0.76, y: 0.8, size: 0.7 }
 *     ],
 *     props: [
 *       { kind: "pan", x: 0.3, y: 0.86, size: 1 },
 *       { kind: "sun", x: 0.82, y: 0.2, size: 0.9 }
 *     ],
 *     events: [
 *       { t: 0, actor: 0, action: "popIn", duration: 0.5 },
 *       { t: 0.8, actor: 0, action: "wave", duration: 1.2 },
 *       { t: 2.4, actor: 0, action: "jump", duration: 0.7 },
 *       { t: 4.0, actor: 0, action: "walkTo", duration: 1.5, toX: 0.7 },
 *       { t: 6.0, actor: 1, action: "happy", duration: 1.2 }
 *     ],
 *     captions: [{ t: 0.4, until: 2.6, text: "黏土小企鹅准备煎蛋" }],
 *   });
 */
(function () {
  "use strict";
  if (window.__FORGE_CRAFT__) return;
  window.__FORGE_CRAFT__ = "1.0.0";

  var TAU = Math.PI * 2;

  // ---------- 基础工具 ----------
  function clamp(v, a, b) { return Math.max(a, Math.min(b, v)); }
  function lerp(a, b, t) { return a + (b - a) * t; }
  function smooth(a, b, x) { var t = clamp((x - a) / (b - a || 1e-6), 0, 1); return t * t * (3 - 2 * t); }
  function easeOutBack(t) { var c1 = 1.5, c3 = c1 + 1; var p = t - 1; return 1 + c3 * p * p * p + c1 * p * p; }
  function rngFrom(seed) {
    var a = (seed >>> 0) || 0x9e3779b9;
    return function () {
      a |= 0; a = (a + 0x6d2b79f5) | 0;
      var t = Math.imul(a ^ (a >>> 15), 1 | a);
      t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
      return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
  }
  function hashNoise(n) {
    var x = Math.sin(n * 12.9898 + 78.233) * 43758.5453;
    return x - Math.floor(x);
  }
  function hexToRgb(hex) {
    var h = String(hex || "#000000").replace("#", "");
    if (h.length === 3) h = h[0] + h[0] + h[1] + h[1] + h[2] + h[2];
    var n = parseInt(h, 16);
    if (!isFinite(n)) return { r: 128, g: 128, b: 128 };
    return { r: (n >> 16) & 255, g: (n >> 8) & 255, b: n & 255 };
  }
  function rgbToHex(r, g, b) {
    function h(v) { var s = Math.round(clamp(v, 0, 255)).toString(16); return s.length < 2 ? "0" + s : s; }
    return "#" + h(r) + h(g) + h(b);
  }
  function mix(c1, c2, t) { var a = hexToRgb(c1), b = hexToRgb(c2); return rgbToHex(lerp(a.r, b.r, t), lerp(a.g, b.g, t), lerp(a.b, b.b, t)); }
  function shade(c, amt) { return amt >= 0 ? mix(c, "#ffffff", amt) : mix(c, "#1c120c", -amt); }
  function rgba(c, a) { var p = hexToRgb(c); return "rgba(" + p.r + "," + p.g + "," + p.b + "," + a + ")"; }

  function pCircle(p, cx, cy, r) { p.moveTo(cx + r, cy); p.arc(cx, cy, r, 0, TAU); }
  function pEllipse(p, cx, cy, rx, ry, rot) { p.moveTo(cx + rx, cy); p.ellipse(cx, cy, rx, ry, rot || 0, 0, TAU); }
  function pRoundRect(p, x, y, w, h, r) {
    r = Math.min(r, w / 2, h / 2);
    p.moveTo(x + r, y);
    p.lineTo(x + w - r, y); p.quadraticCurveTo(x + w, y, x + w, y + r);
    p.lineTo(x + w, y + h - r); p.quadraticCurveTo(x + w, y + h, x + w - r, y + h);
    p.lineTo(x + r, y + h); p.quadraticCurveTo(x, y + h, x, y + h - r);
    p.lineTo(x, y + r); p.quadraticCurveTo(x, y, x + r, y);
    p.closePath();
  }
  function pPoly(p, pts) {
    if (!pts.length) return;
    p.moveTo(pts[0][0], pts[0][1]);
    for (var i = 1; i < pts.length; i++) p.lineTo(pts[i][0], pts[i][1]);
    p.closePath();
  }
  function pStar(p, cx, cy, r1, r2, n, rot) {
    n = n || 5; rot = rot || -Math.PI / 2;
    for (var i = 0; i < n * 2; i++) {
      var r = i % 2 ? r2 : r1;
      var a = rot + (i * Math.PI) / n;
      var x = cx + Math.cos(a) * r, y = cy + Math.sin(a) * r;
      if (i === 0) p.moveTo(x, y); else p.lineTo(x, y);
    }
    p.closePath();
  }
  function pHeart(p, cx, cy, s) {
    p.moveTo(cx, cy + s * 0.72);
    p.bezierCurveTo(cx - s * 1.25, cy - s * 0.05, cx - s * 0.62, cy - s * 0.95, cx, cy - s * 0.32);
    p.bezierCurveTo(cx + s * 0.62, cy - s * 0.95, cx + s * 1.25, cy - s * 0.05, cx, cy + s * 0.72);
    p.closePath();
  }
  function pBlob(p, cx, cy, rx, ry, seed, wob) {
    var r = rngFrom(seed || 7), n = 10, pts = [];
    for (var i = 0; i < n; i++) {
      var a = (i / n) * TAU;
      var k = 1 + (r() - 0.5) * (wob === undefined ? 0.18 : wob);
      pts.push([cx + Math.cos(a) * rx * k, cy + Math.sin(a) * ry * k]);
    }
    p.moveTo((pts[0][0] + pts[n - 1][0]) / 2, (pts[0][1] + pts[n - 1][1]) / 2);
    for (var j = 0; j < n; j++) {
      var cur = pts[j], nxt = pts[(j + 1) % n];
      p.quadraticCurveTo(cur[0], cur[1], (cur[0] + nxt[0]) / 2, (cur[1] + nxt[1]) / 2);
    }
    p.closePath();
  }

  // ---------- 材质 ----------
  var MATERIAL_LABELS = {
    clay: "黏土", paper: "纸艺", tin: "铁皮玩具", felt: "羊毛毡",
    cardboard: "硬纸壳", puppet: "木偶", crochet: "钩织", patchwork: "拼布",
  };
  var MATERIALS = {
    clay: { edge: "#4d3628", lw: 3.6, baseMix: 0, tex: function (c, box, r, color) {
      var g = c.createRadialGradient(box[0] + box[2] * 0.32, box[1] + box[3] * 0.24, 2, box[0] + box[2] * 0.5, box[1] + box[3] * 0.5, Math.max(box[2], box[3]) * 0.7);
      g.addColorStop(0, "rgba(255,255,255,0.30)");
      g.addColorStop(0.4, "rgba(255,255,255,0.04)");
      g.addColorStop(1, "rgba(30,14,8,0.22)");
      c.fillStyle = g; c.fillRect(box[0] - 20, box[1] - 20, box[2] + 40, box[3] + 40);
      // 手捏软陶的轻微斑驳（大块柔光 / 暗斑）
      for (var b = 0; b < 6; b++) {
        var bx = box[0] + box[2] * r(), by = box[1] + box[3] * r();
        var br = Math.max(10, Math.min(box[2], box[3]) * (0.16 + r() * 0.22));
        var bg2 = c.createRadialGradient(bx, by, 0, bx, by, br);
        var light = r() > 0.5;
        bg2.addColorStop(0, light ? "rgba(255,255,255,0.13)" : "rgba(50,25,12,0.10)");
        bg2.addColorStop(1, "rgba(255,255,255,0)");
        c.fillStyle = bg2;
        c.fillRect(bx - br, by - br, br * 2, br * 2);
      }
      // 指纹压痕
      for (var i = 0; i < 5; i++) {
        var fx = box[0] + box[2] * (0.2 + r() * 0.6), fy = box[1] + box[3] * (0.2 + r() * 0.6);
        var fr = 6 + r() * 12;
        c.strokeStyle = r() > 0.5 ? "rgba(255,255,255,0.22)" : "rgba(50,25,12,0.18)";
        c.lineWidth = 1.8;
        for (var k = 0; k < 2; k++) {
          c.beginPath(); c.arc(fx, fy, fr - k * 3.4, 0.2 + r(), 1.8 + r()); c.stroke();
        }
      }
    } },
    paper: { edge: "#4a3a2c", lw: 2.6, baseMix: 0, tex: function (c, box, r, color) {
      for (var i = 0; i < 26; i++) {
        var x = box[0] + r() * box[2], y = box[1] + r() * box[3], l = 4 + r() * 12, a = r() * TAU;
        c.strokeStyle = r() > 0.5 ? "rgba(255,255,255,0.20)" : "rgba(60,40,20,0.12)";
        c.lineWidth = 1;
        c.beginPath(); c.moveTo(x, y); c.lineTo(x + Math.cos(a) * l, y + Math.sin(a) * l); c.stroke();
      }
      c.strokeStyle = "rgba(60,40,20,0.10)";
      c.lineWidth = 1.4;
      c.beginPath(); c.moveTo(box[0], box[1] + box[3] * 0.45); c.lineTo(box[0] + box[2], box[1] + box[3] * 0.45); c.stroke();
      var g = c.createLinearGradient(box[0], box[1], box[0], box[1] + box[3]);
      g.addColorStop(0, "rgba(255,255,255,0.16)"); g.addColorStop(1, "rgba(0,0,0,0.10)");
      c.fillStyle = g; c.fillRect(box[0] - 10, box[1] - 10, box[2] + 20, box[3] + 20);
    } },
    tin: { edge: "#33303a", lw: 3.2, baseMix: 0.08, tex: function (c, box, r, color) {
      var g = c.createLinearGradient(box[0], box[1], box[0] + box[2], box[1] + box[3]);
      g.addColorStop(0, "rgba(255,255,255,0.34)");
      g.addColorStop(0.24, "rgba(255,255,255,0.06)");
      g.addColorStop(0.42, "rgba(255,255,255,0.42)");
      g.addColorStop(0.56, "rgba(255,255,255,0.05)");
      g.addColorStop(0.78, "rgba(0,0,0,0.16)");
      g.addColorStop(1, "rgba(255,255,255,0.18)");
      c.fillStyle = g; c.fillRect(box[0] - 20, box[1] - 20, box[2] + 40, box[3] + 40);
      // 铆钉
      for (var i = 0; i < 4; i++) {
        var rx = box[0] + box[2] * (0.16 + i * 0.23), ry = box[1] + box[3] * 0.16 + (i % 2) * box[3] * 0.1;
        c.beginPath(); c.arc(rx, ry, 3, 0, TAU);
        c.fillStyle = "rgba(255,255,255,0.55)"; c.fill();
        c.strokeStyle = "rgba(30,24,24,0.5)"; c.lineWidth = 1.2; c.stroke();
      }
    } },
    felt: { edge: "#4a3a32", lw: 3.2, baseMix: 0, fuzzy: true, tex: function (c, box, r, color) {
      for (var i = 0; i < 170; i++) {
        var x = box[0] + r() * box[2], y = box[1] + r() * box[3];
        c.fillStyle = r() > 0.5 ? "rgba(255,255,255,0.26)" : "rgba(40,24,16,0.14)";
        c.beginPath(); c.arc(x, y, 0.8 + r() * 1.4, 0, TAU); c.fill();
      }
      var g = c.createLinearGradient(box[0], box[1], box[0], box[1] + box[3]);
      g.addColorStop(0, "rgba(255,255,255,0.18)"); g.addColorStop(1, "rgba(0,0,0,0.12)");
      c.fillStyle = g; c.fillRect(box[0] - 10, box[1] - 10, box[2] + 20, box[3] + 20);
    } },
    cardboard: { edge: "#5a3c22", lw: 4.2, baseMix: 0.32, tex: function (c, box, r, color) {
      c.strokeStyle = "rgba(90,58,28,0.22)";
      c.lineWidth = 2;
      for (var x = box[0] - 4; x <= box[0] + box[2] + 4; x += 7) {
        c.beginPath();
        for (var y = box[1] - 6; y <= box[1] + box[3] + 6; y += 8) {
          var wx = x + Math.sin(y * 0.35 + x * 0.08) * 1.6;
          if (y === box[1] - 6) c.moveTo(wx, y); else c.lineTo(wx, y);
        }
        c.stroke();
      }
      var g = c.createLinearGradient(box[0], box[1], box[0], box[1] + box[3]);
      g.addColorStop(0, "rgba(255,240,210,0.20)"); g.addColorStop(1, "rgba(30,16,6,0.16)");
      c.fillStyle = g; c.fillRect(box[0] - 10, box[1] - 10, box[2] + 20, box[3] + 20);
    } },
    puppet: { edge: "#4a3220", lw: 3.2, baseMix: 0.10, tex: function (c, box, r, color) {
      for (var i = 0; i < 12; i++) {
        var y = box[1] + box[3] * (0.08 + i * 0.075);
        c.strokeStyle = i % 2 ? "rgba(70,40,16,0.18)" : "rgba(255,230,190,0.16)";
        c.lineWidth = 1.8;
        c.beginPath();
        c.moveTo(box[0] - 6, y);
        c.bezierCurveTo(box[0] + box[2] * 0.3, y + Math.sin(i * 1.7 + r() * 2) * 5, box[0] + box[2] * 0.7, y - Math.sin(i * 1.3 + r() * 2) * 5, box[0] + box[2] + 6, y);
        c.stroke();
      }
      var g = c.createLinearGradient(box[0], box[1], box[0], box[1] + box[3]);
      g.addColorStop(0, "rgba(255,255,255,0.16)"); g.addColorStop(1, "rgba(0,0,0,0.14)");
      c.fillStyle = g; c.fillRect(box[0] - 10, box[1] - 10, box[2] + 20, box[3] + 20);
    } },
    crochet: { edge: "#4a3a2a", lw: 3.2, baseMix: 0, tex: function (c, box, r, color) {
      c.lineWidth = 1.8;
      for (var row = 0, y = box[1] + 4; y < box[1] + box[3] + 6; y += 9, row++) {
        for (var x = box[0] + 2 + (row % 2 ? 4 : 0); x < box[0] + box[2] + 4; x += 8) {
          c.strokeStyle = "rgba(255,255,255,0.24)";
          c.beginPath(); c.moveTo(x - 3, y); c.quadraticCurveTo(x, y + 6, x + 3, y); c.stroke();
          c.strokeStyle = "rgba(40,24,14,0.16)";
          c.beginPath(); c.moveTo(x - 2, y + 5); c.lineTo(x, y + 8); c.lineTo(x + 2, y + 5); c.stroke();
        }
      }
    } },
    patchwork: { edge: "#4a3628", lw: 3.2, baseMix: 0, tex: function (c, box, r, color) {
      var cols = 2 + Math.floor(r() * 2), rows = 2;
      var cw = box[2] / cols, ch = box[3] / rows;
      var alt1 = shade(color, 0.26), alt2 = mix(color, "#f6e2b8", 0.38);
      for (var i = 0; i < cols; i++) {
        for (var j = 0; j < rows; j++) {
          var pickA = (i + j) % 2 === 0;
          c.fillStyle = pickA ? rgba(alt1, 0.55) : rgba(alt2, 0.45);
          c.fillRect(box[0] + i * cw, box[1] + j * ch, cw + 1, ch + 1);
        }
      }
      c.strokeStyle = "rgba(255,250,235,0.85)";
      c.lineWidth = 1.8;
      c.setLineDash([5, 4]);
      for (var k = 1; k < cols; k++) {
        c.beginPath(); c.moveTo(box[0] + k * cw, box[1]); c.lineTo(box[0] + k * cw, box[1] + box[3]); c.stroke();
      }
      c.beginPath(); c.moveTo(box[0], box[1] + ch); c.lineTo(box[0] + box[2], box[1] + ch); c.stroke();
      c.setLineDash([]);
      // 十字针脚
      for (var s = 0; s < 3; s++) {
        var sx = box[0] + box[2] * (0.15 + r() * 0.7), sy = box[1] + box[3] * (0.15 + r() * 0.7);
        c.strokeStyle = "rgba(60,40,24,0.55)"; c.lineWidth = 1.6;
        c.beginPath(); c.moveTo(sx - 4, sy - 4); c.lineTo(sx + 4, sy + 4); c.moveTo(sx + 4, sy - 4); c.lineTo(sx - 4, sy + 4); c.stroke();
      }
    } },
  };
  var MATERIAL_KEYS = ["clay", "paper", "tin", "felt", "cardboard", "puppet", "crochet", "patchwork"];

  // ---------- 色板 ----------
  var PALETTES = {
    warm: { wall: "#f4e2c4", wall2: "#e9cfa6", floor: "#c0854e", floor2: "#a66a3c", accent: "#e2694a", accent2: "#f3c14e", accent3: "#6fa38c", sky: "#a9d6e5", hill: "#b9c98a", sea: "#5fb0c4", light: "#fff3d6", dark: "#3e2c20" },
    mint: { wall: "#e2f1e7", wall2: "#c8e3d2", floor: "#8dbb9c", floor2: "#6f9f82", accent: "#ef8a78", accent2: "#f5d36e", accent3: "#7ab3d6", sky: "#bfe6ef", hill: "#a9d59a", sea: "#69bfd0", light: "#f4fff4", dark: "#263a32" },
    candy: { wall: "#fbe6ef", wall2: "#f3c9dd", floor: "#dda0bf", floor2: "#c27fa2", accent: "#e86690", accent2: "#f6cf68", accent3: "#7cc4dd", sky: "#cfe9f7", hill: "#b4d9a8", sea: "#79c3de", light: "#fff2f8", dark: "#42283a" },
    night: { wall: "#2e355e", wall2: "#232a4e", floor: "#1d2242", floor2: "#161a34", accent: "#f2c14e", accent2: "#8fb8ea", accent3: "#e98a8a", sky: "#1a2148", hill: "#2c3766", sea: "#27477a", light: "#dfe8ff", dark: "#0f1226" },
    earthy: { wall: "#ecdcc0", wall2: "#d9c29c", floor: "#a97a50", floor2: "#8a603e", accent: "#c9563a", accent2: "#6f9f73", accent3: "#d9a54c", sky: "#b2d3d8", hill: "#9cbf7d", sea: "#5fa6a8", light: "#fff0d8", dark: "#3a2a1e" },
  };

  function define(input) {
    if (!window.ForgeAnim || typeof window.ForgeAnim.define !== "function") {
      throw new Error("找不到 ForgeAnim 运行时：请确认 index.html 先加载 forge-anim-runtime.js");
    }
    var specIn = input && typeof input === "object" ? input : {};
    var W = Math.round(Number(specIn.width) || 1280) - (Math.round(Number(specIn.width) || 1280) % 2);
    var H = Math.round(Number(specIn.height) || 720) - (Math.round(Number(specIn.height) || 720) % 2);
    if (W < 320) W = 320;
    if (H < 320) H = 320;
    W = Math.min(W, 1920); H = Math.min(H, 1920);
    var duration = clamp(Number(specIn.duration) || 8, 1, 60);
    var fps = clamp(Math.round(Number(specIn.fps) || 24), 12, 60);
    var seed = Math.round(Number(specIn.seed) || 20261228) >>> 0;
    var matKey = MATERIALS[specIn.material] ? specIn.material : "clay";
    var mat = MATERIALS[matKey];
    var palKey = PALETTES[specIn.palette] ? specIn.palette : "warm";
    var PAL = Object.assign({}, PALETTES[palKey], specIn.paletteOverrides || {});
    var backdropKind = String(specIn.backdrop || defaultBackdrop(matKey));
    var unit = H / 720;
    var STEP = 1 / 12; // 定格 12 步/秒（每个姿势停留输出多帧）
    var INK = PAL.dark || "#3a2a20";
    var events = Array.isArray(specIn.events) ? specIn.events.slice() : [];
    var actors = (Array.isArray(specIn.actors) && specIn.actors.length ? specIn.actors : [{ kind: "bear", x: 0.5, y: 0.8 }]).map(function (a, i) {
      var o = Object.assign({}, a || {});
      o.kind = String(o.kind || "bear");
      o.x = clamp(Number(o.x) || 0.5, 0.05, 0.95);
      o.y = clamp(Number(o.y) || 0.8, 0.3, 0.96);
      o.size = clamp(Number(o.size) || 1, 0.3, 2.2);
      o.idx = i;
      return o;
    });
    var props = (Array.isArray(specIn.props) ? specIn.props : []).filter(function (p) { return p && typeof p === "object"; }).map(function (p, i) {
      var o = Object.assign({}, p);
      o.kind = String(o.kind || "star");
      o.x = clamp(Number(o.x) || 0.5, -0.05, 1.05);
      o.y = clamp(Number(o.y) || 0.5, -0.05, 1.05);
      o.size = clamp(Number(o.size) || 1, 0.2, 3);
      o.idx = i;
      return o;
    });
    var captions = (Array.isArray(specIn.captions) ? specIn.captions : []).filter(function (c) { return c && String(c.text || "").trim(); }).map(function (c) {
      var t = clamp(Number(c.t) || 0, 0, duration);
      return { t: t, until: c.until !== undefined ? clamp(Number(c.until), t, duration + 1) : Math.min(duration, t + 2.6), text: String(c.text).trim().slice(0, 120) };
    });
    var showTitle = specIn.showTitle !== false && !!String(specIn.title || "").trim() && duration >= 3;
    var cameraCfg = Object.assign({ zoomFrom: 1.0, zoomTo: 1.045, drift: 0.012 }, specIn.camera || {});

    function defaultBackdrop(m) {
      if (m === "clay" || m === "puppet" || m === "cardboard") return "kitchen";
      if (m === "felt" || m === "crochet" || m === "patchwork") return "room";
      if (m === "tin") return "street" ;
      return "room";
    }

    // ---------- 材质绘制 ----------
    function paint(ctx, pathFn, color, opt) {
      opt = opt || {};
      var box = opt.box || [-300, -400, 600, 500];
      var r = rngFrom((seed + (opt.seed || 1) * 131) >>> 0);
      var base = mat.baseMix ? mix(color, "#c49a63", mat.baseMix) : color;
      ctx.save();
      // 底部投影（手作贴纸的厚度感）
      if (opt.shadow !== false) {
        ctx.save();
        ctx.translate(0, opt.sy === undefined ? 4 : opt.sy);
        ctx.beginPath(); pathFn(ctx);
        ctx.fillStyle = "rgba(30,18,8,0.20)";
        ctx.fill();
        ctx.restore();
      }
      ctx.beginPath(); pathFn(ctx);
      ctx.fillStyle = base;
      ctx.fill();
      ctx.save();
      ctx.beginPath(); pathFn(ctx);
      ctx.clip();
      mat.tex(ctx, box, r, base, opt);
      // 通用顶部高光 / 底部压暗
      var gg = ctx.createLinearGradient(0, box[1], 0, box[1] + box[3]);
      gg.addColorStop(0, "rgba(255,255,255,0.12)");
      gg.addColorStop(0.5, "rgba(255,255,255,0)");
      gg.addColorStop(1, "rgba(0,0,0,0.16)");
      ctx.fillStyle = gg;
      ctx.fillRect(box[0] - 10, box[1] - 10, box[2] + 20, box[3] + 20);
      ctx.restore();
      // 描边（手工剪边）
      if (opt.stroke !== false) {
        ctx.beginPath(); pathFn(ctx);
        ctx.strokeStyle = opt.edge || mat.edge;
        ctx.lineWidth = (opt.lw || mat.lw) * unit * 0.9;
        ctx.lineJoin = "round"; ctx.lineCap = "round";
        ctx.stroke();
        if (mat.fuzzy) {
          ctx.beginPath(); pathFn(ctx);
          ctx.setLineDash([2 * unit, 5 * unit]);
          ctx.strokeStyle = rgba(shade(base, 0.4), 0.75);
          ctx.lineWidth = 4 * unit;
          ctx.stroke();
          ctx.setLineDash([]);
        }
      }
      ctx.restore();
    }
    function shape(ctx, pathFn, color, opt) {
      paint(ctx, pathFn, color, opt);
    }
    function strokeLine(ctx, x1, y1, x2, y2, color, lw, dash) {
      ctx.save();
      ctx.beginPath(); ctx.moveTo(x1, y1); ctx.lineTo(x2, y2);
      ctx.strokeStyle = color; ctx.lineWidth = lw * unit; ctx.lineCap = "round";
      if (dash) ctx.setLineDash(dash.map(function (v) { return v * unit; }));
      ctx.stroke();
      ctx.restore();
    }

    // ---------- 背景（每种 backdrop 预渲染） ----------
    var backdropCache = {};
    function getBackdrop(kind) {
      if (backdropCache[kind]) return backdropCache[kind];
      var c = document.createElement("canvas");
      c.width = W; c.height = H;
      var g = c.getContext("2d");
      g.save();
      g.scale(unit, unit);
      var w = W / unit, h = H / unit; // 逻辑 1280×720 空间（随画幅比例延伸）
      var r = rngFrom((seed ^ hashStrC(kind)) >>> 0);
      var floorY = h * 0.76;
      if (kind === "room" || kind === "kitchen") {
        g.fillStyle = PAL.wall; g.fillRect(0, 0, w, h);
        // 墙纸竖条
        for (var x = 0; x < w; x += 92) {
          g.fillStyle = rgba(PAL.wall2, 0.5);
          g.fillRect(x, 0, 46, floorY);
        }
        // 护墙板 / 台面
        if (kind === "kitchen") {
          // 瓷砖墙裙
          var tileY = floorY - 190;
          for (var ty = tileY; ty < floorY; ty += 46) {
            for (var tx = 0, row2 = 0; tx < w; tx += 64, row2++) {
              var on = (Math.round((ty - tileY) / 46) + row2) % 2 === 0;
              g.fillStyle = on ? PAL.light : shade(PAL.wall, -0.06);
              g.fillRect(tx + 3, ty + 3, 58, 40);
              g.strokeStyle = rgba(PAL.dark, 0.14); g.lineWidth = 1.6;
              g.strokeRect(tx + 3, ty + 3, 58, 40);
            }
          }
          // 台面
          g.fillStyle = PAL.floor2; g.fillRect(0, floorY - 14, w, 30);
          g.fillStyle = PAL.floor; g.fillRect(0, floorY, w, h - floorY);
          // 置物架 + 罐子
          g.fillStyle = mix(PAL.floor, "#5a3a20", 0.3); g.fillRect(w * 0.56, h * 0.2, w * 0.3, 16);
          for (var j = 0; j < 4; j++) {
            var jx = w * 0.6 + j * 78, jh = 46 + r() * 18;
            paint(g, function (p) { pRoundRect(p, jx, h * 0.2 - jh, 46, jh, 10); }, [PAL.accent, PAL.accent2, PAL.accent3, shade(PAL.accent3, 0.24)][j % 4], { box: [jx - 10, h * 0.2 - jh - 10, 70, jh + 20], seed: 300 + j });
          }
          // 窗
          drawWindow(g, w * 0.1, h * 0.1, w * 0.24, h * 0.32, r);
        } else {
          g.fillStyle = PAL.floor; g.fillRect(0, floorY, w, h - floorY);
          // 地板木条
          g.strokeStyle = rgba(PAL.floor2, 0.55); g.lineWidth = 2.4;
          for (var fy = floorY + 34; fy < h; fy += 42) {
            g.beginPath(); g.moveTo(0, fy); g.lineTo(w, fy); g.stroke();
          }
          for (var fx = 0; fx < w; fx += 148) {
            g.beginPath(); g.moveTo(fx, floorY); g.lineTo(fx - 30, h); g.stroke();
          }
          g.fillStyle = mix(PAL.floor, "#ffffff", 0.26); g.fillRect(0, floorY - 16, w, 18);
          drawWindow(g, w * 0.64, h * 0.1, w * 0.25, h * 0.34, r);
        }
        // 踢脚线
        g.fillStyle = rgba(PAL.dark, 0.12); g.fillRect(0, floorY - 4, w, 6);
      } else if (kind === "sky" || kind === "field" || kind === "night" || kind === "snow" || kind === "sea" || kind === "space") {
        var skyTop = kind === "night" || kind === "space" ? "#141c40" : kind === "snow" ? "#b7d4e6" : PAL.sky || "#a9d6e5";
        var skyLow = kind === "night" || kind === "space" ? "#3a4b86" : kind === "snow" ? "#eef4f7" : mix(PAL.sky || "#a9d6e5", "#fff4dc", 0.55);
        var sg = g.createLinearGradient(0, 0, 0, h * 0.78);
        sg.addColorStop(0, skyTop); sg.addColorStop(1, skyLow);
        g.fillStyle = sg; g.fillRect(0, 0, w, h);
        if (kind === "space") {
          for (var s = 0; s < 90; s++) {
            g.fillStyle = "rgba(255,246,220," + (0.35 + r() * 0.6) + ")";
            g.beginPath(); g.arc(r() * w, r() * h * 0.8, 1 + r() * 2.4, 0, TAU); g.fill();
          }
          // 行星
          paint(g, function (p) { pCircle(p, w * 0.78, h * 0.24, 78); }, PAL.accent2, { box: [w * 0.78 - 90, h * 0.24 - 90, 180, 180], seed: 501 });
          paint(g, function (p) { pEllipse(p, w * 0.78, h * 0.24, 132, 24, -0.3); }, PAL.accent, { box: [w * 0.78 - 140, h * 0.24 - 60, 280, 120], seed: 502 });
          paint(g, function (p) { pCircle(p, w * 0.2, h * 0.36, 42); }, PAL.accent3, { box: [w * 0.2 - 50, h * 0.36 - 50, 100, 100], seed: 503 });
        }
        if (kind === "night") {
          for (var ns = 0; ns < 70; ns++) {
            g.fillStyle = "rgba(255,244,205," + (0.4 + r() * 0.55) + ")";
            g.beginPath(); g.arc(r() * w, r() * h * 0.66, 1 + r() * 2.2, 0, TAU); g.fill();
          }
          paint(g, function (p) { pCircle(p, w * 0.8, h * 0.18, 56); }, "#f4e6b8", { box: [w * 0.8 - 70, h * 0.18 - 70, 140, 140], seed: 511 });
          paint(g, function (p) { pCircle(p, w * 0.8 + 22, h * 0.18 - 12, 48); }, skyTop, { box: [w * 0.8 - 40, h * 0.18 - 70, 140, 140], seed: 512, shadow: false, stroke: false });
        }
        if (kind === "snow") {
          for (var sf = 0; sf < 40; sf++) {
            g.fillStyle = "rgba(255,255,255,0.8)";
            g.beginPath(); g.arc(r() * w, r() * h * 0.7, 1.5 + r() * 2.4, 0, TAU); g.fill();
          }
        }
        // 云
        if (kind !== "space" && kind !== "night") {
          for (var cl = 0; cl < 3; cl++) {
            var cx = w * (0.12 + cl * 0.32 + r() * 0.08), cy = h * (0.12 + r() * 0.12);
            paint(g, function (p) {
              pCircle(p, cx - 52, cy + 8, 30); pCircle(p, cx, cy - 8, 40); pCircle(p, cx + 50, cy + 6, 32);
              pRoundRect(p, cx - 82, cy + 8, 164, 32, 16);
            }, "#fbf6ea", { box: [cx - 100, cy - 60, 200, 110], seed: 600 + cl, lw: 2.2 });
          }
        }
        // 地面 / 海 / 山
        if (kind === "sea") {
          var seaY = h * 0.62;
          g.fillStyle = PAL.sea || "#5fb0c4"; g.fillRect(0, seaY, w, h - seaY);
          for (var wy = seaY + 26; wy < h; wy += 46) {
            for (var wx = -20 + (Math.round(wy / 46) % 2) * 40; wx < w + 40; wx += 92) {
              g.strokeStyle = "rgba(255,255,255,0.42)"; g.lineWidth = 4; g.lineCap = "round";
              g.beginPath(); g.moveTo(wx, wy); g.quadraticCurveTo(wx + 22, wy - 12, wx + 44, wy); g.stroke();
            }
          }
          paint(g, function (p) { pEllipse(p, w * 0.5, seaY + 6, w * 0.52, 22); }, "#e8d49c", { box: [0, seaY - 20, w, 60], seed: 520, lw: 2.4 });
        } else if (kind === "space") {
          paint(g, function (p) { pEllipse(p, w * 0.5, h * 1.02, w * 0.72, h * 0.24); }, "#3a3f6e", { box: [0, h * 0.72, w, h * 0.4], seed: 521 });
        } else {
          // 丘陵
          paint(g, function (p) { pBlob(p, w * 0.2, floorY + 70, w * 0.42, 150, 31, 0.12); }, kind === "snow" ? "#eef4f7" : PAL.hill, { box: [0, floorY - 100, w * 0.7, 320], seed: 530, lw: 2.6 });
          paint(g, function (p) { pBlob(p, w * 0.8, floorY + 90, w * 0.46, 170, 41, 0.1); }, kind === "snow" ? "#e2edf2" : shade(PAL.hill, -0.1), { box: [w * 0.3, floorY - 100, w * 0.7, 360], seed: 531, lw: 2.6 });
          g.fillStyle = kind === "snow" ? "#f4f9fb" : PAL.hill;
          g.fillRect(0, floorY + 36, w, h - floorY);
        }
      } else if (kind === "forest") {
        var fg = g.createLinearGradient(0, 0, 0, h * 0.7);
        fg.addColorStop(0, PAL.sky || "#a9d6e5"); fg.addColorStop(1, mix(PAL.sky || "#a9d6e5", "#fff3d2", 0.5));
        g.fillStyle = fg; g.fillRect(0, 0, w, h);
        for (var tIdx = 0; tIdx < 9; tIdx++) {
          var tx = (w * (tIdx + 0.3)) / 9 + (r() - 0.5) * 40;
          var th = 180 + r() * 150;
          paint(g, function (p) { pRoundRect(p, tx - 12, floorY - th * 0.35, 24, th * 0.5, 6); }, PAL.floor2, { box: [tx - 20, floorY - th * 0.4, 44, th * 0.5], seed: 700 + tIdx });
          var tc = [PAL.hill, shade(PAL.hill, -0.12), PAL.accent3, mix(PAL.hill, PAL.accent2, 0.35)][tIdx % 4];
          paint(g, function (p) { pCircle(p, tx, floorY - th * 0.62, th * 0.26); pCircle(p, tx - th * 0.17, floorY - th * 0.48, th * 0.19); pCircle(p, tx + th * 0.18, floorY - th * 0.5, th * 0.2); }, tc, { box: [tx - th * 0.45, floorY - th, th * 0.9, th * 0.6], seed: 720 + tIdx });
        }
        g.fillStyle = mix(PAL.hill, "#3a4a2a", 0.25); g.fillRect(0, floorY, w, h - floorY);
        for (var gf = 0; gf < 24; gf++) {
          var gx = r() * w, gy = floorY + 20 + r() * (h - floorY - 20);
          g.strokeStyle = rgba(shade(PAL.hill, -0.2), 0.6); g.lineWidth = 3;
          g.beginPath(); g.moveTo(gx, gy); g.lineTo(gx + 6, gy - 18); g.stroke();
        }
      } else if (kind === "stage") {
        g.fillStyle = "#241a2a"; g.fillRect(0, 0, w, h);
        paint(g, function (p) { pRoundRect(p, -40, 0, w * 0.24, h, 0); }, PAL.accent, { box: [0, 0, w * 0.3, h], seed: 800 });
        paint(g, function (p) { pRoundRect(p, w * 0.8, 0, w * 0.26, h, 0); }, PAL.accent, { box: [w * 0.8, 0, w * 0.26, h], seed: 801 });
        paint(g, function (p) { pRoundRect(p, -40, 0, w * 1.1, 70, 0); }, shade(PAL.accent, -0.14), { box: [0, 0, w, 80], seed: 802 });
        var spot = g.createRadialGradient(w * 0.5, h * 0.42, 40, w * 0.5, h * 0.5, h * 0.6);
        spot.addColorStop(0, "rgba(255,240,200,0.30)"); spot.addColorStop(1, "rgba(255,240,200,0)");
        g.fillStyle = spot; g.fillRect(0, 0, w, h);
        g.fillStyle = mix(PAL.floor, "#2a1a14", 0.3); g.fillRect(0, floorY, w, h - floorY);
      } else if (kind === "street") {
        var stg = g.createLinearGradient(0, 0, 0, h * 0.75);
        stg.addColorStop(0, "#8fc3d8"); stg.addColorStop(1, "#f6e4c2");
        g.fillStyle = stg; g.fillRect(0, 0, w, h);
        // 远处小房子
        for (var hi = 0; hi < 5; hi++) {
          var hx = w * (0.06 + hi * 0.21), hw = 150 + r() * 50, hh = 150 + r() * 90;
          paint(g, function (p) { pRoundRect(p, hx, floorY - hh, hw, hh, 6); }, [PAL.wall, PAL.wall2, shade(PAL.accent3, 0.3), PAL.light][hi % 4], { box: [hx, floorY - hh, hw, hh], seed: 900 + hi, lw: 2.8 });
          paint(g, function (p) { pPoly(p, [[hx - 10, floorY - hh], [hx + hw / 2, floorY - hh - 70], [hx + hw + 10, floorY - hh]]); }, [PAL.accent, PAL.accent3, PAL.accent2][hi % 3], { box: [hx - 10, floorY - hh - 80, hw + 20, 100], seed: 910 + hi, lw: 2.8 });
          paint(g, function (p) { pRoundRect(p, hx + hw * 0.36, floorY - hh * 0.62, hw * 0.26, hh * 0.3, 8); }, "#f7e9b8", { box: [hx + hw * 0.3, floorY - hh * 0.7, hw * 0.4, hh * 0.4], seed: 920 + hi, lw: 2.2 });
        }
        // 马路
        paint(g, function (p) { pRoundRect(p, 0, floorY, w, h - floorY, 0); }, "#7c7a82", { box: [0, floorY, w, h - floorY], seed: 930, lw: 0 });
        g.strokeStyle = "rgba(255,255,255,0.75)"; g.lineWidth = 10; g.setLineDash([48, 40]);
        g.beginPath(); g.moveTo(0, floorY + (h - floorY) * 0.5); g.lineTo(w, floorY + (h - floorY) * 0.5); g.stroke();
        g.setLineDash([]);
      }
      g.restore();
      backdropCache[kind] = c;
      return c;
    }
    function drawWindow(g, x, y, ww, wh, r) {
      paint(g, function (p) { pRoundRect(p, x - 14, y - 14, ww + 28, wh + 28, 16); }, PAL.light, { box: [x - 20, y - 20, ww + 40, wh + 40], seed: 950, lw: 3 });
      var skyG = g.createLinearGradient(0, y, 0, y + wh);
      skyG.addColorStop(0, "#9fd0e4"); skyG.addColorStop(1, "#f4ecd2");
      g.fillStyle = skyG; g.fillRect(x, y, ww, wh);
      // 窗外小云和太阳
      paint(g, function (p) { pCircle(p, x + ww * 0.72, y + wh * 0.28, Math.min(ww, wh) * 0.12); }, PAL.accent2, { box: [x + ww * 0.5, y, ww * 0.4, wh * 0.5], seed: 951, lw: 2 });
      paint(g, function (p) { pCircle(p, x + ww * 0.3, y + wh * 0.42, wh * 0.07); pCircle(p, x + ww * 0.42, y + wh * 0.38, wh * 0.085); pCircle(p, x + ww * 0.54, y + wh * 0.44, wh * 0.065); }, "#fbf7ec", { box: [x, y, ww, wh], seed: 952, lw: 2 });
      // 窗格
      g.strokeStyle = rgba(PAL.dark, 0.6); g.lineWidth = 6; g.lineCap = "round";
      g.beginPath();
      g.moveTo(x + ww / 2, y); g.lineTo(x + ww / 2, y + wh);
      g.moveTo(x, y + wh / 2); g.lineTo(x + ww, y + wh / 2);
      g.stroke();
      g.strokeStyle = rgba(PAL.dark, 0.75); g.lineWidth = 5;
      g.strokeRect(x, y, ww, wh);
      // 窗台
      paint(g, function (p) { pRoundRect(p, x - 22, y + wh + 8, ww + 44, 22, 8); }, PAL.floor, { box: [x - 30, y + wh, ww + 60, 40], seed: 953, lw: 2.6 });
    }
    function hashStrC(s) {
      var h = 2166136261;
      for (var i = 0; i < s.length; i++) { h ^= s.charCodeAt(i); h = Math.imul(h, 16777619); }
      return h >>> 0;
    }

    // ---------- 道具 ----------
    function drawProp(ctx, p, env) {
      var k = p.size * unit * 1.15;
      var px = p.x * W, py = p.y * H;
      var r = rngFrom((seed + 77 + p.idx * 53) >>> 0);
      var col = p.color || [PAL.accent, PAL.accent2, PAL.accent3, "#f2a65a", "#e78aa2"][p.idx % 5];
      ctx.save();
      ctx.translate(px, py);
      // 定格微抖
      ctx.rotate((hashNoise(p.idx * 13.7 + env.stepIdx * 3.1) - 0.5) * 0.02);
      ctx.scale(k, k);
      var box = function (cx, cy, rx, ry) { return [cx - rx, cy - ry, rx * 2, ry * 2]; };
      switch (p.kind) {
        case "sun": {
          var rot = env.clock * 0.25;
          for (var i = 0; i < 10; i++) {
            var a = rot + (i / 10) * TAU;
            ctx.save(); ctx.translate(Math.cos(a) * 78, Math.sin(a) * 78); ctx.rotate(a);
            paint(ctx, function (q) { pRoundRect(q, -16, -7, 32, 14, 7); }, col, { box: [-20, -12, 40, 24], seed: 40 + i, lw: 2.6 });
            ctx.restore();
          }
          paint(ctx, function (q) { pCircle(q, 0, 0, 50); }, col, { box: box(0, 0, 56, 56), seed: 41 });
          paint(ctx, function (q) { pCircle(q, -14, -14, 10); }, "rgba(255,255,255,0.35)", { box: box(-14, -14, 14, 14), seed: 42, stroke: false, shadow: false });
          break;
        }
        case "moon": {
          paint(ctx, function (q) { pCircle(q, 0, 0, 56); }, col, { box: box(0, 0, 60, 60), seed: 43 });
          paint(ctx, function (q) { pCircle(q, 22, -10, 48); }, env.skyCut || "#2b3560", { box: box(0, 0, 76, 66), seed: 44, shadow: false, stroke: false });
          break;
        }
        case "cloud": {
          paint(ctx, function (q) {
            pCircle(q, -52, 6, 32); pCircle(q, -4, -14, 42); pCircle(q, 46, 4, 34); pRoundRect(q, -80, 6, 160, 34, 16);
          }, p.color || "#fbf6ea", { box: box(0, 0, 90, 70), seed: 45 + p.idx });
          break;
        }
        case "star": {
          var tw = 1 + 0.1 * Math.sin(env.clock * 4 + p.idx);
          ctx.scale(tw, tw);
          paint(ctx, function (q) { pStar(q, 0, 0, 46, 21, 5); }, col, { box: box(0, 0, 50, 50), seed: 46 + p.idx });
          break;
        }
        case "sparkle": {
          var tw2 = 0.7 + 0.35 * Math.abs(Math.sin(env.clock * 3.2 + p.idx * 1.8));
          ctx.scale(tw2, tw2);
          paint(ctx, function (q) { pStar(q, 0, 0, 44, 11, 4); }, p.color || PAL.accent2, { box: box(0, 0, 48, 48), seed: 47 + p.idx, lw: 2.6 });
          break;
        }
        case "heart": {
          var hb = 1 + 0.08 * Math.sin(env.clock * 3 + p.idx);
          ctx.scale(hb, hb);
          paint(ctx, function (q) { pHeart(q, 0, 0, 48); }, p.color || "#ef7f96", { box: box(0, 0, 60, 56), seed: 48 + p.idx });
          break;
        }
        case "flower": {
          strokeLine(ctx, 0, 0, 0, 88, "#6f9a58", 7);
          paint(ctx, function (q) { pEllipse(q, 20, 58, 20, 10, -0.5); }, "#7fae68", { box: box(20, 58, 24, 14), seed: 49, lw: 2.2 });
          for (var f = 0; f < 5; f++) {
            var fa = (f / 5) * TAU - Math.PI / 2;
            paint(ctx, function (q) { pCircle(q, Math.cos(fa) * 30, -18 + Math.sin(fa) * 30, 22); }, col, { box: box(0, -18, 60, 60), seed: 50 + f, lw: 2.6 });
          }
          paint(ctx, function (q) { pCircle(q, 0, -18, 20); }, PAL.accent2, { box: box(0, -18, 24, 24), seed: 56, lw: 2.4 });
          break;
        }
        case "tree": {
          paint(ctx, function (q) { pRoundRect(q, -18, 10, 36, 104, 12); }, "#9a6a44", { box: box(0, 60, 26, 60), seed: 57 });
          paint(ctx, function (q) { pCircle(q, -40, -18, 46); pCircle(q, 40, -14, 44); pCircle(q, 0, -46, 54); }, p.color || "#78a868", { box: box(0, -40, 96, 96), seed: 58 });
          break;
        }
        case "hill": {
          paint(ctx, function (q) { pBlob(q, 0, 30, 190, 90, 59, 0.1); }, p.color || PAL.hill, { box: box(0, 20, 200, 110), seed: 59, lw: 2.6 });
          break;
        }
        case "ball": {
          paint(ctx, function (q) { pCircle(q, 0, 0, 46); }, col, { box: box(0, 0, 50, 50), seed: 60 });
          strokeLine(ctx, -44, -10, 44, 10, "rgba(255,255,255,0.55)", 6);
          break;
        }
        case "pan": {
          paint(ctx, function (q) { pRoundRect(q, 12, -12, 120, 24, 12); }, "#5f4a3e", { box: box(60, 0, 70, 20), seed: 61, lw: 3 });
          paint(ctx, function (q) { pCircle(q, -40, 0, 86); }, "#6f5a4c", { box: box(-40, 0, 90, 90), seed: 62 });
          paint(ctx, function (q) { pCircle(q, -40, 2, 68); }, "#4d3d34", { box: box(-40, 0, 72, 72), seed: 63 });
          // 煎蛋
          paint(ctx, function (q) { pBlob(q, -48, 4, 52, 44, 64, 0.14); }, "#faf4e4", { box: box(-48, 4, 58, 50), seed: 64, lw: 2.4 });
          paint(ctx, function (q) { pCircle(q, -34, -2, 22); }, "#f6b93e", { box: box(-34, -2, 26, 26), seed: 65, lw: 2.4 });
          break;
        }
        case "pot": {
          paint(ctx, function (q) { pRoundRect(q, -78, -46, 156, 100, 26); }, col, { box: box(0, 4, 84, 56), seed: 66 });
          paint(ctx, function (q) { pRoundRect(q, -88, -58, 176, 22, 11); }, shade(col, -0.14), { box: box(0, -48, 92, 26), seed: 67 });
          paint(ctx, function (q) { pRoundRect(q, -62, -76, 124, 18, 9); }, shade(col, -0.22), { box: box(0, -68, 70, 22), seed: 68 });
          break;
        }
        case "egg": {
          ctx.save(); ctx.scale(0.8, 1);
          paint(ctx, function (q) { pEllipse(q, 0, 0, 34, 44); }, "#faf2de", { box: box(0, 0, 40, 48), seed: 69 });
          ctx.restore();
          break;
        }
        case "house": {
          paint(ctx, function (q) { pRoundRect(q, -70, -30, 140, 110, 10); }, PAL.wall || "#f3e2c2", { box: box(0, 20, 76, 60), seed: 70 });
          paint(ctx, function (q) { pPoly(q, [[-92, -28], [0, -104], [92, -28]]); }, p.color || PAL.accent, { box: box(0, -60, 96, 60), seed: 71 });
          paint(ctx, function (q) { pRoundRect(q, -16, 24, 34, 58, 10); }, "#9a6a44", { box: box(0, 50, 22, 34), seed: 72, lw: 2.4 });
          paint(ctx, function (q) { pRoundRect(q, 28, -6, 30, 30, 6); }, "#f8e6a8", { box: box(42, 8, 18, 18), seed: 73, lw: 2.2 });
          break;
        }
        case "boat": {
          paint(ctx, function (q) { pPoly(q, [[-90, 0], [90, 0], [66, 54], [-66, 54]]); }, p.color || "#c07a4a", { box: box(0, 26, 94, 34), seed: 74 });
          paint(ctx, function (q) { pPoly(q, [[0, -10], [0, -110], [70, -12]]); }, "#fbf3df", { box: box(24, -60, 44, 60), seed: 75 });
          break;
        }
        case "snowpile": {
          paint(ctx, function (q) { pBlob(q, 0, 14, 130, 58, 76, 0.1); }, "#f6fafc", { box: box(0, 14, 136, 64), seed: 76 });
          break;
        }
        case "candle": {
          paint(ctx, function (q) { pRoundRect(q, -22, -60, 44, 100, 10); }, p.color || "#f4e0b8", { box: box(0, -10, 28, 60), seed: 77 });
          paint(ctx, function (q) { pEllipse(q, 0, -76, 14, 22); }, "#f7c34c", { box: box(0, -78, 18, 24), seed: 78, lw: 2.2 });
          break;
        }
        case "cake": {
          paint(ctx, function (q) { pRoundRect(q, -100, -20, 200, 110, 16); }, "#f0d6a8", { box: box(0, 36, 106, 60), seed: 79 });
          paint(ctx, function (q) { pRoundRect(q, -100, -20, 200, 34, 16); }, p.color || "#f4a2b4", { box: box(0, -4, 106, 22), seed: 80, lw: 2.4 });
          paint(ctx, function (q) { pRoundRect(q, -8, -70, 16, 54, 6); }, "#f6e2b8", { box: box(0, -46, 14, 30), seed: 81, lw: 2.2 });
          paint(ctx, function (q) { pEllipse(q, 0, -78, 9, 14); }, "#f7c34c", { box: box(0, -80, 12, 18), seed: 82, lw: 2 });
          break;
        }
        default: {
          paint(ctx, function (q) { pStar(q, 0, 0, 42, 20, 5); }, col, { box: box(0, 0, 46, 46), seed: 83 });
        }
      }
      ctx.restore();
    }

    // ---------- 角色 ----------
    var KIND_COLORS = {
      penguin: "#3e4a68", bear: "#a8714a", rabbit: "#f0dfd2", cat: "#e3a55c", chick: "#f2cf5c",
      dino: "#7cba6c", frog: "#84c66a", fox: "#e08a4a", kid: "#f6c9a4", octopus: "#ef8a9a", bird: "#78b6dc",
    };
    function actorEvents(idx) {
      return events.filter(function (e) { return Number(e.actor) === idx; }).sort(function (a, b) { return a.t - b.t; });
    }
    function actorPose(a, stT, stepIdx) {
      var evsAll = actorEvents(a.idx);
      // 纯函数：按时间计算 walkTo 后的站位（不修改演员原始定义，保证任意 t 可重放 / 可导出）
      var baseX = a.x;
      for (var we = 0; we < evsAll.length; we++) {
        var wev = evsAll[we];
        if (String(wev.action || "") !== "walkTo") continue;
        if (stT <= Number(wev.t)) continue;
        var wd = Number(wev.duration) || 1;
        var wp = clamp((stT - Number(wev.t)) / wd, 0, 1);
        var wto = Number(wev.toX);
        if (!isFinite(wto)) continue;
        baseX = lerp(baseX, clamp(wto, 0.05, 0.95), smooth(0, 1, wp));
      }
      var pose = {
        x: baseX * W, y: a.y * H, scale: a.size * unit, rot: 0, sx: 1, sy: 1,
        armR: 0, armL: 0, headRot: 0, eye: 1, mouth: 0, tear: 0, sparkle: 0, alpha: 1, bob: 0, zzz: false,
      };
      // 呼吸起伏（也用定格步进）
      var breathe = Math.sin(stT * 2.4 + a.idx * 1.9) * 2.4;
      pose.sy *= 1 + breathe * 0.004;
      pose.bob = breathe * 0.5;
      // 眨眼
      if (Math.sin(stT * 1.6 + a.idx * 2.3) > 0.965) pose.eye = 0.14;
      var evs = actorEvents(a.idx);
      var active = null;
      for (var i = 0; i < evs.length; i++) {
        var e = evs[i];
        var dur = Number(e.duration) || 1;
        if (stT >= Number(e.t) && stT < Number(e.t) + dur) active = { e: e, p: (stT - Number(e.t)) / dur, dur: dur };
      }
      if (active) {
        var e2 = active.e, p = clamp(active.p, 0, 1);
        var act = String(e2.action || "");
        if (act === "popIn") {
          var sc = p >= 1 ? 1 : easeOutBack(p);
          pose.sx *= Math.max(0.02, sc);
          pose.sy *= Math.max(0.02, easeOutBack(p));
        } else if (act === "jump") {
          var jy = Math.sin(Math.PI * p);
          pose.bob -= jy * 82 * a.size;
          pose.sy *= 1 + jy * 0.08;
          pose.sx *= 1 - jy * 0.04;
          pose.armR = -jy * 0.9; pose.armL = jy * 0.9;
        } else if (act === "hop") {
          var hy = Math.abs(Math.sin(Math.PI * p * 2));
          pose.bob -= hy * 38 * a.size;
        } else if (act === "wave") {
          pose.armR = -1.15 + Math.sin(p * Math.PI * 5) * 0.34;
          pose.headRot = -0.08;
          pose.mouth = 0.7;
        } else if (act === "nod") {
          pose.headRot = Math.sin(p * Math.PI * 4) * 0.14;
        } else if (act === "wobble") {
          pose.rot = Math.sin(p * Math.PI * 5) * 0.10 * (1 - p * 0.4);
        } else if (act === "spin") {
          var sx = Math.cos(p * Math.PI * 2);
          pose.sx *= Math.max(0.08, Math.abs(sx));
          pose.rot += Math.sin(p * Math.PI * 2) * 0.08;
        } else if (act === "shake") {
          pose.x += Math.sin(p * Math.PI * 10) * 9 * unit;
          pose.rot = Math.sin(p * Math.PI * 10) * 0.04;
          pose.armR = -0.5 - Math.sin(p * Math.PI * 10) * 0.3;
          pose.armL = 0.5 + Math.sin(p * Math.PI * 10) * 0.3;
        } else if (act === "happy") {
          var hb = Math.abs(Math.sin(p * Math.PI * 3));
          pose.bob -= hb * 26 * a.size;
          pose.armR = -0.9 - hb * 0.3; pose.armL = 0.9 + hb * 0.3;
          pose.sparkle = Math.sin(p * Math.PI);
          pose.mouth = 1;
        } else if (act === "sad") {
          pose.headRot = 0.16;
          pose.sy *= 0.96;
          pose.tear = 0.6 + 0.4 * Math.sin(p * Math.PI * 3);
          pose.armR = 0.35; pose.armL = -0.35;
        } else if (act === "sleep") {
          pose.rot = 0.08;
          pose.headRot = 0.2;
          pose.eye = 0.06;
          pose.zzz = true;
        } else if (act === "walkTo") {
          pose.bob -= Math.abs(Math.sin(p * Math.PI * 6)) * 16 * a.size;
          pose.rot = Math.sin(p * Math.PI * 6) * 0.07;
          pose.armR = Math.sin(p * Math.PI * 6) * 0.5;
          pose.armL = -Math.sin(p * Math.PI * 6) * 0.5;
        } else if (act === "look") {
          pose.headRot = Math.sin(p * Math.PI * 2) * 0.18;
        }
      }
      // 手作抖动（boil）：每一步轻微抖动
      pose.x += (hashNoise(a.idx * 11.3 + stepIdx * 2.7) - 0.5) * 2.4 * unit;
      pose.rot += (hashNoise(a.idx * 5.1 + stepIdx * 4.3) - 0.5) * 0.016;
      return pose;
    }

    function drawActor(ctx, a, pose, env) {
      var col = a.color || KIND_COLORS[a.kind] || "#c98a5a";
      var k = a.kind;
      var flip = a.flip ? -1 : 1;
      var night = env.clock;
      ctx.save();
      ctx.globalAlpha = pose.alpha;
      // 地面影子
      ctx.save();
      ctx.translate(pose.x, pose.y + 6 * pose.scale);
      ctx.fillStyle = "rgba(30,18,8,0.24)";
      ctx.beginPath(); ctx.ellipse(0, 0, 88 * pose.scale, 20 * pose.scale, 0, 0, TAU); ctx.fill();
      ctx.restore();

      ctx.translate(pose.x, pose.y + pose.bob * pose.scale);
      ctx.scale(pose.scale * flip * pose.sx, pose.scale * pose.sy);
      ctx.rotate(pose.rot);

      var B = function (cx, cy, rx, ry) { return [cx - rx, cy - ry - 40, rx * 2, ry * 2 + 80]; };
      var seedBase = 1200 + a.idx * 97;

      // 尾巴（猫 / 狐狸）——画在身体后面
      if (k === "cat") {
        paint(ctx, function (q) { pRoundRect(q, 50, -96, 30, 96, 15); }, shade(col, -0.08), { box: [40, -110, 60, 120], seed: seedBase + 1 });
      } else if (k === "fox") {
        paint(ctx, function (q) { pBlob(q, 66, -40, 42, 64, 19, 0.12); }, col, { box: [20, -100, 96, 120], seed: seedBase + 1 });
        paint(ctx, function (q) { pCircle(q, 82, -84, 24); }, "#fbf2e2", { box: [56, -110, 50, 50], seed: seedBase + 2, lw: 2.6 });
      }

      // 脚
      var footCol = k === "penguin" ? "#e8943a" : k === "chick" ? "#e8943a" : k === "octopus" ? shade(col, -0.1) : shade(col, -0.3);
      if (k !== "octopus") {
        paint(ctx, function (q) { pEllipse(q, -30, -4, 26, 12); }, footCol, { box: B(-30, -4, 28, 14), seed: seedBase + 3, lw: 2.8 });
        paint(ctx, function (q) { pEllipse(q, 30, -4, 26, 12); }, footCol, { box: B(30, -4, 28, 14), seed: seedBase + 4, lw: 2.8 });
      } else {
        for (var oc = 0; oc < 6; oc++) {
          var ox = -64 + oc * 26;
          var wig = Math.sin(env.clock * 2.4 + oc * 0.8) * 4;
          paint(ctx, function (q) { pEllipse(q, ox, -14 + Math.abs(wig) * 0.5, 15, 30 + Math.abs(wig)); }, col, { box: B(ox, -16, 18, 34), seed: seedBase + 3 + oc, lw: 2.8 });
        }
      }

      // 身体
      if (k === "octopus") {
        paint(ctx, function (q) { pCircle(q, 0, -120, 86); }, col, { box: B(0, -120, 88, 88), seed: seedBase + 10 });
        paint(ctx, function (q) { pEllipse(q, 0, -92, 46, 34); }, shade(col, 0.28), { box: B(0, -92, 48, 36), seed: seedBase + 11, stroke: false, shadow: false });
      } else {
        paint(ctx, function (q) { pEllipse(q, 0, -78, 64, 70); }, col, { box: B(0, -78, 66, 72), seed: seedBase + 10 });
        // 肚子
        if (k !== "kid") {
          paint(ctx, function (q) { pEllipse(q, 0, -68, 42, 46); }, k === "penguin" ? "#f6f0e2" : k === "chick" ? shade(col, 0.34) : shade(col, 0.3), { box: B(0, -68, 44, 48), seed: seedBase + 11, shadow: false, lw: 2.4 });
        } else {
          // kid 衣服口袋 / 纽扣
          paint(ctx, function (q) { pRoundRect(q, -26, -86, 52, 40, 12); }, shade(col, 0.22), { box: B(0, -66, 28, 22), seed: seedBase + 11, lw: 2.4 });
        }
      }

      // 手臂
      function arm(side) {
        var ang = side < 0 ? 0.55 + pose.armL : -0.55 + pose.armR;
        ctx.save();
        if (k === "penguin") {
          ctx.translate(side * 58, -92);
          ctx.rotate(side < 0 ? 0.35 + pose.armL * 0.8 : -0.35 + pose.armR * 0.8);
          paint(ctx, function (q) { pEllipse(q, side * 22, 26, 17, 42, side * 0.25); }, shade(col, -0.08), { box: [side * 22 - 24, -18, 52, 88], seed: seedBase + 20 + (side > 0 ? 1 : 0), lw: 2.8 });
        } else if (k === "chick" || k === "frog") {
          ctx.translate(side * 56, -82);
          ctx.rotate(ang * 0.7);
          paint(ctx, function (q) { pEllipse(q, side * 16, 16, 14, 26); }, shade(col, k === "chick" ? -0.14 : -0.08), { box: [side * 16 - 20, -12, 44, 58], seed: seedBase + 20 + (side > 0 ? 1 : 0), lw: 2.6 });
        } else {
          ctx.translate(side * 58, -96);
          ctx.rotate(side < 0 ? ang : -ang);
          paint(ctx, function (q) { pEllipse(q, 0, 26, 18, 34); }, k === "kid" ? col : shade(col, -0.06), { box: [-24, -8, 48, 72], seed: seedBase + 20 + (side > 0 ? 1 : 0), lw: 2.8 });
          if (k === "kid") {
            paint(ctx, function (q) { pCircle(q, 0, 58, 14); }, "#f6c9a4", { box: [-16, 44, 32, 30], seed: seedBase + 22 + (side > 0 ? 1 : 0), lw: 2.4 });
          }
        }
        ctx.restore();
      }
      if (k === "octopus") {
        // 触手已画，加小领结
        paint(ctx, function (q) { pPoly(q, [[0, -48], [-26, -60], [-26, -36]]); pPoly(q, [[0, -48], [26, -60], [26, -36]]); }, PAL.accent, { box: [-28, -62, 56, 28], seed: seedBase + 24, lw: 2.4 });
      } else {
        arm(-1); arm(1);
      }

      // 头部（带轻微点头旋转）
      ctx.save();
      ctx.translate(0, -150);
      ctx.rotate(pose.headRot);
      var hx = 0, hy = 0;
      var headCol = col;
      if (k === "penguin") {
        paint(ctx, function (q) { pCircle(q, 0, hy, 60); }, col, { box: B(-62, -60, 62, 62), seed: seedBase + 30 });
        paint(ctx, function (q) { pEllipse(q, 0, 12, 44, 40); }, "#f6f0e2", { box: B(-44, 12, 44, 40), seed: seedBase + 31, lw: 2.4, shadow: false });
      } else if (k === "rabbit") {
        // 长耳朵
        ctx.save(); ctx.rotate(-0.1);
        paint(ctx, function (q) { pRoundRect(q, -34, -160, 26, 106, 13); }, col, { box: [-36, -162, 30, 110], seed: seedBase + 32 });
        paint(ctx, function (q) { pRoundRect(q, -28, -142, 14, 72, 7); }, "#f3b3bd", { box: [-28, -142, 16, 74], seed: seedBase + 33, lw: 1.8, shadow: false, edge: "rgba(180,100,110,0.5)" });
        ctx.restore();
        ctx.save(); ctx.rotate(0.12);
        paint(ctx, function (q) { pRoundRect(q, 8, -160, 26, 106, 13); }, col, { box: [6, -162, 30, 110], seed: seedBase + 34 });
        paint(ctx, function (q) { pRoundRect(q, 14, -142, 14, 72, 7); }, "#f3b3bd", { box: [14, -142, 16, 74], seed: seedBase + 35, lw: 1.8, shadow: false, edge: "rgba(180,100,110,0.5)" });
        ctx.restore();
        paint(ctx, function (q) { pCircle(q, 0, hy, 56); }, col, { box: B(-58, -58, 58, 58), seed: seedBase + 30 });
      } else if (k === "bear") {
        paint(ctx, function (q) { pCircle(q, -40, -48, 19); }, col, { box: B(-40, -48, 21, 21), seed: seedBase + 36 });
        paint(ctx, function (q) { pCircle(q, 40, -48, 19); }, col, { box: B(40, -48, 21, 21), seed: seedBase + 37 });
        paint(ctx, function (q) { pCircle(q, 0, hy, 58); }, col, { box: B(-60, -60, 60, 60), seed: seedBase + 30 });
        paint(ctx, function (q) { pEllipse(q, 0, 20, 30, 22); }, shade(col, 0.36), { box: B(0, 20, 32, 24), seed: seedBase + 38, lw: 2.4, shadow: false });
        paint(ctx, function (q) { pEllipse(q, 0, 10, 10, 7); }, INK, { box: B(0, 10, 12, 9), seed: seedBase + 39, lw: 1.6, shadow: false });
      } else if (k === "cat") {
        paint(ctx, function (q) { pPoly(q, [[-54, -48], [-40, -98], [-14, -56]]); }, col, { box: B(-36, -78, 28, 36), seed: seedBase + 36 });
        paint(ctx, function (q) { pPoly(q, [[54, -48], [40, -98], [14, -56]]); }, col, { box: B(36, -78, 28, 36), seed: seedBase + 37 });
        paint(ctx, function (q) { pCircle(q, 0, hy, 56); }, col, { box: B(-58, -58, 58, 58), seed: seedBase + 30 });
        paint(ctx, function (q) { pEllipse(q, 0, 18, 26, 18); }, shade(col, 0.34), { box: B(0, 18, 28, 20), seed: seedBase + 38, lw: 2.2, shadow: false });
      } else if (k === "chick") {
        paint(ctx, function (q) { pCircle(q, 0, hy, 54); }, col, { box: B(-56, -56, 56, 56), seed: seedBase + 30 });
        // 头顶呆毛
        for (var tu = 0; tu < 3; tu++) {
          ctx.save(); ctx.translate(-12 + tu * 12, -56); ctx.rotate((tu - 1) * 0.35);
          paint(ctx, function (q) { pEllipse(q, 0, -10, 7, 16); }, shade(col, -0.08), { box: [-10, -30, 20, 34], seed: seedBase + 31 + tu, lw: 2.2 });
          ctx.restore();
        }
      } else if (k === "frog") {
        paint(ctx, function (q) { pCircle(q, -34, -50, 27); pCircle(q, 34, -50, 27); }, col, { box: B(0, -52, 64, 30), seed: seedBase + 36 });
        paint(ctx, function (q) { pCircle(q, 0, hy + 4, 58); }, col, { box: B(-60, -56, 60, 60), seed: seedBase + 30 });
        paint(ctx, function (q) { pEllipse(q, 0, 24, 34, 22); }, shade(col, 0.34), { box: B(0, 24, 36, 24), seed: seedBase + 38, lw: 2.4, shadow: false });
      } else if (k === "dino") {
        for (var sp = 0; sp < 3; sp++) {
          paint(ctx, function (q) { pPoly(q, [[-24 + sp * 24, -54], [-14 + sp * 24, -80], [-4 + sp * 24, -54]]); }, PAL.accent2, { box: B(-16 + sp * 24, -68, 16, 16), seed: seedBase + 31 + sp, lw: 2.4 });
        }
        paint(ctx, function (q) { pCircle(q, 0, hy + 4, 56); }, col, { box: B(-58, -54, 58, 58), seed: seedBase + 30 });
        paint(ctx, function (q) { pEllipse(q, 0, 22, 32, 22); }, shade(col, 0.34), { box: B(0, 22, 34, 24), seed: seedBase + 38, lw: 2.4, shadow: false });
      } else if (k === "fox") {
        paint(ctx, function (q) { pPoly(q, [[-54, -46], [-44, -104], [-12, -58]]); }, col, { box: B(-36, -80, 30, 40), seed: seedBase + 36 });
        paint(ctx, function (q) { pPoly(q, [[54, -46], [44, -104], [12, -58]]); }, col, { box: B(36, -80, 30, 40), seed: seedBase + 37 });
        paint(ctx, function (q) { pPoly(q, [[-40, -58], [-42, -90], [-20, -62]]); }, "#fbf2e2", { box: B(-34, -76, 18, 24), seed: seedBase + 36, lw: 1.8, shadow: false });
        paint(ctx, function (q) { pPoly(q, [[40, -58], [42, -90], [20, -62]]); }, "#fbf2e2", { box: B(34, -76, 18, 24), seed: seedBase + 37, lw: 1.8, shadow: false });
        paint(ctx, function (q) { pCircle(q, 0, hy, 56); }, col, { box: B(-58, -58, 58, 58), seed: seedBase + 30 });
        paint(ctx, function (q) { pEllipse(q, 0, 22, 34, 24); }, "#fbf2e2", { box: B(0, 22, 36, 26), seed: seedBase + 38, lw: 2.2, shadow: false });
        paint(ctx, function (q) { pEllipse(q, 0, 12, 10, 7); }, INK, { box: B(0, 12, 12, 9), seed: seedBase + 39, lw: 1.6, shadow: false });
      } else if (k === "kid") {
        // 头发 + 圆脸
        paint(ctx, function (q) { pCircle(q, 0, hy - 6, 60); }, "#5a4030", { box: B(-62, -66, 62, 62), seed: seedBase + 30 });
        paint(ctx, function (q) { pCircle(q, 0, hy + 10, 52); }, col, { box: B(-54, -42, 54, 54), seed: seedBase + 31 });
        paint(ctx, function (q) { pEllipse(q, -20, -38, 20, 12, -0.3); pEllipse(q, 18, -40, 20, 12, 0.3); }, "#5a4030", { box: B(0, -38, 40, 14), seed: seedBase + 32, lw: 2.4, shadow: false });
      } else {
        // bird
        paint(ctx, function (q) { pCircle(q, 0, hy, 54); }, col, { box: B(-56, -56, 56, 56), seed: seedBase + 30 });
        paint(ctx, function (q) { pPoly(q, [[0, -52], [12, -78], [-12, -74]]); }, shade(col, -0.1), { box: B(0, -72, 14, 22), seed: seedBase + 31, lw: 2.2 });
      }

      // 眼睛 / 脸颊 / 嘴
      var eyeY = k === "bear" || k === "fox" ? -8 : k === "penguin" ? -6 : -10;
      var eyeX = k === "frog" ? 34 : 24;
      var eyeR = k === "frog" ? 10 : 8.5;
      if (k === "frog") { eyeY = -48; }
      if (k === "octopus") { eyeY = -12; eyeX = 30; eyeR = 10; }
      if (pose.eye < 0.4) {
        strokeLine(ctx, -eyeX - 9, eyeY, -eyeX + 9, eyeY + 2, INK, 4);
        strokeLine(ctx, eyeX - 9, eyeY + 2, eyeX + 9, eyeY, INK, 4);
      } else {
        [-1, 1].forEach(function (side) {
          paint(ctx, function (q) { pCircle(q, side * eyeX, eyeY, eyeR); }, "#2c2320", { box: [side * eyeX - eyeR, eyeY - eyeR, eyeR * 2, eyeR * 2], seed: seedBase + 40 + side, lw: 1.6, shadow: false, stroke: false });
          ctx.fillStyle = "rgba(255,255,255,0.9)";
          ctx.beginPath(); ctx.arc(side * eyeX + 3, eyeY - 3.4, 2.6, 0, TAU); ctx.fill();
        });
      }
      // 腮红
      ctx.save();
      ctx.globalAlpha = 0.5;
      ctx.fillStyle = "#ef8e86";
      ctx.beginPath(); ctx.ellipse(-40, eyeY + 18, 12, 7, 0, 0, TAU); ctx.fill();
      ctx.beginPath(); ctx.ellipse(40, eyeY + 18, 12, 7, 0, 0, TAU); ctx.fill();
      ctx.restore();
      // 嘴 / 喙
      if (k === "penguin" || k === "chick" || k === "bird") {
        paint(ctx, function (q) { pPoly(q, [[-14, eyeY + 14], [14, eyeY + 14], [0, eyeY + 30]]); }, "#e8943a", { box: [eyeY > -20 ? -16 : -16, eyeY + 10, 32, 24], seed: seedBase + 45, lw: 2.2 });
      } else if (k === "frog") {
        strokeLine(ctx, -26, 16, 26, 16, INK, 3.4);
        strokeLine(ctx, -26, 16, -34, 8, INK, 3);
        strokeLine(ctx, 26, 16, 34, 8, INK, 3);
      } else {
        var mOpen = pose.mouth > 0.5 ? 1 : 0;
        if (pose.mouth === 0 && k !== "bear" && k !== "fox") {
          ctx.strokeStyle = INK; ctx.lineWidth = 3.2 * 1; ctx.lineCap = "round";
          ctx.beginPath(); ctx.arc(0, 16, 12, 0.2, Math.PI - 0.2); ctx.stroke();
        } else {
          paint(ctx, function (q) { pEllipse(q, 0, 22, mOpen ? 13 : 10, mOpen ? 10 : 7); }, "#7a3a34", { box: [-14, 14, 28, 20], seed: seedBase + 46, lw: 2, shadow: false });
        }
      }
      // 眼泪（sad）
      if (pose.tear > 0.1) {
        ctx.save(); ctx.globalAlpha = 0.75 * pose.tear;
        ctx.fillStyle = "#8fc7ea";
        ctx.beginPath(); ctx.ellipse(-eyeX - 12, eyeY + 18 + (1 - pose.tear) * 8, 5, 9, 0, 0, TAU); ctx.fill();
        ctx.restore();
      }
      // 配饰：围巾 / 蝴蝶结 / 帽子
      if (k === "penguin") {
        paint(ctx, function (q) { pRoundRect(q, -40, 38, 80, 16, 8); }, "#c9563a", { box: [-42, 36, 84, 20], seed: seedBase + 47, lw: 2.4 });
      } else if (k === "cat" || k === "rabbit") {
        paint(ctx, function (q) { pCircle(q, 0, 42, 10); }, PAL.accent, { box: [-12, 30, 24, 24], seed: seedBase + 47, lw: 2.4 });
      } else if (k === "bear" || k === "fox") {
        // 小圆耳内耳
        paint(ctx, function (q) { pCircle(q, -40, -48, 9); }, shade(col, 0.4), { box: B(-40, -48, 10, 10), seed: seedBase + 48, lw: 1.6, shadow: false });
        paint(ctx, function (q) { pCircle(q, 40, -48, 9); }, shade(col, 0.4), { box: B(40, -48, 10, 10), seed: seedBase + 49, lw: 1.6, shadow: false });
      } else if (k === "kid") {
        paint(ctx, function (q) { pRoundRect(q, -58, -74, 116, 24, 12); }, PAL.accent, { box: [-60, -76, 120, 28], seed: seedBase + 47, lw: 2.4 });
      } else if (k === "octopus" || k === "chick" || k === "dino") {
        paint(ctx, function (q) { pHeart(q, 0, 44, 13); }, PAL.accent, { box: [-16, 30, 32, 26], seed: seedBase + 47, lw: 2.2 });
      }
      ctx.restore(); // head

      // 开心的星星 / 睡觉的 zzz
      if (pose.sparkle > 0.05) {
        ctx.save(); ctx.globalAlpha = pose.sparkle;
        for (var s = 0; s < 3; s++) {
          var a = -2.4 + s * 0.9, d = 150 + s * 26;
          paint(ctx, function (q) { pStar(q, Math.cos(a) * d, -170 + Math.sin(a) * d, 18, 8, 4); }, PAL.accent2, { box: [Math.cos(a) * d - 20, -170 + Math.sin(a) * d - 20, 40, 40], seed: seedBase + 60 + s, lw: 2 });
        }
        ctx.restore();
      }
      if (pose.zzz) {
        ctx.save();
        ctx.font = "700 44px Georgia, serif";
        ctx.fillStyle = rgba(PAL.light, 0.9);
        var zt = (env.clock * 0.8) % 1;
        ctx.globalAlpha = 0.8 * (1 - zt);
        ctx.fillText("z", 76 + zt * 30, -220 - zt * 60);
        ctx.globalAlpha = 0.5 * (1 - zt);
        ctx.fillText("z", 104 + zt * 34, -260 - zt * 60);
        ctx.restore();
      }
      ctx.restore();
    }

    // ---------- 字幕 / 标题 ----------
    function drawLabel(ctx, text, cx, cy, opt) {
      opt = opt || {};
      var fs = Math.round(26 * unit);
      ctx.save();
      ctx.font = "700 " + fs + "px \"PingFang SC\", \"Hiragino Sans GB\", \"Microsoft YaHei\", \"Noto Sans CJK SC\", sans-serif";
      ctx.textBaseline = "middle";
      var maxW = W * 0.8;
      var lines = wrapText(ctx, text, maxW);
      var lh = fs * 1.4;
      var tw = 0;
      for (var i = 0; i < lines.length; i++) tw = Math.max(tw, ctx.measureText(lines[i]).width);
      var padX = fs * 0.9, padY = fs * 0.52;
      var bw = tw + padX * 2, bh = lines.length * lh + padY * 2 - (lh - fs);
      var x = opt.align === "left" ? cx : cx - bw / 2;
      var y = cy - bh / 2;
      ctx.fillStyle = "rgba(30,16,6,0.26)";
      roundRectCtx(ctx, x + 4, y + 5, bw, bh, 14); ctx.fill();
      ctx.fillStyle = opt.bg || "rgba(250,243,226,0.95)";
      roundRectCtx(ctx, x, y, bw, bh, 14); ctx.fill();
      ctx.strokeStyle = rgba(PAL.dark, 0.5);
      ctx.lineWidth = 2.4;
      roundRectCtx(ctx, x, y, bw, bh, 14); ctx.stroke();
      ctx.fillStyle = opt.color || PAL.dark;
      ctx.textAlign = "center";
      for (var l = 0; l < lines.length; l++) {
        ctx.fillText(lines[l], x + bw / 2, y + padY + lh * l + fs * 0.52);
      }
      ctx.restore();
    }
    function roundRectCtx(ctx, x, y, w, h, r) {
      r = Math.min(r, w / 2, h / 2);
      ctx.beginPath();
      ctx.moveTo(x + r, y);
      ctx.lineTo(x + w - r, y); ctx.quadraticCurveTo(x + w, y, x + w, y + r);
      ctx.lineTo(x + w, y + h - r); ctx.quadraticCurveTo(x + w, y + h, x + w - r, y + h);
      ctx.lineTo(x + r, y + h); ctx.quadraticCurveTo(x, y + h, x, y + h - r);
      ctx.lineTo(x, y + r); ctx.quadraticCurveTo(x, y, x + r, y);
      ctx.closePath();
    }
    function wrapText(ctx, text, maxW) {
      var out = [];
      var paras = String(text).split(/\n+/);
      for (var p = 0; p < paras.length; p++) {
        var line = "";
        var chars = Array.from(paras[p]);
        for (var i = 0; i < chars.length; i++) {
          var test = line + chars[i];
          if (ctx.measureText(test).width > maxW && line) { out.push(line); line = chars[i]; }
          else line = test;
        }
        if (line) out.push(line);
      }
      return out.slice(0, 3);
    }

    // ---------- 逐帧渲染 ----------
    var lastKey = "";
    var frameCanvas = null;
    var snowSeed = rngFrom(seed ^ 0x5a0a);

    function renderStep(t) {
      var canvas = document.getElementById("stage");
      if (!canvas) return;
      var ctx = canvas.getContext("2d");
      var stepIdx = Math.floor(t / STEP + 1e-6);
      var stT = stepIdx * STEP;
      var key = W + "x" + H + ":" + stepIdx;
      if (key === lastKey) return;
      lastKey = key;

      // 相机（定格步进：轻微推近 + 横移）
      var cp = clamp(stT / duration, 0, 1);
      var zoom = lerp(cameraCfg.zoomFrom, cameraCfg.zoomTo, smooth(0, 1, cp));
      var driftX = Math.sin(cp * Math.PI * 2) * cameraCfg.drift * W;
      var driftY = (1 - Math.cos(cp * Math.PI * 2)) * cameraCfg.drift * 0.4 * H;

      // 背景（不带缩放，随相机轻微平移）
      ctx.save();
      ctx.fillStyle = "#000"; ctx.fillRect(0, 0, W, H);
      ctx.translate(-driftX * 0.4, -driftY * 0.4);
      var bg = getBackdrop(backdropKind) || null;
      ctx.drawImage(bg, 0, 0, W, H);
      ctx.restore();

      // 环境光晕
      var env = { clock: stT, stepIdx: stepIdx, skyCut: backdropKind === "night" || backdropKind === "space" ? "#1a2148" : "#2b3560" };

      // 世界层（相机变换）
      ctx.save();
      ctx.translate(W / 2 + driftX, H / 2 + driftY);
      ctx.scale(zoom, zoom);
      ctx.translate(-W / 2, -H / 2);
      // 道具 & 角色按 y 排序（远的先画）
      var layer = [];
      for (var i = 0; i < props.length; i++) layer.push({ y: props[i].y, kind: "prop", ref: props[i] });
      for (var j = 0; j < actors.length; j++) layer.push({ y: actors[j].y, kind: "actor", ref: actors[j] });
      layer.sort(function (a, b) { return a.y - b.y; });
      for (var k = 0; k < layer.length; k++) {
        if (layer[k].kind === "prop") drawProp(ctx, layer[k].ref, env);
        else {
          var a = layer[k].ref;
          var pose = actorPose(a, stT, stepIdx);
          drawActor(ctx, a, pose, env);
        }
      }
      // 下雪 / 闪光粒子（snow 背景）
      if (backdropKind === "snow") {
        ctx.save();
        for (var s = 0; s < 26; s++) {
          var sx0 = hashNoise(s * 7.7) * W, sy0 = hashNoise(s * 3.3) * H;
          var sy = (sy0 + stT * (40 + hashNoise(s * 5.1) * 50) * unit) % H;
          var sx = (sx0 + Math.sin(stT * 1.2 + s) * 26 * unit + W) % W;
          ctx.globalAlpha = 0.75;
          ctx.fillStyle = "#ffffff";
          ctx.beginPath(); ctx.arc(sx, sy, (2 + hashNoise(s * 9.2) * 3.4) * unit, 0, TAU); ctx.fill();
        }
        ctx.restore();
      }
      ctx.restore();

      // 暗角（手作摄影棚质感）
      var vg = ctx.createRadialGradient(W / 2, H * 0.46, Math.min(W, H) * 0.34, W / 2, H * 0.5, Math.max(W, H) * 0.76);
      vg.addColorStop(0, "rgba(0,0,0,0)");
      vg.addColorStop(1, "rgba(20,12,6,0.34)");
      ctx.fillStyle = vg; ctx.fillRect(0, 0, W, H);

      // 标题 / 字幕（成片用 stT 淡入淡出）
      if (showTitle) {
        var ta = smooth(0.15, 0.45, stT) * (1 - smooth(1.9, 2.35, stT));
        if (ta > 0.01) {
          ctx.save(); ctx.globalAlpha = ta;
          drawLabel(ctx, String(specIn.title).trim().slice(0, 30), 26, H * 0.1, { align: "left" });
          ctx.restore();
        }
      }
      for (var c = 0; c < captions.length; c++) {
        var cap = captions[c];
        var ca = smooth(cap.t, cap.t + 0.3, stT) * (1 - smooth(cap.until - 0.3, cap.until, stT));
        if (ca <= 0.01) continue;
        ctx.save(); ctx.globalAlpha = ca;
        drawLabel(ctx, cap.text, W / 2, H * 0.885, {});
        ctx.restore();
      }
    }

    function renderFrame(t) {
      // 定格：把时间量化到 12 步/秒
      renderStep(t);
    }

    return window.ForgeAnim.define({
      width: W,
      height: H,
      fps: fps,
      duration: duration,
      title: String(specIn.title || "").slice(0, 60),
      style: "craft",
      renderFrame: renderFrame,
    });
  }

  window.ForgeCraft = {
    version: "1.0.0",
    define: define,
    materials: MATERIAL_KEYS,
    materialLabels: MATERIAL_LABELS,
    palettes: Object.keys(PALETTES),
    backdrops: ["room", "kitchen", "sky", "sea", "forest", "field", "snow", "night", "space", "stage", "street"],
    actors: ["penguin", "bear", "rabbit", "cat", "chick", "dino", "frog", "fox", "kid", "octopus", "bird"],
    actions: ["popIn", "jump", "hop", "wave", "nod", "wobble", "spin", "shake", "happy", "sad", "sleep", "walkTo", "look"],
    propsList: ["sun", "moon", "cloud", "star", "sparkle", "heart", "flower", "tree", "hill", "ball", "pan", "pot", "egg", "house", "boat", "snowpile", "candle", "cake"],
  };
  // 别名：允许 scene.js 写 ForgeCraft.define(...) 或 Craft.define(...)
  window.Craft = window.ForgeCraft;
})();
