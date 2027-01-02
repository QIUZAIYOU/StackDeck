//! 安装包类型探测与安装执行：能静默的按静默参数跑，不能静默的（未知引导器、非 NSIS/Inno/MSI）改为显示安装器窗口由用户确认。
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind { Msi, Nsis, Inno, InstallShield, WixBurn, Unknown }

impl Kind {
    pub fn label(&self) -> &'static str {
        match self {
            Kind::Msi => "Windows Installer (MSI)",
            Kind::Nsis => "NSIS",
            Kind::Inno => "Inno Setup",
            Kind::InstallShield => "InstallShield",
            Kind::WixBurn => "WiX Burn",
            Kind::Unknown => "未知安装器",
        }
    }
    pub fn silent(&self) -> bool { !matches!(self, Kind::Unknown) }
}

fn read_head(path: &Path, limit: usize) -> Vec<u8> {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else { return Vec::new() };
    let mut buf = vec![0u8; limit.min(8 * 1024 * 1024)];
    let mut n = 0usize;
    while n < buf.len() {
        match f.read(&mut buf[n..]) { Ok(0) => break, Ok(k) => n += k, Err(_) => break }
    }
    buf.truncate(n);
    buf
}

fn contains_ci(hay: &[u8], needle: &str) -> bool {
    let n: Vec<u8> = needle.as_bytes().iter().map(|b| b.to_ascii_lowercase()).collect();
    if n.is_empty() || hay.len() < n.len() { return false; }
    hay.windows(n.len()).any(|w| w.iter().map(|b| b.to_ascii_lowercase()).collect::<Vec<u8>>() == n)
}

/// 按扩展名与文件头判断安装器类型。
pub fn sniff(path: &Path) -> Kind {
    let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
    match ext.as_str() {
        "msi" => return Kind::Msi,
        "appx" | "msix" | "msixbundle" | "appxbundle" => return Kind::Unknown,
        _ => {}
    }
    let head = read_head(path, 4 * 1024 * 1024);
    if head.is_empty() { return Kind::Unknown; }
    // 现代 WiX/Burn 引导程序（PowerToys 等）用 /quiet /norestart 静默安装。
    if contains_ci(&head, "wixbundle") || contains_ci(&head, "wixburn") || contains_ci(&head, ".wixburn") { return Kind::WixBurn; }
    if contains_ci(&head, "Nullsoft") || contains_ci(&head, "nsis") { return Kind::Nsis; }
    if contains_ci(&head, "Inno Setup") || contains_ci(&head, "InnoSetup") { return Kind::Inno; }
    if contains_ci(&head, "InstallShield") { return Kind::InstallShield; }
    Kind::Unknown
}

/// 读取 PE 可选头的 Subsystem：3 为控制台（命令行）程序，2 为 GUI。读不到返回 None。
fn pe_subsystem(path: &Path) -> Option<u16> {
    let head = read_head(path, 8192);
    if head.len() < 0x40 || &head[0..2] != b"MZ" { return None; }
    let lfanew = u32::from_le_bytes([head[0x3C], head[0x3D], head[0x3E], head[0x3F]]) as usize;
    if lfanew + 24 > head.len() || &head[lfanew..lfanew + 4] != b"PE\0\0" { return None; }
    let opt = lfanew + 24;
    if opt + 0x46 > head.len() { return None; }
    Some(u16::from_le_bytes([head[opt + 0x44], head[opt + 0x45]]))
}

fn pe_is_console(path: &Path) -> bool { pe_subsystem(path) == Some(3) }

/// 给安装器加上静默参数。未知类型返回 None，调用方应改为可见安装。
pub fn silent_command(path: &Path, kind: &Kind) -> Option<std::process::Command> {
    match kind {
        Kind::Msi => {
            let mut c = crate::util::quiet_command("msiexec");
            c.arg("/i").arg(path).args(["/qn", "/norestart"]);
            Some(c)
        }
        Kind::Nsis => { let mut c = crate::util::quiet_command(path); c.arg("/S"); Some(c) }
        Kind::Inno => { let mut c = crate::util::quiet_command(path); c.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]); Some(c) }
        Kind::InstallShield => { let mut c = crate::util::quiet_command(path); c.args(["/s", "/v\"/qn\""]); Some(c) }
        Kind::WixBurn => { let mut c = crate::util::quiet_command(path); c.args(["/quiet", "/norestart"]); Some(c) }
        Kind::Unknown => None,
    }
}

