#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod notify;
mod pages;
mod repair;
mod theme;
mod updater;

use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use cpui::{Align, App, AppControl, Bitmap, Color, Gradient, IconName, Keymap, Locale, Options, Sizing, Style, Ui, Window};
use cpui_desktop::{Acquired, SingleInstance, Tray, TrayEvent, TrayItem, TrayMenu};
use cpui_notify::{Notification, Notifications};
use stackcore::model::Program;
use stackcore::store::{self, RepoItem, Settings};
use stackcore::uninstall::Residual;
use stackcore::migrate::{Assessment, MigrateProgress, MigrateResult};
use serde_json::Value;

cpui::actions! {
    /// 全局快捷键（Keymap 在 main() 中绑定）。
    pub enum Command {
        /// 聚焦当前页的搜索框。
        Search = "search",
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Discover,
    All,
    Updates,
    Install,
    Uninstall,
    Migrate,
    Drivers,
    Sources,
    Activity,
    History,
    Settings,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Page::Discover => "软件发现",
            Page::All => "全部软件",
            Page::Updates => "可更新",
            Page::Install => "安装与仓库",
            Page::Uninstall => "卸载与残留",
            Page::Migrate => "无损迁移",
            Page::Drivers => "驱动与固件",
            Page::Sources => "更新源",
            Page::Activity => "活动记录",
            Page::History => "历史与回滚",
            Page::Settings => "设置",
        }
    }
}

pub struct Snapshot {
    pub db: store::Db,
    pub programs: Vec<Program>,
    pub repo: Vec<RepoItem>,
    pub pending_notify: Option<(String, String)>,
    pub latest: std::collections::HashMap<String, String>,
}

pub enum Msg {
    Snapshot(Result<Snapshot, String>),
    Feed(Value),
    Search(u64, Value),
    Detail(String, Value),
    Drivers(Result<Value, String>),
    Residuals(Result<Vec<Residual>, String>),
    Assessment(Result<Assessment, String>),
    Migration(Result<MigrateResult, String>),
    MigrationProgress(MigrateProgress),
    Done(Result<String, String>),
    Refresh(Result<String, String>),
    BgChecked(usize),
    SelfUpdateChecked(Result<Option<updater::UpdateInfo>, String>, bool),
    SelfUpdateReady(Result<std::path::PathBuf, String>),
    SelfUpdateInstallerExited(Result<(), String>),
    SelfUpdateProgress { downloaded: u64, total: Option<u64> },
    UpgradeProgress { key: String, done: usize, total: usize, label: String, ok: bool, text: String, running: bool },
    UpgradeBatchDone { summary: String, cancelled: bool },
    SourceGuesses(Vec<(String, String, String)>),
    InstallProgress { repo: String, source_id: String, step: u8, message: String },
    InstallDone { repo: String, program: String, result: Result<String, String> },
    MirrorLatency(Vec<(String, String)>),
    AutostartStatus(String),
    RepairInstall(Result<String, String>),
    SettingsSaved(Result<Settings, String>),
    SourceTest(Result<String, String>),
}

pub struct AppState {
    pub tx: Sender<Msg>,
    pub rx: Receiver<Msg>,
    pub page: Page,
    pub started: bool,
    pub loading: bool,
    pub snapshot_busy: bool,
    pub latest_versions: std::collections::HashMap<String, String>,
    pub waker: Option<cpui::Waker>,
    pub need_reload: bool,
    pub toast: Option<(String, bool)>,
    pub appearance_dirty: bool,
    pub db: store::Db,
    pub programs: Vec<Program>,
    pub repo: Vec<RepoItem>,
    pub drivers: Value,
    pub discover: pages::discover::DiscoveryState,
    pub software: pages::inventory::SoftwareState,
    pub updates: pages::inventory::UpdatesState,
    pub history_page: pages::inventory::HistoryState,
    pub activity: pages::inventory::ActivityState,
    pub install: pages::install::InstallState,
    pub uninstall: pages::manage::UninstallState,
    pub migrate: pages::manage::MigrateState,
    pub drivers_page: pages::manage::DriversState,
    pub sources: pages::sources::SourcesState,
    pub settings_page: pages::settings::SettingsState,
    /// 全局 Ctrl K：置位后由当前页搜索框消费并聚焦，帧末清掉。
    pub focus_search: bool,
    /// 设置自动保存：是否已有保存任务在跑，以及防抖到期时间。
    pub settings_saving: bool,
    pub settings_save_due: Option<Instant>,
    pub self_update: updater::SelfUpdateState,
    pub instance: Option<SingleInstance>,
    pub tray: Option<Tray>,
    pub tray_tried: bool,
    pub taskbar_icon_fixed: bool,
    pub notifications: Option<Result<Notifications, cpui_notify::Error>>,
    pub pending_notify: Option<(String, String)>,
    pub pending_hide: bool,
    pub bg_check_busy: bool,
    pub bg_paused: bool,
    pub next_bg_check: Instant,
}

impl AppState {
    fn new(instance: Option<SingleInstance>) -> Self {
        let (tx, rx) = channel();
        let db = store::load();
        Self {
            tx,
            rx,
            page: Page::Discover,
            started: false,
            loading: false,
            snapshot_busy: false,
            latest_versions: std::collections::HashMap::new(),
            waker: None,
            need_reload: false,
            toast: None,
            appearance_dirty: false,
            db,
            programs: Vec::new(),
            repo: Vec::new(),
            drivers: Value::Null,
            discover: pages::discover::DiscoveryState::default(),
            software: pages::inventory::SoftwareState::default(),
            updates: pages::inventory::UpdatesState::default(),
            history_page: pages::inventory::HistoryState::default(),
            activity: pages::inventory::ActivityState::default(),
            install: pages::install::InstallState::default(),
            uninstall: pages::manage::UninstallState::default(),
            migrate: pages::manage::MigrateState::default(),
            drivers_page: pages::manage::DriversState::default(),
            sources: pages::sources::SourcesState::default(),
            settings_page: pages::settings::SettingsState::default(),
            focus_search: false,
            settings_saving: false,
            settings_save_due: None,
            self_update: updater::SelfUpdateState::default(),
            instance,
            tray: None,
            tray_tried: false,
            taskbar_icon_fixed: false,
            notifications: None,
            pending_notify: None,
            pending_hide: false,
            bg_check_busy: false,
            bg_paused: false,
            next_bg_check: Instant::now() + Duration::from_secs(12),
        }
    }

