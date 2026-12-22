// v2.33.132：项目流程检查点与一键恢复回归（纯 Node：node tests/flow-checkpoint.test.js）。
// 覆盖：检查点状态 / 详情归一、节点标签、对比结果归一与摘要兜底、恢复确认文案、
// 对话里程碑摘要，以及前端 / Rust / 样式 / 冒烟桩的源码守卫。
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";
import {
  CHECKPOINT_KINDS,
  buildChatMilestoneNote,
  buildCheckpointStats,
  buildRestoreConfirmText,
  checkpointArtifactKindLabel,
  checkpointKindLabel,
  checkpointKindTone,
  normalizeCheckpointAcceptance,
  normalizeCheckpointArtifact,
  normalizeCheckpointCompare,
  normalizeCheckpointEntry,
  normalizeCheckpointKind,
  normalizeCheckpointState,
  summarizeCheckpointCompare,
} from "../src/flow-checkpoint.js";

const root = new URL("../", import.meta.url);
const main = readFileSync(new URL("src/main.js", root), "utf8");
const css = readFileSync(new URL("src/styles.css", root), "utf8");
const checkpointRs = readFileSync(new URL("src-tauri/src/checkpoint.rs", root), "utf8");
const commands = readFileSync(new URL("src-tauri/src/commands.rs", root), "utf8");
const lib = readFileSync(new URL("src-tauri/src/lib.rs", root), "utf8");
const smoke = readFileSync(new URL("scripts/ui_smoke.py", root), "utf8");

// 1) 节点标签 / 归一
assert.equal(normalizeCheckpointKind("create"), "create");
assert.equal(normalizeCheckpointKind("imported"), "import");
assert.equal(normalizeCheckpointKind("milestone"), "chat");
assert.equal(normalizeCheckpointKind("proto"), "prototype");
assert.equal(normalizeCheckpointKind("assets"), "assets");
assert.equal(normalizeCheckpointKind("asset_library"), "assets");
assert.equal(normalizeCheckpointKind("ui_design"), "ui");
assert.equal(normalizeCheckpointKind("verify"), "acceptance");
assert.equal(normalizeCheckpointKind("pre_restore"), "pre-restore");
assert.equal(normalizeCheckpointKind("unknown-kind"), "manual");
assert.equal(checkpointKindLabel("chat"), "对话里程碑");
assert.equal(checkpointKindLabel("assets"), "美术资产");
assert.equal(checkpointKindLabel("pre-restore"), "恢复前保护");
assert.equal(checkpointKindTone("prototype"), "prototype");
assert.equal(checkpointArtifactKindLabel("tool"), "工具产物");
assert.equal(checkpointArtifactKindLabel("assets"), "美术资产");
assert.equal(checkpointArtifactKindLabel("weird"), "文件");
assert.ok(Object.keys(CHECKPOINT_KINDS).includes("acceptance"));

