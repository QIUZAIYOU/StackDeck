//! 软件发现：内置开源软件目录，按仓库拉取 GitHub Release，提供本地缓存和详情。
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::store::GithubSource;

const CACHE_TTL_SECS: u64 = 6 * 60 * 60;
const USER_AGENT: &str = concat!("StackDeck/", env!("CARGO_PKG_VERSION"));

#[derive(Clone, Copy)]
pub struct DiscoverySeed {
    pub repo: &'static str,
    pub program: &'static str,
    pub description: &'static str,
    pub topics: &'static [&'static str],
    pub stars: u64,
    pub license: &'static str,
    pub icon: &'static str,
    pub tone: &'static str,
    pub collections: &'static [&'static str],
}

pub const SEEDS: &[DiscoverySeed] = &[
    DiscoverySeed {
        repo: "microsoft/PowerToys",
        program: "PowerToys",
        description: "微软维护的 Windows 增强工具箱：窗口布局、命令面板、文件重命名、批量处理和一大排系统小工具。",
        topics: &["system", "productivity"],
        stars: 121000,
        license: "MIT",
        icon: "cpu",
        tone: "green",
        collections: &["basics", "productivity"],
    },
    DiscoverySeed {
        repo: "Flow-Launcher/Flow.Launcher",
        program: "Flow Launcher",
        description: "按一下快捷键就能搜应用、文件和网页，插件和主题都从本地配置加载。",
        topics: &["productivity"],
        stars: 41200,
        license: "MIT",
        icon: "search",
        tone: "violet",
        collections: &["basics", "productivity"],
    },
    DiscoverySeed {
        repo: "localsend/localsend",
        program: "LocalSend",
        description: "同一局域网里通过 HTTPS 直接传文件，手机和电脑之间不用先传到云盘。",
        topics: &["network"],
        stars: 68400,
        license: "Apache-2.0",
        icon: "upload",
        tone: "teal",
        collections: &["basics"],
    },
    DiscoverySeed {
        repo: "HandBrake/HandBrake",
        program: "HandBrake",
        description: "把视频转成通用格式，预设覆盖手机、平板和网页交付，适合压小体积。",
        topics: &["media"],
        stars: 17800,
        license: "GPL-2.0",
        icon: "play",
        tone: "amber",
        collections: &["basics", "media"],
    },
    DiscoverySeed {
        repo: "ShareX/ShareX",
        program: "ShareX",
        description: "截图、录屏、滚动长图和自动上传一条龙，快捷键和工作流都能自己配。",
        topics: &["media"],
        stars: 31600,
        license: "GPL-3.0",
        icon: "scan",
        tone: "red",
        collections: &["productivity", "media"],
    },
    DiscoverySeed {
        repo: "QL-Win/QuickLook",
        program: "QuickLook",
        description: "在资源管理器里按空格就能预览文档、图片、压缩包和视频，不用打开大程序。",
        topics: &["files"],
        stars: 24300,
        license: "GPL-3.0",
        icon: "window",
        tone: "slate",
        collections: &["basics", "productivity"],
    },
    DiscoverySeed {
        repo: "laurent22/joplin",
        program: "Joplin",
        description: "开源笔记与待办，Markdown 落盘，可以接自己选定的同步目录或 WebDAV。",
        topics: &["productivity"],
        stars: 49800,
        license: "MIT",
        icon: "file",
        tone: "blue",
        collections: &["productivity"],
    },
    DiscoverySeed {
        repo: "pbatard/rufus",
        program: "Rufus",
        description: "制作可启动 U 盘，支持 Windows 与 Linux 镜像、分区方案和坏道检查。",
        topics: &["system"],
        stars: 37100,
        license: "GPL-3.0",
        icon: "database",
        tone: "green",
        collections: &["basics"],
    },
    DiscoverySeed {
        repo: "files-community/Files",
        program: "Files",
        description: "带标签页和多窗格的现代文件管理器，把常用目录、压缩包和云盘放在一起。",
        topics: &["files"],
        stars: 35800,
        license: "MIT",
        icon: "folder",
        tone: "violet",
        collections: &["basics", "productivity"],
    },
    DiscoverySeed {
        repo: "microsoft/terminal",
        program: "Windows Terminal",
        description: "把 PowerShell、CMD、WSL 和 SSH 放在同一个标签页窗口里，支持配置同步。",
        topics: &["dev"],
        stars: 97200,
        license: "MIT",
        icon: "terminal",
        tone: "slate",
        collections: &["dev"],
    },
    DiscoverySeed {
        repo: "dbeaver/dbeaver",
        program: "DBeaver",
        description: "一个客户端连 PostgreSQL、MySQL、SQLite 和 MongoDB，查询结果可导出。",
        topics: &["dev"],
        stars: 43200,
        license: "Apache-2.0",
        icon: "database",
        tone: "blue",
        collections: &["dev"],
    },
];

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct DiscoveryAsset {
    #[serde(default)] pub id: u64,
    #[serde(default)] pub name: String,
    #[serde(default)] pub size: u64,
    #[serde(default)] pub url: String,
    #[serde(default)] pub sha256: String,
    #[serde(default)] pub platform: String,
    #[serde(default)] pub arch: String,
    #[serde(default)] pub recommended: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct DiscoveryItem {
    #[serde(default)] pub repo: String,
    #[serde(default)] pub program: String,
    #[serde(default)] pub description: String,
    #[serde(default)] pub topics: Vec<String>,
    #[serde(default)] pub stars: u64,
    #[serde(default)] pub license: String,
    #[serde(default)] pub icon: String,
    #[serde(default)] pub tone: String,
    #[serde(default)] pub collections: Vec<String>,
    #[serde(default)] pub latest_version: String,
    #[serde(default)] pub tag: String,
    #[serde(default)] pub release_name: String,
    #[serde(default)] pub release_notes: String,
    #[serde(default)] pub release_date: String,
    #[serde(default)] pub prerelease: bool,
    #[serde(default)] pub release_id: u64,
    #[serde(default)] pub html_url: String,
    #[serde(default)] pub assets: Vec<DiscoveryAsset>,
    #[serde(default)] pub readme: String,
    /// README 来源：zh = 中文版，default = 仓库默认版本，空 = 尚未按中文偏好读取
    #[serde(default)] pub readme_variant: String,
    #[serde(default)] pub status: String,
    #[serde(default)] pub error: String,
    #[serde(default)] pub fetched_at: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
struct DiscoveryCache {
    #[serde(default)] version: u32,
    #[serde(default)] checked_at: u64,
    #[serde(default)] items: Vec<DiscoveryItem>,
    // 在线货架（Komi 公共 feed）的分页状态；为空时回退到内置 11 个种子仓库。
    #[serde(default)] page: u32,
    #[serde(default)] has_more: bool,
    #[serde(default)] rotation: String,
    #[serde(default)] feed_repos: Vec<String>,
    #[serde(default)] source: String,
}

fn now_unix() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn cache_path() -> std::path::PathBuf { crate::paths::data_dir().join("discovery.json") }

fn load_cache() -> DiscoveryCache {
    let raw = std::fs::read_to_string(cache_path()).ok();
    let Some(raw) = raw else { return DiscoveryCache::default(); };
    let mut c: DiscoveryCache = serde_json::from_str(&raw).unwrap_or_default();
    if c.version == 0 { c.version = 1; }
    c
}

fn save_cache(cache: &DiscoveryCache) -> Result<(), String> {
    let dir = crate::paths::data_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建数据目录失败：{e}"))?;
    let s = serde_json::to_string(cache).map_err(|e| format!("序列化发现缓存失败：{e}"))?;
    std::fs::write(cache_path(), s).map_err(|e| format!("写入发现缓存失败：{e}"))
}

fn seed_item(seed: &DiscoverySeed) -> DiscoveryItem {
    DiscoveryItem {
        repo: seed.repo.to_string(),
        program: seed.program.to_string(),
        description: seed.description.to_string(),
        topics: seed.topics.iter().map(|s| s.to_string()).collect(),
        stars: seed.stars,
        license: seed.license.to_string(),
        icon: seed.icon.to_string(),
        tone: seed.tone.to_string(),
        collections: seed.collections.iter().map(|s| s.to_string()).collect(),
        status: "pending".into(),
        ..Default::default()
    }
}

fn merge_with_seed(seed: &DiscoverySeed, cached: Option<&DiscoveryItem>) -> DiscoveryItem {
    let mut item = cached.cloned().unwrap_or_else(|| seed_item(seed));
    item.repo = seed.repo.to_string();
    item.program = seed.program.to_string();
    item.description = seed.description.to_string();
    item.topics = seed.topics.iter().map(|s| s.to_string()).collect();
    item.stars = seed.stars;
    item.license = seed.license.to_string();
    item.icon = seed.icon.to_string();
    item.tone = seed.tone.to_string();
    item.collections = seed.collections.iter().map(|s| s.to_string()).collect();
    if item.status.is_empty() { item.status = "pending".into(); }
    item
}

fn merged_items(cache: &DiscoveryCache) -> Vec<DiscoveryItem> {
    SEEDS.iter().map(|seed| {
        let old = cache.items.iter().find(|it| it.repo.eq_ignore_ascii_case(seed.repo));
        merge_with_seed(seed, old)
    }).collect()
}

fn is_stale(checked_at: u64, now: u64) -> bool { checked_at == 0 || now.saturating_sub(checked_at) > CACHE_TTL_SECS }

fn classify_asset(name: &str) -> (String, String) {
    let l = name.to_lowercase();
    let platform = if l.contains("macos") || l.contains("darwin") || l.contains("osx") || l.ends_with(".dmg") || l.ends_with(".pkg") {
        "macos"
    } else if l.contains("linux") || l.contains("appimage") || l.ends_with(".deb") || l.ends_with(".rpm") {
        "linux"
    } else if l.contains("android") || l.ends_with(".apk") {
        "android"
    } else if l.contains("ios") || l.ends_with(".ipa") {
        "ios"
    } else if l.ends_with(".exe") || l.ends_with(".msi") || l.ends_with(".msix") || l.ends_with(".zip") || l.contains("win") {
        "windows"
    } else {
        "unknown"
    };
    let arch = if l.contains("arm64") || l.contains("aarch64") || l.contains("arm64v8") {
        "arm64"
    } else if l.contains("x86_64") || l.contains("x64") || l.contains("amd64") || l.contains("win64") {
        "x64"
    } else if l.contains("x86") || l.contains("32-bit") || l.contains("win32") {
        "x86"
    } else {
        "any"
    };
    (platform.to_string(), arch.to_string())
}

fn asset_score(a: &DiscoveryAsset) -> i32 {
    if a.platform != "windows" { return -100; }
    let l = a.name.to_lowercase();
    let mut score = 0;
    if l.ends_with(".exe") || l.ends_with(".msi") || l.ends_with(".msix") { score += 4; }
    else if l.ends_with(".zip") { score += 1; }
    if a.arch == "x64" { score += 2; } else if a.arch == "any" { score += 1; }
    if a.arch == "arm64" { score -= 3; }
    if l.contains("portable") { score -= 1; }
    if l.contains("symbol") || l.contains("pdb") || l.ends_with(".txt") || l.ends_with(".json") || l.ends_with(".yml") || l.ends_with(".yaml") { score -= 10; }
    score
}

fn parse_assets(value: &Value) -> Vec<DiscoveryAsset> {
    let mut assets = Vec::new();
    for a in value["assets"].as_array().cloned().unwrap_or_default() {
        let name = a["name"].as_str().unwrap_or("").to_string();
        if name.is_empty() { continue; }
        let (platform, arch) = classify_asset(&name);
        let sha256 = a["digest"].as_str().map(crate::updates::normalize_sha256).unwrap_or_default();
        assets.push(DiscoveryAsset {
            id: a["id"].as_u64().unwrap_or(0),
            name,
            size: a["size"].as_u64().unwrap_or(0),
            url: a["browser_download_url"].as_str().unwrap_or("").to_string(),
            sha256,
            platform,
            arch,
            recommended: false,
        });
    }
    let mut best: Option<usize> = None;
    let mut best_score = 0;
    for (i, a) in assets.iter().enumerate() {
        let score = asset_score(a);
        if score > best_score { best_score = score; best = Some(i); }
    }
    if best_score >= 4 {
        if let Some(i) = best { assets[i].recommended = true; }
    }
    assets
}

const KOMI_FEED_URL: &str = "https://api.github-store.org/v1/feed";
const KOMI_PAGE_LIMIT: usize = 12;

fn stable_hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() { h ^= *b as u64; h = h.wrapping_mul(0x100000001b3); }
    h
}