    pub fn notify(&mut self, text: impl Into<String>, error: bool) {
        self.toast = Some((text.into(), error));
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Snapshot(Ok(s)) => {
                self.loading = false;
                self.snapshot_busy = false;
                self.db = s.db;
                self.programs = s.programs;
                self.repo = s.repo;
                self.latest_versions = s.latest;
                if let Some(n) = s.pending_notify { self.pending_notify = Some(n); }
                self.settings_page.sync(&self.db.settings);
                self.appearance_dirty = true;
            }
            Msg::Snapshot(Err(e)) => {
                self.loading = false;
                self.snapshot_busy = false;
                self.notify(format!("读取本机数据失败：{e}"), true);
            }
            Msg::Feed(v) => self.discover.on_feed(v),
            Msg::Search(seq, v) => self.discover.on_search(seq, v),
            Msg::Detail(repo, v) => self.discover.on_detail(&repo, v),
            Msg::Drivers(r) => {
                self.drivers_page.busy = false;
                match r {
                    Ok(v) => self.drivers = v,
                    Err(e) => self.notify(format!("驱动扫描失败：{e}"), true),
                }
            }
            Msg::Residuals(r) => {
                self.uninstall.busy = false;
                self.uninstall.on_residuals(r);
            }
            Msg::Assessment(r) => {
                self.migrate.busy = false;
                self.migrate.on_assessment(r);
            }
            Msg::MigrationProgress(p) => {
                self.migrate.on_progress(p);
            }
            Msg::Migration(r) => {
                self.migrate.busy = false;
                match r {
                    Ok(res) => {
                        let ok = res.ok;
                        self.migrate.last_log = res.log.clone();
                        self.migrate.last_error = res.error.clone();
                        self.migrate.last_ok = Some(ok);
                        if ok {
                            self.migrate.mark_done();
                            self.notify(format!("迁移完成：搬移 {} 个文件，改写 {} 处引用", res.moved_files, res.rewritten), false);
                        } else {
                            let err_text = res.error.clone().unwrap_or_default();
                            self.migrate.mark_failed(Some(&err_text));
                            self.notify(format!("迁移未完成：{}", res.error.clone().unwrap_or_default()), true);
                        }
                        self.migrate.result = Some(res);
                        self.need_reload = true;
                    }
                    Err(e) => {
                        self.migrate.last_ok = Some(false);
                        self.migrate.last_error = Some(e.clone());
                        self.migrate.last_log = vec![format!("迁移失败：{e}")];
                        self.migrate.mark_failed(Some(&e));
                        self.migrate.result = Some(MigrateResult {
                            ok: false,
                            error: Some(e.clone()),
                            ..Default::default()
                        });
                        self.notify(format!("迁移失败：{e}"), true);
                        self.need_reload = true;
                    }
                }
            }
            Msg::Done(r) => {
                let was_settings_busy = self.settings_page.busy;
                if was_settings_busy { self.settings_page.dirs_ready = false; }
                self.install.busy = false;
                self.uninstall.busy = false;
                self.updates.busy = false;
                self.updates.checking = false;
                self.updates.task_running = false;
                self.updates.task_id.clear();
                self.sources.busy = false;
                self.discover.busy = false;
                self.drivers_page.busy = false;
                self.settings_page.busy = false;
                match r {
                    Ok(text) => {
                        if !text.is_empty() { self.notify(text, false); }
                    }
                    Err(e) => self.notify(e, true),
                }
                self.need_reload = true;
            }
            Msg::UpgradeProgress { key, done, total, label, ok, text, running } => {
                let u = &mut self.updates;
                u.batch_done = done;
                u.batch_total = total;
                u.batch_current = label;
                if running { u.running_key = Some(key); }
                else { u.running_key = None; u.row_progress.insert(key, (ok, text)); }
            }
            Msg::UpgradeBatchDone { summary, cancelled } => {
                let u = &mut self.updates;
                u.batch_running = false;
                u.batch_cancel = None;
                u.running_key = None;
                u.last_summary = Some(summary.clone());
                if !summary.is_empty() { self.notify(summary, cancelled); }
                self.need_reload = true;
            }
            Msg::InstallProgress { repo, source_id, step, message } => {
                if self.discover.install_repo.eq_ignore_ascii_case(&repo) {
                    self.discover.install_step = step;
                    if !source_id.is_empty() { self.discover.install_source_id = source_id; }
                    self.discover.install_message = message;
                }
            }
            Msg::InstallDone { repo, program: _, result } => {
                if self.discover.install_repo.eq_ignore_ascii_case(&repo) {
                    self.discover.installing = false;
                    self.discover.install_source_id.clear();
                    self.discover.install_elapsed = self.discover.install_started.map(|t0| t0.elapsed());
                    match result {
                        Ok(text) => {
                            self.discover.install_status = 2;
                            self.discover.install_step = 4;
                            self.discover.install_message = text.clone();
                            self.discover.install_error.clear();
                            self.notify(text, false);
                        }
                        Err(e) => {
                            self.discover.install_status = 3;
                            self.discover.install_error = e.clone();
                            self.discover.install_message = "安装未完成".into();
                            self.notify(e, true);
                        }
                    }
                    self.need_reload = true;
                }
            }
            Msg::AutostartStatus(text) => { self.settings_page.login_status = text; }
            Msg::RepairInstall(r) => {
                self.settings_page.busy = false;
                self.settings_page.login_status_loaded = false;
                match r {
                    Ok(text) => {
                        self.settings_page.repair_copy = text.clone();
                        self.notify(text, false);
                    }
                    Err(e) => {
                        self.settings_page.repair_copy = format!("修复失败：{e}");
                        self.notify(format!("修复安装信息失败：{e}"), true);
                    }
                }
                self.need_reload = true;
            }
            Msg::SettingsSaved(r) => {
                self.settings_saving = false;
                match r {
                    Ok(saved) => {
                        self.db.settings = saved.clone();
                        self.settings_page.sync(&saved);
                        self.appearance_dirty = true;
                    }
                    Err(e) => self.notify(e, true),
                }
            }
            Msg::MirrorLatency(list) => {
                self.discover.mirror_testing = false;
                self.discover.mirror_latency = list.into_iter().collect();
            }
            Msg::SourceGuesses(list) => {
                self.sources.busy = false;
                let n = list.len();
                self.sources.guesses = list;
                if n == 0 { self.notify("没有猜出可用的更新源".to_string(), false); } else { self.notify(format!("猜出 {} 条候选更新源", n), false); }
            }
            Msg::SourceTest(r) => {
                self.sources.busy = false;
                match r {
                    Ok(text) => {
                        self.sources.test_result = Some((true, text.clone()));
                        self.notify(text, false);
                    }
                    Err(e) => {
                        self.sources.test_result = Some((false, e.clone()));
                        self.notify(e, true);
                    }
                }
            }
            Msg::Refresh(r) => match r {
                Ok(text) => self.notify(text, false),
                Err(e) => self.notify(e, true),
            },
            Msg::BgChecked(n) => {
                self.bg_check_busy = false;
                if n > 0 { self.need_reload = true; }
            }
            Msg::SelfUpdateChecked(res, manual) => {
                self.self_update.busy = false;
                self.self_update.checking = false;
                self.self_update.manual_check = manual;
                match res {
                    Ok(Some(info)) => {
                        let ver = info.version.clone();
                        // 弹窗停留期间会定期重查；同一版本不要重复弹桌面通知。
                        let new_version = self.self_update.available.as_ref().map(|i| i.version.as_str()) != Some(ver.as_str());
                        if self.db.settings.desktop_notify && new_version {
                            self.pending_notify = Some((
                                "StackDeck 有可用更新".into(),
                                format!("新版本 v{} 已发布，可在设置中下载并安装。", ver),
                            ));
                        }
                        self.self_update.status = format!("发现新版本 v{}", ver);
                        self.self_update.error.clear();
                        self.self_update.downloaded = 0;
                        self.self_update.total = None;
                        self.self_update.progress = None;
                        self.self_update.install_after_download = false;
                        if self.self_update.downloaded_version != info.version {
                            self.self_update.downloaded_path = None;
                            self.self_update.downloaded_version.clear();
                        }
                        self.self_update.available = Some(info);
                        if !manual && self.db.settings.update.auto_download {
                            self.self_update.want_download = true;
                        }
                        if manual { self.self_update.show_update_dialog = true; }
                    }
                    Ok(None) => {
                        self.self_update.available = None;
                        self.self_update.downloaded_path = None;
                        self.self_update.downloaded_version.clear();
                        self.self_update.downloaded = 0;
                        self.self_update.total = None;
                        self.self_update.progress = None;
                        self.self_update.install_after_download = false;
                        let ver = env!("CARGO_PKG_VERSION");
                        self.self_update.status = format!("已是最新版本 v{}", ver);
                        if manual { self.notify(format!("已是最新版本 v{}", ver), false); }
                    }
                    Err(e) => {
                        self.self_update.error = e.clone();
                        self.self_update.status = "检查更新失败".into();
                        if manual { self.notify(e, true); }
                    }
                }
            }
            Msg::SelfUpdateProgress { downloaded, total } => {
                self.self_update.downloaded = downloaded;
                self.self_update.total = total;
                self.self_update.progress = total.filter(|t| *t > 0).map(|t| (downloaded.min(t) as f32 / t as f32).clamp(0.0, 1.0));
            }
            Msg::SelfUpdateReady(r) => {
                self.self_update.downloading = false;
                self.self_update.busy = false;
                match r {
                    Ok(path) => {
                        self.self_update.downloaded_path = Some(path);
                        self.self_update.downloaded_version = self.self_update.available.as_ref().map(|i| i.version.clone()).unwrap_or_default();
                        self.self_update.progress = Some(1.0);
                        self.self_update.downloaded = self.self_update.total.unwrap_or(self.self_update.downloaded);
                        self.self_update.status = "更新包已下载并通过签名校验".into();
                        self.self_update.error.clear();
                        self.self_update.install_ready = self.self_update.install_after_download;
                    }
                    Err(e) => {
                        self.self_update.error = e.clone();
                        self.self_update.status = "下载或校验失败".into();
                        self.notify(e, true);
                    }
                }
            }
            Msg::SelfUpdateInstallerExited(r) => {
                self.self_update.installing = false;
                match r {
                    Ok(()) => { self.self_update.status = "更新安装器已完成安装".into(); }
                    Err(e) => {
                        self.self_update.error = e.clone();
                        self.self_update.status = "更新安装器未能完成".into();
                        self.notify(format!("StackDeck 更新未完成：{e}"), true);
                    }
                }
            }
        }
    }
}

pub fn spawn_job(ui: &mut Ui<'_>, tx: &Sender<Msg>, f: impl FnOnce() -> Msg + Send + 'static) {
    let tx = tx.clone();
    let waker = ui.waker();
    std::thread::spawn(move || {
        let msg = f();
        let _ = tx.send(msg);
        waker.wake();
    });
}

