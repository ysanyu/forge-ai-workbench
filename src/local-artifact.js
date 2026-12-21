/**
 * 本地报告 / 产物的打开失败归类与恢复动作 —— 纯逻辑模块（不依赖 DOM / Tauri）。
 *
 * 背景：报告、3D、视频产物路径可能含中文标点、冒号、空格、超长文件名，
 * 甚至文件已经被移动 / 删除。`/usr/bin/open`（Launcher）失败时如果直接把原始报错
 * 抛给界面，会出现「打开失败：打开失败：Launcher /usr/bin/open ...」的死路提示。
 * 这里统一做四件事：
 *   1. 错误前缀去重：多层「打开失败：」折叠成一层，Toast 不再叠加；
 *   2. 归类为可执行原因（不存在 / 路径过长 / 特殊字符 / 权限不足 / 打开失败）；
 *   3. 给出「在 Finder 中显示」/「复制完整路径」两个兜底动作；
 *   4. 长路径 / 长文件名只在显示层截断，原文路径始终保留给复制与命令调用。
 *
 * 约定：只在本机内存处理文本，不联网、不上传、不修改任何用户文件；
 * 展示文本由界面统一走 esc() 转义，这里返回原文。
 */

export const ARTIFACT_CODE_LABEL = Object.freeze({
  not_found: "文件不存在",
  path_too_long: "路径过长",
  permission_denied: "权限不足",
  special_chars: "特殊字符",
  invalid_path: "路径无效",
  not_allowed: "不允许打开",
  open_failed: "打开失败",
});

export const ARTIFACT_ACTION_LABELS = Object.freeze({
  retry: "打开产物",
  reveal: "在 Finder 中显示",
  copy: "复制完整路径",
  rescan: "重新扫描产物",
});

const FALLBACK_ACTIONS = Object.freeze(["reveal_parent", "copy_path", "rescan"]);
const FAILURE_PREFIX_RE = /^(打开[^：:\n]{0,20}?失败|复制[^：:\n]{0,16}?失败|保存[^：:\n]{0,16}?失败)\s*[：:]\s*/;

/** 把多层重复的失败前缀折叠成一层：`打开失败：打开失败: Launcher ...` → `打开失败：Launcher ...`。 */
export function dedupeErrorPrefix(input, fallbackPrefix = "") {
  let text = String(input ?? "").trim();
  let first = "";
  while (FAILURE_PREFIX_RE.test(text)) {
    const match = FAILURE_PREFIX_RE.exec(text);
    if (!match) break;
    if (!first) first = match[1];
    text = text.slice(match[0].length).trim();
  }
  if (first) return text ? `${first}：${text}` : first;
  if (fallbackPrefix) return text ? `${fallbackPrefix}：${text}` : fallbackPrefix;
  return text;
}

function errorTextOf(err) {
  if (err instanceof Error) return String(err.message || "").trim();
  if (err && typeof err === "object") {
    const msg = String(err.message || err.error || "").trim();
    if (msg) return msg;
  }
  const text = String(err ?? "").trim();
  if (text.startsWith("{")) {
    try {
      const parsed = JSON.parse(text);
      const msg = String(parsed?.message || parsed?.error || "").trim();
      if (msg) return msg;
    } catch {}
  }
  return text.split("\n")[0].trim();
}

/** 给错误加前缀但绝不叠加：调用方传「打开失败」，底层已经带了「打开失败: ...」时只保留一层。 */
export function joinErrorPrefix(prefix, err) {
  const base = String(prefix || "打开失败");
  const raw = errorTextOf(err);
  const deduped = dedupeErrorPrefix(raw);
  if (FAILURE_PREFIX_RE.test(deduped)) return deduped;
  return deduped ? `${base}：${deduped}` : base;
}

/** 路径中间截断显示，悬浮看完整路径；中文按字符数，不切坏 UTF-8。 */
export function artifactPathLabel(raw, max = 46) {
  const chars = Array.from(String(raw || "").trim());
  if (chars.length <= max) return chars.join("");
  const head = Math.floor(max / 2);
  const tail = max - head - 1;
  return `${chars.slice(0, head).join("")}…${chars.slice(chars.length - tail).join("")}`;
}

