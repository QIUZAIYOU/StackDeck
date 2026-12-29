#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! StackDeck's branded setup window. The real installer engine is the signed Tauri NSIS package.
use serde::Serialize;
use std::fs;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const PAYLOAD: &[u8] = include_bytes!("../assets/payload.exe");
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
static BUSY: AtomicBool = AtomicBool::new(false);
static PROGRESS: Mutex<Option<ProgressView>> = Mutex::new(None);

#[derive(Clone, Serialize)]
struct ProgressView { percent: u32, stage: String, title: String, caption: String, state: String, message: String }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SetupState { version: String, target: String, installed_version: Option<String>, mode: String, running: bool, update_flow: bool }

fn default_target() -> String {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(r"AppData\Local")));
    match local {
        Some(dir) => dir.join("Programs").join("StackDeck").to_string_lossy().to_string(),
        None => r"C:\Program Files\StackDeck".to_string(),
    }
}

// 旧版安装器把开发机路径写死成默认值；升级时不再把它当推荐目录，其他自定义目录仍沿用。
fn ui_target(old: &Option<(String, String)>) -> String {
    const LEGACY_TARGET: &str = r"D:\QIAN\StackDeck";
    old.as_ref()
        .map(|x| x.1.trim().trim_matches('"').trim_end_matches(['\\', '/']).to_string())
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case(LEGACY_TARGET))
        .unwrap_or_else(default_target)
}

fn installed() -> Option<(String, String)> {
    let root = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\StackDeck").ok()?;
    let version: String = root.get_value("DisplayVersion").ok()?;
    let location: String = root.get_value("InstallLocation").unwrap_or_default();
    (!version.trim().is_empty()).then_some((version, location.trim_matches('"').to_string()))
}

fn parts(v: &str) -> (u64, u64, u64) {
    let mut i = v.trim_start_matches('v').split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (i.next().unwrap_or(0), i.next().unwrap_or(0), i.next().unwrap_or(0))
}

fn running() -> bool {
    Command::new("tasklist").creation_flags(CREATE_NO_WINDOW).stdout(Stdio::piped()).stderr(Stdio::null()).args(["/FI", "IMAGENAME eq StackDeck.exe", "/NH"]).output().map(|o| String::from_utf8_lossy(&o.stdout).to_lowercase().contains("stackdeck.exe")).unwrap_or(false)
}

#[tauri::command]
fn probe() -> SetupState {
    let old = installed();
    let mode = match old.as_ref().map(|x| x.0.as_str()) {
        None => "install", Some(v) if parts(v) < parts(VERSION) => "update", Some(v) if parts(v) == parts(VERSION) => "repair", _ => "downgrade"
    };
    let target = ui_target(&old);
    let update_flow = std::env::args().any(|a| a.eq_ignore_ascii_case("/UPDATE") || a.eq_ignore_ascii_case("--update"));
    SetupState { version: VERSION.into(), target, installed_version: old.map(|x| x.0), mode: mode.into(), running: running() && !BUSY.load(Ordering::SeqCst), update_flow }
}

fn set_progress(percent: u32, stage: &str, title: &str, caption: &str, state: &str, message: &str) {
    let mut slot = PROGRESS.lock().unwrap_or_else(|e| e.into_inner());
    *slot = Some(ProgressView { percent, stage: stage.into(), title: title.into(), caption: caption.into(), state: state.into(), message: message.into() });
}

#[tauri::command]
fn poll_progress() -> Option<ProgressView> { PROGRESS.lock().unwrap_or_else(|e| e.into_inner()).clone() }

fn stackdeck_subdir(picked: &Path) -> PathBuf {
    if picked.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case("StackDeck")) {
        picked.to_path_buf()
    } else {
        picked.join("StackDeck")
    }
}

