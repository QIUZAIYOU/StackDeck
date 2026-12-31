//! 应用内提醒：cpui-notify 的系统通知不支持位置和停留时长，
//! 这里用窗口内 toast 消费 settings.notify_position / notify_duration_secs。

use std::time::Duration;
use cpui::{ToastPosition, Ui};

/// 提醒的固定 key：重复发送时替换上一条，而不是叠加。
pub const KEY: &str = "stackdeck-reminder";

/// 把设置里的位置字符串映射为 CPUI 的停靠位置；未知值回落到右上角。
pub fn position(value: &str) -> ToastPosition {
    match value {
        "top-left" => ToastPosition::TopLeft,
        "top-center" => ToastPosition::TopCenter,
        "bottom-left" => ToastPosition::BottomLeft,
        "bottom-center" => ToastPosition::BottomCenter,
        "bottom-right" => ToastPosition::BottomRight,
        _ => ToastPosition::TopRight,
    }
}

/// 停留时长：0 表示不自动消失。
pub fn duration(secs: u64) -> Option<Duration> {
    (secs > 0).then(|| Duration::from_secs(secs))
}

/// 按配置的位置和时长显示一条提醒。
pub fn show(ui: &mut Ui<'_>, title: &str, body: &str, pos: ToastPosition, secs: u64) {
    ui.set_toast_position(pos);
    let toast = ui.toast(title).description(body).primary().key(KEY);
    match duration(secs) {
        Some(d) => { toast.duration(d); }
        None => { toast.persistent(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_and_durations_follow_settings() {
        assert_eq!(position("top-left"), ToastPosition::TopLeft);
        assert_eq!(position("top-center"), ToastPosition::TopCenter);
        assert_eq!(position("bottom-left"), ToastPosition::BottomLeft);
        assert_eq!(position("bottom-center"), ToastPosition::BottomCenter);
        assert_eq!(position("bottom-right"), ToastPosition::BottomRight);
        assert_eq!(position("top-right"), ToastPosition::TopRight);
        assert_eq!(position("unknown"), ToastPosition::TopRight);
        assert_eq!(duration(0), None);
        assert_eq!(duration(5), Some(Duration::from_secs(5)));
    }
}
