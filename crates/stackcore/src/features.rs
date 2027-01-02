//! 面向正式界面的真实功能：仓库校验、安装捕获、驱动读取、还原点。
use crate::{inventory, paths, store, trace, util};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;

fn ps_json(script: &str) -> Result<Value, String> {
    let out = util::quiet_powershell(script).output().map_err(|e| {
        let msg = format!("系统查询启动失败：{e}");
        crate::diagnostics::warn("powershell", &msg);
        msg
    })?;
    if !out.status.success() {
        let msg: String = String::from_utf8_lossy(&out.stderr).trim().chars().take(500).collect();
        crate::diagnostics::warn("powershell", &format!("系统查询命令失败（退出码 {:?}）：{}", out.status.code(), msg));
        return Err(msg);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let text = text.trim().trim_start_matches('\u{feff}');
    if text.is_empty() { return Ok(Value::Null); }
    serde_json::from_str(text).map_err(|e| {
        let msg = format!("系统查询返回无法解析：{e}");
        crate::diagnostics::warn("powershell", &format!("{msg}：{}", text.chars().take(300).collect::<String>()));
        msg
    })
}

/// 只读取系统真实登记的 PnP 驱动、签名状态和未正常工作的设备。
const DRIVER_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(60);
static DRIVER_SCAN_CACHE: std::sync::OnceLock<std::sync::Mutex<Option<(std::time::Instant, Value)>>> = std::sync::OnceLock::new();
static DRIVER_PKG_CACHE: std::sync::OnceLock<std::sync::Mutex<Option<(std::time::Instant, Value)>>> = std::sync::OnceLock::new();
static DOWNLOAD_PROGRESS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Value>>> = std::sync::OnceLock::new();

fn progress_map() -> &'static std::sync::Mutex<std::collections::HashMap<String, Value>> {
    DOWNLOAD_PROGRESS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

#[optimize(speed)]
pub fn set_download_progress(id: &str, phase: &str, downloaded: u64, total: Option<u64>, active: bool) {
    let percent = total.filter(|t| *t > 0).map(|t| (((downloaded.min(t) as f64) / (t as f64)) * 100.0).round().clamp(0.0, 100.0) as u8);
    if let Ok(mut g) = progress_map().lock() {
        g.insert(id.to_string(), json!({"ok": true, "id": id, "active": active, "phase": phase, "downloaded": downloaded, "total": total, "percent": percent}));
    }
}

/// 前端下载进度轮询：返回当前资产已下载字节、总字节（Content-Length 未知时为 null）与百分比。
#[optimize(speed)]
pub fn download_progress(id: &str) -> Value {
    if let Ok(g) = progress_map().lock() {
        if let Some(v) = g.get(id) { return v.clone(); }
    }
    json!({"ok": true, "id": id, "active": false, "phase": "idle"})
}

/// 驱动安装、卸载或用户手动重新扫描后使缓存失效。
pub fn invalidate_driver_caches() { if let Some(l) = DRIVER_SCAN_CACHE.get() { if let Ok(mut g) = l.lock() { *g = None; } } if let Some(l) = DRIVER_PKG_CACHE.get() { if let Ok(mut g) = l.lock() { *g = None; } } }

pub fn scan_drivers() -> Result<Value, String> { scan_drivers_force(false) }

/// 驱动扫描耗时较长（约 240 次验签）：默认复用 60 秒内的真实结果；force=true 时强制重新读取。
pub fn scan_drivers_force(force: bool) -> Result<Value, String> {
    let lock = DRIVER_SCAN_CACHE.get_or_init(|| std::sync::Mutex::new(None));
    { let g = lock.lock().map_err(|_| "驱动缓存锁失效".to_string())?; if !force { if let Some((at, ref v)) = *g { if at.elapsed() < DRIVER_CACHE_TTL { return Ok(v.clone()); } } } }
    let script = r#"$ErrorActionPreference='Stop'
$drivers = @(Get-CimInstance Win32_PnPSignedDriver | Where-Object { $_.DeviceName } | ForEach-Object {
  [pscustomobject]@{ name=[string]$_.DeviceName; version=[string]$_.DriverVersion; provider=[string]$_.DriverProviderName; date=[string]$_.DriverDate; class=[string]$_.DeviceClass; inf=[string]$_.InfName }
})
$problems = @(Get-PnpDevice -PresentOnly | Where-Object { $_.Status -ne 'OK' -and $_.Status -ne 'Unknown' } | ForEach-Object { [pscustomobject]@{ name=[string]$_.FriendlyName; status=[string]$_.Status; class=[string]$_.Class; instance=[string]$_.InstanceId } })
[pscustomobject]@{ drivers=$drivers; problems=$problems } | ConvertTo-Json -Depth 5 -Compress"#;
    let mut fresh = ps_json(script)?;
    // 驱动 .sys 的 Authenticode 状态由 Rust 原生 WinVerifyTrust 计算，不再依赖 PowerShell Security 模块。
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    if let Some(drivers) = fresh.get_mut("drivers").and_then(Value::as_array_mut) {
        let mut cache: std::collections::HashMap<String, (bool, String)> = std::collections::HashMap::new();
        for d in drivers.iter_mut() {
            let inf = d.get("inf").and_then(Value::as_str).unwrap_or("").to_string();
            let stem = inf.strip_suffix(".inf").or_else(|| inf.strip_suffix(".INF")).unwrap_or(&inf).to_string();
            let sys_path = Path::new(&system_root).join("System32").join("drivers").join(format!("{stem}.sys"));
            let key = sys_path.to_string_lossy().to_lowercase();
            let entry = cache.entry(key).or_insert_with(|| {
                let (signed, status, detail) = authenticode(&sys_path);
                (signed, if signed { detail } else { format!("{status}：{detail}") })
            }).clone();
            if let Some(o) = d.as_object_mut() {
                o.insert("signed".into(), json!(entry.0));
                o.insert("signer".into(), json!(entry.1));
            }
        }
    }
    if let Some(o) = fresh.as_object_mut() { o.insert("scanned_at".into(), json!(util::now_unix())); }
    let mut g = lock.lock().map_err(|_| "驱动缓存锁失效".to_string())?; *g = Some((std::time::Instant::now(), fresh.clone())); Ok(fresh)
}

/// 创建系统还原点。使用 Windows 原生 SRSetRestorePointW，不依赖 PowerShell 或系统还原模块。
#[cfg(windows)]
pub fn restore_point(description: &str) -> Result<String, String> {
    use windows_sys::Win32::System::Restore::{SRSetRestorePointW, BEGIN_SYSTEM_CHANGE, END_SYSTEM_CHANGE, MODIFY_SETTINGS, RESTOREPOINTINFOW, STATEMGRSTATUS};
    let desc = if description.trim().is_empty() { "StackDeck" } else { description.trim() };
    let mut info: RESTOREPOINTINFOW = unsafe { std::mem::zeroed() };
    info.dwEventType = BEGIN_SYSTEM_CHANGE;
    info.dwRestorePtType = MODIFY_SETTINGS;
    let units: Vec<u16> = desc.encode_utf16().take(255).collect();
    let desc_ptr = unsafe { (std::ptr::addr_of_mut!(info) as *mut u8).add(std::mem::offset_of!(RESTOREPOINTINFOW, szDescription)) as *mut u16 };
    for (i, unit) in units.iter().enumerate() { unsafe { desc_ptr.add(i).write(*unit); } }
    let mut status: STATEMGRSTATUS = unsafe { std::mem::zeroed() };
    let ok = unsafe { SRSetRestorePointW(&info, &mut status) };
    if ok == 0 {
        let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        let msg = format!("系统还原点创建失败（错误码 {code} / 0x{:08X}）。可能系统保护未开启或权限不足。", status.nStatus as u32);
        crate::diagnostics::warn("restore-point", &msg);
        return Err(msg);
    }
    let seq = status.llSequenceNumber;
    info.dwEventType = END_SYSTEM_CHANGE;
    info.llSequenceNumber = seq;
    let mut end_status: STATEMGRSTATUS = unsafe { std::mem::zeroed() };
    let ok_end = unsafe { SRSetRestorePointW(&info, &mut end_status) };
    if ok_end == 0 {
        let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        let msg = format!("系统还原点创建结束阶段失败（错误码 {code}）");
        crate::diagnostics::warn("restore-point", &msg);
        return Err(msg);
    }
    crate::diagnostics::info("restore-point", &format!("已创建系统还原点：{desc}"));
    Ok("系统已创建还原点".into())
}

/// 创建系统还原点（非 Windows 占位）。
#[cfg(not(windows))]
pub fn restore_point(_description: &str) -> Result<String, String> { Err("系统还原点仅支持 Windows".into()) }

#[cfg(windows)]
pub fn authenticode(path: &Path) -> (bool, String, String) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Security::WinTrust::{
        WinVerifyTrust, WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0,
        WINTRUST_FILE_INFO, WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE,
        WTD_REVOCATION_CHECK_NONE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE,
        WTD_STATEACTION_VERIFY, WTD_UI_NONE,
    };
    if !path.is_file() { return (false, "MissingFile".into(), "找不到安装包文件。".into()); }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: wide.as_ptr(),
        hFile: std::ptr::null_mut(),
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut data: WINTRUST_DATA = unsafe { std::mem::zeroed() };
    data.cbStruct = std::mem::size_of::<WINTRUST_DATA>() as u32;
    data.dwUIChoice = WTD_UI_NONE;
    data.fdwRevocationChecks = WTD_REVOKE_NONE;
    data.dwUnionChoice = WTD_CHOICE_FILE;
    data.Anonymous = WINTRUST_DATA_0 { pFile: &mut file_info };
    data.dwStateAction = WTD_STATEACTION_VERIFY;
    data.dwProvFlags = WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE;
    data.dwUIContext = 0;
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let code = unsafe { WinVerifyTrust(std::ptr::null_mut(), &mut action, &mut data as *mut WINTRUST_DATA as *mut core::ffi::c_void) };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    let _ = unsafe { WinVerifyTrust(std::ptr::null_mut(), &mut action, &mut data as *mut WINTRUST_DATA as *mut core::ffi::c_void) };
    if code == 0 { return (true, "Valid".into(), "数字签名有效。".into()); }
    let (status, detail) = trust_error(code);
    (false, status.into(), detail)
}

