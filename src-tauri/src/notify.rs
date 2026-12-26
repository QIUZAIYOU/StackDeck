//! 桌面更新提醒：独立的置顶小窗，按设置停靠在屏幕角落，可自动消失。
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder};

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

pub fn show(app: &AppHandle, title: &str, body: &str, count: usize, gh: usize, web: usize, wg: usize, ch: usize, sk: usize, duration: u64) -> Result<Value, String> {
    let payload = json!({"title": title, "body": body, "count": count, "github": gh, "web": web, "winget": wg, "choco": ch, "scoop": sk, "duration": duration});
    if let Ok(mut g) = payload_cell().lock() { *g = payload.clone(); }
    // 每次提醒都重建窗口，确保页面重新加载并读取最新 payload，避免复用隐藏窗口时事件丢失。
    if let Some(win) = app.get_webview_window("update-notify") { let _ = win.destroy(); }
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

fn norm_key(s: &str) -> String { s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect() }

fn base_norm(s: &str) -> String {
    let lower = s.to_lowercase();
    let mut cut = lower.len();
    for pat in ["(", "（", "版本", " version"] { if let Some(i) = lower.find(pat) { if i < cut { cut = i; } } }
    let base = &lower[..cut];
    let mut keep: Vec<&str> = Vec::new();
    for t in base.split_whitespace() {
        let versionish = t.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) && (t.contains('.') || t.chars().all(|c| c.is_ascii_digit())) && !t.contains('-');
        let go_versionish = t.chars().any(|c| c.is_ascii_digit()) && t.contains('.') && t.chars().next().map(|c| c.is_ascii_alphabetic()).unwrap_or(false) && t.len() > 3;
        if versionish || go_versionish { break; }
        keep.push(t);
    }
    norm_key(&keep.join(" "))
}

fn stable_caps(db: &stackcore::store::Db) -> std::collections::HashMap<String, String> {
    let mut caps: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for w in &db.web_sources {
        if w.status != "ok" || w.version_source_url.trim().is_empty() || w.latest_version.trim().is_empty() { continue; }
        for raw in [w.program.as_str(), w.name.as_str()] {
            for key in [norm_key(raw), base_norm(raw)] {
                if key.is_empty() { continue; }
                let newer = caps.get(&key).map(|prev| stackcore::updates::compare_version(&w.latest_version, prev) == std::cmp::Ordering::Greater).unwrap_or(true);
                if newer { caps.insert(key, w.latest_version.trim().to_string()); }
            }
        }
    }
    caps
}

fn cap_for(caps: &std::collections::HashMap<String, String>, program: &str) -> Option<String> {
    for key in [norm_key(program), base_norm(program)] { if let Some(v) = caps.get(&key) { return Some(v.clone()); } }
    None
}