fn pick_tone(hash: u64) -> &'static str {
    const TONES: [&str; 7] = ["green", "blue", "violet", "teal", "slate", "amber", "red"];
    TONES[(hash % TONES.len() as u64) as usize]
}

fn pick_icon(name: &str, desc: &str, topics: &[String]) -> &'static str {
    let mut text = format!("{} {}", name, desc).to_lowercase();
    for t in topics { text.push(' '); text.push_str(&t.to_lowercase()); }
    let has = |keys: &[&str]| keys.iter().any(|k| text.contains(k));
    if has(&["terminal", "shell", "cli", "command"]) { return "terminal"; }
    if has(&["play", "video", "audio", "music", "media", "player", "photo", "image"]) { return "play"; }
    if has(&["upload", "download", "share", "transfer", "network", "sync", "vpn", "proxy"]) { return "upload"; }
    if has(&["search", "launcher", "find"]) { return "search"; }
    if has(&["folder", "file", "explorer", "disk", "archive", "zip", "backup"]) { return "folder"; }
    if has(&["database", "sql", "postgres", "mysql", "mongo"]) { return "database"; }
    if has(&["scan", "screenshot", "capture", "ocr"]) { return "scan"; }
    if has(&["cpu", "system", "windows", "utility", "monitor", "driver", "power", "window"]) { return "cpu"; }
    const ICONS: [&str; 8] = ["cube", "window", "folder", "play", "search", "upload", "database", "file"];
    ICONS[(stable_hash(&text) % ICONS.len() as u64) as usize]
}