#[cfg(windows)]
fn trust_error(code: i32) -> (&'static str, String) {
    let raw = code as u32;
    let (label, message) = match raw {
        0x800B0100 => ("NotSigned", "文件没有数字签名。"),
        0x80096010 => ("HashMismatch", "签名与文件内容不匹配，文件可能被修改。"),
        0x800B0109 => ("UntrustedRoot", "签名证书链不受信任。"),
        0x800B010A => ("UntrustedChain", "无法建立签名证书链。"),
        0x800B0101 => ("Expired", "签名证书已过期。"),
        0x800B010C => ("Revoked", "签名证书已吊销。"),
        0x800B0111 => ("Distrusted", "签名证书被系统明确不信任。"),
        0x800B0004 => ("NotTrusted", "签名主体不受信任。"),
        _ => return ("UnknownError", format!("Windows 无法验证数字签名（0x{:08X}）。", raw)),
    };
    (label, message.into())
}

#[cfg(not(windows))]
pub fn authenticode(_path: &Path) -> (bool, String, String) { (false, "Unsupported".into(), "Authenticode 仅支持 Windows。".into()) }

pub fn verify_repo() -> Result<Vec<Value>, String> {
    let items = store::refresh_repo_index();
    let dir = store::repo_path();
    Ok(items.into_iter().map(|it| {
        let (signed, status, detail) = authenticode(&dir.join(&it.file));
        json!({"id":it.id,"file":it.file,"program":it.program,"version":it.version,"size":it.size,"sha256":it.sha256,"signed":signed,"signature_status":status,"signature_detail":detail,"source":it.source})
    }).collect())
}

pub fn import_repo(src: &str) -> Result<Value, String> {
    let p = Path::new(src.trim().trim_matches('"'));
    if !p.is_file() { return Err("找不到要导入的安装包文件。".into()); }
    let item = store::copy_into_repo(p)?;
    let (signed, status, detail) = authenticode(&store::repo_path().join(&item.file));
    let mut db = store::load();
    let now = util::now_unix();
    store::add_history(&mut db, store::HistoryEntry {
        id: format!("h-{now}-repo"), created: now, title: format!("导入安装包 {}", item.file), action: "repo_import".into(), program: item.program.clone(), result: "ok".into(), detail: format!("{} · SHA-256 {} · 签名 {}", util::human_size(item.size), item.sha256, status), undo: None, rollback_state: "none".into(),
    });
    let _ = store::save(&db);
    Ok(json!({"ok":true,"item":item,"signed":signed,"signature_status":status,"signature_detail":detail}))
}

/// 按程序分组保留最新的 keep 个版本；正在安装的版本以及可用的当前版本永不自动删除。
pub fn prune_repo(keep: usize) -> Result<Value, String> {
    if keep == 0 { return Err("至少保留一个版本。".into()); }
    let dir = store::repo_path();
    let installed = inventory::list_programs().unwrap_or_default();
    let protected: std::collections::HashSet<(String, String)> = installed.iter().map(|p| (p.name.to_lowercase(), p.version.to_lowercase())).collect();
    let mut items: Vec<_> = store::index_repo().into_iter().map(|it| {
        let modified = std::fs::metadata(dir.join(&it.file)).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
        (it, modified)
    }).collect();
    items.sort_by(|a, b| b.1.cmp(&a.1));
    let mut kept: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut removed = Vec::new();
    let mut retained = Vec::new();
    for (it, _) in items {
        let key = it.program.to_lowercase();
        let n = kept.entry(key).or_insert(0);
        let is_current = protected.contains(&(it.program.to_lowercase(), it.version.to_lowercase()));
        if *n < keep || is_current {
            *n += 1; retained.push(it.file);
        } else if std::fs::remove_file(dir.join(&it.file)).is_ok() {
            removed.push(it.file);
        }
    }
    if !removed.is_empty() {
        let mut db = store::load(); let now = util::now_unix();
        store::add_history(&mut db, store::HistoryEntry { id: format!("h-{now}-prune"), created: now, title: "清理安装包仓库".into(), action: "repo_prune".into(), program: "本地仓库".into(), result: "ok".into(), detail: format!("保留 {} 个文件，移出 {} 个旧版本", retained.len(), removed.len()), undo: None, rollback_state: "none".into() });
        let _ = store::save(&db);
    }
    Ok(json!({"ok":true,"removed":removed,"retained":retained}))
}

/// 一键清理仓库里的全部安装包（只删除索引识别到的安装包文件，保留其它文件；同时把更新源里的“安装包已就绪”状态复位）。
pub fn clear_repo() -> Result<Value, String> {
    let dir = store::repo_path();
    let items = store::index_repo();
    let mut removed: Vec<String> = Vec::new();
    let mut failed: Vec<String> = Vec::new();
    let mut freed: u64 = 0;
    for it in &items {
        let path = dir.join(&it.file);
        match std::fs::remove_file(&path) {
            Ok(()) => { removed.push(it.file.clone()); freed = freed.saturating_add(it.size); }
            Err(e) => { if path.exists() { failed.push(format!("{}：{}", it.file, e)); } }
        }
    }
    let mut db = store::load();
    let mut reset = 0usize;
    for s in db.sources.iter_mut() {
        if s.download_ready { s.download_ready = false; reset += 1; }
    }
    for w in db.web_sources.iter_mut() {
        if w.download_ready { w.download_ready = false; reset += 1; }
    }
    if !removed.is_empty() {
        let now = util::now_unix();
        store::add_history(&mut db, store::HistoryEntry {
            id: format!("h-{now}-repo-clear"), created: now, title: "清理全部安装包".into(), action: "repo_clear".into(), program: "本地仓库".into(),
            result: if failed.is_empty() { "ok".into() } else { "warn".into() },
            detail: format!("清理安装包 {} 个，释放 {}；更新源就绪状态复位 {} 项{}", removed.len(), util::human_size(freed), reset, if failed.is_empty() { String::new() } else { format!("；失败：{}", failed.join("；")) }),
            undo: None, rollback_state: "none".into(),
        });
    }
    store::save(&db)?;
    Ok(json!({"ok": failed.is_empty(), "removed": removed, "freed": freed, "reset": reset, "failed": failed, "error": if failed.is_empty() { Value::Null } else { json!(failed.join("；")) }}))
}

fn trace_events_json(events: &[trace::Event]) -> Vec<Value> {
    events.iter().map(|e| serde_json::to_value(e).unwrap_or(Value::Null)).collect()
}

