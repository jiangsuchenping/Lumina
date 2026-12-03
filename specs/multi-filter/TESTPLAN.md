# TESTPLAN · 多维筛选查询与面板（P1-4）

> 上游：[`SPEC.md`](./SPEC.md) §7 验收标准。本文件把「标准」落成「可执行的用例」。
> 验证命令统一见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P1-4 |
| 用例总数 | 10 |
| 自动化率 | 自动 9 / 手工 1（J6 真机） |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 10/11 x64 |
| 真实库 | `%APPDATA%\com.lumina.photo\lumina.db`（**本模块只读**） |
| 造数库 | 内存库（SQL 单测）+ 临时库（真机 J6） |
| 模型 | 不涉及 |

## 2. 用例表

| 用例 | 对应验收 | 类型 | 前置条件 | 步骤 | 期望结果 | 判定阈值 |
|---|---|---|---|---|---|---|
| TC-J1 | J1 | 单测 | 30 张（2 年） | `filter_photos(year=2025)` | 仅返回 2025 年照片 | 年份全部 = 2025 |
| TC-J2 | J2 | 单测 | 30 张（2 相机 × 3 色桶） | 年+相机+色桶三条件 | 三者同时满足 | 每条记录 3 条件全中 |
| TC-J3 | J3 | 单测 | 5 张打 tagA、5 张 tagB、2 张双标签 | `tagIds=[tagA,tagB]` | 返回 12 张（双标签不重复） | 无重复 id |
| TC-J4a | J4 | 单测 | 30 张 | 每页 7 条翻 5 页 | 无重无漏 | 30/30 唯一 |
| TC-J4b | J4 | 单测 | 同 taken_at 的 5 张 | 分页翻页 | 与 `list_photos_page` 顺序一致 | id 序列相同 |
| TC-J5 | J5 | 单测 | 30 张 | 空条件 `filter_photos()` vs `list_photos_page()` | total 与顺序完全一致 | 30/30 一致 |
| TC-J6a | J6 | 前端测试 | TS interface 已声明 | `npm run test:contract` | interface 键名与 Rust 快照一致 | 0 差异 |
| TC-J6b | J6 | Rust 集成 | 同上 | `cargo test --test hardening` | serde 快照通过 | 0 差异 |
| TC-J6c | J6 | 真机 | 临时库 + 面板 | 选条件 → 看结果 → 点清空 | 命中数正确；清空恢复全量；DOM ≤ 300 | 与单测一致 |
| TC-J7 | J2 | 单测 | 30 张 | 加 takenFrom/takenTo 日期范围 | 仅范围内照片 | 边界含端点 |

## 3. 造数方法

- 30 张照片：内存库 `INSERT INTO photos`，手动设置 `taken_at`（2 年 × 2 相机 × 3 色桶组合）、`camera_make/model`、`color_bucket`。
- 标签：`INSERT INTO tags` + `photo_tags` 关联（tagA/tagB 各 5 张，2 张双标签）。
- 真机临时库：造 50 张带完整元数据的照片（不加载模型，缩略图走占位）。
- 清理：内存库随连接关闭；临时库 `Fixture::drop` 删除。

## 4. 手工验证步骤

1. 启动应用（连临时造数库，不碰真实库——用 `start_watch`-style 注入或临时 profile；若无法隔离则本项留用户）。
2. 打开筛选面板，依次选：年份 2025、相机 Sony、色桶 blue、标签「海边」。
3. 记录命中数，与 `filter_photos` 单测期望对比。
4. 点「清空」，确认恢复全量年份尺与网格。
5. 断言 `document.querySelectorAll('.card').length <= 300`（用抓窗 + JS 注入，或说明 CDP 不可用时的替代判据）。

⚠️ 若 CDP 9222 仍不可达，TC-J6c 的 DOM 断言改为「用 `npm run build` + 虚拟网格既有单测保证」，如实标注未做真机 DOM 计数，不得编造。

## 5. 回归范围

| 模块 | 必测项 |
|---|---|
| P0-4 虚拟网格 / 年份尺 | 筛选态切换后不白屏、DOM 数量不变 |
| `list_photos_page` | 空筛选等价（J5） |
| `contract.test.mjs` | 既有 2 项 + 本模块新增 |
| `npm run build` | vue-tsc 通过 |

## 6. 证据留存

- 单测/契约输出贴入 `TASKS.md` 完成记录。
- 真机 J6c：如能做，存 DPI-aware 抓图到 `C:\t\evidence\filter-<日期>.png`；CDP 不可用时如实标注。
- 禁止编造：未执行的真机项保持 `- [ ]`。
