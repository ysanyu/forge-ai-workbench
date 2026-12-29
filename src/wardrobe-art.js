// 懒人电子衣柜 · AI 试衣间画布（纯 Canvas 2D 绘制，只负责展示「专属模特全身照 / AI 试穿结果」）
// 模特照片 / 试穿成片直接铺满整个展示区（去掉默认相框 / 边框 / 胶带装饰）：高度占满区域，点击画布放大查看。

export const WARDROBE_ART = { w: 720, h: 1080 };

/** 展示区域即整张图（无相框）：内框 = 画布全幅 2:3（与 1024×1536 模特全身照比例一致）。 */
export const PHOTO_FRAME = { x: 0, y: 0, w: WARDROBE_ART.w, h: WARDROBE_ART.h, border: 0, radius: 0 };
export const PHOTO_INNER = { x: 0, y: 0, w: WARDROBE_ART.w, h: WARDROBE_ART.h };

const C = {
  paper: "#ece3d3",
  paperLight: "#fbf5e6",
  ink: "#241f2c",
  butter: "#f0bd45",
};

function clamp(v, a, b) { return Math.max(a, Math.min(b, v)); }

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
  ctx.font = "700 15px 'Avenir Next', 'PingFang SC', sans-serif";
  const tw = ctx.measureText(text).width;
  const extra = spinner ? 26 : 0;
  const w = Math.min(PHOTO_INNER.w - 40, tw + 40 + extra);
  const h = 42;
  const x = cx - w / 2;
  const y = cy - h / 2;
  ctx.shadowColor = "rgba(15,12,24,0.35)";
  ctx.shadowBlur = 14;
  ctx.shadowOffsetY = 4;
  rr(ctx, x, y, w, h, 999);
  ctx.fillStyle = "rgba(28,22,38,0.84)";
  ctx.fill();
  ctx.shadowColor = "transparent";
  ctx.strokeStyle = "rgba(255,250,238,0.32)";
  ctx.lineWidth = 1.4;
  ctx.stroke();
  if (spinner) drawSpinner(ctx, x + 25, cy, 9, t);
  ctx.fillStyle = C.paperLight;
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillText(text, cx + (spinner ? 10 : 0), cy + 1);
  ctx.restore();
}

/**
 * 绘制 AI 试衣间画布（全幅展示，无相框）。
 * opts: { t, px, py, modelImg, tryonImg, loading, loadingText, emptyText, hintText }
 */
export function drawWardrobeArt(ctx, opts = {}) {
  const W = WARDROBE_ART.w, H = WARDROBE_ART.h;
  const t = Number(opts.t) || 0;
  const inner = PHOTO_INNER;
  const img = opts.tryonImg || opts.modelImg || null;
  const loading = !!opts.loading;
  const loadingText = opts.loadingText || "AI 试穿中…";
  ctx.save();
  ctx.clearRect(0, 0, W, H);

  ctx.save();
  rr(ctx, inner.x, inner.y, inner.w, inner.h, 0);
  ctx.clip();
  if (img && (img.naturalWidth || img.width) > 0) {
    const iw = img.naturalWidth || img.width || 1;
    const ih = img.naturalHeight || img.height || 1;
    const r = fitPhotoRect(iw, ih, inner);
    ctx.drawImage(img, r.x, r.y, r.w, r.h);
    if (loading) {
      ctx.fillStyle = "rgba(20,16,30,0.34)";
      ctx.fillRect(inner.x, inner.y, inner.w, inner.h);
    }
  } else {
    // 还没出图：素色占位 + 提示文字
    const g = ctx.createLinearGradient(0, 0, 0, H);
    g.addColorStop(0, "#efe7d8");
    g.addColorStop(1, "#d9cbb2");
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, W, H);
    ctx.fillStyle = "rgba(36,31,44,0.55)";
    ctx.font = "700 18px 'Avenir Next', 'PingFang SC', sans-serif";
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillText(opts.emptyText || "还没有模特照片", W / 2, H / 2 - 14);
    if (opts.hintText && !loading) {
      ctx.font = "600 14px 'Avenir Next', 'PingFang SC', sans-serif";
      ctx.fillStyle = "rgba(36,31,44,0.45)";
      ctx.fillText(opts.hintText, W / 2, H / 2 + 18);
    }
  }
  ctx.restore();

  // 加载 / 空态提示浮层（不遮挡整图）
  if (loading) {
    drawPill(ctx, W / 2, H - 54, loadingText, t, true);
  } else if (img && opts.hintText) {
    drawPill(ctx, W / 2, H - 54, opts.hintText, t, false);
  }
  ctx.restore();
}

export const WARDROBE_ART_META = {
  name: "ai-tryon-full-bleed",
  version: 3,
  width: WARDROBE_ART.w,
  height: WARDROBE_ART.h,
};
