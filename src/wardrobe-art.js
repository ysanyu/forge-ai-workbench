// 懒人电子衣柜 · AI 试衣间画布（纯 Canvas 2D 绘制，只负责展示「专属模特全身照 / AI 试穿结果」）
// 模特不再手绘：由应用生图通道（豆包 / 本机网关混元）生成真实摄影棚全身照，试穿由 AI 图生图把单品真正穿到模特身上；
// 这里画纸感拼贴相框 + 撕纸边 + 胶带 + 底部说明条，把模特照片 / 试穿结果居中装进去（cover 铺满内框）。

export const WARDROBE_ART = { w: 720, h: 920 };

/** 相框外框（逻辑坐标 720×920）与内框（照片显示区）。内框 544×814 = 2:3 竖构图，和 1024×1536 照片一致（几乎不裁切）。 */
export const PHOTO_FRAME = { x: 76, y: 16, w: 568, h: 892, border: 12, radius: 18 };
export const PHOTO_INNER = {
  x: PHOTO_FRAME.x + PHOTO_FRAME.border,
  y: PHOTO_FRAME.y + PHOTO_FRAME.border,
  w: PHOTO_FRAME.w - PHOTO_FRAME.border * 2,
  h: PHOTO_FRAME.h - PHOTO_FRAME.border * 2 - 46,
};

const C = {
  paper: "#f2e8d4",
  paperLight: "#fbf5e6",
  paperShade: "#e3d5ba",
  ink: "#241f2c",
  coral: "#e9553f",
  cobalt: "#3350b5",
  butter: "#f0bd45",
  jade: "#2f8068",
  blush: "#f3a9b9",
};

function clamp(v, a, b) { return Math.max(a, Math.min(b, v)); }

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
  r = Math.max(0, Math.min(r, w / 2, h / 2));
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.lineTo(x + w - r, y); ctx.quadraticCurveTo(x + w, y, x + w, y + r);
  ctx.lineTo(x + w, y + h - r); ctx.quadraticCurveTo(x + w, y + h, x + w - r, y + h);
  ctx.lineTo(x + r, y + h); ctx.quadraticCurveTo(x, y + h, x, y + h - r);
  ctx.lineTo(x, y + r); ctx.quadraticCurveTo(x, y, x + r, y);
  ctx.closePath();
}

/**
 * 照片按 cover 铺满内框后的绘制矩形（逻辑坐标）。
 * imgW / imgH 是图片像素尺寸；返回 { x, y, w, h }（相对画布，可能超出内框，调用方用内框 clip）。
 */
