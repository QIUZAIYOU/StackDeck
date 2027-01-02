pub mod discover;
pub mod inventory;
pub mod install;
pub mod manage;
pub mod sources;
pub mod settings;

use cpui::{Color, Gradient, IconName, Style, Theme, Ui};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone { Neutral, Ok, Warn, Danger, Primary, Github, Msi, Store, Winget, Untraced }

pub fn surface3(t: &Theme) -> Color {
    if t.is_dark() { Color::hex(0x1E2E27) } else { Color::hex(0xE2E7E7) }
}

pub fn row_line(t: &Theme) -> Color {
    if t.is_dark() { Color::hex(0xEAF6F0).alpha(0.06) } else { Color::hex(0x0F1A17).alpha(0.06) }
}

pub fn topbar_bg(t: &Theme) -> Color {
    if t.is_dark() { Color::hex(0x0D1613) } else { Color::hex(0xF6F8F7) }
}

pub fn ink2(t: &Theme) -> Color {
    if t.is_dark() { Color::hex(0xC2D0C9) } else { Color::hex(0x2B3A35) }
}

pub fn muted2(t: &Theme) -> Color {
    if t.is_dark() { Color::hex(0x82968C) } else { Color::hex(0x5F6E68) }
}

pub fn signal_soft(t: &Theme) -> Color {
    if t.is_dark() { Color::hex(0x11382C) } else { Color::hex(0xDFF3EB) }
}

pub fn signal_ink(t: &Theme) -> Color {
    if t.is_dark() { Color::hex(0x5FDFB3) } else { Color::hex(0x0A7554) }
}

pub fn signal_border_soft(t: &Theme) -> Color {
    if t.is_dark() { Color::hex(0x2A6351) } else { Color::hex(0xB9DCCB) }
}

pub fn signal_border(t: &Theme) -> Color {
    if t.is_dark() { Color::hex(0x245845) } else { Color::hex(0xA8D8C3) }
}

pub fn signal_wash_top(t: &Theme) -> Color {
    if t.is_dark() { Color::hex(0x102A21) } else { Color::hex(0xF4FCF8) }
}

pub fn signal_wash(t: &Theme) -> Color {
    if t.is_dark() { Color::hex(0x0E261E) } else { Color::hex(0xF3FBF7) }
}

pub fn tag_colors(t: &Theme, tone: Tone) -> (Color, Color) {
    let dark = t.is_dark();
    match tone {
        Tone::Ok => (signal_soft(t), signal_ink(t)),
        Tone::Warn => if dark { (Color::hex(0x302410), Color::hex(0xF2CB86)) } else { (Color::hex(0xFAF0DB), Color::hex(0x6E480F)) },
        Tone::Danger => if dark { (Color::hex(0x351B19), Color::hex(0xF6AAA1)) } else { (Color::hex(0xF9E9E6), Color::hex(0x7A2A22)) },
        Tone::Primary => (t.accent, t.accent_foreground),
        Tone::Github => if dark { (Color::hex(0x202C34), Color::hex(0xC8D5E0)) } else { (Color::hex(0xE6EBEF), Color::hex(0x2C3B48)) },
        Tone::Msi => if dark { (Color::hex(0x1B2A42), Color::hex(0xACC8F7)) } else { (Color::hex(0xE3EAF6), Color::hex(0x2C4A7C)) },
        Tone::Store => if dark { (Color::hex(0x143138), Color::hex(0x8DD8E2)) } else { (Color::hex(0xE2EFF1), Color::hex(0x175761)) },
        Tone::Winget => if dark { (Color::hex(0x2A213A), Color::hex(0xCCB4EF)) } else { (Color::hex(0xEFE8F5), Color::hex(0x57367E)) },
        Tone::Untraced => if dark { (Color::hex(0x302410), Color::hex(0xF2CB86)) } else { (Color::hex(0xFAF0DB), Color::hex(0x6E480F)) },
        Tone::Neutral => (surface3(t), if dark { Color::hex(0x94A79D) } else { Color::hex(0x56655F) }),
    }
}

