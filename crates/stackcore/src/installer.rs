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

/// 执行安装包：能给静默参数就静默，否则显示窗口等用户走完。
/// 返回 (是否静默完成, 退出码, 说明)。
pub fn run(path: &Path, prefer_silent: bool) -> Result<(bool, i32, String), String> {
    let kind = sniff(path);
    let mut c = if prefer_silent { silent_command(path, &kind) } else { None };
    let silent = c.is_some();
    if c.is_none() { c = Some(visible_command(path)); }
    let mut cmd = c.unwrap_or_else(|| visible_command(path));
    let status = cmd.status().map_err(|e| format!("无法启动安装包：{e}"))?;
    let code = status.code().unwrap_or(-1);
    let note = if silent { format!("{} 静默安装", kind.label()) } else { format!("{} 不能静默安装，已显示安装器窗口由你确认", kind.label()) };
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
