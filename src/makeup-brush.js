// 懒人化妆 · 画布画笔上妆纯逻辑（无顶层 import；桌面端与手机 H5 共用）
// 思路：把「模特上半身预览」画在 Canvas 上，用户选一件化妆品作画笔，直接在脸上涂抹即可实时看到妆效；
// 笔画坐标归一化到模特原图 0~1（x 全宽、y 全高），所以上半身预览、放大全身、合成归档三处完全对齐。
// 每类化妆品有各自的笔刷预设（粉底柔光大面积、腮红超大柔边、口红小号柔边、眼线细硬边、高光提亮……），
// 卸妆水 / 卸妆油 / 卸妆膏 / 卸妆棉当橡皮擦，可以把涂过头的地方擦回原图。

// 上半身预览的裁切区域（按 2:3 全身照算：只显示头顶到腰腹，约原图顶部 4/9；其他比例由 upperCropForSize 自动适配）
export const PREVIEW_ASPECT = 1.5; // 3:2
export const UPPER_CROP = { x: 0, y: 0, w: 1, h: 0.4444 };

// 卸妆用品：当橡皮擦用（把笔画擦掉、露出原图）
export const ERASER_IDS = ["mk-micellar", "mk-cleansing-oil", "mk-cleansing-balm", "mk-cotton-pad"];
// 化妆工具（化妆刷 / 美妆蛋 / 睫毛夹 / 修眉刀）：不是彩妆，不能上色
export const TOOL_ONLY_IDS = ["mk-brush", "mk-sponge", "mk-lash-curler", "mk-brow-razor"];

const BLEND_MODES = ["source-over", "multiply", "screen", "soft-light", "overlay"];

// 笔刷预设（按大类兜底，再按品类 / 单品细调）。size 是笔刷直径占原图宽度的比例；opacity 是笔画整体浓淡；soft 0=硬边 1=极柔。
const CATEGORY_PRESETS = {
  base: { blend: "soft-light", opacity: 0.34, soft: 1, size: 0.085 },
  brows: { blend: "multiply", opacity: 0.5, soft: 0.35, size: 0.015 },
  eyes: { blend: "multiply", opacity: 0.55, soft: 0.75, size: 0.034 },
  blush: { blend: "multiply", opacity: 0.42, soft: 1, size: 0.075 },
  contour: { blend: "multiply", opacity: 0.32, soft: 1, size: 0.045 },
  lips: { blend: "multiply", opacity: 0.68, soft: 0.3, size: 0.028 },
  tools: { erase: true, blend: "source-over", opacity: 1, soft: 0.2, size: 0.05 },
};

