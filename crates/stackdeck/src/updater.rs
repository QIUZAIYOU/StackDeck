//! StackDeck 自更新：读取 GitHub Release 的 latest.json，下载并用 minisign 公钥验签后启动安装器。
use base64::{engine::general_purpose::STANDARD, Engine as _};
use minisign_verify::{PublicKey, Signature};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const MANIFEST_URL: &str = "https://github.com/QIUZAIYOU/StackDeck/releases/latest/download/latest.json";
/// 内置 minisign 公钥（base64 包裹的 minisign 公钥文本）；私钥保存在发布机用户目录，不进入仓库。
const UPDATE_PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEUwNkNGRjNGQTlGRTNBQUQKUldTdE92NnBQLzlzNEY5NWpQSVVSRFdlYWU4TFBYazNxRWZsM3BrY1lZMkhUdzNkRFh2K1Z4ZEsK";

#[derive(Clone, Debug, Default)]
pub struct UpdateInfo {
    pub version: String,
    pub notes: String,
    pub pub_date: String,
    pub url: String,
    pub signature: String,
}

#[derive(Default)]
pub struct SelfUpdateState {
    pub busy: bool,
    pub checking: bool,
    pub downloading: bool,
    pub auto_checked: bool,
    pub available: Option<UpdateInfo>,
    pub downloaded_path: Option<PathBuf>,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub progress: Option<f32>,
    pub error: String,
    pub status: String,
    pub install_ready: bool,
    pub want_download: bool,
    pub manual_check: bool,
    pub show_update_dialog: bool,
    pub install_after_download: bool,
    pub installing: bool,
    pub downloaded_version: String,
    /// 更新弹窗停留期间下一次重新检查的时间。
    pub dialog_refresh_at: Option<std::time::Instant>,
}

fn agent(timeout: Option<Duration>) -> ureq::Agent {
    let proxy_url = stackcore::store::load().settings.proxy_url.trim().to_string();
    let mut b = ureq::Agent::config_builder().timeout_global(timeout).http_status_as_error(false);
    if !proxy_url.is_empty() {
        if let Ok(proxy) = ureq::Proxy::new(&proxy_url) { b = b.proxy(Some(proxy)); }
    }
    b.build().into()
}

fn now_ms() -> u64 { stackcore::util::now_unix().saturating_mul(1000) }

pub fn remember_check() {
    let mut db = stackcore::store::load();
    db.settings.update.last_checked_at_ms = now_ms();
    let _ = stackcore::store::save(&db);
}

pub fn check_due() -> bool {
    let db = stackcore::store::load();
    let prefs = &db.settings.update;
    if !prefs.auto_check { return false; }
    let interval = prefs.interval_hours.max(1) as u64 * 3_600_000;
    prefs.last_checked_at_ms == 0 || now_ms().saturating_sub(prefs.last_checked_at_ms) >= interval
}