/** 只截断显示用的文件名：保留扩展名；真实路径 / 复制值始终用原字符串。 */
export function artifactFileNameLabel(raw, max = 30) {
  const text = String(raw || "").trim().replace(/[\\/]+$/, "");
  const name = text.split(/[\\/]/).pop() || text;
  const chars = Array.from(name);
  if (chars.length <= max) return name;
  const dot = name.lastIndexOf(".");
  const ext = dot > 0 && name.length - dot <= 12 ? name.slice(dot) : "";
  const extLen = Array.from(ext).length;
  const keepHead = Math.max(4, max - extLen - 2);
  return `${chars.slice(0, keepHead).join("")}…${ext}`;
}

/** 解析 Rust 结构化失败（JSON 字符串 / 对象 / 旧版纯文本），统一成 code + message + actions。 */
export function parseArtifactFailure(err) {
  const normalize = (code, message, actions) => ({
    code: String(code || ""),
    message: String(message || "").trim(),
    actions: Array.isArray(actions) && actions.length ? actions.map(String) : [...FALLBACK_ACTIONS],
  });
  if (err && typeof err === "object" && !(err instanceof Error)) {
    if (err.code || err.message) return normalize(err.code, err.message || err.error, err.actions);
  }
  const text = String(err instanceof Error ? err.message : err ?? "").trim();
  if (text.startsWith("{")) {
    try {
      const parsed = JSON.parse(text);
      if (parsed && typeof parsed === "object" && (parsed.code || parsed.message || parsed.error)) {
        return normalize(parsed.code, parsed.message || parsed.error, parsed.actions);
      }
    } catch {}
  }
  return { code: "", message: text.split("\n")[0].trim(), actions: [...FALLBACK_ACTIONS] };
}

/** 把打开失败归类成可执行的下一步，不把 Launcher / open 原始报错抛给界面。 */
export function classifyArtifactError(err) {
  const failure = parseArtifactFailure(err);
  const rawMsg = dedupeErrorPrefix(failure.message || "");
  const lower = rawMsg.toLowerCase();
  let code = failure.code;
  if (!code) {
    if (/no such file|not found|不存在|不在本机|找不到/.test(lower)) code = "not_found";
    else if (/too long|太长|路径过长|name too long/.test(lower)) code = "path_too_long";
    else if (/permission|denied|权限|eacces|只读/.test(lower)) code = "permission_denied";
    else if (/特殊字符|控制字符|不允许的字符|换行|制表符|invalid char/.test(lower)) code = "special_chars";
    else if (/网址|不是本机文件|路径无效|invalid path/.test(lower)) code = "invalid_path";
    else if (/launcher|\/usr\/bin\/open/.test(lower)) code = "open_failed";
  }
  let message = "";
  switch (code) {
    case "not_found":
      message = "这个文件不在本机了，可能已被移动或删除。可点「在 Finder 中显示」查看旁边文件，或「重新扫描产物」查找新位置。";
      break;
    case "path_too_long":
      message = "路径太长，系统默认程序无法直接打开。请点「复制完整路径」手动打开，或在 Finder 中显示所在目录；也可以把产物移到更浅的目录后重试。";
      break;
    case "permission_denied":
      message = "没有读取这个产物的权限。请在 Finder 中检查文件权限（或关闭只读 / 解锁所在目录）后再重试。";
      break;
    case "special_chars":
      message = rawMsg
        ? (rawMsg.includes("特殊字符") ? rawMsg : `路径里含有特殊字符：${rawMsg}。请点「复制完整路径」确认原文，或重命名文件后在 Finder 中显示。`)
        : "路径里含有特殊字符，系统无法安全打开。请点「复制完整路径」确认原文，或重命名文件后在 Finder 中显示。";
      break;
    case "invalid_path":
      message = rawMsg || "这个路径无效，无法打开。请检查路径是否完整，或点「复制完整路径」确认原文。";
      break;
    case "not_allowed":
      message = rawMsg || "这个路径不在允许打开的范围内，已拒绝打开。";
      break;
    case "open_failed":
      message = "系统默认程序无法打开这个路径（可能是中文标点、冒号或路径过长）。可点「在 Finder 中显示」定位文件，或「复制完整路径」手动打开。";
      break;
    default:
      message = rawMsg || "打开失败，请检查路径后重试。";
  }
  return {
    code: code || "open_failed",
    message,
    actions: failure.actions.length ? failure.actions : [...FALLBACK_ACTIONS],
  };
}
