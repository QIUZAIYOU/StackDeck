use cpui::{Color, IconName, Style, Ui};
use stackcore::store::Settings;

use crate::{AppState, Msg};
use super::{Tone, page_header, tag, kv, live_dot};

const RELEASES_URL: &str = "https://github.com/QIUZAIYOU/StackDeck/releases/latest";

pub struct SettingsState {
    pub draft: Settings,
    pub synced: bool,
    pub busy: bool,
    pub token: String,
    pub section: usize,
    pub scroll_to: Option<usize>,
    pub query: String,
    pub data_dir_input: String,
    pub repo_dir_input: String,
    pub dirs_ready: bool,
    /// 从其他页面跳到某个设置分组时，先等布局稳定一帧再滚动。
    pub jump_delay: u8,
    /// 点击分组程序滚动后锁定的偏移；用户真正滚动后解除，重新按视口同步高亮。
    pub follow_offset: Option<f32>,
    pub repair_copy: String,
    pub login_status: String,
    pub login_status_loaded: bool,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self { draft: Settings::default(), synced: false, busy: false, token: String::new(), section: 0, scroll_to: None, query: String::new(), data_dir_input: String::new(), repo_dir_input: String::new(), dirs_ready: false, jump_delay: 0, follow_offset: None, repair_copy: String::new(), login_status: String::new(), login_status_loaded: false }
    }
}

impl SettingsState {
    /// 同步主流程维护、设置页不编辑的字段；界面正在编辑的 draft 字段保持原样。
    pub fn sync(&mut self, s: &Settings) {
        if !self.synced {
            self.draft = s.clone();
            if self.draft.unsigned_policy.trim().is_empty() { self.draft.unsigned_policy = "block".into(); }
            self.synced = true;
            return;
        }
        self.draft.github_token_set = s.github_token_set;
        self.draft.repo_dir = s.repo_dir.clone();
        self.draft.notify_last_signature = s.notify_last_signature.clone();
        self.draft.winget_autobind_done = s.winget_autobind_done;
        self.draft.chocolatey_autobind_done = s.chocolatey_autobind_done;
        self.draft.scoop_autobind_done = s.scoop_autobind_done;
        self.draft.update.last_checked_at_ms = s.update.last_checked_at_ms;
    }

    /// draft 与本机已保存设置是否有差异（用于自动保存防抖）。
    pub fn dirty(&self, saved: &Settings) -> bool {
        serde_json::to_value(&self.draft).ok() != serde_json::to_value(saved).ok()
    }
}

/// 把设置页可编辑字段写入目标设置；令牌标记、提醒签名、检查时间、自动绑定标记等内部字段保留目标已有值。
pub fn apply_editable(draft: &Settings, target: &mut Settings) {
    target.autostart_tray = draft.autostart_tray;
    target.check_interval_hours = draft.check_interval_hours;
    target.language = draft.language.clone();
    target.theme = draft.theme.clone();
    target.scan_residual_after_uninstall = draft.scan_residual_after_uninstall;
    target.quarantine_days = draft.quarantine_days;
    target.keep_user_data = draft.keep_user_data;
    target.restore_point_before_reg = draft.restore_point_before_reg;
    target.auto_discover = draft.auto_discover;
    target.prerelease_policy = draft.prerelease_policy.clone();
    target.capture_default_on = draft.capture_default_on;
    target.start_with_windows = draft.start_with_windows;
    target.verify_signature = draft.verify_signature;
    target.unsigned_policy = if draft.unsigned_policy.trim().is_empty() { "block".into() } else { draft.unsigned_policy.clone() };
    target.proxy_url = draft.proxy_url.clone();
    target.mirror_url = draft.mirror_url.clone();
    target.repo_keep = draft.repo_keep;
    target.repo_max_mb = draft.repo_max_mb;
    target.desktop_notify = draft.desktop_notify;
    target.notify_position = draft.notify_position.clone();
    target.notify_duration_secs = draft.notify_duration_secs;
    target.winget_allow_prerelease = draft.winget_allow_prerelease;
    target.update.auto_check = draft.update.auto_check;
    target.update.auto_download = draft.update.auto_download;
    target.update.interval_hours = draft.update.interval_hours;
}

const GROUPS: &[(&str, &str)] = &[
    ("常规", "关闭窗口时 · 退回托盘"),
    ("外观", "主题 · 浅色 / 深色"),
    ("卸载与残留", "残留扫描 · 还原点 · 隔离区"),
    ("更新源与核对", "检查间隔 · 预发布 · GitHub 令牌"),
    ("安装包仓库", "保留版本 · 容量上限"),
    ("权限与安全", "数字签名 · 管理员权限"),
    ("网络", "HTTP 代理 · 下载镜像"),
    ("桌面通知", "系统通知 · 提醒位置与时长"),
    ("更新", "StackDeck 自动更新"),
    ("关于", "版本 · 数据目录 · 程序数量"),
    ("诊断日志", "日志位置 · 清理日志"),
    ("启动与托盘", "开机自启 · 登录计划任务"),
];

thread_local! {
    static SETTING_ROW_SEQ: std::cell::Cell<usize> = std::cell::Cell::new(0);
}

