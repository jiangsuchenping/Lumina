# TESTPLAN · 文件监听与自动增量索引

> 上游：[`SPEC.md`](./SPEC.md) §7 验收标准。本文件把"标准"落成"可执行的用例"。
> 验证命令统一见 [`../CONVENTIONS.md`](../CONVENTIONS.md) §8。

| 项 | 值 |
|---|---|
| 对应规范 | P0-6 |
| 用例总数 | 20（自动化 12 / 手工 8） |
| 最后更新 | 2026-12-09（真机 F3/F6/F7/F9 全过，F9 degraded 记偏差） |

---

## 1. 测试环境

| 项 | 值 |
|---|---|
| 操作系统 | Windows 11 x64（NTFS） |
| 测试根目录 | `C:\t\watchtest`（**不要**用真实照片目录，用例会删/改名文件） |
| 真实库 | 266 张照片，用于回归 |
| 兄弟目录用例 | `C:\t\Photos` 与 `C:\t\Photos2`（F5 专用，前缀相同） |
| 网络盘（F9） | `\\127.0.0.1\share` 或任一可用 UNC 路径；无环境时标注「未验证」 |

---

## 2. 用例表

### 2.1 自动化

| 用例 | 对应验收 | 前置 | 步骤 | 期望 |
|---|---|---|---|---|
| `normalize_create_file` | F2 | 构造 `EventKind::Create(CreateKind::File)` | `normalize` | `[(p, Upsert)]` |
| `normalize_rename_both` | F4 | `Modify(Name(RenameMode::Both))` + 2 个路径 | `normalize` | `[(from, Delete), (to, Upsert)]` |
| `normalize_rename_split` | F4 | 分别 `From` / `To` | `normalize` | `Delete` / `Upsert` |
| `normalize_access_dropped` | F2 | `Access(Any)` | `normalize` | `[]`（空） |
| `normalize_other_triggers_scan` | F2 | `EventKind::Other` | `normalize` | `[(root, ScanDir)]` |
| `debounce_coalesces_same_path` | F2 | 0ms 推 A(Upsert)，100ms 推 A(Delete) | `tick(800ms)` | 批次里只有 A，op = `Delete`（后到者赢） |
| `debounce_flushes_after_window` | F2 | 推 3 个不同路径 | `tick(799ms)` → `tick(801ms)` | 799ms 返回 None；801ms 返回 3 条 |
| `scandir_clears_batch` | F2 | 推 A(Upsert)、B(Upsert)、再推 dir(ScanDir) | `tick` | 批次只剩 `dir → ScanDir` |
| `mark_missing_respects_boundary` | F5 | `files` 有 `C:\t\Photos\a.jpg` 与 `C:\t\Photos2\b.jpg` | 对 `C:\t\Photos` 标缺失 | `a` 的 `is_missing=1`，**`b` 仍为 0** |
| `mark_missing_handles_wildcards` | F5 | 路径含 `_`：`C:\t\My_Photos\x.jpg` 与 `C:\t\MyXPhotos\y.jpg` | 对 `My_Photos` 标缺失 | 只有 `x` 被标；`y` 不受影响 |
| `watch_start_is_idempotent` | F8 | 已 `watch_start` | 再调 2 次 | `rootCount` 不变；`degraded` 不累积 |
| `watch_respects_face_privacy_switch` | F10 | `settings.face_enabled=false` 的库 | 拷入 1 张内容唯一的新图 → 等 flush | `jobs WHERE kind='face'` 为 **0**；embed/ocr 任务正常入队；失败清单无「人脸识别未启用」 |

**§2.1 执行结果（2026-12-03，V10）**：12 条全部通过，实际单测名与命令如下（用例名 → 代码里的单测名）：

| 用例 | 实际单测 | 结果 |
|---|---|---|
| `normalize_create_file` | `watcher::tests::create_file_is_upsert` | ✅ |
| `normalize_rename_both` | `watcher::tests::rename_both_splitted` | ✅ |
| `normalize_rename_split` | `watcher::tests::rename_from_to` | ✅ |
| `normalize_access_dropped` | `watcher::tests::access_is_dropped` | ✅ |
| `normalize_other_triggers_scan` | `watcher::tests::any_and_other_is_scan_dir` | ✅ |
| `debounce_coalesces_same_path` | `watcher::tests::debounce_sequence_merges_and_covers` | ✅ |
| `debounce_flushes_after_window` | `watcher::tests::debounce_sequence_merges_and_covers` | ✅ |
| `scandir_clears_batch` | `watcher::tests::debounce_scan_dir_clears_batch` | ✅ |
| `mark_missing_respects_boundary` | `scanner::tests::mark_missing_does_not_hit_sibling_dir` | ✅ |
| `mark_missing_handles_wildcards` | `scanner::tests::mark_missing_does_not_treat_like_wildcards` | ✅ |
| `watch_start_is_idempotent` | `commands::tests::watch_start_is_idempotent` | ✅ |
| `watch_respects_face_privacy_switch` | `watcher::tests::flush_enqueues_jobs_and_gates_face` | ✅ |

