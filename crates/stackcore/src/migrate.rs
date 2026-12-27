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
    /// 目标目录已存在且不为空（迁移前需要用户确认覆盖）
    #[serde(default)]
    pub target_non_empty: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Reference {
    pub kind: String, // uninstall | app_paths | service | run | shortcut
    pub location: String,
    pub value: String,
    /// 注册表引用的根键 / 子键 / 值名；快捷方式为空
    #[serde(default)]
    pub root: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub name: String,
}

/// 迁移执行期间的阶段进度（由调用方转成界面状态）
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct MigrateProgress {
    pub percent: u32,
    pub stage: String,
    pub detail: String,
}

impl MigrateProgress {
    pub fn new(percent: u32, stage: &str, detail: impl Into<String>) -> Self {
        Self { percent, stage: stage.into(), detail: detail.into() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct MigrateResult {
    pub ok: bool,
    pub moved_files: u64,
    pub rewritten: u32,
    pub log: Vec<String>,
    pub error: Option<String>,
    #[serde(default)]
    pub rolled_back: bool,
    #[serde(default)]
    pub junction_created: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct MigrateOptions {
    pub keep_junction: bool,
    /// 目标目录已存在且非空时是否允许覆盖（必须由前端弹窗确认后传入）
    #[serde(default)]
    pub overwrite: bool,
}

impl Default for MigrateOptions {
    fn default() -> Self { Self { keep_junction: true, overwrite: false } }
}

/// 迁移目标根目录：C 盘当前用户的软件目录下的 StackDeckMoved
pub fn default_target_root() -> String {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(r"AppData\Local")));
    match local {
        Some(dir) => dir.join("Programs").join("StackDeckMoved").to_string_lossy().to_string(),
        None => r"C:\StackDeckMoved".to_string(),
    }
}

fn split_program_key(key: &str) -> Option<(String, String)> {
    let (root, path) = key.split_once("::")?;
    if root.is_empty() || path.is_empty() { return None; }
    Some((root.to_string(), path.to_string()))
}

fn valid_target_path(raw: &str) -> Result<String, String> {
    let t = util::norm_path(raw.trim());
    if t.is_empty() { return Err("目标目录不能为空".into()); }
    let b = t.as_bytes();
    if b.len() < 4 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
        return Err("目标目录必须是以盘符开头的绝对路径，例如 D:\\Apps\\Arke".into());
    }
    let rest = &t[3..];
    if rest.is_empty() { return Err("目标目录不能是磁盘根目录".into()); }
    for part in rest.split('\\') {
        if part.is_empty() || part == "." || part == ".." {
            return Err("目标目录包含无效的路径片段".into());
        }
        if part.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') || c.is_control()) {
            return Err("目标目录包含 Windows 不允许的字符".into());
        }
    }
    Ok(t)
}

fn drive_of(p: &Path) -> Option<String> {
    let s = p.to_string_lossy();
    let b = s.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' { Some(s[..2].to_ascii_lowercase()) } else { None }
}

fn same_drive(a: &Path, b: &Path) -> bool {
    matches!((drive_of(a), drive_of(b)), (Some(x), Some(y)) if x == y)
}

