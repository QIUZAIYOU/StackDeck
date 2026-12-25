//! StackDeck 自己的更新器：GitHub Releases 清单、验签、下载进度与安装。
use stackcore::{store, util};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_updater::UpdaterExt;

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum UpdatePhase {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Downloaded,
    Installing,
    Error,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateView {
    pub phase: UpdatePhase,
    pub current_version: String,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub published_at: Option<String>,
    pub checked_at_ms: Option<u64>,
    pub error: Option<String>,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub progress: Option<u8>,
}

impl UpdateView {
    fn idle(version: &str) -> Self {
        Self { phase: UpdatePhase::Idle, current_version: version.into(), version: None, notes: None, published_at: None, checked_at_ms: None, error: None, downloaded: 0, total: None, progress: None }
    }
}

struct Downloaded { version: String, bytes: Vec<u8> }

pub struct UpdateRuntime {
    view: Mutex<UpdateView>,
    pending: Mutex<Option<tauri_plugin_updater::Update>>,
    downloaded: Mutex<Option<Downloaded>>,
    busy: AtomicBool,
}

impl UpdateRuntime {
    pub fn new(current_version: &str) -> Self {
        Self { view: Mutex::new(UpdateView::idle(current_version)), pending: Mutex::new(None), downloaded: Mutex::new(None), busy: AtomicBool::new(false) }
    }
    fn view(&self) -> UpdateView { self.view.lock().map(|v| v.clone()).unwrap_or_else(|_| UpdateView::idle("")) }
    fn publish(&self, app: &AppHandle, view: UpdateView) {
        if let Ok(mut slot) = self.view.lock() { *slot = view.clone(); }
        let _ = app.emit("update-state", &view);
    }
}

pub fn friendly_error(error: &str) -> String {
    let lower = error.to_lowercase();
    if lower.contains("signature") || lower.contains("verify") || lower.contains("minisign") {
        return "更新包的签名校验没有通过，因此没有安装。请稍后重试或重新下载安装包。".into();
    }
    if lower.contains("404") || lower.contains("not found") || lower.contains("valid release json") {
        return "更新源还没有可用的发布版本，或清单尚未上传。".into();
    }
    if lower.contains("403") || lower.contains("rate limit") || lower.contains("forbidden") {
        return "GitHub 暂时拒绝了更新请求，可能触发了访问频率限制，请稍后再试。".into();
    }
    if lower.contains("timed out") || lower.contains("timeout") || lower.contains("connect") || lower.contains("dns") || lower.contains("error sending request") {
        return "连接不上 GitHub，请检查网络后重试。".into();
    }
    format!("更新没有完成：{}", error.trim().trim_end_matches('.'))
}

fn now_ms() -> u64 { util::now_unix().saturating_mul(1000) }

fn remember_check(at_ms: u64) {
    let mut db = store::load();
    db.settings.update.last_checked_at_ms = at_ms;
    if let Err(error) = store::save(&db) { stackcore::diagnostics::warn("updater", &format!("保存更新检查时间失败：{error}")); eprintln!("remember update check: {error}"); }
}

async fn download_locked(app: &AppHandle, rt: &UpdateRuntime, update: &tauri_plugin_updater::Update) -> Result<Vec<u8>, String> {
    let mut view = rt.view();
    view.phase = UpdatePhase::Downloading;
    view.error = None;
    view.downloaded = 0;
    view.total = None;
    view.progress = Some(0);
    rt.publish(app, view);
    let bytes = update.download(
        |chunk_length, total| {
            if let Ok(mut current) = rt.view.lock() {
                current.downloaded = current.downloaded.saturating_add(chunk_length as u64);
                current.total = total;
                current.progress = total.filter(|t| *t > 0).map(|t| ((current.downloaded.min(t) as f64 / t as f64) * 100.0).floor() as u8);
                let snapshot = current.clone();
                drop(current);
                let _ = app.emit("update-state", &snapshot);
            }
        },
        || {},
    ).await.map_err(|e| friendly_error(&e.to_string()))?;
    if let Ok(mut slot) = rt.downloaded.lock() { *slot = Some(Downloaded { version: update.version.clone(), bytes: bytes.clone() }); }
    Ok(bytes)
}

fn start_background_download(app: AppHandle, update: tauri_plugin_updater::Update) -> bool {
    let Some(state) = app.try_state::<UpdateRuntime>() else { return false; };
    let rt = state.inner();
    if rt.busy.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() { return false; }
    tauri::async_runtime::spawn(async move {
        let state = app.state::<UpdateRuntime>();
        let rt = state.inner();
        match download_locked(&app, rt, &update).await {
            Ok(_) => {
                let mut view = rt.view();
                view.phase = UpdatePhase::Downloaded;
                view.progress = Some(100);
                rt.publish(&app, view);
            }
            Err(message) => {
                stackcore::diagnostics::error("updater", &format!("后台下载更新失败：{message}"));
                let mut view = rt.view();
                view.phase = UpdatePhase::Error;
                view.error = Some(message);
                if let Ok(mut pending) = rt.pending.lock() { *pending = Some(update); }
                rt.publish(&app, view);
            }
        }
        rt.busy.store(false, Ordering::SeqCst);
    });
    true
}

async fn run_check(app: &AppHandle, rt: &UpdateRuntime, manual: bool) -> Result<UpdateView, String> {
    if rt.busy.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return Err("正在检查、下载或安装更新，请稍等片刻。".into());
    }
    let mut view = rt.view();
    view.phase = UpdatePhase::Checking;
    view.error = None;
    view.version = None;
    view.notes = None;
    view.published_at = None;
    view.downloaded = 0;
    view.total = None;
    view.progress = None;
    if let Ok(mut pending) = rt.pending.lock() { *pending = None; }
    if let Ok(mut downloaded) = rt.downloaded.lock() { *downloaded = None; }
    rt.publish(app, view);

    let updater = app.updater_builder().timeout(Duration::from_secs(30)).build().map_err(|e| friendly_error(&e.to_string()));
    let result = match updater {
        Ok(updater) => updater.check().await.map_err(|e| friendly_error(&e.to_string())),
        Err(message) => Err(message),
    };
    let checked_at = now_ms();
    remember_check(checked_at);
    let mut next = rt.view();
    next.checked_at_ms = Some(checked_at);
    match result {
        Ok(Some(update)) => {
            if let Ok(mut pending) = rt.pending.lock() { *pending = Some(update.clone()); }
            next.phase = UpdatePhase::Available;
            next.version = Some(update.version.clone());
            next.notes = update.body.clone();
            next.published_at = update.date.map(|d| d.to_string());
            next.error = None;
            rt.publish(app, next.clone());
            let auto_download = store::load().settings.update.auto_download;
            if !manual && auto_download {
                rt.busy.store(false, Ordering::SeqCst);
                return Ok(next);
            }
            rt.busy.store(false, Ordering::SeqCst);
            Ok(next)
        }
        Ok(None) => {
            if let Ok(mut pending) = rt.pending.lock() { *pending = None; }
            next.phase = UpdatePhase::UpToDate;
            next.version = None;
            next.notes = None;
            next.published_at = None;
            next.error = None;
            next.downloaded = 0;
            next.total = None;
            next.progress = None;
            rt.publish(app, next.clone());
            rt.busy.store(false, Ordering::SeqCst);
            Ok(next)
        }
        Err(message) => {
            stackcore::diagnostics::error("updater", &format!("检查更新失败：{message}"));
            next.phase = UpdatePhase::Error;
            next.error = Some(message.clone());
            rt.publish(app, next);
            rt.busy.store(false, Ordering::SeqCst);
            Err(message)
        }
    }
}

