//! 更新源：GitHub 发布页核对、版本比较、资产挑选
use crate::model::*;
use crate::store::{GithubSource, Db};
use crate::util;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Clone, Debug)]
struct Release {
    tag_name: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    published_at: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize, Clone, Debug)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
}

pub const API: &str = "https://api.github.com";

/// 比较两个版本号：返回 Ordering。容忍 v 前缀、日期版本、后缀
pub fn compare_version(a: &str, b: &str) -> std::cmp::Ordering {
    let pa = parse_ver(a);
    let pb = parse_ver(b);
    for i in 0..4 {
        let x = pa.get(i).copied().unwrap_or(0);
        let y = pb.get(i).copied().unwrap_or(0);
        if x != y { return x.cmp(&y); }
    }
    std::cmp::Ordering::Equal
}

fn parse_ver(s: &str) -> Vec<u64> {
    let s = s.trim().trim_start_matches('v').trim_start_matches('V');
    // 取开头的一段数字与点
    let mut ends = 0;
    for (i, c) in s.char_indices() {
        if c.is_ascii_digit() || c == '.' { ends = i + 1; } else { break; }
    }
    s[..ends]
        .split('.')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse::<u64>().unwrap_or(0))
        .collect()
}

pub fn is_newer(local: &str, remote: &str) -> bool {
    if remote.trim().is_empty() { return false; }
    if local.trim().is_empty() { return true; }
    compare_version(remote, local) == std::cmp::Ordering::Greater
}

/// 需要什么架构的资产
pub fn prefer_arch(name: &str) -> bool {
    let l = name.to_lowercase();
    if l.contains("arm64") || l.contains("aarch64") { return false; }
    l.contains("x64") || l.contains("amd64") || l.contains("win64")
}

fn pick_asset(assets: &[Asset]) -> Option<&Asset> {
    // 优先：架构匹配 + 安装包形态
    let installerish = |n: &str| {
        let l = n.to_lowercase();
        l.ends_with(".exe") || l.ends_with(".msi") || l.ends_with(".zip")
    };
    let mut best: Option<&Asset> = None;
    for a in assets {
        if !installerish(&a.name) { continue; }
        let score = (prefer_arch(&a.name) as u8) * 2
            + (a.name.to_lowercase().ends_with(".exe") as u8)
            + (!a.name.to_lowercase().contains("portable") as u8);
        if best.is_none() || score > 2 { best = Some(a); }
    }
    best.or_else(|| assets.first())
}

fn agent() -> ureq::Agent {
    let proxy_url = crate::store::load().settings.proxy_url.trim().to_string();
    let mut builder = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(20)));
    if !proxy_url.is_empty() { if let Ok(proxy) = ureq::Proxy::new(&proxy_url) { builder = builder.proxy(Some(proxy)); } }
    builder.build().into()
}

/// 取一个仓库的 release 列表
pub fn fetch_releases(repo: &str, token: Option<&str>) -> std::result::Result<Vec<serde_json::Value>, String> {
    let url = format!("{}/repos/{}/releases?per_page=10", API, repo);
    let agent = agent();
    let mut req = agent.get(&url).header("User-Agent", "StackDeck/0.9.3");
    if let Some(t) = token.filter(|t| !t.is_empty()) {
        req = req.header("Authorization", &format!("Bearer {}", t));
    }
    let mut resp = req.call().map_err(|e| format!("GitHub 请求失败: {}", e))?;
    let body = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    if let Some(arr) = v.as_array() {
        return Ok(arr.clone());
    }
    if v.get("message").is_some() {
        return Err(v.get("message").unwrap().as_str().unwrap_or("GitHub 返回错误").to_string());
    }
    Ok(vec![])
}

/// 核对一个源：返回更新后的 GithubSource
pub fn check_source(src: &GithubSource, token: Option<&str>) -> GithubSource {
    let mut s = src.clone();
    s.checked_at = util::now_unix();
    match fetch_releases(&src.repo, token) {
        Err(e) => {
            s.status = "error".into();
            s.reason = e;
            s
        }
        Ok(list) => {
            let mut releases: Vec<Release> = list
                .iter()
                .filter_map(|v| serde_json::from_value::<Release>(v.clone()).ok())
                .collect();
            releases.retain(|r| !r.draft);
            if releases.is_empty() {
                s.status = "error".into();
                s.reason = "仓库没有可用的发布".into();
                return s;
            }
            let stable = releases.iter().find(|r| !r.prerelease);
            let allow_pre = crate::store::load().settings.prerelease_policy == "allow";
            let chosen = if allow_pre {
                match releases.first() { Some(r) => r.clone(), None => return s }
            } else {
                match (stable, releases.first()) {
                    (Some(st), _) => st.clone(),
                    (None, Some(p)) => { s.status = "prerelease_only".into(); s.reason = "只有预发布版本".into(); p.clone() }
                    _ => return s,
                }
            };
            if chosen.prerelease { s.status = "prerelease_only".into(); }
            s.latest_version = chosen.tag_name.trim_start_matches('v').to_string();
            s.release_date = chosen.published_at.chars().take(10).collect();
            s.prerelease = chosen.prerelease;
            if let Some(a) = pick_asset(&chosen.assets) {
                s.asset = a.name.clone();
                s.asset_url = a.browser_download_url.clone();
            }
            s.status = if s.latest_version.is_empty() { "error".into() } else if s.status == "prerelease_only" { "prerelease_only".into() } else { "ok".into() };
            if s.reason.is_empty() {
                s.reason = format!("本地 {} ，源上 {}", s.local_version, s.latest_version);
            }
            s
        }
    }
}

