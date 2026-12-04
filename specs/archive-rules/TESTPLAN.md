# TESTPLAN · 规则归档与可撤销移动（P2-1）

> 上游：[`SPEC.md`](./SPEC.md) §7。验证命令见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P2-1 |
| 用例总数 | 18 |
| 自动化率 | 自动 18 / 手工 0（GUI 留用户，不计自动化） |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 10/11 x64 |
| 真实库 | `%APPDATA%\com.lumina.photo\lumina.db`（绝不写入） |
| 造数库 | 内存库 v10 + 临时目录真实 PNG（源目录与目标目录都在 temp 下） |
| 模型 | 不涉及 |

## 2. 用例表

| 用例 | 对应验收 | 类型 | 前置条件 | 步骤 | 期望结果 | 判定阈值 |
|---|---|---|---|---|---|---|
| TC-O1a | O1 | 单测 | 新规则 | 名称空/日期 from>to/星级 6 | 各自 Err 且零写入 | 0 行变化 |
| TC-O1b | O1 | 单测 | 目标目录不存在 | save | Err「归档目标目录无效」 | 0 行变化 |
| TC-O2a | O2 | 单测 | 5 张：跨 2 年、星级 1/3/5、2 标签 | 规则 2024 起 + ≥3 星 + 标签 A | 预览恰好命中交集 | 精确条数 |
| TC-O2b | O2 | 单测 | 同上 | 空条件规则 | 预览=全部可见文件 | 精确条数 |
| TC-O3a | O3 | 单测 | taken_at 正常/为空各一 | `target_path_for` by_month | `2024/05/…` 与 `undated/…` | 路径精确 |
| TC-O3b | O3 | 单测 | 目标已存在同名文件 | execute | 该文件 skipped，目标字节不变 | 不覆盖 |
| TC-O4 | O4 | 单测 | 规则就绪 | execute/undo/delete 各 confirm=false | Err 冻结文案，文件与表零变化 | 0 变化 |
| TC-O5a | O5 | 单测 | 3 张真实 PNG | execute confirm=true | 3 个文件在 dst、`files.path` 更新、`is_missing=0` | 3 moved |
| TC-O5b | O5 | 单测 | 同上 | 执行前后 `file_sha256` 原图 | 哈希一致 | 完全一致 |
| TC-O6 | O6 | 单测注入 | rename 强制失败 | execute 走 copy 分支 | 校验一致后删源；校验不一致保源 | 分支覆盖 |
| TC-O7a | O7 | 单测 | O5 执行完 | undo confirm=true | 文件回原位、`files.path` 还原、`undone_at` 写入 | restored=3 |
| TC-O7b | O7 | O7a 后 | 再 undo | Err「该归档已撤销」 | 零变化 |
| TC-O7c | O7 | 单测 | 撤销时原位已有同名 | undo | 该项 failed 不覆盖，action 保持活跃 | 可重试 |
| TC-O8 | O8 | 单测注入 | 第 2 个文件移动失败 | execute | moved=1 failed=1，targets 落 3 条（含 failed） | 记录完整 |
| TC-O9 | O9 | 单测 | 执行过 1 批 | archive_history | src/dst/计数/undone_at 聚合正确 | 逐字段断言 |
| TC-O10a | O10 | 单测 | v9 库带数据 | 跑 0010 两遍 | user_version=10、表建成、数据不丢、无重复 | 幂等 |
| TC-O10b | O10 | 前端/Rust | 6 个 interface | contract+hardening | 键名一致 | 0 差异 |
| TC-O11 | O11 | e2e（真实 watcher） | 临时库 + start_watch | execute 移动 → 等事件 flush | 旧路径不标缺失、新路径文件可查、`is_missing` 全 0 | 索引一致 |

## 3. 造数方法

- 源目录放 5 张内容不同的真实 PNG（`image::DynamicImage::new_rgb8(1,1).save`，仓库惯用法），插入 `photos`/`files` 行：不同 `taken_at`（2023/2024）、`rating` 1/3/5、两个标签经 `tag_photos` 挂接。
- 目标目录预放一个与某文件同名的文件（制造 O3 冲突）。
- 注入手段：`execute_plan` / `move_one` 收注入参数（失败序号、rename 强制失败），与 P1-8 `fail_before_replace` 同构，不伪造日志。
- watcher 用例照 `tests/watch_e2e.rs` 模式：真实 `start_watch` + 临时库 + 等 400ms 再动文件。
- 清理：临时目录 fixture 结束 `remove_dir_all`。

## 4. 手工验证步骤

GUI 真机不在真实库执行。用户在隔离环境走查：新建规则 → 预览核对路径 → 执行（取消/确认）→ 检查文件移动与索引可搜 → 历史撤销 → 文件回位且仍可搜。未执行则保持留用户，不得编造截图。

## 5. 回归范围

| 模块 | 必测项 |
|---|---|
| watcher | 移动事件不误标缺失（O11）；`.xmp` 过滤不回归 |
| P1-6 可见性 | 归档 resolve 排除 dedupe_removed/is_missing |
| P1-2 标签 | 前端标签选择 list_tags；tags 单测不回归 |
| 原图安全 | 执行前后 SHA256 一致（O5b） |
| 契约 | 6 个结果/规则类型双向 |

## 6. 证据留存

- 执行前后原图 SHA256、跨盘注入分支输出、部分失败 targets 落库行数贴入 `TASKS.md`。
- 真机证据必须 DPI-aware、真实操作。
- 禁止编造。
