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
    #[serde(default)]
    digest: Option<String>,
}

/// 规范化 GitHub 资产摘要（sha256:<hex>）为 64 位小写十六进制；无效或缺失返回空。
pub fn normalize_sha256(digest: &str) -> String {
    let t = digest.trim();
    let hex = t.strip_prefix("sha256:").or_else(|| t.strip_prefix("SHA256:")).unwrap_or(t);
    if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) { hex.to_ascii_lowercase() } else { String::new() }
}

pub const API: &str = "https://api.github.com";
const USER_AGENT: &str = concat!("StackDeck/", env!("CARGO_PKG_VERSION"));

/// 比较两个版本号：返回 Ordering。容忍 v 前缀、日期版本、后缀；比较全部数字段而不是只看前四段。
#[optimize(speed)]
pub fn compare_version(a: &str, b: &str) -> std::cmp::Ordering {
    let pa = parse_ver(a);
    let pb = parse_ver(b);
    let common = pa.len().min(pb.len());
    for i in 0..common {
        if pa[i] != pb[i] { return pa[i].cmp(&pb[i]); }
    }
    if pa.len() == pb.len() { return std::cmp::Ordering::Equal; }
    // 3 段及以上版本：前缀一致时，较短的一方通常是安装登记省略了构建号/修订号
    // （如本机 8.11.7 / 3.1.46，源上 8.11.7.101 / 3.1.46.205697），按同一版本处理。
    if common >= 3 { return std::cmp::Ordering::Equal; }
    // 只有 1~2 段时（如本机 1.2，源上 1.2.1），缺失段按 0 补齐继续比较。
    for i in common..pa.len().max(pb.len()) {
        let x = pa.get(i).copied().unwrap_or(0);
        let y = pb.get(i).copied().unwrap_or(0);
        if x != y { return x.cmp(&y); }
    }
    std::cmp::Ordering::Equal
}

/// 程序名去掉「版本」和版本号片段后的稳定基础名，用于把更新源匹配到当前安装的程序。
fn base_program_name(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    let head = lower.split("版本").next().unwrap_or("").trim().to_string();
    head.split_whitespace()
        .filter(|tok| !tok.chars().any(|c| c.is_ascii_digit()))
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ')
        .collect::<String>()
        .trim()
        .to_string()
}

/// 在已安装程序清单里找更新源对应的程序，并返回它当前真实的登记版本。
/// 先按稳定基础名匹配（忽略程序名里自带的旧版本号），匹配不到再用仓库名片段匹配安装目录或卸载命令。
pub fn installed_program_for<'a>(src: &GithubSource, programs: &'a [Program]) -> Option<&'a Program> {
    let target = base_program_name(&src.program);
    let repo_token = src.repo.rsplit('/').next().unwrap_or("").to_lowercase();
    let clean_token: String = repo_token.chars().filter(|c| c.is_alphanumeric()).collect();
    for p in programs {
        let pb = base_program_name(&p.name);
        let mut hit = !target.is_empty() && pb == target;
        if !hit && clean_token.len() >= 3 {
            let loc = p.install_location.to_lowercase();
            let un = p.uninstall_string.to_lowercase();
            let has_part = |text: &str| text.split(|c: char| !c.is_alphanumeric()).any(|part| part == repo_token || part == clean_token);
            hit = pb == clean_token || has_part(&loc) || has_part(&un);
        }
        if hit { return Some(p); }
    }
    None
}

pub fn installed_version_for(src: &GithubSource, programs: &[Program]) -> Option<String> {
    installed_program_for(src, programs).map(|p| p.version.trim().to_string()).filter(|v| !v.is_empty())
}

#[optimize(speed)]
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

#[optimize(speed)]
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
    // 优先：架构匹配 + 显式安装器命名（setup / installer / install）+ exe/msi 形态；zip 与便携版只作后备。
    // Release 常同时挂桌面安装包和服务端/命令行程序（例如 adgod-home_..._windows-x64.exe），只按架构和扩展名会打平。
    let installerish = |n: &str| {
        let l = n.to_lowercase();
        l.ends_with(".exe") || l.ends_with(".msi") || l.ends_with(".zip")
    };
    let mut best: Option<(&Asset, i32)> = None;
    for a in assets {
        if !installerish(&a.name) { continue; }
        let l = a.name.to_lowercase();
        let mut score: i32 = 0;
        if prefer_arch(&a.name) { score += 20; }
        if l.ends_with(".exe") || l.ends_with(".msi") { score += 10; } else { score -= 10; }
        if l.contains("setup") || l.contains("installer") || l.contains("install") { score += 30; }
        if l.contains("portable") || l.contains("noinstall") { score -= 20; }
        if best.map(|(_, best_score)| score > best_score).unwrap_or(true) { best = Some((a, score)); }
    }
    best.map(|(a, _)| a).or_else(|| assets.first())
}

fn agent() -> ureq::Agent {
    let proxy_url = crate::store::load().settings.proxy_url.trim().to_string();
    let mut builder = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(20))).http_status_as_error(false);
    if !proxy_url.is_empty() { if let Ok(proxy) = ureq::Proxy::new(&proxy_url) { builder = builder.proxy(Some(proxy)); } }
    builder.build().into()
}