fn setting_row(ui: &mut Ui<'_>, name: &str, desc: &str, f: impl FnOnce(&mut Ui<'_>)) {
    setting_row_ctl(ui, name, desc, 260.0, f);
}

fn setting_row_ctl(ui: &mut Ui<'_>, name: &str, desc: &str, ctl_w: f32, f: impl FnOnce(&mut Ui<'_>)) {
    let t = ui.theme();
    let first = SETTING_ROW_SEQ.with(|c| { let v = c.get(); c.set(v + 1); v == 0 });
    // 设计稿 .setting-row：第一行无上边线，其余行以 row-line 分隔
    if !first { ui.container(Style::row().w_fill().h(1.0).bg(super::row_line(&t))); }
    ui.row().w_fill().gap(14.0).items_center().px(16.0).py(12.0).children(|ui| {
        ui.column().w_fill().gap(0.0).children(|ui| {
            let _ = ui.text(name).font_medium().text_size(13.0).w_fill();
            if !desc.is_empty() {
                ui.container(Style::row().w_fill().pt(2.0)).children(|ui| {
                    ui.text(super::wrap_long(desc)).text_size(12.0).muted().w_fill();
                });
            }
        });
        ui.row().w(ctl_w).gap(6.0).items_center().justify_end().children(f);
    });
}

/// 原设计稿 .switch：38×24 胶囊开关，18px 滑块，开启时信号色。
fn switch(ui: &mut Ui<'_>, value: &mut bool) -> bool {
    let t = ui.theme();
    let on = *value;
    let track = if on { if t.is_dark() { Color::hex(0x1CA17B) } else { Color::hex(0x0F9B6E) } } else { t.border_strong };
    let thumb = if t.is_dark() { Color::hex(0xF4FBF8) } else { Color::hex(0xFFFFFF) };
    let style = Style::row().w(38.0).h(24.0).rounded(12.0).bg(track).items_center()
        .pl(if on { 18.0 } else { 2.0 }).pr(if on { 2.0 } else { 18.0 });
    let (_, resp) = ui.container(style).children_with_response(|ui| {
        ui.container(Style::row().w(18.0).h(18.0).rounded(9.0).bg(thumb));
    });
    if resp.clicked() { *value = !*value; true } else { false }
}
/// 原设计稿 .settings-card：h3 padding 14 16 10，内容行全宽（每行自带 16 左右内边距）。
fn anchor_card(ui: &mut Ui<'_>, _target: Option<usize>, idx: usize, positions: &mut Vec<(usize, f32)>, visible: bool, title: &str, note: &str, f: impl FnOnce(&mut Ui<'_>)) {
    if !visible { return; }
    let t = ui.theme();
    SETTING_ROW_SEQ.with(|c| c.set(0));
    let card = Style::column().w_fill().gap(0.0).bg(t.surface).border(1.0, t.border).rounded(12.0)
        .shadow(8.0, 2.0, Color::hex(0x0D1E18).alpha(if t.is_dark() { 0.35 } else { 0.06 }));
    let (_, resp) = ui.container(card).children_with_response(|ui| {
        ui.row().w_fill().gap(12.0).items_center().px(16.0).pt(14.0).pb(10.0).children(|ui| {
            ui.text(title).font_semibold().text_size(13.0);
            ui.spacer();
            if !note.is_empty() { ui.text(note).text_size(12.0).muted(); }
        });
        ui.column().w_fill().gap(0.0).children(f);
    });
    positions.push((idx, resp.rect().y));
}

const GROUP_ICONS: [IconName; 12] = [
    IconName::Gear, IconName::Palette, IconName::Trash, IconName::Globe, IconName::Database, IconName::Shield,
    IconName::Link, IconName::Bell, IconName::Refresh, IconName::Info, IconName::Terminal, IconName::Power,
];

const CARD_KEYS: [&str; 14] = [
    "常规 关闭窗口 托盘 界面语言",
    "外观 主题 浅色 深色",
    "卸载与残留 残留扫描 还原点 隔离区 迁移 用户数据 捕获安装",
    "更新源与核对 自动核对 预发布 winget 自动发现",
    "GitHub 令牌 github token dpapi 凭据",
    "安装包仓库 保留版本 容量 仓库位置",
    "权限与安全 数字签名 未签名 管理员",
    "网络 http 代理 下载镜像",
    "桌面通知 通知 提醒位置 时长",
    "更新 自动检查 stackdeck 检查更新 新版本 下载并安装 发布说明 自动下载",
    "StackDeck 更新 新版本 下载并安装 发布说明",
    "关于 版本 数据目录 程序数量 许可",
    "诊断日志 日志目录 日志文件 打开日志 清空日志",
    "启动与托盘 开机自启 计划任务 托盘 启动 修复安装信息 修复安装 快捷方式 图标 卸载登记 登录启动项",
];

fn group_cards(i: usize) -> &'static [usize] {
    match i { 0 => &[0], 1 => &[1], 2 => &[2], 3 => &[3, 4], 4 => &[5], 5 => &[6], 6 => &[7], 7 => &[8], 8 => &[9], 9 => &[11], 10 => &[12], _ => &[13] }
}