fn is_admin_only_dir(p: &Path) -> bool {
    let s = util::norm_path(&p.to_string_lossy()).to_lowercase();
    let sys = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_lowercase();
    util::path_starts_with(&s, &sys)
        || s.starts_with(r"c:\program files\") || s == r"c:\program files"
        || s.starts_with(r"c:\program files (x86)\") || s == r"c:\program files (x86)"
        || s.starts_with(r"c:\programdata\") || s == r"c:\programdata"
}

fn is_protected_source(p: &str) -> bool {
    let s = util::norm_path(p).to_lowercase();
    let sys = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()).to_lowercase();
    if s.len() <= 3 { return true; } // C:\ 这种磁盘根
    let mut protected = vec![
        sys.clone(),
        r"c:\program files".to_string(),
        r"c:\program files (x86)".to_string(),
        r"c:\programdata".to_string(),
        r"c:\users".to_string(),
        r"c:\users\public".to_string(),
    ];
    if let Ok(profile) = std::env::var("USERPROFILE") { protected.push(util::norm_path(&profile).to_lowercase()); }
    if let Ok(appdata) = std::env::var("APPDATA") { protected.push(util::norm_path(&appdata).to_lowercase()); }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let l = util::norm_path(&local).to_lowercase();
        protected.push(l.clone());
        protected.push(format!(r"{}\programs", l));
    }
    protected.iter().any(|x| util::norm_path(x).to_lowercase() == s)
}

fn is_boundary_after(b: Option<u8>) -> bool {
    match b {
        None => true,
        Some(c) => matches!(c, b'\\' | b'/' | b'"' | b'\'' | b',' | b';' | b' ' | b'\t' | b'\r' | b'\n' | b')' | b']' | b'}' | 0),
    }
}

fn is_boundary_before(b: Option<u8>) -> bool {
    match b {
        None => true,
        Some(c) => matches!(c, b'"' | b'\'' | b'=' | b',' | b';' | b' ' | b'\t' | b'\r' | b'\n' | b'(' | b'[' | b'{' | b'\\' | b'/'),
    }
}

fn path_matches(value: &str, needle: &str) -> Vec<usize> {
    let hb = value.as_bytes();
    let nb = needle.as_bytes();
    let mut out = Vec::new();
    if nb.is_empty() || hb.len() < nb.len() { return out; }
    let mut i = 0;
    while i + nb.len() <= hb.len() {
        if hb[i..i + nb.len()].eq_ignore_ascii_case(nb)
            && is_boundary_before(if i == 0 { None } else { Some(hb[i - 1]) })
            && is_boundary_after(hb.get(i + nb.len()).copied())
        {
            out.push(i);
            i += nb.len();
        } else {
            i += 1;
        }
    }
    out
}

/// 值里是否引用了这个目录（大小写不敏感、带路径边界，避免 Arke 误匹配 ArkeTools）
pub fn contains_path(value: &str, source: &str) -> bool {
    !path_matches(value, source).is_empty()
}

/// 把值里所有指向旧目录的路径替换成新目录，保留原有大小写和其余文本
pub fn replace_path_ci(value: &str, source: &str, target: &str) -> Option<String> {
    let hits = path_matches(value, source);
    if hits.is_empty() { return None; }
    let mut out = String::with_capacity(value.len() + hits.len() * target.len());
    let mut last = 0;
    for at in hits {
        out.push_str(&value[last..at]);
        out.push_str(target);
        last = at + source.len();
    }
    out.push_str(&value[last..]);
    if out == value { None } else { Some(out) }
}

fn reg_ref(kind: &str, root: &str, path: &str, name: &str, value: &str) -> Reference {
    Reference {
        kind: kind.into(),
        location: format!(r"{}\{}\{}", root, path, name),
        value: value.into(),
        root: root.into(),
        path: path.into(),
        name: name.into(),
    }
}

pub fn services_pointing_to(root: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let base = r"SYSTEM\CurrentControlSet\Services";
    for name in registry::subkeys("HKLM", base) {
        let k = format!(r"{}\{}", base, name);
        if let Some(img) = registry::get_str("HKLM", &k, "ImagePath") {
            if contains_path(&img, root) {
                out.push((name, img));
            }
        }
    }
    out
}

/// 扫这一个程序涉及的所有「路径引用」
pub fn collect_references(p: &Program, source: &str) -> Vec<Reference> {
    let mut out: Vec<Reference> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut push = |r: Reference| {
        let key = format!("{}|{}|{}|{}|{}", r.kind, r.root, r.path, r.name, r.location);
        if seen.insert(key) { out.push(r); }
    };

    // Uninstall 键里的所有字符串值（含 Inno Setup: App Path 等自定义值）
    if let Some((root, path)) = split_program_key(&p.registry_key) {
        for (name, val) in registry::values(&root, &path) {
            if contains_path(&val, source) {
                push(reg_ref("uninstall", &root, &path, &name, &val));
            }
        }
    }
    // App Paths（HKLM / HKCU，默认值 Exe 与 Path 值）
    for root in ["HKLM", "HKCU"] {
        let base = r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths";
        for k in registry::subkeys(root, base) {
            let full = format!(r"{}\{}", base, k);
            for vn in ["", "Path"] {
                if let Some(v) = registry::get_str(root, &full, vn) {
                    if contains_path(&v, source) {
                        push(reg_ref("app_paths", root, &full, vn, &v));
                    }
                }
            }
        }
    }
    // 服务 ImagePath（HKLM）
    let svc_base = r"SYSTEM\CurrentControlSet\Services";
    for name in registry::subkeys("HKLM", svc_base) {
        let full = format!(r"{}\{}", svc_base, name);
        if let Some(img) = registry::get_str("HKLM", &full, "ImagePath") {
            if contains_path(&img, source) {
                push(reg_ref("service", "HKLM", &full, "ImagePath", &img));
            }
        }
    }
    // Run / RunOnce
    for root in ["HKLM", "HKCU"] {
        for base in [r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run", r"SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce"] {
            for (n, v) in registry::values(root, base) {
                if contains_path(&v, source) {
                    push(reg_ref("run", root, base, &n, &v));
                }
            }
        }
    }
    // 系统/用户 PATH 环境变量（CLI 程序搬走后仍能从命令行启动）
    for (root, env_path) in [("HKLM", r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment"), ("HKCU", "Environment")] {
        if let Some(v) = registry::get_str(root, env_path, "Path") {
            if contains_path(&v, source) { push(reg_ref("env", root, env_path, "Path", &v)); }
        }
    }
    // 快捷方式（开始菜单、桌面、公共桌面、启动目录）
    for dir in shortcut_dirs() {
        for f in walk_lnk(Path::new(&dir)) {
            if let Ok(target) = read_lnk_target(&f) {
                if contains_path(&target, source) {
                    push(Reference {
                        kind: "shortcut".into(),
                        location: f.to_string_lossy().to_string(),
                        value: target,
                        root: String::new(),
                        path: String::new(),
                        name: String::new(),
                    });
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
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_symlink() { continue; }
        if ft.is_dir() { out.extend(walk_lnk(&p)); }
        else if p.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("lnk")).unwrap_or(false) {
            out.push(p);
        }
    }
    out
}

/// 读 .lnk 的目标路径：进程内解析 MS-SHLLINK 的 LinkInfo，不拉起外部进程
pub fn read_lnk_target(path: &Path) -> std::result::Result<String, String> {
    let d = std::fs::read(path).map_err(|e| e.to_string())?;
    if d.len() < 0x4c { return Err("不是 .lnk".into()); }
    let flags = le32(&d, 0x14)?;
    let mut off = 0x4c;
    if flags & 0x01 != 0 {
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
fn cstr(d: &[u8], at: usize, end: usize) -> String {
    if at >= d.len() || at >= end { return String::new(); }
    let slice = &d[at..end.min(d.len())];
    let stop = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..stop]).to_string()
}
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

/* ───────────────────────── 目录扫描与安全搬移 ───────────────────────── */

#[derive(Clone, Debug, Default)]
struct TreeScan {
    dirs: Vec<PathBuf>,
    files: Vec<(PathBuf, u64)>,
    total: u64,
}

fn is_reparse_point(md: &std::fs::Metadata) -> bool {
    if md.file_type().is_symlink() { return true; }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if md.file_attributes() & 0x400 != 0 { return true; }
    }
    false
}

fn scan_tree(root: &Path) -> std::result::Result<TreeScan, String> {
    let md = std::fs::symlink_metadata(root).map_err(|e| format!("读取源目录信息失败：{e}"))?;
    if is_reparse_point(&md) { return Err("源目录本身是符号链接或目录联结，不能迁移".into()); }
    if !md.is_dir() { return Err("源路径不是目录".into()); }
    let mut scan = TreeScan::default();
    scan_dir(root, root, &mut scan)?;
    scan.files.sort_by(|a, b| a.0.cmp(&b.0));
    scan.dirs.sort();
    Ok(scan)
}

fn scan_dir(root: &Path, dir: &Path, scan: &mut TreeScan) -> std::result::Result<(), String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("读取目录失败（{}）：{e}", dir.display()))?;
    for e in rd {
        let e = e.map_err(|e| format!("读取目录项失败（{}）：{e}", dir.display()))?;
        let p = e.path();
        let md = std::fs::symlink_metadata(&p).map_err(|e| format!("读取文件信息失败（{}）：{e}", p.display()))?;
        let rel = p.strip_prefix(root).map(|x| x.to_path_buf()).unwrap_or_else(|_| p.clone());
        if is_reparse_point(&md) {
            return Err(format!("源目录包含符号链接或目录联结，无法保证无损迁移：{}", rel.display()));
        }
        if md.is_dir() {
            scan.dirs.push(rel);
            scan_dir(root, &p, scan)?;
        } else if md.is_file() {
            scan.total += md.len();
            scan.files.push((rel, md.len()));
        } else {
            return Err(format!("源目录包含特殊文件，无法无损复制：{}", rel.display()));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DstKind { Missing, EmptyDir, NonEmptyDir }

fn inspect_dst(dst: &Path) -> std::result::Result<DstKind, String> {
    match std::fs::symlink_metadata(dst) {
        Ok(md) => {
            if is_reparse_point(&md) { return Err("目标路径是符号链接或目录联结，不能作为安装目录".into()); }
            if !md.is_dir() { return Err("目标路径已存在且不是目录".into()); }
            let mut rd = std::fs::read_dir(dst).map_err(|e| format!("无法检查目标目录：{e}"))?;
            Ok(if rd.next().is_some() { DstKind::NonEmptyDir } else { DstKind::EmptyDir })
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // 最近的已存在祖先必须是目录，避免把目标建在一个普通文件下面
            let mut cur = dst.parent();
            while let Some(p) = cur {
                match std::fs::symlink_metadata(p) {
                    Ok(md) if md.is_dir() => break,
                    Ok(_) => return Err(format!("目标路径的上级不是目录：{}", p.display())),
                    Err(_) => cur = p.parent(),
                }
            }
            Ok(DstKind::Missing)
        }
        Err(e) => Err(format!("无法检查目标目录：{e}")),
    }
}

/// 规范化迁移目标目录：在用户选择的父目录后自动追加程序名；末尾已有同名段时先去重再追加一次。
/// 例如 Nomo + D:\rust → D:\rust\Nomo；D:\RUST\Nomo\Nomo → D:\RUST\Nomo。目录不存在时自动创建。
pub fn normalize_target_path(program_name: &str, raw: &str) -> std::result::Result<(String, bool, String), String> {
    let folder = sanitize_folder_name(program_name);
    let cleaned = util::norm_path(raw.trim().trim_matches('"'));
    let b = cleaned.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
        return Err("请选择或填写以盘符开头的绝对目录，例如 D:\\rust".into());
    }
    let drive = &cleaned[..2];
    let rest = cleaned[3..].trim_matches('\\');
    let mut parts: Vec<String> = Vec::new();
    for part in rest.split('\\').filter(|s| !s.is_empty()) {
        if part == "." || part == ".." { return Err("目标目录包含无效的路径片段".into()); }
        if part.chars().any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') || c.is_control()) {
            return Err("目标目录包含 Windows 不允许的字符".into());
        }
        parts.push(part.to_string());
    }
    // 去重：连续/末尾出现同名程序目录时折叠为单个
    while parts.last().map(|s| s.eq_ignore_ascii_case(&folder)).unwrap_or(false) { parts.pop(); }
    parts.push(folder.clone());
    let target = valid_target_path(&format!("{}\\{}", drive, parts.join("\\")))?;
    let p = Path::new(&target);
    let created = match std::fs::symlink_metadata(p) {
        Ok(md) => {
            if is_reparse_point(&md) { return Err("目标路径是符号链接或目录联结，不能作为安装目录".into()); }
            if !md.is_dir() { return Err("目标路径已存在且不是目录".into()); }
            false
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // 最近的已存在祖先必须是目录，避免把目标建在一个普通文件下面
            let mut cur = p.parent();
            while let Some(a) = cur {
                match std::fs::symlink_metadata(a) {
                    Ok(md) if md.is_dir() => break,
                    Ok(_) => return Err(format!("目标路径的上级不是目录：{}", a.display())),
                    Err(_) => cur = a.parent(),
                }
            }
            std::fs::create_dir_all(p).map_err(|e| format!("自动创建目标目录失败（{}）：{e}", p.display()))?;
            true
        }
        Err(e) => return Err(format!("无法检查目标目录：{e}")),
    };
    Ok((target, created, folder))
}

fn sanitize_folder_name(name: &str) -> String {
    let cleaned: String = name.chars().map(|c| if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() { '_' } else { c }).collect();
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']).trim();
    if trimmed.is_empty() { "app".into() } else { trimmed.to_string() }
}

fn unique_sibling(path: &Path, tag: &str) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "item".into());
    for n in 0..1000u32 {
        let cand = parent.join(format!("{}.stackdeck-{}-{}-{}", name, tag, std::process::id(), n));
        if !cand.exists() { return cand; }
    }
    parent.join(format!("{}.stackdeck-{}-{}", name, tag, util::now_unix()))
}

