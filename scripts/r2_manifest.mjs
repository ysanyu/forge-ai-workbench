#!/usr/bin/env node
// 把 GitHub Release 的 latest.json 改写成走 R2 / CDN 的清单。
//
// 为什么需要 rewrite：tauri-action 生成的 latest.json 里，每个平台的 url 是
// `https://api.github.com/.../releases/assets/<id>`（不是文件名）。上传到 R2 后
// 要换成 `<publicBase>/<tag>/<文件名>`，所以要先拿 Release 的 assets 列表做 id → name 映射。
//
// 用法：
//   node scripts/r2_manifest.mjs <latest.json> <release.json> <publicBase> <tag> <outDir>
//
// release.json 用 `gh api repos/<owner>/<repo>/releases/tags/<tag>` 取。

import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { join } from "node:path";

const [, , latestPath, releasePath, publicBase, tag, outDir = "mirror"] = process.argv;
if (!latestPath || !releasePath || !publicBase || !tag) {
  console.error(
    "用法: node scripts/r2_manifest.mjs <latest.json> <release.json> <publicBase> <tag> [outDir]"
  );
  process.exit(2);
}

const base = publicBase.replace(/\/+$/, "");
const manifest = JSON.parse(readFileSync(latestPath, "utf8"));
const release = JSON.parse(readFileSync(releasePath, "utf8"));

// Release 里每个 asset 的 api url 形如 .../releases/assets/123，正好等于 latest.json 的 url
const nameByApiUrl = new Map();
for (const a of release.assets || []) {
  if (a.url && a.name) nameByApiUrl.set(a.url, a.name);
}

let rewritten = 0;
for (const [target, entry] of Object.entries(manifest.platforms || {})) {
  const name = nameByApiUrl.get(entry.url);
  if (!name) {
    console.warn(`  ! ${target}: 找不到 ${entry.url} 对应的文件名，保持原地址`);
    continue;
  }
  entry.url = `${base}/${tag}/${encodeURIComponent(name)}`;
  rewritten++;
}

mkdirSync(outDir, { recursive: true });
writeFileSync(join(outDir, "latest.json"), JSON.stringify(manifest, null, 2) + "\n");
console.log(
  `✓ 清单已改写 ${rewritten} 个平台地址 → ${base}/${tag}/（输出 ${join(outDir, "latest.json")}）`
);
