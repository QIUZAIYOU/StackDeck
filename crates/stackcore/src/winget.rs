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

/// 检查 winget 是否可用；结果短时缓存，避免每次列更新源都启动一次 winget 进程。
pub fn available() -> bool {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<Option<(Instant, bool)>>> = std::sync::OnceLock::new();
    let lock = CACHE.get_or_init(|| std::sync::Mutex::new(None));
    if let Ok(g) = lock.lock() { if let Some((at, v)) = *g { if at.elapsed() < Duration::from_secs(30) { return v; } } }
    let v = std::process::Command::new("winget").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false);
    if let Ok(mut g) = lock.lock() { *g = Some((Instant::now(), v)); }
    v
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
            if l.contains("no applicable update found") || l.contains("找不到适用的更新") || l.contains("没有可用") {
                Err(format!("Winget 没有可用的升级：可能是已是最新、安装架构不匹配，或该包不支持自动升级。原始信息：{}", e.chars().take(320).collect::<String>()))
            } else if l.contains("no installed package found") || l.contains("找不到已安装") {
                Err(format!("Winget 找不到对应的已安装包，可能安装来源与包 ID 不匹配。原始信息：{}", e.chars().take(320).collect::<String>()))
            } else { Err(e) }
        }
    }
}


#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledRow { pub name: String, pub id: String, pub version: String, pub available: Option<String> }

fn is_version_token(t: &str) -> bool {
    t.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) && t.chars().any(|c| c.is_ascii_digit())
}

/// 解析 \`winget list\` 输出里 winget 已识别的行（Source 为 winget）：Name / Id / Version / Available。
/// 名称里可能有空格、括号甚至带点号，所以从右侧版本列往前定位包 ID，而不是从左侧切列。
pub fn parse_installed(output: &str) -> Vec<InstalledRow> {
    let mut rows = Vec::new();
    for raw in strip_ansi(output).lines() {
        let mut tokens: Vec<&str> = raw.split_whitespace().collect();
        if tokens.len() < 4 || !tokens.last().map(|t| t.eq_ignore_ascii_case("winget")).unwrap_or(false) { continue; }
        tokens.pop();
        let mut versions: Vec<String> = Vec::new();
        let mut id_idx: Option<usize> = None;
        for i in (0..tokens.len()).rev() {
            if is_version_token(tokens[i]) { versions.push(tokens[i].to_string()); } else { id_idx = Some(i); break; }
        }
        let Some(idx) = id_idx else { continue };
        if idx == 0 || versions.is_empty() { continue; }
        let id = tokens[idx];
        if !id.contains('.') || id.starts_with("ARP\\") || id.starts_with("MSIX\\") { continue; }
        versions.reverse();
        let name = tokens[..idx].join(" ");
        if name.is_empty() { continue; }
        rows.push(InstalledRow { name, id: id.to_string(), version: versions[0].clone(), available: versions.get(1).cloned() });
    }
    rows
}

pub fn list_installed() -> Result<Vec<InstalledRow>, String> {
    let out = run_winget(&["list", "--accept-source-agreements", "--disable-interactivity"], 40)?;
    Ok(parse_installed(&out))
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

    #[test]
    fn parses_winget_list_recognized_rows() {
        let out = "名称      ID      版本      可用     源\n-----------------------------------------------\nGit       Git.Git  2.56.1.2          winget\nDBeaver 26.1.0 (current user)  DBeaver.DBeaver.Community  26.1.0  26.3.1  winget\nAdobe Photoshop 2025  ARP\\Machine\\X86\\PHSP_26_7  26.7.0  \nego (lite)  CitroLabs.EgoLite  0.6.5.39  0.6.6.28  winget\nNode.js  OpenJS.NodeJS.LTS  22.1.0  winget\n";
        let rows = parse_installed(out);
        assert_eq!(rows.len(), 4);
        assert_eq!((rows[0].name.as_str(), rows[0].id.as_str(), rows[0].version.as_str(), rows[0].available.as_deref()), ("Git", "Git.Git", "2.56.1.2", None));
        assert_eq!((rows[1].name.as_str(), rows[1].id.as_str(), rows[1].version.as_str(), rows[1].available.as_deref()), ("DBeaver 26.1.0 (current user)", "DBeaver.DBeaver.Community", "26.1.0", Some("26.3.1")));
        assert_eq!((rows[2].name.as_str(), rows[2].id.as_str()), ("ego (lite)", "CitroLabs.EgoLite"));
        assert_eq!((rows[3].name.as_str(), rows[3].id.as_str()), ("Node.js", "OpenJS.NodeJS.LTS"));
    }
}
