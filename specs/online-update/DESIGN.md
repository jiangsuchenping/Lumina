# DESIGN · 在线升级

| 项 | 值 |
|---|---|
| 对应规范 | P2-2（[`SPEC.md`](./SPEC.md)） |
| 实现入口 | `src-tauri/src/lib.rs`（插件注册）、`src-tauri/tauri.conf.json`（清单地址与公钥）、`src/components/UpdatePanel.vue`、`src/updateLogic.ts`、`scripts/gen-latest-json.mjs` |

---

## 1. 依赖与选型

| 依赖 | 版本 | 许可证 | 作用 |
|---|---|---|---|
| `tauri-plugin-updater` | 2.x | MIT / Apache-2.0 | 拉 `latest.json`、下载、Ed25519（minisign）验签、调用安装器 |
| `tauri-plugin-process` | 2.x | MIT / Apache-2.0 | `relaunch()`：安装完成后重启应用 |
| `@tauri-apps/plugin-updater` | ^2.14.1 | MIT / Apache-2.0 | 前端 JS API |
| `@tauri-apps/plugin-process` | ^2.4.0 | MIT / Apache-2.0 | 前端 `relaunch` |

选官方插件而非自研：验签（minisign）、Windows 安装器调用、passive 安装模式都是坑，插件已覆盖；自研只做「下载 + 起安装器」会丢掉签名校验，违背 SPEC 红线 2。

**未引入 HTTP 客户端**：所有网络访问都在插件内部完成，前端不 `fetch`，因此 CSP 不需要放行 `api.github.com`（保持 `connect-src 'self' ipc:` 不变）。

## 2. Rust 侧改动

`src-tauri/src/lib.rs`：

```rust
.plugin(tauri_plugin_dialog::init())
// 在线升级：updater 负责查 latest.json / 下载 / 校验签名 / 跑安装器，
// process 提供 relaunch（安装完成后自动重启）。两者均为官方插件，无额外配置项。
.plugin(tauri_plugin_updater::Builder::new().build())
.plugin(tauri_plugin_process::init())
```

`src-tauri/capabilities/default.json`（v2 默认拒绝所有危险命令）：

```json
"permissions": ["core:default", "core:window:allow-set-theme", "dialog:allow-open",
                "updater:default", "process:allow-restart"]
```

> 踩坑：`process:allow-relaunch` **不存在**（插件权限集只有 `process:default` / `allow-exit` / `allow-restart`），写错会在 `tauri-build` 的权限校验阶段直接编译失败，报 `Permission process:allow-relaunch not found` 并列出全部合法权限。JS 的 `relaunch()` 实际调用 `restart` 命令，所以授予 `allow-restart` 即可。

## 3. 配置（`tauri.conf.json`）

```json
"bundle": { "active": true, "targets": ["nsis"], "createUpdaterArtifacts": true },
"plugins": {
  "updater": {
    "pubkey": "<lumina.key.pub 的内容，不是路径>",
    "endpoints": ["https://github.com/jiangsuchenping/Lumina/releases/latest/download/latest.json"],
    "windows": { "installMode": "passive" }
  }
}
```

- `pubkey` 必须是**公钥内容**；写路径不会报错但验签必失败。
- `installMode: "passive"`：安装时显示小进度条、无需点击（`basicUi` 需用户交互，`quiet` 无法提权）。
- `createUpdaterArtifacts: true` 才会在构建时产出 `.sig`；否则 `latest.json` 无从生成。
- 版本号仍是 `0.1.0`：本版只做「能升级」的能力，真正的端到端验证要等下一次发版（bump 到 0.1.1 后发布）。

## 4. 数据流

```
用户点侧栏「检查更新」
   └─ UpdatePanel 挂载 → getVersion() 显示当前版本
        └─ 点「检查更新」→ check()
             ├─ GET <endpoint>  → 200 + {version,pub_date,url,signature,notes}
             │    ├─ version 不高于当前 → 面板显示「已是最新」（T4）
             │    └─ 更新更高 → 显示版本/说明 + 「下载并安装」按钮
             └─ 204/404/网络错误 → friendlyUpdateError() 中文提示（T3）
        └─ 点「下载并安装」→ downloadAndInstall(cb)
             ├─ Started   → total = contentLength
             ├─ Progress  → downloaded += chunkLength（块长，不是累计值）
             ├─ Finished  → 阶段切「安装中」
             └─ 验签失败 → 抛错 → friendlyUpdateError() → 中止（T6）
        └─ 安装完成 → 面板显示「点重启生效」→ relaunch()
```

状态机（`UpdateStage`）：`idle → checking → (uptodate | available) → downloading → installing → done | error`。任意阶段出错进 `error`，可再次点「检查更新」重试。

## 5. 纯逻辑边界（为什么单独抽文件）

`src/updateLogic.ts` 只放确定性函数：`isNewer`、`formatBytes`、`progressText`、`updateTitle`、`upToDateText`、`friendlyUpdateError`、`accumulateChunk`。

理由：端到端验证需要**连续发布两个版本**（造一次真实升级），代价极高；把判定抽出来后可 0.1s 回归。副作用（插件调用、DOM）全部留在 `.vue` 里。