pub fn start_self_update_check(ui: &mut Ui<'_>, app: &mut AppState, manual: bool) {
    if app.self_update.busy { return; }
    app.self_update.busy = true;
    app.self_update.checking = true;
    app.self_update.manual_check = manual;
    app.self_update.error.clear();
    app.self_update.status = "正在检查 StackDeck 更新…".into();
    let tx = app.tx.clone();
    let waker = ui.waker();
    std::thread::spawn(move || {
        let r = updater::check_update();
        updater::remember_check();
        let _ = tx.send(Msg::SelfUpdateChecked(r, manual));
        waker.wake();
    });
}

fn spawn_snapshot(ui: &mut Ui<'_>, app: &mut AppState) {
    if app.snapshot_busy { return; }
    app.snapshot_busy = true;
    app.loading = true;
    let tx = app.tx.clone();
    let waker = ui.waker();
    std::thread::spawn(move || {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut db = store::load();
            let programs = stackcore::inventory::list_programs().unwrap_or_default();
            let allow_pre = db.settings.install_prerelease;
            let repo = store::index_repo();
            let mut pending_notify = None;
            let (gh, web, wg, ch, sk) = update_counts(&db);
            let total = gh + web + wg + ch + sk;
            if total > 0 && db.settings.desktop_notify {
                let sig = format!("{total}:{gh}:{web}:{wg}:{ch}:{sk}");
                if sig != db.settings.notify_last_signature {
                    pending_notify = Some((
                        format!("发现 {} 个软件更新", total),
                        format!("GitHub {} · 网页 {} · Winget {} · Chocolatey {} · Scoop {}", gh, web, wg, ch, sk),
                    ));
                    db.settings.notify_last_signature = sig;
                    let _ = store::save(&db);
                }
            }
            let mut latest = std::collections::HashMap::new();
            for p in &programs {
                for s in &db.sources {
                    if s.status != "ok" { continue; }
                    if !allow_pre && s.prerelease { continue; }
                    if stackcore::updates::installed_program_for(s, std::slice::from_ref(p)).is_some()
                        && stackcore::updates::is_newer(&p.version, &s.latest_version)
                    {
                        latest.insert(p.id.clone(), s.latest_version.clone());
                        break;
                    }
                }
            }
            Snapshot { db, programs, repo, pending_notify, latest }
        }));
        let msg = match result {
            Ok(s) => Msg::Snapshot(Ok(s)),
            Err(_) => Msg::Snapshot(Err("刷新本机数据时出现异常".into())),
        };
        let _ = tx.send(msg);
        waker.wake();
    });
}

/// 搜索框右侧的 Ctrl K 键帽：取自 Keymap，保证提示与实际快捷键一致。
pub fn search_kbd(ui: &mut Ui<'_>) {
    let Some(key) = ui.key_for(Command::Search) else { return; };
    let label = key.to_string().replace('+', " ");
    ui.container(Style::row().absolute().right(9.0).top(0.0).bottom(0.0).items_center()).children(|ui| {
        let _ = ui.kbd(label);
    });
}

fn update_counts(db: &store::Db) -> (usize, usize, usize, usize, usize) {
    // 去重后的待升级程序计数：同一程序多个来源只算一次，版本号最高优先，版本相同按 GitHub > Winget > 网页 > Chocolatey > Scoop。
    let allow_pre = db.settings.install_prerelease;
    fn priority(kind: &str) -> u8 { match kind { "GitHub" => 0, "Winget" => 1, "网页" => 2, "Chocolatey" => 3, _ => 4 } }
    let mut best: std::collections::HashMap<String, (&'static str, String)> = std::collections::HashMap::new();
    let mut consider = |program: &str, package_id: &str, local: &str, latest: &str, kind: &'static str, ok: bool| {
        if !ok || local.trim().is_empty() || latest.trim().is_empty() || !stackcore::updates::is_newer(local, latest) { return; }
        if stackcore::store::is_self_text(program) || stackcore::store::is_self_text(package_id) { return; }
        let base = if program.trim().is_empty() { package_id } else { program };
        let key = base.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        let replace = match best.get(&key) {
            None => true,
            Some((cur_kind, cur_latest)) => match stackcore::updates::compare_version(latest, cur_latest) {
                std::cmp::Ordering::Greater => true,
                std::cmp::Ordering::Less => false,
                std::cmp::Ordering::Equal => priority(kind) < priority(cur_kind),
            },
        };
        if replace { best.insert(key, (kind, latest.to_string())); }
    };
    for s in &db.sources { consider(&s.program, &s.repo, &s.local_version, &s.latest_version, "GitHub", s.status == "ok" && (allow_pre || !s.prerelease)); }
    for s in &db.web_sources {
        let program = if s.program.trim().is_empty() { s.name.as_str() } else { s.program.as_str() };
        consider(program, &s.url, &s.local_version, &s.latest_version, "网页", true);
    }
    for s in &db.winget_sources { consider(&s.program, &s.package_id, &s.local_version, &s.latest_version, "Winget", s.status == "ok" && (allow_pre || !s.is_held())); }
    for s in &db.chocolatey_sources { consider(&s.program, &s.package_id, &s.local_version, &s.latest_version, "Chocolatey", s.status == "ok"); }
    for s in &db.scoop_sources { consider(&s.program, &s.package_id, &s.local_version, &s.latest_version, "Scoop", s.status == "ok"); }
    let count = |k: &str| best.values().filter(|(kind, _)| *kind == k).count();
    (count("GitHub"), count("网页"), count("Winget"), count("Chocolatey"), count("Scoop"))
}

fn update_count(db: &store::Db) -> usize {
    let (a, b, c, d, e) = update_counts(db);
    a + b + c + d + e
}

fn tray_icon() -> Option<Bitmap> {
    Bitmap::from_png(include_bytes!("../assets/icon-32.png")).ok()
}

/// 设置页改动自动保存：防抖 400ms，只把界面可编辑字段合并进本机设置。
fn autosave_settings(ui: &mut Ui<'_>, app: &mut AppState) {
    if !app.settings_page.synced { return; }
    if !app.settings_page.dirty(&app.db.settings) {
        app.settings_save_due = None;
        return;
    }
    if app.settings_saving {
        ui.request_repaint_after(Duration::from_millis(80));
        return;
    }
    let now = Instant::now();
    let due = *app.settings_save_due.get_or_insert_with(|| now + Duration::from_millis(400));
    if now < due {
        ui.request_repaint_after(due - now);
        return;
    }
    app.settings_save_due = None;
    let draft = app.settings_page.draft.clone();
    let old_autostart = app.db.settings.start_with_windows;
    let want_autostart = draft.start_with_windows;
    let mut merged = app.db.settings.clone();
    pages::settings::apply_editable(&draft, &mut merged);
    app.db.settings = merged;
    app.settings_saving = true;
    app.appearance_dirty = true;
    crate::spawn_job(ui, &app.tx, move || {
        let mut db = store::load();
        pages::settings::apply_editable(&draft, &mut db.settings);
        if let Err(e) = store::save(&db) {
            return Msg::SettingsSaved(Err(format!("保存设置失败：{e}")));
        }
        if old_autostart != want_autostart {
            if let Err(e) = crate::autostart::apply(want_autostart) {
                return Msg::SettingsSaved(Err(format!("设置已保存，但开机自启设置失败：{e}")));
            }
        }
        Msg::SettingsSaved(Ok(db.settings))
    });
}

impl App for AppState {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if ui.action(Command::Search) {
            self.focus_search = true;
        }
        while let Ok(msg) = self.rx.try_recv() {
            self.handle(msg);
        }
        if self.waker.is_none() { self.waker = Some(ui.waker()); }
        // 提醒位置：设置页用正在编辑的配置即时生效，其它页面用已保存配置。
        let (notify_pos, notify_secs) = {
            let s = if self.page == Page::Settings && self.settings_page.synced { &self.settings_page.draft } else { &self.db.settings };
            (notify::position(&s.notify_position), s.notify_duration_secs)
        };
        ui.set_toast_position(notify_pos);
        if !self.started {
            self.started = true;
            spawn_snapshot(ui, self);
            let tx = self.tx.clone();
            pages::discover::load_feed(ui, &tx, &mut self.discover);
        }
        if self.need_reload && !self.snapshot_busy {
            self.need_reload = false;
            spawn_snapshot(ui, self);
        }
        if self.appearance_dirty {
            self.appearance_dirty = false;
            ui.set_appearance(theme::appearance(&self.db.settings.theme));
        }
        autosave_settings(ui, self);

