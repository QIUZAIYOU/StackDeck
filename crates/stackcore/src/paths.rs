//! 数据目录。
//!
//! 默认放在**安装目录**下的 `data`（跟程序一起走，卸载时清得干净）。
//! 用户可以改到别处：改动的结果记在一个固定的「指针文件」里，
//! 指针文件不能放在数据目录里（否则数据目录一换就找不到自己了）。
use std::path::{Path, PathBuf};

/// 指针文件：记录用户把数据目录改到了哪里。放在 LOCALAPPDATA，位置固定。
fn pointer_path() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(base).join("StackDeck").join("datadir.txt")
}

/// 安装目录（exe 所在目录）
pub fn install_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// 默认数据目录：安装目录下的 data
pub fn default_data_dir() -> PathBuf {
    install_dir().join("data")
}

/// 自定义的数据目录（用户改过才 Some）
pub fn custom_data_dir() -> Option<PathBuf> {
    let s = std::fs::read_to_string(pointer_path()).ok()?;
    let t = s.trim();
    if t.is_empty() { return None; }
    Some(PathBuf::from(t))
}

/// 生效的数据目录：环境变量 > 用户自定义 > 默认
pub fn data_dir() -> PathBuf {
    if let Ok(v) = std::env::var("STACKDECK_DATA") {
        if !v.trim().is_empty() { return PathBuf::from(v); }
    }
    custom_data_dir().unwrap_or_else(default_data_dir)
}

pub fn db_path() -> PathBuf { data_dir().join("db.json") }
pub fn traces_dir() -> PathBuf { data_dir().join("traces") }
pub fn snapshots_dir() -> PathBuf { data_dir().join("snapshots") }
pub fn logs_dir() -> PathBuf { data_dir().join("logs") }
pub fn quarantine_dir() -> PathBuf { data_dir().join("quarantine") }
fn repo_pointer_path() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(base).join("StackDeck").join("repo.txt")
}

pub fn custom_repo_dir() -> Option<PathBuf> {
    let s = std::fs::read_to_string(repo_pointer_path()).ok()?; let t = s.trim(); if t.is_empty() { None } else { Some(PathBuf::from(t)) }
}

pub fn repo_dir() -> PathBuf {
    if let Ok(v) = std::env::var("STACKDECK_REPO") { if !v.trim().is_empty() { return PathBuf::from(v); } }
    custom_repo_dir().unwrap_or_else(|| data_dir().join("repo"))
}

/// 把安装包仓库搬到新目录：先完整复制并核对文件数，再写指针，最后才删旧目录。
pub fn move_repo_dir(to: &str) -> MoveReport {
    let from = repo_dir(); let to_path = PathBuf::from(to.trim()); let from_s = from.to_string_lossy().to_string(); let to_s = to_path.to_string_lossy().to_string();
    let reject = |msg: &str| MoveReport { ok: false, from: from_s.clone(), to: to_s.clone(), moved_files: 0, moved_bytes: 0, error: Some(msg.to_string()) };
    if std::env::var("STACKDECK_REPO").map(|v| !v.trim().is_empty()).unwrap_or(false) { return reject("当前由 STACKDECK_REPO 环境变量固定仓库位置，不能从界面迁移"); }
    if to.trim().is_empty() || !to_path.is_absolute() { return reject("请填写绝对路径"); }
    if crate::util::norm_path(&to_s) == crate::util::norm_path(&from_s) { return MoveReport { ok: true, from: from_s, to: to_s, moved_files: 0, moved_bytes: 0, error: None }; }
    if crate::util::path_starts_with(&to_s, &from_s) || crate::util::path_starts_with(&from_s, &to_s) { return reject("目标目录和现在的位置重叠"); }
    if to_path.exists() { let empty = std::fs::read_dir(&to_path).map(|mut d| d.next().is_none()).unwrap_or(false); if !empty { return reject("目标目录里已经有东西了，请选一个空目录"); } }
    if let Err(e) = std::fs::create_dir_all(&to_path) { return reject(&format!("建不了目标目录：{e}")); }
    let (files, bytes) = match copy_tree(&from, &to_path) { Ok(v) => v, Err(e) => { let _ = std::fs::remove_dir_all(&to_path); return reject(&format!("复制失败：{e}")); } };
    let (src_files, _) = count_tree(&from); let (dst_files, _) = count_tree(&to_path);
    if src_files != dst_files { let _ = std::fs::remove_dir_all(&to_path); return reject(&format!("复制后文件数对不上：源 {src_files} 个，目标 {dst_files} 个")); }
    if let Some(par) = repo_pointer_path().parent() { let _ = std::fs::create_dir_all(par); }
    if let Err(e) = std::fs::write(repo_pointer_path(), &to_s) { return reject(&format!("写不了仓库位置指针：{e}")); }
    let _ = std::fs::remove_dir_all(&from);
    MoveReport { ok: true, from: from_s, to: to_s, moved_files: files, moved_bytes: bytes, error: None }
}