/// 路线 A：真实拍下安装前快照 → 运行用户选择的安装器并等待 → 安装后快照 → 差分 → 保存追踪。
pub fn capture_install(installer: &str) -> Result<Value, String> {
    let path = PathBuf::from(installer.trim().trim_matches('"'));
    if !path.is_file() { return Err("找不到安装程序文件。".into()); }
    let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
    if !matches!(ext.as_str(), "exe" | "msi" | "msix") { return Err("安装捕获只支持 exe、msi 或 msix 安装包；zip 请解压后选择其中的安装器。".into()); }
    let started = util::now_unix();
    let before = crate::snapshot::capture(7);
    let mut cmd = if ext == "msi" {
        let mut c = util::quiet_command("msiexec"); c.arg("/i").arg(&path); c
    } else { util::quiet_command(&path) };
    let status = cmd.stdin(Stdio::null()).status().map_err(|e| format!("无法启动安装程序：{e}"))?;
    crate::inventory::invalidate_cache();
    let after = crate::snapshot::capture(7);
    let events = trace::diff(&before, &after);
    let meta = std::fs::metadata(&path).ok();
    let (signed, _sig, signer) = authenticode(&path);
    let now = util::now_unix();
    let id = format!("tr-{now}");
    let rec = trace::TraceRecord {
        id: id.clone(), created: now, duration_ms: now.saturating_sub(started) * 1000,
        installer: path.to_string_lossy().to_string(), installer_sha256: util::sha256_file(&path).unwrap_or_default(), installer_size: meta.map(|m| m.len()).unwrap_or(0),
        publisher: if signed { signer } else { String::new() }, version: String::new(), events: events.clone(), net_bytes: trace::net_bytes(&events),
        note: if status.success() { "安装程序正常退出".into() } else { format!("安装程序退出码：{:?}", status.code()) },
    };
    trace::save(&rec)?;
    let mut db = store::load();
    db.captures.push(store::CaptureEntry { id: id.clone(), created: now, installer: rec.installer.clone(), program: path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), event_count: events.len(), net_bytes: rec.net_bytes, done: true });
    let ok = status.success();
    store::add_history(&mut db, store::HistoryEntry { id: format!("h-{now}-capture"), created: now, title: format!("捕获安装 {}", path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()), action: "capture".into(), program: rec.program().unwrap_or_default(), result: if ok { "ok".into() } else { "warn".into() }, detail: format!("{} 条变化 · {} · {}", events.len(), util::human_size(rec.net_bytes.max(0) as u64), rec.note), undo: None, rollback_state: "none".into() });
    let _ = store::save(&db);
    let mut val = serde_json::to_value(&rec).unwrap_or(Value::Null);
    val["ok"] = json!(ok);
    val["events"] = json!(trace_events_json(&events));
    Ok(val)
}

trait TraceProgram { fn program(&self) -> Option<String>; }
impl TraceProgram for trace::TraceRecord { fn program(&self) -> Option<String> { Path::new(&self.installer).file_stem().map(|s| s.to_string_lossy().to_string()) } }

pub fn history_list() -> Vec<Value> {
    let traces = trace::list();
    let db = store::load();
    let trace_values: Vec<Value> = db.history.iter().map(|h| {
        let related = if h.action == "capture" { traces.iter().find(|t| t.created == h.created).map(|t| t.id.clone()) } else { None };
        let mut v = serde_json::to_value(h).unwrap_or(Value::Null);
        v["trace_id"] = json!(related);
        v
    }).collect();
    trace_values
}

pub fn repo_dir() -> PathBuf { paths::repo_dir() }

/// 仓库总大小超过上限时，从最旧的安装包开始移出；保留至少最新的一个文件，以及更新源已指向的待安装资产。
pub fn enforce_repo_cap(max_mb: u64) -> Value {
    let dir = store::repo_path(); let cap = max_mb.saturating_mul(1024 * 1024); if max_mb == 0 || !dir.is_dir() { return json!({"removed":[],"freed":0}); }
    let mut files: Vec<(std::time::SystemTime, PathBuf, u64)> = std::fs::read_dir(&dir).ok().into_iter().flatten().flatten().filter_map(|e| { let p = e.path(); let m = e.metadata().ok()?; if m.is_file() { Some((m.modified().unwrap_or(std::time::UNIX_EPOCH), p, m.len())) } else { None } }).collect();
    let total: u64 = files.iter().map(|x| x.2).sum(); if total <= cap { return json!({"removed":[],"freed":0}); }
    files.sort_by_key(|x| x.0); let newest = files.last().map(|x| x.1.clone());
    let protected: std::collections::HashSet<String> = store::load().sources.iter().filter(|s| s.download_ready).filter_map(|s| s.asset.rsplit('/').next().map(|x| x.to_string())).collect();
    let mut freed = 0u64; let mut removed = Vec::new();
    for (_, p, size) in files { if total.saturating_sub(freed) <= cap || Some(&p) == newest.as_ref() { break; } let Some(name) = p.file_name().map(|x| x.to_string_lossy().to_string()) else { continue; }; if protected.contains(&name) { continue; } if std::fs::remove_file(&p).is_ok() { freed += size; removed.push(name); } }
    json!({"removed":removed,"freed":freed})
}


fn github_token_path() -> PathBuf { crate::paths::data_dir().join("github.token") }

#[cfg(windows)]
fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN};
    let input = CRYPT_INTEGER_BLOB { cbData: plain.len() as u32, pbData: plain.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    let ok = unsafe { CryptProtectData(&input, std::ptr::null(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output) };
    if ok == 0 { return Err(format!("Windows DPAPI 加密失败（错误码 {}）", std::io::Error::last_os_error().raw_os_error().unwrap_or(0))); }
    let bytes = if output.pbData.is_null() { Vec::new() } else { unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() } };
    if !output.pbData.is_null() { unsafe { LocalFree(output.pbData as _); } }
    if bytes.is_empty() { return Err("Windows DPAPI 加密没有返回内容".into()); }
    Ok(bytes)
}

#[cfg(windows)]
fn dpapi_unprotect(cipher: &[u8]) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptUnprotectData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN};
    let input = CRYPT_INTEGER_BLOB { cbData: cipher.len() as u32, pbData: cipher.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    let ok = unsafe { CryptUnprotectData(&input, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut output) };
    if ok == 0 { return Err(format!("Windows DPAPI 解密失败（错误码 {}）", std::io::Error::last_os_error().raw_os_error().unwrap_or(0))); }
    let bytes = if output.pbData.is_null() { Vec::new() } else { unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() } };
    if !output.pbData.is_null() { unsafe { LocalFree(output.pbData as _); } }
    Ok(bytes)
}

#[cfg(not(windows))]
fn dpapi_protect(_plain: &[u8]) -> Result<Vec<u8>, String> { Err("Windows DPAPI 仅支持 Windows".into()) }
#[cfg(not(windows))]
fn dpapi_unprotect(_cipher: &[u8]) -> Result<Vec<u8>, String> { Err("Windows DPAPI 仅支持 Windows".into()) }

fn decode_hex_bytes(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() % 2 != 0 { return None; }
    fn nibble(b: u8) -> Option<u8> { match b { b'0'..=b'9' => Some(b - b'0'), b'a'..=b'f' => Some(b - b'a' + 10), b'A'..=b'F' => Some(b - b'A' + 10), _ => None } }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) { out.push((nibble(pair[0])? << 4) | nibble(pair[1])?); }
    Some(out)
}

/// 兼容旧版 PowerShell 写出的十六进制 DPAPI 文件；新版直接保存原始 DPAPI 二进制。
fn token_blob_from_file(raw: &[u8]) -> Vec<u8> {
    if let Ok(text) = std::str::from_utf8(raw) {
        let trimmed = text.trim();
        if trimmed.len() >= 32 && trimmed.len() % 2 == 0 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
            if let Some(decoded) = decode_hex_bytes(trimmed) { return decoded; }
        }
    }
    raw.to_vec()
}

/// 用 Windows DPAPI（当前用户）直接加密保存 GitHub 令牌，不依赖 PowerShell 模块。明文不写入数据库。
pub fn save_github_token(token: &str) -> Result<(), String> {
    let t = token.trim();
    if t.len() < 20 || t.len() > 512 || t.chars().any(|c| c.is_whitespace() || c.is_control()) || !(t.starts_with("ghp_") || t.starts_with("github_pat_") || t.starts_with("gho_") || t.starts_with("ghu_")) {
        let msg = "令牌格式不对：应为 GitHub 个人访问令牌（ghp_ 或 github_pat_ 开头，无空白）。";
        crate::diagnostics::warn("github-token", msg);
        return Err(msg.into());
    }
    let result = (|| -> Result<(), String> {
        crate::paths::ensure().map_err(|e| format!("无法创建数据目录：{e}"))?;
        let encrypted = dpapi_protect(t.as_bytes())?;
        std::fs::write(github_token_path(), &encrypted).map_err(|e| format!("写入凭据文件失败：{e}"))?;
        let mut db = store::load(); db.settings.github_token_set = true; store::save(&db)?; Ok(())
    })();
    match &result {
        Ok(()) => crate::diagnostics::info("github-token", "GitHub 令牌已用 Windows DPAPI 加密保存"),
        Err(e) => crate::diagnostics::error("github-token", &format!("保存 GitHub 令牌失败：{e}")),
    }
    result
}

