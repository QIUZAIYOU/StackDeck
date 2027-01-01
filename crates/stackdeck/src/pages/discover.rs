use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use cpui::{IconName, Style, Ui};
use stackcore::discovery::DiscoveryItem;
use serde_json::Value;
use crate::{AppState, Msg, Page};
use crate::pages::page_header;
use super::{Tone, tag, callout, chip};

const ACCENTS: [&str; 7] = ["green", "blue", "violet", "teal", "slate", "amber", "red"];

pub struct DiscoveryState {
    pub feed: Vec<DiscoveryItem>,
    pub feed_page: u32,
    pub feed_has_more: bool,
    pub feed_source: String,
    pub feed_error: String,
    pub feed_loaded: bool,
    pub loading: bool,
    pub busy: bool,
    pub installing: bool,
    pub query: String,
    pub search_seq: u64,
    pub searching: bool,
    pub pending: bool,
    pub pending_until: Option<Instant>,
    pub last_query: String,
    pub results: Option<Vec<DiscoveryItem>>,
    pub total: u64,
    pub search_error: String,
    pub detail: Option<DiscoveryItem>,
    pub detail_repo: String,
    pub recent_viewed: Vec<String>,
    pub detail_loading: bool,
    pub detail_error: String,
    pub selected_asset: u64,
    pub feed_tab: u8,
    pub topic: String,
    pub saved: Vec<String>,
    pub hide_installed: bool,
    pub collection: String,
    pub auto_tried: bool,
    // 安装进度：0 空闲 / 1 进行中 / 2 成功 / 3 失败；install_step：0 更新源 1 下载 2 校验 3 安装 4 完成
    pub install_repo: String,
    pub install_program: String,
    pub install_asset: u64,
    pub install_asset_name: String,
    pub install_source_id: String,
    pub install_step: u8,
    pub install_status: u8,
    pub install_message: String,
    pub install_error: String,
    pub install_phase: String,
    pub install_downloaded: u64,
    pub install_total: Option<u64>,
    pub install_percent: Option<f64>,
    pub install_started: Option<Instant>,
    pub install_elapsed: Option<Duration>,
    pub mirror_latency: std::collections::HashMap<String, String>,
    pub mirror_testing: bool,
}

impl Default for DiscoveryState {
    fn default() -> Self {
        Self {
            feed: Vec::new(),
            feed_page: 0,
            feed_has_more: false,
            feed_source: "seeds".into(),
            feed_error: String::new(),
            feed_loaded: false,
            loading: false,
            busy: false,
            installing: false,
            query: String::new(),
            search_seq: 0,
            searching: false,
            pending: false,
            pending_until: None,
            last_query: String::new(),
            results: None,
            total: 0,
            search_error: String::new(),
            detail: None,
            detail_repo: String::new(),
            recent_viewed: Vec::new(),
            detail_loading: false,
            detail_error: String::new(),
            selected_asset: 0,
            feed_tab: 0,
            topic: "all".into(),
            saved: Vec::new(),
            hide_installed: false,
            collection: "all".into(),
            auto_tried: false,
            install_repo: String::new(),
            install_program: String::new(),
            install_asset: 0,
            install_asset_name: String::new(),
            install_source_id: String::new(),
            install_step: 0,
            install_status: 0,
            install_message: String::new(),
            install_error: String::new(),
            install_phase: String::new(),
            install_downloaded: 0,
            install_total: None,
            install_percent: None,
            install_started: None,
            install_elapsed: None,
            mirror_latency: std::collections::HashMap::new(),
            mirror_testing: false,
        }
    }
}

impl DiscoveryState {
    pub fn on_feed(&mut self, v: Value) {
        self.loading = false;
        self.feed_loaded = true;
        self.feed_error.clear();
        if let Some(err) = v.get("error").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            self.feed_error = err.to_string();
        }
        if let Ok(items) = serde_json::from_value::<Vec<DiscoveryItem>>(v["items"].clone()) {
            self.feed = items;
        }
        self.feed_page = v["page"].as_u64().unwrap_or(0) as u32;
        self.feed_has_more = v["has_more"].as_bool().unwrap_or(false);
        self.feed_source = v["source"].as_str().unwrap_or("seeds").to_string();
    }

    pub fn on_search(&mut self, seq: u64, v: Value) {
        if seq != self.search_seq { return; }
        self.searching = false;
        if v.get("ok").and_then(Value::as_bool) != Some(true) {
            self.results = None;
            self.search_error = v.get("error").and_then(Value::as_str).unwrap_or("GitHub 搜索失败").to_string();
            return;
        }
        self.search_error.clear();
        self.total = v["total_count"].as_u64().unwrap_or(0);
        self.results = Some(serde_json::from_value::<Vec<DiscoveryItem>>(v["items"].clone()).unwrap_or_default());
    }

    pub fn on_detail(&mut self, repo: &str, v: Value) {
        self.detail_loading = false;
        if v.get("ok").and_then(Value::as_bool) == Some(true) {
            if let Ok(item) = serde_json::from_value::<DiscoveryItem>(v["item"].clone()) {
                self.selected_asset = item.assets.iter().find(|a| a.recommended).map(|a| a.id)
                    .or_else(|| item.assets.first().map(|a| a.id)).unwrap_or(0);
                self.detail_repo = repo.to_string();
                self.detail = Some(item);
                self.detail_error.clear();
                return;
            }
        }
        self.detail_error = v.get("error").and_then(Value::as_str).unwrap_or("读取软件详情失败").to_string();
    }

    fn saved(&self, repo: &str) -> bool {
        self.saved.iter().any(|r| r.eq_ignore_ascii_case(repo))
    }
}

pub fn load_feed(ui: &mut Ui<'_>, tx: &Sender<Msg>, state: &mut DiscoveryState) {
    if state.loading || state.feed_loaded { return; }
    state.loading = true;
    let tx = tx.clone();
    let waker = ui.waker();
    std::thread::spawn(move || {
        let v = stackcore::discovery::feed();
        let _ = tx.send(Msg::Feed(v));
        waker.wake();
    });
}

fn start_search(ui: &mut Ui<'_>, tx: &Sender<Msg>, state: &mut DiscoveryState) {
    let q = state.query.trim().to_string();
    if q.is_empty() {
        state.results = None;
        state.search_error.clear();
        state.last_query.clear();
        return;
    }
    state.search_seq += 1;
    let seq = state.search_seq;
    state.searching = true;
    state.results = None;
    state.search_error.clear();
    state.last_query = q.clone();
    let tx = tx.clone();
    let waker = ui.waker();
    std::thread::spawn(move || {
        let v = stackcore::discovery::search(&q);
        let _ = tx.send(Msg::Search(seq, v));
        waker.wake();
    });
}

fn refresh_feed(ui: &mut Ui<'_>, tx: &Sender<Msg>, state: &mut DiscoveryState, page: Option<u32>) {
    if state.loading { return; }
    state.loading = true;
    let tx = tx.clone();
    let waker = ui.waker();
    std::thread::spawn(move || {
        let v = stackcore::discovery::refresh(page);
        let _ = tx.send(Msg::Feed(v));
        waker.wake();
    });
}

fn open_detail(ui: &mut Ui<'_>, tx: &Sender<Msg>, state: &mut DiscoveryState, repo: &str) {
    state.recent_viewed.retain(|x| !x.eq_ignore_ascii_case(repo));
    state.recent_viewed.insert(0, repo.to_string());
    state.recent_viewed.truncate(3);
    state.detail_repo = repo.to_string();
    state.detail_loading = true;
    state.detail = None;
    state.detail_error.clear();
    let repo = repo.to_string();
    let tx = tx.clone();
    let waker = ui.waker();
    std::thread::spawn(move || {
        let v = stackcore::discovery::detail(&repo);
        let _ = tx.send(Msg::Detail(repo, v));
        waker.wake();
    });
}

fn tag_icon(item: &DiscoveryItem) -> IconName {
    match item.icon.as_str() {
        "terminal" => IconName::Terminal,
        "play" => IconName::Play,
        "upload" => IconName::Upload,
        "search" => IconName::Search,
        "folder" => IconName::Folder,
        "database" => IconName::Database,
        "scan" => IconName::FileSearch,
        "cpu" => IconName::Cpu,
        "window" => IconName::WindowMaximize,
        "file" => IconName::File,
        _ => IconName::Cube,
    }
}

fn stars_text(n: u64) -> String {
    if n >= 1000 { format!("{:.1}k", n as f64 / 1000.0).replace(".0k", "k") } else { n.to_string() }
}

fn topic_label(t: &str) -> &str {
    match t {
        "system" => "系统",
        "productivity" => "效率",
        "files" => "文件",
        "network" => "网络",
        "media" => "影音",
        "dev" => "开发",
        _ => "开源",
    }
}

fn collection_label(key: &str) -> &str {
    match key {
        "basics" => "装机必备",
        "productivity" => "效率工具",
        "dev" => "开发环境",
        "media" => "影音转码",
        "saved" => "我收进的",
        other => other,
    }
}

fn asset_kind(a: &stackcore::discovery::DiscoveryAsset) -> String {
    if a.platform.eq_ignore_ascii_case("windows") {
        if a.arch.is_empty() || a.arch.eq_ignore_ascii_case("any") {
            "Windows 安装包".to_string()
        } else {
            format!("{} 安装包", a.arch)
        }
    } else if a.platform.is_empty() {
        "安装包".to_string()
    } else {
        format!("{} 安装包", a.platform)
    }
}