/// 保留文件/目录的 Windows 时间与属性（创建时间、访问时间、修改时间，以及只读/隐藏/系统/存档等），
/// 跨卷复制后让目标目录与原安装目录保持一致。
#[cfg(windows)]
fn preserve_metadata(from: &Path, to: &Path) -> std::result::Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, SetFileAttributesW, SetFileTime};
    let md = std::fs::symlink_metadata(from).map_err(|e| format!("读取源文件元数据失败（{}）：{e}", from.display()))?;
    let wide = |p: &Path| -> Vec<u16> { p.as_os_str().encode_wide().chain(Some(0)).collect() };
    let wto = wide(to);
    let attrs = md.file_attributes();
    // FILE_WRITE_ATTRIBUTES = 0x100；共享读写删除；OPEN_EXISTING = 3；FILE_FLAG_BACKUP_SEMANTICS = 0x02000000
    let handle = unsafe {
        CreateFileW(wto.as_ptr(), 0x100, 0x7, std::ptr::null(), 3, 0x02000000, std::ptr::null_mut())
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(format!("打开目标路径以恢复时间失败（{}）：{}", to.display(), std::io::Error::last_os_error()));
    }
    let ft = |t: u64| FILETIME { dwLowDateTime: (t & 0xFFFF_FFFF) as u32, dwHighDateTime: (t >> 32) as u32 };
    let creation = ft(md.creation_time());
    let access = ft(md.last_access_time());
    let write = ft(md.last_write_time());
    let ok_time = unsafe { SetFileTime(handle, &creation, &access, &write) };
    unsafe { CloseHandle(handle); }
    if ok_time == 0 {
        return Err(format!("恢复目标时间戳失败（{}）：{}", to.display(), std::io::Error::last_os_error()));
    }
    if unsafe { SetFileAttributesW(wto.as_ptr(), attrs) } == 0 {
        return Err(format!("恢复目标属性失败（{}）：{}", to.display(), std::io::Error::last_os_error()));
    }
    Ok(())
}

#[cfg(not(windows))]
fn preserve_metadata(from: &Path, to: &Path) -> std::result::Result<(), String> {
    let md = std::fs::symlink_metadata(from).map_err(|e| format!("读取源文件元数据失败：{e}"))?;
    std::fs::set_permissions(to, md.permissions()).map_err(|e| format!("恢复目标权限失败：{e}"))
}

