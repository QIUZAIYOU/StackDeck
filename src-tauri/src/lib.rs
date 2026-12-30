//! StackDeck · Tauri 壳层：把 stackcore 的能力挂成命令给界面用
use serde_json::{json, Value};
use stackcore::{inventory, migrate, paths, store, trace, uninstall, updates, util};
use tauri::{Emitter, Manager};

pub mod tray;
pub mod notify;
pub mod tasks;
pub mod updater;

/// 关闭窗口时的行为：true = 退回托盘，false = 直接退出
fn close_to_tray(app: &tauri::AppHandle) -> bool {
    let db = store::load();
    let _ = app;
    db.settings.autostart_tray
}

#[tauri::command]
fn close_behavior() -> Value {
    json!({ "ok": true, "to_tray": store::load().settings.autostart_tray })
}

#[tauri::command]
fn set_close_behavior(to_tray: bool) -> Value {
    let mut db = store::load();
    db.settings.autostart_tray = to_tray;
    let ok = store::save(&db).is_ok();
    json!({ "ok": ok, "to_tray": to_tray })
}

/// 数据目录现状：现在在哪、是不是自定义的、占了多少
#[tauri::command]
fn data_dir_info() -> Value {
    let cur = paths::data_dir();
    let custom = paths::custom_data_dir().is_some();
    json!({
        "ok": true,
        "current": cur.to_string_lossy(),
        "default": paths::default_data_dir().to_string_lossy(),
        "install_dir": paths::install_dir().to_string_lossy(),
        "custom": custom,
        "size": paths::data_size(),
    })
}

/// 改数据目录，顺带把数据搬过去
#[tauri::command]
async fn move_data_dir(to: String) -> Value {
    let r = tokio::task::spawn_blocking(move || paths::move_data_dir(&to)).await;
    match r {
        Ok(rep) => json!(rep),
        Err(e) => json!({"ok": false, "error": format!("迁移任务失败: {}", e)}),
    }
}

#[tauri::command]
fn reset_data_dir() -> Value {
    json!(paths::reset_data_dir())
}

#[tauri::command]
async fn list_programs(force: Option<bool>) -> Value {
    if force.unwrap_or(false) { inventory::invalidate_cache(); }
    let joined = tokio::task::spawn_blocking(|| {
        match inventory::list_programs() {
            Ok(mut v) => {
                let procs: Vec<String> = inventory::running_processes().into_iter().map(|n| n.to_lowercase().replace(".exe", "")).filter(|s| !s.is_empty()).collect();
                for p in v.iter_mut() {
                    let uninstall_lower = p.uninstall_string.to_lowercase();
                    p.running = procs.iter().any(|s| uninstall_lower.contains(s));
                }
                json!({"ok": true, "items": v})
            }
            Err(e) => json!({"ok": false, "error": e}),
        }
    }).await;
    joined.unwrap_or_else(|e| json!({"ok": false, "error": format!("程序清单读取任务失败: {e}")}))
}

#[tauri::command]
fn list_web_sources() -> Value {
    let mut db = store::load();
    let programs = inventory::list_programs().unwrap_or_default();
    let mut changed = false;
    for s in db.web_sources.iter_mut() {
        if !programs.is_empty() {
            let bound = if s.bound_program_id.trim().is_empty() { None } else { programs.iter().find(|p| p.id == s.bound_program_id) };
            let matched = bound.or_else(|| {
                let target = s.program.trim().to_string();
                programs.iter().find(|p| {
                    let a = p.name.trim().to_lowercase(); let b = if target.is_empty() { s.name.trim().to_lowercase() } else { target.to_lowercase() };
                    !b.is_empty() && (a == b || a.starts_with(&b) || a.split("版本").next().unwrap_or(&a).trim() == b)
                })
            });
            if let Some(p) = matched {
                if s.local_version != p.version { s.local_version = p.version.clone(); changed = true; }
                if !s.bound_program_id.trim().is_empty() && (s.program != p.name || s.name != p.name) { s.program = p.name.clone(); s.name = p.name.clone(); changed = true; }
            }
        }
    }
    if changed { let _ = store::save(&db); }
    let items: Vec<Value> = db.web_sources.iter().map(|s| {
        let available = s.status == "ok" && !s.local_version.trim().is_empty() && !s.latest_version.trim().is_empty() && updates::compare_version(&s.latest_version, &s.local_version) == std::cmp::Ordering::Greater;
        let mut v = serde_json::to_value(s).unwrap_or(Value::Null);
        if let Some(o) = v.as_object_mut() { o.insert("update_available".into(), json!(available)); }
        v
    }).collect();
    json!({"ok": true, "items": items})
}

#[tauri::command]
fn add_web_source(name: String, program: String, url: String, version_regex: String, download_regex: String, local_version: String, manual_version: Option<String>, direct_download_url: Option<String>, version_source_url: Option<String>, version_source_regex: Option<String>) -> Value {
    let url = url.trim().to_string();
    let direct = direct_download_url.unwrap_or_default().trim().to_string();
    if !url.is_empty() && !(url.starts_with("http://") || url.starts_with("https://")) { return json!({"ok": false, "error": "页面链接必须以 http:// 或 https:// 开头"}); }
    if url.is_empty() && direct.is_empty() { return json!({"ok": false, "error": "页面链接和安装包直链至少填写一个"}); }
    if !direct.is_empty() && !(direct.starts_with("http://") || direct.starts_with("https://")) { return json!({"ok": false, "error": "安装包直链必须以 http:// 或 https:// 开头"}); }
    let vsrc = version_source_url.unwrap_or_default().trim().to_string();
    if !vsrc.is_empty() && !(vsrc.starts_with("http://") || vsrc.starts_with("https://")) { return json!({"ok": false, "error": "版本来源页必须以 http:// 或 https:// 开头"}); }
    let name = if name.trim().is_empty() { url.split('/').nth(2).unwrap_or("网页更新源").to_string() } else { name.trim().to_string() };
    let id = format!("web-{}", util::slug(&format!("{}-{}", name, url)));
    let src_id = id.clone();
    let src = store::WebSource { id, name, program: program.trim().to_string(), url, version_regex: version_regex.trim().to_string(), download_regex: download_regex.trim().to_string(), local_version: local_version.trim().to_string(), manual_version: manual_version.unwrap_or_default().trim().to_string(), direct_download_url: direct, version_source_url: vsrc, version_source_regex: version_source_regex.unwrap_or_default().trim().to_string(), ..Default::default() };
    let mut db = store::load();
    match stackcore::web_updates::upsert(&mut db, src) { Ok(()) => json!({"ok": true, "id": src_id}), Err(e) => json!({"ok": false, "error": e}) }
}

#[tauri::command]
fn bind_web_source_program(id: String, program_id: Option<String>) -> Value {
    let pid = program_id.unwrap_or_default().trim().to_string();
    let mut db = store::load();
    let Some(slot) = db.web_sources.iter_mut().find(|s| s.id == id) else { return json!({"ok": false, "error": "找不到这个网页更新源"}); };
    if pid.is_empty() {
        slot.bound_program_id.clear();
        slot.reason = "已解除程序绑定，等待重新核对".into();
    } else {
        let Ok(programs) = inventory::list_programs() else { return json!({"ok": false, "error": "读取本机程序失败"}); };
        let Some(p) = programs.iter().find(|p| p.id == pid) else { return json!({"ok": false, "error": "找不到所选的已安装程序"}); };
        slot.bound_program_id = p.id.clone();
        slot.name = p.name.clone();
        slot.program = p.name.clone();
        slot.local_version = p.version.clone();
        slot.reason = format!("已绑定本机程序 {} {}，等待重新核对", p.name, p.version);
    }
    match store::save(&db) { Ok(()) => json!({"ok": true}), Err(e) => json!({"ok": false, "error": e}) }
}

#[tauri::command]
fn update_web_source(id: String, name: String, program: String, url: String, version_regex: String, download_regex: String, manual_version: Option<String>, direct_download_url: Option<String>, version_source_url: Option<String>, version_source_regex: Option<String>) -> Value {
    let url = url.trim().to_string();
    let direct = direct_download_url.unwrap_or_default().trim().to_string();
    if !url.is_empty() && !(url.starts_with("http://") || url.starts_with("https://")) { return json!({"ok": false, "error": "页面链接必须以 http:// 或 https:// 开头"}); }
    if url.is_empty() && direct.is_empty() { return json!({"ok": false, "error": "页面链接和安装包直链至少填写一个"}); }
    if !direct.is_empty() && !(direct.starts_with("http://") || direct.starts_with("https://")) { return json!({"ok": false, "error": "安装包直链必须以 http:// 或 https:// 开头"}); }
    let mut db = store::load();
    let Some(slot) = db.web_sources.iter_mut().find(|s| s.id == id) else { return json!({"ok": false, "error": "找不到要编辑的网页更新源"}); };
    let name = if name.trim().is_empty() { url.split('/').nth(2).unwrap_or("网页更新源").to_string() } else { name.trim().to_string() };
    slot.name = name.clone();
    slot.program = if program.trim().is_empty() { name } else { program.trim().to_string() };
    slot.url = url; slot.version_regex = version_regex.trim().to_string(); slot.download_regex = download_regex.trim().to_string();
    slot.manual_version = manual_version.unwrap_or_default().trim().to_string();
    slot.direct_download_url = direct;
    slot.version_source_url = version_source_url.unwrap_or_default().trim().to_string();
    slot.version_source_regex = version_source_regex.unwrap_or_default().trim().to_string();
    if !slot.version_source_url.is_empty() && !(slot.version_source_url.starts_with("http://") || slot.version_source_url.starts_with("https://")) { return json!({"ok": false, "error": "版本来源页必须以 http:// 或 https:// 开头"}); }
    // 配置变更后旧的核对结果和下载缓存状态作废，交给下一次核对重新生成。
    slot.local_version.clear(); slot.latest_version.clear(); slot.download_url.clear(); slot.download_filename.clear();
    slot.status = "未核对".into(); slot.reason = "配置已修改，等待重新核对".into(); slot.checked_at = 0;
    slot.download_ready = false; slot.asset.clear(); slot.asset_sha256.clear();
    match store::save(&db) { Ok(()) => json!({"ok": true}), Err(e) => json!({"ok": false, "error": e}) }
}

#[tauri::command]
fn remove_web_source(id: String) -> Value {
    let mut db = store::load();
    let before = db.web_sources.len(); db.web_sources.retain(|s| s.id != id);
    if before == db.web_sources.len() { return json!({"ok": false, "error": "没有找到这个网页更新源"}); }
    match store::save(&db) { Ok(()) => json!({"ok": true}), Err(e) => json!({"ok": false, "error": e}) }
}

#[tauri::command]
async fn check_web_sources(ids: Option<Vec<String>>, app: tauri::AppHandle) -> Value {
    let joined = tokio::task::spawn_blocking(move || {
        let db = store::load();
        let targets: Vec<store::WebSource> = db.web_sources.iter().filter(|s| ids.as_ref().map(|list| list.iter().any(|id| id == &s.id)).unwrap_or(true)).cloned().collect();
        // 多个网页源互相独立，并行核对，避免串行等待所有网络请求。
        let checked: Vec<store::WebSource> = std::thread::scope(|scope| {
            let handles: Vec<_> = targets.into_iter().map(|s| scope.spawn(move || stackcore::web_updates::check_source(&s))).collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        let mut db = store::load(); let mut n = 0;
        for checked_src in checked { if let Some(slot) = db.web_sources.iter_mut().find(|x| x.id == checked_src.id) { *slot = checked_src; n += 1; } }
        let _ = store::save(&db); (n, db.web_sources)
    }).await;
    match joined { Ok((n, sources)) => { let _ = notify::check_and_notify(&app, false); json!({"ok": true, "checked": n, "sources": sources}) }, Err(e) => json!({"ok": false, "error": format!("网页更新源核对失败: {e}")}) }
}

#[tauri::command]
async fn install_web_update(id: String) -> Value {
    let name = store::load().web_sources.iter().find(|s| s.id == id).map(|s| s.program.clone()).unwrap_or_else(|| id.clone());
    let title = format!("安装 {}", name);
    tracked_task("update", &title, id.clone(), name.clone(), move || stackcore::web_updates::install_downloaded(&id)).await
}

#[tauri::command]
async fn download_web_update(id: String) -> Value {
    let name = store::load().web_sources.iter().find(|s| s.id == id).map(|s| s.program.clone()).unwrap_or_else(|| id.clone());
    let title = format!("下载 {}", name);
    tracked_task("update", &title, id.clone(), name.clone(), move || { let db = store::load(); let src = db.web_sources.iter().find(|s| s.id == id).cloned().ok_or("找不到网页更新源")?; stackcore::web_updates::download(&src) }).await
}

#[tauri::command]
fn list_github_sources() -> Value {
    let mut db = store::load();
    let programs = inventory::list_programs().unwrap_or_default();
    if !programs.is_empty() {
        let mut changed = false;
        for s in db.sources.iter_mut() {
            if s.repo.eq_ignore_ascii_case("QIUZAIYOU/StackDeck") || s.program.eq_ignore_ascii_case("StackDeck") { continue; }
            // 以当前安装登记为准刷新本地版本；找不到对应程序时清空本地版本，避免已卸载/外部升级后继续显示可更新。
            let v = updates::installed_version_for(s, &programs).unwrap_or_default();
            if s.local_version != v { s.local_version = v; changed = true; }
        }
        if changed { let _ = store::save(&db); }
    }
    // StackDeck 自身不进入更新源列表，避免一键更新把自己当第三方程序静默覆盖或退出。
    let items: Vec<Value> = db.sources.into_iter().filter(|s| {
        !s.repo.eq_ignore_ascii_case("QIUZAIYOU/StackDeck") && !s.program.eq_ignore_ascii_case("StackDeck") && !s.program.to_lowercase().starts_with("stackdeck ")
    }).map(|s| {
        let available = s.status == "ok" && !s.local_version.trim().is_empty() && !s.latest_version.trim().is_empty() && updates::compare_version(&s.latest_version, &s.local_version) == std::cmp::Ordering::Greater;
        let mut v = serde_json::to_value(&s).unwrap_or(Value::Null);
        if let Some(o) = v.as_object_mut() { o.insert("update_available".into(), json!(available)); }
        v
    }).collect();
    json!({"ok": true, "items": items})
}

#[tauri::command]
fn list_history() -> Value {
    json!({"ok": true, "items": store::load().history})
}

#[tauri::command]
fn app_state() -> Value {
    let db = store::load();
    let programs = inventory::list_programs().unwrap_or_default();
    let traced: Vec<&str> = db.meta.values().filter_map(|m| m.trace_id.as_deref()).collect();
    let ghs: Vec<_> = db.sources.to_vec();
    let updates_ready = ghs.iter().filter(|s| !s.latest_version.is_empty() && updates::is_newer(&s.local_version, &s.latest_version)).count();
    json!({
        "ok": true,
        "programs": programs,
        "sources": ghs,
        "traces": trace::list(),
        "captures": db.captures,
        "repo": store::index_repo(),
        "history": db.history,
        "settings": db.settings,
        "counts": {
            "programs": programs.len(),
            "updates": updates_ready,
            "traced": traced.len(),
        }
    })
}

#[tauri::command]
fn scan_residuals(program_id: String) -> Value {
    let Ok(list) = inventory::list_programs() else { return json!({"ok": false, "error": "枚举失败"}); };
    let Some(p) = list.iter().find(|x| x.id == program_id) else { return json!({"ok": false, "error": "找不到程序"}); };
    json!({"ok": true, "items": uninstall::scan_residual(p)})
}

#[tauri::command]
async fn run_uninstall(program_id: String, silent: bool) -> Value {
    match tokio::task::spawn_blocking(move || {
    let Ok(list) = inventory::list_programs() else { return json!({"ok": false, "error": "枚举失败"}); };
    let Some(p) = list.iter().find(|x| x.id == program_id) else { return json!({"ok": false, "error": "找不到程序"}); };
    let current = store::load().settings;
    // 先结束占用该目录的进程，否则卸载程序会因文件被占用而失败
    let killed = uninstall::kill_processes_using(&p.install_location);
    let restore_note = if current.restore_point_before_reg { match stackcore::features::restore_point(&format!("StackDeck 卸载 {} 前备份", p.name)) { Ok(m) => m, Err(e) => format!("还原点未创建：{e}") } } else { "设置未要求卸载前创建还原点".into() };
    let (code, out) = uninstall::run_official(p, silent);
    inventory::invalidate_cache();
    let mut db = store::load();
    store::add_history(&mut db, store::HistoryEntry {
        id: format!("h-{}", util::now_unix()),
        created: util::now_unix(),
        title: format!("卸载 {}", p.name),
        action: "uninstall".into(),
        program: p.name.clone(),
        result: if code == Some(0) { "ok".into() } else { "warn".into() },
        detail: format!("{} · 还原点：{}", out.chars().take(360).collect::<String>(), restore_note),
        undo: None,
        rollback_state: "none".into(),
    });
    let _ = store::save(&db);
    json!({"ok": true, "code": code, "output": out, "killed": killed, "scan_residual": current.scan_residual_after_uninstall, "restore_point": restore_note})
    }).await { Ok(v) => v, Err(e) => json!({"ok": false, "error": format!("卸载任务失败：{e}")}) }
}

static MIGRATION_PROGRESS: std::sync::Mutex<Option<Value>> = std::sync::Mutex::new(None);
static MIGRATION_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn set_mig_progress(percent: u32, stage: &str, detail: &str, running: bool, error: Option<&str>) {
    let mut g = MIGRATION_PROGRESS.lock().unwrap_or_else(|e| e.into_inner());
    let slot = g.get_or_insert_with(|| json!({"logs": []}));
    let Some(obj) = slot.as_object_mut() else { return };
    obj.insert("percent".into(), json!(percent));
    obj.insert("stage".into(), json!(stage));
    obj.insert("detail".into(), json!(detail));
    obj.insert("running".into(), json!(running));
    obj.insert("error".into(), json!(error));
    if running {
        let line = format!("{}% · {} · {}", percent, stage, detail);
        let logs = obj.entry("logs").or_insert_with(|| json!([]));
        if let Some(arr) = logs.as_array_mut() {
            if arr.last().and_then(|v| v.as_str()) != Some(line.as_str()) {
                arr.push(json!(line));
                if arr.len() > 80 { let n = arr.len() - 80; arr.drain(0..n); }
            }
        }
    }
}

fn finish_mig_progress(ok: bool, error: Option<String>, logs: Option<Vec<String>>, program: &str, source: &str, target: &str) {
    let mut g = MIGRATION_PROGRESS.lock().unwrap_or_else(|e| e.into_inner());
    let old_percent = g.as_ref().and_then(|v| v.get("percent")).and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let old_logs = g.as_ref().and_then(|v| v.get("logs")).cloned().unwrap_or_else(|| json!([]));
    let final_logs = logs.filter(|l| !l.is_empty()).map(|l| json!(l)).unwrap_or(old_logs);
    *g = Some(json!({
        "running": false,
        "percent": if ok { 100 } else { old_percent },
        "stage": if ok { "完成" } else { "失败" },
        "detail": if ok { format!("{} 已迁移到 {}", program, target) } else { error.clone().unwrap_or_else(|| "迁移未完成".into()) },
        "error": error,
        "logs": final_logs,
        "program": program,
        "source": source,
        "target": target,
    }));
}

#[tauri::command]
fn migration_progress() -> Value {
    MIGRATION_PROGRESS.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or(Value::Null)
}

#[tauri::command]
fn migration_default_root() -> String {
    migrate::default_target_root()
}

#[tauri::command]
async fn pick_installer_file(current: Option<String>) -> Option<String> {
    let mut dialog = rfd::AsyncFileDialog::new().set_title("选择安装程序").add_filter("安装程序", &["exe", "msi", "msix"]);
    if let Some(path) = current.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let p = std::path::PathBuf::from(path.trim_matches('"'));
        if let Some(parent) = p.parent().filter(|p| p.is_dir()) { dialog = dialog.set_directory(parent); }
    }
    dialog.pick_file().await.map(|h| h.path().to_string_lossy().to_string())
}

#[tauri::command]
async fn pick_migration_folder(current: Option<String>) -> Option<String> {
    let mut dialog = rfd::AsyncFileDialog::new().set_title("选择迁移目标目录");
    if let Some(dir) = current.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let p = std::path::PathBuf::from(dir.trim_matches('"'));
        if p.is_dir() {
            dialog = dialog.set_directory(p);
        } else if let Some(parent) = p.parent().filter(|p| p.is_dir()) {
            dialog = dialog.set_directory(parent);
        }
    }
    dialog.pick_folder().await.map(|h| h.path().to_string_lossy().to_string())
}