// 单品细调（按 id，优先于大类 / shape）
const ITEM_PRESETS = {
  "mk-primer": { blend: "soft-light", opacity: 0.22, soft: 1, size: 0.09 },
  "mk-foundation": { blend: "soft-light", opacity: 0.36, soft: 1, size: 0.09 },
  "mk-cushion": { blend: "soft-light", opacity: 0.34, soft: 1, size: 0.08 },
  "mk-foundation-cream": { blend: "soft-light", opacity: 0.38, soft: 1, size: 0.085 },
  "mk-concealer": { blend: "source-over", opacity: 0.5, soft: 0.65, size: 0.024 },
  "mk-toneup": { blend: "soft-light", opacity: 0.3, soft: 1, size: 0.09 },
  "mk-loose-powder": { blend: "soft-light", opacity: 0.24, soft: 1, size: 0.095 },
  "mk-pressed-powder": { blend: "soft-light", opacity: 0.26, soft: 1, size: 0.085 },
  "mk-setting-spray": { blend: "screen", opacity: 0.14, soft: 1, size: 0.13 },
  "mk-brow-pencil": { blend: "multiply", opacity: 0.62, soft: 0.25, size: 0.011 },
  "mk-brow-powder": { blend: "multiply", opacity: 0.45, soft: 0.8, size: 0.024 },
  "mk-brow-mascara": { blend: "multiply", opacity: 0.5, soft: 0.4, size: 0.018 },
  "mk-brow-gel": { blend: "multiply", opacity: 0.55, soft: 0.35, size: 0.013 },
  "mk-eyeshadow-palette": { blend: "multiply", opacity: 0.55, soft: 0.8, size: 0.036 },
  "mk-eyeshadow": { blend: "multiply", opacity: 0.55, soft: 0.8, size: 0.036 },
  "mk-eyeliner-pencil": { blend: "multiply", opacity: 0.82, soft: 0.15, size: 0.009 },
  "mk-eyeliner-liquid": { blend: "multiply", opacity: 0.9, soft: 0.08, size: 0.007 },
  "mk-mascara": { blend: "multiply", opacity: 0.82, soft: 0.15, size: 0.012 },
  "mk-false-lashes": { blend: "multiply", opacity: 0.86, soft: 0.1, size: 0.01 },
  "mk-eyelid-tape": { blend: "soft-light", opacity: 0.35, soft: 0.3, size: 0.014 },
  "mk-aegyo-sal": { blend: "screen", opacity: 0.55, soft: 0.6, size: 0.016 },
  "mk-eye-primer": { blend: "soft-light", opacity: 0.3, soft: 0.9, size: 0.042 },
  "mk-blush": { blend: "multiply", opacity: 0.42, soft: 1, size: 0.075 },
  "mk-blush-cream": { blend: "multiply", opacity: 0.48, soft: 0.85, size: 0.06 },
  "mk-blush-liquid": { blend: "multiply", opacity: 0.4, soft: 0.95, size: 0.062 },
  "mk-contour": { blend: "multiply", opacity: 0.34, soft: 1, size: 0.045 },
  "mk-contour-stick": { blend: "multiply", opacity: 0.4, soft: 0.55, size: 0.024 },
  "mk-highlighter": { blend: "screen", opacity: 0.55, soft: 1, size: 0.05 },
  "mk-nose-shadow": { blend: "multiply", opacity: 0.36, soft: 0.95, size: 0.026 },
  "mk-lipstick": { blend: "multiply", opacity: 0.68, soft: 0.3, size: 0.028 },
  "mk-lip-glaze": { blend: "multiply", opacity: 0.55, soft: 0.35, size: 0.026 },
  "mk-lip-mud": { blend: "multiply", opacity: 0.72, soft: 0.25, size: 0.026 },
  "mk-lip-gloss": { blend: "screen", opacity: 0.35, soft: 0.55, size: 0.022 },
  "mk-lip-liner": { blend: "multiply", opacity: 0.75, soft: 0.2, size: 0.008 },
  "mk-lip-balm": { blend: "screen", opacity: 0.28, soft: 0.9, size: 0.03 },
};

export function normalizeHex(input) {
  const raw = String(input || "").trim();
  const h = raw.startsWith("#") ? raw.slice(1) : raw;
  if (/^[0-9a-fA-F]{3}$/.test(h)) return ("#" + h[0] + h[0] + h[1] + h[1] + h[2] + h[2]).toLowerCase();
  if (/^[0-9a-fA-F]{6}$/.test(h)) return ("#" + h).toLowerCase();
  return null;
}

export function hexToRgb(input) {
  const hex = normalizeHex(input);
  if (!hex) return null;
  return [parseInt(hex.slice(1, 3), 16), parseInt(hex.slice(3, 5), 16), parseInt(hex.slice(5, 7), 16)];
}

export function isEraserItem(item) {
  const id = String((item && item.id) || "");
  return ERASER_IDS.includes(id);
}

export function canBrushItem(item) {
  if (!item) return false;
  if (item.category === "tools") return isEraserItem(item);
  return true;
}

/** 某件化妆品当画笔时的笔刷预设（含用户的大小 / 浓淡倍率）。 */
export function brushPresetFor(item, sizeMul = 1, opacityMul = 1) {
  const cat = String((item && item.category) || "");
  const id = String((item && item.id) || "");
  const shape = String((item && item.shape) || "");
  let p;
  if (item && item.category === "tools") {
    p = Object.assign({}, CATEGORY_PRESETS.tools);
  } else {
    p = Object.assign({}, CATEGORY_PRESETS[cat] || CATEGORY_PRESETS.lips, ITEM_PRESETS[id] || {});
    // 按形状再兜底（目录外的新品也能有合理笔刷）
    if (!ITEM_PRESETS[id]) {
      if (cat === "base" && shape === "spray") p = Object.assign(p, { blend: "screen", opacity: 0.14, soft: 1, size: 0.13 });
      if (cat === "base" && shape === "tube") p = Object.assign(p, { blend: "source-over", opacity: 0.5, soft: 0.65, size: 0.024 });
      if (cat === "lips" && shape === "gloss") p = Object.assign(p, { blend: "multiply", opacity: 0.55, soft: 0.35, size: 0.026 });
      if (cat === "lips" && shape === "stick") p = Object.assign(p, { blend: "screen", opacity: 0.28, soft: 0.9, size: 0.03 });
      if (cat === "eyes" && shape === "liner") p = Object.assign(p, { blend: "multiply", opacity: 0.9, soft: 0.08, size: 0.007 });
      if (cat === "eyes" && shape === "pencil") p = Object.assign(p, { blend: "multiply", opacity: 0.82, soft: 0.15, size: 0.009 });
      if (cat === "eyes" && shape === "mascara") p = Object.assign(p, { blend: "multiply", opacity: 0.82, soft: 0.15, size: 0.012 });
      if (cat === "brows" && shape === "palette") p = Object.assign(p, { soft: 0.8, size: 0.024 });
      if (cat === "contour" && /高光/.test(String((item && item.name) || ""))) p = Object.assign(p, { blend: "screen", opacity: 0.55, soft: 1, size: 0.05 });
    }
  }
  const sm = Number(sizeMul);
  const om = Number(opacityMul);
  p.size = Math.max(0.002, Math.min(0.25, p.size * (Number.isFinite(sm) && sm > 0 ? sm : 1)));
  p.opacity = Math.max(0.02, Math.min(1, p.opacity * (Number.isFinite(om) && om > 0 ? om : 1)));
  return p;
}

