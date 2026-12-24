//! 无损迁移：评估 → 计划 → 执行（搬文件 + 改引用 + 校验）→ 可回滚
use crate::inventory;
use crate::model::*;
use crate::registry;
use crate::util;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Feasibility {
    Ok,
    Risky,
    Blocked,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Assessment {
    pub program: String,
    pub source: String,
    pub target: String,
    pub size: u64,
    pub feasibility: Feasibility,
    pub reasons: Vec<String>,
    pub blockers: Vec<String>,
    pub references: Vec<Reference>,
    pub needs_restart: bool,
    pub needs_admin: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Reference {
    pub kind: String, // uninstall | app_paths | service | run | com | shortcut | path_env | schedule
    pub location: String,
    pub value: String,
}

fn exe_of(p: &Program) -> Option<String> {
    if let Some(icon) = p.display_icon.split(',').next() {
        let icon = icon.trim().trim_matches('"').to_string();
        if icon.to_lowercase().ends_with(".exe") { return Some(icon); }
    }
    None
}

/// 评估一个程序能不能搬
pub fn assess(program_name: &str, target_root: &str) -> std::result::Result<Assessment, String> {
    let programs = inventory::list_programs()?;
    let p = programs.iter()
        .find(|x| x.name.eq_ignore_ascii_case(program_name))
        .ok_or_else(|| format!("找不到程序：{}", program_name))?;

    let source = util::norm_path(&p.install_location);
    let target = util::norm_path(target_root);
    let mut reasons = Vec::new();
    let mut blockers = Vec::new();
    let mut needs_restart = false;
    let mut needs_admin = false;

    // 1) 必须有安装目录
    if source.is_empty() || !Path::new(&source).exists() {
        blockers.push("没有可用的安装目录".into());
    }
    // 2) 源与目标不能相同或互相包含
    if util::path_starts_with(&target, &source) || util::path_starts_with(&source, &target) {
        blockers.push("目标目录与现有目录重叠".into());
    }
    // 3) 目标盘空间
    let size = util::dir_size(Path::new(&source));
    if let Some(free) = free_space_for(&target) {
        if free < size {
            blockers.push(format!("目标盘空间不够：需要 {}，可用 {}", util::human_size(size), util::human_size(free)));
        }
    }
    // 4) MSI 安装
    let us = p.uninstall_string.to_lowercase();
    if us.contains("msiexec") || p.provenance == Some(Provenance::Msi) {
        blockers.push("MSI 安装：搬走之后 Windows Installer 找不到安装源".into());
    }
    // 5) 商店包
    if p.provenance == Some(Provenance::Store) {
        blockers.push("商店应用由系统通道管理，不能这样搬".into());
    }
    // 6) 服务
    let services = services_pointing_to(&source);
    if !services.is_empty() {
        needs_restart = true;
        reasons.push(format!("带 {} 个系统服务，改服务路径后需要重启", services.len()));
    }
    // 7) 正在运行
    if inventory::is_running(p) {
        reasons.push("程序正在运行，迁移前需要先关掉".into());
    }
    // 8) 需要管理员
    if source.to_lowercase().starts_with(r"c:\program files") {
        needs_admin = true;
    }

    let references = collect_references(p, &source);

    let feasibility = if !blockers.is_empty() {
        Feasibility::Blocked
    } else if needs_restart || !services.is_empty() || references.iter().any(|r| r.kind == "service") {
        Feasibility::Risky
    } else {
        Feasibility::Ok
    };

    Ok(Assessment {
        program: p.name.clone(),
        source,
        target,
        size,
        feasibility,
        reasons,
        blockers,
        references,
        needs_restart,
        needs_admin,
    })
}

fn free_space_for(target: &str) -> Option<u64> {
    let drive = target.chars().take(2).collect::<String>();
    let out = util::quiet_powershell(&format!(
        r#"(Get-PSDrive -Name '{}' | Select-Object -ExpandProperty Free)"#,
        drive.trim_end_matches(':')))
        .output().ok()?;
    if !out.status.success() { return None; }
    let t = String::from_utf8_lossy(&out.stdout);
    t.trim().parse::<u64>().ok()
}

pub fn services_pointing_to(root: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for name in registry::subkeys("HKLM", r"SYSTEM\CurrentControlSet\Services") {
        let k = format!(r"SYSTEM\CurrentControlSet\Services\{}", name);
        if let Some(img) = registry::get_str("HKLM", &k, "ImagePath") {
            if util::path_starts_with(img.trim_matches('"'), root) {
                out.push((name, img));
            }
        }
    }
    out
}

/// 扫这一个程序涉及的所有「路径引用」
pub fn collect_references(p: &Program, source: &str) -> Vec<Reference> {
    let mut out = Vec::new();
    let src_l = source.to_lowercase();

    // Uninstall 键里的路径
    let (root, path) = crate::uninstall::split_reg_key(&p.registry_key);
    for v in ["InstallLocation", "DisplayIcon", "UninstallString", "QuietUninstallString"] {
        if let Some(val) = registry::get_str(&root, &path, v) {
            if val.to_lowercase().contains(&src_l) {
                out.push(Reference { kind: "uninstall".into(), location: format!(r"{}\{}\{}", root, path, v), value: val });
            }
        }
    }
    // App Paths
    for k in registry::subkeys("HKLM", r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths") {
        let full = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{}", k);
        if let Some(v) = registry::get_str("HKLM", &full, "") {
            if v.to_lowercase().contains(&src_l) {
                out.push(Reference { kind: "app_paths".into(), location: format!(r"HKLM\{}", full), value: v });
            }
        }
    }
    // 服务
    for (name, img) in services_pointing_to(source) {
        out.push(Reference { kind: "service".into(), location: format!(r"HKLM\SYSTEM\CurrentControlSet\Services\{}", name), value: img });
    }
    // Run / RunOnce
    for (root, base) in [("HKLM", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run"), ("HKCU", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run")] {
        for (n, v) in registry::values(root, base) {
            if v.to_lowercase().contains(&src_l) {
                out.push(Reference { kind: "run".into(), location: format!(r"{}\{}\{}", root, base, n), value: v });
            }
        }
    }
    // 快捷方式（开始菜单 + 桌面）
    for dir in shortcut_dirs() {
        for f in walk_lnk(Path::new(&dir)) {
            if let Ok(target) = read_lnk_target(&f) {
                if target.to_lowercase().contains(&src_l) {
                    out.push(Reference { kind: "shortcut".into(), location: f.to_string_lossy().to_string(), value: target });
                }
            }
        }
    }
    out
}

fn shortcut_dirs() -> Vec<String> {
    let mut v = Vec::new();
    if let Ok(ap) = std::env::var("APPDATA") {
        v.push(format!(r"{}\Microsoft\Windows\Start Menu\Programs", ap));
    }
    if let Ok(us) = std::env::var("USERPROFILE") {
        v.push(format!(r"{}\Desktop", us));
    }
    v.push(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs".into());
    v.push(r"C:\Users\Public\Desktop".into());
    v
}

fn walk_lnk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() { out.extend(walk_lnk(&p)); }
        else if p.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("lnk")).unwrap_or(false) {
            out.push(p);
        }
    }
    out
}