pub fn tag(ui: &mut Ui<'_>, text: impl std::fmt::Display, tone: Tone) {
    let (bg, fg) = tag_colors(&ui.theme(), tone);
    ui.container(Style::row().px(7.0).py(2.0).rounded(5.0).bg(bg).layout_priority(1.0))
        .children(|ui| { let _ = ui.text(text).text_size(11.0).font_medium().text_color(fg).truncate(); });
}

pub fn live_dot(ui: &mut Ui<'_>, tone: Tone) {
    let color = match tone { Tone::Warn => Color::hex(0xE8B05A), Tone::Danger => Color::hex(0xE0786A), Tone::Neutral => Color::hex(0x7E958B), _ => Color::hex(0x35E0A4) };
    ui.container(Style::row().w(7.0).h(7.0).rounded(4.0).bg(color));
}

pub fn version_chip(ui: &mut Ui<'_>, text: &str, update: bool) {
    let t = ui.theme();
    let (bg, fg) = if update { tag_colors(&t, Tone::Ok) } else { (surface3(&t), ink2(&t)) };
    ui.container(Style::row().px(7.0).py(1.0).rounded(5.0).bg(bg).layout_priority(1.0))
        .children(|ui| {
            let txt = ui.text(text).text_size(12.0).mono().text_color(fg).tabular_nums(true).truncate();
            if update { txt.font_semibold(); }
        });
}

fn panel_shell(ui: &mut Ui<'_>, f: impl FnOnce(&mut Ui<'_>)) {
    let t = ui.theme();
    let card = Style::column().w_fill().gap(0.0).bg(t.surface).border(1.0, t.border).rounded(12.0);
    ui.container(card).children(f);
}

/// 原设计稿 .panel：panel-head（padding 12 14、底部分隔线）+ 内容区（padding 14 20? 保留 14/10 供表单面板使用）。
pub fn panel(ui: &mut Ui<'_>, title: &str, note: &str, f: impl FnOnce(&mut Ui<'_>)) {
    let t = ui.theme();
    panel_shell(ui, |ui| {
        if !title.is_empty() || !note.is_empty() {
            ui.row().w_fill().gap(12.0).items_center().px(14.0).py(12.0).children(|ui| {
                if !title.is_empty() { ui.text(title).font_semibold().text_size(13.0); }
                ui.spacer();
                if !note.is_empty() { ui.text(note).text_size(12.0).muted(); }
            });
            ui.container(Style::row().w_fill().h(1.0).bg(t.border));
        }
        ui.column().w_fill().gap(8.0).px(14.0).py(10.0).children(f);
    });
}

/// 原设计稿 .panel + .panel-head，内容区无内边距（用于 .soft 列表行）。
pub fn list_panel(ui: &mut Ui<'_>, title: &str, note: &str, f: impl FnOnce(&mut Ui<'_>)) {
    let t = ui.theme();
    panel_shell(ui, |ui| {
        if !title.is_empty() || !note.is_empty() {
            ui.row().w_fill().gap(12.0).items_center().px(14.0).py(12.0).children(|ui| {
                if !title.is_empty() { ui.text(title).font_semibold().text_size(13.0); }
                ui.spacer();
                if !note.is_empty() { ui.text(note).text_size(12.0).muted(); }
            });
            ui.container(Style::row().w_fill().h(1.0).bg(t.border));
        }
        ui.column().w_fill().gap(0.0).children(f);
    });
}

/// 原设计稿 .panel + .list-toolbar（底色 surface-2，padding 10 14，12px muted）：
/// 左侧计数/统计文字，右侧标题/排序提示。
pub fn list_toolbar_panel(ui: &mut Ui<'_>, left: &str, right: &str, f: impl FnOnce(&mut Ui<'_>)) {
    let t = ui.theme();
    panel_shell(ui, |ui| {
        ui.row().w_fill().gap(10.0).items_center().px(14.0).py(10.0).bg(t.muted).children(|ui| {
            if !left.is_empty() { ui.text(left).text_size(12.0).muted(); }
            ui.spacer();
            if !right.is_empty() { ui.text(right).text_size(12.0).text_color(muted2(&t)); }
        });
        ui.container(Style::row().w_fill().h(1.0).bg(t.border));
        ui.column().w_fill().gap(0.0).children(f);
    });
}

