# StackDeck

Windows 上的本机软件管家：列出已安装程序，核对 GitHub / 网页 / Winget / Chocolatey / Scoop 更新源，并为安装、迁移与卸载留下可回滚的记录。

界面使用 [CPUI](https://cpui.io/) 0.4.3 原生立即模式 UI（CPU 渲染），**不依赖 Tauri / WebView2 / 浏览器**。

## 项目结构

- `crates/stackcore`：核心引擎，清单枚举、安装检测、下载校验、更新源、迁移、卸载残留、驱动、仓库与历史、自更新验签工具。
- `crates/stackdeck`：主程序（CPUI 原生窗口）。包含侧栏与十个页面，以及单实例、托盘、系统通知（`cpui-desktop` / `cpui-notify`）、开机自启（登录计划任务 + HKCU Run 回退）与自更新（GitHub `latest.json` + minisign 验签 + 安装器）。
- `installer-ui`：CPUI 安装器 `stackdeck-setup.exe`，内嵌主程序 `stackdeck.exe`，登记卸载信息与快捷方式，支持 `--silent` 静默升级和 `--uninstall` 卸载。
- `crates/stackdeck-sign`：发布签名工具，读取 minisign 私钥为安装包生成与自更新校验兼容的 `.sig`。

## 开发

- 运行主程序：`cargo run --release --bin stackdeck`（包名 `stackdeck`，位于 `crates/stackdeck`）。
- 构建安装器前先把主程序复制为内嵌载荷：
  `cargo build --release -p stackdeck`，然后把 `target/release/stackdeck.exe` 复制为 `installer-ui/assets/payload.exe`，再 `cargo build --release -p stackdeck-setup`。
- 快速校验：`cargo check --workspace`、`cargo test -p stackcore --lib`、`cargo test -p stackdeck --bin stackdeck`、`node scripts/check-no-flash.mjs`。
- `STACKDECK_DATA` 可指向临时数据目录，验证首次安装的空状态。
- 图标可用 `node scripts/make-icons.mjs` 重新生成到 `crates/stackdeck/assets` 与 `installer-ui/assets`。

## 安装器

- `stackdeck-setup.exe`：双击打开 CPUI 安装界面，选择安装位置，写入 `stackdeck.exe`、`uninstall.exe`、桌面/开始菜单快捷方式和 `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\StackDeck`。
- `stackdeck-setup.exe --silent`：静默安装到已登记位置（否则默认 `%LOCALAPPDATA%\Programs\StackDeck`），完成后自动启动程序，供自更新器调用。
- `stackdeck-setup.exe --uninstall`：移除快捷方式、卸载登记、程序文件与目录。

## 发布

1. 同步修改根 `Cargo.toml` 的版本号（安装器与签名工具继承 workspace 版本），写好 `docs/releases/v版本.md`。
2. 设置 minisign 私钥环境变量 `STACKDECK_SIGNING_PRIVATE_KEY`（base64 的 minisign 私钥文件内容，或直接给文件路径）与可选密码 `STACKDECK_SIGNING_KEY_PASSWORD`。兼容旧变量名 `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`，仅作为环境变量名兼容，与 Tauri 库无关。
3. 运行 `pwsh -File scripts/release.ps1 -Version x.y.z`（可加 `-SkipBuild` 复用已有构建）。
4. 脚本依次执行门禁、构建主程序、复制内嵌载荷并构建 CPUI 安装器、用 `stackdeck-sign` 签名、生成 `dist/latest.json`，最后用 `gh` 上传 `StackDeck_<版本>_x64-setup.exe`、`.sig` 与 `latest.json` 到 GitHub Release。

自更新器指向 `https://github.com/QIUZAIYOU/StackDeck/releases/latest/download/latest.json`，下载后必须通过内置 minisign 公钥校验才会启动安装器。更新器与安装器均为 CPUI 原生实现；仓库中已无 Tauri 依赖、Tauri 配置或 Web 前端资源。

## 签名与自更新说明

- 发布包与更新清单经过签名校验，相关密钥只保存在发布机，不进入仓库。
- 如旧版本无法自动更新，请手动下载并安装一次最新版本；之后可在软件内正常更新。
- 发布流程见 `scripts/release.ps1`，版本号需与根 `Cargo.toml` 一致并先写好 `docs/releases/v<版本>.md`。