fn copy_verify(src: &Path, dst: &Path, progress: &mut dyn FnMut(MigrateProgress)) -> std::result::Result<(u64, TreeScan), String> {
    let scan = scan_tree(src)?;
    std::fs::create_dir_all(dst).map_err(|e| format!("创建临时目录失败：{e}"))?;
    for d in &scan.dirs {
        std::fs::create_dir_all(dst.join(d)).map_err(|e| format!("创建目录失败（{}）：{e}", d.display()))?;
    }
    let total_files = scan.files.len() as u64;
    let total_bytes = scan.total.max(1);
    let mut done_bytes = 0u64;
    for (idx, (rel, size)) in scan.files.iter().enumerate() {
        let from = src.join(rel);
        let to = dst.join(rel);
        if let Some(par) = to.parent() { std::fs::create_dir_all(par).map_err(|e| format!("创建目录失败（{}）：{e}", par.display()))?; }
        std::fs::copy(&from, &to).map_err(|e| format!("复制失败（{}）：{e}", rel.display()))?;
        let md = std::fs::metadata(&to).map_err(|e| format!("读取复制结果失败（{}）：{e}", rel.display()))?;
        if md.len() != *size {
            return Err(format!("复制后文件大小不一致：{}（期望 {}，实际 {}）", rel.display(), size, md.len()));
        }
        let h1 = util::sha256_file(&from).map_err(|e| format!("计算源文件哈希失败（{}）：{e}", rel.display()))?;
        let h2 = util::sha256_file(&to).map_err(|e| format!("计算目标文件哈希失败（{}）：{e}", rel.display()))?;
        if h1 != h2 {
            return Err(format!("复制后哈希校验失败：{}", rel.display()));
        }
        preserve_metadata(&from, &to)?;
        done_bytes += *size;
        let pct = 12 + ((done_bytes.min(total_bytes) * 58) / total_bytes) as u32;
        progress(MigrateProgress::new(pct, "复制文件", format!("{}/{} 个文件 · {} · 已校验 SHA-256", idx + 1, total_files, util::human_size(done_bytes))));
    }
    // 目录元数据在子文件全部写完后按“从深到浅”恢复，避免创建子项时刷新目录修改时间
    let mut dirs = scan.dirs.clone();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    for d in &dirs { preserve_metadata(&src.join(d), &dst.join(d))?; }
    preserve_metadata(src, dst)?;
    progress(MigrateProgress::new(70, "校验文件", format!("{} 个文件全部通过大小、SHA-256 校验，时间与属性已保留", total_files)));
    Ok((total_files, scan))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MoveMode { SameVolume, CrossVolume }

#[derive(Clone, Debug)]
struct MoveState {
    src: PathBuf,
    dst: PathBuf,
    mode: MoveMode,
    backup: Option<PathBuf>,
    existing_empty_dst: bool,
    /// 目标原本非空时整体改名备份，成功后再清理；失败/回滚时恢复
    dst_backup: Option<PathBuf>,
    moved_files: u64,
}

fn forward_move(src: &Path, dst: &Path, progress: &mut dyn FnMut(MigrateProgress)) -> std::result::Result<MoveState, String> {
    forward_move_with_mode(src, dst, same_drive(src, dst), false, progress)
}

fn restore_dst_after_failure(dst: &Path, existing_empty_dst: bool, dst_backup: &Option<PathBuf>) {
    if let Some(backup) = dst_backup {
        if dst.exists() { let _ = std::fs::remove_dir_all(dst); }
        if backup.exists() { let _ = std::fs::rename(backup, dst); }
    } else if existing_empty_dst && !dst.exists() {
        let _ = std::fs::create_dir_all(dst);
    }
}

fn forward_move_with_mode(src: &Path, dst: &Path, same_vol: bool, allow_overwrite: bool, progress: &mut dyn FnMut(MigrateProgress)) -> std::result::Result<MoveState, String> {
    let dst_kind = inspect_dst(dst)?;
    if dst_kind == DstKind::NonEmptyDir && !allow_overwrite {
        return Err("目标目录已存在且不是空的（需要用户确认覆盖）".into());
    }
    let existing_empty_dst = dst_kind == DstKind::EmptyDir;
    let scan = scan_tree(src)?;
    let moved_files = scan.files.len() as u64;
    // 非空目标先整体原子改名备份，绝不直接删除；后续任何一步失败都能恢复
    let mut dst_backup: Option<PathBuf> = None;
    if dst_kind == DstKind::NonEmptyDir {
        progress(MigrateProgress::new(8, "备份目标", "目标目录非空，先把原目标目录整体改名备份"));
        let backup = unique_sibling(dst, "dstold");
        if let Err(e) = std::fs::rename(dst, &backup) { return Err(format!("备份原目标目录失败：{e}")); }
        dst_backup = Some(backup);
    }
    if same_vol {
        progress(MigrateProgress::new(30, "移动文件", "同卷，使用原子重命名"));
        if existing_empty_dst {
            if let Err(e) = std::fs::remove_dir(dst) { restore_dst_after_failure(dst, existing_empty_dst, &dst_backup); return Err(format!("无法替换空的目标目录：{e}")); }
        }
        if let Err(e) = std::fs::rename(src, dst) {
            restore_dst_after_failure(dst, existing_empty_dst, &dst_backup);
            return Err(format!("同卷改名失败：{e}"));
        }
        progress(MigrateProgress::new(70, "校验文件", format!("{} 个文件已原子移动到新目录", moved_files)));
        return Ok(MoveState { src: src.to_path_buf(), dst: dst.to_path_buf(), mode: MoveMode::SameVolume, backup: None, existing_empty_dst, dst_backup, moved_files });
    }
    // 跨卷：复制到目标同卷的临时目录，逐文件校验后再换位
    progress(MigrateProgress::new(12, "复制文件", "跨卷，先复制到临时目录并逐文件校验哈希与元数据"));
    if let Some(par) = dst.parent() { if let Err(e) = std::fs::create_dir_all(par) { restore_dst_after_failure(dst, existing_empty_dst, &dst_backup); return Err(format!("创建目标父目录失败：{e}")); } }
    let staging = unique_sibling(dst, "tmp");
    let copy_result = copy_verify(src, &staging, progress);
    let (files, _) = match copy_result {
        Ok(v) => v,
        Err(e) => { let _ = std::fs::remove_dir_all(&staging); restore_dst_after_failure(dst, existing_empty_dst, &dst_backup); return Err(e); }
    };
    if existing_empty_dst {
        if let Err(e) = std::fs::remove_dir(dst) {
            let _ = std::fs::remove_dir_all(&staging);
            restore_dst_after_failure(dst, existing_empty_dst, &dst_backup);
            return Err(format!("无法替换空的目标目录：{e}"));
        }
    }
    if let Err(e) = std::fs::rename(&staging, dst) {
        let _ = std::fs::remove_dir_all(&staging);
        restore_dst_after_failure(dst, existing_empty_dst, &dst_backup);
        return Err(format!("临时目录换位到目标失败：{e}"));
    }
    // 源目录先改名备份（同卷原子），全部完成后再清理；这样验证期间源文件不会被提前删除
    let backup = unique_sibling(src, "old");
    if let Err(e) = std::fs::rename(src, &backup) {
        let _ = std::fs::remove_dir_all(dst);
        restore_dst_after_failure(dst, existing_empty_dst, &dst_backup);
        return Err(format!("保留源目录备份失败：{e}"));
    }
    progress(MigrateProgress::new(72, "移动文件", format!("{} 个文件已就位，源目录已改名备份", files)));
    Ok(MoveState { src: src.to_path_buf(), dst: dst.to_path_buf(), mode: MoveMode::CrossVolume, backup: Some(backup), existing_empty_dst, dst_backup, moved_files: files })
}

fn rollback_move(state: &MoveState) -> Vec<String> {
    let mut errs = Vec::new();
    match state.mode {
        MoveMode::SameVolume => {
            if state.dst.exists() {
                if state.src.exists() { errs.push(format!("回滚时原位置已被占用：{}", state.src.display())); }
                else if let Err(e) = std::fs::rename(&state.dst, &state.src) { errs.push(format!("回滚改名失败（{} → {}）：{e}", state.dst.display(), state.src.display())); }
            } else {
                errs.push(format!("回滚时新目录已不存在：{}", state.dst.display()));
            }
        }
        MoveMode::CrossVolume => {
            if let Some(backup) = &state.backup {
                if backup.exists() {
                    if state.src.exists() { errs.push(format!("回滚时原位置已被占用：{}", state.src.display())); }
                    else if let Err(e) = std::fs::rename(backup, &state.src) { errs.push(format!("回滚恢复源目录失败：{e}")); }
                } else {
                    errs.push(format!("源目录备份不存在：{}", backup.display()));
                }
            } else {
                errs.push("缺少源目录备份，无法回滚".into());
            }
            if state.dst.exists() {
                if let Err(e) = std::fs::remove_dir_all(&state.dst) { errs.push(format!("清理目标副本失败（{}）：{e}", state.dst.display())); }
            }
        }
    }
    // 恢复被覆盖的原目标目录（或原本存在的空目录）
    if let Some(dst_backup) = &state.dst_backup {
        if state.dst.exists() {
            if let Err(e) = std::fs::remove_dir_all(&state.dst) { errs.push(format!("清理新目标目录失败（{}）：{e}", state.dst.display())); }
        }
        if dst_backup.exists() {
            if let Err(e) = std::fs::rename(dst_backup, &state.dst) { errs.push(format!("恢复原目标目录失败（{}）：{e}", dst_backup.display())); }
        } else {
            errs.push(format!("原目标目录备份不存在：{}", dst_backup.display()));
        }
    } else if state.existing_empty_dst && !state.dst.exists() {
        let _ = std::fs::create_dir_all(&state.dst);
    }
    errs
}

#[cfg(windows)]
fn create_junction(link: &Path, target: &Path) -> std::result::Result<(), String> {
    let out = util::quiet_command("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .map_err(|e| format!("启动 mklink 失败：{e}"))?;
    if !out.status.success() {
        let msg = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        return Err(msg.trim().chars().take(300).collect());
    }
    if !link.exists() { return Err("mklink 已退出但没有创建出目录联结".into()); }
    Ok(())
}

#[cfg(not(windows))]
fn create_junction(_link: &Path, _target: &Path) -> std::result::Result<(), String> {
    Err("当前系统不支持目录联结".into())
}

fn remove_junction(link: &Path) -> std::result::Result<(), String> {
    if !link.exists() { return Ok(()); }
    std::fs::remove_dir(link).map_err(|e| format!("移除目录联结失败（{}）：{e}", link.display()))
}

fn rewrite_shortcut(lnk: &str, old_dir: &str, new_dir: &str, new_target: &str) -> std::result::Result<(), String> {
    let ps = format!(
        "$ErrorActionPreference='Stop'; $old='{old}'; $new='{new}'; $s=(New-Object -ComObject WScript.Shell).CreateShortcut('{p}'); $s.TargetPath='{t}'; foreach ($prop in @('WorkingDirectory','IconLocation')) {{ $v=$s.$prop; if ($v -and $v.IndexOf($old,[StringComparison]::OrdinalIgnoreCase) -ge 0) {{ $s.$prop=[regex]::Replace($v,[regex]::Escape($old),$new.Replace('$','$$'),[System.Text.RegularExpressions.RegexOptions]::IgnoreCase) }} }}; $s.Save()",
        old = old_dir.replace('\'', "''"),
        new = new_dir.replace('\'', "''"),
        p = lnk.replace('\'', "''"),
        t = new_target.replace('\'', "''")
    );
    let out = util::quiet_powershell(&ps).output().map_err(|e| format!("启动 PowerShell 失败：{e}"))?;
    if out.status.success() { Ok(()) } else {
        let msg = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        Err(msg.trim().chars().take(300).collect())
    }
}

fn restore_refs(written: &[Reference], source_dir: &str, target_dir: &str) -> Vec<String> {
    let mut errs = Vec::new();
    for r in written.iter().rev() {
        match r.kind.as_str() {
            "uninstall" | "app_paths" | "service" | "run" | "env" => {
                if let Err(e) = registry::set_str(&r.root, &r.path, &r.name, &r.value) {
                    errs.push(format!("恢复注册表值失败（{}）：{e}", r.location));
                }
            }
            "shortcut" => {
                if let Err(e) = rewrite_shortcut(&r.location, target_dir, source_dir, &r.value) {
                    errs.push(format!("恢复快捷方式失败（{}）：{e}", r.location));
                }
            }
            _ => {}
        }
    }
    errs
}

fn rollback_all(state: &MoveState, written: &[Reference], junction_created: bool) -> Vec<String> {
    let mut errs = Vec::new();
    if junction_created {
        if let Err(e) = remove_junction(&state.src) { errs.push(e); }
    }
    let src_s = state.src.to_string_lossy().to_string();
    let dst_s = state.dst.to_string_lossy().to_string();
    errs.extend(restore_refs(written, &src_s, &dst_s));
    errs.extend(rollback_move(state));
    errs
}

/// 评估一个程序能不能搬
pub fn assess(program_name: &str, target_root: &str) -> std::result::Result<Assessment, String> {
    let programs = inventory::list_programs()?;
    let p = programs.iter()
        .find(|x| x.name.eq_ignore_ascii_case(program_name))
        .ok_or_else(|| format!("找不到程序：{}", program_name))?;

    let source = util::norm_path(&p.install_location);
    let target = match valid_target_path(target_root) {
        Ok(t) => t,
        Err(e) => {
            let shown = util::norm_path(target_root);
            let mut blockers = vec![e];
            if source.is_empty() || !Path::new(&source).is_dir() { blockers.push("没有可用的安装目录".into()); }
            return Ok(Assessment {
                program: p.name.clone(), source, target: shown, size: 0, feasibility: Feasibility::Blocked,
                reasons: Vec::new(), blockers, references: Vec::new(), needs_restart: false, needs_admin: false, target_non_empty: false,
            });
        }
    };
    let src_path = Path::new(&source);
    let tgt_path = Path::new(&target);
    let mut reasons = Vec::new();
    let mut blockers = Vec::new();
    let mut needs_restart = false;
    let mut needs_admin = false;

    // 1) 源目录必须存在且不是系统目录
    if source.is_empty() || !src_path.is_dir() {
        blockers.push("没有可用的安装目录".into());
    } else {
        if is_protected_source(&source) {
            blockers.push("这是系统或磁盘根目录，不能整体迁移".into());
        }
        match scan_tree(src_path) {
            Ok(s) => {
                // 2) 目标盘空间（同卷改名不需要额外空间）
                if !same_drive(src_path, tgt_path) {
                    if let Some(free) = free_space_for(&target) {
                        if free < s.total {
                            blockers.push(format!("目标盘空间不够：需要 {}，可用 {}", util::human_size(s.total), util::human_size(free)));
                        }
                    }
                }
            }
            Err(e) => blockers.push(e),
        }
    }
    // 3) 源与目标不能相同或互相包含
    if util::path_starts_with(&target, &source) || util::path_starts_with(&source, &target) {
        blockers.push("目标目录与现有目录重叠".into());
    }
    // 4) 目标目录可以不存在、为空目录，或已存在且非空（非空时迁移前由前端弹窗确认覆盖；原目标内容会先备份，失败自动恢复）
    let mut target_non_empty = false;
    match inspect_dst(tgt_path) {
        Ok(DstKind::NonEmptyDir) => {
            target_non_empty = true;
            reasons.push("目标目录已存在且不为空；迁移时会弹窗确认是否覆盖，原目标内容会先整体备份，失败自动恢复".into());
        }
        Ok(_) => {}
        Err(e) => blockers.push(e),
    }
    // 5) MSI 安装
    let us = p.uninstall_string.to_lowercase();
    if us.contains("msiexec") || p.provenance == Some(Provenance::Msi) {
        blockers.push("MSI 安装：搬走之后 Windows Installer 找不到安装源".into());
    }
    // 6) 商店包
    if p.provenance == Some(Provenance::Store) {
        blockers.push("商店应用由系统通道管理，不能这样搬".into());
    }
    // 7) 服务
    let services = services_pointing_to(&source);
    if !services.is_empty() {
        needs_restart = true;
        reasons.push(format!("带 {} 个系统服务，改写服务路径后需要重启", services.len()));
    }
    // 8) 正在运行（执行前会结束占用进程）
    if inventory::is_running(p) {
        reasons.push("程序正在运行，迁移前会先结束占用进程".into());
    }
    // 9) 权限：写 HKLM / Program Files 需要管理员
    if is_admin_only_dir(src_path) || is_admin_only_dir(tgt_path) {
        needs_admin = true;
    }
    let size = dir_total_size(src_path);
    let references = if src_path.is_dir() { collect_references(p, &source) } else { Vec::new() };
    if references.iter().any(|r| r.root.eq_ignore_ascii_case("HKLM")) || references.iter().any(|r| r.kind == "service") {
        needs_admin = true;
    }
    if needs_admin && !crate::elevation::is_elevated() {
        blockers.push("需要以管理员身份运行 StackDeck 才能改写 HKLM 或 Program Files".into());
    }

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
        target_non_empty,
    })
}

