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

/// 子进程捕获结果
#[derive(Clone, Debug)]
pub struct CapturedOutput {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// 结束整个进程树：winget / choco / scoop 都会派生子进程，只杀父进程会留下孤儿继续占用管道与文件。
#[cfg(windows)]
pub fn kill_process_tree(pid: u32) {
    use std::process::Stdio;
    let _ = quiet_command("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(not(windows))]
pub fn kill_process_tree(_pid: u32) {}


/// 是否有文件名匹配的进程正在运行（忽略大小写，可带或不带 .exe）；只读进程快照。
#[cfg(windows)]
pub fn process_running(names: &[&str]) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap.is_null() || snap as isize == -1 { return false; }
    let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut found = false;
    unsafe {
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let end = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                let exe = String::from_utf16_lossy(&entry.szExeFile[..end]).to_lowercase();
                let stem = exe.trim_end_matches(".exe").to_string();
                if names.iter().any(|n| {
                    let nl = n.to_lowercase();
                    let ns = nl.trim_end_matches(".exe");
                    exe == nl || stem == ns || exe == ns || stem == nl
                }) { found = true; break; }
                if Process32NextW(snap, &mut entry) == 0 { break; }
            }
        }
        CloseHandle(snap);
    }
    found
}

#[cfg(not(windows))]
pub fn process_running(_names: &[&str]) -> bool { false }

/// 确认类弹窗判定：class 为 #32770 或 AlertDialog（忽略大小写）且标题非空。
fn is_confirm_dialog(class: &str, title: &str) -> bool {
    let c = class.trim().to_ascii_lowercase();
    (c == "#32770" || c == "alertdialog") && !title.trim().is_empty()
}

/// 列出 root 及其全部后代 pid（只读进程快照）。
#[cfg(windows)]
fn descendant_pids(root: u32) -> Vec<u32> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap.is_null() || snap as isize == -1 { return vec![root]; }
    let mut table: Vec<(u32, u32)> = Vec::new();
    let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    unsafe {
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                table.push((entry.th32ProcessID, entry.th32ParentProcessID));
                if Process32NextW(snap, &mut entry) == 0 { break; }
            }
        }
        CloseHandle(snap);
    }
    let mut result = vec![root];
    let mut i = 0;
    while i < result.len() {
        let parent = result[i];
        for &(pid, ppid) in &table {
            if ppid == parent && pid != 0 && pid != parent && !result.contains(&pid) {
                result.push(pid);
            }
        }
        i += 1;
    }
    result
}

/// 在给定 pid 集合中查找可见的顶层确认窗口（#32770 / AlertDialog，标题非空），返回窗口标题。
#[cfg(windows)]
fn visible_dialog_title(pids: &[u32]) -> Option<String> {
    use std::ffi::c_void;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    };
    struct Ctx<'a> { pids: &'a [u32], title: Option<String> }
    unsafe extern "system" fn pick(hwnd: *mut c_void, lparam: isize) -> i32 {
        let ctx = &mut *(lparam as *mut Ctx);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if !ctx.pids.contains(&pid) || IsWindowVisible(hwnd) == 0 { return 1; }
        let mut class_buf = [0u16; 64];
        let n = GetClassNameW(hwnd, class_buf.as_mut_ptr(), class_buf.len() as i32);
        if n <= 0 { return 1; }
        let class = String::from_utf16_lossy(&class_buf[..n as usize]);
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 { return 1; }
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if n <= 0 { return 1; }
        let title = String::from_utf16_lossy(&buf[..n as usize]).trim().to_string();
        if !is_confirm_dialog(&class, &title) { return 1; }
        ctx.title = Some(title);
        0
    }
    let mut ctx = Ctx { pids, title: None };
    unsafe { EnumWindows(Some(pick), &mut ctx as *mut Ctx as isize); }
    ctx.title
}

#[cfg(not(windows))]
fn visible_dialog_title(_pids: &[u32]) -> Option<String> { None }

/// 执行命令并捕获输出。stdout / stderr 各由独立线程持续读空，避免长升级输出写满 64KB 管道把子进程堵死、
/// 造成假超时；主循环 try_wait 轮询超时，超时后先 taskkill /T /F 结束整棵进程树，再 kill / wait 并回收读取线程。
pub fn run_captured(cmd: std::process::Command, timeout_secs: u64, label: &str) -> Result<CapturedOutput, String> {
    run_captured_inner(cmd, timeout_secs, label, false)
}

/// 同 run_captured，但检查子进程树是否弹出可见的确认窗口（#32770 / AlertDialog）并持续超过 5 秒；
/// 命中则结束整棵进程树并返回带窗口标题的错误。仅用于 winget 静默 upgrade，避免安装器等确认时卡到超时。
pub fn run_captured_watch_dialog(cmd: std::process::Command, timeout_secs: u64, label: &str) -> Result<CapturedOutput, String> {
    run_captured_inner(cmd, timeout_secs, label, true)
}

