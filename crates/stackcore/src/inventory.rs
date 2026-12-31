//! 清单引擎：枚举注册表 Uninstall 三处视图 + 商店包，归并去重
use crate::model::*;
use crate::registry;
use crate::util;

/// 三处 Uninstall 视图
const UNINSTALL_VIEWS: [(&str, &str, bool); 3] = [
    ("HKLM", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", true),
    ("HKLM", r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall", false),
    ("HKCU", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall", true),
];


const LIST_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(30);
static LIST_CACHE: std::sync::OnceLock<std::sync::Mutex<Option<(std::time::Instant, u64, Vec<Program>)>>> = std::sync::OnceLock::new();
static LIST_SCAN: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
static LIST_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// 写操作（卸载、迁移、安装、升级）或手动强制刷新后调用，下一次读取重新枚举。只标记失效，不等待正在进行的枚举。
pub fn invalidate_cache() {
    LIST_GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if let Some(lock) = LIST_CACHE.get() {
        if let Ok(mut g) = lock.try_lock() { *g = None; }
    }
}

/// 读取程序清单：30 秒内复用同一份真实枚举结果。枚举只由一个线程执行，其余调用等待扫描锁；
/// 缓存锁只在读写结果时短暂持有，界面线程调用 invalidate_cache 不会被耗时枚举阻塞。
pub fn list_programs() -> std::result::Result<Vec<Program>, String> {
    use std::sync::atomic::Ordering;
    let cache = LIST_CACHE.get_or_init(|| std::sync::Mutex::new(None));
    let gen = LIST_GENERATION.load(Ordering::SeqCst);
    {
        let g = cache.lock().map_err(|_| "程序清单缓存锁失效".to_string())?;
        if let Some((at, entry_gen, cached)) = &*g {
            if *entry_gen == gen && at.elapsed() < LIST_CACHE_TTL { return Ok(cached.clone()); }
        }
    }
    let scan = LIST_SCAN.get_or_init(|| std::sync::Mutex::new(()));
    let _scan = scan.lock().map_err(|_| "程序清单扫描锁失效".to_string())?;
    let gen = LIST_GENERATION.load(Ordering::SeqCst);
    {
        let g = cache.lock().map_err(|_| "程序清单缓存锁失效".to_string())?;
        if let Some((at, entry_gen, cached)) = &*g {
            if *entry_gen == gen && at.elapsed() < LIST_CACHE_TTL { return Ok(cached.clone()); }
        }
    }
    let fresh = list_programs_uncached()?;
    let mut g = cache.lock().map_err(|_| "程序清单缓存锁失效".to_string())?;
    *g = Some((std::time::Instant::now(), gen, fresh.clone()));
    Ok(fresh)
}

fn list_programs_uncached() -> std::result::Result<Vec<Program>, String> {
    let mut out: Vec<Program> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();

    for (root, base, is64) in UNINSTALL_VIEWS {
        for sub in registry::subkeys(root, base) {
            let key = format!(r"{}\{}", base, sub);
            let name = registry::get_str(root, &key, "DisplayName").unwrap_or_default();
            // 有些残留的注册表项 DisplayName 是没被展开的变量占位，跳过
            if name.trim().is_empty() || name.contains("{{") || name.trim().starts_with("@{") { continue; }
            // SystemComponent=1 的是系统组件，ListView 里通常隐藏；我们保留但在界面里可按来源过滤
            let id = format!("{}::{}", root, sub);
            if !seen.insert(id.to_lowercase()) { continue; }

            let size_kb = registry::get_u64(root, &key, "EstimatedSize").unwrap_or(0);
            let mut p = Program {
                id,
                name: name.trim().to_string(),
                publisher: registry::get_str(root, &key, "Publisher").unwrap_or_default(),
                version: registry::get_str(root, &key, "DisplayVersion").unwrap_or_default(),
                install_location: registry::get_str(root, &key, "InstallLocation").unwrap_or_default(),
                uninstall_string: registry::get_str(root, &key, "UninstallString").unwrap_or_default(),
                quiet_uninstall_string: registry::get_str(root, &key, "QuietUninstallString").unwrap_or_default(),
                display_icon: registry::get_str(root, &key, "DisplayIcon").unwrap_or_default(),
                size_kb,
                install_date: registry::get_str(root, &key, "InstallDate").unwrap_or_default(),
                provenance: provenance_of(root, &key, &sub, &name),
                registry_key: format!("{}::{}", root, key),
                is_64: is64,
                system_component: registry::get_u64(root, &key, "SystemComponent").unwrap_or(0) == 1,
                ..Default::default()
            };
            p.install_location = util::norm_path(&p.install_location);
            out.push(p);
        }
    }

    // 商店 / UWP 包
    for p in store_packages() {
        let id = format!("store::{}", p.id);
        if seen.insert(id.to_lowercase()) {
            out.push(p);
        }
    }

    let out = dedupe_programs(out);
    let mut out = out;
    out.retain(|p| !is_self_program(p));
    // 用真实追踪记录回填「已追踪」：命中安装目录下的新增文件、卸载登记键，或安装包文件名包含程序名。
    let traces = crate::trace::list();
    for p in out.iter_mut() {
        let root = util::norm_path(&p.install_location).to_lowercase();
        let norm_name: String = p.name.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
        let name_lower = p.name.to_lowercase();
        p.traced = traces.iter().any(|rec| {
            let installer = rec.installer.to_lowercase();
            let base = installer.rsplit(['/', '\\']).next().unwrap_or(&installer);
            let name_hit = norm_name.len() >= 3 && base.contains(&norm_name);
            name_hit || (!root.is_empty() && rec.events.iter().any(|e| match e {
                crate::trace::Event::CreateFile { path, .. } => path.to_lowercase().starts_with(&root),
                crate::trace::Event::CreateKey { key } => !name_lower.is_empty() && key.to_lowercase().contains(&name_lower),
                _ => false,
            }))
        });
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(out)
}

fn product_name_key(name: &str) -> String {
    name.trim().to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

fn is_msi_program(p: &Program) -> bool {
    p.provenance == Some(Provenance::Msi) || p.uninstall_string.to_lowercase().contains("msiexec")
}

/// 提取程序的有效安装目录：InstallLocation 优先，其次 DisplayIcon / 非 msiexec 的卸载程序所在目录。
fn effective_install_dir(p: &Program) -> String {
    let loc = util::norm_path(p.install_location.trim().trim_matches('"')).trim_end_matches(['\\', '/']).to_lowercase();
    if !loc.is_empty() { return loc; }
    let mut candidates: Vec<String> = Vec::new();
    if !p.display_icon.trim().is_empty() {
        let icon = p.display_icon.trim().trim_matches('"').split(',').next().unwrap_or("").trim().trim_matches('"').to_string();
        candidates.push(icon);
    }
    let un = p.uninstall_string.trim().trim_matches('"');
    if !un.to_lowercase().contains("msiexec") {
        if let Some(exe) = uninstall_exe(p) { candidates.push(exe); }
    }
    for c in candidates {
        let c = util::norm_path(&c.trim_matches('"'));
        let path = std::path::Path::new(&c);
        let dir = if path.is_file() { path.parent() } else if c.to_lowercase().ends_with(".exe") || c.to_lowercase().ends_with(".dll") { path.parent() } else { None };
        if let Some(d) = dir {
            let s = d.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
            if !s.is_empty() { return s; }
        }
    }
    String::new()
}

/// 同一产品可能在注册表里登记两次（例如 Adobe AIR 同时有 MSI 产品键和厂商 ARP 键）。
/// 名称和版本相同、并且安装目录一致（或一边是 MSI 一边是厂商登记且缺少目录）时合并为一条，优先保留 MSI 登记。
fn dedupe_programs(programs: Vec<Program>) -> Vec<Program> {
    use std::collections::HashMap;
    let mut keep: Vec<Program> = Vec::with_capacity(programs.len());
    let mut index: HashMap<String, usize> = HashMap::new();
    for p in programs {
        let name_key = product_name_key(&p.name);
        let ver_key = p.version.trim().to_lowercase();
        if name_key.is_empty() || ver_key.is_empty() {
            keep.push(p); continue;
        }
        let key = format!("{}|{}", name_key, ver_key);
        if let Some(&ix) = index.get(&key) {
            let prev = &keep[ix];
            let la = effective_install_dir(prev);
            let lb = effective_install_dir(&p);
            let same_target = if !la.is_empty() && !lb.is_empty() { la == lb } else { is_msi_program(prev) != is_msi_program(&p) };
            if same_target {
                if is_msi_program(&p) && !is_msi_program(prev) { keep[ix] = p; }
                continue;
            }
        }
        index.insert(key, keep.len());
        keep.push(p);
    }
    keep
}

/// StackDeck 自身不进入软件清单和可更新队列，更新自己走应用内更新器。
pub fn is_self_program(p: &Program) -> bool {
    let n = p.name.trim().to_lowercase();
    n == "stackdeck" || n == "栈台" || n.starts_with("stackdeck ·") || p.id.to_lowercase().contains("stackdeck")
}

#[cfg(test)]
mod self_filter_tests {
    use super::*;
    #[test]
    fn dedupes_msi_and_arp_entries_for_same_product() {
        let msi = Program { id: "HKLM::SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{GUID}".into(), name: "Adobe AIR".into(), version: "51.5.1.3".into(), install_location: String::new(), uninstall_string: "MsiExec.exe /X{GUID}".into(), provenance: Some(Provenance::Msi), ..Default::default() };
        let arp = Program { id: "HKLM::SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Adobe AIR".into(), name: "Adobe AIR".into(), version: "51.5.1.3".into(), install_location: "C:\\Program Files (x86)\\Common Files\\Adobe AIR".into(), uninstall_string: "\"C:\\Program Files (x86)\\Common Files\\Adobe AIR\\Versions\\1.0\\Resources\\Adobe AIR Updater.exe\" -arp:uninstall".into(), provenance: None, ..Default::default() };
        let merged = dedupe_programs(vec![arp.clone(), msi.clone()]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].provenance, Some(Provenance::Msi));
        // 不同安装目录的同名同版本程序不合并
        let mut other = arp.clone();
        other.install_location = "D:\\Other\\Adobe AIR".into();
        assert_eq!(dedupe_programs(vec![arp, other]).len(), 2);
        // 不同版本不合并
        let mut newer = msi.clone();
        newer.version = "52.0.0".into();
        assert_eq!(dedupe_programs(vec![msi, newer]).len(), 2);
    }
    #[test]
    fn stackdeck_is_excluded_from_program_list() {
        assert!(is_self_program(&Program { name: "StackDeck".into(), ..Default::default() }));
        assert!(is_self_program(&Program { name: "StackDeck · 栈台".into(), ..Default::default() }));
        assert!(!is_self_program(&Program { name: "Git".into(), ..Default::default() }));
    }
}

fn provenance_of(root: &str, key: &str, _sub: &str, _name: &str) -> Option<Provenance> {
    let us = registry::get_str(root, key, "UninstallString").unwrap_or_default().to_lowercase();
    if us.contains("msiexec") { return Some(Provenance::Msi); }
    if us.is_empty() { return Some(Provenance::Untraced); }
    None
}

/// 通过 PowerShell 枚举 Appx 包（无 PowerShell 时返回空）
/// 只取非框架包；名字用「开始菜单」里的显示名，拿不到再退回包名。
/// 系统内置包的名字是 GUID（如 1527c705-…），直接显示没法看。
fn store_packages() -> Vec<Program> {
    let script = r#"
$pkgs = Get-AppxPackage | Where-Object { -not $_.IsFramework } |
  Select-Object Name,PackageFullName,Version,Publisher,InstallLocation
$apps = @(Get-StartApps | Where-Object { $_.AppID -like '*!*' } | ForEach-Object {
  [PSCustomObject]@{ Pkg = (($_.AppID -split '!')[0] -split '_')[0]; Title = $_.Name }
})
[PSCustomObject]@{ Pkgs = @($pkgs); Apps = $apps } | ConvertTo-Json -Depth 5 -Compress
"#;
    let out = match util::quiet_powershell(script).output() {
        Ok(o) => o,
        Err(e) => { crate::diagnostics::warn("store-packages", &format!("启动 PowerShell 枚举商店包失败：{e}")); return vec![]; }
    };
    if !out.status.success() {
        let err: String = String::from_utf8_lossy(&out.stderr).trim().chars().take(400).collect();
        crate::diagnostics::warn("store-packages", &format!("PowerShell 枚举商店包失败（退出码 {:?}）：{err}", out.status.code()));
        return vec![];
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let root = match serde_json::from_str::<serde_json::Value>(&text) {
        Ok(v) => v,
        Err(e) => { crate::diagnostics::warn("store-packages", &format!("商店包 JSON 无法解析：{e}")); return vec![]; }
    };

    // 包名 → 开始菜单里的显示名
    let mut titles: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if let Some(apps) = root.get("Apps").and_then(|v| v.as_array()) {
        for a in apps {
            let pkg = a.get("Pkg").and_then(|x| x.as_str()).unwrap_or("");
            let title = a.get("Title").and_then(|x| x.as_str()).unwrap_or("");
            if !pkg.is_empty() && !title.is_empty() {
                titles.entry(pkg.to_lowercase()).or_insert_with(|| title.to_string());
            }
        }
    }

    let Some(pkgs) = root.get("Pkgs").and_then(|v| v.as_array()) else { return vec![] };
    pkgs.iter().filter_map(|v| {
        let g = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        let name = g("Name");
        let full = g("PackageFullName");
        if full.is_empty() { return None; }
        // 只列「开始菜单里真的有入口」的商店应用。系统内部包（COM 代理、Shell 扩展、
        // 相机/麦克风这类框架组件）没有开始菜单入口，列出来用户既不认识也没法卸。
        let display = titles.get(&name.to_lowercase()).cloned()?;
        Some(Program {
            id: full,
            name: display,
            publisher: g("Publisher"),
            version: g("Version"),
            install_location: util::norm_path(&g("InstallLocation")),
            provenance: Some(Provenance::Store),
            ..Default::default()
        })
    }).collect()
}

/// 卸载程序路径（从 UninstallString 里抠出来）
pub fn uninstall_exe(p: &Program) -> Option<String> {
    let s = if !p.quiet_uninstall_string.trim().is_empty() {
        &p.quiet_uninstall_string
    } else {
        &p.uninstall_string
    };
    let s = s.trim();
    if s.is_empty() { return None; }
    if s.starts_with('"') {
        if let Some(end) = s[1..].find('"') { return Some(s[1..1 + end].to_string()); }
    }
    // 没有引号：取到第一个空格（且该文件存在）为止，否则整串
    if let Some(sp) = s.find(' ') {
        let head = &s[..sp];
        if std::path::Path::new(head).exists() { return Some(head.to_string()); }
    }
    Some(s.to_string())
}

pub fn is_running(p: &Program) -> bool {
    let Some(exe) = uninstall_exe(p) else { return false };
    let stem = std::path::Path::new(&exe)
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if stem.is_empty() { return false; }
    running_processes()
        .iter()
        .any(|n| n.to_lowercase().contains(&stem))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fresh_inventory_cache_is_reused_and_invalidation_clears_it() {
        let lock = LIST_CACHE.get_or_init(|| std::sync::Mutex::new(None));
        *lock.lock().unwrap() = Some((std::time::Instant::now(), LIST_GENERATION.load(std::sync::atomic::Ordering::SeqCst), vec![Program { name: "__cache_probe__".into(), ..Default::default() }]));
        let got = list_programs().unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, "__cache_probe__");
        invalidate_cache();
        assert!(lock.lock().unwrap().is_none());
    }
}

/// 读取当前进程名。走 sysinfo 的本地系统调用，不再为每次刷新启动 tasklist 子进程。
pub fn running_processes() -> Vec<String> {
    let Ok(mut sys) = sysinfo::System::new() else { return vec![] };
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    sys.processes().values().map(|p| p.name().to_string_lossy().to_string()).filter(|s| !s.is_empty()).collect()
}