fn platform_summary(item: &DiscoveryItem) -> String {
    let mut platforms: Vec<String> = Vec::new();
    let mut arches: Vec<String> = Vec::new();
    for a in &item.assets {
        let p = if a.platform.is_empty() { "unknown" } else { a.platform.as_str() };
        if !platforms.iter().any(|x| x.eq_ignore_ascii_case(p)) { platforms.push(p.to_string()); }
        if p.eq_ignore_ascii_case("windows") && !a.arch.is_empty() && !a.arch.eq_ignore_ascii_case("any")
            && !arches.iter().any(|x| x.eq_ignore_ascii_case(a.arch.as_str())) {
            arches.push(a.arch.clone());
        }
    }
    if platforms.is_empty() { return "—".to_string(); }
    let name_of = |p: &str| match p.to_lowercase().as_str() {
        "windows" => "Windows".to_string(),
        "macos" => "macOS".to_string(),
        "linux" => "Linux".to_string(),
        "android" => "Android".to_string(),
        "ios" => "iOS".to_string(),
        other => other.to_string(),
    };
    let names: Vec<String> = platforms.iter().map(|p| name_of(p)).collect();
    if names.len() == 1 && names[0] == "Windows" && !arches.is_empty() {
        let arch_names: Vec<String> = arches.iter().map(|a| match a.to_lowercase().as_str() {
            "x64" | "x86_64" | "amd64" => "x64".to_string(),
            "arm64" | "aarch64" => "ARM64".to_string(),
            "x86" | "i386" | "ia32" => "x86".to_string(),
            other => other.to_string(),
        }).collect();
        return format!("Windows · {}", arch_names.join(" / "));
    }
    names.join(" / ")
}

fn installed_version(app: &AppState, item: &DiscoveryItem) -> Option<String> {
    app.programs.iter()
        .find(|p| p.name.trim().eq_ignore_ascii_case(item.program.trim()))
        .map(|p| p.version.clone())
}

fn in_sources(app: &AppState, repo: &str) -> bool {
    app.db.sources.iter().any(|s| s.repo.eq_ignore_ascii_case(repo))
}

fn cover_colors(t: &cpui::Theme, tone: &str) -> (cpui::Color, cpui::Color) {
    let d = t.is_dark();
    match tone {
        "blue" => if d { (cpui::Color::hex(0x1B2A42), cpui::Color::hex(0xACC8F7)) } else { (cpui::Color::hex(0xE3EAF6), cpui::Color::hex(0x2C4A7C)) },
        "violet" => if d { (cpui::Color::hex(0x2A213A), cpui::Color::hex(0xCCB4EF)) } else { (cpui::Color::hex(0xEFE8F5), cpui::Color::hex(0x57367E)) },
        "teal" => if d { (cpui::Color::hex(0x143138), cpui::Color::hex(0x8DD8E2)) } else { (cpui::Color::hex(0xE2EFF1), cpui::Color::hex(0x175761)) },
        "slate" => if d { (cpui::Color::hex(0x202C34), cpui::Color::hex(0xC8D5E0)) } else { (cpui::Color::hex(0xE6EBEF), cpui::Color::hex(0x2C3B48)) },
        "amber" => if d { (cpui::Color::hex(0x302410), cpui::Color::hex(0xF2CB86)) } else { (cpui::Color::hex(0xFAF0DB), cpui::Color::hex(0x6E480F)) },
        "red" => if d { (cpui::Color::hex(0x351B19), cpui::Color::hex(0xF6AAA1)) } else { (cpui::Color::hex(0xF9E9E6), cpui::Color::hex(0x7A2A22)) },
        _ => (super::signal_soft(t), super::signal_ink(t))
    }
}

fn card(ui: &mut Ui<'_>, item: &DiscoveryItem, installed: Option<&str>, in_source: bool, saved: bool) -> (bool, bool) {
    let mut open = false;
    let mut toggle_save = false;
    let t = ui.theme();
    let style = Style::column().w_fill().gap(8.0).px(14.0).pt(13.0).pb(12.0).bg(t.surface).border(1.0, t.border).rounded(12.0)
        .shadow(6.0, 1.0, cpui::Color::hex(0x0D1E18).alpha(if t.is_dark() { 0.3 } else { 0.05 }));
    ui.container(style).children(|ui| {
        // disc-card-top：40×40 封面 + 名称/仓库
        ui.row().w_fill().gap(10.0).items_start().min_h(40.0).children(|ui| {
            let tone = ACCENTS[(item.repo.len() + item.program.len()) % ACCENTS.len()];
            let (cover_bg, cover_fg) = cover_colors(&t, tone);
            ui.container(Style::row().w(40.0).h(40.0).center().rounded(11.0).bg(cover_bg).border(1.0, cover_bg))
                .children(|ui| { let _ = ui.icon(tag_icon(item)).size(21.0).text_color(cover_fg); });
            ui.column().w_fill().gap(0.0).children(|ui| {
                ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                    let (_, title_resp) = ui.container(Style::row().min_h(20.0)).children_with_response(|ui| {
                        let _ = ui.text(&item.program).font_semibold().text_size(14.0).text_color(t.foreground);
                    });
                    if title_resp.clicked() { open = true; }
                    if item.prerelease { tag(ui, "预发布", Tone::Neutral); } else { tag(ui, "稳定版", Tone::Neutral); }
                });
                ui.container(Style::row().w_fill().pt(1.0)).children(|ui| {
                    ui.text(&item.repo).text_size(11.0).mono().muted().truncate();
                });
            });
        });
        // disc-card-desc：两行，12px，最小高度 36
        ui.container(Style::row().w_fill().h(36.0)).children(|ui| {
            let desc_color = super::ink2(&t);
            let desc_text = if item.description.is_empty() { "暂无简介".to_string() } else { item.description.clone() };
            ui.text(super::wrap_long(&desc_text)).text_size(12.0).text_color(desc_color).w_fill().line_clamp(2);
        });
        // disc-card-tags
        ui.row().w_fill().h(22.0).gap(4.0).items_center().children(|ui| {
            for tp in item.topics.iter().take(2) { tag(ui, topic_label(tp), Tone::Neutral); }
            if !item.license.is_empty() { tag(ui, &item.license, Tone::Neutral); }
        });
        // disc-card-meta：stars / 版本+日期
        ui.row().w_fill().h(17.0).gap(8.0).items_center().children(|ui| {
            ui.text(format!("★ {}", stars_text(item.stars))).text_size(11.5).muted();
            ui.spacer();
            let ver = if item.latest_version.is_empty() { "等待刷新".to_string() }
                else { format!("{} · {}", item.latest_version, item.release_date.chars().take(10).collect::<String>()) };
            ui.text(ver).text_size(11.5).mono().text_color(super::ink2(&t)).truncate();
        });
        // disc-card-foot：状态 + 操作
        ui.container(Style::row().w_fill().h(1.0).bg(super::row_line(&t)));
        ui.row().w_fill().h(28.0).gap(8.0).items_center().children(|ui| {
            let (dot_color, status) = if item.status == "error" { (cpui::Color::hex(0xE0786A), "读取失败".to_string()) }
                else if in_source { (cpui::Color::hex(0x35E0A4), "在更新源".to_string()) }
                else if let Some(v) = installed { (cpui::Color::hex(0x35E0A4), format!("已装 {} · x64 安装包", v)) }
                else if item.latest_version.is_empty() { (cpui::Color::hex(0x7E958B), "待刷新".to_string()) }
                else { (cpui::Color::hex(0x7E958B), "未安装 · x64 安装包".to_string()) };
            ui.container(Style::row().w(6.0).h(6.0).rounded(3.0).bg(dot_color));
            ui.text(status).text_size(11.5).muted().truncate();
            ui.spacer();
            if ui.button("看发布").ghost().small().clicked() { open = true; }
            let tip = if saved { "已收进合集" } else { "收进合集" };
            if ui.button(tip).ghost().small().icon(IconName::Tag).icon_only().tooltip(tip).clicked() { toggle_save = true; }
        });
    });
    (open, toggle_save)
}