/// 下载安装包专用：不设整次请求总超时，避免大文件在慢网络上被 20 秒总超时截断。
fn download_agent() -> ureq::Agent {
    let proxy_url = crate::store::load().settings.proxy_url.trim().to_string();
    let mut builder = ureq::Agent::config_builder()
        .timeout_global(None)
        .timeout_connect(Some(std::time::Duration::from_secs(20)))
        .timeout_recv_response(Some(std::time::Duration::from_secs(30)))
        .timeout_per_read(Some(std::time::Duration::from_secs(120)))
        .http_status_as_error(false);
    if !proxy_url.is_empty() { if let Ok(proxy) = ureq::Proxy::new(&proxy_url) { builder = builder.proxy(Some(proxy)); } }
    builder.build().into()
}

pub const MAX_DOWNLOAD_BYTES: u64 = 2 * 1024 * 1024 * 1024;

fn wait_suffix(seconds: u64) -> String {
    if seconds == 0 { String::new() }
    else if seconds < 60 { format!("，约 {seconds} 秒后重置") }
    else { format!("，约 {} 分钟后重置", (seconds + 59) / 60) }
}

fn github_status_error(code: u16, token_present: bool, remaining: &str, reset: Option<u64>, retry_after: Option<u64>, now: u64) -> String {
    if code == 401 {
        return "GitHub 令牌无效或已过期（HTTP 401）。请到「设置 → 更新与发现」重新填写个人访问令牌。".into();
    }
    if code == 403 || code == 429 {
        let exhausted = code == 429 || remaining == "0" || retry_after.is_some();
        let wait = wait_suffix(retry_after.or_else(|| reset.map(|r| r.saturating_sub(now))).unwrap_or(0));
        if token_present {
            if exhausted {
                return format!("GitHub 令牌调用额度已用完（HTTP {code}）{wait}。请稍后重试，或换一个有额度的令牌。");
            }
            return "GitHub 拒绝访问（HTTP 403）。请检查令牌权限：Classic 令牌至少勾选 public_repo（私有仓库用 repo）；Fine-grained 令牌要给对应仓库 Contents 只读权限。".into();
        }
        if exhausted {
            return format!("GitHub 匿名额度已用完（HTTP 403）{wait}。请到「设置 → 更新与发现」填写 GitHub 个人访问令牌；匿名额度每小时只有 60 次。");
        }
        return "GitHub 拒绝访问（HTTP 403）。请到「设置 → 更新与发现」填写 GitHub 个人访问令牌后重试。".into();
    }
    if code == 404 {
        return "GitHub 仓库不存在、已删除或为私有仓库（HTTP 404）。".into();
    }
    format!("GitHub 请求失败：HTTP {code}")
}

/// GitHub 仓库名是否为合法的 owner/repo（低置信猜测和手动添加都按这个校验，避免把证书主题当组织名）。
pub fn valid_repo(repo: &str) -> bool {
    let mut parts = repo.split('/');
    let (Some(owner), Some(name), None) = (parts.next(), parts.next(), parts.next()) else { return false; };
    let owner_ok = !owner.is_empty() && owner.len() <= 39 && !owner.starts_with('-') && !owner.ends_with('-')
        && owner.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let name_ok = !name.is_empty() && name.len() <= 100 && name != "." && name != ".."
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    owner_ok && name_ok
}

/// 从用户输入里提取 GitHub 仓库 `owner/repo`。
/// 支持 `owner/repo`、`https://github.com/owner/repo`、带任意子路径的仓库链接
/// （如 `/tree/main/...`、`/blob/...`、`/releases`、`/*`）、结尾 `.git` 以及查询串/锚点。
pub fn normalize_repo_input(input: &str) -> Option<String> {
    let s = input.trim().trim_matches(|c| c == '<' || c == '>').trim();
    if s.is_empty() { return None; }
    let s = match s.find(|c| c == '?' || c == '#') { Some(i) => &s[..i], None => s };
    let lower = s.to_ascii_lowercase();
    let path = if let Some(rest) = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://")) {
        let after = &s[s.len() - rest.len()..];
        let (host, tail) = match after.find('/') { Some(i) => (&after[..i], &after[i + 1..]), None => (after, "") };
        let host = host.rsplit('@').next().unwrap_or(host);
        let host = host.split(':').next().unwrap_or(host);
        if !host.eq_ignore_ascii_case("github.com") && !host.eq_ignore_ascii_case("www.github.com") { return None; }
        tail
    } else if let Some(rest) = lower.strip_prefix("github.com/").or_else(|| lower.strip_prefix("www.github.com/")) {
        &s[s.len() - rest.len()..]
    } else if let Some(rest) = s.strip_prefix("git@github.com:") {
        rest
    } else if let Some(rest) = s.strip_prefix("ssh://git@github.com/") {
        rest
    } else {
        s
    };
    let mut parts = path.split('/').filter(|p| !p.is_empty());
    let owner = parts.next()?;
    let mut name = parts.next()?;
    if let Some(stripped) = name.strip_suffix(".git") { name = stripped; }
    let candidate = format!("{owner}/{name}");
    if valid_repo(&candidate) { Some(candidate) } else { None }
}

