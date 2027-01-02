#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! StackDeck 安装器：把内嵌的 stackdeck.exe 写到目标目录，登记卸载信息、快捷方式，并支持静默升级与卸载。
use cpui::{App, Color, FileDialog, IconName, Options, Theme, Ui};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use winreg::enums::{HKEY_CURRENT_USER, KEY_WRITE};
use winreg::RegKey;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const PAYLOAD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/payload.exe"));
const ICON_BYTES: &[u8] = include_bytes!("../assets/icon.ico");
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\StackDeck";
const SILENT_ERROR_FILE: &str = "StackDeck-Setup-silent-error.txt";

#[derive(Default)]
struct SetupTheme;
fn theme() -> Theme {
    let mut t = Theme::dark();
    t.background = Color::hex(0x0D1714);
    t.foreground = Color::hex(0xEAF2EE);
    t.surface = Color::hex(0x121F1A);
    t.muted = Color::hex(0x17261F);
    t.muted_foreground = Color::hex(0x8FA69B);
    t.border = Color::hex(0x24382F);
    t.border_strong = Color::hex(0x345044);
    t.accent = Color::hex(0x0F9B6E);
    t.accent_hover = Color::hex(0x13B681);
    t.accent_active = Color::hex(0x0A7554);
    t.accent_foreground = Color::hex(0x06231A);
    t.radius = 9.0;
    t.radius_lg = 13.0;
    t.radius_sm = 6.0;
    t.control_height = 34.0;
    t.control_height_lg = 40.0;
    t.font_size = 14.0;
    t.font_size_heading = 18.0;
    t.font_size_title = 23.0;
    t.spacing = 8.0;
    t
}

fn rail_theme() -> Theme {
    let mut t = Theme::dark();
    t.background = Color::hex(0x0D1A16);
    t.surface = Color::hex(0x13251E);
    t.muted = Color::hex(0x13251E);
    t.foreground = Color::hex(0xD9E6DF);
    t.muted_foreground = Color::hex(0x93ADA1);
    t.accent = Color::hex(0x35E0A4);
    t.accent_foreground = Color::hex(0x06231A);
    t
}

fn default_target() -> String {
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(r"AppData\Local")));
    match local {
        Some(dir) => dir.join("Programs").join("StackDeck").to_string_lossy().to_string(),
        None => r"C:\Program Files\StackDeck".to_string(),
    }
}

fn installed() -> Option<(String, String)> {
    let root = RegKey::predef(HKEY_CURRENT_USER).open_subkey(UNINSTALL_KEY).ok()?;
    let version: String = root.get_value("DisplayVersion").ok()?;
    let location: String = root.get_value("InstallLocation").unwrap_or_default();
    (!version.trim().is_empty()).then_some((version, location.trim_matches('"').to_string()))
}

fn parts(v: &str) -> (u64, u64, u64) {
    let mut i = v.trim_start_matches('v').split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (i.next().unwrap_or(0), i.next().unwrap_or(0), i.next().unwrap_or(0))
}

fn stackdeck_subdir(picked: &Path) -> PathBuf {
    if picked.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case("StackDeck")) {
        picked.to_path_buf()
    } else {
        picked.join("StackDeck")
    }
}

fn normalize_target(raw: &str) -> Result<PathBuf, String> {
    let s = raw.trim().trim_matches('"').trim_end_matches(['\\', '/']).to_string();
    if s.len() < 4 || !s.chars().nth(1).map(|c| c == ':').unwrap_or(false) {
        return Err("请填写带盘符的完整安装目录，例如 C:\\StackDeck。".into());
    }
    let p = PathBuf::from(&s);
    if p.parent().is_none() { return Err("安装目录不能是盘符根目录。".into()); }
    Ok(p)
}

fn page_ps(s: &str) -> String { s.replace('\'', "''") }

