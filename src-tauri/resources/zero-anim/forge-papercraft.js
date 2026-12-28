/* Forge 零生图动画 · 立体纸雕引擎（forge-papercraft.js）
 * 纯 Canvas 2D 伪 3D 纸雕小世界：地面透视、纸片弹出（pop-up）、角色沿小路行走、镜头跟随、
 * 白天 / 黄昏 / 月夜实时切换、可互动探索（方向键走路 / 空格或点击切昼夜）。
 * 无任何生图 / 外部资源 / 网络请求：所有图形、纸纹、光影都是代码实时绘制。
 *
 * 用法（scene.js）：
 *   ForgePaper.define({
 *     title: "小狐狸的秋日归途",
 *     width: 1280, height: 720, fps: 24, duration: 10,
 *     palette: "autumn",                       // autumn | spring | summer | winter | night
 *     paletteOverrides: { ... }                // 可选：覆盖任意色板字段
 *     hero: { kind: "fox", start: 0.03, end: 0.93, scale: 1, color: "" },
 *     timeline: [{ t: 0, time: "day" }, { t: 6, time: "dusk" }, { t: 8, time: "night" }],
 *     weather: "auto",                         // auto | leaves | petals | snow | pollen | glow | none
 *     river: true | false | { side, offset, width },
 *     roads: true | false,
 *     fields: [{ z: 0.4, side: "right", offset: 250, w: 230, h: 170, color: "#e0c069", rows: true }],
 *     props: [
 *       { type: "house", z: 0.3, side: "right", offset: 130, size: 1.1, roof: "red" },
 *       { type: "tree", z: 0.2, side: "left", offset: 85, kind: "autumn", size: 1.2 },
 *       { type: "pine", z: 0.25, side: "left", offset: 120, size: 1 },
 *       { type: "lamp", z: 0.35, side: "right", offset: 46 },
 *       { type: "windmill", z: 0.6, side: "right", offset: 170 },
 *       { type: "bridge", z: 0.45, side: "left", offset: 210 },
 *       { type: "boat", z: 0.5, side: "left", offset: 210 },
 *       { type: "fence", z: 0.32, side: "right", offset: 58 },
 *       { type: "campfire", z: 0.7, side: "right", offset: 70 },
 *       { type: "animal", kind: "deer", z: 0.6, side: "left", offset: 130 } ...
 *     ],
 *     captions: [{ t: 0.8, until: 3.2, text: "秋天的森林" }],
 *   });
 */
