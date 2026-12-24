//! 追踪器：安装前后的快照 diff → 事件流 → 追踪记录
use crate::snapshot::{Snapshot, REG_ROOTS};
use crate::util;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    CreateFile { path: String, size: u64 },
    CreateDir { path: String },
    RenameFile { from: String, to: String },
    RenameDir { from: String, to: String },
    CreateKey { key: String },
    DeleteKey { key: String },
    SetValue { key: String, name: String, value: String, old: Option<String> },
    DeleteKeyValue { key: String, name: String },
    DeletePath { path: String },
    CreateService { name: String, image: String },
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct TraceRecord {
    pub id: String,
    pub created: u64,
    pub duration_ms: u64,
    pub installer: String,
    pub installer_sha256: String,
    pub installer_size: u64,
    pub publisher: String,
    pub version: String,
    pub events: Vec<Event>,
    pub net_bytes: i64,
    pub note: String,
}

/// 快照比对 → 事件流
pub fn diff(a: &Snapshot, b: &Snapshot) -> Vec<Event> {
    let mut ev: Vec<Event> = Vec::new();

    // 文件：新增 / 改写
    for (path, s) in &b.files {
        match a.files.get(path) {
            None => ev.push(Event::CreateFile { path: path.clone(), size: s.size }),
            Some(old) if old != s => {
                ev.push(Event::CreateFile { path: path.clone(), size: s.size });
            }
            _ => {}
        }
    }
    // 被删掉的文件
    for path in a.files.keys() {
        if !b.files.contains_key(path) {
            ev.push(Event::DeletePath { path: path.clone() });
        }
    }

    // 注册表
    for (key, vals) in &b.keys {
        match a.keys.get(key) {
            None => ev.push(Event::CreateKey { key: key.clone() }),
            Some(old) => {
                for (n, v) in vals {
                    if old.get(n) != Some(v) {
                        ev.push(Event::SetValue {
                            key: key.clone(),
                            name: n.clone(),
                            value: v.clone(),
                            old: old.get(n).cloned(),
                        });
                    }
                }
                for n in old.keys() {
                    if !vals.contains_key(n) {
                        ev.push(Event::DeleteKeyValue { key: key.clone(), name: n.clone() });
                    }
                }
            }
        }
    }
    for key in a.keys.keys() {
        if !b.keys.contains_key(key) {
            ev.push(Event::DeleteKey { key: key.clone() });
        }
    }

    // 服务
    for (name, img) in &b.services {
        if a.services.get(name).map(|s| s.as_str()) != Some(img.as_str()) {
            ev.push(Event::CreateService { name: name.clone(), image: img.clone() });
        }
    }

    ev
}

/// 净增占用（文件部分）
pub fn net_bytes(events: &[Event]) -> i64 {
    let mut n = 0i64;
    for e in events {
        if let Event::CreateFile { size, .. } = e {
            n += *size as i64;
        }
    }
    n
}

/// 写出追踪记录到 traces/<id>.json
pub fn save(rec: &TraceRecord) -> std::result::Result<std::path::PathBuf, String> {
    crate::paths::ensure().map_err(|e| e.to_string())?;
    let dir = crate::paths::traces_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let p = dir.join(format!("{}.json", rec.id));
    let s = serde_json::to_string_pretty(rec).map_err(|e| e.to_string())?;
    std::fs::write(&p, s).map_err(|e| e.to_string())?;
    Ok(p)
}

pub fn load(id: &str) -> std::result::Result<TraceRecord, String> {
    let p = crate::paths::traces_dir().join(format!("{}.json", id));
    let s = std::fs::read_to_string(&p).map_err(|e| e.to_string())?;
    serde_json::from_str(&s).map_err(|e| e.to_string())
}

/// 列出全部追踪记录（按时间倒序）
pub fn list() -> Vec<TraceRecord> {
    let dir = crate::paths::traces_dir();
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(&dir) else { return out };
    for e in rd.flatten() {
        if e.path().extension().and_then(|s| s.to_str()) != Some("json") { continue; }
        let Ok(s) = std::fs::read_to_string(e.path()) else { continue };
        if let Ok(r) = serde_json::from_str::<TraceRecord>(&s) { out.push(r); }
    }
    out.sort_by(|a, b| b.created.cmp(&a.created));
    out
}

