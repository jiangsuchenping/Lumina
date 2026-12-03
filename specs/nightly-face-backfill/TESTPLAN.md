# TESTPLAN · 人脸聚类夜间补漏（P1-5）

> 上游：[`SPEC.md`](./SPEC.md) §7。验证命令见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P1-5 |
| 用例总数 | 12 |
| 自动化率 | 自动 12 / 手工 0 |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 10/11 x64 |
| 真实库 | `%APPDATA%\com.lumina.photo\lumina.db`（绝不写入） |
| 造数库 | 内存库 + 临时 SQLite 库 |
| 模型 | 不加载；固定 f32 向量 |

## 2. 用例表

| 用例 | 对应验收 | 类型 | 前置条件 | 步骤 | 期望结果 | 判定阈值 |
|---|---|---|---|---|---|---|
| TC-K1a | K1 | 单测 | 3 照片：候选/已分配/低质 | 入队 | 仅候选照片 1 条任务 | 1 条 |
| TC-K1b | K1 | 单测 | 同照片 4 张候选脸 | 连续入队两次 | 仅 1 条活跃任务 | 无重复 |
| TC-K1c | K1 | 单测 | 普通 face 与补漏任务均 pending | 依次 claim | 普通任务先执行 | priority 5 先于 1 |
| TC-K2a | K2 | 单测 | 余弦 0.72 | 补漏 | 写 auto 归属 | 1 条 |
| TC-K2b | K2 | 单测 | 余弦 0.30 | 补漏 | 保持未分配 | 0 条 |
| TC-K3a | K3 | 单测 | face 已有 user 归属 | 补漏 | 不改归属 | 0 变化 |
| TC-K3b | K3 | 单测 | 唯一簇 is_locked=1 | 补漏 | 不向锁定簇挂接 | 0 变化 |
| TC-K4 | K4 | 单测 | 单照片 100 脸，barrier 控制 | 处理中取消→再次运行 | ≤2s 停止；cursor 回 pending；续跑无遗漏 | 100 脸恰好处理一次 |
| TC-K5 | K5 | 压测 | 500 照片 × 4 脸 | 全量补漏 | 未分配数下降；每脸最多一条归属 | 无重复 |
| TC-K6a | K6 | 前端测试 | TS interface 已声明 | `npm run test:contract` | 含 faceBackfill | 0 差异 |
| TC-K6b | K6 | Rust 集成 | 同上 | `cargo test --test hardening` | serde 快照一致 | 0 差异 |

## 3. 造数方法

- 直接按真实 schema 插入 `faces` / `persons` / `face_person`；向量用 `vector_store::vector_to_blob`。
- 一张照片多脸用例用于验证 `(kind,photo_id)` 唯一键；禁止造 4 条同 photo 的活跃任务。
- 压测 500 照片、2000 脸、50 个非锁定簇心。
- 清理：内存库随连接关闭；临时库 fixture 删除。

## 4. 手工验证步骤

当前应用 `data_dir` 固定且无临时 profile 入口，GUI 真机用例不在真实库执行。实现后由用户在隔离环境走查“开始补漏→取消→再次开始→检查命名簇未变”；未执行则保持留用户状态。

## 5. 回归范围

| 模块 | 必测项 |
|---|---|
| P0-1 队列 | claim 唯一性、priority DESC、取消语义 |
| P0-2 失败清单 | faceBackfill 计数与 total |
| `face_cluster.rs` | 既有增量 DBSCAN 测试 |
| 契约测试 | 新结构 + FailureCounts |

## 6. 证据留存

- 单测/压测输出贴入 `TASKS.md`。
- 取消耗时必须来自真实计时。
- 禁止编造；未执行真机项明确标注留用户。
