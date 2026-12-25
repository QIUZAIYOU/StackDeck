//! 网页更新源：抓取官网/下载页，正则提取版本与下载链接。
use crate::store::{self, WebSource};
use regex::Regex;

fn agent() -> ureq::Agent {
    let proxy_url = store::load().settings.proxy_url.trim().to_string();
    let mut builder = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(30))).http_status_as_error(false);
    if !proxy_url.is_empty() { if let Ok(proxy) = ureq::Proxy::new(&proxy_url) { builder = builder.proxy(Some(proxy)); } }
    builder.build().into()
}

fn fetch(url: &str) -> Result<String, String> {
    let u = url.trim();
    if !(u.starts_with("https://") || u.starts_with("http://")) { return Err("链接必须以 http:// 或 https:// 开头".into()); }
    let mut resp = agent().get(u).header("User-Agent", concat!("StackDeck/", env!("CARGO_PKG_VERSION"))).call().map_err(|e| format!("网页请求失败：{e}"))?;
    if !resp.status().is_success() { return Err(format!("网页返回 HTTP {}", resp.status().as_u16())); }
    let mut s = String::new();
    use std::io::Read;
    resp.body_mut().as_reader().take(8 * 1024 * 1024).read_to_string(&mut s).map_err(|e| format!("读取网页失败：{e}"))?;
    Ok(s)
}

fn resolve(base: &str, link: &str) -> String {
    let l = link.trim().trim_matches('"').trim_matches('\'');
    if l.starts_with("http://") || l.starts_with("https://") { return l.to_string(); }
    if l.starts_with("//") { return format!("https:{}", l); }
    let scheme_end = base.find("://").map(|i| i + 3).unwrap_or(0);
    let host_end = base[scheme_end..].find('/').map(|i| scheme_end + i).unwrap_or(base.len());
    let origin = &base[..host_end];
    if l.starts_with('/') { return format!("{}{}", origin, l); }
    let base_clean = base.split(['?', '#']).next().unwrap_or(base);
    let dir = match base_clean.rfind('/') { Some(i) if i >= scheme_end => &base[..i + 1], _ => "" };
    if dir.is_empty() { format!("{}/{}", origin, l.trim_start_matches('/')) } else { format!("{}{}", dir, l) }
}

fn base_program_name(name: &str) -> String {
    let lower = name.trim().to_lowercase();
    let head = lower.split("版本").next().unwrap_or("").trim().to_string();
    head.split_whitespace().filter(|tok| !tok.chars().any(|c| c.is_ascii_digit())).collect::<Vec<_>>().join(" ").chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect::<String>().trim().to_string()
}

fn refresh_local(src: &WebSource, programs: &[crate::model::Program]) -> String {
    let target = base_program_name(if src.program.trim().is_empty() { &src.name } else { &src.program });
    if !target.is_empty() { if let Some(p) = programs.iter().find(|p| base_program_name(&p.name) == target && !p.version.trim().is_empty()) { return p.version.trim().to_string(); } }
    src.local_version.clone()
}

fn auto_version(html: &str) -> String {
    let patterns = [
        r"(?i)(?:version|版本|ver\.?)\s*[:：]?\s*v?(\d+(?:\.\d+){1,3}(?:[-+][0-9A-Za-z._-]+)?)",
        r"(?i)\bv?(\d+\.\d+(?:\.\d+){0,3}(?:[-+][0-9A-Za-z._-]+)?)\b",
    ];
    for pat in patterns { if let Ok(re) = Regex::new(pat) { if let Some(c) = re.captures(html) { if let Some(m) = c.get(1).or_else(|| c.get(0)) { let v = m.as_str().trim().trim_start_matches(['v', 'V']).to_string(); if !v.is_empty() { return v; } } } } }
    String::new()
}

