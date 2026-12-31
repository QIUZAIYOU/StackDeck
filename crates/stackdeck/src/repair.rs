//! 修复安装信息与图标：重建桌面/开始菜单快捷方式、卸载登记、应用搜索登记、登录启动项与任务栏图标。
use stackcore::{registry, store, util};

fn ps_quote(s: &str) -> String { format!("'{}'", s.replace('\'', "''")) }

fn create_shortcuts(exe: &str, dir: &str) -> Result<(), String> {
    let exe_q = ps_quote(exe);
    let dir_q = ps_quote(dir);
    let script = format!(
        "$ErrorActionPreference='Stop'; $ws = New-Object -ComObject WScript.Shell; $exe = {exe_q}; $dir = {dir_q}; $desk = Join-Path ([Environment]::GetFolderPath('Desktop')) 'StackDeck.lnk'; $outer = Join-Path ([Environment]::GetFolderPath('Programs')) 'StackDeck.lnk'; $startDir = Join-Path ([Environment]::GetFolderPath('Programs')) 'StackDeck'; $inner = Join-Path $startDir 'StackDeck.lnk'; Remove-Item -LiteralPath $desk,$outer,$inner -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force -Path $startDir | Out-Null; foreach ($p in @($desk, $inner)) {{ $lnk = $ws.CreateShortcut($p); $lnk.TargetPath = $exe; $lnk.WorkingDirectory = $dir; $lnk.IconLocation = ($exe + ',0'); $lnk.Description = 'StackDeck'; $lnk.Save() }}",
        exe_q = exe_q, dir_q = dir_q
    );
    let out = util::quiet_powershell(&script).output().map_err(|e| format!("无法重建快捷方式：{e}"))?;
    if !out.status.success() {
        return Err(format!("重建快捷方式失败：{}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(())
}

fn write_registry(exe: &str, dir: &str, uninstaller: &std::path::Path) -> Result<(), String> {
    let key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\StackDeck";
    registry::set_str("HKCU", key, "DisplayName", "StackDeck")?;
    registry::set_str("HKCU", key, "DisplayVersion", env!("CARGO_PKG_VERSION"))?;
    registry::set_str("HKCU", key, "Publisher", "StackDeck")?;
    registry::set_str("HKCU", key, "InstallLocation", dir)?;
    registry::set_str("HKCU", key, "DisplayIcon", exe)?;
    registry::set_str("HKCU", key, "MainBinaryName", "stackdeck.exe")?;
    if uninstaller.is_file() {
        let u = uninstaller.to_string_lossy().to_string();
        registry::set_str("HKCU", key, "UninstallString", &format!("\"{}\"", u))?;
        registry::set_str("HKCU", key, "QuietUninstallString", &format!("\"{}\" --uninstall", u))?;
    }
    registry::set_dword("HKCU", key, "NoModify", 1)?;
    registry::set_dword("HKCU", key, "NoRepair", 1)?;
    let mut size = std::fs::metadata(exe).map(|m| m.len()).unwrap_or(0);
    if let Ok(m) = std::fs::metadata(uninstaller) { size += m.len(); }
    if size > 0 { registry::set_dword("HKCU", key, "EstimatedSize", (size / 1024).max(1) as u32)?; }
    let app_paths = r"Software\Microsoft\Windows\CurrentVersion\App Paths\StackDeck.exe";
    registry::set_str("HKCU", app_paths, "", exe)?;
    registry::set_str("HKCU", app_paths, "Path", dir)?;
    Ok(())
}

/// 重建当前用户的安装登记与图标；返回给用户看的结果摘要。
pub fn repair_install_registration() -> Result<String, String> {
    let exe_path = std::env::current_exe().map_err(|e| format!("找不到当前程序路径：{e}"))?;
    let exe = exe_path.to_string_lossy().to_string();
    let dir = exe_path.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let mut fixed: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    create_shortcuts(&exe, &dir)?;
    fixed.push("桌面与开始菜单快捷方式（含图标）".into());
    let uninstaller = std::path::Path::new(&dir).join("uninstall.exe");
    write_registry(&exe, &dir, &uninstaller)?;
    if !uninstaller.is_file() { warnings.push("安装目录缺少 uninstall.exe，卸载入口未重建".into()); }
    fixed.push("卸载与系统搜索登记".into());
    let db = store::load();
    crate::autostart::apply(db.settings.start_with_windows).map_err(|e| format!("登录启动项修复失败：{e}"))?;
    fixed.push("登录启动项".into());
    let icon_path = std::path::Path::new(&dir).join("stackdeck.ico");
    if std::fs::write(&icon_path, include_bytes!("../assets/icon.ico")).is_ok() {
        util::ensure_app_identity(&icon_path.to_string_lossy());
        fixed.push("任务栏图标登记".into());
    }
    util::refresh_shell_icon_cache();
    fixed.push("图标缓存刷新".into());
    if util::apply_taskbar_icon_from_exe() { fixed.push("任务栏图标".into()); }
    // 旧版本留下的任务栏图标缓存要等桌面外壳重新加载；未提权时重启一次资源管理器，提权时跳过避免它被提权。
    if !util::is_elevated() {
        let _ = util::quiet_command("taskkill").args(["/F", "/IM", "explorer.exe"])
            .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
        std::thread::sleep(std::time::Duration::from_millis(700));
        let _ = util::quiet_command("explorer.exe").spawn();
        fixed.push("桌面外壳刷新".into());
    }
    let mut msg = format!("已修复安装信息：{}", fixed.join("、"));
    if !warnings.is_empty() { msg.push_str(&format!("（{}）", warnings.join("；"))); }
    stackcore::diagnostics::info("repair", &msg);
    Ok(msg)
}
