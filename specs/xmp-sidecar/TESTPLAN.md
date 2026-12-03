# TESTPLAN · XMP sidecar 写回（P1-8）

> 上游：[`SPEC.md`](./SPEC.md) §7 验收标准。本文件把「标准」落成「可执行的用例」。
> 验证命令统一见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P1-8 |
| 用例总数 | 12 |
| 自动化率 | 自动 12 / 手工 0（真机写回归用户，见 §4） |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 10/11 x64 |
| 真实库 | `%APPDATA%\com.lumina.photo\lumina.db`（**本模块绝不写入**） |
| 造数库 | 内存库（v9）+ 临时目录 `C:\t\xmp-test`（真实图片 + sidecar） |
| 模型 | 不涉及 |

## 2. 用例表

| 用例 | 对应验收 | 类型 | 前置条件 | 步骤 | 期望结果 | 判定阈值 |
|---|---|---|---|---|---|---|
| TC-N1a | N1 | 单测 | 内存库 v9，开关默认 false | `xmp_status` | `enabled=false`, `sidecarCount=0` | 默认值 |
| TC-N1b | N1 | 单测 | 开关关闭 | `xmp_write(confirm=true)` | Err「XMP 写回未开启」，临时目录无 `.xmp` 文件 | 0 文件 |
| TC-N2 | N2 | 单测 | 开关关闭 | `xmp_set_enabled(true, confirm=false)` | Err「需二次确认」，settings 仍 false | 不改状态 |
| TC-N3a | N3 | 单测 | 开关开启 | `xmp_write(confirm=false)` | Err「需二次确认」，无 `.xmp` 文件 | 0 文件 |
| TC-N3b | N3 | 单测 | 开关开启 | `xmp_import(confirm=false)` | Err「需二次确认」，DB 无变化 | 不改状态 |
| TC-N4a | N4 | 单测 | 标签 `["海边","收藏"]` + 星级 4 | `build_xmp` → `parse_xmp` | 往返标签/星级一致 | 完全一致 |
| TC-N4b | N4 | 单测 | 标签含 `< & > " '` | `build_xmp` | XML 含 `&lt; &amp; &gt; &quot; &apos;`；`parse_xmp` 还原 | 无 XML 注入 |
| TC-N4c | N4 | 单测 | 原图 `IMG_001.jpg` | `sidecar_path_for` | 路径 = 同目录 `IMG_001.jpg.xmp` | 精确匹配 |
| TC-N5 | N5 | 单测 | 已有 sidecar 含 `lr:hierarchicalSubject` | `write_core` | 该字段保留，`dc:subject` 更新 | 人工字段不丢 |
| TC-N6a | N6 | 单测 | sidecar 含 2 标签 + 星级 5 | `xmp_import(confirm=true)` | 标签补入 photo_tags、星级写入；计数正确 | 2 标签 + 1 星级 |
| TC-N6b | N6 | 单测 | 某照片无 sidecar | `xmp_import` | 该张记 `skipped`，其余正常 | skipped=1 |
| TC-N7 | N7 | 前端/Rust | TS interface 已声明 | `npm run test:contract` + `cargo test --test hardening` | interface 键名与 Rust 快照一致 | 0 差异 |

## 3. 造数方法

- 临时目录 3 张真实 PNG，记录原图 SHA256（写回后必须不变——与 P1-6 同理）。
- 预置 sidecar 文件：按 DESIGN §2 的 XML 模板写入，含 `lr:hierarchicalSubject` 人工字段。
- 特殊字符标签：`["a<b", "c&d", "e\"f"]` 用于转义测试。
- 清理：临时目录 `Fixture::drop` 删除（含生成的 sidecar）；内存库随连接关闭。

## 4. 手工验证步骤

真机写回会在用户原图目录新增 `.xmp` 文件，按红线**不在真实库/真实原图上跑**。若需在隔离临时目录真机验证：

1. 用临时 profile 启动应用，添加临时目录中的测试图片。
2. 打开设置，确认 XMP 开关默认关闭。
3. 点开启 → 确认框 → 确认；再点取消一次验证不改状态。
4. 触发写回 → 确认，检查临时目录出现 `.xmp` 且原图 SHA256 不变。
5. 删除索引库重建 → 导入 sidecar → 标签恢复。

⚠️ 若无法隔离，真机项留用户执行，不得在真实照片目录生成 sidecar，不得编造。

## 5. 回归范围

| 模块 | 必测项 |
|---|---|
| P0-6 watcher | 新增 `.xmp` 不触发索引事件（T3.3） |
| `hardening.rs` 迁移链 | 扩到 v9，`integrity_check` ok |
| `contract.test.mjs` | 新增 3 个 interface 交叉校验 |
| 原图完整性 | 所有写回用例比对原图 SHA256 不变 |

## 6. 证据留存

- 单测输出贴入 `TASKS.md` 完成记录；原图 SHA256 前后比对值必须真实贴出。
- 真机项若执行，截图存 `C:\t\evidence\xmp-<日期>.png`（DPI-aware），并附 sidecar 文件内容与时间戳。
- 禁止编造：未执行的真机项保持 `- [ ]`。
