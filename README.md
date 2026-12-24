# StackDeck

Windows 上的本机软件管家：列出已安装程序，核对 GitHub 更新源，并为安装、迁移与卸载留下可回滚的记录。

## 开发

- 界面是 `design/stackdeck/` 的设计稿展开到 `ui/`，运行逻辑在 `ui/runtime.js`，后端在 `crates/stackcore` 与 `src-tauri`。
- `node scripts/build-ui.mjs` 重新展开静态界面。不要把真实业务数据写进设计稿样例区域。
- `cargo test -p stackcore --lib` 跑核心测试。
- `STACKDECK_DATA` 可指向临时数据目录，便于验证首次安装的空状态。

## 发布

1. 同步升级根 `Cargo.toml`、`src-tauri/tauri.conf.json`、`installer-ui/Cargo.toml` 与 `installer-ui/tauri.conf.json` 的版本号，写 `docs/releases/v版本.md`。
2. 把更新签名私钥放进环境变量 `TAURI_SIGNING_PRIVATE_KEY`，不要写入仓库。
3. 运行 `powershell -ExecutionPolicy Bypass -File scripts/release.ps1 -Version 0.10.0`。

脚本先构建并签名内层 Tauri NSIS 更新包，再把同一个引擎嵌入带设计界面的外层安装器。对外下载的是 `StackDeck_<版本>_x64-setup.exe`；自动更新清单指向 `StackDeck_<版本>_x64-update.exe`。两者版本与内容来自同一提交。

更新公钥在 `src-tauri/tauri.conf.json`，清单地址为 GitHub 最新正式发布中的 `latest.json`。