/// 读 .lnk 的目标路径：进程内解析 MS-SHLLINK 的 LinkInfo，不拉起外部进程
/// （早先每读一个快捷方式起一次 PowerShell，扫几百个快捷方式要几分钟）
pub fn read_lnk_target(path: &Path) -> std::result::Result<String, String> {
    let d = std::fs::read(path).map_err(|e| e.to_string())?;
    if d.len() < 0x4c { return Err("不是 .lnk".into()); }
    let flags = le32(&d, 0x14)?;
    let mut off = 0x4c;
    if flags & 0x01 != 0 {
        // 有 LinkTargetIDList
        let len = le16(&d, off)? as usize;
        off += 2 + len;
    }
    if flags & 0x02 != 0 && off + 0x1c <= d.len() {
        let li = off;
        let li_size = le32(&d, li)? as usize;
        let li_hdr = le32(&d, li + 4)? as usize;
        let end = (li + li_size).min(d.len());

        let base_off = le32(&d, li + 16)? as usize;
        let suffix_off = le32(&d, li + 24)? as usize;
        let mut target = cstr(&d, li.saturating_add(base_off), end);
        let suffix = cstr(&d, li.saturating_add(suffix_off), end);
        if !suffix.is_empty() {
            if !target.is_empty() && !target.ends_with('\\') { target.push('\\'); }
            target.push_str(&suffix);
        }
        if !target.is_empty() { return Ok(target); }

        // Unicode 版本（LinkInfoHeaderSize >= 0x24）
        if li_hdr >= 0x24 {
            let bo = le32(&d, li + 28)? as usize;
            let so = le32(&d, li + 32)? as usize;
            let mut t = wstr(&d, li.saturating_add(bo), end);
            let s = wstr(&d, li.saturating_add(so), end);
            if !s.is_empty() {
                if !t.is_empty() && !t.ends_with('\\') { t.push('\\'); }
                t.push_str(&s);
            }
            if !t.is_empty() { return Ok(t); }
        }
    }
    // 兜底：从原始字节里找一个带盘符的路径
    let text = String::from_utf8_lossy(&d).to_string();
    for part in text.split('\0') {
        if part.len() > 3 && part.as_bytes().get(1) == Some(&b':') && part.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return Ok(part.trim().to_string());
        }
    }
    Err("读不出目标路径".into())
}

