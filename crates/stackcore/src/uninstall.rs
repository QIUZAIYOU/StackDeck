//! 卸载引擎：官方卸载优先 → 残留扫描（三级可信度）→ 删除（可回滚到待删区）
use crate::inventory;
use crate::model::*;
use crate::registry;
use crate::trace::{self, Event};
use crate::util;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// 追踪记录命中
    Traced,
    /// 卸载器路径与发布者一致
    Derived,
    /// 规则推测
    Guessed,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Residual {
    pub id: String,
    pub kind: String, // file | dir | reg_key | reg_value | service
    pub path: String,
    pub size: u64,
    pub confidence: Confidence,
    pub reason: String,
    pub checked: bool,
}

pub struct UninstallResult {
    pub exit_code: Option<i32>,
    pub output: String,
    pub residual: Vec<Residual>,
    pub log: Vec<String>,
}

/// 跑官方卸载程序。返回退出码；找不到卸载程序时返回 None
pub fn run_official(p: &Program, silent: bool) -> (Option<i32>, String) {
    let cmd = if silent && !p.quiet_uninstall_string.trim().is_empty() {
        p.quiet_uninstall_string.clone()
    } else {
        p.uninstall_string.clone()
    };
    if cmd.trim().is_empty() {
        return (None, "没有登记卸载程序".into());
    }
    let (exe, args) = split_command(&cmd);
    // 静默卸载不能额外弹一个控制台；用户主动打开交互式卸载界面时保留它自己的窗口。
    let mut c = if silent { util::quiet_command(&exe) } else { std::process::Command::new(&exe) };
    for a in args { c.arg(a); }
    match c.output() {
        Ok(o) => {
            let code = o.status.code();
            let out = String::from_utf8_lossy(&o.stdout).to_string()
                + &String::from_utf8_lossy(&o.stderr);
            (code, out)
        }
        Err(e) => (None, format!("启动失败: {}", e)),
    }
}

pub fn split_command(cmd: &str) -> (String, Vec<String>) {
    let s = cmd.trim();
    let mut exe = String::new();
    let mut rest = String::new();
    if s.starts_with('"') {
        if let Some(end) = s[1..].find('"') {
            exe = s[1..1 + end].to_string();
            rest = s[2 + end..].trim().to_string();
        }
    }
    if exe.is_empty() {
        if let Some(sp) = s.find(' ') {
            exe = s[..sp].to_string();
            rest = s[sp + 1..].trim().to_string();
        } else {
            exe = s.to_string();
        }
    }
    let args = split_args(&rest);
    (exe, args)
}

fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    for c in s.chars() {
        match c {
            '"' => in_quotes_toggle(&mut in_q, &mut cur),
            ' ' if !in_q => { if !cur.is_empty() { out.push(std::mem::take(&mut cur)); } }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() { out.push(cur); }
    out
}

fn in_quotes_toggle(in_q: &mut bool, _cur: &mut String) { *in_q = !*in_q; }

/// 卸载后扫描残留。三级可信度，规则推测的那一级默认不勾。
pub fn scan_residual(p: &Program) -> Vec<Residual> {
    let mut out: Vec<Residual> = Vec::new();
    let mut idx = 0;

    let mut push = |kind: &str, path: String, size: u64, confidence: Confidence, reason: &str, checked: bool| {
        idx += 1;
        out.push(Residual {
            id: format!("r{}", idx),
            kind: kind.to_string(),
            path,
            size,
            confidence,
            reason: reason.to_string(),
            checked,
        });
    };

    // ① 追踪记录
    let traced = trace::find_for_program(&p.install_location, &p.name);
    if let Some(rec) = traced {
        for e in &rec.events {
            match e {
                Event::CreateFile { path, size } => {
                    if std::path::Path::new(path).exists() {
                        push("file", path.clone(), *size, Confidence::Traced, "追踪记录命中", true);
                    }
                }
                Event::CreateKey { key } => {
                    let (root, path) = split_reg_key(key);
                    if registry::key_exists(&root, &path) {
                        push("reg_key", key.clone(), 0, Confidence::Traced, "追踪记录命中", true);
                    }
                }
                _ => {}
            }
        }
    }

    // ② 卸载器路径与发布者一致（安装目录）
    let loc = util::norm_path(&p.install_location);
    if !loc.is_empty() && std::path::Path::new(&loc).exists() {
        let size = util::dir_size(std::path::Path::new(&loc));
        push("dir", loc.clone(), size, Confidence::Derived, "卸载登记里的安装目录", true);
    }

    // ③ 规则推测：发布者目录
    if !p.publisher.trim().is_empty() {
        let pubname = p.publisher.split_whitespace().next().unwrap_or("").to_string();
        if pubname.len() >= 3 {
            for (root, base) in [
                (r"HKCU", format!(r"Software\{}", pubname)),
                (r"HKLM", format!(r"SOFTWARE\{}", pubname)),
            ] {
                if registry::key_exists(root, &base) {
                    push("reg_key", format!(r"{}\{}", root, base), 0, Confidence::Guessed, "发布者同名注册表项，可能被其它程序引用", false);
                }
            }
            if let Ok(ad) = std::env::var("APPDATA") {
                let d = format!(r"{}\{}", ad, pubname);
                if std::path::Path::new(&d).exists() {
                    let size = util::dir_size(std::path::Path::new(&d));
                    push("dir", d, size, Confidence::Guessed, "发布者同名用户目录，可能是你的配置", false);
                }
            }
        }
    }

    out
}

pub fn split_reg_key(key: &str) -> (String, String) {
    if let Some((a, b)) = key.split_once('\\') {
        (a.to_string(), b.to_string())
    } else {
        (key.to_string(), String::new())
    }
}

/// 删除一条记录（不真正删，先移进待删区并写进历史）
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct UndoLog {
    pub id: String,
    pub created: u64,
    pub program: String,
    pub items: Vec<UndoItem>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UndoItem {
    Moved { from: String, to: String },
    DeletedFile { path: String, backup: String },
    RegValue { root: String, path: String, name: String, value: String },
    RegKey { root: String, path: String },
}

/// 把一条残留移进待删区（可恢复）。返回撤销项
pub fn quarantine(item: &Residual, date: &str) -> std::result::Result<Vec<UndoItem>, String> {
    let mut undo = Vec::new();
    match item.kind.as_str() {
        "file" | "dir" => {
            let src = PathBuf::from(&item.path);
            if !src.exists() { return Err("路径不存在".into()); }
            let base = crate::paths::data_dir().join("quarantine").join(date);
            std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
            let name = src.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let dst = base.join(format!("{}_{}", util::now_unix(), name));
            // 同卷改名；跨卷退化为复制 + 删除
            match std::fs::rename(&src, &dst) {
                Ok(()) => undo.push(UndoItem::Moved { from: item.path.clone(), to: dst.to_string_lossy().to_string() }),
                Err(_) => {
                    copy_dir_or_file(&src, &dst)?;
                    rm_path(&src)?;
                    undo.push(UndoItem::Moved { from: item.path.clone(), to: dst.to_string_lossy().to_string() });
                }
            }
        }
        "reg_key" => {
            let (root, path) = split_reg_key(&item.path);
            registry::delete_key(&root, &path)?;
            undo.push(UndoItem::RegKey { root, path });
        }
        "reg_value" => {
            let (root, path) = split_reg_key(&item.path);
            if let Some(v) = registry::get_str(&root, &path, &item.id) {
                registry::delete_value(&root, &path, &item.id)?;
                undo.push(UndoItem::RegValue { root, path, name: item.id.clone(), value: v });
            }
        }
        _ => ensure_path_exists(&item.path)?,
    }
    Ok(undo)
}

fn ensure_path_exists(p: &str) -> std::result::Result<(), String> {
    if !std::path::Path::new(p).exists() { return Err("路径不存在".into()); }
    Ok(())
}

fn copy_dir_or_file(src: &std::path::Path, dst: &std::path::Path) -> std::result::Result<(), String> {
    if src.is_dir() {
        std::fs::create_dir_all(dst).map_err(|e| e.to_string())?;
        for e in std::fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
            let p = e.path();
            let name = p.file_name().unwrap();
            copy_dir_or_file(&p, &dst.join(name))?;
        }
    } else {
        if let Some(par) = dst.parent() { std::fs::create_dir_all(par).map_err(|e| e.to_string())?; }
        std::fs::copy(src, dst).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn rm_path(src: &std::path::Path) -> std::result::Result<(), String> {
    if src.is_dir() { std::fs::remove_dir_all(src).map_err(|e| e.to_string()) }
    else { std::fs::remove_file(src).map_err(|e| e.to_string()) }
}

/// 删除条目（只删注册表 Uninstall 键，不动文件）
pub fn remove_entry(p: &Program) -> std::result::Result<(), String> {
    let (root, rest) = p.registry_key.split_once("::").ok_or("注册表键路径不完整")?;
    registry::delete_key(root, rest)
}

/// 结束占用某程序目录的进程（按 exe 路径匹配，不误杀同名进程）
pub fn kill_processes_using(dir: &str) -> Vec<String> {
    let mut killed = Vec::new();
    let target = util::norm_path(dir).to_lowercase();
    if target.is_empty() { return killed; }
    let Ok(mut sys) = sysinfo::System::new() else { return killed; };
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    let mut pids = Vec::new();
    for (pid, proc_) in sys.processes() {
        if let Some(exe) = proc_.exe() {
            let exe_s = util::norm_path(&exe.to_string_lossy()).to_lowercase();
            if util::path_starts_with(&exe_s, &target) { pids.push(*pid); }
        }
    }
    for pid in pids {
        if let Some(p) = sys.process(pid) {
            if p.kill_with(sysinfo::Signal::Kill).unwrap_or(false) { killed.push(pid.to_string()); }
        }
    }
    killed
}

/// 结束待升级程序自身的进程：按安装目录/图标目录匹配 exe，另外按程序基础名匹配 exe 文件名。
/// 部分 MSI（例如 ArtCraft 的 WordCraft/VectorCraft）卸载登记的 InstallLocation 为空，
/// 只按目录匹配会漏杀，导致升级安装时报 1603（文件被占用）。
pub fn kill_processes_for_update(program_name: &str, dirs: &[String]) -> Vec<String> {
    let mut killed = Vec::new();
    let targets: Vec<String> = dirs.iter().map(|d| util::norm_path(d.trim().trim_matches('"')).to_lowercase()).filter(|d| !d.is_empty()).collect();
    let lower = program_name.to_lowercase();
    let head = lower.split("版本").next().unwrap_or("").trim();
    let name_key: String = head.split_whitespace().filter(|t| !t.chars().any(|c| c.is_ascii_digit())).collect::<Vec<_>>().join(" ").chars().filter(|c| c.is_alphanumeric()).collect();
    let me = std::process::id();
    let Ok(mut sys) = sysinfo::System::new() else { return killed; };
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    let mut pids = Vec::new();
    for (pid, proc_) in sys.processes() {
        if pid.as_u32() == me { continue; }
        let Some(exe) = proc_.exe() else { continue; };
        let exe_s = util::norm_path(&exe.to_string_lossy()).to_lowercase();
        let path_hit = targets.iter().any(|t| util::path_starts_with(&exe_s, t));
        let stem = exe.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        let stem_key: String = stem.chars().filter(|c| c.is_alphanumeric()).collect();
        let self_hit = stem_key == "stackdeck";
        let name_hit = !name_key.is_empty() && name_key.len() >= 4 && !stem_key.is_empty() && (stem_key == name_key || name_key.contains(&stem_key) || stem_key.contains(&name_key));
        if !self_hit && (path_hit || name_hit) { pids.push(*pid); }
    }
    for pid in pids {
        if let Some(p) = sys.process(pid) {
            if p.kill_with(sysinfo::Signal::Kill).unwrap_or(false) { killed.push(pid.to_string()); }
        }
    }
    killed
}

/// 当前占用进程
pub fn busy_processes(p: &Program) -> Vec<String> {
    let stem = inventory::uninstall_exe(p)
        .and_then(|e| std::path::Path::new(&e).file_stem().map(|s| s.to_string_lossy().to_string()))
        .unwrap_or_default()
        .to_lowercase();
    if stem.is_empty() { return vec![]; }
    inventory::running_processes()
        .into_iter()
        .filter(|n| n.to_lowercase().contains(&stem))
        .collect()
}
