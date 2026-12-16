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
import { spawn } from "node:child_process";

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
  const budgetSec = uploadBudgetSeconds(size);
  console.log(
    `  ↑ 上传 ${name} (${(size / 1024 / 1024).toFixed(1)} MB，超时预算 ${Math.round(budgetSec / 60)} 分钟)`
  );
  // GitHub Actions 到 Gitee 的上传实测只有 ~17 KB/s：5 MB 也要 8 分钟以上，
  // 之前 240 秒超时会把本来能成功的上传掐死（服务器先回 HTTP 100 Continue，
  // 收完请求体后才回 201）。所以超时按文件大小给足，curl 并行传，不再用小超时重试。
  // 优先用 curl（异步 spawn，能并发），环境没有 curl 再退回 Node fetch。
  const startedAt = Date.now();
  let lastErr = null;
  for (let attempt = 1; attempt <= 2; attempt++) {
    try {
      const fromCurl = await uploadViaCurl(filePath, name, releaseId, budgetSec);
      const uploaded =
        fromCurl === undefined
          ? await uploadViaFetch(filePath, name, releaseId, budgetSec)
          : fromCurl;
      if (uploaded && uploaded.browser_download_url) return uploaded.browser_download_url;
      // 有些 Gitee 版本上传接口不回下载地址，统一在上传后重新列表取
      return "";
    } catch (e) {
      lastErr = e;
      console.warn(`  ! 第 ${attempt} 次上传 ${name} 失败: ${e.message}`);
      // 只在很快失败（连接被重置 / 5xx）时重试；已经耗掉大半预算的超时不再重试
      const spent = (Date.now() - startedAt) / 1000;
      if (attempt < 2 && spent < budgetSec * 0.5) {
        await new Promise((r) => setTimeout(r, 5000));
      } else if (attempt < 2) {
        break;
      }
    }
  }
  throw lastErr;
}

/** 单文件上传超时预算（秒）：按并发时每路 ~4 KB/s 估算，最低 180 秒，最高 3600 秒。 */
function uploadBudgetSeconds(size) {
  const override = Number(process.env.GITEE_UPLOAD_TIMEOUT_SEC || 0);
  if (override > 0) return override;
  const minBytesPerSec = 4 * 1024;
  return Math.min(3600, Math.max(180, Math.ceil(size / minBytesPerSec)));
}

function uploadViaCurl(filePath, name, releaseId, budgetSec) {
  const url = `${API_BASE}/repos/${owner}/${repo}/releases/${releaseId}/attach_files?access_token=${encodeURIComponent(token)}`;
  const args = [
    "-sS",
    "--connect-timeout",
    "60",
    "--max-time",
    String(budgetSec),
    "-w",
    "\n%{http_code}",
    "-F",
    `access_token=${token}`,
    "-F",
    `file=@${filePath};filename=${name}`,
    url,
  ];
  return new Promise((resolve, reject) => {
    const child = spawn("curl", args, { stdio: ["ignore", "pipe", "pipe"] });
    let stdout = "";
    let stderr = "";
    let spawnError = null;
    child.stdout.on("data", (d) => {
      if (stdout.length < 8 * 1024 * 1024) stdout += d.toString();
    });
    child.stderr.on("data", (d) => {
      if (stderr.length < 64 * 1024) stderr += d.toString();
    });
    child.on("error", (e) => {
      spawnError = e;
      if (e.code === "ENOENT") resolve(undefined); // 没有 curl，退回 fetch
      else reject(new Error(`curl 上传失败: ${e.message}`));
    });
    child.on("close", () => {
      if (spawnError) return;
      const idx = stdout.lastIndexOf("\n");
      const code = Number(stdout.slice(idx + 1).trim());
      const bodyText = stdout.slice(0, idx);
      if (!code || code < 200 || code >= 300) {
        const err = stderr.trim().slice(0, 240);
        reject(
          new Error(
            `HTTP ${code || "?"}: ${bodyText.slice(0, 240)}${err ? ` | ${err}` : ""}`
          )
        );
        return;
      }
      try {
        resolve(JSON.parse(bodyText));
      } catch {
        resolve(null);
      }
    });
  });
}

async function uploadViaFetch(filePath, name, releaseId, budgetSec) {
  const fd = new FormData();
  fd.append("file", new Blob([readFileSync(filePath)]), name);
  return await giteeApi(
    "POST",
    `/repos/${owner}/${repo}/releases/${releaseId}/attach_files`,
    { form: fd, timeoutMs: budgetSec * 1000 }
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

function parseVersion(v) {
  const m = String(v || "").trim().replace(/^v/i, "").match(/^(\d+)(?:\.(\d+))?(?:\.(\d+))?/);
  if (!m) return null;
  return [Number(m[1]), Number(m[2] || 0), Number(m[3] || 0)];
}

function compareVersions(a, b) {
  for (let i = 0; i < 3; i++) {
    if ((a[i] || 0) !== (b[i] || 0)) return (a[i] || 0) - (b[i] || 0);
  }
  return 0;
}

async function readRepoContent(branch, filePath) {
  try {
    const data = await giteeApi(
      "GET",
      `/repos/${owner}/${repo}/contents/${filePath}?ref=${encodeURIComponent(branch)}`
    );
    const content = typeof data?.content === "string" ? data.content : "";
    if (!content) return "";
    return Buffer.from(content.replace(/\s+/g, ""), "base64").toString("utf8");
  } catch (e) {
    if (e.status === 404) return "";
    throw e;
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
    // 并发上传（默认 4 路）：跨国务实速率按连接限，串行传完 50 MB 要 50 分钟。
    // 必传的 updater 包优先传完，再传 dmg / msi 等可选安装包
    const orderedNames = [
      ...requiredNames,
      ...allNames.filter((n) => !requiredNames.includes(n)),
    ];
    const concurrency = Math.max(1, Number(process.env.GITEE_UPLOAD_CONCURRENCY || 4));
    const uploadErrors = [];
    let uploadCursor = 0;
    async function uploadWorker() {
      while (true) {
        const idx = uploadCursor++;
        if (idx >= orderedNames.length) return;
        const name = orderedNames[idx];
        const required = requiredNames.includes(name);
        try {
          const url = await uploadAttachment(releaseId, join(assetsDir, name), name, byName.get(name));
          if (url) giteeUrls.set(name, url);
        } catch (e) {
          if (required) uploadErrors.push(e);
          else console.warn(`  ! 可选安装包 ${name} 上传失败（不影响自动更新）: ${e.message}`);
        }
      }
    }
    await Promise.all(
      Array.from({ length: Math.min(concurrency, orderedNames.length) }, () => uploadWorker())
    );
    if (uploadErrors.length) throw uploadErrors[0];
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
    // 并发/补跑旧 tag 时，不能用旧版本的清单盖掉 Gitee 上已经更新的版本
    const existingRaw = await readRepoContent(branch, "latest.json");
    let existingVer = "";
    try {
      existingVer = String(JSON.parse(existingRaw || "{}")?.version || "");
    } catch {}
    const tagVer = parseVersion(tag);
    const existingParsed = parseVersion(existingVer);
    if (tagVer && existingParsed && compareVersions(tagVer, existingParsed) < 0) {
      console.log(
        `  = Gitee 上 latest.json 已是更新的 ${existingVer}，保留不覆盖（本次 ${tag}）`
      );
    } else {
      await writeRepoContent(branch, "latest.json", body);
      console.log(`✓ 已同步到 Gitee ${repoFull}@${tag}（清单分支 ${branch}）`);
    }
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