fn le16(d: &[u8], at: usize) -> std::result::Result<u16, String> {
    if at + 2 > d.len() { return Err("越界".into()); }
    Ok(u16::from_le_bytes([d[at], d[at + 1]]))
}
fn le32(d: &[u8], at: usize) -> std::result::Result<u32, String> {
    if at + 4 > d.len() { return Err("越界".into()); }
    Ok(u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]]))
}
/// 从 at 起读一个 ANSI 串，到 0 或 end 为止
fn cstr(d: &[u8], at: usize, end: usize) -> String {
    if at >= d.len() || at >= end { return String::new(); }
    let slice = &d[at..end.min(d.len())];
    let stop = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..stop]).to_string()
}
/// 从 at 起读一个 UTF-16LE 串
fn wstr(d: &[u8], at: usize, end: usize) -> String {
    if at >= d.len() || at >= end { return String::new(); }
    let slice = &d[at..end.min(d.len())];
    let mut units = Vec::new();
    let mut i = 0;
    while i + 1 < slice.len() {
        let u = u16::from_le_bytes([slice[i], slice[i + 1]]);
        if u == 0 { break; }
        units.push(u);
        i += 2;
    }
    String::from_utf16_lossy(&units)
}

/* ───────────────────────── 执行迁移 ───────────────────────── */

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct MigrateResult {
    pub ok: bool,
    pub moved_files: u64,
    pub rewritten: u32,
    pub log: Vec<String>,
    pub error: Option<String>,
}

/// 一次迁移的全部可变动作：老引用值 → 新引用值，文件老位置 → 新位置
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Plan {
    pub program: String,
    pub source: String,
    pub target: String,
    pub refs: Vec<Reference>,
    pub files_moved: bool,
}