fn repo_name_slug(name: &str) -> Option<String> {
    let mut s = String::new();
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() { s.push(c.to_ascii_lowercase()); }
        else if c == ' ' || c == '-' || c == '_' || c == '.' { s.push(if c == ' ' { '-' } else { c }); }
        else { return None; }
    }
    let s = s.trim_matches('-').to_string();
    if s.is_empty() || s.len() > 80 || s == "." || s == ".." { None } else { Some(s) }
}

/// 取一个仓库的 release 列表
pub fn fetch_releases(repo: &str, token: Option<&str>) -> std::result::Result<Vec<serde_json::Value>, String> {
    if !valid_repo(repo) { return Err("仓库名不是有效的 GitHub owner/repo 格式。".into()); }
    let token = token.filter(|t| !t.is_empty());
    let url = format!("{}/repos/{}/releases?per_page=10", API, repo);
    let agent = agent();
    let mut req = agent.get(&url).header("User-Agent", USER_AGENT);
    if let Some(t) = token {
        req = req.header("Authorization", &format!("Bearer {}", t));
    }
    let mut resp = req.call().map_err(|e| format!("GitHub 请求失败: {}", e))?;
    let status = resp.status();
    if !status.is_success() {
        let headers = resp.headers();
        let remaining = headers.get("x-ratelimit-remaining").and_then(|v| v.to_str().ok()).unwrap_or("");
        let reset = headers.get("x-ratelimit-reset").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
        let retry_after = headers.get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
        return Err(github_status_error(status.as_u16(), token.is_some(), remaining, reset, retry_after, util::now_unix()));
    }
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
    // 每次核对前从当前安装登记刷新本地版本，避免用户在 StackDeck 之外升级/卸载后仍按旧版本判断。
    if let Ok(programs) = crate::inventory::list_programs() {
        s.local_version = installed_version_for(&s, &programs).unwrap_or_default();
    }
    match fetch_releases(&src.repo, token) {
        Err(e) => {
            crate::diagnostics::warn("github", &format!("核对 {} 失败：{}", src.repo, e));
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
                crate::diagnostics::warn("github", &format!("核对 {} 失败：仓库没有可用的发布", src.repo));
                s.status = "error".into();
                s.reason = "仓库没有可用的发布".into();
                return s;
            }
            let stable = releases.iter().find(|r| !r.prerelease);
            let allow_pre = crate::store::load().settings.install_prerelease;
            let chosen = if allow_pre {
                match releases.first() { Some(r) => r.clone(), None => return s }
            } else {
                match (stable, releases.first()) {
                    (Some(st), _) => st.clone(),
                    (None, Some(p)) => { s.status = "prerelease_only".into(); s.reason = "只有预发布版本".into(); p.clone() }
                    _ => return s,
                }
            };
            // 仅在未开启「安装预览版」时把预发布标记为不可用；开启后按正常版本进入更新流程。
            if chosen.prerelease && !allow_pre { s.status = "prerelease_only".into(); }
            s.latest_version = chosen.tag_name.trim_start_matches('v').to_string();
            s.release_notes = chosen.body.chars().take(8000).collect();
            s.release_date = chosen.published_at.chars().take(10).collect();
            s.prerelease = chosen.prerelease;
            let old_asset = s.asset.clone();
            s.asset.clear();
            s.asset_url.clear();
            s.asset_sha256.clear();
            if let Some(a) = pick_asset(&chosen.assets) {
                s.asset = a.name.clone();
                s.asset_url = a.browser_download_url.clone();
                s.asset_sha256 = a.digest.as_deref().map(normalize_sha256).unwrap_or_default();
            }
            // 版本或安装包变了，之前的“已下载”标记不再成立。
            if s.latest_version != src.latest_version || s.asset != old_asset { s.download_ready = false; }
            s.status = if s.latest_version.is_empty() { "error".into() } else if s.status == "prerelease_only" { "prerelease_only".into() } else { "ok".into() };
            s.reason = if s.status == "prerelease_only" {
                "只有预发布版本".into()
            } else {
                format!("本地 {} ，源上 {}", s.local_version, s.latest_version)
            };
            s
        }
    }
}

/// 下载一个资产到仓库目录（不报告进度）。
pub fn download_asset(url: &str, dest_dir: &std::path::Path, file_name: &str, token: Option<&str>) -> std::result::Result<String, String> {
    download_asset_with_progress(url, dest_dir, file_name, token, |_, _| {})
}

/// 证书主机名不匹配时，按证书里声明的 www.<host> 主机重试（部分站点证书只签发了 www 前缀，但页面/清单里的下载链接是不带 www 的主机名，如 everauto.net）。
fn www_host_fallback(url: &str, err: &str) -> Option<String> {
    let l = err.to_lowercase();
    if !(l.contains("certificate not valid for name") || l.contains("certificate is only valid for dnsname") || l.contains("not valid for name")) { return None; }
    let rest = url.strip_prefix("https://")?;
    let (host, tail) = match rest.find('/') { Some(i) => (&rest[..i], &rest[i..]), None => (rest, "") };
    if host.is_empty() || host.to_lowercase().starts_with("www.") { return None; }
    let www = format!("www.{}", host);
    if !l.contains(&www.to_lowercase()) { return None; }
    Some(format!("https://{}{}", www, tail))
}

