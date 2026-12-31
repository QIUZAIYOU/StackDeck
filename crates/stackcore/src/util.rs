//! 小工具：字节格式化、哈希、进程、路径归一化
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// 启动子进程时不弹控制台窗口（GUI 程序里调 PowerShell / tasklist 必用）
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 建一个「不弹黑框」的命令
pub fn quiet_command<S: AsRef<std::ffi::OsStr>>(program: S) -> std::process::Command {
    // no-flash-ok: quiet_command 内部，紧接着统一设置 CREATE_NO_WINDOW
    let mut c = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

/// 静默执行一段 PowerShell，返回输出
pub fn quiet_powershell(script: &str) -> std::process::Command {
    let mut c = quiet_command("powershell");
    // Windows PowerShell 默认按系统 ANSI 代码页写标准输出；先切 UTF-8，否则中文程序名会被按 UTF-8 解码成乱码。
    let wrapped = format!("[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; $OutputEncoding=[Console]::OutputEncoding; {script}");
    c.args(["-NoProfile", "-NonInteractive", "-Command", &wrapped]);
    c
}

/// 用系统 shell 打开固定网页。ShellExecuteW 直接调默认浏览器，不经过 cmd 或 PowerShell。
#[cfg(windows)]
pub fn open_url(url: &str) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let op: Vec<u16> = std::ffi::OsStr::new("open").encode_wide().chain(Some(0)).collect();
    let target: Vec<u16> = std::ffi::OsStr::new(url).encode_wide().chain(Some(0)).collect();
    let result = unsafe { ShellExecuteW(null_mut(), op.as_ptr(), target.as_ptr(), null(), null(), 1) };
    result as isize > 32
}

#[cfg(not(windows))]
pub fn open_url(_url: &str) -> bool { false }

/// 以管理员身份启动程序（UAC 原生 ShellExecuteW runas，不经过 PowerShell）。
#[cfg(windows)]
pub fn run_as_admin(exe: &str) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let wide = |s: &str| -> Vec<u16> { std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect() };
    let verb = wide("runas");
    let file = wide(exe);
    let result = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), 1) };
    result as isize > 32
}

#[cfg(not(windows))]
pub fn run_as_admin(_exe: &str) -> bool { false }

/// 以管理员身份启动并携带命令行参数（用于启动时自动提权，保留 --tray 等参数）。
#[cfg(windows)]
pub fn run_as_admin_args(exe: &str, args: &str) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let wide = |s: &str| -> Vec<u16> { std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect() };
    let verb = wide("runas");
    let file = wide(exe);
    let params = wide(args);
    let params_ptr = if args.trim().is_empty() { std::ptr::null() } else { params.as_ptr() };
    let result = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), params_ptr, std::ptr::null(), 1) };
    result as isize > 32
}

#[cfg(not(windows))]
pub fn run_as_admin_args(_exe: &str, _args: &str) -> bool { false }

/// 目标路径所在磁盘的可用字节数（Win32 GetDiskFreeSpaceExW，不经过 PowerShell）。
#[cfg(windows)]
pub fn free_space(path: &str) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = std::ffi::OsStr::new(path).encode_wide().chain(Some(0)).collect();
    let mut available = 0u64;
    let mut total = 0u64;
    let mut free = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut available, &mut total, &mut free) };
    if ok != 0 { Some(available) } else { None }
}

#[cfg(not(windows))]
pub fn free_space(_path: &str) -> Option<u64> { None }

pub fn human_size(bytes: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut n = bytes as f64;
    let mut i = 0;
    while n >= 1024.0 && i < U.len() - 1 { n /= 1024.0; i += 1; }
    if i == 0 { format!("{} {}", bytes, U[i]) }
    else { format!("{:.1} {}", n, U[i]) }
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 { break; }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

pub fn sha256_bytes(b: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(b);
    hex(&h.finalize())
}

fn hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for x in b { s.push_str(&format!("{:02x}", x)); }
    s
}

/// 目录大小（递归），失败时返回已累计的量
#[optimize(speed)]
pub fn dir_size(path: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(rd) = std::fs::read_dir(path) else { return 0 };
    for e in rd.flatten() {
        let p = e.path();
        if let Ok(md) = e.metadata() {
            if md.is_dir() {
                total += dir_size(&p);
            } else {
                total += md.len();
            }
        }
    }
    total
}

