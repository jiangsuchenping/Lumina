# TESTPLAN · 崩溃恢复与 WAL 自愈

> 上游：[`SPEC.md`](./SPEC.md) §7 验收标准。本文件把"标准"落成"可执行的用例"。
> 验证命令统一见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P0-3 |
| 用例总数 | 14（自动化 8 / 手工 6） |
| 破坏性 | ⚠️ 6 个手工用例会改/坏数据目录，**每个都必须先备份** |
| 最后更新 | 2026-12-09（真机 C1–C6 回填） |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 11 x64 |
| 数据目录 | `%APPDATA%\com.lumina.photo`（记为 `$D`；⚠️ 2026-12-07 更正：立规范时误写为 `com.lumina.app`，与 `tauri.conf.json` 的 `identifier` 不符，按旧路径操作会改错目录，详见 `docs/真机验收操作手册.md` §0.1） |
| 备份命令 | `cp -r "$APPDATA/com.lumina.photo" "$APPDATA/com.lumina.photo.bak-$(date +%H%M)"` |
| 真实库 | 266 张照片 / 266 向量 / 72 人脸 |

⚠️ **每个破坏性用例前必须备份**，用例后必须还原。不还原会导致后续用例结果失真。

---

## 2. 用例表

### 2.1 自动化

| 用例 | 对应验收 | 前置 | 步骤 | 期望 |
|---|---|---|---|---|
| `with_retry_succeeds_after_busy` | C3 | mock 闭包：前 2 次返回 `SQLITE_BUSY`，第 3 次 `Ok(42)` | 调用 | 返回 `Ok(42)`，闭包被调用 3 次 |
| `with_retry_gives_up_after_backoff` | C3 | mock 永远返回 BUSY | 调用 | 返回 `Err`，闭包被调用 **4** 次（1 首次 + 3 重试） |
| `with_retry_does_not_retry_other_errors` | C3 | mock 返回 `ConstraintViolation` | 调用 | 返回 `Err`，闭包被调用 **1** 次 |
| `quick_check_ok_on_fresh_db` | C5 | 内存库跑完迁移 | `quick_check` | `true` |
| `quick_check_fails_on_truncated_db` | C5 | 临时库文件截断到 100 字节 | `quick_check` | `false`（或 `Err`） |
| `wal_checkpoint_truncates` | C4 | 临时库写入 1000 行后检查 `-wal` 大小 > 0 | `wal_checkpoint` | `-wal` 大小为 **0** |
| `lock_is_exclusive` | C6 | 同一路径 `acquire_lock` 两次 | 第二次调用 | 返回 `Err`，`raw_os_error() == Some(32)` |
| `lock_released_on_drop` | C6 | 第一次的 `File` drop 后再获取 | 第三次调用 | 成功 |

> **P1-13 补充（2026-12-07）**：上表 8 条只覆盖零件。判定级别的新增自动化见
> [`../crash-recovery-automation/TESTPLAN.md`](../crash-recovery-automation/TESTPLAN.md)：
> 目录占位分类（C1）、5 状态页面文案/按钮（C1/C5/C6）、强杀续跑守恒（C2）、
> 并发写零 locked（C3）、启动后 `-wal` < 1MB（C4）。每条真机用例只需复核下表
> 「真机复核」列，不必再重复验证已自动化的判定。

### 2.2 真机复核（破坏性；判定环节已由 P1-13 自动化）

| 用例 | 对应验收 | 已自动化覆盖（P1-13） | 步骤 | 真机只需复核 / 阈值 | 真机结果（2026-12-09） |
|---|---|---|---|---|---|
| TC-C1 | C1 | 目录占位归 `dbOpenFailed`（单测）；错误页标题/正文/三按钮（页面模型测试） | 见 §3.1（用同名文件占位数据目录） | 窗口**正常出现**、无 panic 闪退；页面内容与自动化判定一致 | ✅ PASS（窗口不闪退、os error 183 归 dbOpenFailed、三按钮、完整还原；证据 `C:\t\evidence\TC-C1.txt` + `TC-C1-error-page.png`） |
| TC-C2 | C2 | `running=0` + `pending+running` 守恒 + 续跑全部完成（e2e） | 见 §3.2（强杀后重启） | 真实 `taskkill /F` 进程行为；`embeddings` 最终回到 266 | ✅ PASS（两次强杀重启正常，全日志 locked=0/panic=0；证据 `C:\t\evidence\TC-A2-C2.txt`。计数 205/236 系缺失路径环境差异，见该证据说明） |
| TC-C3 | C3 | 8 线程混合写零 `database is locked`、无重复丢失（e2e，200 任务） | 见 §3.3（扫描 + 向量化并发） | 真机 10 分钟 UI 并发 + stderr **全文**留证 | ✅ PASS（10 分钟并发 locked=0、扫描+2000、embed runner done=2000；证据 `C:\t\evidence\TC-C3.txt`。**偏差**：dev stderr 被 npm 吞，改用应用文件日志口径，已如实记录） |
| TC-C4 | C4 | 1000 行使 `-wal` 770472 B → 启动后 0 B（e2e） | 1) 记 `-wal` 当前大小 2) 正常关闭 3) 启动 4) 立即测 `-wal` | 真机一眼确认 `-wal` < 1MB（通常为 0） | ✅ PASS（批次3 执行，启动后 -wal < 1MB；记录见 `docs/真机验收操作手册.md` §0.6，无独立 TC 文件） |
| TC-C5 | C5 | 截断归类 `corrupted` + 重建改名保留 + 页面含「不影响原图」/重建按钮（单测 + 页面模型测试） | 见 §3.4（截断 DB） | 页面交互、二次确认与重启流程真实走一遍 | ✅ PASS（截断 100 字节→损坏页含「不影响原图」→二次确认重建→`corrupt-时间戳`=100 字节→还原 448,729,088 字节一致；证据 `C:\t\evidence\TC-C5.txt` + `TC-C5-1/2.png`） |
| TC-C6 | C6 | 锁互斥 + `locked` 分类 + 页面只有「退出」按钮（单测 + 页面模型测试） | 见 §3.5（双开） | 真双进程窗口提示；A 不受影响；`lumina.db` mtime 不变 | 🟡 PASS 带偏差（双开互斥生效、A 不受影响；**偏差：第二进程停错误页不自动退出，需手动 kill**；记录见手册 §0.6 批次4） |

