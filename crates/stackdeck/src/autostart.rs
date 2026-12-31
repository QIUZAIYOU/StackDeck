//! 开机自启：优先使用最高权限的登录计划任务，失败时回退到 HKCU Run。
use stackcore::{registry, store, util};

const STARTUP_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const STARTUP_TASK: &str = "StackDeck";

fn task_exists() -> bool {
    util::quiet_command("schtasks")
        .args(["/Query", "/TN", STARTUP_TASK])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn create_task(exe: &str) -> Result<(), String> {
    let tr = format!("\"{}\" --tray", exe);
    let user = std::env::var("USERNAME").unwrap_or_default();
    if user.trim().is_empty() { return Err("找不到当前用户名".into()); }
    let out = util::quiet_command("schtasks")
        .args(["/Create", "/TN", STARTUP_TASK, "/TR", &tr, "/SC", "ONLOGON", "/RL", "HIGHEST", "/RU", &user, "/F"])
        .output()
        .map_err(|e| format!("无法创建登录启动任务：{e}"))?;
    if out.status.success() && task_exists() {
        let _ = util::quiet_powershell("$s = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable -ExecutionTimeLimit ([TimeSpan]::Zero); Set-ScheduledTask -TaskName 'StackDeck' -Settings $s | Out-Null").output();
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let msg = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Err(if !err.is_empty() { err } else if !msg.is_empty() { msg } else { "创建登录启动任务失败".into() })
}

fn delete_task() -> Result<(), String> {
    if !task_exists() { return Ok(()); }
    let out = util::quiet_command("schtasks")
        .args(["/Delete", "/TN", STARTUP_TASK, "/F"])
        .output()
        .map_err(|e| format!("无法删除登录启动任务：{e}"))?;
    if out.status.success() { return Ok(()); }
    Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
}

fn legacy_run_matches(exe: &str) -> bool {
    registry::get_str("HKCU", STARTUP_KEY, "StackDeck")
        .map(|v| v.to_lowercase().contains(&exe.to_lowercase()))
        .unwrap_or(false)
}

pub fn migrate_legacy_if_needed() {
    if !store::load().settings.start_with_windows { return; }
    let Ok(exe) = std::env::current_exe() else { return; };
    let exe = exe.to_string_lossy().to_string();
    let legacy = legacy_run_matches(&exe);
    if task_exists() {
        if legacy { let _ = registry::delete_value("HKCU", STARTUP_KEY, "StackDeck"); }
        return;
    }
    if legacy && create_task(&exe).is_ok() {
        let _ = registry::delete_value("HKCU", STARTUP_KEY, "StackDeck");
        stackcore::diagnostics::info("startup", "已将旧的登录启动项迁移为登录计划任务");
    }
}

/// 供设置页读取当前登录启动项状态（不修改任何登记）。
pub fn status_text() -> String {
    if task_exists() {
        "已登记登录计划任务：登录后自动启动并驻留托盘。".into()
    } else if registry::get_str("HKCU", STARTUP_KEY, "StackDeck").map(|v| !v.trim().is_empty()).unwrap_or(false) {
        "已登记当前用户的登录启动项（计划任务未登记）。".into()
    } else {
        "当前用户没有 StackDeck 登录启动项。".into()
    }
}

pub fn apply(enabled: bool) -> Result<String, String> {
    if enabled {
        let exe = std::env::current_exe().map_err(|e| format!("找不到程序路径：{e}"))?;
        let exe = exe.to_string_lossy().to_string();
        match create_task(&exe) {
            Ok(()) => {
                let _ = registry::delete_value("HKCU", STARTUP_KEY, "StackDeck");
                Ok("已登记登录计划任务：登录后以最高权限自动启动并驻留托盘".into())
            }
            Err(task_err) => {
                registry::set_str("HKCU", STARTUP_KEY, "StackDeck", &format!("\"{}\" --tray", exe))
                    .map_err(|e| format!("创建登录启动任务失败：{task_err}；写入登录启动项也失败：{e}"))?;
                stackcore::diagnostics::warn("startup", &format!("登录计划任务创建失败，已回退到 HKCU Run：{task_err}"));
                Ok("已加入当前用户的登录启动项（计划任务不可用，已回退），启动后驻留托盘".into())
            }
        }
    } else {
        delete_task()?;
        if let Err(e) = registry::delete_value("HKCU", STARTUP_KEY, "StackDeck") {
            let low = e.to_lowercase();
            if !(low.contains("not") || low.contains("找不到") || low.contains("cannot find")) {
                return Err(e);
            }
        }
        Ok("已关闭开机自启".into())
    }
}