/** 以某件化妆品为画笔新建一笔（points 为空数组，之后再追加）。 */
export function newStroke(item, colorHex, sizeMul = 1, opacityMul = 1) {
  const preset = brushPresetFor(item, sizeMul, opacityMul);
  const hex = normalizeHex(colorHex) || "#c23b2c";
  const stroke = {
    itemId: String((item && item.id) || ""),
    color: hex,
    blend: preset.blend,
    size: preset.size,
    opacity: preset.opacity,
    soft: preset.soft,
    points: [],
  };
  if (preset.erase) stroke.erase = true;
  return stroke;
}

/** 上半身预览裁切：保持 3:2 画幅，按原图宽高比自动取「顶部一段」，2:3 全身照即顶部 4/9（头顶到腰腹）。 */
export function upperCropForSize(w, h) {
  const W = Number(w) || 0;
  const H = Number(h) || 0;
  if (!(W > 0) || !(H > 0)) return UPPER_CROP;
  const ratio = W / H;
  const cropH = Math.max(0.2, Math.min(1, ratio / PREVIEW_ASPECT));
  return { x: 0, y: 0, w: 1, h: cropH };
}

/** 指针位置 → 原图归一化坐标（0~1，y 可落在整张原图任意位置，预览里只在顶部裁切区）。 */
export function mapPointerToImage(clientX, clientY, rect, crop = UPPER_CROP) {
  const c = crop || UPPER_CROP;
  const rw = rect && rect.width ? rect.width : 1;
  const rh = rect && rect.height ? rect.height : 1;
  const lx = Math.max(0, Math.min(1, (clientX - rect.left) / rw));
  const ly = Math.max(0, Math.min(1, (clientY - rect.top) / rh));
  return [c.x + lx * c.w, c.y + ly * c.h];
}

export function clampStrokePoint(nx, ny) {
  return [Math.max(0, Math.min(1, Number(nx) || 0)), Math.max(0, Math.min(1, Number(ny) || 0))];
}

function imgSize(img) {
  if (!img) return { w: 0, h: 0 };
  return {
    w: Number(img.naturalWidth || img.videoWidth || img.width) || 0,
    h: Number(img.naturalHeight || img.videoHeight || img.height) || 0,
  };
}

/** 把底图按归一化裁切区画到目标画布 (0,0,W,H)。 */
export function drawBaseCrop(ctx, img, crop, W, H) {
  const { w, h } = imgSize(img);
  if (!w || !h) return;
  const c = crop || { x: 0, y: 0, w: 1, h: 1 };
  ctx.drawImage(img, c.x * w, c.y * h, c.w * w, c.h * h, 0, 0, W, H);
}