/// 原设计稿 .panel.detail：detail-head（padding 16 16 14、分隔线）+ detail-body（padding 14 16 18）。
pub fn detail_panel(
    ui: &mut Ui<'_>, icon: IconName, name: &str, pub_line: &str, tags: &[(&str, Tone)],
    actions: impl FnOnce(&mut Ui<'_>), body: impl FnOnce(&mut Ui<'_>),
) {
    let t = ui.theme();
    let name = wrap_long(name);
    let pub_line = wrap_long(pub_line);
    panel_shell(ui, |ui| {
        ui.container(Style::column().w_fill().px(16.0).pt(16.0).pb(14.0)).children(|ui| {
            ui.row().w_fill().gap(12.0).items_start().children(|ui| {
                ui.container(Style::row().w(46.0).h(46.0).center().rounded(11.0).bg(signal_soft(&t)).border(1.0, signal_border_soft(&t)))
                    .children(|ui| { let _ = ui.icon(icon).size(25.0).text_color(signal_ink(&t)); });
                ui.column().w_fill().gap(0.0).children(|ui| {
                    ui.text(&name).font_semibold().text_size(17.0).w_fill();
                    if !pub_line.is_empty() {
                        ui.container(Style::row().w_fill().pt(3.0)).children(|ui| { ui.text(&pub_line).text_size(12.0).muted().w_fill(); });
                    }
                    if !tags.is_empty() {
                        ui.container(Style::row().pt(10.0)).children(|ui| {
                            ui.row().gap(6.0).items_center().children(|ui| {
                                for (text, tone) in tags { tag(ui, *text, *tone); }
                            });
                        });
                    }
                });
            });
            ui.container(Style::row().w_fill().pt(14.0)).children(|ui| {
                ui.row().w_fill().gap(8.0).items_center().children(actions);
            });
        });
        ui.container(Style::row().w_fill().h(1.0).bg(t.border));
        ui.container(Style::column().w_fill().px(16.0).pt(14.0).pb(18.0).gap(7.0)).children(body);
    });
}

/// 原设计稿 .card：圆角 12、shadow-sm、head（padding 14 16 12）、body（padding 0 16 16）。
pub fn card(ui: &mut Ui<'_>, title: &str, note: &str, f: impl FnOnce(&mut Ui<'_>)) {
    let t = ui.theme();
    let has_head = !title.is_empty() || !note.is_empty();
    let card = Style::column().w_fill().gap(0.0).bg(t.surface).border(1.0, t.border).rounded(12.0)
        .shadow(8.0, 2.0, Color::hex(0x0D1E18).alpha(if t.is_dark() { 0.35 } else { 0.06 }));
    ui.container(card).children(|ui| {
        if has_head {
            ui.row().w_fill().gap(12.0).items_center().px(16.0).pt(14.0).pb(12.0).children(|ui| {
                if !title.is_empty() { ui.text(title).font_semibold().text_size(13.0); }
                ui.spacer();
                if !note.is_empty() { ui.text(note).text_size(12.0).muted(); }
            });
        }
        ui.column().w_fill().gap(8.0).px(16.0).pt(if has_head { 0.0 } else { 16.0 }).pb(16.0).children(f);
    });
}

/// 原设计稿 .kv：标签列 88px，13px，行距 7px。
/// 给长 token 加零宽断点：CPUI 文本只在空格/中文处折行，路径、哈希等长串会撑破容器。
pub fn wrap_long(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    let mut run = 0usize;
    for c in s.chars() {
        out.push(c);
        if matches!(c, '\\' | '/' | '_' | '-' | '.' | ',' | ';') {
            out.push('\u{200B}');
            run = 0;
        } else {
            run += 1;
            if run >= 24 { out.push('\u{200B}'); run = 0; }
        }
    }
    out
}

pub fn kv(ui: &mut Ui<'_>, label: &str, value: &str) {
    let t = ui.theme();
    let v = ink2(&t);
    let shown = wrap_long(value);
    ui.row().w_fill().gap(12.0).items_start().children(|ui| {
        ui.text(label).text_size(13.0).muted().w(88.0);
        ui.text(&shown).text_size(13.0).text_color(v).w_fill().selectable();
    });
}


/// 设计稿 .sd-data-loading：页面标题下方数据区的加载骨架（只替换内容区，侧栏/顶栏/页标题保持可见）。