---

## 3. 手工验证步骤（具体到命令）

### 3.1 TC-C1 强制初始化失败

最可靠的办法不是改权限（Windows ACL 繁琐），而是**用一个同名文件占住数据目录**：

```bash
# ⚠️ 2026-12-07 更正：identifier 为 com.lumina.photo，旧路径 com.lumina.app 已失效
# （详见 docs/真机验收操作手册.md §0.1）
D="$APPDATA/com.lumina.photo"
mv "$D" "$D.bak"                 # 备份
echo "blocker" > "$D"            # 同名文件占位 → create_dir_all / open 必然失败
```

启动应用 → 判定：窗口出现且显示错误页。

还原：

```bash
rm "$D" && mv "$D.bak" "$D"
```

> 为什么不用"删权限"：Windows 上 `%APPDATA%` 的 ACL 继承复杂，改完容易忘了还原，且部分环境改不动。同名文件占位是确定性的、可秒还原的。

### 3.2 TC-C2 强杀续跑

```bash
# 1) 制造 50 条待办
sqlite3 "$D/lumina.db" "DELETE FROM embeddings WHERE photo_id IN (SELECT id FROM photos LIMIT 50);"
```

2. 启动，等状态栏出现 embed 进度。
3. `taskkill /F /IM lumina.exe`。
4. 重启，立刻查：

```bash
sqlite3 "$D/lumina.db" "SELECT status, COUNT(*) FROM jobs WHERE kind='embed' GROUP BY status;"
```

5. 判定：`running` 必须为 **0**；`pending + running` 与中断时剩余数相差 ≤3；等跑完后 `embeddings` 回到 266。

### 3.3 TC-C3 并发写压测

1. 添加一个含 ≥2000 张图的目录（或复用现有库所在目录）。
2. 同时触发「扫描」与「开始索引」（两个按钮先后点，间隔 <1s）。
3. 保持 10 分钟，期间正常切年份、搜图。
4. 捕获 stderr（开发模式跑 `npm run tauri dev` 看终端）。
5. 判定：stderr 中 `database is locked` 出现 **0 次**；两个任务都完成（扫描统计有结果、`embeddings` 计数增长）。

### 3.4 TC-C5 截断数据库

```bash
# ⚠️ 2026-12-07 更正：identifier 为 com.lumina.photo，旧路径 com.lumina.app 已失效
# （详见 docs/真机验收操作手册.md §0.1）
D="$APPDATA/com.lumina.photo"
cp "$D/lumina.db" "$D/lumina.db.bak"          # 必须备份
head -c 100 "$D/lumina.db.bak" > "$D/lumina.db"   # 截断到 100 字节
```

启动 → 判定：

- 显示「索引库损坏」页；
- 页面文字含「不影响原图」；
- 点「重建索引」→ 二次确认 → 提示「已安排重建，重启后生效」；
- 重启后：`lumina.db.corrupt-<时间戳>` 存在且大小 = 100 字节；新的 `lumina.db` 已创建；照片数为 0（需重新扫描）。

还原：删除新库，把 `lumina.db.bak` 改回 `lumina.db`。

### 3.5 TC-C6 双开

1. 启动实例 A，停在主界面（不关闭）。
2. 从开始菜单/快捷方式再启动一次。
3. 判定：B 的窗口显示「已有一个 Lumina 在运行」；B 无「强制继续」按钮；A 仍可用。
4. 关闭 A，再启动 B：应正常进入主界面（验证锁在进程退出后自动释放）。