/// 读取并解密当前用户保存的令牌；未保存或解密失败时返回 None（不阻断公开仓库访问）。
pub fn stored_github_token() -> Option<String> {
    let raw = std::fs::read(github_token_path()).ok()?;
    let blob = token_blob_from_file(&raw);
    let plain = match dpapi_unprotect(&blob) {
        Ok(v) => v,
        Err(e) => { crate::diagnostics::warn("github-token", &format!("读取已保存的 GitHub 令牌失败：{e}")); return None; }
    };
    let t = String::from_utf8(plain).ok()?.trim().to_string();
    if t.is_empty() { None } else { Some(t) }
}

pub fn github_token_status() -> Value { let set = stored_github_token().is_some(); let mut db = store::load(); if db.settings.github_token_set != set { db.settings.github_token_set = set; let _ = store::save(&db); } json!({"ok":true,"set":set}) }

pub fn clear_github_token() -> Result<Value, String> { let p = github_token_path(); if p.exists() { std::fs::remove_file(&p).map_err(|e| e.to_string())?; } let mut db = store::load(); db.settings.github_token_set = false; store::save(&db)?; Ok(json!({"ok":true,"set":false})) }


/// 按内置官方映射自动登记高置信更新源；已在清单里的仓库不重复添加。返回新登记的仓库列表。
pub fn auto_discover_sources() -> Vec<String> {
    let mut db = store::load(); let mut added = Vec::new();
    if let Ok(list) = inventory::list_programs() {
        for p in list.iter() {
            if store::is_self_text(&p.name) || store::is_self_text(&p.publisher) || p.repo.as_deref().map(store::is_self_text).unwrap_or(false) { continue; }
            let Some(repo) = crate::updates::lookup_known(&p.name) else { continue; };
            if store::is_self_text(&repo) { continue; }
            if db.sources.iter().any(|s| s.repo.eq_ignore_ascii_case(&repo)) { continue; }
            db.sources.push(store::GithubSource { id: format!("src-{}", util::slug(&repo)), repo: repo.clone(), program: p.name.clone(), local_version: p.version.clone(), latest_version: String::new(), asset: String::new(), asset_url: String::new(), asset_sha256: String::new(), release_notes: String::new(), release_date: String::new(), prerelease: false, status: "ok".into(), confidence: "high".into(), reason: "自动发现：内置官方仓库映射".into(), checked_at: 0, download_ready: false });
            added.push(repo);
        }
    }
    if !added.is_empty() { let _ = store::save(&db); }
    added
}

/// 后台周期核对到期源。每核对完一个就保存，避免网络中断丢掉已完成结果。返回本轮核对数量。
pub fn auto_check_due_sources() -> usize {
    // 先用本机 winget list 刷新 winget 源里的本地版本（不访问网络），
    // 让升级成功后残留的旧本地版本及时更新，避免下次一键更新再报“没有可用升级”。
    if crate::winget::available() {
        let installed = crate::winget::list_installed().unwrap_or_default();
        if !installed.is_empty() {
            let mut fresh = store::load();
            let mut changed = false;
            for w in fresh.winget_sources.iter_mut() {
                if let Some(row) = crate::winget::best_row(&installed, &w.package_id) {
                    if !row.version.trim().is_empty() && row.version != w.local_version { w.local_version = row.version.clone(); changed = true; }
                    if !row.name.trim().is_empty() && row.name != w.program { w.program = row.name.clone(); changed = true; }
                }
            }
            if changed { let _ = store::save(&fresh); }
        }
    }
    let db = store::load(); let interval = db.settings.check_interval_hours.max(1) as u64 * 3600; let now = util::now_unix();
    let due: Vec<store::GithubSource> = db.sources.iter().filter(|s| s.checked_at == 0 || now.saturating_sub(s.checked_at) >= interval).cloned().collect();
    let mut n = 0; let token = stored_github_token();
    for s in due {
        let checked = crate::updates::check_source(&s, token.as_deref());
        let mut fresh = store::load(); if let Some(slot) = fresh.sources.iter_mut().find(|x| x.id == s.id) { *slot = checked; } let _ = store::save(&fresh); n += 1;
    }
    n
}


/// 删除超过保留期限的隔离目录。返回实际删除的目录数和释放字节。
pub fn purge_expired_quarantine(days: u32) -> Result<Value, String> {
    let root = crate::paths::quarantine_dir(); if !root.is_dir() { return Ok(json!({"removed":0,"freed":0})); }
    let cutoff = std::time::SystemTime::now() - std::time::Duration::from_secs(days.max(1) as u64 * 86400);
    let mut removed = 0usize; let mut freed = 0u64; let mut skipped = Vec::new();
    for entry in std::fs::read_dir(&root).map_err(|e| e.to_string())?.flatten() {
        let p = entry.path(); if !p.is_dir() { continue; }
        let modified = entry.metadata().and_then(|m| m.modified()).unwrap_or(std::time::SystemTime::now());
        if modified < cutoff { let size = util::dir_size(&p); match std::fs::remove_dir_all(&p) { Ok(()) => { removed += 1; freed += size; }, Err(e) => skipped.push(format!("{}：{e}", p.display())) } }
    }
    Ok(json!({"removed":removed,"freed":freed,"skipped":skipped}))
}


fn run_pnputil(args: &[&str]) -> Result<String, String> {
    let mut cmd = crate::util::quiet_command("pnputil"); cmd.args(args);
    let out = cmd.output().map_err(|e| { let msg = format!("无法调用 pnputil：{e}"); crate::diagnostics::warn("pnputil", &msg); msg })?;
    let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)).trim().to_string();
    if out.status.success() { Ok(text) } else { let msg = format!("pnputil 退出码 {:?}：{}", out.status.code(), text.chars().take(800).collect::<String>()); crate::diagnostics::warn("pnputil", &msg); Err(msg) }
}

/// 读取系统登记的第三方驱动包（pnputil 的真实输出），以及固件设备清单。
pub fn driver_packages() -> Result<Value, String> { driver_packages_force(false) }

pub fn driver_packages_force(force: bool) -> Result<Value, String> {
    let lock = DRIVER_PKG_CACHE.get_or_init(|| std::sync::Mutex::new(None));
    { let g = lock.lock().map_err(|_| "驱动包缓存锁失效".to_string())?; if !force { if let Some((at, ref v)) = *g { if at.elapsed() < DRIVER_CACHE_TTL { return Ok(v.clone()); } } } }
    // 让 PowerShell 先按 UTF-8 解码 pnputil 的本地化输出；字段位置跨语言固定，避免依赖标签文字。
    let out = match crate::util::quiet_powershell("[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; pnputil.exe /enum-drivers").output() {
        Ok(o) => o,
        Err(e) => { let msg = format!("无法调用 pnputil：{e}"); crate::diagnostics::warn("driver-packages", &msg); return Err(msg); }
    };
    let raw = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)).trim().to_string();
    if !out.status.success() { let msg = format!("pnputil 退出码 {:?}：{}", out.status.code(), raw.chars().take(800).collect::<String>()); crate::diagnostics::warn("driver-packages", &msg); return Err(msg); }
    let mut packages = Vec::new();
    for block in raw.replace("\r\n", "\n").split("\n\n") {
        let mut map = std::collections::BTreeMap::new();
        for line in block.lines() { if let Some((k, v)) = line.split_once(':') { let k = k.trim().trim_start_matches('\u{feff}'); if !k.is_empty() && !v.trim().is_empty() { map.insert(k.to_string(), v.trim().to_string()); } } }
        let get = |names: &[&str]| names.iter().find_map(|n| map.get(*n).cloned()).unwrap_or_default();
        let published = get(&["Published Name", "发布名称"]);
        if published.starts_with("oem") && published.ends_with(".inf") {
            packages.push(json!({"published":published,"original":get(&["Original Name", "原始名称"]),"provider":get(&["Provider Name", "提供程序名称", "提供商名称"]),"class":get(&["Class Name", "类名称", "类"]),"guid":get(&["Class GUID", "类 GUID"]),"version":get(&["Driver Version", "驱动程序版本"]),"signer":get(&["Signer Name", "签名者名称"])}));
        }
    }
    // 没有固件类设备时 Get-PnpDevice 会抛 ObjectNotFound；该项是可选清单，允许为空，但其他错误仍记录。
    let script = r#"$ErrorActionPreference='Stop'; @(Get-PnpDevice -Class Firmware -PresentOnly -ErrorAction SilentlyContinue | ForEach-Object { [pscustomobject]@{name=[string]$_.FriendlyName; status=[string]$_.Status; instance=[string]$_.InstanceId} }) | ConvertTo-Json -Depth 3 -Compress"#;
    let firmware = ps_json(script).unwrap_or_else(|_| json!([]));
    let firmware = if firmware.is_array() { firmware } else if firmware.is_null() { json!([]) } else { json!([firmware]) };
    let fresh = json!({"packages":packages,"firmware":firmware,"raw":raw,"scanned_at":util::now_unix()}); let mut g = lock.lock().map_err(|_| "驱动包缓存锁失效".to_string())?; *g = Some((std::time::Instant::now(), fresh.clone())); Ok(fresh)
}

