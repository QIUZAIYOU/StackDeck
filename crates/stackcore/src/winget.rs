//! Winget（Windows Package Manager）更新源查询：通过 winget CLI 的 search/upgrade 接口获取最新版并支持升级。
use std::process::Stdio;
use std::time::{Duration, Instant};

fn run_winget(args: &[&str], timeout_secs: u64) -> Result<String, String> {
    let mut cmd = crate::util::quiet_command("winget");
    cmd.args(args);
    let out = crate::util::run_captured(cmd, timeout_secs, "winget")?;
    finish_winget(out)
}

/// 静默 upgrade 专用：带界面弹窗看门狗，安装器弹出确认窗口超过 5 秒就结束进程树。
fn run_winget_watch_dialog(args: &[&str], timeout_secs: u64) -> Result<String, String> {
    let mut cmd = crate::util::quiet_command("winget");
    cmd.args(args);
    let out = crate::util::run_captured_watch_dialog(cmd, timeout_secs, "winget")?;
    finish_winget(out)
}

fn finish_winget(out: crate::util::CapturedOutput) -> Result<String, String> {
    let text = format!("{}\n{}", out.stdout, out.stderr).trim().to_string();
    if out.success { Ok(text) } else { Err(if text.is_empty() { format!("winget 退出码 {:?}", out.code) } else { text.chars().take(700).collect() }) }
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
    let v = crate::util::quiet_command("winget").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false);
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

/// 某些安装器在目标程序运行时无法升级（会弹窗等待或直接退出），预先拦下给出可操作提示。
fn blocking_process_reason(package_id: &str) -> Option<&'static str> {
    let id = package_id.to_lowercase();
    if id.starts_with("tencent.wechat") && crate::util::process_running(&["weixin", "wechat", "wechatappex"]) {
        return Some("检测到微信正在运行，WinGet 的微信安装程序需要先退出微信才能升级；请完全退出微信（含托盘图标）后重试，或在微信内检查更新。");
    }
    None
}

pub fn upgrade(package_id: &str) -> Result<String, String> {
    let id = package_id.trim();
    if id.is_empty() { return Err("Winget 包 ID 不能为空".into()); }
    if let Some(reason) = blocking_process_reason(id) {
        return Err(manual_upgrade_error(reason, ""));
    }
    match run_winget_watch_dialog(&["upgrade", "--id", id, "--exact", "--source", "winget", "--silent", "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity"], 1800) {
        Ok(text) => Ok(text),
        Err(e) => {
            let l = e.to_lowercase();
            if l.contains("no applicable update found") || l.contains("no applicable update") || l.contains("找不到适用的更新") || l.contains("找不到可用") || l.contains("没有可用") {
                Err(format!("Winget 没有可用的升级：可能是已是最新、安装架构不匹配，或该包不支持自动升级。原始信息：{}", e.chars().take(320).collect::<String>()))
            } else if l.contains("no installed package found") || l.contains("找不到已安装") {
                Err(format!("Winget 找不到对应的已安装包，可能安装来源与包 ID 不匹配。原始信息：{}", e.chars().take(320).collect::<String>()))
            } else if e.contains("弹出窗口等待确认") {
                Err(manual_upgrade_error(
                    "安装程序弹出了等待确认的窗口（可能提示先退出正在运行的软件或手动确认）；已结束本次升级，请关闭提示窗口后重试，或改用软件自带的检查更新/手动安装。",
                    &e,
                ))
            } else if l.contains("退出代码为: 2") || l.contains("退出代码为：2") || l.contains("exit code: 2") || l.contains("exit code 2") || l.contains("shellexecute installer failed") {
                Err(manual_upgrade_error(
                    "安装程序提前退出（退出码 2），可能是安装被中断或目标程序正在运行；请完全退出相关程序后重试，或改用软件自带的检查更新/手动安装。",
                    &e,
                ))
            } else if is_upgrade_denied(&e) {
                match package_info(id) {
                    Ok(info) if needs_interactive(&info) => match install(id, true) {
                        Ok(_) => Ok(format!("已按 WinGet 清单要求完成交互式安装：{id}")),
                        Err(install_err) => Err(manual_upgrade_error(
                            "WinGet 清单禁止自动升级此包，交互式安装未完成；请使用软件自带更新或手动安装最新版。",
                            &format!("{e}；交互式安装：{install_err}"),
                        )),
                    },
                    Ok(_) => Err(manual_upgrade_error(
                        "WinGet 清单禁止自动升级此包，清单也未要求交互式安装；请使用软件自带更新或手动安装最新版。",
                        &e,
                    )),
                    Err(info_err) => Err(manual_upgrade_error(
                        &format!("WinGet 清单禁止自动升级此包，且读取清单信息失败（{info_err}）；请使用软件自带更新或手动安装最新版。"),
                        &e,
                    )),
                }
            } else { Err(e) }
        }
    }
}