fn push_unique(out: &mut Vec<String>, v: &str) {
    if !out.iter().any(|x| x == v) { out.push(v.to_string()); }
}

fn classify_topics(name: &str, desc: &str, topics: &[String], language: &str) -> Vec<String> {
    let mut text = format!("{} {}", name, desc).to_lowercase();
    for t in topics { text.push(' '); text.push_str(&t.to_lowercase()); }
    let has = |keys: &[&str]| keys.iter().any(|k| text.contains(k));
    let mut out: Vec<String> = Vec::new();
    if has(&["video", "audio", "music", "photo", "image", "media", "player", "screenshot", "recorder", "stream", "podcast", "transcod", "ffmpeg", "camera", "gif", "canvas", "paint", "drawing"]) { push_unique(&mut out, "media"); }
    if has(&["network", "vpn", "proxy", "ssh", "torrent", "download", "ftp", "share", "sync", "dns", "wireguard", "tunnel", "remote", "mesh", "browser", "http client"]) { push_unique(&mut out, "network"); }
    if has(&["file", "explorer", "disk", "zip", "archive", "backup", "folder", "note", "markdown", "pdf", "document", "rename"]) { push_unique(&mut out, "files"); }
    if has(&["developer", "programming", "code", "coding", "git", "cli", "terminal", "build", "package", "database", "sql", "api", "sdk", "compiler", "docker", "kubernetes", "test", "editor", "ide", "agent", "shell", "runtime", "container"]) { push_unique(&mut out, "dev"); }
    if has(&["system", "windows", "utility", "monitor", "tray", "cleaner", "driver", "hardware", "power", "window", "desktop", "process", "registry", "startup", "performance"]) { push_unique(&mut out, "system"); }
    if has(&["productivity", "launcher", "search", "clipboard", "office", "todo", "task", "workspace", "ai", "chat", "assistant", "automation", "calendar", "mail"]) { push_unique(&mut out, "productivity"); }
    if out.is_empty() {
        let l = language.to_lowercase();
        if matches!(l.as_str(), "rust" | "go" | "c" | "c++" | "typescript" | "javascript" | "python" | "java" | "kotlin" | "c#" | "zig") {
            push_unique(&mut out, "dev");
        } else {
            push_unique(&mut out, "productivity");
        }
    }
    out.truncate(2);
    out
}

fn classify_collections(topics: &[String], stars: u64) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in topics {
        match t.as_str() {
            "dev" => push_unique(&mut out, "dev"),
            "media" => push_unique(&mut out, "media"),
            "productivity" => push_unique(&mut out, "productivity"),
            "system" | "files" | "network" => push_unique(&mut out, "basics"),
            _ => {}
        }
    }
    if stars >= 30000 { push_unique(&mut out, "basics"); }
    if out.is_empty() { push_unique(&mut out, "basics"); }
    out
}

