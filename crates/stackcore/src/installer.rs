//! 安装包类型探测与安装执行：能静默的按静默参数跑，不能静默的（未知引导器、非 NSIS/Inno/MSI）改为显示安装器窗口由用户确认。
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind { Msi, Nsis, Inno, InstallShield, Unknown }

impl Kind {
    pub fn label(&self) -> &'static str {
        match self {
            Kind::Msi => "Windows Installer (MSI)",
            Kind::Nsis => "NSIS",
            Kind::Inno => "Inno Setup",
            Kind::InstallShield => "InstallShield",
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
    if contains_ci(&head, "Nullsoft") || contains_ci(&head, "nsis") { return Kind::Nsis; }
    if contains_ci(&head, "Inno Setup") || contains_ci(&head, "InnoSetup") { return Kind::Inno; }
    if contains_ci(&head, "InstallShield") { return Kind::InstallShield; }
    Kind::Unknown
}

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
        Kind::Unknown => None,
    }
}

/// 显示安装器窗口让用户手动确认（不捕获输出，避免管道写满卡住）。
fn visible_command(path: &Path) -> std::process::Command {
    let mut c = crate::util::quiet_command(path);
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

/// 从 MSI 详细日志里摘出失败附近的有效行，避免结果弹窗只显示笼统的 1603。
fn msi_log_hint(path: &Path) -> String {
    let text = read_log_text(path);
    if text.trim().is_empty() { return String::new(); }
    let lines: Vec<&str> = text.lines().collect();
    let noisy = |l: &str| l.contains("Note: 1: 2205") || l.contains("Note: 1: 2228") || l.contains("Note: 1: 1402") || l.contains("Note: 1: 2265") || l.trim().is_empty();
    let idx = lines.iter().rposition(|l| l.contains("Return value 3") || l.contains("MainEngineThread is returning")).unwrap_or(lines.len().saturating_sub(1));
    let mut picked: Vec<String> = Vec::new();
    for l in lines[..=idx].iter().rev() {
        if noisy(l) { continue; }
        let t = l.trim();
        if t.starts_with("MSI (") || t.starts_with("Action ended") || t.starts_with("Note:") || t.starts_with("Error") || t.starts_with("Product:") || t.starts_with("=== ") {
            picked.push(t.chars().take(220).collect());
            if picked.len() >= 3 { break; }
        }
    }
    picked.reverse();
    if picked.is_empty() { String::new() } else { format!("；MSI 日志线索：{}", picked.join(" | ")) }
}

/// 执行安装包：能给静默参数就静默，否则显示窗口等用户走完。
/// 返回 (是否静默完成, 退出码, 说明)。
pub fn run(path: &Path, prefer_silent: bool) -> Result<(bool, i32, String), String> {
    let kind = sniff(path);
    let mut c = if prefer_silent { silent_command(path, &kind) } else { None };
    let silent = c.is_some();
    if c.is_none() { c = Some(visible_command(path)); }
    let mut cmd = c.unwrap_or_else(|| visible_command(path));
    let mut msi_log: Option<std::path::PathBuf> = None;
    if silent && matches!(kind, Kind::Msi) {
        let dir = crate::paths::data_dir().join("logs");
        let _ = std::fs::create_dir_all(&dir);
        let log_path = dir.join(format!("msi-{}-{}.log", crate::util::now_unix(), std::process::id()));
        cmd.arg("/l*v").arg(&log_path);
        msi_log = Some(log_path);
    }
    let status = cmd.status().map_err(|e| format!("无法启动安装包：{e}"))?;
    let code = status.code().unwrap_or(-1);
    let mut note = if silent { format!("{} 静默安装", kind.label()) } else { format!("{} 不能静默安装，已显示安装器窗口由你确认", kind.label()) };
    if let Some(log_path) = &msi_log {
        if code != 0 {
            note.push_str(&format!("；MSI 日志：{}", log_path.display()));
            note.push_str(&msi_log_hint(log_path));
        } else {
            let _ = std::fs::remove_file(log_path);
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
    }
}