```
cargo test --lib -- watcher::tests                          → 27 passed; 0 failed
cargo test --lib -- scanner::tests::mark_missing            →  2 passed; 0 failed
cargo test --lib -- commands::tests::watch_start_is_idempotent → 1 passed; 0 failed
cargo test --lib                                            → 172 passed; 0 failed（0.87s）
```

> `debounce_coalesces_same_path` 与 `debounce_flushes_after_window` 由同一个单测覆盖（它同时断言「后到者覆盖前到者」与「799ms 不 flush / 800ms flush 3 条」）；`normalize_*` 系列另有 11 条补充用例（folder/unknown/data/metadata/remove/empty_paths 等），共 27 条 watcher 单测。

**P1-19 `watcher-f3-automation` 追加（2026-12-08）**：TC-F3（删除与放回）已用 `watch_e2e.rs::tc_f3_delete_and_restore` 在临时库 + 真实 OS 事件下自动化（连跑 3 轮稳定），不必再在用户真实目录做库内判定；真机只复核界面删/放回。该用例抓到 `scan_root_with_excludes` 的 is_missing 时序缺陷并已修复。详见 [`specs/watcher-f3-automation/`](../watcher-f3-automation/SPEC.md)。

**P1-21 `watcher-f6-automation` 追加（2026-12-08）**：TC-F6（目录离线与恢复）已用 `watch_e2e.rs::tc_f6_offline_then_recover` 自动化（目录改名模拟离线，29.5s 检测 degraded、30.2s 恢复补扫，60s 用例不进 L1 轻量组），真机只复核界面不卡死。恢复补扫同时回归 P1-19 的 is_missing 时序修复。详见 [`specs/watcher-f6-automation/`](../watcher-f6-automation/SPEC.md)。

### 2.2 手工（真机）

| 用例 | 对应验收 | 步骤 | 期望 / 阈值 |
|---|---|---|---|
| TC-F1 | F1 | 见 §4.1 | 拷贝完成后 **≤3s** 内 `photos` +1；`job_stats(embed).pending` 随后出现 |
| TC-F2 | F2 | 一次拷入 500 张（见 §4.2） | 日志里 `index_one` 调用 500 次（不是 500×N）；flush 批次数 ≤10；无重复索引同一文件 |
| TC-F3 | F3 | 删 1 张 → 查库 → 放回 → 再查 | 删除后 `is_missing=1` 且 `photos` 行仍在；放回后 `is_missing=0` |
| TC-F4 | F4 | `a.jpg` → `b.jpg`，记录改名前后 `photo_id` | `photos` 计数不变；`photo_id` **不变**；`embeddings` 行数不变 |
| TC-F6 | F6 | 见 §4.3（让目录不可访问） | 不 panic、不刷屏；恢复后自动补扫，`is_missing` 归零 |
| TC-F7 | F7 | 见 §4.4（拷 3000 张期间 CDP 计时） | `list_photos` 响应 **< 100ms**；`watch_status` < 10ms |
| TC-F8 | F8 | 连点 3 次「开启监听」 | 状态栏仍显示「监听中 · N 个目录」；任务管理器里线程数不增长 |
| TC-F9 | F9 | UNC 根下 `touch` 一个文件（改 mtime） | ≤90s 内被发现（`upserted ≥1` 或 `photos` +1）；`watch_status().degraded` 含该路径 |

**§2.2 执行状态（2026-12-09 更新）**：