/// 下载一个资产到仓库目录
pub fn download_asset(url: &str, dest_dir: &std::path::Path, file_name: &str, token: Option<&str>) -> std::result::Result<String, String> {
    std::fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let dest = dest_dir.join(file_name);
    let agent = agent();
    let mirror = crate::store::load().settings.mirror_url.trim().trim_end_matches('/').to_string();
    // shortcut: 镜像只改写 github.com 资产地址；第三方镜像拿不到令牌，避免把凭据交给镜像。
    let via_mirror = !mirror.is_empty() && url.starts_with("https://github.com/");
    let final_url = if via_mirror { format!("{}/{}", mirror, url) } else { url.to_string() };
    let mut req = agent.get(&final_url).header("User-Agent", "StackDeck/0.17.0");
    if !via_mirror { if let Some(t) = token.filter(|t| !t.is_empty()) { req = req.header("Authorization", &format!("Bearer {}", t)); } }
    let mut resp = req.call().map_err(|e| format!("下载失败: {}", e))?;
    let bytes = resp.body_mut().read_to_vec().map_err(|e| e.to_string())?;
    std::fs::write(&dest, &bytes).map_err(|e| e.to_string())?;
    Ok(util::sha256_bytes(&bytes))
}

/// 从程序信息猜 GitHub 仓库（自动发现的粗糙版）
pub fn guess_repo(p: &Program) -> Vec<(String, String)> {
    // 返回 (仓库, 理由)
    let mut out = Vec::new();
    let pub_l = p.publisher.to_lowercase();
    let name_slug = p.name.to_lowercase().replace(' ', "-");
    let org = pub_l
        .replace(" corporation", "")
        .replace(" inc.", "")
        .replace(" inc", "")
        .replace(" llc", "")
        .replace(" software", "")
        .replace(' ', "");
    if org.len() >= 2 {
        out.push((format!("{}/{}", org, name_slug), "按发布者与程序名推测".to_string()));
    }
    out
}

/// 列出已知的官方映射（兜底）
pub fn known_repos() -> Vec<(&'static str, &'static str)> {
    vec![
        ("PowerToys", "microsoft/PowerToys"),
        ("Visual Studio Code", "microsoft/vscode"),
        ("Git", "git-for-windows/git"),
        ("7-Zip", "ip7z/7zip"),
        ("ShareX", "ShareX/ShareX"),
        ("FanControl", "Rem0o/FanControl.Releases"),
        ("Clash Verge", "clash-verge-rev/clash-verge-rev"),
        ("Obsidian", "obsidianmd/obsidian-releases"),
        ("Notepad++", "notepad-plus-plus/notepad-plus-plus"),
        ("Everything", "voidtools/Everything"),
    ]
}

pub fn lookup_known(name: &str) -> Option<String> {
    known_repos()
        .into_iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, r)| r.to_string())
}

/// 保存源清单到 db
pub fn upsert_source(db: &mut Db, src: GithubSource) -> std::result::Result<(), String> {
    if let Some(existing) = db.sources.iter_mut().find(|s| s.id == src.id) {
        *existing = src;
    } else {
        db.sources.push(src);
    }
    crate::store::save(db)
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct SourceCard {
    pub id: String,
    pub repo: String,
    pub program: String,
    pub local_version: String,
    pub latest_version: String,
    pub status: String,
    pub reason: String,
    pub asset: String,
    pub prerelease: bool,
    pub release_date: String,
}

pub fn cards(db: &Db) -> Vec<SourceCard> {
    db.sources.iter().map(|s| SourceCard {
        id: s.id.clone(),
        repo: s.repo.clone(),
        program: s.program.clone(),
        local_version: s.local_version.clone(),
        latest_version: s.latest_version.clone(),
        status: s.status.clone(),
        reason: s.reason.clone(),
        asset: s.asset.clone(),
        prerelease: s.prerelease,
        release_date: s.release_date.clone(),
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn version_comparison_handles_prefixes_and_different_lengths() {
        assert!(is_newer("1.2.0", "1.3.0"));
        assert!(is_newer("1.2", "1.2.1"));
        assert!(!is_newer("v1.2.3", "1.2.3"));
        assert!(!is_newer("2.0.0", "1.99.99"));
        assert!(is_newer("", "1.0.0"));
        assert!(!is_newer("1.0.0", ""));
    }
    #[test]
    fn arch_preference_rejects_arm_builds() {
        assert!(prefer_arch("Tool-win64-x64.exe"));
        assert!(!prefer_arch("Tool-arm64.exe"));
    }
}
