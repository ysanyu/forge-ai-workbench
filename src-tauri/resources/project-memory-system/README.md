# project-memory-system — 持久化项目记忆管理体系（Claude Code skill）

把一个项目"管起来"的完整方法论：**CLAUDE.md 记忆入口 + 问题记录账本 + 坑点库 + methods 手册库 + 一套工作流纪律**。
来自一个大型企业级资产台账项目 5 个月的实战打磨。

## 安装（同事操作）

1. 解压本压缩包，把 `project-memory-system/` 整个文件夹放入你的 Claude Code 用户级技能目录：

   ```
   ~/.claude/skills/project-memory-system/
   ├─ SKILL.md            # 方法论本体
   ├─ README.md           # 本文件
   └─ references/
      └─ templates.md     # 5 个复制即用的初始化模板
   ```

   最终确认这个路径存在即可：`~/.claude/skills/project-memory-system/SKILL.md`

2. 新开一个 Claude Code 会话（skill 在会话启动时加载），可用 skill 列表里应出现 `project-memory-system`。

## 使用

- **新项目**：对 Claude 说「初始化项目管理」或「用 project-memory-system 搭建项目记忆」，它会按模板建最小集（CLAUDE.md + 问题记录.md），其余文件按需生长。
- **接手已有项目**：直接开工即可——Claude 会按流程先读 CLAUDE.md → 坑点清单 → 问题记录.md「当前进行中」续接。
- **日常**：说「把这个功能做成 skill」类需求之外，任何"该记到哪"的维护判断都由该 skill 的职责边界表约束。

## 核心一句话

> CLAUDE.md 只放"当前有效"的状态/规则/事实；过程明细进问题记录.md；教训进坑点库；用户确认的决策编号固化；结论必须有实证；可复用流程写成 methods/ 手册。

有问题联系：<发送人>
