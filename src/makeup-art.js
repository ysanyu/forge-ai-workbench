// 懒人化妆 · 化妆品 SVG 插画（纯函数，无顶层 import；桌面端与手机 H5 共用）
// 按后端目录里的 shape 画对应品类的线条插画，主色（一键换的颜色）用 colorHex 填充，换色立即生效。

const SHAPES = {
  lipstick: (c) =>
    `<rect x="46" y="56" width="28" height="48" rx="6" fill="#2b2530" stroke="#241f2c" stroke-width="4"/>` +
    `<rect x="46" y="42" width="28" height="16" fill="#c9c3bc" stroke="#241f2c" stroke-width="4"/>` +
    `<path d="M50 42 L50 22 Q58 10 68 18 L70 42 Z" fill="${c}" stroke="#241f2c" stroke-width="4" stroke-linejoin="round"/>`,
  gloss: (c) =>
    `<rect x="50" y="52" width="20" height="50" rx="7" fill="${c}" fill-opacity=".82" stroke="#241f2c" stroke-width="4"/>` +
    `<rect x="53" y="28" width="14" height="24" rx="4" fill="#2b2530" stroke="#241f2c" stroke-width="4"/>` +
    `<path d="M46 78 h28" stroke="#241f2c" stroke-width="3" opacity=".5"/>`,
  bottle: (c) =>
    `<rect x="42" y="44" width="36" height="58" rx="9" fill="#f6efe3" stroke="#241f2c" stroke-width="4"/>` +
    `<path d="M46 66 h28 v26 a5 5 0 0 1 -5 5 h-18 a5 5 0 0 1 -5 -5 z" fill="${c}" fill-opacity=".85" stroke="#241f2c" stroke-width="3"/>` +
    `<rect x="52" y="24" width="16" height="20" rx="4" fill="#2b2530" stroke="#241f2c" stroke-width="4"/>` +
    `<path d="M46 14 h28" stroke="#241f2c" stroke-width="4"/>`,
  compact: (c) =>
    `<path d="M34 38 q26 -20 52 0" fill="#f6efe3" stroke="#241f2c" stroke-width="4"/>` +
    `<circle cx="60" cy="66" r="31" fill="#2b2530" stroke="#241f2c" stroke-width="4"/>` +
    `<circle cx="60" cy="66" r="22" fill="${c}" stroke="#241f2c" stroke-width="3"/>`,
  jar: (c) =>
    `<rect x="34" y="52" width="52" height="42" rx="11" fill="#f6efe3" stroke="#241f2c" stroke-width="4"/>` +
    `<rect x="42" y="64" width="36" height="18" rx="7" fill="${c}" stroke="#241f2c" stroke-width="3"/>` +
    `<rect x="32" y="34" width="56" height="18" rx="7" fill="#2b2530" stroke="#241f2c" stroke-width="4"/>`,
  palette: (c) =>
    `<rect x="24" y="38" width="72" height="48" rx="11" fill="#2b2530" stroke="#241f2c" stroke-width="4"/>` +
    `<circle cx="42" cy="54" r="8" fill="${c}" stroke="#241f2c" stroke-width="3"/>` +
    `<circle cx="60" cy="54" r="8" fill="${c}" fill-opacity=".72" stroke="#241f2c" stroke-width="3"/>` +
    `<circle cx="78" cy="54" r="8" fill="${c}" fill-opacity=".48" stroke="#241f2c" stroke-width="3"/>` +
    `<rect x="36" y="68" width="48" height="8" rx="4" fill="#e9e2d4"/>`,
  pencil: (c) =>
    `<g transform="rotate(-32 60 60)">` +
    `<rect x="53" y="28" width="14" height="56" rx="3" fill="${c}" stroke="#241f2c" stroke-width="4"/>` +
    `<path d="M53 84 L60 102 L67 84 Z" fill="#f6efe3" stroke="#241f2c" stroke-width="4" stroke-linejoin="round"/>` +
    `<rect x="53" y="14" width="14" height="14" rx="4" fill="#2b2530" stroke="#241f2c" stroke-width="4"/>` +
    `</g>`,
  tube: (c) =>
    `<path d="M44 28 h32 v18 l7 48 q2 10 -8 10 h-30 q-10 0 -8 -10 l7 -48 z" fill="#f6efe3" stroke="#241f2c" stroke-width="4" stroke-linejoin="round"/>` +
    `<path d="M49 40 h22 l5 42 q1 6 -5 6 h-22 q-6 0 -5 -6 z" fill="${c}" fill-opacity=".82" stroke="#241f2c" stroke-width="3"/>` +
    `<rect x="48" y="14" width="24" height="14" rx="5" fill="#2b2530" stroke="#241f2c" stroke-width="4"/>`,
  mascara: (c) =>
    `<rect x="49" y="56" width="22" height="44" rx="7" fill="${c}" stroke="#241f2c" stroke-width="4"/>` +
    `<rect x="52" y="34" width="16" height="22" rx="4" fill="#e9e2d4" stroke="#241f2c" stroke-width="4"/>` +
    `<path d="M60 34 V16" stroke="#241f2c" stroke-width="4"/>` +
    `<path d="M50 20 l-9 -8 M60 16 v-9 M70 20 l9 -8" stroke="#241f2c" stroke-width="4" stroke-linecap="round"/>`,
  spray: (c) =>
    `<rect x="45" y="46" width="30" height="56" rx="9" fill="${c}" fill-opacity=".72" stroke="#241f2c" stroke-width="4"/>` +
    `<rect x="52" y="28" width="16" height="18" rx="4" fill="#2b2530" stroke="#241f2c" stroke-width="4"/>` +
    `<path d="M70 26 l14 -7 M70 35 h14 M70 44 l14 7" stroke="#241f2c" stroke-width="4" stroke-linecap="round"/>`,
  brush: (c) =>
    `<g transform="rotate(22 60 60)">` +
    `<rect x="53" y="46" width="14" height="56" rx="6" fill="#2b2530" stroke="#241f2c" stroke-width="4"/>` +
    `<path d="M46 44 q14 -36 28 0 z" fill="${c}" stroke="#241f2c" stroke-width="4" stroke-linejoin="round"/>` +
    `<rect x="49" y="40" width="22" height="10" rx="3" fill="#e9e2d4" stroke="#241f2c" stroke-width="3"/>` +
    `</g>`,
  sponge: (c) =>
    `<path d="M60 20 q27 26 27 52 a27 27 0 0 1 -54 0 q0 -26 27 -52 z" fill="${c}" stroke="#241f2c" stroke-width="4" stroke-linejoin="round"/>` +
    `<path d="M48 80 q12 -8 24 0" fill="none" stroke="#241f2c" stroke-width="3" opacity=".55"/>`,
  stick: (c) =>
    `<rect x="46" y="56" width="28" height="44" rx="7" fill="#e9e2d4" stroke="#241f2c" stroke-width="4"/>` +
    `<path d="M51 56 V36 q0 -11 9 -11 t9 11 v20 z" fill="${c}" stroke="#241f2c" stroke-width="4" stroke-linejoin="round"/>`,
  lashes: (c) =>
    `<path d="M20 72 Q60 34 100 72" fill="none" stroke="${c}" stroke-width="6" stroke-linecap="round"/>` +
    `<path d="M32 58 l-9 -15 M46 48 l-4 -17 M60 44 v-19 M74 48 l4 -17 M88 58 l9 -15" stroke="#241f2c" stroke-width="4" stroke-linecap="round"/>`,
  liner: (c) =>
    `<g transform="rotate(35 60 60)">` +
    `<rect x="55" y="18" width="10" height="68" rx="5" fill="${c}" stroke="#241f2c" stroke-width="4"/>` +
    `<path d="M55 86 L60 104 L65 86 Z" fill="#f6efe3" stroke="#241f2c" stroke-width="4" stroke-linejoin="round"/>` +
    `</g>`,
  sticker: (c) =>
    `<ellipse cx="60" cy="62" rx="34" ry="23" fill="${c}" fill-opacity=".8" stroke="#241f2c" stroke-width="4"/>` +
    `<path d="M40 62 q20 -12 40 0" fill="none" stroke="#241f2c" stroke-width="3" opacity=".45"/>`,
  pot: (c) =>
    `<circle cx="60" cy="68" r="30" fill="#f6efe3" stroke="#241f2c" stroke-width="4"/>` +
    `<circle cx="60" cy="68" r="21" fill="${c}" stroke="#241f2c" stroke-width="3"/>` +
    `<rect x="34" y="26" width="52" height="14" rx="6" fill="#2b2530" stroke="#241f2c" stroke-width="4"/>`,
  tool: (c) =>
    `<path d="M42 104 L55 34 M78 104 L65 34" fill="none" stroke="#241f2c" stroke-width="6" stroke-linecap="round"/>` +
    `<circle cx="60" cy="24" r="10" fill="${c}" stroke="#241f2c" stroke-width="4"/>`,
  pad: (c) =>
    `<circle cx="60" cy="62" r="35" fill="${c}" stroke="#241f2c" stroke-width="4"/>` +
    `<circle cx="60" cy="62" r="22" fill="none" stroke="#241f2c" stroke-width="3" stroke-dasharray="4 5" opacity=".5"/>`,
};

export function makeupSvg(shape, colorHex, size = 56) {
  const c = /^#[0-9a-fA-F]{6}$/.test(String(colorHex || "")) ? String(colorHex) : "#c23b2c";
  const body = (SHAPES[shape] || SHAPES.jar)(c);
  const px = Math.max(20, Number(size) || 56);
  return `<svg class="mk-svg" width="${px}" height="${px}" viewBox="0 0 120 120" fill="none" aria-hidden="true">${body}</svg>`;
}

export const MAKEUP_SHAPES = Object.keys(SHAPES);