#[tauri::command]
pub fn get_update_state(runtime: State<'_, UpdateRuntime>) -> UpdateView { runtime.view() }

#[tauri::command]
pub async fn check_for_update(app: AppHandle, runtime: State<'_, UpdateRuntime>, manual: bool) -> Result<UpdateView, String> {
    let rt = runtime.inner();
    let result = run_check(&app, rt, manual).await;
    if let Ok(view) = &result {
        if view.phase == UpdatePhase::Available && !manual {
            let pref = store::load().settings.update.auto_download;
            if pref {
                if let Some(update) = rt.pending.lock().ok().and_then(|slot| slot.clone()) {
                    start_background_download(app.clone(), update);
                }
            }
        }
    }
    result
}

#[tauri::command]
pub async fn install_update(app: AppHandle, runtime: State<'_, UpdateRuntime>) -> Result<UpdateView, String> {
    let rt = runtime.inner();
    if rt.busy.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return Err("正在检查或下载更新，请稍等片刻。".into());
    }
    let Some(update) = rt.pending.lock().ok().and_then(|mut slot| slot.take()) else {
        rt.busy.store(false, Ordering::SeqCst);
        return Err("当前没有待安装的更新，请先检查更新。".into());
    };
    let cached = rt.downloaded.lock().ok().and_then(|mut slot| slot.take()).filter(|item| item.version == update.version);
    let bytes = match cached {
        Some(item) => item.bytes,
        None => match download_locked(&app, rt, &update).await {
            Ok(bytes) => bytes,
            Err(message) => {
                stackcore::diagnostics::error("updater", &format!("安装前下载更新失败：{message}"));
                let mut current = rt.view();
                current.phase = UpdatePhase::Error;
                current.error = Some(message.clone());
                if let Ok(mut pending) = rt.pending.lock() { *pending = Some(update); }
                rt.busy.store(false, Ordering::SeqCst);
                rt.publish(&app, current);
                return Err(message);
            }
        },
    };
    let mut current = rt.view();
    current.phase = UpdatePhase::Installing;
    current.progress = Some(100);
    rt.publish(&app, current.clone());
    match update.install(&bytes) {
        Ok(()) => {
            rt.busy.store(false, Ordering::SeqCst);
            Ok(rt.view())
        }
        Err(error) => {
            let message = friendly_error(&error.to_string());
            stackcore::diagnostics::error("updater", &format!("启动更新安装器失败：{message}"));
            let mut view = rt.view();
            view.phase = UpdatePhase::Error;
            view.error = Some(message.clone());
            if let Ok(mut pending) = rt.pending.lock() { *pending = Some(update); }
            rt.busy.store(false, Ordering::SeqCst);
            rt.publish(&app, view);
            Err(message)
        }
    }
}