pub fn ui(app: &mut AppState, ui: &mut Ui<'_>) {
    load_feed(ui, &app.tx, &mut app.discover);
    if app.discover.feed_loaded && !app.discover.auto_tried && app.discover.feed_source == "seeds" && !app.discover.loading {
        app.discover.auto_tried = true;
        let tx = app.tx.clone();
        refresh_feed(ui, &tx, &mut app.discover, Some(1));
    }
    if app.discover.pending {
        if let Some(t) = app.discover.pending_until {
            if Instant::now() >= t {
                app.discover.pending = false;
                let tx = app.tx.clone();
                start_search(ui, &tx, &mut app.discover);
            } else {
                ui.request_repaint_after(t.saturating_duration_since(Instant::now()));
            }
        }
    }
    if app.discover.detail.is_some() { detail_ui(app, ui); return; }
    install_banner(app, ui);
    if !app.discover.detail_repo.is_empty() && app.discover.detail_loading {
        super::page_header(ui, "发现 · GitHub Release", "正在读取软件详情", &app.discover.detail_repo, |_ui| {});
        super::loading_skeleton(ui, "正在读取仓库发布信息与 README…", 6);
        return;
    }
    if !app.discover.detail_error.is_empty() {
        ui.alert(&app.discover.detail_error).danger().title("软件详情读取失败");
        if ui.button("返回发现").icon(IconName::ArrowLeft).clicked() { app.discover.detail_error.clear(); app.discover.detail_repo.clear(); }
        return;
    }
    super::page_header(ui, "逛一逛 · 开源软件上新", "软件发现",
        "从 GitHub 的开源发布里挑出值得装的软件：看最近上新、本周热门和小体量好物，确认安装包和校验信息后再收进更新源或直接安装。",
        |ui| {
            if ui.button("换一批").outline().icon(IconName::Refresh).disabled(app.discover.loading).clicked() {
                let next = if app.discover.feed_page == 0 || app.discover.feed_has_more { app.discover.feed_page + 1 } else { 1 };
                let tx = app.tx.clone();
                refresh_feed(ui, &tx, &mut app.discover, Some(next));
            }
            if ui.button("刷新发布").primary().icon(IconName::Sync).disabled(app.discover.loading).clicked() {
                let tx = app.tx.clone();
                refresh_feed(ui, &tx, &mut app.discover, None);
            }
        });

    if app.discover.loading && app.discover.feed.is_empty() && app.discover.query.trim().is_empty() {
        super::loading_skeleton(ui, "正在从在线目录读取软件发现…", 8);
        return;
    }
    // 发现工具条：排序页签 + GitHub 全站搜索 + 平台标记
    ui.column().w_fill().gap(0.0).children(|ui| {
    ui.row().w_fill().gap(10.0).items_center().pt(2.0).children(|ui| {
        let recent = app.discover.feed.iter().filter(|it| it.stars >= 0).count();
        let hot = app.discover.feed.iter().filter(|it| it.stars >= 40000).count();
        let gems = app.discover.feed.iter().filter(|it| it.stars < 40000).count();
        let seg_bg = super::surface3(&ui.theme());
        let seg_on = ui.theme().surface;
        let seg_fg = ui.theme().foreground;
        let seg_muted = ui.theme().muted_foreground;
        let seg_signal = super::signal_ink(&ui.theme());
        let seg_muted2 = super::muted2(&ui.theme());
        ui.container(Style::row().gap(2.0).p(3.0).rounded(10.0).bg(seg_bg)).children(|ui| {
            let counts = [recent, hot, gems];
            for (i, label) in ["最近发布", "本周热门", "冷门好物"].iter().enumerate() {
                let on = app.discover.feed_tab == i as u8;
                let tab_style = Style::row().min_h(30.0).px(11.0).gap(6.0).rounded(7.0).items_center().bg(if on { seg_on } else { cpui::Color::hex(0xFFFFFF).alpha(0.0) });
                let (_, resp) = ui.container(tab_style).children_with_response(|ui| {
                    if on {
                        let _ = ui.text(*label).text_size(12.5).text_color(seg_fg).font_semibold();
                    } else {
                        let _ = ui.text(*label).text_size(12.5).text_color(seg_muted).font_medium();
                    }
                    ui.text(counts[i].to_string()).text_size(10.5).mono().text_color(if on { seg_signal } else { seg_muted2 });
                });
                if resp.clicked() { app.discover.feed_tab = i as u8; }
            }
        });
        ui.spacer();
        let resp = ui.container(Style::row().w_fill().min_w(190.0).max_w(250.0)).children(|ui| {
            let resp = ui.text_input(&mut app.discover.query).w_fill().placeholder("搜软件、仓库或用途（GitHub 全站）").icon(IconName::Search).clearable().response();
            if app.focus_search { app.focus_search = false; ui.focus(&resp); }
            resp
        });
        if resp.changed() {
            if app.discover.query.trim().is_empty() {
                app.discover.pending = false; app.discover.results = None; app.discover.search_error.clear(); app.discover.last_query.clear();
            } else {
                app.discover.pending = true;
                app.discover.pending_until = Some(Instant::now() + Duration::from_millis(320));
                ui.request_repaint_after(Duration::from_millis(320));
            }
        }
        if resp.submitted() { app.discover.pending = false; let tx = app.tx.clone(); start_search(ui, &tx, &mut app.discover); }
        let (chip_border, chip_bg, chip_muted, chip_ink) = { let t = ui.theme(); (t.border, t.surface, t.muted_foreground, super::ink2(&t)) };
        ui.container(Style::row().min_h(30.0).px(10.0).gap(6.0).rounded(8.0).border(1.0, chip_border).bg(chip_bg).items_center()).children(|ui| { let _ = ui.icon(IconName::Cpu).size(14.0).text_color(chip_muted); ui.text("Windows x64").text_size(12.0).text_color(chip_ink); });
    });
    let topics = [("all", "全部"), ("productivity", "效率"), ("system", "系统"), ("files", "文件"), ("network", "网络"), ("media", "影音"), ("dev", "开发")];
    ui.row().w_fill().gap(8.0).items_center().pt(10.0).children(|ui| {
        ui.flow().gap(6.0).children(|ui| {
            for (key, label) in topics {
                if chip(ui, label, app.discover.topic == key) { app.discover.topic = key.to_string(); }
            }
        });
        ui.spacer();
        ui.checkbox(&mut app.discover.hide_installed, "隐藏已安装");
    });
    let searching_mode = app.discover.searching || app.discover.results.is_some() || !app.discover.search_error.is_empty();
    ui.row().w_fill().gap(14.0).items_start().pt(14.0).children(|ui| {
        ui.column().w_fill().gap(12.0).children(|ui| {
            if searching_mode { search_main(app, ui); } else { feed_main(app, ui); }
        });
        ui.column().w(300.0).gap(12.0).children(|ui| { sidebar(app, ui); });
    });
    });
}

