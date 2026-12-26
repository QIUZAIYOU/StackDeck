//! Scoop 轻量更新源：读取 ScoopInstaller/Main 与 Extras 桶里的 JSON manifest 的 version 字段。
use regex::Regex;
use std::process::Stdio;
use std::time::{Duration, Instant};

fn agent() -> ureq::Agent {
    let proxy_url = crate::store::load().settings.proxy_url.trim().to_string();
    let mut builder = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).http_status_as_error(false);
    if !proxy_url.is_empty() { if let Ok(proxy) = ureq::Proxy::new(&proxy_url) { builder = builder.proxy(Some(proxy)); } }
    builder.build().into()
}

fn fetch(url: &str) -> Result<String, String> {
    let mut resp = agent().get(url).header("User-Agent", concat!("StackDeck/", env!("CARGO_PKG_VERSION"))).call().map_err(|e| format!("Scoop manifest 请求失败：{e}"))?;
    let status = resp.status().as_u16();
    if status == 404 { return Err("manifest not found".into()); }
    if !(200..300).contains(&status) { return Err(format!("Scoop manifest 返回 HTTP {status}")); }
    resp.body_mut().read_to_string().map_err(|e| format!("Scoop manifest 读取失败：{e}"))
}

fn run_scoop(args: &[&str], timeout_secs: u64) -> Result<String, String> {
    let mut cmd = crate::util::quiet_command("scoop");
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("无法启动 scoop：{e}（需先安装 Scoop）"))?;
    let start = Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(_) => break,
            None => { if start.elapsed() > Duration::from_secs(timeout_secs) { let _ = child.kill(); let _ = child.wait(); return Err(format!("scoop 执行超时（{timeout_secs} 秒）")); } std::thread::sleep(Duration::from_millis(120)); }
        }
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)).trim().to_string();
    if out.status.success() { Ok(text) } else { Err(if text.is_empty() { format!("scoop 退出码 {:?}", out.status.code()) } else { text.chars().take(700).collect() }) }
}

/// 检查 scoop 是否可用；结果短时缓存，避免每次列更新源都启动一次 scoop 进程。
pub fn available() -> bool {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Option<(Instant, bool)>>> = std::sync::OnceLock::new();
    let lock = CACHE.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(g) = lock.lock() { if let Some((at, v)) = *g { if at.elapsed() < Duration::from_secs(30) { return v; } } }
    let v = std::process::Command::new("scoop").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false);
    if let Ok(mut g) = lock.lock() { *g = Some((Instant::now(), v)); }
    v
}

pub fn clean_id(app: &str) -> Result<String, String> {
    let id = app.trim().to_lowercase();
    if id.len() < 2 || id.len() > 80 || !id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
        return Err("Scoop 应用名只能包含字母、数字、点、横线和下划线，例如 git、7zip、vscode".into());
    }
    Ok(id)
}

pub fn extract_version(json: &str) -> Option<String> {
    let re = Regex::new(r#"(?s)"version"\s*:\s*"([^"]+)""#).ok()?;
    if let Some(c) = re.captures(json) { let v = c[1].trim().trim_start_matches(['v', 'V']).to_string(); if !v.is_empty() { return Some(v); } }
    let re2 = Regex::new(r#"(?s)"version"\s*:\s*([0-9][0-9.]*)"#).ok()?;
    re2.captures(json).map(|c| c[1].trim().to_string()).filter(|v| !v.is_empty())
}

/// 返回 (version, bucket)；先查 main 桶，再查 extras 桶。
pub fn check(app: &str) -> Result<(String, String), String> {
    let id = clean_id(app)?;
    for bucket in ["Main", "Extras"] {
        let url = format!("https://raw.githubusercontent.com/ScoopInstaller/{bucket}/master/bucket/{id}.json");
        match fetch(&url) {
            Ok(text) => { if let Some(v) = extract_version(&text) { return Ok((v, bucket.to_lowercase())); } }
            Err(e) if e == "manifest not found" => continue,
            Err(e) => return Err(e),
        }
    }
    Err(format!("Scoop 的 Main / Extras 桶里都没有找到应用 {id} 的 manifest"))
}

pub fn parse_installed(output: &str) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    for line in output.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("Name") || t.starts_with("---") || t.starts_with("Installed apps") || t.starts_with("Scoop") { continue; }
        let parts: Vec<&str> = t.split_whitespace().collect();
        if parts.len() < 2 { continue; }
        let id = parts[0].to_lowercase();
        let ver = parts[1].trim_start_matches(['v', 'V']);
        if clean_id(&id).is_err() || !ver.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) { continue; }
        rows.push((id, ver.to_string()));
    }
    rows
}

pub fn list_installed() -> Result<Vec<(String, String)>, String> {
    let out = run_scoop(&["list"], 30)?;
    Ok(parse_installed(&out))
}

pub fn upgrade(app: &str) -> Result<String, String> {
    let id = clean_id(app)?;
    if !available() { return Err("未检测到 scoop 命令：Scoop 源可以查询版本，但执行升级前需要先安装 Scoop（https://scoop.sh）。".into()); }
    run_scoop(&["update", id.as_str()], 600)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extracts_scoop_manifest_version() {
        let git = r#"{ "version": "2.56.1.2", "description": "Git", "architecture": { "64bit": { "url": "x" } } }"#;
        assert_eq!(extract_version(git).as_deref(), Some("2.56.1.2"));
        assert_eq!(extract_version(r#"{ "version": "v1.2.3" }"#).as_deref(), Some("1.2.3"));
        assert_eq!(extract_version(r#"{ "version": 1.5 }"#).as_deref(), Some("1.5"));
        assert_eq!(extract_version(r#"{ "description": "no version" }"#), None);
        assert_eq!(clean_id(" Git ").unwrap(), "git");
        assert!(clean_id("bad/app").is_err());
    }
    #[test]
    fn parses_scoop_list_rows() {
        let out = "Name    Version   Source Updated             Info\n----    -------   ------ -------             ----\ngit     2.56.1.2  main   2026-12-01 10:00:00 \n7zip    24.09     main   2026-11-01 10:00:00 \nInstalled apps: 2\n";
        assert_eq!(parse_installed(out), vec![("git".to_string(), "2.56.1.2".to_string()), ("7zip".to_string(), "24.09".to_string())]);
    }
}
