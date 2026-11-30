# Lumina 长期项目知识

> 跨工具共用的提炼后知识，随仓库提交。原始讨论过程见 `docs/` 与 git 历史。
> 运行时临时信息写在 `.workbuddy/memory/YYYY-MM-DD.md`，不提交，也不要往本文件塞流水账。

## 项目起点

- 仓库 `C:/Git/Lumina`，2026-11-30 从零起步，初始仅 LICENSE + README。
- 用户提供的原始方案经评审升级为 `docs/Lumina-技术评审与修订方案.md` v2.0（606 行，14 章）。
- 用户明确决策：**不 fork 任何开源项目**，充分吸收最佳实践与最优代码，站在巨人肩膀上做得更好。

## 已定稿的关键决策（不再重复讨论）

1. 路线：参考自研；全 Rust + ONNX Runtime 单进程，Python 仅可选模块。
2. 规模：10 万张设计基准；中文模型 CN-CLIP ViT-B/16 ONNX（现成 512 维模型）。
3. 向量：USearch（Apache-2.0）；暴力扫描仅小库默认与单测对照。
4. 人脸：Immich 增量 DBSCAN + digiKam FIQA 质量预筛 + 人工锁定。
5. OCR：RapidOCR + PP-OCRv5 mobile，提前到路线图阶段 3。
6. 缩略图：libvips（shrink-on-load），解码 LibRaw / libheif / libjpeg-turbo / FFmpeg。
7. 同步：MVP 不做；V2 做加密索引导出/导入。
8. 原图：永不自动移动/重命名/删除，归档二次确认 + `archive_actions` + 可撤销。

## 法律与合规边界

- 许可证分级表在 `.ai/skills/lumina-arch/SKILL.md` 第 3 节，R-11 为高风险。
- 宽松（Apache/MIT）可直接用代码：USearch、img_hash、fast-dhash、RapidOCR、Chinese-CLIP、ONNX Runtime、notify、rusqlite、ort。
- 弱 Copyleft（LGPL）动态链接可用：libvips、LibRaw、libheif；FFmpeg 仅解码动态链接可保持 LGPL。
- 只借鉴思路不拷代码：Lap、digiKam、Immich、PhotoPrism、Ente、imgdd。

## 验证过的资产

- v2.0 文档第 6.2 节 DDL 已用 Python sqlite3 实际执行通过：25 张表 + FTS5 影子表，关键新增字段全部检查 OK。
- 感知哈希库选型：`imgdd` 是 GPL-3.0，已换成 MIT 的 `fast-dhash`。

## AI 资产机制（2026-11-30 定）

- `.ai/` 是唯一资产源，提交 git；`.workbuddy/skills/`、`.claude/skills/`、`.agents/skills/` 是 junction 生成物，gitignore。
- 同步脚本 `scripts/sync-ai-assets.ps1`：幂等、安全，目标为普通目录时拒绝覆盖。
- 跨项目个人习惯放用户级 `~/.workbuddy/skills/`，不进仓库；判断标准是"换个人 clone 后对他有没有意义"。
- **根目录 `AGENTS.md` 是唯一被各工具自动读取的入口**（AGENTS.md 事实标准），权威版本必须放根目录；`.ai/rules/AGENTS.md` 已降级为历史指针。`CLAUDE.md` 用 `@AGENTS.md` 导入，避免两份内容漂移。
- `.agents/skills/` 是跨工具中立约定（Cursor / Copilot / Gemini CLI / Codex / OpenCode 认），`.claude/skills/` 给 Claude Code、`.workbuddy/skills/` 给 WorkBuddy；三者都是 junction 生成物。
- 不支持 `SKILL.md` 自动发现的工具，靠根目录 AGENTS.md 指示手动读取 `.ai/skills/lumina-arch/SKILL.md`，禁止把技能全文复制到各工具专属规则文件。
- **各工具原生入口文件**（均为指针，正文只在 AGENTS.md）：`CLAUDE.md`（→@AGENTS.md）、`GEMINI.md`（Gemini CLI 默认不读 AGENTS.md）、`.github/copilot-instructions.md`、`.cursor/rules/lumina.mdc`（alwaysApply）、`.windsurfrules`。改规范只改权威源，别往入口文件复制正文。

## 用户协作偏好（本项目适用）

- 先分析后编码，待确认再动代码；偏好表格/编号/清单式输出。
- 交付必须实际运行验证；严禁伪造截图、日志、测试结果（后端有调用日志可查）。
- 删除数据或启用隐私功能前必须二次确认，取消视为未确认。
- 习惯用「请继续执行未完成的任务」恢复中断进度。