export function fitPhotoRect(imgW, imgH, inner = PHOTO_INNER) {
  const iw = Math.max(1, Number(imgW) || 1);
  const ih = Math.max(1, Number(imgH) || 1);
  const s = Math.max(inner.w / iw, inner.h / ih);
  const w = iw * s;
  const h = ih * s;
  return { x: inner.x + (inner.w - w) / 2, y: inner.y + (inner.h - h) / 2, w, h };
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
  ctx.beginPath();
  ctx.moveTo(pts[0][0], pts[0][1]);
  for (let i = 1; i < pts.length; i += 1) ctx.lineTo(pts[i][0], pts[i][1]);
  ctx.closePath();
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

function drawBackdrop(ctx, W, H) {
  // 底纸 + 暖光
  ctx.fillStyle = C.paper;
  ctx.fillRect(0, 0, W, H);
  const g = ctx.createRadialGradient(W * 0.5, H * 0.3, 40, W * 0.5, H * 0.45, H * 0.82);
  g.addColorStop(0, "rgba(255,250,234,0.85)");
  g.addColorStop(1, "rgba(242,232,212,0)");
  ctx.fillStyle = g;
  ctx.fillRect(0, 0, W, H);
  // 纸纤维
  const r = rng(20261229);
  ctx.strokeStyle = "rgba(120,95,60,0.07)";
  ctx.lineWidth = 1;
  for (let i = 0; i < 26; i += 1) {
    const x = r() * W, y = r() * H, l = 20 + r() * 50;
    ctx.beginPath();
    ctx.moveTo(x, y);
    ctx.lineTo(x + l * (0.6 + r() * 0.5), y + (r() - 0.5) * 8);
    ctx.stroke();
  }
  // 左侧钴蓝窄条 + 竖排字
  ctx.save();
  ctx.shadowColor = "rgba(30,20,16,0.25)";
  ctx.shadowBlur = 12;
  ctx.shadowOffsetX = 5;
  ctx.shadowOffsetY = 6;
  ctx.fillStyle = C.cobalt;
  ctx.fillRect(-12, -20, 48, H + 40);
  ctx.restore();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 2.6;
  ctx.beginPath();
  ctx.moveTo(36, -10);
  ctx.lineTo(36, H + 10);
  ctx.stroke();
  ctx.save();
  ctx.globalAlpha = 0.42;
  ctx.fillStyle = C.paperLight;
  ctx.font = "800 13px 'Avenir Next', 'PingFang SC', sans-serif";
  ctx.textAlign = "left";
  ctx.textBaseline = "middle";
  ctx.translate(24, 700);
  ctx.rotate(-Math.PI / 2);
  ctx.fillText("AI TRY-ON · FITTING ROOM", 0, 0);
  ctx.restore();
  // 右上 / 左下 网点圆点缀
  ctx.save();
  ctx.beginPath();
  ctx.arc(682, 96, 78, 0, Math.PI * 2);
  ctx.fillStyle = "rgba(243,169,185,0.55)";
  ctx.fill();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 2.6;
  ctx.stroke();
  halftone(ctx, 682, 96, 76, 76, "rgba(233,85,63,0.62)", 13, 3);
  ctx.restore();
  ctx.save();
  ctx.beginPath();
  ctx.arc(688, 862, 64, 0, Math.PI * 2);
  ctx.fillStyle = "rgba(240,189,69,0.55)";
  ctx.fill();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 2.6;
  ctx.stroke();
  halftone(ctx, 688, 862, 62, 62, "rgba(36,31,44,0.4)", 12, 2.4);
  ctx.restore();
}

function drawSpinner(ctx, x, y, r, t) {
  ctx.save();
  ctx.lineWidth = 4;
  ctx.lineCap = "round";
  ctx.strokeStyle = "rgba(255,250,238,0.35)";
  ctx.beginPath();
  ctx.arc(x, y, r, 0, Math.PI * 2);
  ctx.stroke();
  const a = (Number(t) || 0) * Math.PI * 2.4;
  ctx.strokeStyle = C.butter;
  ctx.beginPath();
  ctx.arc(x, y, r, a, a + Math.PI * 1.25);
  ctx.stroke();
  ctx.restore();
}

function drawPill(ctx, cx, cy, text, t, spinner) {
  ctx.save();
  ctx.font = "700 14px 'Avenir Next', 'PingFang SC', sans-serif";
  const tw = ctx.measureText(text).width;
  const extra = spinner ? 26 : 0;
  const w = Math.min(PHOTO_INNER.w - 28, tw + 36 + extra);
  const h = 40;
  const x = cx - w / 2;
  const y = cy - h / 2;
  ctx.shadowColor = "rgba(15,12,24,0.35)";
  ctx.shadowBlur = 14;
  ctx.shadowOffsetY = 4;
  rr(ctx, x, y, w, h, 999);
  ctx.fillStyle = "rgba(28,22,38,0.86)";
  ctx.fill();
  ctx.shadowColor = "transparent";
  ctx.strokeStyle = "rgba(255,250,238,0.32)";
  ctx.lineWidth = 1.4;
  ctx.stroke();
  if (spinner) drawSpinner(ctx, x + 24, cy, 9, t);
  ctx.fillStyle = C.paperLight;
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillText(text, cx + (spinner ? 10 : 0), cy + 1);
  ctx.restore();
}

function drawPhotoCard(ctx, W, H, opts) {
  const frame = PHOTO_FRAME;
  const inner = PHOTO_INNER;
  const t = Number(opts.t) || 0;
  const img = opts.tryonImg || opts.modelImg || null;
  const loading = !!opts.loading;
  const loadingText = opts.loadingText || "AI 试穿中…";

  // 相框底板（纸白 + 阴影 + 墨线）
  ctx.save();
  ctx.shadowColor = "rgba(26,18,12,0.30)";
  ctx.shadowBlur = 26;
  ctx.shadowOffsetX = 8;
  ctx.shadowOffsetY = 14;
  rr(ctx, frame.x, frame.y, frame.w, frame.h, frame.radius);
  ctx.fillStyle = C.paperLight;
  ctx.fill();
  ctx.restore();
  ctx.save();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 3;
  rr(ctx, frame.x, frame.y, frame.w, frame.h, frame.radius);
  ctx.stroke();
  ctx.restore();

  // 照片区（圆角裁切）
  ctx.save();
  rr(ctx, inner.x, inner.y, inner.w, inner.h, 10);
  ctx.clip();
  if (img && (img.naturalWidth || img.width) > 0) {
    const iw = img.naturalWidth || img.width || 1;
    const ih = img.naturalHeight || img.height || 1;
    const r = fitPhotoRect(iw, ih, inner);
    ctx.drawImage(img, r.x, r.y, r.w, r.h);
    if (loading) {
      ctx.fillStyle = "rgba(20,16,30,0.30)";
      ctx.fillRect(inner.x, inner.y, inner.w, inner.h);
    }
  } else {
    // 还没出图：量体台占位（暖灰底 + 虚线人形 + 提示文字）
    const g = ctx.createLinearGradient(0, inner.y, 0, inner.y + inner.h);
    g.addColorStop(0, "#e9e2d4");
    g.addColorStop(1, "#cdbfa6");
    ctx.fillStyle = g;
    ctx.fillRect(inner.x, inner.y, inner.w, inner.h);
    halftone(ctx, inner.x + inner.w * 0.5, inner.y + inner.h * 0.42, 150, 200, "rgba(36,31,44,0.10)", 16, 2.6);
    ctx.save();
    ctx.strokeStyle = "rgba(36,31,44,0.34)";
    ctx.lineWidth = 2.4;
    ctx.setLineDash([8, 8]);
    const cx = inner.x + inner.w / 2;
    ctx.beginPath();
    ctx.arc(cx, inner.y + 150, 38, 0, Math.PI * 2);
    ctx.stroke();
    rr(ctx, cx - 62, inner.y + 204, 124, 190, 30);
    ctx.stroke();
    rr(ctx, cx - 42, inner.y + 400, 36, 220, 16);
    ctx.stroke();
    rr(ctx, cx + 6, inner.y + 400, 36, 220, 16);
    ctx.stroke();
    ctx.setLineDash([]);
    ctx.restore();
    if (loading) drawSpinner(ctx, inner.x + inner.w / 2, inner.y + inner.h * 0.62, 18, t);
  }
  ctx.restore();

  // 内框细描边
  ctx.save();
  ctx.strokeStyle = "rgba(36,31,44,0.22)";
  ctx.lineWidth = 1.4;
  rr(ctx, inner.x, inner.y, inner.w, inner.h, 10);
  ctx.stroke();
  ctx.restore();

  // 相框底部说明条
  const barY = inner.y + inner.h + 6;
  const barH = frame.y + frame.h - barY - 8;
  ctx.save();
  ctx.fillStyle = C.ink;
  rr(ctx, inner.x, barY, inner.w, barH, 8);
  ctx.fill();
  ctx.fillStyle = C.butter;
  ctx.font = "800 12px 'Avenir Next', 'PingFang SC', sans-serif";
  ctx.textAlign = "left";
  ctx.textBaseline = "middle";
  const label = opts.tryonImg
    ? "AI 试穿成片 · 按单品真实上身（豆包 / 混元生图）"
    : opts.modelImg
      ? "专属模特 · AI 生成全身照（豆包 / 混元生图）"
      : "AI 试衣间 · 专属模特"
  ctx.fillText(label, inner.x + 14, barY + barH / 2 + 1);
  ctx.textAlign = "right";
  ctx.fillStyle = C.blush;
  ctx.font = "700 11.5px 'Avenir Next', 'PingFang SC', sans-serif";
  ctx.fillText(opts.loading ? "生成中…" : (opts.tryonImg ? "FITTED" : "MODEL"), inner.x + inner.w - 14, barY + barH / 2 + 1);
  ctx.restore();

  // 胶带（拼贴感）
  tape(ctx, frame.x + 46, frame.y - 2, 84, 22, -0.42, "rgba(240,189,69,0.82)");
  tape(ctx, frame.x + frame.w - 44, frame.y - 2, 84, 22, 0.36, "rgba(243,169,185,0.82)");

  // 加载 / 空态提示浮层
  if (loading) {
    drawPill(ctx, inner.x + inner.w / 2, inner.y + inner.h - 44, loadingText, t, true);
  } else if (!img && opts.emptyText) {
    drawPill(ctx, inner.x + inner.w / 2, inner.y + inner.h - 44, opts.emptyText, t, false);
  } else if (!loading && img && opts.hintText) {
    drawPill(ctx, inner.x + inner.w / 2, inner.y + inner.h - 44, opts.hintText, t, false);
  }
}

function drawForeground(ctx, W, H, t, opts) {
  // 漂浮纸星
  const f1 = Math.sin(t * 1.6) * 5;
  ctx.save();
  ctx.strokeStyle = C.ink;
  ctx.lineWidth = 2;
  const star = (cx, cy, r1, r2, n, rot, fill) => {
    ctx.beginPath();
    for (let i = 0; i < n * 2; i += 1) {
      const rr2 = i % 2 ? r2 : r1;
      const a = rot + (i * Math.PI) / n;
      const x = cx + Math.cos(a) * rr2, y = cy + Math.sin(a) * rr2;
      if (i === 0) ctx.moveTo(x, y); else ctx.lineTo(x, y);
    }
    ctx.closePath();
    ctx.fillStyle = fill;
    ctx.fill();
    ctx.stroke();
  };
  star(676, 58 + f1, 15, 6.2, 5, -0.4, C.coral);
  star(44, 852 - f1 * 0.5, 12, 5, 4, 0.3, C.butter);

  // 角落胶带
  tape(ctx, 18, 16, 66, 18, 0.72, "rgba(240,189,69,0.78)");
  tape(ctx, W - 14, H - 14, 70, 18, 0.66, "rgba(243,169,185,0.8)");

  // 轻微暗角
  const vg = ctx.createRadialGradient(W / 2, H * 0.46, Math.min(W, H) * 0.4, W / 2, H * 0.5, Math.max(W, H) * 0.8);
  vg.addColorStop(0, "rgba(0,0,0,0)");
  vg.addColorStop(1, "rgba(40,24,20,0.16)");
  ctx.fillStyle = vg;
  ctx.fillRect(0, 0, W, H);

  // 纸纹颗粒（固定种子，避免闪烁）
  const r = rng(424242);
  ctx.fillStyle = "rgba(36,31,44,0.04)";
  for (let i = 0; i < 140; i += 1) ctx.fillRect(r() * W, r() * H, 1 + r() * 1.8, 1 + r() * 1.4);
  ctx.restore();
}

/**
 * 绘制 AI 试衣间画布。
 * opts: { t, px, py, modelImg, tryonImg, loading, loadingText, emptyText, hintText }
 *  - tryonImg：当前搭配的 AI 试穿结果（优先显示）
 *  - modelImg：专属模特全身照（没有试穿结果时显示）
 *  - loading：正在生成模特 / AI 试穿（显示加载浮层）
 */
export function drawWardrobeArt(ctx, opts = {}) {
  const W = WARDROBE_ART.w, H = WARDROBE_ART.h;
  const t = Number(opts.t) || 0;
  const px = clamp(Number(opts.px) || 0, -1, 1);
  const py = clamp(Number(opts.py) || 0, -1, 1);
  ctx.save();
  ctx.clearRect(0, 0, W, H);
  drawBackdrop(ctx, W, H);
  // 相框随指针轻微视差
  ctx.save();
  ctx.translate(px * 3, py * 2);
  ctx.translate(W / 2, H * 0.46);
  ctx.rotate(px * 0.004);
  ctx.translate(-W / 2, -H * 0.46);
  drawPhotoCard(ctx, W, H, opts);
  ctx.restore();
  const hasImage = !!((opts.tryonImg && (opts.tryonImg.naturalWidth || opts.tryonImg.width)) || (opts.modelImg && (opts.modelImg.naturalWidth || opts.modelImg.width)));
  drawForeground(ctx, W, H, t, { hasImage });
  ctx.restore();
}

export const WARDROBE_ART_META = {
  name: "ai-tryon-photo-frame",
  version: 2,
  width: WARDROBE_ART.w,
  height: WARDROBE_ART.h,
};