fn bare_item(repo: &str) -> DiscoveryItem {
    let name = repo.rsplit('/').next().unwrap_or(repo).to_string();
    let hash = stable_hash(&repo.to_lowercase());
    let topics = vec!["productivity".to_string()];
    DiscoveryItem {
        repo: repo.to_string(),
        program: name.clone(),
        description: format!("{name}：来自 GitHub 的开源软件。"),
        topics: topics.clone(),
        icon: pick_icon(&name, "", &[]).to_string(),
        tone: pick_tone(hash).to_string(),
        collections: classify_collections(&topics, 0),
        status: "pending".into(),
        ..Default::default()
    }
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn search_item_from_github(raw: &Value) -> Option<DiscoveryItem> {
    let repo = raw["full_name"].as_str()?.trim().to_string();
    if !crate::updates::valid_repo(&repo) { return None; }
    let name = raw["name"].as_str().map(String::from).unwrap_or_else(|| repo.rsplit('/').next().unwrap_or(&repo).to_string());
    let desc = raw["description"].as_str().unwrap_or("").trim().to_string();
    let raw_topics: Vec<String> = raw["topics"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
    let language = raw["language"].as_str().unwrap_or("");
    let stars = raw["stargazers_count"].as_u64().unwrap_or(0);
    let license = raw["license"]["spdx_id"].as_str().filter(|s| !s.is_empty() && *s != "NOASSERTION").unwrap_or("").to_string();
    let topics = classify_topics(&name, &desc, &raw_topics, language);
    let collections = classify_collections(&topics, stars);
    Some(DiscoveryItem {
        repo: repo.clone(),
        program: name.clone(),
        description: if desc.is_empty() { format!("{name}：来自 GitHub 的开源软件。") } else { desc },
        topics,
        stars,
        license,
        icon: pick_icon(&name, "", &raw_topics).to_string(),
        tone: pick_tone(stable_hash(&repo.to_lowercase())).to_string(),
        collections,
        html_url: raw["html_url"].as_str().unwrap_or("").to_string(),
        status: "pending".into(),
        ..Default::default()
    })
}

fn parse_github_search(json: &Value) -> Vec<DiscoveryItem> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for raw in json["items"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
        let Some(item) = search_item_from_github(raw) else { continue };
        if seen.insert(item.repo.to_lowercase()) { out.push(item); }
    }
    out
}

/// 在整个 GitHub 上搜索仓库；结果不写进货架缓存，点详情时再按需拉取发布信息。
pub fn search(query: &str) -> Value {
    let q = query.trim();
    if q.is_empty() { return json!({"ok": false, "error": "请输入要搜索的软件名或仓库名"}); }
    if q.chars().count() > 120 { return json!({"ok": false, "error": "搜索关键词太长，请精简到 120 个字符以内"}); }
    let url = format!("https://api.github.com/search/repositories?q={}&per_page=30", url_encode(q));
    let token = crate::features::stored_github_token();
    let mut req = build_agent().get(&url)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/vnd.github+json");
    if let Some(t) = token.as_deref().filter(|t| !t.is_empty()) { req = req.header("Authorization", &format!("Bearer {t}")); }
    let mut resp = match req.call() {
        Ok(r) => r,
        Err(e) => return json!({"ok": false, "error": format!("GitHub 搜索失败：{e}")}),
    };
    let status = resp.status().as_u16();
    let body = resp.body_mut().read_to_string().unwrap_or_default();
    let json: Value = serde_json::from_str(&body).unwrap_or_else(|_| json!({}));
    if status != 200 {
        let msg = json["message"].as_str().unwrap_or("");
        let error = if status == 403 || status == 429 {
            if token.is_some() { format!("GitHub 搜索额度不足或请求受限（HTTP {status}）。请稍后重试，或检查令牌权限。{msg}") }
            else { format!("GitHub 匿名搜索额度已用完（HTTP {status}），请到「设置 → 更新与发现」填写个人访问令牌后重试。{msg}") }
        } else if status == 422 { format!("GitHub 无法理解这个搜索关键词：{msg}") }
        else { format!("GitHub 搜索失败（HTTP {status}）：{msg}") };
        return json!({"ok": false, "error": error});
    }
    let items = parse_github_search(&json);
    let total = json["total_count"].as_u64().unwrap_or(items.len() as u64);
    json!({"ok": true, "items": items, "total_count": total, "query": q})
}

fn komi_item_to_discovery(raw: &Value, cached: Option<&DiscoveryItem>) -> Option<DiscoveryItem> {
    let repo = raw["fullName"].as_str()?.trim().to_string();
    if !crate::updates::valid_repo(&repo) { return None; }
    if raw.get("hasInstallersWindows").and_then(Value::as_bool) == Some(false) { return None; }
    let seed = SEEDS.iter().find(|s| s.repo.eq_ignore_ascii_case(&repo));
    let name = raw["name"].as_str().map(String::from).unwrap_or_else(|| repo.rsplit('/').next().unwrap_or(&repo).to_string());
    let desc = raw["description"].as_str().unwrap_or("").trim().to_string();
    let raw_topics: Vec<String> = raw["topics"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
    let language = raw["language"].as_str().unwrap_or("");
    let stars = raw["stargazersCount"].as_u64().unwrap_or(0);
    let license = raw["licenseSpdxId"].as_str().filter(|s| !s.is_empty()).or_else(|| raw["licenseName"].as_str()).unwrap_or("").to_string();
    let tag = raw["latestReleaseTag"].as_str().unwrap_or("").trim().to_string();
    let raw_date = raw["latestReleaseDate"].as_str().unwrap_or("").to_string();
    let release_date: String = raw_date.chars().take(10).collect();
    let mut item = cached.cloned().unwrap_or_default();
    let old_tag = item.tag.clone();
    if let Some(s) = seed {
        item.program = s.program.to_string();
        item.description = s.description.to_string();
        item.topics = s.topics.iter().map(|t| t.to_string()).collect();
        item.stars = if stars > 0 { stars } else { s.stars };
        item.license = s.license.to_string();
        item.icon = s.icon.to_string();
        item.tone = s.tone.to_string();
        item.collections = s.collections.iter().map(|t| t.to_string()).collect();
    } else {
        let topics = classify_topics(&name, &desc, &raw_topics, language);
        let collections = classify_collections(&topics, stars);
        let hash = stable_hash(&repo.to_lowercase());
        item.program = name.clone();
        item.description = if desc.is_empty() { format!("{name}：来自 GitHub 的开源软件。") } else { desc.clone() };
        item.topics = topics;
        item.stars = stars;
        item.license = license;
        item.icon = pick_icon(&name, &desc, &raw_topics).to_string();
        item.tone = pick_tone(hash).to_string();
        item.collections = collections;
    }
    if !tag.is_empty() && old_tag != tag {
        // 新版本：旧的资产与发布说明作废，等详情页按需重新拉取。
        item.release_notes.clear();
        item.assets.clear();
        item.html_url.clear();
        item.release_name.clear();
        item.release_id = 0;
    }
    item.repo = repo;
    if !tag.is_empty() {
        item.tag = tag.clone();
        item.latest_version = tag.trim_start_matches('v').to_string();
        item.status = "ok".into();
    }
    if !release_date.is_empty() { item.release_date = release_date; }
    if item.status.is_empty() { item.status = if item.latest_version.is_empty() { "pending".into() } else { "ok".into() }; }
    item.fetched_at = now_unix();
    item.error.clear();
    Some(item)
}

struct KomiPage {
    items: Vec<DiscoveryItem>,
    page: u32,
    has_more: bool,
    rotation: String,
}

fn parse_komi_page(page_json: &Value, cached_items: &[DiscoveryItem]) -> KomiPage {
    let mut seen = std::collections::HashSet::new();
    let mut items = Vec::new();
    for raw in page_json["items"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
        let repo = raw["fullName"].as_str().unwrap_or("").trim();
        if repo.is_empty() || !seen.insert(repo.to_lowercase()) { continue; }
        let cached = cached_items.iter().find(|it| it.repo.eq_ignore_ascii_case(repo));
        if let Some(item) = komi_item_to_discovery(raw, cached) { items.push(item); }
    }
    KomiPage {
        items,
        page: page_json["page"].as_u64().unwrap_or(1) as u32,
        has_more: page_json["hasMore"].as_bool().or_else(|| page_json["has_more"].as_bool()).unwrap_or(false),
        rotation: page_json["rotation"].as_str().unwrap_or("").to_string(),
    }
}

fn fetch_komi_page(page: u32) -> Result<Value, String> {
    let url = format!("{}?platform=windows&page={}&limit={}", KOMI_FEED_URL, page.max(1), KOMI_PAGE_LIMIT);
    let agent = build_agent();
    let mut resp = agent.get(&url)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/json")
        .call()
        .map_err(|e| format!("发现目录服务请求失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("发现目录服务返回 HTTP {}", resp.status().as_u16()));
    }
    let body = resp.body_mut().read_to_string().map_err(|e| format!("读取发现目录响应失败：{e}"))?;
    serde_json::from_str(&body).map_err(|e| format!("解析发现目录响应失败：{e}"))
}

fn refresh_item(repo: &str, seed: Option<&DiscoverySeed>, old: Option<DiscoveryItem>, token: Option<&str>) -> DiscoveryItem {
    let old_clean = old.clone();
    let mut item = match seed {
        Some(s) => merge_with_seed(s, old.as_ref()),
        None => old.clone().unwrap_or_else(|| bare_item(repo)),
    };
    item.fetched_at = now_unix();
    match crate::updates::fetch_releases(repo, token) {
        Err(e) => {
            item.error = e;
            if item.latest_version.is_empty() { item.status = "error".into(); }
            item
        }
        Ok(list) => {
            let releases: Vec<Value> = list.into_iter().filter(|r| !r["draft"].as_bool().unwrap_or(false)).collect();
            let chosen = releases.iter().find(|r| !r["prerelease"].as_bool().unwrap_or(false)).or_else(|| releases.first());
            let Some(chosen) = chosen else {
                item.error = "仓库没有可用的发布".into();
                if item.latest_version.is_empty() { item.status = "error".into(); }
                return item;
            };
            item.tag = chosen["tag_name"].as_str().unwrap_or("").to_string();
            item.latest_version = item.tag.trim_start_matches('v').to_string();
            item.release_name = chosen["name"].as_str().unwrap_or("").to_string();
            item.release_notes = chosen["body"].as_str().unwrap_or("").chars().take(8000).collect();
            item.release_date = chosen["published_at"].as_str().unwrap_or("").chars().take(10).collect();
            item.prerelease = chosen["prerelease"].as_bool().unwrap_or(false);
            item.release_id = chosen["id"].as_u64().unwrap_or(0);
            item.html_url = chosen["html_url"].as_str().unwrap_or("").to_string();
            item.assets = parse_assets(chosen);
            item.readme = old_clean.as_ref().map(|o| o.readme.clone()).unwrap_or_default();
            item.readme_variant = old_clean.as_ref().map(|o| o.readme_variant.clone()).unwrap_or_default();
            item.status = "ok".into();
            item.error.clear();
            item
        }
    }
}

fn build_agent() -> ureq::Agent {
    let proxy_url = crate::store::load().settings.proxy_url.trim().to_string();
    let mut builder = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(20)))
        .http_status_as_error(false);
    if !proxy_url.is_empty() { if let Ok(proxy) = ureq::Proxy::new(&proxy_url) { builder = builder.proxy(Some(proxy)); } }
    builder.build().into()
}

/// 判断文件名是否中文版 README，返回优先级（数字越小越优先）：0 简体，1 通用 zh，2 CN，3 繁体。
fn chinese_readme_rank(name: &str) -> Option<u8> {
    let lower = name.trim().to_lowercase();
    if lower.is_empty() { return None; }
    let (base, ext) = match lower.rsplit_once('.') { Some((b, e)) => (b, e), None => (lower.as_str(), "") };
    if !matches!(ext, "" | "md" | "markdown" | "txt" | "rst" | "text") { return None; }
    if !base.starts_with("readme") { return None; }
    let rest = base.trim_start_matches("readme");
    let norm: String = rest.chars().map(|c| if matches!(c, '_' | '-' | '.' | ' ') { '-' } else { c }).collect();
    let norm = norm.trim_matches('-');
    let has = |p: &str| norm == p || norm.starts_with(&format!("{p}-")) || norm.contains(&format!("-{p}-")) || norm.ends_with(&format!("-{p}"));
    if has("zh-cn") || has("zhcn") || has("zh-hans") || has("zhhans") || norm.contains("chinese") || lower.contains("中文") || norm.contains("简体") { return Some(0); }
    if has("zh-tw") || has("zh-hk") || has("zh-hant") || has("zhtw") || lower.contains("繁體") || lower.contains("繁体") { return Some(3); }
    if has("zh") { return Some(1); }
    if has("cn") || has("china") { return Some(2); }
    None
}

/// 路径编码：保留 URL 安全字符与 '/'，其余按 UTF-8 字节转义（中文文件名也能访问）。
fn encode_path(path: &str) -> String {
    let mut out = String::new();
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') { out.push(b as char); }
        else { out.push_str(&format!("%{b:02X}")); }
    }
    out
}