fn run_captured_inner(mut cmd: std::process::Command, timeout_secs: u64, label: &str, watch_dialog: bool) -> Result<CapturedOutput, String> {
    use std::io::Read;
    use std::process::Stdio;
    use std::time::{Duration, Instant};
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("无法启动 {label}：{e}"))?;
    let stdout = child.stdout.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            buf
        })
    });
    let stderr = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            buf
        })
    });
    let start = Instant::now();
    let timeout = Duration::from_secs(timeout_secs);
    let mut dialog: Option<(String, Instant)> = None;
    let waited = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {
                if start.elapsed() >= timeout {
                    kill_process_tree(child.id());
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(format!("{label} 执行超时（{timeout_secs} 秒），已结束本次升级进程"));
                }
                if watch_dialog {
                    match visible_dialog_title(&descendant_pids(child.id())) {
                        Some(title) => {
                            let since = match &dialog {
                                Some((t, since)) if *t == title => *since,
                                _ => Instant::now(),
                            };
                            if since.elapsed() >= Duration::from_secs(5) {
                                kill_process_tree(child.id());
                                let _ = child.kill();
                                let _ = child.wait();
                                break Err(format!("{label} 弹出窗口等待确认（{title}），已结束本次升级进程"));
                            }
                            dialog = Some((title, since));
                        }
                        None => dialog = None,
                    }
                }
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(format!("{label} 执行失败：{e}"));
            }
        }
    };
    let stdout = stdout.and_then(|h| h.join().ok()).unwrap_or_default();
    let stderr = stderr.and_then(|h| h.join().ok()).unwrap_or_default();
    let status = waited?;
    Ok(CapturedOutput {
        success: status.success(),
        code: status.code(),
        stdout: String::from_utf8_lossy(&stdout).to_string(),
        stderr: String::from_utf8_lossy(&stderr).to_string(),
    })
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


/// 让任务栏按钮用上 exe 的图标。CPUI/winit 只设置窗口小图标，而且任务栏按钮在创建时
/// 就读取大图标；之后单独补 WM_SETICON 在高分屏下不一定被任务栏认。这里在进程内完成：
/// 1) 从 exe 内嵌图标资源（ID 1）取 256 像素大图，设置 ICON_BIG / ICON_SMALL 和窗口类图标；
/// 2) 用 ITaskbarList 先删后加任务栏按钮，让资源管理器重新读取图标。
/// 找不到可见主窗口时返回 false（比如 --tray 隐藏启动），调用方下一帧再试。
#[cfg(windows)]
pub fn apply_taskbar_icon_from_exe() -> bool {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::core::GUID;
    use windows_sys::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::Shell::ExtractIconExW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible, LoadImageW,
        SendMessageW, SetClassLongPtrW, GCLP_HICON, GCLP_HICONSM, ICON_BIG, ICON_SMALL, IMAGE_ICON,
        WM_SETICON,
    };

    struct Ctx { pid: u32, hwnd: *mut c_void }
    unsafe extern "system" fn pick(hwnd: *mut c_void, lparam: isize) -> i32 {
        let ctx = &mut *(lparam as *mut Ctx);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == ctx.pid && ctx.hwnd.is_null() && IsWindowVisible(hwnd) != 0 && GetWindowTextLengthW(hwnd) > 0 {
            ctx.hwnd = hwnd;
        }
        1
    }
    let mut ctx = Ctx { pid: unsafe { GetCurrentProcessId() }, hwnd: std::ptr::null_mut() };
    unsafe { EnumWindows(Some(pick), &mut ctx as *mut Ctx as isize) };
    let hwnd = ctx.hwnd;
    if hwnd.is_null() { return false; }

    // winresource 把图标写成资源 ID 1；优先取 256 像素版本，175% 这类高分屏下任务栏才有足够大的图。
    let hinstance = unsafe { GetModuleHandleW(std::ptr::null()) };
    let mut big: *mut c_void = std::ptr::null_mut();
    for size in [256i32, 128, 64, 48, 32] {
        big = unsafe { LoadImageW(hinstance, 1usize as *const u16, IMAGE_ICON, size, size, 0) };
        if !big.is_null() { break; }
    }
    let mut small: *mut c_void = std::ptr::null_mut();
    if big.is_null() {
        if let Ok(exe) = std::env::current_exe() {
            let wide: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
            let mut large: *mut c_void = std::ptr::null_mut();
            let count = unsafe { ExtractIconExW(wide.as_ptr(), 0, &mut large, &mut small, 1) };
            if count > 0 && !large.is_null() { big = large; }
        }
    }
    if big.is_null() { return false; }
    if small.is_null() { small = big; }
    unsafe {
        SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, big as isize);
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, small as isize);
        SetClassLongPtrW(hwnd, GCLP_HICON, big as isize);
        SetClassLongPtrW(hwnd, GCLP_HICONSM, small as isize);
    }

    // 任务栏按钮创建时就取了图标；补设之后让资源管理器删掉再加一次标签页，重新读取图标。
    #[repr(C)]
    struct TaskbarListVtbl {
        query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        hr_init: unsafe extern "system" fn(*mut c_void) -> i32,
        add_tab: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
        delete_tab: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
        activate_tab: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
        set_active_alt: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    }
    #[repr(C)]
    struct TaskbarList { vtbl: *const TaskbarListVtbl }
    const CLSID_TASKBAR_LIST: GUID = GUID::from_u128(0x56fdf344_fd6d_11d0_958a_006097c9a090);
    const IID_ITASKBAR_LIST: GUID = GUID::from_u128(0x56fdf342_fd6d_11d0_958a_006097c9a090);
    unsafe {
        let mut obj: *mut c_void = std::ptr::null_mut();
        let hr = CoCreateInstance(&CLSID_TASKBAR_LIST, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &IID_ITASKBAR_LIST, &mut obj);
        if hr >= 0 && !obj.is_null() {
            let list = &*(obj as *const TaskbarList);
            let vtbl = &*list.vtbl;
            if (vtbl.hr_init)(obj) >= 0 {
                let _ = (vtbl.delete_tab)(obj, hwnd);
                let _ = (vtbl.add_tab)(obj, hwnd);
            }
            (vtbl.release)(obj);
        }
    }
    true
}


