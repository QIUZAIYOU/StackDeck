//! 诊断日志：所有关键报错和运行信息追加到 data/logs/stackdeck.log（随数据目录移动）。
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
static LOG_LOCK: Mutex<()> = Mutex::new(());

pub fn log_dir() -> PathBuf { crate::paths::logs_dir() }
pub fn log_path() -> PathBuf { log_dir().join("stackdeck.log") }

fn utc_stamp() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (h, m, s) = (rem / 3_600, (rem % 3_600) / 60, rem % 60);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = y + if month <= 2 { 1 } else { 0 };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}Z", year, month, d, h, m, s)
}

fn redact(input: &str) -> String {
    let prefixes = ["ghp_", "github_pat_", "gho_", "ghu_"];
    let mut out = String::new();
    let mut i = 0usize;
    while i < input.len() {
        let rest = &input[i..];
        if let Some(prefix) = prefixes.iter().find(|p| rest.starts_with(**p)) {
            let mut end = i + prefix.len();
            for (off, ch) in rest[prefix.len()..].char_indices() {
                if ch.is_whitespace() || matches!(ch, '"' | '\'' | ',' | ';' | ')' | '}' | ']') { break; }
                end = i + prefix.len() + off + ch.len_utf8();
            }
            out.push_str(prefix);
            out.push_str("***");
            i = end.max(i + prefix.len());
        } else {
            let ch = rest.chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// 追加写一条日志。任何 I/O 失败都静默，不能在报错处理里再触发报错。
pub fn write(level: &str, scope: &str, message: &str) {
    let _guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = log_dir();
    if fs::create_dir_all(&dir).is_err() { return; }
    let path = log_path();
    if fs::metadata(&path).map(|m| m.len() > MAX_LOG_BYTES).unwrap_or(false) {
        let _ = fs::rename(&path, dir.join("stackdeck.log.1"));
    }
    let line = format!("{} [{}] {}: {}", utc_stamp(), level, scope, redact(message));
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{}", line.replace(['\r', '\n'], " "));
    }
}

pub fn info(scope: &str, message: &str) { write("INFO", scope, message); }
pub fn warn(scope: &str, message: &str) { write("WARN", scope, message); }
pub fn error(scope: &str, message: &str) { write("ERROR", scope, message); }

pub fn clear() -> Result<(), String> {
    let _guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = log_dir();
    for name in ["stackdeck.log", "stackdeck.log.1"] {
        let p = dir.join(name);
        if p.exists() { fs::remove_file(&p).map_err(|e| e.to_string())?; }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redacts_github_tokens_and_keeps_context() {
        let line = redact("save ghp_abcdefghijklmnopqrstuvwxyz failed; token=github_pat_1234567890abc, repo=a/b");
        assert!(!line.contains("ghp_abcdefghijklmnopqrstuvwxyz"));
        assert!(line.contains("ghp_***"));
        assert!(!line.contains("github_pat_1234567890abc"));
        assert!(line.contains("repo=a/b"));
    }
    #[test]
    fn utc_stamp_is_iso_shaped() {
        let s = utc_stamp();
        assert_eq!(s.len(), 20);
        assert!(s.ends_with('Z'));
    }
}
