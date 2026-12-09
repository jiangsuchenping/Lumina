# TASKS · 任务队列真机用例自动化（P1-16）

| 项 | 值 |
|---|---|
| 对应规范 | P1-16 |
| 当前进度 | **12 / 12** |
| 迁移编号占用 | 无 |
| 前置 | P0-1 队列、P1-13/14/15 自动化设施 |
| 验收编号 | Y1–Y5，见 [`TESTPLAN.md`](./TESTPLAN.md) |

> 勾选规则：完成一项就勾一项并写「验证：」证据（CONVENTIONS §9 硬要求）。
> 证据必须与 `- [x]` **同一行**，写在缩进子项里校验器不认。

---

## 阶段 1 · Y1 A1 幂等

- [x] **Y1.1** `commands.rs` 抽 `do_enqueue_jobs` 内部函数，命令改薄调用；加幂等单测 —— **验证：** `cargo test --lib enqueue_jobs_command_is_idempotent`：1 passed（`test result: ok. 1 passed; 0 failed`）；全量 `cargo test --lib` 271 passed
- [x] **Y1.2** 上游 TESTPLAN A1-ui 步骤改为当前真实入口（无「开始索引」按钮）—— **验证：** `grep -n 'runQueueKind' specs/task-queue-and-resume/TESTPLAN.md` → 第 54 / 123 行均为 `runQueueKind('embed')` 且注明「当前 UI 无「开始索引」按钮」

## 阶段 2 · Y2 A4 取消

- [x] **Y2.1** 新增 `src-tauri/tests/queue_e2e.rs` 与内存库造数辅助 —— **验证：** `cargo test --test queue_e2e`：2 passed / 0 failed
- [x] **Y2.2** A4 e2e：200 pending 取消后计数守恒、幂等、不被 enqueue 复活 —— **验证：** `--nocapture` 实录 `[P1-16-A4] cancelled=200 pending=0 running=1 done=2 total=203` 与 `[P1-16-A4] after_explicit_enqueue pending=1 cancelled=1 preserved`

## 阶段 3 · Y3/Y4 A2/A3 补强

- [x] **Y3.1** `crash_recovery_e2e.rs` 的 A2 用例补「done 不回退」断言 —— **验证：** `--nocapture` 实录 `[P1-13-KILL] done_before=2 done_after=2 running_after_restart=0 pending+running=48 settled=48`，1 passed
- [x] **Y4.1** `failure_e2e.rs` 补 A3 口径：failed 不被 runner 复活、显式 enqueue 可补队 —— **验证：** `--nocapture` 实录 `[P1-16-A3] status=failed attempts=3 runner_claim=none requeued_pending=1`，断言原 failed 行不被改写且仍在失败清单
- [x] **Y4.2** 随机字节 `.jpg` 变体，按真实错误串归类断言 —— **验证：** `--nocapture` 实录 `[P1-16-A3-JPG] kind=unknown msg=解码失败 …: The image format could not be determined`，归类按真实串为 `unknown`（未硬凑 decode）

## 阶段 4 · Y5 回填与收口

- [x] **Y5.1** `scripts/test-all.sh` L2 组纳入 crash/pagination/failure/queue 四个 Rust e2e —— **验证：** `grep -n 'crash_recovery_e2e\|pagination_scale_e2e\|failure_e2e\|queue_e2e' scripts/test-all.sh` → 第 90–91 行；实跑四个二进制 3+6+2+2=13 passed
- [x] **Y5.2** 上游 TESTPLAN §2.2 标注自动化覆盖与 A3 口径澄清 —— **验证：** `specs/task-queue-and-resume/TESTPLAN.md` §2.2 新增「已自动化覆盖（P1-16）」列 5 行，表后 A3 口径段写明「attempts 上限 ≠ 阻止显式补队」
- [x] **Y5.3** 四条 DoD + `check-specs` + `bash scripts/test-all.sh` 全绿 —— **验证：** `cargo test --lib` 271 passed、`cargo check --lib` 0 error / 0 源码 warning、`npm run build` 73 modules / built in 4.11s、12 个 node 脚本全 OK、`node scripts/check-specs.mjs` 23 目录 0 警告；`scripts/test-all.sh --no-e2e` 合并运行被沙箱中断（见下），逐组复跑全绿：lib 271 / hardening 16 / startup 2 / perf 1 / 轻量 e2e 13 / node 12 / check-specs / doctor 均通过
- [x] **Y5.4** `specs/README.md`、`STATUS.md`、日志与长期记忆回填 —— **验证：** 两文件均登记 P1-16 收口行；`.workbuddy-ai/memory/2026-12-07.md` 追加当日记录，`MEMORY.md` 追加踩坑结论
- [x] **Y5.5** 构建 release 并重打包 `release/Lumina-0.1.0-win-x64.zip` —— **验证：** `npm run tauri build` `Finished \`release\` profile in 2m 02s`，`lumina.exe` 27,302,912 B @11:43；zip **9,852,487 B** @11:43:35，枚举确认仅一条 `entry=lumina.exe size=27302912`（根目录）