#[tauri::command]
async fn assess_migration(program: String, target: String) -> Value {
    match tokio::task::spawn_blocking(move || migrate::assess(&program, &target)).await {
        Ok(Ok(a)) => json!({"ok": true, "assessment": a}),
        Ok(Err(e)) => json!({"ok": false, "error": e}),
        Err(e) => json!({"ok": false, "error": format!("迁移评估任务失败: {e}")}),
    }
}

#[tauri::command]
async fn normalize_migration_target(program: String, target: String, use_original_name: Option<bool>) -> Value {
    match tokio::task::spawn_blocking(move || {
        let folder = if use_original_name.unwrap_or(true) {
            let list = stackcore::inventory::list_programs().map_err(|e| format!("读取程序清单失败：{e}"))?;
            let p = list.iter().find(|x| x.name.eq_ignore_ascii_case(&program)).ok_or_else(|| format!("找不到程序：{program}"))?;
            let src = stackcore::util::norm_path(&p.install_location);
            let seg = std::path::Path::new(&src).file_name().and_then(|s| s.to_str()).unwrap_or("").trim().to_string();
            if seg.is_empty() { program.clone() } else { seg }
        } else { program.clone() };
        migrate::normalize_target_path_with_folder(&folder, &target)
    }).await {
        Ok(Ok((normalized, created, folder))) => json!({"ok": true, "target": normalized, "created": created, "folder": folder}),
        Ok(Err(e)) => json!({"ok": false, "error": e}),
        Err(e) => json!({"ok": false, "error": format!("目标目录处理任务失败: {e}")}),
    }
}

#[tauri::command]
async fn run_migration(program: String, target: String, keep_junction: Option<bool>, allow_overwrite: Option<bool>) -> Value {
    if MIGRATION_BUSY.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return json!({"ok": false, "error": "已有迁移任务在进行中，请等待它结束"});
    }
    {
        let mut g = MIGRATION_PROGRESS.lock().unwrap_or_else(|e| e.into_inner());
        *g = Some(json!({"running": true, "percent": 0, "stage": "准备", "detail": "正在校验源目录与目标目录", "error": null, "logs": [], "program": program, "target": target}));
    }
    let program_for_task = program.clone();
    let target_for_task = target.clone();
    let joined = tokio::task::spawn_blocking(move || {
        set_mig_progress(2, "评估", "正在重新核对迁移条件", true, None);
        let a = match migrate::assess(&program_for_task, &target_for_task) {
            Ok(a) => a,
            Err(e) => {
                finish_mig_progress(false, Some(e.clone()), None, &program_for_task, "", &target_for_task);
                return json!({"ok": false, "error": e, "program": program_for_task, "source": "", "target": target_for_task});
            }
        };
        let source = a.source.clone();
        if !a.blockers.is_empty() {
            let e = a.blockers.join("；");
            let logs = vec![format!("迁移被阻断：{e}")];
            finish_mig_progress(false, Some(e.clone()), Some(logs), &a.program, &source, &a.target);
            return json!({"ok": false, "error": e, "assessment": a, "program": a.program, "source": source, "target": target_for_task});
        }
        set_mig_progress(4, "结束占用进程", "正在结束占用源目录的程序", true, None);
        let killed = uninstall::kill_processes_using(&source);
        if !killed.is_empty() { std::thread::sleep(std::time::Duration::from_millis(400)); }
        let start_detail = format!("已结束 {} 个占用进程，开始搬移文件", killed.len());
        set_mig_progress(6, "迁移", &start_detail, true, None);
        let opts = migrate::MigrateOptions { keep_junction: keep_junction.unwrap_or(false), overwrite: allow_overwrite.unwrap_or(false) };
        let mut r = migrate::execute_with_progress(&a, &opts, &mut |p| set_mig_progress(p.percent, &p.stage, &p.detail, true, None));
        if !killed.is_empty() {
            r.log.insert(0, format!("迁移前结束了 {} 个占用进程（PID：{}）", killed.len(), killed.join(", ")));
        }
        inventory::invalidate_cache();
        // 写入真实历史记录（成功和失败都记）
        let now = util::now_unix();
        let detail = if r.ok {
            format!("{} → {}；搬移 {} 个文件，改写 {} 处引用{}，文件大小与 SHA-256 已核对{}", a.source, a.target, r.moved_files, r.rewritten, if r.junction_created { "，旧路径目录联结已建立" } else { "" }, if r.warnings.is_empty() { String::new() } else { format!("；{} 项警告（见迁移日志）", r.warnings.len()) })
        } else {
            format!("{} → {}；未完成：{}", a.source, a.target, r.error.clone().unwrap_or_default())
        };
        let mut db = store::load();
        store::add_history(&mut db, store::HistoryEntry {
            id: format!("h-{now}-migrate"),
            created: now,
            title: format!("迁移 {}", a.program),
            action: "migrate".into(),
            program: a.program.clone(),
            result: if r.ok { "ok".into() } else { "warn".into() },
            detail,
            undo: None,
            rollback_state: "none".into(),
        });
        let _ = store::save(&db);
        finish_mig_progress(r.ok, r.error.clone(), Some(r.log.clone()), &a.program, &a.source, &a.target);
        json!({"ok": r.ok, "result": r, "error": r.error, "killed": killed, "program": a.program, "source": a.source, "target": a.target})
    }).await;
    MIGRATION_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
    match joined {
        Ok(v) => v,
        Err(e) => {
            let msg = format!("迁移任务异常中断: {e}");
            finish_mig_progress(false, Some(msg.clone()), None, &program, "", &target);
            json!({"ok": false, "error": msg})
        }
    }
}

