# TASKS · 在线升级

| 项 | 值 |
|---|---|
| 对应规范 | P2-2 |
| 当前进度 | **18 / 18** |
| 迁移编号占用 | 无 |
| 前置 | 无（复用 GitHub Releases） |
| 验收编号 | T1–T7，见 [`TESTPLAN.md`](./TESTPLAN.md) |

> 勾选规则：完成一项就勾一项并写「验证：」证据（CONVENTIONS §9 硬要求）。
> 证据必须与 `- [x]` **同一行**，写在缩进子项里校验器不认。

---

## 阶段 1 · 插件与签名接入

- [x] **U1.1** `src-tauri/Cargo.toml` 加 `tauri-plugin-updater = "2"` / `tauri-plugin-process = "2"`，`package.json` 加 `@tauri-apps/plugin-updater` / `@tauri-apps/plugin-process`，`lib.rs` 注册两个插件 —— **验证：** `npm install` added 2 packages（updater ^2.14.1 / process ^2.4.0）；`lib.rs` 加 `.plugin(tauri_plugin_updater::Builder::new().build())` 与 `.plugin(tauri_plugin_process::init())`；`cargo check --lib` → `Finished dev profile in 0.99s`
- [x] **U1.2** `capabilities/default.json` 授予 `updater:default` 与重启权限 —— **验证：** 首次写 `process:allow-relaunch` 被 tauri-build 拒绝（`Permission process:allow-relaunch not found`，合法集只有 `process:default/allow-exit/allow-restart`），改 `process:allow-restart` 后编译通过（踩坑已写进 DESIGN §2）
- [x] **U1.3** 生成 Ed25519 签名密钥对并把公钥写进配置 —— **验证：** `tauri signer generate -w C:/Users/chenp/.tauri/lumina.key -p ""` 生成私钥 348 B / 公钥 152 B；`plugins.updater.pubkey` 与 `.pub` 内容逐字比对 `True`（首版手抄错 1 字符，脚本比对发现后修正）
- [x] **U1.4** `tauri.conf.json`：`bundle.active=true` / `targets=["nsis"]` / `createUpdaterArtifacts=true` / `endpoints` 指向 `releases/latest/download/latest.json` / `windows.installMode="passive"` —— **验证：** 带 `TAURI_SIGNING_PRIVATE_KEY` 构建产出 `bundle/nsis/Lumina_0.1.0_x64-setup.exe`（7.42 MiB）+ 同名 `.sig`（436 B），日志含 `Finished 1 updater signature at: ...sig`

## 阶段 2 · 前端入口与纯逻辑

- [x] **U2.1** `src/updateLogic.ts`：`isNewer` / `formatBytes` / `progressText` / `updateTitle` / `upToDateText` / `friendlyUpdateError` / `accumulateChunk` + `UpdateInfo`/`UpdateStage` 类型 —— **验证：** 7 个纯函数落地，无 Tauri 依赖（node 可直接 import）
- [x] **U2.2** `tests/updateLogic.test.mjs` + `package.json` 加 `test:update` + `scripts/test-all.sh` L2 组接入 —— **验证：** `npm run test:update` → `# pass 5 / # fail 0`；test-all L2 输出含 `✅ test:update`
- [x] **U2.3** `src/components/UpdatePanel.vue`（检查/下载进度/安装/重启/错误）+ `App.vue` 侧栏「检查更新」入口与 `v-if` 挂载 —— **验证：** `npm run build` → 85 modules（引入前 78）/ `index-DfoKICOT.js` 231.69 kB（引入前 223.88 kB）；`check-theme-tokens.mjs` 无裸色值
- [x] **U2.4** **每 30 分钟自动检查一次版本**（2026-12-08 用户追加）：`src/updateLogic.ts` 增 `AUTO_CHECK_INTERVAL_MS` / `FIRST_AUTO_CHECK_DELAY_MS` / `AUTO_CHECK_ENABLED_KEY` / `parseAutoCheckEnabled` / `shouldAutoCheckNow` / `updateBadgeText` —— **验证：** `npm run test:update` → `# pass 7 / # fail 0`（T8 节流与偏好、T9 角标两组新断言）
- [x] **U2.5** 新增 `src/updateService.ts`（唯一持有插件 API 与定时器：`updateState` 共享状态、`checkForUpdate(manual)`、`installUpdate`、`restartNow`、`setAutoCheckEnabled`、`start/stopAutoCheck`）；`UpdatePanel.vue` 改为只读状态 + 「每 30 分钟自动检查」开关；`App.vue` 入口变「检查更新 · 有新版本」+ 就地提示，`onMounted` 初始化、`onBeforeUnmount` 停表 —— **验证：** `npm run build` → 86 modules / `index-BxOyxelX.js` 233.68 kB；`check-theme-tokens.mjs` 无裸色值
- [x] **U2.6** 同步规范红线与契约：SPEC 红线 1 由「不点不联网」改为「有节制的自动检查（只查不装、可关闭）」、目标/用户故事补自动检查、验收标准补 T8/T9；DESIGN §5.1 自动检查策略；CONTRACT §8 自动检查契约 —— **验证：** `node scripts/check-specs.mjs` 29 目录 0 警告（验收编号 T1–T9 连续）
- [x] **U2.7** 新增「发现新版本时自动下载安装」开关（2026-12-08 用户追加）：`updateLogic.ts` 增 `AUTO_DOWNLOAD_ENABLED_KEY` + `parseAutoDownloadEnabled`（缺省关、显式 `on` 才开）；`updateService.ts` 增 `autoDownloadEnabled` 状态 + `setAutoDownloadEnabled`，自动检查发现新版本且开启该开关时自动 `installUpdate()`（**不自动重启**）；`UpdatePanel.vue` 加第二个 checkbox（依赖自动检查开启、默认灰化）；测试补 T10 —— **验证：** `npm run test:update` → `# pass 8 / # fail 0`（T10 自动下载偏好解析）；`npm run build` → 86 modules 0 错误