/// 收集所有来源的待更新软件，并按程序名去重，只保留版本号最高的那个来源。
fn pending_updates() -> (Vec<String>, usize, usize, usize, usize, usize) {
    let db = stackcore::store::load();
    let caps = stable_caps(&db);
    let mut best: std::collections::BTreeMap<String, (String, String, String, &'static str)> = std::collections::BTreeMap::new();
    let mut add = |kind: &'static str, program: &str, local: &str, latest: &str| {
        let prog = program.trim(); let lo = local.trim(); let hi = latest.trim();
        if prog.is_empty() || lo.is_empty() || hi.is_empty() { return; }
        if stackcore::updates::compare_version(hi, lo) != std::cmp::Ordering::Greater { return; }
        let key = norm_key(prog);
        if key.is_empty() { return; }
        let replace = match best.get(&key) {
            None => true,
            Some((_, _, prev, _)) => stackcore::updates::compare_version(hi, prev) == std::cmp::Ordering::Greater,
        };
        if replace { best.insert(key, (prog.to_string(), lo.to_string(), hi.to_string(), kind)); }
    };
    for s in &db.sources {
        if s.repo.eq_ignore_ascii_case("QIUZAIYOU/StackDeck") || s.program.eq_ignore_ascii_case("StackDeck") { continue; }
        if s.status == "ok" { add("github", &s.program, &s.local_version, &s.latest_version); }
    }
    for w in &db.web_sources {
        if w.status == "ok" && !w.download_url.trim().is_empty() { add("web", if w.name.trim().is_empty() { &w.program } else { &w.name }, &w.local_version, &w.latest_version); }
    }
    for g in &db.winget_sources {
        if g.status != "ok" { continue; }
        // 稳定版约束：Winget 最新版高于带版本来源页的网页源稳定版时，忽略这条 Winget 更新。
        if let Some(cap) = cap_for(&caps, &g.program) { if stackcore::updates::compare_version(&g.latest_version, &cap) == std::cmp::Ordering::Greater { continue; } }
        add("winget", &g.program, &g.local_version, &g.latest_version);
    }
    for c in &db.chocolatey_sources {
        if c.status != "ok" { continue; }
        if let Some(cap) = cap_for(&caps, &c.program) { if stackcore::updates::compare_version(&c.latest_version, &cap) == std::cmp::Ordering::Greater { continue; } }
        add("choco", &c.program, &c.local_version, &c.latest_version);
    }
    for s in &db.scoop_sources {
        if s.status != "ok" { continue; }
        if let Some(cap) = cap_for(&caps, &s.program) { if stackcore::updates::compare_version(&s.latest_version, &cap) == std::cmp::Ordering::Greater { continue; } }
        add("scoop", &s.program, &s.local_version, &s.latest_version);
    }
    let mut gh = 0usize; let mut web = 0usize; let mut wg = 0usize; let mut ch = 0usize; let mut sk = 0usize;
    let mut items: Vec<String> = Vec::new();
    for (_, (program, local, latest, kind)) in best {
        match kind { "github" => gh += 1, "web" => web += 1, "winget" => wg += 1, "choco" => ch += 1, "scoop" => sk += 1, _ => {} }
        items.push(format!("{} {} → {}", program, local, latest));
    }
    (items, gh, web, wg, ch, sk)
}

/// 检查是否有待更新软件并弹桌面提醒。force=true 时忽略去重，用于「发送测试提醒」。
pub fn check_and_notify(app: &AppHandle, force: bool) -> Value {
    let db = stackcore::store::load();
    let enabled = db.settings.desktop_notify;
    if !enabled && !force { return json!({"ok": true, "skipped": "disabled"}); }
    let (items, gh, web, wg, ch, sk) = pending_updates();
    let count = items.len();
    let duration = db.settings.notify_duration_secs;
    if count == 0 {
        if force {
            return match show(app, "StackDeck 更新提醒", "当前没有发现可更新软件；有新版本时会在这里提醒你。", 0, 0, 0, 0, 0, 0, duration) {
                Ok(v) => json!({"ok": true, "shown": true, "test": true, "count": 0, "result": v}),
                Err(e) => json!({"ok": false, "error": e}),
            };
        }
        return json!({"ok": true, "skipped": "no-updates", "count": 0});
    }
    let sig = format!("{}|gh={}|web={}|wg={}|ch={}|sk={}", items.join("||"), gh, web, wg, ch, sk);
    if !force && db.settings.notify_last_signature == sig { return json!({"ok": true, "skipped": "already-notified", "count": count}); }
    let preview: Vec<String> = items.iter().take(2).cloned().collect();
    let body = if count > 2 { format!("{} 等 {} 个软件有新版本", preview.join("、"), count) } else { preview.join("、") };
    let title = format!("发现 {} 个软件更新", count);
    match show(app, &title, &body, count, gh, web, wg, ch, sk, duration) {
        Ok(v) => {
            let mut db2 = stackcore::store::load(); db2.settings.notify_last_signature = sig; let _ = stackcore::store::save(&db2);
            stackcore::diagnostics::info("notify", &format!("桌面更新提醒已显示：{} 个更新（GitHub {} / 网页 {} / Winget {} / Chocolatey {} / Scoop {}）", count, gh, web, wg, ch, sk));
            json!({"ok": true, "shown": true, "count": count, "result": v})
        }
        Err(e) => { stackcore::diagnostics::warn("notify", &e); json!({"ok": false, "error": e}) }
    }
}
