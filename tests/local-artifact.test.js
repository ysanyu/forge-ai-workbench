// v2.33.126：本地报告打开失败可恢复处理回归（纯 Node：node tests/local-artifact.test.js）。
// 直接 import 纯逻辑模块校验：错误前缀去重、不存在 / 超长 / 中文标点 / 特殊字符归类、
// 兜底动作（在 Finder 中显示 / 复制完整路径）与长文件名只截断显示；再用源码守卫确认
// main.js / styles.css / Rust 命令 / 冒烟桩串在同一条链路上。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import {
  ARTIFACT_ACTION_LABELS,
  ARTIFACT_CODE_LABEL,
  artifactFileNameLabel,
  artifactPathLabel,
  classifyArtifactError,
  dedupeErrorPrefix,
  joinErrorPrefix,
  parseArtifactFailure,
} from "../src/local-artifact.js";

const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const css = readFileSync(new URL("src/styles.css", root), "utf8");
const localArtifact = readFileSync(new URL("src-tauri/src/local_artifact.rs", root), "utf8");
const commands = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const lib = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");

// 1) 错误前缀去重：多层「打开失败：」只保留一层，Toast 不再叠加
assert.equal(
  dedupeErrorPrefix("打开失败：打开失败: Launcher /usr/bin/open error"),
  "打开失败：Launcher /usr/bin/open error"
);
assert.equal(
  dedupeErrorPrefix("打开失败: 打开失败: 打开失败：Launcher /usr/bin/open error"),
  "打开失败：Launcher /usr/bin/open error"
);
assert.equal(
  dedupeErrorPrefix("打开失败：Launcher /usr/bin/open error"),
  "打开失败：Launcher /usr/bin/open error"
);
assert.equal(dedupeErrorPrefix("Launcher /usr/bin/open error"), "Launcher /usr/bin/open error");
assert.equal(
  joinErrorPrefix("打开失败", new Error("打开失败: Launcher /usr/bin/open error")),
  "打开失败：Launcher /usr/bin/open error"
);
assert.equal(
  joinErrorPrefix("打开失败", new Error("Launcher /usr/bin/open error")),
  "打开失败：Launcher /usr/bin/open error"
);
assert.equal(joinErrorPrefix("打开失败", ""), "打开失败");

// 2) 文件不存在：归类为人话原因 + 在 Finder 中显示 / 复制完整路径 / 重新扫描
const missingJson = JSON.stringify({
  code: "not_found",
  message: "文件不在本机",
  path: "/Users/demo/Downloads/报告：2026：12：21【终版】.html",
  actions: ["reveal_parent", "copy_path", "rescan"],
});
const missing = classifyArtifactError(missingJson);
assert.equal(missing.code, "not_found");
assert.ok(missing.message.includes("在 Finder 中显示") && missing.message.includes("重新扫描产物"));
assert.ok(missing.actions.includes("reveal_parent") && missing.actions.includes("copy_path"));
assert.equal(ARTIFACT_ACTION_LABELS.reveal, "在 Finder 中显示");
assert.equal(ARTIFACT_ACTION_LABELS.copy, "复制完整路径");
assert.equal(ARTIFACT_CODE_LABEL.not_found, "文件不存在");

// 3) 超长路径：明确原因是路径太长，引导复制完整路径 / 在 Finder 中显示
const tooLong = classifyArtifactError(
  JSON.stringify({
    code: "path_too_long",
    message: "这个路径太长（5000 字符，上限 4096）",
    path: "/tmp/" + "a".repeat(4096) + "/报告.html",
    actions: ["reveal_parent", "copy_path", "rescan"],
  })
);
assert.equal(tooLong.code, "path_too_long");
assert.ok(tooLong.message.includes("路径太长"));
assert.ok(tooLong.message.includes("复制完整路径") && tooLong.message.includes("在 Finder 中显示"));
assert.equal(ARTIFACT_CODE_LABEL.path_too_long, "路径过长");