/// 列出仓库某个目录（path 为空表示根目录）：(文件名, 仓库内路径, download_url, 是否目录)。
fn list_github_dir(agent: &ureq::Agent, repo: &str, path: &str, token: Option<&str>) -> Result<Vec<(String, String, String, bool)>, String> {
    let url = if path.is_empty() { format!("https://api.github.com/repos/{repo}/contents") }
        else { format!("https://api.github.com/repos/{repo}/contents/{}", encode_path(path)) };
    let mut req = agent.get(&url).header("User-Agent", USER_AGENT).header("Accept", "application/vnd.github+json");
    if let Some(t) = token.filter(|t| !t.is_empty()) { req = req.header("Authorization", &format!("Bearer {t}")); }
    let mut resp = req.call().map_err(|e| e.to_string())?;
    if !resp.status().is_success() { return Err(format!("HTTP {}", resp.status().as_u16())); }
    let body = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    if let Some(arr) = v.as_array() {
        for e in arr {
            let name = e["name"].as_str().unwrap_or("").to_string();
            let p = e["path"].as_str().unwrap_or("").to_string();
            if name.is_empty() || p.is_empty() { continue; }
            let dl = e["download_url"].as_str().unwrap_or("").to_string();
            let is_dir = e["type"].as_str() == Some("dir");
            out.push((name, p, dl, is_dir));
        }
    }
    Ok(out)
}

