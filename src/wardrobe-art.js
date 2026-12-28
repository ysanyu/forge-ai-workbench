// 懒人电子衣柜 · 超现实艺术拼贴立体模特（纯 Canvas 2D 绘制，无图片素材依赖）
// 风格：达达 / 超现实杂志拼贴 —— 撕纸边缘、半调网点、错位几何、剪报文字条、古典无面人台 + 纸片拼接关节点，
// 透视棋盘格舞台 + 圆柱展台 + 布光渐变塑造「立体」体积感；选中的衣物抠图以「纸娃娃拼贴」方式即时上身
// （本地 drawImage 合成，不调用任何生图 / 融合模型，点击即出，无需等待）。

export const WARDROBE_ART = { w: 720, h: 920 };

/** 衣服上身落位盒（逻辑坐标 720×920）。 */
export const SLOT_BOXES = {
  upper: { cx: 360, top: 250, maxW: 384, maxH: 328, rot: -0.018 },
  dress: { cx: 360, top: 244, maxW: 356, maxH: 552, rot: 0 },
  outer: { cx: 360, top: 242, maxW: 410, maxH: 358, rot: 0.016 },
  pants: { cx: 360, top: 464, maxW: 320, maxH: 352, rot: 0 },
  skirt: { cx: 360, top: 464, maxW: 336, maxH: 286, rot: 0 },
  shoes: { cx: 360, bottom: 846, maxW: 270, maxH: 122, rot: 0.01 },
  bag: { cx: 562, top: 444, maxW: 152, maxH: 214, rot: 0.1 },
  accNeck: { cx: 360, top: 252, maxW: 164, maxH: 78, rot: 0 },
  accWrist: { cx: 474, top: 536, maxW: 98, maxH: 98, rot: 0 },
  accEar: { cx: 430, top: 134, maxW: 72, maxH: 88, rot: 0 },
  accDefault: { cx: 194, top: 304, maxW: 128, maxH: 128, rot: -0.1 },
};

const C = {
  paper: "#f2e8d4", paperLight: "#fbf5e6", paperShade: "#e3d5ba",
  ink: "#241f2c", inkSoft: "#3b3345",
  coral: "#e9553f", coralDark: "#c23b2c",
  cobalt: "#3350b5", cobaltDark: "#243a8c",
  butter: "#f0bd45", butterDark: "#c9922b",
  jade: "#2f8068", blush: "#f3a9b9", lilac: "#b897e6", sky: "#a9d6e8",
  skinHi: "#fff9ee", skin: "#f0dfc6", skinShade: "#c8ac8d", skinDeep: "#a28367",
};