/// 实测可用的 GitHub 下载镜像前缀（2026-01 北京阿里云线路）。
#[derive(Clone, Copy, Debug)]
pub struct GithubMirror {
    pub key: &'static str,
    pub name: &'static str,
    pub prefix: &'static str,
    pub note: &'static str,
}

/// 镜像按实测速度与稳定性排序；ghproxy.net 在本机超时，放在最后备用。
pub const GITHUB_MIRRORS: &[GithubMirror] = &[
    GithubMirror { key: "ghproxy-chenshaowen", name: "ghproxy.chenshaowen.com", prefix: "https://ghproxy.chenshaowen.com/", note: "Release 下载约 2.2 MB/s" },
    GithubMirror { key: "gh-monlor", name: "gh.monlor.com", prefix: "https://gh.monlor.com/", note: "Release 下载约 2.0 MB/s" },
    GithubMirror { key: "ghproxy-io", name: "ghproxy.io", prefix: "https://ghproxy.io/", note: "Release 下载约 1.6 MB/s" },
    GithubMirror { key: "gh-proxy", name: "gh-proxy.com", prefix: "https://gh-proxy.com/", note: "raw 最快，大文件偏慢" },
    GithubMirror { key: "gh-proxy-hk", name: "hk.gh-proxy.com", prefix: "https://hk.gh-proxy.com/", note: "gh-proxy 分流节点" },
    GithubMirror { key: "gh-proxy-edgeone", name: "edgeone.gh-proxy.com", prefix: "https://edgeone.gh-proxy.com/", note: "gh-proxy 分流节点" },
    GithubMirror { key: "ghproxy-net", name: "ghproxy.net", prefix: "https://ghproxy.net/", note: "备用通道" },
];

/// 已确认失效或触发限流的镜像主机；旧设置里残留的也会被跳过。
const DEAD_MIRROR_HOSTS: &[&str] = &["ghfast.top", "mirror.ghproxy.com", "ghproxy.com", "hub.gitmirror.com", "ghproxy.cc", "github.moeyy.xyz", "kkgithub.com", "bgithub.xyz", "ghproxy.cxkpro.top", "gh.ddlc.top"];

fn mirror_prefix_dead(prefix: &str) -> bool {
    let l = prefix.to_lowercase();
    DEAD_MIRROR_HOSTS.iter().any(|h| l.contains(h))
}

fn is_github_download_url(url: &str) -> bool {
    url.starts_with("https://github.com/") || url.starts_with("https://raw.githubusercontent.com/") || url.starts_with("https://codeload.github.com/")
}

fn mirror_join(prefix: &str, url: &str) -> String {
    let p = prefix.trim().trim_end_matches('/');
    if p.contains("{url}") { p.replace("{url}", url) } else { format!("{}/{}", p, url) }
}

/// raw.githubusercontent.com 的地址可转成 jsDelivr 的 gh 路径（仅 raw 小文件，不用于 Release 二进制）。
fn jsdelivr_raw_candidates(url: &str) -> Vec<String> {
    let Some(rest) = url.strip_prefix("https://raw.githubusercontent.com/") else { return Vec::new(); };
    let parts: Vec<&str> = rest.splitn(4, '/').collect();
    if parts.len() < 4 || parts.iter().any(|p| p.is_empty()) { return Vec::new(); }
    let (owner, repo, git_ref, path) = (parts[0], parts[1], parts[2], parts[3]);
    ["https://cdn.jsdelivr.net/gh/", "https://fastly.jsdelivr.net/gh/", "https://gcore.jsdelivr.net/gh/"]
        .iter().map(|base| format!("{base}{owner}/{repo}@{git_ref}/{path}")).collect()
}

/// 下载候选：直连在前，随后是首选镜像、内置镜像，raw 地址最后追加 jsDelivr。
/// 返回 (来源标签, URL, 是否镜像)；镜像请求永远不会携带 GitHub 令牌。
fn download_candidates(url: &str) -> Vec<(String, String, bool)> {
    let preferred = crate::store::load().settings.mirror_url.trim().to_string();
    download_candidates_with(url, &preferred)
}

/// 同 download_candidates，但首选镜像由调用方给出（便于测试）。
fn download_candidates_with(url: &str, preferred_raw: &str) -> Vec<(String, String, bool)> {
    let mut out = vec![("直连".to_string(), url.to_string(), false)];
    if !is_github_download_url(url) { return out; }
    let preferred = preferred_raw.trim().to_string();
    let mut seen: Vec<String> = Vec::new();
    let mut add_prefix = |out: &mut Vec<(String, String, bool)>, seen: &mut Vec<String>, label: String, prefix: &str| {
        let p = prefix.trim().trim_end_matches('/').to_string();
        if p.is_empty() || mirror_prefix_dead(&p) { return; }
        let norm = p.to_lowercase();
        if seen.contains(&norm) || norm == "https://github.com" || norm == "https://raw.githubusercontent.com" { return; }
        seen.push(norm);
        out.push((label, mirror_join(&p, url), true));
    };
    if !preferred.is_empty() {
        let host = preferred.trim_end_matches('/').rsplit('/').next().unwrap_or("首选镜像").to_string();
        let host = if host.contains('{') || host.is_empty() { "首选镜像".to_string() } else { host };
        add_prefix(&mut out, &mut seen, host, &preferred);
    }
    for m in GITHUB_MIRRORS { add_prefix(&mut out, &mut seen, m.name.to_string(), m.prefix); }
    if url.starts_with("https://raw.githubusercontent.com/") {
        let labels = ["cdn.jsdelivr.net", "fastly.jsdelivr.net", "gcore.jsdelivr.net"];
        for (i, u) in jsdelivr_raw_candidates(url).into_iter().enumerate() {
            out.push((labels[i].to_string(), u, true));
        }
    }
    out
}