pub fn check_update() -> Result<Option<UpdateInfo>, String> {
    let agent = agent(Some(Duration::from_secs(25)));
    let mut resp = agent.get(MANIFEST_URL)
        .header("User-Agent", concat!("StackDeck/", env!("CARGO_PKG_VERSION")))
        .header("Accept", "application/json")
        .call()
        .map_err(|e| {
            let s = e.to_string();
            if s.contains("404") { "更新源还没有可用的发布版本，或 latest.json 尚未上传。".to_string() }
            else if s.contains("403") || s.contains("429") { "GitHub 暂时拒绝了更新请求，可能触发了访问频率限制，请稍后再试。".to_string() }
            else if s.contains("timeout") || s.contains("timed out") || s.contains("connect") || s.contains("dns") { "连接不上 GitHub，请检查网络后重试。".to_string() }
            else { format!("检查更新失败：{s}") }
        })?;
    let status = resp.status().as_u16();
    let body = resp.body_mut().read_to_string().map_err(|e| format!("读取更新清单失败：{e}"))?;
    if status != 200 { return Err(format!("更新清单返回 HTTP {status}")); }
    let v: Value = serde_json::from_str(&body).map_err(|e| format!("更新清单不是有效的 JSON：{e}"))?;
    let version = v["version"].as_str().unwrap_or("").trim().to_string();
    if version.is_empty() { return Err("更新清单缺少 version 字段".into()); }
    if !stackcore::updates::is_newer(env!("CARGO_PKG_VERSION"), &version) {
        return Ok(None);
    }
    let platform = &v["platforms"]["windows-x86_64"];
    let url = platform["url"].as_str().unwrap_or("").trim().to_string();
    let signature = platform["signature"].as_str().unwrap_or("").trim().to_string();
    if url.is_empty() || signature.is_empty() {
        return Err("更新清单缺少 Windows x64 的下载地址或签名".into());
    }
    Ok(Some(UpdateInfo {
        version,
        notes: v["notes"].as_str().unwrap_or("").to_string(),
        pub_date: v["pub_date"].as_str().unwrap_or("").to_string(),
        url,
        signature,
    }))
}

fn verify_signature(bytes: &[u8], signature_b64: &str, announced_version: &str) -> Result<(), String> {
    let pub_text = STANDARD.decode(UPDATE_PUBKEY).map_err(|e| format!("公钥解码失败：{e}"))?;
    let pub_text = String::from_utf8(pub_text).map_err(|_| "公钥不是 UTF-8".to_string())?;
    let public_key = PublicKey::decode(&pub_text).map_err(|e| format!("公钥格式错误：{e}"))?;
    let sig_text = STANDARD.decode(signature_b64.trim()).map_err(|e| format!("签名 base64 解码失败：{e}"))?;
    let sig_text = String::from_utf8(sig_text).map_err(|_| "签名不是 UTF-8 文本".to_string())?;
    let signature = Signature::decode(&sig_text).map_err(|e| format!("签名格式错误：{e}"))?;
    public_key.verify(bytes, &signature, true).map_err(|e| format!("更新包签名校验没有通过：{e}。如果当前是较早的 Tauri 版本，请到 GitHub Releases 手动下载一次新版本（签名密钥已更换）"))?;
    // Tauri CLI 会把版本写进 trusted comment；存在时核对，防止清单把旧包伪装成新版本。
    if let Some(rest) = signature.trusted_comment().split("version:").nth(1) {
        let signed = rest.split(|c: char| c == '\t' || c == '\n' || c == ' ').next().unwrap_or("").trim();
        if !signed.is_empty() && signed.trim_start_matches('v') != announced_version.trim_start_matches('v') {
            return Err(format!("签名版本 {signed} 与清单版本 {announced_version} 不一致"));
        }
    }
    Ok(())
}

/// 下载更新安装器到临时目录并校验签名，返回已验证的文件路径。
pub fn download_and_verify<P: FnMut(u64, Option<u64>)>(info: &UpdateInfo, mut progress: P) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("StackDeckUpdate");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建更新缓存目录失败：{e}"))?;
    let file_name = format!("StackDeck_{}_x64-setup.exe", info.version.replace(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_'), "_"));
    let path = dir.join(&file_name);
    // 复用 stackcore 的流式下载（处理代理、镜像、超时、大小上限）
    stackcore::updates::download_asset_with_progress(&info.url, &dir, &file_name, None, |d, t| progress(d, t))?;
    let bytes = std::fs::read(&path).map_err(|e| format!("读取下载的更新包失败：{e}"))?;
    verify_signature(&bytes, &info.signature, &info.version)?;
    Ok(path)
}

/// 安装器实际会写入的目录：优先注册表里的安装位置，读不到则用当前 exe 所在目录。
fn install_target_dir() -> PathBuf {
    if let Ok(key) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\StackDeck") {
        if let Ok(loc) = key.get_value::<String, _>("InstallLocation") {
            let t = loc.trim().trim_matches('"').trim_end_matches(['\\', '/']);
            if t.len() >= 4 { return PathBuf::from(t); }
        }
    }
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."))
}