/// 全部软件 / 无损迁移共用的程序分类：0 应用程序、1 系统组件、2 隐藏组件、3 商店应用、4 最近安装。
pub fn app_category(p: &stackcore::model::Program) -> u8 {
    if matches!(p.provenance, Some(stackcore::model::Provenance::Store)) { 3 }
    else if p.system_component { 1 }
    else if p.uninstall_string.is_empty() { 2 }
    else { 0 }
}

fn install_date_unix(s: &str) -> Option<u64> {
    let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() < 8 { return None; }
    let y: i64 = digits[0..4].parse().ok()?;
    let mo: i64 = digits[4..6].parse().ok()?;
    let d: i64 = digits[6..8].parse().ok()?;
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) { return None; }
    let y2 = y - if mo <= 2 { 1 } else { 0 };
    let era = if y2 >= 0 { y2 } else { y2 - 399 } / 400;
    let yoe = y2 - era * 400;
    let mp = if mo > 2 { mo - 3 } else { mo + 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    if days < 0 { None } else { Some(days as u64 * 86_400) }
}

/// 最近安装：安装日期在最近 30 天内。
pub fn is_recent_install(p: &stackcore::model::Program) -> bool {
    install_date_unix(&p.install_date).map(|t| stackcore::util::now_unix().saturating_sub(t) <= 30 * 86_400).unwrap_or(false)
}

pub fn app_matches_filter(p: &stackcore::model::Program, filter: u8) -> bool {
    if filter == 4 { is_recent_install(p) } else { app_category(p) == filter }
}
pub fn loading_skeleton(ui: &mut Ui<'_>, title: &str, rows: usize) {
    let t = ui.theme();
    let outer = Style::column().w_fill().min_h(260.0).mt(4.0).px(18.0).py(18.0).gap(12.0)
        .bg(t.surface).border(1.0, t.border).rounded(12.0);
    ui.container(outer).children(|ui| {
        ui.row().gap(8.0).items_center().children(|ui| {
            let _ = ui.spinner();
            ui.text(title).text_size(12.0).muted();
        });
        // .sd-skel-stats：4 列、间距 12、每块高 72、圆角 11
        ui.container(Style::grid_cols(4).w_fill().gap(12.0)).children(|ui| {
            for _ in 0..4 { let _ = ui.skeleton().h(72.0).rounded(11.0); }
        });
        // .sd-skel-rows：gap 8、每行高 42、圆角 7
        ui.column().w_fill().gap(8.0).children(|ui| {
            for _ in 0..rows { let _ = ui.skeleton().h(42.0).rounded(7.0); }
        });
    });
}

/// 设计稿 .sd-inline-skeleton：面板/内容列内部的加载骨架（padding 14，行区最小高 180）。
pub fn inline_skeleton(ui: &mut Ui<'_>, rows: usize) {
    ui.column().w_fill().gap(10.0).p(14.0).children(|ui| {
        ui.column().w_fill().gap(8.0).min_h(180.0).children(|ui| {
            for _ in 0..rows { let _ = ui.skeleton().h(42.0).rounded(7.0); }
        });
    });
}
pub fn empty_state(ui: &mut Ui<'_>, title: &str, desc: &str) {
    ui.column().w_fill().p(24.0).gap(4.0).items_center().children(|ui| {
        ui.text(title).font_semibold().text_size(13.0);
        if !desc.is_empty() { ui.text(desc).text_size(12.0).muted(); }
    });
}

/// 原设计稿的 .page-heading：操作区在第一行右侧，说明文字跨整行位于标题下方。
pub fn page_header(ui: &mut Ui<'_>, eyebrow: &str, title: &str, lede: &str, actions: impl FnOnce(&mut Ui<'_>)) {
    ui.column().w_fill().gap(0.0).children(|ui| {
        ui.row().w_fill().gap(20.0).items_start().children(|ui| {
            ui.column().w_fill().gap(0.0).children(|ui| {
                ui.container(Style::row().w_fill().mb(3.0)).children(|ui| {
                    ui.text(eyebrow).text_size(11.0).font_semibold().muted().letter_spacing(1.65);
                });
                ui.text(title).font_semibold().text_size(25.0);
            });
            ui.container(Style::row().pt(4.0)).children(|ui| {
                ui.row().gap(8.0).items_center().children(actions);
            });
        });
        if !lede.is_empty() {
            ui.container(Style::row().w_fill().pt(7.0)).children(|ui| {
                ui.text(lede).text_size(13.0).muted().w_fill();
            });
        }
    });
}

