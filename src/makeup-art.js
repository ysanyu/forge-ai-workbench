// 懒人化妆 · 化妆品 SVG 立绘（纯函数，无顶层 import；桌面端与手机 H5 共用）
// 写实包装风格：金属 / 玻璃 / 哑光 / 珠光渐变 + 高光 + 标签，主色（一键换的颜色）用在膏体 / 液体 / 粉体上，换色立即生效。
// 每个 SVG 用递增编号做渐变 id 前缀，避免同页多个 SVG 的 <defs> id 冲突。

let mkSeq = 0;

function hexRgb(hex) {
  const h = String(hex || "").replace("#", "");
  if (!/^[0-9a-fA-F]{6}$/.test(h)) return [194, 59, 44];
  return [parseInt(h.slice(0, 2), 16), parseInt(h.slice(2, 4), 16), parseInt(h.slice(4, 6), 16)];
}
function toHex(rgb) {
  const ch = (n) => Math.max(0, Math.min(255, Math.round(n))).toString(16).padStart(2, "0");
  return "#" + ch(rgb[0]) + ch(rgb[1]) + ch(rgb[2]);
}
const lite = (c, t) => { const p = hexRgb(c); const k = Math.max(0, Math.min(1, t)); return toHex(p.map((v) => v + (255 - v) * k)); };
const deep = (c, t) => { const p = hexRgb(c); const k = Math.max(0, Math.min(1, t)); return toHex(p.map((v) => v * (1 - k))); };

const stop = (o, col, op) => `<stop offset="${o}" stop-color="${col}"${op == null ? "" : ` stop-opacity="${op}"`}/>`;
function lg(id, stops, x1 = 0, y1 = 0, x2 = 0, y2 = 1) {
  return `<linearGradient id="${id}" x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}">${stops.map((s) => stop(s[0], s[1], s[2])).join("")}</linearGradient>`;
}
function rg(id, stops, cx = 0.5, cy = 0.5, r = 0.5) {
  return `<radialGradient id="${id}" cx="${cx}" cy="${cy}" r="${r}">${stops.map((s) => stop(s[0], s[1], s[2])).join("")}</radialGradient>`;
}

const SHADOW = `<ellipse cx="60" cy="128" rx="32" ry="5.5" fill="#1b1424" opacity=".15"/>`;

// 通用包装材质渐变（每个 SVG 独立 id）
function commonDefs(u) {
  return (
    lg(`${u}g`, [[0, "#f9e4ae"], [0.28, "#e6bf72"], [0.55, "#b17f38"], [0.78, "#ecc981"], [1, "#8a6026"]], 0, 0, 1, 0) +
    lg(`${u}s`, [[0, "#f8f9fb"], [0.32, "#c5c9d2"], [0.6, "#f0f2f6"], [1, "#959ba7"]], 0, 0, 1, 0) +
    lg(`${u}d`, [[0, "#4c4553"], [0.3, "#241f2c"], [0.56, "#3c3544"], [1, "#100d16"]], 0, 0, 1, 0) +
    lg(`${u}gl`, [[0, "#fffdf9"], [0.35, "#f4ede2"], [0.72, "#e5dbcd"], [1, "#faf6ef"]], 0, 0, 1, 0)
  );
}
const colorDefs = (u, c) =>
  lg(`${u}lq`, [[0, lite(c, 0.32)], [0.42, c], [1, deep(c, 0.34)]], 0, 0, 0, 1) +
  rg(`${u}pan`, [[0, lite(c, 0.48)], [0.55, c], [1, deep(c, 0.3)]], 0.42, 0.38, 0.68) +
  lg(`${u}b`, [[0, lite(c, 0.35)], [0.42, c], [0.86, deep(c, 0.28)], [1, deep(c, 0.42)]], 0, 0, 1, 0);

