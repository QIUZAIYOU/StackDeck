# StackDeck 工作约定

- 每次完成代码、配置或界面调整并通过校验后，构建最新版并安装到本机当前安装目录（当前为 `D:\QIAN\StackDeck`），确认注册表 `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\StackDeck` 的 `DisplayVersion` 与本次版本一致，然后告诉用户版本号和安装位置，方便直接打开测试。
- 发布到 GitHub 与本地安装分开处理：即使缺发布签名环境而跳过 GitHub 发布，本地安装仍然要做。
- 外部命令统一走 `util::quiet_command`（显式 `CREATE_NO_WINDOW`），不要新加裸 `Command::new`；`node scripts/check-no-flash.mjs` 是发布门禁。
- 更新说明（`docs/releases/v<版本>.md`、GitHub Release 正文、`latest.json` 的 notes）必须简单明了、面向用户：只写变更与必要验证，不写任何密钥、密钥 ID、签名细节、环境变量、内部路径、账号或其它敏感/无关数据。
