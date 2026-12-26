//! 桌面更新提醒：独立的置顶小窗，按设置停靠在屏幕角落，可自动消失。
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder};

static PAYLOAD: OnceLock<Mutex<Value>> = OnceLock::new();
fn payload_cell() -> &'static Mutex<Value> { PAYLOAD.get_or_init(|| Mutex::new(json!({}))) }
pub fn get_payload() -> Value { payload_cell().lock().map(|g| g.clone()).unwrap_or(Value::Null) }

fn position_window(app: &AppHandle, win: &tauri::WebviewWindow) -> Result<(), String> {
    let db = stackcore::store::load();
    let pos = db.settings.notify_position.as_str();
    let (mw, mh, ox, oy, scale) = if let Ok(Some(m)) = app.primary_monitor() {
        let s = m.size(); let p = m.position(); let sc = m.scale_factor();
        (s.width as f64, s.height as f64, p.x as f64, p.y as f64, sc)
    } else { (1920.0, 1080.0, 0.0, 0.0, 1.0) };
    let size = win.outer_size().map_err(|e| e.to_string())?;
    let ww = size.width as f64; let wh = size.height as f64;
    let margin = 18.0 * scale;
    let bottom_extra = 56.0 * scale; // 给任务栏留出空间，避免提醒被任务栏盖住
    let x = match pos {
        "top-left" | "bottom-left" => ox + margin,
        "top-center" | "bottom-center" => ox + (mw - ww) / 2.0,
        _ => ox + mw - ww - margin,
    };
    let y = match pos {
        "bottom-left" | "bottom-right" | "bottom-center" => oy + mh - wh - margin - bottom_extra,
        _ => oy + margin + 8.0,
    };
    win.set_position(PhysicalPosition::new(x.max(ox) as i32, y.max(oy) as i32)).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn show(app: &AppHandle, title: &str, body: &str, count: usize, gh: usize, web: usize, duration: u64) -> Result<Value, String> {
    let payload = json!({"title": title, "body": body, "count": count, "github": gh, "web": web, "duration": duration});
    if let Ok(mut g) = payload_cell().lock() { *g = payload.clone(); }
    if let Some(win) = app.get_webview_window("update-notify") {
        let _ = app.emit_to("update-notify", "notify-refresh", payload.clone());
        let _ = position_window(app, &win);
        let _ = win.show();
        return Ok(json!({"ok": true, "reused": true}));
    }
    let win = WebviewWindowBuilder::new(app, "update-notify", WebviewUrl::App("notify.html".into()))
        .title("StackDeck 更新提醒")
        .inner_size(372.0, 118.0)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .visible(false)
        .build().map_err(|e| format!("创建提醒窗口失败：{e}"))?;
    position_window(app, &win)?;
    win.show().map_err(|e| format!("显示提醒窗口失败：{e}"))?;
    Ok(json!({"ok": true}))
}

fn pending_updates() -> (Vec<String>, usize, usize) {
    let db = stackcore::store::load();
    let mut items: Vec<String> = Vec::new();
    let mut gh = 0usize; let mut web = 0usize;
    for s in &db.sources {
        if s.repo.eq_ignore_ascii_case("QIUZAIYOU/StackDeck") || s.program.eq_ignore_ascii_case("StackDeck") { continue; }
        if s.status == "ok" && !s.local_version.trim().is_empty() && !s.latest_version.trim().is_empty() && stackcore::updates::is_newer(&s.local_version, &s.latest_version) {
            gh += 1; items.push(format!("{} {} → {}", s.program, s.local_version, s.latest_version));
        }
    }
    for w in &db.web_sources {
        let pending = w.status == "ok" && !w.download_url.trim().is_empty() && !w.local_version.trim().is_empty() && !w.latest_version.trim().is_empty() && stackcore::updates::compare_version(&w.latest_version, &w.local_version) == std::cmp::Ordering::Greater;
        if pending {
            web += 1; items.push(format!("{} {} → {}", if w.name.trim().is_empty() { &w.program } else { &w.name }, w.local_version, w.latest_version));
        }
    }
    (items, gh, web)
}

/// 检查是否有待更新软件并弹桌面提醒。force=true 时忽略去重，用于「发送测试提醒」。
pub fn check_and_notify(app: &AppHandle, force: bool) -> Value {
    let db = stackcore::store::load();
    let enabled = db.settings.desktop_notify;
    if !enabled && !force { return json!({"ok": true, "skipped": "disabled"}); }
    let (items, gh, web) = pending_updates();
    let count = items.len();
    let duration = db.settings.notify_duration_secs;
    if count == 0 {
        if force {
            return match show(app, "StackDeck 更新提醒", "当前没有发现可更新软件；有新版本时会在这里提醒你。", 0, 0, 0, duration) {
                Ok(v) => json!({"ok": true, "shown": true, "test": true, "count": 0, "result": v}),
                Err(e) => json!({"ok": false, "error": e}),
            };
        }
        return json!({"ok": true, "skipped": "no-updates", "count": 0});
    }
    let sig = format!("{}|gh={}|web={}", items.join("||"), gh, web);
    if !force && db.settings.notify_last_signature == sig { return json!({"ok": true, "skipped": "already-notified", "count": count}); }
    let preview: Vec<String> = items.iter().take(2).cloned().collect();
    let body = if count > 2 { format!("{} 等 {} 个软件有新版本", preview.join("、"), count) } else { preview.join("、") };
    let title = format!("发现 {} 个软件更新", count);
    match show(app, &title, &body, count, gh, web, duration) {
        Ok(v) => {
            let mut db2 = stackcore::store::load(); db2.settings.notify_last_signature = sig; let _ = stackcore::store::save(&db2);
            stackcore::diagnostics::info("notify", &format!("桌面更新提醒已显示：{} 个更新（GitHub {} / 网页 {}）", count, gh, web));
            json!({"ok": true, "shown": true, "count": count, "result": v})
        }
        Err(e) => { stackcore::diagnostics::warn("notify", &e); json!({"ok": false, "error": e}) }
    }
}