---

## 完成记录

**2026-12-07 · P1-16 收口（Y1–Y5 全过）**

- **Y1**：`commands.rs` 新增 `do_enqueue_jobs(&AppState, JobKind) -> Result<Value, String>`，命令体改薄调用；单测连续两次调用得 `inserted=1/backlog=1` → `inserted=0/backlog=1`。上游 TESTPLAN A1-ui 与 §4 TC-A5 的「开始索引」按钮已改为 `runQueueKind('embed')`。
- **Y2**：新增 `src-tauri/tests/queue_e2e.rs`，200 pending + 1 running + 2 done → 取消后 `cancelled=200 pending=0 running=1 done=2 total=203`；再次取消 0；显式 enqueue 只新建 pending，原 cancelled 行保留。
- **Y3**：强杀续跑用例在中断前先 settle 2 条 done，重启后 `done_after=2` 不回退，剩余 `pending+running=48`，续跑 48 条后最终 done=50、failed=0。
- **Y4**：A3 澄清为「runner 的 attempts 上限」——三次失败后 `status='failed' attempts=3`、`claim_next` 返回 None；显式 `enqueue_missing` 新建 1 条 pending 且原 failed 行不变。随机字节 `.jpg` 因无已知魔数，`load_image_guess` 真实错误串为「解码失败 …: The image format could not be determined」，`classify` 归 `unknown`。
- **Y5**：四个轻量 e2e 纳入 `scripts/test-all.sh`；DoD 全绿；上游 TESTPLAN 标注自动化覆盖并澄清 A3 口径。

**实测汇总**：`cargo test --lib` 271 passed / 0 failed；`cargo check --lib` 0 error / 0 源码 warning；四个 e2e 二进制 3+6+2+2=13 passed；`npm run build` 73 modules / 218.15 kB / built in 4.11s；12 个 node 测试脚本全 OK；`node scripts/check-specs.mjs` 23 目录 0 警告。`scripts/test-all.sh --no-e2e` 合并运行时被沙箱 SIGTERM 中断（部分日志已确认 lib 271 / hardening 16），余下组逐条命令复跑均通过：startup_e2e 2、perf_e2e 1、doctor.sh「开发环境就绪，可以开工」。首次不带 cargo PATH 运行时 6 个 Rust 组报 `cargo: command not found`，属沙箱环境而非代码问题，导出 PATH 后全部通过。

**2026-12-09 · A 组真机复核（全过，A5 环境偏差已裁决接受）**：A1 不适用（embed 入口已改自动管线无按钮，幂等由 Y1 自动化覆盖）；A2 mid-run 强杀续跑 PASS（杀时 pending=90+running=1，重启恢复且 sum=1608=total 守恒零丢失，证据 `C:\t\evidence\TC-A2-C2.txt`）；A3 日志恰 3 次解码失败（2026-12-09 15:48:23.025/.036/.049，证据 `C:\t\evidence\a3.mjs` + 应用日志 `lumina-2026-12-09.log`）；A4 取消计时 PASS（证据 `C:\t\evidence\a4-cancel.mjs`）；A5 RSS 884MB 超 <300MB，**偏差，用户裁决接受为环境偏差**（记录见 `docs/真机验收操作手册.md` §0.6 批次3）。上游与本规范 `SPEC.md` 状态同日翻「已验收」。
