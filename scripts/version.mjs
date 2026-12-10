#!/usr/bin/env node
/**
 * Forge 版本号单一来源工具。
 *
 * 三个文件里都有版本号，手改必然漂移（改了 package.json 忘了 tauri.conf.json，
 * 装出来的包版本还是旧的，用户点「检查更新」永远显示已是最新）：
 *   - package.json            （前端构建 / npm 生态）
 *   - src-tauri/tauri.conf.json（应用包元信息，运行时 package_info 读它）
 *   - src-tauri/Cargo.toml     （Rust crate）
 * 这三个必须是同一个值，本脚本负责一次性写全并顺手写 CHANGELOG。
 *
 * 用法：
 *   node scripts/version.mjs              # 显示当前版本 + 三处一致性
 *   node scripts/version.mjs --check      # 只校验，不一致就退出码 1（CI / 发版前用）
 *   node scripts/version.mjs patch        # 0.1.0 -> 0.1.1
 *   node scripts/version.mjs minor        # 0.1.0 -> 0.2.0
 *   node scripts/version.mjs major        # 0.1.0 -> 1.0.0
 *   node scripts/version.mjs 1.4.0        # 显式指定
 *   node scripts/version.mjs minor --dry-run
 */

import { readFileSync, writeFileSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");
const PKG = join(ROOT, "package.json");
const TAURI = join(ROOT, "src-tauri/tauri.conf.json");
const CARGO = join(ROOT, "src-tauri/Cargo.toml");
const CHANGELOG = join(ROOT, "CHANGELOG.md");

const SEMVER = /^(\d+)\.(\d+)\.(\d+)$/;

const read = (p) => readFileSync(p, "utf8");

function currentVersions() {
  return {
    "package.json": JSON.parse(read(PKG)).version,
    "src-tauri/tauri.conf.json": JSON.parse(read(TAURI)).version,
    // Cargo.toml 只取 [package] 段的 version，依赖里的 version 不能碰
    "src-tauri/Cargo.toml": (read(CARGO).match(/^\[package\][\s\S]*?^version\s*=\s*"([^"]+)"/m) || [])[1],
  };
}

function bump(version, kind) {
  const m = SEMVER.exec(version);
  if (!m) throw new Error(`当前版本 ${version} 不是 x.y.z 形式`);
  let [maj, min, pat] = m.slice(1).map(Number);
  if (kind === "major") return `${maj + 1}.0.0`;
  if (kind === "minor") return `${maj}.${min + 1}.0`;
  if (kind === "patch") return `${maj}.${min}.${pat + 1}`;
  if (SEMVER.test(kind)) return kind;
  throw new Error(`看不懂的目标版本「${kind}」：给 patch / minor / major 或 x.y.z`);
}

function writeAll(version, dry) {
  const pkg = JSON.parse(read(PKG));
  pkg.version = version;
  const tauri = JSON.parse(read(TAURI));
  tauri.version = version;
  const cargo = read(CARGO).replace(
    /^(\[package\][\s\S]*?^version\s*=\s*")[^"]+(")/m,
    `$1${version}$2`
  );

  if (dry) {
    console.log(`[dry-run] 将写入 ${version} → package.json / tauri.conf.json / Cargo.toml`);
    return;
  }
  writeFileSync(PKG, JSON.stringify(pkg, null, 2) + "\n");
  writeFileSync(TAURI, JSON.stringify(tauri, null, 2) + "\n");
  writeFileSync(CARGO, cargo);
  console.log(`✓ 三个文件已统一为 ${version}`);
}

/** 在 CHANGELOG 的 Unreleased 下方插入新版本小节（已存在则跳过） */
function writeChangelog(version, dry) {
  if (!existsSync(CHANGELOG)) return;
  const text = read(CHANGELOG);
  if (text.includes(`## [${version}]`)) {
    console.log(`· CHANGELOG 已有 ${version} 小节，未改动`);
    return;
  }
  const date = new Date().toISOString().slice(0, 10);
  const block = [
    `## [${version}] - ${date}`,
    "",
    "### 新增",
    "- ",
    "",
    "### 修复",
    "- ",
    "",
    "",
  ].join("\n");
  // 插在第一条 `## [` 之前（通常是 Unreleased），没有就追加到文件末尾
  const idx = text.search(/^## \[/m);
  const next = idx >= 0 ? text.slice(0, idx) + block + text.slice(idx) : `${text}\n${block}`;
  if (dry) {
    console.log(`[dry-run] 将在 CHANGELOG 插入 ${version} / ${date}`);
    return;
  }
  writeFileSync(CHANGELOG, next);
  console.log(`✓ CHANGELOG 已插入 ${version}（记得补写「新增 / 修复」条目）`);
}

function report() {
  const v = currentVersions();
  const uniq = [...new Set(Object.values(v).filter(Boolean))];
  for (const [file, ver] of Object.entries(v)) {
    console.log(`  ${(ver || "（缺失）").padEnd(10)} ${file}`);
  }
  if (uniq.length === 1) {
    console.log(`\n一致：v${uniq[0]} ✓`);
    return 0;
  }
  console.error(`\n✗ 版本号不一致，跑 node scripts/version.mjs ${uniq[0] || "1.0.0"} 对齐`);
  return 1;
}

const args = process.argv.slice(2);
const dry = args.includes("--dry-run");
const target = args.find((a) => !a.startsWith("-"));

if (!target) {
  const code = report();
  process.exit(args.includes("--check") ? code : 0);
}

const current = currentVersions()["package.json"];
const next = bump(current, target);
if (!SEMVER.test(next)) {
  console.error(`✗ ${next} 不合规`);
  process.exit(1);
}
console.log(`版本：${current} → ${next}${dry ? "（dry-run）" : ""}`);
writeAll(next, dry);
writeChangelog(next, dry);
if (!dry) report();