pub fn reset_repo_dir() -> MoveReport {
    let from = repo_dir(); let to = data_dir().join("repo"); let to_s = to.to_string_lossy().to_string();
    if crate::util::norm_path(&from.to_string_lossy()) == crate::util::norm_path(&to_s) { let _ = std::fs::remove_file(repo_pointer_path()); return MoveReport { ok: true, from: from.to_string_lossy().to_string(), to: to_s, moved_files: 0, moved_bytes: 0, error: None }; }
    if std::env::var("STACKDECK_REPO").map(|v| !v.trim().is_empty()).unwrap_or(false) { return MoveReport { ok: false, from: from.to_string_lossy().to_string(), to: to_s, moved_files: 0, moved_bytes: 0, error: Some("由环境变量固定，不能从界面重置".into()) }; }
    if to.exists() && std::fs::read_dir(&to).map(|mut d| d.next().is_some()).unwrap_or(false) { let _ = std::fs::remove_dir_all(&to); }
    let _ = std::fs::create_dir_all(&to); let (files, bytes) = match copy_tree(&from, &to) { Ok(v) => v, Err(e) => return MoveReport { ok: false, from: from.to_string_lossy().to_string(), to: to_s, moved_files: 0, moved_bytes: 0, error: Some(format!("复制失败：{e}")) } };
    let (src_files, _) = count_tree(&from); let (dst_files, _) = count_tree(&to); if src_files != dst_files { return MoveReport { ok: false, from: from.to_string_lossy().to_string(), to: to_s, moved_files: 0, moved_bytes: 0, error: Some("复制后文件数对不上，未切换位置".into()) }; }
    let _ = std::fs::remove_file(repo_pointer_path()); let _ = std::fs::remove_dir_all(&from);
    MoveReport { ok: true, from: from.to_string_lossy().to_string(), to: to_s, moved_files: files, moved_bytes: bytes, error: None }
}

pub fn ensure() -> std::io::Result<()> {
    for d in [data_dir(), traces_dir(), snapshots_dir(), logs_dir(), repo_dir()] {
        std::fs::create_dir_all(d)?;
    }
    Ok(())
}

/// 数据目录占用的空间
pub fn data_size() -> u64 {
    crate::util::dir_size(&data_dir())
}

/* ───────────────────── 改数据目录（带迁移） ───────────────────── */

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct MoveReport {
    pub ok: bool,
    pub from: String,
    pub to: String,
    pub moved_files: u64,
    pub moved_bytes: u64,
    pub error: Option<String>,
}

