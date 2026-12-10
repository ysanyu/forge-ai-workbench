#!/usr/bin/env node
/**
 * 把中英文 README 里「当前版本」那一块换到指定版本。
 *
 * 这块每次发版要改 5 处：版本号、两个 dmg、一个 exe、一个 msi。手改漏一个，
 * 用户点到的还是旧包——而且旧的下载链接并不会 404，根本发现不了。
 * 所以交给脚本，发版流程里跑一次就行：
 *
 *   node scripts/readme_release.mjs 1.0.4
 *
 * 「是否有新版更新说明」这类文字不归它管：那是有内容的话，脚本猜不出来。
 */

import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const FILES = ["README.md", "README.en.md"];
// 中英文各自的锚点；锚点后面紧跟 `**` 包住的版本号
const ANCHORS = ["当前版本 **v", "current release **v"];
const OLD_LINK = /\[(?:旧版|older) v[\d.]+\]\(([^)]*\/tag\/v)([\d.]+)\)/;

const target = (process.argv[2] || "").replace(/^v/i, "");
if (!/^\d+\.\d+\.\d+$/.test(target)) {
  console.error("用法：node scripts/readme_release.mjs 1.0.4");
  process.exit(1);
}

let changed = 0;
for (const name of FILES) {
  const file = join(ROOT, name);
  if (!existsSync(file)) continue;
  const text = readFileSync(file, "utf8");

  let at = -1;
  for (const a of ANCHORS) {
    const k = text.indexOf(a);
    if (k >= 0) {
      at = k + a.length;
      break;
    }
  }
  if (at < 0) {
    console.warn(`· ${name}：没找到版本锚点，跳过`);
    continue;
  }

  const from = text.slice(at, text.indexOf("**", at));
  if (!/^\d+\.\d+\.\d+$/.test(from)) {
    console.warn(`· ${name}：锚点后面不是版本号（读到「${from}」），跳过`);
    continue;
  }
  // 区块到说明段（`> ` 引用块）之前为止：含版本号 + 四平台直链表
  const end = text.indexOf("\n\n> ", at);
  if (end < 0) {
    console.warn(`· ${name}：没找到区块结尾，跳过`);
    continue;
  }

  let block = text.slice(at, end).split(from).join(target);
  // 「旧版」指向刚被替换掉的那一版
  block = block.replace(OLD_LINK, (_, prefix) => `[${prefix.includes("tag/") ? "旧版" : "older"} v${from}](${prefix}${from})`);
  const next = text.slice(0, at) + block + text.slice(end);
  if (next === text) {
    console.log(`· ${name}：已是 v${target}，未改动`);
    continue;
  }
  writeFileSync(file, next);
  console.log(`✓ ${name}：v${from} → v${target}`);
  changed++;
}

console.log(changed ? `完成，共改 ${changed} 个文件` : "没有文件被改动");