/// 在目录条目里挑最好的中文 README：返回 (优先级, 小写路径, 原路径, download_url)。
fn pick_chinese_readme(entries: &[(String, String, String, bool)]) -> Option<(u8, String, String, String)> {
    let mut best: Option<(u8, String, String, String)> = None;
    for (name, path, dl, is_dir) in entries {
        if *is_dir { continue; }
        let Some(rank) = chinese_readme_rank(name) else { continue; };
        let key_lower = path.to_lowercase();
        let better = match &best { None => true, Some((br, bk, _, _)) => rank < *br || (rank == *br && key_lower.as_str() < bk.as_str()) };
        if better { best = Some((rank, key_lower, path.clone(), dl.clone())); }
    }
    best
}

/// 在仓库根目录以及 docs/doc/documentation 子目录里寻找中文版 README，返回 (仓库内路径, download_url)。
fn find_chinese_readme(agent: &ureq::Agent, repo: &str, token: Option<&str>) -> Option<(String, String)> {
    let root = list_github_dir(agent, repo, "", token).ok()?;
    let mut best = pick_chinese_readme(&root);
    if best.is_none() {
        for (name, path, _, is_dir) in &root {
            if *is_dir && matches!(name.to_lowercase().as_str(), "docs" | "doc" | "documentation") {
                if let Ok(sub) = list_github_dir(agent, repo, path, token) {
                    if let Some(c) = pick_chinese_readme(&sub) { best = Some(c); break; }
                }
            }
        }
    }
    best.map(|(_, _, path, dl)| (path, dl))
}

fn fetch_text(agent: &ureq::Agent, url: &str, accept: &str, token: Option<&str>) -> Result<String, String> {
    let mut req = agent.get(url).header("User-Agent", USER_AGENT).header("Accept", accept);
    if let Some(t) = token.filter(|t| !t.is_empty()) { req = req.header("Authorization", &format!("Bearer {t}")); }
    let mut resp = req.call().map_err(|e| format!("GitHub README 请求失败：{e}"))?;
    if !resp.status().is_success() { return Err(format!("GitHub README 请求失败：HTTP {}", resp.status().as_u16())); }
    let body = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    Ok(body.chars().take(12000).collect())
}

/// 读取仓库 README：有中文版优先中文版，没有或获取失败时回退默认 README；返回 (正文, "zh"|"default")。
fn fetch_readme(repo: &str, token: Option<&str>) -> Result<(String, String), String> {
    let agent = build_agent();
    if let Some((path, download_url)) = find_chinese_readme(&agent, repo, token) {
        if !download_url.is_empty() {
            if let Ok(text) = fetch_text(&agent, &download_url, "application/vnd.github.raw", token) {
                if !text.trim().is_empty() { return Ok((text, "zh".to_string())); }
            }
        }
        if !path.is_empty() {
            let api_url = format!("https://api.github.com/repos/{repo}/contents/{}", encode_path(&path));
            if let Ok(text) = fetch_text(&agent, &api_url, "application/vnd.github.raw", token) {
                if !text.trim().is_empty() { return Ok((text, "zh".to_string())); }
            }
        }
    }
    let url = format!("https://api.github.com/repos/{repo}/readme");
    let text = fetch_text(&agent, &url, "application/vnd.github.raw", token)?;
    Ok((text, "default".to_string()))
}

pub fn feed() -> Value {
    let cache = load_cache();
    let now = now_unix();
    let mut items: Vec<DiscoveryItem> = Vec::new();
    if !cache.feed_repos.is_empty() {
        for repo in &cache.feed_repos {
            if let Some(it) = cache.items.iter().find(|x| x.repo.eq_ignore_ascii_case(repo)) { items.push(it.clone()); }
        }
    }
    let source = if items.is_empty() || cache.source.is_empty() { "seeds".to_string() } else { cache.source.clone() };
    let mut page = cache.page;
    let mut has_more = cache.has_more;
    let mut rotation = cache.rotation.clone();
    if items.is_empty() {
        items = merged_items(&cache);
        page = 0;
        has_more = true;
        rotation.clear();
    }
    let stale = cache.feed_repos.is_empty() || is_stale(cache.checked_at, now);
    json!({
        "ok": true,
        "items": items,
        "checked_at": cache.checked_at,
        "stale": stale,
        "total": cache.feed_repos.len().max(SEEDS.len()),
        "page": page,
        "has_more": has_more,
        "rotation": rotation,
        "source": source,
    })
}