        // 系统通知：懒创建 + 处理待发通知
        if self.notifications.is_none() {
            self.notifications = Some(Notifications::new("StackDeck", ui.waker()));
        }
        if let Some(Ok(n)) = &self.notifications {
            let clicked = n.clicked();
            if !clicked.is_empty() {
                // 用户点击通知时把窗口带到前台由系统处理，这里只清理点击队列。
            }
        }
        if let Some((title, body)) = self.pending_notify.take() {
            // 系统通知照常发送（系统层不支持位置与停留时长）。
            if let Some(Ok(n)) = &self.notifications {
                let _ = n.send("stackdeck-updates", Notification::new(title.clone()).body(body.clone()));
            }
            // 窗口内提醒消费 notify_position / notify_duration_secs，同时覆盖系统通知不可用的回退。
            notify::show(ui, &title, &body, notify_pos, notify_secs);
        }

        // 自更新：检查到期 + 下载并安装
        if self.self_update.auto_checked == false && self.started {
            if updater::check_due() {
                self.self_update.auto_checked = true;
                start_self_update_check(ui, self, false);
            } else {
                self.self_update.auto_checked = true;
            }
        }
        if self.self_update.want_download {
            self.self_update.want_download = false;
            if self.self_update.downloaded_path.is_some() && self.self_update.install_after_download {
                self.self_update.install_ready = true;
            } else if self.self_update.downloaded_path.is_none() {
                if let Some(info) = self.self_update.available.clone() {
                    if !self.self_update.downloading {
                        self.self_update.downloading = true;
                        self.self_update.busy = true;
                        self.self_update.error.clear();
                        self.self_update.downloaded = 0;
                        self.self_update.total = None;
                        self.self_update.progress = None;
                        self.self_update.status = format!("正在下载并校验 v{}…", info.version);
                        let tx = self.tx.clone();
                        let waker = ui.waker();
                        let tx_progress = tx.clone();
                        let waker_progress = waker.clone();
                        std::thread::spawn(move || {
                            let mut last = Instant::now() - Duration::from_millis(500);
                            let r = updater::download_and_verify(&info, move |downloaded, total| {
                                if last.elapsed() >= Duration::from_millis(120) {
                                    last = Instant::now();
                                    let _ = tx_progress.send(Msg::SelfUpdateProgress { downloaded, total });
                                    waker_progress.wake();
                                }
                            });
                            let _ = tx.send(Msg::SelfUpdateReady(r));
                            waker.wake();
                        });
                    }
                }
            }
        }
        if self.self_update.install_ready {
            self.self_update.install_ready = false;
            self.self_update.installing = true;
            self.self_update.error.clear();
            if let Some(path) = self.self_update.downloaded_path.clone() {
                self.self_update.status = "正在启动更新安装器…".into();
                // 不在拉起的瞬间退出：安装器成功后会把旧进程结束并启动新版本；
                // 如果安装器提前退出或写入失败，当前进程仍然活着，可以显示原因并允许重试。
                let tx = self.tx.clone();
                let waker = ui.waker();
                std::thread::spawn(move || {
                    let r = updater::launch_installer(&path);
                    let _ = tx.send(Msg::SelfUpdateInstallerExited(r));
                    waker.wake();
                });
            } else {
                self.self_update.installing = false;
                self.self_update.error = "找不到已下载的更新安装器".into();
                self.self_update.status = "启动更新安装器失败".into();
            }
        }

        // 后台到期软件源检查（有结果时再刷新并触发桌面通知）
        if !self.bg_paused && !self.bg_check_busy {
            let now = Instant::now();
            if now >= self.next_bg_check {
                let interval = Duration::from_secs(self.db.settings.check_interval_hours.max(1) as u64 * 3600);
                self.next_bg_check = now + interval;
                self.bg_check_busy = true;
                let tx = self.tx.clone();
                let waker = ui.waker();
                std::thread::spawn(move || {
                    let n = stackcore::features::auto_check_due_sources();
                    let _ = tx.send(Msg::BgChecked(n));
                    waker.wake();
                });
            } else {
                ui.request_repaint_after(self.next_bg_check.saturating_duration_since(now).min(Duration::from_secs(60)));
            }
        }