// 2) 检查点状态归一：条目 / 文件 / 产物 / 验收结论
const state = normalizeCheckpointState({
  project: "/Users/demo/shop",
  latestId: "cp-2",
  latestSummary: "2 个文件 · 验收：全部 3 项验收通过 · 2 个产物",
  localOnly: true,
  checkpoints: [
    {
      id: "cp-2",
      name: "对话里程碑 · 10:00",
      kind: "chat",
      createdAt: "2026-12-21 10:00:00",
      note: "对话完成：首页改好了",
      summary: "2 个文件",
      fileCount: 2,
      sizeBytes: 2048,
      files: [
        { path: "prototype/index.html", sizeBytes: 1200, hash: "aaa" },
        { path: ".forge/project.json", sizeBytes: 300, hash: "bbb" },
        { path: "", sizeBytes: 1 },
      ],
      artifacts: [
        { path: "prototype/index.html", absPath: "/Users/demo/shop/prototype/index.html", kind: "prototype", label: "index.html", exists: true },
        { path: "~/Downloads/ForgeSculta/model.glb", kind: "tool", exists: false },
        { path: "" },
      ],
      acceptance: { available: true, conclusion: "全部 3 项验收通过", source: "checklist", passed: 3, failed: 0, pending: 0, total: 3 },
    },
    { id: "cp-1", kind: "create", name: "", acceptance: null },
  ],
});
assert.equal(state.total, 2);
assert.equal(state.latestId, "cp-2");
assert.equal(state.checkpoints[0].kindLabel, "对话里程碑");
assert.equal(state.checkpoints[0].files.length, 2);
assert.equal(state.checkpoints[0].artifacts.length, 2);
assert.equal(state.checkpoints[0].artifacts[1].kind, "tool");
assert.equal(state.checkpoints[0].artifacts[1].exists, false);
assert.equal(state.checkpoints[0].acceptance.available, true);
assert.equal(state.checkpoints[0].acceptance.passed, 3);
assert.equal(state.checkpoints[1].name, "新建项目", "空名称回退节点标签");
assert.equal(state.checkpoints[1].acceptance.available, false);
assert.equal(normalizeCheckpointAcceptance({ available: true, conclusion: "", total: 0 }).available, false);
const art = normalizeCheckpointArtifact({ path: ".forge/ui/pages/01-home.png" });
assert.equal(art.kind, "screenshot");
assert.equal(normalizeCheckpointEntry({ id: "x", kind: "prototype" }).kindLabel, "原型版本");

// 3) 恢复确认文案：明确恢复前保护 / 不删除用户文件 / 仅本机
const restoreText = buildRestoreConfirmText({ name: "稳定版", fileCount: 4 });
for (const want of ["稳定版", "4 个本机文件", "恢复前检查点", "不会删除", "不上传"]) {
  assert.ok(restoreText.includes(want), `恢复确认文案缺少「${want}」: ${restoreText}`);
}
assert.ok(buildRestoreConfirmText(null).includes("检查点"));

// 4) 对比结果归一与摘要兜底
const cmp = normalizeCheckpointCompare({
  fromId: "cp-1",
  toId: "cp-2",
  fromName: "初始",
  toName: "第二轮",
  addedFiles: ["prototype/about.html"],
  changedFiles: ["prototype/index.html"],
  removedFiles: [],
  unchangedCount: 2,
  addedArtifacts: ["prototype/about.html"],
  fromAcceptance: { available: true, conclusion: "1 项未通过", passed: 1, failed: 1, pending: 0, total: 2 },
  toAcceptance: { available: true, conclusion: "全部 2 项验收通过", passed: 2, failed: 0, pending: 0, total: 2 },
  acceptanceChanged: true,
});
assert.equal(cmp.addedFiles.length, 1);
assert.equal(cmp.changedFiles.length, 1);
assert.equal(cmp.unchangedCount, 2);
assert.ok(cmp.acceptanceChanged);
const summary = summarizeCheckpointCompare(cmp);
assert.ok(summary.includes("初始") && summary.includes("第二轮"));
assert.ok(summary.includes("新增 1 个") && summary.includes("修改 1 个"));
assert.ok(summary.includes("全部 2 项验收通过"));
const noSummary = summarizeCheckpointCompare({ fromName: "A", toName: "B", addedFiles: ["x"], changedFiles: [], removedFiles: [] });
assert.ok(noSummary.includes("「A」→「B」") && noSummary.includes("新增 1 个"));

// 5) 对话里程碑备注：跳过报错 / 空回复，只取首行
assert.equal(buildChatMilestoneNote("⚠️ 出错了"), "");
assert.equal(buildChatMilestoneNote("   "), "");
assert.equal(buildChatMilestoneNote("\n首页已改好。\n更多细节"), "首页已改好。");
assert.ok(buildChatMilestoneNote("长".repeat(300)).length <= 140);

// 6) 统计
const stats = buildCheckpointStats([
  { id: "a", kind: "acceptance", acceptance: { available: true, conclusion: "通过", total: 1 } },
  { id: "b", kind: "pre-restore" },
  { id: "c", kind: "chat" },
]);
assert.deepEqual(stats, { total: 3, withAcceptance: 1, protectedCount: 1 });

