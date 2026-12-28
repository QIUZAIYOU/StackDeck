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

static GEN_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static READY_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static DISPLAY_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn mark_ready(gen: u64) {
    READY_GEN.store(gen, std::sync::atomic::Ordering::SeqCst);
}

fn wait_removed(app: &AppHandle) {
    for _ in 0..50 {
        if app.get_webview_window("update-notify").is_none() { break; }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
}

fn wait_ready(gen: u64) -> bool {
    for _ in 0..80 {
        if READY_GEN.load(std::sync::atomic::Ordering::SeqCst) == gen { return true; }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    false
}

pub fn show(app: &AppHandle, title: &str, body: &str, count: usize, gh: usize, web: usize, wg: usize, ch: usize, sk: usize, duration: u64) -> Result<Value, String> {
    // 先清理旧窗口并等待 WebView 标签真正释放，避免 destroy 尚未完成就重建导致 “already exists”。
    if let Some(win) = app.get_webview_window("update-notify") { let _ = win.destroy(); }
    wait_removed(app);
    if let Some(win) = app.get_webview_window("update-notify") { let _ = win.close(); wait_removed(app); }
    if app.get_webview_window("update-notify").is_some() { return Err("旧提醒窗口尚未关闭，请稍后重试".into()); }

    let mut last_err = String::new();
    for attempt in 0..2 {
        let gen = GEN_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let payload = json!({"title": title, "body": body, "count": count, "github": gh, "web": web, "winget": wg, "choco": ch, "scoop": sk, "duration": duration, "gen": gen});
        if let Ok(mut g) = payload_cell().lock() { *g = payload; }
        READY_GEN.store(0, std::sync::atomic::Ordering::SeqCst);
        let win = match WebviewWindowBuilder::new(app, "update-notify", WebviewUrl::App("notify.html".into()))
            .title("StackDeck 更新提醒")
            .inner_size(372.0, 118.0)
            .decorations(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .focused(false)
            .visible(false)
            .build()
        {
            Ok(w) => w,
            Err(e) => { last_err = format!("创建提醒窗口失败：{e}"); wait_removed(app); continue; }
        };
        let _ = position_window(app, &win);
        // 等提醒页完成首次渲染并回报 notify_ready 后再显示窗口，避免 WebView2 白屏被直接展示给用户。
        if wait_ready(gen) {
            DISPLAY_GEN.store(gen, std::sync::atomic::Ordering::SeqCst);
            win.show().map_err(|e| format!("显示提醒窗口失败：{e}"))?;
            if duration > 0 {
                let app_guard = app.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(duration + 3));
                    // 页面未就绪时兜底清理空白窗口；正常页面由 notify.html 的计时器负责关闭，悬停暂停不受影响。
                    if DISPLAY_GEN.load(std::sync::atomic::Ordering::SeqCst) == gen && READY_GEN.load(std::sync::atomic::Ordering::SeqCst) != gen {
                        if let Some(w) = app_guard.get_webview_window("update-notify") { let _ = w.destroy(); }
                        stackcore::diagnostics::warn("notify", "提醒页面未就绪，已清理空白提醒窗口");
                    }
                });
            }
            if attempt > 0 { stackcore::diagnostics::info("notify", "提醒窗口首次加载超时，重试后已正常显示"); }
            return Ok(json!({"ok": true, "attempt": attempt + 1}));
        }
        last_err = "提醒页面加载超时（WebView2 未就绪）".into();
        stackcore::diagnostics::warn("notify", &format!("提醒页面第 {} 次加载未就绪，准备重试", attempt + 1));
        let _ = win.destroy();
        wait_removed(app);
    }
    Err(last_err)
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
    let programs = stackcore::inventory::list_programs().unwrap_or_default();
    let caps = stable_caps(&db);
    // 通知必须和「可更新」页看到的是同一份数据：各更新源里的本地版本可能落后于本机已安装版本
    // （例如网页源升级后，旧的 Winget 源还留着旧本地版本），按去掉版本号的程序名对照本机程序清单取较高版本。
    let effective_local = |program: &str, stored: &str| -> String {
        let key = base_norm(program);
        let mut best = stored.trim().to_string();
        if !key.is_empty() {
            for p in &programs {
                let v = p.version.trim();
                if v.is_empty() || base_norm(&p.name) != key { continue; }
                if best.is_empty() || stackcore::updates::compare_version(v, &best) == std::cmp::Ordering::Greater { best = v.to_string(); }
            }
        }
        best
    };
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
        if s.status == "ok" { let local = effective_local(&s.program, &s.local_version); add("github", &s.program, &local, &s.latest_version); }
    }
    for w in &db.web_sources {
        if w.status == "ok" && !w.download_url.trim().is_empty() { let prog = if w.name.trim().is_empty() { w.program.as_str() } else { w.name.as_str() }; let local = effective_local(prog, &w.local_version); add("web", prog, &local, &w.latest_version); }
    }
    for g in &db.winget_sources {
        if g.status != "ok" { continue; }
        // 稳定版约束：Winget 最新版高于带版本来源页的网页源稳定版时，默认忽略这条 Winget 更新；
        // 用户打开「允许 Winget 灰度/预发布版本」后放行。
        if !db.settings.winget_allow_prerelease {
            if let Some(cap) = cap_for(&caps, &g.program) { if stackcore::updates::compare_version(&g.latest_version, &cap) == std::cmp::Ordering::Greater { continue; } }
        }
        let local = effective_local(&g.program, &g.local_version); add("winget", &g.program, &local, &g.latest_version);
    }
    for c in &db.chocolatey_sources {
        if c.status != "ok" { continue; }
        if let Some(cap) = cap_for(&caps, &c.program) { if stackcore::updates::compare_version(&c.latest_version, &cap) == std::cmp::Ordering::Greater { continue; } }
        let local = effective_local(&c.program, &c.local_version); add("choco", &c.program, &local, &c.latest_version);
    }
    for s in &db.scoop_sources {
        if s.status != "ok" { continue; }
        if let Some(cap) = cap_for(&caps, &s.program) { if stackcore::updates::compare_version(&s.latest_version, &cap) == std::cmp::Ordering::Greater { continue; } }
        let local = effective_local(&s.program, &s.local_version); add("scoop", &s.program, &local, &s.latest_version);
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
    // 正在更新/安装时不要插播「发现 N 个更新」，等更新结果提醒自己说清楚。
    if !force && crate::tasks::has_running_update() { return json!({"ok": true, "skipped": "updating"}); }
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

/// 全局应用句柄：后台升级流程不额外传参也能弹「更新结果」提醒。
static APP: OnceLock<AppHandle> = OnceLock::new();
pub fn set_app(app: &AppHandle) { let _ = APP.set(app.clone()); }
pub fn app() -> Option<&'static AppHandle> { APP.get() }

/// 列表文案：最多列出 3 个程序名，超过时补「等 N 个」。
fn short_list(names: &[String]) -> String {
    let shown: Vec<String> = names.iter().take(3).cloned().collect();
    if names.len() > shown.len() { format!("{} 等 {} 个", shown.join("、"), names.len()) } else { shown.join("、") }
}

/// 更新结果提醒文案：成功后说清是哪几个软件更新成功，不再重复“发现 N 个更新”。
pub fn result_copy(ok: &[String], fail: &[String]) -> (String, String) {
    let ok_names: Vec<String> = ok.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    let fail_names: Vec<String> = fail.iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    if !ok_names.is_empty() && !fail_names.is_empty() {
        (format!("更新完成：{} 个成功，{} 个失败", ok_names.len(), fail_names.len()),
         format!("已更新：{}；失败：{}", short_list(&ok_names), short_list(&fail_names)))
    } else if !ok_names.is_empty() {
        (format!("{} 个软件更新成功", ok_names.len()), format!("已更新：{}", short_list(&ok_names)))
    } else {
        (format!("{} 个软件更新失败", fail_names.len()), format!("失败：{}（详情见可更新页）", short_list(&fail_names)))
    }
}

/// 更新完成后记下当前待更新集合的签名：刚更新完就不再紧接着弹“发现 N 个更新”，等出现新的待更新再提醒。
fn remember_pending_signature() {
    let (items, gh, web, wg, ch, sk) = pending_updates();
    let sig = format!("{}|gh={}|web={}|wg={}|ch={}|sk={}", items.join("||"), gh, web, wg, ch, sk);
    let mut db = stackcore::store::load();
    db.settings.notify_last_signature = sig;
    let _ = stackcore::store::save(&db);
}

/// 升级/安装完成后弹一次结果提醒：成功列出更新成功的软件名，失败列出失败项。
pub fn notify_update_result(app: &AppHandle, ok: &[String], fail: &[String]) -> Value {
    let db = stackcore::store::load();
    if !db.settings.desktop_notify { return json!({"ok": true, "skipped": "disabled"}); }
    if ok.is_empty() && fail.is_empty() { return json!({"ok": true, "skipped": "empty"}); }
    let (title, body) = result_copy(ok, fail);
    let duration = db.settings.notify_duration_secs;
    match show(app, &title, &body, 0, 0, 0, 0, 0, 0, duration) {
        Ok(v) => {
            remember_pending_signature();
            stackcore::diagnostics::info("notify", &format!("更新结果提醒已显示：{}", title));
            json!({"ok": true, "shown": true, "title": title, "count": ok.len() + fail.len(), "result": v})
        }
        Err(e) => { stackcore::diagnostics::warn("notify", &e); json!({"ok": false, "error": e}) }
    }
}