/// WinGet 是否报告该包清单禁止自动升级。原文可能是中文或英文，统一按小写子串匹配。
pub fn is_upgrade_denied(text: &str) -> bool {
    let l = text.to_lowercase();
    ["无法使用 winget 升级包", "cannot be upgraded using winget", "use the method provided by the publisher", "发布者提供的方法"]
        .iter()
        .any(|k| l.contains(k))
}

/// 需手动处理的错误：上层按「需手动处理：」前缀归类，说明原因并附原始信息前 200 字。
fn manual_upgrade_error(reason: &str, original: &str) -> String {
    let snippet: String = original.trim().chars().take(200).collect();
    if snippet.is_empty() { format!("需手动处理：{reason}") } else { format!("需手动处理：{reason} 原始信息：{snippet}") }
}

/// 按指定方式升级：interactive 走清单要求的交互式安装（窗口弹出等用户完成），
/// uninstall_first 先卸载旧版再静默安装（EXE 与 MSIX 登记不一致时使用），其余走标准 upgrade。
pub fn upgrade_with_mode(package_id: &str, mode: &str) -> Result<String, String> {
    let id = package_id.trim();
    if id.is_empty() { return Err("Winget 包 ID 不能为空".into()); }
    match mode.trim() {
        "interactive" => install(id, true),
        "uninstall_first" => {
            uninstall(id).map_err(|e| format!("先卸载旧版失败：{e}"))?;
            install(id, false).map_err(|e| format!("卸载旧版后安装新版失败：{e}"))
        }
        _ => upgrade(id),
    }
}

/// 包清单里的关键信息：安装程序类型与安装说明，用来判断是否必须先卸载旧版或需要交互式安装。
#[derive(Clone, Debug, Default)]
pub struct PackageInfo { pub installer_type: String, pub notes: String }

fn field_after(raw: &str, keys: &[&str]) -> Option<String> {
    for line in raw.lines() {
        let l = line.trim();
        for k in keys {
            if let Some(pos) = l.find(k) {
                let rest = l[pos + k.len()..].trim_start_matches([':', '：']).trim();
                if !rest.is_empty() { return Some(rest.to_string()); }
            }
        }
    }
    None
}

/// 读取包清单：安装程序类型（msix / msi / exe / inno / nsis / burn / portable …）与安装说明文字。
pub fn package_info(package_id: &str) -> Result<PackageInfo, String> {
    let id = package_id.trim();
    if id.is_empty() { return Err("Winget 包 ID 不能为空".into()); }
    let out = run_winget(&["show", "--id", id, "--exact", "--source", "winget", "--accept-source-agreements", "--disable-interactivity"], 40)?;
    let text = strip_ansi(&out);
    let installer_type = field_after(&text, &["安装程序类型", "Installer Type"]).unwrap_or_default().to_lowercase();
    let mut notes = String::new();
    let mut in_notes = false;
    for line in text.lines() {
        let t = line.trim();
        let lower = t.to_lowercase();
        if t.starts_with("安装说明") || lower.starts_with("installer notes") { in_notes = true; continue; }
        if in_notes {
            if t.starts_with("标记") || lower.starts_with("tags") || t.starts_with("安装：") || lower.starts_with("installer:") { break; }
            notes.push_str(t); notes.push('\n');
        }
    }
    Ok(PackageInfo { installer_type, notes })
}

/// 清单的安装说明是否要求交互式安装（例如微信输入法明确要求 winget install --interactive --force）。
pub fn needs_interactive(info: &PackageInfo) -> bool {
    let n = info.notes.to_lowercase();
    n.contains("--interactive") || n.contains(" -i ") || n.contains("-i --force") || n.contains("interactive")
}

/// 清单安装程序类型是否为 MSIX（与 EXE/MSI 安装的旧版不能原地升级，需要先卸载再安装）。
pub fn is_msix(info: &PackageInfo) -> bool { info.installer_type.starts_with("msix") || info.installer_type == "appx" }