#[tauri::command]
async fn check_sources(token: Option<String>, app: tauri::AppHandle) -> Value {
    let joined = tokio::task::spawn_blocking(move || {
        let token = token.filter(|t| !t.trim().is_empty()).or_else(stackcore::features::stored_github_token);
        let db = store::load();
        let targets = db.sources.clone();
        // GitHub 源核对是纯网络请求，互相独立，并行跑完再统一落盘。
        let checked: Vec<store::GithubSource> = std::thread::scope(|scope| {
            let handles: Vec<_> = targets.into_iter().map(|s| { let tok = token.clone(); scope.spawn(move || updates::check_source(&s, tok.as_deref())) }).collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        let mut db = store::load();
        let mut n = 0;
        for checked_src in checked {
            if let Some(slot) = db.sources.iter_mut().find(|x| x.id == checked_src.id) {
                *slot = checked_src;
                n += 1;
            }
        }
        let _ = store::save(&db);
        (n, db.sources)
    }).await;
    match joined {
        Ok((n, sources)) => { let _ = notify::check_and_notify(&app, false); json!({"ok": true, "checked": n, "sources": sources}) },
        Err(e) => json!({"ok": false, "error": format!("核对任务失败: {e}")}),
    }
}

#[tauri::command]
async fn discover_sources() -> Value {
    let joined = tokio::task::spawn_blocking(|| {
        let Ok(list) = inventory::list_programs() else { return json!({"ok": false, "error": "枚举失败"}); };
        let mut found = Vec::new();
        for p in list.iter() {
            if let Some(repo) = updates::lookup_known(&p.name) {
                found.push(json!({
                    "program": p.name,
                    "repo": repo,
                    "local_version": p.version,
                    "confidence": "high",
                    "reason": "已知清单命中",
                }));
            } else {
                for (repo, why) in updates::guess_repo(p) {
                    found.push(json!({
                        "program": p.name,
                        "repo": repo,
                        "local_version": p.version,
                        "confidence": "low",
                        "reason": why,
                    }));
                }
            }
        }
        json!({"ok": true, "items": found})
    }).await;
    joined.unwrap_or_else(|e| json!({"ok": false, "error": format!("发现任务失败: {e}")}))
}

#[tauri::command]
fn discovery_feed() -> Value { stackcore::discovery::feed() }

#[tauri::command]
async fn discovery_refresh(page: Option<u32>) -> Value {
    match tokio::task::spawn_blocking(move || stackcore::discovery::refresh(page)).await {
        Ok(v) => v,
        Err(e) => json!({"ok": false, "error": format!("发现刷新失败: {e}")}),
    }
}

#[tauri::command]
async fn discovery_detail(repo: String) -> Value {
    match tokio::task::spawn_blocking(move || stackcore::discovery::detail(&repo)).await {
        Ok(v) => v,
        Err(e) => json!({"ok": false, "error": format!("发现详情失败: {e}")}),
    }
}

#[tauri::command]
async fn discovery_add_source(repo: String, asset_id: Option<u64>) -> Value {
    match tokio::task::spawn_blocking(move || stackcore::discovery::add_source(&repo, asset_id)).await {
        Ok(v) => v,
        Err(e) => json!({"ok": false, "error": format!("加入更新源失败: {e}")}),
    }
}

#[tauri::command]
fn add_source(repo: String, program: String, local_version: String) -> Value {
    let repo = repo.trim().to_string();
    if !updates::valid_repo(&repo) {
        return json!({"ok": false, "error": "仓库名应为 owner/repo，只能包含英文字母、数字和 - _ ."});
    }
    let mut db = store::load();
    let src = store::GithubSource {
        id: format!("src-{}", util::slug(&repo)),
        repo,
        program,
        local_version,
        latest_version: String::new(),
        asset: String::new(),
        asset_url: String::new(),
        asset_sha256: String::new(),
        release_notes: String::new(),
        release_date: String::new(),
        prerelease: false,
        status: "ok".into(),
        confidence: "high".into(),
        reason: String::new(),
        checked_at: 0,
        download_ready: false,
    };
    let _ = updates::upsert_source(&mut db, src);
    json!({"ok": true})
}

#[tauri::command]
fn update_source_repo(id: String, repo: String) -> Value {
    let repo = repo.trim().to_string();
    if !updates::valid_repo(&repo) {
        return json!({"ok": false, "error": "仓库名应为 owner/repo，只能包含英文字母、数字和 - _ ."});
    }
    let mut db = store::load();
    let Some(slot) = db.sources.iter_mut().find(|s| s.id == id) else {
        return json!({"ok": false, "error": "没有找到这个更新源"});
    };
    slot.repo = repo;
    slot.latest_version.clear();
    slot.asset.clear();
    slot.asset_url.clear();
    slot.release_date.clear();
    slot.status = "ok".into();
    slot.reason.clear();
    slot.checked_at = 0;
    match store::save(&db) { Ok(()) => json!({"ok": true}), Err(e) => json!({"ok": false, "error": e}) }
}

#[tauri::command]
fn remove_source(id: String) -> Value {
    let mut db = store::load();
    let before = db.sources.len();
    db.sources.retain(|s| s.id != id);
    if db.sources.len() == before { return json!({"ok": false, "error": "没有找到这个更新源"}); }
    match store::save(&db) { Ok(()) => json!({"ok": true}), Err(e) => json!({"ok": false, "error": e}) }
}

#[tauri::command]
async fn capture_preview() -> Value {
    match tokio::task::spawn_blocking(|| stackcore::snapshot::capture(3)).await {
        Ok(s) => json!({"ok": true, "files": s.files.len(), "keys": s.keys.len(), "services": s.services.len()}),
        Err(e) => json!({"ok": false, "error": format!("快照任务失败: {e}")}),
    }
}

#[tauri::command]
fn load_trace(id: String) -> Value {
    match trace::load(&id) {
        Ok(r) => json!({"ok": true, "trace": r, "xml": trace::to_xml(&r)}),
        Err(e) => json!({"ok": false, "error": e}),
    }
}

#[tauri::command]
fn list_traces() -> Value {
    json!({"ok": true, "items": trace::list()})
}

#[tauri::command]
async fn index_repo() -> Value {
    match tokio::task::spawn_blocking(store::index_repo).await {
        Ok(items) => json!({"ok": true, "items": items}),
        Err(e) => json!({"ok": false, "error": format!("仓库索引任务失败: {e}")}),
    }
}

#[tauri::command]
async fn verify_repo() -> Value {
    match tokio::task::spawn_blocking(stackcore::features::verify_repo).await {
        Ok(Ok(items)) => json!({"ok": true, "items": items}),
        Ok(Err(e)) => json!({"ok": false, "error": e}),
        Err(e) => json!({"ok": false, "error": format!("仓库校验失败: {e}")}),
    }
}

#[tauri::command]
async fn clear_repo() -> Value {
    match tokio::task::spawn_blocking(stackcore::features::clear_repo).await {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => json!({"ok": false, "error": e}),
        Err(e) => json!({"ok": false, "error": format!("清理任务失败: {e}")}),
    }
}

#[tauri::command]
async fn import_repo(path: String) -> Value {
    match tokio::task::spawn_blocking(move || stackcore::features::import_repo(&path)).await {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => json!({"ok": false, "error": e}),
        Err(e) => json!({"ok": false, "error": format!("导入失败: {e}")}),
    }
}

#[tauri::command]
async fn prune_repo(keep: u32) -> Value {
    match tokio::task::spawn_blocking(move || stackcore::features::prune_repo(keep as usize)).await {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => json!({"ok": false, "error": e}),
        Err(e) => json!({"ok": false, "error": format!("清理失败: {e}")}),
    }
}

#[derive(Clone)]
struct CaptureRuntime { active: bool, phase: String, progress: u32, message: String, error: String }
static CAPTURE_RUNTIME: std::sync::OnceLock<std::sync::Mutex<CaptureRuntime>> = std::sync::OnceLock::new();
static CAPTURE_CANCEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn capture_runtime() -> &'static std::sync::Mutex<CaptureRuntime> { CAPTURE_RUNTIME.get_or_init(|| std::sync::Mutex::new(CaptureRuntime { active: false, phase: "idle".into(), progress: 0, message: String::new(), error: String::new() })) }
fn capture_state_json() -> Value { let s = capture_runtime().lock().unwrap().clone(); json!({"ok": true, "active": s.active, "phase": s.phase, "progress": s.progress, "message": s.message, "error": s.error}) }

#[tauri::command]
fn capture_status() -> Value { capture_state_json() }

#[tauri::command]
fn cancel_capture() -> Value { CAPTURE_CANCEL.store(true, std::sync::atomic::Ordering::SeqCst); let mut s = capture_runtime().lock().unwrap(); if s.active { s.message = "正在取消并等待当前步骤停止…".into(); } json!({"ok": true}) }

#[tauri::command]
async fn capture_install(app: tauri::AppHandle, installer: String) -> Value {
    { let mut s = capture_runtime().lock().unwrap(); if s.active { return json!({"ok": false, "error": "已有一次安装捕获正在运行，请等待完成或先取消。"}); } *s = CaptureRuntime { active: true, phase: "starting".into(), progress: 0, message: "正在准备捕获".into(), error: String::new() }; }
    CAPTURE_CANCEL.store(false, std::sync::atomic::Ordering::SeqCst);
    let handle = app.clone();
    let result = tokio::task::spawn_blocking(move || {
        stackcore::features::capture_install_events(&installer, &CAPTURE_CANCEL, |phase, progress, message| {
            { let mut s = capture_runtime().lock().unwrap(); s.phase = phase.into(); s.progress = progress; s.message = message.into(); }
            let _ = handle.emit("capture-progress", json!({"phase": phase, "progress": progress, "message": message}));
        })
    }).await;
    let value = match result { Ok(Ok(v)) => v, Ok(Err(e)) => json!({"ok": false, "error": e}), Err(e) => json!({"ok": false, "error": format!("捕获任务失败: {e}")}) };
    { let mut s = capture_runtime().lock().unwrap(); s.active = false; s.phase = if value.get("id").is_some() { "done".into() } else { "failed".into() }; s.error = value.get("error").and_then(Value::as_str).unwrap_or("").to_string(); if value.get("id").is_some() { s.progress = 100; s.message = "追踪记录已保存".into(); } else { s.message = s.error.clone(); } }
    let _ = app.emit("capture-progress", capture_state_json());
    value
}


#[tauri::command]
async fn driver_packages(force: Option<bool>) -> Value {
    let force = force.unwrap_or(false);
    match tokio::task::spawn_blocking(move || stackcore::features::driver_packages_force(force)).await { Ok(Ok(v)) => json!({"ok": true, "data": v}), Ok(Err(e)) => json!({"ok": false, "error": e}), Err(e) => json!({"ok": false, "error": format!("驱动包读取失败: {e}")}) }
}
#[tauri::command]
async fn install_driver_package(path: String) -> Value {
    match tokio::task::spawn_blocking(move || stackcore::features::install_driver_package(&path)).await { Ok(Ok(v)) => v, Ok(Err(e)) => json!({"ok": false, "error": e}), Err(e) => json!({"ok": false, "error": format!("驱动安装任务失败: {e}")}) }
}
#[tauri::command]
async fn uninstall_driver_package(published: String) -> Value {
    match tokio::task::spawn_blocking(move || stackcore::features::uninstall_driver_package(&published)).await { Ok(Ok(v)) => v, Ok(Err(e)) => json!({"ok": false, "error": e}), Err(e) => json!({"ok": false, "error": format!("驱动卸载任务失败: {e}")}) }
}

#[tauri::command]
async fn scan_drivers(force: Option<bool>) -> Value {
    let force = force.unwrap_or(false);
    match tokio::task::spawn_blocking(move || stackcore::features::scan_drivers_force(force)).await {
        Ok(Ok(v)) => json!({"ok": true, "data": v}),
        Ok(Err(e)) => json!({"ok": false, "error": e}),
        Err(e) => json!({"ok": false, "error": format!("驱动扫描失败: {e}")}),
    }
}

#[tauri::command]
async fn create_restore_point(description: String) -> Value {
    match tokio::task::spawn_blocking(move || stackcore::features::restore_point(&description)).await {
        Ok(Ok(message)) => json!({"ok": true, "message": message}),
        Ok(Err(e)) => json!({"ok": false, "error": e}),
        Err(e) => json!({"ok": false, "error": format!("还原点任务失败: {e}")}),
    }
}

#[tauri::command]
fn list_history_detailed() -> Value {
    json!({"ok": true, "items": stackcore::features::history_list()})
}

#[tauri::command]
fn get_settings() -> Value {
    json!({"ok": true, "settings": store::load().settings})
}

#[tauri::command]
fn save_settings(s: Value) -> Value {
    let ns: store::Settings = match serde_json::from_value(s) {
        Ok(v) => v,
        Err(e) => return json!({"ok": false, "error": format!("设置内容不完整或类型不正确：{e}")}),
    };
    if ![1, 6, 12, 24, 168].contains(&ns.check_interval_hours) { return json!({"ok":false,"error":"更新源核对间隔无效"}); }
    if ns.quarantine_days == 0 || ns.quarantine_days > 365 { return json!({"ok":false,"error":"隔离保留天数必须在 1 到 365 之间"}); }
    if !["system", "light", "dark"].contains(&ns.theme.as_str()) { return json!({"ok":false,"error":"外观主题只支持 system、light 或 dark"}); }
    if !["top-right", "top-left", "bottom-right", "bottom-left", "top-center", "bottom-center"].contains(&ns.notify_position.as_str()) { return json!({"ok":false,"error":"通知位置无效"}); }
    if ![0, 5, 10, 15, 30, 60].contains(&ns.notify_duration_secs) { return json!({"ok":false,"error":"通知停留时间无效"}); }
    let mut db = store::load();
    let mut next = ns;
    // 自有更新器的偏好与提醒去重签名不由整包设置覆盖。
    next.update = db.settings.update.clone();
    next.notify_last_signature = db.settings.notify_last_signature.clone();
    db.settings = next;
    match store::save(&db) { Ok(()) => json!({"ok":true,"settings":db.settings}), Err(e) => json!({"ok":false,"error":e}) }
}

#[tauri::command]
async fn github_token_status() -> Value { match tokio::task::spawn_blocking(stackcore::features::github_token_status).await { Ok(v) => v, Err(e) => json!({"ok":false,"error":format!("凭据状态读取失败: {e}")}) } }
#[tauri::command]
async fn set_github_token(token: String) -> Value { match tokio::task::spawn_blocking(move || stackcore::features::save_github_token(&token)).await { Ok(Ok(())) => json!({"ok":true,"set":true,"message":"令牌已用当前用户的 Windows DPAPI 加密保存"}), Ok(Err(e)) => json!({"ok":false,"error":e}), Err(e) => json!({"ok":false,"error":format!("保存失败: {e}")}) } }
#[tauri::command]
async fn clear_github_token() -> Value { match tokio::task::spawn_blocking(stackcore::features::clear_github_token).await { Ok(Ok(v)) => v, Ok(Err(e)) => json!({"ok":false,"error":e}), Err(e) => json!({"ok":false,"error":format!("清除失败: {e}")}) } }

#[tauri::command]
fn repo_dir_info() -> Value { json!({"ok":true,"current":stackcore::paths::repo_dir().to_string_lossy(),"custom":stackcore::paths::custom_repo_dir().is_some(),"env_fixed":std::env::var("STACKDECK_REPO").map(|v| !v.trim().is_empty()).unwrap_or(false)}) }
#[tauri::command]
async fn move_repo_dir(to: String) -> Value { match tokio::task::spawn_blocking(move || stackcore::paths::move_repo_dir(&to)).await { Ok(r) => { let ok = r.ok; let mut v = serde_json::to_value(r).unwrap_or_else(|_| json!({})); v["ok"] = json!(ok); v } Err(e) => json!({"ok":false,"error":format!("仓库迁移任务失败: {e}")}) } }
#[tauri::command]
async fn reset_repo_dir() -> Value { match tokio::task::spawn_blocking(stackcore::paths::reset_repo_dir).await { Ok(r) => { let ok = r.ok; let mut v = serde_json::to_value(r).unwrap_or_else(|_| json!({})); v["ok"] = json!(ok); v } Err(e) => json!({"ok":false,"error":format!("仓库重置任务失败: {e}")}) } }
#[tauri::command]
fn restart_as_admin() -> Value {
    if stackcore::elevation::is_elevated() { return json!({"ok":true,"already":true,"message":"当前已经是管理员权限"}); }
    let exe = match std::env::current_exe() { Ok(p) => p, Err(e) => return json!({"ok":false,"error":format!("找不到程序路径: {e}")}) };
    let exe_text = exe.to_string_lossy().to_string();
    if stackcore::util::run_as_admin(&exe_text) {
        std::process::exit(0);
    }
    let message = "提权请求未完成：可能取消了 UAC，或权限策略不允许".to_string();
    stackcore::diagnostics::warn("elevation", &message);
    json!({"ok":false,"error":message})
}

#[tauri::command]
fn set_general_setting(key: String, value: Value) -> Value {
    let mut db = store::load();
    let as_bool = |v: &Value| v.as_bool();
    match key.as_str() {
        "scan_residual_after_uninstall" => match as_bool(&value) { Some(v) => db.settings.scan_residual_after_uninstall = v, None => return json!({"ok":false,"error":"需要布尔值"}) },
        "restore_point_before_reg" => match as_bool(&value) { Some(v) => db.settings.restore_point_before_reg = v, None => return json!({"ok":false,"error":"需要布尔值"}) },
        "language" => match value.as_str() { Some(v @ ("zh-CN" | "en-US")) => db.settings.language = v.into(), _ => return json!({"ok":false,"error":"界面语言只支持 zh-CN 或 en-US"}) },
        "theme" => match value.as_str() { Some(v @ ("system" | "light" | "dark")) => db.settings.theme = v.into(), _ => return json!({"ok":false,"error":"外观主题只支持 system、light 或 dark"}) },
        "verify_signature" => match as_bool(&value) { Some(v) => db.settings.verify_signature = v, None => return json!({"ok":false,"error":"需要布尔值"}) },
        "unsigned_policy" => match value.as_str() { Some(v @ ("block" | "confirm" | "allow")) => db.settings.unsigned_policy = v.into(), _ => return json!({"ok":false,"error":"无签名策略无效"}) },
        "proxy_url" => match value.as_str() { Some(v) if v.trim().is_empty() || ((v.starts_with("http://") || v.starts_with("https://") || v.starts_with("socks5://") || v.starts_with("socks4://")) && !v.chars().any(|c| c.is_whitespace())) => db.settings.proxy_url = v.trim().to_string(), _ => return json!({"ok":false,"error":"代理应为 http://、https://、socks5:// 或 socks4:// 地址，且不含空白"}) },
        "mirror_url" => match value.as_str() { Some(v) if v.trim().is_empty() || (v.starts_with("https://") && !v.chars().any(|c| c.is_whitespace())) => db.settings.mirror_url = v.trim().trim_end_matches('/').to_string(), _ => return json!({"ok":false,"error":"镜像应为 https:// 开头的地址，且不含空白"}) },
        "auto_discover" => match as_bool(&value) { Some(v) => db.settings.auto_discover = v, None => return json!({"ok":false,"error":"需要布尔值"}) },
        "prerelease_policy" => match value.as_str() { Some(v @ ("allow" | "show" | "hide")) => db.settings.prerelease_policy = v.into(), _ => return json!({"ok":false,"error":"预发布策略只能是 allow 或 show"}) },
        "repo_keep" => match value.as_u64() { Some(v @ 1..=20) => db.settings.repo_keep = v as u32, _ => return json!({"ok":false,"error":"每个程序保留版本数要在 1 到 20 之间"}) },
        "repo_max_mb" => match value.as_u64() { Some(v @ 64..=1048576) => db.settings.repo_max_mb = v, _ => return json!({"ok":false,"error":"仓库上限要在 64 到 1048576 MB 之间"}) },
        "quarantine_days" => match value.as_u64() { Some(v @ 1..=365) => db.settings.quarantine_days = v as u32, _ => return json!({"ok":false,"error":"隔离保留天数必须在 1 到 365 之间"}) },
        "check_interval_hours" => match value.as_u64() { Some(v) if [1,6,12,24,168].contains(&v) => db.settings.check_interval_hours = v as u32, _ => return json!({"ok":false,"error":"更新源核对间隔无效"}) },
        "desktop_notify" => match as_bool(&value) { Some(v) => { db.settings.desktop_notify = v; if v { db.settings.notify_last_signature.clear(); } }, None => return json!({"ok":false,"error":"需要布尔值"}) },
        "notify_position" => match value.as_str() { Some(v @ ("top-right" | "top-left" | "bottom-right" | "bottom-left" | "top-center" | "bottom-center")) => db.settings.notify_position = v.into(), _ => return json!({"ok":false,"error":"通知位置无效"}) },
        "notify_duration_secs" => match value.as_u64() { Some(v @ (0 | 5 | 10 | 15 | 30 | 60)) => db.settings.notify_duration_secs = v, _ => return json!({"ok":false,"error":"通知停留时间无效"}) },
        "winget_allow_prerelease" => match as_bool(&value) { Some(v) => db.settings.winget_allow_prerelease = v, None => return json!({"ok":false,"error":"需要布尔值"}) },
        _ => return json!({"ok":false,"error":format!("未知或暂未接通的设置项：{key}")}),
    }
    match store::save(&db) { Ok(()) => json!({"ok":true,"settings":db.settings}), Err(e) => json!({"ok":false,"error":e}) }
}

fn winget_norm(s: &str) -> String { s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect() }

fn winget_local_for(program: &str, programs: &[stackcore::model::Program]) -> Option<String> {
    let target = winget_norm(program);
    if target.is_empty() { return None; }
    programs.iter().find(|p| winget_norm(&p.name) == target).map(|p| p.version.trim().to_string()).filter(|v| !v.is_empty())
}

/// 按去掉版本号/括号说明后的基础程序名匹配本机程序版本，用于对账“程序换了版本号但仍是同一软件”的本地安装版本。
fn winget_local_for_base(program: &str, programs: &[stackcore::model::Program]) -> Option<String> {
    let target = winget_base_norm(program);
    if target.is_empty() { return None; }
    programs.iter().find(|p| winget_base_norm(&p.name) == target).map(|p| p.version.trim().to_string()).filter(|v| !v.is_empty())
}

fn winget_guess_program(package_id: &str, programs: &[stackcore::model::Program]) -> String {
    let last = package_id.rsplit('.').next().unwrap_or(package_id).trim();
    let full = winget_norm(package_id);
    let last_norm = winget_norm(last);
    if let Some(p) = programs.iter().find(|p| { let n = winget_norm(&p.name); !n.is_empty() && (n == last_norm || n == full) }) { return p.name.clone(); }
    if !last.is_empty() { last.to_string() } else { package_id.to_string() }
}

fn winget_base_norm(s: &str) -> String {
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
    winget_norm(&keep.join(" "))
}

/// 用当前已安装的程序自动匹配 winget 包：读取 \`winget list\` 里被 winget 识别的程序，
/// 按程序名（忽略括号说明和版本后缀）绑定到本机清单里的程序；winget list 的 Available 列直接作为待更新版本。
fn auto_bind_winget_now() -> Result<Value, String> {
    let rows = stackcore::winget::list_installed()?;
    let mut db = store::load();
    let programs = inventory::list_programs().unwrap_or_default();
    let mut existing_pkgs: std::collections::HashSet<String> = db.winget_sources.iter().map(|w| w.package_id.to_lowercase()).collect();
    let mut used_programs: std::collections::HashSet<String> = db.winget_sources.iter().map(|w| winget_norm(&w.program)).filter(|s| !s.is_empty()).collect();
    let mut added_ids: Vec<String> = Vec::new();
    let mut matched = 0usize; let mut skipped = 0usize;
    for row in &rows {
        if existing_pkgs.contains(&row.id.to_lowercase()) { skipped += 1; continue; }
        let rn_full = winget_norm(&row.name); let rn_base = winget_base_norm(&row.name);
        let mut best: Option<(i32, usize)> = None;
        for (i, p) in programs.iter().enumerate() {
            let pn = winget_norm(&p.name);
            if pn.is_empty() || used_programs.contains(&pn) { continue; }
            let pb = winget_base_norm(&p.name);
            let a_base = if rn_base.is_empty() { rn_full.as_str() } else { rn_base.as_str() };
            let b_base = if pb.is_empty() { pn.as_str() } else { pb.as_str() };
            let score = if pn == rn_full || (!a_base.is_empty() && (pn == a_base || pb == a_base)) { 100 }
                else if a_base.len() >= 3 && b_base.len() >= 3 && (a_base == b_base || a_base.starts_with(b_base) || b_base.starts_with(a_base) || a_base.contains(b_base) || b_base.contains(a_base)) { 40 + a_base.len().min(b_base.len()) as i32 }
                else { 0 };
            if score > 0 && best.map(|(s, _)| score > s).unwrap_or(true) { best = Some((score, i)); }
        }
        let Some((_, pi)) = best else { continue };
        matched += 1;
        let p = &programs[pi];
        let pname = p.name.clone();
        used_programs.insert(winget_norm(&pname));
        existing_pkgs.insert(row.id.to_lowercase());
        let local_version = if row.version.trim().is_empty() { p.version.trim().to_string() } else { row.version.trim().to_string() };
        let latest_version = row.available.clone().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| local_version.clone());
        let reason = if row.available.is_some() { format!("本地 {} ，源上 {}（来自 winget list）", local_version, latest_version) } else { format!("已是最新：本地 {} ，源上 {}（来自 winget list）", local_version, latest_version) };
        let mut id = format!("winget-{}", util::slug(&format!("{}-{}", row.id, pname)));
        if db.winget_sources.iter().any(|w| w.id == id) { id = format!("{}-{}", id, db.winget_sources.len() + 1); }
        db.winget_sources.push(store::WingetSource { id: id.clone(), package_id: row.id.clone(), program: pname, local_version, latest_version, status: "ok".into(), reason, checked_at: util::now_unix(), upgrade_mode: String::new() });
        added_ids.push(id);
    }
    db.settings.winget_autobind_done = true;
    store::save(&db)?;
    Ok(json!({"ok": true, "added": added_ids.len(), "matched": matched, "skipped": skipped, "total": rows.len(), "added_items": added_ids}))
}

#[tauri::command]
async fn auto_bind_winget_sources(app: tauri::AppHandle) -> Value {
    let joined = tokio::task::spawn_blocking(auto_bind_winget_now).await;
    match joined {
        Ok(Ok(v)) => { if v.get("added").and_then(|x| x.as_u64()).unwrap_or(0) > 0 { let _ = notify::check_and_notify(&app, false); } v }
        Ok(Err(e)) => json!({"ok": false, "error": e}),
        Err(e) => json!({"ok": false, "error": format!("自动匹配任务失败: {e}")}),
    }
}

/// 从「带版本来源页的网页源」提取每个程序的权威稳定版版本号（例如更新日志里跳过灰度/预发布后的最高稳定版）。
fn winget_stable_caps(webs: &[store::WebSource]) -> std::collections::HashMap<String, String> {
    let mut caps: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for w in webs {
        if w.status != "ok" || w.version_source_url.trim().is_empty() || w.latest_version.trim().is_empty() { continue; }
        for raw in [w.program.as_str(), w.name.as_str()] {
            for key in [winget_norm(raw), winget_base_norm(raw)] {
                if key.is_empty() { continue; }
                let newer = caps.get(&key).map(|prev| updates::compare_version(&w.latest_version, prev) == std::cmp::Ordering::Greater).unwrap_or(true);
                if newer { caps.insert(key, w.latest_version.trim().to_string()); }
            }
        }
    }
    caps
}

fn winget_stable_cap(caps: &std::collections::HashMap<String, String>, program: &str) -> Option<String> {
    for key in [winget_norm(program), winget_base_norm(program)] {
        if let Some(v) = caps.get(&key) { return Some(v.clone()); }
    }
    None
}

#[tauri::command]
fn list_winget_sources() -> Value {
    let mut db = store::load();
    let programs = inventory::list_programs().unwrap_or_default();
    let mut changed = false;
    // 只有在本地版本为空时才用程序名匹配兜底；已安装版本以 winget list 的包 ID 对账结果为准。
    for w in db.winget_sources.iter_mut() {
        if w.local_version.trim().is_empty() { if let Some(v) = winget_local_for(&w.program, &programs) { w.local_version = v; changed = true; } }
        // 通过网页源/GitHub 源把程序升级到更高版本后，Winget 源里的本地版本可能还停在旧值；
        // 按去掉版本号的程序名对照本机程序清单刷新，避免“本机已是新版却仍显示待更新”。
        if let Some(v) = winget_local_for_base(&w.program, &programs) {
            if !v.trim().is_empty() && updates::compare_version(&v, &w.local_version) == std::cmp::Ordering::Greater {
                w.local_version = v; w.checked_at = util::now_unix();
                if !w.latest_version.trim().is_empty() {
                    w.reason = if updates::compare_version(&w.latest_version, &w.local_version) == std::cmp::Ordering::Greater {
                        format!("本地 {} ，源上 {}", w.local_version, w.latest_version)
                    } else {
                        format!("已是最新：本地 {} ，源上 {}", w.local_version, w.latest_version)
                    };
                }
                changed = true;
            }
        }
    }
    // 历史数据/外部升级对账：旧记录 reason 带“来自 winget list”或“本机登记仍为本地”时，按包 ID 从 winget list 回写真实版本与最新程序名（Python 等版本格式与注册表 DisplayVersion 不同，不能用注册表值覆盖）。
    let needs_reconcile = db.winget_sources.iter().any(|w| w.status == "ok" && (w.reason.contains("本机登记仍为本地") || w.reason.contains("来自 winget list")));
    if needs_reconcile {
        if let Ok(rows) = stackcore::winget::list_installed() {
            let mut map: std::collections::HashMap<String, (String, String)> = std::collections::HashMap::new();
            for r in rows {
                let key = r.id.to_lowercase();
                let better = match map.get(&key) { None => true, Some((_, v)) => updates::compare_version(&r.version, v) == std::cmp::Ordering::Greater };
                if better { map.insert(key, (r.name, r.version)); }
            }
            let mut fixed = false;
            for w in db.winget_sources.iter_mut() {
                if w.status != "ok" { continue; }
                let Some((name, ver)) = map.get(&w.package_id.to_lowercase()) else { continue; };
                let mut touched = false;
                if !ver.trim().is_empty() && w.local_version != ver.trim() { w.local_version = ver.trim().to_string(); touched = true; }
                if !name.trim().is_empty() && w.program != name.trim() && (w.reason.contains("本机登记仍为本地") || w.reason.contains("来自 winget list")) { w.program = name.trim().to_string(); touched = true; }
                let explicit_failure = w.reason.starts_with("升级失败") || w.reason.starts_with("升级未完成") || w.reason.starts_with("升级后无法确认");
                let had_marker = w.reason.contains("本机登记仍为本地") || w.reason.contains("来自 winget list");
                if (touched || had_marker) && !explicit_failure {
                    let new_reason = if updates::compare_version(&w.latest_version, &w.local_version) == std::cmp::Ordering::Greater { format!("本地 {} ，源上 {}", w.local_version, w.latest_version) } else { format!("已是最新：本地 {} ，源上 {}", w.local_version, w.latest_version) };
                    if w.reason != new_reason { w.reason = new_reason; fixed = true; }
                }
                if touched { w.checked_at = util::now_unix(); fixed = true; }
            }
            if fixed { changed = true; }
        }
    }
    if changed { let _ = store::save(&db); }
    let caps = winget_stable_caps(&db.web_sources);
    // 灰度/预发布开关：默认以更新日志稳定版为准；打开后允许提示并安装 Winget 给出的更高版本（灰度/预发布）。
    let allow_pre = db.settings.winget_allow_prerelease;
    let items: Vec<Value> = db.winget_sources.iter().map(|w| {
        let cap = winget_stable_cap(&caps, &w.program);
        // 稳定版约束：Winget 标注的最新版高于更新日志里的稳定版（通常是灰度/预发布）时默认不提示更新、不允许升级；用户可开开关放行。
        let over_stable = cap.as_ref().map(|c| !w.latest_version.trim().is_empty() && updates::compare_version(&w.latest_version, c) == std::cmp::Ordering::Greater).unwrap_or(false);
        let clamped = over_stable && !allow_pre;
        let available = w.status == "ok" && !clamped && !w.local_version.trim().is_empty() && !w.latest_version.trim().is_empty() && updates::compare_version(&w.latest_version, &w.local_version) == std::cmp::Ordering::Greater;
        let mode = if w.upgrade_mode.trim().is_empty() { "silent".to_string() } else { w.upgrade_mode.clone() };
        let mut v = serde_json::to_value(w).unwrap_or(Value::Null);
        if let Some(o) = v.as_object_mut() {
            o.insert("update_available".into(), json!(available));
            o.insert("clamped_by_stable".into(), json!(clamped));
            o.insert("over_stable".into(), json!(over_stable));
            o.insert("stable_cap".into(), json!(cap.clone().unwrap_or_default()));
            o.insert("allow_prerelease".into(), json!(allow_pre));
            o.insert("upgrade_mode".into(), json!(mode));
            if clamped {
                o.insert("reason".into(), json!(format!("Winget 标注最新版 {} 高于更新日志稳定版 {}（可能为灰度或预发布），默认以稳定版 {} 为准；可在「更新与发现」打开「允许 Winget 灰度/预发布版本」后提示", w.latest_version, cap.clone().unwrap_or_default(), cap.clone().unwrap_or_default())));
            } else if over_stable {
                o.insert("reason".into(), json!(format!("已允许灰度/预发布：Winget 标注最新版 {} 高于更新日志稳定版 {}，按你的选择提示更新", w.latest_version, cap.clone().unwrap_or_default())));
            }
        }
        v
    }).collect();
    json!({"ok": true, "items": items, "winget_available": stackcore::winget::available(), "allow_prerelease": allow_pre})
}

#[tauri::command]
fn add_winget_source(package_id: String, program: Option<String>) -> Value {
    let pid = package_id.trim().to_string();
    if pid.is_empty() || pid.chars().any(|c| c.is_whitespace()) { return json!({"ok": false, "error": "Winget 包 ID 不能为空且不能包含空白，例如 Git.Git"}); }
    let mut db = store::load();
    if db.winget_sources.iter().any(|w| w.package_id.eq_ignore_ascii_case(&pid)) { return json!({"ok": false, "error": "这个 Winget 包已经在更新源里了"}); }
    let programs = inventory::list_programs().unwrap_or_default();
    let prog = program.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| winget_guess_program(&pid, &programs));
    let local_version = winget_local_for(&prog, &programs).unwrap_or_default();
    let id = format!("winget-{}", util::slug(&format!("{}-{}", pid, prog)));
    let src = store::WingetSource { id: id.clone(), package_id: pid, program: prog, local_version, latest_version: String::new(), status: "unchecked".into(), reason: "等待核对".into(), checked_at: 0, upgrade_mode: String::new() };
    db.winget_sources.push(src);
    match store::save(&db) { Ok(()) => json!({"ok": true, "id": id}), Err(e) => json!({"ok": false, "error": e}) }
}