#[tauri::command]
async fn pick_folder(current: Option<String>) -> Result<Option<String>, String> {
    let mut dialog = rfd::AsyncFileDialog::new().set_title("选择安装文件夹（会自动加上 StackDeck 子目录）");
    if let Some(dir) = current.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(dir.trim_matches('"'));
        if p.is_dir() {
            dialog = dialog.set_directory(p);
        } else if let Some(parent) = p.parent().filter(|p| p.is_dir()) {
            dialog = dialog.set_directory(parent);
        }
    }
    let Some(handle) = dialog.pick_folder().await else { return Ok(None); };
    let target = ensure_stackdeck_target(handle.path())?;
    Ok(Some(target.to_string_lossy().to_string()))
}

fn ensure_stackdeck_target(picked: &Path) -> Result<PathBuf, String> {
    let target = stackdeck_subdir(picked);
    fs::create_dir_all(&target).map_err(|e| format!("无法创建安装目录 {}：{e}", target.display()))?;
    Ok(target)
}

#[tauri::command]
fn start_install(target: String) -> Result<(), String> {
    if BUSY.swap(true, Ordering::SeqCst) { return Err("安装正在进行中。".into()); }
    let target = target.trim().trim_matches('"').trim_end_matches(['\\', '/']).to_string();
    if target.len() < 4 || !target.chars().nth(1).map(|c| c == ':').unwrap_or(false) {
        BUSY.store(false, Ordering::SeqCst); return Err("请填写带盘符的完整安装目录，例如 C:\\StackDeck。".into());
    }
    if installed().as_ref().is_some_and(|v| parts(&v.0) > parts(VERSION)) {
        BUSY.store(false, Ordering::SeqCst); return Err("这台电脑上的版本比安装程序更新，不能通过它降级。".into());
    }
    set_progress(2, "prepare", "正在准备安装", "正在准备安装文件。", "running", "");
    thread::spawn(move || {
        let result = run_engine(&target);
        match result {
            Ok(()) => {
                set_progress(100, "done", "安装完成", "程序文件、快捷方式和卸载信息已经就位。", "complete", "");
            }
            Err(message) => set_progress(0, "failed", "安装没有完成", "现有安装没有被替换，可以重试或更换目录。", "failed", &message),
        }
        BUSY.store(false, Ordering::SeqCst);
    });
    Ok(())
}