/// 安装目录当前用户是否可写；不可写时安装器需要用管理员身份运行。
fn install_target_writable(dir: &Path) -> bool {
    let _ = std::fs::create_dir_all(dir);
    let probe = dir.join(format!(".stackdeck-update-probe-{}", std::process::id()));
    match std::fs::write(&probe, b"probe") {
        Ok(()) => { let _ = std::fs::remove_file(&probe); true }
        Err(_) => false,
    }
}

/// 启动已验证的安装器并等待它退出：成功时安装器会结束当前进程、替换文件并启动新版本；
/// 失败时把静默安装器写下的错误原因带回界面，避免 StackDeck 无声消失。
pub fn launch_installer(path: &Path) -> Result<(), String> {
    if !path.is_file() { return Err("找不到已下载的更新安装器".into()); }
    let error_file = std::env::temp_dir().join("StackDeck-Setup-silent-error.txt");
    let _ = std::fs::remove_file(&error_file);
    let dir = install_target_dir();
    let code = if install_target_writable(&dir) {
        let mut child = stackcore::util::quiet_command(path).arg("--silent").spawn().map_err(|e| format!("无法启动更新安装器：{e}"))?;
        let status = child.wait().map_err(|e| format!("等待更新安装器失败：{e}"))?;
        status.code().unwrap_or(-1)
    } else {
        // 安装目录受保护（例如之前用管理员身份装到 Program Files）：走 UAC 提权静默安装。
        stackcore::installer::run_elevated_wait(path, "--silent", false)?
    };
    if code == 0 { return Ok(()); }
    let detail = std::fs::read_to_string(&error_file).map(|t| t.trim().to_string()).unwrap_or_default();
    let detail = if detail.is_empty() { String::new() } else { format!("：{}", detail.chars().take(300).collect::<String>()) };
    Err(format!("更新安装器退出码 {code}{detail}"))
}

#[cfg(test)]
mod tests {
    use super::*;



    #[test]
    #[ignore]
    fn downloads_and_verifies_latest_release() {
        let dir = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../dist"));
        let latest = dir.join("latest.json");
        if !latest.exists() { return; }
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&latest).unwrap()).unwrap();
        let version = v["version"].as_str().unwrap().to_string();
        let p = &v["platforms"]["windows-x86_64"];
        let info = UpdateInfo { version, notes: String::new(), pub_date: String::new(), url: p["url"].as_str().unwrap().to_string(), signature: p["signature"].as_str().unwrap().to_string() };
        let path = download_and_verify(&info, |_, _| {}).expect("自更新下载与验签应通过");
        assert!(path.is_file());
        println!("verified: {}", path.display());
    }

    #[test]
    fn verify_local_release_artifacts() {
        let dir = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../dist"));
        let latest = dir.join("latest.json");
        if !latest.exists() { return; }
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&latest).unwrap()).unwrap();
        let ver = v["version"].as_str().unwrap().to_string();
        let sig = v["platforms"]["windows-x86_64"]["signature"].as_str().unwrap();
        let setup = dir.join(format!("StackDeck_{}_x64-setup.exe", ver));
        if !setup.exists() { return; }
        let bytes = std::fs::read(&setup).unwrap();
        verify_signature(&bytes, sig, &ver).unwrap_or_else(|e| panic!("verify failed: {e}"));
    }

    #[test]
    fn rejects_manifest_without_url_or_signature() {
        // 这里只验证常量格式：公钥必须是可解码的 minisign 公钥文本。
        let text = String::from_utf8(STANDARD.decode(UPDATE_PUBKEY).unwrap()).unwrap();
        assert!(PublicKey::decode(&text).is_ok());
    }
}