fn stat_icon(label: &str) -> IconName {
    if label.contains("更新") || label.contains("版本") { IconName::Download }
    else if label.contains("残留") || label.contains("卸载") { IconName::Trash }
    else if label.contains("仓库") || label.contains("安装包") { IconName::Archive }
    else if label.contains("驱动") { IconName::Cpu }
    else if label.contains("源") || label.contains("网页") || label.contains("引用") { IconName::Link }
    else if label.contains("追踪") || label.contains("记录") { IconName::Archive }
    else if label.contains("最近") { IconName::Clock }
    else { IconName::Cube }
}

/// 原设计稿 .stats 四张统计卡：4 列、间距 12、圆角 11、数值 25px；is-signal 渐变卡。
pub fn stats_row(ui: &mut Ui<'_>, items: &[(&str, String, String, bool)]) {
    ui.row().w_fill().gap(12.0).items_stretch().pt(4.0).children(|ui| {
        for (label, value, foot, signal) in items {
            let t = ui.theme();
            let (bg, border, value_color) = if *signal {
                (signal_wash(&t), signal_border(&t), signal_ink(&t))
            } else { (t.surface, t.border, t.foreground) };
            let style = Style::column().w_fill().min_w(150.0).px(14.0).pt(12.0).pb(11.0).gap(2.0)
                .bg(bg).border(1.0, border).rounded(11.0)
                .shadow(6.0, 1.0, Color::hex(0x0D1E18).alpha(if t.is_dark() { 0.35 } else { 0.05 }));
            ui.container(style).children(|ui| {
                ui.row().gap(6.0).items_center().children(|ui| { let _ = ui.icon(stat_icon(label)).size(14.0).text_color(t.muted_foreground); ui.text(*label).text_size(12.0).muted(); });
                ui.container(Style::row().mt(3.0)).children(|ui| {
                    ui.text(value).font_semibold().text_size(25.0).tabular_nums(true).text_color(value_color);
                });
                ui.container(Style::row().mt(2.0)).children(|ui| {
                    ui.text(foot).text_size(12.0).muted();
                });
            });
        }
    });
}

/// 原设计稿 .callout：padding 12 13，圆角 10，13px，signal/warn 渐变与配色。
pub fn callout(ui: &mut Ui<'_>, text: &str, signal: bool, warn: bool) {
    let t = ui.theme();
    let dark = t.is_dark();
    let (bg, border, fg, icon_color, icon) = if warn {
        if dark { (Color::hex(0x302410), Color::hex(0x5E4620), Color::hex(0xF2CB86), Color::hex(0xE2AB55), IconName::Warning) }
        else { (Color::hex(0xFAF0DB), Color::hex(0xE8CFA4), Color::hex(0x6E480F), Color::hex(0x935D12), IconName::Warning) }
    } else if signal {
        let bg = if dark { Color::hex(0x0E261E) } else { Color::hex(0xF3FBF7) };
        (bg, signal_border(&t), ink2(&t), signal_ink(&t), IconName::ShieldCheck)
    } else {
        (t.muted, t.border, ink2(&t), t.muted_foreground, IconName::Info)
    };
    let style = Style::row().w_fill().gap(10.0).items_start().px(13.0).py(12.0).bg(bg).border(1.0, border).rounded(10.0);
    ui.container(style).children(|ui| {
        ui.container(Style::row().pt(1.0)).children(|ui| { let _ = ui.icon(icon).size(18.0).text_color(icon_color); });
        ui.text(wrap_long(text)).text_size(13.0).text_color(fg).w_fill();
    });
}

fn chip_colors(t: &Theme, active: bool) -> (Color, Color, Color) {
    if active {
        if t.is_dark() { (Color::hex(0x193D31), Color::hex(0x2E735D), Color::hex(0xECFFF7)) }
        else { (Color::hex(0x102019), Color::hex(0x102019), Color::hex(0xEAF7F1)) }
    } else { (t.surface, t.border, if t.is_dark() { Color::hex(0x94A79D) } else { Color::hex(0x56655F) }) }
}

