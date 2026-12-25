//! 快照引擎：安装追踪用。给定一组根，拍带哈希的键值快照，之后可做 diff。
use crate::registry;
use crate::util;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Snapshot {
    pub created: u64,
    /// 文件：小写归一化路径 → (大小, 修改时间秒)
    pub files: BTreeMap<String, FileStamp>,
    /// 注册表：`ROOT\path` → { 值名 → 值 }
    pub keys: BTreeMap<String, BTreeMap<String, String>>,
    /// 服务：服务名 → ImagePath
    pub services: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct FileStamp {
    pub size: u64,
    pub mtime: u64,
}

/// 要扫的文件根
pub fn file_roots() -> Vec<String> {
    let mut v = vec![
        r"C:\Program Files".to_string(),
        r"C:\Program Files (x86)".to_string(),
    ];
    if let Ok(pf) = std::env::var("ProgramFiles") { v.push(pf); }
    if let Ok(pf) = std::env::var("ProgramFiles(x86)") { v.push(pf); }
    if let Ok(la) = std::env::var("LOCALAPPDATA") {
        v.push(format!(r"{}\Programs", la));
    }
    v.sort();
    v.dedup();
    v
}

/// 要扫的注册表根
pub const REG_ROOTS: [(&str, &str); 4] = [
    ("HKLM", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
    ("HKLM", r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
    ("HKCU", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
    ("HKLM", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run"),
];

/// 拍一份快照。`depth` 限制目录递归层数（安装目录一般 6 层够）
pub fn capture(max_depth: u32) -> Snapshot {
    let mut s = Snapshot { created: util::now_unix(), ..Default::default() };
    // 各根目录互不重叠，可并行读取元数据；合并到 BTreeMap 后输出与串行遍历完全一致。
    std::thread::scope(|scope| {
        let handles: Vec<_> = file_roots().into_iter().filter(|r| std::path::Path::new(r).is_dir()).map(|root| scope.spawn(move || { let mut files = BTreeMap::new(); walk(std::path::Path::new(&root), &root, 0, max_depth, &mut files); files })).collect();
        for h in handles { if let Ok(mut files) = h.join() { s.files.append(&mut files); } }
    });
    for (root, path) in REG_ROOTS {
        collect_reg(root, path, &mut s.keys);
    }
    s.services = list_services();
    s
}

fn walk(dir: &std::path::Path, root: &str, depth: u32, max_depth: u32, out: &mut BTreeMap<String, FileStamp>) {
    if depth > max_depth { return; }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let path = e.path();
        let Ok(md) = e.metadata() else { continue };
        if md.is_dir() {
            walk(&path, root, depth + 1, max_depth, out);
        } else {
            let key = util::norm_path(&path.to_string_lossy()).to_lowercase();
            let mtime = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            out.insert(key, FileStamp { size: md.len(), mtime });
        }
    }
    let _ = root;
}

fn collect_reg(root: &str, path: &str, out: &mut BTreeMap<String, BTreeMap<String, String>>) {
    let vals = registry::values(root, path);
    if !vals.is_empty() {
        let mut m = BTreeMap::new();
        for (k, v) in vals { m.insert(k, v); }
        out.insert(format!(r"{}\{}", root, path), m);
    }
    for sub in registry::subkeys(root, path) {
        collect_reg(root, &format!(r"{}\{}", path, sub), out);
    }
}

fn list_services() -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Some(k) = registry::open("HKLM", r"SYSTEM\CurrentControlSet\Services") {
        let _ = k;
    }
    for name in registry::subkeys("HKLM", r"SYSTEM\CurrentControlSet\Services") {
        if let Some(img) = registry::get_str("HKLM", &format!(r"SYSTEM\CurrentControlSet\Services\{}", name), "ImagePath") {
            out.insert(name, img);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parallel_file_walk_matches_sequential_order_and_content() {
        let mut expected = BTreeMap::new();
        for root in file_roots() { if std::path::Path::new(&root).is_dir() { walk(std::path::Path::new(&root), &root, 0, 2, &mut expected); } }
        let actual = capture(2);
        assert_eq!(expected, actual.files);
    }
}