/// 流式下载并回调进度；直连失败时按顺序切换首选镜像与内置镜像重试。
/// 返回 (sha256, 实际使用的下载来源标签)。
pub fn download_asset_with_progress_ex<F: FnMut(u64, Option<u64>)>(url: &str, dest_dir: &std::path::Path, file_name: &str, token: Option<&str>, mut on_progress: F) -> std::result::Result<(String, String), String> {
    std::fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let dest = dest_dir.join(file_name);
    let tmp = dest_dir.join(format!(".{}.part", file_name));
    let agent = download_agent();
    let candidates = download_candidates(url);
    let mut errors: Vec<String> = Vec::new();
    for (label, candidate_url, via_mirror) in candidates {
        let _ = std::fs::remove_file(&tmp);
        let mut req = agent.get(&candidate_url).header("User-Agent", USER_AGENT);
        if !via_mirror {
            if let Some(t) = token.filter(|t| !t.is_empty()) { req = req.header("Authorization", &format!("Bearer {}", t)); }
        }
        let mut resp = match req.call() {
            Ok(r) => r,
            Err(first) => {
                let first_msg = first.to_string();
                let alt = if via_mirror { None } else { www_host_fallback(&candidate_url, &first_msg) };
                if let Some(alt_url) = alt {
                    let mut retry = agent.get(&alt_url).header("User-Agent", USER_AGENT);
                    if let Some(t) = token.filter(|t| !t.is_empty()) { retry = retry.header("Authorization", &format!("Bearer {}", t)); }
                    match retry.call() { Ok(r) => r, Err(e) => { errors.push(format!("{label}：{e}")); continue; } }
                } else {
                    errors.push(format!("{label}：{first_msg}"));
                    continue;
                }
            }
        };
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            errors.push(format!("{label}：HTTP {status}"));
            // 404 等明确客户端错误对后续镜像同样无效，直接结束；408/429 与 5xx 继续尝试。
            if (400..500).contains(&status) && status != 408 && status != 429 { break; }
            continue;
        }
        let total = resp.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|s| s.parse::<u64>().ok()).filter(|n| *n > 0);
        use std::io::{Read, Write};
        let mut file = match std::fs::File::create(&tmp) {
            Ok(f) => f,
            Err(e) => { errors.push(format!("{label}：无法创建临时下载文件：{e}")); continue; }
        };
        let mut reader = resp.body_mut().as_reader().take(MAX_DOWNLOAD_BYTES + 1);
        let mut buf = vec![0u8; 64 * 1024];
        let mut copied = 0u64;
        on_progress(0, total);
        let mut failed: Option<String> = None;
        loop {
            let n = match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) => { failed = Some(format!("下载中断：{e}")); break; }
            };
            copied += n as u64;
            if copied > MAX_DOWNLOAD_BYTES {
                failed = Some(format!("安装包超过下载大小上限（{}）", util::human_size(MAX_DOWNLOAD_BYTES)));
                break;
            }
            if let Err(e) = file.write_all(&buf[..n]) { failed = Some(format!("写入安装包失败：{e}")); break; }
            on_progress(copied, total);
        }
        drop(file);
        if let Some(e) = failed {
            let _ = std::fs::remove_file(&tmp);
            if e.starts_with("安装包超过下载大小上限") { return Err(e); }
            errors.push(format!("{label}：{e}"));
            continue;
        }
        let _ = std::fs::remove_file(&dest);
        if let Err(e) = std::fs::rename(&tmp, &dest) {
            let _ = std::fs::remove_file(&tmp);
            errors.push(format!("{label}：保存安装包失败：{e}"));
            continue;
        }
        let sha = util::sha256_file(&dest).map_err(|e| e.to_string())?;
        return Ok((sha, label));
    }
    let _ = std::fs::remove_file(&tmp);
    if errors.is_empty() { return Err("下载失败：没有可用的下载地址".into()); }
    let tried_mirrors = errors.iter().any(|e| !e.starts_with("直连："));
    let summary = if errors.len() > 3 { format!("{}；……共尝试 {} 个来源", errors[..3].join("；"), errors.len()) }
        else { errors.join("；") };
    Err(format!("下载失败（已尝试直连{}）：{summary}", if tried_mirrors { "与镜像" } else { "" }))
}

