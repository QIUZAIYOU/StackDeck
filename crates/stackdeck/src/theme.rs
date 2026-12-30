//! StackDeck 的 CPUI 主题：沿用机柜深绿 + 冷灰纸面 + 信号绿的配色（数值取自 design/stackdeck/tokens.css）。
use cpui::{Appearance, Color, Theme};

pub fn light() -> Theme {
    let mut t = Theme::light();
    t.background = Color::hex(0xECEFEF);
    t.foreground = Color::hex(0x0F1A17);
    t.surface = Color::hex(0xFFFFFF);
    t.muted = Color::hex(0xF4F6F6);
    t.muted_foreground = Color::hex(0x56655F);
    t.border = Color::hex(0xD6DDDC);
    t.border_strong = Color::hex(0xB7C3C0);
    t.accent = Color::hex(0x0A7554);
    t.accent_hover = Color::hex(0x075C42);
    t.accent_active = Color::hex(0x064A35);
    t.accent_foreground = Color::hex(0xFFFFFF);
    t.secondary = Color::hex(0xE2E7E7);
    t.secondary_foreground = Color::hex(0x0F1A17);
    t.danger = Color::hex(0x9E352B);
    t.danger_hover = Color::hex(0x87302A);
    t.danger_active = Color::hex(0x7A2A22);
    t.danger_foreground = Color::hex(0xFFFFFF);
    t.success = Color::hex(0x0F9B6E);
    t.success_foreground = Color::hex(0xFFFFFF);
    t.warning = Color::hex(0x935D12);
    t.warning_foreground = Color::hex(0xFFFFFF);
    t.ring = Color::hex(0x0F9B6E).alpha(0.14);
    t.selection = Color::hex(0x35E0A4).alpha(0.35);
    t.radius_sm = 6.0;
    t.radius = 8.0;
    t.radius_lg = 12.0;
    t.control_height_sm = 28.0;
    t.control_height = 32.0;
    t.control_height_lg = 40.0;
    t.row_height = 34.0;
    t.font_size = 13.0;
    t.font_size_sm = 12.0;
    t.font_size_heading = 15.0;
    t.font_size_title = 25.0;
    t.spacing = 8.0;
    t
}

pub fn dark() -> Theme {
    let mut t = Theme::dark();
    t.background = Color::hex(0x0B1310);
    t.foreground = Color::hex(0xEAF2EE);
    t.surface = Color::hex(0x111B17);
    t.muted = Color::hex(0x16221D);
    t.muted_foreground = Color::hex(0x94A79D);
    t.border = Color::hex(0x23352D);
    t.border_strong = Color::hex(0x365046);
    t.accent = Color::hex(0x4AD3A2);
    t.accent_hover = Color::hex(0x6BE5BC);
    t.accent_active = Color::hex(0x3AC792);
    t.accent_foreground = Color::hex(0x041B13);
    t.secondary = Color::hex(0x1E2E27);
    t.secondary_foreground = Color::hex(0xEAF2EE);
    t.danger = Color::hex(0xD9604F);
    t.danger_hover = Color::hex(0xE47A6B);
    t.danger_active = Color::hex(0xC75242);
    t.danger_foreground = Color::hex(0x1A0806);
    t.success = Color::hex(0x4BE6B5);
    t.success_foreground = Color::hex(0x041B13);
    t.warning = Color::hex(0xE2AB55);
    t.warning_foreground = Color::hex(0x2A1D05);
    t.ring = Color::hex(0x5FDFB3).alpha(0.22);
    t.selection = Color::hex(0x4AD3A2).alpha(0.35);
    t.radius_sm = 6.0;
    t.radius = 8.0;
    t.radius_lg = 12.0;
    t.control_height_sm = 28.0;
    t.control_height = 32.0;
    t.control_height_lg = 40.0;
    t.row_height = 34.0;
    t.font_size = 13.0;
    t.font_size_sm = 12.0;
    t.font_size_heading = 15.0;
    t.font_size_title = 25.0;
    t.spacing = 8.0;
    t
}

/// 侧栏在浅色和深色下都保持机柜深绿（design tokens: --rail / --rail-2 / --rail-line / --rail-muted）。
pub fn rail() -> Theme {
    let mut t = Theme::dark();
    t.background = Color::hex(0x0D1A16);
    t.surface = Color::hex(0x13251E);
    t.muted = Color::hex(0x13251E);
    t.foreground = Color::hex(0xD9E6DF);
    t.muted_foreground = Color::hex(0x93ADA1);
    t.border = Color::hex(0x1E3229);
    t.border_strong = Color::hex(0x1E3229);
    t.accent = Color::hex(0x35E0A4);
    t.accent_hover = Color::hex(0x4BE6B5);
    t.accent_active = Color::hex(0x2BCB92);
    t.accent_foreground = Color::hex(0x06231A);
    t.ring = Color::hex(0x35E0A4).alpha(0.35);
    t.font_size = 13.0;
    t.font_size_sm = 12.0;
    t.row_height = 34.0;
    t.radius = 8.0;
    t.radius_sm = 6.0;
    t.radius_lg = 12.0;
    t
}

pub fn appearance(theme: &str) -> Appearance {
    match theme {
        "light" => Appearance::Light,
        "dark" => Appearance::Dark,
        _ => Appearance::System,
    }
}