#[tauri::command]
pub fn set_update_preferences(app: AppHandle, auto_check: bool, auto_download: bool, interval_hours: u32) -> serde_json::Value {
    if ![6, 12, 24, 168].contains(&interval_hours) {
        return serde_json::json!({"ok": false, "error": "检查间隔只能是 6、12、24 或 168 小时。"});
    }
    let mut db = store::load();
    db.settings.update.auto_check = auto_check;
    db.settings.update.auto_download = auto_download;
    db.settings.update.interval_hours = interval_hours;
    let ok = store::save(&db);
    if ok.is_ok() { let _ = app.emit("update-preferences", &db.settings.update); }
    serde_json::json!({"ok": ok.is_ok(), "preferences": db.settings.update, "error": ok.err()})
}

pub fn start_background(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        // Give the UI time to paint before the first background request.
        tokio::time::sleep(Duration::from_secs(8)).await;
        loop {
            let prefs = store::load().settings.update;
            let due = prefs.last_checked_at_ms == 0 || now_ms().saturating_sub(prefs.last_checked_at_ms) >= prefs.interval_hours as u64 * 3_600_000;
            if prefs.auto_check && due {
                let state = app.state::<UpdateRuntime>();
                if let Ok(view) = run_check(&app, state.inner(), false).await {
                    if view.phase == UpdatePhase::Available && prefs.auto_download {
                        if let Some(update) = state.inner().pending.lock().ok().and_then(|slot| slot.clone()) {
                            start_background_download(app.clone(), update);
                        }
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
}