        let current_page = self.page;
        let t = ui.theme();
        ui.row().fill().bg(t.background).items_stretch().children(|ui| {
            // 机柜深绿侧栏（设计稿 .rail：232px，padding 20 12 14）
            ui.with_theme(theme::rail(), |ui| {
                ui.column()
                    .w(232.0)
                    .h_fill()
                    .bg(Color::hex(0x0D1A16))
                    .pl(12.0)
                    .pr(12.0)
                    .pt(20.0)
                    .pb(14.0)
                    .children(|ui| {
                        // 品牌：32×32 mark，圆角 9，间距 10，底部留白 26
                        ui.row().w_fill().gap(10.0).px(8.0).pt(2.0).mb(26.0).items_center().children(|ui| {
                            ui.container(Style::row().w(32.0).h(32.0).center().rounded(9.0).bg(Color::hex(0x0F9B6E)))
                                .children(|ui| {
                                    let _ = ui.icon(IconName::Cube).size(21.0).text_color(Color::hex(0x06231A));
                                });
                            ui.column().gap(1.0).children(|ui| {
                                ui.text("StackDeck").font_semibold().text_size(15.0).text_color(Color::hex(0xF4FAF7));
                                ui.text("栈台 · 软件管家").text_size(11.0).font_medium().text_color(Color::hex(0x93ADA1)).letter_spacing(1.54);
                            });
                        });

                        rail_label(ui, "逛一逛", false);
                        ui.column().w_fill().gap(2.0).children(|ui| {
                            rail_item(ui, &mut self.page, Page::Discover, "软件发现", IconName::Search, Some((self.discover.feed.len(), false)));
                        });
                        rail_label(ui, "桌面程序", true);
                        ui.column().w_fill().gap(2.0).children(|ui| {
                            rail_item(ui, &mut self.page, Page::All, "全部软件", IconName::Cube, Some((self.programs.len(), false)));
                            let up = update_count(&self.db);
                            rail_item(ui, &mut self.page, Page::Updates, "可更新", IconName::Download, Some((up, up > 0)));
                            rail_item(ui, &mut self.page, Page::Install, "安装与仓库", IconName::Package, Some((self.repo.len(), false)));
                            rail_item(ui, &mut self.page, Page::Uninstall, "卸载与残留", IconName::Trash, Some((self.programs.len(), false)));
                            rail_item(ui, &mut self.page, Page::Migrate, "无损迁移", IconName::GitFork, None);
                            let driver_n = self.drivers["scan"]["drivers"].as_array().map(|a| a.len()).unwrap_or(0);
                            rail_item(ui, &mut self.page, Page::Drivers, "驱动与固件", IconName::Cpu, if driver_n > 0 { Some((driver_n, false)) } else { None });
                        });
                        rail_label(ui, "更新源", true);
                        ui.column().w_fill().gap(2.0).children(|ui| {
                            let total_sources = self.db.sources.len() + self.db.web_sources.len() + self.db.winget_sources.len()
                                + self.db.chocolatey_sources.len() + self.db.scoop_sources.len();
                            rail_item(ui, &mut self.page, Page::Sources, "更新源", IconName::Link, Some((total_sources, false)));
                            rail_item(ui, &mut self.page, Page::Activity, "活动记录", IconName::Clock, None);
                            rail_item(ui, &mut self.page, Page::History, "历史与回滚", IconName::History, None);
                        });

                        ui.spacer();

                        // 自动检查状态卡（设计稿 .rail-status：padding 13 12 11，圆角 10，渐变 14281F→102019）
                        let total_sources = self.db.sources.len() + self.db.web_sources.len() + self.db.winget_sources.len()
                            + self.db.chocolatey_sources.len() + self.db.scoop_sources.len();
                        let checked_sources = self.db.sources.iter().filter(|s| s.checked_at > 0).count()
                            + self.db.web_sources.iter().filter(|s| s.checked_at > 0).count()
                            + self.db.winget_sources.iter().filter(|s| s.checked_at > 0).count()
                            + self.db.chocolatey_sources.iter().filter(|s| s.checked_at > 0).count()
                            + self.db.scoop_sources.iter().filter(|s| s.checked_at > 0).count();
                        let frac = if total_sources == 0 { 0.0 } else { checked_sources as f32 / total_sources as f32 };
                        let interval = self.db.settings.check_interval_hours.max(1);
                        let title = if self.bg_paused { "自动检查已暂停" } else if self.bg_check_busy { "正在核对更新" } else { "自动检查已开启" };
                        let desc = format!("自动检查{}：每 {} 小时问一遍 {} 个源，\n新版本直接落地到本地仓库。", if self.bg_paused { "暂停" } else { "开着" }, interval, total_sources);
                        let card_border = Color::hex(0x1E3229);
                        ui.container(
                            Style::column().w_fill().mx(2.0).mb(14.0).pl(12.0).pr(12.0).pt(13.0).pb(11.0).rounded(10.0)
                                .bg_gradient(cpui::Gradient::linear(180.0, Color::hex(0x14281F), Color::hex(0x102019)))
                                .border(1.0, card_border),
                        ).children(|ui| {
                            ui.row().w_fill().gap(7.0).items_center().children(|ui| {
                                ui.container(Style::row().w(7.0).h(7.0).rounded(4.0).bg(Color::hex(0x35E0A4)));
                                ui.text(title).text_size(13.0).font_semibold().text_color(Color::hex(0xE9F5EF));
                            });
                            ui.container(Style::row().w_fill().mt(6.0))
                                .children(|ui| { ui.text(desc).text_size(12.0).text_color(Color::hex(0x86A093)); });
                            ui.container(Style::row().w_fill().mt(11.0)).children(|ui| {
                                ui.container(Style::row().w_fill().h(4.0).rounded(2.0).bg(Color::hex(0xFFFFFF).alpha(0.08))).children(|ui| {
                                    ui.container(Style::row().w(Sizing::Percent(frac)).h(4.0).rounded(2.0).bg(Color::hex(0x35E0A4)));
                                });
                            });
                            ui.row().w_fill().mt(6.0).items_center().children(|ui| {
                                ui.text("GitHub API 核对").text_size(11.0).text_color(Color::hex(0xA3BAB0));
                                ui.spacer();
                                ui.text(format!("{} / {}", checked_sources, total_sources)).text_size(11.0).text_color(Color::hex(0xA3BAB0)).tabular_nums(true);
                            });
                            let pause_hover = Color::hex(0xFFFFFF).alpha(0.05);
                            let (_, resp) = ui.container(
                                Style::row().w_fill().min_h(30.0).mt(10.0).gap(6.0).rounded(7.0).border(1.0, card_border).items_center().justify_center(),
                            ).hover(move |s| s.bg(pause_hover)).children_with_response(|ui| {
                                let _ = ui.icon(if self.bg_paused { IconName::Play } else { IconName::Pause }).size(15.0).text_color(Color::hex(0xB9D0C6));
                                ui.text(if self.bg_paused { "继续检查" } else { "暂停检查" }).text_size(12.0).text_color(Color::hex(0xB9D0C6));
                            });
                            if resp.clicked() { self.bg_paused = !self.bg_paused; }
                        });

                        // 底部：设置 + 版本号（设计稿 .rail-foot，左右 padding 6）
                        ui.row().w_fill().px(6.0).items_center().children(|ui| {
                            let link_hover = Color::hex(0xFFFFFF).alpha(0.05);
                            let (_, resp) = ui.container(Style::row().min_h(28.0).px(10.0).gap(4.0).rounded(6.0).items_center())
                                .hover(move |s| s.bg(link_hover)).children_with_response(|ui| {
                                    let _ = ui.icon(IconName::Gear).size(15.0).text_color(Color::hex(0x93ADA1));
                                    ui.text("设置").text_size(12.0).text_color(Color::hex(0x93ADA1));
                                });
                            if resp.clicked() { self.page = Page::Settings; }
                            ui.spacer();
                            let checking_ver = self.self_update.checking;
                            let ver_hover = Color::hex(0xFFFFFF).alpha(0.08);
                            let (_, ver) = ui.container(Style::row().min_h(24.0).items_center().px(6.0).py(2.0).rounded(4.0))
                                .hover(move |s| s.bg(ver_hover))
                                .children_with_response(|ui| {
                                    ui.text(if checking_ver { "检查中…".to_string() } else { format!("v{}", env!("CARGO_PKG_VERSION")) })
                                        .text_size(11.0).mono()
                                        .text_color(if checking_ver { Color::hex(0x35E0A4) } else { Color::hex(0x93ADA1) });
                                });
                            if ver.hovered() { ui.set_cursor(cpui::CursorIcon::Pointer); }
                            if ver.clicked() {
                                self.notify("正在检查 StackDeck 更新…", false);
                                if !self.self_update.busy { crate::start_self_update_check(ui, self, true); }
                            }
                        });
                    });
            });

            // 工作区
            ui.column().w_fill().h_fill().children(|ui| {
                let meta = match current_page {
                    Page::Discover if self.discover.detail.is_some() => format!("{} · GitHub Release", self.discover.detail_repo),
                    Page::Discover => "GitHub · 全站仓库搜索".to_string(),
                    Page::All => format!("共 {} 个已安装程序", self.programs.len()),
                    Page::Updates => format!("{} 个可用更新", update_count(&self.db)),
                    Page::Install => format!("仓库 {} 个安装包", self.repo.len()),
                    Page::Uninstall => "官方卸载器 · 残留扫描".to_string(),
                    Page::Migrate => "可回滚的无损迁移".to_string(),
                    Page::Drivers => "签名检查 · 第三方驱动包".to_string(),
                    Page::Sources => format!("{} 个更新源", self.db.sources.len() + self.db.web_sources.len() + self.db.winget_sources.len() + self.db.chocolatey_sources.len() + self.db.scoop_sources.len()),
                    Page::Activity => "运行记录".to_string(),
                    Page::History => "操作存根 · 可回滚".to_string(),
                    Page::Settings => "首选项".to_string(),
                };
                // 顶栏（设计稿 .topbar：高 48，左右 padding 26/8，gap 16，底色 --topbar）
                let bar = Style::row()
                    .w_fill()
                    .h(47.0)
                    .pl(26.0)
                    .pr(8.0)
                    .gap(16.0)
                    .items_center()
                    .bg(pages::topbar_bg(&t));
                ui.container(bar).drag_window().children(|ui| {
                    ui.row().gap(7.0).items_center().children(|ui| {
                        ui.text("StackDeck").text_size(13.0).muted();
                        if stackcore::elevation::is_elevated() {
                            let _ = ui.icon(IconName::Shield).size(13.0).text_color(t.accent).tooltip("以管理员身份运行");
                        }
                        ui.text("/").text_size(13.0).muted();
                        let crumb_title = if current_page == Page::Discover && self.discover.detail.is_some() { "软件详情" } else { current_page.title() };
                        ui.text(crumb_title).text_size(13.0).font_medium().text_color(t.foreground);
                    });
                    ui.spacer();
                    if self.loading { let _ = ui.spinner(); }
                    ui.text(meta).text_size(12.0).muted();
                    ui.spacer();
                    ui.row().gap(2.0).items_center().children(|ui| {
                        let tasks_btn = winbtn_resp(ui, IconName::Checklist, self.updates.batch_running);
                        tasks_popover(self, ui, &tasks_btn);
                        if winbtn(ui, IconName::Minus, false) { ui.minimize_window(); }
                        let maximized = ui.window_maximized();
                        if winbtn(ui, if maximized { IconName::WindowRestore } else { IconName::WindowMaximize }, false) {
                            ui.set_window_maximized(!maximized);
                        }
                        if winbtn(ui, IconName::Close, false) { ui.request_close(); }
                    });
                });
                let line_color = if t.is_dark() { Color::hex(0xEAF6F0).alpha(0.07) } else { Color::hex(0x0F1A17).alpha(0.075) };
                ui.container(Style::row().w_fill().h(1.0).bg(line_color));
                if current_page == Page::Settings {
                    // 设置页：头部固定、左侧分组固定、右侧卡片列独立滚动
                    ui.column().w_fill().h_fill().px(30.0).pt(22.0).pb(26.0).children(|ui| {
                        pages::settings::ui(self, ui);
                    });
                } else {
                    ui.scroll().w_fill().h_fill().children(|ui| {
                        ui.column().w_fill().px(30.0).pt(22.0).pb(26.0).gap(14.0).children(|ui| {
                            match current_page {
                                Page::Discover => pages::discover::ui(self, ui),
                                Page::All => pages::inventory::software_ui(self, ui),
                                Page::Updates => pages::inventory::updates_ui(self, ui),
                                Page::Install => pages::install::ui(self, ui),
                                Page::Uninstall => pages::manage::uninstall_ui(self, ui),
                                Page::Migrate => pages::manage::migrate_ui(self, ui),
                                Page::Drivers => pages::manage::drivers_ui(self, ui),
                                Page::Sources => pages::sources::ui(self, ui),
                                Page::Activity => pages::inventory::activity_ui(self, ui),
                                Page::History => pages::inventory::history_ui(self, ui),
                                Page::Settings => {}
                            }
                        });
                    });
                }
            });
        });

