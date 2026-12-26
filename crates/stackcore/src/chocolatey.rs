//! Chocolatey 社区源：通过 OData v2 Feed 查询最新稳定版；升级调用本机 choco CLI。
use regex::Regex;
use std::process::Stdio;
use std::time::{Duration, Instant};

fn agent() -> ureq::Agent {
    let proxy_url = crate::store::load().settings.proxy_url.trim().to_string();
    let mut builder = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(25))).http_status_as_error(false);
    if !proxy_url.is_empty() { if let Ok(proxy) = ureq::Proxy::new(&proxy_url) { builder = builder.proxy(Some(proxy)); } }
    builder.build().into()
}

fn fetch(url: &str) -> Result<String, String> {
    let mut resp = agent().get(url).header("User-Agent", concat!("StackDeck/", env!("CARGO_PKG_VERSION"))).call().map_err(|e| format!("Chocolatey 请求失败：{e}"))?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) { return Err(format!("Chocolatey 返回 HTTP {status}")); }
    let buf = resp.body_mut().read_to_string().map_err(|e| format!("Chocolatey 响应读取失败：{e}"))?;
    Ok(buf)
}

fn run_choco(args: &[&str], timeout_secs: u64) -> Result<String, String> {
    let mut cmd = crate::util::quiet_command("choco");
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("无法启动 choco：{e}（需先安装 Chocolatey）"))?;
    let start = Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(_) => break,
            None => {
                if start.elapsed() > Duration::from_secs(timeout_secs) {
                    let _ = child.kill(); let _ = child.wait();
                    return Err(format!("choco 执行超时（{timeout_secs} 秒）"));
                }
                std::thread::sleep(Duration::from_millis(120));
            }
        }
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)).trim().to_string();
    if out.status.success() { Ok(text) } else { Err(if text.is_empty() { format!("choco 退出码 {:?}", out.status.code()) } else { text.chars().take(700).collect() }) }
}

/// 检查 choco 是否可用；结果短时缓存，避免每次列更新源都启动一次 choco 进程。
pub fn available() -> bool {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Option<(Instant, bool)>>> = std::sync::OnceLock::new();
    let lock = CACHE.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(g) = lock.lock() { if let Some((at, v)) = *g { if at.elapsed() < Duration::from_secs(30) { return v; } } }
    let v = std::process::Command::new("choco").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false);
    if let Ok(mut g) = lock.lock() { *g = Some((Instant::now(), v)); }
    v
}

/// 校验并规范化 Chocolatey 包 ID。包 ID 作为 URL 查询参数的一部分，只允许安全字符。
pub fn clean_id(package_id: &str) -> Result<String, String> {
    let id = package_id.trim().to_lowercase();
    if id.len() < 2 || !id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+')) {
        return Err("Chocolatey 包 ID 只能包含字母、数字、点、横线、下划线和加号，例如 git、googlechrome、notepadplusplus".into());
    }
    Ok(id)
}

fn version_key(v: &str) -> Vec<u64> {
    let s = v.trim().trim_start_matches(['v', 'V']);
    let mut out: Vec<u64> = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() { cur.push(c); }
        else if c == '.' && !cur.is_empty() { out.push(cur.parse().unwrap_or(0)); cur.clear(); }
        else if c == '.' { out.push(0); }
        else { break; }
    }
    if !cur.is_empty() { out.push(cur.parse().unwrap_or(0)); }
    while out.len() > 1 && out.last() == Some(&0) { out.pop(); }
    out
}

pub fn parse_versions(xml: &str) -> Vec<String> {
    let re = Regex::new(r"(?i)<(?:d:)?version[^>]*>\s*([^<]+?)\s*</(?:d:)?version>").ok();
    let mut seen = std::collections::BTreeSet::new();
    if let Some(re) = re {
        for c in re.captures_iter(xml) {
            let v = c[1].trim().to_string();
            if v.is_empty() || !v.chars().next().map(|x| x.is_ascii_digit()).unwrap_or(false) { continue; }
            if v.to_lowercase().contains('-') { continue; }
            seen.insert(v);
        }
    }
    seen.into_iter().collect()
}

pub fn highest_stable(xml: &str) -> Option<String> {
    let versions = parse_versions(xml);
    let mut best: Option<String> = None;
    for v in versions {
        let take = match &best {
            None => true,
            Some(b) => { let a = version_key(&v); let c = version_key(b); a.len() > c.len() && a[..c.len()] == c[..] || (a.len() == c.len() && a > c) || (a.len() > c.len() && a[..c.len()] >= c[..] && a[c.len()..].iter().any(|x| *x > 0)) }
        };
        if take { best = Some(v); }
    }
    best
}

pub fn check_version(package_id: &str) -> Result<String, String> {
    let id = clean_id(package_id)?;
    let url = format!("https://community.chocolatey.org/api/v2/FindPackagesById()?id='{id}'");
    let xml = fetch(&url)?;
    highest_stable(&xml).ok_or_else(|| format!("Chocolatey 未找到包 {id}，或没有稳定版本"))
}

pub fn parse_installed(output: &str) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() || line.contains("Chocolatey v") || line.starts_with("2 packages installed") || line.starts_with("Reading") { continue; }
        let parts: Vec<&str> = line.split('|').map(|s| s.trim()).collect();
        if parts.len() < 2 { continue; }
        let id = parts[0].to_lowercase();
        let version = parts[1].to_string();
        if id.is_empty() || version.is_empty() || !version.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) { continue; }
        if clean_id(&id).is_err() { continue; }
        rows.push((id, version));
    }
    rows
}

pub fn list_installed() -> Result<Vec<(String, String)>, String> {
    let out = run_choco(&["list", "--local-only", "--limit-output", "--no-progress"], 30)?;
    Ok(parse_installed(&out))
}

pub fn upgrade(package_id: &str) -> Result<String, String> {
    let id = clean_id(package_id)?;
    if !available() { return Err("未检测到 choco 命令：Chocolatey 源可以查询版本，但执行升级前需要先安装 Chocolatey（https://chocolatey.org/install）。".into()); }
    run_choco(&["upgrade", id.as_str(), "-y", "--no-progress", "--limit-output"], 600)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_chocolatey_feed_and_picks_highest_stable() {
        let xml = "<entry><d:Version>2.56.1</d:Version></entry><entry><d:Version>2.56.1.2</d:Version></entry><entry><d:Version>2.56.0.4</d:Version></entry><entry><d:Version>9.0.0-beta</d:Version></entry>";
        assert_eq!(highest_stable(xml).as_deref(), Some("2.56.1.2"));
        assert_eq!(parse_versions(xml), vec!["2.56.0.4".to_string(), "2.56.1".to_string(), "2.56.1.2".to_string()]);
        assert_eq!(highest_stable("<entry><d:Version>1.0.0</d:Version></entry>").as_deref(), Some("1.0.0"));
        assert_eq!(highest_stable("<entry></entry>"), None);
    }
    #[test]
    fn validates_ids_and_installed_list() {
        assert_eq!(clean_id("  Git ").unwrap(), "git");
        assert!(clean_id("bad id'").is_err());
        let out = "Chocolatey v2.0.0\nReading environment variables...\n7zip|24.09\nchocolatey-compatibility.extension|1.0.0\ngit|2.56.1.2\n2 packages installed.\n";
        let rows = parse_installed(out);
        assert_eq!(rows, vec![("7zip".to_string(), "24.09".to_string()), ("chocolatey-compatibility.extension".to_string(), "1.0.0".to_string()), ("git".to_string(), "2.56.1.2".to_string())]);
    }
}