/// 原设计稿的 .chip 胶囊筛选/页签。
pub fn chip(ui: &mut Ui<'_>, label: &str, active: bool) -> bool {
    let t = ui.theme();
    let (bg, border, fg) = chip_colors(&t, active);
    let hover_bg = if active { bg } else { t.muted };
    let style = Style::row().min_h(30.0).px(11.0).items_center().rounded(999.0).bg(bg).border(1.0, border);
    let (_, resp) = ui.container(style).hover(move |s| s.bg(hover_bg)).children_with_response(|ui| {
        ui.text(label).text_size(12.0).font_medium().text_color(fg);
    });
    resp.clicked()
}

/// 原设计稿的带计数胶囊页签。
pub fn chip_tab(ui: &mut Ui<'_>, label: &str, count: usize, active: bool) -> bool {
    let t = ui.theme();
    let (bg, border, fg) = chip_colors(&t, active);
    let hover_bg = if active { bg } else { t.muted };
    let count_color = if active {
        if t.is_dark() { Color::hex(0x74EAC3) } else { Color::hex(0x35E0A4) }
    } else { muted2(&t) };
    let style = Style::row().min_h(30.0).px(11.0).gap(6.0).items_center().rounded(999.0).bg(bg).border(1.0, border);
    let (_, resp) = ui.container(style).hover(move |s| s.bg(hover_bg)).children_with_response(|ui| {
        ui.text(label).text_size(12.0).font_medium().text_color(fg);
        ui.text(count.to_string()).text_size(11.0).text_color(count_color).tabular_nums(true);
    });
    resp.clicked()
}

fn soft_row_impl(
    ui: &mut Ui<'_>, key: impl std::hash::Hash, icon: IconName, title: &str, tags: &[(&str, Tone)], sub: &str,
    version: &str, version_update: bool, side_tag: Option<(&str, Tone)>, action_label: Option<&str>, active: bool,
) -> (bool, bool) {
    let t = ui.theme();
    let row_bg = if active { if t.is_dark() { Color::hex(0x122C23) } else { Color::hex(0xEFF8F4) } } else { t.surface };
    let hover_bg = if t.is_dark() { Color::hex(0x14211C) } else { Color::hex(0xF8FBFA) };
    let bar = if active { signal_ink(&t) } else { row_bg };
    let (icon_bg, icon_fg, icon_border) = if active {
        (signal_soft(&t), signal_ink(&t), signal_border_soft(&t))
    } else { (surface3(&t), ink2(&t), row_line(&t)) };
    let mut action = false;
    let clicked = ui.key(key, |ui| {
        let outer = Style::row().w_fill().gap(0.0).items_stretch().bg(row_bg);
        let (_, resp) = ui.container(outer).hover(move |s| s.bg(if active { row_bg } else { hover_bg })).children_with_response(|ui| {
            // 左侧 2px 信号条（设计稿 .soft.is-active::before，贯穿整行）
            ui.container(Style::row().w(2.0).self_stretch().bg(bar));
            ui.row().w_fill().gap(11.0).items_center().pl(12.0).pr(14.0).py(9.0).children(|ui| {
                ui.container(Style::row().w(32.0).h(32.0).center().rounded(8.0).bg(icon_bg).border(1.0, icon_border))
                    .children(|ui| { let _ = ui.icon(icon).size(18.0).text_color(icon_fg); });
                ui.column().w_fill().gap(0.0).children(|ui| {
                    ui.row().w_fill().gap(7.0).items_center().children(|ui| {
                        // 长文件名单行省略并吃满剩余宽度，标签保持单行完整，不把右侧按钮挤出卡片。
                        let _ = ui.text(title).font_semibold().text_size(13.0).truncate().w_fill().layout_priority(-1.0);
                        for (text, tone) in tags { tag(ui, *text, *tone); }
                    });
                    if !sub.is_empty() {
                        ui.container(Style::row().w_fill().pt(2.0)).children(|ui| {
                            let _ = ui.text(sub).text_size(12.0).muted().truncate().w_fill();
                        });
                    }
                });
                if action_label.is_none() {
                    ui.container(Style::column().gap(4.0).items_end().layout_priority(1.0)).children(|ui| {
                        if !version.is_empty() { version_chip(ui, version, version_update); }
                        if let Some((text, tone)) = side_tag { tag(ui, text, tone); }
                    });
                } else {
                    ui.container(Style::row().gap(8.0).items_center().layout_priority(1.0)).children(|ui| {
                        if !version.is_empty() { version_chip(ui, version, version_update); }
                        if let Some((text, tone)) = side_tag { tag(ui, text, tone); }
                        if let Some(label) = action_label {
                            if ui.button(label).small().primary().clicked() { action = true; }
                        }
                    });
                }
                let _ = ui.icon(IconName::ChevronRight).size(14.0).text_color(t.border_strong);
            });
        });
        resp.clicked()
    });
    // 行底分隔线（设计稿 .soft border-bottom: row-line）
    ui.container(Style::row().w_fill().h(1.0).bg(row_line(&t)));
    (clicked, action)
}