fn feed_main(app: &mut AppState, ui: &mut Ui<'_>) {
    if !app.discover.feed_error.is_empty() { ui.alert(&app.discover.feed_error).warning().title("发现目录读取失败"); }
    if app.discover.loading && app.discover.feed.is_empty() {
        let t = ui.theme();
        ui.container(Style::column().w_fill().bg(t.surface).border(1.0, t.border).rounded(12.0)).children(|ui| { super::inline_skeleton(ui, 6); });
        return;
    }
    let topic = app.discover.topic.clone();
    let collection = app.discover.collection.clone();
    let tab = app.discover.feed_tab;
    let hide_installed = app.discover.hide_installed;
    let mut items: Vec<DiscoveryItem> = app.discover.feed.iter().filter(|it| {
        let ok_topic = topic == "all" || it.topics.iter().any(|t| t == &topic);
        let ok_coll = if collection == "all" { true } else if collection == "saved" { app.discover.saved(&it.repo) } else { it.collections.iter().any(|c| c == &collection) };
        let ok_inst = !hide_installed || installed_version(app, it).is_none();
        ok_topic && ok_coll && ok_inst
    }).cloned().collect();
    match tab {
        1 => { items.sort_by_key(|it| std::cmp::Reverse(it.stars)); items.retain(|it| it.stars >= 40000); }
        2 => { items.sort_by_key(|it| std::cmp::Reverse(it.stars)); items.retain(|it| it.stars < 40000); }
        _ => { items.sort_by(|a, b| b.release_date.cmp(&a.release_date)); }
    }

    // 本期精选
    if let Some(featured) = app.discover.feed.iter().find(|it| it.repo.eq_ignore_ascii_case("microsoft/PowerToys") && !it.latest_version.is_empty())
        .or_else(|| app.discover.feed.iter().find(|it| !it.latest_version.is_empty()))
        .or_else(|| app.discover.feed.first())
    {
        let featured = featured.clone();
        let installed = installed_version(app, &featured);
        let source = in_sources(app, &featured.repo);
        let saved = app.discover.saved(&featured.repo);
        let topic0 = featured.topics.first().map(|t| topic_label(t)).unwrap_or("开源");
        let t = ui.theme();
        let hero_style = Style::column().w_fill().px(20.0).py(18.0).gap(9.0).bg_gradient(cpui::Gradient::linear(135.0, super::signal_wash_top(&t), t.surface)).border(1.0, super::signal_border(&t)).rounded(14.0);
        ui.container(hero_style).children(|ui| {
            ui.row().w_fill().gap(18.0).items_start().children(|ui| {
                ui.container(Style::row().w(88.0).h(88.0).center().rounded(22.0).bg(super::signal_soft(&t)).border(1.0, super::signal_border_soft(&t))).children(|ui| { let _ = ui.icon(tag_icon(&featured)).size(40.0).text_color(super::signal_ink(&t)); });
                ui.column().w_fill().gap(5.0).children(|ui| {
                    ui.row().gap(8.0).items_center().children(|ui| {
                        super::live_dot(ui, Tone::Ok);
                        ui.text(format!("本周精选 · {}", topic0)).text_size(11.0).font_semibold().text_color(super::signal_ink(&t)).letter_spacing(0.88);
                        if source { tag(ui, "已在更新源", Tone::Ok); }
                        else if let Some(v) = &installed { tag(ui, format!("已装 {}", v), Tone::Ok); }
                        else { tag(ui, "未安装", Tone::Neutral); }
                    });
                    ui.row().gap(8.0).items_center().children(|ui| {
                        ui.text(&featured.program).font_semibold().text_size(23.0);
                        tag(ui, "GitHub Release", Tone::Github);
                    });
                    ui.text(format!("{} · {} · Windows x64", featured.repo, if featured.license.is_empty() { "—" } else { &featured.license })).text_size(12.0).mono().muted();
                    ui.text(super::wrap_long(&featured.description)).text_size(13.0).text_color(super::ink2(&t)).w_fill();
                    ui.row().gap(10.0).items_center().children(|ui| {
                        let mut pts: Vec<String> = featured.topics.iter().take(2).map(|tp| topic_label(tp).to_string()).collect();
                        pts.push("推荐安装包已标出".to_string());
                        ui.row().gap(6.0).items_center().children(|ui| {
                            for p in pts {
                                ui.container(Style::row().gap(5.0).px(8.0).py(4.0).rounded(7.0).bg(t.surface).border(1.0, t.border).items_center()).children(|ui| {
                                    let _ = ui.icon(IconName::Check).size(12.0).text_color(super::signal_ink(&t));
                                    ui.text(p).text_size(12.0).text_color(super::ink2(&t));
                                });
                            }
                        });
                    });
                    ui.row().gap(8.0).items_center().children(|ui| {
                        ui.text(format!("★ {} stars", stars_text(featured.stars))).text_sm();
                        if !featured.latest_version.is_empty() { ui.text(format!("最新 {}", featured.latest_version)).text_sm(); }
                        if !featured.release_date.is_empty() { ui.text(format!("发布于 {}", featured.release_date)).text_sm().muted(); }
                        if let Some(v) = &installed { ui.text(format!("本地 {}", v)).text_sm().muted(); }
                    });
                    ui.row().gap(8.0).items_center().children(|ui| {
                        if ui.button("查看发布与安装包").primary().icon(IconName::ArrowRight).clicked() {
                            let tx = app.tx.clone(); open_detail(ui, &tx, &mut app.discover, &featured.repo);
                        }
                        if ui.button(if saved { "移出合集" } else { "收进合集" }).outline().icon(IconName::Tag).clicked() { toggle_saved(&mut app.discover, &featured.repo); }
                        ui.text(if source { "在更新源每 6 小时核对一次" } else { "来自 GitHub Release，先校验再安装" }).text_sm().muted();
                    });
                });
            });
        });
    }
    let source_label = if app.discover.feed_source == "seeds" { "后备目录" } else { "在线目录" };
    let note = format!("{} · 本批 {} 个{}", source_label, app.discover.feed.len(), if app.discover.feed_page > 0 { format!(" · 第 {} 批", app.discover.feed_page) } else { String::new() });
    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
        ui.text("发现货架").font_semibold().text_size(16.0);
        ui.text(format!("共 {} 个，显示 {}", app.discover.feed.len(), items.len())).text_sm().muted();
        ui.spacer();
        ui.text(note).text_sm().muted();
    });
    if items.is_empty() {
        if collection == "saved" { super::empty_state(ui, "还没有收进的软件", "点任意软件上的「收进合集」，它就会出现在这里，只保存在本机。"); }
        else { super::empty_state(ui, "这一批没有匹配的软件", "把筛选改回「全部」，或点「换一批」看看下一批。"); }
        return;
    }
    let tx = app.tx.clone();
    let mut open_repo: Option<String> = None;
    let mut toggle_repo: Option<String> = None;
    ui.container(Style::grid_cols(2).w_fill().gap(12.0)).children(|ui| {
        for it in &items {
            let inst = installed_version(app, it);
            let src = in_sources(app, &it.repo);
            let saved = app.discover.saved(&it.repo);
            let (open, save) = ui.key(&it.repo, |ui| card(ui, it, inst.as_deref(), src, saved));
            if open { open_repo = Some(it.repo.clone()); }
            if save { toggle_repo = Some(it.repo.clone()); }
        }
    });
    if let Some(r) = toggle_repo { toggle_saved(&mut app.discover, &r); }
    if let Some(r) = open_repo { open_detail(ui, &tx, &mut app.discover, &r); }
}

fn search_main(app: &mut AppState, ui: &mut Ui<'_>) {
    let q = app.discover.last_query.clone();
    if app.discover.searching {
        let t = ui.theme();
        ui.container(Style::column().w_fill().bg(t.surface).border(1.0, t.border).rounded(12.0)).children(|ui| {
            ui.row().w_fill().gap(8.0).items_center().px(14.0).pt(14.0).children(|ui| { let _ = ui.spinner(); ui.text(format!("正在 GitHub 上搜索 “{}”…", q)).text_size(12.0).muted(); });
            super::inline_skeleton(ui, 6);
        });
        return;
    }
    if !app.discover.search_error.is_empty() {
        ui.alert(&app.discover.search_error).danger().title("GitHub 搜索失败");
        return;
    }
    let results = app.discover.results.clone().unwrap_or_default();
    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
        ui.text(format!("GitHub 搜索结果 · {}", q)).font_semibold().text_size(16.0);
        ui.text(format!("显示 {} 个，全站共 {} 个匹配仓库", results.len(), app.discover.total)).text_sm().muted();
        ui.spacer();
        if ui.button("清除搜索").small().ghost().icon(IconName::Close).clicked() {
            app.discover.query.clear(); app.discover.last_query.clear(); app.discover.results = None; app.discover.total = 0; app.discover.search_error.clear();
        }
    });
    if results.is_empty() { super::empty_state(ui, "GitHub 上没有找到匹配的仓库", "换个软件名、仓库名或用途再试，例如 winc 或 owner/repo。"); return; }
    let tx = app.tx.clone();
    let mut open_repo: Option<String> = None;
    let mut toggle_repo: Option<String> = None;
    ui.container(Style::grid_cols(2).w_fill().gap(12.0)).children(|ui| {
        for it in &results {
            let inst = installed_version(app, it);
            let src = in_sources(app, &it.repo);
            let saved = app.discover.saved(&it.repo);
            let (open, save) = ui.key(&it.repo, |ui| card(ui, it, inst.as_deref(), src, saved));
            if open { open_repo = Some(it.repo.clone()); }
            if save { toggle_repo = Some(it.repo.clone()); }
        }
    });
    if let Some(r) = toggle_repo { toggle_saved(&mut app.discover, &r); }
    if let Some(r) = open_repo { open_detail(ui, &tx, &mut app.discover, &r); }
}

fn collection_row(ui: &mut Ui<'_>, icon: IconName, label: &str, count: usize, on: bool) -> bool {
    let t = ui.theme();
    let (bg, fg) = if on { (super::signal_soft(&t), t.foreground) } else { (cpui::Color::hex(0xFFFFFF).alpha(0.0), super::ink2(&t)) };
    let style = Style::row().w_fill().min_h(31.0).gap(8.0).items_center().px(8.0).rounded(7.0).bg(bg);
    let (_, resp) = ui.container(style).hover(|s| s.bg(t.muted)).children_with_response(|ui| {
        let _ = ui.icon(icon).size(14.0).text_color(if on { super::signal_ink(&t) } else { t.muted_foreground });
        if on {
            let _ = ui.text(label).text_size(12.5).text_color(fg).w_fill().font_semibold();
        } else {
            let _ = ui.text(label).text_size(12.5).text_color(fg).w_fill();
        }
        ui.text(count.to_string()).text_size(11.0).mono().text_color(if on { super::signal_ink(&t) } else { t.muted_foreground });
    });
    resp.clicked()
}

fn probe_mirrors() -> Vec<(String, String)> {
    use std::sync::Mutex;
    let raw = "https://raw.githubusercontent.com/github/gitignore/main/README.md";
    let mut keys: Vec<(String, String)> = vec![("direct".to_string(), "https://github.com".to_string())];
    for m in stackcore::updates::GITHUB_MIRRORS {
        keys.push((m.key.to_string(), format!("{}{}", m.prefix, raw)));
    }
    let results: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for (key, url) in &keys {
            let results = &results;
            let (key, url) = (key.clone(), url.clone());
            scope.spawn(move || {
                let start = Instant::now();
                let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(4))).http_status_as_error(false).build().into();
                let ok = agent.get(&url).header("User-Agent", "StackDeck").call().map(|r| r.status().as_u16() < 400).unwrap_or(false);
                let text = if ok { format!("{} ms", start.elapsed().as_millis()) } else { "不可用".to_string() };
                if let Ok(mut g) = results.lock() { g.push((key, text)); }
            });
        }
    });
    let mut got = results.into_inner().unwrap_or_default();
    let mut out = Vec::new();
    for (k, _) in &keys {
        if let Some(pos) = got.iter().position(|(gk, _)| gk == k) { out.push(got.remove(pos)); }
        else { out.push((k.clone(), "不可用".to_string())); }
    }
    out
}

fn mirror_row(ui: &mut Ui<'_>, name: &str, badge: Option<(&str, Tone)>, sub: &str, latency: &str, on: bool) -> bool {
    let t = ui.theme();
    let bg = if on { super::signal_soft(&t) } else { cpui::Color::hex(0xFFFFFF).alpha(0.0) };
    let border = if on { super::signal_border(&t) } else { cpui::Color::hex(0xFFFFFF).alpha(0.0) };
    let hover_bg = if on { bg } else { t.muted };
    let (_, resp) = ui.container(Style::row().w_fill().gap(8.0).items_center().px(8.0).py(6.0).rounded(8.0).bg(bg).border(1.0, border))
        .hover(move |s| s.bg(hover_bg))
        .children_with_response(|ui| {
            ui.container(Style::row().w(14.0).h(14.0).center().rounded(7.0).border(1.5, if on { super::signal_ink(&t) } else { t.border_strong }))
                .children(|ui| { if on { ui.container(Style::row().w(7.0).h(7.0).rounded(4.0).bg(super::signal_ink(&t))); } });
            ui.column().w_fill().gap(1.0).children(|ui| {
                ui.row().gap(5.0).items_center().children(|ui| {
                    ui.text(name).text_size(12.5).text_color(t.foreground);
                    if let Some((txt, tone)) = badge { tag(ui, txt, tone); }
                });
                ui.text(sub).text_size(11.0).muted().truncate();
            });
            ui.text(latency).text_size(11.0).mono().muted().truncate();
        });
    resp.clicked()
}