const CARD_ANCHORS: [usize; 12] = [0, 1, 2, 3, 5, 6, 7, 8, 9, 11, 12, 13];


pub fn ui(app: &mut AppState, ui: &mut Ui<'_>) {
    page_header(ui, "首选项", "设置",
        "更新检查、卸载后残留扫描、数据与安装包目录、GitHub 连接和界面外观都在这里调整，改动即时生效。",
        |ui| {
            ui.container(Style::row().px(12.0).py(5.0).gap(6.0).items_center().rounded(999.0).bg(ui.theme().muted).border(1.0, ui.theme().border))
                .children(|ui| {
                    live_dot(ui, Tone::Ok);
                    ui.text("改动即时生效").text_sm();
                });
        });
    if !app.settings_page.dirs_ready {
        app.settings_page.data_dir_input = stackcore::paths::data_dir().to_string_lossy().to_string();
        app.settings_page.repo_dir_input = stackcore::paths::repo_dir().to_string_lossy().to_string();
        app.settings_page.dirs_ready = true;
    }
    if !app.settings_page.login_status_loaded {
        app.settings_page.login_status_loaded = true;
        crate::spawn_job(ui, &app.tx, || Msg::AutostartStatus(crate::autostart::status_text()));
    }
    let q = app.settings_page.query.trim().to_lowercase();
    let card_vis: [bool; 14] = std::array::from_fn(|i| q.is_empty() || CARD_KEYS[i].to_lowercase().contains(&q));
    let group_vis: [bool; 12] = std::array::from_fn(|i| group_cards(i).iter().any(|&c| card_vis[c]));
    // 工具栏：搜索框（flex，max 420）
    ui.row().w_fill().gap(10.0).items_center().pt(16.0).children(|ui| {
        ui.container(Style::row().w_fill().min_w(220.0).max_w(420.0)).children(|ui| {
            let search = ui.text_input(&mut app.settings_page.query).w_fill().placeholder("搜索设置项（名称、说明或分组）").icon(IconName::Search).clearable().response();
            if app.focus_search {
                app.focus_search = false;
                ui.focus(&search);
            }
            if app.settings_page.query.is_empty() && !search.focused() {
                crate::search_kbd(ui);
            }
        });
        ui.spacer();
    });
    // 原设计稿 .settings-layout：196px + 1fr，gap 24，margin-top 20
    ui.row().w_fill().h_fill().gap(24.0).items_start().pt(20.0).children(|ui| {
        ui.column().w(196.0).h_fill().gap(2.0).children(|ui| {
            ui.container(Style::row().w_fill().pl(10.0).pb(6.0)).children(|ui| {
                let group_color = super::muted2(&ui.theme());
                ui.text("分组").text_size(11.0).font_semibold().text_color(group_color).letter_spacing(1.32);
            });
            for (i, (name, _desc)) in GROUPS.iter().enumerate() {
                if !group_vis[i] { continue; }
                let on = app.settings_page.section == i;
                let t = ui.theme();
                let (bg, fg, border) = if on {
                    (t.surface, t.foreground, t.border)
                } else { (Color::hex(0xFFFFFF).alpha(0.0), super::ink2(&t), Color::hex(0xFFFFFF).alpha(0.0)) };
                let mut style = Style::row().w_fill().min_h(32.0).px(10.0).gap(9.0).rounded(8.0).bg(bg).border(1.0, border).items_center();
                if on { style = style.shadow(4.0, 1.0, Color::hex(0x0D1E18).alpha(0.08)); }
                let hover_bg = if on { bg } else { t.surface };
                let (_, resp) = ui.container(style).hover(move |s| s.bg(hover_bg)).children_with_response(|ui| {
                    let _ = ui.icon(GROUP_ICONS[i]).size(16.0).text_color(if on { super::signal_ink(&t) } else { t.muted_foreground });
                    let txt = ui.text(*name).text_size(13.0).text_color(fg);
                    if on { txt.font_semibold(); }
                });
                if resp.clicked() {
                    app.settings_page.section = i;
                    app.settings_page.scroll_to = Some(group_cards(i).iter().copied().find(|&c| card_vis[c]).unwrap_or(CARD_ANCHORS[i]));
                    app.settings_page.follow_offset = None;
                }
            }
        });
        // 右侧设置卡片列：独立滚动，左侧分组固定（设计稿 .side-nav sticky）
        ui.column().w_fill().h_fill().children(|ui| {
            let jump_delay = app.settings_page.jump_delay;
            let target = if jump_delay > 0 { None } else { app.settings_page.scroll_to };
            let mut positions: Vec<(usize, f32)> = Vec::new();
            let (_, area) = ui.scroll().w_fill().h_fill().children_with_response(|ui| {
            ui.column().w_fill().gap(14.0).pr(12.0).pb(26.0).children(|ui| {

                    anchor_card(ui, target, 0, &mut positions, card_vis[0], "常规", "", |ui| {
                        setting_row(ui, "关闭窗口时", "正在升级或卸载时不会退出，会等操作结束。", |ui| {
                            let opts = [(true, "退回托盘"), (false, "直接退出")];
                            ui.select(&mut app.settings_page.draft.autostart_tray, &opts).w(160.0);
                        });
                        setting_row(ui, "界面语言", "简体中文或 English。切换后立即应用；英文界面会翻译页面正文、按钮、标签和前端提示，系统命令原始输出保持原文。", |ui| {
                            let opts = [("zh-CN".to_string(), "简体中文"), ("en-US".to_string(), "English")];
                            let before = app.settings_page.draft.language.clone();
                            ui.select(&mut app.settings_page.draft.language, &opts).w(160.0);
                            if app.settings_page.draft.language != before {
                                let msg = if app.settings_page.draft.language == "en-US" {
                                    "界面语言已切换为 English；当前界面文案仍以简体中文显示，语言选择会自动保存"
                                } else {
                                    "界面语言已切换为简体中文，设置会自动保存"
                                };
                                app.notify(msg, false);
                            }
                        });
                    });
                    anchor_card(ui, target, 1, &mut positions, card_vis[1], "外观", "", |ui| {
                        setting_row(ui, "主题", "深色界面适合夜间和长时间使用；跟随系统会沿用 Windows 的浅色或深色设置。", |ui| {
                            let opts = [("system".to_string(), "跟随系统"), ("light".to_string(), "浅色"), ("dark".to_string(), "深色")];
                            let before = app.settings_page.draft.theme.clone();
                            ui.select(&mut app.settings_page.draft.theme, &opts).w(180.0);
                            if app.settings_page.draft.theme != before { ui.set_appearance(crate::theme::appearance(&app.settings_page.draft.theme)); }
                        });
                    });
                    anchor_card(ui, target, 2, &mut positions, card_vis[2], "卸载与残留", "", |ui| {
                        setting_row(ui, "卸载后自动扫描残留", "关闭后，卸载结束只记录结果，不自动展开残留清单；仍可稍后手动扫描。", |ui| {
                            switch(ui, &mut app.settings_page.draft.scan_residual_after_uninstall);
                        });
                        setting_row(ui, "卸载前创建系统还原点", "官方卸载程序会改注册表；开启时先调用 Windows 还原点，失败原因会写入历史。", |ui| {
                            switch(ui, &mut app.settings_page.draft.restore_point_before_reg);
                        });
                        setting_row(ui, "隔离区保留天数", "超过天数的残留隔离目录会在下次启动时删除，用于恢复的原始文件也随之清除。", |ui| {
                            let opts = [(1u32, "1 天"), (3, "3 天"), (7, "7 天"), (14, "14 天"), (30, "30 天"), (90, "90 天")];
                            ui.select(&mut app.settings_page.draft.quarantine_days, &opts).w(120.0);
                        });
                        setting_row(ui, "迁移时保留用户数据", "迁移程序时用户数据原地保留，仅改写文本配置里的旧路径引用。", |ui| {
                            switch(ui, &mut app.settings_page.draft.keep_user_data);
                        });
                        setting_row(ui, "捕获安装默认开启", "安装仓库里的安装包时默认记录安装前后快照。", |ui| {
                            switch(ui, &mut app.settings_page.draft.capture_default_on);
                        });
                    });
                    anchor_card(ui, target, 3, &mut positions, card_vis[3], "更新源与核对", "", |ui| {
                        setting_row(ui, "更新源核对间隔", "保存到本机设置，作为更新源周期核对的间隔；手动核对不受间隔限制。", |ui| {
                            let opts = [(1u32, "每 1 小时"), (6, "每 6 小时"), (12, "每 12 小时"), (24, "每 24 小时"), (168, "每 7 天")];
                            ui.select(&mut app.settings_page.draft.check_interval_hours, &opts).w(140.0);
                        });
                        setting_row(ui, "预发布版本", "仅稳定版时只采用正式发布；采用最新预发布时按仓库最新发布选取，包括预发布。", |ui| {
                            let opts = [("show".to_string(), "仅稳定版"), ("allow".to_string(), "采用最新预发布")];
                            ui.select(&mut app.settings_page.draft.prerelease_policy, &opts).w(180.0);
                        });
                        setting_row(ui, "允许 Winget 灰度 / 预发布版本", "Winget 给出的最新版高于更新日志里的稳定版时（通常是灰度或预发布），默认以稳定版为准。", |ui| {
                            switch(ui, &mut app.settings_page.draft.winget_allow_prerelease);
                        });
                        setting_row(ui, "启动时自动发现更新源", "根据内置官方仓库映射自动登记高置信更新源。", |ui| {
                            switch(ui, &mut app.settings_page.draft.auto_discover);
                        });
                    });
                    anchor_card(ui, target, 4, &mut positions, card_vis[4], "GitHub 令牌", "", |ui| {
                        ui.column().w_fill().px(16.0).pt(2.0).pb(16.0).gap(8.0).children(|ui| {
                        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                            if app.settings_page.draft.github_token_set || app.db.settings.github_token_set { tag(ui, "已保存令牌", Tone::Ok); }
                            else { tag(ui, "未保存令牌（匿名额度 60 次/小时）", Tone::Neutral); }
                            ui.spacer();
                            if ui.button("打开 GitHub 令牌页面").small().link().icon(IconName::ExternalLink).clicked() {
                                stackcore::util::open_url("https://github.com/settings/tokens");
                            }
                        });
                        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                            ui.text_input(&mut app.settings_page.token).w_fill().placeholder("粘贴 Personal Access Token（ghp_ 或 github_pat_ 开头）").password().icon(IconName::Key);
                            if ui.button("保存令牌").primary().disabled(app.settings_page.busy || app.settings_page.token.trim().is_empty()).clicked() {
                                let token = app.settings_page.token.trim().to_string();
                                app.settings_page.busy = true;
                                crate::spawn_job(ui, &app.tx, move || match stackcore::features::save_github_token(&token) {
                                    Ok(()) => Msg::Done(Ok("GitHub 令牌已用 DPAPI 加密保存".into())), Err(e) => Msg::Done(Err(e)),
                                });
                            }
                            if ui.button("清除令牌").outline().danger().disabled(app.settings_page.busy || !app.db.settings.github_token_set).clicked() {
                                app.settings_page.busy = true;
                                crate::spawn_job(ui, &app.tx, || match stackcore::features::clear_github_token() {
                                    Ok(_) => Msg::Done(Ok("已清除保存的 GitHub 令牌".into())), Err(e) => Msg::Done(Err(e)),
                                });
                            }
                        });
                        });
                    });
                    anchor_card(ui, target, 5, &mut positions, card_vis[5], "安装包仓库", "", |ui| {
                        setting_row_ctl(ui, "数据目录", "追踪记录、快照、日志都放这里。默认在安装目录下的 data；改到别处时会把现有数据一起搬过去。", 420.0, |ui| {
                            ui.text_input(&mut app.settings_page.data_dir_input).w(210.0).placeholder("例如 D:\\StackDeck\\data");
                            if ui.button("保存并迁移").outline().small().disabled(app.settings_page.busy).clicked() {
                                let to = app.settings_page.data_dir_input.trim().to_string();
                                app.settings_page.busy = true;
                                crate::spawn_job(ui, &app.tx, move || {
                                    let rep = stackcore::paths::move_data_dir(&to);
                                    if rep.ok { Msg::Done(Ok(format!("数据目录已迁移到 {}", rep.to))) } else { Msg::Done(Err(format!("迁移数据目录失败：{}", rep.error.unwrap_or_default()))) }
                                });
                            }
                            if ui.button("恢复默认").outline().small().disabled(app.settings_page.busy).clicked() {
                                app.settings_page.busy = true;
                                crate::spawn_job(ui, &app.tx, || {
                                    let rep = stackcore::paths::reset_data_dir();
                                    if rep.ok { Msg::Done(Ok(format!("数据目录已恢复默认：{}", rep.to))) } else { Msg::Done(Err(format!("恢复默认数据目录失败：{}", rep.error.unwrap_or_default()))) }
                                });
                            }
                        });
                        setting_row_ctl(ui, "安装包仓库位置", "默认位置（数据目录下的 repo） · 安装包仓库可单独迁移到其它盘。", 340.0, |ui| {
                            ui.text_input(&mut app.settings_page.repo_dir_input).w(210.0).placeholder("仓库目录");
                            if ui.button("迁移").outline().small().disabled(app.settings_page.busy).clicked() {
                                let to = app.settings_page.repo_dir_input.trim().to_string();
                                app.settings_page.busy = true;
                                crate::spawn_job(ui, &app.tx, move || {
                                    let rep = stackcore::paths::move_repo_dir(&to);
                                    if rep.ok { Msg::Done(Ok(format!("安装包仓库已迁移到 {}", rep.to))) } else { Msg::Done(Err(format!("迁移仓库失败：{}", rep.error.unwrap_or_default()))) }
                                });
                            }
                            if ui.button("默认").outline().small().disabled(app.settings_page.busy).clicked() {
                                app.settings_page.busy = true;
                                crate::spawn_job(ui, &app.tx, || {
                                    let rep = stackcore::paths::reset_repo_dir();
                                    if rep.ok { Msg::Done(Ok(format!("安装包仓库已恢复默认：{}", rep.to))) } else { Msg::Done(Err(format!("恢复默认仓库失败：{}", rep.error.unwrap_or_default()))) }
                                });
                            }
                        });
                        setting_row(ui, "每个程序保留几个版本", "下载更新后自动清理超出数量的旧安装包；正在安装的当前版本和更新源指向的待安装包会保留。", |ui| {
                            let opts = [(1u32, "只留当前版本"), (2, "最近 2 个"), (3, "最近 3 个"), (5, "最近 5 个")];
                            ui.select(&mut app.settings_page.draft.repo_keep, &opts).w(150.0);
                        });
                        setting_row(ui, "仓库上限", "下载更新后若仓库总大小超过上限，从最旧的安装包开始移出，直到不超限；至少保留最新一个文件。", |ui| {
                            let opts = [(512u64, "512 MB"), (1024, "1 GB"), (2048, "2 GB"), (4096, "4 GB"), (8192, "8 GB")];
                            ui.select(&mut app.settings_page.draft.repo_max_mb, &opts).w(130.0);
                        });
                    });
                    anchor_card(ui, target, 6, &mut positions, card_vis[6], "权限与安全", "", |ui| {
                        setting_row(ui, "校验下载签名", "开启时，下载的更新资产会重新计算 Authenticode 并记录 SHA-256；关闭后跳过签名校验，按无签名策略处理。", |ui| {
                            switch(ui, &mut app.settings_page.draft.verify_signature);
                        });
                        setting_row(ui, "无签名安装包", "拦截：签名未通过就不能升级；确认：下载后每次升级都要再次确认；允许：按策略直接进入升级队列。", |ui| {
                            let opts = [("block".to_string(), "拦截"), ("confirm".to_string(), "升级前确认"), ("allow".to_string(), "允许")];
                            ui.select(&mut app.settings_page.draft.unsigned_policy, &opts).w(170.0);
                        });
                        setting_row(ui, "管理员权限", "当前进程是否具有管理员权限；部分安装、驱动与卸载操作需要。", |ui| {
                            if stackcore::elevation::is_elevated() {
                                tag(ui, "已是管理员", Tone::Ok);
                            } else if ui.button("以管理员身份重启").outline().icon(IconName::Shield).clicked() {
                                if let Ok(exe) = std::env::current_exe() {
                                    if stackcore::util::run_as_admin(&exe.to_string_lossy()) { ui.quit(); }
                                    else { app.notify("未能请求管理员权限", true); }
                                }
                            }
                        });
                    });
                    anchor_card(ui, target, 7, &mut positions, card_vis[7], "网络", "", |ui| {
                        setting_row(ui, "下载代理", "更新源 API 与资产下载使用的代理，例如 http://127.0.0.1:7890 或 socks5://127.0.0.1:1080；留空直连或使用系统环境。", |ui| {
                            ui.text_input(&mut app.settings_page.draft.proxy_url).w(260.0).placeholder("http://127.0.0.1:7890");
                        });
                        setting_row(ui, "GitHub 镜像", "直连失败后自动依次尝试内置镜像（ghproxy.chenshaowen.com、gh.monlor.com、ghproxy.io、gh-proxy.com 等）；这里填写的镜像前缀会排在内置镜像之前，例如 https://ghproxy.chenshaowen.com/。镜像只用于下载，不会收到 GitHub 令牌。", |ui| {
                            ui.text_input(&mut app.settings_page.draft.mirror_url).w(260.0).placeholder("https://ghproxy.chenshaowen.com/");
                        });
                    });
                    anchor_card(ui, target, 8, &mut positions, card_vis[8], "桌面通知", "", |ui| {
                        setting_row(ui, "桌面更新提醒", "后台或手动核对发现新版本时，在桌面弹出提醒；同一批更新只提醒一次，出现新版本后会再次提醒。", |ui| {
                            switch(ui, &mut app.settings_page.draft.desktop_notify);
                        });
                        setting_row(ui, "提醒出现位置", "选择提醒在桌面主屏幕上的停靠位置；设置后立即生效，可用下方「发送测试提醒」预览。", |ui| {
                            let opts = [("top-right".to_string(), "右上角"), ("top-left".to_string(), "左上角"), ("bottom-right".to_string(), "右下角"), ("bottom-left".to_string(), "左下角"), ("top-center".to_string(), "顶部居中"), ("bottom-center".to_string(), "底部居中")];
                            ui.select(&mut app.settings_page.draft.notify_position, &opts).w(150.0);
                        });
                        setting_row(ui, "提醒停留时间", "没有操作时提醒自动收起的时间；选择「不自动消失」时需手动关闭，鼠标悬停会暂停计时。", |ui| {
                            let opts = [(0u64, "不自动消失"), (5, "5 秒"), (10, "10 秒"), (15, "15 秒"), (30, "30 秒"), (60, "60 秒")];
                            ui.select(&mut app.settings_page.draft.notify_duration_secs, &opts).w(140.0);
                        });
                        setting_row(ui, "预览提醒", "立即弹出一条提醒，用来确认当前位置、样式和停留时间是否符合预期。", |ui| {
                            if ui.button("发送测试提醒").outline().small().clicked() {
                                app.pending_notify = Some(("StackDeck 更新提醒".into(), "有新版本时，会在这里提醒你。".into()));
                            }
                        });
                    });
                    let checking = app.self_update.checking;
                    let last_checked = app.db.settings.update.last_checked_at_ms;
                    let status_line = if checking { "正在检查 StackDeck 更新…".to_string() }
                        else if !app.self_update.error.is_empty() { format!("检查更新失败：{}", app.self_update.error) }
                        else if let Some(info) = &app.self_update.available { format!("发现新版本 v{}。", info.version) }
                        else if !app.self_update.status.is_empty() { format!("{}。", app.self_update.status.trim_end_matches('。')) }
                        else if last_checked > 0 { format!("上次检查：{}。", super::format_time(last_checked / 1000)) }
                        else { "尚未检查更新。".to_string() };
                    anchor_card(ui, target, 9, &mut positions, card_vis[9], "更新", "", |ui| {
                        let desc = format!("{}新版本从本项目的 GitHub Releases 获取，安装前校验发布签名。", status_line);
                        setting_row(ui, "检查 StackDeck 更新", &desc, |ui| {
                            if ui.button(if checking { "检查中…" } else { "检查更新" }).primary().small()
                                .disabled(app.self_update.busy).loading(checking).clicked()
                            {
                                crate::start_self_update_check(ui, app, true);
                            }
                        });
                        setting_row(ui, "自动检查更新", "在后台按下面的间隔查询新版本，只提示，不自动安装。", |ui| {
                            switch(ui, &mut app.settings_page.draft.update.auto_check);
                        });
                        setting_row(ui, "检查间隔", "关闭自动检查时，只能手动检查。", |ui| {
                            let opts = [(6u32, "每 6 小时"), (12u32, "每 12 小时"), (24u32, "每天一次"), (168u32, "每周一次")];
                            ui.select(&mut app.settings_page.draft.update.interval_hours, &opts).w(150.0);
                        });
                        setting_row(ui, "自动下载更新", "后台发现新版本时先下载并通过签名校验；安装仍由你确认。", |ui| {
                            switch(ui, &mut app.settings_page.draft.update.auto_download);
                        });
                        let avail = app.self_update.available.clone();
                        if app.self_update.downloading || avail.is_some() || !app.self_update.error.is_empty() {
                            ui.column().w_fill().px(16.0).pt(4.0).pb(16.0).gap(8.0).children(|ui| {
                                if app.self_update.downloading {
                                    ui.progress(app.self_update.progress.map(|p| p as f64));
                                    ui.text("下载完成后会校验安装包，再启动安装器替换程序。").text_sm().muted();
                                }
                                if let Some(info) = avail {
                                    kv(ui, "新版本", &info.version);
                                    if !info.pub_date.is_empty() { kv(ui, "发布时间", &info.pub_date); }
                                    if !info.notes.is_empty() { let notes: String = info.notes.chars().take(700).collect(); ui.text(super::wrap_long(&notes)).text_size(12.0).muted().selectable().w_fill(); }
                                    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                                        let ready = app.self_update.downloaded_path.is_some() && !app.self_update.downloading && !app.self_update.installing;
                                        if ui.button(if ready { "立即安装" } else { "下载并安装更新" }).primary().icon(IconName::Download).disabled(app.self_update.busy || app.self_update.downloading || app.self_update.installing).clicked() {
                                            app.self_update.error.clear();
                                            if ready {
                                                app.self_update.install_ready = true;
                                                app.self_update.installing = true;
                                            } else {
                                                app.self_update.install_after_download = true;
                                                app.self_update.want_download = true;
                                                app.self_update.busy = true;
                                                app.self_update.status = format!("准备下载 v{}…", info.version);
                                            }
                                        }
                                        if ui.button("打开发布页").outline().icon(IconName::ExternalLink).clicked() {
                                            stackcore::util::open_url(RELEASES_URL);
                                        }
                                    });
                                }
                                if !app.self_update.error.is_empty() {
                                    ui.alert(&app.self_update.error).danger().title("StackDeck 更新失败");
                                    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                                        ui.text("自动更新未完成，可前往 GitHub Releases 手动下载最新安装包。").text_size(12.0).muted().w_fill();
                                        if ui.button("前往 Releases 下载").primary().icon(IconName::ExternalLink).clicked() {
                                            stackcore::util::open_url(RELEASES_URL);
                                        }
                                    });
                                }
                            });
                        }
                    });
                    anchor_card(ui, target, 11, &mut positions, card_vis[11], "关于", "", |ui| {
                        setting_row_ctl(ui, "StackDeck · 栈台", "本机软件清单、无损迁移与可回滚的软件管家。", 100.0, |ui| {
                            tag(ui, format!("v{}", env!("CARGO_PKG_VERSION")), Tone::Ok);
                        });
                        setting_row_ctl(ui, "项目仓库", "QIUZAIYOU/StackDeck · 源代码和问题反馈都在 GitHub。", 210.0, |ui| {
                            if ui.button("打开仓库").outline().small().icon(IconName::ExternalLink).clicked() {
                                stackcore::util::open_url("https://github.com/QIUZAIYOU/StackDeck");
                            }
                            if ui.button("问题反馈").outline().small().clicked() {
                                stackcore::util::open_url("https://github.com/QIUZAIYOU/StackDeck/issues");
                            }
                        });
                        setting_row_ctl(ui, "发布说明", "Windows x64 · 正式版 · 每次发布都附带可校验的更新包。", 130.0, |ui| {
                            if ui.button("查看发布记录").outline().small().icon(IconName::ExternalLink).clicked() {
                                stackcore::util::open_url(RELEASES_URL);
                            }
                        });
                    });
                    anchor_card(ui, target, 12, &mut positions, card_vis[12], "诊断日志", "", |ui| {
                        setting_row_ctl(ui, "错误与诊断记录", "界面报错、GitHub 请求失败、凭据保存失败和崩溃信息都会追加到日志文件。默认保存在数据目录的 logs 下。", 230.0, |ui| {
                            if ui.button("打开日志目录").outline().small().icon(IconName::FolderOpen).clicked() {
                                stackcore::util::open_url(&stackcore::diagnostics::log_dir().to_string_lossy());
                            }
                            if ui.button("清空日志").outline().small().danger().icon(IconName::Trash).clicked() {
                                crate::spawn_job(ui, &app.tx, || match stackcore::diagnostics::clear() {
                                    Ok(()) => Msg::Done(Ok("诊断日志已清空".into())), Err(e) => Msg::Done(Err(format!("清空日志失败：{e}"))),
                                });
                            }
                        });
                    });
                    anchor_card(ui, target, 13, &mut positions, card_vis[13], "启动与托盘", "", |ui| {
                        setting_row_ctl(ui, "登录 Windows 后自动启动 StackDeck", "登记当前用户的登录计划任务，登录后以最高权限自动启动（带 --tray 参数）并驻留托盘；关闭后不会开机启动，也不影响手动打开。", 160.0, |ui| {
                            switch(ui, &mut app.settings_page.draft.start_with_windows);
                        });
                        let login_text = if app.settings_page.login_status.is_empty() { "正在读取登录启动项状态…".to_string() } else { app.settings_page.login_status.clone() };
                        setting_row_ctl(ui, "登录启动项状态", &login_text, 0.0, |_ui| {});
                        let repair_base = "重建桌面与开始菜单快捷方式（含图标）、卸载登记、应用搜索登记、登录启动项和任务栏图标。如果快捷方式或任务栏图标异常、卸载其他副本后系统搜不到 StackDeck 或开机自启失败，点这里修复。";
                        let repair_desc = if app.settings_page.repair_copy.is_empty() { repair_base.to_string() } else { format!("{} {}", repair_base, app.settings_page.repair_copy) };
                        setting_row_ctl(ui, "修复安装信息", &repair_desc, 140.0, |ui| {
                            if ui.button("修复安装信息").outline().small().disabled(app.settings_page.busy).loading(app.settings_page.busy).clicked() {
                                app.settings_page.busy = true;
                                app.settings_page.repair_copy = "正在修复安装信息与图标…".into();
                                crate::spawn_job(ui, &app.tx, || Msg::RepairInstall(crate::repair::repair_install_registration()));
                            }
                        });
                    });

            });
            });
            if jump_delay > 0 {
                // 首次进入设置页时卡片位置还未完成布局，保留目标，下一帧再滚动。
                app.settings_page.jump_delay -= 1;
                ui.request_repaint_after(std::time::Duration::from_millis(30));
            } else {
                // 分组点击：把目标卡片滚到视口顶部（留 6px 余量）
                let viewport_y = area.rect().y;
                if let Some(want) = target {
                    if let Some((_, y)) = positions.iter().find(|(i, _)| *i == want) {
                        let current = ui.scroll_offset(&area);
                        let wanted = (*y - viewport_y + current - 6.0).max(0.0);
                        let max = ui.scroll_metrics(&area).map(|m| m.max_offset()).unwrap_or(wanted);
                        let applied = wanted.min(max);
                        ui.set_scroll_offset(&area, applied);
                        // 记住程序滚动后的位置：底部两个分组滚不到顶部，也不能让高亮弹回「关于」。
                        app.settings_page.follow_offset = Some(applied);
                    }
                } else if !q.is_empty() {
                    // 搜索过滤时停留在当前高亮，不随滚动改写
                } else {
                    let current = ui.scroll_offset(&area);
                    let locked = app.settings_page.follow_offset.is_some_and(|off| (off - current).abs() < 0.5);
                    if !locked {
                        app.settings_page.follow_offset = None;
                        let metrics = ui.scroll_metrics(&area);
                        let at_end = metrics.is_some_and(|m| m.max_offset() > 0.5 && m.offset >= m.max_offset() - 0.5);
                        if at_end {
                            // 滚到底时最后两个分组无法到达视口上缘，按最后一个可见分组高亮。
                            if let Some(last) = (0..GROUPS.len()).rev().find(|&g| group_vis[g]) {
                                if app.settings_page.section != last { app.settings_page.section = last; }
                            }
                        } else {
                            // 滚动跟随：以视口上缘 +24px 为基准，取最后一个已到达的分组
                            let probe = viewport_y + 24.0;
                            let mut active = 0usize;
                            for (g, &card_idx) in CARD_ANCHORS.iter().enumerate() {
                                if !group_vis[g] { continue; }
                                if let Some((_, y)) = positions.iter().find(|(i, _)| *i == card_idx) {
                                    if *y <= probe { active = g; }
                                }
                            }
                            if app.settings_page.section != active { app.settings_page.section = active; }
                        }
                    }
                }
                app.settings_page.scroll_to = None;
            }
        });
    });
    // 控件改动落在本帧内；主动约一帧，供 main 的自动保存防抖检测到 draft 与已保存设置的差异。
    if app.settings_page.dirty(&app.db.settings) {
        ui.request_repaint_after(std::time::Duration::from_millis(80));
    }
}