/// 把数据目录改到 `to`，并把现有数据搬过去。
/// - 目标非空则拒绝（避免覆盖别人的数据）
/// - 先复制，校验文件数一致，再写指针，最后删源
/// - 任何一步失败都保持原状
pub fn move_data_dir(to: &str) -> MoveReport {
    let from = data_dir();
    let to_path = PathBuf::from(to);
    let from_s = from.to_string_lossy().to_string();
    let to_s = to_path.to_string_lossy().to_string();
    let reject = |msg: &str| MoveReport {
        ok: false, from: from_s.clone(), to: to_s.clone(),
        moved_files: 0, moved_bytes: 0, error: Some(msg.to_string()),
    };

    if to.trim().is_empty() { return reject("目标目录是空的"); }
    if crate::util::path_starts_with(&to_s, &from_s) || crate::util::path_starts_with(&from_s, &to_s) {
        return reject("目标目录和现在的位置重叠");
    }
    if to_path.exists() {
        let empty = std::fs::read_dir(&to_path).map(|mut d| d.next().is_none()).unwrap_or(false);
        if !empty { return reject("目标目录里已经有东西了，请选一个空目录"); }
    }
    // 目标盘要放得下
    if let Some(free) = free_space(&to_s) {
        let need = crate::util::dir_size(&from);
        if free < need {
            return reject(&format!("目标盘空间不够：要 {}，只剩 {}", crate::util::human_size(need), crate::util::human_size(free)));
        }
    }

    if let Err(e) = std::fs::create_dir_all(&to_path) {
        return reject(&format!("建不了目标目录：{}", e));
    }

    // 复制（先别删，出问题还能退回）
    let (files, bytes) = match copy_tree(&from, &to_path) {
        Ok(v) => v,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&to_path);
            return reject(&format!("复制失败：{}", e));
        }
    };

    // 校验文件数
    let (src_files, _) = count_tree(&from);
    let (dst_files, _) = count_tree(&to_path);
    if src_files != dst_files {
        let _ = std::fs::remove_dir_all(&to_path);
        return reject(&format!("复制后文件数对不上：源 {} 个，目标 {} 个", src_files, dst_files));
    }

    // 写指针（这一步决定下次启动去哪）
    if let Some(par) = pointer_path().parent() {
        let _ = std::fs::create_dir_all(par);
    }
    if let Err(e) = std::fs::write(pointer_path(), &to_s) {
        let _ = std::fs::remove_dir_all(&to_path);
        return reject(&format!("写不了数据目录指针：{}", e));
    }

    // 指针写好之后，把旧目录删掉。删不掉不算失败（留着也不碍事）
    let _ = std::fs::remove_dir_all(&from);

    MoveReport { ok: true, from: from_s, to: to_s, moved_files: files, moved_bytes: bytes, error: None }
}

/// 恢复默认位置（把数据搬回安装目录下的 data）
pub fn reset_data_dir() -> MoveReport {
    let target = default_data_dir().to_string_lossy().to_string();
    let r = move_data_dir(&target);
    if r.ok {
        let _ = std::fs::remove_file(pointer_path());
    }
    r
}

fn copy_tree(src: &Path, dst: &Path) -> std::io::Result<(u64, u64)> {
    std::fs::create_dir_all(dst)?;
    let mut files = 0u64;
    let mut bytes = 0u64;
    for e in std::fs::read_dir(src)?.flatten() {
        let p = e.path();
        let to = dst.join(e.file_name());
        if p.is_dir() {
            let (f, b) = copy_tree(&p, &to)?;
            files += f;
            bytes += b;
        } else {
            let n = std::fs::copy(&p, &to)?;
            files += 1;
            bytes += n;
        }
    }
    Ok((files, bytes))
}

fn count_tree(src: &Path) -> (u64, u64) {
    let mut files = 0u64;
    let mut bytes = 0u64;
    let Ok(rd) = std::fs::read_dir(src) else { return (0, 0) };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            let (f, b) = count_tree(&p);
            files += f;
            bytes += b;
        } else if let Ok(m) = e.metadata() {
            files += 1;
            bytes += m.len();
        }
    }
    (files, bytes)
}

fn free_space(target: &str) -> Option<u64> {
    let drive = target.chars().take(2).collect::<String>();
    let out = crate::util::quiet_powershell(&format!(
        r#"(Get-PSDrive -Name '{}' | Select-Object -ExpandProperty Free)"#,
        drive.trim_end_matches(':')))
        .output().ok()?;
    if !out.status.success() { return None; }
    String::from_utf8_lossy(&out.stdout).trim().parse::<u64>().ok()
}