/// 显示安装器窗口让用户手动确认（不捕获输出，避免管道写满卡住）。
fn visible_command(path: &Path) -> std::process::Command {
    // no-flash-ok: 未知安装器需要显示交互窗口由用户确认，不能加 CREATE_NO_WINDOW
    let mut c = std::process::Command::new(path);
    c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    c
}

fn read_log_text(path: &Path) -> String {
    let bytes = std::fs::read(path).unwrap_or_default();
    if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
        let u16s: Vec<u16> = bytes[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&u16s)
    } else { String::from_utf8_lossy(&bytes).into_owned() }
}

/// 从 MSI 详细日志里摘出真正有用的失败行（错误码、安装范围提示、失败动作）。
fn msi_log_hint(path: &Path) -> String {
    let text = read_log_text(path);
    if text.trim().is_empty() { return String::new(); }
    let mut picked: Vec<String> = Vec::new();
    for l in text.lines().rev() {
        let t = l.trim();
        if t.is_empty() || t.contains("Decrementing counter") || t.contains("Incrementing counter") || t.starts_with("Note: 1: 2205") || t.starts_with("Note: 1: 2228") || t.starts_with("Note: 1: 1402") || t.starts_with("Note: 1: 2265") { continue; }
        let keep = t.contains("Installation success or error status:") || t.contains("already installed for everyone") || t.contains("already installed for your account") || t.contains("ALLUSERS=1") || t.contains("MSIINSTALLPERUSER") || t.contains("Return value 3") || (t.starts_with("Product:") && t.contains("Error")) || t.starts_with("Error ");
        if keep {
            let short: String = t.chars().take(240).collect();
            if !picked.contains(&short) { picked.push(short); }
            if picked.len() >= 5 { break; }
        }
    }
    picked.reverse();
    if picked.is_empty() { String::new() } else { format!("；MSI 日志线索：{}", picked.join(" | ")) }
}

fn msi_command(path: &Path, scope: Option<&str>, log_path: &Path) -> std::process::Command {
    let mut c = crate::util::quiet_command("msiexec");
    c.arg("/i").arg(path).args(["/qn", "/norestart"]);
    match scope {
        Some("machine") => { c.arg("ALLUSERS=1"); }
        Some("user") => { c.args(["ALLUSERS=2", "MSIINSTALLPERUSER=1"]); }
        _ => {}
    }
    c.arg("/l*v").arg(log_path);
    c
}

fn new_msi_log(prefix: &str) -> std::path::PathBuf {
    let dir = crate::paths::data_dir().join("logs");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(format!("{}-{}-{}.log", prefix, crate::util::now_unix(), std::process::id()))
}

/// 非管理员进程直接 CreateProcess 启动需要提权的安装器会被拒绝（ERROR_ELEVATION_REQUIRED），
/// 或者安装器的自提权逻辑失败（如 WiX Burn 返回 0x800700A1），用 ShellExecuteExW 的 runas 启动并等退出码。
#[cfg(windows)]
pub fn run_elevated_wait(program: &Path, args: &str, show: bool) -> Result<i32, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};
    let wide = |s: &str| -> Vec<u16> { std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect() };
    let verb = wide("runas");
    let file = wide(&program.to_string_lossy());
    let params = wide(args);
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = file.as_ptr();
    info.lpParameters = if args.trim().is_empty() { std::ptr::null() } else { params.as_ptr() };
    info.nShow = if show { SW_SHOWNORMAL } else { SW_HIDE };
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        return Err(format!("无法以管理员身份启动安装包：{}", std::io::Error::last_os_error()));
    }
    if info.hProcess.is_null() { return Err("安装器已启动，但没有拿到进程句柄，无法确认安装结果。".into()); }
    let mut code: u32 = 0;
    unsafe {
        WaitForSingleObject(info.hProcess, INFINITE);
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
    }
    Ok(code as i32)
}

#[cfg(not(windows))]
pub fn run_elevated_wait(_program: &Path, _args: &str, _show: bool) -> Result<i32, String> {
    Err("当前系统不支持提权启动安装包".into())
}