const SHAPES = {
  lipstick: (c, u) =>
    SHADOW +
    `<defs>${colorDefs(u, c)}</defs>` +
    `<rect x="40" y="78" width="40" height="48" rx="7" fill="url(#${u}g)"/>` +
    `<rect x="40" y="78" width="40" height="4" rx="2" fill="#fff" opacity=".38"/>` +
    `<rect x="44" y="86" width="5" height="34" rx="2.5" fill="#fff" opacity=".3"/>` +
    `<rect x="40" y="118" width="40" height="6" rx="3" fill="#5f4017" opacity=".32"/>` +
    `<rect x="48" y="58" width="24" height="22" rx="3" fill="url(#${u}s)"/>` +
    `<rect x="50" y="60" width="4" height="18" rx="2" fill="#fff" opacity=".45"/>` +
    `<path d="M48 60 L48 38 Q48 26 56 22 L66 17 Q72 15 72 23 L72 60 Z" fill="url(#${u}b)"/>` +
    `<path d="M51 58 L51 38 Q51 29 57 25 L61 23 L61 58 Z" fill="#fff" opacity=".26"/>` +
    `<path d="M68 22 L68 58" stroke="${deep(c, 0.45)}" stroke-opacity=".3" stroke-width="1.5"/>` +
    `<ellipse cx="60" cy="60" rx="12" ry="2.4" fill="${deep(c, 0.35)}" opacity=".4"/>`,

  gloss: (c, u) =>
    SHADOW +
    `<defs>${colorDefs(u, c)}</defs>` +
    `<rect x="43" y="42" width="34" height="74" rx="11" fill="url(#${u}gl)" stroke="#8a7370" stroke-opacity=".35" stroke-width="1.2"/>` +
    `<path d="M47 62 Q47 54 53 54 L67 54 Q73 54 73 62 L73 103 Q73 108 68 108 L52 108 Q47 108 47 103 Z" fill="url(#${u}lq)"/>` +
    `<ellipse cx="60" cy="55" rx="12.5" ry="2.6" fill="${lite(c, 0.5)}" opacity=".8"/>` +
    `<rect x="49" y="62" width="4" height="40" rx="2" fill="#fff" opacity=".42"/>` +
    `<rect x="65" y="60" width="3" height="44" rx="1.5" fill="${deep(c, 0.45)}" opacity=".28"/>` +
    `<rect x="47" y="76" width="26" height="16" rx="3" fill="#fff" opacity=".82"/>` +
    `<rect x="50" y="80" width="12" height="2.4" rx="1.2" fill="${deep(c, 0.38)}" opacity=".8"/>` +
    `<rect x="50" y="85" width="18" height="2" rx="1" fill="#9a8f8a" opacity=".6"/>` +
    `<rect x="51" y="28" width="18" height="16" rx="2" fill="url(#${u}g)"/>` +
    `<rect x="47" y="12" width="26" height="24" rx="7" fill="url(#${u}d)"/>` +
    `<rect x="50" y="15" width="5" height="17" rx="2.5" fill="#fff" opacity=".28"/>`,

  bottle: (c, u) =>
    SHADOW +
    `<defs>${colorDefs(u, c)}</defs>` +
    `<rect x="49" y="16" width="22" height="26" rx="5" fill="url(#${u}d)"/>` +
    `<rect x="52" y="19" width="4" height="18" rx="2" fill="#fff" opacity=".25"/>` +
    `<rect x="53" y="42" width="14" height="12" rx="2" fill="url(#${u}s)"/>` +
    `<path d="M52 54 L68 54 Q80 54 80 66 L80 106 Q80 118 68 118 L52 118 Q40 118 40 106 L40 66 Q40 54 52 54 Z" fill="url(#${u}gl)" stroke="#a39383" stroke-opacity=".4" stroke-width="1.2"/>` +
    `<path d="M44 74 L76 74 L76 104 Q76 114 66 114 L54 114 Q44 114 44 104 Z" fill="url(#${u}lq)"/>` +
    `<ellipse cx="60" cy="74" rx="16" ry="3" fill="${lite(c, 0.5)}" opacity=".75"/>` +
    `<rect x="46" y="78" width="4" height="30" rx="2" fill="#fff" opacity=".48"/>` +
    `<rect x="46" y="84" width="28" height="20" rx="3" fill="#fff" opacity=".86"/>` +
    `<rect x="50" y="89" width="14" height="2.6" rx="1.3" fill="${deep(c, 0.4)}"/>` +
    `<rect x="50" y="94" width="20" height="2" rx="1" fill="#a59a93" opacity=".7"/>` +
    `<rect x="50" y="98" width="10" height="2" rx="1" fill="#c3bab4" opacity=".7"/>`,

  compact: (c, u) =>
    SHADOW +
    `<defs>${colorDefs(u, c)}${rg(`${u}gm`, [[0, "#f7e0a6"], [0.55, "#c8963f"], [1, "#7d5620"]], 0.4, 0.35, 0.75)}` +
    lg(`${u}mr`, [[0, "#eef2f5"], [0.45, "#ffffff"], [1, "#b9c2cc"]], 0, 0, 1, 1) + `</defs>` +
    `<path d="M24 82 A36 36 0 0 1 96 82 Z" fill="url(#${u}d)"/>` +
    `<path d="M30 76 A29 29 0 0 1 90 76 Z" fill="url(#${u}mr)"/>` +
    `<path d="M40 58 L58 40 L68 40 L46 66 Z" fill="#fff" opacity=".55"/>` +
    `<circle cx="60" cy="84" r="36" fill="url(#${u}gm)"/>` +
    `<circle cx="60" cy="84" r="36" fill="none" stroke="#fff" stroke-opacity=".25" stroke-width="1.4"/>` +
    `<circle cx="60" cy="84" r="30" fill="#f6f0e6"/>` +
    `<circle cx="60" cy="84" r="26" fill="url(#${u}pan)"/>` +
    `<circle cx="60" cy="84" r="26" fill="none" stroke="${deep(c, 0.35)}" stroke-opacity=".35" stroke-width="1.5"/>` +
    `<g fill="${lite(c, 0.55)}" opacity=".4"><circle cx="53" cy="78" r="1.4"/><circle cx="66" cy="74" r="1"/><circle cx="60" cy="90" r="1.6"/><circle cx="70" cy="88" r="1.1"/><circle cx="50" cy="90" r="1"/></g>` +
    `<path d="M44 76 A20 20 0 0 1 56 64" stroke="#fff" stroke-opacity=".5" stroke-width="3" stroke-linecap="round" fill="none"/>` +
    `<path d="M30 74 A38 38 0 0 1 60 48" stroke="#fff" stroke-opacity=".4" stroke-width="2.4" stroke-linecap="round" fill="none"/>`,

  jar: (c, u) =>
    SHADOW +
    `<defs>${colorDefs(u, c)}</defs>` +
    `<rect x="32" y="30" width="56" height="24" rx="9" fill="url(#${u}d)"/>` +
    `<rect x="32" y="33" width="56" height="3" rx="1.5" fill="#fff" opacity=".18"/>` +
    `<rect x="37" y="34" width="5" height="14" rx="2.5" fill="#fff" opacity=".3"/>` +
    `<rect x="34" y="54" width="52" height="62" rx="13" fill="url(#${u}gl)" stroke="#a39383" stroke-opacity=".35" stroke-width="1.2"/>` +
    `<path d="M39 74 Q39 68 45 68 L75 68 Q81 68 81 74 L81 104 Q81 111 74 111 L46 111 Q39 111 39 104 Z" fill="url(#${u}lq)"/>` +
    `<ellipse cx="60" cy="68" rx="20" ry="3.2" fill="${lite(c, 0.52)}" opacity=".85"/>` +
    `<rect x="42" y="72" width="4" height="34" rx="2" fill="#fff" opacity=".42"/>` +
    `<rect x="42" y="82" width="36" height="14" rx="3" fill="#fff" opacity=".84"/>` +
    `<rect x="46" y="86" width="14" height="2.4" rx="1.2" fill="${deep(c, 0.4)}"/>` +
    `<rect x="46" y="91" width="22" height="2" rx="1" fill="#a59a93" opacity=".65"/>`,

  palette: (c, u) =>
    SHADOW +
    `<defs>` +
    lg(`${u}p1`, [[0, lite(c, 0.4)], [1, c]], 0, 0, 1, 1) +
    lg(`${u}p2`, [[0, c], [1, deep(c, 0.3)]], 0, 0, 1, 1) +
    lg(`${u}p3`, [[0, lite(c, 0.35)], [1, deep(c, 0.25)]], 0, 0, 1, 1) +
    `</defs>` +
    `<rect x="20" y="24" width="80" height="34" rx="7" fill="url(#${u}s)" stroke="#8c8f98" stroke-opacity=".4"/>` +
    `<path d="M28 52 L52 28 L64 28 L36 56 Z" fill="#fff" opacity=".45"/>` +
    `<rect x="20" y="24" width="80" height="34" rx="7" fill="none" stroke="#fff" stroke-opacity=".3"/>` +
    `<rect x="20" y="62" width="80" height="48" rx="8" fill="url(#${u}d)"/>` +
    `<rect x="20" y="62" width="80" height="4" rx="2" fill="#fff" opacity=".12"/>` +
    `<rect x="26" y="70" width="18" height="32" rx="4" fill="url(#${u}p1)"/>` +
    `<rect x="48" y="70" width="18" height="32" rx="4" fill="url(#${u}p2)"/>` +
    `<rect x="70" y="70" width="18" height="32" rx="4" fill="url(#${u}p3)"/>` +
    `<rect x="28" y="72" width="3" height="26" rx="1.5" fill="#fff" opacity=".3"/>` +
    `<rect x="50" y="72" width="3" height="26" rx="1.5" fill="#fff" opacity=".25"/>` +
    `<rect x="72" y="72" width="3" height="26" rx="1.5" fill="#fff" opacity=".25"/>`,

  pencil: (c, u) =>
    SHADOW +
    `<defs>` +
    lg(`${u}bar`, [[0, lite(c, 0.35)], [0.4, c], [0.85, deep(c, 0.28)], [1, deep(c, 0.42)]], 0, 0, 1, 0) +
    lg(`${u}wood`, [[0, "#f2d7b3"], [1, "#c99a68"]], 0, 0, 1, 0) +
    lg(`${u}tip`, [[0, lite(c, 0.18)], [1, deep(c, 0.42)]], 0, 0, 1, 0) +
    `</defs>` +
    `<g transform="rotate(-30 60 74)">` +
    `<rect x="52" y="24" width="16" height="72" rx="4" fill="url(#${u}bar)"/>` +
    `<rect x="55" y="28" width="4" height="62" rx="2" fill="#fff" opacity=".3"/>` +
    `<rect x="52" y="22" width="16" height="13" rx="4" fill="url(#${u}d)"/>` +
    `<rect x="52" y="87" width="16" height="10" fill="url(#${u}g)"/>` +
    `<path d="M52 97 L60 119 L68 97 Z" fill="url(#${u}wood)"/>` +
    `<path d="M56.4 107.5 L60 119 L63.6 107.5 Z" fill="url(#${u}tip)"/>` +
    `<path d="M52 97 L60 119 L68 97" fill="none" stroke="#7b5b3e" stroke-opacity=".25" stroke-width="1"/>` +
    `</g>`,

  tube: (c, u) =>
    SHADOW +
    `<defs>${colorDefs(u, c)}${lg(`${u}cr`, [[0, "#fffdf9"], [0.45, "#f6efe4"], [1, "#d6cbbb"]], 0, 0, 1, 0)}</defs>` +
    `<rect x="45" y="104" width="30" height="20" rx="5" fill="url(#${u}d)"/>` +
    `<rect x="49" y="108" width="4" height="12" rx="2" fill="#fff" opacity=".22"/>` +
    `<path d="M43 104 L43 48 Q43 38 52 36 L68 36 Q77 38 77 48 L77 104 Z" fill="url(#${u}cr)" stroke="#b6a48f" stroke-opacity=".4"/>` +
    `<rect x="49" y="54" width="22" height="38" rx="4" fill="url(#${u}lq)"/>` +
    `<rect x="51" y="57" width="3" height="30" rx="1.5" fill="#fff" opacity=".4"/>` +
    `<rect x="51" y="96" width="14" height="2.2" rx="1.1" fill="#8d7c6d" opacity=".6"/>` +
    `<rect x="41" y="26" width="38" height="11" rx="3" fill="url(#${u}s)"/>` +
    `<path d="M46 27 v9 M51 27 v9 M56 27 v9 M61 27 v9 M66 27 v9 M71 27 v9 M76 27 v9" stroke="#7d828c" stroke-opacity=".45" stroke-width="1"/>`,

  mascara: (c, u) =>
    SHADOW +
    `<defs>${colorDefs(u, c)}</defs>` +
    `<rect x="49" y="52" width="24" height="66" rx="10" fill="url(#${u}lq)"/>` +
    `<rect x="52" y="58" width="4" height="50" rx="2" fill="#fff" opacity=".35"/>` +
    `<rect x="49" y="74" width="24" height="18" rx="2" fill="#fff" opacity=".8"/>` +
    `<rect x="53" y="79" width="10" height="2.2" rx="1.1" fill="#3b3340" opacity=".8"/>` +
    `<rect x="53" y="84" width="16" height="1.8" rx=".9" fill="#9a8f8a" opacity=".7"/>` +
    `<rect x="45" y="20" width="32" height="34" rx="8" fill="url(#${u}d)"/>` +
    `<rect x="49" y="24" width="5" height="24" rx="2.5" fill="#fff" opacity=".26"/>` +
    `<rect x="45" y="49" width="32" height="4" rx="2" fill="${c}" opacity=".9"/>`,

  spray: (c, u) =>
    SHADOW +
    `<defs>${colorDefs(u, c)}</defs>` +
    `<rect x="40" y="50" width="40" height="68" rx="14" fill="url(#${u}gl)" stroke="#9aa8b0" stroke-opacity=".4"/>` +
    `<rect x="44" y="82" width="32" height="32" rx="10" fill="${c}" opacity=".6"/>` +
    `<ellipse cx="60" cy="82" rx="16" ry="2.4" fill="#fff" opacity=".65"/>` +
    `<rect x="44" y="56" width="4" height="50" rx="2" fill="#fff" opacity=".42"/>` +
    `<rect x="45" y="64" width="30" height="18" rx="3" fill="#fff" opacity=".84"/>` +
    `<rect x="49" y="69" width="12" height="2.4" rx="1.2" fill="${deep(c, 0.45)}"/>` +
    `<rect x="49" y="74" width="20" height="2" rx="1" fill="#a59a93" opacity=".7"/>` +
    `<rect x="52" y="40" width="16" height="12" rx="2" fill="url(#${u}s)"/>` +
    `<rect x="48" y="25" width="24" height="16" rx="5" fill="url(#${u}d)"/>` +
    `<rect x="51" y="28" width="4" height="10" rx="2" fill="#fff" opacity=".25"/>` +
    `<rect x="70" y="29" width="5" height="6" rx="1.5" fill="url(#${u}s)"/>` +
    `<g fill="#fff"><circle cx="82" cy="31" r="1.4" opacity=".75"/><circle cx="88" cy="26" r="1.1" opacity=".6"/><circle cx="90" cy="34" r="1.6" opacity=".55"/><circle cx="96" cy="29" r=".9" opacity=".45"/><circle cx="85" cy="39" r="1.1" opacity=".5"/></g>`,

  brush: (c, u) =>
    SHADOW +
    `<defs>${rg(`${u}br`, [[0, deep(c, 0.15)], [0.55, c], [1, lite(c, 0.5)]], 0.5, 0.95, 0.9)}</defs>` +
    `<g transform="rotate(20 60 74)">` +
    `<rect x="52" y="62" width="16" height="64" rx="8" fill="url(#${u}d)"/>` +
    `<rect x="56" y="68" width="3.5" height="52" rx="1.7" fill="#fff" opacity=".2"/>` +
    `<rect x="48" y="46" width="24" height="20" rx="4" fill="url(#${u}g)"/>` +
    `<rect x="50" y="49" width="3" height="14" rx="1.5" fill="#fff" opacity=".35"/>` +
    `<path d="M46 48 Q42 26 52 16 Q60 8 68 16 Q78 26 74 48 Z" fill="url(#${u}br)"/>` +
    `<path d="M52 46 Q50 30 56 18 M60 46 Q60 30 60 14 M68 46 Q70 30 64 18 M56 46 Q55 32 58 20 M64 46 Q65 32 62 20" stroke="${deep(c, 0.45)}" stroke-opacity=".35" stroke-width="1" fill="none"/>` +
    `<path d="M48 44 Q46 32 52 21" stroke="#fff" stroke-opacity=".25" stroke-width="1.6" fill="none"/>` +
    `</g>`,

  sponge: (c, u) =>
    SHADOW +
    `<defs>${rg(`${u}sp`, [[0, lite(c, 0.48)], [0.5, c], [1, deep(c, 0.35)]], 0.36, 0.28, 0.82)}</defs>` +
    `<path d="M60 18 Q86 44 86 76 Q86 112 60 112 Q34 112 34 76 Q34 44 60 18 Z" fill="url(#${u}sp)"/>` +
    `<path d="M44 74 Q42 94 52 102" stroke="#fff" stroke-opacity=".32" stroke-width="4" stroke-linecap="round" fill="none"/>` +
    `<g fill="${deep(c, 0.3)}" opacity=".18"><circle cx="52" cy="70" r="1.6"/><circle cx="66" cy="62" r="1.2"/><circle cx="60" cy="84" r="1.8"/><circle cx="72" cy="88" r="1.3"/><circle cx="48" cy="92" r="1.2"/><circle cx="64" cy="100" r="1.4"/><circle cx="56" cy="50" r="1.2"/></g>` +
    `<path d="M40 88 Q60 96 80 86" stroke="${deep(c, 0.25)}" stroke-opacity=".25" stroke-width="1.5" fill="none"/>`,

  stick: (c, u) =>
    SHADOW +
    `<defs>${colorDefs(u, c)}</defs>` +
    `<rect x="42" y="72" width="36" height="48" rx="8" fill="url(#${u}g)"/>` +
    `<rect x="42" y="72" width="36" height="4" fill="#fff" opacity=".3"/>` +
    `<rect x="46" y="80" width="5" height="32" rx="2.5" fill="#fff" opacity=".28"/>` +
    `<rect x="42" y="92" width="36" height="10" fill="${c}" opacity=".88"/>` +
    `<rect x="42" y="110" width="36" height="6" rx="3" fill="#5f4017" opacity=".3"/>` +
    `<path d="M48 72 L48 46 Q48 30 60 30 Q72 30 72 46 L72 72 Z" fill="url(#${u}b)"/>` +
    `<rect x="52" y="40" width="4" height="26" rx="2" fill="#fff" opacity=".35"/>` +
    `<ellipse cx="60" cy="72" rx="12" ry="2.4" fill="${deep(c, 0.4)}" opacity=".35"/>`,

  lashes: (c, u) =>
    SHADOW +
    `<path d="M20 92 Q60 56 100 92" fill="none" stroke="#e9dfd2" stroke-width="18" stroke-linecap="round" opacity=".55"/>` +
    `<path d="M24 86 Q60 58 96 86" fill="none" stroke="#1b161f" stroke-width="4.5" stroke-linecap="round"/>` +
    `<path d="M30 81 Q24 70 22 60 M38 75 Q34 62 34 52 M47 70 Q45 56 46 44 M56 67 Q56 52 59 40 M65 67 Q67 52 72 42 M74 70 Q78 57 85 48 M83 76 Q88 66 94 60" fill="none" stroke="#1b161f" stroke-width="2.6" stroke-linecap="round"/>` +
    `<path d="M34 78 l-5 -14 M42 73 l-2 -14 M51 68 l1 -14 M60 66 l4 -14 M69 68 l6 -13 M78 73 l8 -12 M87 80 l6 -10" fill="none" stroke="${lite(c, 0.25)}" stroke-width="1.3" stroke-linecap="round" opacity=".85"/>`,

  liner: (c, u) =>
    SHADOW +
    `<defs>${lg(`${u}tip`, [[0, lite(c, 0.25)], [1, deep(c, 0.45)]], 0, 0, 1, 0)}</defs>` +
    `<g transform="rotate(34 60 74)">` +
    `<rect x="54" y="12" width="12" height="80" rx="5" fill="url(#${u}d)"/>` +
    `<rect x="56.5" y="18" width="3" height="62" rx="1.5" fill="#fff" opacity=".24"/>` +
    `<rect x="54" y="56" width="12" height="8" fill="${lite(c, 0.3)}" opacity=".9"/>` +
    `<rect x="54" y="84" width="12" height="10" rx="2" fill="url(#${u}s)"/>` +
    `<path d="M54 94 L54 105 L60 119 L66 105 L66 94 Z" fill="url(#${u}tip)"/>` +
    `</g>`,

  sticker: (c, u) =>
    SHADOW +
    `<defs>${lg(`${u}pp`, [[0, "#fffdf8"], [1, "#efe5d5"]], 0, 0, 1, 1)}</defs>` +
    `<rect x="22" y="32" width="76" height="78" rx="8" fill="url(#${u}pp)" stroke="#d8cdbd"/>` +
    `<path d="M22 40 L98 40" stroke="#fff" opacity=".65" stroke-width="1"/>` +
    `<ellipse cx="60" cy="60" rx="24" ry="9" fill="${c}" opacity=".55" transform="rotate(-8 60 60)"/>` +
    `<ellipse cx="60" cy="60" rx="24" ry="9" fill="none" stroke="#fff" stroke-opacity=".7" stroke-width="1.4" transform="rotate(-8 60 60)"/>` +
    `<ellipse cx="60" cy="88" rx="24" ry="9" fill="${c}" opacity=".45" transform="rotate(6 60 88)"/>` +
    `<ellipse cx="60" cy="88" rx="24" ry="9" fill="none" stroke="#fff" stroke-opacity=".6" stroke-width="1.4" transform="rotate(6 60 88)"/>` +
    `<path d="M40 58 Q50 54 60 55" stroke="#fff" stroke-opacity=".6" stroke-width="1.8" fill="none" stroke-linecap="round"/>` +
    `<path d="M86 98 L98 98 L98 110 Z" fill="#e3d8c8"/>`,

  pot: (c, u) =>
    SHADOW +
    `<defs>${colorDefs(u, c)}</defs>` +
    `<ellipse cx="60" cy="30" rx="30" ry="9" fill="url(#${u}g)"/>` +
    `<ellipse cx="60" cy="33" rx="30" ry="9" fill="${deep(c, 0.5)}" opacity=".22"/>` +
    `<path d="M34 46 L34 96 Q34 112 60 112 Q86 112 86 96 L86 46 Z" fill="url(#${u}gl)"/>` +
    `<path d="M35 54 L35 96 Q35 110 60 110 Q85 110 85 96 L85 54 Z" fill="url(#${u}lq)" opacity=".93"/>` +
    `<ellipse cx="60" cy="46" rx="26" ry="9" fill="#f7f1e8"/>` +
    `<ellipse cx="60" cy="50" rx="22" ry="7.5" fill="url(#${u}pan)"/>` +
    `<path d="M44 49 Q52 44 62 44" stroke="#fff" stroke-opacity=".5" stroke-width="2" fill="none" stroke-linecap="round"/>` +
    `<path d="M39 58 L39 94 Q39 102 48 105" stroke="#fff" stroke-opacity=".45" stroke-width="3" fill="none" stroke-linecap="round"/>` +
    `<path d="M34 46 L34 96 Q34 112 60 112 Q86 112 86 96 L86 46" fill="none" stroke="#a39383" stroke-opacity=".35" stroke-width="1.2"/>`,

  tool: (c, u) =>
    SHADOW +
    `<path d="M44 120 L58 78" stroke="url(#${u}s)" stroke-width="7" stroke-linecap="round"/>` +
    `<path d="M76 120 L62 78" stroke="url(#${u}s)" stroke-width="7" stroke-linecap="round"/>` +
    `<path d="M46 110 L56 84" stroke="${c}" stroke-width="2.4" stroke-linecap="round" opacity=".8"/>` +
    `<path d="M74 110 L64 84" stroke="${c}" stroke-width="2.4" stroke-linecap="round" opacity=".8"/>` +
    `<path d="M36 64 Q60 40 84 64" fill="none" stroke="url(#${u}s)" stroke-width="8" stroke-linecap="round"/>` +
    `<path d="M42 70 Q60 50 78 70" fill="none" stroke="url(#${u}d)" stroke-width="4" stroke-linecap="round"/>` +
    `<path d="M42 60 Q60 38 78 60" fill="none" stroke="#fff" stroke-opacity=".45" stroke-width="1.6"/>` +
    `<circle cx="60" cy="78" r="5" fill="url(#${u}g)"/>` +
    `<circle cx="60" cy="78" r="1.8" fill="#5f4017" opacity=".7"/>`,

  pad: (c, u) =>
    SHADOW +
    `<defs>${rg(`${u}cot`, [[0, "#ffffff"], [0.68, "#f6f0e6"], [1, "#d9ccb8"]], 0.42, 0.36, 0.72)}</defs>` +
    `<circle cx="62" cy="94" r="34" fill="#e7dccb"/>` +
    `<circle cx="58" cy="84" r="34" fill="#f2ebde"/>` +
    `<circle cx="60" cy="68" r="36" fill="url(#${u}cot)"/>` +
    `<circle cx="60" cy="68" r="36" fill="none" stroke="#d5c7b3" stroke-opacity=".6"/>` +
    `<circle cx="60" cy="68" r="27" fill="none" stroke="${c}" stroke-opacity=".55" stroke-width="1.4" stroke-dasharray="2 5" stroke-linecap="round"/>` +
    `<path d="M40 54 Q52 42 68 42" stroke="#fff" stroke-opacity=".75" stroke-width="4" fill="none" stroke-linecap="round"/>` +
    `<g fill="${deep(c, 0.25)}" opacity=".25"><circle cx="52" cy="76" r="1.2"/><circle cx="66" cy="60" r="1"/><circle cx="70" cy="78" r="1.3"/><circle cx="58" cy="88" r="1"/></g>`,
};

export const MAKEUP_ART_VERSION = 2;

export function makeupSvg(shape, colorHex, size = 56) {
  const c = /^#[0-9a-fA-F]{6}$/.test(String(colorHex || "")) ? String(colorHex) : "#c23b2c";
  const u = `m${++mkSeq}t`;
  const body = (SHAPES[shape] || SHAPES.jar)(c, u);
  const px = Math.max(20, Number(size) || 56);
  const py = Math.round((px * 140) / 120);
  return `<svg class="mk-svg mk-art-v2" width="${px}" height="${py}" viewBox="0 0 120 140" fill="none" aria-hidden="true"><defs>${commonDefs(u)}</defs>${body}</svg>`;
}

export const MAKEUP_SHAPES = Object.keys(SHAPES);