        update_dialog(self, ui);
        // Ctrl K 只对当前页生效；当前页没有搜索框时不在下一页生效。
        self.focus_search = false;

        if let Some((text, error)) = self.toast.take() {
            if error { ui.toast(&text).danger(); } else { ui.toast(&text).success(); }
        }
    }

    fn close_requested(&mut self, _window: Window) -> bool {
        if self.db.settings.autostart_tray && self.tray.is_some() {
            // 关闭窗口时退回托盘：refused 后框架不会调用 update，需要主动唤醒一次处理隐藏。
            self.pending_hide = true;
            if let Some(waker) = &self.waker { waker.wake(); }
            false
        } else {
            true
        }
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        if !self.taskbar_icon_fixed {
            self.taskbar_icon_fixed = stackcore::util::apply_taskbar_icon_from_exe();
        }
        if self.pending_hide {
            self.pending_hide = false;
            app.hide_window(Window::MAIN);
        }
        if let Some(instance) = &self.instance {
            instance.wake_with(app.waker());
            for activation in instance.activations() {
                app.show_window(Window::MAIN);
                app.focus_window_with_token(Window::MAIN, activation.activation_token());
            }
        }
        if !self.tray_tried {
            self.tray_tried = true;
            if let Some(icon) = tray_icon() {
                match Tray::new("com.stackdeck.app", &icon) {
                    Ok(tray) => {
                        tray.set_tooltip("StackDeck · 栈台");
                        tray.set_menu(&TrayMenu::new()
                            .item(TrayItem::new("show", "打开 StackDeck"))
                            .item(TrayItem::new("refresh", "刷新程序清单"))
                            .separator()
                            .item(TrayItem::new("quit", "退出")));
                        tray.wake_with(app.waker());
                        self.tray = Some(tray);
                    }
                    Err(e) => {
                        stackcore::diagnostics::warn("tray", &format!("托盘图标不可用：{e}"));
                        app.show_window(Window::MAIN);
                    }
                }
            }
        }
        if let Some(tray) = &self.tray {
            let events: Vec<TrayEvent> = tray.events().collect();
            for event in events {
                match event {
                    TrayEvent::Clicked => {
                        app.show_window(Window::MAIN);
                        app.focus_window(Window::MAIN);
                    }
                    TrayEvent::Menu(id) => match id.as_str() {
                        "show" => {
                            app.show_window(Window::MAIN);
                            app.focus_window(Window::MAIN);
                        }
                        "refresh" => {
                            self.need_reload = true;
                            app.show_window(Window::MAIN);
                            app.focus_window(Window::MAIN);
                        }
                        "quit" => app.quit(),
                        _ => {}
                    },
                    _ => {}
                }
            }
        }
    }
}

const RELEASES_URL: &str = "https://github.com/QIUZAIYOU/StackDeck/releases/latest";

fn clean_note_text(s: &str) -> String {
    s.replace("**", "").replace('`', "")
}

/// 把更新说明的 Markdown 文本排成标题、段落与项目符号列表。
fn release_notes_ui(ui: &mut Ui<'_>, notes: &str) {
    let t = ui.theme();
    ui.text("更新说明").text_size(11.5).muted();
    let text = if notes.trim().is_empty() { "尚未获取发布说明。" } else { notes };
    ui.scroll().w_fill().max_h(210.0).children(|ui| {
        ui.column().w_fill().gap(3.0).children(|ui| {
            for line in text.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).take(80) {
                let bullet = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")).or_else(|| line.strip_prefix("+ "));
                if let Some(rest) = bullet {
                    let clean = clean_note_text(rest);
                    ui.row().w_fill().gap(6.0).items_start().children(|ui| {
                        let _ = ui.text("•").text_size(12.0).muted();
                        ui.text(pages::wrap_long(&clean)).text_size(12.0).text_color(pages::ink2(&t)).w_fill().line_clamp(3);
                    });
                } else {
                    let heading = line.starts_with('#');
                    let clean = clean_note_text(line.trim_start_matches('#').trim_start());
                    if heading {
                        let _ = ui.text(pages::wrap_long(&clean)).text_size(12.5).font_semibold().text_color(t.foreground).w_fill();
                    } else {
                        ui.text(pages::wrap_long(&clean)).text_size(12.0).text_color(pages::ink2(&t)).w_fill();
                    }
                }
            }
        });
    });
}