function clamp(v, a, b) { return Math.max(a, Math.min(b, v)); }
function lerp(a, b, t) { return a + (b - a) * t; }
function rng(seed) {
  let a = (Number(seed) || 1) >>> 0;
  return function () {
    a |= 0; a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function rr(ctx, x, y, w, h, r) {
  r = Math.min(r, w / 2, h / 2);
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.lineTo(x + w - r, y); ctx.quadraticCurveTo(x + w, y, x + w, y + r);
  ctx.lineTo(x + w, y + h - r); ctx.quadraticCurveTo(x + w, y + h, x + w - r, y + h);
  ctx.lineTo(x + r, y + h); ctx.quadraticCurveTo(x, y + h, x, y + h - r);
  ctx.lineTo(x, y + r); ctx.quadraticCurveTo(x, y, x + r, y);
  ctx.closePath();
}

function poly(ctx, pts) {
  ctx.beginPath();
  ctx.moveTo(pts[0][0], pts[0][1]);
  for (let i = 1; i < pts.length; i += 1) ctx.lineTo(pts[i][0], pts[i][1]);
  ctx.closePath();
}

/** 撕纸矩形：四条边带不规则锯齿。 */
function tornRect(ctx, x, y, w, h, amp, seed) {
  const r = rng(seed || 7);
  const pts = [];
  const stepX = 26, stepY = 22;
  for (let px = x; px <= x + w; px += stepX) pts.push([px + (r() - 0.5) * 5, y + (r() - 0.5) * amp * 2]);
  for (let py = y; py <= y + h; py += stepY) pts.push([x + w + (r() - 0.5) * amp * 2, py + (r() - 0.5) * 5]);
  for (let px = x + w; px >= x; px -= stepX) pts.push([px + (r() - 0.5) * 5, y + h + (r() - 0.5) * amp * 2]);
  for (let py = y + h; py >= y; py -= stepY) pts.push([x + (r() - 0.5) * amp * 2, py + (r() - 0.5) * 5]);
  poly(ctx, pts);
}

function starPath(ctx, cx, cy, r1, r2, n, rot) {
  n = n || 5; rot = rot === undefined ? -Math.PI / 2 : rot;
  ctx.beginPath();
  for (let i = 0; i < n * 2; i += 1) {
    const r = i % 2 ? r2 : r1;
    const a = rot + (i * Math.PI) / n;
    const x = cx + Math.cos(a) * r, y = cy + Math.sin(a) * r;
    if (i === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y);
  }
  ctx.closePath();
}

function tape(ctx, cx, cy, w, h, rot, color) {
  ctx.save();
  ctx.translate(cx, cy);
  ctx.rotate(rot || 0);
  const r = rng(Math.round((cx * 31 + cy * 17) % 9973) + 3);
  const pts = [];
  pts.push([-w / 2 - 3 + r() * 3, -h / 2]);
  pts.push([w / 2 + 3 - r() * 3, -h / 2]);
  for (let yy = -h / 2; yy <= h / 2; yy += 5) pts.push([w / 2 + (r() - 0.5) * 5, yy]);
  pts.push([w / 2 + 3 - r() * 3, h / 2]);
  pts.push([-w / 2 - 3 + r() * 3, h / 2]);
  for (let yy = h / 2; yy >= -h / 2; yy -= 5) pts.push([-w / 2 + (r() - 0.5) * 5, yy]);
  ctx.shadowColor = "rgba(30,20,16,0.22)";
  ctx.shadowBlur = 5;
  ctx.shadowOffsetY = 2;
  poly(ctx, pts);
  ctx.fillStyle = color || "rgba(247,238,216,0.86)";
  ctx.fill();
  ctx.shadowColor = "transparent";
  ctx.strokeStyle = "rgba(90,70,45,0.22)";
  ctx.lineWidth = 1;
  ctx.stroke();
  ctx.restore();
}

function halftone(ctx, cx, cy, rx, ry, color, step, dotR) {
  ctx.save();
  ctx.beginPath();
  ctx.ellipse(cx, cy, rx, ry, 0, 0, Math.PI * 2);
  ctx.clip();
  ctx.fillStyle = color;
  for (let y = cy - ry; y <= cy + ry; y += step) {
    const row = Math.round((y - cy) / step);
    for (let x = cx - rx + (row % 2 ? step / 2 : 0); x <= cx + rx; x += step) {
      ctx.beginPath();
      ctx.arc(x, y, dotR, 0, Math.PI * 2);
      ctx.fill();
    }
  }
  ctx.restore();
}

function capsule(ctx, ax, ay, bx, by, r, opt) {
  opt = opt || {};
  const ang = Math.atan2(by - ay, bx - ax);
  const len = Math.hypot(bx - ax, by - ay);
  ctx.save();
  ctx.translate(ax, ay);
  ctx.rotate(ang);
  const grad = ctx.createLinearGradient(0, -r, 0, r);
  grad.addColorStop(0, opt.hi || C.skinHi);
  grad.addColorStop(0.34, opt.base || C.skin);
  grad.addColorStop(0.8, opt.shade || C.skinShade);
  grad.addColorStop(1, opt.deep || C.skinDeep);
  ctx.strokeStyle = grad;
  ctx.lineWidth = r * 2;
  ctx.lineCap = "round";
  ctx.beginPath();
  ctx.moveTo(0, 0);
  ctx.lineTo(len, 0);
  ctx.stroke();
  // 高光条（圆柱感）
  ctx.strokeStyle = "rgba(255,255,255,0.5)";
  ctx.lineWidth = Math.max(2, r * 0.3);
  ctx.beginPath();
  ctx.moveTo(Math.min(r * 0.5, len * 0.3), -r * 0.45);
  ctx.lineTo(Math.max(len - r * 0.4, len * 0.6), -r * 0.45);
  ctx.stroke();
  // 轮廓暗边
  ctx.strokeStyle = "rgba(60,42,30,0.28)";
  ctx.lineWidth = 1.6;
  ctx.beginPath();
  ctx.moveTo(Math.min(r * 0.4, len * 0.3), r * 0.92);
  ctx.lineTo(Math.max(len - r * 0.3, len * 0.6), r * 0.92);
  ctx.stroke();
  ctx.restore();
}

function jointPin(ctx, x, y, r) {
  ctx.save();
  const g = ctx.createRadialGradient(x - r * 0.3, y - r * 0.35, r * 0.15, x, y, r);
  g.addColorStop(0, "#ffe6a1");
  g.addColorStop(0.55, C.butter);
  g.addColorStop(1, "#a87422");
  ctx.beginPath();
  ctx.arc(x, y, r, 0, Math.PI * 2);
  ctx.fillStyle = g;
  ctx.fill();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = Math.max(1.6, r * 0.24);
  ctx.stroke();
  ctx.beginPath();
  ctx.moveTo(x - r * 0.42, y); ctx.lineTo(x + r * 0.42, y);
  ctx.moveTo(x, y - r * 0.42); ctx.lineTo(x, y + r * 0.42);
  ctx.strokeStyle = "rgba(36,31,44,0.72)";
  ctx.lineWidth = Math.max(1.2, r * 0.16);
  ctx.stroke();
  ctx.restore();
}

function drawBackdrop(ctx, W, H, t, px, py) {
  // 1) 底纸 + 暖光
  ctx.fillStyle = C.paper;
  ctx.fillRect(0, 0, W, H);
  let g = ctx.createRadialGradient(W * 0.5, H * 0.34, 40, W * 0.5, H * 0.44, H * 0.78);
  g.addColorStop(0, "rgba(255,250,234,0.78)");
  g.addColorStop(1, "rgba(242,232,212,0)");
  ctx.fillStyle = g;
  ctx.fillRect(0, 0, W, H);
  // 纸纤维
  const r = rng(20261228);
  ctx.strokeStyle = "rgba(120,95,60,0.08)";
  ctx.lineWidth = 1;
  for (let i = 0; i < 26; i += 1) {
    const x = r() * W, y = r() * H, l = 20 + r() * 50;
    ctx.beginPath();
    ctx.moveTo(x, y);
    ctx.lineTo(x + l * (0.6 + r() * 0.5), y + (r() - 0.5) * 8);
    ctx.stroke();
  }

  // 2) 左侧钴蓝撕纸竖条
  const strip = [];
  strip.push([-20, -20]);
  strip.push([84, -20]);
  const rr1 = rng(101);
  for (let y = 20; y <= 760; y += 38) strip.push([84 + (rr1() - 0.5) * 20, y]);
  strip.push([86, 790]);
  strip.push([-20, 790]);
  ctx.save();
  ctx.shadowColor = "rgba(30,20,16,0.28)";
  ctx.shadowBlur = 14;
  ctx.shadowOffsetX = 6;
  ctx.shadowOffsetY = 8;
  poly(ctx, strip);
  ctx.fillStyle = C.cobalt;
  ctx.fill();
  ctx.restore();
  poly(ctx, strip);
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 3;
  ctx.stroke();
  halftone(ctx, 40, 640, 70, 130, "rgba(255,250,238,0.34)", 13, 2.2);
  ctx.save();
  ctx.globalAlpha = 0.38;
  ctx.fillStyle = C.paperLight;
  for (let y = 30; y < 520; y += 58) {
    ctx.save();
    ctx.translate(46, y);
    ctx.rotate(-Math.PI / 2);
    ctx.font = "800 15px 'Avenir Next', 'PingFang SC', sans-serif";
    ctx.fillText("SURREAL COLLAGE · ATELIER", 0, 0);
    ctx.restore();
  }
  ctx.restore();

  // 3) 右上珊瑚拱门（通往天空的超现实门）
  ctx.save();
  ctx.shadowColor = "rgba(30,20,16,0.26)";
  ctx.shadowBlur = 16;
  ctx.shadowOffsetX = 6;
  ctx.shadowOffsetY = 9;
  ctx.beginPath();
  ctx.moveTo(474, 352);
  ctx.lineTo(474, 166);
  ctx.arc(592, 166, 118, Math.PI, 0);
  ctx.lineTo(710, 352);
  ctx.closePath();
  ctx.fillStyle = C.paperLight;
  ctx.fill();
  ctx.restore();
  ctx.save();
  ctx.beginPath();
  ctx.moveTo(486, 344);
  ctx.lineTo(486, 168);
  ctx.arc(592, 168, 106, Math.PI, 0);
  ctx.lineTo(698, 344);
  ctx.closePath();
  ctx.fillStyle = C.coral;
  ctx.fill();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 3;
  ctx.stroke();
  ctx.restore();
  // 拱门小窗：天空 + 太阳 + 云 + 网点
  ctx.save();
  ctx.beginPath();
  ctx.moveTo(516, 330);
  ctx.lineTo(516, 176);
  ctx.arc(592, 176, 76, Math.PI, 0);
  ctx.lineTo(668, 330);
  ctx.closePath();
  ctx.clip();
  const skyG = ctx.createLinearGradient(0, 100, 0, 334);
  skyG.addColorStop(0, C.sky);
  skyG.addColorStop(1, "#f8e8c8");
  ctx.fillStyle = skyG;
  ctx.fillRect(510, 96, 164, 240);
  ctx.beginPath();
  ctx.arc(632, 168, 30, 0, Math.PI * 2);
  ctx.fillStyle = C.butter;
  ctx.fill();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 2.2;
  ctx.stroke();
  ctx.beginPath();
  ctx.arc(560, 206, 24, 0, Math.PI * 2);
  ctx.arc(582, 196, 30, 0, Math.PI * 2);
  ctx.arc(606, 210, 22, 0, Math.PI * 2);
  ctx.fillStyle = "#fffaf0";
  ctx.fill();
  ctx.strokeStyle = "rgba(36,31,44,0.55)";
  ctx.lineWidth = 2;
  ctx.stroke();
  ctx.fillStyle = C.jade;
  ctx.beginPath();
  ctx.ellipse(590, 334, 90, 26, 0, 0, Math.PI * 2);
  ctx.fill();
  halftone(ctx, 590, 320, 90, 26, "rgba(36,31,44,0.22)", 11, 2);
  for (let i = 0; i < 8; i += 1) {
    starPath(ctx, 528 + (i * 37) % 132, 130 + (i * 23) % 70, 4, 1.6, 4);
    ctx.fillStyle = C.ink;
    ctx.fill();
  }
  ctx.restore();
  // 窗框 + 台阶
  ctx.save();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 3.4;
  ctx.beginPath();
  ctx.moveTo(516, 330);
  ctx.lineTo(516, 176);
  ctx.arc(592, 176, 76, Math.PI, 0);
  ctx.lineTo(668, 330);
  ctx.stroke();
  ctx.fillStyle = C.paperLight;
  ctx.fillRect(478, 342, 228, 20);
  ctx.strokeRect(478, 342, 228, 20);
  ctx.fillStyle = C.cobaltDark;
  ctx.fillRect(490, 362, 204, 10);
  ctx.restore();

  // 4) 左上撕纸 + 超现实之眼
  ctx.save();
  ctx.translate(0, py * 6);
  ctx.shadowColor = "rgba(30,20,16,0.24)";
  ctx.shadowBlur = 14;
  ctx.shadowOffsetX = 5;
  ctx.shadowOffsetY = 8;
  ctx.translate(0, -0);
  tornRect(ctx, 16 + px * 4, 66, 252, 194, 6, 33);
  ctx.fillStyle = C.butter;
  ctx.fill();
  ctx.shadowColor = "transparent";
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 3;
  ctx.stroke();
  // 眼睛
  ctx.save();
  ctx.translate(142 + px * 2, 162);
  ctx.rotate(-0.06);
  ctx.beginPath();
  ctx.moveTo(-76, 0);
  ctx.quadraticCurveTo(0, -56, 76, 0);
  ctx.quadraticCurveTo(0, 56, -76, 0);
  ctx.closePath();
  ctx.fillStyle = "#fffaf0";
  ctx.fill();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 4;
  ctx.stroke();
  ctx.save();
  ctx.beginPath();
  ctx.moveTo(-76, 0);
  ctx.quadraticCurveTo(0, -56, 76, 0);
  ctx.quadraticCurveTo(0, 56, -76, 0);
  ctx.closePath();
  ctx.clip();
  ctx.beginPath();
  ctx.arc(4, 0, 34, 0, Math.PI * 2);
  ctx.fillStyle = C.cobalt;
  ctx.fill();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 3;
  ctx.stroke();
  ctx.beginPath();
  ctx.arc(4, 0, 15, 0, Math.PI * 2);
  ctx.fillStyle = C.ink;
  ctx.fill();
  ctx.beginPath();
  ctx.arc(14, -12, 7, 0, Math.PI * 2);
  ctx.fillStyle = "#fffaf0";
  ctx.fill();
  ctx.restore();
  for (let i = 0; i < 5; i += 1) {
    const a = -2.5 + i * 0.24;
    ctx.beginPath();
    ctx.moveTo(Math.cos(a) * 78, Math.sin(a) * 52);
    ctx.lineTo(Math.cos(a) * 98, Math.sin(a) * 66 - 4);
    ctx.strokeStyle = C.ink;
    ctx.lineWidth = 3;
    ctx.lineCap = "round";
    ctx.stroke();
  }
  ctx.restore();
  tape(ctx, 250, 92, 62, 18, 0.42);
  ctx.restore();

  // 5) 右侧半调圆（网点）+ 小拼贴碎片
  ctx.save();
  ctx.translate(px * 5, 0);
  ctx.beginPath();
  ctx.arc(614, 436, 92, 0, Math.PI * 2);
  ctx.fillStyle = "rgba(243,169,185,0.55)";
  ctx.fill();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 3;
  ctx.stroke();
  halftone(ctx, 614, 436, 90, 90, "rgba(233,85,63,0.72)", 14, 3.4);
  ctx.beginPath();
  ctx.arc(614, 436, 92, 0, Math.PI * 2);
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 3;
  ctx.stroke();
  ctx.restore();

  // 6) 左侧阶梯（通向虚无的楼梯）
  ctx.save();
  ctx.translate(px * 3, 0);
  for (let i = 4; i >= 0; i -= 1) {
    const x = 18 + i * 48;
    const topY = 690 - i * 42;
    ctx.fillStyle = i % 2 ? C.paperLight : C.butter;
    ctx.fillRect(x, topY - 14, 62, 14);
    ctx.strokeStyle = C.ink;
    ctx.lineWidth = 2.6;
    ctx.strokeRect(x, topY - 14, 62, 14);
    const fg = ctx.createLinearGradient(0, topY, 0, topY + 54);
    fg.addColorStop(0, i % 2 ? C.cobalt : C.coral);
    fg.addColorStop(1, i % 2 ? C.cobaltDark : C.coralDark);
    ctx.fillStyle = fg;
    ctx.fillRect(x, topY, 62, 54);
    ctx.strokeRect(x, topY, 62, 54);
  }
  ctx.restore();

  // 7) 透视棋盘格地板
  const HZ = 676;
  ctx.save();
  ctx.fillStyle = "#eadcc2";
  ctx.fillRect(0, HZ, W, H - HZ);
  const rows = 5;
  const VPx = 360, VPy = 586;
  for (let i = 0; i < rows; i += 1) {
    const t0 = i / rows, t1 = (i + 1) / rows;
    const y0 = HZ + (H - HZ) * Math.pow(t0, 1.45);
    const y1 = HZ + (H - HZ) * Math.pow(t1, 1.45);
    const cols = 8;
    for (let j = 0; j < cols; j += 1) {
      const f = (yy) => (yy - VPy) / (H - VPy);
      const xl0 = VPx - (VPx - (-520)) * f(y0);
      const xr0 = VPx + (VPx + 520) * f(y0);
      const xl1 = VPx - (VPx - (-520)) * f(y1);
      const xr1 = VPx + (VPx + 520) * f(y1);
      const w0 = (xr0 - xl0) / cols, w1 = (xr1 - xl1) / cols;
      const j0 = j + (i % 2 ? 0 : 0);
      const dark = (i + j) % 2 === 0;
      ctx.beginPath();
      ctx.moveTo(xl0 + j0 * w0, y0);
      ctx.lineTo(xl0 + (j0 + 1) * w0, y0);
      ctx.lineTo(xl1 + (j0 + 1) * w1, y1);
      ctx.lineTo(xl1 + j0 * w1, y1);
      ctx.closePath();
      ctx.fillStyle = dark ? `rgba(38,32,46,${lerp(0.34, 0.78, Math.min(1, t1 * 1.1))})` : `rgba(252,246,232,${lerp(0.3, 0.85, Math.min(1, t1))})`;
      ctx.fill();
    }
  }
  ctx.fillStyle = "rgba(36,31,44,0.16)";
  const depthG = ctx.createLinearGradient(0, HZ, 0, H);
  depthG.addColorStop(0, "rgba(36,31,44,0.14)");
  depthG.addColorStop(0.35, "rgba(36,31,44,0)");
  depthG.addColorStop(1, "rgba(36,31,44,0.22)");
  ctx.fillStyle = depthG;
  ctx.fillRect(0, HZ, W, H - HZ);
  ctx.restore();
  // 地平线纸边
  ctx.save();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 3.2;
  ctx.beginPath();
  ctx.moveTo(0, HZ);
  ctx.lineTo(W, HZ);
  ctx.stroke();
  ctx.strokeStyle = "rgba(255,250,238,0.65)";
  ctx.lineWidth = 1.4;
  ctx.beginPath();
  ctx.moveTo(0, HZ + 3.4);
  ctx.lineTo(W, HZ + 3.4);
  ctx.stroke();
  ctx.restore();

  // 8) 中央背后：撕纸新闻条（从人台腰后穿过）
  ctx.save();
  ctx.translate(360 + px * 4, 486);
  ctx.rotate(-0.065);
  ctx.shadowColor = "rgba(30,20,16,0.2)";
  ctx.shadowBlur = 12;
  ctx.shadowOffsetX = 4;
  ctx.shadowOffsetY = 6;
  tornRect(ctx, -318, -34, 636, 68, 5, 77);
  ctx.fillStyle = "rgba(252,247,236,0.96)";
  ctx.fill();
  ctx.shadowColor = "transparent";
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 2.6;
  ctx.stroke();
  const tr = rng(55);
  ctx.fillStyle = "rgba(36,31,44,0.5)";
  for (let k = 0; k < 3; k += 1) {
    for (let x = -296; x < 296; x += 16) {
      if (tr() < 0.82) ctx.fillRect(x, -20 + k * 15, 6 + tr() * 9, 4);
    }
  }
  ctx.restore();
}

function drawPedestal(ctx) {
  const PY = 808, RX = 198, RY = 38, PH = 46;
  // 地面投影
  ctx.save();
  ctx.fillStyle = "rgba(26,20,34,0.30)";
  ctx.beginPath();
  ctx.ellipse(360, PY + PH + 16, 238, 46, 0, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();
  // 展台侧面（圆柱）
  ctx.save();
  ctx.beginPath();
  ctx.moveTo(360 - RX, PY);
  ctx.lineTo(360 - RX, PY + PH);
  ctx.ellipse(360, PY + PH, RX, RY, 0, Math.PI, 0, true);
  ctx.lineTo(360 + RX, PY);
  ctx.ellipse(360, PY, RX, RY, 0, 0, Math.PI, false);
  ctx.closePath();
  const sideG = ctx.createLinearGradient(360 - RX, 0, 360 + RX, 0);
  sideG.addColorStop(0, "#4565c9");
  sideG.addColorStop(0.35, C.cobalt);
  sideG.addColorStop(1, C.cobaltDark);
  ctx.fillStyle = sideG;
  ctx.fill();
  ctx.save();
  ctx.clip();
  // 菱形棋盘格花纹
  for (let x = 360 - RX - 40; x < 360 + RX + 40; x += 46) {
    ctx.save();
    ctx.translate(x, PY + 20);
    ctx.rotate(Math.PI / 4);
    ctx.fillStyle = ((Math.round(x / 46) % 2) ? "rgba(255,250,238,0.85)" : "rgba(36,31,44,0.30)");
    ctx.fillRect(-14, -14, 28, 28);
    ctx.restore();
  }
  ctx.restore();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 3.4;
  ctx.stroke();
  ctx.restore();
  // 展台顶面
  ctx.save();
  const topG = ctx.createLinearGradient(360 - RX, PY - RY, 360 + RX, PY + RY);
  topG.addColorStop(0, "#fffaf0");
  topG.addColorStop(0.6, "#f0e2c8");
  topG.addColorStop(1, "#cdb493");
  ctx.beginPath();
  ctx.ellipse(360, PY, RX, RY, 0, 0, Math.PI * 2);
  ctx.fillStyle = topG;
  ctx.fill();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 3.4;
  ctx.stroke();
  ctx.beginPath();
  ctx.ellipse(360, PY, RX - 34, RY - 10, 0, 0, Math.PI * 2);
  ctx.strokeStyle = "rgba(36,31,44,0.24)";
  ctx.lineWidth = 2;
  ctx.setLineDash([7, 8]);
  ctx.stroke();
  ctx.setLineDash([]);
  // 台面贴纸
  starPath(ctx, 198, PY - 4, 12, 5, 5, -0.4);
  ctx.fillStyle = C.coral;
  ctx.fill();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 2;
  ctx.stroke();
  starPath(ctx, 524, PY + 8, 10, 4.2, 4, 0.2);
  ctx.fillStyle = C.butter;
  ctx.fill();
  ctx.stroke();
  ctx.restore();
}

function drawMannequin(ctx) {
  // 脚底接触阴影
  ctx.save();
  ctx.fillStyle = "rgba(26,20,34,0.22)";
  ctx.beginPath();
  ctx.ellipse(360, 816, 118, 16, 0, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();

  // 双腿
  capsule(ctx, 316, 552, 312, 668, 29);
  capsule(ctx, 312, 668, 308, 790, 19);
  capsule(ctx, 404, 552, 410, 672, 29);
  capsule(ctx, 410, 672, 414, 790, 19);
  // 脚
  ctx.save();
  const footG = ctx.createLinearGradient(0, 798, 0, 828);
  footG.addColorStop(0, C.skinHi);
  footG.addColorStop(0.6, C.skin);
  footG.addColorStop(1, C.skinShade);
  ctx.fillStyle = footG;
  ctx.strokeStyle = "rgba(60,42,30,0.3)";
  ctx.lineWidth = 2;
  ctx.beginPath();
  ctx.ellipse(294, 812, 38, 15, -0.13, 0, Math.PI * 2);
  ctx.fill(); ctx.stroke();
  ctx.beginPath();
  ctx.ellipse(428, 812, 38, 15, 0.13, 0, Math.PI * 2);
  ctx.fill(); ctx.stroke();
  ctx.restore();
  // 膝盖 / 脚踝关节钉
  jointPin(ctx, 312, 668, 10.5);
  jointPin(ctx, 410, 672, 10.5);
  jointPin(ctx, 308, 790, 8);
  jointPin(ctx, 414, 790, 8);

  // 骨盆 / 胯
  ctx.save();
  ctx.beginPath();
  ctx.moveTo(284, 496);
  ctx.bezierCurveTo(256, 510, 252, 540, 272, 562);
  ctx.bezierCurveTo(296, 582, 330, 588, 360, 588);
  ctx.bezierCurveTo(390, 588, 424, 582, 448, 562);
  ctx.bezierCurveTo(468, 540, 464, 510, 436, 496);
  ctx.closePath();
  const hipG = ctx.createLinearGradient(252, 0, 468, 0);
  hipG.addColorStop(0, C.skinHi);
  hipG.addColorStop(0.32, C.skin);
  hipG.addColorStop(0.78, C.skinShade);
  hipG.addColorStop(1, C.skinDeep);
  ctx.fillStyle = hipG;
  ctx.fill();
  ctx.strokeStyle = "rgba(60,42,30,0.3)";
  ctx.lineWidth = 2;
  ctx.stroke();
  ctx.save();
  ctx.clip();
  halftone(ctx, 432, 552, 46, 44, "rgba(36,31,44,0.18)", 9, 1.7);
  ctx.restore();
  ctx.restore();

  // 躯干（沙漏造型 3D 渐变）
  ctx.save();
  const torsoPath = function () {
    ctx.beginPath();
    ctx.moveTo(342, 274);
    ctx.bezierCurveTo(318, 278, 296, 288, 282, 306);
    ctx.bezierCurveTo(266, 324, 260, 346, 258, 372);
    ctx.bezierCurveTo(256, 396, 278, 412, 296, 428);
    ctx.bezierCurveTo(304, 440, 310, 450, 312, 462);
    ctx.bezierCurveTo(302, 474, 296, 488, 292, 502);
    ctx.bezierCurveTo(310, 512, 336, 516, 360, 516);
    ctx.bezierCurveTo(384, 516, 410, 512, 428, 502);
    ctx.bezierCurveTo(424, 488, 418, 474, 408, 462);
    ctx.bezierCurveTo(410, 450, 416, 440, 424, 428);
    ctx.bezierCurveTo(442, 412, 464, 396, 462, 372);
    ctx.bezierCurveTo(460, 346, 454, 324, 438, 306);
    ctx.bezierCurveTo(424, 288, 402, 278, 378, 274);
    ctx.closePath();
  };
  torsoPath();
  const torsG = ctx.createLinearGradient(258, 0, 462, 0);
  torsG.addColorStop(0, "#fffaf0");
  torsG.addColorStop(0.26, "#f7ead7");
  torsG.addColorStop(0.58, "#eeddc4");
  torsG.addColorStop(0.85, "#cfb293");
  torsG.addColorStop(1, "#ac8d6e");
  ctx.fillStyle = torsG;
  ctx.fill();
  ctx.strokeStyle = "rgba(60,42,30,0.32)";
  ctx.lineWidth = 2.2;
  ctx.stroke();
  // 躯干上的拼贴：剪报条 + 网点 + 纸贴
  ctx.save();
  torsoPath();
  ctx.clip();
  // 左下网点
  halftone(ctx, 302, 470, 44, 62, "rgba(36,31,44,0.18)", 9, 1.8);
  // 右胸剪报条
  ctx.save();
  ctx.translate(414, 394);
  ctx.rotate(-0.14);
  ctx.fillStyle = "#f8f1df";
  ctx.fillRect(-56, -24, 112, 48);
  ctx.strokeStyle = "rgba(36,31,44,0.5)";
  ctx.lineWidth = 1.6;
  ctx.strokeRect(-56, -24, 112, 48);
  ctx.fillStyle = "rgba(36,31,44,0.6)";
  for (let k = 0; k < 3; k += 1) ctx.fillRect(-46, -14 + k * 11, 78 - k * 18, 4.4);
  ctx.fillStyle = C.coral;
  ctx.fillRect(20, 10, 24, 8);
  ctx.restore();
  // 左胸红圆贴纸
  ctx.beginPath();
  ctx.arc(314, 358, 21, 0, Math.PI * 2);
  ctx.fillStyle = C.coral;
  ctx.fill();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 2.4;
  ctx.stroke();
  ctx.beginPath();
  ctx.arc(314, 358, 12, 0, Math.PI * 2);
  ctx.strokeStyle = "rgba(255,250,238,0.85)";
  ctx.lineWidth = 2.2;
  ctx.stroke();
  // 金色小星贴纸
  starPath(ctx, 394, 332, 14, 6, 5, -0.3);
  ctx.fillStyle = C.butter;
  ctx.fill();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 2;
  ctx.stroke();
  // 右侧体积暗部叠色
  const shadeG = ctx.createLinearGradient(340, 0, 470, 0);
  shadeG.addColorStop(0, "rgba(36,31,44,0)");
  shadeG.addColorStop(1, "rgba(36,31,44,0.24)");
  ctx.fillStyle = shadeG;
  ctx.fillRect(300, 270, 180, 260);
  ctx.restore();
  // 左侧轮廓高光
  ctx.save();
  ctx.beginPath();
  ctx.moveTo(300, 292);
  ctx.bezierCurveTo(280, 316, 272, 344, 270, 372);
  ctx.strokeStyle = "rgba(255,255,255,0.66)";
  ctx.lineWidth = 3;
  ctx.lineCap = "round";
  ctx.stroke();
  ctx.restore();
  ctx.restore();

  // 软尺腰带（裁缝细节）
  ctx.save();
  ctx.translate(360, 462);
  ctx.rotate(0.02);
  ctx.beginPath();
  ctx.moveTo(-64, 0);
  ctx.quadraticCurveTo(0, 12, 64, 0);
  ctx.lineTo(64, 13);
  ctx.quadraticCurveTo(0, 25, -64, 13);
  ctx.closePath();
  ctx.fillStyle = C.butter;
  ctx.fill();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 2;
  ctx.stroke();
  ctx.strokeStyle = "rgba(36,31,44,0.65)";
  ctx.lineWidth = 1.3;
  for (let x = -56; x <= 56; x += 8) {
    const yy = 3 + 12 * (1 - Math.pow(x / 64, 2)) * 0.9;
    ctx.beginPath();
    ctx.moveTo(x, yy);
    ctx.lineTo(x, yy + (x % 16 === 0 ? 8 : 5));
    ctx.stroke();
  }
  // 飘出的尺尾
  ctx.beginPath();
  ctx.moveTo(62, 6);
  ctx.bezierCurveTo(92, 16, 102, 44, 94, 70);
  ctx.lineTo(82, 66);
  ctx.bezierCurveTo(88, 46, 80, 24, 60, 16);
  ctx.closePath();
  ctx.fillStyle = C.butter;
  ctx.fill();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 2;
  ctx.stroke();
  ctx.restore();

  // 双臂（先画，胸口 / 肩关节盖住接缝）
  capsule(ctx, 288, 314, 250, 432, 19);
  capsule(ctx, 250, 432, 238, 556, 15);
  jointPin(ctx, 250, 432, 8.5);
  jointPin(ctx, 238, 556, 7);
  ctx.save();
  const handG = ctx.createLinearGradient(220, 560, 250, 606);
  handG.addColorStop(0, C.skinHi);
  handG.addColorStop(0.6, C.skin);
  handG.addColorStop(1, C.skinShade);
  ctx.beginPath();
  ctx.ellipse(232, 580, 15, 22, 0.22, 0, Math.PI * 2);
  ctx.fillStyle = handG;
  ctx.fill();
  ctx.strokeStyle = "rgba(60,42,30,0.3)";
  ctx.lineWidth = 2;
  ctx.stroke();
  ctx.restore();

  capsule(ctx, 432, 314, 470, 430, 19);
  capsule(ctx, 470, 430, 448, 518, 15);
  jointPin(ctx, 470, 430, 8.5);
  jointPin(ctx, 448, 518, 7);
  ctx.save();
  ctx.beginPath();
  ctx.ellipse(428, 530, 21, 15, -0.24, 0, Math.PI * 2);
  ctx.fillStyle = handG;
  ctx.fill();
  ctx.strokeStyle = "rgba(60,42,30,0.3)";
  ctx.lineWidth = 2;
  ctx.stroke();
  ctx.restore();

  // 颈部
  capsule(ctx, 360, 236, 360, 282, 16);

  // 头部（微微倾斜）
  ctx.save();
  ctx.translate(360, 152);
  ctx.rotate(-0.05);
  // 后层头发
  ctx.save();
  ctx.fillStyle = C.ink;
  ctx.beginPath();
  ctx.ellipse(0, -4, 73, 84, 0, 0, Math.PI * 2);
  ctx.fill();
  ctx.beginPath();
  ctx.ellipse(-64, 32, 17, 52, 0.12, 0, Math.PI * 2);
  ctx.ellipse(64, 32, 17, 52, -0.12, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();
  // 耳朵
  ctx.save();
  ctx.fillStyle = C.skin;
  ctx.strokeStyle = "rgba(60,42,30,0.3)";
  ctx.lineWidth = 1.8;
  ctx.beginPath(); ctx.ellipse(-55, 18, 9, 15, 0, 0, Math.PI * 2); ctx.fill(); ctx.stroke();
  ctx.beginPath(); ctx.ellipse(55, 18, 9, 15, 0, 0, Math.PI * 2); ctx.fill(); ctx.stroke();
  ctx.restore();
  // 脸（陶瓷质感）
  ctx.save();
  const faceG = ctx.createRadialGradient(-20, -24, 6, 0, 2, 88);
  faceG.addColorStop(0, "#fffbf2");
  faceG.addColorStop(0.55, "#f4e6d1");
  faceG.addColorStop(1, "#cfb090");
  ctx.beginPath();
  ctx.ellipse(0, 4, 54, 68, 0, 0, Math.PI * 2);
  ctx.fillStyle = faceG;
  ctx.fill();
  ctx.strokeStyle = "rgba(60,42,30,0.32)";
  ctx.lineWidth = 2;
  ctx.stroke();
  // 腮红
  ctx.fillStyle = "rgba(243,169,185,0.62)";
  ctx.beginPath(); ctx.ellipse(-30, 26, 13, 8, 0, 0, Math.PI * 2); ctx.fill();
  ctx.beginPath(); ctx.ellipse(34, 26, 13, 8, 0, 0, Math.PI * 2); ctx.fill();
  // 右眼：拼贴剪纸眼
  ctx.save();
  ctx.translate(24, -6);
  ctx.beginPath();
  ctx.moveTo(-20, 0);
  ctx.quadraticCurveTo(0, -15, 20, 0);
  ctx.quadraticCurveTo(0, 15, -20, 0);
  ctx.closePath();
  ctx.fillStyle = "#fffaf0";
  ctx.fill();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 2.8;
  ctx.stroke();
  ctx.save();
  ctx.beginPath();
  ctx.moveTo(-20, 0);
  ctx.quadraticCurveTo(0, -15, 20, 0);
  ctx.quadraticCurveTo(0, 15, -20, 0);
  ctx.closePath();
  ctx.clip();
  ctx.beginPath(); ctx.arc(2, 0, 10.5, 0, Math.PI * 2); ctx.fillStyle = C.cobalt; ctx.fill();
  ctx.beginPath(); ctx.arc(2, 0, 4.8, 0, Math.PI * 2); ctx.fillStyle = C.ink; ctx.fill();
  ctx.beginPath(); ctx.arc(5, -3.4, 2.2, 0, Math.PI * 2); ctx.fillStyle = "#fffaf0"; ctx.fill();
  ctx.restore();
  ctx.restore();
  // 左眼：闭眼弧线 + 星形贴纸
  ctx.save();
  ctx.beginPath();
  ctx.moveTo(-40, -4);
  ctx.quadraticCurveTo(-27, -13, -14, -4);
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 3;
  ctx.lineCap = "round";
  ctx.stroke();
  ctx.restore();
  // 鼻影
  ctx.beginPath();
  ctx.moveTo(1, 8);
  ctx.quadraticCurveTo(6, 20, 0, 22);
  ctx.strokeStyle = "rgba(90,62,42,0.5)";
  ctx.lineWidth = 2;
  ctx.stroke();
  // 珊瑚纸剪唇
  ctx.save();
  ctx.translate(1, 40);
  ctx.beginPath();
  ctx.moveTo(-15, 0);
  ctx.quadraticCurveTo(-6, -8, 0, -3);
  ctx.quadraticCurveTo(6, -8, 15, 0);
  ctx.quadraticCurveTo(0, 13, -15, 0);
  ctx.closePath();
  ctx.fillStyle = C.coral;
  ctx.fill();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 1.8;
  ctx.stroke();
  ctx.restore();
  // 刘海（剪纸感）
  ctx.save();
  ctx.beginPath();
  ctx.moveTo(-55, -24);
  ctx.bezierCurveTo(-48, -76, 46, -80, 56, -22);
  ctx.bezierCurveTo(40, -46, 20, -54, 0, -50);
  ctx.bezierCurveTo(-24, -46, -42, -38, -55, -24);
  ctx.closePath();
  ctx.fillStyle = C.ink;
  ctx.fill();
  // 发丝高光弧
  ctx.strokeStyle = "rgba(255,250,238,0.28)";
  ctx.lineWidth = 2.4;
  ctx.beginPath();
  ctx.moveTo(-34, -58);
  ctx.quadraticCurveTo(2, -76, 38, -58);
  ctx.stroke();
  ctx.restore();
  // 金色星形发卡
  starPath(ctx, -42, -46, 14, 6, 5, -0.35);
  ctx.fillStyle = C.butter;
  ctx.fill();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 2;
  ctx.stroke();
  // 右耳金色耳环
  ctx.beginPath();
  ctx.arc(62, 42, 14, 0, Math.PI * 2);
  ctx.strokeStyle = C.butter;
  ctx.lineWidth = 4;
  ctx.stroke();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 1.4;
  ctx.beginPath();
  ctx.arc(62, 42, 16.4, 0.2, 1.6);
  ctx.stroke();
  ctx.restore();
  ctx.restore();

  // 肩关节钉
  jointPin(ctx, 288, 306, 15);
  jointPin(ctx, 432, 306, 15);
}

function pickBox(item, slot) {
  if (slot === "upper") return item.category === "dress" ? SLOT_BOXES.dress : SLOT_BOXES.upper;
  if (slot === "outer") return SLOT_BOXES.outer;
  if (slot === "lower") return item.category === "skirt" ? SLOT_BOXES.skirt : SLOT_BOXES.pants;
  if (slot === "shoes") return SLOT_BOXES.shoes;
  if (slot === "bag") return SLOT_BOXES.bag;
  if (slot === "accessory") {
    const n = String(item.name || "") + " " + String(item.category || "");
    if (/项链|锁骨链|吊坠|choker|necklace/i.test(n)) return SLOT_BOXES.accNeck;
    if (/手链|手镯|手表|腕|bracelet|watch/i.test(n)) return SLOT_BOXES.accWrist;
    if (/耳环|耳钉|耳夹|earring/i.test(n)) return SLOT_BOXES.accEar;
    return SLOT_BOXES.accDefault;
  }
  return SLOT_BOXES.upper;
}

/** 计算衣物图片在模特身上的落位（contain；返回逻辑坐标）。 */
export function placementFor(item, slot, imgW, imgH) {
  const box = pickBox(item || {}, slot);
  const iw = Math.max(1, Number(imgW) || 1);
  const ih = Math.max(1, Number(imgH) || 1);
  const aspect = iw / ih;
  const boxAspect = box.maxW / box.maxH;
  let w, h;
  if (aspect > boxAspect) {
    w = box.maxW;
    h = box.maxW / aspect;
  } else {
    h = box.maxH;
    w = box.maxH * aspect;
  }
  const x = box.cx - w / 2;
  const y = box.bottom !== undefined ? box.bottom - h : box.top;
  return { x, y, w, h, cx: box.cx, cy: y + h / 2, rot: box.rot || 0, slot };
}

function drawGarment(ctx, entry, slot) {
  if (!entry || !entry.img) return;
  const item = entry.item || {};
  const img = entry.img;
  const iw = img.naturalWidth || img.width || 1;
  const ih = img.naturalHeight || img.height || 1;
  const pl = placementFor(item, slot, iw, ih);
  const cutout = item.cutout !== false;
  // 双击确认物件影子：落在人台与展台上（局部贴地投影）
  ctx.save();
  ctx.translate(pl.cx, pl.y + pl.h + 4);
  ctx.fillStyle = "rgba(26,20,34,0.16)";
  ctx.beginPath();
  ctx.ellipse(0, 0, pl.w * 0.32, Math.max(4, pl.w * 0.05), 0, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();

  ctx.save();
  ctx.translate(pl.cx, pl.cy);
  ctx.rotate(pl.rot);
  if (!cutout) {
    // 复杂背景（模特照 / 配饰局部）：按「杂志剪报」贴纸处理 —— 奶白纸边 + 圆角 + 胶带
    ctx.save();
    ctx.shadowColor = "rgba(24,18,40,0.36)";
    ctx.shadowBlur = 18;
    ctx.shadowOffsetX = 8;
    ctx.shadowOffsetY = 11;
    rr(ctx, -pl.w / 2 - 9, -pl.h / 2 - 9, pl.w + 18, pl.h + 18, 8);
    ctx.fillStyle = "#fffaf0";
    ctx.fill();
    ctx.restore();
    ctx.save();
    rr(ctx, -pl.w / 2, -pl.h / 2, pl.w, pl.h, 4);
    ctx.clip();
    ctx.drawImage(img, -pl.w / 2, -pl.h / 2, pl.w, pl.h);
    ctx.restore();
    ctx.strokeStyle = "rgba(60,48,36,0.35)";
    ctx.lineWidth = 2;
    rr(ctx, -pl.w / 2, -pl.h / 2, pl.w, pl.h, 4);
    ctx.stroke();
  } else {
    ctx.save();
    ctx.shadowColor = "rgba(24,18,40,0.4)";
    ctx.shadowBlur = 20;
    ctx.shadowOffsetX = 9;
    ctx.shadowOffsetY = 13;
    ctx.drawImage(img, -pl.w / 2, -pl.h / 2, pl.w, pl.h);
    ctx.restore();
  }
  ctx.restore();

  // 纸娃娃胶带（拼贴感）
  const tx = pl.cx, ty = pl.cy;
  if (slot === "upper" || slot === "outer") {
    tape(ctx, tx - pl.w * 0.34, ty - pl.h * 0.42, 46, 15, -0.52, "rgba(247,238,216,0.88)");
    tape(ctx, tx + pl.w * 0.34, ty - pl.h * 0.42, 46, 15, 0.5, "rgba(243,169,185,0.8)");
  } else if (slot === "lower") {
    tape(ctx, tx - pl.w * 0.34, ty - pl.h * 0.45, 44, 14, -0.4, "rgba(247,238,216,0.88)");
    tape(ctx, tx + pl.w * 0.34, ty - pl.h * 0.45, 44, 14, 0.42, "rgba(240,189,69,0.78)");
  } else if (slot === "shoes") {
    tape(ctx, tx, ty - pl.h * 0.2, 50, 14, -0.06, "rgba(247,238,216,0.82)");
  } else if (slot === "bag") {
    tape(ctx, tx - pl.w * 0.28, ty - pl.h * 0.36, 38, 13, -0.55, "rgba(247,238,216,0.86)");
  } else {
    tape(ctx, tx, ty - pl.h * 0.42, 44, 13, 0.12, "rgba(247,238,216,0.86)");
  }
}

function drawButterfly(ctx, x, y, s, rot, color) {
  ctx.save();
  ctx.translate(x, y);
  ctx.rotate(rot);
  ctx.fillStyle = color;
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 2;
  ctx.beginPath(); ctx.ellipse(-s * 0.55, -s * 0.25, s * 0.55, s * 0.42, -0.5, 0, Math.PI * 2); ctx.fill(); ctx.stroke();
  ctx.beginPath(); ctx.ellipse(s * 0.55, -s * 0.25, s * 0.55, s * 0.42, 0.5, 0, Math.PI * 2); ctx.fill(); ctx.stroke();
  ctx.beginPath(); ctx.ellipse(-s * 0.4, s * 0.35, s * 0.34, s * 0.28, 0.4, 0, Math.PI * 2); ctx.fill(); ctx.stroke();
  ctx.beginPath(); ctx.ellipse(s * 0.4, s * 0.35, s * 0.34, s * 0.28, -0.4, 0, Math.PI * 2); ctx.fill(); ctx.stroke();
  ctx.beginPath(); ctx.ellipse(0, 0, s * 0.12, s * 0.55, 0, 0, Math.PI * 2); ctx.fillStyle = C.ink; ctx.fill();
  ctx.restore();
}

function drawForeground(ctx, W, H, t, px, py, hasSelection) {
  ctx.save();
  ctx.translate(px * 14, py * 9);
  // 漂浮纸星
  const f1 = Math.sin(t * 1.6) * 6;
  starPath(ctx, 640, 96 + f1, 17, 7, 4, 0.3);
  ctx.fillStyle = C.coral;
  ctx.fill();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 2.2;
  ctx.stroke();
  starPath(ctx, 112, 588 + Math.sin(t * 1.3 + 1) * 6, 13, 5.5, 5, -0.4);
  ctx.fillStyle = C.butter;
  ctx.fill();
  ctx.stroke();
  // 纸蝴蝶
  drawButterfly(ctx, 610 + Math.sin(t * 0.9) * 10, 300 + Math.cos(t * 1.4) * 9, 21, Math.sin(t * 0.8) * 0.18, C.blush);
  // 右下撕纸对话贴
  ctx.save();
  ctx.translate(568, 872);
  ctx.rotate(-0.035);
  ctx.shadowColor = "rgba(30,20,16,0.24)";
  ctx.shadowBlur = 10;
  ctx.shadowOffsetY = 4;
  tornRect(ctx, -128, -20, 262, 42, 4, 91);
  ctx.fillStyle = hasSelection ? C.butter : C.paperLight;
  ctx.fill();
  ctx.shadowColor = "transparent";
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 2.4;
  ctx.stroke();
  ctx.fillStyle = C.ink;
  ctx.font = "700 13px 'Avenir Next', 'PingFang SC', sans-serif";
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillText(hasSelection ? "即时上身 · 本地拼贴合成 · 不调用生图" : "← 点左侧单品，即时上身（不生图）", 3, 2);
  ctx.restore();
  // 左下角标
  ctx.save();
  ctx.translate(32, 868);
  ctx.rotate(0.03);
  ctx.fillStyle = C.ink;
  ctx.fillRect(-14, -24, 214, 48);
  ctx.fillStyle = C.paperLight;
  ctx.font = "800 12px 'Avenir Next', 'PingFang SC', sans-serif";
  ctx.textAlign = "left";
  ctx.textBaseline = "middle";
  ctx.fillText("COLLAGE FITTING ROOM", 2, -6);
  ctx.font = "600 11.5px 'PingFang SC', sans-serif";
  ctx.fillStyle = C.butter;
  ctx.fillText("超现实拼贴 · 立体试衣间", 2, 12);
  ctx.restore();
  ctx.restore();

  // 边角胶带（最前景）
  tape(ctx, 20, 16, 72, 20, 0.72, "rgba(240,189,69,0.8)");
  tape(ctx, W - 16, H - 16, 78, 20, 0.68, "rgba(243,169,185,0.82)");
  tape(ctx, 12, 520, 58, 16, -0.35, "rgba(247,238,216,0.78)");

  // 轻微暗角
  const vg = ctx.createRadialGradient(W / 2, H * 0.46, Math.min(W, H) * 0.36, W / 2, H * 0.5, Math.max(W, H) * 0.78);
  vg.addColorStop(0, "rgba(0,0,0,0)");
  vg.addColorStop(1, "rgba(40,24,20,0.20)");
  ctx.fillStyle = vg;
  ctx.fillRect(0, 0, W, H);

  // 纸纹颗粒（固定种子，避免闪烁）
  const r = rng(424242);
  ctx.fillStyle = "rgba(36,31,44,0.045)";
  for (let i = 0; i < 160; i += 1) {
    ctx.fillRect(r() * W, r() * H, 1 + r() * 1.8, 1 + r() * 1.4);
  }
}

/**
 * 绘制整幅超现实拼贴立体模特场景。
 * opts: { t, px, py, selection: { upper:{item,img}, outer, lower, shoes, bag, accessory } }
 */
export function drawWardrobeArt(ctx, opts = {}) {
  const W = WARDROBE_ART.w, H = WARDROBE_ART.h;
  const t = Number(opts.t) || 0;
  const px = clamp(Number(opts.px) || 0, -1, 1);
  const py = clamp(Number(opts.py) || 0, -1, 1);
  const sel = opts.selection || {};
  ctx.save();
  ctx.clearRect(0, 0, W, H);
  drawBackdrop(ctx, W, H, t, px, py);
  drawPedestal(ctx);

  // 人台（带轻微 3D 视差：随指针平移 + 微转）
  ctx.save();
  ctx.translate(px * 4, 0);
  ctx.translate(360, 470);
  ctx.rotate(px * 0.008);
  ctx.translate(-360, -470);
  drawMannequin(ctx);
  // 衣物（按 内搭 → 外套 → 下装 → 鞋 → 包 → 配饰 顺序叠放）
  const order = ["lower", "upper", "outer", "shoes", "bag", "accessory"];
  const hasDress = !!(sel.upper && sel.upper.item && sel.upper.item.category === "dress");
  for (const slot of order) {
    if (slot === "lower" && hasDress) continue;
    const entry = sel[slot];
    if (entry && entry.img) drawGarment(ctx, entry, slot);
  }
  ctx.restore();

  const hasSelection = order.some((s) => !!(sel[s] && sel[s].img) && !(s === "lower" && hasDress));
  drawForeground(ctx, W, H, t, px, py, hasSelection);
  ctx.restore();
}

export const WARDROBE_ART_META = {
  name: "surreal-collage-mannequin",
  version: 1,
  width: WARDROBE_ART.w,
  height: WARDROBE_ART.h,
};