| 用例 | 状态 | 证据 |
|---|---|---|
| TC-F1 | ✅ 已自动化实测 | `src-tauri/tests/watch_e2e.rs::tc_f1_new_file_indexed_within_3s`。3 轮稳定 256~382ms，photos +1，embed 入队，批次 `[(1,0,1)]` |
| TC-F2 | ✅ 已自动化实测 | 同上 `tc_f2_burst_500_files_coalesced`。500 张内容唯一 PNG，拷入 ~3.2s，flush 批次 **1 次**，files 表恰好 500 行、无重复；连跑 3 轮全过 |
| TC-F4 | ✅ 已自动化实测 | 同上 `tc_f4_rename_keeps_photo_id`。改名后 photo_id 不变、photos 计数不变、旧路径 `is_missing=1` |
| TC-F3 | ✅ 已自动化实测（P1-19） | 同上 `tc_f3_delete_and_restore`。删除后 `is_missing=1` 且 photos 行在、放回后 `is_missing=0`、photo_id 全程不变；连跑 3 轮稳定，批次 `[(1,0,1),(0,0,1),(1,0,1)]`。**抓到并修复 `scan_root_with_excludes` 的 is_missing 时序缺陷**（旧实现 walk 后 mark，把扫描到的文件全标缺失；已移到 walk 前）。真机界面复核已过（2026-12-09）：删后 1060ms 界面消失、放回 1056ms 恢复可见，证据 `C:\t\evidence\TC-F-group.txt` |
| TC-F8 | ✅ 自动化覆盖 | `commands::tests::watch_start_is_idempotent`（连点不累积） |
| TC-F6 | ✅ 已自动化实测（P1-21） | 同上 `watch_e2e.rs::tc_f6_offline_then_recover`。目录改名模拟离线：29.5s 内 degraded 含「目录离线」、无刷屏、photos 行不变；改回后 30.2s 内新增 ScanDir、`is_missing=0`、degraded 清空。恢复补扫同时回归 P1-19 的 is_missing 时序修复。用例 60s，**不进 L1 轻量组**。真机界面复核已过（2026-12-09）：离线 17.2s 检测 degraded、恢复 30.6s 界面不卡死、日志仅 +5 行无刷屏，证据 `C:\t\evidence\TC-F-group.txt` |
| TC-F7 / F9 | ✅ 已执行（真机 2026-12-09） | 证据 `C:\t\evidence\TC-F-group.txt`：F7 页面侧 `performance.now` 计时 20 轮 `list_photos` max=13ms、avg=9ms <100ms（拷贝仍在进行；node 侧首测 max=130ms 为测量进程自身阻塞污染的假值，作废）；F9 UNC 根（`\\127.0.0.1\temp`）唯一内容图 photos 465→466、detectMs=60,310ms ≤90s（=60s 轮询整周期）。**偏差**：手册期望 `watch_status().degraded` 含该 UNC 路径，实现只记「目录离线/建失败」（`watcher.rs` L724）、PollWatcher 正常轮询不入 degraded——判定与实现不符，已记偏差待裁决（不改代码） |

**自动化与手工的差异（重要，不得混淆）**：自动化版用 `start_watch` + **真实 OS 事件**（notify::RecommendedWatcher）+ 临时 SQLite 库 + 真实缩略图，跑完整 worker→flush 链路；data_dir 是临时目录，**不碰用户真实照片与真实库**。它验证的是后端入库语义，不验证 GUI 状态栏/前端事件订阅。

**F2 统计口径说明**：Windows notify 对批量创建不保证每文件一个独立 Upsert 事件（实测 `upserted` 在 0~500 间波动），目录级事件 normalize 成 `ScanDir` 走全扫兜底（DESIGN「宁可多扫」）。故断言改为「`upserted ≤500` 且 files 恰好 500 行」，而非硬钉 `upserted=500`。

**已知时序点（测试侧，非产品 bug）**：`start_watch` 返回后 worker 线程才异步建 OS watcher；测试须等 ~400ms 再写首文件，否则事件落在建 watch 前（F1 首轮即踩此坑，补等待后 3 轮稳定）。生产环境由启动对账兜底，用户无法在窗口建立前拷贝文件。

---

## 3. 造数方法

### 3.1 快速生成 500 张测试图

```bash
mkdir -p /c/t/watchtest/src
for i in $(seq 1 500); do
  cp /c/t/watchtest/base.jpg "/c/t/watchtest/src/img-$i.jpg"
done
```

`base.jpg` 用任意真实 JPEG（**不要**用 0 字节文件，那会走失败路径污染用例）。

⚠️ 500 份**完全相同**的文件会因 `content_hash` 相同而复用同一个 `photo_id`，导致 `photos` 只 +1。测 F2 时要的是"处理次数"，不受影响；但测 F1 的"计数 +1"必须用**不同内容**的图（每张加随机尾字节或用不同源图）。