fn open_network_settings(app: &mut AppState) {
    app.page = Page::Settings;
    app.settings_page.section = 6;
    app.settings_page.scroll_to = Some(7);
    app.settings_page.jump_delay = 1;
    app.settings_page.query.clear();
}

fn sidebar(app: &mut AppState, ui: &mut Ui<'_>) {
    let feed = app.discover.feed.clone();
    let saved_n = app.discover.saved.len();
    let count_coll = |key: &str| if key == "all" { feed.len() } else if key == "saved" { saved_n } else { feed.iter().filter(|it| it.collections.iter().any(|c| c == key)).count() };
    // 我的合集
    super::card(ui, "我的合集", "按用途分组", |ui| {
        let items = [("all", "全部开源软件", IconName::Layers), ("saved", "我收进的", IconName::Tag), ("basics", "装机必备", IconName::Check), ("productivity", "效率工具", IconName::Refresh), ("dev", "开发环境", IconName::Terminal), ("media", "影音转码", IconName::Play)];
        let mut pick: Option<String> = None;
        for (key, label, icon) in items {
            let on = app.discover.collection == key;
            if collection_row(ui, icon, label, count_coll(key), on) { pick = Some(key.to_string()); }
        }
        if let Some(key) = pick {
            app.discover.collection = key;
            if !app.discover.query.trim().is_empty() { app.discover.query.clear(); app.discover.last_query.clear(); app.discover.results = None; app.discover.search_error.clear(); app.discover.pending = false; }
        }
        ui.text("合集是按用途给软件分的组。点软件上的「收进合集」，它会出现在「我收进的」里；再点一次「移出合集」就取消，只存在本机。").text_sm().muted();
        ui.separator();
        ui.text("最近看过").text_sm().font_semibold();
        let recent: Vec<DiscoveryItem> = app.discover.recent_viewed.iter().filter_map(|repo| feed.iter().find(|it| it.repo.eq_ignore_ascii_case(repo)).cloned()).collect();
        let mut open: Option<String> = None;
        if recent.is_empty() { ui.text("打开过的软件会出现在这里。").text_sm().muted(); }
        for (idx, it) in recent.iter().take(3).enumerate() {
            ui.key(format!("recent-{}", it.repo), |ui| {
                let style = Style::row().w_fill().gap(8.0).items_center().px(8.0).py(5.0).rounded(7.0);
                let hover_bg = ui.theme().muted;
                let (_, resp) = ui.container(style).hover(move |s| s.bg(hover_bg)).children_with_response(|ui| {
                    let _ = ui.icon(tag_icon(it));
                    ui.text(&it.program).text_sm().w_fill().truncate();
                    ui.text(if idx == 0 { "刚刚" } else { "最近" }).text_sm().muted();
                });
                if resp.clicked() { open = Some(it.repo.clone()); }
            });
        }
        if let Some(repo) = open { let tx = app.tx.clone(); open_detail(ui, &tx, &mut app.discover, &repo); }
    });
    // 下载镜像：直连优先，失败后按顺序切换内置镜像；选中的镜像排在内置镜像之前
    let mirror = app.db.settings.mirror_url.trim().trim_end_matches('/').to_string();
    let matched_mirror = stackcore::updates::GITHUB_MIRRORS.iter().find(|m| !mirror.is_empty() && mirror.starts_with(m.prefix.trim_end_matches('/')));
    let selected_mirror = if mirror.is_empty() { "auto".to_string() }
        else if let Some(m) = matched_mirror { m.key.to_string() }
        else { "custom".to_string() };
    let mirrors_all = stackcore::updates::GITHUB_MIRRORS;
    super::card(ui, "下载镜像", "仅加速，仍校验", |ui| {
        let latency = app.discover.mirror_latency.clone();
        let mut pick: Option<String> = None;
        let rows: Vec<(&str, &str, Option<(&str, Tone)>, String)> = vec![
            ("auto", "", Some(("推荐", Tone::Ok)), "直连优先；失败后依次尝试内置镜像".to_string()),
            (mirrors_all[0].key, mirrors_all[0].prefix, Some(("社区", Tone::Warn)), mirrors_all[0].note.to_string()),
            (mirrors_all[1].key, mirrors_all[1].prefix, Some(("社区", Tone::Warn)), mirrors_all[1].note.to_string()),
            (mirrors_all[2].key, mirrors_all[2].prefix, Some(("社区", Tone::Warn)), mirrors_all[2].note.to_string()),
            (mirrors_all[3].key, mirrors_all[3].prefix, Some(("社区", Tone::Warn)), mirrors_all[3].note.to_string()),
            ("custom", "", None, "设置里的自定义前缀排在内置镜像之前".to_string()),
        ];
        let names = ["自动切换", mirrors_all[0].name, mirrors_all[1].name, mirrors_all[2].name, mirrors_all[3].name, "自定义模板"];
        for (i, (key, prefix, badge, sub)) in rows.iter().enumerate() {
            let on = selected_mirror == *key;
            let lat = if *key == "custom" { if on { "自定义".to_string() } else { "未配置".to_string() } }
                else if *key == "auto" { latency.get("direct").cloned().map(|v| format!("直连 {}", v)).unwrap_or_else(|| "自动".to_string()) }
                else { latency.get(*key).cloned().unwrap_or_else(|| "— ms".to_string()) };
            if mirror_row(ui, names[i], *badge, sub, &lat, on) {
                if *key == "custom" { open_network_settings(app); } else { pick = Some(prefix.to_string()); }
            }
        }
        let mut open_settings = false;
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            let testing = app.discover.mirror_testing;
            if ui.button(if testing { "测速中…" } else { "测速" }).outline().small().disabled(testing).clicked() {
                app.discover.mirror_testing = true;
                let tx = app.tx.clone();
                crate::spawn_job(ui, &tx, || Msg::MirrorLatency(probe_mirrors()));
            }
            if ui.button("镜像设置").outline().small().clicked() { open_settings = true; }
            ui.spacer();
            let now = if selected_mirror == "auto" { "自动（直连优先，失败切换镜像）".to_string() }
                else if selected_mirror == "custom" { format!("自定义（{}）", if mirror.is_empty() { "未配置" } else { &mirror }) }
                else { matched_mirror.map(|m| format!("直连优先，失败先试 {}", m.name)).unwrap_or_else(|| "自动".to_string()) };
            ui.text(super::wrap_long(&format!("当前：{}", now))).text_size(11.5).muted().truncate();
        });
        ui.text("下载仍按 GitHub Release 提供的 SHA-256 与 Windows 代码签名核对；直连失败后自动依次尝试内置镜像，镜像不会收到 GitHub 令牌。").text_sm().muted();
        if let Some(v) = pick {
            app.db.settings.mirror_url = v.clone();
            if app.settings_page.synced { app.settings_page.draft.mirror_url = v.clone(); }
            let label = if v.is_empty() { "已切换为自动切换镜像".to_string() } else { format!("已设为直连失败后优先尝试：{}", v.trim_end_matches('/')) };
            crate::spawn_job(ui, &app.tx, move || {
                let mut db = stackcore::store::load();
                db.settings.mirror_url = v;
                match stackcore::store::save(&db) {
                    Ok(()) => Msg::Done(Ok(label)),
                    Err(e) => Msg::Done(Err(format!("保存下载镜像设置失败：{e}"))),
                }
            });
        }
        if open_settings { open_network_settings(app); }
    });
    callout(ui, "先校验，再安装。每个安装包都记录来源仓库、版本号、资产名和摘要；下载后与直连地址的 digest 对得上才允许安装。", true, false);
}

fn toggle_saved(state: &mut DiscoveryState, repo: &str) {
    if let Some(pos) = state.saved.iter().position(|r| r.eq_ignore_ascii_case(repo)) {
        state.saved.remove(pos);
    } else {
        state.saved.push(repo.to_string());
    }
}

fn fmt_elapsed(d: Duration) -> String {
    let s = d.as_secs();
    if s < 60 { format!("{s} 秒") } else { format!("{} 分 {} 秒", s / 60, s % 60) }
}

