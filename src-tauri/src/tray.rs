//! 托盘图标：关闭窗口后退到托盘，托盘菜单能打开/退出
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};

/// 建托盘。图标用打进去的 32x32 png。
pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "打开 StackDeck", true, None::<&str>)?;
    let refresh = MenuItem::with_id(app, "refresh", "刷新程序清单", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &refresh, &sep, &quit])?;

    let mut builder = TrayIconBuilder::with_id("stackdeck-tray")
        .tooltip("StackDeck · 栈台")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main(app),
            "refresh" => {
                show_main(app);
                let _ = app.emit("stackdeck:refresh", ());
            }
            "quit" => {
                // 退出：真关掉窗口，不再拦
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.destroy();
                }
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            // 左键单击 = 打开主窗口
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_main(tray.app_handle());
            }
        });

    // 图标：优先用内嵌的 PNG，失败就不带图标（至少菜单还在）
    if let Some(icon) = load_tray_icon(app) {
        builder = builder.icon(icon);
    }
    builder.build(app)?;
    Ok(())
}

fn load_tray_icon(app: &AppHandle) -> Option<tauri::image::Image<'static>> {
    // decorations=false 时 default_window_icon 可能为空，直接读打包进来的 PNG 兜底
    if let Some(img) = app.default_window_icon() {
        return Some(img.clone().to_owned());
    }
    let bytes = include_bytes!("../icons/32x32.png");
    tauri::image::Image::from_bytes(bytes).ok()
}

/// 把主窗口叫出来（从托盘）
pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}