/// 流式下载并回调进度：on_progress(已下载字节, 总字节[Content-Length 未知时为 None])。
pub fn download_asset_with_progress<F: FnMut(u64, Option<u64>)>(url: &str, dest_dir: &std::path::Path, file_name: &str, token: Option<&str>, on_progress: F) -> std::result::Result<String, String> {
    download_asset_with_progress_ex(url, dest_dir, file_name, token, on_progress).map(|(sha, _)| sha)
}

/// 从程序信息猜 GitHub 仓库（自动发现的粗糙版）
pub fn guess_repo(p: &Program) -> Vec<(String, String)> {
    // 返回 (仓库, 理由)
    let mut out = Vec::new();
    // StackDeck 自身的更新由软件内「检查更新」负责，不猜成更新源。
    if crate::store::is_self_text(&p.name)
        || crate::store::is_self_text(&p.publisher)
        || p.repo.as_deref().map(crate::store::is_self_text).unwrap_or(false)
    {
        return out;
    }
    // 商店包的发布者是证书主题，不是 GitHub 组织；也不靠猜。
    if p.provenance == Some(Provenance::Store) { return out; }
    let pub_l = p.publisher.to_lowercase();
    if pub_l.trim_start().starts_with("cn=") { return out; }
    let Some(name_slug) = repo_name_slug(&p.name) else { return out; };
    let org = pub_l
        .replace(" corporation", "")
        .replace(" inc.", "")
        .replace(" inc", "")
        .replace(" llc", "")
        .replace(" software", "")
        .replace(' ', "");
    if valid_repo(&format!("{}/{}", org, name_slug)) {
        let repo = format!("{}/{}", org, name_slug);
        if !crate::store::is_self_text(&repo) {
            out.push((repo, "按发布者与程序名推测".to_string()));
        }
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
    fn www_host_fallback_only_on_certificate_name_mismatch() {
        let err = "io: invalid peer certificate: certificate not valid for name \"everauto.net\"; certificate is only valid for DnsName(\"www.everauto.net\")";
        assert_eq!(www_host_fallback("https://everauto.net/down/zTasker_2.3.14_Setup.exe", err).as_deref(), Some("https://www.everauto.net/down/zTasker_2.3.14_Setup.exe"));
        assert_eq!(www_host_fallback("https://www.everauto.net/down/zTasker_2.3.14_Setup.exe", err), None);
        assert_eq!(www_host_fallback("https://other.net/x.exe", err), None);
        assert_eq!(www_host_fallback("https://everauto.net/x.exe", "connection reset"), None);
    }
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
    #[test]
    fn repo_validation_rejects_certificate_subjects_and_garbled_guesses() {
        assert!(valid_repo("microsoft/PowerToys"));
        assert!(valid_repo("Rem0o/FanControl.Releases"));
        assert!(!valid_repo("cn=microsoftwindows,o=microsoft,l=redmond,s=washington,c=us/word"));
        assert!(!valid_repo("chen08209/flclash-版本-0.9.4+2026111907"));
        assert!(!valid_repo("only-owner"));
        assert!(!valid_repo("owner/.."));
    }

    #[test]
    fn repo_input_accepts_owner_repo_and_github_urls_with_subpaths() {
        assert_eq!(normalize_repo_input("IHaveForgetten/AdGod").as_deref(), Some("IHaveForgetten/AdGod"));
        assert_eq!(normalize_repo_input("  IHaveForgetten/AdGod  ").as_deref(), Some("IHaveForgetten/AdGod"));
        assert_eq!(normalize_repo_input("https://github.com/IHaveForgetten/AdGod").as_deref(), Some("IHaveForgetten/AdGod"));
        assert_eq!(normalize_repo_input("https://github.com/IHaveForgetten/AdGod/").as_deref(), Some("IHaveForgetten/AdGod"));
        assert_eq!(normalize_repo_input("https://github.com/IHaveForgetten/AdGod/*").as_deref(), Some("IHaveForgetten/AdGod"));
        assert_eq!(normalize_repo_input("https://github.com/IHaveForgetten/AdGod/tree/main/src").as_deref(), Some("IHaveForgetten/AdGod"));
        assert_eq!(normalize_repo_input("https://github.com/IHaveForgetten/AdGod/releases/tag/v1.0?tab=readme#top").as_deref(), Some("IHaveForgetten/AdGod"));
        assert_eq!(normalize_repo_input("http://www.github.com/IHaveForgetten/AdGod.git").as_deref(), Some("IHaveForgetten/AdGod"));
        assert_eq!(normalize_repo_input("github.com/IHaveForgetten/AdGod/blob/main/README.md").as_deref(), Some("IHaveForgetten/AdGod"));
        assert_eq!(normalize_repo_input("git@github.com:IHaveForgetten/AdGod.git").as_deref(), Some("IHaveForgetten/AdGod"));
        assert_eq!(normalize_repo_input("https://gitlab.com/IHaveForgetten/AdGod").as_deref(), None);
        assert_eq!(normalize_repo_input("https://github.com/IHaveForgetten").as_deref(), None);
        assert_eq!(normalize_repo_input("https://github.com/").as_deref(), None);
        assert_eq!(normalize_repo_input("https://github.com.evil.com/a/b").as_deref(), None);
        assert_eq!(normalize_repo_input("https://github.com/owner/..").as_deref(), None);
        assert_eq!(normalize_repo_input("").as_deref(), None);
    }
    #[test]
    fn github_errors_explain_rate_limit_and_token_permissions() {
        let now = 1_000_000;
        let anon = github_status_error(403, false, "0", Some(now + 125), None, now);
        assert!(anon.contains("匿名额度已用完") && anon.contains("约 3 分钟后重置") && anon.contains("个人访问令牌"), "{anon}");
        let invalid = github_status_error(401, true, "", None, None, now);
        assert!(invalid.contains("令牌无效或已过期"), "{invalid}");
        let scope = github_status_error(403, true, "10", None, None, now);
        assert!(scope.contains("public_repo") && scope.contains("Contents"), "{scope}");
        let missing = github_status_error(404, false, "", None, None, now);
        assert!(missing.contains("仓库不存在"), "{missing}");
    }
    #[test]
    fn asset_selection_prefers_x64_installer_over_portable_and_zip() {
        let mk = |name: &str| Asset { name: name.into(), browser_download_url: String::new(), size: 0, digest: None };
        let assets = vec![
            mk("App-1.0-win64-portable.zip"),
            mk("App-1.0-x64-portable.exe"),
            mk("App-1.0-arm64-setup.exe"),
            mk("App-1.0-x64-setup.exe"),
            mk("App-1.0-x64.msi"),
        ];
        assert_eq!(pick_asset(&assets).unwrap().name, "App-1.0-x64-setup.exe");
    }

    #[test]
    fn asset_selection_skips_console_server_for_explicit_desktop_setup() {
        let mk = |name: &str| Asset { name: name.into(), browser_download_url: String::new(), size: 0, digest: None };
        let assets = vec![
            mk("AdGod_1.0.1_android.apk"),
            mk("AdGod_1.0.1_chrome-edge.zip"),
            mk("adgod-home_1.0.1_windows-x64.exe"),
            mk("AdGod_1.0.1_x64-setup.exe"),
        ];
        assert_eq!(pick_asset(&assets).unwrap().name, "AdGod_1.0.1_x64-setup.exe");
    }
    #[test]
    fn guesses_skip_store_packages_and_non_repo_text() {
        let store = Program { name: "记事本".into(), publisher: "CN=MicrosoftWindows, O=Microsoft, L=Redmond, S=Washington, C=US".into(), provenance: Some(Provenance::Store), ..Default::default() };
        assert!(guess_repo(&store).is_empty());
        let cert = Program { name: "记事本".into(), publisher: "CN=MicrosoftWindows, O=Microsoft, L=Redmond, S=Washington, C=US".into(), ..Default::default() };
        assert!(guess_repo(&cert).is_empty());
        let normal = Program { name: "Argus".into(), publisher: "Argus Contributors".into(), ..Default::default() };
        assert_eq!(guess_repo(&normal), vec![("arguscontributors/argus".to_string(), "按发布者与程序名推测".to_string())]);
        let self_prog = Program { name: "StackDeck".into(), publisher: "QIUZAIYOU".into(), ..Default::default() };
        assert!(guess_repo(&self_prog).is_empty());
        let self_pub = Program { name: "StackDeck".into(), publisher: "StackDeck Contributors".into(), ..Default::default() };
        assert!(guess_repo(&self_pub).is_empty());
        let self_repo = Program { name: "Argus".into(), publisher: "Argus Contributors".into(), repo: Some("qiuzaiyou/stackdeck".into()), ..Default::default() };
        assert!(guess_repo(&self_repo).is_empty());
    }

    #[test]
    fn downloads_payload_larger_than_ten_megabytes() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let size = 12 * 1024 * 1024usize;
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut req = [0u8; 2048];
            let _ = stream.read(&mut req);
            let header = format!("HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n");
            stream.write_all(header.as_bytes()).unwrap();
            let chunk = vec![0x5Au8; 64 * 1024];
            let mut left = size;
            while left > 0 {
                let n = left.min(chunk.len());
                stream.write_all(&chunk[..n]).unwrap();
                left -= n;
            }
            let _ = stream.flush();
        });
        let dir = std::env::temp_dir().join(format!("stackdeck-download-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let events = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(u64, Option<u64>)>::new()));
        let captured = events.clone();
        let sha = download_asset_with_progress(&format!("http://{addr}/payload.bin"), &dir, "payload.bin", None, move |downloaded, total| { captured.lock().unwrap().push((downloaded, total)); }).expect("large download should succeed");
        server.join().unwrap();
        assert_eq!(std::fs::metadata(dir.join("payload.bin")).unwrap().len(), size as u64);
        assert_eq!(sha.len(), 64);
        assert!(!dir.join(".payload.bin.part").exists());
        let ev = events.lock().unwrap();
        assert!(ev.len() >= 2);
        assert_eq!(*ev.last().unwrap(), (size as u64, Some(size as u64)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn normalizes_github_asset_digest() {
        let lower = "a".repeat(64);
        assert_eq!(normalize_sha256(&format!("sha256:{}", lower.to_uppercase())), lower);
        assert_eq!(normalize_sha256(&lower), lower);
        assert_eq!(normalize_sha256("sha256:not-a-hash"), "");
        assert_eq!(normalize_sha256(""), "");
    }

    #[test]
    fn version_comparison_handles_more_segments_and_build_metadata() {
        assert!(is_newer("1.0.0.0.1", "1.0.0.0.2"));
        assert!(!is_newer("0.9.7+2026122018", "0.9.7"));
        assert!(!is_newer("2.56.1.2", "2.56.1.windows.2"));
        assert!(!is_newer("V291", "291"));
        assert!(is_newer("0.9.7", "0.9.10"));
        // 本机登记版本省略了构建号/修订号，但已是最新，不能持续提示有更新
        assert!(!is_newer("8.11.7", "8.11.7.101"));
        assert!(!is_newer("3.1.46", "3.1.46.205697"));
        assert!(!is_newer("1.2.3", "1.2.3.4"));
        assert!(is_newer("8.11.7.100", "8.11.7.101"));
        assert!(is_newer("8.11.7", "8.11.8.1"));
        assert!(is_newer("1.2", "1.2.1"));
        assert!(!is_newer("1.2.3.4", "1.2.3"));
    }

    #[test]
    fn installed_version_matching_ignores_version_suffix_in_program_name() {
        let mk = |name: &str, version: &str, loc: &str| Program { name: name.into(), version: version.into(), install_location: loc.into(), ..Default::default() };
        let src = GithubSource { id: "x".into(), repo: "concord-net/FlClash".into(), program: "FlClash 版本 0.9.4+2026111907".into(), local_version: "0.9.4+2026111907".into(), latest_version: "0.9.7".into(), asset: String::new(), asset_url: String::new(), asset_sha256: String::new(), release_notes: String::new(), release_date: String::new(), prerelease: false, status: "ok".into(), confidence: "high".into(), reason: String::new(), checked_at: 0, download_ready: false };
        let programs = vec![mk("FlClash 版本 0.9.7+2026122018", "0.9.7+2026122018", "C:/Program Files/FlClash"), mk("GitHub Desktop", "3.0.0", "C:/GitHub")];
        assert_eq!(installed_version_for(&src, &programs).as_deref(), Some("0.9.7+2026122018"));
        let git = GithubSource { program: "Git".into(), repo: "git-for-windows/git".into(), ..src.clone() };
        assert_eq!(installed_version_for(&git, &programs), None);
    }

}

#[cfg(test)]
mod mirror_tests {
    use super::*;

    #[test]
    fn candidates_try_direct_then_builtin_mirrors_in_order() {
        let release = "https://github.com/cli/cli/releases/download/v2.65.0/gh_2.65.0_linux_amd64.tar.gz";
        let c = download_candidates_with(release, "");
        assert_eq!(c[0].0, "直连");
        assert!(!c[0].2);
        assert_eq!(c[1].0, "ghproxy.chenshaowen.com");
        assert_eq!(c[1].1, format!("https://ghproxy.chenshaowen.com/{release}"));
        assert!(c[1].2);
        assert_eq!(c[2].0, "gh.monlor.com");
        assert_eq!(c[3].0, "ghproxy.io");
        assert_eq!(c[4].0, "gh-proxy.com");
        // Release 二进制不加 jsDelivr
        assert!(c.iter().all(|(label, _, _)| !label.contains("jsdelivr")));
    }

    #[test]
    fn preferred_mirror_comes_first_and_dead_mirrors_are_skipped() {
        let url = "https://github.com/a/b/releases/download/v1/x.exe";
        let c = download_candidates_with(url, "https://gh.monlor.com/");
        assert_eq!(c[0].0, "直连");
        assert_eq!(c[1].0, "gh.monlor.com");
        assert_eq!(c[1].1, format!("https://gh.monlor.com/{url}"));
        // 内置列表里重复的 gh.monlor.com 不再出现第二次
        assert_eq!(c.iter().filter(|(_, u, _)| u.starts_with("https://gh.monlor.com/")).count(), 1);
        let dead = download_candidates_with(url, "https://ghfast.top/");
        assert_eq!(dead[0].0, "直连");
        assert!(dead.iter().all(|(label, _, _)| !label.contains("ghfast")));
        let tpl = download_candidates_with(url, "https://m.example/{url}");
        assert_eq!(tpl[1].1, format!("https://m.example/{url}"));
    }

    #[test]
    fn raw_urls_get_prefix_mirrors_then_jsdelivr_and_non_github_urls_stay_direct() {
        let raw = "https://raw.githubusercontent.com/github/gitignore/main/README.md";
        let c = download_candidates_with(raw, "");
        assert!(c.len() > GITHUB_MIRRORS.len());
        let labels: Vec<&str> = c.iter().map(|(l, _, _)| l.as_str()).collect();
        assert!(labels.contains(&"cdn.jsdelivr.net"));
        assert_eq!(c.last().unwrap().1, "https://gcore.jsdelivr.net/gh/github/gitignore@main/README.md");
        let other = download_candidates_with("https://example.com/a.exe", "https://gh.monlor.com/");
        assert_eq!(other.len(), 1);
        assert_eq!(other[0].2, false);
    }
}
