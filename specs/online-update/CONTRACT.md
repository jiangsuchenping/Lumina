# CONTRACT · 在线升级

| 项 | 值 |
|---|---|
| 对应规范 | P2-2（[`SPEC.md`](./SPEC.md)） |
| 冻结内容 | `latest.json` 清单格式、构建产物命名、前端调用的插件 API、权限标识、错误面 |

本规范**不新增任何自研 Tauri 命令**，前后端「接口」由三方约定构成：GitHub Release 资产格式、官方插件 JS API、capabilities 权限。

---

## 1. 清单文件 `latest.json`（发布方 → 客户端）

由 `scripts/gen-latest-json.mjs` 生成，作为 Release 资产上传，客户端从
`https://github.com/jiangsuchenping/Lumina/releases/latest/download/latest.json` 读取。

```json
{
  "version": "0.1.1",
  "notes": "修复删除照片后仍显示、定位报文件不存在",
  "pub_date": "2026-12-09T02:10:00Z",
  "platforms": {
    "windows-x86_64": {
      "signature": "<.sig 文件的完整内容，单行 base64>",
      "url": "https://github.com/jiangsuchenping/Lumina/releases/download/v0.1.1/Lumina_0.1.1_x64-setup.exe"
    }
  }
}
```

| 字段 | 必填 | 约束 |
|---|---|---|
| `version` | 是 | 合法 SemVer，可带 `v` 前缀；**必须大于**客户端当前版本才会触发更新 |
| `notes` | 否 | 纯文本，面板原样显示在 `<pre>` 里（保留换行） |
| `pub_date` | 否 | RFC 3339 |
| `platforms` | 是 | 键为 `windows-x86_64`（本项目只发 Windows x64）；**所有平台条目都必须完整**，否则整份清单校验失败 |
| `platforms.*.signature` | 是 | `.sig` 的**内容**（不是路径/URL），由构建时用私钥生成 |
| `platforms.*.url` | 是 | 指向 `.exe` 安装包的 https 直链（生产模式强制 TLS） |

> 客户端只读 `windows-x86_64`，但校验器会检查整份 JSON 的完整性——以后加平台不要留半截条目。

## 2. 构建产物命名（构建方 → 发布方）

| 产物 | 路径 | 命名规则 |
|---|---|---|
| 安装包 | `src-tauri/target/release/bundle/nsis/` | `Lumina_<version>_x64-setup.exe` |
| 签名 | 同上 | `<安装包名>.sig` |
| 绿色版 | `src-tauri/target/release/lumina.exe` | 打进 `release/Lumina-<version>-win-x64.zip` |

`gen-latest-json.mjs` 按 `Lumina_${version}_x64-setup.exe` 拼名，**改名会导致脚本找不到产物**。

## 3. 前端调用的插件 API

```ts
// @tauri-apps/api/app
getVersion(): Promise<string>            // 当前应用版本（来自 tauri.conf.json）

// @tauri-apps/plugin-updater
check(): Promise<Update | null>          // null = 已是最新；Update 含 version/body/date
update.downloadAndInstall(cb): Promise<void>
// cb 事件：{event:'Started', data:{contentLength?}}
//          {event:'Progress', data:{chunkLength}}   ← 块长，需累加
//          {event:'Finished'}

// @tauri-apps/plugin-process
relaunch(): Promise<void>                // 实际调用 restart 命令
```

**事件语义**：`Progress.chunkLength` 是**本次块长度**，不是累计值；前端必须 `downloaded += chunkLength`（`updateLogic.accumulateChunk` 负责，单测钉死）。

## 4. 权限标识（capabilities）

| 标识 | 用途 | 备注 |
|---|---|---|
| `updater:default` | 允许 check / download / install / downloadAndInstall | 必须 |
| `process:allow-restart` | 允许 `relaunch()` | **`process:allow-relaunch` 不存在**，写错会编译失败 |

`src-tauri/capabilities/default.json` 的 `permissions` 数组是唯一落点；不加权限时前端调用会抛「not allowed」而不是静默失败。

## 5. 错误面

插件抛出的原始错误不直接展示，统一经 `friendlyUpdateError()` 翻译：

| 原始错误特征 | 展示文案 |
|---|---|
| 含 `signature` / `verify` / `minisign` | 更新包签名校验失败：包可能被篡改或签名密钥不匹配，已中止安装。 |
| 含 `404` / `not found` / `connect` / `timeout` / `network` / `dns` | 检查更新失败：连不上更新服务器（可能是网络问题，或该版本还没有发布 latest.json）。 |
| 含 `permission` / `denied` / `access` | 更新失败：没有写入权限（安装器需要写入安装目录，请检查是否被杀毒软件拦截）。 |
| 其它 | 检查更新失败：`<原文>`（保留原文便于排查） |
| 空 | 检查更新失败：未知原因（可查看日志） |

## 6. 版本号唯一来源约定

`tauri.conf.json` 的 `version` 是**运行时唯一来源**（`getVersion()` 读它）。发版时必须三处同步：
`src-tauri/tauri.conf.json`、`src-tauri/Cargo.toml`、`package.json`。三者不一致会导致「检查到新版本但装完版本号没变」这类难查问题。

## 7. 兼容性

- 客户端 `0.1.0` 起内置 updater；`0.1.0` 之前的版本（裸 exe）**无法**自动升级，必须手动换一次。
- 公钥轮换＝已装用户全部失效，需重新分发；因此私钥必须长期保存。

## 8. 自动检查契约（2026-12-08 追加）

| 项 | 值 | 位置 |
|---|---|---|
| 检查间隔 | `AUTO_CHECK_INTERVAL_MS = 30 * 60 * 1000` | `src/updateLogic.ts` |
| 启动首查延迟 | `FIRST_AUTO_CHECK_DELAY_MS = 60 * 1000` | 同上 |
| 偏好键 | `localStorage["lumina.update.autoCheck"]`，值 `"on"` / `"off"`，**缺省＝开** | `updateService.saveAutoCheckPref` |
| 节流判定 | `shouldAutoCheckNow(now, lastCheckAt)`：从未查过 → 查；距上次 ≥ 间隔 → 查 | `updateLogic.ts` |
| 侧栏角标 | 有新版本时入口文案为 `检查更新 · 有新版本`，就地提示 `发现新版本 vX，点「检查更新」可下载安装` | `updateBadgeText` / `updateService` |
| 自动下载偏好键 | `localStorage["lumina.update.autoDownload"]`，值 `"on"` / `"off"`，**缺省＝关**（副作用更强必须保守，只有显式 `on` 才开） | `updateService.saveAutoDownloadPref` / `updateLogic.parseAutoDownloadEnabled` |

**错误可见性**：手动检查失败 → 面板显示 `friendlyUpdateError()` 的中文原因；自动检查失败 → 静默（同一文案留在面板里供查看），**不弹提示、不改入口角标**。

**自动检查不做的事**：不重启、不写任何用户数据文件（只读 `latest.json`）。默认（未开自动下载）也**不下载安装包、不安装**；仅当用户勾选「发现新版本自动下载安装」（`lumina.update.autoDownload`，默认关）时，自动检查发现新版本才会调用 `installUpdate()` 下载并安装（验签兜底），**但自动检查路径永不自动重启**——重启只在用户手动点「重启」时发生。