/// 用 pnputil 从本地 INF 安装或更新驱动。先创建还原点；输出原样回传，不把需要管理员的操作伪装成功。
pub fn install_driver_package(path: &str) -> Result<Value, String> {
    let p = Path::new(path.trim().trim_matches('"')); if !p.exists() { return Err("找不到驱动 INF 文件或目录。".into()); }
    let rp = restore_point("StackDeck 安装或更新驱动前备份"); if let Err(e) = rp { return Err(format!("未能创建还原点，未改动驱动：{e}")); }
    let out = run_pnputil(&["/add-driver", &p.to_string_lossy(), "/install"])?;
    invalidate_driver_caches();
    let mut db = store::load(); let now = util::now_unix(); let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    store::add_history(&mut db, store::HistoryEntry { id: format!("h-{now}-driver-install"), created: now, title: format!("安装或更新驱动 {}", name), action: "driver_install".into(), program: "Windows 驱动".into(), result: "ok".into(), detail: format!("还原点：{}；{}", rp.unwrap_or_default(), out), undo: None, rollback_state: "none".into() }); let _ = store::save(&db);
    Ok(json!({"ok":true,"output":out,"message":"pnputil 已完成驱动安装或更新；重启后生效的设备会由 Windows 提示"}))
}

/// 卸载一个 OEM 驱动包。只接受 oemNN.inf 形态，先创建还原点，再交给 pnputil 删除并卸载设备绑定。
pub fn uninstall_driver_package(published: &str) -> Result<Value, String> {
    let ok = published.starts_with("oem") && published.ends_with(".inf") && published[3..published.len()-4].chars().all(|c| c.is_ascii_digit()) && published.len() > 7;
    if !ok { return Err("只允许卸载形如 oem12.inf 的第三方驱动包；系统内置驱动不在管理范围。".into()); }
    let rp = restore_point("StackDeck 卸载驱动前备份"); if let Err(e) = rp { return Err(format!("未能创建还原点，未改动驱动：{e}")); }
    let out = run_pnputil(&["/delete-driver", published, "/uninstall", "/force"])?;
    invalidate_driver_caches();
    let mut db = store::load(); let now = util::now_unix();
    store::add_history(&mut db, store::HistoryEntry { id: format!("h-{now}-driver-remove"), created: now, title: format!("卸载驱动包 {}", published), action: "driver_uninstall".into(), program: "Windows 驱动".into(), result: "ok".into(), detail: format!("还原点：{}；{}", rp.unwrap_or_default(), out), undo: None, rollback_state: "none".into() }); let _ = store::save(&db);
    Ok(json!({"ok":true,"output":out,"message":"驱动包已从系统存储删除；使用它的设备可能提示重启"}))
}


/// 带真实阶段进度和取消的捕获。进度只在动作实际发生时推进；取消会终止由本程序启动的安装进程。
pub fn capture_install_events<F: Fn(&str, u32, &str) + Send>(installer: &str, cancel: &std::sync::atomic::AtomicBool, progress: F) -> Result<Value, String> {
    use std::sync::atomic::Ordering;
    let path = PathBuf::from(installer.trim().trim_matches('"'));
    if !path.is_file() { return Err("找不到安装程序文件。".into()); }
    let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
    if !matches!(ext.as_str(), "exe" | "msi" | "msix") { return Err("安装捕获只支持 exe、msi 或 msix 安装包。".into()); }
    if cancel.load(Ordering::SeqCst) { return Err("录制已取消。".into()); }
    progress("snapshot_before", 5, "正在拍安装前快照：文件、卸载登记、运行项与服务");
    let started = util::now_unix();
    let before = crate::snapshot::capture(7);
    if cancel.load(Ordering::SeqCst) { return Err("录制已取消，安装程序尚未运行。".into()); }
    // 给重启后续接留下安装前基准；正常完成时删除。
    crate::paths::ensure().map_err(|e| e.to_string())?;
    let pending_dir = crate::paths::data_dir().join("captures");
    std::fs::create_dir_all(&pending_dir).map_err(|e| e.to_string())?;
    std::fs::write(pending_dir.join("pending-before.json"), serde_json::to_string(&before).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::write(pending_dir.join("pending-meta.json"), serde_json::json!({"installer":path.to_string_lossy(),"started":started}).to_string()).map_err(|e| e.to_string())?;
    progress("running_installer", 20, "安装前快照完成，正在运行安装程序并等待退出");
    let mut cmd = if ext == "msi" { let mut c = util::quiet_command("msiexec"); c.arg("/i").arg(&path); c } else { util::quiet_command(&path) };
    let mut child = match cmd.stdin(Stdio::null()).spawn() { Ok(c) => c, Err(e) => { let _ = std::fs::remove_file(pending_dir.join("pending-before.json")); let _ = std::fs::remove_file(pending_dir.join("pending-meta.json")); return Err(format!("无法启动安装程序：{e}")); } };
    let status = loop {
        if cancel.load(Ordering::SeqCst) { let _ = child.kill(); let _ = child.wait(); let _ = std::fs::remove_file(pending_dir.join("pending-before.json")); let _ = std::fs::remove_file(pending_dir.join("pending-meta.json")); return Err("录制已取消；安装程序已终止，未写入追踪记录。".into()); }
        match child.try_wait() { Ok(Some(st)) => break st, Ok(None) => std::thread::sleep(std::time::Duration::from_millis(250)), Err(e) => { let _ = child.kill(); let _ = child.wait(); let _ = std::fs::remove_file(pending_dir.join("pending-before.json")); let _ = std::fs::remove_file(pending_dir.join("pending-meta.json")); return Err(format!("无法读取安装器状态：{e}")); } }
    };
    crate::inventory::invalidate_cache();
    progress("snapshot_after", 65, "安装程序已退出，正在拍安装后快照");
    let after = crate::snapshot::capture(7);
    if cancel.load(Ordering::SeqCst) { let _ = std::fs::remove_file(pending_dir.join("pending-before.json")); let _ = std::fs::remove_file(pending_dir.join("pending-meta.json")); return Err("录制已取消，未写入追踪记录。".into()); }
    progress("diff", 88, "正在比对新增、改写和删除项");
    let events = trace::diff(&before, &after);
    let meta = std::fs::metadata(&path).ok();
    let (signed, _sig, signer) = authenticode(&path);
    let now = util::now_unix();
    let id = format!("tr-{now}");
    let rec = trace::TraceRecord { id: id.clone(), created: now, duration_ms: now.saturating_sub(started) * 1000, installer: path.to_string_lossy().to_string(), installer_sha256: util::sha256_file(&path).unwrap_or_default(), installer_size: meta.map(|m| m.len()).unwrap_or(0), publisher: if signed { signer } else { String::new() }, version: String::new(), events: events.clone(), net_bytes: trace::net_bytes(&events), note: if status.success() { "安装程序正常退出".into() } else { format!("安装程序退出码：{:?}", status.code()) } };
    trace::save(&rec)?;
    let mut db = store::load();
    db.captures.push(store::CaptureEntry { id: id.clone(), created: now, installer: rec.installer.clone(), program: path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), event_count: events.len(), net_bytes: rec.net_bytes, done: true });
    let ok = status.success();
    store::add_history(&mut db, store::HistoryEntry { id: format!("h-{now}-capture"), created: now, title: format!("捕获安装 {}", path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()), action: "capture".into(), program: rec.program().unwrap_or_default(), result: if ok { "ok".into() } else { "warn".into() }, detail: format!("{} 条变化 · {} · {}", events.len(), util::human_size(rec.net_bytes.max(0) as u64), rec.note), undo: None, rollback_state: "none".into() });
    let _ = store::save(&db);
    let _ = std::fs::remove_file(pending_dir.join("pending-before.json")); let _ = std::fs::remove_file(pending_dir.join("pending-meta.json"));
    let mut val = serde_json::to_value(&rec).unwrap_or(Value::Null); val["ok"] = json!(ok); val["events"] = json!(trace_events_json(&events));
    progress("done", 100, "追踪记录已保存");
    Ok(val)
}