/// 顶栏「当前任务」浮层：更新批量任务与其它操作状态，支持停止更新、清理已完成和关闭。
fn tasks_popover(app: &mut AppState, ui: &mut Ui<'_>, trigger: &cpui::Response) {
    let u = &app.updates;
    let running = u.batch_running;
    let total = u.batch_total;
    let done = u.batch_done;
    let current = u.batch_current.clone();
    let last_summary = u.last_summary.clone();
    let mut steps: Vec<(String, bool, String)> = u.row_progress.iter().map(|(k, (ok, text))| (k.clone(), *ok, text.clone())).collect();
    steps.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    let has_done = !running && (last_summary.is_some() || done > 0 || !steps.is_empty());
    let mut others: Vec<(String, String)> = Vec::new();
    if app.discover.installing {
        let msg = if app.discover.install_message.is_empty() { "正在安装…".to_string() } else { app.discover.install_message.clone() };
        others.push((format!("正在安装 {}", app.discover.install_repo), msg));
    }
    if app.self_update.downloading {
        let ver = app.self_update.available.as_ref().map(|i| format!(" v{}", i.version)).unwrap_or_default();
        let msg = app.self_update.progress.map(|p| format!("已下载 {:.0}%", p * 100.0)).unwrap_or_else(|| "正在下载…".to_string());
        others.push((format!("正在下载 StackDeck 更新{ver}"), msg));
    }
    if app.self_update.installing { others.push(("正在安装 StackDeck 更新".into(), "即将重启".into())); }
    if app.updates.busy {
        if app.updates.task_running {
            let p = stackcore::features::download_progress(&app.updates.task_id);
            let d = p.get("downloaded").and_then(serde_json::Value::as_u64).unwrap_or(0);
            let msg = match p.get("phase").and_then(serde_json::Value::as_str).unwrap_or("idle") {
                "downloading" => format!("正在下载 {}", stackcore::util::human_size(d)),
                "verifying" => "正在校验安装包".to_string(),
                _ => "正在安装或等待安装程序".to_string(),
            };
            others.push((app.updates.task_title.clone(), msg));
        } else if app.updates.checking {
            others.push(("正在核对更新源".into(), String::new()));
        } else {
            others.push(("正在处理更新任务".into(), String::new()));
        }
    }
    if app.install.busy { others.push(("正在处理安装包仓库操作".into(), String::new())); }
    if app.uninstall.busy { others.push(("正在卸载或扫描残留".into(), String::new())); }
    if app.migrate.busy { others.push(("正在评估或迁移程序".into(), String::new())); }
    if app.drivers_page.busy { others.push(("正在扫描驱动与固件".into(), String::new())); }
    if app.sources.busy { others.push(("正在核对更新源".into(), String::new())); }
    if app.settings_page.busy { others.push(("正在执行设置相关操作".into(), String::new())); }
    let installed_count = app.programs.len();
    let _ = ui.popover(trigger).w(360.0).align(Align::End).children(|ui| {
        let t = ui.theme();
        ui.column().w_fill().gap(8.0).children(|ui| {
            ui.row().w_fill().items_center().gap(8.0).children(|ui| {
                ui.text("当前任务").font_semibold().text_size(13.0);
                ui.text(format!("{} 个进行中 · {} 个已完成", usize::from(running), usize::from(has_done))).text_size(11.5).muted();
                ui.spacer();
                if ui.button("清理已完成").small().link().disabled(running || !has_done).clicked() {
                    app.updates.last_summary = None;
                    app.updates.row_progress.clear();
                    app.updates.batch_done = 0;
                    app.updates.batch_total = 0;
                    app.updates.batch_current.clear();
                }
            });
            if running {
                let total_n = total.max(1);
                let ratio = (done as f32 / total_n as f32).clamp(0.0, 1.0);
                ui.container(Style::column().w_fill().gap(6.0).p(10.0).rounded(10.0).bg(t.muted).border(1.0, t.border)).children(|ui| {
                    ui.row().w_fill().items_center().gap(8.0).children(|ui| {
                        ui.text(format!("更新 {} 个程序", total.max(1))).font_semibold().text_size(12.5);
                        ui.spacer();
                        ui.text(format!("进行中 {:.0}%", ratio * 100.0)).text_size(11.5).muted();
                    });
                    let idx = (done + 1).min(total.max(1));
                    let detail = if current.is_empty() { format!("第 {idx}/{total_n} 个 · 正在准备…") } else { format!("第 {idx}/{total_n} 个 · {}", current) };
                    ui.text(pages::wrap_long(&detail)).text_size(12.0).text_color(pages::ink2(&t)).w_fill();
                    ui.container(Style::row().w_fill().h(6.0).rounded(3.0).bg(t.border)).children(|ui| {
                        ui.container(Style::row().w(Sizing::Percent(ratio)).h(6.0).rounded(3.0).bg(t.accent));
                    });
                    if ui.button("停止更新").danger().small().icon(IconName::Close).clicked() {
                        if let Some(c) = &app.updates.batch_cancel { c.store(true, std::sync::atomic::Ordering::SeqCst); }
                        app.notify("正在停止更新…", false);
                    }
                    for (name, ok, text) in &steps {
                        let manual = !*ok && text.starts_with("需手动处理：");
                        ui.row().w_fill().gap(6.0).items_start().children(|ui| {
                            let mark = if *ok { "✓" } else if manual { "!" } else { "✕" };
                            let mark_color = if *ok { t.accent } else if manual { Color::hex(0xF0B443) } else { t.danger };
                            let _ = ui.text(mark).text_size(11.5).text_color(mark_color);
                            ui.text(pages::wrap_long(&format!("{} · {}", name, if text.is_empty() { if *ok { "已完成" } else { "失败" } } else { text.as_str() }))).text_size(11.5).text_color(pages::ink2(&t)).w_fill();
                        });
                    }
                    if !current.is_empty() {
                        ui.row().w_fill().gap(6.0).items_start().children(|ui| {
                            let _ = ui.text("…").text_size(11.5).muted();
                            ui.text(pages::wrap_long(&format!("{} · 正在进行中", current))).text_size(11.5).text_color(pages::ink2(&t)).w_fill();
                        });
                    }
                });
            } else if let Some(summary) = &last_summary {
                let ok_n = steps.iter().filter(|(_, ok, _)| *ok).count();
                let manual_n = steps.iter().filter(|(_, ok, text)| !*ok && text.starts_with("需手动处理：")).count();
                let fail_n = steps.len().saturating_sub(ok_n).saturating_sub(manual_n);
                ui.container(Style::column().w_fill().gap(6.0).p(10.0).rounded(10.0).bg(t.muted).border(1.0, t.border)).children(|ui| {
                    ui.row().w_fill().items_center().gap(8.0).children(|ui| {
                        ui.text("更新任务").font_semibold().text_size(12.5);
                        ui.spacer();
                        ui.text("已完成").text_size(11.5).muted();
                    });
                    ui.text(pages::wrap_long(summary)).text_size(12.0).text_color(pages::ink2(&t)).w_fill();
                    if !steps.is_empty() {
                        let manual_part = if manual_n > 0 { format!(" · 需手动处理 {} 个", manual_n) } else { String::new() };
                        ui.text(format!("完成 {} 个 · 成功 {} 个{} · 失败 {} 个", steps.len(), ok_n, manual_part, fail_n)).text_size(11.5).muted();
                    }
                    ui.container(Style::row().w_fill().h(6.0).rounded(3.0).bg(t.border)).children(|ui| {
                        ui.container(Style::row().w_fill().h(6.0).rounded(3.0).bg(t.accent));
                    });
                    for (name, ok, text) in &steps {
                        let manual = !*ok && text.starts_with("需手动处理：");
                        ui.row().w_fill().gap(6.0).items_start().children(|ui| {
                            let mark = if *ok { "✓" } else if manual { "!" } else { "✕" };
                            let mark_color = if *ok { t.accent } else if manual { Color::hex(0xF0B443) } else { t.danger };
                            let _ = ui.text(mark).text_size(11.5).text_color(mark_color);
                            ui.text(pages::wrap_long(&format!("{} · {}", name, if text.is_empty() { if *ok { "已完成" } else { "失败" } } else { text.as_str() }))).text_size(11.5).text_color(pages::ink2(&t)).w_fill();
                        });
                    }
                });
            } else if !has_done {
                ui.text("当前没有进行中的任务。").text_size(12.0).muted();
            }
            if running && steps.is_empty() {
                // 批量任务刚启动、还没有步骤结果时给一行提示。
                ui.text("正在逐个处理选中的更新…").text_size(11.5).muted();
            }
            if !others.is_empty() {
                ui.container(Style::row().w_fill().h(1.0).bg(t.border));
                ui.text("其他操作").text_size(11.0).muted();
                for (title, detail) in &others {
                    ui.row().w_fill().gap(6.0).items_start().children(|ui| {
                        ui.container(Style::row().w(6.0).h(6.0).rounded(3.0).bg(t.accent).mt(5.0));
                        ui.column().w_fill().gap(1.0).children(|ui| {
                            ui.text(pages::wrap_long(title)).text_size(12.0).w_fill();
                            if !detail.is_empty() { ui.text(pages::wrap_long(detail)).text_size(11.5).muted().w_fill(); }
                        });
                    });
                }
            }
            ui.container(Style::row().w_fill().h(1.0).bg(t.border));
            ui.row().w_fill().items_center().gap(8.0).children(|ui| {
                ui.text(format!("已安装程序 {} 个", installed_count)).text_size(11.5).muted();
                ui.spacer();
                if ui.button("关闭").outline().small().clicked() { ui.close_popover(); }
            });
        });
    });
}

fn update_dialog(app: &mut AppState, ui: &mut Ui<'_>) {
    if !app.self_update.show_update_dialog { app.self_update.dialog_refresh_at = None; return; }
    // 更新弹窗一直停留时也要跟上远端最新版：打开时和之后每 30 秒重新检查一次。
    if !app.self_update.busy && !app.self_update.downloading && !app.self_update.installing {
        let now = std::time::Instant::now();
        let due = app.self_update.dialog_refresh_at.map(|t| now >= t).unwrap_or(true);
        if due {
            app.self_update.dialog_refresh_at = Some(now + std::time::Duration::from_secs(30));
            crate::start_self_update_check(ui, app, false);
        } else if let Some(t) = app.self_update.dialog_refresh_at {
            ui.request_repaint_after(t.saturating_duration_since(now).min(std::time::Duration::from_secs(5)));
        }
    }
    let Some(info) = app.self_update.available.clone() else {
        app.self_update.show_update_dialog = false;
        app.self_update.dialog_refresh_at = None;
        return;
    };
    let downloading = app.self_update.downloading;
    let installing = app.self_update.installing;
    let error = app.self_update.error.clone();
    let downloaded = app.self_update.downloaded_path.is_some();
    let checking_update = app.self_update.busy;
    let downloaded_now = app.self_update.downloaded;
    let total = app.self_update.total;
    let progress = app.self_update.progress;
    let phase = if downloading { "downloading" } else if installing { "installing" } else if !error.is_empty() { "error" } else if downloaded { "downloaded" } else { "available" };
    let mut close = false;
    let mut action = 0u8; // 1 = 下载/重试，2 = 立即安装
    ui.open_dialog("stackdeck_update");
    let _ = ui.dialog("stackdeck_update").title("StackDeck 更新").children(|ui| {
        let t = ui.theme();
        ui.column().w_fill().gap(10.0).children(|ui| {
            let head = match phase {
                "downloading" => "正在下载更新",
                "installing" => "正在安装更新",
                "downloaded" => "新版本已就绪",
                "error" => "更新没有完成",
                _ => "发现新版本",
            };
            ui.row().w_fill().items_center().gap(8.0).children(|ui| {
                ui.text(format!("{} v{}", head, info.version)).font_semibold().text_size(15.0);
            });
            ui.text(format!("当前版本 v{} → 新版本 v{}", env!("CARGO_PKG_VERSION"), info.version)).text_size(12.0).muted();
            ui.container(Style::column().w_fill().gap(6.0).p(10.0).rounded(10.0).bg(t.muted).border(1.0, t.border)).children(|ui| {
                release_notes_ui(ui, &info.notes);
            });
            let mb = |v: u64| format!("{:.1}", v as f64 / 1_048_576.0);
            let status_text = match phase {
                "downloading" => match total.filter(|t| *t > 0) {
                    Some(t) => format!("正在下载更新包：{} / {} MB · {:.0}%", mb(downloaded_now), mb(t), progress.unwrap_or(0.0) * 100.0),
                    None => format!("正在下载更新包：已下载 {} MB…", mb(downloaded_now)),
                },
                "installing" => "更新包已下载并通过签名校验，正在启动安装程序；StackDeck 会自动重启。".to_string(),
                "downloaded" => "更新包已下载并通过签名校验，点击立即安装即可重启更新。".to_string(),
                "error" => format!("更新没有完成：{}", if error.trim().is_empty() { "请稍后重试。".to_string() } else { error.clone() }),
                _ => "下载并安装后会自动重启 StackDeck，安装过程不需要再手动确认。".to_string(),
            };
            let status_color = if phase == "error" { Color::hex(0xE0786A) } else { t.muted_foreground };
            ui.text(pages::wrap_long(&status_text)).text_size(12.0).text_color(status_color).w_fill();
            if downloading { ui.progress(progress.map(|p| p as f64)); }
            if installing { ui.progress(Some(1.0)); }
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                let later = if downloading || installing { "后台继续" } else { "稍后" };
                if ui.button(later).outline().clicked() { close = true; }
                if ui.button("打开发布页").outline().icon(IconName::ExternalLink).clicked() {
                    stackcore::util::open_url(RELEASES_URL);
                }
                ui.spacer();
                let (label, enabled) = if downloading { ("正在下载…", false) }
                    else if installing { ("正在安装…", false) }
                    else if checking_update { ("检查更新中…", false) }
                    else if phase == "downloaded" { ("立即安装", true) }
                    else if phase == "error" { ("重试下载", true) }
                    else { ("下载并安装", true) };
                if ui.button(label).primary().disabled(!enabled).loading(downloading || installing).clicked() {
                    action = if phase == "downloaded" { 2 } else { 1 };
                }
            });
        });
    });
    if close { ui.close_dialog("stackdeck_update"); app.self_update.show_update_dialog = false; app.self_update.dialog_refresh_at = None; }
    else if ui.dialog_dismissed("stackdeck_update") { app.self_update.show_update_dialog = false; app.self_update.dialog_refresh_at = None; }
    if action == 1 {
        app.self_update.error.clear();
        app.self_update.installing = false;
        app.self_update.install_after_download = true;
        app.self_update.busy = true;
        app.self_update.status = format!("准备下载 v{}…", info.version);
        app.self_update.want_download = true;
    } else if action == 2 {
        app.self_update.error.clear();
        app.self_update.install_ready = true;
        app.self_update.installing = true;
    }
}