fn dir_total_size(dir: &Path) -> u64 {
    scan_tree(dir).map(|s| s.total).unwrap_or(0)
}

fn free_space_for(target: &str) -> Option<u64> {
    let drive = target.chars().next()?;
    if !drive.is_ascii_alphabetic() { return None; }
    util::free_space(&format!("{}:\\", drive))
}

/* ───────────────────────── 执行迁移 ───────────────────────── */

/// 执行：安全搬文件 → 改引用 → 校验 → 失败自动回滚
pub fn execute_with_progress(a: &Assessment, opts: &MigrateOptions, progress: &mut dyn FnMut(MigrateProgress)) -> MigrateResult {
    let mut res = MigrateResult::default();
    let src = PathBuf::from(&a.source);
    let dst = PathBuf::from(&a.target);

    progress(MigrateProgress::new(5, "检查目录", "重新确认源目录与目标目录状态"));
    if !src.is_dir() {
        res.error = Some("源目录不存在或不是目录".into());
        return res;
    }
    let dst_kind = match inspect_dst(&dst) {
        Ok(k) => k,
        Err(e) => { res.error = Some(e); return res; }
    };
    if dst_kind == DstKind::NonEmptyDir && !opts.overwrite {
        res.error = Some("目标目录已存在且不是空的；需要用户确认覆盖后才能迁移".into());
        return res;
    }

    let state = match forward_move_with_mode(&src, &dst, same_drive(&src, &dst), opts.overwrite, progress) {
        Ok(s) => s,
        Err(e) => {
            res.error = Some(format!("搬文件失败：{e}；源目录未改动"));
            return res;
        }
    };
    res.moved_files = state.moved_files;
    res.log.push(format!("搬走 {} 个文件到 {}", state.moved_files, a.target));

    // 改写引用：任何一处失败都整体回滚
    let total_refs = a.references.len().max(1);
    progress(MigrateProgress::new(74, "改写引用", format!("共 {} 处引用待处理", a.references.len())));
    let mut written: Vec<Reference> = Vec::new();
    let mut failure: Option<String> = None;
    for (idx, r) in a.references.iter().enumerate() {
        let Some(newv) = replace_path_ci(&r.value, &a.source, &a.target) else {
            res.log.push(format!("跳过未匹配的引用：{}", r.location));
            continue;
        };
        let step_pct = 74 + (((idx + 1) as u32 * 11) / total_refs as u32).min(85);
        let step_detail = format!("{}/{} · {}", idx + 1, a.references.len(), r.kind);
        match r.kind.as_str() {
            "uninstall" | "app_paths" | "service" | "run" | "env" => {
                if r.root.is_empty() || r.path.is_empty() {
                    failure = Some(format!("引用缺少注册表位置：{}", r.location));
                    break;
                }
                match registry::set_str(&r.root, &r.path, &r.name, &newv) {
                    Ok(()) => {
                        let back = registry::get_str(&r.root, &r.path, &r.name);
                        if back.as_deref() == Some(newv.as_str()) {
                            written.push(r.clone());
                            res.rewritten += 1;
                        } else {
                            // 写入后读回不一致：尽量恢复旧值后再走回滚
                            let _ = registry::set_str(&r.root, &r.path, &r.name, &r.value);
                            failure = Some(format!("注册表改写后回读不一致：{}", r.location));
                            break;
                        }
                    }
                    Err(e) => { failure = Some(format!("改写注册表失败（{}）：{e}", r.location)); break; }
                }
            }
            "shortcut" => {
                match rewrite_shortcut(&r.location, &a.source, &a.target, &newv) {
                    Ok(()) => {
                        let ok = read_lnk_target(Path::new(&r.location))
                            .map(|t| t.eq_ignore_ascii_case(&newv))
                            .unwrap_or(false);
                        if ok {
                            written.push(r.clone());
                            res.rewritten += 1;
                        } else {
                            let _ = rewrite_shortcut(&r.location, &a.target, &a.source, &r.value);
                            failure = Some(format!("快捷方式改写后核对不一致：{}", r.location));
                            break;
                        }
                    }
                    Err(e) => { failure = Some(format!("改写快捷方式失败（{}）：{e}", r.location)); break; }
                }
            }
            _ => {}
        }
        progress(MigrateProgress::new(step_pct, "改写引用", step_detail));
    }

    let mut junction_created = false;
    if failure.is_none() && opts.keep_junction {
        progress(MigrateProgress::new(88, "创建联结", format!("把旧路径留给新目录：{}", a.source)));
        match create_junction(&src, &dst) {
            Ok(()) => {
                junction_created = true;
                res.junction_created = true;
                res.log.push(format!("已创建旧路径目录联结：{} → {}", a.source, a.target));
            }
            Err(e) => {
                res.log.push(format!("旧路径目录联结创建失败（引用已指向新位置）：{e}"));
            }
        }
    }

    if let Some(msg) = failure {
        progress(MigrateProgress::new(92, "回滚", "迁移未完成，正在恢复文件与引用"));
        let errs = rollback_all(&state, &written, junction_created);
        if errs.is_empty() {
            res.rolled_back = true;
            res.log.push("已自动回滚：文件与引用已恢复原位".into());
            res.error = Some(format!("{msg}；已自动回滚到原位置"));
        } else {
            res.log.push(format!("回滚存在问题：{}", errs.join("；")));
            res.error = Some(format!("{msg}；回滚存在问题：{}", errs.join("；")));
        }
        res.ok = false;
        return res;
    }

    // 跨卷：全部完成后再清理源目录备份
    if let Some(backup) = &state.backup {
        match std::fs::remove_dir_all(backup) {
            Ok(()) => res.log.push("已清理源目录备份".into()),
            Err(e) => res.log.push(format!("源目录备份清理失败（可稍后手动删除 {}）：{e}", backup.display())),
        }
    }
    // 覆盖迁移成功后，再清理原目标目录备份
    if let Some(dst_backup) = &state.dst_backup {
        match std::fs::remove_dir_all(dst_backup) {
            Ok(()) => res.log.push("已清理被覆盖的原目标目录备份".into()),
            Err(e) => res.log.push(format!("原目标目录备份清理失败（可稍后手动删除 {}）：{e}", dst_backup.display())),
        }
    }

    progress(MigrateProgress::new(97, "核对结果", "文件内容、时间属性与引用均已核对通过"));
    res.ok = true;
    res.log.push(format!("迁移完成：{} → {}", a.source, a.target));
    res
}