fn auto_download(html: &str, page_url: &str) -> String {
    let pats = [r#"(?i)href\s*=\s*["']([^"']+\.(?:exe|msi)(?:\?[^"']*)?)["']"#, r#"(?i)href\s*=\s*["']([^"']*(?:download|setup|installer)[^"']*)["']"#];
    for pat in pats { if let Ok(re) = Regex::new(pat) { for c in re.captures_iter(html) { if let Some(m) = c.get(1) { let u = resolve(page_url, m.as_str()); if u.starts_with("http") { return u; } } } } }
    String::new()
}


fn header_filename(cd: &str) -> String {
    for part in cd.split(';') {
        let p = part.trim();
        if let Some(rest) = p.strip_prefix("filename=").or_else(|| p.strip_prefix("filename*=")) {
            let val = rest.trim().trim_matches('"');
            let val = val.rsplit("''").next().unwrap_or(val);
            return val.rsplit(['/', '\\']).next().unwrap_or(val).to_string();
        }
    }
    String::new()
}

fn version_from_filename(name: &str) -> String {
    let base = Regex::new(r"(\d+\.\d+(?:\.\d+){0,3})").ok().and_then(|re| re.captures(name)).and_then(|c| c.get(1)).map(|m| m.as_str().to_string()).unwrap_or_default();
    if base.is_empty() { return String::new(); }
    let idx = name.find(&base).unwrap_or(0) + base.len();
    let rest = &name[idx..];
    if let Ok(re) = Regex::new(r"[-_](\d{3,}(?:\.\d+){1,3})") {
        if let Some(m) = re.captures(rest).and_then(|c| c.get(1)) { return format!("{}.{}", base, m.as_str()); }
    }
    base
}

/// HEAD 探测直接下载链接：如果是 exe/msi 或响应头给出 attachment 文件名，则返回真实文件名。
fn head_installer_filename(url: &str) -> Option<String> {
    let u = url.trim();
    if !(u.starts_with("https://") || u.starts_with("http://")) { return None; }
    let resp = agent().head(u).header("User-Agent", concat!("StackDeck/", env!("CARGO_PKG_VERSION"))).call().ok()?;
    if !resp.status().is_success() { return None; }
    let h = resp.headers();
    let ct = h.get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_lowercase();
    let cd = h.get("content-disposition").and_then(|v| v.to_str().ok()).unwrap_or("");
    let mut name = header_filename(cd);
    if name.is_empty() { name = u.split(['?', '#']).next().unwrap_or(u).rsplit('/').next().unwrap_or("").to_string(); }
    let lower = name.to_lowercase();
    let direct = lower.ends_with(".exe") || lower.ends_with(".msi") || (!cd.is_empty() && (ct.contains("octet-stream") || ct.contains("application/x-ms") || ct.contains("exe")));
    if direct && (lower.ends_with(".exe") || lower.ends_with(".msi") || name.contains('.')) { Some(name) } else { None }
}

pub fn check_source(src: &WebSource) -> WebSource {
    let mut s = src.clone();
    s.checked_at = crate::util::now_unix();
    if s.program.trim().is_empty() && !s.name.trim().is_empty() { s.program = s.name.clone(); }
    if let Ok(programs) = crate::inventory::list_programs() { s.local_version = refresh_local(&s, &programs); }
    let mut manual_version = s.manual_version.trim().trim_start_matches(['v', 'V']).to_string();
    let mut direct_download = s.direct_download_url.trim().to_string();
    let mut probed_name = String::new();
    // 官网“下载”按钮直接返回安装包（如 /download/windows 返回 exe）时，用 HEAD 读取 Content-Disposition 自动得到文件名与版本。
    if !direct_download.is_empty() {
        if let Some(name) = head_installer_filename(&direct_download) {
            probed_name = name.clone();
            if manual_version.is_empty() { manual_version = version_from_filename(&name); }
        }
    }
    if direct_download.is_empty() && !s.url.trim().is_empty() && s.version_regex.trim().is_empty() && s.download_regex.trim().is_empty() && manual_version.is_empty() {
        if let Some(name) = head_installer_filename(&s.url) {
            direct_download = s.url.trim().to_string(); probed_name = name.clone();
            if manual_version.is_empty() { manual_version = version_from_filename(&name); }
        }
    } else if !s.url.trim().is_empty() && s.version_regex.trim().is_empty() && s.download_regex.trim().is_empty() && manual_version.is_empty() {
        if let Some(name) = head_installer_filename(&s.url) { direct_download = s.url.trim().to_string(); probed_name = name.clone(); manual_version = version_from_filename(&name); }
    }
    if !probed_name.is_empty() { s.download_filename = probed_name.clone(); }
    let html = if s.url.trim().is_empty() || (!manual_version.is_empty() && !direct_download.is_empty() && s.version_regex.trim().is_empty() && s.download_regex.trim().is_empty()) {
        String::new()
    } else {
        match fetch(&s.url) { Ok(h) => h, Err(e) => { if !manual_version.is_empty() && !direct_download.is_empty() { String::new() } else { s.status = "error".into(); s.reason = e; return s; } } }
    };
    let latest = if !manual_version.is_empty() { manual_version } else if !s.version_regex.trim().is_empty() {
        match Regex::new(&s.version_regex) { Ok(re) => re.captures(&html).and_then(|c| c.get(1).or_else(|| c.get(0))).map(|m| m.as_str().trim().trim_start_matches(['v', 'V']).to_string()).unwrap_or_default(), Err(e) => { s.status = "error".into(); s.reason = format!("版本正则无效：{e}"); return s; } }
    } else { auto_version(&html) };
    if latest.is_empty() { s.status = "error".into(); s.reason = "未在网页中匹配到版本号，请填写固定版本号或版本正则（捕获组 1 为版本号）".into(); return s; }
    s.latest_version = latest;
    let download = if !direct_download.is_empty() { direct_download } else if !s.download_regex.trim().is_empty() {
        match Regex::new(&s.download_regex) { Ok(re) => re.captures(&html).and_then(|c| c.get(1).or_else(|| c.get(0))).map(|m| resolve(&s.url, m.as_str())).unwrap_or_default(), Err(e) => { s.status = "error".into(); s.reason = format!("下载链接正则无效：{e}"); return s; } }
    } else { auto_download(&html, &s.url) };
    s.download_url = download;
    if s.download_url.is_empty() { s.status = "error".into(); s.reason = "未解析到下载链接：可填写固定版本号 + 安装包直链，或下载链接正则".into(); return s; }
    s.status = "ok".into();
    s.reason = if s.local_version.trim().is_empty() { format!("源上 {} · 未匹配到本机已安装版本", s.latest_version) } else if crate::updates::compare_version(&s.latest_version, &s.local_version) == std::cmp::Ordering::Greater { format!("本地 {} ，源上 {}", s.local_version, s.latest_version) } else { format!("已是最新：本地 {} ，源上 {}", s.local_version, s.latest_version) };
    s
}

pub fn upsert(db: &mut store::Db, src: WebSource) -> Result<(), String> {
    if let Some(slot) = db.web_sources.iter_mut().find(|s| s.id == src.id) { *slot = src; } else { db.web_sources.push(src); }
    store::save(db)
}

pub fn download(src: &WebSource) -> Result<serde_json::Value, String> {
    if src.download_url.trim().is_empty() { return Err("这个网页源没有解析到安装包下载链接，请填写下载链接正则".into()); }
    let clean_url = src.download_url.split(['?', '#']).next().unwrap_or(&src.download_url);
    let mut name = if !src.download_filename.trim().is_empty() { src.download_filename.clone() } else { clean_url.rsplit('/').next().unwrap_or("update.bin").to_string() };
    if name.is_empty() || !name.contains('.') { name = "update.bin".into(); }
    let name: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || ". _-()".contains(*c)).collect();
    let dir = store::repo_path(); std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let sha = crate::updates::download_asset(&src.download_url, &dir, &name, None)?;
    let path = dir.join(&name);
    let (signed, status, _detail) = crate::features::authenticode(&path);
    let mut db = store::load();
    if let Some(slot) = db.web_sources.iter_mut().find(|s| s.id == src.id) { slot.asset = name.clone(); slot.asset_sha256 = sha.clone(); slot.download_ready = true; slot.status = "ok".into(); slot.reason = format!("已下载到本地仓库 · SHA-256 {} · Windows 签名 {}", &sha[..sha.len().min(16)], if signed { "有效" } else { "未签名（仅作记录）" }); }
    store::save(&db)?;
    Ok(serde_json::json!({"ok":true,"file":name,"sha256":sha,"signed":signed,"signature_status":status}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_relative_links_and_versions() {
        assert_eq!(resolve("https://example.com/download/page.html", "/files/app.exe"), "https://example.com/files/app.exe");
        let html = r#"<a href="/files/App-2.1.0-x64.exe">Download</a><p>Version: v2.1.0</p>"#;
        assert_eq!(auto_version(html), "2.1.0");
        assert_eq!(auto_download(html, "https://example.com/download/page.html"), "https://example.com/files/App-2.1.0-x64.exe");
    }
    #[test]
    fn extracts_version_from_download_filename() {
        assert_eq!(version_from_filename("3D-Future-Home-1.0.0-Windows-x64-1224.2112.exe"), "1.0.0.1224.2112");
        assert_eq!(version_from_filename("Nomo_0.8.1_x64-setup.exe"), "0.8.1");
        assert_eq!(header_filename("attachment; filename=\"3D-Future-Home-1.0.0-Windows-x64-1224.2112.exe\""), "3D-Future-Home-1.0.0-Windows-x64-1224.2112.exe");
    }
    #[test]
    fn manual_version_and_direct_link_work_without_page_parse() {
        let src = WebSource { id: "x".into(), name: "3D Future Home".into(), program: "".into(), url: "https://cn.3dhome.life/download/windows".into(), manual_version: "v1.0.0".into(), direct_download_url: "https://example.com/3D-Future-Home-1.0.0-Windows-x64-1224.2112.exe".into(), ..Default::default() };
        let c = check_source(&src);
        assert_eq!(c.status, "ok");
        assert_eq!(c.latest_version, "1.0.0");
        assert_eq!(c.download_url, "https://example.com/3D-Future-Home-1.0.0-Windows-x64-1224.2112.exe");
    }
}