pub fn refresh(page: Option<u32>) -> Value {
    let mut cache = load_cache();
    let target = match page {
        Some(p) if p >= 1 => p,
        _ => if cache.source == "komi" && cache.page >= 1 { cache.page } else { 1 },
    };
    match fetch_komi_page(target) {
        Ok(page_json) => {
            let parsed = parse_komi_page(&page_json, &cache.items);
            let page_no = parsed.page;
            let has_more = parsed.has_more;
            let rotation = parsed.rotation.clone();
            let items = parsed.items;
            let fetched = items.len();
            for item in &items {
                if let Some(slot) = cache.items.iter_mut().find(|it| it.repo.eq_ignore_ascii_case(&item.repo)) { *slot = item.clone(); }
                else { cache.items.push(item.clone()); }
            }
            let now = now_unix();
            cache.version = 1;
            cache.checked_at = now;
            cache.page = page_no;
            cache.has_more = has_more;
            cache.rotation = rotation;
            cache.feed_repos = items.iter().map(|it| it.repo.clone()).collect();
            cache.source = "komi".into();
            let save_error = save_cache(&cache).err().unwrap_or_default();
            json!({
                "ok": save_error.is_empty(),
                "items": items,
                "checked_at": now,
                "stale": false,
                "fetched": fetched,
                "failed": 0,
                "page": page_no,
                "has_more": has_more,
                "rotation": cache.rotation,
                "source": "komi",
                "error": save_error,
            })
        }
        Err(e) => {
            let items: Vec<DiscoveryItem> = if !cache.feed_repos.is_empty() {
                cache.feed_repos.iter().filter_map(|r| cache.items.iter().find(|it| it.repo.eq_ignore_ascii_case(r)).cloned()).collect()
            } else { merged_items(&cache) };
            let now = now_unix();
            let source = if items.is_empty() || cache.feed_repos.is_empty() || cache.source.is_empty() { "seeds" } else { cache.source.as_str() };
            json!({
                "ok": false,
                "error": format!("发现目录读取失败：{e}"),
                "items": items,
                "page": cache.page,
                "has_more": cache.has_more,
                "rotation": cache.rotation,
                "checked_at": cache.checked_at,
                "stale": cache.feed_repos.is_empty() || is_stale(cache.checked_at, now),
                "source": source,
            })
        }
    }
}

pub fn detail(repo: &str) -> Value {
    let repo = repo.trim();
    if !crate::updates::valid_repo(repo) { return json!({"ok": false, "error": "仓库名应为 owner/repo"}); }
    let mut cache = load_cache();
    let seed = SEEDS.iter().find(|s| s.repo.eq_ignore_ascii_case(repo));
    let old = cache.items.iter().find(|it| it.repo.eq_ignore_ascii_case(repo)).cloned()
        .or_else(|| seed.map(seed_item));
    let mut item = old.clone().unwrap_or_else(|| bare_item(repo));
    let token = crate::features::stored_github_token();
    let needs_release = item.latest_version.is_empty() || item.assets.is_empty() || item.status == "pending";
    if needs_release {
        let refreshed = refresh_item(repo, seed, Some(item.clone()), token.as_deref());
        if refreshed.error.is_empty() || refreshed.latest_version.is_empty() { item = refreshed; }
        else { item.error = refreshed.error; }
    }
    if item.readme.trim().is_empty() || item.readme_variant.is_empty() {
        if let Ok((text, variant)) = fetch_readme(repo, token.as_deref()) {
            item.readme = text;
            item.readme_variant = variant;
        }
    }
    if let Some(slot) = cache.items.iter_mut().find(|it| it.repo.eq_ignore_ascii_case(repo)) { *slot = item.clone(); }
    else { cache.items.push(item.clone()); }
    if cache.version == 0 { cache.version = 1; }
    let save_error = save_cache(&cache).err().unwrap_or_default();
    json!({"ok": save_error.is_empty(), "item": item, "error": save_error})
}

pub fn add_source(repo: &str, asset_id: Option<u64>) -> Value {
    let repo = repo.trim();
    if !crate::updates::valid_repo(repo) { return json!({"ok": false, "error": "仓库名应为 owner/repo"}); }
    let mut cache = load_cache();
    let seed = SEEDS.iter().find(|s| s.repo.eq_ignore_ascii_case(repo));
    let mut item = cache.items.iter().find(|it| it.repo.eq_ignore_ascii_case(repo)).cloned()
        .or_else(|| seed.map(seed_item))
        .unwrap_or_else(|| bare_item(repo));
    if item.assets.is_empty() || item.latest_version.is_empty() || item.status == "pending" {
        let token = crate::features::stored_github_token();
        item = refresh_item(repo, seed, Some(item.clone()), token.as_deref());
        if let Some(slot) = cache.items.iter_mut().find(|it| it.repo.eq_ignore_ascii_case(repo)) { *slot = item.clone(); }
        else { cache.items.push(item.clone()); }
        let _ = save_cache(&cache);
    }
    if item.latest_version.is_empty() {
        let msg = if item.error.is_empty() { "还没有拉取到可用发布，请先刷新发现".to_string() } else { item.error.clone() };
        return json!({"ok": false, "error": msg});
    }
    let asset = asset_id.and_then(|id| item.assets.iter().find(|a| a.id == id).cloned())
        .or_else(|| item.assets.iter().find(|a| a.recommended).cloned())
        .or_else(|| item.assets.iter().find(|a| a.platform == "windows" && !a.url.is_empty()).cloned());
    let Some(asset) = asset else { return json!({"ok": false, "error": "这个发布没有可用的 Windows 安装资产"}); };
    if asset.sha256.is_empty() { return json!({"ok": false, "error": "这个资产没有提供 SHA-256 摘要，无法安全加入更新源"}); }
    let mut db = crate::store::load();
    let id = format!("src-{}", crate::util::slug(repo));
    let existing = db.sources.iter().find(|s| s.id == id).cloned();
    let local_version = existing.as_ref().map(|s| s.local_version.clone()).unwrap_or_default();
    let src = GithubSource {
        id: id.clone(),
        repo: repo.to_string(),
        program: existing.as_ref().map(|s| s.program.clone()).unwrap_or_else(|| item.program.clone()),
        local_version,
        latest_version: item.latest_version.clone(),
        asset: asset.name.clone(),
        asset_url: asset.url.clone(),
        asset_sha256: asset.sha256.clone(),
        release_notes: item.release_notes.clone(),
        release_date: item.release_date.clone(),
        prerelease: item.prerelease,
        status: "ok".into(),
        confidence: "high".into(),
        reason: "从软件发现加入".into(),
        checked_at: now_unix(),
        download_ready: false,
    };
    match crate::updates::upsert_source(&mut db, src) {
        Ok(()) => json!({"ok": true, "id": id, "asset": asset.name}),
        Err(e) => json!({"ok": false, "error": e}),
    }
}

