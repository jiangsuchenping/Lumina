# DESIGN · 文件监听 F6 真机用例自动化（P1-21）

## 1. 复用框架

`watch_e2e.rs::Fixture`：ULID 临时根 `root`，内含 `src/`（监听根）、`data/`（临时库）、`thumbs/`；`handle.degraded()` 返回降级路径列表；`wait_for(timeout, pred)` 轮询；`event_batches()` 返回所有 watch-progress 批次。

## 2. 离线模拟与判定

```rust
let offline = fx.watch_root.with_extension("offline");
std::fs::rename(&fx.watch_root, &offline).unwrap();
let ok = fx.wait_for(Duration::from_secs(40), |f| {
    f.handle.as_ref().unwrap().degraded().iter().any(|p| p.contains("src"))
});
assert!(ok, "F6 离线 40s 内 degraded 应含该路径");
```

- 判定用 `degraded()` 状态而非事件数（离线是 30s 维护周期触发，不是 notify 事件）。
- 无 panic：测试进程活着即证；若 worker panic，`flush` 有 `catch_unwind` 包着，不会拖垮进程，但 degraded 不会更新 → 超时失败。
- 无刷屏：离线期间事件批次数 < 20（宽松上界，只挡"每秒刷屏"）。

## 3. 恢复判定

```rust
std::fs::rename(&offline, &fx.watch_root).unwrap();
let ok = fx.wait_for(Duration::from_secs(60), |f| {
    let scans = f.event_batches().iter().filter(|(_,_,s)| *s > 0).count();
    let missing = /* query files.is_missing */;
    scans >= 1 && missing == 0
});
assert!(ok, "F6 恢复 60s 内应自动 ScanDir 且 is_missing 归零");
```

恢复路径：watcher 30s 维护周期发现目录存在 → `try_watch` 重建 → 推 `ScanDir` → `flush` 调 `scan_root_with_excludes` → walk 中 `index_one` 重置 `is_missing=0`（**依赖 P1-19 的时序修复**）。

## 4. 与原真机用例的对应

| 原真机步骤 | 自动化实现 | 真机只复核 |
|---|---|---|
| `mv watchtest watchtest.offline` | `std::fs::rename` | 用户真的改名目录、界面不卡死 |
| 等 30s 看 degraded | `wait_for(40s)` 查 `handle.degraded()` | 无需（后端状态判定） |
| `mv` 回来 | `std::fs::rename` 改回 | 用户恢复目录 |
| 等 ≤60s 自动补扫 | `wait_for(60s)` 查 `scans>=1 && is_missing=0` | 无需 |

## 5. 边界

- `Fixture::drop` 删 `root` 整树，即使测试中途失败留下 `.offline` 也能清理。
- 离线期间照片行的 `is_missing` 保持 0（watcher 只 drop watcher，不改库）；恢复 ScanDir 后仍 0——若 P1-19 的修复回退，这里会失败。
- 用例单独跑，不进 `test-all.sh` L1 组（60–90s 太长）。