版本比较**必须按数字段**：字符串比较会把 `0.1.10` 判成小于 `0.1.9`，这是发版到两位数补丁号时才会爆的隐蔽 bug，因此单测里直接钉死该用例。

### 5.1 自动检查策略（2026-12-08 用户追加：每半小时检查一次版本）

| 项 | 取值 | 理由 |
|---|---|---|
| 首次检查 | 启动后 **60 秒** | 不在启动路径上等网络；应用先可用起来 |
| 之后频率 | 每 **30 分钟** | 用户明确要求「每半小时检查一次版本」 |
| 请求内容 | 只有 `latest.json`（几 KB） | 不下载任何二进制，除非用户点「下载并安装」 |
| 失败处理 | 静默（只留错误文案在面板里） | 自动检查失败不该用弹窗打扰用户 |
| 重复防护 | `shouldAutoCheckNow(now, lastCheckAt)` 按时间戳节流 | 页面休眠/挂起后定时器会堆积，补一个时间判定 |
| 关闭开关 | 面板内复选框，偏好存 `localStorage["lumina.update.autoCheck"]`，默认开 | 隐私兜底：用户不想被联网检查可以关掉 |
| 自动下载 | 第二个复选框「发现新版本时自动下载安装」，偏好存 `localStorage["lumina.update.autoDownload"]`，**默认关**；开启后自动检查发现新版本会调 `installUpdate()` 下载安装（验签兜底），**不自动重启** | 给用户「省得手动点下载」的选项，但副作用更强（下载 7.4 MB + 替换运行中程序文件）故默认关；且依赖自动检查开启才可用 |

实现分层（避免多处各自为政）：

```
src/updateLogic.ts    纯函数：AUTO_CHECK_INTERVAL_MS、FIRST_AUTO_CHECK_DELAY_MS、
                      parseAutoCheckEnabled、parseAutoDownloadEnabled、
                      shouldAutoCheckNow、updateBadgeText
src/updateService.ts  副作用与共享状态：updateState（reactive）、checkForUpdate(manual)、
                      installUpdate、restartNow、setAutoCheckEnabled、setAutoDownloadEnabled、
                      start/stopAutoCheck
src/components/UpdatePanel.vue   只读 updateState + 触发动作（不再自己调插件）
src/App.vue            onMounted → initUpdateService()；onBeforeUnmount → stopAutoCheck()
```

**为什么自动检查默认只「提示」不「装」**：静默下载 7.4 MB + 静默替换正在运行的程序文件，对一个主打「纯本地运行、不动我的文件」的工具是危险品；用户点一下才装，既满足「及时知道有新版本」，又不越权。若用户愿意省得手动点下载，可勾选「自动下载安装」（默认关、依赖自动检查），此时会自动下载并安装但**仍不自动重启**——重启会打断用户当前工作，永远保留手动按钮。

## 6. 发版产物与脚本

构建（带签名，否则 `.sig` 不生成）：

```bash
export TAURI_SIGNING_PRIVATE_KEY="C:/Users/<你>/.tauri/lumina.key"   # 可为路径或内容
npm run tauri build
```

产物：

| 文件 | 位置 | 用途 |
|---|---|---|
| `lumina.exe` | `src-tauri/target/release/` | 绿色版（打进 zip 照旧分发） |
| `Lumina_<ver>_x64-setup.exe` | `src-tauri/target/release/bundle/nsis/` | 安装/升级包 |
| `Lumina_<ver>_x64-setup.exe.sig` | 同上 | Ed25519 签名（内容进 latest.json） |

`node scripts/gen-latest-json.mjs` 读 `.sig` 内容 + 版本 + GitHub 下载 URL，产出 `release/latest.json`。

## 7. 性能与体积预算

| 指标 | 预算 | 实测 |
|---|---|---|
| 检查更新耗时 | < 3s（局域网/家宽） | 待真机（T4） |
| 安装包体积 | < 15 MB | 见 TASKS 证据 |
| 面板打包增量 | < 12 KB gzip | 前端 dist 231.69 kB（引入前 223.88 kB） |
| 主流程影响 | 0（不挂载不联网） | 面板 `v-if` 控制 |

## 8. 失败模式与处置

| 现象 | 根因 | 处置 |
|---|---|---|
| `Permission ... not found` 编译失败 | capabilities 里写了不存在的权限 | 见 §2 踩坑，用 `process:allow-restart` |
| 构建不出 `.sig` | 没设 `TAURI_SIGNING_PRIVATE_KEY` 或 `createUpdaterArtifacts` 为 false | 两者都要有 |
| 检查更新永远「已是最新」 | latest.json 版本没 bump / 上传到了非 latest Release | 确认 `releases/latest/download/latest.json` 可访问且 version 更高 |
| 下载后装完仍旧版本 | 安装目录与运行目录不一致（绿色版 exe 直接跑） | 用安装包安装一次，之后走安装目录 |
| 验签失败 | 公钥与私钥不配对（换过密钥） | 换密钥必须同时更新 `pubkey` 并重新发版 |
