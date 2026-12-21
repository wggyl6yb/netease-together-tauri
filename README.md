# PC 网易云一起听（netease-together-tauri）

[![License: MITNA-1.0](https://img.shields.io/badge/license-MITNA--1.0-E11D48)](LICENSE)
![Platform](https://img.shields.io/badge/platform-Windows%2010%2F11-0078D6)
![Tauri](https://img.shields.io/badge/Tauri-2-24C8DB)
![Rust](https://img.shields.io/badge/Rust-stable-orange)
![React](https://img.shields.io/badge/React-19-61DAFB)

一款面向 Windows 的桌面投屏小工具：通过 **ADB + scrcpy** 把安卓手机画面实时映射到电脑，并将网易云音乐「一起听」链接一键交给手机或电脑浏览器打开。

项目使用 **Rust + Tauri 2 + React + 系统内置 WebView2** 实现，是对早期 Electron 版本的重构：主程序仅约 **4.7 MB**，便携版整体约 **18 MB**（不含系统 WebView2），不再捆绑 Chromium/Node，也去掉了 `koffi` 等原生 Node 依赖。

> 本项目为个人非官方工具，与网易云音乐官方无关，不修改、不注入网易云 App。详见[免责声明](#免责声明)。

---

## 功能特性

### ADB 连接
- **USB 有线连接**：自动轮询设备列表，展示型号、Android 版本、SDK、分辨率、Wi-Fi IP。
- **无线连接**：三种方式平级切换、同一时间互斥执行：
  - **调试地址**：填写手机「无线调试」页面显示的 `IP:端口` 直接连接
  - **扫码连接**（Android 11+）：应用内生成二维码，手机扫码后通过 mDNS 自动配对并连接
  - **配对码**：手动填写配对地址和 6 位配对码
- **USB 转无线**：USB 已连接时执行 `adb tcpip 5555` 并自动连接。
- **屏幕操作权限检测**：识别 MIUI / HyperOS「USB 调试（安全设置）」与 `INJECT_EVENTS` 权限，提示能否用鼠标操作手机。

### 一起听链接
- 粘贴分享文案自动提取 `http(s)` 链接，识别网易云域名。
- **优先「在手机上打开」**：通过 `adb shell am start` 拉起 `android.intent.action.VIEW`；自动按 Android 端 shell 规则转义 `&` `?` `#` 等字符（如 `&` → `\&`）。
- 支持「在电脑浏览器打开」（调用系统默认浏览器）。
- 展示实际执行的 adb 命令预览，保留最近 12 条链接历史。

### 投屏与声音
- 音频三模式：

  | 模式 | scrcpy 参数 | 效果 |
  | --- | --- | --- |
  | 仅手机（默认） | `--no-audio` | 不采集声音，声音只从手机出 |
  | 手机 + PC | `--audio-source=playback --audio-dup` | 两端同时出声（需 Android 11+） |
  | 仅 PC | `--audio-source=output --require-audio` | 手机静音，声音只从电脑出 |

- 视频三模式：手机 + PC 同步显示 / 仅 PC 显示（`--turn-screen-off`）/ 关闭视频（`--no-video`）。
- 阻止手机休眠、分辨率上限、帧率上限、画面内嵌开关、扩展 scrcpy 参数。
- **Win32 原生窗口贴合**：通过 `EnumWindows` 找到 scrcpy 窗口句柄，将其设为 `GWLP_HWNDPARENT` 的无边框 Owned 窗口（`WS_POPUP` + `WS_EX_TOOLWINDOW`），始终贴合在界面右侧画面区域，不额外占用任务栏。

### 其他
- 可折叠卡片（三角指示）、专注模式（隐藏侧栏）、实时运行日志。
- 日志默认**不写入文件**；可在界面开启「写入文件」，或随时「导出文件」「打开目录」。
- 绿色便携：设置与 WebView2 数据保存在 exe 同级 `config/`，日志在 `logs/`，不写 `%APPDATA%` / `%LOCALAPPDATA%`。

---

## 技术栈与实现要点

| 层 | 技术 |
| --- | --- |
| 桌面框架 | Tauri 2（复用系统 WebView2，`webviewInstallMode: skip`） |
| 后端 | Rust（`windows-sys` 直接调用 Win32 API，无额外 FFI 依赖） |
| 前端 | React 19 + TypeScript + Vite 6 |
| 子进程 | `adb.exe` / `scrcpy.exe`，统一 `CREATE_NO_WINDOW` 隐藏控制台 |
| 二维码 | Rust `qrcode` 生成 SVG Data URL，前端直接渲染 |
| 打开浏览器 | Rust `open` crate（不依赖 shell 插件） |

几个关键设计：

1. **Owned 贴合而非跨进程 `SetParent`**：`SetParent` 把 SDL/Direct3D 窗口改造成 WebView2 窗口的 `WS_CHILD`，在 DirectComposition 合成下容易黑屏；Owned 模式由 Windows 保证窗口位于主窗口上方，画面稳定、无需修改 scrcpy 渲染管线。
2. **scrcpy 单进程管控**：`Mutex<Option<RunningProcess>>` 保证同时只有一个 scrcpy 实例；停止/退出时 `taskkill /T /F` + `wait` 清理进程树并释放 ADB 连接；显式注入 `ADB` 与 `SCRCPY_SERVER_PATH` 环境变量，避免与系统 PATH 中其他版本 adb 冲突。
3. **ADB 调用优化**：隐藏控制台子进程 + 超时回收；设备属性、分辨率、IP、MIUI 权限检测合并为单次 `adb shell`，减少进程创建开销；`resources/scrcpy` 目录路径使用 `OnceLock` 缓存并剥离 Windows `\\?\` 前缀（scrcpy 的 `stat()` 不识别该前缀）。
4. **绿色便携**：`tauri.conf.json` 中 `appDirectoriesOverride: "./config"`，Tauri 以 exe 所在目录为基准解析配置/数据目录。

---

## 环境要求

- Windows 10 / 11 x64（本项目仅支持 Windows：窗口贴合与 WebView2 均为 Windows 实现）
- [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)（Windows 11 通常已内置）
- Rust stable（`x86_64-pc-windows-msvc`）
- Visual Studio 2022/2026 Build Tools，勾选「使用 C++ 的桌面开发」
- Node.js ≥ 20 与 pnpm ≥ 10
- 安卓手机开启「开发者选项 → USB 调试」；无线连接需与电脑处于同一局域网

> 仅运行时：直接下载 Release 便携包即可，无需安装 Rust / Node。

---

## 本地开发

```bash
# 1. 安装依赖（仓库已通过 pnpm-workspace.yaml 允许 esbuild 构建脚本）
pnpm install

# 2. 启动开发模式（Vite + Tauri）
pnpm tauri:dev

# 3. 仅构建前端（类型检查 + 打包到 dist/）
pnpm build

# 4. Rust 单元测试 / 整体检查
pnpm test:rust
pnpm check
```

> 开发模式下可执行文件位于 `src-tauri/target/debug/`，因此 `appDirectoriesOverride: "./config"` 解析到 `src-tauri/target/debug/config/`，不会污染源码目录。

---

## 构建与发布

### 构建 NSIS 安装包

```bash
pnpm install
pnpm tauri build
```

产物位于 `src-tauri/target/release/bundle/nsis/`。

### 构建便携版（推荐发布形式）

```bash
pnpm install
pnpm tauri build --no-bundle
```

然后准备如下目录结构，打包为 zip 上传 GitHub Releases：

```text
netease-together-tauri-portable/
├─ netease-together-tauri.exe        # 约 4.7 MB
├─ resources/
│  └─ scrcpy/                        # 随包 adb / scrcpy / scrcpy-server / DLL
├─ config/                           # 首次运行自动生成 settings.json 与 EBWebView/
└─ logs/                             # 仅在开启「写入文件」或点「导出文件」时生成
```

> 发布 Release 时可以不预先放入 `config/` 和 `logs/`，程序首次启动会自动创建；`resources/scrcpy/` 必须与 exe 保持相对位置。
> 未签名 exe 首次运行可能触发 SmartScreen，点「更多信息 → 仍要运行」即可；对外发布建议自行进行代码签名。

### 发布到 GitHub 的仓库内容

本仓库已按源码仓库标准整理：

- **应当提交**：`src/`、`src-tauri/src/`、`src-tauri/resources/scrcpy/`、`src-tauri/icons/`、`src-tauri/capabilities/`、`src-tauri/Cargo.toml`、`src-tauri/Cargo.lock`、`src-tauri/tauri.conf.json`、`src-tauri/build.rs`、`package.json`、`pnpm-lock.yaml`、`pnpm-workspace.yaml`、`index.html`、`tsconfig.json`、`vite.config.ts`、README、LICENSE、第三方许可说明与配置文件。
- **不应提交**（已写入 `.gitignore`）：`node_modules/`、`dist/`、`src-tauri/target/`、`src-tauri/gen/`、`portable/`、`config/`、`logs/`、`*.log`、IDE 配置。
- 编译产物（exe、NSIS 安装包、便携版 zip）放到 **GitHub Releases**，不要提交进 git 仓库。

---

## 便携版数据位置

运行时所有可变数据都在 exe 同级目录，整个文件夹可拷贝/移动到任意位置：

```text
<便携版目录>/
├─ netease-together-tauri.exe
├─ resources/scrcpy/
├─ config/
│  ├─ settings.json        # 用户设置
│  └─ EBWebView/           # WebView2 缓存/浏览器数据
└─ logs/
   └─ app.log              # 日志（默认关闭写入）
```

- 设置文件：`<便携版目录>/config/settings.json`（由 `appDirectoriesOverride: "./config"` 控制，与 exe 位置绑定，不写系统 AppData）。
- 恢复默认设置：退出程序后删除 `config/settings.json` 再启动。
- 日志：默认关闭写文件；在底部日志栏勾选「写入文件」即可实时追加，或点「导出文件」将当前日志完整写出。

---

## 常见问题

**投屏后黑屏 / 只看得到音频？**  
请确认使用 Owned 贴合模式（本版本已移除 `SetParent` 模式）；若显卡驱动或远程桌面环境仍异常，可在设置中关闭「画面内嵌到窗口」，使用 scrcpy 独立窗口显示画面。

**提示无法操作手机（只能看画面）？**  
scrcpy 的触摸/按键注入需要设备允许 `INJECT_EVENTS`。小米/红米通常需要在开发者选项里开启「USB 调试（安全设置）」（一般需插 SIM 卡并登录小米账号），可在设置里点「检测手机是否允许操作屏幕」。

**无线连接失败？**  
确认手机与电脑在同一局域网，且路由器未开启 AP 隔离；Android 11+ 推荐使用「扫码连接」或「配对码」。USB 已连接时可直接点「USB 转无线」。

**提示找不到 scrcpy-server / 启动即退出？**  
确认便携版中 `resources/scrcpy/` 与 exe 保持相对位置完整，且路径中不要缺少 `scrcpy-server`。程序会自动处理 Windows `\\?\` 路径前缀。

**手机里的 `scrcpy-server` 是安装 APK 吗？**  
不是。scrcpy 每次启动会临时把 `scrcpy-server` 推到 `/data/local/tmp/` 并以 `app_process` 运行，退出时清理，不会安装任何应用。

**同时开了其他 scrcpy 会话？**  
本程序只管理自己启动的进程，不会杀掉手动开的 scrcpy；但多个会话同时采集音频时部分机型可能失败。

**SmartScreen / 杀毒提示？**  
程序会启动随包 `adb.exe` / `scrcpy.exe` 并创建子窗口，且 exe 未签名，首次运行可能被拦截，请自行放行或对发布包签名。

---

## 目录结构

```text
netease-together-tauri/
├─ src/                         # React + TypeScript 前端
│  ├─ App.tsx
│  ├─ api.ts                    # Tauri command / event 封装
│  ├─ types/api.ts
│  └─ styles.css
├─ src-tauri/
│  ├─ src/
│  │  ├─ main.rs / lib.rs       # Tauri 2 入口、命令注册、设备轮询、事件转发
│  │  ├─ embedder.rs            # Win32 EnumWindows + Owned 窗口贴合
│  │  ├─ scrcpy.rs              # scrcpy 进程管控、参数拼装、首帧就绪检测
│  │  ├─ adb.rs                 # adb 封装、超时、合并属性查询
│  │  ├─ adb_qr.rs              # Android 11+ 扫码配对（二维码 + mDNS）
│  │  ├─ netease_link.rs        # 链接提取、域名识别、shell 转义
│  │  ├─ settings.rs            # 设置持久化与校验
│  │  ├─ paths.rs               # 随包工具路径解析与缓存
│  │  ├─ logger.rs              # 环形日志总线与可选文件写入
│  │  └─ models.rs              # 前后端共享数据结构
│  ├─ capabilities/default.json # Tauri 权限声明
│  ├─ resources/scrcpy/         # 随包 adb / scrcpy / scrcpy-server 与依赖 DLL
│  ├─ icons/                    # 应用图标
│  ├─ Cargo.toml / Cargo.lock
│  ├─ tauri.conf.json
│  └─ build.rs
├─ index.html
├─ package.json
├─ pnpm-lock.yaml / pnpm-workspace.yaml
├─ tsconfig.json / vite.config.ts
├─ LICENSE                      # MITNA-1.0
├─ THIRD_PARTY_NOTICES.md       # 第三方组件与许可说明
└─ README.md
```

---

## 第三方组件与许可

随包的 `adb`、`scrcpy` 及相关 DLL 来自上游发布包，未做修改，仍适用其各自许可证（Apache-2.0 / zlib / LGPL 等）。
完整清单与上游链接见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

---

## 免责声明

- 本项目是个人开发的开源工具，**与网易云音乐（NetEase Cloud Music）官方及网易公司无任何关联**。
- 「网易云音乐」「一起听」等名称/商标归其权利人所有；本项目仅用于通过公开的 Android Intent（`am start -a android.intent.action.VIEW -d <链接>`）打开用户自己提供的链接。
- 本项目不破解、不修改、不注入网易云 App，也不提供任何音乐内容或绕过付费/版权限制的能力。
- 使用本项目产生的任何后果由使用者自行承担；请遵守相关软件许可与当地法律法规。

---

## License

本项目代码采用 **MIT + NO ANTHROPIC License (MITNA-1.0)**，详见 [LICENSE](LICENSE)（SPDX: `LicenseRef-MITNA-1.0`，协议全文来源：<https://github.com/Learnmore-smart/mitna>）。

MITNA-1.0 在 MIT 许可基础上增加了对 Anthropic, PBC 及其关联实体/Claude 管线的排除条款：除上述排除对象外，任何人可自由使用、复制、修改、合并、发布、分发、再许可和销售本项目代码；再分发时须完整保留 `LICENSE` 中的版权声明、许可声明与第 2 节（NO ANTHROPIC EXCLUSION）。

随包的第三方二进制与依赖仍适用其各自许可证，不因本项目采用 MITNA-1.0 而改变，详见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