fn run_engine(target: &str) -> Result<(), String> {
    let dir: PathBuf = std::env::temp_dir().join(format!("StackDeck-Setup-{}", std::process::id()));
    fs::create_dir_all(&dir).map_err(|e| format!("无法创建临时安装目录：{e}"))?;
    let exe = dir.join(format!("StackDeck-{VERSION}-engine.exe"));
    fs::write(&exe, PAYLOAD).map_err(|e| format!("无法准备安装引擎：{e}"))?;
    let _ = Command::new("taskkill").creation_flags(CREATE_NO_WINDOW).args(["/IM", "StackDeck.exe", "/T", "/F"]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    set_progress(12, "replace", "正在写入程序文件", "正在安装 StackDeck 的程序与界面资源。", "running", "");
    let mut child = Command::new(&exe)
        .arg("/S").arg("/NS").arg(format!("/D={target}"))
        .stdout(Stdio::null()).stderr(Stdio::null())
        .creation_flags(0x08000000)
        .spawn().map_err(|e| { let _ = fs::remove_dir_all(&dir); format!("无法启动安装引擎：{e}") })?;
    let started = Instant::now();
    let mut last_stage = "";
    loop {
        let finished = child.try_wait().map_err(|e| format!("无法读取安装引擎状态：{e}"))?.is_some();
        let elapsed = started.elapsed().as_millis() as u32;
        let percent = (16 + elapsed / 85).min(88);
        let stage = if elapsed < 600 { "replace" } else if percent < 84 { "register" } else { "verify" };
        if stage != last_stage {
            let (title, caption) = match stage {
                "replace" => ("正在写入程序文件", "正在安装 StackDeck 的程序与界面资源。"),
                "register" => ("正在登记卸载信息", "正在创建快捷方式并写入当前用户的安装信息。"),
                _ => ("正在核对安装结果", "即将核对版本与安装目录。"),
            };
            set_progress(percent, stage, title, caption, "running", "");
            last_stage = stage;
        }
        if finished { break; }
        if elapsed > 120_000 {
            let _ = child.kill(); let _ = fs::remove_dir_all(&dir);
            return Err("安装引擎等待超时。请查看是否还有系统提示，然后重试。".into());
        }
        thread::sleep(Duration::from_millis(120));
    }
    let code = child.wait().map_err(|e| format!("无法读取安装引擎结果：{e}"))?.code().unwrap_or(1);
    let _ = fs::remove_dir_all(&dir);
    if code != 0 { return Err(format!("安装引擎返回错误 {code}。如果目录需要管理员权限，请选择当前用户可写的目录后重试。")); }
    set_progress(94, "verify", "正在核对安装结果", "正在确认登记版本与目标目录。", "running", "");
    match installed() {
        Some((version, _location)) if version == VERSION => Ok(()),
        Some((version, _)) => Err(format!("安装引擎已经退出，但登记版本仍是 {version}，没有核对到 v{VERSION}。原版本可以继续使用。")),
        None => Err("安装引擎已经退出，但没有读到 StackDeck 的安装登记。请重试或更换目录。".into()),
    }
}

#[tauri::command]
fn launch_app(target: String) -> Result<(), String> {
    let exe = PathBuf::from(target.trim_matches('"')).join("StackDeck.exe");
    if !exe.is_file() { return Err("没有找到已安装的 StackDeck.exe。".into()); }
    // no-flash-ok: StackDeck.exe 是 GUI 子系统，不创建控制台窗口
    Command::new(&exe).spawn().map(|_| ()).map_err(|e| format!("无法启动 StackDeck：{e}"))
}

#[tauri::command]
fn close_setup(app: AppHandle) { app.exit(0); }

#[tauri::command]
fn reset_gate() { BUSY.store(false, Ordering::SeqCst); PROGRESS.lock().unwrap_or_else(|e| e.into_inner()).take(); }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stackdeck_subdir_appends_dedupes_and_creates() {
        assert_eq!(stackdeck_subdir(Path::new(r"D:\Apps")), PathBuf::from(r"D:\Apps\StackDeck"));
        assert_eq!(stackdeck_subdir(Path::new(r"D:\Apps\StackDeck")), PathBuf::from(r"D:\Apps\StackDeck"));
        assert_eq!(stackdeck_subdir(Path::new(r"D:\Apps\stackdeck")), PathBuf::from(r"D:\Apps\stackdeck"));
        assert_eq!(stackdeck_subdir(Path::new(r"D:\")), PathBuf::from(r"D:\StackDeck"));
        let base = std::env::temp_dir().join(format!("stackdeck-setup-target-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        let parent = base.join("Apps");
        fs::create_dir_all(&parent).unwrap();
        let target = ensure_stackdeck_target(&parent).unwrap();
        assert_eq!(target, parent.join("StackDeck"));
        assert!(target.is_dir(), "StackDeck subdirectory must be created");
        let again = ensure_stackdeck_target(&target).unwrap();
        assert_eq!(again, target, "existing StackDeck dir must not be nested twice");
        let _ = fs::remove_dir_all(&base);
    }
}

fn main() {
    // 本机脚本更新走 --silent；不改变应用内更新默认弹出的自定义安装界面。
    if std::env::args().any(|a| a.eq_ignore_ascii_case("--silent") || a.eq_ignore_ascii_case("/S")) {
        let target = installed().map(|(_, location)| location).filter(|s| !s.trim().is_empty()).unwrap_or_else(default_target);
        if installed().as_ref().is_some_and(|v| parts(&v.0) > parts(VERSION)) { std::process::exit(2); }
        match run_engine(&target) {
            Ok(()) => std::process::exit(0),
            Err(message) => {
                let _ = fs::write(std::env::temp_dir().join("StackDeck-Setup-silent-error.txt"), &message);
                std::process::exit(1);
            }
        }
    }
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![probe, start_install, poll_progress, pick_folder, launch_app, close_setup, reset_gate])
        .setup(|app| {
            if let Some(win) = app.get_webview_window("setup") { let _ = win.show(); let _ = win.set_focus(); }
            Ok(())
        })
        .run(tauri::generate_context!()).expect("failed to run StackDeck Setup");
}