## 阶段 3 · 发版脚本与文档

- [x] **U3.1** `scripts/gen-latest-json.mjs`：读 `.sig` 内容 + 版本 + GitHub 下载 URL 生成 `release/latest.json`，支持 `--notes` / `--version` / `--dry-run` —— **验证：** `--dry-run` 输出含 `version`/`platforms.windows-x86_64.{signature,url}`；实跑生成 `release/latest.json`，signature 436 字符、url 指向 `releases/download/v0.1.0/Lumina_0.1.0_x64-setup.exe`
- [x] **U3.2** `docs/发版与在线升级.md`：一次性准备（私钥/环境）+ 7 步发版流程 + 两种分发物关系 + 常见问题 + 回滚 —— **验证：** 文档含 `gh release create` 完整命令与「latest.json 必须作为 Release 资产」提醒；FAQ 覆盖 NSIS 下载失败/无 .sig/永远已是最新/验签失败/装完版本没变
- [x] **U3.3** `docs/发版与在线升级.md` 补「自动检查」说明（每 30 分钟、只查不装、可关闭、首次检查在启动后 60 秒） —— **验证：** 文档新增「自动检查行为」小节，与 SPEC 红线 1 / CONTRACT §8 口径一致

## 阶段 4 · 构建验证与收口

- [x] **U4.1** 带签名构建通过（含 NSIS 缓存与插件下载两个环境坑） —— **验证：** 首次失败 `nsis-3.13.zip` TLS EOF → 预置 `%LOCALAPPDATA%\tauri\NSIS-3.13`（含 makensis.exe）后跳过下载；第二次 `nsis_tauri_utils.zip` 502 → 重试即成功；最终 `Finished 1 bundle at: ...Lumina_0.1.0_x64-setup.exe (7.42 MiB)`
- [x] **U4.2** 全量回归 + 规范校验 —— **验证：** `bash scripts/test-all.sh` 26 组（lib 285 passed、e2e 18、真实模型 E2E、真机监听 4 + F6 60s、16 个 node 组含新增 `test:update`、静态 3 项）；`node scripts/check-specs.mjs` 29 目录 0 警告
- [x] **U4.3** 文档回填：`specs/README.md` 清单与 P2 段、`STATUS.md` 已完成表与最后更新、真机手册「在线升级」组、当日日志与长期记忆 —— **验证：** README 新增 `online-update/` 行 + P2-2 段；STATUS 完成表新增行；手册新增 G 组（T4–T6）
- [x] **U4.4** 真机 T4–T6：装 0.1.0 安装包 → 发布 0.1.1 → 检查更新/下载安装/重启/篡改验签失败 —— **验证：** 2026-12-09 真机 UP1/UP2/UP3 全过（实际 0.1.3→0.1.4）：UP1「已是最新版本 v0.1.3」、UP2 下载进度→passive 安装→自动重启版本 0.1.4、UP3 改 `latest.json` 明文签名行后真报「更新包签名校验失败…已中止安装」且安装器不运行；证据 `C:\t\evidence\TC-UP1-3.txt` + 脚本 `up1.mjs`/`up2.mjs`/`up3.mjs`/`pre-up3.mjs`/`up3-json.mjs`；同日完成 v0.1.4 完整发版链（bump 三文件→带签名 tauri build→gen-latest-json→push+tag+GitHub Release）；三处偏差如实记录（进度未截全屏由 UP3 stages 佐证 / 「点重启」实为安装器自动重启 / autoDownload=on 抢跑已改回默认 off）

---

## 完成记录

（2026-12-08）U1.1–U4.3 完成，TASKS 12/13。能力已可用：侧栏「检查更新」→ 查 `latest.json` → 下载 NSIS 安装包 → Ed25519 验签 → passive 安装 → `relaunch()` 重启；不点面板不联网。发版侧三件套（安装包 / `.sig` / `latest.json`）均可由两条命令复现。**遗留**：T4–T6 必须真实发布一个新版本才能跑（本版版本号仍是 0.1.0，`latest.json` 的 version 与当前一致 → 客户端只会显示「已是最新」）；私钥 `C:\Users\chenp\.tauri\lumina.key` 需用户自行备份，丢失即无法再推送更新。

（2026-12-09）U4.4 完成，TASKS 18/18，SPEC 翻「已验收」。真机 UP1/UP2/UP3 全过（证据 `C:\t\evidence\TC-UP1-3.txt`，实际以 0.1.3→0.1.4 执行）；同日完成 v0.1.4 完整发版链。三处行为偏差如实记录：① UP2 进度未单独截全屏（由 UP3 stages 佐证同一渲染路径）；②「点重启」实测为安装器自动重启（非用户点按钮）；③ 测试中发现 `autoDownload=on` 导致自动检查抢跑下载安装，已改回默认 off。私钥备份要求不变。