#[tauri::command]
fn update_winget_source(id: String, package_id: Option<String>, program: Option<String>) -> Value {
    let mut db = store::load();
    let Some(slot) = db.winget_sources.iter_mut().find(|w| w.id == id) else { return json!({"ok": false, "error": "找不到这个 Winget 更新源"}); };
    if let Some(pid) = package_id { let pid = pid.trim().to_string(); if pid.is_empty() || pid.chars().any(|c| c.is_whitespace()) { return json!({"ok": false, "error": "Winget 包 ID 不能为空且不能包含空白"}); } if slot.package_id != pid { slot.package_id = pid; slot.latest_version.clear(); slot.status = "unchecked".into(); slot.reason = "等待核对".into(); } }
    if let Some(prog) = program { let prog = prog.trim().to_string(); if !prog.is_empty() { slot.program = prog; } }
    let programs = inventory::list_programs().unwrap_or_default();
    if let Some(v) = winget_local_for(&slot.program, &programs) { slot.local_version = v; }
    match store::save(&db) { Ok(()) => json!({"ok": true}), Err(e) => json!({"ok": false, "error": e}) }
}

#[tauri::command]
fn remove_winget_source(id: String) -> Value {
    let mut db = store::load();
    let before = db.winget_sources.len();
    db.winget_sources.retain(|w| w.id != id);
    if db.winget_sources.len() == before { return json!({"ok": false, "error": "找不到这个 Winget 更新源"}); }
    match store::save(&db) { Ok(()) => json!({"ok": true}), Err(e) => json!({"ok": false, "error": e}) }
}