fn start_install(ui: &mut Ui<'_>, app: &mut AppState, repo: String, asset: u64, program: String, asset_name: String) {
    {
        let d = &mut app.discover;
        d.installing = true;
        d.install_repo = repo.clone();
        d.install_program = program.clone();
        d.install_asset = asset;
        d.install_asset_name = asset_name.clone();
        d.install_source_id.clear();
        d.install_step = 0;
        d.install_status = 1;
        d.install_message = "正在写入更新源…".into();
        d.install_error.clear();
        d.install_phase.clear();
        d.install_downloaded = 0;
        d.install_total = None;
        d.install_percent = None;
        d.install_started = Some(Instant::now());
        d.install_elapsed = None;
    }
    let tx = app.tx.clone();
    let waker = ui.waker();
    std::thread::spawn(move || {
        let job_tx = tx.clone();
        let job_waker = waker.clone();
        let job_repo = repo.clone();
        let job_program = program.clone();
        let job_asset_name = asset_name.clone();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || -> Result<String, String> {
            let out = stackcore::discovery::add_source(&job_repo, if asset == 0 { None } else { Some(asset) });
            if out.get("ok").and_then(Value::as_bool) != Some(true) {
                return Err(out["error"].as_str().unwrap_or("加入更新源失败").to_string());
            }
            let id = out["id"].as_str().unwrap_or("").to_string();
            let _ = job_tx.send(Msg::InstallProgress { repo: job_repo.clone(), source_id: id.clone(), step: 1, message: format!("正在下载 {}…", job_asset_name) });
            job_waker.wake();
            match stackcore::features::download_update(&id) {
                Err(e) => return Err(format!("下载失败：{e}")),
                Ok(v) if v.get("ok").and_then(Value::as_bool) == Some(false) => {
                    return Err(v.get("message").and_then(Value::as_str).unwrap_or("安装包校验未通过").to_string());
                }
                Ok(_) => {}
            }
            let _ = job_tx.send(Msg::InstallProgress { repo: job_repo.clone(), source_id: id.clone(), step: 3, message: "下载与校验完成，正在准备安装…".into() });
            job_waker.wake();
            let phase_tx = job_tx.clone();
            let phase_waker = job_waker.clone();
            let phase_repo = job_repo.clone();
            let v = stackcore::features::run_upgrade_with_phase(&id, false, |phase| {
                let msg = match phase {
                    "preparing" => "正在准备安装：校验安装包、关闭占用程序并创建快照…",
                    "installer" => "正在运行安装程序。如弹出权限确认或安装向导，请完成确认；结束后这里会自动显示结果。",
                    "finalizing" => "安装程序已结束，正在刷新已安装软件并记录结果…",
                    _ => "",
                };
                if !msg.is_empty() {
                    let _ = phase_tx.send(Msg::InstallProgress { repo: phase_repo.clone(), source_id: String::new(), step: 3, message: msg.to_string() });
                    phase_waker.wake();
                }
            })?;
            if v.get("ok").and_then(Value::as_bool) == Some(false) {
                return Err(v.get("error").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("安装失败").to_string());
            }
            let restart = v.get("restart").and_then(Value::as_bool).unwrap_or(false);
            if restart { Ok(format!("{} 已安装，需要重启后生效", job_program)) } else { Ok(format!("{} 已安装完成", job_program)) }
        }));
        let result = match result {
            Ok(r) => r,
            Err(_) => Err("安装过程出现异常，请重试".to_string()),
        };
        let _ = tx.send(Msg::InstallDone { repo, program, result });
        waker.wake();
    });
}

const INSTALL_STEPS: [&str; 5] = ["加入更新源", "下载安装包", "校验安装包", "运行安装程序", "完成"];

/// 返回 0 无动作 / 1 重试安装 / 2 查看全部软件。
fn install_panel(app: &AppState, ui: &mut Ui<'_>, repo: &str) -> u8 {
    let d = &app.discover;
    if d.install_status == 0 || !d.install_repo.eq_ignore_ascii_case(repo) { return 0; }
    let status = d.install_status;
    let running = status == 1;
    let ok = status == 2;
    let failed = status == 3;
    let effective = d.install_step.min(4) as usize;
    let t = ui.theme();
    let mut action = 0u8;
    let title = if running { format!("正在安装 {}", d.install_program) }
        else if ok { format!("{} 安装完成", d.install_program) }
        else { format!("{} 安装未完成", d.install_program) };
    let elapsed = if running { d.install_started.map(|t0| t0.elapsed()) } else { d.install_elapsed };
    let note = elapsed.map(|e| format!("已用时 {}", fmt_elapsed(e))).unwrap_or_default();
    crate::pages::card(ui, &title, &note, |ui| {
        ui.row().w_fill().gap(6.0).items_center().children(|ui| {
            for (i, label) in INSTALL_STEPS.iter().enumerate() {
                let done = ok || i < effective;
                let active = running && i == effective;
                let failed_here = failed && i == effective;
                let (bg, fg) = if failed_here {
                    super::tag_colors(&t, Tone::Danger)
                } else if done {
                    (super::signal_soft(&t), super::signal_ink(&t))
                } else if active {
                    (t.accent, t.accent_foreground)
                } else {
                    (super::surface3(&t), t.muted_foreground)
                };
                ui.container(Style::row().gap(5.0).items_center().px(9.0).py(4.0).rounded(999.0).bg(bg)).children(|ui| {
                    if failed_here { let _ = ui.icon(IconName::Warning).size(12.0).text_color(fg); }
                    else if done { let _ = ui.icon(IconName::Check).size(12.0).text_color(fg); }
                    else { let _ = ui.text(format!("{}", i + 1)).text_size(11.0).mono().text_color(fg); }
                    ui.text(*label).text_size(12.0).text_color(fg);
                });
            }
        });
        if running && effective <= 2 {
            let ratio = (d.install_percent.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0) as f32;
            ui.container(Style::row().w_fill().h(6.0).rounded(3.0).bg(super::surface3(&t))).children(|ui| {
                ui.container(Style::row().w(cpui::Sizing::Percent(ratio)).h(6.0).rounded(3.0).bg(t.accent));
            });
            if effective == 1 {
                let mut info = format!("已下载 {}", stackcore::util::human_size(d.install_downloaded));
                if let Some(total) = d.install_total.filter(|v| *v > 0) { info.push_str(&format!(" / {}", stackcore::util::human_size(total))); }
                if let Some(p) = d.install_percent { info.push_str(&format!(" · {:.0}%", p)); }
                ui.text(info).text_size(12.0).mono().muted();
            }
        }
        if running {
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                let _ = ui.spinner();
                ui.text(super::wrap_long(&d.install_message)).text_size(12.5).w_fill();
            });
            if effective == 3 {
                ui.text("这一步取决于安装包大小与安装程序，可能需要几十秒到几分钟。不要关闭本窗口；安装结束后会自动显示结果。").text_sm().muted();
            }
        } else if ok {
            ui.text(super::wrap_long(if d.install_message.is_empty() { "安装完成" } else { &d.install_message })).text_size(13.0).text_color(super::signal_ink(&t));
        } else if failed {
            ui.alert(&d.install_error).danger().title("安装失败");
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                if ui.button("重试安装").primary().icon(IconName::Refresh).clicked() { action = 1; }
                if ui.button("前往 Releases 下载").outline().icon(IconName::ExternalLink).clicked() { stackcore::util::open_url(&format!("https://github.com/{}/releases/latest", d.install_repo)); }
                ui.text("可以检查网络或权限设置后重试；弹出权限确认时请选择允许。").text_sm().muted();
            });
        }
        if ok {
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                if ui.button("查看全部软件").outline().icon(IconName::ArrowRight).clicked() { action = 2; }
                if ui.button("打开发布页").outline().icon(IconName::ExternalLink).clicked() { stackcore::util::open_url(&format!("https://github.com/{}/releases/latest", d.install_repo)); }
                ui.text("已刷新已安装软件列表。").text_sm().muted();
            });
        }
    });
    action
}

fn install_banner(app: &mut AppState, ui: &mut Ui<'_>) {
    if app.discover.install_repo.is_empty() || app.discover.install_status == 0 { return; }
    let (status, program, message, error, repo) = {
        let d = &app.discover;
        (d.install_status, d.install_program.clone(), d.install_message.clone(), d.install_error.clone(), d.install_repo.clone())
    };
    let running = status == 1;
    let ok = status == 2;
    let t = ui.theme();
    let text = if running { format!("正在安装 {}：{}", program, message) }
        else if ok { format!("{} 已安装完成", program) }
        else { format!("{} 安装未完成：{}", program, error) };
    let mut open = false;
    ui.container(Style::row().w_fill().gap(10.0).items_center().px(14.0).py(10.0).rounded(12.0).bg(t.surface).border(1.0, t.border)).children(|ui| {
        if running { let _ = ui.spinner(); }
        else { let _ = ui.icon(if ok { IconName::Check } else { IconName::Warning }).size(16.0).text_color(if ok { super::signal_ink(&t) } else { t.muted_foreground }); }
        ui.text(super::wrap_long(&text)).text_size(12.5).w_fill();
        if ui.button("查看安装进度").outline().small().clicked() { open = true; }
    });
    if running { ui.request_repaint_after(Duration::from_millis(300)); }
    if open {
        let tx = app.tx.clone();
        open_detail(ui, &tx, &mut app.discover, &repo);
    }
}