// 7) 源码守卫：前端页签 / 自动埋点 / 恢复确认 / 转义 / Rust 命令 / 样式 / 冒烟桩
for (const token of [
  'from "./flow-checkpoint.js"',
  'data-tab="checkpoints"',
  "function renderCheckpoints",
  "function checkpointAutoCreate",
  "function checkpointLoad",
  "function checkpointRename",
  "function checkpointCompare",
  "function checkpointRestore",
  'invoke("checkpoint_load"',
  'invoke("checkpoint_create"',
  'invoke("checkpoint_rename"',
  'invoke("checkpoint_restore"',
  'invoke("checkpoint_compare"',
  'checkpointAutoCreate(meta.path, "create"',
  'checkpointAutoCreate(meta.path, "import"',
  'checkpointAutoCreate(projectPath, "chat"',
  'checkpointAutoCreate(path, "prototype"',
  'checkpointAutoCreate(path, "ui"',
  'checkpointAutoCreate(path, "acceptance"',
  "buildRestoreConfirmText(entry)",
  'title: "恢复项目检查点"',
  'danger: true',
  "esc(entry.name)",
  "esc(entry.note)",
  "esc(selected.summary)",
  "esc(acc.conclusion)",
  "esc(a.path)",
  "esc(summarizeCheckpointCompare(cmp))",
]) {
  assert.ok(main.includes(token), `main.js 缺少 ${token}`);
}
for (const token of [
  ".cp-view",
  ".cp-split",
  ".cp-timeline-col",
  ".cp-detail-col",
  ".cp-item",
  ".cp-kind",
  ".cp-restore-btn",
  ".cp-compare",
  ".cp-art-row",
]) {
  assert.ok(css.includes(token), `styles.css 缺少 ${token}`);
}
for (const token of [
  "pub fn load_state",
  "pub fn create_checkpoint",
  "pub fn rename_checkpoint",
  "pub fn restore_checkpoint",
  "pub fn compare_checkpoints",
  "pre-restore",
  "恢复前检查点",
  "sanitize_rel",
  "collect_snapshot_files",
  "collect_artifacts",
  "collect_acceptance",
  "write_bytes_atomic",
  "MAX_CHECKPOINTS",
  "#[test]",
  "fn create_checkpoint_snapshots_files_and_records_acceptance_and_artifacts",
  "fn restore_saves_pre_restore_checkpoint_and_never_deletes_extra_files",
  "fn restore_skips_unsafe_manifest_paths_and_handles_missing_snapshot_files",
]) {
  assert.ok(checkpointRs.includes(token), `checkpoint.rs 缺少 ${token}`);
}
for (const token of [
  "pub async fn checkpoint_load",
  "pub async fn checkpoint_create",
  "pub async fn checkpoint_rename",
  "pub async fn checkpoint_restore",
  "pub async fn checkpoint_compare",
  "spawn_blocking",
]) {
  assert.ok(commands.includes(token), `commands.rs 缺少 ${token}`);
}
for (const token of [
  "mod checkpoint;",
  "commands::checkpoint_load",
  "commands::checkpoint_create",
  "commands::checkpoint_rename",
  "commands::checkpoint_restore",
  "commands::checkpoint_compare",
]) {
  assert.ok(lib.includes(token), `lib.rs 缺少 ${token}`);
}
for (const token of [
  'case "checkpoint_load":',
  'case "checkpoint_create":',
  'case "checkpoint_rename":',
  'case "checkpoint_restore":',
  'case "checkpoint_compare":',
  'data-tab="checkpoints"',
  "#cpView",
  "#cpCompare",
  "__cpRestoreArgs",
]) {
  assert.ok(smoke.includes(token), `ui_smoke.py 缺少 ${token}`);
}

console.log("flow-checkpoint: 归一 / 对比摘要 / 恢复确认文案 / 源码守卫 通过");
