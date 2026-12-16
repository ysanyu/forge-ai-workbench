#!/usr/bin/env node
// 在本机（国内网络）把某个 GitHub Release 同步到 Gitee 镜像仓库。
//
// GitHub 托管 runner 到 Gitee 的上传只有 ~17 KB/s，CI 里跑完要几十分钟甚至失败；
// 本机走国内网络几秒就能传完，所以默认由本机快传（发版后随 local_update.sh 自动执行）。
//
// 用法：
//   npm run gitee:sync                 # 默认同步当前仓库最新的 git tag
//   npm run gitee:sync -- v2.10.3      # 指定 tag
//
// 令牌来源（按优先级）：
//   1. 环境变量 GITEE_TOKEN
//   2. 本机文件 ~/.config/forge/gitee-token（首次运行会提示输入并保存，权限 0600）
//     可用 FORGE_GITEE_TOKEN_FILE 改路径
//
// 可选环境变量：GITEE_REPO（默认 ysanyu/forge-ai-workbench）、
//   GITHUB_REPOSITORY（默认 GITEE_REPO）。

import {
  mkdirSync,
  writeFileSync,
  readFileSync,
  existsSync,
  chmodSync,
  rmSync,
} from "node:fs";
import { join, resolve, dirname } from "node:path";
import { spawnSync } from "node:child_process";
import { tmpdir, homedir } from "node:os";

const tokenFile =
  process.env.FORGE_GITEE_TOKEN_FILE ||
  join(homedir(), ".config", "forge", "gitee-token");
const giteeRepo = (process.env.GITEE_REPO || "ysanyu/forge-ai-workbench").trim();
const ghRepo = (process.env.GITHUB_REPOSITORY || giteeRepo).trim();

function latestGitTag() {
  const r = spawnSync("git", ["describe", "--tags", "--abbrev=0"], {
    encoding: "utf8",
  });
  return r.status === 0 ? String(r.stdout || "").trim() : "";
}

function promptHidden(question) {
  return new Promise((resolve) => {
    process.stdout.write(question);
    const stdin = process.stdin;
    const wasRaw = stdin.isTTY && typeof stdin.setRawMode === "function";
    if (wasRaw) stdin.setRawMode(true);
    stdin.resume();
    stdin.setEncoding("utf8");
    let input = "";
    const finish = () => {
      if (wasRaw) stdin.setRawMode(false);
      stdin.pause();
      stdin.removeListener("data", onData);
      process.stdout.write("\n");
      resolve(input.trim());
    };
    const onData = (chunk) => {
      for (const c of chunk) {
        if (c === "\r" || c === "\n") {
          finish();
          return;
        }
        if (c === "\u0003") process.exit(130);
        if (c === "\u007f" || c === "\b") {
          input = input.slice(0, -1);
          continue;
        }
        input += c;
      }
    };
    stdin.on("data", onData);
  });
}

async function resolveToken() {
  if (process.env.GITEE_TOKEN) return process.env.GITEE_TOKEN.trim();
  if (existsSync(tokenFile)) {
    const saved = readFileSync(tokenFile, "utf8").trim();
    if (saved) {
      try {
        chmodSync(tokenFile, 0o600);
      } catch {}
      return saved;
    }
  }
  if (!process.stdin.isTTY) {
    console.error(
      `缺少 GITEE_TOKEN：请设置环境变量，或先执行一次交互命令把令牌保存到 ${tokenFile}。`
    );
    process.exit(2);
  }
  console.log("首次使用需要 Gitee 私人令牌（Gitee → 设置 → 安全设置 → 私人令牌，勾选 projects 权限）。");
  const token = await promptHidden("粘贴令牌（输入不回显）: ");
  if (!token) {
    console.error("没有输入令牌，已取消。");
    process.exit(2);
  }
  mkdirSync(dirname(tokenFile), { recursive: true });
  writeFileSync(tokenFile, token + "\n", { mode: 0o600 });
  try {
    chmodSync(tokenFile, 0o600);
  } catch {}
  console.log(`✓ 令牌已保存到 ${tokenFile}（仅本机可读），后续不用再输入`);
  return token;
}

const tag = ((process.argv[2] || "").trim() || latestGitTag()).replace(/^refs\/tags\//, "");
if (!tag) {
  console.error("用法: npm run gitee:sync -- <tag>（如 v2.10.3）");
  process.exit(2);
}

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

async function downloadOnce(url, dest, timeoutMs) {
  const res = await fetch(url, {
    headers: { "User-Agent": "forge-gitee-sync" },
    redirect: "follow",
    signal: AbortSignal.timeout(timeoutMs),
  });
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  writeFileSync(dest, Buffer.from(await res.arrayBuffer()));
}

async function download(url, dest, name) {
  // 国内直连 GitHub Release 经常 TLS 断连（fetch failed），沿用应用内更新同样的
  // ghfast / gh-proxy 加速线路逐个兜底；直连给短一点的超时，避免白等。
  // gh-proxy 优先（本机实测可用，ghfast 可能 DNS 解析失败），直连放最后并给短超时
  const candidates = [
    { label: "gh-proxy 加速", url: `https://gh-proxy.com/${url}`, timeoutMs: 180_000, attempts: 2 },
    { label: "ghfast 加速", url: `https://ghfast.top/${url}`, timeoutMs: 60_000, attempts: 1 },
    { label: "GitHub 直连", url, timeoutMs: 30_000, attempts: 1 },
  ];
  let lastErr = null;
  for (const c of candidates) {
    for (let attempt = 1; attempt <= c.attempts; attempt++) {
      try {
        console.log(`  ↓ ${name}（${c.label}）`);
        await downloadOnce(c.url, dest, c.timeoutMs);
        return;
      } catch (e) {
        lastErr = e;
        const cause = e?.cause ? ` (${e.cause.code || e.cause.message || e.cause})` : "";
        console.warn(`  ! ${name} ${c.label} 第 ${attempt} 次失败: ${e.message}${cause}`);
      }
    }
  }
  throw new Error(`下载 ${name} 失败: ${lastErr?.message || "未知错误"}`);
}

async function main() {
  const token = await resolveToken();
  try {
    mkdirSync(assetsDir, { recursive: true });
    const release = await fetchRelease();
    writeFileSync(join(assetsDir, "release.json"), JSON.stringify(release, null, 2));
    for (const asset of release.assets || []) {
      if (!asset.name || !asset.browser_download_url) continue;
      await download(asset.browser_download_url, join(assetsDir, asset.name), asset.name);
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
