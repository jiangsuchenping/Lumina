# Lumina — 给 AI 工具的入口

本文件位于仓库根目录，会被 Claude Code / Cursor / GitHub Copilot / Codex / Gemini CLI / Windsurf 等工具**自动读取**。README.md 是给人看的，本文件是给 AI 看的。

## 项目一句话

纯本地、中文优先、可抛弃的 AI 照片管理工具。Tauri 2 + Vue 3 + Rust 单进程 + ONNX Runtime + SQLite；不 fork 开源项目，只吸收最佳实践。

## AI 共用资产在哪里（重要）

`.ai/` 是本项目 AI 资产的**唯一源目录**，随仓库提交：

```
.ai/skills/lumina-arch/SKILL.md   架构与合规规范（8 条 ADR、许可证红线、审查清单）
.ai/rules/AGENTS.md               历史指针，权威版本就是本文件
.ai/memory/MEMORY.md              提炼后的长期项目知识
.ai/prompts/                      代码审查 / 依赖核查 / Schema 迁移模板
```

**分发目录是生成物，不要直接编辑，也不要提交：**
- `.workbuddy/skills/` — WorkBuddy 读取
- `.claude/skills/` — Claude Code 读取
- `.agents/skills/` — Cursor / Copilot / Gemini CLI / Codex / OpenCode 读取

### 首次进入本项目的动作

1. 检查上述三个分发目录是否存在且指向 `.ai/skills`；若不存在，运行：

   ```bash
   powershell -ExecutionPolicy Bypass -File scripts/sync-ai-assets.ps1
   ```

   加 `-DryRun` 可先看动作不实际改动。脚本幂等，重复运行安全；遇到普通目录会拒绝覆盖。

2. **重开 AI 会话**，否则技能描述不会被重新注入，不会被自动触发。

3. 要改技能或规范，**只改 `.ai/` 里的源文件**，然后重新运行同步脚本并重开会话。改分发目录里的文件会在下次同步时被覆盖。

> 如果当前工具不支持 `SKILL.md` 自动发现，就手动读取 `.ai/skills/lumina-arch/SKILL.md`，并在任务匹配时遵循它。不要把技能全文复制进各个工具专属的规则文件。

## 各 AI 工具的入口文件

规则权威版本只有一份（本文件 `AGENTS.md`），下面这些是各工具的原生入口，内容都是"请去读 AGENTS.md"，不存重复正文：

| 工具 | 原生入口文件 | 备注 |
|------|-------------|------|
| Codex / Cursor / Copilot / Windsurf | `AGENTS.md`（本文件） | 直接支持 |
| Claude Code | `CLAUDE.md` → `@AGENTS.md` | 有 CLAUDE.md 时优先读它 |
| Gemini CLI | `GEMINI.md` | 默认不读 AGENTS.md，需显式入口 |
| GitHub Copilot | `.github/copilot-instructions.md` | 仓库级指令 |
| Cursor | `.cursor/rules/lumina.mdc` | alwaysApply |
| Windsurf | `.windsurfrules` | Cascade 规则 |

**维护规则：改规范只改 `AGENTS.md` 或 `.ai/skills/lumina-arch/SKILL.md`，上面这些入口文件保持指针状态，不要往里复制正文。**

## 接手顺序（每个 AI 同事介入时照做）

1. 读本文件 `AGENTS.md` —— 规则与红线
2. 读 `STATUS.md` —— **当前进度、下一步、验收标准**（必读，避免重复做已完成的事）
3. 任务涉及代码/schema/依赖时，读 `.ai/skills/lumina-arch/SKILL.md` —— 架构与合规规范
4. 需要技术细节时，读 `docs/Lumina-技术评审与修订方案.md` 对应章节
5. 做完更新 `STATUS.md` 的进度表格与时间

## 必读文件

- **项目状态（交接班看板）**：`STATUS.md`
- 架构与合规规范：`.ai/skills/lumina-arch/SKILL.md`
- 完整技术方案（v2.0）：`docs/Lumina-技术评审与修订方案.md`（14 章，含 25 张表的 DDL）
- 长期项目知识：`.ai/memory/MEMORY.md`

## 三条最高优先级约束

1. 原图永不自动移动、重命名、删除；归档必须二次确认 + 记录 `archive_actions` + 可撤销。
2. 索引是可抛弃的衍生数据，删库必须能从原图完全重建。
3. Copyleft 代码零拷贝；Lap / digiKam / Immich / PhotoPrism / Ente 只借鉴思路。

## 协作流程

- **先分析后编码**：说明问题、影响、方案，待确认后再改代码。
- **改动最小化**：只改必要文件，给出 diff 说明。
- **交付必验证**：脚本、DDL、代码必须实际运行通过，严禁只写不测。
- **不造假**：截图、日志、测试结果必须来自真实运行。
- **二次确认**：删除用户数据或启用隐私功能前，先复述影响并取得明确确认。

## 常用命令

```bash
# 同步 AI 资产
powershell -ExecutionPolicy Bypass -File scripts/sync-ai-assets.ps1

# 验证基准 DDL
python -c "import sqlite3,re; sql=re.findall(r'```sql\n(.*?)\n```', open('docs/Lumina-技术评审与修订方案.md',encoding='utf-8').read(), re.S)[0]; c=sqlite3.connect(':memory:'); c.executescript(sql); print('OK')"
```