fn create_shortcuts(target: &Path) -> Result<(), String> {
    let exe = target.join("stackdeck.exe").to_string_lossy().to_string();
    let dir = target.to_string_lossy().to_string();
    let script = format!(
        "$ErrorActionPreference='Stop'; $ws = New-Object -ComObject WScript.Shell; \
$desk = Join-Path ([Environment]::GetFolderPath('Desktop')) 'StackDeck.lnk'; \
$outer = Join-Path ([Environment]::GetFolderPath('Programs')) 'StackDeck.lnk'; \
$start = Join-Path ([Environment]::GetFolderPath('Programs')) 'StackDeck'; \
$inner = Join-Path $start 'StackDeck.lnk'; \
Remove-Item -LiteralPath $desk,$outer,$inner -Force -ErrorAction SilentlyContinue; \
New-Item -ItemType Directory -Force -Path $start | Out-Null; \
foreach ($p in @($desk,$inner)) {{ $l = $ws.CreateShortcut($p); $l.TargetPath = '{exe}'; $l.WorkingDirectory = '{dir}'; $l.IconLocation = '{exe},0'; $l.Save() }}",
        exe = page_ps(&exe), dir = page_ps(&dir)
    );
    let out = stackcore::util::quiet_powershell(&script).output().map_err(|e| format!("无法创建快捷方式：{e}"))?;
    if !out.status.success() {
        return Err(format!("创建快捷方式失败：{}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(())
}

fn remove_shortcuts(target: &Path) {
    let script = format!(
        "$ErrorActionPreference='SilentlyContinue'; \
$desk = [Environment]::GetFolderPath('Desktop'); Remove-Item -LiteralPath (Join-Path $desk 'StackDeck.lnk') -Force -ErrorAction SilentlyContinue; \
$start = Join-Path ([Environment]::GetFolderPath('Programs')) 'StackDeck'; Remove-Item -LiteralPath $start -Recurse -Force -ErrorAction SilentlyContinue; \
Remove-Item -LiteralPath '{}' -Force -ErrorAction SilentlyContinue",
        page_ps(&target.to_string_lossy())
    );
    let _ = stackcore::util::quiet_powershell(&script).output();
}

fn write_registry(target: &Path) -> Result<(), String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu.create_subkey(UNINSTALL_KEY).map_err(|e| e.to_string())?;
    let dir = target.to_string_lossy().to_string();
    let exe = target.join("stackdeck.exe").to_string_lossy().to_string();
    let uninst = target.join("uninstall.exe").to_string_lossy().to_string();
    key.set_value("DisplayName", &"StackDeck".to_string()).map_err(|e| e.to_string())?;
    key.set_value("DisplayVersion", &VERSION.to_string()).map_err(|e| e.to_string())?;
    key.set_value("Publisher", &"StackDeck".to_string()).map_err(|e| e.to_string())?;
    key.set_value("InstallLocation", &dir).map_err(|e| e.to_string())?;
    key.set_value("DisplayIcon", &exe).map_err(|e| e.to_string())?;
    key.set_value("UninstallString", &format!("\"{}\"", uninst)).map_err(|e| e.to_string())?;
    key.set_value("QuietUninstallString", &format!("\"{}\" --uninstall", uninst)).map_err(|e| e.to_string())?;
    key.set_value("NoModify", &1u32).map_err(|e| e.to_string())?;
    key.set_value("NoRepair", &1u32).map_err(|e| e.to_string())?;
    let icon = target.join("stackdeck.ico");
    if icon.is_file() {
        if let Ok((aid, _)) = hkcu.create_subkey(r"Software\Classes\AppUserModelId\com.stackdeck.app") {
            let _ = aid.set_value("DisplayName", &"StackDeck".to_string());
            let _ = aid.set_value("IconUri", &icon.to_string_lossy().to_string());
        }
    }
    Ok(())
}

fn process_running() -> bool {
    match stackcore::util::quiet_command("tasklist")
        .args(["/FI", "IMAGENAME eq StackDeck.exe", "/NH"])
        .stdout(Stdio::piped()).stderr(Stdio::null()).output()
    {
        Ok(o) => String::from_utf8_lossy(&o.stdout).to_lowercase().contains("stackdeck.exe"),
        Err(_) => false,
    }
}

/// 结束正在运行的 StackDeck（不能加 /T：自更新时安装器是它的子进程，/T 会连安装器一起杀掉）。
fn kill_running() {
    for _ in 0..25 {
        let _ = stackcore::util::quiet_command("taskkill")
            .args(["/IM", "StackDeck.exe", "/F"])
            .stdout(Stdio::null()).stderr(Stdio::null()).status();
        std::thread::sleep(Duration::from_millis(200));
        if !process_running() { break; }
    }
    std::thread::sleep(Duration::from_millis(200));
}

/// 旧程序刚退出时文件句柄可能短暂未释放，重试替换并周期性重新结束进程。
fn replace_with_retry(tmp: &Path, exe_dst: &Path) -> Result<(), String> {
    let mut last_err = String::new();
    for attempt in 0..40 {
        if attempt == 8 || attempt == 20 { kill_running(); }
        match fs::remove_file(exe_dst) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => { last_err = e.to_string(); std::thread::sleep(Duration::from_millis(200)); continue; }
        }
        match fs::rename(tmp, exe_dst) {
            Ok(()) => return Ok(()),
            Err(e) => { last_err = e.to_string(); std::thread::sleep(Duration::from_millis(200)); }
        }
    }
    Err(format!("原程序文件被占用，无法替换：{last_err}"))
}

#[derive(Clone, Debug)]
enum InstallEvent { Progress(u32, String), Done(Result<(), String>) }

fn install_payload(target: &Path, progress: impl Fn(u32, &str) + Send + 'static) -> Result<(), String> {
    if PAYLOAD.is_empty() { return Err("安装器没有内嵌程序文件，请先构建 stackdeck 并通过发布脚本重新生成安装器。".into()); }
    progress(5, "正在准备安装目录");
    fs::create_dir_all(target).map_err(|e| format!("无法创建安装目录 {}：{e}", target.display()))?;
    progress(16, "正在写入程序文件");
    let exe_dst = target.join("stackdeck.exe");
    let tmp = target.join("stackdeck.exe.new");
    // 先写新文件再结束旧进程：目录不可写或写入失败时旧进程还活着，不会出现「旧版退出、新版没装成」。
    fs::write(&tmp, PAYLOAD).map_err(|e| format!("无法写入程序文件：{e}"))?;
    kill_running();
    replace_with_retry(&tmp, &exe_dst)?;
    progress(42, "正在写入卸载程序");
    if let Ok(me) = std::env::current_exe() {
        let uninst = target.join("uninstall.exe");
        if me != uninst {
            let _ = fs::copy(&me, &uninst);
        }
    }
    let _ = fs::write(target.join("stackdeck.ico"), ICON_BYTES);
    progress(60, "正在创建快捷方式");
    create_shortcuts(target)?;
    progress(78, "正在登记卸载信息");
    write_registry(target)?;
    progress(94, "正在核对安装结果");
    let ok = installed().map(|(v, _)| v == VERSION).unwrap_or(false);
    if !ok { return Err(format!("安装文件已写入，但没有在注册表中核对到 v{VERSION}。")); }
    stackcore::util::refresh_shell_icon_cache();
    progress(100, "安装完成");
    Ok(())
}

fn launch_app(target: &Path) -> Result<(), String> {
    let exe = target.join("stackdeck.exe");
    if !exe.is_file() { return Err("没有找到已安装的 stackdeck.exe。".into()); }
    stackcore::util::quiet_command(&exe).spawn().map(|_| ()).map_err(|e| format!("无法启动 StackDeck：{e}"))
}

fn uninstall() -> Result<(), String> {
    let Some((_, location)) = installed() else { return Ok(()); };
    let target = normalize_target(&location)?;
    kill_running();
    remove_shortcuts(&target);
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let _ = hkcu.delete_subkey_all(UNINSTALL_KEY);
    let _ = hkcu.delete_subkey_all(r"Software\Classes\AppUserModelId\com.stackdeck.app");
    let _ = hkcu.delete_subkey_all(r"Software\Classes\AppUserModelId\stackdeck");
    for f in ["stackdeck.exe", "uninstall.exe", "stackdeck.exe.new", "stackdeck.ico"] {
        let p = target.join(f);
        if p.exists() { let _ = fs::remove_file(p); }
    }
    // 让调用进程退出后再清掉目录（卸载器自身正在运行，不能直接删除自己）。
    let dir = target.to_string_lossy().to_string();
    let cmd = format!("/C ping -n 2 127.0.0.1 >nul & rmdir /s /q \"{}\"", dir);
    let _ = stackcore::util::quiet_command("cmd").args(["/C", &cmd]).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    Ok(())
}

struct SetupApp {
    version: String,
    target: String,
    installed: Option<(String, String)>,
    mode: String,
    update_flow: bool,
    stage: u8,
    progress: u32,
    stage_text: String,
    rx: Option<Receiver<InstallEvent>>,
    tx: Option<Sender<InstallEvent>>,
    error: String,
    auto_started: bool,
    busy: bool,
}

impl SetupApp {
    fn probe() -> Self {
        let old = installed();
        let mode = match old.as_ref().map(|x| x.0.as_str()) {
            None => "install",
            Some(v) if parts(v) < parts(VERSION) => "update",
            Some(v) if parts(v) == parts(VERSION) => "repair",
            _ => "downgrade",
        }.to_string();
        let target = old.as_ref().map(|x| x.1.clone()).filter(|s| !s.trim().is_empty()).unwrap_or_else(default_target);
        let update_flow = std::env::args().any(|a| a.eq_ignore_ascii_case("--update") || a.eq_ignore_ascii_case("/UPDATE"));
        Self {
            version: VERSION.into(),
            target,
            installed: old,
            mode,
            update_flow,
            stage: 0,
            progress: 0,
            stage_text: "准备安装".into(),
            rx: None,
            tx: None,
            error: String::new(),
            auto_started: false,
            busy: false,
        }
    }

    fn start_install(&mut self, ui: &mut Ui<'_>) {
        if self.busy { return; }
        let target = match normalize_target(&self.target) { Ok(p) => p, Err(e) => { self.error = e; self.stage = 3; return; } };
        if self.mode == "downgrade" {
            self.error = "这台电脑上的版本比安装程序更新，不能通过它降级。".into();
            self.stage = 3;
            return;
        }
        self.busy = true;
        self.stage = 1;
        self.progress = 0;
        self.stage_text = "准备安装".into();
        let (tx, rx) = channel();
        self.tx = Some(tx.clone());
        self.rx = Some(rx);
        let waker = ui.waker();
        std::thread::spawn(move || {
            let tx2 = tx.clone();
            let w = waker.clone();
            let r = install_payload(&target, move |p, t| {
                let _ = tx2.send(InstallEvent::Progress(p, t.to_string()));
                w.wake();
            });
            let _ = tx.send(InstallEvent::Done(r));
            waker.wake();
        });
    }

    fn reset(&mut self) {
        self.stage = 0;
        self.progress = 0;
        self.error.clear();
        self.busy = false;
        self.rx = None;
        self.tx = None;
    }

    fn drain(&mut self, ui: &mut Ui<'_>) {
        let events: Vec<InstallEvent> = match &self.rx {
            Some(rx) => rx.try_iter().collect(),
            None => Vec::new(),
        };
        for ev in events {
            match ev {
                InstallEvent::Progress(p, text) => {
                    self.progress = p;
                    self.stage_text = text;
                }
                InstallEvent::Done(Ok(())) => {
                    self.busy = false;
                    self.progress = 100;
                    self.stage = 2;
                    if self.mode == "update" || self.update_flow {
                        let target = PathBuf::from(self.target.trim());
                        if launch_app(&target).is_ok() { ui.quit(); return; }
                    }
                }
                InstallEvent::Done(Err(e)) => {
                    self.busy = false;
                    self.error = e;
                    self.stage = 3;
                }
            }
        }
        if self.busy {
            ui.request_repaint_after(Duration::from_millis(100));
        }
    }
}

impl App for SetupApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.drain(ui);
        if self.update_flow && !self.auto_started && self.stage == 0 && self.mode != "downgrade" {
            self.auto_started = true;
            self.start_install(ui);
        }
        if let Some(paths) = ui.file_dialog_result("pick_folder").map(|p| p.to_vec()) {
            if let Some(path) = paths.first() {
                let sub = stackdeck_subdir(path);
                let _ = fs::create_dir_all(&sub);
                self.target = sub.to_string_lossy().to_string();
            }
        }
        let t = ui.theme();
        ui.row().fill().bg(t.background).items_stretch().children(|ui| {
            ui.with_theme(rail_theme(), |ui| {
                ui.column().w(188.0).h_fill().bg(Color::hex(0x0D1A16)).p(18.0).gap(8.0).children(|ui| {
                    ui.text("StackDeck").font_semibold().text_size(18.0);
                    ui.text("栈台 · 软件管家").text_sm().muted();
                    ui.spacer();
                    ui.text("安装程序").text_sm().muted();
                    ui.text("装进来的每一样，都留一份底。").text_size(15.0).font_semibold();
                    ui.spacer();
                    ui.text(format!("Windows · v{}", self.version)).text_sm().mono().muted();
                });
            });
            ui.column().w_fill().h_fill().p(26.0).gap(10.0).children(|ui| {
                match self.stage {
                    0 => {
                        let (title, lede, btn) = match self.mode.as_str() {
                            "repair" => ("修复 StackDeck 的安装。", "会重新写入当前版本的程序文件，原有数据目录和记录不会删除。", "修复安装"),
                            "update" => ("把 StackDeck 升到新版本。", "安装会替换程序文件并保留数据目录里的记录，更新完成后会自动启动新版。", "升级"),
                            _ => ("先把 StackDeck 装到这台电脑上。", "装好之后它会扫描已安装的程序、核对更新源，并保留可回滚的操作记录。", "安装"),
                        };
                        ui.text("安装程序").text_sm().muted();
                        ui.title(title);
                        ui.text(lede).muted();
                        ui.row().w_fill().gap(8.0).items_end().children(|ui| {
                            ui.column().w_fill().gap(3.0).children(|ui| {
                                ui.text("安装位置").text_sm().muted();
                                ui.text_input(&mut self.target).placeholder("例如 C:\\StackDeck");
                            });
                            if ui.button("选择文件夹…").outline().icon(IconName::Folder).clicked() {
                                ui.show_file_dialog("pick_folder", FileDialog::open_folder().title("选择安装文件夹（会自动加上 StackDeck 子目录）"));
                            }
                        });
                        let note = match &self.installed {
                            Some((v, _)) if self.mode == "downgrade" => format!("已安装 v{v} 比安装程序 v{} 更新，不能降级。", self.version),
                            Some((v, _)) if self.mode == "repair" => format!("已安装 v{v}，将重新安装 v{}。", self.version),
                            Some((v, _)) => format!("已安装 v{v}，将升级到 v{}。", self.version),
                            None => format!("这是第一次安装 v{}。", self.version),
                        };
                        ui.alert(note).warning();
                        ui.text("程序和界面写入安装目录，数据保存在安装目录的 data 下；覆盖安装不会清掉原有记录。").text_sm().muted();
                        ui.spacer();
                        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                            if ui.button(btn).primary().icon(IconName::Download).disabled(self.mode == "downgrade" || self.busy).clicked() {
                                self.start_install(ui);
                            }
                            if ui.button("取消").outline().clicked() { ui.request_close(); }
                        });
                    }
                    1 => {
                        ui.text("安装程序").text_sm().muted();
                        ui.title(if self.progress >= 100 { "正在完成安装" } else { "正在写入程序文件" });
                        ui.text(format!("正在安装 StackDeck 的 {}（{}%）", self.stage_text, self.progress)).muted();
                        ui.progress(self.progress as f64 / 100.0);
                        let steps = ["准备安装目录", "写入程序与界面资源", "登记卸载信息与快捷方式", "核对版本与安装目录"];
                        let cur = (self.progress / 26).min(3) as usize;
                        for (i, s) in steps.iter().enumerate() {
                            let state = if i < cur || self.progress >= 100 { "完成" } else if i == cur { "进行中" } else { "" };
                            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                                let _ = ui.icon(if state == "完成" { IconName::Check } else { IconName::Circle }).size(14.0).text_color(Color::hex(0x35E0A4));
                                ui.text(format!("{}. {}", i + 1, s)).text_sm();
                                ui.spacer();
                                ui.text(state).text_sm().muted();
                            });
                        }
                        ui.text("安装期间请不要打开 StackDeck。关闭这个窗口不会停止已经开始的安装。").text_sm().muted();
                    }
                    2 => {
                        ui.text("安装程序").text_sm().muted();
                        ui.title("装好了，StackDeck 已经就位。");
                        ui.text(format!("程序和界面资源已经写入这台电脑，原来的记录保留在数据目录里。"));
                        for line in [format!("StackDeck v{} · {}", self.version, self.target), "可以从开始菜单、桌面快捷方式或程序目录启动。".to_string(), "设置里的「更新」可以检查项目的新版本并校验签名。".to_string()] {
                            ui.row().w_fill().gap(6.0).items_center().children(|ui| { let _ = ui.icon(IconName::Check).size(14.0).text_color(Color::hex(0x35E0A4)); ui.text(line).text_sm(); });
                        }
                        ui.spacer();
                        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                            if ui.button("启动 StackDeck").primary().icon(IconName::Play).clicked() {
                                let _ = launch_app(&PathBuf::from(self.target.trim()));
                                ui.quit();
                            }
                            if ui.button("关闭").outline().clicked() { ui.request_close(); }
                        });
                    }
                    _ => {
                        ui.text("安装程序").text_sm().muted();
                        ui.title("这次没有装成。");
                        ui.alert(&self.error).danger().title("安装失败");
                        ui.text("现有安装没有被替换。读完原因后可以重试，或者换一个当前用户能写入的目录。").text_sm().muted();
                        ui.spacer();
                        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                            if ui.button("重试").primary().icon(IconName::Refresh).clicked() { self.reset(); }
                            if ui.button("关闭").outline().clicked() { ui.request_close(); }
                        });
                    }
                }
            });
        });
    }
}

