# TESTPLAN · 多维筛选查询与面板（P1-4）

> 上游：[`SPEC.md`](./SPEC.md) §7。验证命令见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P1-4 |
| 用例总数 | 13 |
| 自动化率 | 自动 12 / 手工 1（真机留用户） |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 10/11 x64 |
| 真实库 | `%APPDATA%\com.lumina.photo\lumina.db`（绝不写入） |
| 造数库 | 内存库 + 临时库 |
| 模型 | 不涉及 |

## 2. 用例表

| 用例 | 对应验收 | 类型 | 前置条件 | 步骤 | 期望结果 | 判定阈值 |
|---|---|---|---|---|---|---|
| TC-J1 | J1 | 单测 | 30 张/2 年 | year=2025 | 仅 2025 | 全部命中 |
| TC-J2 | J2 | 单测 | metadata 含 2 相机 | 年+相机+色桶 | 三条件全中 | 无漏误 |
| TC-J3 | J3 | 单测 | tagA/tagB/双标签 | tagIds=[A,B] | 12 张无重复 | 0 重复 |
| TC-J4a | J4 | 单测 | 30 张 | 每页 7 翻页 | 无重无漏 | 30/30 |
| TC-J4b | J4 | 单测 | 同 taken_at 5 张 | 分页 | 与 list_photos_page 顺序一致 | 序列一致 |
| TC-J5 | J5 | 单测 | 含去重隐藏项 | 空条件 vs list_photos_page | total/顺序一致 | 完全一致 |
| TC-J6 | J6 | 单测 | 相机/镜头/色桶/标签 | filter_options | 计数正确 | 全部一致 |
| TC-J7a | J7 | 单测 | 当天 00:00 与 23:59 | takenFrom=takenTo=当天 | 两张都返回 | 2/2 |
| TC-J7b | J7 | 单测 | from>to/非法日期 | normalize | Err | 拒绝 |
| TC-J7c | J7 | 前端测试 | filterLogic | 清空/chips | 恢复空条件 | 纯逻辑通过 |
| TC-J7d | J7 | 前端/Rust | interface | contract+hardening | 键名一致 | 0 差异 |
| TC-J7e | J7 | 真机 | 隔离环境 | 筛选→清空 | 恢复全量，DOM≤300 | 留用户 |

## 3. 造数方法

- `photos` 与 `metadata` 分开插入，相机字段只写 metadata。
- 日期覆盖本地无时区字符串与 RFC3339 两种现状，但筛选统一按前 10 字符比较。
- 标签通过 P1-2 core 或等价 SQL 建立。
- 清理：内存库/临时库随 fixture 释放。

## 4. 手工验证步骤

当前 `data_dir` 固定且无临时 profile 入口，不在真实库执行 GUI 写操作。实现后由用户在隔离环境执行 TC-J7e；若无法隔离，明确标注未执行，不以构建或后端测试替代首屏/DOM 证据。

## 5. 回归范围

| 模块 | 必测项 |
|---|---|
| P0-4 | 分页、虚拟网格、年份尺 |
| P1-6 | 可见性 SQL |
| 契约 | FilterInput/FilterOptions |
| 全量回归 | test-all.sh |

## 6. 证据留存

- 单测/纯逻辑/契约输出贴入 `TASKS.md`。
- 真机证据必须 DPI-aware 且来自真实操作。
- 禁止编造。