### 3.2 兄弟目录（F5 用）

```bash
mkdir -p /c/t/Photos /c/t/Photos2
cp base.jpg /c/t/Photos/a.jpg
cp base.jpg /c/t/Photos2/b.jpg
```

两个目录都要先加入 `scan_roots` 并扫描过，才能验证"标缺失时不误伤"。

### 3.3 改名（F4 用）

```bash
mv /c/t/watchtest/src/a.jpg /c/t/watchtest/src/b.jpg
```

---

## 4. 手工验证步骤

### 4.1 TC-F1 单文件新增

1. 记录当前值：`sqlite3 "$D/lumina.db" "SELECT COUNT(*) FROM photos"`。
2. 启动应用，确认状态栏显示「监听中」。
3. 用 `cp` 拷 1 张**内容唯一**的图进测试根，同时开始计时。
4. 每 200ms 查一次 `SELECT COUNT(*) FROM photos`。
5. 判定：**≤3s** 内计数 +1。超时则查 `watch_status().lastEventAt` 与 `lastError`。

### 4.2 TC-F2 防抖合并

1. 清空测试根。
2. 一次性 `cp -r` 500 张进去（或用 `for` 循环连续拷贝）。
3. 观察后端日志（`[watch] flush: upserted=N`）。
4. 判定：`upserted` 累计 = 500；flush 次数 ≤10；无同一文件被处理两次。

### 4.3 TC-F6 目录离线

```bash
mv /c/t/watchtest /c/t/watchtest.offline
```

等 30 秒（离线探测周期），然后：

```bash
mv /c/t/watchtest.offline /c/t/watchtest
```

判定：

- 离线期间：日志无 panic，无每秒刷屏；`watch_status().degraded` 含该路径；
- 恢复后 ≤60s：自动触发 `ScanDir`，`is_missing` 归零。

### 4.4 TC-F7 监听期间 UI 响应

1. 启动应用，CDP 连上（`--remote-debugging-port=9222`）。
2. 开始拷 3000 张（后台跑，不要等）。
3. 拷贝期间在 CDP 里循环测：

```js
(async () => {
  const t = [];
  for (let i = 0; i < 20; i++) {
    const t0 = performance.now();
    await window.__TAURI__.core.invoke("list_photos", { limit: 200, offset: 0 });
    t.push(performance.now() - t0);
    await new Promise(r => setTimeout(r, 100));
  }
  return { max: Math.max(...t), avg: t.reduce((a,b)=>a+b)/t.length };
})();
```

4. 判定：`max < 100`。

### 4.5 TC-F9 轮询降级

1. 添加 UNC 根 `\\127.0.0.1\share`（需先共享一个目录）。
2. 确认 `watch_status().degraded` 含该路径（说明走了 PollWatcher）。
3. 在该目录下 `touch` 一个新文件。
4. 判定：≤90s 内 `photos` +1 或 `watch-progress` 有 `upserted ≥1`。

无 UNC 环境时：标注「未验证」并说明原因，**不得**写成"通过"。

---

## 5. 回归范围

| 模块 | 必测项 |
|---|---|
| 手动扫描 | 扫描按钮仍工作；`scan-progress` 正常；扫描期间 UI 不卡 |
| 搜索 | 搜「猫」2 张；监听处理期间搜索可用 |
| 人物相册 | 72 人脸计数不变；监听新增照片后若启用人脸，会入队而非同步阻塞 |
| 启动 | 首屏 <3 秒；`watch_start` 不阻塞窗口显示 |
| 缩略图 | **不会自触发**：观察 5 分钟内 `upserted` 不因缩略图生成而持续增长 |

---

## 6. 证据留存

| 类型 | 位置 | 命名 |
|---|---|---|
| 单测输出 | `TASKS.md`「完成记录」 | 原文 |
| flush 日志 | `C:\t\evidence\` | `2026-12-02-F2-flush.log`（全文） |
| 计时数据 | `TASKS.md` | CDP 返回的 `{max, avg}` |
| 改名前后 `photo_id` | `TASKS.md` | 两次 `SELECT id FROM photos WHERE ...` 输出 |
| 离线恢复日志 | `C:\t\evidence\` | `2026-12-02-F6-offline.log` |

**禁止**：
- 用同一张图复制 500 份来验证"`photos` +1"（`content_hash` 相同会去重，测的是别的东西）；
- 在真实照片目录上跑 F3/F4（会删/改名用户的文件）；
- 无 UNC 环境时把 F9 写成"通过"。