#[optimize(speed)]
pub fn norm_path(p: &str) -> String {
    // 部分安装器会把 InstallLocation 写成带引号的路径（例如 "D:\Nomo"），统一去掉首尾空白和成对引号
    let mut s = p.trim();
    for q in ['"', '\''] {
        if s.len() >= 2 && s.starts_with(q) && s.ends_with(q) { s = s[1..s.len() - 1].trim(); }
    }
    s.replace('/', "\\").trim_end_matches('\\').to_string()
}

pub fn path_starts_with(path: &str, root: &str) -> bool {
    let a = norm_path(path).to_lowercase();
    let b = norm_path(root).to_lowercase();
    a == b || a.starts_with(&(b.clone() + "\\"))
}

pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 编制一个安全的文件名
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' { out.push(c); }
        else if c == ' ' || c == '/' || c == '\\' || c == ':' { out.push('_'); }
    }
    if out.is_empty() { out.push('x'); }
    out.chars().take(80).collect()
}

#[allow(dead_code)]
pub fn touch_parent(p: &Path) -> std::io::Result<()> {
    if let Some(par) = p.parent() { std::fs::create_dir_all(par)?; }
    Ok(())
}

#[allow(dead_code)]
pub fn canon(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}


/// 给主窗口补上任务栏使用的大图标：CPUI/winit 的窗口图标只设置 ICON_SMALL，
/// 任务栏读取 ICON_BIG，缺了它任务栏会退回默认的空白文档图标。
/// 从当前 exe 的内嵌图标资源取出大/小图标并设置到本进程的可见主窗口；返回是否成功。
#[cfg(windows)]
pub fn apply_taskbar_icon_from_exe() -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::Shell::ExtractIconExW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible, SendMessageW,
        ICON_BIG, ICON_SMALL, WM_SETICON,
    };

    struct Ctx { pid: u32, hwnd: *mut core::ffi::c_void }
    unsafe extern "system" fn pick(hwnd: *mut core::ffi::c_void, lparam: isize) -> i32 {
        let ctx = &mut *(lparam as *mut Ctx);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == ctx.pid && ctx.hwnd.is_null() && IsWindowVisible(hwnd) != 0 && GetWindowTextLengthW(hwnd) > 0 {
            ctx.hwnd = hwnd;
        }
        1
    }
    let mut ctx = Ctx { pid: unsafe { GetCurrentProcessId() }, hwnd: core::ptr::null_mut() };
    unsafe { EnumWindows(Some(pick), &mut ctx as *mut Ctx as isize) };
    if ctx.hwnd.is_null() { return false; }
    let Ok(exe) = std::env::current_exe() else { return false; };
    let wide: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut large: *mut core::ffi::c_void = core::ptr::null_mut();
    let mut small: *mut core::ffi::c_void = core::ptr::null_mut();
    let count = unsafe { ExtractIconExW(wide.as_ptr(), 0, &mut large, &mut small, 1) };
    if count == 0 || large.is_null() { return false; }
    unsafe {
        SendMessageW(ctx.hwnd, WM_SETICON, ICON_BIG as usize, large as isize);
        if !small.is_null() { SendMessageW(ctx.hwnd, WM_SETICON, ICON_SMALL as usize, small as isize); }
    }
    true
}

#[cfg(not(windows))]
pub fn apply_taskbar_icon_from_exe() -> bool { false }
#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn powershell_stdout_keeps_chinese_as_utf8() {
        let out = quiet_powershell("Write-Output '测试中文'").output().unwrap();
        assert!(out.status.success());
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("测试中文"), "PowerShell stdout was not UTF-8: {text:?}");
    }

    #[test]
    fn norm_path_strips_quotes_and_normalizes_slashes() {
        assert_eq!(norm_path("\"D:\\Nomo\""), "D:\\Nomo");
        assert_eq!(norm_path("  'E:/Apps/Nomo/ ' "), "E:\\Apps\\Nomo");
        assert_eq!(norm_path("D:\\Nomo\\"), "D:\\Nomo");
    }
}