fn main() -> Result<(), cpui::Error> {
    // 启动默认以管理员身份运行：未提权时通过 UAC 重新拉起自身（保留 --tray 等启动参数）并退出当前进程。
    if !stackcore::elevation::is_elevated() && !std::env::args().any(|a| a == "--no-elevate") {
        if let Ok(exe) = std::env::current_exe() {
            let args: Vec<String> = std::env::args().skip(1).filter(|a| a != "--no-elevate").collect();
            let joined = args.iter().map(|a| {
                if a.contains(' ') || a.contains('"') { format!("\"{}\"", a.replace('"', "\\\"")) } else { a.clone() }
            }).collect::<Vec<_>>().join(" ");
            if stackcore::util::run_as_admin_args(&exe.to_string_lossy(), &joined) {
                stackcore::diagnostics::info("elevation", "启动时请求以管理员身份运行（UAC runas）");
                return Ok(());
            }
            stackcore::diagnostics::warn("elevation", "请求管理员权限未获批准，继续以当前权限运行");
        }
    } else if stackcore::elevation::is_elevated() {
        stackcore::diagnostics::info("elevation", "当前进程以管理员身份运行");
    }
    let instance = match SingleInstance::acquire("com.stackdeck.app") {
        Ok(Acquired::Held(instance)) => Some(instance),
        Ok(Acquired::Forwarded) => return Ok(()),
        Err(e) => {
            stackcore::diagnostics::warn("instance", &format!("单实例检测失败，按普通启动继续：{e}"));
            None
        }
    };
    std::thread::spawn(|| autostart::migrate_legacy_if_needed());
    let db = store::load();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let ico = dir.join("stackdeck.ico");
            if ico.is_file() { stackcore::util::ensure_app_identity(&ico.to_string_lossy()); }
        }
    }
    let appearance = theme::appearance(&db.settings.theme);
    let start_hidden = std::env::args().any(|a| a == "--tray");
    let mut options = Options::new("StackDeck")
        .size(1280.0, 820.0)
        .min_size(980.0, 640.0)
        .centered()
        .decorations(false)
        .locale(Locale::zh_cn())
        .themes(theme::light(), theme::dark())
        .appearance(appearance)
        .keymap(Keymap::new().bind("mod-k", Command::Search));
    if start_hidden { options = options.visible(false); }
    if let Ok(icon) = Bitmap::from_png(include_bytes!("../assets/icon-128.png")) { options = options.icon(icon); }
    cpui::run(options, AppState::new(instance))
}

/// 侧栏分组标题（设计稿 .nav-label：padding 0 10，margin-bottom 8；第二组起 margin-top 20）。
fn rail_label(ui: &mut Ui<'_>, text: &str, spaced: bool) {
    let style = if spaced { Style::row().w_fill().px(10.0).mt(20.0).mb(8.0) } else { Style::row().w_fill().px(10.0).mb(8.0) };
    ui.container(style).children(|ui| {
        ui.text(text).text_size(11.0).font_medium().text_color(Color::hex(0x93ADA1)).letter_spacing(1.43);
    });
}

/// 侧栏导航项（设计稿 .nav-item：min-height 34，padding 0 10，圆角 8，gap 10，13px）。
fn rail_item(ui: &mut Ui<'_>, page: &mut Page, target: Page, label: &str, icon: IconName, badge: Option<(usize, bool)>) {
    let active = *page == target;
    let bg = if active { Color::hex(0x13251E) } else { Color::hex(0x0D1A16).alpha(0.0) };
    let hover_bg = Color::hex(0xFFFFFF).alpha(0.045);
    let fg = if active { Color::hex(0xF1FAF6) } else { Color::hex(0xA9C0B6) };
    let icon_color = if active { Color::hex(0x35E0A4) } else { Color::hex(0x6E8C7F) };
    let style = Style::row().w_fill().min_h(34.0).rounded(8.0).bg(bg).items_center();
    let (_, resp) = ui.container(style)
        .hover(move |s| s.bg(if active { bg } else { hover_bg }))
        .children_with_response(|ui| {
            // 选中信号条：设计稿 .nav-item.is-active::before（left 0，top/bottom 8，宽 2）
            ui.container(Style::row().w(2.0).h(18.0).rounded(2.0).bg(if active { Color::hex(0x35E0A4) } else { bg }));
            ui.row().w_fill().gap(10.0).items_center().pl(8.0).pr(10.0).children(|ui| {
                let _ = ui.icon(icon).size(18.0).text_color(icon_color);
                if active {
                    let _ = ui.text(label).text_size(13.0).text_color(fg).font_medium();
                } else {
                    let _ = ui.text(label).text_size(13.0).text_color(fg);
                }
                ui.spacer();
                if let Some((count, signal)) = badge {
                    if count > 0 {
                        let (bbg, bfg, bold) = if active {
                            (Color::hex(0x35E0A4), Color::hex(0x0B1D16), true)
                        } else if signal {
                            (Color::hex(0x35E0A4).alpha(0.12), Color::hex(0x35E0A4), false)
                        } else {
                            (Color::hex(0xFFFFFF).alpha(0.06), Color::hex(0x93ADA1), false)
                        };
                        ui.container(Style::row().min_w(20.0).px(6.0).py(1.0).rounded(999.0).bg(bbg).items_center().justify_center())
                            .children(|ui| {
                                let txt = ui.text(count.to_string()).text_size(11.0).text_color(bfg).tabular_nums(true);
                                if bold { txt.font_semibold(); }
                            });
                    }
                }
            });
        });
    if resp.clicked() { *page = target; }
}

/// 顶栏窗口按钮（设计稿 .winbtn：38×32，圆角 7，图标 15）；dot 为真时右上角显示红点（如批量更新进行中）。
fn winbtn_resp(ui: &mut Ui<'_>, icon: IconName, dot: bool) -> cpui::Response {
    let t = ui.theme();
    let hover = if t.is_dark() { Color::hex(0x1E2E27) } else { Color::hex(0xE2E7E7) };
    let base = Color::hex(0xFFFFFF).alpha(0.0);
    let icon_color = t.foreground.mix(t.muted_foreground, 0.45);
    let (_, resp) = ui.container(Style::row().w(38.0).h(32.0).center().rounded(7.0).bg(base))
        .hover(move |s| s.bg(hover))
        .children_with_response(|ui| {
            let _ = ui.icon(icon).size(15.0).text_color(icon_color);
            if dot {
                ui.container(Style::row().w(7.0).h(7.0).rounded(4.0).bg(t.danger).absolute().top(6.0).right(7.0));
            }
        });
    resp
}

fn winbtn(ui: &mut Ui<'_>, icon: IconName, active: bool) -> bool {
    winbtn_resp(ui, icon, active).clicked()
}
