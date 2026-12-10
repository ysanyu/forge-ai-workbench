#!/usr/bin/env node
/**
 * 从 CHANGELOG.md 抽出指定版本的正文，写给 GitHub Actions 当 Release 说明。
 *
 * 为什么需要：应用内的「发现新版本」弹窗读的是 Release 的 body。
 * 发布说明只写在 CHANGELOG 里的话，弹窗就只剩一个版本号，用户看不到改了什么。
 * 这里让 CHANGELOG 成为唯一来源，CI 直接取，不用在两处手工同步。
 *
 * 用法：
 *   node scripts/changelog_note.mjs v1.0.4          # 打印（本地预览）
 *   node scripts/changelog_note.mjs 1.0.4 --check   # 找不到该版本则退出码 1
 * 在 CI 里设置 GITHUB_OUTPUT 时会写成 step 输出 `body`。
 */

import { appendFileSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const CHANGELOG = join(ROOT, "CHANGELOG.md");

const args = process.argv.slice(2);
const check = args.includes("--check");
const raw = args.find((a) => !a.startsWith("-")) || "";
const ver = raw.replace(/^v/i, "");

if (!ver) {
  console.error("用法：node scripts/changelog_note.mjs v1.0.4 [--check]");
  process.exit(1);
}

const lines = readFileSync(CHANGELOG, "utf8").split("\n");
const start = lines.findIndex((l) => l.startsWith(`## [${ver}]`));
if (start < 0) {
  const msg = `CHANGELOG 里没有 ${ver} 这一节`;
  if (check) {
    console.error(`✗ ${msg}`);
    process.exit(1);
  }
  console.error(`· ${msg}，Release 说明留空`);
  process.exit(0);
}

// 到下一个二级标题为止；末尾的空行去掉，避免 Release 里多一截空白
const rest = lines.slice(start + 1);
const end = rest.findIndex((l) => l.startsWith("## "));
const body = (end < 0 ? rest : rest.slice(0, end)).join("\n").trim();

if (process.env.GITHUB_OUTPUT) {
  // 分隔符用一行随机串，防止正文里恰好出现 EOF
  const mark = `CHANGELOG_${Math.random().toString(36).slice(2, 10)}`;
  appendFileSync(process.env.GITHUB_OUTPUT, `body<<${mark}\n${body}\n${mark}\n`);
  console.log(`✓ 已写入 step 输出 body（${body.length} 字符）`);
} else {
  console.log(body);
}