/// 登记当前用户的 AppUserModelID（任务栏、通知按它取名字和图标），图标指向安装目录里的 stackdeck.ico。
pub fn ensure_app_identity(icon_path: &str) {
    let key = r"Software\Classes\AppUserModelId\com.stackdeck.app";
    let _ = crate::registry::set_str("HKCU", key, "DisplayName", "StackDeck");
    if !icon_path.is_empty() && std::path::Path::new(icon_path).is_file() {
        let _ = crate::registry::set_str("HKCU", key, "IconUri", icon_path);
    }
}

/// 通知外壳图标/快捷方式已变化，并让 ie4uinit 重建图标缓存（不重启资源管理器）。
pub fn refresh_shell_icon_cache() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
        SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null());
    }
    for args in [["-show"], ["-ClearIconCache"]] {
        let _ = quiet_command("ie4uinit").args(args)
            .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
    }
}

/// 当前进程是否以管理员身份运行；提权状态下重启资源管理器会让它提权，修复流程据此决定跳过重启。
#[cfg(windows)]
pub fn is_elevated() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 { return false; }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut size = 0u32;
        let ok = GetTokenInformation(token, TokenElevation, &mut elevation as *mut _ as *mut core::ffi::c_void, std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut size);
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

#[cfg(not(windows))]
pub fn is_elevated() -> bool { false }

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

    #[test]
    fn run_captured_drains_large_output_and_returns_exit_code() {
        // 200KB 输出远超 64KB 管道缓冲：必须由读取线程持续排空，否则子进程写满管道后卡死
        let out = run_captured(quiet_powershell("[Console]::Out.Write(('x' * 200000))"), 30, "powershell").unwrap();
        assert!(out.success);
        assert_eq!(out.stdout.len(), 200000);
        let mut fail = quiet_command("cmd");
        fail.args(["/C", "echo oops & exit /b 3"]);
        let out = run_captured(fail, 30, "cmd").unwrap();
        assert!(!out.success);
        assert_eq!(out.code, Some(3));
        assert!(out.stdout.to_lowercase().contains("oops"));
    }

    #[test]
    fn run_captured_timeout_kills_tree_and_mentions_label() {
        let err = run_captured(quiet_powershell("Start-Sleep -Seconds 30"), 1, "winget").unwrap_err();
        assert_eq!(err, "winget 执行超时（1 秒），已结束本次升级进程");
    }

    #[test]
    fn confirm_dialog_matches_class_and_nonempty_title() {
        assert!(is_confirm_dialog("#32770", "Wechat2013"));
        assert!(is_confirm_dialog("AlertDialog", "提示"));
        assert!(is_confirm_dialog("alertdialog", "x"));
        assert!(!is_confirm_dialog("AlertDialog", "   "));
        assert!(!is_confirm_dialog("Chrome_WidgetWin_1", "Wechat2013"));
        assert!(!is_confirm_dialog("#32770", ""));
    }
}