/// 导出 XML（对齐 Uninstall Tool 的「以 XML 格式查看」）
pub fn to_xml(rec: &TraceRecord) -> String {
    let mut s = String::new();
    s.push_str(r#"<?xml version="1.0" encoding="UTF-8"?>"#);
    s.push('\n');
    s.push_str(&format!(r#"<InstallTrace id="{}" created="{}" duration_ms="{}">"#, esc(&rec.id), rec.created, rec.duration_ms));
    s.push('\n');
    s.push_str(&format!("  <Installer>{}</Installer>\n", esc(&rec.installer)));
    s.push_str(&format!("  <Sha256>{}</Sha256>\n", esc(&rec.installer_sha256)));
    s.push_str(&format!("  <Publisher>{}</Publisher>\n", esc(&rec.publisher)));
    s.push_str("  <Events>\n");
    for e in &rec.events {
        match e {
            Event::CreateFile { path, size } => {
                s.push_str(&format!(r#"    <Event type="create_file" path="{}" size="{}"/>"#, esc(path), size));
                s.push('\n');
            }
            Event::CreateDir { path } => {
                s.push_str(&format!(r#"    <Event type="create_dir" path="{}"/>"#, esc(path)));
                s.push('\n');
            }
            Event::DeletePath { path } => {
                s.push_str(&format!(r#"    <Event type="delete_path" path="{}"/>"#, esc(path)));
                s.push('\n');
            }
            Event::CreateKey { key } => {
                s.push_str(&format!(r#"    <Event type="create_key" key="{}"/>"#, esc(key)));
                s.push('\n');
            }
            Event::DeleteKey { key } => {
                s.push_str(&format!(r#"    <Event type="delete_key" key="{}"/>"#, esc(key)));
                s.push('\n');
            }
            Event::SetValue { key, name, value, old } => {
                s.push_str(&format!(
                    r#"    <Event type="set_value" key="{}" name="{}" value="{}" old="{}"/>"#,
                    esc(key), esc(name), esc(value), esc(old.as_deref().unwrap_or(""))
                ));
                s.push('\n');
            }
            Event::DeleteKeyValue { key, name } => {
                s.push_str(&format!(r#"    <Event type="delete_key_value" key="{}" name="{}"/>"#, esc(key), esc(name)));
                s.push('\n');
            }
            Event::RenameFile { from, to } => {
                s.push_str(&format!(r#"    <Event type="rename_file" from="{}" to="{}"/>"#, esc(from), esc(to)));
                s.push('\n');
            }
            Event::RenameDir { from, to } => {
                s.push_str(&format!(r#"    <Event type="rename_dir" from="{}" to="{}"/>"#, esc(from), esc(to)));
                s.push('\n');
            }
            Event::CreateService { name, image } => {
                s.push_str(&format!(r#"    <Event type="create_service" name="{}" image="{}"/>"#, esc(name), esc(image)));
                s.push('\n');
            }
        }
    }
    s.push_str("  </Events>\n</InstallTrace>\n");
    s
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// 按程序名/路径找一条最近的追踪（用于卸载时当清单）
pub fn find_for_program(location: &str, name: &str) -> Option<TraceRecord> {
    let root = util::norm_path(location).to_lowercase();
    list().into_iter().find(|r| {
        if !root.is_empty() {
            return r.events.iter().any(|e| match e {
                Event::CreateFile { path, .. } => path.starts_with(&root),
                Event::CreateKey { key } => key.to_lowercase().contains(&name.to_lowercase()),
                _ => false,
            });
        }
        false
    })
}

#[allow(dead_code)]
pub fn event_count_by_type(ev: &[Event]) -> BTreeMap<&'static str, usize> {
    let mut m = BTreeMap::new();
    for e in ev {
        let k = match e {
            Event::CreateFile { .. } => "create_file",
            Event::CreateDir { .. } => "create_dir",
            Event::RenameFile { .. } => "rename_file",
            Event::RenameDir { .. } => "rename_dir",
            Event::CreateKey { .. } => "create_key",
            Event::DeleteKey { .. } => "delete_key",
            Event::SetValue { .. } => "set_value",
            Event::DeleteKeyValue { .. } => "delete_key_value",
            Event::DeletePath { .. } => "delete_path",
            Event::CreateService { .. } => "create_service",
        };
        *m.entry(k).or_insert(0) += 1;
    }
    m
}

/// 供 UI 展示的路径分组：文件 / 注册表 / 服务
pub fn groups(rec: &TraceRecord) -> Vec<(String, Vec<String>)> {
    let files: Vec<String> = rec.events.iter().filter_map(|e| match e {
        Event::CreateFile { path, .. } | Event::DeletePath { path } | Event::CreateDir { path } => Some(path.clone()),
        _ => None,
    }).collect();
    let keys: Vec<String> = rec.events.iter().filter_map(|e| match e {
        Event::CreateKey { key } | Event::DeleteKey { key } => Some(key.clone()),
        Event::SetValue { key, .. } | Event::DeleteKeyValue { key, .. } => Some(key.clone()),
        _ => None,
    }).collect();
    let svcs: Vec<String> = rec.events.iter().filter_map(|e| match e {
        Event::CreateService { name, image } => Some(format!("{} → {}", name, image)),
        _ => None,
    }).collect();
    vec![
        ("文件".into(), files),
        ("注册表".into(), keys),
        ("服务".into(), svcs),
    ]
}

#[allow(dead_code)]
pub fn reg_roots() -> Vec<(&'static str, &'static str)> { REG_ROOTS.to_vec() }