(function () {
  "use strict";
  if (window.__FORGE_PAPER__) return;
  window.__FORGE_PAPER__ = "1.0.0";

  var TAU = Math.PI * 2;
  var ROUTE_LEN = 2400;
  var POP_LEAD = 230;   // 角色走到物件前多少世界单位开始翻起
  var POP_DIST = 110;   // 翻起过程占多少世界单位
  var HORIZON_K = 0.30;

  // ---------- 基础数学 / 颜色 ----------
  function clamp(v, a, b) { return Math.max(a, Math.min(b, v)); }
  function lerp(a, b, t) { return a + (b - a) * t; }
  function smooth(a, b, x) { var t = clamp((x - a) / (b - a || 1e-6), 0, 1); return t * t * (3 - 2 * t); }
  function easeOutBack(t) { var c1 = 1.35, c3 = c1 + 1; var p = t - 1; return 1 + c3 * p * p * p + c1 * p * p; }
  function rngFrom(seed) {
    var a = (seed >>> 0) || 0x9e3779b9;
    return function () {
      a |= 0; a = (a + 0x6d2b79f5) | 0;
      var t = Math.imul(a ^ (a >>> 15), 1 | a);
      t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
      return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
  }
  function pick(arr, rng) { return arr[Math.floor(rng() * arr.length) % arr.length]; }
  function hexToRgb(hex) {
    var h = String(hex || "#000000").replace("#", "");
    if (h.length === 3) h = h[0] + h[0] + h[1] + h[1] + h[2] + h[2];
    var n = parseInt(h, 16);
    if (!isFinite(n)) return { r: 0, g: 0, b: 0 };
    return { r: (n >> 16) & 255, g: (n >> 8) & 255, b: n & 255 };
  }
  function rgbToHex(r, g, b) {
    function h(v) { var s = Math.round(clamp(v, 0, 255)).toString(16); return s.length < 2 ? "0" + s : s; }
    return "#" + h(r) + h(g) + h(b);
  }
  function mix(c1, c2, t) {
    var a = hexToRgb(c1), b = hexToRgb(c2);
    return rgbToHex(lerp(a.r, b.r, t), lerp(a.g, b.g, t), lerp(a.b, b.b, t));
  }
  function shade(c, amt) { return amt >= 0 ? mix(c, "#ffffff", amt) : mix(c, "#1b120b", -amt); }
  function rgba(c, alpha) {
    var a = hexToRgb(c);
    return "rgba(" + a.r + "," + a.g + "," + a.b + "," + alpha + ")";
  }
  function mix3(cd, ck, cn, w) {
    // w = {day,dusk,night}
    var base = mix(cd, ck, clamp(w.dusk + w.night * 0.4, 0, 1));
    return mix(base, cn, clamp(w.night, 0, 1));
  }

  // ---------- 纸雕色板 ----------
  var PALETTES = {
    autumn: {
      label: "秋日",
      skyDay: ["#8fc3d8", "#e6e0c4", "#f5d8a3"],
      skyDusk: ["#5f5b8f", "#dd8260", "#f8c384"],
      skyNight: ["#0d1633", "#23345e", "#47598a"],
      ground: "#c29e63", groundNear: "#8a6a3e",
      foliage: ["#d9772a", "#c94a2b", "#e6a83a", "#7d8a3c", "#b74a2f", "#e08a3a"],
      pine: ["#4f7d4a", "#3d6a45", "#6b9350"],
      trunk: "#6b4a33",
      roofs: ["#b94f36", "#cf6a39", "#9a4530", "#c47a3c"],
      walls: ["#f1e2c2", "#e8d3ac", "#f4e9d2"],
      water: "#4f9c9e", waterLight: "#8ed0c2",
      road: "#e6d1a2",
      ridge: ["#b3855a", "#8d6747"],
      snow: false,
      particles: ["#d9822b", "#c2532a", "#e5ac3b", "#a94a2b"],
    },
    spring: {
      label: "春日",
      skyDay: ["#a9d7e8", "#e9f0dd", "#f9e6cf"],
      skyDusk: ["#7166a6", "#e98f86", "#fbd0a3"],
      skyNight: ["#0f1838", "#2a3a69", "#52609a"],
      ground: "#a3c177", groundNear: "#6f8f4f",
      foliage: ["#7fb069", "#e7a6b8", "#f3c9d4", "#97c77b", "#5f9c62"],
      pine: ["#4d7f63", "#3b6b52", "#6a9a74"],
      trunk: "#7a5a3f",
      roofs: ["#d9775d", "#8b70c4", "#c7624b", "#e0a85a"],
      walls: ["#f6efe0", "#f0e1cf", "#f9f3e6"],
      water: "#63b3cc", waterLight: "#a7dcec",
      road: "#ead9b8",
      ridge: ["#94b37f", "#6f9361"],
      snow: false,
      particles: ["#f3c9d4", "#f6dfe5", "#e7a6b8", "#fff3f0"],
    },
    summer: {
      label: "夏日",
      skyDay: ["#8fc9e6", "#d9edf0", "#f6ecd0"],
      skyDusk: ["#5b5f9c", "#e5825e", "#f9c98d"],
      skyNight: ["#0c1734", "#223663", "#40558a"],
      ground: "#97bc68", groundNear: "#678f4b",
      foliage: ["#5f9c4f", "#7fb35a", "#3e7e55", "#a4c864", "#d6c261"],
      pine: ["#3e7d4f", "#2f6744", "#538c5b"],
      trunk: "#6d5138",
      roofs: ["#c45a3d", "#b6743c", "#8d6d9e", "#c9853f"],
      walls: ["#f4ead2", "#eadbc0", "#f6efe0"],
      water: "#46a3b8", waterLight: "#8ed8dd",
      road: "#e7d5ad",
      ridge: ["#84a874", "#5f8760"],
      snow: false,
      particles: ["#f2e7a8", "#ffffff", "#b9dc8d", "#e8d57a"],
    },
    winter: {
      label: "冬日",
      skyDay: ["#a9c9dc", "#dfe7ee", "#f3ece2"],
      skyDusk: ["#5c6193", "#d5979b", "#f3c9a8"],
      skyNight: ["#0b1733", "#1f3560", "#3f5587"],
      ground: "#e3ecef", groundNear: "#adc1cd",
      foliage: ["#7f9a8c", "#a9c0bd", "#6d8984", "#c9d7d4"],
      pine: ["#4f7d76", "#3c6a66", "#6a948c"],
      trunk: "#6d5340",
      roofs: ["#b34b3a", "#7c8fb0", "#a44b3c", "#8b6f9f"],
      walls: ["#f6f2e8", "#e7e3d8", "#fbf7ee"],
      water: "#8dc0d6", waterLight: "#c6e4ef",
      road: "#eef1f0",
      ridge: ["#b7c7d2", "#93a8b8"],
      snow: true,
      particles: ["#ffffff", "#f2f7fb", "#e3eef5"],
    },
    night: {
      label: "月夜",
      skyDay: ["#25325f", "#4b6091", "#8792b8"],
      skyDusk: ["#3a2f63", "#9c5a72", "#e39a7c"],
      skyNight: ["#0a122b", "#1c2c55", "#3d4f80"],
      ground: "#56647a", groundNear: "#34405a",
      foliage: ["#3f6b72", "#57648e", "#7a6c9a", "#4d7a6b"],
      pine: ["#2d5560", "#244652", "#3e6b70"],
      trunk: "#3f3a44",
      roofs: ["#7c4a5c", "#6a5a8c", "#8a4c3d"],
      walls: ["#c9c3c4", "#b3b0bd", "#d6cfcc"],
      water: "#3d6a8e", waterLight: "#7ba6c4",
      road: "#9aa4b5",
      ridge: ["#49587c", "#33446a"],
      snow: false,
      particles: ["#ffe9a8", "#d8e4ff", "#fff4c8"],
    },
  };

  var TIME_KEYS = ["day", "dusk", "night"];
  var TIME_WEIGHT = {
    day: { day: 1, dusk: 0, night: 0 },
    dusk: { day: 0, dusk: 1, night: 0 },
    night: { day: 0, dusk: 0, night: 1 },
  };

  // ---------- 路径与几何辅助 ----------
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
  function pBlob(p, cx, cy, rx, ry, seed, wob) {
    var rng = rngFrom(seed || 7);
    var n = 10;
    var pts = [];
    for (var i = 0; i < n; i++) {
      var a = (i / n) * TAU;
      var k = 1 + (rng() - 0.5) * (wob === undefined ? 0.22 : wob);
      pts.push([cx + Math.cos(a) * rx * k, cy + Math.sin(a) * ry * k]);
    }
    p.moveTo((pts[0][0] + pts[n - 1][0]) / 2, (pts[0][1] + pts[n - 1][1]) / 2);
    for (var j = 0; j < n; j++) {
      var cur = pts[j], nxt = pts[(j + 1) % n];
      p.quadraticCurveTo(cur[0], cur[1], (cur[0] + nxt[0]) / 2, (cur[1] + nxt[1]) / 2);
    }
    p.closePath();
  }

  // ---------- 引擎主入口 ----------
  function define(specIn) {
    if (!window.ForgeAnim || typeof window.ForgeAnim.define !== "function") {
      throw new Error("找不到 ForgeAnim 运行时：请确认 index.html 先加载 forge-anim-runtime.js");
    }
    var input = specIn && typeof specIn === "object" ? specIn : {};
    var W = Math.round(Number(input.width) || 1280) - (Math.round(Number(input.width) || 1280) % 2);
    var H = Math.round(Number(input.height) || 720) - (Math.round(Number(input.height) || 720) % 2);
    if (W < 320) W = 320;
    if (H < 320) H = 320;
    W = Math.min(W, 1920); H = Math.min(H, 1920);
    var duration = clamp(Number(input.duration) || 10, 1, 60);
    var fps = clamp(Math.round(Number(input.fps) || 24), 12, 60);
    var seed = Math.round(Number(input.seed) || 20261228) >>> 0;
    var rng = rngFrom(seed);
    var paletteKey = PALETTES[input.palette] ? input.palette : "autumn";
    var P = Object.assign({}, PALETTES[paletteKey], input.paletteOverrides || {});
    var latK = clamp((W / H) / (16 / 9), 0.4, 1.3);
    var HORIZON = H * HORIZON_K;
    var focal = H * 1.08;
    var camH = 250;

    // 小路（世界坐标 x 随 z 摆动）
    var ph1 = rng() * TAU, ph2 = rng() * TAU;
    var pathAmp = 82 * latK;
    function pathXw(z) {
      return pathAmp * (0.64 * Math.sin(z * 0.0019 + ph1) + 0.36 * Math.sin(z * 0.0043 + ph2));
    }

    // ---------- 纸纹颗粒 ----------
    var grainTile = (function () {
      var c = document.createElement("canvas");
      c.width = 160; c.height = 160;
      var g = c.getContext("2d");
      var r = rngFrom(seed ^ 0x51ed270b);
      for (var i = 0; i < 2200; i++) {
        var x = r() * 160, y = r() * 160;
        var light = r() > 0.52;
        g.fillStyle = light ? "rgba(255,255,255," + (0.05 + r() * 0.12) + ")" : "rgba(40,24,10," + (0.04 + r() * 0.10) + ")";
        g.fillRect(x, y, 1 + r() * 1.6, 1 + r() * 1.2);
      }
      for (var j = 0; j < 46; j++) {
        g.strokeStyle = "rgba(60,40,20," + (0.04 + r() * 0.05) + ")";
        g.lineWidth = 0.7;
        g.beginPath();
        var sx = r() * 160, sy = r() * 160;
        g.moveTo(sx, sy);
        g.quadraticCurveTo(sx + (r() - 0.5) * 20, sy + (r() - 0.5) * 10, sx + (r() - 0.5) * 34, sy + (r() - 0.5) * 16);
        g.stroke();
      }
      return c;
    })();
    var grainCache = [];
    function grainPat(ctx) {
      for (var i = 0; i < grainCache.length; i++) if (grainCache[i].ctx === ctx) return grainCache[i].pat;
      var pat = ctx.createPattern(grainTile, "repeat");
      grainCache.push({ ctx: ctx, pat: pat });
      return pat;
    }
    function grainOver(ctx, x, y, w, h, alpha) {
      ctx.save();
      ctx.globalAlpha = alpha === undefined ? 0.55 : alpha;
      ctx.fillStyle = grainPat(ctx);
      ctx.fillRect(x, y, w, h);
      ctx.restore();
    }

    // ---------- 纸片裁剪绘制（sprite 内部，单位 = 世界单位） ----------
    function cutShape(g, pathFn, color, opt) {
      opt = opt || {};
      g.save();
      if (opt.shadow !== false) {
        g.save();
        g.translate(opt.sx === undefined ? 0 : opt.sx, opt.sy === undefined ? 2.4 : opt.sy);
        g.beginPath(); pathFn(g);
        g.fillStyle = opt.shadowColor || "rgba(40,22,8,0.22)";
        g.fill();
        g.restore();
      }
      g.beginPath(); pathFn(g);
      g.fillStyle = color; g.fill();
      if (opt.grad !== false) {
        g.save(); g.clip();
        var gx0 = opt.gx0 === undefined ? 0 : opt.gx0, gy0 = opt.gy0 === undefined ? 0 : opt.gy0;
        var gx1 = opt.gx1 === undefined ? 0 : opt.gx1, gy1 = opt.gy1 === undefined ? 140 : opt.gy1;
        var gr = g.createLinearGradient(gx0, gy0, gx1, gy1);
        gr.addColorStop(0, "rgba(255,255,255,0.18)");
        gr.addColorStop(0.5, "rgba(255,255,255,0)");
        gr.addColorStop(1, "rgba(20,10,4,0.16)");
        g.fillStyle = gr;
        g.fillRect(-40, -60, g.canvas.width + 160, g.canvas.height + 200);
        g.restore();
      }
      if (opt.stroke !== false) {
        g.beginPath(); pathFn(g);
        g.strokeStyle = opt.edge || shade(color, -0.26);
        g.lineWidth = opt.lw === undefined ? 2.2 : opt.lw;
        g.lineJoin = "round"; g.lineCap = "round";
        g.stroke();
      }
      g.restore();
    }
    function lineStroke(g, pathFn, color, lw) {
      g.save();
      g.beginPath(); pathFn(g);
      g.strokeStyle = color; g.lineWidth = lw || 1.6; g.lineCap = "round"; g.lineJoin = "round";
      g.stroke();
      g.restore();
    }

    // ---------- Sprite 缓存 ----------
    var spriteCache = {};
    function sprite(type, variant, opts) {
      opts = opts || {};
      var def = SPRITES[type];
      if (!def) return null;
      var v = ((variant | 0) % 997 + 997) % 997;
      var key = type + ":" + variant + ":" + paletteKey + ":" + (opts.keyExtra || "");
      if (spriteCache[key]) return spriteCache[key];
      var r = rngFrom((seed ^ (variant * 7919) ^ hashStr(type)) >>> 0);
      var dims = typeof def.size === "function" ? def.size(r) : def.size;
      var ww = dims[0], wh = dims[1];
      var pxPerUnit = 2;
      var c = document.createElement("canvas");
      c.width = Math.max(4, Math.ceil(ww * pxPerUnit));
      c.height = Math.max(4, Math.ceil(wh * pxPerUnit));
      var g = c.getContext("2d");
      var glows = [];
      var ctxObj = {
        w: ww, h: wh, rng: r, P: P, paletteKey: paletteKey,
        glow: function (x, y, rad) { glows.push({ x: x, y: y, r: rad }); },
        cut: cutShape, line: lineStroke,
      };
      g.save();
      g.scale(c.width / ww, c.height / wh);
      try {
        def.draw(g, ww, wh, ctxObj, opts);
      } catch (e) {
        // 单个道具画坏不影响整幅画面：画一个占位纸片并记录错误
        cutShape(g, function (p) { pRoundRect(p, ww * 0.2, wh * 0.2, ww * 0.6, wh * 0.75, 6); }, "#c9a06a");
      }
      g.restore();
      // 纸纹质感（只落在已有像素上）
      g.save();
      g.globalCompositeOperation = "source-atop";
      g.globalAlpha = 0.5;
      g.fillStyle = g.createPattern(grainTile, "repeat");
      g.fillRect(0, 0, c.width, c.height);
      // 顶部纸张高光 + 底部轻微压暗
      var lg = g.createLinearGradient(0, 0, 0, c.height);
      lg.addColorStop(0, "rgba(255,255,255,0.10)");
      lg.addColorStop(0.5, "rgba(255,255,255,0)");
      lg.addColorStop(1, "rgba(30,16,6,0.10)");
      g.globalAlpha = 1;
      g.fillStyle = lg;
      g.fillRect(0, 0, c.width, c.height);
      g.restore();
      var spr = { canvas: c, ww: ww, wh: wh, glows: glows };
      spriteCache[key] = spr;
      return spr;
    }
    function hashStr(s) {
      var h = 2166136261;
      for (var i = 0; i < s.length; i++) { h ^= s.charCodeAt(i); h = Math.imul(h, 16777619); }
      return h >>> 0;
    }

    // ---------- 道具绘制定义（单位：世界单位；锚点：底部中心 (w/2, h)） ----------
    var WOOD = ["#7a5a3f", "#8b6848", "#6a4b35"];
    var STONE = ["#9a9389", "#8a8379", "#a8a095"];

    function drawRoundTree(g, w, h, o) {
      var P = o.P, r = o.rng;
      var trunk = o.trunk || P.trunk;
      // 树干
      cutShape(g, function (p) { pRoundRect(p, w * 0.44, h * 0.55, w * 0.12, h * 0.46, 4); }, trunk);
      cutShape(g, function (p) { pRoundRect(p, w * 0.24, h * 0.62, w * 0.14, h * 0.07, 3); }, trunk);
      // 三层树冠
      var baseCol = pick(P.foliage, r);
      var layers = [
        { s: 1.0, col: shade(baseCol, -0.26), dy: 0 },
        { s: 0.78, col: shade(baseCol, -0.05), dy: -h * 0.045 },
        { s: 0.54, col: mix(baseCol, "#ffe08a", 0.24), dy: -h * 0.095 },
      ];
      var cx = w * 0.5;
      for (var li = 0; li < layers.length; li++) {
        var L = layers[li];
        var rx = w * 0.40 * L.s, ry = h * 0.27 * L.s;
        var cy = h * 0.34 + L.dy;
        var pts = [[0, 0, 1.08], [-0.72, 0.12, 0.74], [0.72, 0.1, 0.78], [-0.36, -0.52, 0.72], [0.4, -0.5, 0.7], [0, 0.56, 0.7], [-0.66, -0.36, 0.56], [0.68, -0.34, 0.58]];
        for (var i = 0; i < pts.length; i++) {
          (function (pt, idx) {
            var px = cx + pt[0] * rx, py = cy + pt[1] * ry;
            var pr = rx * pt[2] * (0.94 + r() * 0.12);
            cutShape(g, function (p) { pCircle(p, px, py, pr); }, shade(L.col, (idx % 2 ? 0.05 : -0.04) * li * 0.4));
          })(pts[i], i);
        }
      }
      // 纸片叶团高光（更碎的纸屑层次）
      for (var d = 0; d < 7; d++) {
        var dx = cx + (r() - 0.5) * w * 0.62, dy = h * 0.34 + (r() - 0.5) * h * 0.36;
        var dr = 3 + r() * 5;
        cutShape(g, function (p) { pCircle(p, dx, dy, dr); }, shade(baseCol, r() > 0.5 ? 0.16 : -0.2), { shadow: false, grad: false, lw: 1 });
      }
      // 小果子 / 亮点
      if (r() > 0.45) {
        var fruit = o.paletteKey === "winter" ? "#f3f6f8" : (r() > 0.5 ? "#b23a2e" : "#f0c04a");
        for (var k = 0; k < 4; k++) {
          var fx = cx + (r() - 0.5) * w * 0.5, fy = h * 0.36 + (r() - 0.5) * h * 0.26;
          var fr = 2.2 + r() * 1.6;
          cutShape(g, function (p) { pCircle(p, fx, fy, fr); }, fruit, { shadow: false, grad: false, lw: 0.9 });
        }
      }
    }
    function pickFoliage(P, r) {
      var a = P.foliage.slice();
      var out = [];
      for (var i = 0; i < 3; i++) {
        var idx = Math.floor(r() * a.length);
        out.push(a.splice(idx, 1)[0] || "#8a9a4a");
      }
      return out;
    }

    function drawPine(g, w, h, o) {
      var P = o.P, r = o.rng;
      cutShape(g, function (p) { pRoundRect(p, w * 0.45, h * 0.76, w * 0.1, h * 0.25, 1.5); }, P.trunk || "#6b4a33");
      var cols = P.pine || ["#4f7d4a", "#3d6a45", "#6b9350"];
      var tiers = 4;
      for (var i = 0; i < tiers; i++) {
        var t = i / (tiers - 1);
        var topY = h * (0.02 + t * 0.48);
        var botY = topY + h * 0.30;
        var halfW = w * (0.18 + t * 0.32);
        var cx = w * 0.5;
        var col = shade(cols[i % cols.length], -0.06 + (1 - t) * 0.10);
        cutShape(g, function (p) {
          p.moveTo(cx, topY);
          p.quadraticCurveTo(cx + halfW * 0.5, topY + (botY - topY) * 0.45, cx + halfW, botY);
          // 锯齿下摆
          var teeth = 5;
          for (var k = teeth; k >= 0; k--) {
            var x = cx - halfW + (2 * halfW) * (k / teeth);
            var yy = botY + (k % 2 ? h * 0.028 : 0);
            p.lineTo(x, yy);
          }
          p.quadraticCurveTo(cx - halfW * 0.5, topY + (botY - topY) * 0.45, cx, topY);
          p.closePath();
        }, col);
        // 积雪 / 高光边
        if (P.snow && i > 0) {
          cutShape(g, function (p) {
            p.moveTo(cx, topY + 1);
            p.lineTo(cx + halfW * 0.42, topY + (botY - topY) * 0.5);
            p.lineTo(cx - halfW * 0.42, topY + (botY - topY) * 0.5);
            p.closePath();
          }, "#f4f8fb", { shadow: false, grad: false, lw: 1.2, edge: "#c9d8e3" });
        }
      }
    }

    function drawBush(g, w, h, o) {
      var P = o.P, r = o.rng;
      var cols = pickFoliage(P, r);
      var blobs = [[0.28, 0.62, 0.30], [0.68, 0.6, 0.32], [0.5, 0.42, 0.34], [0.3, 0.38, 0.22], [0.72, 0.4, 0.2]];
      for (var i = 0; i < blobs.length; i++) {
        var b = blobs[i];
        cutShape(g, function (p) { pCircle(p, w * b[0], h * b[1], w * b[2]); }, i < 2 ? shade(cols[0], -0.08) : shade(cols[1], i === 2 ? 0.04 : 0));
      }
      if (r() > 0.55) {
        for (var k = 0; k < 3; k++) {
          var fx = w * (0.25 + r() * 0.5), fy = h * (0.3 + r() * 0.3);
          cutShape(g, function (p) { pCircle(p, fx, fy, 2); }, r() > 0.5 ? "#f6e3a1" : "#f3a9b8", { shadow: false, grad: false, lw: 0.8 });
        }
      }
    }

    function drawHouse(g, w, h, o, opts) {
      var P = o.P, r = o.rng;
      var roofCol = pickRoof(o, opts), wallCol = pickWall(o, opts);
      var tall = opts.tall;
      //  chimney
      var chX = w * 0.69, chW = w * 0.095, chTop = h * 0.07, chBot = h * 0.40;
      cutShape(g, function (p) { pRoundRect(p, chX, chTop, chW, chBot - chTop, 2); }, mix(roofCol, "#5a3a32", 0.25));
      lineStroke(g, function (p) { p.moveTo(chX - 1, chTop + (chBot - chTop) * 0.3); p.lineTo(chX + chW + 1, chTop + (chBot - chTop) * 0.3); p.moveTo(chX - 1, chTop + (chBot - chTop) * 0.65); p.lineTo(chX + chW + 1, chTop + (chBot - chTop) * 0.65); }, "rgba(40,20,10,0.25)", 1.4);
      cutShape(g, function (p) { pRoundRect(p, chX - 3, chTop - 4, chW + 6, 6, 2); }, shade(roofCol, -0.15));
      // 墙体
      var wallX = w * 0.13, wallW = w * 0.74, wallY = h * 0.44, wallH = h * 0.56;
      cutShape(g, function (p) { pRoundRect(p, wallX, wallY, wallW, wallH, 3); }, wallCol, { gy1: h });
      // 木板横线
      for (var i = 1; i <= 3; i++) {
        var ly = wallY + wallH * (i / 4);
        lineStroke(g, function (p) { p.moveTo(wallX + 2, ly); p.lineTo(wallX + wallW - 2, ly); }, "rgba(90,60,30,0.16)", 1.2);
      }
      // 门窗
      var doorW = wallW * 0.18, doorH = wallH * 0.52, doorX = wallX + wallW * 0.16, doorY = wallY + wallH - doorH;
      cutShape(g, function (p) {
        p.moveTo(doorX, wallY + wallH);
        p.lineTo(doorX, doorY + doorW * 0.5);
        p.quadraticCurveTo(doorX, doorY, doorX + doorW * 0.5, doorY);
        p.quadraticCurveTo(doorX + doorW, doorY, doorX + doorW, doorY + doorW * 0.5);
        p.lineTo(doorX + doorW, wallY + wallH);
        p.closePath();
      }, pick(WOOD, r), { gy1: h });
      cutShape(g, function (p) { pCircle(p, doorX + doorW * 0.74, doorY + doorH * 0.55, 1.7); }, "#f0c25a", { shadow: false, grad: false, lw: 0.8 });
      // 窗户（2 个，记录夜晚发光点）
      var winW = wallW * 0.19, winH = wallH * 0.30, winY = wallY + wallH * 0.2;
      var winXs = [wallX + wallW * 0.42, wallX + wallW * 0.70];
      for (var wi = 0; wi < winXs.length; wi++) {
        var wx = winXs[wi];
        cutShape(g, function (p) { pRoundRect(p, wx - 2, winY - 2, winW + 4, winH + 4, 3); }, shade(wallCol, -0.22), { shadow: false, grad: false, lw: 1.4 });
        cutShape(g, function (p) { pRoundRect(p, wx, winY, winW, winH, 2); }, "#f7e5ad", { shadow: false, grad: false, lw: 1.2, edge: "#b98f4c" });
        lineStroke(g, function (p) {
          p.moveTo(wx + winW / 2, winY); p.lineTo(wx + winW / 2, winY + winH);
          p.moveTo(wx, winY + winH / 2); p.lineTo(wx + winW, winY + winH / 2);
        }, "#a87c44", 1.3);
        o.glow(wx + winW / 2, winY + winH / 2, winW * 0.9);
      }
      // 屋顶（人字山墙 + 瓦片扇贝）
      var roofTop = h * 0.10, roofBase = h * 0.455, eaveX0 = w * 0.04, eaveX1 = w * 0.96, peakX = w * 0.5;
      cutShape(g, function (p) {
        p.moveTo(eaveX0, roofBase + h * 0.03);
        p.quadraticCurveTo(w * 0.2, roofBase - h * 0.14, peakX, roofTop);
        p.quadraticCurveTo(w * 0.8, roofBase - h * 0.14, eaveX1, roofBase + h * 0.03);
        p.lineTo(eaveX1 - w * 0.03, roofBase + h * 0.055);
        p.lineTo(eaveX0 + w * 0.03, roofBase + h * 0.055);
        p.closePath();
      }, roofCol, { gy1: roofBase });
      // 瓦片弧线（3 行）
      g.save();
      g.beginPath();
      g.moveTo(eaveX0 + 3, roofBase);
      g.quadraticCurveTo(w * 0.2, roofBase - h * 0.13, peakX, roofTop + 3);
      g.quadraticCurveTo(w * 0.8, roofBase - h * 0.13, eaveX1 - 3, roofBase);
      g.closePath();
      g.clip();
      for (var row = 0; row < 4; row++) {
        var ry = roofTop + (roofBase - roofTop) * (0.24 + row * 0.2);
        var rr = w * 0.058;
        for (var cc = -1; cc < 11; cc++) {
          var cx2 = eaveX0 + cc * rr * 1.9 + (row % 2 ? rr * 0.95 : 0);
          g.beginPath();
          g.arc(cx2, ry, rr, 0, Math.PI);
          g.strokeStyle = "rgba(60,22,10,0.30)";
          g.lineWidth = 2;
          g.stroke();
          g.beginPath();
          g.arc(cx2, ry - 2.2, rr, 0.15, Math.PI - 0.15);
          g.strokeStyle = "rgba(255,235,205,0.26)";
          g.lineWidth = 1.6;
          g.stroke();
        }
      }
      g.restore();
      // 山墙小圆窗
      o.glow(peakX, roofTop + (roofBase - roofTop) * 0.42, w * 0.07);
      cutShape(g, function (p) { pCircle(p, peakX, roofTop + (roofBase - roofTop) * 0.42, w * 0.045); }, "#f4dfa6", { shadow: false, grad: false, lw: 1.2, edge: "#a6783f" });
      // 屋脊高光
      lineStroke(g, function (p) { p.moveTo(eaveX0 + 4, roofBase + h * 0.02); p.quadraticCurveTo(w * 0.2, roofBase - h * 0.12, peakX, roofTop + 2); }, "rgba(255,240,210,0.35)", 2);
      // 小花圃
      if (r() > 0.4) {
        for (var f = 0; f < 4; f++) {
          var fx = wallX + wallW * (0.62 + f * 0.08), fy = wallY + wallH - 4;
          cutShape(g, function (p) { pCircle(p, fx, fy, 2.3); }, f % 2 ? "#f2b4c2" : "#f6d36b", { shadow: false, grad: false, lw: 0.8 });
        }
      }
    }
    function pickRoof(o, opts) {
      var P = o.P;
      var map = { red: 0, orange: 1, brown: 2, gold: 3, blue: 4, purple: 5 };
      if (opts && opts.roof && map[opts.roof] !== undefined) {
        if (opts.roof === "blue") return "#5f7fae";
        if (opts.roof === "purple") return "#8b70b8";
        return P.roofs[map[opts.roof] % P.roofs.length];
      }
      return pick(P.roofs, o.rng);
    }
    function pickWall(o, opts) {
      var P = o.P;
      if (opts && opts.walls === "wood") return "#c9a273";
      if (opts && opts.walls === "white") return "#f6f1e4";
      return pick(P.walls, o.rng);
    }

    function drawTower(g, w, h, o, opts) {
      var P = o.P, r = o.rng;
      var roofCol = pickRoof(o, opts), wallCol = pickWall(o, opts);
      // 塔身
      cutShape(g, function (p) { pRoundRect(p, w * 0.22, h * 0.3, w * 0.56, h * 0.68, 4); }, wallCol, { gy1: h });
      // 石纹
      for (var i = 0; i < 5; i++) {
        var yy = h * (0.36 + i * 0.12);
        lineStroke(g, function (p) { p.moveTo(w * 0.25, yy); p.lineTo(w * 0.75, yy); }, "rgba(80,60,40,0.15)", 1.4);
      }
      // 窗
      for (var k = 0; k < 2; k++) {
        var wy = h * (0.4 + k * 0.24), wx = w * 0.43, ww2 = w * 0.14, wh2 = h * 0.1;
        cutShape(g, function (p) { pRoundRect(p, wx, wy, ww2, wh2, ww2 / 2); }, "#f6e2a8", { shadow: false, grad: false, lw: 1.1, edge: "#a6783f" });
        o.glow(wx + ww2 / 2, wy + wh2 / 2, ww2 * 1.1);
      }
      cutShape(g, function (p) { pRoundRect(p, w * 0.4, h * 0.82, w * 0.2, h * 0.16, w * 0.1); }, pick(WOOD, r));
      // 尖顶
      cutShape(g, function (p) { pPoly(p, [[w * 0.1, h * 0.34], [w * 0.5, h * 0.02], [w * 0.9, h * 0.34]]); }, roofCol, { gy1: h * 0.35 });
      lineStroke(g, function (p) { p.moveTo(w * 0.5, h * 0.02); p.lineTo(w * 0.5, -h * 0.03); }, "#5a4632", 2);
      cutShape(g, function (p) { pCircle(p, w * 0.5, -h * 0.03, w * 0.035); }, "#e0b04a", { shadow: false, grad: false, lw: 1 });
      // 垛口
      cutShape(g, function (p) { pRoundRect(p, w * 0.18, h * 0.29, w * 0.64, h * 0.055, 2); }, shade(wallCol, -0.12));
    }

    function drawWindmill(g, w, h, o) {
      var P = o.P, r = o.rng;
      var wallCol = pick(P.walls, r);
      cutShape(g, function (p) {
        p.moveTo(w * 0.32, h);
        p.lineTo(w * 0.4, h * 0.3);
        p.lineTo(w * 0.6, h * 0.3);
        p.lineTo(w * 0.68, h);
        p.closePath();
      }, wallCol, { gy1: h });
      // 木条纹理
      for (var i = 0; i < 3; i++) {
        var yy = h * (0.46 + i * 0.18);
        lineStroke(g, function (p) { p.moveTo(w * 0.37, yy); p.lineTo(w * 0.63, yy); }, "rgba(90,60,30,0.18)", 1.2);
      }
      cutShape(g, function (p) { pRoundRect(p, w * 0.43, h * 0.8, w * 0.14, h * 0.18, 3); }, pick(WOOD, r));
      cutShape(g, function (p) { pCircle(p, w * 0.5, h * 0.68, w * 0.055); }, "#f6e2a8", { shadow: false, grad: false, lw: 1.1, edge: "#a6783f" });
      o.glow(w * 0.5, h * 0.68, w * 0.09);
      // 顶帽
      cutShape(g, function (p) { p.moveTo(w * 0.33, h * 0.31); p.quadraticCurveTo(w * 0.5, h * 0.14, w * 0.67, h * 0.31); p.closePath(); }, pick(P.roofs, r));
    }
    function drawWindmillBlades(ctx, hubX, hubY, k, color, angle) {
      ctx.save();
      ctx.translate(hubX, hubY);
      ctx.rotate(angle);
      for (var i = 0; i < 4; i++) {
        ctx.save();
        ctx.rotate((i * Math.PI) / 2);
        ctx.beginPath();
        ctx.roundRect ? ctx.roundRect(-3 * k, -5 * k, 64 * k, 12 * k, 4 * k) : ctx.rect(-3 * k, -5 * k, 64 * k, 12 * k);
        ctx.fillStyle = color; ctx.fill();
        ctx.strokeStyle = shade(color, -0.3); ctx.lineWidth = 1.6 * k; ctx.stroke();
        // 叶格
        ctx.beginPath();
        ctx.moveTo(18 * k, -5 * k); ctx.lineTo(18 * k, 7 * k);
        ctx.moveTo(38 * k, -5 * k); ctx.lineTo(38 * k, 7 * k);
        ctx.strokeStyle = "rgba(70,40,20,0.35)"; ctx.lineWidth = 1.2 * k; ctx.stroke();
        ctx.restore();
      }
      ctx.beginPath(); ctx.arc(0, 0, 7 * k, 0, TAU); ctx.fillStyle = "#8a6544"; ctx.fill();
      ctx.strokeStyle = "#5a412c"; ctx.lineWidth = 1.6 * k; ctx.stroke();
      ctx.restore();
    }

    function drawFence(g, w, h, o) {
      var wood = pick(WOOD, o.rng);
      cutShape(g, function (p) { pRoundRect(p, 0, h * 0.45, w, h * 0.16, 3); }, wood);
      cutShape(g, function (p) { pRoundRect(p, 0, h * 0.68, w, h * 0.14, 3); }, shade(wood, -0.08));
      var n = 5;
      for (var i = 0; i < n; i++) {
        var x = (w / n) * (i + 0.5) - w * 0.055;
        cutShape(g, function (p) {
          p.moveTo(x, h); p.lineTo(x, h * 0.12); p.lineTo(x + w * 0.055, h * 0.02); p.lineTo(x + w * 0.11, h * 0.12); p.lineTo(x + w * 0.11, h); p.closePath();
        }, shade(wood, i % 2 ? 0.06 : 0));
      }
    }
    function drawLamp(g, w, h, o) {
      var metal = "#4e4a52";
      cutShape(g, function (p) { pRoundRect(p, w * 0.42, h * 0.2, w * 0.16, h * 0.78, 2); }, metal);
      cutShape(g, function (p) { pRoundRect(p, w * 0.26, h * 0.93, w * 0.48, h * 0.07, 2); }, shade(metal, -0.1));
      cutShape(g, function (p) { pRoundRect(p, w * 0.2, h * 0.06, w * 0.6, h * 0.2, w * 0.16); }, "#3f3b45");
      cutShape(g, function (p) { pRoundRect(p, w * 0.28, h * 0.11, w * 0.44, h * 0.13, 4); }, "#fbe3a0", { shadow: false, grad: false, lw: 1.4, edge: "#8a6a35" });
      cutShape(g, function (p) { pRoundRect(p, w * 0.14, h * 0.01, w * 0.72, h * 0.07, 3); }, "#3f3b45");
      o.glow(w * 0.5, h * 0.17, w * 1.5);
    }
    function drawRock(g, w, h, o) {
      var col = pick(STONE, o.rng);
      cutShape(g, function (p) { pBlob(p, w * 0.5, h * 0.66, w * 0.46, h * 0.34, 5 + Math.floor(o.rng() * 5), 0.2); }, col);
      cutShape(g, function (p) { pBlob(p, w * 0.38, h * 0.46, w * 0.24, h * 0.24, 9, 0.18); }, shade(col, 0.14), { shadow: false });
      cutShape(g, function (p) { pBlob(p, w * 0.7, h * 0.78, w * 0.2, h * 0.18, 11, 0.16); }, shade(col, -0.1), { shadow: false });
    }
    function drawMushroom(g, w, h, o) {
      cutShape(g, function (p) { pRoundRect(p, w * 0.38, h * 0.46, w * 0.24, h * 0.52, w * 0.1); }, "#f2e6cf");
      cutShape(g, function (p) { p.moveTo(w * 0.06, h * 0.5); p.quadraticCurveTo(w * 0.5, -h * 0.08, w * 0.94, h * 0.5); p.closePath(); }, o.P.winter ? "#c9533e" : "#d0553c");
      for (var i = 0; i < 3; i++) {
        var dx = w * (0.28 + i * 0.2), dy = h * (0.28 + (i % 2) * 0.1);
        cutShape(g, function (p) { pCircle(p, dx, dy, w * 0.07); }, "#f8ecd4", { shadow: false, grad: false, lw: 0.8 });
      }
    }
    function drawFlower(g, w, h, o) {
      var col = pick(["#f2a7b8", "#f6d36b", "#f0f0f0", "#d9a5e8", "#f28f6b"], o.rng);
      cutShape(g, function (p) { pRoundRect(p, w * 0.46, h * 0.34, w * 0.08, h * 0.66, 1); }, "#6f9550");
      for (var i = 0; i < 5; i++) {
        var a = (i / 5) * TAU - Math.PI / 2;
        cutShape(g, function (p) { pCircle(p, w * 0.5 + Math.cos(a) * w * 0.22, h * 0.28 + Math.sin(a) * w * 0.22, w * 0.17); }, col, { shadow: false });
      }
      cutShape(g, function (p) { pCircle(p, w * 0.5, h * 0.28, w * 0.13); }, "#f3c94a", { shadow: false, grad: false, lw: 1 });
    }
    function drawPumpkin(g, w, h, o) {
      var col = "#dd7b2e";
      for (var i = 0; i < 3; i++) {
        cutShape(g, function (p) { pEllipse(p, w * (0.32 + i * 0.18), h * 0.62, w * 0.26, h * 0.36); }, shade(col, i === 1 ? 0.08 : -0.05));
      }
      cutShape(g, function (p) { pRoundRect(p, w * 0.44, h * 0.12, w * 0.1, h * 0.22, 2); }, "#5f7b3a");
    }
    function drawBridge(g, w, h, o) {
      var wood = pick(WOOD, o.rng);
      // 拱桥面
      cutShape(g, function (p) {
        p.moveTo(0, h * 0.72);
        p.quadraticCurveTo(w * 0.5, -h * 0.3, w, h * 0.72);
        p.lineTo(w, h * 0.94);
        p.quadraticCurveTo(w * 0.5, h * 0.02, 0, h * 0.94);
        p.closePath();
      }, wood, { gy1: h });
      // 木板缝
      for (var i = 1; i < 8; i++) {
        var x = (w * i) / 8;
        var topY = h * 0.72 - Math.sin((i / 8) * Math.PI) * h * 0.52;
        lineStroke(g, function (p) { p.moveTo(x, topY + 2); p.lineTo(x, topY + h * 0.3); }, "rgba(50,30,15,0.28)", 1.3);
      }
      // 栏杆
      cutShape(g, function (p) { p.moveTo(0, h * 0.38); p.quadraticCurveTo(w * 0.5, -h * 0.66, w, h * 0.38); }, "#00000000", { stroke: false, shadow: false, grad: false });
      for (var j = 0; j <= 6; j++) {
        var px = (w * j) / 6;
        var py = h * 0.72 - Math.sin((j / 6) * Math.PI) * h * 0.52;
        cutShape(g, function (p) { pRoundRect(p, px - 2.5, py - h * 0.34, 5, h * 0.34, 2); }, shade(wood, -0.15));
      }
      lineStroke(g, function (p) { p.moveTo(0, h * 0.36); p.quadraticCurveTo(w * 0.5, -h * 0.68, w, h * 0.36); }, shade(wood, -0.28), 4);
    }
    function drawBoat(g, w, h, o) {
      var P = o.P;
      var hull = pick(["#8b5a3c", "#7a4c34", "#9a6a44"], o.rng);
      cutShape(g, function (p) {
        p.moveTo(w * 0.04, h * 0.62);
        p.quadraticCurveTo(w * 0.5, h * 1.0, w * 0.96, h * 0.62);
        p.lineTo(w * 0.86, h * 0.56);
        p.lineTo(w * 0.14, h * 0.56);
        p.closePath();
      }, hull);
      cutShape(g, function (p) { pPoly(p, [[w * 0.47, h * 0.58], [w * 0.47, h * 0.06], [w * 0.82, h * 0.55]]); }, pick(["#f6efdd", "#f3d9b0", "#e8e0cf"], o.rng));
      cutShape(g, function (p) { pPoly(p, [[w * 0.44, h * 0.58], [w * 0.44, h * 0.18], [w * 0.16, h * 0.56]]); }, "#f1e6ce");
      lineStroke(g, function (p) { p.moveTo(w * 0.47, h * 0.06); p.lineTo(w * 0.47, h * 0.6); }, "#5a412c", 2.4);
    }
    function drawHaystack(g, w, h, o) {
      var col = o.paletteKey === "winter" ? "#d9cba6" : "#dcb65a";
      cutShape(g, function (p) { pBlob(p, w * 0.5, h * 0.62, w * 0.46, h * 0.38, 3, 0.12); }, col);
      cutShape(g, function (p) { pBlob(p, w * 0.48, h * 0.35, w * 0.33, h * 0.28, 6, 0.12); }, shade(col, 0.1), { shadow: false });
      for (var i = 0; i < 5; i++) {
        var y = h * (0.3 + i * 0.12);
        lineStroke(g, function (p) { p.moveTo(w * 0.2, y); p.lineTo(w * 0.8, y + 2); }, "rgba(110,70,20,0.24)", 1.2);
      }
    }
    function drawSign(g, w, h, o) {
      var wood = pick(WOOD, o.rng);
      cutShape(g, function (p) { pRoundRect(p, w * 0.46, h * 0.2, w * 0.1, h * 0.8, 2); }, shade(wood, -0.1));
      cutShape(g, function (p) { pRoundRect(p, w * 0.08, h * 0.24, w * 0.84, h * 0.3, 3); }, wood);
      cutShape(g, function (p) { pPoly(p, [[w * 0.1, h * 0.07], [w * 0.92, h * 0.07], [w * 0.92, h * 0.17], [w * 0.1, h * 0.17]]); }, "#f1e2c2", { shadow: false, grad: false, lw: 1.4 });
    }
    function drawWell(g, w, h, o) {
      var stone = pick(STONE, o.rng);
      cutShape(g, function (p) { pRoundRect(p, w * 0.12, h * 0.56, w * 0.76, h * 0.42, 6); }, stone);
      cutShape(g, function (p) { pEllipse(p, w * 0.5, h * 0.56, w * 0.38, h * 0.1); }, shade(stone, 0.12), { shadow: false });
      cutShape(g, function (p) { pEllipse(p, w * 0.5, h * 0.56, w * 0.28, h * 0.06); }, "#31485a", { shadow: false, grad: false, lw: 1.4 });
      cutShape(g, function (p) { pRoundRect(p, w * 0.1, h * 0.5, w * 0.07, h * 0.42, 2); }, "#6a4b35");
      cutShape(g, function (p) { pRoundRect(p, w * 0.83, h * 0.5, w * 0.07, h * 0.42, 2); }, "#6a4b35");
      cutShape(g, function (p) { pPoly(p, [[w * 0.04, h * 0.22], [w * 0.5, h * 0.04], [w * 0.96, h * 0.22], [w * 0.96, h * 0.32], [w * 0.04, h * 0.32]]); }, pick(o.P.roofs, o.rng));
    }
    function drawCampfire(g, w, h, o) {
      var wood = "#6a4a32";
      cutShape(g, function (p) { pRoundRect(p, w * 0.08, h * 0.76, w * 0.84, h * 0.16, 6); }, wood);
      cutShape(g, function (p) { pRoundRect(p, w * 0.2, h * 0.66, w * 0.6, h * 0.14, 6); }, shade(wood, 0.12));
      // 火焰底（静态部分；动态火焰在渲染时叠加）
      cutShape(g, function (p) { pBlob(p, w * 0.5, h * 0.56, w * 0.25, h * 0.26, 4, 0.2); }, "#e8722c", { shadow: false });
      cutShape(g, function (p) { pBlob(p, w * 0.5, h * 0.62, w * 0.14, h * 0.18, 8, 0.18); }, "#f6c74a", { shadow: false });
      o.glow(w * 0.5, h * 0.56, w * 1.6);
    }
    function drawTent(g, w, h, o) {
      var col = pick(["#d9a25a", "#c97a4c", "#7f9b6a"], o.rng);
      cutShape(g, function (p) { pPoly(p, [[w * 0.04, h * 0.94], [w * 0.5, h * 0.06], [w * 0.96, h * 0.94]]); }, col);
      cutShape(g, function (p) { pPoly(p, [[w * 0.34, h * 0.94], [w * 0.5, h * 0.36], [w * 0.66, h * 0.94]]); }, shade(col, -0.35), { shadow: false });
      lineStroke(g, function (p) { p.moveTo(w * 0.5, h * 0.06); p.lineTo(w * 0.5, h * 0.0); }, "#5a412c", 2.4);
    }
    function drawSnowman(g, w, h, o) {
      var white = "#f6f8f8";
      cutShape(g, function (p) { pCircle(p, w * 0.5, h * 0.74, w * 0.36); }, white);
      cutShape(g, function (p) { pCircle(p, w * 0.5, h * 0.42, w * 0.27); }, white, { shadow: false });
      cutShape(g, function (p) { pCircle(p, w * 0.5, h * 0.17, w * 0.19); }, white, { shadow: false });
      cutShape(g, function (p) { pRoundRect(p, w * 0.3, h * 0.02, w * 0.4, h * 0.08, 3); }, "#3d3a45");
      cutShape(g, function (p) { pRoundRect(p, w * 0.44, h * 0.08, w * 0.12, h * 0.1, 2); }, "#3d3a45");
      cutShape(g, function (p) { pPoly(p, [[w * 0.66, h * 0.16], [w * 0.86, h * 0.19], [w * 0.66, h * 0.2]]); }, "#e8842e", { shadow: false });
      cutShape(g, function (p) { pCircle(p, w * 0.44, h * 0.14, 2.2); }, "#2f2c36", { shadow: false, grad: false, lw: 0.6 });
      cutShape(g, function (p) { pCircle(p, w * 0.56, h * 0.14, 2.2); }, "#2f2c36", { shadow: false, grad: false, lw: 0.6 });
      cutShape(g, function (p) { pRoundRect(p, w * 0.3, h * 0.3, w * 0.4, h * 0.07, 3); }, "#c44c3e");
      cutShape(g, function (p) { pRoundRect(p, w * 0.56, h * 0.34, w * 0.08, h * 0.2, 3); }, "#c44c3e");
      cutShape(g, function (p) { pCircle(p, w * 0.5, h * 0.42, 2.8); }, "#2f2c36", { shadow: false, grad: false, lw: 0.6 });
      cutShape(g, function (p) { pCircle(p, w * 0.5, h * 0.52, 2.8); }, "#2f2c36", { shadow: false, grad: false, lw: 0.6 });
    }
    function drawAnimalProp(g, w, h, o, opts) {
      var kind = (opts && opts.kind) || "rabbit";
      var body = kind === "deer" ? "#c08a55" : kind === "sheep" ? "#f2ece0" : kind === "fox" ? "#d97a35" : kind === "bird" ? "#6fa8d9" : kind === "bear" ? "#8a5f3f" : "#efe3d0";
      var r = o.rng;
      if (kind === "deer") {
        lineStroke(g, function (p) {
          p.moveTo(w * 0.46, h * 0.46); p.lineTo(w * 0.46, h * 0.94);
          p.moveTo(w * 0.42, h * 0.5); p.lineTo(w * 0.42, h * 0.94);
          p.moveTo(w * 0.66, h * 0.5); p.lineTo(w * 0.66, h * 0.94);
          p.moveTo(w * 0.7, h * 0.46); p.lineTo(w * 0.7, h * 0.94);
        }, "#6d4b33", 3.4);
        cutShape(g, function (p) { pEllipse(p, w * 0.52, h * 0.42, w * 0.28, h * 0.2); }, body);
        cutShape(g, function (p) { pRoundRect(p, w * 0.58, h * 0.16, w * 0.14, h * 0.3, 6); }, body);
        cutShape(g, function (p) { pCircle(p, w * 0.72, h * 0.16, w * 0.1); }, body);
        lineStroke(g, function (p) {
          p.moveTo(w * 0.68, h * 0.08); p.lineTo(w * 0.64, h * 0.0);
          p.moveTo(w * 0.7, h * 0.08); p.lineTo(w * 0.74, h * -0.02);
          p.moveTo(w * 0.76, h * 0.08); p.lineTo(w * 0.82, h * 0.02);
        }, "#6d4b33", 2.2);
        cutShape(g, function (p) { pCircle(p, w * 0.28, h * 0.4, 3); }, "#f4e7cf", { shadow: false, grad: false, lw: 0.8 });
        cutShape(g, function (p) { pCircle(p, w * 0.36, h * 0.5, 2.6); }, "#f4e7cf", { shadow: false, grad: false, lw: 0.8 });
      } else if (kind === "bird") {
        cutShape(g, function (p) { pEllipse(p, w * 0.5, h * 0.56, w * 0.34, h * 0.3); }, body);
        cutShape(g, function (p) { pCircle(p, w * 0.76, h * 0.4, w * 0.2); }, body);
        cutShape(g, function (p) { pPoly(p, [[w * 0.92, h * 0.38], [w * 1.04, h * 0.44], [w * 0.92, h * 0.48]]); }, "#e8a23c", { shadow: false, lw: 1 });
        cutShape(g, function (p) { pCircle(p, w * 0.82, h * 0.36, 2.2); }, "#2f2c36", { shadow: false, grad: false, lw: 0.5 });
        cutShape(g, function (p) { pEllipse(p, w * 0.38, h * 0.58, w * 0.18, h * 0.16, -0.4); }, shade(body, -0.14), { shadow: false });
      } else if (kind === "sheep") {
        for (var i = 0; i < 6; i++) {
          cutShape(g, function (p) { pCircle(p, w * (0.24 + (i % 3) * 0.24), h * (0.44 + Math.floor(i / 3) * 0.2), w * 0.18); }, shade(body, i % 2 ? -0.04 : 0.04));
        }
        cutShape(g, function (p) { pCircle(p, w * 0.78, h * 0.34, w * 0.15); }, "#5f5148");
        cutShape(g, function (p) { pCircle(p, w * 0.82, h * 0.32, 2); }, "#f4efe6", { shadow: false, grad: false, lw: 0.5 });
      } else if (kind === "fox") {
        cutShape(g, function (p) { pEllipse(p, w * 0.46, h * 0.62, w * 0.34, h * 0.28); }, body);
        cutShape(g, function (p) { pBlob(p, w * 0.18, h * 0.6, w * 0.2, h * 0.2, 4, 0.15); }, shade(body, -0.06));
        cutShape(g, function (p) { pCircle(p, w * 0.16, h * 0.58, w * 0.08); }, "#f4ead8", { shadow: false, grad: false, lw: 1 });
        cutShape(g, function (p) { pCircle(p, w * 0.74, h * 0.38, w * 0.18); }, body);
        cutShape(g, function (p) { pPoly(p, [[w * 0.62, h * 0.3], [w * 0.68, h * 0.1], [w * 0.78, h * 0.26]]); }, shade(body, -0.1));
        cutShape(g, function (p) { pPoly(p, [[w * 0.76, h * 0.26], [w * 0.86, h * 0.1], [w * 0.9, h * 0.3]]); }, shade(body, -0.1));
        cutShape(g, function (p) { pPoly(p, [[w * 0.86, h * 0.38], [w * 0.98, h * 0.42], [w * 0.86, h * 0.46]]); }, "#f4ead8", { shadow: false, lw: 1 });
        cutShape(g, function (p) { pCircle(p, w * 0.8, h * 0.36, 2); }, "#2f2c36", { shadow: false, grad: false, lw: 0.5 });
        cutShape(g, function (p) { pCircle(p, w * 0.96, h * 0.42, 1.6); }, "#2f2c36", { shadow: false, grad: false, lw: 0.4 });
      } else if (kind === "bear") {
        cutShape(g, function (p) { pEllipse(p, w * 0.44, h * 0.62, w * 0.34, h * 0.3); }, body);
        cutShape(g, function (p) { pCircle(p, w * 0.74, h * 0.4, w * 0.2); }, body);
        cutShape(g, function (p) { pCircle(p, w * 0.64, h * 0.24, w * 0.08); }, body);
        cutShape(g, function (p) { pCircle(p, w * 0.86, h * 0.24, w * 0.08); }, body);
        cutShape(g, function (p) { pEllipse(p, w * 0.84, h * 0.46, w * 0.1, h * 0.08); }, "#d9bf9e", { shadow: false, lw: 1 });
        cutShape(g, function (p) { pCircle(p, w * 0.76, h * 0.38, 2.2); }, "#2f2c36", { shadow: false, grad: false, lw: 0.5 });
      } else {
        // rabbit
        cutShape(g, function (p) { pEllipse(p, w * 0.46, h * 0.66, w * 0.3, h * 0.26); }, body);
        cutShape(g, function (p) { pRoundRect(p, w * 0.58, h * 0.08, w * 0.12, h * 0.36, w * 0.06); }, body);
        cutShape(g, function (p) { pRoundRect(p, w * 0.74, h * 0.06, w * 0.12, h * 0.36, w * 0.06); }, body);
        cutShape(g, function (p) { pCircle(p, w * 0.26, h * 0.68, w * 0.12); }, "#fbf6ee", { shadow: false });
        cutShape(g, function (p) { pCircle(p, w * 0.72, h * 0.48, w * 0.18); }, body);
        cutShape(g, function (p) { pCircle(p, w * 0.8, h * 0.46, 2); }, "#2f2c36", { shadow: false, grad: false, lw: 0.5 });
        cutShape(g, function (p) { pCircle(p, w * 0.86, h * 0.5, 1.8); }, "#e8a0a8", { shadow: false, grad: false, lw: 0.4 });
      }
    }

    var SPRITES = {
      tree: { size: [94, 150], draw: drawRoundTree },
      pine: { size: [74, 148], draw: drawPine },
      bush: { size: [54, 34], draw: drawBush },
      house: { size: [168, 146], draw: function (g, w, h, o, opts) { drawHouse(g, w, h, o, opts || {}); } },
      tower: { size: [86, 196], draw: function (g, w, h, o, opts) { drawTower(g, w, h, o, opts || {}); } },
      windmill: { size: [104, 168], draw: drawWindmill },
      fence: { size: [98, 28], draw: drawFence },
      lamp: { size: [26, 96], draw: drawLamp },
      rock: { size: [44, 26], draw: drawRock },
      mushroom: { size: [22, 24], draw: drawMushroom },
      flower: { size: [14, 22], draw: drawFlower },
      pumpkin: { size: [32, 28], draw: drawPumpkin },
      bridge: { size: [172, 44], draw: drawBridge },
      boat: { size: [58, 30], draw: drawBoat },
      haystack: { size: [54, 46], draw: drawHaystack },
      sign: { size: [38, 50], draw: drawSign },
      well: { size: [50, 52], draw: drawWell },
      campfire: { size: [38, 34], draw: drawCampfire },
      tent: { size: [94, 66], draw: drawTent },
      snowman: { size: [54, 70], draw: drawSnowman },
      animal: { size: [46, 34], draw: drawAnimalProp },
      grass: { size: [26, 18], draw: function (g, w, h, o) {
        var col = pick(o.P.foliage, o.rng);
        for (var i = 0; i < 5; i++) {
          var x = w * (0.16 + i * 0.17);
          cutShape(g, function (p) { p.moveTo(x - w * 0.06, h); p.quadraticCurveTo(x - w * 0.02, h * 0.5, x + (i - 2) * w * 0.06, h * 0.1); p.quadraticCurveTo(x + w * 0.06, h * 0.55, x + w * 0.07, h); p.closePath(); }, shade(col, i % 2 ? -0.18 : -0.05), { shadow: false });
        }
      } },
      tinyflower: { size: [12, 16], draw: drawFlower },
    };

    function propDefaultOffset(type) {
      var m = {
        house: 135, tower: 150, windmill: 185, tree: 82, pine: 92, bush: 58, fence: 58, lamp: 44,
        rock: 48, mushroom: 44, flower: 40, pumpkin: 52, bridge: 210, boat: 210, haystack: 88, sign: 46,
        well: 76, campfire: 66, tent: 98, snowman: 70, animal: 108,
      };
      return m[type] === undefined ? 70 : m[type];
    }

    // ---------- 主角 ----------
    var HERO_KINDS = ["kid", "fox", "rabbit", "bear", "cat", "deer", "bird"];
    var heroInput = input.hero && typeof input.hero === "object" ? input.hero : {};
    var hero = {
      kind: HERO_KINDS.indexOf(heroInput.kind) >= 0 ? heroInput.kind : "kid",
      start: clamp(Number(heroInput.start) || 0.03, 0.0, 0.5),
      end: clamp(Number(heroInput.end) || 0.93, 0.5, 1.0),
      scale: clamp(Number(heroInput.scale) || 1, 0.5, 2.2),
      color: heroInput.color ? String(heroInput.color) : "",
    };
    if (hero.end <= hero.start + 0.1) hero.end = Math.min(1, hero.start + 0.5);

    // ---------- 道具归一化 ----------
    function isSet(v) { return v !== undefined && v !== null; }
    function normProp(raw, idx) {
      var p = Object.assign({}, raw || {});
      var type = String(p.type || "tree");
      if (!SPRITES[type]) type = "tree";
      p.type = type;
      p.z = clamp(Number(p.z) || 0.2, -0.2, 1.2);
      p.worldZ = p.z * ROUTE_LEN;
      var off = isSet(p.offset) ? Number(p.offset) : propDefaultOffset(type);
      var side = p.side === "left" ? -1 : (p.side === "right" ? 1 : 0);
      p.worldX = isSet(p.x) ? Number(p.x) * latK : pathXw(p.worldZ) + side * off * latK;
      p.size = isSet(p.size) ? clamp(Number(p.size), 0.25, 3.2) : 1;
      p.variant = isSet(p.variant) ? (Number(p.variant) | 0) : (seed + idx * 37 + hashStr(type)) % 997;
      p.triggerZ = p.worldZ - POP_LEAD;
      p.idx = idx;
      return p;
    }

    var propsInput = Array.isArray(input.props) ? input.props : autoProps();
    var props = propsInput.filter(function (p) { return p && typeof p === "object"; }).map(normProp);

    function autoProps() {
      var rr = rngFrom(seed ^ 0x2f6e2b1);
      var list = [
        { type: "house", z: 0.27, side: "right", offset: 132, size: 1.12, roof: "red" },
        { type: "house", z: 0.66, side: "left", offset: 140, size: 1.0, roof: "orange", walls: "wood" },
        { type: "tower", z: 0.84, side: "right", offset: 156, size: 0.94 },
        { type: "bridge", z: 0.46, side: "left", offset: 210, size: 1.05 },
        { type: "boat", z: 0.54, side: "left", offset: 212, size: 0.9, float: true },
        { type: "lamp", z: 0.18, side: "right", offset: 44 },
        { type: "lamp", z: 0.55, side: "right", offset: 44 },
        { type: "lamp", z: 0.82, side: "left", offset: 44 },
        { type: "fence", z: 0.21, side: "right", offset: 58, size: 1 },
        { type: "fence", z: 0.33, side: "right", offset: 60, size: 1 },
        { type: "fence", z: 0.61, side: "left", offset: 58, size: 1 },
        { type: "windmill", z: 0.72, side: "right", offset: 195, size: 1 },
        { type: "haystack", z: 0.79, side: "left", offset: 92, size: 1 },
        { type: "well", z: 0.4, side: "right", offset: 82, size: 0.9 },
        { type: "sign", z: 0.1, side: "right", offset: 48, size: 1 },
        { type: "campfire", z: 0.88, side: "left", offset: 70, size: 1 },
        { type: "animal", kind: "deer", z: 0.6, side: "left", offset: 120, size: 1.05 },
        { type: "animal", kind: "rabbit", z: 0.5, side: "right", offset: 78, size: 0.8 },
      ];
      if (P.snow) list.push({ type: "snowman", z: 0.35, side: "right", offset: 78, size: 1 });
      if (paletteKey === "autumn") list.push({ type: "pumpkin", z: 0.31, side: "right", offset: 84, size: 1 }, { type: "pumpkin", z: 0.32, side: "right", offset: 104, size: 0.8 });
      // 树：两侧交错
      var treeZ = [0.08, 0.14, 0.2, 0.25, 0.36, 0.42, 0.52, 0.58, 0.64, 0.72, 0.78, 0.86, 0.92, 0.97];
      for (var i = 0; i < treeZ.length; i++) {
        var side = i % 2 ? "right" : "left";
        var isPine = paletteKey === "winter" || rr() > 0.66;
        list.push({
          type: isPine ? "pine" : "tree",
          z: treeZ[i] + (rr() - 0.5) * 0.02,
          side: side,
          offset: 74 + rr() * 110,
          size: 0.82 + rr() * 0.52,
        });
      }
      for (var j = 0; j < 7; j++) {
        list.push({ type: rr() > 0.5 ? "bush" : "rock", z: 0.06 + rr() * 0.92, side: rr() > 0.5 ? "left" : "right", offset: 46 + rr() * 60, size: 0.75 + rr() * 0.45 });
      }
      return list;
    }

    // ---------- 装饰（草丛 / 小花 / 石头） ----------
    var decor = [];
    if (input.decor !== false) {
      var dr = rngFrom(seed ^ 0x7788aa11);
      for (var di = 0; di < 44; di++) {
        var dz = -0.02 + dr() * 1.05;
        var side = dr() > 0.5 ? 1 : -1;
        var off = (38 + dr() * 130) * latK;
        var type = dr() < 0.5 ? "grass" : dr() < 0.78 ? "tinyflower" : "rock";
        var wz = dz * ROUTE_LEN;
        decor.push({
          type: type, worldZ: wz, worldX: pathXw(wz) + side * off, size: type === "rock" ? 0.42 + dr() * 0.3 : 0.8 + dr() * 0.5,
          variant: Math.floor(dr() * 99), triggerZ: -9999, decor: true, opacity: 0.92,
        });
      }
    }

    // ---------- 地面元素 ----------
    var riverCfg = null;
    if (input.river !== false) {
      var rc = typeof input.river === "object" && input.river ? input.river : {};
      riverCfg = {
        side: rc.side === "right" ? 1 : -1,
        offset: isSet(rc.offset) ? Number(rc.offset) : 212,
        width: isSet(rc.width) ? Number(rc.width) : 96,
      };
    }
    var roadOn = input.roads !== false;
    function normFields() {
      var src = Array.isArray(input.fields) ? input.fields : (Array.isArray(input.props) ? [] : [
        { z: 0.36, side: "right", offset: 290, w: 240, h: 190, color: paletteKey === "winter" ? "#dfe8ec" : "#dfbe6d", crop: paletteKey === "winter" ? "" : "#d9a94c" },
        { z: 0.7, side: "left", offset: 320, w: 220, h: 170, color: paletteKey === "winter" ? "#e7eef1" : "#c9b55e", crop: paletteKey === "winter" ? "" : "#b89b45" },
      ]);
      return src.map(function (f) {
        var z = clamp(Number(f.z) || 0.4, 0, 1) * ROUTE_LEN;
        var side = f.side === "left" ? -1 : 1;
        var off = (isSet(f.offset) ? Number(f.offset) : 280) * latK;
        var cx = isSet(f.x) ? Number(f.x) * latK : pathXw(z) + side * off;
        return {
          cx: cx, cz: z,
          hw: (Number(f.w) || 200) / 2 * latK,
          hd: (Number(f.h) || 160) / 2,
          color: f.color || "#ddc06e",
          crop: isSet(f.crop) ? f.crop : "#c9a94a",
        };
      });
    }
    var fields = normFields();

    // ---------- 时间线 ----------
    var timelineInput = Array.isArray(input.timeline) && input.timeline.length
      ? input.timeline
      : [
          { t: 0, time: "day" },
          { t: duration * 0.56, time: "dusk" },
          { t: duration * 0.8, time: "night" },
        ];
    var timeline = timelineInput
      .map(function (e) { return { t: clamp(Number(e.t) || 0, 0, duration), time: TIME_WEIGHT[e.time] ? e.time : "day" }; })
      .sort(function (a, b) { return a.t - b.t; });
    if (!timeline.length || timeline[0].t > 0) timeline.unshift({ t: 0, time: timeline.length ? timeline[0].time : "day" });
    function timeWeightsAt(t) {
      var cur = timeline[0], next = null;
      for (var i = 0; i < timeline.length; i++) {
        if (timeline[i].t <= t) cur = timeline[i];
        else { next = timeline[i]; break; }
      }
      if (!next) return Object.assign({}, TIME_WEIGHT[cur.time]);
      var span = next.t - cur.t || 1;
      var k = clamp((t - cur.t) / span, 0, 1);
      var a = TIME_WEIGHT[cur.time], b = TIME_WEIGHT[next.time];
      return { day: lerp(a.day, b.day, k), dusk: lerp(a.dusk, b.dusk, k), night: lerp(a.night, b.night, k) };
    }

    // ---------- 背景（按 白天/黄昏/月夜 预渲染全幅背景，逐帧按权重交叉淡入） ----------
    var backdropCache = {};
    function cloudShape(p, x, y, w, h, rng) {
      var parts = [[0, 0.08, 0.26], [-0.28, 0.12, 0.2], [0.3, 0.14, 0.22], [0.16, -0.08, 0.24], [-0.12, -0.06, 0.2]];
      p.moveTo(x - w * 0.52 + w * 0.12, y + h * 0.34);
      p.arc(x - w * 0.52, y + h * 0.12, h * 0.26, Math.PI / 2, Math.PI * 1.5);
      p.arc(x - w * 0.24, y - h * 0.04, h * 0.32, Math.PI, Math.PI * 1.86);
      p.arc(x + w * 0.04, y - h * 0.14, h * 0.36, Math.PI * 1.1, Math.PI * 1.95);
      p.arc(x + w * 0.3, y - h * 0.02, h * 0.27, Math.PI * 1.2, Math.PI * 2);
      p.arc(x + w * 0.46, y + h * 0.14, h * 0.2, Math.PI * 1.5, Math.PI * 2.5);
      p.closePath();
    }
    function buildBackdrop(timeKey) {
      if (backdropCache[timeKey]) return backdropCache[timeKey];
      var c = document.createElement("canvas");
      c.width = W; c.height = H;
      var g = c.getContext("2d");
      var r = rngFrom(seed ^ 0x6a09e667);
      var sky = timeKey === "day" ? P.skyDay : timeKey === "dusk" ? P.skyDusk : P.skyNight;
      // 天空渐变
      var sg = g.createLinearGradient(0, 0, 0, HORIZON * 1.06);
      sg.addColorStop(0, sky[0]);
      sg.addColorStop(0.55, sky[1]);
      sg.addColorStop(1, sky[2]);
      g.fillStyle = sg;
      g.fillRect(0, 0, W, HORIZON + 8);
      // 纸层天空：两条撕纸波浪带
      for (var band = 0; band < 2; band++) {
        var by = HORIZON * (0.36 + band * 0.3);
        g.beginPath();
        g.moveTo(0, by);
        var segs = 8;
        for (var i = 1; i <= segs; i++) {
          var x1 = (W * i) / segs, x0 = (W * (i - 1)) / segs;
          g.quadraticCurveTo((x0 + x1) / 2, by + (i % 2 ? -1 : 1) * H * 0.028 * (0.7 + r() * 0.6), x1, by + (r() - 0.5) * H * 0.012);
        }
        g.lineTo(W, HORIZON + 6); g.lineTo(0, HORIZON + 6); g.closePath();
        g.fillStyle = band === 0 ? rgba(mix(sky[1], "#ffffff", 0.24), 0.34) : rgba(mix(sky[2], "#ffffff", 0.12), 0.28);
        g.fill();
      }
      // 太阳 / 月亮
      if (timeKey === "night") {
        // 星星
        for (var s = 0; s < 90; s++) {
          var sx = r() * W, sy = r() * HORIZON * 0.82;
          var sr = 0.7 + r() * 1.9;
          g.globalAlpha = 0.35 + r() * 0.55;
          g.fillStyle = r() > 0.75 ? "#ffe9a8" : "#f2f6ff";
          g.beginPath(); g.arc(sx, sy, sr, 0, TAU); g.fill();
        }
        g.globalAlpha = 1;
        // 月亮（带光晕与叠加纸圈）
        var mx = W * 0.79, my = HORIZON * 0.42, mr = H * 0.052;
        var mg = g.createRadialGradient(mx, my, mr * 0.3, mx, my, mr * 3.4);
        mg.addColorStop(0, "rgba(255,244,200,0.34)");
        mg.addColorStop(1, "rgba(255,244,200,0)");
        g.fillStyle = mg; g.fillRect(mx - mr * 4, my - mr * 4, mr * 8, mr * 8);
        g.beginPath(); g.arc(mx, my, mr, 0, TAU); g.fillStyle = "#f5e8bd"; g.fill();
        g.strokeStyle = "#cfc094"; g.lineWidth = 2; g.stroke();
        g.beginPath(); g.arc(mx + mr * 0.36, my - mr * 0.2, mr * 0.86, 0, TAU); g.fillStyle = sky[0]; g.globalAlpha = 0.88; g.fill(); g.globalAlpha = 1;
        // 小纸云遮月
        g.beginPath(); cloudShape(g, mx - mr * 1.8, my + mr * 1.5, mr * 3.4, mr * 1.1, r); g.fillStyle = "rgba(160,175,220,0.5)"; g.fill();
      } else {
        var dusk = timeKey === "dusk";
        var sunX = W * (dusk ? 0.62 : 0.8), sunY = HORIZON * (dusk ? 0.82 : 0.5), sunR = H * (dusk ? 0.072 : 0.058);
        var glow = g.createRadialGradient(sunX, sunY, sunR * 0.4, sunX, sunY, sunR * 4.2);
        glow.addColorStop(0, dusk ? "rgba(255,214,140,0.55)" : "rgba(255,246,205,0.55)");
        glow.addColorStop(1, "rgba(255,240,200,0)");
        g.fillStyle = glow; g.fillRect(sunX - sunR * 5, sunY - sunR * 5, sunR * 10, sunR * 10);
        g.beginPath(); g.arc(sunX, sunY, sunR, 0, TAU); g.fillStyle = dusk ? "#ffd490" : "#fff2c4"; g.fill();
        g.strokeStyle = dusk ? "#e8a25c" : "#e8cf94"; g.lineWidth = 2.4; g.stroke();
        g.beginPath(); g.arc(sunX, sunY, sunR * 0.72, 0, TAU); g.strokeStyle = "rgba(255,255,255,0.42)"; g.lineWidth = 2; g.stroke();
      }
      // 云（静态 3 朵）
      var cloudCols = { day: "#fbf5e4", dusk: "#f2c79c", night: "#5e6d9c" };
      for (var ci = 0; ci < 2; ci++) {
        var cw = W * (0.15 + r() * 0.08), ch = cw * 0.36;
        var cx = W * (0.1 + ci * 0.34 + r() * 0.12), cy = HORIZON * (0.18 + r() * 0.36);
        g.save(); g.globalAlpha = timeKey === "night" ? 0.55 : 0.9;
        g.beginPath(); cloudShape(g, cx, cy, cw, ch, r); g.fillStyle = cloudCols[timeKey]; g.fill();
        g.strokeStyle = shade(cloudCols[timeKey], -0.14); g.lineWidth = 2; g.stroke();
        g.restore();
      }
      // 远山 / 丘陵（两层纸剪影）
      function ridge(yBase, amp, col, hasTrees) {
        g.beginPath();
        g.moveTo(-10, HORIZON + 10);
        var n = 7;
        for (var i = 0; i <= n; i++) {
          var x = (-10) + ((W + 20) * i) / n;
          var y = yBase - Math.abs(Math.sin(i * 1.7 + r() * 0.6)) * amp - r() * amp * 0.22;
          if (i === 0) g.lineTo(x, y);
          else g.quadraticCurveTo(x - (W + 20) / n / 2, y - amp * 0.28, x, y);
        }
        g.lineTo(W + 10, HORIZON + 10);
        g.closePath();
        g.fillStyle = col; g.fill();
        g.strokeStyle = shade(col, -0.2); g.lineWidth = 2; g.stroke();
        if (hasTrees) {
          for (var t = 0; t < 16; t++) {
            var tx = r() * W, ty = yBase - amp * (0.2 + r() * 0.5);
            g.beginPath();
            g.moveTo(tx, ty - H * 0.03); g.lineTo(tx + H * 0.012, ty); g.lineTo(tx - H * 0.012, ty); g.closePath();
            g.fillStyle = shade(col, -0.16); g.fill();
          }
        }
      }
      var ridgeCols = P.ridge || ["#b3855a", "#8d6747"];
      ridge(HORIZON - H * 0.035, H * 0.085, mix(ridgeCols[0], sky[2], 0.45), false);
      ridge(HORIZON + H * 0.004, H * 0.05, mix(ridgeCols[1], sky[2], 0.22), true);
      // 天空纸纹
      grainOver(g, 0, 0, W, HORIZON + 8, 0.42);
      backdropCache[timeKey] = c;
      return c;
    }

    // ---------- 动态云 / 飞鸟 ----------
    var cloudsDyn = [];
    (function () {
      var cr = rngFrom(seed ^ 0x13579bdf);
      var n = clamp(Number(input.clouds) || 4, 0, 8);
      for (var i = 0; i < n; i++) {
        cloudsDyn.push({ x: cr(), y: 0.05 + cr() * 0.22, w: 0.13 + cr() * 0.09, speed: 0.008 + cr() * 0.012 });
      }
    })();
    var birds = [];
    (function () {
      var br = rngFrom(seed ^ 0x2468ace0);
      var n = clamp(Number(input.birds) || 3, 0, 6);
      for (var i = 0; i < n; i++) {
        birds.push({ x: 0.1 + br() * 0.6, y: 0.08 + br() * 0.14, speed: 0.03 + br() * 0.02, phase: br() * TAU, size: 0.6 + br() * 0.5 });
      }
    })();

    // ---------- 粒子（落叶 / 花瓣 / 雪 / 花粉 / 光尘） ----------
    var weather = String(input.weather || "auto");
    if (weather === "auto") {
      weather = P.snow || paletteKey === "winter" ? "snow"
        : paletteKey === "spring" ? "petals"
        : paletteKey === "autumn" ? "leaves"
        : paletteKey === "night" ? "glow"
        : "pollen";
    }
    var particles = [];
    (function () {
      var pr = rngFrom(seed ^ 0x0badf00d);
      var count = weather === "snow" ? 26 : weather === "leaves" ? 16 : weather === "petals" ? 16 : weather === "glow" ? 18 : 14;
      for (var i = 0; i < count; i++) {
        particles.push({
          x0: pr(), y0: pr(), vx: 0.01 + pr() * 0.03, vy: 0.035 + pr() * 0.05,
          size: 0.5 + pr() * 0.7, rot: pr() * TAU, vr: (pr() - 0.5) * 2.4, sway: pr() * TAU,
          color: pick(P.particles || ["#ffffff"], pr),
        });
      }
    })();

    // ---------- 前景草叶条 ----------
    var fgTile = null;
    function getFgTile() {
      if (fgTile) return fgTile;
      var tw = Math.ceil(W * 1.5), th = Math.ceil(H * 0.125);
      var c = document.createElement("canvas");
      c.width = tw; c.height = th;
      var g = c.getContext("2d");
      var r = rngFrom(seed ^ 0x55aa55aa);
      var base = mix(P.foliage[0], "#2a2416", 0.45);
      var blades = 54;
      for (var i = 0; i < blades; i++) {
        var bx = (tw * (i + r())) / blades;
        var bh = th * (0.28 + r() * 0.68);
        var bend = (r() - 0.5) * th * 0.5;
        var w = 5 + r() * 7;
        g.beginPath();
        g.moveTo(bx - w, th);
        g.quadraticCurveTo(bx - w * 0.3 + bend * 0.4, th - bh * 0.6, bx + bend, th - bh);
        g.quadraticCurveTo(bx + w * 0.4 + bend * 0.3, th - bh * 0.5, bx + w, th);
        g.closePath();
        g.fillStyle = shade(mix(base, P.foliage[i % P.foliage.length], 0.35), (r() - 0.5) * 0.2);
        g.fill();
        g.strokeStyle = "rgba(20,12,6,0.35)";
        g.lineWidth = 1.4;
        g.stroke();
      }
      // 几片大叶子
      for (var k = 0; k < 7; k++) {
        var lx = r() * tw, ly = th * (0.35 + r() * 0.35);
        g.save(); g.translate(lx, ly); g.rotate((r() - 0.5) * 1.8);
        g.beginPath(); g.ellipse(0, 0, 18 + r() * 16, 7 + r() * 5, 0, 0, TAU);
        g.fillStyle = shade(pick(P.foliage, r), -0.12); g.fill();
        g.strokeStyle = "rgba(20,12,6,0.3)"; g.lineWidth = 1.4; g.stroke();
        g.restore();
      }
      fgTile = c;
      return c;
    }

    // ---------- 投影 / 相机 ----------
    function makeEnv(heroZ, weights, clock, opts) {
      opts = opts || {};
      var p = clamp((heroZ - hero.start * ROUTE_LEN) / Math.max(1, (hero.end - hero.start) * ROUTE_LEN), 0, 1);
      var endPull = opts.explore ? 0 : smooth(0.82, 1, p) * 120;
      var camZ = heroZ - 520 - endPull;
      var camX = pathXw(heroZ + 70) * 0.85;
      return {
        heroZ: heroZ,
        weights: weights,
        clock: clock,
        facing: opts.facing || 1,
        moving: opts.moving === undefined ? 1 : opts.moving,
        explore: !!opts.explore,
        heroProgress: p,
        camZ: camZ,
        camX: camX,
        horizon: HORIZON,
        focal: focal,
        camH: camH,
      };
    }
    function projector(env) {
      return function (x, y, z) {
        var dz = z - env.camZ;
        if (dz < 30) return null;
        var s = env.focal / dz;
        return {
          x: W / 2 + (x - env.camX) * s,
          y: env.horizon + (env.camH - y) * s,
          s: s,
          dz: dz,
        };
      };
    }

    // ---------- 地面绘制 ----------
    function groundColors(w) {
      var dayFar = mix(P.ground, "#f5e7c8", 0.35), dayNear = P.groundNear;
      var duskFar = mix(P.ground, "#f0a36a", 0.4), duskNear = mix(P.groundNear, "#8a4a3a", 0.32);
      var nightFar = mix(P.ground, "#3a4a7a", 0.66), nightNear = mix(P.groundNear, "#141d3a", 0.66);
      return {
        far: mix3(dayFar, duskFar, nightFar, w),
        near: mix3(dayNear, duskNear, nightNear, w),
        water: mix3(P.water, mix(P.water, "#e89a6a", 0.34), mix(P.water, "#16264a", 0.55), w),
        waterLight: mix3(P.waterLight, mix(P.waterLight, "#ffc494", 0.35), mix(P.waterLight, "#6b86b8", 0.5), w),
        road: mix3(P.road, mix(P.road, "#f0aa72", 0.28), mix(P.road, "#2b3a63", 0.55), w),
        foliageTint: mix3("#ffffff", "#ffd0a8", "#8f9cd0", w),
      };
    }
    function drawGround(ctx, env, pr) {
      var w = env.weights;
      var gc = groundColors(w);
      var hz = env.horizon;
      var gg = ctx.createLinearGradient(0, hz, 0, H);
      gg.addColorStop(0, gc.far);
      gg.addColorStop(0.35, mix(gc.far, gc.near, 0.55));
      gg.addColorStop(1, gc.near);
      ctx.fillStyle = gg;
      ctx.fillRect(0, hz - 1, W, H - hz + 1);
      // 纸纹
      ctx.save();
      ctx.beginPath(); ctx.rect(0, hz, W, H - hz); ctx.clip();
      grainOver(ctx, 0, hz, W, H - hz, 0.42);
      // 地面等高纸层线
      var stepZ = 230;
      var first = Math.ceil((env.camZ + 120) / stepZ) * stepZ;
      ctx.strokeStyle = "rgba(50,30,12,0.075)";
      ctx.lineWidth = 1.3;
      for (var z = first; z < env.camZ + 2800; z += stepZ) {
        ctx.beginPath();
        var started = false;
        for (var xi = -1500; xi <= 1500; xi += 150) {
          var p = pr(xi + env.camX, 0, z);
          if (!p) continue;
          if (!started) { ctx.moveTo(p.x, p.y); started = true; } else ctx.lineTo(p.x, p.y);
        }
        ctx.stroke();
      }
      // 地面纸片斑块（深浅不一的大块纸色，让地面不单调）
      drawGroundPatches(ctx, env, pr, gc);
      // 散落的落叶 / 石子
      drawGroundLeaves(ctx, env, pr);
      // 农田块
      for (var fi = 0; fi < fields.length; fi++) drawField(ctx, fields[fi], env, pr, gc);
      // 河流
      if (riverCfg) drawRiver(ctx, env, pr, gc);
      // 小路
      if (roadOn) drawRoad(ctx, env, pr, gc);
      ctx.restore();
    }
    var groundPatches = [];
    var groundLeaves = [];
    (function () {
      var r = rngFrom(seed ^ 0x3c3c5a5a);
      for (var i = 0; i < 20; i++) {
        groundPatches.push({
          z: (r() * 1.08 - 0.02) * ROUTE_LEN,
          x: (r() - 0.5) * 1000 * latK,
          rx: (36 + r() * 74) * latK, rz: 42 + r() * 86,
          tone: r(),
          seed: Math.floor(r() * 9999),
        });
      }
      for (var j = 0; j < 56; j++) {
        var wz = (r() * 1.06 - 0.02) * ROUTE_LEN;
        var side = r() > 0.5 ? 1 : -1;
        groundLeaves.push({
          z: wz, x: pathXw(wz) + side * (28 + r() * 150) * latK,
          size: 3 + r() * 4.5, rot: r() * TAU,
          color: pick(P.particles || P.foliage, r),
        });
      }
    })();
    function drawGroundPatches(ctx, env, pr, gc) {
      var list = groundPatches.slice().sort(function (a, b) { return b.z - a.z; });
      for (var i = 0; i < list.length; i++) {
        var g = list[i];
        if (g.z < env.camZ + 90 || g.z > env.camZ + 2300) continue;
        var pts = [];
        for (var k = 0; k < 12; k++) {
          var a = (k / 12) * TAU;
          var wob = 1 + 0.12 * Math.sin(k * 2.3 + g.seed);
          var pp = pr(g.x + Math.cos(a) * g.rx * wob, 0, g.z + Math.sin(a) * g.rz * wob);
          if (pp) pts.push(pp);
        }
        if (pts.length < 5) continue;
        ctx.beginPath();
        ctx.moveTo((pts[0].x + pts[pts.length - 1].x) / 2, (pts[0].y + pts[pts.length - 1].y) / 2);
        for (var q = 0; q < pts.length; q++) {
          var nq = pts[(q + 1) % pts.length];
          ctx.quadraticCurveTo(pts[q].x, pts[q].y, (pts[q].x + nq.x) / 2, (pts[q].y + nq.y) / 2);
        }
        ctx.closePath();
        ctx.fillStyle = g.tone > 0.5 ? "rgba(255,226,170,0.22)" : "rgba(105,66,26,0.13)";
        ctx.fill();
      }
    }
    function drawGroundLeaves(ctx, env, pr) {
      for (var i = 0; i < groundLeaves.length; i++) {
        var l = groundLeaves[i];
        if (l.z < env.camZ + 70 || l.z > env.camZ + 1500) continue;
        var p = pr(l.x, 0, l.z);
        if (!p) continue;
        if (p.s < 0.45) continue;
        ctx.save();
        ctx.translate(p.x, p.y);
        ctx.rotate(l.rot);
        ctx.globalAlpha = 0.72;
        ctx.fillStyle = l.color;
        ctx.beginPath();
        ctx.ellipse(0, 0, l.size * p.s * 1.5, l.size * p.s * 0.62, 0, 0, TAU);
        ctx.fill();
        ctx.restore();
      }
    }
    function drawField(ctx, f, env, pr, gc) {
      var zs = f.cz - f.hd, ze = f.cz + f.hd;
      if (ze < env.camZ + 60) return;
      var corners = [
        pr(f.cx - f.hw, 0, zs), pr(f.cx + f.hw, 0, zs),
        pr(f.cx + f.hw, 0, ze), pr(f.cx - f.hw, 0, ze),
      ];
      if (corners.some(function (c) { return !c; })) return;
      ctx.save();
      ctx.beginPath();
      ctx.moveTo(corners[0].x, corners[0].y);
      for (var i = 1; i < 4; i++) ctx.lineTo(corners[i].x, corners[i].y);
      ctx.closePath();
      ctx.fillStyle = "rgba(0,0,0,0.06)";
      ctx.save(); ctx.translate(0, 4); ctx.fill(); ctx.restore();
      ctx.fillStyle = f.color;
      ctx.fill();
      ctx.strokeStyle = shade(f.color, -0.25);
      ctx.lineWidth = 1.6;
      ctx.stroke();
      if (f.crop) {
        ctx.save(); ctx.clip();
        ctx.strokeStyle = rgba(f.crop, 0.7);
        ctx.lineWidth = 1.6;
        for (var row = 0; row < 7; row++) {
          var rz = zs + ((ze - zs) * (row + 0.5)) / 7;
          ctx.beginPath();
          var a = pr(f.cx - f.hw * 0.86, 0, rz), b = pr(f.cx + f.hw * 0.86, 0, rz);
          if (a && b) { ctx.moveTo(a.x, a.y); ctx.lineTo(b.x, b.y); }
          ctx.stroke();
        }
        ctx.restore();
      }
      ctx.restore();
    }
    function riverCenter(z) {
      var k = (riverCfg.offset + 30 + Math.sin(z * 0.0011 + ph1 * 0.7) * 34 + Math.sin(z * 0.0038 + ph2) * 8) * latK;
      return riverCfg.side * k;
    }
    function drawRiver(ctx, env, pr, gc) {
      var z0 = env.camZ + 55, z1 = env.camZ + 3000;
      var step = 105;
      var left = [], right = [], leftIn = [], rightIn = [];
      for (var z = z0; z <= z1; z += step) {
        var cx = riverCenter(z);
        var hw = (riverCfg.width / 2) * latK * (0.85 + 0.15 * Math.sin(z * 0.004));
        var a = pr(cx - hw, 0, z), b = pr(cx + hw, 0, z);
        var c = pr(cx - hw * 0.55, 0, z), d = pr(cx + hw * 0.55, 0, z);
        if (!a || !b) continue;
        left.push(a); right.push(b); leftIn.push(c); rightIn.push(d);
      }
      if (left.length < 2) return;
      ctx.save();
      // 河岸（纸层阴影）
      ctx.beginPath();
      for (var bi = 0; bi < left.length; bi++) {
        var bb = left[bi];
        if (bi === 0) ctx.moveTo(bb.x - 5 * bb.s, bb.y + 2 * bb.s);
        else ctx.lineTo(bb.x - 5 * bb.s, bb.y + 2 * bb.s);
      }
      for (var bj = right.length - 1; bj >= 0; bj--) {
        var bc = right[bj];
        ctx.lineTo(bc.x + 5 * bc.s, bc.y + 2 * bc.s);
      }
      ctx.closePath();
      ctx.fillStyle = "rgba(46,30,14,0.22)";
      ctx.fill();
      ctx.beginPath();
      ctx.moveTo(left[0].x, left[0].y);
      for (var i = 1; i < left.length; i++) ctx.lineTo(left[i].x, left[i].y);
      for (var j = right.length - 1; j >= 0; j--) ctx.lineTo(right[j].x, right[j].y);
      ctx.closePath();
      ctx.fillStyle = gc.water;
      ctx.fill();
      ctx.strokeStyle = shade(mix(gc.water, "#2a241a", 0.35), -0.2);
      ctx.lineWidth = 2.2;
      ctx.lineJoin = "round";
      ctx.stroke();
      // 浅色水带
      ctx.beginPath();
      ctx.moveTo(leftIn[0].x, leftIn[0].y);
      for (var a = 1; a < leftIn.length; a++) ctx.lineTo(leftIn[a].x, leftIn[a].y);
      for (var b = rightIn.length - 1; b >= 0; b--) ctx.lineTo(rightIn[b].x, rightIn[b].y);
      ctx.closePath();
      ctx.fillStyle = gc.waterLight;
      ctx.globalAlpha = 0.55;
      ctx.fill();
      ctx.globalAlpha = 1;
      // 水波
      var wr = rngFrom(seed ^ 0x77aabbcc);
      ctx.strokeStyle = "rgba(255,255,255,0.5)";
      ctx.lineCap = "round";
      for (var w = 0; w < 34; w++) {
        var wz = (wr() * (ROUTE_LEN + 500)) % (ROUTE_LEN + 500);
        var woff = (wr() - 0.5) * riverCfg.width * 0.7 * latK;
        var wl = 14 + wr() * 26;
        var wzp = wz + env.clock * 10;
        if (wzp < env.camZ + 80 || wzp > env.camZ + 1900) continue;
        var wxc = riverCenter(wzp) + woff;
        var pa = pr(wxc - wl / 2, 0, wzp), pb = pr(wxc + wl / 2, 0, wzp);
        if (!pa || !pb) continue;
        ctx.lineWidth = Math.max(1, 1.8 * pa.s);
        ctx.beginPath();
        ctx.moveTo(pa.x, pa.y - 1);
        ctx.quadraticCurveTo((pa.x + pb.x) / 2, pa.y - 1 - 2.4 * pa.s * (0.5 + 0.5 * Math.sin(env.clock * 2 + w)), pb.x, pb.y - 1);
        ctx.stroke();
      }
      ctx.restore();
    }
    function drawRoad(ctx, env, pr, gc) {
      var z0 = env.camZ + 45, z1 = env.camZ + 2650;
      var step = 90;
      var L = [], R = [];
      for (var z = z0; z <= z1; z += step) {
        var cx = pathXw(z);
        var hw = 27 * latK;
        var a = pr(cx - hw, 0, z), b = pr(cx + hw, 0, z);
        if (!a || !b) continue;
        L.push(a); R.push(b);
      }
      if (L.length < 2) return;
      ctx.save();
      ctx.beginPath();
      ctx.moveTo(L[0].x, L[0].y);
      for (var i = 1; i < L.length; i++) ctx.lineTo(L[i].x, L[i].y);
      for (var j = R.length - 1; j >= 0; j--) ctx.lineTo(R[j].x, R[j].y);
      ctx.closePath();
      ctx.fillStyle = gc.road;
      ctx.fill();
      ctx.strokeStyle = shade(gc.road, -0.22);
      ctx.lineWidth = 2;
      ctx.stroke();
      // 路面石板虚线
      ctx.fillStyle = "rgba(255,255,255,0.34)";
      var sp = 110;
      var startZ = Math.ceil((env.camZ + 100) / sp) * sp;
      for (var sz = startZ; sz < env.camZ + 2000; sz += sp) {
        var sx = pathXw(sz);
        var p = pr(sx, 0, sz);
        if (!p) continue;
        ctx.beginPath();
        ctx.ellipse(p.x, p.y, 11 * p.s * latK, 3.2 * p.s * latK, 0, 0, TAU);
        ctx.fill();
      }
      ctx.restore();
    }

    // ---------- 主角绘制 ----------
    function hs(ctx, pathFn, fill, opt) {
      opt = opt || {};
      ctx.beginPath(); pathFn(ctx);
      ctx.fillStyle = fill; ctx.fill();
      if (opt.stroke !== false) {
        ctx.strokeStyle = opt.edge || shade(fill, -0.32);
        ctx.lineWidth = opt.lw || 1.8;
        ctx.lineJoin = "round"; ctx.lineCap = "round";
        ctx.stroke();
      }
    }
    function hRound(ctx, x, y, w, h, r, fill, opt) {
      hs(ctx, function (p) { pRoundRect(p, x, y, w, h, r); }, fill, opt);
    }
    function hCircle(ctx, cx, cy, r, fill, opt) {
      hs(ctx, function (p) { pCircle(p, cx, cy, r); }, fill, opt);
    }
    function hEllipse(ctx, cx, cy, rx, ry, fill, opt, rot) {
      hs(ctx, function (p) { pEllipse(p, cx, cy, rx, ry, rot || 0); }, fill, opt);
    }
    function hLine(ctx, x1, y1, x2, y2, color, lw) {
      ctx.save();
      ctx.beginPath(); ctx.moveTo(x1, y1); ctx.lineTo(x2, y2);
      ctx.strokeStyle = color; ctx.lineWidth = lw || 2.2; ctx.lineCap = "round";
      ctx.stroke();
      ctx.restore();
    }
    function face(ctx, ex, ey, r, opt) {
      opt = opt || {};
      hCircle(ctx, ex, ey, r, "#2f2620", { stroke: false });
      hCircle(ctx, ex + r * 0.35, ey - r * 0.35, r * 0.36, "#ffffff", { stroke: false });
      if (opt.blush !== false) {
        ctx.save();
        ctx.globalAlpha = 0.45;
        hCircle(ctx, ex - 7, ey + 6, 3.4, "#ef8e86", { stroke: false });
        ctx.restore();
      }
    }

    function drawHeroBody(ctx, env) {
      var kind = hero.kind;
      var bodyColor = hero.color || "";
      var nightGlow = env.weights.night + env.weights.dusk * 0.45;
      var phase = env.heroZ / 34;
      var swing = Math.sin(phase);
      var moving = env.moving;
      var bob = (Math.abs(Math.cos(phase)) * 4.5 * moving) + Math.sin(env.clock * 2.3) * 1.1 * (1 - moving);
      ctx.save();
      ctx.translate(0, -bob);

      if (kind === "fox") {
        var foxCol = bodyColor || "#d97a35";
        // 尾巴
        ctx.save();
        ctx.translate(-22, -38);
        ctx.rotate(-0.28 + Math.sin(phase * 0.5) * 0.12);
        hs(ctx, function (p) { pBlob(p, -18, 0, 27, 13, 11, 0.12); }, foxCol);
        hs(ctx, function (p) { pCircle(p, -41, -3, 8); }, "#f6ecd9", { shadow: false });
        ctx.restore();
        // 后腿 / 前腿
        var l1 = swing * 6 * moving, l2 = -swing * 6 * moving;
        hRound(ctx, -20 + l1, -22, 9, 24, 4, shade(foxCol, -0.42));
        hRound(ctx, 10 + l2, -22, 9, 24, 4, shade(foxCol, -0.42));
        hRound(ctx, -8 + l2, -22, 9, 24, 4, shade(foxCol, -0.28));
        hRound(ctx, 22 + l1, -22, 9, 24, 4, shade(foxCol, -0.28));
        // 身体
        hEllipse(ctx, 4, -42, 28, 21, foxCol);
        hEllipse(ctx, 12, -36, 17, 13, "#f6ecd9", { stroke: false });
        // 头
        hCircle(ctx, 26, -66, 17, foxCol);
        // 耳朵
        hs(ctx, function (p) { pPoly(p, [[14, -78], [17, -98], [27, -81]]); }, foxCol);
        hs(ctx, function (p) { pPoly(p, [[28, -82], [39, -99], [42, -76]]); }, foxCol);
        hs(ctx, function (p) { pPoly(p, [[17, -84], [19, -94], [24, -85]]); }, "#f6d5c2", { stroke: false });
        // 颊毛 / 鼻
        hs(ctx, function (p) { pPoly(p, [[36, -64], [50, -60], [36, -54]]); }, "#f6ecd9", { stroke: false });
        hCircle(ctx, 48, -60, 2.6, "#2f2620", { stroke: false });
        face(ctx, 31, -67, 3.2);
        // 围巾（绕在脖子上，尾巴飘在身后）
        hRound(ctx, 6, -57, 30, 8, 4, "#c94f3a", { lw: 1.4 });
        ctx.save();
        ctx.translate(8, -53);
        ctx.rotate(0.42 + Math.sin(phase * 2) * 0.26);
        hRound(ctx, -20, -3, 22, 7, 3.5, "#c94f3a", { lw: 1.4 });
        ctx.restore();
      } else if (kind === "rabbit") {
        var rc = bodyColor || "#f2e8da";
        var hop = Math.max(0, Math.sin(phase)) * 7 * moving;
        ctx.translate(0, -hop);
        hCircle(ctx, -22, -32, 8, "#fbf7ef");
        hEllipse(ctx, 0, -34, 24, 22, rc);
        hRound(ctx, -16, -24, 10, 15 + hop * 0.3, 5, shade(rc, -0.12), { lw: 1.5 });
        hRound(ctx, 6, -24, 10, 15 + hop * 0.3, 5, shade(rc, -0.12), { lw: 1.5 });
        hCircle(ctx, 16, -64, 16, rc);
        // 长耳
        ctx.save(); ctx.rotate(-0.12 + Math.sin(phase) * 0.1);
        hRound(ctx, 6, -96, 9, 30, 4.5, rc);
        hRound(ctx, 8, -90, 4, 20, 2, "#f2b7bd", { stroke: false });
        ctx.restore();
        ctx.save(); ctx.rotate(0.16 - Math.sin(phase) * 0.1);
        hRound(ctx, 19, -96, 9, 30, 4.5, rc);
        hRound(ctx, 21, -90, 4, 20, 2, "#f2b7bd", { stroke: false });
        ctx.restore();
        face(ctx, 22, -66, 3);
        hCircle(ctx, 30, -59, 2, "#e59aa0", { stroke: false });
        hRound(ctx, 8, -52, 14, 6, 3, "#c94f3a", { lw: 1.2 });
      } else if (kind === "bear") {
        var bc = bodyColor || "#8a5f3f";
        var l1b = swing * 5 * moving, l2b = -swing * 5 * moving;
        hRound(ctx, -16 + l1b, -22, 12, 23, 5, shade(bc, -0.15));
        hRound(ctx, 8 + l2b, -22, 12, 23, 5, shade(bc, -0.15));
        hEllipse(ctx, 0, -44, 25, 24, bc);
        hEllipse(ctx, 2, -40, 15, 15, "#d9bf9e", { stroke: false });
        hCircle(ctx, 12, -70, 17, bc);
        hCircle(ctx, 0, -84, 6.5, bc);
        hCircle(ctx, 24, -84, 6.5, bc);
        hEllipse(ctx, 22, -64, 9, 7, "#d9bf9e", { stroke: false });
        hCircle(ctx, 26, -66, 2.6, "#2f2620", { stroke: false });
        face(ctx, 16, -72, 3);
        hRound(ctx, -6, -58, 16, 6, 3, "#4f7a6a", { lw: 1.2 });
      } else if (kind === "cat") {
        var cc = bodyColor || "#8f8f9c";
        var tailWave = Math.sin(phase * 0.8) * 8;
        ctx.save();
        ctx.translate(-22, -26);
        ctx.rotate(-0.5 + tailWave * 0.03);
        hRound(ctx, -18, -8, 22, 8, 4, shade(cc, -0.08));
        ctx.restore();
        var c1 = swing * 5 * moving, c2 = -swing * 5 * moving;
        hRound(ctx, -12 + c1, -22, 9, 23, 4, shade(cc, -0.2));
        hRound(ctx, 8 + c2, -22, 9, 23, 4, shade(cc, -0.2));
        hEllipse(ctx, 0, -42, 22, 20, cc);
        hCircle(ctx, 16, -64, 15, cc);
        hs(ctx, function (p) { pPoly(p, [[4, -74], [7, -91], [16, -78]]); }, cc);
        hs(ctx, function (p) { pPoly(p, [[17, -78], [26, -91], [29, -73]]); }, cc);
        face(ctx, 21, -66, 2.8);
        hCircle(ctx, 28, -60, 1.8, "#e59aa0", { stroke: false });
        hLine(ctx, 26, -60, 36, -58, "rgba(50,40,30,0.55)", 1);
        hLine(ctx, 26, -58, 36, -55, "rgba(50,40,30,0.55)", 1);
        hRound(ctx, 4, -52, 14, 5, 2.5, "#d67a4a", { lw: 1.1 });
      } else if (kind === "deer") {
        var dc = bodyColor || "#c08a55";
        var d1 = swing * 6 * moving, d2 = -swing * 6 * moving;
        hLine(ctx, -16 + d1, -32, -18 + d1, -4, "#6d4b33", 4.4);
        hLine(ctx, -8 + d2, -32, -6 + d2, -4, "#6d4b33", 4.4);
        hLine(ctx, 12 + d2, -32, 12 + d2, -4, "#6d4b33", 4.4);
        hLine(ctx, 20 + d1, -32, 22 + d1, -4, "#6d4b33", 4.4);
        hEllipse(ctx, 2, -44, 26, 17, dc);
        hRound(ctx, 18, -70, 13, 30, 6, dc);
        hCircle(ctx, 28, -74, 12, dc);
        hLine(ctx, 24, -84, 18, -104, "#6d4b33", 2.6);
        hLine(ctx, 20, -96, 10, -100, "#6d4b33", 2.2);
        hLine(ctx, 30, -84, 36, -104, "#6d4b33", 2.6);
        hLine(ctx, 33, -96, 43, -99, "#6d4b33", 2.2);
        hs(ctx, function (p) { pPoly(p, [[10, -78], [3, -86], [14, -84]]); }, dc);
        hCircle(ctx, 26, -66, 3, "#f4e7cf", { stroke: false });
        hCircle(ctx, 16, -52, 2.6, "#f4e7cf", { stroke: false });
        hCircle(ctx, 38, -72, 2.2, "#2f2620", { stroke: false });
        face(ctx, 31, -76, 2.6);
      } else if (kind === "bird") {
        var yc = bodyColor || "#6fa8d9";
        var hopB = Math.max(0, Math.sin(phase)) * 8 * moving;
        ctx.translate(0, -hopB);
        hLine(ctx, -4, -16, -4, 0, "#d98a3a", 2.6);
        hLine(ctx, 6, -16, 6, 0, "#d98a3a", 2.6);
        hEllipse(ctx, 0, -40, 22, 20, yc);
        hEllipse(ctx, 4, -36, 12, 13, "#f6e6c4", { stroke: false });
        hCircle(ctx, 16, -58, 13, yc);
        var wing = Math.sin(phase * 1.2) * 0.7 * moving;
        ctx.save(); ctx.translate(-4, -42); ctx.rotate(wing);
        hEllipse(ctx, -10, 2, 14, 8, shade(yc, -0.14), {}, -0.3);
        ctx.restore();
        hs(ctx, function (p) { pPoly(p, [[27, -58], [40, -54], [27, -50]]); }, "#e8a23c", { lw: 1.3 });
        face(ctx, 20, -60, 2.6);
        hLine(ctx, -20, -34, -32, -40, shade(yc, -0.2), 4);
      } else {
        // kid
        var coat = bodyColor || "#c0553a";
        var l1k = swing * 6 * moving, l2k = -swing * 6 * moving;
        // 腿
        hRound(ctx, -12 + l1k, -30, 10, 30, 4, "#4a5670");
        hRound(ctx, 4 + l2k, -30, 10, 30, 4, "#4a5670");
        hRound(ctx, -14 + l1k, -8, 14, 9, 4.5, "#6b4a35", { lw: 1.4 });
        hRound(ctx, 2 + l2k, -8, 14, 9, 4.5, "#6b4a35", { lw: 1.4 });
        // 外套
        hs(ctx, function (p) { pRoundRect(p, -19, -72, 38, 46, 12); }, coat);
        // 手臂
        var arm = swing * 0.5 * moving;
        ctx.save(); ctx.translate(-12, -64); ctx.rotate(-0.25 - arm);
        hRound(ctx, -16, -5, 18, 9, 4.5, shade(coat, -0.08), { lw: 1.4 });
        ctx.restore();
        ctx.save(); ctx.translate(12, -64); ctx.rotate(0.25 + arm);
        hRound(ctx, -2, -5, 18, 9, 4.5, shade(coat, -0.08), { lw: 1.4 });
        // 手 / 灯笼
        if (nightGlow > 0.2) {
          hLine(ctx, 26, 2, 30, 14, "#4a3a2c", 1.6);
          hRound(ctx, 23, 14, 14, 17, 4, "#f6cf6e", { lw: 1.4, edge: "#8a6432" });
          hRound(ctx, 21, 11, 18, 4, 2, "#4a3a2c", { lw: 1.2 });
          hLine(ctx, 30, 31, 30, 36, "#c0563a", 2);
        }
        ctx.restore();
        // 围巾
        hRound(ctx, -15, -78, 30, 8, 4, "#f0d9a8", { lw: 1.4 });
        ctx.save(); ctx.translate(-14, -74); ctx.rotate(0.3 + Math.sin(phase * 2) * 0.28);
        hRound(ctx, -16, -3, 18, 7, 3.5, "#f0d9a8", { lw: 1.4 });
        ctx.restore();
        // 头
        hCircle(ctx, 2, -94, 17, "#f6d3b0");
        // 毛线帽
        ctx.beginPath(); ctx.arc(2, -96, 17.6, Math.PI * 1.02, Math.PI * 1.98); ctx.closePath();
        hs(ctx, function (p) { p.arc(2, -96, 17.6, Math.PI * 1.02, Math.PI * 1.98); p.closePath(); }, "#3f6c8f");
        hRound(ctx, -17, -100, 38, 8, 4, "#32587a", { lw: 1.4 });
        hCircle(ctx, 2, -116, 5, "#f0d9a8");
        // 头发
        hEllipse(ctx, 0, -88, 12, 6, "#5a4030", { stroke: false });
        face(ctx, 8, -92, 3);
        // 笑
        ctx.beginPath(); ctx.arc(10, -86, 4, 0.15, Math.PI * 0.8); ctx.strokeStyle = "#7a5a48"; ctx.lineWidth = 1.5; ctx.stroke();
      }
      ctx.restore();
    }

    function drawHero(ctx, env, pr) {
      var hx = pathXw(env.heroZ);
      var p = pr(hx, 0, env.heroZ);
      if (!p) return;
      // 影子
      ctx.save();
      ctx.globalAlpha = 0.26;
      ctx.fillStyle = "#20140a";
      ctx.beginPath();
      ctx.ellipse(p.x, p.y, 34 * p.s * hero.scale, 9 * p.s * hero.scale, 0, 0, TAU);
      ctx.fill();
      ctx.restore();
      var k = p.s * hero.scale;
      ctx.save();
      ctx.translate(p.x, p.y);
      ctx.scale(k * env.facing, k);
      drawHeroBody(ctx, env);
      ctx.restore();
      // 夜晚灯笼光晕
      var glowK = env.weights.night + env.weights.dusk * 0.4;
      if (hero.kind === "kid" && glowK > 0.2) {
        ctx.save();
        ctx.globalCompositeOperation = "lighter";
        var gx = p.x + 30 * k * env.facing, gy = p.y - 62 * k;
        var gr = ctx.createRadialGradient(gx, gy, 2, gx, gy, 70 * k);
        gr.addColorStop(0, "rgba(255,204,110," + 0.5 * glowK + ")");
        gr.addColorStop(1, "rgba(255,204,110,0)");
        ctx.fillStyle = gr;
        ctx.fillRect(gx - 80 * k, gy - 80 * k, 160 * k, 160 * k);
        ctx.restore();
      }
    }

    // ---------- 场景渲染主函数 ----------
    function renderScene(ctx, env) {
      var w = env.weights;
      var pr = projector(env);
      ctx.clearRect(0, 0, W, H);

      // 1) 天空背景（按权重交叉淡入）
      TIME_KEYS.forEach(function (tk) {
        var wt = w[tk];
        if (wt <= 0.004) return;
        ctx.globalAlpha = clamp(wt, 0, 1);
        ctx.drawImage(buildBackdrop(tk), 0, 0, W, H);
      });
      ctx.globalAlpha = 1;

      // 2) 星星闪烁（夜晚）
      if (w.night > 0.02) {
        var sr = rngFrom(seed ^ 0x5151);
        ctx.save();
        ctx.globalCompositeOperation = "lighter";
        for (var si = 0; si < 26; si++) {
          var sx = sr() * W, sy = sr() * HORIZON * 0.8;
          var tw = 0.5 + 0.5 * Math.sin(env.clock * (1.5 + sr() * 2.5) + si);
          var rr = 0.8 + sr() * 1.6;
          ctx.globalAlpha = w.night * tw * 0.9;
          ctx.fillStyle = "#fff6cf";
          ctx.beginPath(); ctx.arc(sx, sy, rr + tw * 0.6, 0, TAU); ctx.fill();
        }
        ctx.restore();
      }

      // 3) 动态云
      if (cloudsDyn.length) {
        var cloudCol = { day: "#fbf6e6", dusk: "#f5c59b", night: "#56659a" };
        cloudsDyn.forEach(function (c, i) {
          var cw = W * c.w, ch = cw * 0.36;
          var x = ((c.x + env.clock * c.speed - env.camZ * 0.00004) % 1.25 + 1.25) % 1.25 * (W + cw * 2) - cw;
          var y = HORIZON * c.y;
          var key = w.day >= w.dusk && w.day >= w.night ? "day" : w.dusk >= w.night ? "dusk" : "night";
          ctx.save();
          ctx.globalAlpha = key === "night" ? 0.5 : 0.82;
          ctx.beginPath(); cloudShape(ctx, x, y, cw, ch, null);
          ctx.fillStyle = cloudCol[key]; ctx.fill();
          ctx.strokeStyle = shade(cloudCol[key], -0.16); ctx.lineWidth = 2; ctx.stroke();
          ctx.restore();
        });
      }

      // 4) 飞鸟（白天 / 黄昏）
      if (w.day + w.dusk > 0.05) {
        birds.forEach(function (b, i) {
          var bx = ((b.x + env.clock * b.speed) % 1.2) * (W * 1.1) - W * 0.05;
          var by = HORIZON * b.y + Math.sin(env.clock * 1.4 + b.phase) * 8;
          var flap = Math.sin(env.clock * 7 + b.phase) * 0.6;
          var bs = H * 0.016 * b.size;
          ctx.save();
          ctx.strokeStyle = "rgba(70,55,45," + (0.55 * (w.day + w.dusk)) + ")";
          ctx.lineWidth = 2.4 * b.size;
          ctx.lineCap = "round";
          ctx.beginPath();
          ctx.moveTo(bx - bs * 1.6, by - bs * (0.5 + flap));
          ctx.quadraticCurveTo(bx - bs * 0.5, by - bs * 0.2, bx, by);
          ctx.quadraticCurveTo(bx + bs * 0.5, by - bs * 0.2, bx + bs * 1.6, by - bs * (0.5 + flap));
          ctx.stroke();
          ctx.restore();
        });
      }

      // 5) 地面
      drawGround(ctx, env, pr);

      // 6) 道具 + 主角（按深度排序；远物先画再叠雾）
      var items = [];
      for (var i = 0; i < props.length; i++) items.push(props[i]);
      for (var j = 0; j < decor.length; j++) items.push(decor[j]);
      items.sort(function (a, b) { return b.worldZ - a.worldZ; });

      var glows = [];
      var HAZE_Z = 1000;

      function drawItem(it, isHero) {
        if (isHero) { drawHero(ctx, env, pr); return; }
        var dz = it.worldZ - env.camZ;
        if (dz < 40) return;
        var spr = sprite(it.type, it.variant, it);
        if (!spr) return;
        var base = pr(it.worldX, 0, it.worldZ);
        if (!base) return;
        var s = base.s;
        var wPx = spr.ww * it.size * s;
        // 太小的跳过（省性能）
        if (wPx < 3 || base.x < -wPx - 40 || base.x > W + wPx + 40) return;
        var pop = it.decor ? 1 : clamp((env.heroZ - it.triggerZ) / POP_DIST, 0, 1);
        if (pop <= 0) return;
        var bounce = it.decor ? 1 : easeOutBack(pop);
        var bobOff = 0;
        if (it.float) bobOff = Math.sin(env.clock * 1.3 + (it.idx || 0)) * 3.5;
        var baseY = base.y + bobOff * s;
        var hPxFull = spr.wh * it.size * s;
        var hPx = hPxFull * Math.max(0.02, bounce);

        // 地面阴影
        ctx.save();
        ctx.globalAlpha = 0.24 * clamp(pop * 1.4, 0, 1);
        ctx.fillStyle = "#1e1208";
        ctx.beginPath();
        ctx.ellipse(base.x, base.y + 2, wPx * 0.42, Math.max(2, wPx * 0.085), 0, 0, TAU);
        ctx.fill();
        ctx.restore();

        // 未完全立起时：平铺的纸片轮廓
        if (pop < 1) {
          var flatK = clamp(0.15 + 0.12 * (1 - pop), 0.1, 0.28);
          ctx.save();
          ctx.globalAlpha = clamp((1 - pop) * 1.1, 0, 1) * 0.85;
          ctx.translate(base.x, base.y + 1);
          ctx.scale(1, flatK);
          ctx.drawImage(spr.canvas, -wPx / 2, -hPxFull, wPx, hPxFull);
          ctx.restore();
        }

        ctx.drawImage(spr.canvas, base.x - wPx / 2, baseY - hPx, wPx, hPx);

        // 火焰动态叠加
        if (it.type === "campfire" && pop > 0.5) {
          var fl = 0.8 + 0.2 * Math.sin(env.clock * 11 + (it.idx || 0));
          var fx = base.x, fy = baseY - hPx * 0.52;
          ctx.save();
          ctx.globalCompositeOperation = "lighter";
          ctx.beginPath();
          ctx.moveTo(fx, fy - 22 * s * fl);
          ctx.quadraticCurveTo(fx + 10 * s, fy - 4 * s, fx + 6 * s, fy + 4 * s);
          ctx.quadraticCurveTo(fx - 8 * s, fy + 6 * s, fx - 6 * s, fy - 2 * s);
          ctx.closePath();
          ctx.fillStyle = "rgba(255,170,60,0.85)";
          ctx.fill();
          ctx.restore();
        }
        // 风车叶片（动态）
        if (it.type === "windmill" && pop > 0.5) {
          var hubX = base.x;
          var hubY = baseY - hPx * (1 - (0.68 / spr.wh));
          var popScale = hPx / hPxFull;
          drawWindmillBlades(ctx, hubX, hubY, s * it.size * popScale * 1.0 * latK, mix("#e8dcc0", "#f7efd9", 0.4), env.clock * 0.9 + (it.idx || 0));
        }
        // 发光点（窗户 / 路灯 / 篝火）
        if (spr.glows.length && pop > 0.6) {
          var glowK = w.night * 1.0 + w.dusk * 0.38;
          if (glowK > 0.05) {
            for (var g = 0; g < spr.glows.length; g++) {
              var gl = spr.glows[g];
              var gx = base.x - wPx / 2 + (gl.x / spr.ww) * wPx;
              var gy = baseY - hPx + (gl.y / spr.wh) * hPx;
              glows.push({ x: gx, y: gy, r: (gl.r / spr.ww) * wPx * 1.9, k: glowK, flicker: 1 + 0.09 * Math.sin(env.clock * 5 + g * 1.7 + (it.idx || 0)) });
            }
          }
        }
      }

      var heroItem = { worldZ: env.heroZ, hero: true };
      var all = items.slice();
      // 找到主角插入点（按世界 z 降序）
      var inserted = false;
      for (var k = 0; k < all.length; k++) {
        // 远于主角的物件先画：props 数组按 z 降序，这里用惰性判断
      }
      // 分两段绘制：远物件 → 雾 → 近物件（含主角按 z 插入）
      var farItems = [], nearItems = [];
      for (var f = 0; f < all.length; f++) {
        if (all[f].worldZ - env.camZ > HAZE_Z) farItems.push(all[f]);
        else nearItems.push(all[f]);
      }
      for (var fi = 0; fi < farItems.length; fi++) drawItem(farItems[fi], false);
      // 雾（从地平线向下渐隐）
      var fogG = ctx.createLinearGradient(0, env.horizon, 0, env.horizon + H * 0.34);
      var fogCol = mix(w.day >= w.night ? P.skyDay[2] : P.skyNight[2], "#ffffff", 0.1);
      fogG.addColorStop(0, rgba(fogCol, 0.56));
      fogG.addColorStop(0.45, rgba(fogCol, 0.18));
      fogG.addColorStop(1, rgba(fogCol, 0));
      ctx.fillStyle = fogG;
      ctx.fillRect(0, env.horizon, W, H * 0.34);
      // 近物件 + 主角
      var heroDrawn = false;
      for (var ni = 0; ni < nearItems.length; ni++) {
        if (!heroDrawn && nearItems[ni].worldZ < env.heroZ) {
          drawHero(ctx, env, pr);
          heroDrawn = true;
        }
        drawItem(nearItems[ni], false);
      }
      if (!heroDrawn) drawHero(ctx, env, pr);

      // 7) 前景草叶条（比近景更快地划过）
      var fg = getFgTile();
      var off = ((env.camZ * 1.35) % fg.width + fg.width) % fg.width;
      ctx.save();
      ctx.globalAlpha = 0.96;
      ctx.drawImage(fg, -off, H - fg.height);
      ctx.drawImage(fg, fg.width - off, H - fg.height);
      ctx.restore();

      // 8) 光照叠加（白天暖光 / 黄昏橙光 / 夜晚蓝暗）
      if (w.day > 0.01) {
        ctx.save();
        ctx.globalAlpha = w.day;
        var dg = ctx.createLinearGradient(0, 0, W * 0.8, H);
        dg.addColorStop(0, "rgba(255,238,196,0.14)");
        dg.addColorStop(0.6, "rgba(255,238,196,0.02)");
        dg.addColorStop(1, "rgba(80,40,10,0.10)");
        ctx.fillStyle = dg;
        ctx.fillRect(0, 0, W, H);
        ctx.restore();
      }
      if (w.dusk > 0.01) {
        ctx.save();
        ctx.globalAlpha = w.dusk;
        var kg = ctx.createLinearGradient(0, 0, W * 0.4, H);
        kg.addColorStop(0, "rgba(255,138,70,0.20)");
        kg.addColorStop(0.55, "rgba(255,150,80,0.05)");
        kg.addColorStop(1, "rgba(40,18,40,0.22)");
        ctx.fillStyle = kg;
        ctx.fillRect(0, 0, W, H);
        ctx.restore();
      }
      if (w.night > 0.01) {
        ctx.save();
        ctx.globalAlpha = w.night;
        ctx.fillStyle = "rgba(14,22,56,0.46)";
        ctx.fillRect(0, 0, W, H);
        ctx.restore();
      }

      // 9) 发光（窗户 / 路灯 / 篝火）
      if (glows.length) {
        ctx.save();
        ctx.globalCompositeOperation = "lighter";
        for (var gi = 0; gi < glows.length; gi++) {
          var gg2 = glows[gi];
          var gr2 = Math.max(4, gg2.r) * gg2.flicker;
          var rad = ctx.createRadialGradient(gg2.x, gg2.y, 0, gg2.x, gg2.y, gr2);
          rad.addColorStop(0, "rgba(255,206,118," + 0.62 * gg2.k + ")");
          rad.addColorStop(0.45, "rgba(255,170,80," + 0.22 * gg2.k + ")");
          rad.addColorStop(1, "rgba(255,160,60,0)");
          ctx.fillStyle = rad;
          ctx.fillRect(gg2.x - gr2, gg2.y - gr2, gr2 * 2, gr2 * 2);
        }
        ctx.restore();
      }

      // 10) 粒子：落叶 / 花瓣 / 雪 / 花粉 / 光尘 + 萤火虫
      if (weather !== "none" && particles.length) {
        for (var pi = 0; pi < particles.length; pi++) {
          var pt = particles[pi];
          var yy = ((pt.y0 + env.clock * pt.vy) % 1.12) - 0.06;
          var xx = ((pt.x0 + env.clock * pt.vx + Math.sin(env.clock * 0.8 + pt.sway) * 0.02 - env.camZ * 0.00003) % 1.1 + 1.1) % 1.1 - 0.05;
          var px = xx * W, py = yy * H * 0.95;
          if (weather === "snow") {
            ctx.save();
            ctx.globalAlpha = 0.78;
            ctx.fillStyle = "#ffffff";
            ctx.beginPath(); ctx.arc(px, py, (1.4 + pt.size * 2.2) * (H / 720), 0, TAU); ctx.fill();
            ctx.restore();
          } else if (weather === "glow") {
            ctx.save();
            ctx.globalCompositeOperation = "lighter";
            ctx.globalAlpha = 0.5 + 0.4 * Math.sin(env.clock * 2 + pt.sway);
            var pg = ctx.createRadialGradient(px, py, 0, px, py, 7 + pt.size * 5);
            pg.addColorStop(0, "rgba(255,236,160,0.9)");
            pg.addColorStop(1, "rgba(255,220,120,0)");
            ctx.fillStyle = pg;
            ctx.fillRect(px - 14, py - 14, 28, 28);
            ctx.restore();
          } else {
            ctx.save();
            ctx.translate(px, py);
            ctx.rotate(pt.rot + env.clock * pt.vr);
            ctx.globalAlpha = weather === "pollen" ? 0.55 : 0.82;
            ctx.fillStyle = pt.color;
            ctx.beginPath();
            if (weather === "pollen") ctx.arc(0, 0, 1.6 + pt.size, 0, TAU);
            else ctx.ellipse(0, 0, (4 + pt.size * 4) * (H / 720), (1.8 + pt.size * 1.6) * (H / 720), 0, 0, TAU);
            ctx.fill();
            ctx.strokeStyle = "rgba(60,30,10,0.25)";
            ctx.lineWidth = 0.9;
            if (weather !== "pollen") ctx.stroke();
            ctx.restore();
          }
        }
      }
      // 夜晚萤火虫
      if (w.night > 0.15) {
        ctx.save();
        ctx.globalCompositeOperation = "lighter";
        var fr = rngFrom(seed ^ 0xf1ef1e);
        for (var fi2 = 0; fi2 < 12; fi2++) {
          var fx = (0.08 + fr() * 0.84) * W + Math.sin(env.clock * (0.6 + fr()) + fi2) * W * 0.03;
          var fy = (env.horizon + 0.12 * H) + fr() * H * 0.55 + Math.cos(env.clock * (0.5 + fr()) + fi2 * 2) * H * 0.03;
          var blink = 0.35 + 0.65 * Math.abs(Math.sin(env.clock * (1.2 + fr()) + fi2 * 1.3));
          var fg2 = ctx.createRadialGradient(fx, fy, 0, fx, fy, 10 * (H / 720));
          fg2.addColorStop(0, "rgba(236,255,160," + 0.85 * blink * w.night + ")");
          fg2.addColorStop(0.4, "rgba(200,255,120," + 0.3 * blink * w.night + ")");
          fg2.addColorStop(1, "rgba(180,255,120,0)");
          ctx.fillStyle = fg2;
          ctx.fillRect(fx - 14, fy - 14, 28, 28);
        }
        ctx.restore();
      }

      // 11) 暗角 + 纸纹
      var vg = ctx.createRadialGradient(W / 2, H * 0.46, Math.min(W, H) * 0.32, W / 2, H * 0.5, Math.max(W, H) * 0.76);
      vg.addColorStop(0, "rgba(0,0,0,0)");
      vg.addColorStop(1, "rgba(16,10,4,0.36)");
      ctx.fillStyle = vg;
      ctx.fillRect(0, 0, W, H);
      grainOver(ctx, 0, 0, W, H, 0.12);

      // 12) 标题 / 字幕（仅成片）
      if (!env.explore) drawOverlayText(ctx, env);
    }

    // ---------- 字幕 / 标题 ----------
    var captionsInput = Array.isArray(input.captions) ? input.captions : [];
    var captions = captionsInput
      .filter(function (c) { return c && String(c.text || "").trim(); })
      .map(function (c) {
        var t = clamp(Number(c.t) || 0, 0, duration);
        var until = isSet(c.until) ? clamp(Number(c.until), t, duration + 1) : Math.min(duration, t + 2.8);
        return { t: t, until: until, text: String(c.text).trim().slice(0, 120) };
      });
    var showTitle = input.showTitle !== false && !!String(input.title || "").trim() && duration >= 4;

    function drawPaperTag(ctx, text, cx, y, opts) {
      opts = opts || {};
      var fontSize = Math.round(H * (opts.big ? 0.036 : 0.032));
      ctx.save();
      ctx.font = "600 " + fontSize + "px \"PingFang SC\", \"Hiragino Sans GB\", \"Microsoft YaHei\", \"Noto Sans CJK SC\", sans-serif";
      ctx.textBaseline = "middle";
      var maxW = W * (opts.maxW || 0.8);
      var lines = wrapText(ctx, text, maxW);
      var lh = fontSize * 1.42;
      var tw = 0;
      for (var i = 0; i < lines.length; i++) tw = Math.max(tw, ctx.measureText(lines[i]).width);
      var padX = fontSize * 0.85, padY = fontSize * 0.5;
      var boxW = tw + padX * 2, boxH = lines.length * lh + padY * 2 - (lh - fontSize);
      var x = opts.align === "left" ? cx : cx - boxW / 2;
      var top = y - boxH / 2;
      // 纸签阴影 + 纸签 + 边
      ctx.fillStyle = "rgba(30,16,6,0.28)";
      roundRectFill(ctx, x + 3, top + 4, boxW, boxH, 10);
      ctx.fillStyle = opts.bg || "rgba(250,242,222,0.94)";
      roundRectFill(ctx, x, top, boxW, boxH, 10);
      ctx.strokeStyle = opts.edge || "rgba(120,84,44,0.55)";
      ctx.lineWidth = 2;
      ctx.beginPath(); roundRectPath(ctx, x, top, boxW, boxH, 10); ctx.stroke();
      ctx.fillStyle = opts.color || "#3f2c1c";
      ctx.textAlign = "center";
      for (var l = 0; l < lines.length; l++) {
        ctx.fillText(lines[l], x + boxW / 2, top + padY + lh * l + fontSize * 0.5 + fontSize * 0.02);
      }
      ctx.restore();
    }
    function wrapText(ctx, text, maxW) {
      var out = [];
      var paras = String(text).split(/\n+/);
      for (var p = 0; p < paras.length; p++) {
        var line = "";
        var chars = Array.from(paras[p]);
        for (var i = 0; i < chars.length; i++) {
          var test = line + chars[i];
          if (ctx.measureText(test).width > maxW && line) {
            out.push(line);
            line = chars[i];
          } else line = test;
        }
        if (line) out.push(line);
      }
      return out.slice(0, 3);
    }
    function roundRectPath(ctx, x, y, w, h, r) {
      r = Math.min(r, w / 2, h / 2);
      ctx.moveTo(x + r, y);
      ctx.lineTo(x + w - r, y); ctx.quadraticCurveTo(x + w, y, x + w, y + r);
      ctx.lineTo(x + w, y + h - r); ctx.quadraticCurveTo(x + w, y + h, x + w - r, y + h);
      ctx.lineTo(x + r, y + h); ctx.quadraticCurveTo(x, y + h, x, y + h - r);
      ctx.lineTo(x, y + r); ctx.quadraticCurveTo(x, y, x + r, y);
      ctx.closePath();
    }
    function roundRectFill(ctx, x, y, w, h, r) {
      ctx.beginPath(); roundRectPath(ctx, x, y, w, h, r); ctx.fill();
    }
    function drawOverlayText(ctx, env) {
      var t = env.clock;
      if (showTitle) {
        var a = smooth(0.25, 0.6, t) * (1 - smooth(2.0, 2.5, t));
        if (a > 0.01) {
          ctx.save();
          ctx.globalAlpha = a;
          drawPaperTag(ctx, String(input.title).trim().slice(0, 30), 28, H * 0.105, { align: "left", maxW: 0.5 });
          ctx.restore();
        }
      }
      for (var i = 0; i < captions.length; i++) {
        var c = captions[i];
        var ca = smooth(c.t, c.t + 0.35, t) * (1 - smooth(c.until - 0.35, c.until, t));
        if (ca <= 0.01) continue;
        ctx.save();
        ctx.globalAlpha = ca;
        drawPaperTag(ctx, c.text, W / 2, H * 0.89, {});
        ctx.restore();
      }
    }

    // ---------- 成片渲染 ----------
    function heroWorldZAt(t) {
      var p = clamp(t / duration, 0, 1);
      var q = p < 0.85 ? (p / 0.85) * 0.915 : 0.915 + 0.085 * Math.sin(((p - 0.85) / 0.15) * Math.PI / 2);
      return lerp(hero.start, hero.end, q) * ROUTE_LEN;
    }
    function movingAt(t) {
      var p = clamp(t / duration, 0, 1);
      return 1 - smooth(0.84, 0.95, p);
    }
    function renderFrame(t) {
      var canvas = document.getElementById("stage");
      var ctx = canvas.getContext("2d");
      var weights = timeWeightsAt(t);
      var hz = heroWorldZAt(t);
      var env = makeEnv(hz, weights, t, { facing: 1, moving: movingAt(t), explore: false });
      renderScene(ctx, env);
    }

    // ---------- 互动探索模式 ----------
    var ex = {
      heroZ: hero.start * ROUTE_LEN,
      facing: 1,
      keys: {},
      clock: 0,
      timeIdx: 0,
      weights: { day: 1, dusk: 0, night: 0 },
      target: { day: 1, dusk: 0, night: 0 },
      ctx: null,
    };
    function timeWeightsOfIdx(idx) {
      return Object.assign({}, TIME_WEIGHT[TIME_KEYS[((idx % 3) + 3) % 3]]);
    }
    function cycleTime() {
      ex.timeIdx = (ex.timeIdx + 1) % 3;
      ex.target = timeWeightsOfIdx(ex.timeIdx);
    }
    function exploreCtx() {
      var canvas = document.getElementById("stage");
      if (!canvas) return null;
      return canvas.getContext("2d");
    }
    function exploreEnv() {
      var moving = (ex.keys.left || ex.keys.right) ? 1 : 0;
      return makeEnv(ex.heroZ, ex.weights, ex.clock, { facing: ex.facing, moving: moving, explore: true });
    }
    function renderExplore() {
      var ctx = exploreCtx();
      if (!ctx) return;
      renderScene(ctx, exploreEnv());
    }
    function updateExplore(dt) {
      dt = clamp(dt, 0, 0.1);
      ex.clock += dt;
      var dir = (ex.keys.right ? 1 : 0) - (ex.keys.left ? 1 : 0);
      if (dir) {
        ex.heroZ = clamp(ex.heroZ + dir * 235 * dt, 0.01 * ROUTE_LEN, 0.99 * ROUTE_LEN);
        ex.facing = dir;
      }
      var rate = Math.min(1, dt * 2.4);
      ex.weights.day += (ex.target.day - ex.weights.day) * rate;
      ex.weights.dusk += (ex.target.dusk - ex.weights.dusk) * rate;
      ex.weights.night += (ex.target.night - ex.weights.night) * rate;
    }
    function onExploreKey(key, down) {
      var k = String(key || "").toLowerCase();
      if (k === "arrowleft" || k === "a") { ex.keys.left = !!down; return true; }
      if (k === "arrowright" || k === "d") { ex.keys.right = !!down; return true; }
      if (down && (k === " " || k === "spacebar" || k === "t")) { cycleTime(); return true; }
      if (down && (k === "arrowup" || k === "w")) { ex.heroZ = clamp(ex.heroZ + 90, 0.01 * ROUTE_LEN, 0.99 * ROUTE_LEN); ex.facing = 1; return true; }
      if (down && (k === "arrowdown" || k === "s")) { ex.heroZ = clamp(ex.heroZ - 90, 0.01 * ROUTE_LEN, 0.99 * ROUTE_LEN); ex.facing = -1; return true; }
      return false;
    }
    var exploreApi = {
      hint: "点击画面后：← → / A D 移动角色 · 空格 / T 或点击画面切换 白天 / 黄昏 / 月夜",
      enter: function () {
        ex.heroZ = hero.start * ROUTE_LEN;
        ex.keys = {};
        ex.clock = 0;
        ex.timeIdx = 0;
        ex.weights = { day: 1, dusk: 0, night: 0 };
        ex.target = { day: 1, dusk: 0, night: 0 };
        renderExplore();
      },
      exit: function () {},
      update: updateExplore,
      render: renderExplore,
      onKey: onExploreKey,
      onPointer: function () { cycleTime(); },
    };

    return window.ForgeAnim.define({
      width: W,
      height: H,
      fps: fps,
      duration: duration,
      title: String(input.title || "").slice(0, 60),
      style: "papercraft",
      renderFrame: renderFrame,
      explore: exploreApi,
    });
  }

  window.ForgePaper = {
    version: "1.0.0",
    define: define,
    palettes: Object.keys(PALETTES),
  };
})();
