//! 是否以管理员身份运行
#[cfg(windows)]
pub fn is_elevated() -> bool {
    // 尝试打开 HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall 的写权限：
    // 非管理员会被拒绝。比调 Shell API 更稳，也不依赖任何补丁。
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_WRITE};
    use winreg::RegKey;
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    hklm.open_subkey_with_flags(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        KEY_WRITE,
    )
    .is_ok()
}

#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    false
}

/// 当前用户是否属于管理员组（不看是否已提权）
#[cfg(windows)]
pub fn is_admin_user() -> bool {
    let out = crate::util::quiet_command("net")
        .args(["session"])
        .output();
    out.map(|o| o.status.success()).unwrap_or(false)
}

#[cfg(not(windows))]
pub fn is_admin_user() -> bool {
    false
}
