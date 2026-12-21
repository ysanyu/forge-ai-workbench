# Forge 项目级 Claude Code Hooks 本地配方库

本目录随仓库维护，是 `src-tauri/src/hook_recipes.rs` 内置配方的可读模板副本。
每条配方只做**本机只读检查 / 提醒**，不安装技能、不联网、不读令牌、不上传任何内容。

## 字段说明

```yaml
- id: 配方唯一标识（与 Rust 内置 id 对齐）
  title: 界面显示名
  stage: 阶段标签（新建 / 导入 / 对话 / 原型 / UI / 验收 / 工具）
  description: 给用户看的说明
  event: Claude Code 事件（SessionStart / PreToolUse / PostToolUse）
  tags: [匹配标签]
  command: 写入 hooks[event] 的本机 shell 命令（只读）
```

## 落地行为

- 预览：`hookRecipesPreview` 只计算 JSON 差异，不写盘。
- 写入：只写当前项目 `.claude/settings.json`；原文件先备份到 `.forge/hooks/backups/`。
- 幂等：相同命令不会重复写入，重复调用不再备份。
- 回滚：`hookRecipesRollback` 只接受本项目备份目录内的路径。
- 嗅探结果的转换说明写入 `.forge/CLAUDE.md`（保留原内容），不覆盖 `CLAUDE.md`。

## 当前配方

| id | 事件 | 作用 |
|---|---|---|
| session-project-memory | SessionStart | 列项目规范 / 问题记录 / 坑点记录入口，作为会话上下文 |
| session-skill-policy | SessionStart | 列本机已安装技能，不改全局配置 |
| pre-tool-write-guard | PreToolUse | 写文件前提醒遵守项目规范，不覆盖用户文件 |
| post-tool-verify | PostToolUse | 改动后提醒运行本地构建 / 测试 |
| prototype-check | PostToolUse | 原型 `</html>` 收尾与占位符自检 |
| ui-design-check | PostToolUse | UI 复刻规范自检提醒 |
| new-project-brief | SessionStart | 新建项目列入口文件 |
| import-project-scan | SessionStart | 导入项目列入口文件 |
| tool-journal | PostToolUse | 长任务产物记入本地日志 |
| skill-sniff-recipe | SessionStart | 嗅探结果的说明型配方（不安装、不联网） |