/// 清单安装程序类型是否为便携包（无法静默安装到系统）。
pub fn is_portable(info: &PackageInfo) -> bool { info.installer_type == "portable" || info.installer_type == "zip" }

/// 交互式安装：不捕获标准输出/错误（避免安装器长时间运行时管道写满卡住），让安装器自己的窗口正常显示。
fn run_winget_windowed(args: &[&str], timeout_secs: u64) -> Result<String, String> {
    let mut cmd = crate::util::quiet_command("winget");
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = cmd.spawn().map_err(|e| format!("无法启动 winget：{e}"))?;
    let start = Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(st) => {
                if st.success() { return Ok("winget 交互式安装已完成".into()); }
                return Err(format!("winget 退出码 {:?}", st.code()));
            }
            None => {
                if start.elapsed() > Duration::from_secs(timeout_secs) { let _ = child.kill(); let _ = child.wait(); return Err(format!("winget 执行超时（{timeout_secs} 秒）")); }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
}

/// 直接安装（可作为卸载旧版后的补装，也用于清单要求交互式的包）。
pub fn install(package_id: &str, interactive: bool) -> Result<String, String> {
    let id = package_id.trim();
    if id.is_empty() { return Err("Winget 包 ID 不能为空".into()); }
    if interactive {
        // 清单要求交互式：winget install --interactive --force，安装器窗口自己弹出，等用户完成。
        return run_winget_windowed(&["install", "--id", id, "--exact", "--source", "winget", "--interactive", "--force", "--accept-package-agreements", "--accept-source-agreements"], 1800);
    }
    run_winget(&["install", "--id", id, "--exact", "--source", "winget", "--silent", "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity"], 900)
}

/// 卸载已安装包（供“先卸载再安装”流程使用）。
/// 少数登记（例如 EXE 安装的 PowerShell 与 MSIX 清单同名）用 --exact 找不到已安装包，
/// 此时按 winget list 识别到的安装登记名称再试一次（PowerShell 7.6 的登记名为 "PowerShell 7.6.11.0-x64"，
/// 包 ID 的 --id/--query 匹配不到，但 --name 精确匹配可以）。
pub fn uninstall(package_id: &str) -> Result<String, String> {
    let id = package_id.trim();
    if id.is_empty() { return Err("Winget 包 ID 不能为空".into()); }
    let attempts: [Vec<&str>; 3] = [
        vec!["uninstall", "--id", id, "--exact", "--silent", "--accept-source-agreements", "--disable-interactivity"],
        vec!["uninstall", "--id", id, "--silent", "--accept-source-agreements", "--disable-interactivity"],
        vec!["uninstall", "--query", id, "--silent", "--accept-source-agreements", "--disable-interactivity"],
    ];
    let mut last = String::new();
    for args in attempts {
        match run_winget(&args, 300) {
            Ok(o) => return Ok(o),
            Err(e) => {
                let l = e.to_lowercase();
                let not_found = l.contains("找不到") || l.contains("no installed package") || l.contains("no applicable") || l.contains("未找到");
                last = e;
                if !not_found { break; }
            }
        }
    }
    let l = last.to_lowercase();
    let not_found = l.contains("找不到") || l.contains("no installed package") || l.contains("no applicable") || l.contains("未找到");
    if not_found {
        if let Some(row) = list_installed().ok().and_then(|rows| best_row(&rows, id)) {
            let name = row.name.trim().to_string();
            if !name.is_empty() {
                let by_name: [Vec<&str>; 2] = [
                    vec!["uninstall", "--name", &name, "--exact", "--silent", "--accept-source-agreements", "--disable-interactivity"],
                    vec!["uninstall", "--query", &name, "--silent", "--accept-source-agreements", "--disable-interactivity"],
                ];
                for args in by_name {
                    match run_winget(&args, 300) {
                        Ok(o) => return Ok(o),
                        Err(e) => last = e,
                    }
                }
            }
        }
    }
    Err(last)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledRow { pub name: String, pub id: String, pub version: String, pub available: Option<String> }

/// 同一个包 ID 在 `winget list` 里可能出现多行（例如 Python 3.13.12 与 3.13.17 并存时），
/// 必须按版本号取最高的一行，不能依赖 winget 输出的行顺序。
pub fn best_row(rows: &[InstalledRow], package_id: &str) -> Option<InstalledRow> {
    rows.iter()
        .filter(|r| r.id.eq_ignore_ascii_case(package_id) && !r.version.trim().is_empty())
        .max_by(|a, b| crate::updates::compare_version(&a.version, &b.version))
        .cloned()
}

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
        let _ = &rows;
        assert_eq!((rows[0].name.as_str(), rows[0].id.as_str(), rows[0].version.as_str(), rows[0].available.as_deref()), ("Git", "Git.Git", "2.56.1.2", None));
        assert_eq!((rows[1].name.as_str(), rows[1].id.as_str(), rows[1].version.as_str(), rows[1].available.as_deref()), ("DBeaver 26.1.0 (current user)", "DBeaver.DBeaver.Community", "26.1.0", Some("26.3.1")));
        assert_eq!((rows[2].name.as_str(), rows[2].id.as_str()), ("ego (lite)", "CitroLabs.EgoLite"));
        assert_eq!((rows[3].name.as_str(), rows[3].id.as_str()), ("Node.js", "OpenJS.NodeJS.LTS"));
    }

    #[test]
    fn best_row_picks_highest_version_for_same_package_id() {
        let rows = vec![
            InstalledRow { name: "Python 3.13.12 (64-bit)".into(), id: "Python.Python.3.13".into(), version: "3.13.12".into(), available: None },
            InstalledRow { name: "Python 3.13.17 (64-bit)".into(), id: "Python.Python.3.13".into(), version: "3.13.17".into(), available: None },
        ];
        let best = best_row(&rows, "python.python.3.13").expect("row");
        assert_eq!(best.version, "3.13.17");
        assert_eq!(best.name, "Python 3.13.17 (64-bit)");
        assert!(best_row(&rows, "Git.Git").is_none());
    }

    #[test]
    fn package_info_detects_interactive_notes_and_installer_type() {
        let text = "安装说明：\n  请尽量使用输入法自带的更新功能。如果必须使用 WinGet 来更新,请运行:\n      winget install Tencent.WeType --interactive --force\n标记：\n  中文\n安装：\n  安装程序类型： exe\n";
        let mut info = PackageInfo { installer_type: String::new(), notes: String::new() };
        let mut in_notes = false;
        for line in text.lines() {
            let t = line.trim();
            if t.starts_with("安装说明") { in_notes = true; continue; }
            if in_notes { if t.starts_with("标记") || t.starts_with("安装：") { break; } info.notes.push_str(t); info.notes.push('\n'); }
        }
        info.installer_type = field_after(text, &["安装程序类型"]).unwrap_or_default().to_lowercase();
        assert!(needs_interactive(&info));
        assert!(!is_msix(&info));
        let msix = PackageInfo { installer_type: "msix".into(), notes: String::new() };
        assert!(is_msix(&msix));
    }

    #[test]
    fn detects_winget_upgrade_denied_messages() {
        assert!(is_upgrade_denied("无法使用 WinGet 升级包。请使用发布者提供的方法来升级此包。"));
        assert!(is_upgrade_denied("This package cannot be upgraded using winget."));
        assert!(is_upgrade_denied("Please use the method provided by the publisher"));
        assert!(is_upgrade_denied("请使用发布者提供的方法"));
        assert!(!is_upgrade_denied("No applicable update found"));
        assert!(!is_upgrade_denied("winget 执行超时（1800 秒），已结束本次升级进程"));
    }

    #[test]
    fn manual_upgrade_error_has_prefix_and_truncates_original() {
        let long = "x".repeat(500);
        let msg = manual_upgrade_error("清单禁止自动升级", &long);
        assert!(msg.starts_with("需手动处理："));
        assert!(msg.contains(&"x".repeat(200)));
        assert!(!msg.contains(&"x".repeat(201)));
        assert_eq!(manual_upgrade_error("清单禁止自动升级", "  "), "需手动处理：清单禁止自动升级");
    }

    #[test]
    fn dialog_wait_error_maps_to_manual_suffix() {
        let err = "winget 弹出窗口等待确认（Wechat2013），已结束本次升级进程";
        let msg = manual_upgrade_error(
            "安装程序弹出了等待确认的窗口（可能提示先退出正在运行的软件或手动确认）；已结束本次升级，请关闭提示窗口后重试，或改用软件自带的检查更新/手动安装。",
            err,
        );
        assert!(msg.starts_with("需手动处理：安装程序弹出了等待确认的窗口"));
        assert!(msg.contains("Wechat2013"));
    }
}