// 4) 中文标点文件名 + Launcher 失败：不把 Launcher 原文抛给界面；双层前缀只留一层
const cnPath = "/Users/demo/Downloads/Forge 产物/报告：第一章【终版】·含空格与冒号：很长很长.html";
const launcher = classifyArtifactError(
  `打开失败：打开失败: Launcher "/usr/bin/open" error: ${cnPath}`
);
assert.equal(launcher.code, "open_failed");
assert.ok(!launcher.message.includes("Launcher"), launcher.message);
assert.ok(launcher.message.includes("在 Finder 中显示") && launcher.message.includes("复制完整路径"));
assert.equal(joinErrorPrefix("打开失败", `打开失败: Launcher ${cnPath}`), `打开失败：Launcher ${cnPath}`);

// 5) 特殊字符路径：给出明确原因（控制字符 / 换行）
const special = classifyArtifactError(
  JSON.stringify({ code: "special_chars", message: "路径里含有换行等特殊字符", actions: ["reveal_parent", "copy_path", "rescan"] })
);
assert.equal(special.code, "special_chars");
assert.ok(special.message.includes("特殊字符"));
const specialRaw = classifyArtifactError("路径里含有换行或控制字符，无法安全打开");
assert.equal(specialRaw.code, "special_chars");
assert.equal(ARTIFACT_CODE_LABEL.special_chars, "特殊字符");

// 6) 长文件名 / 长路径只截断显示：扩展名保留，完整原文不在这里丢失
const longName = "报告：第一章【终版】·含空格与冒号：" + "很长".repeat(30) + ".html";
assert.equal(artifactFileNameLabel("/Users/demo/Downloads/" + longName, 30).endsWith(".html"), true);
assert.ok(Array.from(artifactFileNameLabel("/Users/demo/Downloads/" + longName, 30)).length <= 30);
assert.equal(artifactFileNameLabel("短报告.html", 30), "短报告.html");
const longPath = "/Users/demo/Downloads/Forge 产物/2026：12/" + longName;
const label = artifactPathLabel(longPath, 58);
assert.ok(label.includes("…") && label.endsWith(".html") && Array.from(label).length <= 58);
assert.equal(parseArtifactFailure(missingJson).actions.length, 3, "失败解析保留三个恢复动作");

// 7) 源码守卫：openPath 助手、命令注册、兜底按钮样式与冒烟桩都在
assert.ok(main.includes('from "./local-artifact.js"'), "main.js 应复用纯逻辑模块");
assert.ok(main.includes("function toast(msg, type = \"\")") && main.includes("dedupeErrorPrefix(msg)"), "toast 必须做前缀去重");
assert.ok(main.includes('invoke("reveal_in_finder"'), "在 Finder 中显示必须调用 reveal_in_finder");
assert.ok(main.includes('data-ao-act="reveal"') && main.includes('data-ao-act="copy"'), "兜底动作按钮必须常驻");
assert.ok(main.includes('data-ao-name') && main.includes("artifactFileNameLabel(full, 30)"), "长文件名只截断显示");
assert.ok(main.includes("copyCodeText(artifactOpen.path"), "复制完整路径必须使用未截断的真实路径");
assert.ok(main.includes("input.value !== full"), "路径输入框必须保留完整真实路径");
assert.ok(css.includes(".ao-name") && css.includes(".ao-recover") && css.includes(".ao-actions.is-error .ao-recovery-btn"), "错误恢复动作按钮样式缺失");
assert.ok(commands.includes("pub async fn reveal_in_finder("), "Rust 缺少 reveal_in_finder 命令");
assert.ok(commands.includes("spawn_blocking") && commands.includes("reveal_in_finder_in"), "reveal_in_finder 必须 async + spawn_blocking");
assert.ok(lib.includes("commands::reveal_in_finder"), "lib.rs 必须注册 reveal_in_finder");
assert.ok(localArtifact.includes("pub fn reveal_in_finder_in(") && localArtifact.includes("pub fn reveal_command_spec("), "local_artifact 缺少 reveal_in_finder 实现");
assert.ok(localArtifact.includes("pub fn dedupe_error_prefix("), "Rust 缺少错误前缀去重");
assert.ok(smoke.includes('case "reveal_in_finder"'), "UI 冒烟桩缺少 reveal_in_finder");
assert.ok(smoke.includes("在 Finder 中显示") && smoke.includes("复制完整路径"), "UI 冒烟必须断言兜底动作");
assert.ok(smoke.includes("打开失败：打开失败"), "UI 冒烟必须覆盖双层前缀去重");

console.log("local-artifact: 7 条回归用例通过");
