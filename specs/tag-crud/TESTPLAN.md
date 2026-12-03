# TESTPLAN · 标签增删改与照片打标（P1-2）

> 上游：[`SPEC.md`](./SPEC.md) §7。验证命令见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P1-2 |
| 用例总数 | 12 |
| 自动化率 | 自动 12 / 手工 0 |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 10/11 x64 |
| 真实库 | `%APPDATA%\com.lumina.photo\lumina.db`（绝不写入） |
| 造数库 | 内存库 v6，5 张照片 |
| 模型 | 不涉及 |

## 2. 用例表

| 用例 | 对应验收 | 类型 | 前置条件 | 步骤 | 期望结果 | 判定阈值 |
|---|---|---|---|---|---|---|
| TC-H1 | H1 | 单测 | 空标签表 | create→list→tags_for_photo | kind=manual、字段齐全 | 往返一致 |
| TC-H2a | H2 | 单测 | 已有“海边” | create 空白名 | Err，不入库 | 0 新增 |
| TC-H2b | H2 | 单测 | 同上 | create“ 海边 ” | Err 重名 | 0 新增 |
| TC-H3 | H3 | 单测 | 5 照片 | tag_photos 两次 | changed=5→0 | 5 行 |
| TC-H4a | H4 | 单测 | auto 关联 | auto 再打标 | source 仍 auto | 不覆盖 |
| TC-H4b | H4 | 单测 | auto 关联 | manual 打标 | source 升 manual | 1 行 |
| TC-H5a | H5 | 单测 | 5 关联 | rename | ID/关联不变 | 5/5 |
| TC-H5b | H5 | 单测 | 5 关联 | delete confirm=false | Err，数据不变 | 0 变化 |
| TC-H5c | H5 | 单测 | 5 关联 | delete confirm=true | removedRelations=5，照片保留 | 5 关联 |
| TC-H6a | H6 | 单测 | manual+auto 关联 | untag confirm=false | Err，数据不变 | 0 变化 |
| TC-H6b | H6 | 单测 | 同上 | untag source=manual confirm=true | 只删 manual | changed 正确 |
| TC-H7 | H7 | 前端/Rust | interface 已声明 | contract + hardening | 键名一致 | 0 差异 |

## 3. 造数方法

- 通过真实 core 创建标签与关联，不直接 SQL 绕过来源逻辑。
- 5 张照片使用唯一 content_hash。
- 清理：内存库随连接关闭。

## 4. 手工验证步骤

本模块无 UI。P1-4 标签面板落地后，真机补“创建→打标→筛选→取消删除→确认删除”，归 P1-4 TESTPLAN。

## 5. 回归范围

| 模块 | 必测项 |
|---|---|
| P1-1 迁移 | v6 schema 不变 |
| 契约测试 | 新结构 + 既有结构 |
| 原图安全 | 本模块无文件 API |
| 全量回归 | `test-all.sh` |

## 6. 证据留存

- 单测/契约输出贴入 `TASKS.md`。
- 确认门槛必须保留真实零副作用断言。
- 禁止编造。