#[tauri::command]
async fn check_winget_sources(ids: Option<Vec<String>>, app: tauri::AppHandle) -> Value {
    let joined = tokio::task::spawn_blocking(move || {
        let db = store::load();
        let targets: Vec<store::WingetSource> = db.winget_sources.iter().filter(|w| ids.as_ref().map(|list| list.iter().any(|id| id == &w.id)).unwrap_or(true)).cloned().collect();
        // 核对时同步从 winget list 刷新真实已安装版本（包 ID 为准），避免程序名带版本号变化导致本地版本对不上。
        // 同一包 ID 多行时取最高版本（旧版本残留登记不能盖过真实已安装版本）。
        let installed_map = winget_best_installed();
        let checked: Vec<store::WingetSource> = std::thread::scope(|scope| {
            let handles: Vec<_> = targets.into_iter().map(|mut w| { let imap = &installed_map; scope.spawn(move || {
                w.checked_at = util::now_unix();
                if let Some((name, ver)) = imap.get(&w.package_id.to_lowercase()) {
                    if !ver.trim().is_empty() { w.local_version = ver.trim().to_string(); }
                    if !name.trim().is_empty() { w.program = name.trim().to_string(); }
                }
                match stackcore::winget::check_version(&w.package_id) {
                    Ok(latest) => {
                        w.status = "ok".into();
                        w.latest_version = latest.clone();
                        w.reason = if w.local_version.trim().is_empty() { format!("源上 {} · 未匹配到本机已安装程序", latest) }
                            else if updates::compare_version(&latest, &w.local_version) == std::cmp::Ordering::Greater { format!("本地 {} ，源上 {}", w.local_version, latest) }
                            else { format!("已是最新：本地 {} ，源上 {}", w.local_version, latest) };
                    }
                    Err(e) => { w.status = "error".into(); w.reason = e; }
                }
                w
            }) }).collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        let mut db = store::load(); let mut n = 0;
        for w in checked { if let Some(slot) = db.winget_sources.iter_mut().find(|x| x.id == w.id) { *slot = w; n += 1; } }
        let _ = store::save(&db); (n, db.winget_sources)
    }).await;
    match joined { Ok((n, sources)) => { let _ = notify::check_and_notify(&app, false); json!({"ok": true, "checked": n, "sources": sources}) }, Err(e) => json!({"ok": false, "error": format!("Winget 源核对失败: {e}")}) }
}

#[tauri::command]
async fn upgrade_winget_source(id: String, mode: Option<String>) -> Value {
    let name = store::load().winget_sources.iter().find(|w| w.id == id).map(|w| w.program.clone()).unwrap_or_else(|| id.clone());
    let title = format!("升级 {}", name);
    let m = mode.unwrap_or_default();
    tracked_task("update", &title, id.clone(), name.clone(), move || Ok(upgrade_winget_mode(&id, &m))).await
}

fn choco_norm_name(s: &str) -> String { winget_norm(&s.replace("++", "plusplus").replace('+', "plus")) }
fn choco_base_name(s: &str) -> String { winget_base_norm(&s.replace("++", "plusplus").replace('+', "plus")) }

fn choco_local_for(program: &str, programs: &[stackcore::model::Program]) -> Option<String> {
    let keys: Vec<String> = vec![winget_norm(program), choco_norm_name(program), winget_base_norm(program), choco_base_name(program)];
    for p in programs {
        let pk = [winget_norm(&p.name), choco_norm_name(&p.name), winget_base_norm(&p.name), choco_base_name(&p.name)];
        if keys.iter().any(|k| !k.is_empty() && pk.iter().any(|x| x == k)) { let v = p.version.trim().to_string(); if !v.is_empty() { return Some(v); } }
    }
    None
}

fn choco_guess_program(package_id: &str, programs: &[stackcore::model::Program]) -> String {
    let idn = winget_norm(package_id);
    let mut best: Option<(i32, &str)> = None;
    for p in programs {
        let candidates = [winget_norm(&p.name), choco_norm_name(&p.name), winget_base_norm(&p.name), choco_base_name(&p.name)];
        let mut score = 0;
        for c in candidates { if !c.is_empty() && c == idn { score = score.max(100); } else if c.len() >= 3 && idn.len() >= 3 && (idn.contains(c.as_str()) || c.contains(&idn)) { score = score.max(40 + c.len().min(idn.len()) as i32); } }
        if score > 0 && best.map(|(s, _)| score > s).unwrap_or(true) { best = Some((score, p.name.as_str())); }
    }
    if let Some((_, n)) = best { return n.to_string(); }
    let fallback = package_id.rsplit('.').next().unwrap_or(package_id).replace('-', " ");
    if fallback.trim().is_empty() { package_id.to_string() } else { fallback }
}

fn choco_find_program(package_id: &str, programs: &[stackcore::model::Program], used: &std::collections::HashSet<String>) -> Option<usize> {
    let idn = winget_norm(package_id);
    let mut best: Option<(i32, usize)> = None;
    for (i, p) in programs.iter().enumerate() {
        let pn = winget_norm(&p.name);
        if pn.is_empty() || used.contains(&pn) { continue; }
        let mut score = 0;
        for c in [winget_norm(&p.name), choco_norm_name(&p.name), winget_base_norm(&p.name), choco_base_name(&p.name)] {
            if c.is_empty() { continue; }
            if c == idn { score = score.max(100); }
            else if c.len() >= 3 && idn.len() >= 3 && (idn.contains(&c) || c.contains(&idn)) { score = score.max(40 + c.len().min(idn.len()) as i32); }
        }
        if score > 0 && best.map(|(s, _)| score > s).unwrap_or(true) { best = Some((score, i)); }
    }
    best.map(|(_, i)| i)
}

#[tauri::command]
fn list_chocolatey_sources() -> Value {
    let mut db = store::load();
    let programs = inventory::list_programs().unwrap_or_default();
    let mut changed = false;
    for c in db.chocolatey_sources.iter_mut() {
        if let Some(v) = choco_local_for(&c.program, &programs) { if c.local_version != v { c.local_version = v; changed = true; } }
    }
    if changed { let _ = store::save(&db); }
    let caps = winget_stable_caps(&db.web_sources);
    let items: Vec<Value> = db.chocolatey_sources.iter().map(|c| {
        let cap = winget_stable_cap(&caps, &c.program);
        let clamped = cap.as_ref().map(|cp| !c.latest_version.trim().is_empty() && updates::compare_version(&c.latest_version, cp) == std::cmp::Ordering::Greater).unwrap_or(false);
        let available = c.status == "ok" && !clamped && !c.local_version.trim().is_empty() && !c.latest_version.trim().is_empty() && updates::compare_version(&c.latest_version, &c.local_version) == std::cmp::Ordering::Greater;
        let mut v = serde_json::to_value(c).unwrap_or(Value::Null);
        if let Some(o) = v.as_object_mut() {
            o.insert("update_available".into(), json!(available));
            o.insert("clamped_by_stable".into(), json!(clamped));
            o.insert("stable_cap".into(), json!(cap.clone().unwrap_or_default()));
            if clamped { o.insert("reason".into(), json!(format!("Chocolatey 标注最新版 {} 高于更新日志稳定版 {}（可能为灰度或预发布），暂不提示更新；以稳定版 {} 为准", c.latest_version, cap.clone().unwrap_or_default(), cap.clone().unwrap_or_default()))); }
        }
        v
    }).collect();
    json!({"ok": true, "items": items, "choco_available": stackcore::chocolatey::available()})
}

#[tauri::command]
fn add_chocolatey_source(package_id: String, program: Option<String>) -> Value {
    let pid = match stackcore::chocolatey::clean_id(&package_id) { Ok(v) => v, Err(e) => return json!({"ok": false, "error": e}) };
    let mut db = store::load();
    if db.chocolatey_sources.iter().any(|c| c.package_id.eq_ignore_ascii_case(&pid)) { return json!({"ok": false, "error": "这个 Chocolatey 包已经在更新源里了"}); }
    let programs = inventory::list_programs().unwrap_or_default();
    let prog = program.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| choco_guess_program(&pid, &programs));
    let local_version = choco_local_for(&prog, &programs).unwrap_or_default();
    let id = format!("choco-{}", util::slug(&format!("{}-{}", pid, prog)));
    db.chocolatey_sources.push(store::ChocolateySource { id: id.clone(), package_id: pid, program: prog, local_version, latest_version: String::new(), status: "unchecked".into(), reason: "等待核对".into(), checked_at: 0 });
    match store::save(&db) { Ok(()) => json!({"ok": true, "id": id}), Err(e) => json!({"ok": false, "error": e}) }
}

#[tauri::command]
fn update_chocolatey_source(id: String, package_id: Option<String>, program: Option<String>) -> Value {
    let mut db = store::load();
    let Some(slot) = db.chocolatey_sources.iter_mut().find(|c| c.id == id) else { return json!({"ok": false, "error": "找不到这个 Chocolatey 更新源"}); };
    if let Some(pid) = package_id { let pid = match stackcore::chocolatey::clean_id(&pid) { Ok(v) => v, Err(e) => return json!({"ok": false, "error": e}) }; if slot.package_id != pid { slot.package_id = pid; slot.latest_version.clear(); slot.status = "unchecked".into(); slot.reason = "等待核对".into(); } }
    if let Some(prog) = program { let prog = prog.trim().to_string(); if !prog.is_empty() { slot.program = prog; } }
    let programs = inventory::list_programs().unwrap_or_default();
    if let Some(v) = choco_local_for(&slot.program, &programs) { slot.local_version = v; }
    match store::save(&db) { Ok(()) => json!({"ok": true}), Err(e) => json!({"ok": false, "error": e}) }
}

#[tauri::command]
fn remove_chocolatey_source(id: String) -> Value {
    let mut db = store::load(); let before = db.chocolatey_sources.len();
    db.chocolatey_sources.retain(|c| c.id != id);
    if db.chocolatey_sources.len() == before { return json!({"ok": false, "error": "找不到这个 Chocolatey 更新源"}); }
    match store::save(&db) { Ok(()) => json!({"ok": true}), Err(e) => json!({"ok": false, "error": e}) }
}

#[tauri::command]
async fn check_chocolatey_sources(ids: Option<Vec<String>>, app: tauri::AppHandle) -> Value {
    let joined = tokio::task::spawn_blocking(move || {
        let db = store::load();
        let targets: Vec<store::ChocolateySource> = db.chocolatey_sources.iter().filter(|c| ids.as_ref().map(|list| list.iter().any(|id| id == &c.id)).unwrap_or(true)).cloned().collect();
        let checked: Vec<store::ChocolateySource> = std::thread::scope(|scope| {
            let handles: Vec<_> = targets.into_iter().map(|mut c| scope.spawn(move || {
                c.checked_at = util::now_unix();
                match stackcore::chocolatey::check_version(&c.package_id) {
                    Ok(latest) => {
                        c.status = "ok".into(); c.latest_version = latest.clone();
                        c.reason = if c.local_version.trim().is_empty() { format!("源上 {} · 未匹配到本机已安装程序", latest) }
                            else if updates::compare_version(&latest, &c.local_version) == std::cmp::Ordering::Greater { format!("本地 {} ，源上 {}", c.local_version, latest) }
                            else { format!("已是最新：本地 {} ，源上 {}", c.local_version, latest) };
                    }
                    Err(e) => { c.status = "error".into(); c.reason = e; }
                }
                c
            })).collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        let mut db = store::load(); let mut n = 0;
        for c in checked { if let Some(slot) = db.chocolatey_sources.iter_mut().find(|x| x.id == c.id) { *slot = c; n += 1; } }
        let _ = store::save(&db); (n, db.chocolatey_sources)
    }).await;
    match joined { Ok((n, sources)) => { let _ = notify::check_and_notify(&app, false); json!({"ok": true, "checked": n, "sources": sources}) }, Err(e) => json!({"ok": false, "error": format!("Chocolatey 源核对失败: {e}")}) }
}

#[tauri::command]
async fn upgrade_chocolatey_source(id: String) -> Value {
    let name = store::load().chocolatey_sources.iter().find(|c| c.id == id).map(|c| c.program.clone()).unwrap_or_else(|| id.clone());
    let title = format!("升级 {}", name);
    tracked_task("update", &title, id.clone(), name.clone(), move || Ok(upgrade_chocolatey_now(&id))).await
}

/// 自动匹配 Chocolatey 包：优先用本机 choco list 读已安装包；没装 choco 时，对已安装程序按名称生成候选包 ID，并发查询社区源确认。
fn auto_bind_chocolatey_now() -> Result<Value, String> {
    let mut db = store::load();
    let programs = inventory::list_programs().unwrap_or_default();
    let mut existing: std::collections::HashSet<String> = db.chocolatey_sources.iter().map(|c| c.package_id.to_lowercase()).collect();
    let mut used_programs: std::collections::HashSet<String> = db.chocolatey_sources.iter().map(|c| winget_norm(&c.program)).filter(|s| !s.is_empty()).collect();
    let mut added_ids: Vec<String> = Vec::new();
    let mut matched = 0usize; let mut skipped = 0usize; let mut source_kind = "api";
    if let Ok(installed) = stackcore::chocolatey::list_installed() {
        if !installed.is_empty() {
            source_kind = "choco-cli";
            for (pkg, ver) in installed {
                if existing.contains(&pkg) { skipped += 1; continue; }
                let Some(pi) = choco_find_program(&pkg, &programs, &used_programs) else { continue };
                matched += 1;
                let p = &programs[pi]; let pname = p.name.clone(); used_programs.insert(winget_norm(&pname)); existing.insert(pkg.clone());
                let local = if ver.trim().is_empty() { p.version.trim().to_string() } else { ver.trim().to_string() };
                let (status, latest, reason) = match stackcore::chocolatey::check_version(&pkg) {
                    Ok(l) => ("ok".to_string(), l.clone(), if updates::compare_version(&l, &local) == std::cmp::Ordering::Greater { format!("本地 {} ，源上 {}", local, l) } else { format!("已是最新：本地 {} ，源上 {}", local, l) }),
                    Err(e) => ("error".to_string(), String::new(), e),
                };
                let id = format!("choco-{}", util::slug(&format!("{}-{}", pkg, pname)));
                let mut id = id; if db.chocolatey_sources.iter().any(|c| c.id == id) { id = format!("{}-{}", id, db.chocolatey_sources.len() + 1); }
                db.chocolatey_sources.push(store::ChocolateySource { id: id.clone(), package_id: pkg, program: pname, local_version: local, latest_version: latest, status, reason, checked_at: util::now_unix() });
                added_ids.push(id);
            }
        }
    }
    if added_ids.is_empty() {
        let winget_bound: std::collections::HashSet<String> = db.winget_sources.iter().map(|w| winget_norm(&w.program)).collect();
        let mut progs: Vec<&stackcore::model::Program> = programs.iter().filter(|p| {
            let n = winget_norm(&p.name);
            !n.is_empty() && !used_programs.contains(&n) && choco_base_name(&p.name).len() >= 3
        }).collect();
        progs.sort_by_key(|p| if winget_bound.contains(&winget_norm(&p.name)) { 1 } else { 0 });
        let mut tasks: Vec<(usize, String)> = Vec::new();
        for (idx, p) in progs.iter().enumerate() {
            let cleaned = p.name.replace("++", "plusplus").replace('+', "plus");
            let words: Vec<String> = cleaned.split(|c: char| !c.is_ascii_alphanumeric()).filter(|s| !s.is_empty()).map(|s| s.to_lowercase()).collect();
            if words.is_empty() { continue; }
            let all: Vec<&str> = words.iter().map(|s| s.as_str()).collect();
            let mut cands: Vec<String> = Vec::new();
            let base_alnum = choco_base_name(&p.name);
            let overrides: &[(&str, &str)] = &[("notepad++", "notepadplusplus"), ("vscode", "vscode"), ("visual studio code", "vscode"), ("github cli", "gh"), ("7-zip", "7zip"), ("mozilla firefox", "firefox")];
            let lower_name = p.name.to_lowercase();
            for (k, v) in overrides { if lower_name == *k || base_alnum == winget_norm(k) { cands.push((*v).to_string()); } }
            let cc = all.concat(); if cc.len() >= 3 { cands.push(cc); }
            let hy = all.join("-"); if hy.len() >= 3 { cands.push(hy); }
            let mut seen = std::collections::HashSet::new();
            cands.retain(|c| seen.insert(c.clone()) && c.len() >= 3 && c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-') && !existing.contains(c));
            for c in cands.into_iter().take(2) { if tasks.len() >= 100 { break; } tasks.push((idx, c)); }
            if tasks.len() >= 100 { break; }
        }
        let mut found: std::collections::BTreeMap<usize, (String, String)> = std::collections::BTreeMap::new();
        for chunk in tasks.chunks(8) {
            let results: Vec<(usize, String, String)> = std::thread::scope(|scope| {
                let hs: Vec<_> = chunk.iter().map(|(idx, cand)| { let idx = *idx; let cand = cand.clone(); scope.spawn(move || {
                    match stackcore::chocolatey::check_version(&cand) { Ok(latest) => Some((idx, cand, latest)), Err(_) => None }
                })}).collect();
                hs.into_iter().filter_map(|h| h.join().ok().flatten()).collect()
            });
            for (idx, id, latest) in results { found.entry(idx).or_insert((id, latest)); }
        }
        for (idx, (pkg, latest)) in found {
            let p = progs[idx]; let pname = p.name.clone(); let pn = winget_norm(&pname);
            if used_programs.contains(&pn) || existing.contains(&pkg) { continue; }
            let local = p.version.trim().to_string();
            let reason = if local.is_empty() { format!("源上 {} · 未匹配到本机已安装程序版本", latest) } else if updates::compare_version(&latest, &local) == std::cmp::Ordering::Greater { format!("本地 {} ，源上 {}", local, latest) } else { format!("已是最新：本地 {} ，源上 {}", local, latest) };
            let id = format!("choco-{}", util::slug(&format!("{}-{}", pkg, pname)));
            let mut id = id; if db.chocolatey_sources.iter().any(|c| c.id == id) { id = format!("{}-{}", id, db.chocolatey_sources.len() + 1); }
            db.chocolatey_sources.push(store::ChocolateySource { id: id.clone(), package_id: pkg.clone(), program: pname, local_version: local, latest_version: latest, status: "ok".into(), reason, checked_at: util::now_unix() });
            matched += 1; existing.insert(pkg); used_programs.insert(pn); added_ids.push(id);
        }
    }
    db.settings.chocolatey_autobind_done = true;
    store::save(&db)?;
    Ok(json!({"ok": true, "added": added_ids.len(), "matched": matched, "skipped": skipped, "source": source_kind, "added_items": added_ids}))
}

#[tauri::command]
async fn auto_bind_chocolatey_sources(app: tauri::AppHandle) -> Value {
    let joined = tokio::task::spawn_blocking(auto_bind_chocolatey_now).await;
    match joined {
        Ok(Ok(v)) => { if v.get("added").and_then(|x| x.as_u64()).unwrap_or(0) > 0 { let _ = notify::check_and_notify(&app, false); } v }
        Ok(Err(e)) => json!({"ok": false, "error": e}),
        Err(e) => json!({"ok": false, "error": format!("Chocolatey 自动匹配任务失败: {e}")}),
    }
}

fn scoop_guess_program(app_id: &str, programs: &[stackcore::model::Program]) -> String {
    let id = app_id.to_lowercase();
    if id == "vscode" { if let Some(p) = programs.iter().find(|p| { let n = winget_norm(&p.name); n.contains("visualstudiocode") || n == "vscode" }) { return p.name.clone(); } }
    choco_guess_program(app_id, programs)
}

#[tauri::command]
fn list_scoop_sources() -> Value {
    let mut db = store::load();
    let programs = inventory::list_programs().unwrap_or_default();
    let mut changed = false;
    for s in db.scoop_sources.iter_mut() {
        if let Some(v) = choco_local_for(&s.program, &programs) { if s.local_version != v { s.local_version = v; changed = true; } }
    }
    if changed { let _ = store::save(&db); }
    let caps = winget_stable_caps(&db.web_sources);
    let items: Vec<Value> = db.scoop_sources.iter().map(|s| {
        let cap = winget_stable_cap(&caps, &s.program);
        let clamped = cap.as_ref().map(|cp| !s.latest_version.trim().is_empty() && updates::compare_version(&s.latest_version, cp) == std::cmp::Ordering::Greater).unwrap_or(false);
        let available = s.status == "ok" && !clamped && !s.local_version.trim().is_empty() && !s.latest_version.trim().is_empty() && updates::compare_version(&s.latest_version, &s.local_version) == std::cmp::Ordering::Greater;
        let mut v = serde_json::to_value(s).unwrap_or(Value::Null);
        if let Some(o) = v.as_object_mut() {
            o.insert("update_available".into(), json!(available));
            o.insert("clamped_by_stable".into(), json!(clamped));
            o.insert("stable_cap".into(), json!(cap.clone().unwrap_or_default()));
            if clamped { o.insert("reason".into(), json!(format!("Scoop 标注最新版 {} 高于更新日志稳定版 {}（可能为灰度或预发布），暂不提示更新；以稳定版 {} 为准", s.latest_version, cap.clone().unwrap_or_default(), cap.clone().unwrap_or_default()))); }
        }
        v
    }).collect();
    json!({"ok": true, "items": items, "scoop_available": stackcore::scoop::available()})
}

#[tauri::command]
fn add_scoop_source(package_id: String, program: Option<String>) -> Value {
    let pid = match stackcore::scoop::clean_id(&package_id) { Ok(v) => v, Err(e) => return json!({"ok": false, "error": e}) };
    let mut db = store::load();
    if db.scoop_sources.iter().any(|s| s.package_id.eq_ignore_ascii_case(&pid)) { return json!({"ok": false, "error": "这个 Scoop 应用已经在更新源里了"}); }
    let programs = inventory::list_programs().unwrap_or_default();
    let prog = program.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| scoop_guess_program(&pid, &programs));
    let local_version = choco_local_for(&prog, &programs).unwrap_or_default();
    let id = format!("scoop-{}", util::slug(&format!("{}-{}", pid, prog)));
    db.scoop_sources.push(store::ScoopSource { id: id.clone(), package_id: pid, bucket: String::new(), program: prog, local_version, latest_version: String::new(), status: "unchecked".into(), reason: "等待核对".into(), checked_at: 0 });
    match store::save(&db) { Ok(()) => json!({"ok": true, "id": id}), Err(e) => json!({"ok": false, "error": e}) }
}

#[tauri::command]
fn update_scoop_source(id: String, package_id: Option<String>, program: Option<String>) -> Value {
    let mut db = store::load();
    let Some(slot) = db.scoop_sources.iter_mut().find(|s| s.id == id) else { return json!({"ok": false, "error": "找不到这个 Scoop 更新源"}); };
    if let Some(pid) = package_id { let pid = match stackcore::scoop::clean_id(&pid) { Ok(v) => v, Err(e) => return json!({"ok": false, "error": e}) }; if slot.package_id != pid { slot.package_id = pid; slot.bucket.clear(); slot.latest_version.clear(); slot.status = "unchecked".into(); slot.reason = "等待核对".into(); } }
    if let Some(prog) = program { let prog = prog.trim().to_string(); if !prog.is_empty() { slot.program = prog; } }
    let programs = inventory::list_programs().unwrap_or_default();
    if let Some(v) = choco_local_for(&slot.program, &programs) { slot.local_version = v; }
    match store::save(&db) { Ok(()) => json!({"ok": true}), Err(e) => json!({"ok": false, "error": e}) }
}

#[tauri::command]
fn remove_scoop_source(id: String) -> Value {
    let mut db = store::load(); let before = db.scoop_sources.len();
    db.scoop_sources.retain(|s| s.id != id);
    if db.scoop_sources.len() == before { return json!({"ok": false, "error": "找不到这个 Scoop 更新源"}); }
    match store::save(&db) { Ok(()) => json!({"ok": true}), Err(e) => json!({"ok": false, "error": e}) }
}

#[tauri::command]
async fn check_scoop_sources(ids: Option<Vec<String>>, app: tauri::AppHandle) -> Value {
    let joined = tokio::task::spawn_blocking(move || {
        let db = store::load();
        let targets: Vec<store::ScoopSource> = db.scoop_sources.iter().filter(|s| ids.as_ref().map(|list| list.iter().any(|id| id == &s.id)).unwrap_or(true)).cloned().collect();
        let checked: Vec<store::ScoopSource> = std::thread::scope(|scope| {
            let handles: Vec<_> = targets.into_iter().map(|mut s| scope.spawn(move || {
                s.checked_at = util::now_unix();
                match stackcore::scoop::check(&s.package_id) {
                    Ok((latest, bucket)) => {
                        s.status = "ok".into(); s.latest_version = latest.clone(); s.bucket = bucket;
                        s.reason = if s.local_version.trim().is_empty() { format!("源上 {} · 未匹配到本机已安装程序", latest) }
                            else if updates::compare_version(&latest, &s.local_version) == std::cmp::Ordering::Greater { format!("本地 {} ，源上 {}", s.local_version, latest) }
                            else { format!("已是最新：本地 {} ，源上 {}", s.local_version, latest) };
                    }
                    Err(e) => { s.status = "error".into(); s.reason = e; }
                }
                s
            })).collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        let mut db = store::load(); let mut n = 0;
        for s in checked { if let Some(slot) = db.scoop_sources.iter_mut().find(|x| x.id == s.id) { *slot = s; n += 1; } }
        let _ = store::save(&db); (n, db.scoop_sources)
    }).await;
    match joined { Ok((n, sources)) => { let _ = notify::check_and_notify(&app, false); json!({"ok": true, "checked": n, "sources": sources}) }, Err(e) => json!({"ok": false, "error": format!("Scoop 源核对失败: {e}")}) }
}

#[tauri::command]
async fn upgrade_scoop_source(id: String) -> Value {
    let name = store::load().scoop_sources.iter().find(|s| s.id == id).map(|s| s.program.clone()).unwrap_or_else(|| id.clone());
    let title = format!("升级 {}", name);
    tracked_task("update", &title, id.clone(), name.clone(), move || Ok(upgrade_scoop_now(&id))).await
}

fn auto_bind_scoop_now() -> Result<Value, String> {
    let mut db = store::load();
    let programs = inventory::list_programs().unwrap_or_default();
    let mut existing: std::collections::HashSet<String> = db.scoop_sources.iter().map(|s| s.package_id.to_lowercase()).collect();
    let mut used_programs: std::collections::HashSet<String> = db.scoop_sources.iter().map(|s| winget_norm(&s.program)).filter(|s| !s.is_empty()).collect();
    let mut added_ids: Vec<String> = Vec::new(); let mut matched = 0usize; let mut skipped = 0usize; let mut source_kind = "manifest";
    if let Ok(installed) = stackcore::scoop::list_installed() {
        if !installed.is_empty() {
            source_kind = "scoop-cli";
            for (app, ver) in installed {
                if existing.contains(&app) { skipped += 1; continue; }
                let Some(pi) = choco_find_program(&app, &programs, &used_programs).or_else(|| { if app == "vscode" { programs.iter().position(|p| winget_norm(&p.name).contains("visualstudiocode")) } else { None } }) else { continue };
                matched += 1;
                let p = &programs[pi]; let pname = p.name.clone(); used_programs.insert(winget_norm(&pname)); existing.insert(app.clone());
                let local = if ver.trim().is_empty() { p.version.trim().to_string() } else { ver.trim().to_string() };
                let (status, bucket, latest, reason) = match stackcore::scoop::check(&app) {
                    Ok((l, b)) => ("ok".to_string(), b, l.clone(), if updates::compare_version(&l, &local) == std::cmp::Ordering::Greater { format!("本地 {} ，源上 {}", local, l) } else { format!("已是最新：本地 {} ，源上 {}", local, l) }),
                    Err(e) => ("error".to_string(), String::new(), String::new(), e),
                };
                let mut id = format!("scoop-{}", util::slug(&format!("{}-{}", app, pname)));
                if db.scoop_sources.iter().any(|s| s.id == id) { id = format!("{}-{}", id, db.scoop_sources.len() + 1); }
                db.scoop_sources.push(store::ScoopSource { id: id.clone(), package_id: app, bucket, program: pname, local_version: local, latest_version: latest, status, reason, checked_at: util::now_unix() });
                added_ids.push(id);
            }
        }
    }
    if added_ids.is_empty() {
        let winget_bound: std::collections::HashSet<String> = db.winget_sources.iter().map(|w| winget_norm(&w.program)).collect();
        let mut progs: Vec<&stackcore::model::Program> = programs.iter().filter(|p| { let n = winget_norm(&p.name); !n.is_empty() && !used_programs.contains(&n) && choco_base_name(&p.name).len() >= 3 }).collect();
        progs.sort_by_key(|p| if winget_bound.contains(&winget_norm(&p.name)) { 1 } else { 0 });
        let mut tasks: Vec<(usize, String)> = Vec::new();
        for (idx, p) in progs.iter().enumerate() {
            let cleaned = p.name.replace("++", "plusplus").replace('+', "plus");
            let words: Vec<String> = cleaned.split(|c: char| !c.is_ascii_alphanumeric()).filter(|s| !s.is_empty()).map(|s| s.to_lowercase()).collect();
            if words.is_empty() { continue; }
            let lower_name = p.name.to_lowercase();
            let mut cands: Vec<String> = Vec::new();
            let overrides: &[(&str, &str)] = &[("notepad++", "notepadplusplus"), ("vscode", "vscode"), ("visual studio code", "vscode"), ("github cli", "gh"), ("7-zip", "7zip"), ("mozilla firefox", "firefox"), ("google chrome", "googlechrome")];
            for (k, v) in overrides { if lower_name == *k || choco_base_name(&p.name) == winget_norm(k) { cands.push((*v).to_string()); } }
            let all: Vec<&str> = words.iter().map(|s| s.as_str()).collect();
            let cc = all.concat(); if cc.len() >= 3 { cands.push(cc); }
            let hy = all.join("-"); if hy.len() >= 3 { cands.push(hy); }
            let mut seen = std::collections::HashSet::new();
            cands.retain(|c| seen.insert(c.clone()) && c.len() >= 3 && c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-') && !existing.contains(c));
            for c in cands.into_iter().take(2) { if tasks.len() >= 100 { break; } tasks.push((idx, c)); }
            if tasks.len() >= 100 { break; }
        }
        let mut found: std::collections::BTreeMap<usize, (String, String, String)> = std::collections::BTreeMap::new();
        for chunk in tasks.chunks(8) {
            let results: Vec<(usize, String, String, String)> = std::thread::scope(|scope| {
                let hs: Vec<_> = chunk.iter().map(|(idx, cand)| { let idx = *idx; let cand = cand.clone(); scope.spawn(move || {
                    match stackcore::scoop::check(&cand) { Ok((latest, bucket)) => Some((idx, cand, latest, bucket)), Err(_) => None }
                })}).collect();
                hs.into_iter().filter_map(|h| h.join().ok().flatten()).collect()
            });
            for (idx, app, latest, bucket) in results { found.entry(idx).or_insert((app, latest, bucket)); }
        }
        for (idx, (app, latest, bucket)) in found {
            let p = progs[idx]; let pname = p.name.clone(); let pn = winget_norm(&pname);
            if used_programs.contains(&pn) || existing.contains(&app) { continue; }
            let local = p.version.trim().to_string();
            let reason = if local.is_empty() { format!("源上 {} · 未匹配到本机已安装程序版本", latest) } else if updates::compare_version(&latest, &local) == std::cmp::Ordering::Greater { format!("本地 {} ，源上 {}", local, latest) } else { format!("已是最新：本地 {} ，源上 {}", local, latest) };
            let mut id = format!("scoop-{}", util::slug(&format!("{}-{}", app, pname)));
            if db.scoop_sources.iter().any(|s| s.id == id) { id = format!("{}-{}", id, db.scoop_sources.len() + 1); }
            db.scoop_sources.push(store::ScoopSource { id: id.clone(), package_id: app.clone(), bucket, program: pname, local_version: local, latest_version: latest, status: "ok".into(), reason, checked_at: util::now_unix() });
            matched += 1; existing.insert(app); used_programs.insert(pn); added_ids.push(id);
        }
    }
    db.settings.scoop_autobind_done = true;
    store::save(&db)?;
    Ok(json!({"ok": true, "added": added_ids.len(), "matched": matched, "skipped": skipped, "source": source_kind, "added_items": added_ids}))
}

#[tauri::command]
async fn auto_bind_scoop_sources(app: tauri::AppHandle) -> Value {
    let joined = tokio::task::spawn_blocking(auto_bind_scoop_now).await;
    match joined {
        Ok(Ok(v)) => { if v.get("added").and_then(|x| x.as_u64()).unwrap_or(0) > 0 { let _ = notify::check_and_notify(&app, false); } v }
        Ok(Err(e)) => json!({"ok": false, "error": e}),
        Err(e) => json!({"ok": false, "error": format!("Scoop 自动匹配任务失败: {e}")}),
    }
}

#[tauri::command]
fn open_external_url(url: String) -> Value {
    let u = url.trim();
    if !(u.starts_with("https://") || u.starts_with("http://")) { return json!({"ok": false, "error": "只支持 http/https 链接"}); }
    json!({"ok": stackcore::util::open_url(u)})
}

async fn tracked_task<F>(kind: &str, title: &str, id: String, name: String, f: F) -> Value
where F: FnOnce() -> Result<Value, String> + Send + 'static {
    let task_id = tasks::create(kind, title, &[(id, name.clone())]);
    tasks::step_start(&task_id, 0);
    tasks::set_detail(&task_id, title);
    let joined = tokio::task::spawn_blocking(f).await;
    let val = match joined {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => json!({"ok": false, "error": e}),
        Err(e) => json!({"ok": false, "error": format!("后台任务失败: {e}")}),
    };
    let ok = val.get("ok").and_then(Value::as_bool) != Some(false);
    let detail = val.get("message").and_then(Value::as_str).or_else(|| val.get("error").and_then(Value::as_str)).unwrap_or(if ok { "完成" } else { "失败" }).to_string();
    tasks::step_done(&task_id, 0, ok, &detail);
    tasks::finish(&task_id);
    // 单个升级/安装完成也弹一次结果提醒（下载任务不弹），文案说清是哪个软件更新成功/失败。
    if title.starts_with("升级 ") || title.starts_with("安装 ") {
        if let Some(app) = notify::app() {
            let ok_names: Vec<String> = if ok { vec![name.clone()] } else { Vec::new() };
            let fail_names: Vec<String> = if ok { Vec::new() } else { vec![name.clone()] };
            let _ = notify::notify_update_result(app, &ok_names, &fail_names);
        }
    }
    val
}

fn winget_installed_from_list(package_id: &str) -> Option<(String, String)> {
    let rows = stackcore::winget::list_installed().ok()?;
    // 同一个包 ID 可能同时出现旧版和新版两行（例如 Python 3.13.12 的残留登记与 3.13.17），
    // 必须按版本号取最高的一行，不能依赖 winget 输出顺序。
    stackcore::winget::best_row(&rows, package_id).map(|r| (r.name, r.version)).filter(|(_, v)| !v.trim().is_empty())
}

/// winget list 按包 ID 汇总：同一 ID 多行取最高版本，避免旧版本残留登记盖过真实新版。
fn winget_best_installed() -> std::collections::HashMap<String, (String, String)> {
    let mut map: std::collections::HashMap<String, (String, String)> = std::collections::HashMap::new();
    for r in stackcore::winget::list_installed().unwrap_or_default() {
        let key = r.id.to_lowercase();
        let better = match map.get(&key) {
            None => true,
            Some((_, v)) => updates::compare_version(&r.version, v) == std::cmp::Ordering::Greater,
        };
        if better { map.insert(key, (r.name, r.version)); }
    }
    map
}

static WINGET_PLAN_CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, Value)>>> = std::sync::OnceLock::new();

/// 升级提示：清单要求先卸载再安装（安装技术不同）或需要交互式安装时，返回需要用户确认的方式。
/// winget show 可能很慢，同一包 ID 的查询结果缓存 10 分钟，避免每次点击更新都重新等待。
fn winget_plan(package_id: &str) -> Value {
    let key = package_id.trim().to_lowercase();
    let cache = WINGET_PLAN_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Ok(g) = cache.lock() {
        if let Some((at, value)) = g.get(&key) {
            if at.elapsed() < std::time::Duration::from_secs(600) { return value.clone(); }
        }
    }
    let result = match stackcore::winget::package_info(package_id) {
        Ok(info) => {
            let (mode, reason) = if stackcore::winget::is_portable(&info) {
                ("interactive".to_string(), "清单是便携/压缩包类型，无法静默安装，需要安装器窗口手动确认".to_string())
            } else if stackcore::winget::needs_interactive(&info) {
                ("interactive".to_string(), "发布者在清单里要求交互式安装（需要安装器窗口，装完可能要求重启）".to_string())
            } else if stackcore::winget::is_msix(&info) {
                ("uninstall_first".to_string(), "新版安装包类型与当前安装方式不同，Winget 不能原地升级，需要先卸载旧版再安装".to_string())
            } else { ("silent".to_string(), String::new()) };
            json!({"ok": true, "package_id": package_id, "mode": mode, "reason": reason, "installer_type": info.installer_type, "notes": info.notes})
        }
        Err(e) => json!({"ok": false, "error": e}),
    };
    if result.get("ok").and_then(Value::as_bool) == Some(true) {
        if let Ok(mut g) = cache.lock() { g.insert(key, (std::time::Instant::now(), result.clone())); }
    }
    result
}

#[tauri::command]
fn winget_upgrade_plan(package_id: String) -> Value {
    let plan = winget_plan(&package_id);
    // 查询到的升级方式写回对应源，下次打开更新源页面就能看到「先卸载再安装 / 交互式安装」提示。
    if let Some(mode) = plan.get("mode").and_then(Value::as_str).map(|s| s.to_string()) {
        let mut db = store::load();
        let mut changed = false;
        for w in db.winget_sources.iter_mut() {
            if w.package_id.eq_ignore_ascii_case(package_id.trim()) && w.upgrade_mode != mode { w.upgrade_mode = mode.clone(); changed = true; }
        }
        if changed { let _ = store::save(&db); }
    }
    plan
}

fn short_error(e: &str) -> String { e.chars().rev().take(360).collect::<String>().chars().rev().collect::<String>() }

fn upgrade_winget_now(id: &str) -> Value { upgrade_winget_mode(id, "") }

/// mode 为空=按静默升级处理；"uninstall_first"=先卸载旧版再安装（安装技术不同，例如 MSIX 替换 EXE/MSI）；
/// "interactive"=由 winget 弹出安装器窗口完成（清单要求交互式安装）。
fn upgrade_winget_mode(id: &str, mode: &str) -> Value {
    let db = store::load();
    let Some(src) = db.winget_sources.iter().find(|w| w.id == id).cloned() else { return json!({"ok": false, "error": "找不到这个 Winget 更新源"}); };
    let out = match mode {
        "uninstall_first" => (|| -> Result<String, String> {
            let u = stackcore::winget::uninstall(&src.package_id).map_err(|e| format!("先卸载旧版失败：{}", short_error(&e)))?;
            let i = stackcore::winget::install(&src.package_id, false).map_err(|e| format!("卸载后安装新版失败：{}", short_error(&e)))?;
            Ok(format!("{u}\n{i}"))
        })(),
        "interactive" => stackcore::winget::install(&src.package_id, true).map_err(|e| format!("交互式安装失败：{}", short_error(&e))),
        _ => stackcore::winget::upgrade(&src.package_id),
    };
    let out = match out {
        Ok(o) => o,
        Err(e) => {
            // winget 报“没有可用升级”时，可能同一包 ID 在本机残留了旧版本登记（如 Python 3.13.12 与 3.13.17 并存），
            // winget 按最高版本判断已是最新。这里用 winget list 的最高版本复核，避免把已安装新版的条目误报为升级失败。
            let l = e.to_lowercase();
            let no_upgrade = l.contains("没有可用") || l.contains("找不到可用") || l.contains("no applicable update") || l.contains("找不到适用的更新");
            let mut resolved: Option<String> = None;
            if no_upgrade {
                if let Some((name, ver)) = winget_installed_from_list(&src.package_id) {
                    let latest = stackcore::winget::check_version(&src.package_id).unwrap_or_else(|_| src.latest_version.clone());
                    if !ver.trim().is_empty() && !latest.trim().is_empty() && updates::compare_version(&latest, &ver) != std::cmp::Ordering::Greater {
                        stackcore::diagnostics::info("winget", &format!("{}（{}）：Winget 未执行升级，但本机最高版本 {} 已达到源上 {}，视为已是最新", src.program, src.package_id, ver, latest));
                        resolved = Some(format!("已是最新：本机最高版本 {}（{}）已达到源上 {}，无需重复升级（同一包 ID 可能残留旧版本登记）", ver, name, latest));
                    }
                }
            }
            if let Some(msg) = resolved { msg } else {
            let msg = format!("升级失败：{}", short_error(&e));
            let mut db2 = store::load();
            if let Some(slot) = db2.winget_sources.iter_mut().find(|w| w.id == id) { slot.checked_at = util::now_unix(); slot.reason = msg.clone(); }
            let _ = store::save(&db2);
            stackcore::diagnostics::warn("winget", &format!("{}（{}）升级失败：{}", src.program, src.package_id, e));
            return json!({"ok": false, "error": e});
            }
        }
    };
    inventory::invalidate_cache();
    let programs = inventory::list_programs().unwrap_or_default();
    // 升级后程序名可能带新版本号（如 DBeaver 26.1.0 → 26.3.1），按旧程序名匹配会失败；优先按包 ID 从 winget list 读取真实已安装版本。
    let installed = winget_installed_from_list(&src.package_id);
    let local = installed.as_ref().map(|(_, v)| v.clone()).or_else(|| winget_local_for(&src.program, &programs)).unwrap_or_else(|| src.local_version.clone());
    let latest = stackcore::winget::check_version(&src.package_id).unwrap_or_else(|_| src.latest_version.clone());
    let still_outdated = !local.trim().is_empty() && !latest.trim().is_empty() && updates::compare_version(&latest, &local) == std::cmp::Ordering::Greater;
    let mut db2 = store::load();
    let mut reason = String::new();
    if let Some(slot) = db2.winget_sources.iter_mut().find(|w| w.id == id) {
        if let Some((name, _)) = &installed { if !name.trim().is_empty() { slot.program = name.trim().to_string(); } }
        if !local.trim().is_empty() { slot.local_version = local.clone(); }
        if !latest.trim().is_empty() { slot.latest_version = latest.clone(); }
        slot.status = "ok".into(); slot.checked_at = util::now_unix();
        reason = if still_outdated { format!("升级未完成：本机 {}，源上 {}（Winget 执行后本机版本仍未达到目标；可能被正在运行的程序、安装器交互或包本身限制阻止）", local, latest) }
            else if local.trim().is_empty() { format!("升级后无法确认本机版本 · 源上 {}", latest) }
            else { format!("已是最新：本地 {} ，源上 {}", local, latest) };
        slot.reason = reason.clone();
    }
    let _ = store::save(&db2);
    let tail = out.chars().rev().take(500).collect::<String>().chars().rev().collect::<String>();
    if still_outdated || local.trim().is_empty() {
        stackcore::diagnostics::warn("winget", &format!("{}（{}）：{}", src.program, src.package_id, reason));
        return json!({"ok": false, "error": reason, "output": tail, "local_version": local, "latest_version": latest});
    }
    stackcore::diagnostics::info("winget", &format!("{}（{}）升级完成：本地 {}，源上 {}", src.program, src.package_id, local, latest));
    json!({"ok": true, "message": format!("Winget 升级完成（本地 {}）", local), "output": tail})
}

fn upgrade_chocolatey_now(id: &str) -> Value {
    let db = store::load();
    let Some(src) = db.chocolatey_sources.iter().find(|c| c.id == id).cloned() else { return json!({"ok": false, "error": "找不到这个 Chocolatey 更新源"}); };
    let out = match stackcore::chocolatey::upgrade(&src.package_id) {
        Ok(o) => o,
        Err(e) => {
            let msg = format!("升级失败：{}", short_error(&e));
            let mut db2 = store::load();
            if let Some(slot) = db2.chocolatey_sources.iter_mut().find(|c| c.id == id) { slot.checked_at = util::now_unix(); slot.reason = msg; }
            let _ = store::save(&db2);
            stackcore::diagnostics::warn("chocolatey", &format!("{}（{}）升级失败：{}", src.program, src.package_id, e));
            return json!({"ok": false, "error": e});
        }
    };
    inventory::invalidate_cache();
    let programs = inventory::list_programs().unwrap_or_default();
    let from_cli = stackcore::chocolatey::list_installed().ok().and_then(|rows| rows.into_iter().find(|(k, _)| k.eq_ignore_ascii_case(&src.package_id)).map(|(_, v)| v));
    let local = from_cli.or_else(|| choco_local_for(&src.program, &programs)).unwrap_or_else(|| src.local_version.clone());
    let latest = stackcore::chocolatey::check_version(&src.package_id).unwrap_or_else(|_| src.latest_version.clone());
    let still_outdated = !local.trim().is_empty() && !latest.trim().is_empty() && updates::compare_version(&latest, &local) == std::cmp::Ordering::Greater;
    let mut db2 = store::load();
    let mut reason = String::new();
    if let Some(slot) = db2.chocolatey_sources.iter_mut().find(|c| c.id == id) {
        if !local.trim().is_empty() { slot.local_version = local.clone(); }
        if !latest.trim().is_empty() { slot.latest_version = latest.clone(); }
        slot.status = "ok".into(); slot.checked_at = util::now_unix();
        reason = if still_outdated { format!("升级未完成：本机 {}，源上 {}（Chocolatey 执行后本机版本仍未达到目标）", local, latest) }
            else if local.trim().is_empty() { format!("升级后无法确认本机版本 · 源上 {}", latest) }
            else { format!("已是最新：本地 {} ，源上 {}", local, latest) };
        slot.reason = reason.clone();
    }
    let _ = store::save(&db2);
    let tail = out.chars().rev().take(500).collect::<String>().chars().rev().collect::<String>();
    if still_outdated || local.trim().is_empty() { return json!({"ok": false, "error": reason, "output": tail, "local_version": local, "latest_version": latest}); }
    json!({"ok": true, "message": format!("Chocolatey 升级完成（本地 {}）", local), "output": tail})
}

fn upgrade_scoop_now(id: &str) -> Value {
    let db = store::load();
    let Some(src) = db.scoop_sources.iter().find(|s| s.id == id).cloned() else { return json!({"ok": false, "error": "找不到这个 Scoop 更新源"}); };
    let out = match stackcore::scoop::upgrade(&src.package_id) {
        Ok(o) => o,
        Err(e) => {
            let msg = format!("升级失败：{}", short_error(&e));
            let mut db2 = store::load();
            if let Some(slot) = db2.scoop_sources.iter_mut().find(|s| s.id == id) { slot.checked_at = util::now_unix(); slot.reason = msg; }
            let _ = store::save(&db2);
            stackcore::diagnostics::warn("scoop", &format!("{}（{}）升级失败：{}", src.program, src.package_id, e));
            return json!({"ok": false, "error": e});
        }
    };
    inventory::invalidate_cache();
    let programs = inventory::list_programs().unwrap_or_default();
    let from_cli = stackcore::scoop::list_installed().ok().and_then(|rows| rows.into_iter().find(|(k, _)| k.eq_ignore_ascii_case(&src.package_id)).map(|(_, v)| v));
    let local = from_cli.or_else(|| choco_local_for(&src.program, &programs)).unwrap_or_else(|| src.local_version.clone());
    let latest = stackcore::scoop::check(&src.package_id).map(|(v, _)| v).unwrap_or_else(|_| src.latest_version.clone());
    let still_outdated = !local.trim().is_empty() && !latest.trim().is_empty() && updates::compare_version(&latest, &local) == std::cmp::Ordering::Greater;
    let mut db2 = store::load();
    let mut reason = String::new();
    if let Some(slot) = db2.scoop_sources.iter_mut().find(|s| s.id == id) {
        if !local.trim().is_empty() { slot.local_version = local.clone(); }
        if !latest.trim().is_empty() { slot.latest_version = latest.clone(); }
        slot.status = "ok".into(); slot.checked_at = util::now_unix();
        reason = if still_outdated { format!("升级未完成：本机 {}，源上 {}（Scoop 执行后本机版本仍未达到目标）", local, latest) }
            else if local.trim().is_empty() { format!("升级后无法确认本机版本 · 源上 {}", latest) }
            else { format!("已是最新：本地 {} ，源上 {}", local, latest) };
        slot.reason = reason.clone();
    }
    let _ = store::save(&db2);
    let tail = out.chars().rev().take(500).collect::<String>().chars().rev().collect::<String>();
    if still_outdated || local.trim().is_empty() { return json!({"ok": false, "error": reason, "output": tail, "local_version": local, "latest_version": latest}); }
    json!({"ok": true, "message": format!("Scoop 升级完成（本地 {}）", local), "output": tail})
}

fn value_ok(v: &Value) -> Result<String, String> {
    if v.get("ok").and_then(Value::as_bool) == Some(false) {
        return Err(v.get("error").and_then(Value::as_str).unwrap_or("操作失败").to_string());
    }
    Ok(v.get("message").and_then(Value::as_str).unwrap_or("升级完成").to_string())
}

fn execute_update_item(item: &Value) -> Result<String, String> {
    let kind = item.get("kind").and_then(Value::as_str).unwrap_or("");
    let id = item.get("id").and_then(Value::as_str).unwrap_or("");
    if id.is_empty() { return Err("更新项缺少 id".into()); }
    match kind {
        "scoop" => value_ok(&upgrade_scoop_now(id)),
        "choco" => value_ok(&upgrade_chocolatey_now(id)),
        "winget" => {
            let mode = item.get("mode").and_then(Value::as_str).unwrap_or("");
            value_ok(&upgrade_winget_mode(id, mode))
        }
        "web" => {
            let db = store::load();
            let src = db.web_sources.iter().find(|w| w.id == id).cloned().ok_or("找不到网页更新源")?;
            if !src.download_ready {
                let dl = stackcore::web_updates::download(&src)?;
                value_ok(&dl)?;
            }
            let up = stackcore::web_updates::install_downloaded(id)?;
            let mut msg = value_ok(&up)?;
            if up.get("restart").and_then(Value::as_bool) == Some(true) { msg.push_str("（需重启）"); }
            Ok(msg)
        }
        _ => {
            let ready = store::load().sources.iter().find(|s| s.id == id).map(|s| {
                let name = s.asset.rsplit('/').next().unwrap_or("");
                s.download_ready && !name.is_empty() && store::repo_path().join(name).is_file()
            }).unwrap_or(false);
            if ready {
                // 仓库里已有校验通过的安装包，跳过重复下载，直接进入安装阶段。
                stackcore::features::set_download_progress(id, "done", 1, Some(1), false);
            } else {
                let dl = stackcore::features::download_update(id)?;
                value_ok(&dl)?;
            }
            let up = stackcore::features::run_upgrade(id, true)?;
            let mut msg = value_ok(&up)?;
            if up.get("restart").and_then(Value::as_bool) == Some(true) { msg.push_str("（需重启）"); }
            Ok(msg)
        }
    }
}

/// 单项更新执行期间定时读取下载/校验进度，把阶段详情与总体进度实时写入任务中心。
fn spawn_update_item_monitor(tid: String, i: usize, n: usize, item: Value, stop: std::sync::Arc<std::sync::atomic::AtomicBool>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let id = item.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        let name = item.get("program").and_then(Value::as_str).or_else(|| item.get("name").and_then(Value::as_str)).unwrap_or("程序").to_string();
        let kind = item.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
        let started = std::time::Instant::now();
        let mut install_started: Option<std::time::Instant> = None;
        while !stop.load(std::sync::atomic::Ordering::SeqCst) {
            if tasks::is_cancelled(&tid) {
                tasks::set_detail(&tid, &format!("第 {}/{} 个 · 正在停止，等待当前步骤完成…", i + 1, n));
                tasks::step_detail(&tid, i, "正在停止，等待当前步骤完成…");
                for _ in 0..3 { if stop.load(std::sync::atomic::Ordering::SeqCst) { break; } std::thread::sleep(std::time::Duration::from_millis(100)); }
                continue;
            }
            let elapsed = started.elapsed().as_secs_f64();
            let (frac, stage) = if kind.is_empty() || kind == "web" {
                let p = stackcore::features::download_progress(&id);
                let phase = p.get("phase").and_then(Value::as_str).unwrap_or("");
                let dl = p.get("downloaded").and_then(Value::as_u64).unwrap_or(0);
                let total = p.get("total").and_then(Value::as_u64).unwrap_or(0);
                let pct = p.get("percent").and_then(Value::as_u64).unwrap_or(0).min(100);
                match phase {
                    "downloading" => {
                        install_started = None;
                        if total > 0 {
                            (0.02 + 0.48 * (pct as f64 / 100.0), format!("正在下载 {}（{} / {} · {}%）", name, util::human_size(dl), util::human_size(total), pct))
                        } else if dl > 0 {
                            let f = (0.05 + (dl as f64 / (200.0 * 1024.0 * 1024.0)) * 0.35).min(0.45);
                            (f, format!("正在下载 {}（已下载 {}）", name, util::human_size(dl)))
                        } else {
                            (0.02, format!("正在连接下载源：{}", name))
                        }
                    }
                    "verifying" => { install_started = None; (0.5, format!("正在校验 {} 的安装包（SHA-256 与签名）", name)) }
                    "done" => {
                        let t0 = *install_started.get_or_insert_with(std::time::Instant::now);
                        let extra = ((t0.elapsed().as_secs_f64() / 90.0) * 0.4).min(0.4);
                        (0.5 + extra, format!("正在安装 {} 并写入追踪记录…", name))
                    }
                    "error" => (0.5, format!("下载 {} 失败", name)),
                    _ => {
                        let t0 = *install_started.get_or_insert_with(std::time::Instant::now);
                        let extra = ((t0.elapsed().as_secs_f64() / 90.0) * 0.4).min(0.4);
                        (0.05 + extra, format!("正在处理 {}…", name))
                    }
                }
            } else {
                let label = match kind.as_str() { "winget" => "Winget", "choco" => "Chocolatey", "scoop" => "Scoop", _ => kind.as_str() };
                let extra = ((elapsed / 90.0) * 0.45).min(0.45);
                (0.05 + extra, format!("正在通过 {} 升级 {}…", label, name))
            };
            let base = if n > 0 { (i as f64 / n as f64) * 100.0 } else { 0.0 };
            let overall = (((i as f64 + frac) / n.max(1) as f64) * 100.0).round().clamp(base, 100.0) as u32;
            tasks::set_progress(&tid, overall, &format!("第 {}/{} 个 · {}", i + 1, n, stage));
            tasks::step_detail(&tid, i, &stage);
            for _ in 0..3 {
                if stop.load(std::sync::atomic::Ordering::SeqCst) { break; }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    })
}

/// 启动一次后台更新任务（单个或批量）。任务在独立线程中按顺序执行，页面刷新/切换不影响。
#[tauri::command]
fn start_update_batch(items: Vec<Value>) -> Value {
    if items.is_empty() { return json!({"ok": false, "error": "没有要更新的程序"}); }
    let entries: Vec<(String, String)> = items.iter().map(|it| {
        let id = it.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        let name = it.get("program").and_then(Value::as_str).or_else(|| it.get("name").and_then(Value::as_str)).unwrap_or("程序").to_string();
        (id, name)
    }).collect();
    let title = if entries.len() == 1 { format!("更新 {}", entries[0].1) } else { format!("更新 {} 个程序", entries.len()) };
    let task_id = tasks::create("update", &title, &entries);
    let tid = task_id.clone();
    std::thread::spawn(move || {
        let n = items.len();
        let mut ok_names: Vec<String> = Vec::new();
        let mut fail_names: Vec<String> = Vec::new();
        for (i, item) in items.iter().enumerate() {
            if tasks::is_cancelled(&tid) { break; }
            let name = item.get("program").and_then(Value::as_str).unwrap_or("程序").to_string();
            tasks::step_start(&tid, i);
            let base = if n > 0 { (i as u32 * 100) / n as u32 } else { 0 };
            tasks::set_progress(&tid, base, &format!("第 {}/{} 个 · 正在准备更新 {}…", i + 1, n, name));
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let monitor = spawn_update_item_monitor(tid.clone(), i, n, item.clone(), stop.clone());
            let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| execute_update_item(item))).unwrap_or_else(|_| Err("更新任务异常中止".into()));
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
            let _ = monitor.join();
            match res {
                Ok(msg) => { tasks::step_done(&tid, i, true, &msg); stackcore::diagnostics::info("tasks", &format!("{} 更新完成：{}", name, msg)); ok_names.push(name); }
                Err(e) => { tasks::step_done(&tid, i, false, &e); stackcore::diagnostics::warn("tasks", &format!("{} 更新失败：{}", name, e)); fail_names.push(name); }
            }
            if tasks::is_cancelled(&tid) { break; }
        }
        inventory::invalidate_cache();
        tasks::finish(&tid);
        stackcore::diagnostics::info("tasks", &format!("后台更新任务 {} 结束", tid));
        // 批量/单个后台更新结束后弹一次「哪几个软件更新成功/失败」的结果提醒，替代重复的“发现 N 个更新”。
        if let Some(app) = notify::app() { let _ = notify::notify_update_result(app, &ok_names, &fail_names); }
    });
    json!({"ok": true, "task_id": task_id})
}

/// 停止后台批量更新：当前条目会先安全结束，剩余排队条目不再执行。
#[tauri::command]
fn cancel_update_batch(task_id: String) -> Value {
    if tasks::cancel(&task_id) { json!({"ok": true}) } else { json!({"ok": false, "error": "没有找到正在进行的更新任务"}) }
}

#[tauri::command]
fn list_tasks() -> Value { tasks::list() }

#[tauri::command]
fn clear_finished_tasks() -> Value { tasks::clear_finished() }

#[tauri::command]
fn notify_get_payload() -> Value { notify::get_payload() }

#[tauri::command]
fn notify_ready(gen: u64) -> Value { notify::mark_ready(gen); json!({"ok": true}) }

// 注意：通知相关命令必须是 async。同步 Tauri 命令运行在主线程，
// 在其中调用窗口的 show()/set_position()/close() 会等待主线程事件循环，造成自锁、按钮一直置灰。
#[tauri::command]
async fn notify_close(app: tauri::AppHandle) -> Value {
    if let Some(w) = tauri::Manager::get_webview_window(&app, "update-notify") { let _ = w.close(); }
    stackcore::diagnostics::info("notify", "提醒窗口已关闭");
    json!({"ok": true})
}

#[tauri::command]
async fn notify_open_updates(app: tauri::AppHandle) -> Value {
    tray::show_main(&app);
    // 直接让主窗口跳到可更新页，不依赖前端 event 权限（ACL 可能不允许 event|listen）。
    // 先清掉会话级的只读数据缓存（sd.cache.*），再带时间戳跳转：后台自动核对刚发现的新更新
    // 可能还没同步进旧缓存，若不清缓存会看到“通知说有更新、页面却是 0”。
    if let Some(main) = tauri::Manager::get_webview_window(&app, "main") {
        let _ = main.eval("try{Object.keys(sessionStorage).forEach(function(k){if(k.indexOf('sd.cache.')===0)sessionStorage.removeItem(k);});}catch(e){}; window.location.href='updates.html?from=notify&t='+Date.now();");
    }
    if let Some(w) = tauri::Manager::get_webview_window(&app, "update-notify") { let _ = w.close(); }
    json!({"ok": true})
}

#[tauri::command]
async fn notify_updates_if_needed(app: tauri::AppHandle, force: Option<bool>) -> Value {
    notify::check_and_notify(&app, force.unwrap_or(false))
}

#[tauri::command]
fn app_info() -> Value {
    json!({
        "ok": true,
        "version": env!("CARGO_PKG_VERSION"),
        "data_dir": stackcore::paths::data_dir().to_string_lossy(),
        "repo_dir": stackcore::paths::repo_dir().to_string_lossy(),
        "traces": trace::list().len(),
    })
}

const STARTUP_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const STARTUP_TASK: &str = "StackDeck";

fn startup_task_exists() -> bool {
    util::quiet_command("schtasks")
        .args(["/Query", "/TN", STARTUP_TASK])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn create_startup_task(exe: &str) -> Result<(), String> {
    let tr = format!("\"{}\" --tray", exe);
    let user = std::env::var("USERNAME").unwrap_or_default();
    if user.trim().is_empty() { return Err("找不到当前用户名".into()); }
    let out = util::quiet_command("schtasks")
        .args(["/Create", "/TN", STARTUP_TASK, "/TR", &tr, "/SC", "ONLOGON", "/RL", "HIGHEST", "/RU", &user, "/F"])
        .output()
        .map_err(|e| format!("无法创建登录启动任务：{e}"))?;
    if out.status.success() && startup_task_exists() {
        // 计划任务默认会在使用电池时禁止启动并在拔电时停止；这里改成允许。失败不影响任务已创建。
        let _ = util::quiet_powershell("$s = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable -ExecutionTimeLimit ([TimeSpan]::Zero); Set-ScheduledTask -TaskName 'StackDeck' -Settings $s | Out-Null").output();
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let msg = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Err(if !err.is_empty() { err } else if !msg.is_empty() { msg } else { "创建登录启动任务失败".into() })
}

fn delete_startup_task() -> Result<(), String> {
    if !startup_task_exists() { return Ok(()); }
    let out = util::quiet_command("schtasks")
        .args(["/Delete", "/TN", STARTUP_TASK, "/F"])
        .output()
        .map_err(|e| format!("无法删除登录启动任务：{e}"))?;
    if out.status.success() { return Ok(()); }
    Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
}

fn legacy_run_value_matches(exe: &str) -> bool {
    stackcore::registry::get_str("HKCU", STARTUP_KEY, "StackDeck")
        .map(|v| v.to_lowercase().contains(&exe.to_lowercase()))
        .unwrap_or(false)
}

/// 旧版本只写 HKCU Run（登录后还要再请求一次 UAC）；升级后打开程序时自动迁移到最高权限登录计划任务。
fn migrate_legacy_startup_if_needed() {
    if !store::load().settings.start_with_windows { return; }
    let Ok(exe) = std::env::current_exe() else { return; };
    let exe = exe.to_string_lossy().to_string();
    let legacy = legacy_run_value_matches(&exe);
    if startup_task_exists() {
        // 已有计划任务时清理遗留的旧 Run 项，避免登录时被重复启动。
        if legacy {
            let _ = stackcore::registry::delete_value("HKCU", STARTUP_KEY, "StackDeck");
            stackcore::diagnostics::info("startup", "已清理遗留的 HKCU Run 登录项");
        }
        return;
    }
    if legacy && create_startup_task(&exe).is_ok() {
        let _ = stackcore::registry::delete_value("HKCU", STARTUP_KEY, "StackDeck");
        stackcore::diagnostics::info("startup", "已将旧的登录启动项迁移为最高权限登录计划任务");
    }
}

#[tauri::command]
fn startup_enabled() -> Value {
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let value = stackcore::registry::get_str("HKCU", STARTUP_KEY, "StackDeck").unwrap_or_default();
    let task = startup_task_exists();
    let run_ok = legacy_run_value_matches(&exe);
    let enabled = task || run_ok;
    let mode = if task { "task" } else if run_ok { "run" } else { "none" };
    let display = if task { format!("\"{}\" --tray（登录计划任务，最高权限）", exe) } else { value };
    json!({"ok": true, "enabled": enabled, "mode": mode, "value": display})
}

#[tauri::command]
fn set_startup_enabled(enabled: bool) -> Value {
    let mut mode = "none".to_string();
    if enabled {
        let exe = match std::env::current_exe() { Ok(p) => p, Err(e) => return json!({"ok": false, "error": format!("找不到程序路径：{e}")}) };
        let exe = exe.to_string_lossy().to_string();
        if let Err(task_err) = create_startup_task(&exe) {
            if let Err(e) = stackcore::registry::set_str("HKCU", STARTUP_KEY, "StackDeck", &format!("\"{}\" --tray", exe)) {
                return json!({"ok": false, "error": format!("创建登录启动任务失败：{task_err}；写入登录启动项也失败：{e}")});
            }
            mode = "run".into();
            stackcore::diagnostics::warn("startup", &format!("登录计划任务创建失败，已回退到 HKCU Run：{task_err}"));
        } else {
            let _ = stackcore::registry::delete_value("HKCU", STARTUP_KEY, "StackDeck");
            mode = "task".into();
        }
    } else {
        if let Err(e) = delete_startup_task() { return json!({"ok": false, "error": e}); }
        if let Err(e) = stackcore::registry::delete_value("HKCU", STARTUP_KEY, "StackDeck") {
            if !(e.to_lowercase().contains("not") || e.to_lowercase().contains("找不到")) { return json!({"ok": false, "error": e}); }
        }
    }
    let mut db = store::load(); db.settings.start_with_windows = enabled;
    let message = if enabled {
        if mode == "task" { "已登记登录计划任务：登录后以最高权限自动启动并驻留托盘" } else { "已加入当前用户的登录启动项（计划任务不可用，已回退），启动后驻留托盘" }
    } else { "已移除登录启动项" };
    match store::save(&db) { Ok(()) => json!({"ok": true, "enabled": enabled, "mode": mode, "message": message}), Err(e) => json!({"ok": false, "error": e}) }
}

fn ps_quote(v: &str) -> String { format!("'{}'", v.replace('\'', "''")) }

fn create_start_menu_shortcut(exe: &str, dir: &str) -> Result<(), String> {
    let appdata = std::env::var("APPDATA").map_err(|_| "找不到 APPDATA 目录".to_string())?;
    let lnk = std::path::PathBuf::from(&appdata).join(r"Microsoft\Windows\Start Menu\Programs\StackDeck.lnk");
    if let Some(parent) = lnk.parent() { std::fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
    let ps = format!(
        "$w=New-Object -ComObject WScript.Shell; $s=$w.CreateShortcut({}); $s.TargetPath={}; $s.WorkingDirectory={}; $s.IconLocation={}; $s.Description='StackDeck'; $s.Save()",
        ps_quote(&lnk.to_string_lossy()), ps_quote(exe), ps_quote(dir), ps_quote(&format!("{},0", exe))
    );
    let out = util::quiet_powershell(&ps).output().map_err(|e| format!("启动 PowerShell 失败：{e}"))?;
    if !out.status.success() { return Err(format!("创建开始菜单快捷方式失败：{}", String::from_utf8_lossy(&out.stderr).trim())); }
    if !lnk.is_file() { return Err("开始菜单快捷方式没有写入".into()); }
    Ok(())
}

/// 重建当前用户的外壳登记：开始菜单快捷方式、卸载信息、App Paths 与登录启动项。
/// 用于两个副本共用同名登记、卸载其中一个后把剩余副本的开始菜单入口与启动项一起清掉的情况。
fn repair_install_registration_now() -> Value {
    let exe_path = match std::env::current_exe() { Ok(p) => p, Err(e) => return json!({"ok": false, "error": format!("找不到当前程序路径：{e}")}) };
    let exe = exe_path.to_string_lossy().to_string();
    let dir = exe_path.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let mut fixed: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    match create_start_menu_shortcut(&exe, &dir) {
        Ok(()) => fixed.push("开始菜单快捷方式".into()),
        Err(e) => errors.push(e),
    }

    let uninstaller = std::path::PathBuf::from(&dir).join("uninstall.exe");
    let key = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\StackDeck";
    let reg_result = (|| -> Result<(), String> {
        stackcore::registry::set_str("HKCU", key, "MainBinaryName", "stackdeck.exe")?;
        stackcore::registry::set_str("HKCU", key, "DisplayName", "StackDeck")?;
        stackcore::registry::set_str("HKCU", key, "DisplayIcon", &format!("\"{}\"", exe))?;
        stackcore::registry::set_str("HKCU", key, "DisplayVersion", env!("CARGO_PKG_VERSION"))?;
        stackcore::registry::set_str("HKCU", key, "Publisher", "stackdeck")?;
        stackcore::registry::set_str("HKCU", key, "InstallLocation", &format!("\"{}\"", dir))?;
        if uninstaller.is_file() {
            stackcore::registry::set_str("HKCU", key, "UninstallString", &format!("\"{}\"", uninstaller.to_string_lossy()))?;
        }
        stackcore::registry::set_dword("HKCU", key, "NoModify", 1)?;
        stackcore::registry::set_dword("HKCU", key, "NoRepair", 1)?;
        let mut size = std::fs::metadata(&exe_path).map(|m| m.len()).unwrap_or(0);
        if let Ok(m) = std::fs::metadata(&uninstaller) { size += m.len(); }
        if size > 0 { stackcore::registry::set_dword("HKCU", key, "EstimatedSize", (size / 1024).max(1) as u32)?; }
        let app_paths = r"Software\Microsoft\Windows\CurrentVersion\App Paths\StackDeck.exe";
        stackcore::registry::set_str("HKCU", app_paths, "", &exe)?;
        stackcore::registry::set_str("HKCU", app_paths, "Path", &dir)?;
        Ok(())
    })();
    match reg_result {
        Ok(()) => {
            if !uninstaller.is_file() { warnings.push("安装目录缺少 uninstall.exe，卸载入口未写入；其他登记已重建".into()); }
            fixed.push("卸载与系统搜索登记".into());
        }
        Err(e) => errors.push(format!("写入安装登记失败：{e}")),
    }

    let db = store::load();
    if db.settings.start_with_windows {
        match create_startup_task(&exe) {
            Ok(()) => {
                let _ = stackcore::registry::delete_value("HKCU", STARTUP_KEY, "StackDeck");
                fixed.push("登录启动计划任务".into());
            }
            Err(task_err) => match stackcore::registry::set_str("HKCU", STARTUP_KEY, "StackDeck", &format!("\"{}\" --tray", exe)) {
                Ok(()) => { warnings.push(format!("登录计划任务创建失败，已改用当前用户的登录启动项：{task_err}")); fixed.push("登录启动项".into()); }
                Err(e) => errors.push(format!("登录启动项修复失败：{task_err}；{e}")),
            },
        }
    } else {
        let _ = delete_startup_task();
        let _ = stackcore::registry::delete_value("HKCU", STARTUP_KEY, "StackDeck");
    }

    let ok = errors.is_empty();
    let mut message = if ok { format!("已修复安装登记：{}", fixed.join("、")) } else { format!("部分修复失败：{}", errors.join("；")) };
    if !ok && !fixed.is_empty() { message.push_str(&format!("；已修复：{}", fixed.join("、"))); }
    if !warnings.is_empty() { message.push_str(&format!("（{}）", warnings.join("；"))); }
    if ok { stackcore::diagnostics::info("repair", &message); } else { stackcore::diagnostics::warn("repair", &message); }
    json!({"ok": ok, "message": message, "fixed": fixed, "errors": errors, "warnings": warnings, "exe": exe, "dir": dir})
}

#[tauri::command]
async fn repair_install_registration() -> Value {
    match tokio::task::spawn_blocking(repair_install_registration_now).await {
        Ok(v) => v,
        Err(e) => json!({"ok": false, "error": format!("修复安装登记任务失败：{e}")}),
    }
}

/// 关于页只允许打开项目自己的公开页面，不接受任意 URL。
#[tauri::command]
fn open_project_link(kind: String) -> Value {
    let url = match kind.as_str() {
        "repo" => "https://github.com/QIUZAIYOU/StackDeck",
        "releases" => "https://github.com/QIUZAIYOU/StackDeck/releases",
        "issues" => "https://github.com/QIUZAIYOU/StackDeck/issues",
        "github_pat_classic" => "https://github.com/settings/tokens/new?scopes=public_repo&description=StackDeck",
        "github_pat_fine" => "https://github.com/settings/personal-access-tokens/new",
        _ => return json!({"ok": false, "error": "未知链接"}),
    };
    let ok = stackcore::util::open_url(url);
    json!({"ok": ok})
}

#[tauri::command]
fn log_frontend(level: String, scope: String, message: String) -> Value {
    let lvl = match level.as_str() { "error" => "ERROR", "warn" => "WARN", _ => "INFO" };
    let sc = format!("ui:{}", scope.chars().take(40).collect::<String>());
    let msg: String = message.chars().take(4000).collect();
    stackcore::diagnostics::write(lvl, &sc, &msg);
    json!({"ok": true})
}

#[tauri::command]
fn diagnostics_info() -> Value {
    let dir = stackcore::diagnostics::log_dir();
    json!({"ok": true, "dir": dir.to_string_lossy(), "file": stackcore::diagnostics::log_path().to_string_lossy()})
}

#[tauri::command]
fn open_diagnostics_dir() -> Value {
    let dir = stackcore::diagnostics::log_dir();
    let _ = stackcore::paths::ensure();
    let _ = std::fs::create_dir_all(&dir);
    #[cfg(windows)]
    {
        // no-flash-ok: explorer 是 GUI 子系统，不创建控制台窗口
        match std::process::Command::new("explorer").arg(&dir).spawn() {
            Ok(_) => json!({"ok": true}),
            Err(e) => json!({"ok": false, "error": format!("无法打开日志目录：{e}")}),
        }
    }
    #[cfg(not(windows))]
    { json!({"ok": false, "error": "仅 Windows 可用"}) }
}

#[tauri::command]
fn clear_diagnostics() -> Value {
    match stackcore::diagnostics::clear() { Ok(()) => json!({"ok": true}), Err(e) => json!({"ok": false, "error": e}) }
}

#[tauri::command]
async fn rollback_operation(history_id: String) -> Value {
    match tokio::task::spawn_blocking(move || stackcore::features::rollback_operation(&history_id)).await {
        Ok(Ok(v)) => v, Ok(Err(e)) => json!({"ok": false, "error": e}), Err(e) => json!({"ok": false, "error": format!("回滚任务失败: {e}")}),
    }
}

#[tauri::command]
fn download_progress(id: String) -> Value { stackcore::features::download_progress(&id) }

#[tauri::command]
async fn download_update(id: String) -> Value {
    let name = store::load().sources.iter().find(|s| s.id == id).map(|s| s.program.clone()).unwrap_or_else(|| id.clone());
    let title = format!("下载 {}", name);
    tracked_task("update", &title, id.clone(), name.clone(), move || stackcore::features::download_update(&id)).await
}

#[tauri::command]
async fn run_upgrade(id: String, allow_unsigned: Option<bool>) -> Value {
    let name = store::load().sources.iter().find(|s| s.id == id).map(|s| s.program.clone()).unwrap_or_else(|| id.clone());
    let title = format!("安装 {}", name);
    tracked_task("update", &title, id.clone(), name.clone(), move || stackcore::features::run_upgrade(&id, allow_unsigned.unwrap_or(false))).await
}

#[tauri::command]
fn scan_residuals_detached(program: Value) -> Value {
    let Ok(p) = serde_json::from_value::<stackcore::model::Program>(program) else { return json!({"ok": false, "error": "程序快照无效"}); };
    json!({"ok": true, "items": uninstall::scan_residual(&p)})
}

#[tauri::command]
async fn cleanup_residuals_detached(program: Value, ids: Vec<String>) -> Value {
    let Ok(p) = serde_json::from_value::<stackcore::model::Program>(program) else { return json!({"ok": false, "error": "程序快照无效"}); };
    match tokio::task::spawn_blocking(move || stackcore::features::cleanup_residuals_for(&p, ids)).await {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => json!({"ok": false, "error": e}),
        Err(e) => json!({"ok": false, "error": format!("清理任务失败: {e}")}),
    }
}

#[tauri::command]
async fn cleanup_residuals(program_id: String, ids: Vec<String>) -> Value {
    match tokio::task::spawn_blocking(move || stackcore::features::cleanup_residuals(&program_id, ids)).await {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => json!({"ok": false, "error": e}),
        Err(e) => json!({"ok": false, "error": format!("清理任务失败: {e}")}),
    }
}

#[tauri::command]
fn open_system_page(kind: String) -> Value {
    let target = match kind.as_str() {
        "windows_update" => "ms-settings:windowsupdate",
        "device_manager" => "devmgmt.msc",
        "restore_points" => "rstrui.exe",
        _ => return json!({"ok": false, "error": "未知系统页面"}),
    };
    json!({"ok": stackcore::util::open_url(target)})
}

/// 是否以管理员身份运行（自绘标题栏上显示「管理员模式」）
#[tauri::command]
fn is_admin() -> bool {
    stackcore::elevation::is_elevated()
}

/// 自绘标题栏的窗口按钮走这三条命令，不走前端 window.close
#[tauri::command]
fn win_minimize(window: tauri::WebviewWindow) -> Value {
    json!({ "ok": window.minimize().is_ok() })
}

#[tauri::command]
fn win_maximize(window: tauri::WebviewWindow) -> Value {
    let maxed = window.is_maximized().unwrap_or(false);
    let ok = if maxed { window.unmaximize() } else { window.maximize() };
    json!({ "ok": ok.is_ok(), "maximized": !maxed })
}

#[tauri::command]
fn win_close(window: tauri::WebviewWindow) -> Value {
    json!({ "ok": window.close().is_ok() })
}

#[tauri::command]
fn win_is_maximized(window: tauri::WebviewWindow) -> bool {
    window.is_maximized().unwrap_or(false)
}

/// 真退出（托盘里的「退出」和关闭行为都是「直接退出」时走这里）
pub fn quit_app(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.destroy();
    }
    app.exit(0);
}

pub fn run() {
    // 启动时自动提权：非管理员进程用 UAC runas 拉起带相同参数的管理员副本并退出自身；取消 UAC 时退回当前权限继续启动。
    #[cfg(windows)]
    {
        let skip = std::env::args().any(|a| a == "--no-elevate");
        if !skip && !stackcore::elevation::is_elevated() {
            if let Ok(exe) = std::env::current_exe() {
                let params: Vec<String> = std::env::args().skip(1).filter(|a| a != "--no-elevate").map(|a| if a.contains(' ') || a.is_empty() { format!("\"{}\"", a) } else { a }).collect();
                stackcore::diagnostics::info("elevation", "启动时请求以管理员身份运行（UAC runas）");
                if stackcore::util::run_as_admin_args(&exe.to_string_lossy(), &params.join(" ")) { std::process::exit(0); }
                stackcore::diagnostics::warn("elevation", "启动自动提权未完成（可能取消了 UAC），继续以当前权限启动");
            }
        } else if stackcore::elevation::is_elevated() {
            stackcore::diagnostics::info("elevation", "当前进程以管理员身份运行");
        }
    }
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = format!("未捕获的崩溃：{info}");
        stackcore::diagnostics::error("panic", &message);
        eprintln!("{message}");
        previous_hook(info);
    }));
    tauri::Builder::default()
        // 同一时间只允许一个实例；再次启动时把已有主窗口叫到前台（登录自启的 --tray 副本静默退出）
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if args.iter().any(|a| a == "--tray") { return; }
            tray::show_main(app);
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            list_programs, app_state, scan_residuals, scan_residuals_detached, run_uninstall,
            assess_migration, normalize_migration_target, run_migration, migration_progress, migration_default_root, pick_migration_folder, pick_installer_file, check_sources, discover_sources,
            add_source, update_source_repo, remove_source, capture_preview, load_trace, list_traces, list_github_sources, list_history,
            discovery_feed, discovery_refresh, discovery_detail, discovery_add_source,
            verify_repo, import_repo, prune_repo, clear_repo, capture_install, scan_drivers, create_restore_point, list_history_detailed, cleanup_residuals, cleanup_residuals_detached, download_update, download_progress, run_upgrade, rollback_operation, list_web_sources, add_web_source, update_web_source, bind_web_source_program, remove_web_source, check_web_sources, download_web_update, install_web_update,
            index_repo, get_settings, save_settings, set_general_setting, github_token_status, set_github_token, clear_github_token, repo_dir_info, move_repo_dir, reset_repo_dir, restart_as_admin, app_info,
            is_admin, win_minimize, win_maximize, win_close, win_is_maximized, open_project_link, open_system_page, startup_enabled, set_startup_enabled, repair_install_registration, capture_status, cancel_capture, driver_packages, install_driver_package, uninstall_driver_package,
            close_behavior, set_close_behavior, data_dir_info, move_data_dir, reset_data_dir,
            log_frontend, diagnostics_info, open_diagnostics_dir, clear_diagnostics,
            updater::get_update_state, updater::check_for_update, updater::install_update, updater::set_update_preferences,
            notify_get_payload, notify_ready, notify_close, notify_open_updates, notify_updates_if_needed,
            list_winget_sources, add_winget_source, update_winget_source, remove_winget_source, check_winget_sources, upgrade_winget_source, winget_upgrade_plan, auto_bind_winget_sources,
            list_chocolatey_sources, add_chocolatey_source, update_chocolatey_source, remove_chocolatey_source, check_chocolatey_sources, upgrade_chocolatey_source, auto_bind_chocolatey_sources,
            list_scoop_sources, add_scoop_source, update_scoop_source, remove_scoop_source, check_scoop_sources, upgrade_scoop_source, auto_bind_scoop_sources, open_external_url,
            start_update_batch, cancel_update_batch, list_tasks, clear_finished_tasks
        ])
        .setup(|app| {
            use tauri::Manager;
            app.manage(updater::UpdateRuntime::new(&app.package_info().version.to_string()));
            notify::set_app(app.handle());
            let boot_handle = app.handle().clone();
            // 串行执行三个包管理器的首次自动绑定，避免并发读写数据库互相覆盖
            std::thread::spawn(move || {
                if !store::load().settings.winget_autobind_done && stackcore::winget::available() {
                    match auto_bind_winget_now() {
                        Ok(v) => {
                            let added = v.get("added").and_then(|x| x.as_u64()).unwrap_or(0);
                            let matched = v.get("matched").and_then(|x| x.as_u64()).unwrap_or(0);
                            stackcore::diagnostics::info("winget", &format!("已用当前已安装程序自动绑定 Winget 源：新增 {} 个（匹配 {} 个，共识别 {} 行）", added, matched, v.get("total").and_then(|x| x.as_u64()).unwrap_or(0)));
                            if added > 0 { let _ = notify::check_and_notify(&boot_handle, false); }
                        }
                        Err(e) => stackcore::diagnostics::warn("winget", &format!("启动自动绑定失败：{e}")),
                    }
                }
                if !store::load().settings.chocolatey_autobind_done {
                    match auto_bind_chocolatey_now() {
                        Ok(v) => {
                            let added = v.get("added").and_then(|x| x.as_u64()).unwrap_or(0);
                            stackcore::diagnostics::info("chocolatey", &format!("已自动匹配 Chocolatey 源：新增 {} 个（来源：{}）", added, v.get("source").and_then(|x| x.as_str()).unwrap_or("api")));
                            if added > 0 { let _ = notify::check_and_notify(&boot_handle, false); }
                        }
                        Err(e) => stackcore::diagnostics::warn("chocolatey", &format!("启动自动匹配失败：{e}")),
                    }
                }
                if !store::load().settings.scoop_autobind_done {
                    match auto_bind_scoop_now() {
                        Ok(v) => {
                            let added = v.get("added").and_then(|x| x.as_u64()).unwrap_or(0);
                            stackcore::diagnostics::info("scoop", &format!("已自动匹配 Scoop 源：新增 {} 个（来源：{}）", added, v.get("source").and_then(|x| x.as_str()).unwrap_or("manifest")));
                            if added > 0 { let _ = notify::check_and_notify(&boot_handle, false); }
                        }
                        Err(e) => stackcore::diagnostics::warn("scoop", &format!("启动自动匹配失败：{e}")),
                    }
                }
            });
            let start_hidden = std::env::args().any(|a| a == "--tray");
            migrate_legacy_startup_if_needed();
            stackcore::diagnostics::info("app", &format!("StackDeck {} 启动{} · 日志目录 {}", app.package_info().version, if start_hidden { "（登录自启，驻留托盘）" } else { "" }, stackcore::diagnostics::log_dir().to_string_lossy()));
            let resume_handle = app.handle().clone();
            std::thread::spawn(move || {
                let days = store::load().settings.quarantine_days; let _ = stackcore::features::purge_expired_quarantine(days);
                if let Ok(Some(rec)) = stackcore::features::resume_pending_capture() {
                    let _ = resume_handle.emit("capture-progress", json!({"phase": "resumed", "progress": 100, "message": "已续接上次未完成的安装捕获", "trace_id": rec.get("id")}));
                }
            });
            let source_handle = app.handle().clone();
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(30));
                    let checked = stackcore::features::auto_check_due_sources();
                    if checked > 0 { let _ = source_handle.emit("sources-updated", json!({"checked": checked})); }
                    // 每 30 秒检查一次是否有待更新软件；同一批更新只提醒一次
                    let _ = notify::check_and_notify(&source_handle, false);
                }
            });
            updater::start_background(app.handle().clone());
            // 数据目录默认在安装目录下的 data，启动时就把它建好
            let _ = stackcore::paths::ensure();
            // 托盘先建起来，这样窗口隐藏后还有入口
            if let Err(e) = tray::build(app.handle()) {
                eprintln!("tray build failed: {e}");
            }
            // 窗口建好时先不显示，等页面首帧出来再亮，避免白屏闪一下
            if let Some(w) = app.get_webview_window("main") {
                if !start_hidden { let _ = w.show(); let _ = w.set_focus(); }
            }
            Ok(())
        })
        // 点窗口的关闭：按设置「退回托盘」就藏起来，不真关
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                if window.label() == "main" && close_to_tray(app) {
                    api.prevent_close();
                    let _ = window.hide();
                    let _ = app.emit("stackdeck:hidden-to-tray", ());
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running StackDeck");
}