/// 应用异常退出或安装期间重启后，用持久化的安装前快照完成补比对。
pub fn resume_pending_capture() -> Result<Option<Value>, String> {
    let pending_dir = crate::paths::data_dir().join("captures");
    let before_path = pending_dir.join("pending-before.json"); let meta_path = pending_dir.join("pending-meta.json");
    if !before_path.is_file() || !meta_path.is_file() { return Ok(None); }
    let before: crate::snapshot::Snapshot = serde_json::from_str(&std::fs::read_to_string(&before_path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let meta: Value = serde_json::from_str(&std::fs::read_to_string(&meta_path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let installer = meta.get("installer").and_then(Value::as_str).unwrap_or("未知安装包").to_string();
    let started = meta.get("started").and_then(Value::as_u64).unwrap_or(util::now_unix());
    let after = crate::snapshot::capture(7); let events = trace::diff(&before, &after); let path = PathBuf::from(&installer); let now = util::now_unix();
    let rec = trace::TraceRecord { id: format!("tr-{now}"), created: now, duration_ms: now.saturating_sub(started) * 1000, installer: installer.clone(), installer_sha256: if path.is_file() { util::sha256_file(&path).unwrap_or_default() } else { String::new() }, installer_size: std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0), publisher: String::new(), version: String::new(), events: events.clone(), net_bytes: trace::net_bytes(&events), note: "上次录制未正常结束；本次启动已用安装前基准补比对".into() };
    trace::save(&rec)?; let mut db = store::load(); db.captures.push(store::CaptureEntry { id: rec.id.clone(), created: now, installer, program: path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), event_count: events.len(), net_bytes: rec.net_bytes, done: true });
    store::add_history(&mut db, store::HistoryEntry { id: format!("h-{now}-capture-resume"), created: now, title: "续接未完成的安装捕获".into(), action: "capture".into(), program: rec.program().unwrap_or_default(), result: "ok".into(), detail: format!("已恢复 {} 条变化 · {}", events.len(), rec.note), undo: None, rollback_state: "none".into() }); store::save(&db)?;
    let _ = std::fs::remove_file(before_path); let _ = std::fs::remove_file(meta_path);
    Ok(Some(serde_json::to_value(&rec).unwrap_or(Value::Null)))
}


/// 恢复由残留清理移入隔离区的文件；其他动作必须由各自执行器处理，这里不冒充通用回滚。
pub fn rollback_operation(history_id: &str) -> Result<Value, String> {
    let mut db = store::load();
    let entry = db.history.iter_mut().find(|h| h.id == history_id).ok_or("找不到这条历史记录")?;
    if entry.rollback_state != "available" { return Err("这条记录当前没有可用的回滚存根".into()); }
    if entry.action == "upgrade" {
        let undo = entry.undo.clone().ok_or("这条升级记录没有保存旧版本安装包")?;
        if undo.rollback_asset.is_empty() { return Err("升级前没有保留旧版本安装包，无法自动退回。可使用系统还原点恢复。".into()); }
        let path = store::repo_path().join(&undo.rollback_asset); if !path.is_file() { return Err(format!("仓库里已找不到旧版本安装包 {}，无法自动退回。", undo.rollback_asset)); }
        let (signed, sig, detail) = authenticode(&path); if !signed { return Err(format!("旧版本安装包签名未通过（{sig}：{detail}），未执行回滚。")); }
        let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
        let mut cmd = if ext == "msi" { let mut c = util::quiet_command("msiexec"); c.arg("/i").arg(&path).args(["/qn", "/norestart"]); c } else if ext == "exe" { let mut c = util::quiet_command(&path); c.arg("/S"); c } else { return Err("旧版本资产不是可静默安装的格式。".into()); };
        let out = cmd.status().map_err(|e| format!("无法启动旧版本安装包：{e}"))?; let code = out.code().unwrap_or(-1); let ok = out.success() || code == 3010 || code == 1641;
        let mut fresh = store::load(); let now = util::now_unix(); let program_name = fresh.history.iter().find(|h| h.id == history_id).map(|h| h.program.clone()).unwrap_or_default();
        if let Some(e) = fresh.history.iter_mut().find(|h| h.id == history_id) { e.rollback_state = if ok { "rolled_back".into() } else { "available".into() }; e.detail = format!("{}\n回滚尝试：旧版本 {}，资产 {}，退出码 {code}{}", e.detail, undo.old_version, undo.rollback_asset, if ok { "，已执行旧包安装" } else { "，旧包安装失败" }); }
        if ok { if let Some(s) = fresh.sources.iter_mut().find(|s| s.program.eq_ignore_ascii_case(&program_name)) { s.local_version = undo.old_version.clone(); s.download_ready = false; s.reason = format!("已回滚到 {}", undo.old_version); } }
        store::add_history(&mut fresh, store::HistoryEntry { id: format!("h-{now}-upgrade-rollback"), created: now, title: "回滚升级到旧版本".into(), action: "rollback".into(), program: program_name, result: if ok { "ok".into() } else { "warn".into() }, detail: format!("从历史 {} 退回 {}，旧包 {}，退出码 {code}", history_id, undo.old_version, undo.rollback_asset), undo: None, rollback_state: "none".into() });
        store::save(&fresh)?;
        return Ok(json!({"ok":ok,"code":code,"message":if ok { format!("已运行旧版本 {} 的安装包，退出码 {code}；需要时请重启", undo.old_version) } else { format!("旧版本安装包返回退出码 {code}，回滚未完成，记录仍可重试") }}));
    }
    if entry.action != "cleanup" { return Err("这条记录没有可自动执行的回滚器。".into()); }
    let undo = entry.undo.clone().ok_or("这条记录没有保存原始位置")?;
    let mut restored = Vec::new(); let mut skipped = Vec::new();
    for (from, backup) in undo.moved.iter().rev() {
        let src = std::path::Path::new(backup); let dst = std::path::Path::new(from);
        if !src.exists() { skipped.push(format!("隔离文件已不存在：{backup}")); continue; }
        if dst.exists() { skipped.push(format!("原位置已有新文件，未覆盖：{from}")); continue; }
        if let Some(parent) = dst.parent() { let _ = std::fs::create_dir_all(parent); }
        match std::fs::rename(src, dst) { Ok(()) => restored.push(from.clone()), Err(_) => { if src.is_file() { match std::fs::copy(src, dst) { Ok(_) => { let _ = std::fs::remove_file(src); restored.push(from.clone()); }, Err(e) => skipped.push(format!("{from}：{e}")) } } else { skipped.push(format!("跨卷目录无法直接恢复：{from}")); } } }
    }
    entry.rollback_state = if skipped.is_empty() { "rolled_back".into() } else { "available".into() };
    entry.result = if skipped.is_empty() { "ok".into() } else { "warn".into() };
    let msg = format!("已恢复 {} 项，跳过 {} 项。{}", restored.len(), skipped.len(), skipped.join("；"));
    entry.detail = format!("{}\n回滚：{}", entry.detail, msg);
    store::save(&db)?;
    Ok(json!({"ok":skipped.is_empty(),"restored":restored,"skipped":skipped,"message":msg}))
}


/// 下载更新源指向的资产到本地仓库，核对 GitHub 提供的 SHA-256 摘要并校验 Windows 签名（仅作记录）。
pub fn download_update(id: &str) -> Result<Value, String> {
    let mut db = store::load();
    let mut src = db.sources.iter().find(|s| s.id == id).cloned().ok_or("找不到更新源")?;
    let token = stored_github_token();
    // 旧数据没有 asset_sha256：下载前先刷新一次发布信息，补齐 GitHub 提供的 SHA-256 摘要。
    if crate::updates::normalize_sha256(&src.asset_sha256).is_empty() {
        let refreshed = crate::updates::check_source(&src, token.as_deref());
        if !refreshed.asset_url.trim().is_empty() && refreshed.status != "error" {
            if let Some(slot) = db.sources.iter_mut().find(|s| s.id == id) { *slot = refreshed.clone(); }
            let _ = store::save(&db);
            src = refreshed;
        }
    }
    if src.asset_url.trim().is_empty() { return Err("这个源没有可下载的资产，请先核对更新。".into()); }
    let name = src.asset.rsplit('/').next().unwrap_or("update.bin").replace(|c: char| !(c.is_ascii_alphanumeric() || ". _-()".contains(c)), "_");
    let dest_dir = store::repo_path(); std::fs::create_dir_all(&dest_dir).map_err(|e| e.to_string())?;
    set_download_progress(id, "downloading", 0, None, true);
    let (sha, via) = match crate::updates::download_asset_with_progress_ex(&src.asset_url, &dest_dir, &name, token.as_deref(), |downloaded, total| set_download_progress(id, "downloading", downloaded, total, true)) {
        Ok(v) => v,
        Err(e) => { set_download_progress(id, "error", 0, None, false); crate::diagnostics::error("download", &format!("{} 下载 {} 失败：{e}", src.program, src.asset)); return Err(e); }
    };
    let path = dest_dir.join(&name);
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    set_download_progress(id, "verifying", size, Some(size.max(1)), true);
    let cfg = store::load().settings;
    let verify = cfg.verify_signature;
    let (signed, win_status, win_detail) = authenticode(&path);
    let expected = crate::updates::normalize_sha256(&src.asset_sha256);
    let digest_available = !expected.is_empty();
    let digest_ok = digest_available && expected.eq_ignore_ascii_case(&sha);
    if digest_available && !digest_ok {
        let _ = std::fs::remove_file(&path);
        let msg = format!("SHA-256 与仓库提供的摘要不一致：仓库提供 {}，下载文件 {}", expected, sha);
        crate::diagnostics::error("integrity", &format!("{} {}：{msg}", src.program, name));
        if let Some(s) = db.sources.iter_mut().find(|s| s.id == id) { s.download_ready = false; s.reason = msg.clone(); }
        let _ = store::save(&db);
        set_download_progress(id, "error", 0, None, false);
        return Ok(json!({"ok":false,"file":name,"sha256":sha,"expected_sha256":expected,"digest_available":true,"digest_ok":false,"signed":signed,"verified":true,"policy":"sha256","signature_status":"DigestMismatch","signature_detail":format!("仓库提供 {}，下载文件 {}", expected, sha),"windows_signature_status":win_status,"windows_signature_detail":win_detail,"message":"SHA-256 与仓库提供的摘要不一致，已删除下载文件并拒绝升级"}));
    }
    let ready = true;
    let (integrity_status, integrity_detail) = if digest_ok {
        ("SHA256Match".to_string(), format!("SHA-256 与仓库提供的摘要一致（{}）", &sha[..sha.len().min(16)]))
    } else {
        crate::diagnostics::warn("integrity", &format!("{} {}：仓库未提供 SHA-256 摘要，Windows 签名状态 {}", src.program, name, win_status));
        let detail = if signed { format!("仓库未提供 SHA-256 摘要；Windows 签名有效：{win_detail}") } else { format!("仓库未提供 SHA-256 摘要，已跳过 Windows 签名拦截（{}）", if win_status == "NotSigned" { "文件没有 Windows 数字签名" } else { &win_detail }) };
        ("SHA256Unavailable".to_string(), detail)
    };
    let mut db = store::load();
    if let Some(s) = db.sources.iter_mut().find(|s| s.id == id) {
        s.download_ready = ready;
        s.reason = if digest_ok { format!("安装包已下载；SHA-256 与仓库一致（{}）", &sha[..sha.len().min(12)]) } else { "安装包已下载；仓库未提供 SHA-256 摘要，已跳过 Windows 签名拦截".into() };
    }
    let now = util::now_unix();
    store::add_history(&mut db, store::HistoryEntry { id: format!("h-{now}-download"), created: now, title: format!("下载 {} {}", src.program, src.latest_version), action: "download".into(), program: src.program.clone(), result: if digest_ok || !digest_available { "ok".into() } else { "warn".into() }, detail: format!("{} · {} · SHA-256 {} · 仓库摘要 {} · 完整性 {} · Windows 签名 {}：{} · 代理 {} · 下载源 {}", name, util::human_size(size), sha, if digest_available { expected.as_str() } else { "未提供" }, integrity_status, if verify { win_status.as_str() } else { "Off" }, win_detail, if cfg.proxy_url.is_empty() { "直连" } else { &cfg.proxy_url }, via), undo: None, rollback_state: "none".into() });
    store::save(&db)?;
    let keep = cfg.repo_keep.clamp(1, 20) as usize; let _ = prune_repo(keep); let _ = enforce_repo_cap(cfg.repo_max_mb);
    set_download_progress(id, "done", size, Some(size.max(1)), false);
    let message = if digest_ok { "下载完成，SHA-256 与仓库提供的摘要一致，可以升级" } else { "下载完成，仓库未提供 SHA-256 摘要，已跳过 Windows 签名拦截，可以升级" };
    Ok(json!({"ok":ready,"file":name,"sha256":sha,"expected_sha256":expected,"digest_available":digest_available,"digest_ok":digest_ok,"signed":signed,"verified":true,"policy":if digest_ok { "sha256" } else { "unsigned-allowed" },"signature_status":integrity_status,"signature_detail":integrity_detail,"windows_signature_status":win_status,"windows_signature_detail":win_detail,"via":via,"message":message}))
}

/// 运行已经下载并核对过的安装包。GitHub 发布包以 SHA-256 摘要为准，Windows 签名仅记录不拦截；支持 MSI 静默安装和 NSIS/常见 /S 静默参数的 EXE。
pub fn run_upgrade(id: &str, allow_unsigned: bool) -> Result<Value, String> {
    run_upgrade_with_phase(id, allow_unsigned, |_| {})
}

/// 同 run_upgrade，但在准备、运行安装程序、收尾三个阶段回调，供界面显示安装阶段。
pub fn run_upgrade_with_phase<F: FnMut(&str)>(id: &str, _allow_unsigned: bool, mut on_phase: F) -> Result<Value, String> {
    let mut db = store::load();
    let src = db.sources.iter().find(|s| s.id == id).cloned().ok_or("找不到更新源")?;
    if src.asset.trim().is_empty() { return Err("没有已下载的安装包。".into()); }
    let path = store::repo_path().join(src.asset.rsplit('/').next().unwrap_or(""));
    if !path.is_file() { return Err("本地仓库里找不到已下载的安装包，请先下载。".into()); }
    let sha = util::sha256_file(&path).map_err(|e| format!("无法计算安装包 SHA-256：{e}"))?;
    let expected = crate::updates::normalize_sha256(&src.asset_sha256);
    if !expected.is_empty() && !expected.eq_ignore_ascii_case(&sha) {
        let msg = format!("安装包 SHA-256 与仓库提供的摘要不一致：仓库提供 {}，本地文件 {}", expected, sha);
        crate::diagnostics::error("integrity", &format!("{} 升级被拒绝：{msg}", src.program));
        if let Some(s) = db.sources.iter_mut().find(|s| s.id == id) { s.download_ready = false; s.reason = msg.clone(); }
        let _ = store::save(&db);
        return Err(msg);
    }
    let digest_ok = !expected.is_empty();
    let (signed, win_status, win_detail) = authenticode(&path);
    let integrity = if digest_ok { "SHA-256 与仓库一致" } else { "仓库未提供 SHA-256 摘要，跳过 Windows 签名拦截" };
    on_phase("preparing");
    // 安装前关闭占用该程序安装目录的进程（例如正在运行的 Nomo），否则 NSIS 静默安装会返回非零退出码。
    let mut stop_note = String::new();
    let mut kill_dirs: Vec<String> = Vec::new();
    let mut install_scope: Option<&str> = None;
    if let Ok(programs) = crate::inventory::list_programs() {
        if let Some(inst) = crate::updates::installed_program_for(&src, &programs) {
            let rk = inst.registry_key.to_uppercase();
            if rk.starts_with("HKLM::") { install_scope = Some("machine"); }
            else if rk.starts_with("HKCU::") { install_scope = Some("user"); }
            let loc = inst.install_location.trim().trim_matches('"').to_string();
            if !loc.is_empty() { kill_dirs.push(loc); }
            let icon = inst.display_icon.trim().trim_matches('"').split(',').next().unwrap_or("").trim().to_string();
            if !icon.is_empty() {
                if let Some(parent) = std::path::Path::new(&icon).parent() {
                    let dir = parent.to_string_lossy().to_string();
                    if !dir.is_empty() { kill_dirs.push(dir); }
                }
            }
        }
    }
    // 有些 MSI 的 InstallLocation 为空（WordCraft/VectorCraft 等），还会按程序名匹配 exe 文件名来结束占用进程。
    let stopped = crate::uninstall::kill_processes_for_update(&src.program, &kill_dirs);
    if !stopped.is_empty() {
        stop_note = format!("已结束占用进程 {} 个；", stopped.len());
        std::thread::sleep(std::time::Duration::from_millis(1200));
    }
    let old_version = src.local_version.clone();
    let previous_asset = store::index_repo().into_iter().find(|it| !it.version.trim().is_empty() && it.version.trim_start_matches('v').eq_ignore_ascii_case(old_version.trim_start_matches('v')) && (it.program.eq_ignore_ascii_case(&src.program) || it.file == src.asset)).map(|it| it.file).unwrap_or_default();
    let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
    if ext == "zip" { return Err("这个资产是便携压缩包（zip），不是可静默安装的 exe/msi，无法自动安装。请解压后手动覆盖或到发布页下载安装版。".into()); }
    if !matches!(ext.as_str(), "msi" | "exe") { return Err("这个资产不是受支持的安装包格式。".into()); }
    // 安装器类型按文件头判断：NSIS / Inno / MSI / InstallShield 静默安装；识别不了的 EXE 显示安装器窗口由用户确认。
    let _install_kind = crate::installer::sniff(&path);
    let before_snap = crate::snapshot::capture(7);
    let started = util::now_unix();
    let trace_id = format!("tr-{}", started);
    let installer_size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    on_phase("installer");
    let (_silent, code, installer_note) = crate::installer::run_with_scope(&path, true, install_scope)?;
    on_phase("finalizing");
    crate::inventory::invalidate_cache();
    let wait_restart = code == 3010 || code == 1641;
    let success = code == 0 || wait_restart;
    // 更新与捕获安装共用同一套快照比对：升级完成后自动写入追踪记录，计入「已追踪」。
    let after_snap = crate::snapshot::capture(7);
    let events = crate::trace::diff(&before_snap, &after_snap);
    let trace_note = if wait_restart { format!("升级安装包正常退出，等待重启（{installer_note}）") } else if success { format!("升级安装包正常退出（{installer_note}）") } else { format!("升级安装包退出码 {code}（{installer_note}）") };
    let rec = crate::trace::TraceRecord { id: trace_id.clone(), created: started, duration_ms: util::now_unix().saturating_sub(started) * 1000, installer: path.to_string_lossy().to_string(), installer_sha256: sha.clone(), installer_size, publisher: if signed { win_detail.clone() } else { String::new() }, version: src.latest_version.clone(), events: events.clone(), net_bytes: crate::trace::net_bytes(&events), note: trace_note.clone() };
    let _ = crate::trace::save(&rec);
    db.captures.push(store::CaptureEntry { id: trace_id.clone(), created: started, installer: rec.installer.clone(), program: src.program.clone(), event_count: events.len(), net_bytes: rec.net_bytes, done: success });
    if let Some(s) = db.sources.iter_mut().find(|s| s.id == id) {
        // 只有安装成功才把本地版本写成最新版；失败时保留旧版本，下一次核对/更新仍能重试。
        if success { s.local_version = s.latest_version.clone(); }
        s.download_ready = false;
        s.checked_at = started;
        s.reason = if wait_restart { "升级已安装，等待重启".into() } else if success { "升级安装程序正常退出".into() } else { format!("升级安装程序退出码 {code}") };
    }
    let now = util::now_unix();
    store::add_history(&mut db, store::HistoryEntry { id: format!("h-{now}-upgrade"), created: now, title: format!("升级 {} 到 {}", src.program, src.latest_version), action: "upgrade".into(), program: src.program.clone(), result: if success { if wait_restart { "warn" } else { "ok" } } else { "error" }.into(), detail: format!("旧版 {}，新版 {}，资产 {}，SHA-256 {}，完整性 {}，Windows 签名 {}：{}，{}退出码 {code}{}。旧安装包保留在仓库 {}；已自动记录追踪 {} 条变化（{}）", src.local_version, src.latest_version, src.asset, sha, integrity, if signed { "有效" } else { win_status.as_str() }, win_detail, stop_note, if wait_restart { "（等待重启）" } else { "" }, src.asset, events.len(), trace_note), undo: if success && !previous_asset.is_empty() { Some(store::UndoSnapshot { moved: Vec::new(), regs: Vec::new(), created_dirs: Vec::new(), old_version: old_version.clone(), rollback_asset: previous_asset.clone() }) } else { None }, rollback_state: if success && !previous_asset.is_empty() { "available".into() } else { "none".into() } });
    store::save(&db)?;
    let fail_detail = format!("安装程序退出码 {code}（{}）", if installer_note.trim().is_empty() { "静默安装失败" } else { installer_note.trim() });
    Ok(json!({"ok":success,"code":code,"restart":wait_restart,
        "message":if wait_restart { "升级完成，需要重启".to_string() } else if success { "升级安装程序已正常退出".to_string() } else { fail_detail.clone() },
        "error": if success { String::new() } else { fail_detail }}))
}

/// 把用户选中的文件/目录残留移入隔离区，并将可逆项写入历史存根。
pub fn cleanup_residuals(program_id: &str, ids: Vec<String>) -> Result<Value, String> {
    let programs = inventory::list_programs()?;
    let p = programs.iter().find(|x| x.id == program_id).ok_or("找不到要清理的程序")?;
    cleanup_residuals_for(p, ids)
}

/// 对已从安装登记移除的程序，用卸载前的 Program 快照清理它的残留（卸载后自动深度清理用）。
pub fn cleanup_residuals_for(p: &crate::model::Program, ids: Vec<String>) -> Result<Value, String> {
    let residuals = crate::uninstall::scan_residual(p);
    let date = util::now_unix().to_string();
    let mut moved: Vec<(String, String)> = Vec::new();
    let mut cleaned = Vec::new();
    let mut skipped = Vec::new();
    for item in residuals.into_iter().filter(|r| ids.contains(&r.id)) {
        if !matches!(item.kind.as_str(), "file" | "dir") { skipped.push(format!("{}（{} 暂不做自动删除）", item.path, item.kind)); continue; }
        match crate::uninstall::quarantine(&item, &date) {
            Ok(undos) => for u in undos { if let crate::uninstall::UndoItem::Moved { from, to } = u { moved.push((from.clone(), to)); cleaned.push(from); } },
            Err(e) => skipped.push(format!("{}：{}", item.path, e)),
        }
    }
    if cleaned.is_empty() { return Ok(json!({"ok":false,"error": if skipped.is_empty() { "没有选中残留项".into() } else { skipped.join("；") }})); }
    let mut db = store::load(); let now = util::now_unix();
    store::add_history(&mut db, store::HistoryEntry {
        id: format!("h-{now}-cleanup"), created: now, title: format!("清理 {} 的残留", p.name), action: "cleanup".into(), program: p.name.clone(),
        result: if skipped.is_empty() { "ok".into() } else { "warn".into() }, detail: format!("移入隔离区 {} 项；跳过 {} 项。{}{}", cleaned.len(), skipped.len(), if skipped.is_empty() { "" } else { "跳过：" }, skipped.join("；")),
        undo: Some(store::UndoSnapshot { moved, regs: Vec::new(), created_dirs: Vec::new(), old_version: String::new(), rollback_asset: String::new() }), rollback_state: "available".into(),
    });
    store::save(&db)?;
    Ok(json!({"ok":true,"cleaned":cleaned,"skipped":skipped}))
}


#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn dpapi_roundtrip_keeps_token_secret() {
        let token = b"ghp_1234567890abcdefghijklmnopqrstuvwxyz";
        let encrypted = dpapi_protect(token).expect("dpapi protect");
        assert_ne!(encrypted, token);
        assert!(!encrypted.windows(token.len()).any(|w| w == token));
        assert_eq!(dpapi_unprotect(&encrypted).expect("dpapi unprotect"), token);
    }

    #[test]
    fn trust_errors_map_to_readable_statuses() {
        assert_eq!(trust_error(0x800B0100u32 as i32).0, "NotSigned");
        assert_eq!(trust_error(0x80096010u32 as i32).0, "HashMismatch");
        assert_eq!(trust_error(0x800B0109u32 as i32).0, "UntrustedRoot");
        assert_eq!(trust_error(0x12345678).0, "UnknownError");
    }

    #[test]
    fn token_file_accepts_legacy_hex_and_raw_blob() {
        let hex = "01000000d08c9ddf0115d1118c7a00c04fc297eb";
        assert_eq!(token_blob_from_file(hex.as_bytes()), decode_hex_bytes(hex).unwrap());
        let raw = [0u8, 1, 2, 3, 255, 254];
        assert_eq!(token_blob_from_file(&raw), raw);
    }
}