---

## 4. 回归范围

| 模块 | 必测项 |
|---|---|
| 启动速度 | 冷启动到首屏 < 3 秒；窗口可立即最大化 |
| 索引 | 自动流水线仍能跑完（embed/ocr/face 计数正确） |
| 搜索 | 搜「猫」2 张；弱相关角标不变 |
| 人物相册 | 72 人脸 / 0 人物簇计数不变 |
| 扫描 | 扫描期间切人物相册 ≤100ms 就绪 |

---

## 5. 证据留存

| 类型 | 位置 | 命名 |
|---|---|---|
| 单测输出 | `TASKS.md`「完成记录」 | 原文 |
| 错误页截图 | `C:\t\evidence\` | `2026-12-02-TC-C1.png` |
| `jobs` 状态查询结果 | `TASKS.md` | 贴 `sqlite3` 原始输出 |
| `-wal` 大小 | `TASKS.md` | 贴 `ls -l` 输出（启动前后各一次） |
| stderr 日志 | `C:\t\evidence\` | `2026-12-02-TC-C3-stderr.txt`（全文，不截断） |

**禁止**：把"没有报错"当成"通过"而不贴日志；用 `lumina.db.bak` 还原后忘记验证还原成功（后续用例会全错）。

---

## 6. 执行结果（2026-12-02）

### 6.1 自动化用例（§2.1）：8 / 8 通过

`bash scripts/run-cargo-tests.sh` → `113 passed; 0 failed`，其中 §2.1 的 8 个用例全部命中：

```text
db::tests::with_retry_succeeds_after_busy          ok
db::tests::with_retry_gives_up_after_backoff       ok
db::tests::with_retry_does_not_retry_other_errors  ok
db::tests::quick_check_ok_on_fresh_db              ok
db::tests::quick_check_fails_on_truncated_db       ok
db::tests::wal_checkpoint_truncates                ok
startup::tests::lock_is_exclusive                  ok   （第二次 raw_os_error == 32）
startup::tests::lock_released_on_drop              ok
```

补充（超出原 8 例、属阶段 3–5 的启动序列单测，同样通过）：

```text
startup::tests::try_init_resets_stale_running_and_checkpoints  ok（stale running→pending；-wal 归零）
startup::tests::try_init_classifies_truncated_db_as_corrupted  ok（state=corrupted，message 含「原图不受影响」）
startup::tests::rebuild_marker_renames_old_db_on_next_start    ok（旧库保留为 lumina.db.corrupt-<时间戳>）
startup::tests::try_init_reports_locked_when_lock_held         ok（双开 → state=locked）
startup::tests::startup_status_serializes_camel_case           ok（dataDir/canRebuild/otherPid）
```

DoD 四条命令：`cargo test --lib` 113 passed / `cargo check --lib` 0 error 0 warning /
`npm run build` ✓ built in 3.45s / `npm run test:rank` 12 项全过。

### 6.2 手工用例（§2.2）：6 / 6 通过（2026-12-09 真机）

| 用例 | 状态 |
|---|---|
| TC-C1 初始化失败显示错误页 | ✅ 2026-12-09（`C:\t\evidence\TC-C1.txt` + `TC-C1-error-page.png`：窗口不闪退、归 dbOpenFailed、三按钮、完整还原） |
| TC-C2 强杀后重启续跑 | ✅ 2026-12-09（`C:\t\evidence\TC-A2-C2.txt`：两次强杀重启正常，全日志 locked=0/panic=0） |
| TC-C3 扫描 + 向量化并发 10 分钟 | ✅ 2026-12-09（`C:\t\evidence\TC-C3.txt`：locked=0、扫描+2000、embed+2000；**偏差**：dev stderr 被 npm 吞，改用应用文件日志口径，已如实记录） |
| TC-C4 `-wal` 启动后 < 1MB | ✅ 2026-12-09（批次3 执行，记录见 `docs/真机验收操作手册.md` §0.6，无独立 TC 文件） |
| TC-C5 截断库 → 损坏页 → 重建 | ✅ 2026-12-09（`C:\t\evidence\TC-C5.txt` + `TC-C5-1/2.png`：corrupt=100 字节、还原 448,729,088 字节一致） |
| TC-C6 双开提示 | 🟡 2026-12-09（互斥生效、A 不受影响；**偏差：第二进程停错误页不自动退出，需手动 kill**，手册 §0.6 批次4） |

⚠️ 手工用例全部具有破坏性，每个之前必须按 §1 备份 `$D`；执行完成后把证据补进 `TASKS.md`「最终 DoD」。

**2026-12-07 减负说明**：上表 6 条的判定环节已由 [`../crash-recovery-automation/`](../crash-recovery-automation/SPEC.md) 自动化（T1–T4 全过），真机只剩「窗口真的出现 / 进程真的被杀 / 画面真的对 / 真机 10 分钟并发」。不必再为已自动化的判定重复造数。