fn silent_target() -> String {
    installed().map(|(_, location)| location).filter(|s| !s.trim().is_empty()).unwrap_or_else(default_target)
}

fn main() -> Result<(), cpui::Error> {
    let args: Vec<String> = std::env::args().collect();
    let has = |names: &[&str]| args.iter().any(|a| names.iter().any(|n| a.eq_ignore_ascii_case(n)));
    let silent = has(&["--silent", "/S"]);
    // 安装器需要结束默认以管理员身份运行的 StackDeck 并替换安装目录里的文件：启动时同样先提权（保留原参数）。
    if !stackcore::elevation::is_elevated() && !args.iter().any(|a| a == "--no-elevate") {
        if let Ok(exe) = std::env::current_exe() {
            let rest: Vec<String> = args.iter().skip(1).filter(|a| a.as_str() != "--no-elevate").cloned().collect();
            let joined = rest.iter().map(|a| {
                if a.contains(' ') || a.contains('"') { format!("\"{}\"", a.replace('"', "\\\"")) } else { a.clone() }
            }).collect::<Vec<_>>().join(" ");
            if stackcore::util::run_as_admin_args(&exe.to_string_lossy(), &joined) { std::process::exit(0); }
            if silent {
                let _ = fs::write(std::env::temp_dir().join(SILENT_ERROR_FILE), "需要管理员权限才能结束正在运行的 StackDeck 并替换安装文件，但提权请求被取消或失败。");
                std::process::exit(1);
            }
        }
    }
    if has(&["--uninstall", "/UNINSTALL"]) {
        match uninstall() {
            Ok(()) => std::process::exit(0),
            Err(e) => { let _ = fs::write(std::env::temp_dir().join(SILENT_ERROR_FILE), &e); std::process::exit(1); }
        }
    }
    if has(&["--silent", "/S"]) {
        let _ = fs::remove_file(std::env::temp_dir().join(SILENT_ERROR_FILE));
        let target_raw = silent_target();
        if installed().as_ref().is_some_and(|v| parts(&v.0) > parts(VERSION)) { std::process::exit(2); }
        let target = match normalize_target(&target_raw) { Ok(p) => p, Err(e) => { let _ = fs::write(std::env::temp_dir().join(SILENT_ERROR_FILE), &e); std::process::exit(1); } };
        match install_payload(&target, |_, _| {}) {
            Ok(()) => match launch_app(&target) {
                Ok(()) => std::process::exit(0),
                Err(e) => {
                    let _ = fs::write(std::env::temp_dir().join(SILENT_ERROR_FILE), format!("安装已完成，但无法重新启动 StackDeck：{e}"));
                    std::process::exit(1);
                }
            },
            Err(e) => {
                let _ = fs::write(std::env::temp_dir().join(SILENT_ERROR_FILE), &e);
                std::process::exit(1);
            }
        }
    }
    let mut options = Options::new("StackDeck 安装").size(640.0, 440.0).min_size(600.0, 420.0).centered().theme(theme());
    if let Ok(icon) = cpui::Bitmap::from_png(include_bytes!("../assets/icon.png")) {
        options = options.icon(icon);
    }
    cpui::run(options, SetupApp::probe())
}