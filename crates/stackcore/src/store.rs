//! 本地存储：应用状态、安装包仓库索引、历史记录
use crate::model::*;
use crate::util;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Db {
    pub version: u32,
    /// 程序 id → 附加信息（来源、GitHub 仓库、追踪 id）
    pub meta: BTreeMap<String, ProgramMeta>,
    pub sources: Vec<GithubSource>,
    #[serde(default)]
    pub web_sources: Vec<WebSource>,
    #[serde(default)]
    pub winget_sources: Vec<WingetSource>,
    #[serde(default)]
    pub chocolatey_sources: Vec<ChocolateySource>,
    #[serde(default)]
    pub scoop_sources: Vec<ScoopSource>,
    pub history: Vec<HistoryEntry>,
    pub settings: Settings,
    pub captures: Vec<CaptureEntry>,
    pub repo: Vec<RepoItem>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ProgramMeta {
    pub repo: Option<String>,
    pub trace_id: Option<String>,
    pub ignored_version: Option<String>,
    pub pinned_version: Option<String>,
    pub first_seen: u64,
}

/// 通用网页更新源：抓取官网/下载页并按正则提取版本与下载链接。
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct WebSource {
    pub id: String,
    #[serde(default)] pub name: String,
    #[serde(default)] pub program: String,
    /// 用户显式绑定的已安装程序 id（registry_key）；非空时优先用它读取本地版本
    #[serde(default)] pub bound_program_id: String,
    /// URL 本身是带版本号的固定直链（不会自动发现未来新版本）
    #[serde(default)] pub fixed_link: bool,
    #[serde(default)] pub url: String,
    /// 可选：独立版本来源页（更新日志/Release Notes），用于“下载页只有稳定安装包、版本号在 changelog”的软件
    #[serde(default)] pub version_source_url: String,
    /// 可选：版本来源页专用版本号正则（捕获组 1 为版本号）
    #[serde(default)] pub version_source_regex: String,
    #[serde(default)] pub version_regex: String,
    #[serde(default)] pub download_regex: String,
    #[serde(default)] pub manual_version: String,
    #[serde(default)] pub direct_download_url: String,
    #[serde(default)] pub download_filename: String,
    #[serde(default)] pub local_version: String,
    #[serde(default)] pub latest_version: String,
    #[serde(default)] pub download_url: String,
    #[serde(default)] pub status: String,
    #[serde(default)] pub reason: String,
    #[serde(default)] pub checked_at: u64,
    #[serde(default)] pub download_ready: bool,
    #[serde(default)] pub asset: String,
    #[serde(default)] pub asset_sha256: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ScoopSource {
    #[serde(default)] pub id: String,
    #[serde(default)] pub package_id: String,
    #[serde(default)] pub bucket: String,
    #[serde(default)] pub program: String,
    #[serde(default)] pub local_version: String,
    #[serde(default)] pub latest_version: String,
    #[serde(default)] pub status: String,
    #[serde(default)] pub reason: String,
    #[serde(default)] pub checked_at: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ChocolateySource {
    #[serde(default)] pub id: String,
    #[serde(default)] pub package_id: String,
    #[serde(default)] pub program: String,
    #[serde(default)] pub local_version: String,
    #[serde(default)] pub latest_version: String,
    #[serde(default)] pub status: String,
    #[serde(default)] pub reason: String,
    #[serde(default)] pub checked_at: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct WingetSource {
    #[serde(default)] pub id: String,
    #[serde(default)] pub package_id: String,
    #[serde(default)] pub program: String,
    #[serde(default)] pub local_version: String,
    #[serde(default)] pub latest_version: String,
    #[serde(default)] pub status: String,
    #[serde(default)] pub reason: String,
    #[serde(default)] pub checked_at: u64,
    /// 升级提示：空 = 可静默升级；uninstall_first = 需先卸载再安装；interactive = 需交互式安装
    #[serde(default)] pub upgrade_mode: String,
    /// 上次升级安装器实际装回旧版时的目标版本；等于 latest_version 时先不重复提醒，重新核对时清除。
    #[serde(default)] pub held_version: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct GithubSource {
    pub id: String,
    pub repo: String,
    pub program: String,
    pub local_version: String,
    pub latest_version: String,
    pub asset: String,
    pub asset_url: String,
    /// GitHub 发布资产提供的 SHA-256 摘要（小写十六进制；旧数据或未提供时为空）
    #[serde(default)]
    pub asset_sha256: String,
    /// 所选 Release 的正文（更新内容，保留原始 Markdown 文本）
    #[serde(default)]
    pub release_notes: String,
    pub release_date: String,
    pub prerelease: bool,
    pub status: String, // ok | confirm | prerelease_only | paused | error
    pub confidence: String, // high | low
    pub reason: String,
    pub checked_at: u64,
    pub download_ready: bool,
}

/// 字符串是否指向 StackDeck 自身（id、仓库、程序名、URL 等标识字段统一走这里）。
pub fn is_self_text(s: &str) -> bool {
    let l = s.trim().to_lowercase();
    !l.is_empty() && (l.contains("stackdeck") || l.contains("栈台") || l.contains("qiuzaiyou/stackdeck"))
}

impl GithubSource {
    pub fn is_self(&self) -> bool {
        [self.id.as_str(), self.repo.as_str(), self.program.as_str(), self.asset.as_str(), self.asset_url.as_str()]
            .iter().any(|s| is_self_text(s))
    }
}

impl WebSource {
    pub fn is_self(&self) -> bool {
        [
            self.id.as_str(), self.name.as_str(), self.program.as_str(), self.bound_program_id.as_str(),
            self.url.as_str(), self.version_source_url.as_str(), self.direct_download_url.as_str(),
            self.download_url.as_str(), self.download_filename.as_str(), self.asset.as_str(),
        ].iter().any(|s| is_self_text(s))
    }
}

impl WingetSource {
    pub fn is_self(&self) -> bool {
        [self.id.as_str(), self.package_id.as_str(), self.program.as_str()].iter().any(|s| is_self_text(s))
    }
    /// 该版本已经尝试过升级但本机版本没有变化，暂不重复计入可更新。
    pub fn is_held(&self) -> bool {
        !self.held_version.is_empty() && self.held_version == self.latest_version
    }
}

impl ChocolateySource {
    pub fn is_self(&self) -> bool {
        [self.id.as_str(), self.package_id.as_str(), self.program.as_str()].iter().any(|s| is_self_text(s))
    }
}

impl ScoopSource {
    pub fn is_self(&self) -> bool {
        [self.id.as_str(), self.package_id.as_str(), self.bucket.as_str(), self.program.as_str()]
            .iter().any(|s| is_self_text(s))
    }
}

/// 从数据库的五个更新源列表里移除所有指向 StackDeck 自身的条目，返回移除总数。
pub fn purge_self_sources(db: &mut Db) -> usize {
    let mut removed = 0usize;
    let n = db.sources.len(); db.sources.retain(|s| !s.is_self()); removed += n - db.sources.len();
    let n = db.web_sources.len(); db.web_sources.retain(|s| !s.is_self()); removed += n - db.web_sources.len();
    let n = db.winget_sources.len(); db.winget_sources.retain(|s| !s.is_self()); removed += n - db.winget_sources.len();
    let n = db.chocolatey_sources.len(); db.chocolatey_sources.retain(|s| !s.is_self()); removed += n - db.chocolatey_sources.len();
    let n = db.scoop_sources.len(); db.scoop_sources.retain(|s| !s.is_self()); removed += n - db.scoop_sources.len();
    removed
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct HistoryEntry {
    pub id: String,
    pub created: u64,
    pub title: String,
    pub action: String, // install | uninstall | upgrade | migrate | capture | rollback
    pub program: String,
    pub result: String, // ok | warn | error
    pub detail: String,
    pub undo: Option<UndoSnapshot>,
    pub rollback_state: String, // available | rolled_back | none
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct UndoSnapshot {
    /// 被移动的文件：源 → 备份路径
    pub moved: Vec<(String, String)>,
    /// 被改的注册表值：ROOT\path|name → 旧值
    pub regs: Vec<(String, String, String)>, // root\path, name, old value
    pub created_dirs: Vec<String>,
    /// 升级回滚：升级前的版本和仓库里保留的旧安装包文件名。
    #[serde(default)]
    pub old_version: String,
    #[serde(default)]
    pub rollback_asset: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Settings {
    pub autostart_tray: bool,
    pub check_interval_hours: u32,
    pub language: String,
    #[serde(default = "default_theme")]
    pub theme: String,
    pub scan_residual_after_uninstall: bool,
    pub quarantine_days: u32,
    pub keep_user_data: bool,
    pub restore_point_before_reg: bool,
    pub auto_discover: bool,
    pub prerelease_policy: String,
    /// 是否显示并安装灰度 / 预览 / 预发布版本（默认关闭，只提示稳定版）
    #[serde(default)]
    pub install_prerelease: bool,
    pub github_token_set: bool,
    pub repo_dir: String,
    pub capture_default_on: bool,
    #[serde(default)]
    pub start_with_windows: bool,
    #[serde(default = "default_true")]
    pub verify_signature: bool,
    #[serde(default)]
    pub unsigned_policy: String,
    #[serde(default)]
    pub proxy_url: String,
    #[serde(default)]
    pub mirror_url: String,
    #[serde(default = "default_repo_keep")]
    pub repo_keep: u32,
    #[serde(default = "default_repo_max")]
    pub repo_max_mb: u64,
    #[serde(default)]
    pub update: UpdatePreferences,
    /// 发现新版本时在桌面显示提醒
    #[serde(default = "default_true")]
    pub desktop_notify: bool,
    /// 提醒窗口位置：top-right / top-left / bottom-right / bottom-left / top-center / bottom-center
    #[serde(default = "default_notify_position")]
    pub notify_position: String,
    /// 提醒自动消失秒数，0 表示不自动消失
    #[serde(default = "default_notify_duration")]
    pub notify_duration_secs: u64,
    /// 上一次已提醒的更新签名，用于同一批更新只提醒一次
    #[serde(default)]
    pub notify_last_signature: String,
    /// Winget 源是否允许安装高于更新日志稳定版的灰度/预发布最新版（默认关闭，只升稳定版）
    #[serde(default)]
    pub winget_allow_prerelease: bool,
    /// 是否已用已安装程序自动绑定过 Winget 源（首次启动自动执行一次）
    #[serde(default)]
    pub winget_autobind_done: bool,
    /// 是否已用已安装程序自动匹配过 Chocolatey 源（首次启动自动执行一次）
    #[serde(default)]
    pub chocolatey_autobind_done: bool,
    /// 是否已用已安装程序自动匹配过 Scoop 源（首次启动自动执行一次）
    #[serde(default)]
    pub scoop_autobind_done: bool,
}

fn default_true() -> bool { true }
fn default_theme() -> String { "system".into() }
fn default_repo_keep() -> u32 { 3 }
fn default_repo_max() -> u64 { 2048 }
fn default_notify_position() -> String { "top-right".into() }
fn default_notify_duration() -> u64 { 10 }

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct UpdatePreferences {
    /// 后台检查 StackDeck 自己的新版本。
    pub auto_check: bool,
    /// 后台发现新版本后先下载并验签，安装仍由用户确认。
    pub auto_download: bool,
    pub interval_hours: u32,
    pub last_checked_at_ms: u64,
}

impl Default for UpdatePreferences {
    fn default() -> Self {
        Self { auto_check: true, auto_download: false, interval_hours: 24, last_checked_at_ms: 0 }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            autostart_tray: true,
            check_interval_hours: 6,
            language: "zh-CN".into(),
            theme: "system".into(),
            scan_residual_after_uninstall: true,
            quarantine_days: 7,
            keep_user_data: true,
            restore_point_before_reg: true,
            auto_discover: true,
            prerelease_policy: "show".into(),
            install_prerelease: false,
            github_token_set: false,
            repo_dir: crate::paths::repo_dir().to_string_lossy().to_string(),
            capture_default_on: true,
            start_with_windows: false,
            verify_signature: true,
            unsigned_policy: "block".into(),
            proxy_url: String::new(),
            mirror_url: String::new(),
            repo_keep: 3,
            repo_max_mb: 2048,
            update: UpdatePreferences::default(),
            desktop_notify: true,
            notify_position: "top-right".into(),
            notify_duration_secs: 10,
            notify_last_signature: String::new(),
            winget_allow_prerelease: false,
            winget_autobind_done: false,
            chocolatey_autobind_done: false,
            scoop_autobind_done: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct CaptureEntry {
    pub id: String,
    pub created: u64,
    pub installer: String,
    pub program: String,
    pub event_count: usize,
    pub net_bytes: i64,
    pub done: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct RepoItem {
    pub id: String,
    pub program: String,
    pub file: String,
    pub version: String,
    pub size: u64,
    pub sha256: String,
    pub signed: bool,
    pub source: String,
    pub added: u64,
}

pub fn load() -> Db {
    let p = crate::paths::db_path();
    if let Ok(s) = std::fs::read_to_string(&p) {
        match serde_json::from_str::<Db>(&s) {
            Ok(mut d) => {
                let removed = purge_self_sources(&mut d);
                if removed > 0 {
                    crate::diagnostics::info("store", &format!("已移除 {} 个 StackDeck 自身更新源", removed));
                    if let Err(e) = save(&d) { crate::diagnostics::warn("store", &format!("写回清理后的数据库失败：{e}")); }
                }
                return d;
            }
            Err(e) => crate::diagnostics::warn("store", &format!("数据库解析失败，暂用默认设置：{}；{e}", p.to_string_lossy())),
        }
    }
    Db { version: 1, settings: Settings::default(), ..Default::default() }
}

static SAVE_LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();

pub fn save(db: &Db) -> std::result::Result<(), String> {
    crate::paths::ensure().map_err(|e| { let msg = format!("创建数据目录失败：{e}"); crate::diagnostics::error("store", &msg); msg })?;
    let p = crate::paths::db_path();
    // 紧凑 JSON：写入更快、文件更小；读取仍走同一 serde 结构。
    let s = serde_json::to_string(db).map_err(|e| { let msg = format!("序列化数据库失败：{e}"); crate::diagnostics::error("store", &msg); msg })?;
    if std::fs::read_to_string(&p).map(|old| old == s).unwrap_or(false) { return Ok(()); }
    let _guard = SAVE_LOCK.get_or_init(|| std::sync::Mutex::new(())).lock().map_err(|_| "数据库写入锁失效".to_string())?;
    if std::fs::read_to_string(&p).map(|old| old == s).unwrap_or(false) { return Ok(()); }
    // 先写临时文件再原子替换，避免并发写入或中途失败留下半个 JSON。
    let tmp = p.with_extension(format!("json.tmp-{}", std::process::id()));
    if let Err(e) = std::fs::write(&tmp, &s) {
        let _ = std::fs::remove_file(&tmp);
        let msg = format!("写入数据库失败（{}）：{e}", p.to_string_lossy());
        crate::diagnostics::error("store", &msg);
        return Err(msg);
    }
    if let Err(e) = std::fs::rename(&tmp, &p) {
        let _ = std::fs::remove_file(&tmp);
        let msg = format!("替换数据库失败（{}）：{e}", p.to_string_lossy());
        crate::diagnostics::error("store", &msg);
        return Err(msg);
    }
    Ok(())
}

pub fn add_history(db: &mut Db, entry: HistoryEntry) {
    db.history.insert(0, entry);
    db.history.truncate(200);
}

pub fn repo_path() -> PathBuf {
    // 仓库位置以路径层为准（环境变量 > 用户迁移后的指针 > 数据目录默认）；旧设置里的 repo_dir 仅保留兼容字段。
    crate::paths::repo_dir()
}

type HashKey = (std::path::PathBuf, u64, u128);
static HASH_CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<HashKey, String>>> = std::sync::OnceLock::new();

fn hash_key(path: &Path, md: &std::fs::Metadata) -> HashKey { let modified = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0); (path.to_path_buf(), md.len(), modified) }

/// 普通浏览索引复用未变化文件的 SHA-256；手动“校验全部”走 refresh_repo_index 强制重算。
pub fn index_repo() -> Vec<RepoItem> { index_repo_inner(false) }
pub fn refresh_repo_index() -> Vec<RepoItem> { index_repo_inner(true) }

fn index_repo_inner(recompute: bool) -> Vec<RepoItem> {
    let dir = repo_path();
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(&dir) else { return out };
    let cache = HASH_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    for e in rd.flatten() {
        let p = e.path();
        let Ok(md) = e.metadata() else { continue }; if !md.is_file() { continue; }
        let name = p.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let size = md.len();
        if !is_installer(&name) { continue; }
        let key = hash_key(&p, &md);
        let cached = if recompute { None } else { cache.lock().ok().and_then(|g| g.get(&key).cloned()) };
        let sha256 = match cached { Some(h) => h, None => { let h = util::sha256_file(&p).unwrap_or_default(); if let Ok(mut g) = cache.lock() { g.insert(key, h.clone()); } h } };
        out.push(RepoItem { id: format!("repo-{}", name), program: guess_program(&name), version: guess_version(&name), file: name, size, sha256, signed: false, source: "本地".into(), added: 0 });
    }
    out
}

fn is_installer(name: &str) -> bool {
    let l = name.to_lowercase();
    l.ends_with(".exe") || l.ends_with(".msi") || l.ends_with(".zip") || l.ends_with(".msix")
}

fn guess_program(file: &str) -> String {
    let base = file.rsplit('/').next().unwrap_or(file);
    let stem = base.rsplit_once('.').map(|(a, _)| a).unwrap_or(base);
    let cleaned = stem
        .replace("Setup", "")
        .replace("Installer", "")
        .replace("UserSetup", "");
    let mut words = Vec::new();
    for w in cleaned.split(|c: char| c == '-' || c == '_' || c == ' ').filter(|s| !s.is_empty()) {
        // 版本号串不要
        if w.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) { continue; }
        if w.eq_ignore_ascii_case("x64") || w.eq_ignore_ascii_case("x86") || w.eq_ignore_ascii_case("arm64") { continue; }
        words.push(w);
    }
    if words.is_empty() { stem.to_string() } else { words.join(" ") }
}

fn guess_version(file: &str) -> String {
    // 取文件名里最像版本号的那一段
    for token in file.split(|c: char| !(c.is_ascii_digit() || c == '.')).filter(|s| !s.is_empty()) {
        if token.contains('.') && token.len() >= 3 {
            return token.trim_matches('.').to_string();
        }
    }
    String::new()
}

pub fn copy_into_repo(src: &Path) -> std::result::Result<RepoItem, String> {
    let dir = repo_path();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = src.file_name().ok_or("没有文件名")?.to_string_lossy().to_string();
    let dst = dir.join(&name);
    std::fs::copy(src, &dst).map_err(|e| e.to_string())?;
    let size = std::fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
    Ok(RepoItem {
        id: format!("repo-{}", name),
        program: guess_program(&name),
        file: name.clone(),
        version: guess_version(&name),
        size,
        sha256: util::sha256_file(&dst).map_err(|e| e.to_string())?,
        signed: false,
        source: "手动导入".into(),
        added: util::now_unix(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_database_without_update_preferences_keeps_existing_values() {
        let mut value = serde_json::to_value(Db { version: 1, settings: Settings::default(), ..Default::default() }).unwrap();
        value["settings"].as_object_mut().unwrap().remove("update");
        value["sources"] = serde_json::json!([{
            "id":"src-a/b","repo":"a/b","program":"A","local_version":"1.0","latest_version":"",
            "asset":"","asset_url":"","release_date":"","prerelease":false,"status":"error",
            "confidence":"high","reason":"http 403","checked_at":1,"download_ready":false
        }]);
        let db: Db = serde_json::from_value(value).unwrap();
        assert_eq!(db.sources.len(), 1);
        assert!(db.settings.update.auto_check);
        assert!(!db.settings.update.auto_download);
        assert_eq!(db.settings.update.interval_hours, 24);
        assert_eq!(db.settings.update.last_checked_at_ms, 0);
        assert!(db.history.is_empty());
    }

    #[test]
    fn older_database_gets_safe_defaults_for_new_settings() {
        let mut value = serde_json::to_value(Settings::default()).unwrap();
        for key in ["start_with_windows", "verify_signature", "unsigned_policy", "proxy_url", "mirror_url", "repo_keep", "repo_max_mb", "theme"] {
            value.as_object_mut().unwrap().remove(key);
        }
        let s: Settings = serde_json::from_value(value).unwrap();
        assert!(!s.start_with_windows);
        assert!(s.verify_signature);
        assert_eq!(s.unsigned_policy, "");
        assert!(s.proxy_url.is_empty() && s.mirror_url.is_empty());
        assert_eq!(s.repo_keep, 3);
        assert_eq!(s.repo_max_mb, 2048);
        assert_eq!(s.theme, "system");
    }

    #[test]
    fn missing_history_is_empty_not_seeded() {
        let db: Db = serde_json::from_value(serde_json::json!({
            "version": 1,
            "meta": {}, "sources": [], "history": [], "settings": Settings::default(),
            "captures": [], "repo": []
        })).unwrap();
        assert!(db.history.is_empty());
    }

    #[test]
    fn is_self_text_matches_stackdeck_identifiers() {
        assert!(is_self_text("QIUZAIYOU/StackDeck"));
        assert!(is_self_text("  stackdeck  "));
        assert!(is_self_text("栈台托盘"));
        assert!(is_self_text("https://github.com/qiuzaiyou/stackdeck"));
        assert!(is_self_text("winget-qiuzaiyou.stackdeck"));
        assert!(!is_self_text(""));
        assert!(!is_self_text("   "));
        assert!(!is_self_text("microsoft/PowerToys"));
    }

    #[test]
    fn is_self_checks_each_source_type() {
        let gh = GithubSource { id: "src-x".into(), repo: "QIUZAIYOU/StackDeck".into(), program: "StackDeck".into(), local_version: String::new(), latest_version: String::new(), asset: String::new(), asset_url: String::new(), asset_sha256: String::new(), release_notes: String::new(), release_date: String::new(), prerelease: false, status: String::new(), confidence: String::new(), reason: String::new(), checked_at: 0, download_ready: false };
        assert!(gh.is_self());
        let gh_other = GithubSource { id: "src-microsoft_powertoys".into(), repo: "microsoft/PowerToys".into(), program: "PowerToys".into(), ..gh.clone() };
        assert!(!gh_other.is_self());

        let web = WebSource { id: "web-x".into(), name: "某工具".into(), url: "https://example.com/dl".into(), ..Default::default() };
        assert!(!web.is_self());
        let web_self = WebSource { id: "web-stackdeck".into(), name: "StackDeck".into(), ..Default::default() };
        assert!(web_self.is_self());
        let web_url = WebSource { id: "web-x".into(), url: "https://github.com/QIUZAIYOU/StackDeck/releases".into(), ..Default::default() };
        assert!(web_url.is_self());
        let web_vsrc = WebSource { id: "web-x".into(), version_source_url: "https://example.com/stackdeck/changelog".into(), ..Default::default() };
        assert!(web_vsrc.is_self());
        let web_direct = WebSource { id: "web-x".into(), direct_download_url: "https://example.com/StackDeck-Setup.exe".into(), ..Default::default() };
        assert!(web_direct.is_self());

        let winget = WingetSource { id: "winget-x".into(), package_id: "QIUZAIYOU.StackDeck".into(), ..Default::default() };
        assert!(winget.is_self());
        let winget_other = WingetSource { id: "winget-git_git".into(), package_id: "Git.Git".into(), program: "Git".into(), ..Default::default() };
        assert!(!winget_other.is_self());

        let choco = ChocolateySource { id: "choco-x".into(), package_id: "stackdeck".into(), ..Default::default() };
        assert!(choco.is_self());
        let choco_other = ChocolateySource { id: "choco-git".into(), package_id: "git".into(), program: "Git".into(), ..Default::default() };
        assert!(!choco_other.is_self());

        let scoop = ScoopSource { id: "scoop-x".into(), package_id: "stackdeck".into(), bucket: "extras".into(), ..Default::default() };
        assert!(scoop.is_self());
        let scoop_bucket = ScoopSource { id: "scoop-x".into(), package_id: "foo".into(), bucket: "stackdeck".into(), ..Default::default() };
        assert!(scoop_bucket.is_self());
    }

    #[test]
    fn purge_self_sources_removes_only_self_entries() {
        let mut db = Db { version: 1, settings: Settings::default(), ..Default::default() };
        db.sources.push(GithubSource { id: "src-stackdeck_stackdeck".into(), repo: "QIUZAIYOU/StackDeck".into(), program: "StackDeck".into(), local_version: String::new(), latest_version: String::new(), asset: String::new(), asset_url: String::new(), asset_sha256: String::new(), release_notes: String::new(), release_date: String::new(), prerelease: false, status: String::new(), confidence: String::new(), reason: String::new(), checked_at: 0, download_ready: false });
        db.sources.push(GithubSource { id: "src-git".into(), repo: "git-for-windows/git".into(), program: "Git".into(), local_version: String::new(), latest_version: String::new(), asset: String::new(), asset_url: String::new(), asset_sha256: String::new(), release_notes: String::new(), release_date: String::new(), prerelease: false, status: String::new(), confidence: String::new(), reason: String::new(), checked_at: 0, download_ready: false });
        db.web_sources.push(WebSource { id: "web-stackdeck".into(), name: "StackDeck".into(), ..Default::default() });
        db.web_sources.push(WebSource { id: "web-tool".into(), name: "Tool".into(), url: "https://example.com".into(), ..Default::default() });
        db.winget_sources.push(WingetSource { id: "winget-x".into(), package_id: "QIUZAIYOU.StackDeck".into(), ..Default::default() });
        db.winget_sources.push(WingetSource { id: "winget-git".into(), package_id: "Git.Git".into(), ..Default::default() });
        db.chocolatey_sources.push(ChocolateySource { id: "choco-x".into(), package_id: "stackdeck".into(), ..Default::default() });
        db.chocolatey_sources.push(ChocolateySource { id: "choco-git".into(), package_id: "git".into(), ..Default::default() });
        db.scoop_sources.push(ScoopSource { id: "scoop-x".into(), package_id: "stackdeck".into(), ..Default::default() });
        db.scoop_sources.push(ScoopSource { id: "scoop-git".into(), package_id: "git".into(), ..Default::default() });
        assert_eq!(purge_self_sources(&mut db), 5);
        assert_eq!(db.sources.len(), 1);
        assert_eq!(db.web_sources.len(), 1);
        assert_eq!(db.winget_sources.len(), 1);
        assert_eq!(db.chocolatey_sources.len(), 1);
        assert_eq!(db.scoop_sources.len(), 1);
        assert_eq!(purge_self_sources(&mut db), 0);
    }

    #[test]
    fn winget_held_version_stays_hidden_until_latest_changes() {
        let mut s = WingetSource { local_version: "0.6.6.28".into(), latest_version: "0.6.6.32".into(), ..Default::default() };
        assert!(!s.is_held());
        s.held_version = "0.6.6.32".into();
        assert!(s.is_held());
        s.latest_version = "0.6.6.33".into();
        assert!(!s.is_held());
    }

    #[test]
    fn settings_default_to_hiding_prerelease_versions() {
        assert!(!Settings::default().install_prerelease);
        let mut v = serde_json::to_value(Settings::default()).unwrap();
        v.as_object_mut().unwrap().remove("install_prerelease");
        let s: Settings = serde_json::from_value(v).unwrap();
        assert!(!s.install_prerelease);
    }
}
