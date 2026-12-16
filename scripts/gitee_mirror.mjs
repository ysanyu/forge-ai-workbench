#!/usr/bin/env node
// 把 GitHub Release 的安装包与 latest.json 同步到 Gitee 镜像仓库。
//
// 做两件事：
//   1. 在 Gitee 仓库创建 / 更新对应 tag 的发行版，上传各平台安装包作为附件；
//   2. 生成镜像版 latest.json：platforms 里保留 GitHub 标准下载地址（给 GitHub /
//      ghfast / gh-proxy 用），额外写 forge_gitee 映射（给 Gitee 线路用），
//      再把 latest.json 写进 Gitee 仓库根目录，供应用从 raw 地址优先读取。
//
// 用法（CI 里调用）：
//   GITEE_TOKEN=xxx GITEE_REPO=ysanyu/forge-ai-workbench \
//     node scripts/gitee_mirror.mjs release-assets v2.8.0 mirror
//
// 本地验证清单改写（不联网）：
//   GITEE_DRY_RUN=1 node scripts/gitee_mirror.mjs release-assets v2.8.0 mirror

import { readFileSync, writeFileSync, mkdirSync, existsSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { spawnSync } from "node:child_process";

const API_BASE = "https://gitee.com/api/v5";

const [, , assetsDir = "release-assets", tagArg, outDir = "mirror"] = process.argv;
const tag = tagArg || process.env.RELEASE_TAG || "";
const token = process.env.GITEE_TOKEN || "";
const repoFull = (process.env.GITEE_REPO || "ysanyu/forge-ai-workbench").trim();
const ghRepo = (process.env.GITHUB_REPOSITORY || repoFull).trim();
const dryRun = process.env.GITEE_DRY_RUN === "1";

if (!tag) {
  console.error("用法: node scripts/gitee_mirror.mjs <release-assets 目录> <tag> [outDir]");
  process.exit(2);
}
if (!dryRun && !token) {
  console.error("缺少 GITEE_TOKEN，无法同步 Gitee 镜像");
  process.exit(2);
}

const [owner, repo] = repoFull.split("/");
if (!owner || !repo) {
  console.error(`GITEE_REPO 格式应为 owner/repo，当前: ${repoFull}`);
  process.exit(2);
}

function readJson(path) {
  return JSON.parse(readFileSync(path, "utf8"));
}

/** 带 access_token 的 Gitee API 请求；不打印带 token 的 URL。 */
async function giteeApi(method, apiPath, options = {}) {
  const sep = apiPath.includes("?") ? "&" : "?";
  const url = `${API_BASE}${apiPath}${sep}access_token=${encodeURIComponent(token)}`;
  const init = { method, headers: { ...(options.headers || {}) } };
  if (options.form) {
    // 同时塞进表单，兼容只读表单参数的接口
    if (token && typeof options.form.set === "function") options.form.set("access_token", token);
    init.body = options.form;
  } else if (options.json !== undefined) {
    init.headers["Content-Type"] = "application/json";
    init.body = JSON.stringify(options.json);
  }
  let res;
  try {
    res = await fetch(url, { ...init, signal: AbortSignal.timeout(options.timeoutMs ?? 60_000) });
  } catch (e) {
    const cause = e?.cause ? e.cause.code || e.cause.message || String(e.cause) : "";
    throw new Error(
      `Gitee API ${method} ${apiPath} 请求失败: ${e.message}${cause ? ` (${cause})` : ""}`
    );
  }
  const text = await res.text();
  let data = null;
  try {
    data = text ? JSON.parse(text) : null;
  } catch {
    data = text;
  }
  if (!res.ok) {
    const detail = typeof data === "string" ? data : JSON.stringify(data);
    const err = new Error(
      `Gitee API ${method} ${apiPath} 失败 HTTP ${res.status}: ${String(detail || "").slice(0, 240)}`
    );
    err.status = res.status;
    err.data = data;
    throw err;
  }
  return data;
}

function formOf(fields) {
  const fd = new FormData();
  for (const [k, v] of Object.entries(fields)) {
    if (v !== undefined && v !== null) fd.set(k, String(v));
  }
  return fd;
}

function normalizeAttachList(data) {
  if (Array.isArray(data)) return data;
  if (Array.isArray(data?.files)) return data.files;
  if (Array.isArray(data?.attach_files)) return data.attach_files;
  return [];
}

async function ensureRelease(branch, desiredName, desiredBody) {
  let release = null;
  try {
    release = await giteeApi("GET", `/repos/${owner}/${repo}/releases/tags/${encodeURIComponent(tag)}`);
  } catch (e) {
    if (e.status !== 404) throw e;
  }
  if (release && release.id) {
    // 已存在：把说明/名称更新成本次构建的结果
    try {
      await giteeApi("PATCH", `/repos/${owner}/${repo}/releases/${release.id}`, {
        form: formOf({
          tag_name: tag,
          name: desiredName,
          body: desiredBody,
          prerelease: "false",
        }),
      });
      release.name = desiredName;
      release.body = desiredBody;
    } catch (e) {
      console.warn(`  ! 更新已有 Gitee Release 说明失败（继续复用）: ${e.message}`);
    }
    return release;
  }
  // 先确保 tag 存在；已存在时创建 tag 会报错，忽略即可
  try {
    await giteeApi("POST", `/repos/${owner}/${repo}/tags`, {
      form: formOf({
        refs: branch,
        tag_name: tag,
        tag_message: desiredName,
      }),
    });
  } catch {
    // tag 已存在或没有权限时，继续尝试直接建 Release
  }
  try {
    return await giteeApi("POST", `/repos/${owner}/${repo}/releases`, {
      form: formOf({
        tag_name: tag,
        name: desiredName,
        body: desiredBody,
        prerelease: "false",
        target_commitish: branch,
      }),
    });
  } catch (e) {
    // 可能并发/已创建，再查一次
    try {
      const again = await giteeApi(
        "GET",
        `/repos/${owner}/${repo}/releases/tags/${encodeURIComponent(tag)}`
      );
      if (again && again.id) return again;
    } catch {}
    throw e;
  }
}

async function listAttachments(releaseId) {
  const data = await giteeApi(
    "GET",
    `/repos/${owner}/${repo}/releases/${releaseId}/attach_files?per_page=100`
  );
  return normalizeAttachList(data);
}

async function uploadAttachment(releaseId, filePath, name, existing) {
  const size = statSync(filePath).size;
  if (existing && Number(existing.size) === size && existing.browser_download_url) {
    console.log(`  = 复用已有附件 ${name}`);
    return existing.browser_download_url;
  }
  if (existing) {
    console.log(`  ~ 替换附件 ${name}`);
    try {
      await giteeApi(
        "DELETE",
        `/repos/${owner}/${repo}/releases/${releaseId}/attach_files/${existing.id}`
      );
    } catch (e) {
      console.warn(`  ! 删除旧附件失败（继续上传）: ${e.message}`);
    }
  }
  console.log(`  ↑ 上传 ${name} (${(size / 1024 / 1024).toFixed(1)} MB)`);
  // GitHub Actions 的 Node fetch 传 multipart 到 Gitee 容易卡到 5 分钟无响应（fetch failed）；
  // 优先用 curl 上传（自动带 Expect: 100-continue，兼容性好），没有 curl 再退回 fetch。
  // 单文件失败重试 3 次，避免偶发连接重置导致整次发版失败。
  let lastErr = null;
  for (let attempt = 1; attempt <= 3; attempt++) {
    try {
      const fromCurl = uploadViaCurl(filePath, name, releaseId);
      const uploaded =
        fromCurl === undefined
          ? await uploadViaFetch(filePath, name, releaseId)
          : fromCurl;
      if (uploaded && uploaded.browser_download_url) return uploaded.browser_download_url;
      // 有些 Gitee 版本上传接口不回下载地址，统一在上传后重新列表取
      return "";
    } catch (e) {
      lastErr = e;
      console.warn(`  ! 第 ${attempt} 次上传 ${name} 失败: ${e.message}`);
      if (attempt < 3) await new Promise((r) => setTimeout(r, 3000 * attempt));
    }
  }
  throw lastErr;
}

function uploadViaCurl(filePath, name, releaseId) {
  const url = `${API_BASE}/repos/${owner}/${repo}/releases/${releaseId}/attach_files?access_token=${encodeURIComponent(token)}`;
  const args = [
    "-sS",
    "--max-time",
    "240",
    "-w",
    "\n%{http_code}",
    "-F",
    `access_token=${token}`,
    "-F",
    `file=@${filePath};filename=${name}`,
    url,
  ];
  const r = spawnSync("curl", args, { encoding: "utf8", maxBuffer: 8 * 1024 * 1024 });
  if (r.error) {
    if (r.error.code === "ENOENT") return undefined; // 没有 curl，退回 fetch
    throw new Error(`curl 上传失败: ${r.error.message}`);
  }
  const out = String(r.stdout || "");
  const idx = out.lastIndexOf("\n");
  const code = Number(out.slice(idx + 1).trim());
  const bodyText = out.slice(0, idx);
  if (!code || code < 200 || code >= 300) {
    const err = String(r.stderr || "").trim().slice(0, 160);
    throw new Error(
      `HTTP ${code || "?"}: ${bodyText.slice(0, 240)}${err ? ` | ${err}` : ""}`
    );
  }
  try {
    return JSON.parse(bodyText);
  } catch {
    return null;
  }
}

async function uploadViaFetch(filePath, name, releaseId) {
  const fd = new FormData();
  fd.append("file", new Blob([readFileSync(filePath)]), name);
  return await giteeApi(
    "POST",
    `/repos/${owner}/${repo}/releases/${releaseId}/attach_files`,
    { form: fd, timeoutMs: 240_000 }
  );
}

async function ensureRepoBranch(repoInfo) {
  let branch = String(repoInfo?.default_branch || "").trim();
  if (branch) return branch;
  // Gitee 新建的空仓库没有默认分支：先写一个 README 初始化，后续才能建 tag / Release / latest.json
  console.log("  ! Gitee 仓库还是空的，先初始化默认分支");
  const readme = Buffer.from(
    `# Forge Releases\n\n本仓库用于同步 Forge 更新镜像，请勿手动修改。\n`,
    "utf8"
  ).toString("base64");
  const message = `chore: 初始化 ${repoFull} 镜像仓库`;
  const candidates = [null, "master", "main"];
  let lastErr = null;
  for (const b of candidates) {
    try {
      const fields = { content: readme, message };
      if (b) fields.branch = b;
      await giteeApi("POST", `/repos/${owner}/${repo}/contents/README.md`, {
        form: formOf(fields),
      });
      const info = await giteeApi("GET", `/repos/${owner}/${repo}`);
      branch = String(info?.default_branch || b || "master").trim() || "master";
      console.log(`  ✓ 已初始化 Gitee 默认分支: ${branch}`);
      return branch;
    } catch (e) {
      lastErr = e;
    }
  }
  throw lastErr || new Error("Gitee 空仓库初始化失败");
}

async function writeRepoContent(branch, filePath, contentText) {
  const content = Buffer.from(contentText, "utf8").toString("base64");
  const apiPath = `/repos/${owner}/${repo}/contents/${filePath}`;
  let existing = null;
  try {
    existing = await giteeApi("GET", `${apiPath}?ref=${encodeURIComponent(branch)}`);
  } catch (e) {
    if (e.status !== 404) throw e;
  }
  const message = `chore: 更新 ${filePath} → ${tag}`;
  if (existing && existing.sha) {
    await giteeApi("PUT", apiPath, {
      form: formOf({ content, sha: existing.sha, message, branch }),
    });
  } else {
    await giteeApi("POST", apiPath, {
      form: formOf({ content, message, branch }),
    });
  }
}

function resolveAssetName(entry, nameByApiUrl, release) {
  const url = typeof entry?.url === "string" ? entry.url : "";
  if (nameByApiUrl.has(url)) return nameByApiUrl.get(url);
  if (url.includes("/releases/download/")) {
    const tail = url.split("/releases/download/").pop() || "";
    const last = tail.split("/").pop() || "";
    if (last) return decodeURIComponent(last.split("?")[0]);
  }
  const m = url.match(/\/assets\/(\d+)/);
  if (m) {
    const asset = (release.assets || []).find((a) => String(a.id) === m[1]);
    if (asset?.name) return asset.name;
  }
  return "";
}

async function main() {
  const latestPath = join(assetsDir, "latest.json");
  const releasePath = join(assetsDir, "release.json");
  if (!existsSync(latestPath)) throw new Error(`找不到 ${latestPath}`);
  const latest = readJson(latestPath);
  const release = existsSync(releasePath) ? readJson(releasePath) : { assets: [], body: "" };

  const nameByApiUrl = new Map();
  for (const a of release.assets || []) {
    if (a.url && a.name) nameByApiUrl.set(a.url, a.name);
  }

  const platforms = latest.platforms && typeof latest.platforms === "object" ? latest.platforms : {};
  const platformNames = {};
  for (const [key, entry] of Object.entries(platforms)) {
    const name = resolveAssetName(entry, nameByApiUrl, release);
    if (!name) {
      throw new Error(`平台 ${key} 的安装包文件名无法从 latest.json / release.json 确定`);
    }
    if (!existsSync(join(assetsDir, name))) {
      throw new Error(`本地产物目录缺少平台 ${key} 需要的文件: ${name}`);
    }
    platformNames[key] = name;
  }
  if (!Object.keys(platformNames).length) {
    throw new Error("latest.json 里没有任何平台条目，无法生成 Gitee 镜像清单");
  }

  const requiredNames = [...new Set(Object.values(platformNames))];
  const installable = readdirSync(assetsDir)
    .filter((f) => {
      if (!/\.(dmg|exe|msi|zip|tar\.gz)$/i.test(f)) return false;
      try {
        return statSync(join(assetsDir, f)).isFile();
      } catch {
        return false;
      }
    })
    .sort();
  const allNames = [...new Set([...requiredNames, ...installable])];

  const giteeUrls = new Map();
  if (dryRun) {
    for (const name of allNames) {
      giteeUrls.set(name, `https://gitee.com/${repoFull}/releases/download/${tag}/${encodeURIComponent(name)}`);
    }
  } else {
    const repoInfo = await giteeApi("GET", `/repos/${owner}/${repo}`);
    const branch = await ensureRepoBranch(repoInfo);
    const releaseName = `Forge ${tag}`;
    const releaseBody = release.body || latest.notes || releaseName;
    const releaseInfo = await ensureRelease(branch, releaseName, releaseBody);
    const releaseId = releaseInfo.id;
    if (!releaseId) throw new Error("Gitee Release 创建成功但没有返回 id");
    let attachments = await listAttachments(releaseId);
    const byName = new Map(attachments.map((a) => [a.name, a]));
    for (const name of allNames) {
      const required = requiredNames.includes(name);
      try {
        const url = await uploadAttachment(releaseId, join(assetsDir, name), name, byName.get(name));
        if (url) giteeUrls.set(name, url);
      } catch (e) {
        if (required) throw e;
        console.warn(`  ! 可选安装包 ${name} 上传失败（不影响自动更新）: ${e.message}`);
      }
    }
    attachments = await listAttachments(releaseId);
    for (const a of attachments) {
      if (a.name && a.browser_download_url) giteeUrls.set(a.name, a.browser_download_url);
    }
    for (const name of requiredNames) {
      if (!giteeUrls.get(name)) {
        throw new Error(`Gitee 上找不到已上传的附件地址: ${name}`);
      }
    }
    // 把最新清单写到 Gitee 仓库根目录（默认分支），应用从 raw 地址读取
    const manifestOut = buildManifest(latest, platformNames, giteeUrls);
    const body = JSON.stringify(manifestOut, null, 2) + "\n";
    mkdirSync(outDir, { recursive: true });
    writeFileSync(join(outDir, "latest.json"), body);
    await writeRepoContent(branch, "latest.json", body);
    console.log(`✓ 已同步到 Gitee ${repoFull}@${tag}（清单分支 ${branch}）`);
    return;
  }

  const manifestOut = buildManifest(latest, platformNames, giteeUrls);
  mkdirSync(outDir, { recursive: true });
  writeFileSync(join(outDir, "latest.json"), JSON.stringify(manifestOut, null, 2) + "\n");
  console.log(
    `✓ [dry-run] 清单已生成 ${join(outDir, "latest.json")}（${Object.keys(platformNames).length} 个平台）`
  );
}

function buildManifest(latest, platformNames, giteeUrls) {
  const out = JSON.parse(JSON.stringify(latest));
  out.platforms = out.platforms || {};
  const forgeGitee = {};
  for (const [key, name] of Object.entries(platformNames)) {
    const giteeUrl = giteeUrls.get(name);
    if (!giteeUrl) throw new Error(`Gitee 上缺少 ${name} 的下载地址`);
    out.platforms[key] = out.platforms[key] || {};
    // 清单默认地址统一指向 GitHub 标准下载地址：GitHub / ghfast / gh-proxy 都能用
    out.platforms[key].url = `https://github.com/${ghRepo}/releases/download/${encodeURIComponent(
      tag
    )}/${encodeURIComponent(name)}`;
    forgeGitee[key] = giteeUrl;
  }
  out.forge_gitee = forgeGitee;
  return out;
}

main().catch((e) => {
  console.error(`Gitee 镜像同步失败: ${e.message}`);
  process.exit(1);
});
