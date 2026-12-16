#!/usr/bin/env node
// 在本机（国内网络）把某个 GitHub Release 同步到 Gitee 镜像仓库。
//
// GitHub 托管 runner 到 Gitee 的上传只有 ~17 KB/s，CI 里跑完要十几分钟甚至失败；
// 本机走国内网络几秒就能传完，适合发版后补同步或排查 Gitee 线路。
//
// 用法：
//   GITEE_TOKEN=xxx node scripts/gitee_sync_local.mjs v2.10.2
//   # 或
//   GITEE_TOKEN=xxx npm run gitee:sync -- v2.10.2
//
// 可选环境变量：GITEE_REPO（默认 ysanyu/forge-ai-workbench）、
//   GITHUB_REPOSITORY（默认 GITEE_REPO）。

import { mkdirSync, writeFileSync, rmSync, existsSync } from "node:fs";
import { join, resolve } from "node:path";
import { spawnSync } from "node:child_process";
import { tmpdir } from "node:os";

const [, , tagArg] = process.argv;
const tag = (tagArg || "").trim();
if (!tag) {
  console.error("用法: GITEE_TOKEN=xxx node scripts/gitee_sync_local.mjs <tag>（如 v2.10.2）");
  process.exit(2);
}
const token = process.env.GITEE_TOKEN || "";
if (!token) {
  console.error("缺少 GITEE_TOKEN 环境变量：请到 Gitee「设置 → 私人令牌」复制后重试。");
  process.exit(2);
}
const giteeRepo = (process.env.GITEE_REPO || "ysanyu/forge-ai-workbench").trim();
const ghRepo = (process.env.GITHUB_REPOSITORY || giteeRepo).trim();

const workDir = join(tmpdir(), `forge-gitee-sync-${tag}-${Date.now()}`);
const assetsDir = join(workDir, "release-assets");
const mirrorDir = join(workDir, "mirror");

async function fetchRelease() {
  const url = `https://api.github.com/repos/${ghRepo}/releases/tags/${encodeURIComponent(tag)}`;
  console.log(`→ 获取 GitHub Release ${ghRepo}@${tag}`);
  const res = await fetch(url, {
    headers: {
      Accept: "application/vnd.github+json",
      "User-Agent": "forge-gitee-sync",
    },
    signal: AbortSignal.timeout(60_000),
  });
  if (!res.ok) {
    throw new Error(`GitHub Release 查询失败 HTTP ${res.status}（检查 tag 是否存在）`);
  }
  return await res.json();
}

async function download(url, dest) {
  const res = await fetch(url, {
    headers: { "User-Agent": "forge-gitee-sync" },
    redirect: "follow",
    signal: AbortSignal.timeout(600_000),
  });
  if (!res.ok) throw new Error(`下载 ${url} 失败 HTTP ${res.status}`);
  writeFileSync(dest, Buffer.from(await res.arrayBuffer()));
}

async function main() {
  try {
    mkdirSync(assetsDir, { recursive: true });
    const release = await fetchRelease();
    writeFileSync(join(assetsDir, "release.json"), JSON.stringify(release, null, 2));
    for (const asset of release.assets || []) {
      if (!asset.name || !asset.browser_download_url) continue;
      console.log(`  ↓ ${asset.name}`);
      await download(asset.browser_download_url, join(assetsDir, asset.name));
    }
    if (!existsSync(join(assetsDir, "latest.json"))) {
      throw new Error("Release 里没有 latest.json，请确认构建已上传 updater 清单");
    }
    const script = resolve(process.cwd(), "scripts/gitee_mirror.mjs");
    const r = spawnSync(process.execPath, [script, assetsDir, tag, mirrorDir], {
      stdio: "inherit",
      env: {
        ...process.env,
        GITEE_TOKEN: token,
        GITEE_REPO: giteeRepo,
        GITHUB_REPOSITORY: ghRepo,
      },
    });
    if (r.status !== 0) process.exit(r.status || 1);
  } finally {
    rmSync(workDir, { recursive: true, force: true });
  }
}

main().catch((e) => {
  console.error(`本地同步失败: ${e.message}`);
  process.exit(1);
});
