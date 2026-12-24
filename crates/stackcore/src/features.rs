//! 面向正式界面的真实功能：仓库校验、安装捕获、驱动读取、还原点。
use crate::{inventory, paths, store, trace, util};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;

fn ps_json(script: &str) -> Result<Value, String> {
    let out = util::quiet_powershell(script).output().map_err(|e| format!("系统查询启动失败：{e}"))?;
    if !out.status.success() { return Err(String::from_utf8_lossy(&out.stderr).trim().chars().take(500).collect()); }
    let text = String::from_utf8_lossy(&out.stdout);
    let text = text.trim().trim_start_matches('\u{feff}');
    if text.is_empty() { return Ok(Value::Null); }
    serde_json::from_str(text).map_err(|e| format!("系统查询返回无法解析：{e}"))
}

fn ps_quote(s: &str) -> String { format!("'{}'", s.replace('\'', "''")) }

/// 只读取系统真实登记的 PnP 驱动、签名状态和未正常工作的设备。
pub fn scan_drivers() -> Result<Value, String> {
    let script = r#"$ErrorActionPreference='SilentlyContinue'
$drivers = @(Get-CimInstance Win32_PnPSignedDriver | Where-Object { $_.DeviceName } | ForEach-Object {
  $sig = Get-AuthenticodeSignature -LiteralPath (Join-Path $env:SystemRoot ('System32\drivers\' + ($_.InfName -replace '\.inf$','') + '.sys'))
  [pscustomobject]@{ name=[string]$_.DeviceName; version=[string]$_.DriverVersion; provider=[string]$_.DriverProviderName; date=[string]$_.DriverDate; class=[string]$_.DeviceClass; inf=[string]$_.InfName; signed=($sig.Status -eq 'Valid'); signer=[string]$sig.SignerCertificate.Subject }
})
$problems = @(Get-PnpDevice -PresentOnly | Where-Object { $_.Status -ne 'OK' -and $_.Status -ne 'Unknown' } | ForEach-Object { [pscustomobject]@{ name=[string]$_.FriendlyName; status=[string]$_.Status; class=[string]$_.Class; instance=[string]$_.InstanceId } })
[pscustomobject]@{ drivers=$drivers; problems=$problems } | ConvertTo-Json -Depth 5 -Compress"#;
    ps_json(script)
}

/// 创建系统还原点。结果来自系统命令，不假装成功。
pub fn restore_point(description: &str) -> Result<String, String> {
    let desc = if description.trim().is_empty() { "StackDeck" } else { description.trim() };
    let script = format!("$ErrorActionPreference='Stop'; Checkpoint-Computer -Description {} -RestorePointType 'MODIFY_SETTINGS'", ps_quote(desc));
    let out = util::quiet_powershell(&script).output().map_err(|e| format!("无法调用系统还原点：{e}"))?;
    if out.status.success() { Ok("系统已创建还原点".into()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().chars().take(500).collect::<String>()) }
}

pub fn authenticode(path: &Path) -> (bool, String, String) {
    let script = format!("$s=Get-AuthenticodeSignature -LiteralPath {}; [pscustomobject]@{{status=[string]$s.Status; signer=[string]$s.SignerCertificate.Subject; message=[string]$s.StatusMessage}} | ConvertTo-Json -Compress", ps_quote(&path.to_string_lossy()));
    match ps_json(&script) {
        Ok(v) => {
            let status = v.get("status").and_then(Value::as_str).unwrap_or("Unknown").to_string();
            let signer = v.get("signer").and_then(Value::as_str).unwrap_or("").to_string();
            let message = v.get("message").and_then(Value::as_str).unwrap_or("").to_string();
            (status == "Valid", status, if message.is_empty() { signer } else { message })
        }
        Err(e) => (false, "Unknown".into(), e),
    }
}

pub fn verify_repo() -> Result<Vec<Value>, String> {
    let items = store::index_repo();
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
    } else { std::process::Command::new(&path) };
    let status = cmd.stdin(Stdio::null()).status().map_err(|e| format!("无法启动安装程序：{e}"))?;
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

/// 把用户选中的文件/目录残留移入隔离区，并将可逆项写入历史存根。
pub fn cleanup_residuals(program_id: &str, ids: Vec<String>) -> Result<Value, String> {
    let programs = inventory::list_programs()?;
    let p = programs.iter().find(|x| x.id == program_id).ok_or("找不到要清理的程序")?;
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
        undo: Some(store::UndoSnapshot { moved, regs: Vec::new(), created_dirs: Vec::new() }), rollback_state: "available".into(),
    });
    store::save(&db)?;
    Ok(json!({"ok":true,"cleaned":cleaned,"skipped":skipped}))
}