fn detail_ui(app: &mut AppState, ui: &mut Ui<'_>) {
    let item = match app.discover.detail.clone() { Some(it) => it, None => return };
    let repo = item.repo.clone();
    if app.discover.installing {
        if app.discover.install_repo.eq_ignore_ascii_case(&repo) && !app.discover.install_source_id.is_empty() {
            let v = stackcore::features::download_progress(&app.discover.install_source_id);
            let phase = v.get("phase").and_then(Value::as_str).unwrap_or("").to_string();
            app.discover.install_phase = phase.clone();
            app.discover.install_downloaded = v.get("downloaded").and_then(Value::as_u64).unwrap_or(0);
            app.discover.install_total = v.get("total").and_then(Value::as_u64);
            app.discover.install_percent = v.get("percent").and_then(Value::as_f64);
            if app.discover.install_step == 1 && phase == "verifying" {
                app.discover.install_step = 2;
                app.discover.install_message = "正在校验安装包的 SHA-256 摘要与 Windows 数字签名…".into();
            }
        }
        ui.request_repaint_after(Duration::from_millis(200));
    }
    let installed = installed_version(app, &item);
    let in_source = in_sources(app, &repo);
    let saved = app.discover.saved(&repo);
    let install_label = if app.discover.installing && app.discover.install_repo.eq_ignore_ascii_case(&repo) {
        match app.discover.install_step {
            1 => match app.discover.install_percent { Some(p) => format!("安装中 · 下载 {:.0}%", p), None => "安装中 · 下载".to_string() },
            2 => "安装中 · 校验".to_string(),
            3 => "安装中 · 安装".to_string(),
            _ => "安装中…".to_string(),
        }
    } else if app.discover.installing { "正在安装其他软件…".to_string() }
    else if installed.is_some() { "重新安装".to_string() } else { "安装".to_string() };
    page_header(ui, "发现 · GitHub Release", &item.program, "从仓库摘要、发布说明到安装包和校验，把「装不装、装哪个、从哪下」放在同一页里说清楚。", |ui| {
        if ui.button("返回发现").icon(IconName::ArrowLeft).clicked() {
            app.discover.detail = None;
            app.discover.detail_repo.clear();
        }
        if ui.button("仓库直达").icon(IconName::ExternalLink).clicked() {
            stackcore::util::open_url(&format!("https://github.com/{}", repo));
        }
        if ui.button(if in_source { "重新写入更新源" } else { "加入更新源" }).icon(IconName::Plus)
            .disabled(app.discover.busy || app.discover.installing || item.assets.is_empty())
            .clicked()
        {
            let repo2 = repo.clone();
            let asset = app.discover.selected_asset;
            app.discover.busy = true;
            crate::spawn_job(ui, &app.tx, move || {
                let out = stackcore::discovery::add_source(&repo2, if asset == 0 { None } else { Some(asset) });
                if out.get("ok").and_then(Value::as_bool) == Some(true) {
                    Msg::Done(Ok(format!("已加入更新源：{} · {}", repo2, out["asset"].as_str().unwrap_or(""))))
                } else {
                    Msg::Done(Err(out["error"].as_str().unwrap_or("加入更新源失败").to_string()))
                }
            });
        }
        if ui.button(&install_label).primary().icon(IconName::Download)
            .disabled(app.discover.installing || item.assets.is_empty())
            .loading(app.discover.installing)
            .clicked()
        {
            let asset = app.discover.selected_asset;
            let asset_name = item.assets.iter().find(|a| a.id == asset).map(|a| a.name.clone())
                .unwrap_or_else(|| format!("{} 安装包", item.program));
            start_install(ui, app, repo.clone(), asset, item.program.clone(), asset_name);
        }
    });

    match install_panel(app, ui, &repo) {
        1 => {
            let asset = app.discover.install_asset;
            let program = app.discover.install_program.clone();
            let asset_name = app.discover.install_asset_name.clone();
            start_install(ui, app, repo.clone(), asset, program, asset_name);
        }
        2 => app.page = Page::All,
        _ => {}
    }

    // 顶部概览：图标 + 标题/标签 + 仓库/许可/平台/类别 + 五列统计
    {
        let t = ui.theme();
        let tone: &str = if item.tone.is_empty() { "green" } else { item.tone.as_str() };
        let (cover_bg, cover_fg) = cover_colors(&t, tone);
        let category = item.topics.first().map(|tp| topic_label(tp)).unwrap_or("开源");
        let license = if item.license.is_empty() { "—" } else { item.license.as_str() };
        let latest = if item.latest_version.is_empty() { "—".to_string() } else { item.latest_version.clone() };
        let date_short: String = item.release_date.chars().take(10).collect();
        let date_short = if date_short.is_empty() { "—".to_string() } else { date_short };
        let rec_asset = item.assets.iter().find(|a| a.recommended)
            .or_else(|| item.assets.iter().find(|a| a.id == app.discover.selected_asset))
            .or_else(|| item.assets.first());
        let rec_size = match rec_asset {
            Some(a) if a.size > 0 => stackcore::util::human_size(a.size),
            _ => "—".to_string(),
        };
        let stats: [(&str, String); 5] = [
            ("Stars", stars_text(item.stars)),
            ("最新稳定版", latest),
            ("推荐安装包大小", rec_size),
            ("发布日期", date_short),
            ("发布资产", item.assets.len().to_string()),
        ];
        let hero_style = Style::column().w_fill().px(20.0).py(18.0).gap(0.0)
            .bg_gradient(cpui::Gradient::linear(135.0, super::signal_wash_top(&t), t.surface))
            .border(1.0, super::signal_border(&t)).rounded(14.0);
        ui.container(hero_style).children(|ui| {
            ui.row().w_fill().gap(16.0).items_start().children(|ui| {
                ui.container(Style::row().w(86.0).h(86.0).center().rounded(22.0).bg(cover_bg).border(1.0, cover_bg))
                    .children(|ui| { let _ = ui.icon(tag_icon(&item)).size(40.0).text_color(cover_fg); });
                ui.column().w_fill().gap(0.0).children(|ui| {
                    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                        ui.text(&item.program).font_semibold().text_size(23.0).text_color(t.foreground);
                        tag(ui, "GitHub Release", Tone::Github);
                        if let Some(v) = &installed { tag(ui, format!("已装 {}", v), Tone::Ok); }
                        if item.prerelease { tag(ui, "预发布", Tone::Warn); }
                        if in_source { tag(ui, "已在更新源", Tone::Ok); }
                    });
                    ui.container(Style::row().w_fill().pt(3.0)).children(|ui| {
                        ui.text(super::wrap_long(&format!("{} · {} · Windows x64 · {}", item.repo, license, category)))
                            .text_size(12.0).mono().muted().w_fill();
                    });
                    ui.container(Style::row().w_fill().pt(8.0)).children(|ui| {
                        ui.text(super::wrap_long(&item.description)).text_size(13.0).text_color(super::ink2(&t)).w_fill();
                    });
                    ui.row().w_fill().gap(18.0).pt(12.0).items_start().children(|ui| {
                        for (label, value) in &stats {
                            ui.column().gap(1.0).children(|ui| {
                                ui.text(value.as_str()).font_semibold().text_size(16.0).text_color(t.foreground);
                                ui.text(*label).text_size(11.5).muted();
                            });
                        }
                    });
                });
            });
        });
    }

    ui.row().w_fill().gap(14.0).items_start().children(|ui| {
        // 左列
        ui.column().w_fill().gap(14.0).children(|ui| {
            crate::pages::card(ui, &format!("{} 更新了什么", if item.latest_version.is_empty() { "最新发布".to_string() } else { item.latest_version.clone() }),
                if item.release_date.is_empty() { "来自 GitHub Release" } else { &item.release_date }, |ui| {
                let notes = if item.release_notes.trim().is_empty() { item.description.clone() } else { item.release_notes.clone() };
                let notes: String = notes.chars().take(4000).collect();
                ui.column().w_fill().gap(4.0).children(|ui| {
                    let mut in_comment = false;
                    for line in notes.lines().take(80) {
                        let mut l = line.trim().to_string();
                        if l.contains("<!--") { in_comment = true; }
                        if in_comment { if l.contains("-->") { in_comment = false; } continue; }
                        if l.is_empty() { ui.spacer(); continue; }
                        let bullet = l.starts_with("- ") || l.starts_with("* ") || l.starts_with("+ ");
                        let header = l.starts_with('#');
                        l = l.trim_start_matches('#').trim_start_matches('-').trim_start_matches('*').trim_start_matches('+').trim().replace("**", "").replace('`', "").to_string();
                        if l.is_empty() { continue; }
                        if header { ui.text(l).font_semibold().text_size(13.0); }
                        else if bullet { ui.text(format!("• {}", l)).text_sm().w_fill(); }
                        else { ui.text(l).text_sm().w_fill(); }
                    }
                });
                if !item.html_url.is_empty() {
                    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                        if ui.button("在 GitHub 看完整发布说明").link().icon(IconName::ExternalLink).clicked() {
                            stackcore::util::open_url(&item.html_url);
                        }
                        ui.text("发布说明来自仓库 Release，不改写原文").text_sm().muted();
                    });
                }
            });

            crate::pages::card(ui, "选择安装包", "本机 Windows x64，已默认勾选推荐资产", |ui| {
                if item.assets.is_empty() {
                    ui.text("这个发布没有可下载的资产。").text_sm().muted();
                    return;
                }
                let mut assets = item.assets.clone();
                assets.sort_by_key(|a| (!a.recommended, a.platform != "windows", a.name.clone()));
                let mut selected = app.discover.selected_asset;
                for a in &assets {
                    ui.key(a.id, |ui| {
                        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                            ui.radio(&mut selected, a.id, &a.name);
                            if a.recommended { ui.badge("推荐").success(); }
                            ui.badge(if a.platform == "windows" { "Windows" } else { &a.platform });
                            if a.arch != "any" { ui.badge(&a.arch); }
                            if a.sha256.is_empty() { ui.badge("缺摘要").warning(); } else { ui.badge("有 SHA-256").success(); }
                            ui.spacer();
                            ui.text(stackcore::util::human_size(a.size)).text_sm().mono().muted();
                        });
                    });
                }
                if selected != app.discover.selected_asset && !app.discover.installing {
                    app.discover.selected_asset = selected;
                }
            });

            crate::pages::card(ui, "历史版本", "先选版本，再看对应的资产与说明", |ui| {
                let t = ui.theme();
                let ver = if item.tag.is_empty() { format!("v{}", item.latest_version) } else { item.tag.clone() };
                let date_short: String = item.release_date.chars().take(10).collect();
                let note = match (date_short.is_empty(), item.prerelease) {
                    (true, true) => "预发布 · 当前仅展示最新发布的资产与说明".to_string(),
                    (true, false) => "稳定版 · 当前仅展示最新发布的资产与说明".to_string(),
                    (false, true) => format!("{} · 预发布 · 当前仅展示最新发布的资产与说明", date_short),
                    (false, false) => format!("{} · 稳定版 · 当前仅展示最新发布的资产与说明", date_short),
                };
                ui.row().w_fill().gap(10.0).items_center().children(|ui| {
                    ui.column().w_fill().gap(1.0).children(|ui| {
                        ui.row().gap(6.0).items_center().children(|ui| {
                            tag(ui, "当前", Tone::Ok);
                            ui.text(ver.as_str()).text_size(12.0).mono().font_semibold().text_color(t.foreground);
                        });
                        ui.text(note).text_size(11.5).muted().w_fill();
                    });
                    if ui.button("全部 Releases").outline().small().icon(IconName::ExternalLink).clicked() {
                        stackcore::util::open_url(&format!("https://github.com/{}/releases", item.repo));
                    }
                });
                ui.text("历史版本列表由 GitHub Releases 提供；这里展示当前最新发布，完整记录可在 Releases 里查看。").text_sm().muted().w_fill();
            });
            let readme_sub = if item.readme_variant == "zh" { "中文 README · 只展示与安装有关的部分" } else { "仓库原文节选 · 只展示与安装有关的部分" };
            crate::pages::card(ui, "README", readme_sub, |ui| {
                let readme = if item.readme.trim().is_empty() { item.description.clone() } else { item.readme.clone() };
                let text: String = readme.chars().take(6000).collect();
                ui.scroll().w_fill().h(280.0).children(|ui| {
                    ui.column().w_fill().gap(3.0).children(|ui| {
                        for line in text.lines().take(140) {
                            let l = line.trim_end();
                            if l.trim().is_empty() { ui.spacer(); continue; }
                            if l.starts_with('#') {
                                ui.text(l.trim_start_matches('#').trim()).font_semibold();
                            } else {
                                ui.text(super::wrap_long(l)).text_size(12.0).selectable().w_fill();
                            }
                        }
                    });
                });
            });
        });

        // 右列
        ui.column().w(300.0).gap(14.0).children(|ui| {
            crate::pages::card(ui, "这个发布", "", |ui| {
                let mut open_repo = false;
                {
                    let t = ui.theme();
                    ui.container(Style::row().w_fill().gap(10.0).items_center().px(11.0).py(10.0).rounded(9.0).border(1.0, t.border).bg(t.muted))
                        .children(|ui| {
                            let _ = ui.icon(IconName::GitBranch).size(18.0).text_color(super::ink2(&t));
                            ui.column().w_fill().gap(1.0).children(|ui| {
                                ui.text(&item.repo).text_size(12.0).mono().text_color(t.foreground).truncate();
                                ui.text(format!("github.com/{}", item.repo)).text_size(11.0).muted().truncate();
                            });
                            if item.status == "ok" { tag(ui, "高置信", Tone::Ok); }
                            else if !item.error.is_empty() { tag(ui, "数据异常", Tone::Warn); }
                            else { tag(ui, "待核对", Tone::Neutral); }
                        });
                }
                if ui.button("仓库直达").link().icon(IconName::ExternalLink).clicked() { open_repo = true; }
                crate::pages::kv(ui, "许可证", if item.license.is_empty() { "—" } else { &item.license });
                crate::pages::kv(ui, "Stars", &stars_text(item.stars));
                let tag_line = if !item.tag.is_empty() { item.tag.clone() } else if !item.latest_version.is_empty() { format!("v{}", item.latest_version) } else { "—".to_string() };
                crate::pages::kv(ui, "最新标签", &tag_line);
                crate::pages::kv(ui, "发布时间", if item.release_date.is_empty() { "—" } else { &item.release_date });
                let platform_line = platform_summary(&item);
                crate::pages::kv(ui, "平台", &platform_line);
                let mut colls: Vec<String> = item.collections.iter().map(|c| collection_label(c).to_string()).collect();
                if saved { colls.push("我收进的".to_string()); }
                if !colls.is_empty() { crate::pages::kv(ui, "所在合集", &colls.join(" · ")); }
                if let Some(v) = &installed { crate::pages::kv(ui, "本地版本", v); }
                if ui.button(if saved { "移出合集" } else { "收进合集" }).outline().icon(IconName::Tag).clicked() {
                    toggle_saved(&mut app.discover, &repo);
                }
                if open_repo { stackcore::util::open_url(&format!("https://github.com/{}", repo)); }
            });
            crate::pages::card(ui, "下载与校验", "先选源，再下载", |ui| {
                let t = ui.theme();
                // 安装包摘要行：取当前选中的资产（与左列「选择安装包」联动）
                let selected = item.assets.iter().find(|a| a.id == app.discover.selected_asset)
                    .or_else(|| item.assets.iter().find(|a| a.recommended))
                    .or_else(|| item.assets.first());
                if let Some(a) = selected {
                    let tone: &str = if item.tone.is_empty() { "green" } else { item.tone.as_str() };
                    let (cover_bg, cover_fg) = cover_colors(&t, tone);
                    let kind = asset_kind(a);
                    let size_text = if a.size > 0 { stackcore::util::human_size(a.size) } else { "大小未知".to_string() };
                    ui.container(Style::row().w_fill().gap(10.0).items_start().px(12.0).py(12.0).rounded(10.0).border(1.0, t.border).bg(t.muted))
                        .children(|ui| {
                            ui.container(Style::row().w(38.0).h(38.0).center().rounded(10.0).bg(cover_bg))
                                .children(|ui| { let _ = ui.icon(tag_icon(&item)).size(19.0).text_color(cover_fg); });
                            ui.column().w_fill().gap(2.0).children(|ui| {
                                ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                                    ui.text(super::wrap_long(&a.name)).text_size(13.0).font_semibold().w_fill().truncate();
                                    if a.recommended { tag(ui, "推荐", Tone::Ok); }
                                });
                                ui.text(format!("{} · {}", kind, size_text)).text_size(11.0).mono().muted().w_fill();
                            });
                        });
                } else {
                    ui.text("这个发布没有可下载的资产。").text_sm().muted();
                }
                // 下载源行：展示当前源，就地更换（跳到网络与下载设置）
                let mirror = app.db.settings.mirror_url.trim().trim_end_matches('/').to_string();
                let source_text = if mirror.is_empty() { "直连优先；失败自动切换内置镜像".to_string() } else { format!("直连优先；失败先试 {}", mirror) };
                let mut change_source = false;
                {
                    let (ink, muted) = (super::ink2(&t), t.muted_foreground);
                    ui.row().w_fill().gap(12.0).items_center().children(|ui| {
                        ui.text("下载源").text_size(13.0).text_color(muted).w(88.0);
                        ui.text(super::wrap_long(&source_text)).text_size(13.0).text_color(ink).w_fill().selectable();
                        if ui.button("更换").link().clicked() { change_source = true; }
                    });
                }
                crate::pages::kv(ui, "镜像策略", "直连失败后依次尝试 ghproxy.chenshaowen.com、gh.monlor.com、ghproxy.io、gh-proxy.com 等镜像");
                crate::pages::kv(ui, "完整性", "SHA-256 对照 GitHub digest");
                crate::pages::kv(ui, "签名", "Windows 代码签名 · 发布者匹配");
                crate::pages::kv(ui, "读取状态", &format!("采集于 {} · {}", if item.fetched_at == 0 { "—".to_string() } else { item.fetched_at.to_string() }, if item.error.is_empty() { "正常" } else { &item.error }));
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    if ui.button("打开仓库主页").outline().small().icon(IconName::ExternalLink).clicked() {
                        stackcore::util::open_url(&format!("https://github.com/{}", item.repo));
                    }
                });
                if change_source { open_network_settings(app); }
            });
            crate::pages::card(ui, "下载并安装会做什么", "每一步都能在追踪里看到", |ui| {
                let check_color = super::signal_ink(&ui.theme());
                for line in ["下载安装包并核对 SHA-256 与 Windows 代码签名", "保存到本地仓库，重装不需要再次下载", "安装前记录快照，安装后比对变化并写入追踪", "失败时按记录回滚，可在历史与回滚里查看"] {
                    ui.row().w_fill().gap(6.0).items_center().children(|ui| { let _ = ui.icon(IconName::Check).size(13.0).text_color(check_color); ui.text(line).text_sm(); });
                }
            });
        });
    });
}

fn item_name(repo: &str) -> String {
    repo.rsplit('/').next().unwrap_or(repo).to_string()
}