pub fn soft_row(
    ui: &mut Ui<'_>, key: impl std::hash::Hash, icon: IconName, title: &str, tags: &[(&str, Tone)], sub: &str,
    version: &str, version_update: bool, side_tag: Option<(&str, Tone)>, active: bool,
) -> bool {
    soft_row_impl(ui, key, icon, title, tags, sub, version, version_update, side_tag, None, active).0
}

pub fn soft_row_action(
    ui: &mut Ui<'_>, key: impl std::hash::Hash, icon: IconName, title: &str, tags: &[(&str, Tone)], sub: &str,
    version: &str, version_update: bool, side_tag: Option<(&str, Tone)>, action_label: Option<&str>, active: bool,
) -> (bool, bool) {
    soft_row_impl(ui, key, icon, title, tags, sub, version, version_update, side_tag, action_label, active)
}

/// 原设计稿的 .steps 步骤条：21px 圆形序号，30px 连接线，圆点与文字配色区分 done/current。
pub fn steps(ui: &mut Ui<'_>, labels: &[&str], current: usize) {
    let t = ui.theme();
    let dark = t.is_dark();
    let deep = if dark { Color::hex(0x117A5D) } else { Color::hex(0x0A7554) };
    let sig = if dark { Color::hex(0x1CA17B) } else { Color::hex(0x0F9B6E) };
    let sig_ink = signal_ink(&t);
    let line_done = if dark { Color::hex(0x1CA17B) } else { Color::hex(0x0F9B6E) };
    ui.row().w_fill().gap(0.0).items_center().children(|ui| {
        for (i, label) in labels.iter().enumerate() {
            let done = i < current;
            let cur = i == current;
            let (bg, fg, border, txt_color) = if done {
                (deep, Color::hex(0xFFFFFF), deep, ink2(&t))
            } else if cur {
                (t.surface, sig_ink, sig, t.foreground)
            } else { (t.surface, t.muted_foreground, t.border_strong, t.muted_foreground) };
            ui.row().gap(8.0).items_center().children(|ui| {
                ui.container(Style::row().w(21.0).h(21.0).center().rounded(11.0).bg(bg).border(1.0, border))
                    .children(|ui| {
                        let txt = ui.text((i + 1).to_string()).text_size(11.0).mono().text_color(fg);
                        if cur { txt.font_semibold(); }
                    });
                let txt = ui.text(*label).text_size(12.0).text_color(txt_color);
                if cur { txt.font_semibold(); }
            });
            if i + 1 < labels.len() {
                ui.container(Style::row().w(30.0).h(1.0).mx(9.0).bg(if done { line_done } else { t.border_strong }));
            }
        }
    });
}

pub fn search_box<'a>(ui: &'a mut Ui<'_>, query: &'a mut String, placeholder: &str) -> bool {
    ui.text_input(query).placeholder(placeholder).icon(IconName::Search).clearable().changed()
}

pub fn format_time(ts: u64) -> String {
    if ts == 0 { return "—".into(); }
    let days = (ts / 86_400) as i64;
    let secs = ts % 86_400;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", y, m, d, secs / 3600, (secs % 3600) / 60)
}