function paintDab(ctx, baseImg, crop, W, H, x, y, r, rgb, alpha, soft, blend, erase) {
  if (erase) {
    if (!baseImg) return;
    ctx.save();
    ctx.beginPath();
    ctx.arc(x, y, r, 0, Math.PI * 2);
    ctx.clip();
    ctx.globalCompositeOperation = "source-over";
    drawBaseCrop(ctx, baseImg, crop, W, H);
    ctx.restore();
    return;
  }
  const [R, G, B] = rgb;
  const g = ctx.createRadialGradient(x, y, 0, x, y, r);
  if (soft <= 0.08) {
    g.addColorStop(0, `rgba(${R},${G},${B},${alpha})`);
    g.addColorStop(0.78, `rgba(${R},${G},${B},${alpha})`);
    g.addColorStop(1, `rgba(${R},${G},${B},0)`);
  } else {
    const mid = Math.max(0.05, 1 - soft);
    g.addColorStop(0, `rgba(${R},${G},${B},${alpha})`);
    g.addColorStop(mid, `rgba(${R},${G},${B},${alpha * (0.9 - soft * 0.45)})`);
    g.addColorStop(1, `rgba(${R},${G},${B},0)`);
  }
  ctx.save();
  ctx.globalCompositeOperation = blend;
  ctx.fillStyle = g;
  ctx.beginPath();
  ctx.arc(x, y, r, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();
}

/**
 * 在 ctx（尺寸 W×H，已画好底图裁切区）上叠加一笔笔画。
 * fromPoint：只补画「上一个点 → 第 fromPoint 个点」这一段（0 表示整笔全画）。
 */
export function drawMakeupStroke(ctx, baseImg, crop, W, H, stroke, fromPoint = 0) {
  if (!stroke || !Array.isArray(stroke.points) || !stroke.points.length) return;
  const c = crop || { x: 0, y: 0, w: 1, h: 1 };
  const pts = stroke.points;
  const n = pts.length;
  const toPx = (p) => [((Number(p[0]) - c.x) / c.w) * W, ((Number(p[1]) - c.y) / c.h) * H];
  const r = Math.max(0.8, ((Number(stroke.size) || 0.03) * W) / c.w / 2);
  const step = Math.max(0.7, r * 0.42);
  const rgb = hexToRgb(stroke.color) || [194, 59, 44];
  const erase = !!stroke.erase;
  const opacity = Math.max(0.02, Math.min(1, Number(stroke.opacity) || 0.5));
  const soft = Math.max(0, Math.min(1, Number(stroke.soft) || 0));
  const blend = BLEND_MODES.includes(stroke.blend) ? stroke.blend : "multiply";
  // 沿笔画按步长连续盖小圆点，单点透明度按「重叠次数」折算，整笔叠加后约等于设定浓淡
  const a = erase ? 1 : Math.max(0.015, 1 - Math.pow(1 - opacity, Math.max(0.05, step / (2 * r))));
  const dab = (x, y) => paintDab(ctx, baseImg, c, W, H, x, y, r, rgb, a, soft, blend, erase);
  if (fromPoint <= 0) {
    const [x0, y0] = toPx(pts[0]);
    dab(x0, y0);
  }
  const start = Math.max(1, fromPoint);
  for (let i = start; i < n; i++) {
    const [x1, y1] = toPx(pts[i - 1]);
    const [x2, y2] = toPx(pts[i]);
    const dist = Math.hypot(x2 - x1, y2 - y1);
    if (dist < 0.35) {
      if (fromPoint > 0 || i === 1) dab(x2, y2);
      continue;
    }
    const steps = Math.max(1, Math.ceil(dist / step));
    for (let s = 1; s <= steps; s++) {
      const t = s / steps;
      dab(x1 + (x2 - x1) * t, y1 + (y2 - y1) * t);
    }
  }
}

/** 把「底图裁切区 + 全部笔画」完整重绘到预览画布（宽高由调用方设好，通常是 CSS 尺寸 × dpr）。 */
export function renderMakeupCanvas(canvas, baseImg, crop, strokes) {
  if (!canvas) return;
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  const W = canvas.width;
  const H = canvas.height;
  if (!W || !H) return;
  ctx.clearRect(0, 0, W, H);
  drawBaseCrop(ctx, baseImg, crop, W, H);
  for (const s of strokes || []) drawMakeupStroke(ctx, baseImg, crop, W, H, s, 0);
}

/** 生成全分辨率合成图（底图全身 + 全部笔画）：用于「放大看全身」和「保存手绘妆造 / 归档为衣柜模特」。 */
export function compositeMakeupImage(baseImg, strokes) {
  const { w, h } = imgSize(baseImg);
  if (!w || !h) return null;
  const cv = document.createElement("canvas");
  cv.width = w;
  cv.height = h;
  const ctx = cv.getContext("2d");
  const full = { x: 0, y: 0, w: 1, h: 1 };
  drawBaseCrop(ctx, baseImg, full, w, h);
  for (const s of strokes || []) drawMakeupStroke(ctx, baseImg, full, w, h, s, 0);
  return cv;
}

export function countStrokes(strokes) {
  const arr = Array.isArray(strokes) ? strokes : [];
  let erase = 0;
  for (const s of arr) if (s && s.erase) erase += 1;
  return { total: arr.length, erase };
}