pub fn known_repo_list() -> Vec<&'static str> { SEEDS.iter().map(|s| s.repo).collect() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_platform_and_arch_classification() {
        let (platform, arch) = classify_asset("PowerToysUserSetup-0.95.0-x64.exe");
        assert_eq!(platform, "windows");
        assert_eq!(arch, "x64");
        let (platform, arch) = classify_asset("PowerToysUserSetup-0.95.0-arm64.exe");
        assert_eq!(platform, "windows");
        assert_eq!(arch, "arm64");
        let (platform, _) = classify_asset("PowerToys-x64.dmg");
        assert_eq!(platform, "macos");
    }

    #[test]
    fn parses_komi_feed_items_and_pagination() {
        let raw = serde_json::json!({
            "items": [
                {"fullName":"acme/widget","name":"widget","description":"A fast video player and converter","stargazersCount":12345,"licenseSpdxId":"MIT","language":"Rust","topics":["video","media"],"hasInstallersWindows":true,"latestReleaseTag":"v1.2.3","latestReleaseDate":"2026-12-28 21:09:31+00"},
                {"fullName":"bad repo","name":"bad","hasInstallersWindows":true},
                {"fullName":"acme/other","name":"other","description":"File manager","stargazersCount":5000,"licenseSpdxId":null,"language":"Go","topics":["files"],"hasInstallersWindows":false,"latestReleaseTag":"v0.1","latestReleaseDate":"2026-12-01 00:00:00+00"}
            ],
            "page": 2, "hasMore": true, "rotation": "2026-12-29"
        });
        let parsed = parse_komi_page(&raw, &[]);
        assert_eq!(parsed.page, 2);
        assert!(parsed.has_more);
        assert_eq!(parsed.rotation, "2026-12-29");
        assert_eq!(parsed.items.len(), 1);
        let it = &parsed.items[0];
        assert_eq!(it.repo, "acme/widget");
        assert_eq!(it.latest_version, "1.2.3");
        assert_eq!(it.release_date, "2026-12-28");
        assert!(it.topics.iter().any(|t| t == "media"));
        assert!(!it.collections.is_empty());
        assert_eq!(it.status, "ok");
        assert_eq!(it.stars, 12345);
        assert!(!it.icon.is_empty());
    }

    #[test]
    fn derives_topics_and_collections_for_unknown_repo() {
        let topics = classify_topics("tool", "A tiny developer CLI for git", &[], "Rust");
        assert!(topics.iter().any(|t| t == "dev"));
        let cols = classify_collections(&topics, 100);
        assert!(cols.contains(&"dev".to_string()));
    }

    #[test]
    fn seed_catalog_is_valid_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for seed in SEEDS {
            assert!(crate::updates::valid_repo(seed.repo), "invalid repo {}", seed.repo);
            assert!(seen.insert(seed.repo.to_ascii_lowercase()), "duplicate repo {}", seed.repo);
        }
        assert!(SEEDS.len() >= 10);
    }

    #[test]
    fn encodes_search_query_and_parses_github_repositories() {
        assert_eq!(url_encode("winc rust"), "winc%20rust");
        let raw = serde_json::json!({
            "total_count": 2,
            "items": [
                {"full_name":"DEEIX-AI/Winc","name":"Winc","description":"A tiny Windows UI toolkit","stargazers_count":321,"language":"Rust","topics":["ui","windows"],"license":{"spdx_id":"MIT"},"html_url":"https://github.com/DEEIX-AI/Winc"},
                {"full_name":"bad repo","name":"bad"},
                {"full_name":"DEEIX-AI/Winc","name":"Winc"}
            ]
        });
        let items = parse_github_search(&raw);
        assert_eq!(items.len(), 1);
        let it = &items[0];
        assert_eq!(it.repo, "DEEIX-AI/Winc");
        assert_eq!(it.program, "Winc");
        assert_eq!(it.stars, 321);
        assert_eq!(it.license, "MIT");
        assert_eq!(it.html_url, "https://github.com/DEEIX-AI/Winc");
        assert!(!it.icon.is_empty() && !it.tone.is_empty());
    }

    #[test]
    fn prefers_simplified_chinese_readme_names() {
        assert_eq!(chinese_readme_rank("README.zh-CN.md"), Some(0));
        assert_eq!(chinese_readme_rank("README_zh_CN.md"), Some(0));
        assert_eq!(chinese_readme_rank("README.zh-Hans.md"), Some(0));
        assert_eq!(chinese_readme_rank("README_CN.md"), Some(2));
        assert_eq!(chinese_readme_rank("README_zh.md"), Some(1));
        assert_eq!(chinese_readme_rank("README_zh-TW.md"), Some(3));
        assert_eq!(chinese_readme_rank("README-中文.md"), Some(0));
        assert_eq!(chinese_readme_rank("README.md"), None);
        assert_eq!(chinese_readme_rank("README_en.md"), None);
        assert_eq!(chinese_readme_rank("CONTRIBUTING_zh.md"), None);
        assert_eq!(chinese_readme_rank("README_changelog.md"), None);
    }

    #[test]
    fn picks_best_chinese_readme_and_encodes_path() {
        let entries = vec![
            ("README.md".to_string(), "README.md".to_string(), "u1".to_string(), false),
            ("README_zh.md".to_string(), "README_zh.md".to_string(), "u2".to_string(), false),
            ("README.zh-CN.md".to_string(), "README.zh-CN.md".to_string(), "u3".to_string(), false),
            ("README_zh-TW.md".to_string(), "README_zh-TW.md".to_string(), "u4".to_string(), false),
            ("docs".to_string(), "docs".to_string(), String::new(), true),
        ];
        let best = pick_chinese_readme(&entries).unwrap();
        assert_eq!(best.2, "README.zh-CN.md");
        assert_eq!(best.3, "u3");
        assert_eq!(encode_path("文档/README 中文.md"), "%E6%96%87%E6%A1%A3/README%20%E4%B8%AD%E6%96%87.md");
    }
}