/// 执行：搬文件 → 改引用 → 试启动 → 失败自动回滚
pub fn execute(a: &Assessment, start_probe: bool) -> MigrateResult {
    let mut res = MigrateResult::default();
    let src = PathBuf::from(&a.source);
    let dst = PathBuf::from(&a.target);

    // 1) 搬文件（同卷 rename，跨卷复制 + 校验 + 删除）
    if let Some(par) = dst.parent() {
        if let Err(e) = std::fs::create_dir_all(par) {
            res.error = Some(format!("建目标目录失败: {}", e));
            return res;
        }
    }
    let moved = match move_tree(&src, &dst) {
        Ok(n) => n,
        Err(e) => {
            res.error = Some(format!("搬文件失败: {}", e));
            return res;
        }
    };
    res.moved_files = moved;
    res.log.push(format!("搬走 {} 个文件到 {}", moved, a.target));

    // 2) 改引用（按老值替换）
    let mut written: Vec<Reference> = Vec::new();
    for r in &a.references {
        let newv = r.value.replace(&a.source, &a.target);
        if newv == r.value { continue; }
        match r.kind.as_str() {
            "uninstall" | "app_paths" => {
                let (root, path, name) = split_location(&r.location);
                if registry::set_str(&root, &path, &name, &newv).is_ok() {
                    written.push(r.clone());
                    res.rewritten += 1;
                } else {
                    res.error = Some(format!("改写失败: {}", r.location));
                    rollback(&a, &written, moved);
                    return res;
                }
            }
            "service" => {
                let (root, path, name) = split_location(&r.location);
                if registry::set_str(&root, &path, &name, &newv).is_ok() {
                    written.push(r.clone());
                    res.rewritten += 1;
                }
            }
            "run" => {
                let (root, path, name) = split_location(&r.location);
                if registry::set_str(&root, &path, &name, &newv).is_ok() {
                    written.push(r.clone());
                    res.rewritten += 1;
                }
            }
            "shortcut" => {
                // 用 PowerShell 改 .lnk 目标
                let ps = format!(
                    r#"$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{p}'); $s.TargetPath='{t}'; $s.Save()"#,
                    p = r.location.replace('\'', "''"),
                    t = newv.replace('\'', "''")
                );
                let ok = util::quiet_powershell(&ps)
                    .status().map(|s| s.success()).unwrap_or(false);
                if ok { written.push(r.clone()); res.rewritten += 1; }
            }
            _ => {}
        }
    }
    res.log.push(format!("改写 {} 处引用", res.rewritten));

    // 3) 试启动（可关）
    if start_probe {
        if let Some(exe) = exe_of_for(&dst) {
            let out = std::process::Command::new(&exe).arg("--version").output();
            let ok = out.map(|o| o.status.success()).unwrap_or(false);
            if !ok {
                res.log.push("试启动失败，正在回滚".into());
                rollback(&a, &written, moved);
                res.error = Some("试启动失败，已退回原位".into());
                return res;
            }
        }
    }

    res.ok = true;
    res
}

fn exe_of_for(dir: &Path) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("exe")).unwrap_or(false) {
            return Some(p);
        }
    }
    None
}

/// 把注册表位置拆成 (root, path, value_name)。App Paths 的值名是空串
fn split_location(loc: &str) -> (String, String, String) {
    let mut parts: Vec<&str> = loc.split('\\').collect();
    if parts.is_empty() { return (String::new(), String::new(), String::new()); }
    let root = parts.remove(0).to_string();
    if parts.len() > 1 && (loc.contains("App Paths") || loc.contains("\\Run\\")) {
        let name = parts.pop().unwrap().to_string();
        (root, parts.join("\\"), name)
    } else {
        (root, parts.join("\\"), String::new())
    }
}

fn move_tree(src: &Path, dst: &Path) -> std::result::Result<u64, String> {
    if !src.exists() { return Err("源目录不存在".into()); }
    if let Some(par) = dst.parent() { std::fs::create_dir_all(par).map_err(|e| e.to_string())?; }
    // 同卷：整目录改名（原子）
    if std::fs::rename(src, dst).is_ok() {
        return Ok(util::dir_size(dst).max(1));
    }
    // 跨卷：复制 + 校验 + 删除源
    let n = copy_tree(src, dst)?;
    let a = util::dir_size(src);
    let b = util::dir_size(dst);
    if a != b {
        let _ = std::fs::remove_dir_all(dst);
        return Err("拷贝校验失败（大小不一致），已删除目标".into());
    }
    std::fs::remove_dir_all(src).map_err(|e| e.to_string())?;
    Ok(n)
}

fn copy_tree(src: &Path, dst: &Path) -> std::result::Result<u64, String> {
    std::fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    let mut n = 0u64;
    for e in std::fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
        let from = e.path();
        let to = dst.join(e.file_name());
        if from.is_dir() { n += copy_tree(&from, &to)?; }
        else {
            std::fs::copy(&from, &to).map_err(|e| e.to_string())?;
            n += 1;
        }
    }
    Ok(n)
}

fn rollback(a: &Assessment, written: &[Reference], moved: u64) {
    // 改回去
    for r in written {
        let oldv = r.value.clone();
        let (root, path, name) = split_location(&r.location);
        let _ = registry::set_str(&root, &path, &name, &oldv);
    }
    // 文件搬回去
    let _ = move_tree(Path::new(&a.target), Path::new(&a.source));
    let _ = moved;
}