pub fn execute(a: &Assessment, opts: &MigrateOptions) -> MigrateResult {
    execute_with_progress(a, opts, &mut |_| {})
}

/* ───────────────────────── 自检 ───────────────────────── */

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("stackdeck-migrate-{}-{}-{}", tag, std::process::id(), util::now_unix()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn sample_assessment(src: &Path, dst: &Path, refs: Vec<Reference>) -> Assessment {
        Assessment {
            program: "Fixture".into(), source: util::norm_path(&src.to_string_lossy()), target: util::norm_path(&dst.to_string_lossy()),
            size: 0, feasibility: Feasibility::Ok, reasons: Vec::new(), blockers: Vec::new(), references: refs, needs_restart: false, needs_admin: false, target_non_empty: false,
        }
    }

    #[test]
    fn path_replace_respects_boundaries_and_case() {
        let v = r#""c:\program files\Arke\unins000.exe" /S"#;
        assert_eq!(replace_path_ci(v, r"C:\Program Files\Arke", r"D:\RUST\Arke").as_deref(), Some(r#""D:\RUST\Arke\unins000.exe" /S"#));
        assert_eq!(replace_path_ci(r"C:\Program Files\ArkeTools\x.exe", r"C:\Program Files\Arke", r"D:\X"), None);
        assert_eq!(replace_path_ci(r"C:\Program Files\Arke", r"C:\Program Files\Arke", r"D:\X").as_deref(), Some(r"D:\X"));
        assert!(contains_path(r"C:\Program Files\Arke\", r"C:\Program Files\Arke"));
    }

    #[test]
    fn program_key_uses_double_colon() {
        let (root, path) = split_program_key(r"HKCU::SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{GUID}_is1").unwrap();
        assert_eq!(root, "HKCU");
        assert_eq!(path, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{GUID}_is1");
    }

    #[test]
    fn non_empty_destination_is_refused_without_deleting_it() {
        let base = temp_root("dst");
        let src = base.join("src");
        let dst = base.join("dst");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::write(src.join("app.exe"), b"app").unwrap();
        std::fs::write(src.join("sub").join("data.bin"), b"data").unwrap();
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(dst.join("keep.txt"), b"user-data").unwrap();

        let a = sample_assessment(&src, &dst, Vec::new());
        let r = execute(&a, &MigrateOptions { keep_junction: false, overwrite: false });
        assert!(!r.ok);
        assert!(r.error.unwrap_or_default().contains("不是空的"), "must explain non-empty destination");
        assert_eq!(std::fs::read(dst.join("keep.txt")).unwrap(), b"user-data");
        assert_eq!(std::fs::read(src.join("app.exe")).unwrap(), b"app");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn same_volume_move_and_failed_ref_rolls_back_completely() {
        let base = temp_root("rollback");
        let src = base.join("src");
        let dst = base.join("dst");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::write(src.join("app.exe"), b"app-bytes").unwrap();
        std::fs::write(src.join("sub").join("data.bin"), b"data-bytes").unwrap();
        // 这条引用写到不存在的根键，必然失败，用来验证搬完文件后的自动回滚
        let bad_value = format!("{}\\app.exe", util::norm_path(&src.to_string_lossy()));
        let refs = vec![Reference {
            kind: "uninstall".into(), location: r"NO_SUCH_ROOT\Software\X\DisplayIcon".into(), value: bad_value,
            root: "NO_SUCH_ROOT".into(), path: r"Software\X".into(), name: "DisplayIcon".into(),
        }];
        let a = sample_assessment(&src, &dst, refs);
        let r = execute_with_progress(&a, &MigrateOptions { keep_junction: false, overwrite: false }, &mut |_| {});
        assert!(!r.ok, "invalid registry root must fail the migration");
        assert!(r.rolled_back, "files must roll back: {:?}", r.error);
        assert!(!dst.exists(), "new directory must be gone after rollback");
        assert_eq!(std::fs::read(src.join("app.exe")).unwrap(), b"app-bytes");
        assert_eq!(std::fs::read(src.join("sub").join("data.bin")).unwrap(), b"data-bytes");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn same_volume_success_moves_tree_and_keeps_content() {
        let base = temp_root("ok");
        let src = base.join("src");
        let dst = base.join("dst");
        std::fs::create_dir_all(src.join("empty")).unwrap();
        std::fs::write(src.join("app.exe"), b"app-bytes").unwrap();
        let a = sample_assessment(&src, &dst, Vec::new());
        let r = execute_with_progress(&a, &MigrateOptions { keep_junction: false, overwrite: false }, &mut |_| {});
        assert!(r.ok, "migration should succeed: {:?}", r.error);
        assert!(!src.exists());
        assert_eq!(std::fs::read(dst.join("app.exe")).unwrap(), b"app-bytes");
        assert!(dst.join("empty").is_dir());
        assert_eq!(r.moved_files, 1);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn copy_verify_copies_and_hashes() {
        let base = temp_root("copy");
        let src = base.join("src");
        let dst = base.join("copy");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::write(src.join("a.txt"), b"hello").unwrap();
        std::fs::write(src.join("sub").join("b.bin"), &[1u8, 2, 3, 4]).unwrap();
        let (n, scan) = copy_verify(&src, &dst, &mut |_| {}).unwrap();
        assert_eq!(n, 2);
        assert_eq!(scan.files.len(), 2);
        assert_eq!(std::fs::read(dst.join("a.txt")).unwrap(), b"hello");
        assert_eq!(std::fs::read(dst.join("sub").join("b.bin")).unwrap(), &[1u8, 2, 3, 4]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cross_volume_path_keeps_source_backup_and_rolls_back_cleanly() {
        let base = temp_root("cross");
        let src = base.join("src");
        let dst = base.join("dst");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::write(src.join("app.exe"), b"app-bytes").unwrap();
        std::fs::write(src.join("sub").join("data.bin"), b"data-bytes").unwrap();
        let state = forward_move_with_mode(&src, &dst, false, false, &mut |_| {}).unwrap();
        assert_eq!(state.mode, MoveMode::CrossVolume);
        // 复制校验完成后目标就位，源目录被改名备份而不是直接删除
        assert!(!src.exists(), "source path should be vacated");
        assert!(dst.join("app.exe").is_file());
        assert!(state.backup.as_ref().map(|b| b.is_dir()).unwrap_or(false), "source backup must exist");
        let errs = rollback_move(&state);
        assert!(errs.is_empty(), "rollback errors: {errs:?}");
        assert!(src.join("app.exe").is_file());
        assert_eq!(std::fs::read(src.join("sub").join("data.bin")).unwrap(), b"data-bytes");
        assert!(!dst.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(windows)]
    #[test]
    fn junction_create_and_remove_with_spaces() {
        let base = temp_root("junction");
        let src = base.join("old dir");
        let dst = base.join("new dir");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("keep.txt"), b"keep").unwrap();
        // 模拟真实顺序：先把源目录搬到新位置、旧路径空出来，再在旧路径建联结
        std::fs::rename(&src, &dst).unwrap();
        create_junction(&src, &dst).unwrap();
        assert_eq!(std::fs::read(src.join("keep.txt")).unwrap(), b"keep");
        remove_junction(&src).unwrap();
        assert!(!src.exists());
        assert!(dst.join("keep.txt").is_file(), "removing junction must not delete target contents");
        let _ = std::fs::remove_dir_all(&base);
    }
    #[test]
    fn normalize_target_appends_program_name_dedupes_and_creates() {
        let base = temp_root("normalize");
        let parent = base.join("RUST");
        let (t1, created1, folder) = normalize_target_path("Nomo", &parent.to_string_lossy()).unwrap();
        assert_eq!(folder, "Nomo");
        assert_eq!(t1, util::norm_path(&parent.join("Nomo").to_string_lossy()));
        assert!(created1);
        assert!(Path::new(&t1).is_dir(), "target directory must be auto-created");
        let nested = parent.join("Nomo").join("Nomo");
        let (t2, created2, _) = normalize_target_path("Nomo", &nested.to_string_lossy()).unwrap();
        assert_eq!(t2, t1, "repeated trailing program names must collapse");
        assert!(!created2);
        let (t3, _, _) = normalize_target_path("Nomo", &t1).unwrap();
        assert_eq!(t3, t1);
        std::fs::write(base.join("File.txt"), b"x").unwrap();
        let bad = normalize_target_path("Nomo", &base.join("File.txt").to_string_lossy()).unwrap_err();
        assert!(bad.contains("不是目录"), "file target must be rejected: {bad}");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn non_empty_destination_overwrites_when_confirmed_and_restores_on_failure() {
        let base = temp_root("overwrite");
        let src = base.join("src");
        let dst = base.join("dst");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::write(src.join("app.exe"), b"new-app").unwrap();
        std::fs::write(src.join("sub").join("lib.dll"), b"new-lib").unwrap();
        std::fs::create_dir_all(dst.join("old")).unwrap();
        std::fs::write(dst.join("keep.txt"), b"old-data").unwrap();
        std::fs::write(dst.join("old").join("legacy.bin"), b"legacy").unwrap();
        let a = sample_assessment(&src, &dst, Vec::new());
        let r = execute(&a, &MigrateOptions { keep_junction: false, overwrite: true });
        assert!(r.ok, "overwrite migration should succeed: {:?}", r.error);
        assert!(!src.exists());
        assert_eq!(std::fs::read(dst.join("app.exe")).unwrap(), b"new-app");
        assert_eq!(std::fs::read(dst.join("sub").join("lib.dll")).unwrap(), b"new-lib");
        assert!(!dst.join("keep.txt").exists(), "old target files must be replaced");
        assert!(!dst.join("old").exists());

        // 失败场景：覆盖搬迁后改写引用失败，原源目录和被覆盖的原目标目录都要恢复
        let src2 = base.join("src2");
        let dst2 = base.join("dst2");
        std::fs::create_dir_all(src2.join("sub")).unwrap();
        std::fs::write(src2.join("app.exe"), b"new-app-2").unwrap();
        std::fs::write(src2.join("sub").join("data.bin"), b"data-2").unwrap();
        std::fs::create_dir_all(&dst2).unwrap();
        std::fs::write(dst2.join("original.txt"), b"must-survive").unwrap();
        let bad_value = format!("{}\\app.exe", util::norm_path(&src2.to_string_lossy()));
        let refs = vec![Reference {
            kind: "uninstall".into(), location: r"NO_SUCH_ROOT\Software\X\DisplayIcon".into(), value: bad_value,
            root: "NO_SUCH_ROOT".into(), path: r"Software\X".into(), name: "DisplayIcon".into(),
        }];
        let a2 = sample_assessment(&src2, &dst2, refs);
        let r2 = execute(&a2, &MigrateOptions { keep_junction: false, overwrite: true });
        assert!(!r2.ok);
        assert!(r2.rolled_back, "files and references must roll back: {:?}", r2.error);
        assert_eq!(std::fs::read(src2.join("app.exe")).unwrap(), b"new-app-2");
        assert_eq!(std::fs::read(src2.join("sub").join("data.bin")).unwrap(), b"data-2");
        assert_eq!(std::fs::read(dst2.join("original.txt")).unwrap(), b"must-survive", "previous target contents must be restored");
        assert!(!dst2.join("app.exe").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cross_volume_copy_preserves_readonly_and_modified_time() {
        let base = temp_root("meta");
        let src = base.join("src");
        let dst = base.join("copy");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        let f = src.join("app.exe");
        std::fs::write(&f, b"meta-app").unwrap();
        let src_time = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
        let fh = std::fs::File::options().write(true).open(&f).unwrap();
        fh.set_times(std::fs::FileTimes::new().set_modified(src_time)).unwrap();
        drop(fh);
        let mut perms = std::fs::metadata(&f).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&f, perms).unwrap();
        copy_verify(&src, &dst, &mut |_| {}).unwrap();
        let sm = std::fs::metadata(&f).unwrap();
        let dm = std::fs::metadata(dst.join("app.exe")).unwrap();
        assert!(dm.permissions().readonly(), "readonly attribute must be preserved");
        let diff = dm.modified().unwrap().duration_since(sm.modified().unwrap()).unwrap_or_default().as_secs();
        assert!(diff <= 2, "modified time should be preserved within 2s, diff={diff}");
        assert!(dst.join("sub").is_dir());
        // 清理只读属性后删除测试目录
        let mut p = sm.permissions(); p.set_readonly(false); let _ = std::fs::set_permissions(&f, p);
        let mut p2 = dm.permissions(); p2.set_readonly(false); let _ = std::fs::set_permissions(dst.join("app.exe"), p2);
        let _ = std::fs::remove_dir_all(&base);
    }

}
