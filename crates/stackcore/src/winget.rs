//! Winget（Windows Package Manager）更新源查询：通过 winget CLI 的 search/upgrade 接口获取最新版并支持升级。
use std::process::Stdio;
use std::time::{Duration, Instant};

fn run_winget(args: &[&str], timeout_secs: u64) -> Result<String, String> {
    let mut cmd = crate::util::quiet_command("winget");
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("无法启动 winget：{e}"))?;
    let start = Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(_) => break,
            None => {
                if start.elapsed() > Duration::from_secs(timeout_secs) {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("winget 执行超时（{timeout_secs} 秒）"));
                }
                std::thread::sleep(Duration::from_millis(120));
            }
        }
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    let text = format!("{stdout}\n{stderr}").trim().to_string();
    if out.status.success() { Ok(text) } else { Err(if text.is_empty() { format!("winget 退出码 {:?}", out.status.code()) } else { text.chars().take(700).collect() }) }
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' { if chars.peek() == Some(&'[') { chars.next(); while let Some(n) = chars.next() { if n.is_ascii_alphabetic() { break; } } } }
        else if c == '\r' { out.push('\n'); } else { out.push(c); }
    }
    out
}

/// 解析 winget search 输出：找到精确匹配的包 ID 所在行，取其后一列版本号。兼容中文/英文表头与不同列宽。
pub fn parse_search_version(output: &str, package_id: &str) -> Option<String> {
    let wanted = package_id.trim();
    for raw in strip_ansi(output).lines() {
        let tokens: Vec<&str> = raw.split_whitespace().collect();
        if let Some(pos) = tokens.iter().position(|t| t.eq_ignore_ascii_case(wanted)) {
            if let Some(ver) = tokens.get(pos + 1) {
                let v = ver.trim().trim_start_matches(['v', 'V']);
                if v.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) && v.matches('.').count() >= 1 {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

pub fn available() -> bool {
    std::process::Command::new("winget").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false)
}

pub fn check_version(package_id: &str) -> Result<String, String> {
    let id = package_id.trim();
    if id.is_empty() { return Err("Winget 包 ID 不能为空".into()); }
    if id.chars().any(|c| c.is_whitespace()) { return Err("Winget 包 ID 不能包含空白".into()); }
    let out = run_winget(&["search", "--id", id, "--exact", "--source", "winget", "--accept-source-agreements", "--disable-interactivity"], 30)?;
    parse_search_version(&out, id).ok_or_else(|| format!("winget 未找到包 {id}，或返回格式无法解析"))
}

pub fn upgrade(package_id: &str) -> Result<String, String> {
    let id = package_id.trim();
    if id.is_empty() { return Err("Winget 包 ID 不能为空".into()); }
    match run_winget(&["upgrade", "--id", id, "--exact", "--source", "winget", "--silent", "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity"], 600) {
        Ok(text) => Ok(text),
        Err(e) => {
            let l = e.to_lowercase();
            if l.contains("no applicable update found") || l.contains("找不到适用的更新") || l.contains("没有可用") || l.contains("no installed package found") || l.contains("找不到已安装") {
                Ok(e)
            } else { Err(e) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_winget_table_version() {
        let out = "名称    ID      版本\n-------------------\nGit     Git.Git 2.56.1.2\n";
        assert_eq!(parse_search_version(out, "Git.Git").as_deref(), Some("2.56.1.2"));
        assert_eq!(parse_search_version(out, "Other.Id"), None);
        let ansi = "\u{1b}[32mName\u{1b}[0m\r\nGit  Git.Git  2.56.1.2\r\n";
        assert_eq!(parse_search_version(ansi, "git.git").as_deref(), Some("2.56.1.2"));
    }
}
