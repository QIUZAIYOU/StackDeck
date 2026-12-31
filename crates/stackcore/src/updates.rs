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
    // 优先：架构匹配 + 可静默安装的 exe/msi 形态；zip 只作后备
    let installerish = |n: &str| {
        let l = n.to_lowercase();
        l.ends_with(".exe") || l.ends_with(".msi") || l.ends_with(".zip")
    };
    let mut best: Option<(&Asset, u8)> = None;
    for a in assets {
        if !installerish(&a.name) { continue; }
        let l = a.name.to_lowercase();
        let score = (prefer_arch(&a.name) as u8) * 2
            + ((l.ends_with(".exe") || l.ends_with(".msi")) as u8)
            + (!l.contains("portable") as u8);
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
            s.release_notes = chosen.body.chars().take(8000).collect();
            s.release_date = chosen.published_at.chars().take(10).collect();
            s.prerelease = chosen.prerelease;
            s.asset.clear();
            s.asset_url.clear();
            s.asset_sha256.clear();
            if let Some(a) = pick_asset(&chosen.assets) {
                s.asset = a.name.clone();
                s.asset_url = a.browser_download_url.clone();
                s.asset_sha256 = a.digest.as_deref().map(normalize_sha256).unwrap_or_default();
            }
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

/// 流式下载并回调进度：on_progress(已下载字节, 总字节[Content-Length 未知时为 None])。
pub fn download_asset_with_progress<F: FnMut(u64, Option<u64>)>(url: &str, dest_dir: &std::path::Path, file_name: &str, token: Option<&str>, mut on_progress: F) -> std::result::Result<String, String> {
    std::fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let dest = dest_dir.join(file_name);
    let agent = download_agent();
    let mirror = crate::store::load().settings.mirror_url.trim().trim_end_matches('/').to_string();
    // shortcut: 镜像只改写 github.com 资产地址；第三方镜像拿不到令牌，避免把凭据交给镜像。
    let via_mirror = !mirror.is_empty() && url.starts_with("https://github.com/");
    let final_url = if via_mirror { format!("{}/{}", mirror, url) } else { url.to_string() };
    let mut req = agent.get(&final_url).header("User-Agent", USER_AGENT);
    if !via_mirror { if let Some(t) = token.filter(|t| !t.is_empty()) { req = req.header("Authorization", &format!("Bearer {}", t)); } }
    let mut resp = match req.call() {
        Ok(r) => r,
        Err(first) => {
            let first_msg = first.to_string();
            if let Some(alt) = www_host_fallback(&final_url, &first_msg) {
                let mut retry = agent.get(&alt).header("User-Agent", USER_AGENT);
                if let Some(t) = token.filter(|t| !t.is_empty()) { retry = retry.header("Authorization", &format!("Bearer {}", t)); }
                retry.call().map_err(|e| format!("下载失败: {}", e))?
            } else {
                return Err(format!("下载失败: {}", first_msg));
            }
        }
    };
    if !resp.status().is_success() { return Err(format!("下载失败：HTTP {}", resp.status().as_u16())); }
    let total = resp.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|s| s.parse::<u64>().ok()).filter(|n| *n > 0);
    // 流式写盘，不受 ureq read_to_vec 默认 10MB 响应上限影响；限制总大小，失败时清理临时文件。
    use std::io::{Read, Write};
    let tmp = dest_dir.join(format!(".{}.part", file_name));
    let mut file = std::fs::File::create(&tmp).map_err(|e| format!("无法创建临时下载文件：{e}"))?;
    let mut reader = resp.body_mut().as_reader().take(MAX_DOWNLOAD_BYTES + 1);
    let mut buf = vec![0u8; 64 * 1024];
    let mut copied = 0u64;
    on_progress(0, total);
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => { let _ = std::fs::remove_file(&tmp); return Err(format!("下载中断：{e}")); }
        };
        copied += n as u64;
        if copied > MAX_DOWNLOAD_BYTES {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("安装包超过下载大小上限（{}）", util::human_size(MAX_DOWNLOAD_BYTES)));
        }
        if let Err(e) = file.write_all(&buf[..n]) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("写入安装包失败：{e}"));
        }
        on_progress(copied, total);
    }
    drop(file);
    let _ = std::fs::remove_file(&dest);
    if let Err(e) = std::fs::rename(&tmp, &dest) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("保存安装包失败：{e}"));
    }
    util::sha256_file(&dest).map_err(|e| e.to_string())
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