/// 执行安装包：能给静默参数就静默，否则显示窗口等用户走完。
/// 返回 (是否静默完成, 退出码, 说明)。
pub fn run(path: &Path, prefer_silent: bool) -> Result<(bool, i32, String), String> {
    run_with_scope(path, prefer_silent, None)
}

/// scope: "machine" = 旧版按全员安装（传 ALLUSERS=1）；"user" = 旧版按当前用户安装（传 ALLUSERS=2 MSIINSTALLPERUSER=1）。
/// 部分 MSI（ArtCraft 系列）发现旧版属于另一安装范围时，会以 1603 拒绝升级；这里按旧安装范围传参并在 1603 时按日志自动重试。
pub fn run_with_scope(path: &Path, prefer_silent: bool, scope: Option<&str>) -> Result<(bool, i32, String), String> {
    let kind = sniff(path);
    // 未知类型的控制台程序（服务端 / 命令行工具）不是图形安装器，直接运行只会弹出终端窗口；改为提示手动处理。
    if matches!(kind, Kind::Unknown) && pe_is_console(path) {
        return Err("需手动处理：下载的资产是命令行或服务端程序，不是图形安装器，已取消运行。请到发布页寻找桌面安装包（一般在文件名里带 setup / installer）或查看安装说明。".into());
    }
    let is_msi = matches!(kind, Kind::Msi);
    let silent = prefer_silent && (is_msi || kind.silent());
    let mut note = if silent { format!("{} 静默安装", kind.label()) } else { format!("{} 不能静默安装，已显示安装器窗口由你确认", kind.label()) };
    // 非管理员进程走 ShellExecuteExW runas：否则需要提权的安装器会直接失败，或者自提权失败且窗口不出现。
    // MSI 本来就走 msiexec（会自行处理范围/权限），这里只接管 EXE 安装器。
    if !is_msi && !crate::elevation::is_elevated() {
        let args = match (&kind, silent) {
            (Kind::Nsis, true) => "/S".to_string(),
            (Kind::Inno, true) => "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART".to_string(),
            (Kind::InstallShield, true) => "/s /v\"/qn\"".to_string(),
            (Kind::WixBurn, true) => "/quiet /norestart".to_string(),
            _ => String::new(),
        };
        let code = run_elevated_wait(path, &args, !silent)?;
        return Ok((silent, code, note));
    }
    let mut log_path: Option<std::path::PathBuf> = None;
    let mut cmd = if silent && is_msi {
        let lp = new_msi_log("msi");
        log_path = Some(lp.clone());
        msi_command(path, scope, &lp)
    } else if silent {
        silent_command(path, &kind).unwrap_or_else(|| visible_command(path))
    } else {
        visible_command(path)
    };
    let status = cmd.status().map_err(|e| format!("无法启动安装包：{e}"))?;
    let mut code = status.code().unwrap_or(-1);
    let mut retried_scope: Option<&str> = None;
    if is_msi && silent && code == 1603 {
        let text = log_path.as_ref().map(|p| read_log_text(p)).unwrap_or_default();
        let lower = text.to_lowercase();
        let wants_machine = scope != Some("machine") && (lower.contains("already installed for everyone") || lower.contains("allusers=1") || lower.contains("installed for all users"));
        let wants_user = scope != Some("user") && (lower.contains("installed for your account") || lower.contains("msiinstallperuser") || lower.contains("per-user"));
        let retry = if wants_machine { Some("machine") } else if wants_user { Some("user") } else { None };
        if let Some(rs) = retry {
            retried_scope = Some(rs);
            let lp2 = new_msi_log("msi-retry");
            let mut cmd2 = msi_command(path, Some(rs), &lp2);
            match cmd2.status() {
                Ok(st2) => {
                    let code2 = st2.code().unwrap_or(-1);
                    if let Some(old) = log_path.take() { let _ = std::fs::remove_file(old); }
                    log_path = Some(lp2);
                    code = code2;
                    if code2 == 0 { note = format!("{} 静默安装（按{}范围重试成功）", kind.label(), if rs == "machine" { "全员" } else { "当前用户" }); }
                }
                Err(e) => { note.push_str(&format!("；按范围重试启动失败：{e}")); }
            }
        }
    }
    if let Some(lp) = &log_path {
        if code != 0 {
            let scope_note = if let Some(rs) = retried_scope { format!("；已按{}范围重试仍失败", if rs == "machine" { "全员" } else { "当前用户" }) } else { String::new() };
            if scope_note.is_empty() || retried_scope.is_some() { note.push_str(&scope_note); }
            note.push_str(&format!("；MSI 日志：{}", lp.display()));
            note.push_str(&msi_log_hint(lp));
        } else {
            let _ = std::fs::remove_file(lp);
        }
    }
    Ok((silent, code, note))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sniff_recognizes_msi_and_unknown_extensions() {
        let t = Path::new("x.msi");
        assert_eq!(sniff(t), Kind::Msi);
        assert_eq!(sniff(Path::new("y.msixbundle")), Kind::Unknown);
        assert_eq!(sniff(Path::new("z.exe")), Kind::Unknown);
        assert!(silent_command(t, &Kind::Msi).is_some());
        assert!(silent_command(Path::new("z.exe"), &Kind::Unknown).is_none());
        assert!(silent_command(Path::new("i.exe"), &Kind::Inno).is_some());
        assert!(silent_command(Path::new("burn.exe"), &Kind::WixBurn).is_some());
    }

    #[test]
    fn sniff_recognizes_wix_burn_bundle() {
        let p = std::env::temp_dir().join(format!("stackdeck-burn-sniff-{}.exe", std::process::id()));
        let mut bytes = vec![0u8; 128];
        bytes.extend_from_slice(b"WixBundle Burn bootstrapper");
        std::fs::write(&p, bytes).unwrap();
        let kind = sniff(&p);
        let _ = std::fs::remove_file(&p);
        assert_eq!(kind, Kind::WixBurn);
    }

    #[test]
    fn pe_subsystem_reads_gui_and_console_executables() {
        let mk = |name: &str, sub: u16| {
            let p = std::env::temp_dir().join(format!("stackdeck-pe-{}-{}.exe", std::process::id(), name));
            let mut bytes = vec![0u8; 256];
            bytes[0] = b'M'; bytes[1] = b'Z';
            bytes[0x3C..0x40].copy_from_slice(&0x40u32.to_le_bytes());
            bytes[0x40..0x44].copy_from_slice(b"PE\0\0");
            let opt = 0x40 + 24;
            bytes[opt + 0x44..opt + 0x46].copy_from_slice(&sub.to_le_bytes());
            std::fs::write(&p, &bytes).unwrap();
            p
        };
        let gui = mk("gui", 2);
        let con = mk("con", 3);
        assert_eq!(pe_subsystem(&gui), Some(2));
        assert_eq!(pe_subsystem(&con), Some(3));
        assert!(pe_is_console(&con));
        assert!(!pe_is_console(&gui));
        let _ = std::fs::remove_file(gui);
        let _ = std::fs::remove_file(con);
    }
    #[test]
    fn msi_command_passes_install_scope_properties() {
        let args = |scope: Option<&str>| msi_command(Path::new("x.msi"), scope, Path::new("log.txt")).get_args().map(|a| a.to_string_lossy().to_string()).collect::<Vec<_>>();
        let machine = args(Some("machine"));
        assert!(machine.iter().any(|a| a == "ALLUSERS=1"));
        let user = args(Some("user"));
        assert!(user.iter().any(|a| a == "ALLUSERS=2"));
        assert!(user.iter().any(|a| a == "MSIINSTALLPERUSER=1"));
        let auto = args(None);
        assert!(!auto.iter().any(|a| a.starts_with("ALLUSERS=")));
    }
    #[test]
    fn msi_log_hint_surfaces_scope_conflict_message() {
        let p = std::env::temp_dir().join(format!("stackdeck-msi-hint-{}.log", std::process::id()));
        std::fs::write(&p, "MSI (s) (01:02): Decrementing counter to disable shutdown\r\nAction ended 9: LaunchConditions. Return value 3.\r\nProduct: WordCraft -- This app is already installed for everyone. Choose Everyone to update it, or pass ALLUSERS=1 to msiexec.\r\nInstallation success or error status: 1603.\r\n").unwrap();
        let hint = msi_log_hint(&p);
        let _ = std::fs::remove_file(&p);
        assert!(hint.contains("already installed for everyone"), "hint was: {hint}");
        assert!(hint.contains("ALLUSERS=1"), "hint was: {hint}");
        assert!(!hint.contains("Decrementing counter"), "hint was: {hint}");
    }
}
