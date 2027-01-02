use cpui::{IconName, Ui};
use serde_json::Value;
use stackcore::model::Program;
use stackcore::store::{self, GithubSource, HistoryEntry};

use crate::{AppState, Msg};
use super::{Tone, panel, card, list_panel, list_toolbar_panel, detail_panel, kv, empty_state, page_header, stats_row, callout, chip, soft_row, soft_row_action, tag, format_time};

#[derive(Default)]
pub struct SoftwareState { pub query: String, pub selected: Option<String>, pub filter: u8, pub sort_desc: bool }
#[derive(Default)]
pub struct UpdatesState {
    pub query: String,
    pub show_all: bool,
    pub show_filter_hint: bool,
    pub busy: bool,
    /// 正在核对更新源（右上角「重新核对」/「核对更新」）。
    pub checking: bool,
    /// 单条升级或下载任务：运行标记、对应更新源 ID 与卡片标题。
    pub task_running: bool,
    pub task_id: String,
    pub task_title: String,
    pub kind_filter: u8,
    pub selected: std::collections::HashSet<String>,
    pub manual_order: Vec<String>,
    pub selection_ready: bool,
    pub sort: u8,
    pub detail_key: Option<String>,
    pub batch_request: bool,
    pub batch_running: bool,
    pub batch_done: usize,
    pub batch_total: usize,
    pub batch_current: String,
    pub batch_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub row_progress: std::collections::HashMap<String, (bool, String)>,
    pub running_key: Option<String>,
    pub last_summary: Option<String>,
    pub confirm_batch: bool,
    /// 批量确认框选项：失败即停、装完自动重启电脑，默认都关闭。
    pub batch_fail_fast: bool,
    pub batch_auto_restart: bool,
    /// 本次批量实际采用的选项，结果对话框按它同步显示。
    pub batch_run_fail_fast: bool,
    pub batch_run_auto_restart: bool,
    /// 当前「发布说明与资产」对话框对应的更新行 key。
    pub release_key: Option<String>,
    pub pending_upgrade: Option<(String, String, String, String, String)>,
    pub result_shown: bool,
    /// 下一次在确认弹窗停留期间刷新所涉及更新源的时间。
    pub dialog_refresh_at: Option<std::time::Instant>,
}
#[derive(Default)]
pub struct HistoryState { pub query: String, pub selected: Option<String>, pub filter: u8, pub pending_rollback: Option<String> }
#[derive(Default)]
pub struct ActivityState { pub query: String, pub kind: String, pub fail_only: bool, pub log_open: Option<String> }

fn prov_tag(p: &Program) -> Option<(&'static str, Tone)> {
    match p.provenance {
        Some(stackcore::model::Provenance::Github) => Some(("GitHub", Tone::Github)),
        Some(stackcore::model::Provenance::Msi) => Some(("MSI", Tone::Msi)),
        Some(stackcore::model::Provenance::Store) => Some(("商店", Tone::Store)),
        Some(stackcore::model::Provenance::Winget) => Some(("winget", Tone::Winget)),
        _ => None,
    }
}

/// 单行文本截断：超过 max_chars 个字符时保留前半段并加省略号。
fn shorten_text(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars { return s.to_string(); }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = s.chars().take(keep).collect();
    out.push('…');
    out
}

/// 固定最大宽度的版本标签，长版本号在列内省略而不是把整行挤到换行。
fn fit_version_chip(ui: &mut Ui<'_>, text: &str, update: bool) {
    let t = ui.theme();
    let (bg, fg) = if update { super::tag_colors(&t, Tone::Ok) } else { (super::surface3(&t), super::ink2(&t)) };
    ui.container(cpui::Style::row().px(7.0).py(1.0).rounded(5.0).bg(bg).max_w(158.0).overflow_hidden())
        .children(|ui| {
            let txt = ui.text(text).text_size(12.0).mono().text_color(fg).tabular_nums(true).truncate();
            if update { txt.font_semibold(); }
        });
}

/// 列表行标签：单行显示，容器不换行、收缩优先级低于标题文字。
fn fit_tag(ui: &mut Ui<'_>, text: &str, tone: Tone) {
    let t = ui.theme();
    let (bg, fg) = super::tag_colors(&t, tone);
    ui.container(cpui::Style::row().px(7.0).py(2.0).rounded(5.0).bg(bg).layout_priority(1.0))
        .children(|ui| { ui.text(text).text_size(11.0).font_medium().text_color(fg).truncate(); });
}

struct SoftData {
    id: String, name: String, version: String, latest: Option<String>, sub: String,
    prov: Option<(&'static str, Tone)>, traced: bool, running: bool, location: String,
    publisher: String, uninstall: String, quiet_uninstall: String, registry: String,
    size: u64, install_date: String, repo: Option<String>,
}

pub fn software_ui(app: &mut AppState, ui: &mut Ui<'_>) {
    page_header(ui, "程序清单", "全部软件",
        "本机已安装的程序、版本和来源都在这里。选一行看详情，更新或卸载都从这里走。",
        |ui| {
            if ui.button("核对更新").outline().icon(IconName::Sync).loading(app.updates.checking).disabled(app.updates.busy).clicked() {
                app.updates.busy = true;
                app.updates.checking = true;
                crate::spawn_job(ui, &app.tx, || match check_all_sources() { Ok(text) => Msg::Done(Ok(text)), Err(e) => Msg::Done(Err(e)) });
            }
            if ui.button("添加更新源").outline().icon(IconName::Plus).clicked() { app.page = crate::Page::Sources; }
        });
    if app.loading && app.programs.is_empty() {
        super::loading_skeleton(ui, "正在读取已安装程序…", 8);
        return;
    }
    let (gh, web, wg, ch, sk) = crate::update_counts(&app.db);
    let up = gh + web + wg + ch + sk;
    let untraced = app.programs.iter().filter(|p| !p.traced).count();
    let repo_bytes: u64 = app.repo.iter().map(|r| r.size).sum();
    stats_row(ui, &[
        ("已安装程序", app.programs.len().to_string(), "来自本机注册表与安装登记".into(), false),
        ("可更新", up.to_string(), format!("GitHub {} · 网页 {} · Winget {} · Choco {} · Scoop {}", gh, web, wg, ch, sk), true),
        ("卸载后可能留残留", untraced.to_string(), "未做安装追踪".into(), false),
        ("本地安装包仓库", format!("{} 个", app.repo.len()), format!("占 {}，断网也能重装", stackcore::util::human_size(repo_bytes)), false),
    ]);

    let total = app.programs.len();
    let mut rows: Vec<SoftData> = Vec::new();
    let q = app.software.query.trim().to_lowercase();
    for p in &app.programs {
        let latest = app.latest_versions.get(&p.id).cloned();
        if !super::app_matches_filter(p, app.software.filter) { continue; }
        if !q.is_empty() && !p.name.to_lowercase().contains(&q) && !p.publisher.to_lowercase().contains(&q) && !p.install_location.to_lowercase().contains(&q) && !p.version.to_lowercase().contains(&q) { continue; }
        rows.push(SoftData {
            id: p.id.clone(), name: p.name.clone(), version: p.version.clone(), latest,
            sub: format!("{} · {} · {}", if p.publisher.is_empty() { "发布者未知" } else { &p.publisher },
                if p.size_kb > 0 { stackcore::util::human_size(p.size_kb * 1024) } else { "—".to_string() },
                if p.install_location.is_empty() { "安装位置未登记" } else { &p.install_location }),
            prov: prov_tag(p), traced: p.traced, running: p.running, location: p.install_location.clone(),
            publisher: p.publisher.clone(), uninstall: p.uninstall_string.clone(), quiet_uninstall: p.quiet_uninstall_string.clone(),
            registry: p.registry_key.clone(), size: p.size_kb * 1024, install_date: p.install_date.clone(), repo: p.repo.clone(),
        });
    }
    rows.sort_by(|a, b| {
        let ord = a.name.to_lowercase().cmp(&b.name.to_lowercase());
        if app.software.sort_desc { ord.reverse() } else { ord }
    });
    let cat_count = |f: u8| app.programs.iter().filter(|p| super::app_category(p) == f).count();
    let recent_n = app.programs.iter().filter(|p| super::is_recent_install(p)).count();
    let chips: [(&str, u8, usize); 5] = [
        ("应用程序", 0, cat_count(0)), ("系统组件", 1, cat_count(1)), ("隐藏组件", 2, cat_count(2)),
        ("商店应用", 3, cat_count(3)), ("最近安装", 4, recent_n),
    ];
    ui.container(cpui::Style::row().w_fill().flex_wrap().gap(10.0).items_center()).children(|ui| {
        ui.container(cpui::Style::row().w(420.0)).children(|ui| {
            let search = ui.text_input(&mut app.software.query).w_fill().placeholder("按名称、发布者、安装路径搜索").icon(IconName::Search).clearable().response();
            if app.focus_search { app.focus_search = false; ui.focus(&search); }
            if app.software.query.is_empty() && !search.focused() { crate::search_kbd(ui); }
        });
        for (label, f, count) in chips {
            if super::chip_tab(ui, label, count, app.software.filter == f) { app.software.filter = f; }
        }
        ui.spacer();
        if ui.button("排序").ghost().small().icon_only().icon(IconName::Filter)
            .tooltip(if app.software.sort_desc { "按名称排序：Z→A（点击切换）" } else { "按名称排序：A→Z（点击切换）" }).clicked()
        {
            app.software.sort_desc = !app.software.sort_desc;
        }
        if ui.button("刷新").ghost().small().icon_only().icon(IconName::Refresh).tooltip("刷新清单").clicked() {
            stackcore::inventory::invalidate_cache(); app.need_reload = true;
        }
    });

    let mut selected = app.software.selected.clone();
    let filtered_ids: std::collections::HashSet<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    if selected.as_deref().map(|id| !filtered_ids.contains(id)).unwrap_or(true) {
        selected = rows.first().map(|r| r.id.clone());
    }
    let selected_data = selected.as_ref().and_then(|id| rows.iter().find(|r| r.id == *id)).map(|r| (
        r.name.clone(), r.publisher.clone(), r.version.clone(), r.latest.clone(), r.location.clone(),
        r.uninstall.clone(), r.registry.clone(), r.size, r.install_date.clone(), r.traced, r.running, r.prov, r.id.clone(), r.repo.clone(),
    ));

    ui.row().w_fill().gap(14.0).items_start().children(|ui| {
        ui.column().w_fill().children(|ui| {
            list_toolbar_panel(ui, &format!("共 {} 个程序，显示 {} 个", total, rows.len()), if app.software.sort_desc { "排序 名称 Z→A" } else { "排序 名称 A→Z" }, |ui| {
                if rows.is_empty() {
                    empty_state(ui, if app.programs.is_empty() && app.loading { "正在读取已安装程序…" } else { "没有匹配的程序" }, "换个关键词，或换一个筛选条件。");
                    return;
                }
                ui.scroll().w_fill().max_h(560.0).children(|ui| {
                    ui.column().w_fill().gap(0.0).children(|ui| {
                        for r in &rows {
                            let mut tags: Vec<(&str, Tone)> = Vec::new();
                            if let Some(t) = r.prov { tags.push(t); }
                            if r.running { tags.push(("运行中", Tone::Ok)); }
                            if r.latest.is_some() { tags.push(("有更新", Tone::Ok)); }
                            let ver = match &r.latest { Some(l) => format!("{} → {}", r.version, l), None => r.version.clone() };
                            let side = if r.latest.is_some() { Some(("有更新", Tone::Ok)) } else if r.traced { Some(("已追踪", Tone::Ok)) } else { Some(("已安装", Tone::Neutral)) };
                            if soft_row(ui, &r.id, IconName::Cube, &r.name, &tags, &r.sub, &ver, r.latest.is_some(), side, selected.as_deref() == Some(r.id.as_str())) {
                                selected = Some(r.id.clone());
                            }
                        }
                    });
                });
            });
        });
        ui.column().w(408.0).children(|ui| {
            if let Some((name, publisher, version, latest, location, uninstall, registry, size, install_date, traced, running, prov, id, repo)) = selected_data {
                let pub_line = format!("{} · {}", if publisher.is_empty() { "发布者未知" } else { &publisher }, if version.is_empty() { "—" } else { &version });
                let mut tags: Vec<(&str, Tone)> = Vec::new();
                if let Some((text, tone)) = prov { tags.push((text, tone)); }
                if traced { tags.push(("已做安装追踪", Tone::Ok)); }
                if running { tags.push(("正在运行", Tone::Ok)); }
                let size_text = if size > 0 { stackcore::util::human_size(size) } else { "大小未知".to_string() };
                detail_panel(ui, IconName::Cube, &name, &pub_line, &tags, |ui| {
                    if let Some(latest_v) = &latest {
                        if ui.button(format!("更新到 {}", latest_v)).primary().icon(IconName::Download).clicked() {
                            let key = find_update_key(&collect_updates(app), &name);
                            reveal_update(app, key);
                        }
                    }
                    if ui.button("卸载").danger().icon(IconName::Trash).clicked() {
                        app.uninstall.query = name.clone();
                        app.uninstall.select = Some(id.clone());
                        app.page = crate::Page::Uninstall;
                    }
                }, |ui| {
                    kv(ui, "当前版本", if version.is_empty() { "—" } else { &version });
                    kv(ui, "安装日期", if install_date.is_empty() { "—" } else { &install_date });
                    kv(ui, "发布者", if publisher.is_empty() { "—" } else { &publisher });
                    kv(ui, "安装目录", if location.is_empty() { "未登记" } else { &location });
                    kv(ui, "卸载命令", if uninstall.is_empty() { "未登记" } else { &uninstall });
                    kv(ui, "注册表项", if registry.is_empty() { "—" } else { &registry });
                    kv(ui, "大小", &size_text);
                    if let Some(repo) = &repo { kv(ui, "更新源", repo); }
                });
            } else {
                panel(ui, "", "", |ui| empty_state(ui, "还没有选中程序", "在左侧列表点一行查看程序信息。"));
            }
        });
    });
    app.software.selected = selected;
}

#[derive(Clone)]
struct UpRow {
    kind: &'static str,
    id: String,
    package_id: String,
    program: String,
    local: String,
    latest: String,
    reason: String,
    available: bool,
    prerelease: bool,
    downloaded: bool,
    release_notes: String,
    release_date: String,
    asset: String,
    repo: String,
    asset_url: String,
    asset_sha256: String,
    source_url: String,
}

fn update_program_key(program: &str, package_id: &str) -> String {
    let base = if program.trim().is_empty() { package_id } else { program };
    base.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// 版本号相同时优先选更省事、更可靠的来源。
fn update_source_priority(kind: &str) -> u8 {
    match kind { "GitHub" => 0, "Winget" => 1, "网页" => 2, "Chocolatey" => 3, _ => 4 }
}

/// Chocolatey / Scoop 只有在命令确实可用时才参与升级，避免选中后必然失败。
fn update_source_ready(kind: &str) -> bool {
    match kind {
        "Chocolatey" => stackcore::chocolatey::available(),
        "Scoop" => stackcore::scoop::available(),
        _ => true,
    }
}

fn collect_updates(app: &AppState) -> Vec<UpRow> {
    let allow_pre = app.db.settings.install_prerelease;
    let mut all: Vec<UpRow> = Vec::new();
    for s in &app.db.sources {
        if stackcore::store::is_self_text(&s.repo) || stackcore::store::is_self_text(&s.program) { continue; }
        let avail = s.status == "ok" && !s.local_version.is_empty() && !s.latest_version.is_empty()
            && stackcore::updates::is_newer(&s.local_version, &s.latest_version) && (allow_pre || !s.prerelease);
        all.push(UpRow { kind: "GitHub", id: s.id.clone(), package_id: String::new(), program: s.program.clone(),
            local: s.local_version.clone(), latest: s.latest_version.clone(),
            reason: if s.reason.is_empty() { s.status.clone() } else { s.reason.clone() }, available: avail, prerelease: s.prerelease, downloaded: s.download_ready,
            release_notes: s.release_notes.clone(), release_date: s.release_date.clone(), asset: s.asset.clone(),
            repo: s.repo.clone(), asset_url: s.asset_url.clone(), asset_sha256: s.asset_sha256.clone(),
            source_url: if s.repo.trim().is_empty() { s.asset_url.clone() } else { format!("https://github.com/{}/releases/latest", s.repo.trim()) } });
    }
    for s in &app.db.web_sources {
        if stackcore::store::is_self_text(&s.name) || stackcore::store::is_self_text(&s.program) || stackcore::store::is_self_text(&s.url) { continue; }
        let avail = !s.local_version.is_empty() && !s.latest_version.is_empty()
            && stackcore::updates::is_newer(&s.local_version, &s.latest_version);
        all.push(UpRow { kind: "网页", id: s.id.clone(), package_id: String::new(),
            program: if s.program.is_empty() { s.name.clone() } else { s.program.clone() },
            local: s.local_version.clone(), latest: s.latest_version.clone(),
            reason: if s.reason.is_empty() { s.status.clone() } else { s.reason.clone() }, available: avail, prerelease: false, downloaded: false,
            release_notes: String::new(), release_date: String::new(),
            asset: if s.asset.is_empty() { s.download_filename.clone() } else { s.asset.clone() },
            repo: String::new(),
            asset_url: if s.download_url.is_empty() { s.direct_download_url.clone() } else { s.download_url.clone() },
            asset_sha256: s.asset_sha256.clone(),
            source_url: if s.url.is_empty() { s.version_source_url.clone() } else { s.url.clone() } });
    }
    for s in &app.db.winget_sources {
        if stackcore::store::is_self_text(&s.package_id) || stackcore::store::is_self_text(&s.program) { continue; }
        let avail = s.status == "ok" && !s.local_version.is_empty() && !s.latest_version.is_empty()
            && stackcore::updates::is_newer(&s.local_version, &s.latest_version) && (allow_pre || !s.is_held());
        all.push(UpRow { kind: "Winget", id: s.id.clone(), package_id: s.package_id.clone(),
            program: if s.program.is_empty() { s.package_id.clone() } else { s.program.clone() },
            local: s.local_version.clone(), latest: s.latest_version.clone(),
            reason: if s.reason.is_empty() { s.status.clone() } else { s.reason.clone() }, available: avail, prerelease: false, downloaded: false,
            release_notes: String::new(), release_date: String::new(), asset: String::new(), repo: String::new(), asset_url: String::new(), asset_sha256: String::new(),
            source_url: match s.package_id.split_once('.') { Some((a, b)) => format!("https://winget.run/pkg/{}/{}", a, b), None => format!("https://winget.run/pkg/{}", s.package_id) } });
    }
    for s in &app.db.chocolatey_sources {
        if stackcore::store::is_self_text(&s.package_id) || stackcore::store::is_self_text(&s.program) { continue; }
        let avail = s.status == "ok" && !s.local_version.is_empty() && !s.latest_version.is_empty()
            && stackcore::updates::is_newer(&s.local_version, &s.latest_version)
            && update_source_ready("Chocolatey");
        all.push(UpRow { kind: "Chocolatey", id: s.id.clone(), package_id: s.package_id.clone(),
            program: if s.program.is_empty() { s.package_id.clone() } else { s.program.clone() },
            local: s.local_version.clone(), latest: s.latest_version.clone(),
            reason: if s.reason.is_empty() { s.status.clone() } else { s.reason.clone() }, available: avail, prerelease: false, downloaded: false,
            release_notes: String::new(), release_date: String::new(), asset: String::new(), repo: String::new(), asset_url: String::new(), asset_sha256: String::new(),
            source_url: format!("https://community.chocolatey.org/packages/{}", s.package_id) });
    }
    for s in &app.db.scoop_sources {
        if stackcore::store::is_self_text(&s.package_id) || stackcore::store::is_self_text(&s.program) { continue; }
        let avail = s.status == "ok" && !s.local_version.is_empty() && !s.latest_version.is_empty()
            && stackcore::updates::is_newer(&s.local_version, &s.latest_version)
            && update_source_ready("Scoop");
        all.push(UpRow { kind: "Scoop", id: s.id.clone(), package_id: s.package_id.clone(),
            program: if s.program.is_empty() { s.package_id.clone() } else { s.program.clone() },
            local: s.local_version.clone(), latest: s.latest_version.clone(),
            reason: if s.reason.is_empty() { s.status.clone() } else { s.reason.clone() }, available: avail, prerelease: false, downloaded: false,
            release_notes: String::new(), release_date: String::new(), asset: String::new(), repo: String::new(), asset_url: String::new(), asset_sha256: String::new(),
            source_url: format!("https://scoop.sh/#/apps?q={}", s.package_id) });
    }
    // 同一程序只保留一个可执行的更新来源：版本号最高优先；版本相同按 GitHub > Winget > 网页 > Chocolatey > Scoop。
    let mut order: Vec<String> = Vec::new();
    let mut best: std::collections::HashMap<String, UpRow> = std::collections::HashMap::new();
    for r in all {
        if !r.available { continue; }
        let key = update_program_key(&r.program, &r.package_id);
        match best.get(&key) {
            None => { order.push(key.clone()); best.insert(key, r); }
            Some(cur) => {
                let replace = match stackcore::updates::compare_version(&r.latest, &cur.latest) {
                    std::cmp::Ordering::Greater => true,
                    std::cmp::Ordering::Less => false,
                    std::cmp::Ordering::Equal => update_source_priority(r.kind) < update_source_priority(cur.kind),
                };
                if replace { best.insert(key, r); }
            }
        }
    }
    order.into_iter().filter_map(|k| best.remove(&k)).collect()
}

/// 在可更新列表里找某个已安装程序对应的更新行 key。
fn find_update_key(rows: &[UpRow], program: &str) -> Option<String> {
    let target = program.trim().to_lowercase();
    if target.is_empty() { return None; }
    rows.iter()
        .find(|r| r.available && r.program.trim().to_lowercase() == target)
        .or_else(|| rows.iter().find(|r| {
            let p = r.program.trim().to_lowercase();
            r.available && !p.is_empty() && (p.contains(&target) || target.contains(&p))
        }))
        .map(|r| format!("{}-{}", r.kind, r.id))
}

/// 跳到可更新页，并尽量选中指定更新行（清掉会挡住它的筛选条件）。
fn reveal_update(app: &mut AppState, key: Option<String>) {
    app.page = crate::Page::Updates;
    app.updates.query.clear();
    app.updates.kind_filter = 0;
    app.updates.sort = 0;
    if let Some(key) = key {
        app.updates.detail_key = Some(key.clone());
        app.updates.selected.insert(key.clone());
        if !app.updates.manual_order.contains(&key) { app.updates.manual_order.push(key); }
    } else {
        app.updates.detail_key = None;
    }
}

/// 行副标题只放来源、安装包与下载状态；本地/源上版本由右侧版本标签承担，避免重复。
fn update_row_sub(r: &UpRow) -> String {
    let pkg = if !r.package_id.is_empty() { r.package_id.as_str() }
        else if !r.program.is_empty() { r.program.as_str() }
        else { r.id.as_str() };
    match r.kind {
        "GitHub" => {
            let src = if !r.repo.is_empty() { r.repo.as_str() } else { pkg };
            let asset = if !r.asset.is_empty() { r.asset.as_str() } else { "安装包未命名" };
            format!("{} · {} · {}", src, asset, if r.downloaded { "安装包已就绪" } else { "尚未下载" })
        }
        "网页" => format!("网页源 · {} · 下载后执行追踪安装", pkg),
        _ => format!("{} 源 · {} · 由 {} 升级", r.kind, pkg, r.kind),
    }
}

pub(crate) fn check_all_sources() -> Result<String, String> {
    let db = store::load();
    let token = stackcore::features::stored_github_token();
    let mut n = 0usize;
    if !db.sources.is_empty() {
        // 限制同时核对的线程数，避免几十个网络请求同时压上来拖慢整机与界面。
        let workers = db.sources.len().min(8).max(1);
        let chunk = (db.sources.len() + workers - 1) / workers;
        let checked: Vec<GithubSource> = std::thread::scope(|scope| {
            let handles: Vec<_> = db.sources.chunks(chunk).map(|part| {
                let part: Vec<GithubSource> = part.to_vec();
                let tok = token.clone();
                scope.spawn(move || part.into_iter().map(|s| stackcore::updates::check_source(&s, tok.as_deref())).collect::<Vec<_>>())
            }).collect();
            handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
        });
        let mut fresh = store::load();
        for c in checked { if let Some(slot) = fresh.sources.iter_mut().find(|s| s.id == c.id) { *slot = c; n += 1; } }
        let _ = store::save(&fresh);
    }
    if !db.web_sources.is_empty() {
        let workers = db.web_sources.len().min(8).max(1);
        let chunk = (db.web_sources.len() + workers - 1) / workers;
        let checked: Vec<store::WebSource> = std::thread::scope(|scope| {
            let handles: Vec<_> = db.web_sources.chunks(chunk).map(|part| {
                let part: Vec<store::WebSource> = part.to_vec();
                scope.spawn(move || part.into_iter().map(|s| stackcore::web_updates::check_source(&s)).collect::<Vec<_>>())
            }).collect();
            handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
        });
        let mut fresh = store::load();
        for c in checked { if let Some(slot) = fresh.web_sources.iter_mut().find(|s| s.id == c.id) { *slot = c; n += 1; } }
        let _ = store::save(&fresh);
    }
    if !db.winget_sources.is_empty() && stackcore::winget::available() {
        let installed = stackcore::winget::list_installed().unwrap_or_default();
        let mut fresh = store::load();
        for w in fresh.winget_sources.iter_mut() {
            if let Some(row) = stackcore::winget::best_row(&installed, &w.package_id) {
                if !row.version.trim().is_empty() { w.local_version = row.version.clone(); }
                if !row.name.trim().is_empty() { w.program = row.name.clone(); }
            }
            match stackcore::winget::check_version(&w.package_id) {
                Ok(v) => { w.latest_version = v; w.status = "ok".into(); w.reason = "已核对".into(); }
                Err(e) => { w.status = "error".into(); w.reason = e; }
            }
            w.checked_at = stackcore::util::now_unix(); n += 1;
        }
        let _ = store::save(&fresh);
    }
    if !db.chocolatey_sources.is_empty() && stackcore::chocolatey::available() {
        let mut fresh = store::load();
        for c in fresh.chocolatey_sources.iter_mut() {
            match stackcore::chocolatey::check_version(&c.package_id) {
                Ok(v) => { c.latest_version = v; c.status = "ok".into(); c.reason = "已核对".into(); }
                Err(e) => { c.status = "error".into(); c.reason = e; }
            }
            c.checked_at = stackcore::util::now_unix(); n += 1;
        }
        let _ = store::save(&fresh);
    }
    if !db.scoop_sources.is_empty() && stackcore::scoop::available() {
        let mut fresh = store::load();
        for s in fresh.scoop_sources.iter_mut() {
            match stackcore::scoop::check(&s.package_id) {
                Ok((latest, _)) => { s.latest_version = latest; s.status = "ok".into(); s.reason = "已核对".into(); }
                Err(e) => { s.status = "error".into(); s.reason = e; }
            }
            s.checked_at = stackcore::util::now_unix(); n += 1;
        }
        let _ = store::save(&fresh);
    }
    Ok(format!("已核对 {} 个更新源", n))
}

/// WinGet 说“找不到可用的升级”时，以 winget list 的真实安装版本刷新源里的本地版本。
/// 返回 (本地版本, 源上最新版)；查不到已安装记录时返回 None。
fn refresh_winget_local(id: &str, package_id: &str) -> Option<(String, String)> {
    let installed = stackcore::winget::list_installed().ok()?;
    let row = stackcore::winget::best_row(&installed, package_id)?;
    let mut db = store::load();
    let s = db.winget_sources.iter_mut().find(|s| s.id == id)?;
    if !row.version.trim().is_empty() { s.local_version = row.version.clone(); }
    if !row.name.trim().is_empty() { s.program = row.name.clone(); }
    s.reason = "已核对".into();
    s.checked_at = stackcore::util::now_unix();
    let pair = (s.local_version.clone(), s.latest_version.clone());
    let _ = store::save(&db);
    Some(pair)
}

/// 升级成功后刷新源里的本地版本，避免已升级的程序下一轮仍显示可更新、再点又报“没有可用升级”。
fn mark_source_upgraded(kind: &str, id: &str, package_id: &str) {
    let now = stackcore::util::now_unix();
    let mut db = store::load();
    let mut changed = false;
    match kind {
        "Winget" => {
            if let Some(s) = db.winget_sources.iter_mut().find(|s| s.id == id) {
                let installed = stackcore::winget::list_installed().unwrap_or_default();
                if let Some(row) = stackcore::winget::best_row(&installed, package_id) {
                    if !row.version.trim().is_empty() { s.local_version = row.version.clone(); }
                    if !row.name.trim().is_empty() { s.program = row.name.clone(); }
                } else if !s.latest_version.trim().is_empty() {
                    s.local_version = s.latest_version.clone();
                }
                s.status = "ok".into();
                s.reason = "已核对".into();
                s.held_version.clear();
                s.checked_at = now;
                changed = true;
            }
        }
        "GitHub" => {
            if let Some(s) = db.sources.iter_mut().find(|s| s.id == id) {
                if !s.latest_version.trim().is_empty() { s.local_version = s.latest_version.clone(); }
                s.checked_at = now;
                changed = true;
            }
        }
        "网页" => {
            if let Some(s) = db.web_sources.iter_mut().find(|s| s.id == id) {
                if !s.latest_version.trim().is_empty() { s.local_version = s.latest_version.clone(); }
                changed = true;
            }
        }
        "Chocolatey" => {
            if let Some(s) = db.chocolatey_sources.iter_mut().find(|s| s.id == id) {
                if !s.latest_version.trim().is_empty() { s.local_version = s.latest_version.clone(); }
                s.checked_at = now;
                changed = true;
            }
        }
        "Scoop" => {
            if let Some(s) = db.scoop_sources.iter_mut().find(|s| s.id == id) {
                if !s.latest_version.trim().is_empty() { s.local_version = s.latest_version.clone(); }
                s.checked_at = now;
                changed = true;
            }
        }
        _ => {}
    }
    if changed { let _ = store::save(&db); }
}

fn is_winget_no_update(e: &str) -> bool {
    let l = e.to_lowercase();
    l.contains("没有可用的升级") || l.contains("找不到可用的升级") || l.contains("no applicable update") || l.contains("配置的源中没有可用的较新的包版本")
}

/// 弹窗停留期间按 key 刷新指定更新源的最新版本与下载信息；只处理弹窗涉及的来源，忽略单个来源的临时网络错误。
fn refresh_update_rows(keys: &[String]) -> Result<String, String> {
    let mut db = store::load();
    let token = stackcore::features::stored_github_token();
    let installed = if keys.iter().any(|k| k.starts_with("Winget-")) { stackcore::winget::list_installed().unwrap_or_default() } else { Vec::new() };
    let now = stackcore::util::now_unix();
    let mut changed = false;
    for key in keys {
        let Some((kind, id)) = key.split_once('-') else { continue; };
        match kind {
            "GitHub" => {
                if let Some(src) = db.sources.iter().find(|s| s.id == id).cloned() {
                    let checked = stackcore::updates::check_source(&src, token.as_deref());
                    if let Some(slot) = db.sources.iter_mut().find(|s| s.id == id) { *slot = checked; changed = true; }
                }
            }
            "Winget" => {
                let Some(src) = db.winget_sources.iter().find(|s| s.id == id).cloned() else { continue; };
                if let Some(row) = stackcore::winget::best_row(&installed, &src.package_id) {
                    if let Some(slot) = db.winget_sources.iter_mut().find(|s| s.id == id) {
                        if !row.version.trim().is_empty() { slot.local_version = row.version.clone(); }
                        if !row.name.trim().is_empty() { slot.program = row.name.clone(); }
                        changed = true;
                    }
                }
                if let Ok(v) = stackcore::winget::check_version(&src.package_id) {
                    if let Some(slot) = db.winget_sources.iter_mut().find(|s| s.id == id) {
                        slot.latest_version = v; slot.status = "ok".into(); slot.reason = "已核对".into(); slot.checked_at = now; changed = true;
                    }
                }
            }
            "网页" => {
                if let Some(src) = db.web_sources.iter().find(|s| s.id == id).cloned() {
                    let checked = stackcore::web_updates::check_source(&src);
                    if checked.status != "error" {
                        if let Some(slot) = db.web_sources.iter_mut().find(|s| s.id == id) { *slot = checked; changed = true; }
                    }
                }
            }
            "Chocolatey" => {
                if let Some(src) = db.chocolatey_sources.iter().find(|s| s.id == id).cloned() {
                    if let Ok(v) = stackcore::chocolatey::check_version(&src.package_id) {
                        if let Some(slot) = db.chocolatey_sources.iter_mut().find(|s| s.id == id) { slot.latest_version = v; slot.status = "ok".into(); slot.reason = "已核对".into(); slot.checked_at = now; changed = true; }
                    }
                }
            }
            "Scoop" => {
                if let Some(src) = db.scoop_sources.iter().find(|s| s.id == id).cloned() {
                    if let Ok((latest, _)) = stackcore::scoop::check(&src.package_id) {
                        if let Some(slot) = db.scoop_sources.iter_mut().find(|s| s.id == id) { slot.latest_version = latest; slot.status = "ok".into(); slot.reason = "已核对".into(); slot.checked_at = now; changed = true; }
                    }
                }
            }
            _ => {}
        }
    }
    if changed { store::save(&db)?; }
    Ok(String::new())
}

pub(crate) fn upgrade_row(kind: &str, id: &str, package_id: &str) -> Result<String, String> {
    let result = match kind {
        "GitHub" => {
            stackcore::features::download_update(id)?;
            let v = stackcore::features::run_upgrade(id, false)?;
            if v.get("ok").and_then(Value::as_bool) == Some(false) {
                Err(v.get("error").and_then(Value::as_str).unwrap_or("升级失败").to_string())
            } else { Ok(v.get("message").and_then(Value::as_str).unwrap_or("升级已完成").to_string()) }
        }
        "网页" => {
            let db = store::load();
            let src = db.web_sources.iter().find(|s| s.id == id).cloned().ok_or("找不到网页更新源")?;
            // 下载前刷新版本与下载地址，避免弹窗停留期间远端发新版却仍安装缓存旧版本。
            let refreshed = stackcore::web_updates::check_source(&src);
            let src = if refreshed.status != "error" {
                let mut db2 = store::load();
                if let Some(slot) = db2.web_sources.iter_mut().find(|s| s.id == id) { *slot = refreshed.clone(); }
                let _ = store::save(&db2);
                refreshed
            } else { src };
            stackcore::web_updates::download(&src)?;
            let v = stackcore::web_updates::install_downloaded(id)?;
            Ok(v.get("message").and_then(Value::as_str).unwrap_or("升级已完成").to_string())
        }
        "Winget" => {
            let mode = store::load().winget_sources.iter().find(|s| s.id == id).map(|s| s.upgrade_mode.clone()).unwrap_or_default();
            match stackcore::winget::upgrade_with_mode(package_id, &mode) {
                Ok(text) => {
                    // 引导安装器退出码 0 不等于版本真的变了：部分软件只更新自己的更新服务，实际装什么版本由厂商通道决定（分批推送时仍装回旧版）。
                    // 以 winget list 的实测版本为准，没变化就不算成功，并暂不重复提醒这一目标版本。
                    match refresh_winget_local(id, package_id) {
                        Some((local, latest)) if !local.trim().is_empty() && !latest.trim().is_empty() && stackcore::updates::is_newer(&local, &latest) => {
                            let mut db = store::load();
                            if let Some(s) = db.winget_sources.iter_mut().find(|s| s.id == id) {
                                s.held_version = latest.clone();
                                s.reason = format!("WinGet 报告可升级到 {latest}，但安装器实际装回 {local}（新版本可能还在分批推送中）；点重新核对可重试");
                                s.checked_at = stackcore::util::now_unix();
                            }
                            let _ = store::save(&db);
                            Err(format!("需手动处理：WinGet 安装程序执行成功，但升级后本机版本仍是 {local}（源上 {latest}）。实际版本由软件自己的更新服务决定，新版本可能还在分批推送中、本机尚未收到；已暂时不提示这条更新，稍后点「重新核对」可再试，或打开软件内检查更新。"))
                        }
                        _ => Ok(text),
                    }
                }
                Err(e) if is_winget_no_update(&e) => {
                    match refresh_winget_local(id, package_id) {
                        Some((local, latest)) if !local.trim().is_empty() && !latest.trim().is_empty()
                            && !stackcore::updates::is_newer(&local, &latest) => Ok("已是最新，无需升级".into()),
                        Some(_) => Err(format!("需手动处理：WinGet 报告没有可用的升级（可能安装架构不匹配，或该包不支持自动升级）；已刷新本机版本，请核对后手动更新。原始信息：{}", e.chars().take(240).collect::<String>())),
                        None => Err(format!("需手动处理：WinGet 报告没有可用的升级（可能已是最新、安装架构不匹配，或该包不支持自动升级）；请重新核对或手动更新。原始信息：{}", e.chars().take(240).collect::<String>())),
                    }
                }
                Err(e) => Err(e),
            }
        }
        "Chocolatey" => stackcore::chocolatey::upgrade(package_id),
        "Scoop" => stackcore::scoop::upgrade(package_id),
        _ => Err("未知的更新源类型".into()),
    };
    if result.is_ok() {
        mark_source_upgraded(kind, id, package_id);
    }
    result
}

fn kind_tone(kind: &str) -> Tone {
    match kind { "GitHub" => Tone::Github, "Winget" => Tone::Winget, "Chocolatey" => Tone::Msi, "Scoop" => Tone::Store, _ => Tone::Neutral }
}

fn kind_filter_num(kind: &str) -> u8 {
    match kind { "GitHub" => 1, "网页" => 2, "Winget" => 3, "Chocolatey" => 4, "Scoop" => 5, _ => 0 }
}

fn rollback_tag(state: &str) -> (&'static str, Tone) {
    match state { "available" => ("可回滚", Tone::Ok), "rolled_back" => ("已回滚", Tone::Neutral), _ => ("不可回滚", Tone::Neutral) }
}

fn short_time(ts: u64) -> String {
    let full = format_time(ts);
    full.get(5..).unwrap_or(&full).to_string()
}

/// 取 start 之后、end 之前的一段文本，找不到或为空时返回 None。
fn between<'a>(s: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let a = s.find(start)? + start.len();
    let rest = &s[a..];
    let b = rest.find(end).unwrap_or(rest.len());
    let v = rest[..b].trim();
    if v.is_empty() { None } else { Some(v) }
}

fn looks_like_version(s: &str) -> bool {
    let t = s.trim().trim_start_matches(['v', 'V']);
    if t.is_empty() || !t.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) { return false; }
    if t.to_ascii_lowercase().ends_with(".exe") { return false; }
    t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
        && t.chars().any(|c| c.is_ascii_digit())
}

fn history_versions(h: &HistoryEntry) -> (Option<String>, Option<String>) {
    let old = between(&h.detail, "旧版 ", "，").map(str::to_string)
        .or_else(|| h.undo.as_ref().map(|u| u.old_version.clone()).filter(|s| !s.is_empty()));
    let new = between(&h.detail, "新版 ", "，").map(str::to_string)
        .or_else(|| h.title.rsplit_once(" 到 ").map(|(_, v)| v.trim().to_string()).filter(|s| !s.is_empty()));
    (old, new)
}

fn history_badge(h: &HistoryEntry) -> String {
    let (old, new) = history_versions(h);
    if h.rollback_state == "rolled_back" {
        if let Some(o) = old { return o; }
    }
    if let Some(n) = new { return n; }
    if let Some(o) = old { return o; }
    h.title.split_whitespace().last().filter(|t| looks_like_version(t)).unwrap_or("").to_string()
}

fn history_title(h: &HistoryEntry) -> String {
    if h.action == "upgrade" {
        if let Some((head, _)) = h.title.rsplit_once(" 到 ") {
            if !head.trim().is_empty() { return head.trim().to_string(); }
        }
    }
    h.title.clone()
}

fn history_change_type(action: &str) -> &'static str {
    match action {
        "upgrade" => "版本升级，替换程序目录",
        "uninstall" => "卸载程序，移出程序文件",
        "capture" | "install" => "安装捕获，记录文件与注册表变化",
        "migrate" => "迁移安装目录，改写路径引用",
        "rollback" => "回滚升级到旧版本",
        "download" => "下载并校验更新包",
        "driver_install" => "安装或更新驱动",
        "driver_uninstall" => "卸载驱动包",
        "repo_import" => "导入安装包到本地仓库",
        "repo_prune" | "repo_clear" => "清理安装包仓库",
        _ => "系统操作",
    }
}

fn history_icon(action: &str) -> IconName {
    match action {
        "upgrade" | "download" => IconName::Download,
        "uninstall" => IconName::Trash,
        "capture" | "install" => IconName::FileSearch,
        "migrate" => IconName::Move,
        "rollback" => IconName::Rollback,
        "driver_install" | "driver_uninstall" => IconName::Wrench,
        "repo_import" | "repo_prune" | "repo_clear" => IconName::Archive,
        _ => IconName::History,
    }
}

fn action_label(action: &str) -> &'static str {
    match action {
        "upgrade" => "升级",
        "uninstall" => "卸载",
        "install" | "capture" => "安装捕获",
        "migrate" => "迁移",
        "rollback" => "回滚",
        "download" => "下载更新包",
        "driver_install" => "安装驱动",
        "driver_uninstall" => "卸载驱动",
        "repo_import" => "导入安装包",
        "repo_prune" | "repo_clear" => "清理仓库",
        _ => "操作",
    }
}

fn first_clause(s: &str, max_chars: usize) -> String {
    let cut = s.split(['；', '。']).next().unwrap_or(s).trim();
    shorten_text(cut, max_chars)
}

/// 活动记录的中文短句：从真实记录字段里只取能确认的部分，完整原文留在日志对话框。
fn history_brief(h: &HistoryEntry) -> String {
    let (old, new) = history_versions(h);
    match h.action.as_str() {
        "upgrade" => {
            let mut s = match (&old, &new) {
                (Some(o), Some(n)) if o != n => format!("从 {} 升到 {}", o, n),
                (_, Some(n)) => format!("升级到 {}", n),
                _ => h.title.clone(),
            };
            s.push_str(match h.result.as_str() {
                "ok" => "，旧安装包保留在仓库",
                "warn" => "，等待重启完成替换",
                _ => "，升级失败，详情见完整日志",
            });
            s
        }
        "download" => format!("{}安装包已下载{}",
            if h.program.is_empty() { String::new() } else { format!("{} ", h.program) },
            if h.result == "ok" { "并通过校验" } else { "，校验结果需要确认" }),
        "uninstall" => {
            if let Some(u) = &h.undo {
                let mut parts: Vec<String> = Vec::new();
                if !u.moved.is_empty() { parts.push(format!("移出 {} 个文件", u.moved.len())); }
                if !u.regs.is_empty() { parts.push(format!("清理 {} 条注册表", u.regs.len())); }
                if !u.created_dirs.is_empty() { parts.push(format!("{} 个目录", u.created_dirs.len())); }
                if !parts.is_empty() {
                    return format!("{}：{}", if h.result == "ok" { "已完成卸载" } else { "卸载未完成" }, parts.join("、"));
                }
            }
            if h.result == "ok" { "已完成卸载".to_string() } else { "卸载未完成，详情见完整日志".to_string() }
        }
        "migrate" => match (between(&h.detail, "搬移 ", " 个文件"), between(&h.detail, "改写 ", " 处引用")) {
            (Some(m), Some(r)) => format!("搬移 {} 个文件，改写 {} 处引用", m, r),
            _ => format!("{} {}", h.title, if h.result == "ok" { "已完成" } else { "未完成" }),
        },
        "capture" | "install" => {
            let n = h.detail.split(" 条变化").next().map(str::trim).filter(|s| !s.is_empty());
            match n { Some(n) => format!("记录到 {} 条安装变化", n), None => h.title.clone() }
        }
        "rollback" => if h.result == "ok" { "已按历史快照回滚到旧版本".to_string() } else { "回滚未完成，详情见完整日志".to_string() },
        "repo_import" => format!("{}，已加入本地仓库", h.title),
        "repo_prune" | "repo_clear" => {
            let c = first_clause(&h.detail, 70);
            if c.is_empty() { h.title.clone() } else { c }
        }
        "driver_install" | "driver_uninstall" => format!("{} {}", h.title, if h.result == "ok" { "已完成" } else { "未完成" }),
        _ => {
            let c = first_clause(&h.detail, 70);
            if c.is_empty() { h.title.clone() } else { c }
        }
    }
}

/// 历史列表行副文：版本变化 + 改动量 + 短时间，数据不足时退回中文短句。
fn history_sub(h: &HistoryEntry) -> String {
    let mut parts: Vec<String> = Vec::new();
    let (old, new) = history_versions(h);
    let mut had_version = false;
    if h.action == "upgrade" {
        match (&old, &new) {
            (Some(o), Some(n)) if o != n => {
                if h.rollback_state == "rolled_back" { parts.push(format!("{} → {}，回滚到 {}", o, n, o)); }
                else { parts.push(format!("{} → {}", o, n)); }
                had_version = true;
            }
            (_, Some(n)) => { parts.push(format!("升级到 {}", n)); had_version = true; }
            _ => {}
        }
    } else if h.action == "rollback" {
        if let Some(o) = &old { parts.push(format!("已回滚到 {}", o)); }
    }
    if let Some(undo) = &h.undo {
        let mut counts: Vec<String> = Vec::new();
        if !undo.moved.is_empty() { counts.push(format!("{} 个文件", undo.moved.len())); }
        if !undo.regs.is_empty() { counts.push(format!("{} 条注册表", undo.regs.len())); }
        if !undo.created_dirs.is_empty() { counts.push(format!("{} 个目录", undo.created_dirs.len())); }
        if !counts.is_empty() {
            parts.push(format!("{} {}", if h.action == "uninstall" { "删除" } else { "改动" }, counts.join("、")));
        }
    }
    if parts.is_empty() { parts.push(shorten_text(&history_brief(h), 56)); }
    parts.push(short_time(h.created));
    if had_version {
        if let Some(undo) = &h.undo {
            if !undo.moved.is_empty() { parts.push(format!("改了 {} 个文件", undo.moved.len())); }
        }
    }
    parts.join(" · ")
}

/// 去掉 Release 说明里的 Markdown 符号，按行给出要点。
fn clean_md_lines(notes: &str, limit: usize) -> Vec<String> {
    notes.lines().filter_map(|line| {
        let mut s = line.trim().to_string();
        while let (Some(a), Some(b)) = (s.find("<!--"), s.find("-->")) {
            if a <= b { s.replace_range(a..b + 3, ""); } else { break; }
        }
        let s = s.trim().trim_start_matches(|c: char| matches!(c, '#' | '*' | '-' | '+' | '>' | ' '))
            .replace("**", "").replace("__", "").replace('`', "");
        let s = s.trim().to_string();
        if s.is_empty() { None } else { Some(s) }
    }).take(limit).collect()
}

fn update_row(
    ui: &mut Ui<'_>, key: &str, program: &str, tags: &[(&str, Tone)], sub: &str, ver: &str,
    checked: &mut bool, order: Option<usize>, active: bool, running: bool, progress: Option<f32>, result: Option<&(bool, String)>,
) -> (bool, bool) {
    let t = ui.theme();
    let row_bg = if active { if t.is_dark() { cpui::Color::hex(0x122C23) } else { cpui::Color::hex(0xEFF8F4) } } else { t.surface };
    let hover_bg = if t.is_dark() { cpui::Color::hex(0x14211C) } else { cpui::Color::hex(0xF8FBFA) };
    let mut toggled = false;
    let clicked = ui.key(key, |ui| {
        let (_, resp) = ui.container(cpui::Style::row().w_fill().gap(10.0).items_center().pl(12.0).pr(14.0).py(9.0).bg(row_bg))
            .hover(move |s| s.bg(if active { row_bg } else { hover_bg }))
            .children_with_response(|ui| {
                let before = *checked;
                let mut display = *checked;
                ui.checkbox(&mut display, "");
                if !running && display != before { *checked = display; toggled = true; }
                if let Some(n) = order { let _ = ui.text(format!("#{}", n)).text_size(11.0).mono().muted(); }
                ui.container(cpui::Style::row().w(32.0).h(32.0).center().rounded(8.0)
                    .bg(if active { super::signal_soft(&t) } else { super::surface3(&t) })
                    .border(1.0, if active { super::signal_border_soft(&t) } else { super::row_line(&t) }))
                    .children(|ui| { let _ = ui.icon(IconName::Package).size(18.0).text_color(if active { super::signal_ink(&t) } else { super::ink2(&t) }); });
                ui.column().w_fill().gap(0.0).children(|ui| {
                    ui.row().w_fill().gap(7.0).items_center().children(|ui| {
                        ui.container(cpui::Style::row().layout_priority(-1.0)).children(|ui| {
                            let _ = ui.text(program).font_semibold().text_size(13.0).truncate();
                        });
                        for (text, tone) in tags { fit_tag(ui, text, *tone); }
                    });
                    if !sub.is_empty() {
                        ui.container(cpui::Style::row().w_fill().pt(2.0)).children(|ui| {
                            ui.text(sub).text_size(12.0).muted().truncate();
                        });
                    }
                });
                ui.column().w(168.0).gap(4.0).items_end().children(|ui| {
                    fit_version_chip(ui, ver, true);
                    if running {
                        super::tag(ui, "正在升级…", Tone::Warn);
                        if let Some(p) = progress {
                            let p = p.clamp(0.0, 1.0);
                            ui.row().gap(5.0).items_center().children(|ui| {
                                ui.container(cpui::Style::row().w(72.0).h(4.0).rounded(2.0).bg(t.muted)).children(|ui| {
                                    ui.container(cpui::Style::row().w(cpui::Sizing::Percent(p)).h(4.0).rounded(2.0).bg(t.accent));
                                });
                                let _ = ui.text(format!("{:.0}%", p * 100.0)).text_size(11.0).mono().muted();
                            });
                        }
                    } else if let Some((ok, text)) = result {
                        let manual = !*ok && text.starts_with("需手动处理：");
                        super::tag(ui, if *ok { "升级成功" } else if manual { "需手动处理" } else { "升级失败" }, if *ok { Tone::Ok } else if manual { Tone::Warn } else { Tone::Danger });
                        if !text.is_empty() { let _ = ui.text(text.chars().take(28).collect::<String>()).text_size(11.0).muted().truncate(); }
                    } else {
                        super::tag(ui, if *checked { "已选中" } else { "待升级" }, if *checked { Tone::Ok } else { Tone::Neutral });
                    }
                });
                let _ = ui.icon(IconName::ChevronRight).size(14.0).text_color(t.border_strong);
            });
        resp.clicked()
    });
    ui.container(cpui::Style::row().w_fill().h(1.0).bg(super::row_line(&t)));
    (clicked, toggled)
}

pub fn updates_ui(app: &mut AppState, ui: &mut Ui<'_>) {
    page_header(ui, "更新队列", "可更新",
        "列出核对到更高版本的已安装程序。GitHub 源优先核对 SHA-256 摘要，Windows 签名仅作参考；其余来源通过各自包管理器升级。",
        |ui| {
            let running = app.updates.batch_running;
            let sel_n = app.updates.selected.len();
            if ui.button("添加更新").outline().icon(IconName::Plus).disabled(running).clicked() { app.page = crate::Page::Sources; }
            if ui.button("重新核对").outline().icon(IconName::Refresh).loading(app.updates.checking).disabled(app.updates.busy || running).clicked() {
                app.updates.busy = true;
                app.updates.checking = true;
                crate::spawn_job(ui, &app.tx, || match check_all_sources() { Ok(text) => Msg::Done(Ok(text)), Err(e) => Msg::Done(Err(e)) });
            }
            let label = if sel_n > 0 { format!("一键更新选中 ({})", sel_n) } else { "一键更新选中".to_string() };
            if ui.button(label).primary().icon(IconName::Download).disabled(sel_n == 0 || running || app.updates.busy).clicked() {
                app.updates.confirm_batch = true;
                ui.open_dialog("updates_batch_confirm");
            }
        });
    let rows_all = collect_updates(app);
    if (app.loading || (app.updates.busy && !app.updates.task_running)) && rows_all.is_empty() {
        super::loading_skeleton(ui, "正在核对更新源…", 8);
        return;
    }
    let available_keys: Vec<String> = rows_all.iter().filter(|r| r.available).map(|r| format!("{}-{}", r.kind, r.id)).collect();
    if !app.updates.selection_ready {
        app.updates.selection_ready = true;
        app.updates.selected = available_keys.iter().cloned().collect();
        app.updates.manual_order = available_keys.clone();
    } else {
        let keep: std::collections::HashSet<&String> = available_keys.iter().collect();
        app.updates.selected.retain(|k| keep.contains(k));
        app.updates.manual_order.retain(|k| keep.contains(k));
        for k in &available_keys {
            if !app.updates.manual_order.contains(k) { app.updates.manual_order.push(k.clone()); }
        }
    }
    // 确认弹窗 / 发布说明弹窗停留期间，定期只刷新涉及的更新源，让弹窗里的版本和下载地址跟上远端最新版。
    let dialog_keys: Vec<String> = if app.updates.confirm_batch {
        app.updates.selected.iter().filter(|k| available_keys.contains(k)).cloned().collect()
    } else if let Some((kind, id, _, _, _)) = &app.updates.pending_upgrade {
        vec![format!("{}-{}", kind, id)]
    } else if let Some(k) = &app.updates.release_key {
        vec![k.clone()]
    } else { Vec::new() };
    if dialog_keys.is_empty() || app.updates.batch_running {
        app.updates.dialog_refresh_at = None;
    } else if !app.updates.busy && !app.updates.task_running {
        let now = std::time::Instant::now();
        let due = app.updates.dialog_refresh_at.map(|t| now >= t).unwrap_or(true);
        if due {
            app.updates.dialog_refresh_at = Some(now + std::time::Duration::from_secs(15));
            app.updates.busy = true;
            crate::spawn_job(ui, &app.tx, move || match refresh_update_rows(&dialog_keys) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) });
        } else if let Some(t) = app.updates.dialog_refresh_at {
            ui.request_repaint_after(t.saturating_duration_since(now).min(std::time::Duration::from_secs(5)));
        }
    }
    let count_kind = |k: &str| rows_all.iter().filter(|r| r.kind == k).count();
    let (gh, web, wg, ch, sk) = (count_kind("GitHub"), count_kind("网页"), count_kind("Winget"), count_kind("Chocolatey"), count_kind("Scoop"));
    let available = rows_all.len();
    callout(ui, &format!("{} 个更新：GitHub 更新源 {} 个，Winget 更新源 {} 个，网页更新源 {} 个，Chocolatey 更新源 {} 个，Scoop 更新源 {} 个。同一程序只保留一个可用的更新来源（版本号最高优先，其次 GitHub > Winget > 网页 > Chocolatey > Scoop）；未匹配本地版本、未安装对应命令的 Chocolatey / Scoop 来源不参与升级，StackDeck 自身只走设置里的检查更新。", available, gh, wg, web, ch, sk), true, false);

    ui.container(cpui::Style::row().w_fill().flex_wrap().gap(8.0).items_center()).children(|ui| {
        ui.container(cpui::Style::row().w(420.0)).children(|ui| {
            let search = ui.text_input(&mut app.updates.query).w_fill().placeholder("搜索程序名、更新源或安装包").icon(IconName::Search).clearable().response();
            if app.focus_search { app.focus_search = false; ui.focus(&search); }
            if app.updates.query.is_empty() && !search.focused() { crate::search_kbd(ui); }
        });
        for (label, k, count) in [
            ("全部", 0u8, rows_all.iter().filter(|r| r.available).count()),
            ("稳定版", 1, rows_all.iter().filter(|r| r.available && !r.prerelease).count()),
            ("预发布", 2, rows_all.iter().filter(|r| r.available && r.prerelease).count()),
            ("已下载", 3, rows_all.iter().filter(|r| r.available && r.downloaded).count()),
            ("未下载", 4, rows_all.iter().filter(|r| r.available && !r.downloaded).count()),
        ] {
            if super::chip_tab(ui, label, count, app.updates.kind_filter == k) { app.updates.kind_filter = k; }
        }
        ui.spacer();
        if ui.button("筛选").ghost().small().icon_only().icon(IconName::Filter)
            .tooltip(if app.updates.show_filter_hint { "收起高级筛选与排序说明" } else { "查看高级筛选与排序说明" }).clicked()
        {
            app.updates.show_filter_hint = !app.updates.show_filter_hint;
        }
        if app.updates.checking { let _ = ui.spinner(); }
    });
    if app.updates.show_filter_hint {
        callout(ui, "高级筛选与排序：搜索框匹配程序名、更新源类型或安装包 / 包 ID；上方胶囊按稳定版、预发布、已下载、未下载筛选；列表内「排序安装」可切换手动顺序、名称 A→Z / Z→A、已下载优先、未下载优先，「全选 / 清空」只作用于当前筛选结果。", false, false);
    }

    let q = app.updates.query.trim().to_lowercase();
    let key_of = |r: &UpRow| format!("{}-{}", r.kind, r.id);
    let mut rows: Vec<&UpRow> = rows_all.iter()
        .filter(|r| r.available
            && match app.updates.kind_filter { 1 => !r.prerelease, 2 => r.prerelease, 3 => r.downloaded, 4 => !r.downloaded, _ => true }
            && (q.is_empty() || r.program.to_lowercase().contains(&q) || r.package_id.to_lowercase().contains(&q) || r.kind.to_lowercase().contains(&q)))
        .collect();
    match app.updates.sort {
        1 => rows.sort_by(|a, b| a.program.to_lowercase().cmp(&b.program.to_lowercase())),
        2 => rows.sort_by(|a, b| b.program.to_lowercase().cmp(&a.program.to_lowercase())),
        3 => rows.sort_by(|a, b| b.downloaded.cmp(&a.downloaded).then_with(|| a.program.to_lowercase().cmp(&b.program.to_lowercase()))),
        4 => rows.sort_by(|a, b| a.downloaded.cmp(&b.downloaded).then_with(|| a.program.to_lowercase().cmp(&b.program.to_lowercase()))),
        _ => rows.sort_by_key(|r| app.updates.manual_order.iter().position(|k| k == &key_of(r)).unwrap_or(usize::MAX)),
    }

    // 启动一键更新（顺序：手动顺序或当前排序）
    if app.updates.batch_request {
        app.updates.batch_request = false;
        if !app.updates.batch_running {
            let keys: Vec<String> = if app.updates.sort == 0 {
                app.updates.manual_order.clone()
            } else {
                rows.iter().map(|r| key_of(r)).collect()
            };
            let mut items: Vec<(String, String, String, String, String)> = Vec::new();
            for k in keys {
                if !app.updates.selected.contains(&k) { continue; }
                if let Some(r) = rows_all.iter().find(|r| r.available && key_of(r) == k) {
                    items.push((k, r.kind.to_string(), r.id.clone(), r.package_id.clone(), r.program.clone()));
                }
            }
            if !items.is_empty() {
                app.updates.batch_running = true;
                app.updates.batch_total = items.len();
                app.updates.batch_done = 0;
                app.updates.batch_current.clear();
                app.updates.row_progress.clear();
                app.updates.running_key = None;
                app.updates.last_summary = None;
                app.updates.result_shown = false;
                let fail_fast = app.updates.batch_fail_fast;
                let auto_restart = app.updates.batch_auto_restart;
                app.updates.batch_run_fail_fast = fail_fast;
                app.updates.batch_run_auto_restart = auto_restart;
                let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                app.updates.batch_cancel = Some(cancel.clone());
                let tx = app.tx.clone();
                let waker = ui.waker();
                std::thread::spawn(move || {
                    use std::sync::atomic::Ordering;
                    let total = items.len();
                    let (mut done, mut ok_n, mut fail_n, mut manual_n) = (0usize, 0usize, 0usize, 0usize);
                    let mut cancelled = false;
                    let mut stopped_fail_fast = false;
                    for (key, kind, id, package_id, program) in items {
                        if cancel.load(Ordering::SeqCst) { cancelled = true; break; }
                        let _ = tx.send(Msg::UpgradeProgress { key: key.clone(), done, total, label: program.clone(), ok: true, text: String::new(), running: true });
                        waker.wake();
                        let r = upgrade_row(&kind, &id, &package_id);
                        done += 1;
                        let (ok, text) = match r {
                            Ok(t) => { ok_n += 1; (true, t) }
                            Err(e) => {
                                if e.starts_with("需手动处理：") { manual_n += 1; } else { fail_n += 1; }
                                (false, e)
                            }
                        };
                        let is_manual = !ok && text.starts_with("需手动处理：");
                        let _ = tx.send(Msg::UpgradeProgress { key, done, total, label: program, ok, text, running: false });
                        waker.wake();
                        if !ok && !is_manual && fail_fast {
                            // 失败即停：同步置位取消标志，后续项不再开始；需手动处理项不算失败。
                            stopped_fail_fast = true;
                            cancel.store(true, Ordering::SeqCst);
                            break;
                        }
                    }
                    let aborted = cancelled || stopped_fail_fast;
                    let manual_part = if manual_n > 0 { format!("，需手动处理 {}", manual_n) } else { String::new() };
                    let mut summary = if stopped_fail_fast {
                        format!("一键更新已中止（失败即停）：完成 {} / {}，成功 {}{}，失败 {}，剩余 {} 项未执行", done, total, ok_n, manual_part, fail_n, total.saturating_sub(done))
                    } else if cancelled {
                        format!("一键更新已中止：完成 {} / {}，成功 {}{}，失败 {}", done, total, ok_n, manual_part, fail_n)
                    } else if fail_n == 0 && manual_n == 0 {
                        format!("一键更新完成：共 {} 个，全部成功", total)
                    } else if fail_n == 0 {
                        format!("一键更新完成：共 {} 个，成功 {}{}", total, ok_n, manual_part)
                    } else {
                        format!("一键更新完成：共 {} 个，成功 {}{}，失败 {}", total, ok_n, manual_part, fail_n)
                    };
                    if auto_restart {
                        if !aborted && fail_n == 0 && manual_n == 0 && ok_n > 0 {
                            let _ = stackcore::util::quiet_command("shutdown")
                                .args(["/r", "/t", "30", "/c", "StackDeck 更新完成，30 秒后重启电脑；运行 shutdown /a 可取消"])
                                .spawn();
                            summary.push_str("；已安排 30 秒后重启电脑（shutdown /a 可取消）");
                        } else {
                            summary.push_str("；存在中止、失败或需手动处理的项，未重启电脑");
                        }
                    }
                    let _ = tx.send(Msg::UpgradeBatchDone { summary, cancelled: aborted });
                    waker.wake();
                });
            }
        }
    }

    // 批量升级进度 / 结果卡片
    let mut cancel_now = false;
    if app.updates.batch_running || app.updates.batch_done > 0 || app.updates.last_summary.is_some() {
        let t = ui.theme();
        let u = &app.updates;
        let ratio = if u.batch_total > 0 { (u.batch_done as f32 / u.batch_total as f32).clamp(0.0, 1.0) } else { 0.0 };
        let title = if u.batch_running {
            if u.running_key.is_some() { format!("正在升级 {}/{}：{}", (u.batch_done + 1).min(u.batch_total), u.batch_total, u.batch_current) }
            else { format!("正在准备一键更新：共 {} 个", u.batch_total) }
        } else { u.last_summary.clone().unwrap_or_else(|| format!("已完成 {}/{}", u.batch_done, u.batch_total)) };
        let cur_dl = if u.batch_running {
            u.running_key.as_ref()
                .and_then(|k| rows_all.iter().find(|r| format!("{}-{}", r.kind, r.id) == *k))
                .map(|r| stackcore::features::download_progress(&r.id))
        } else { None };
        let style = cpui::Style::column().w_fill().gap(8.0).px(14.0).py(12.0).bg(t.surface).border(1.0, t.border).rounded(10.0);
        ui.container(style).children(|ui| {
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                if u.batch_running { let _ = ui.spinner(); } else { let _ = ui.icon(IconName::Check).text_color(t.muted_foreground); }
                let _ = ui.text(title).text_size(12.0).font_medium().w_fill().truncate();
                if u.batch_running && ui.button("中止更新").danger().small().icon(IconName::Close).clicked() { cancel_now = true; }
            });
            ui.container(cpui::Style::row().w_fill().h(6.0).rounded(3.0).bg(t.muted)).children(|ui| {
                ui.container(cpui::Style::row().w(cpui::Sizing::Percent(ratio)).h(6.0).rounded(3.0).bg(t.accent));
            });
            ui.row().w_fill().items_center().children(|ui| {
                let _ = ui.text(format!("{:.0}%", ratio * 100.0)).text_size(11.0).mono().muted();
                ui.spacer();
                let _ = ui.text(format!("{} / {}", u.batch_done, u.batch_total)).text_size(11.0).mono().muted();
            });
            let step_text = if u.batch_running {
                if u.batch_current.is_empty() { "步骤：准备开始第一项，进度按已完成项数计算".to_string() }
                else { format!("步骤：正在处理当前项「{}」（第 {} / {} 项）· 进度按已完成项数计算", u.batch_current, (u.batch_done + 1).min(u.batch_total), u.batch_total) }
            } else if u.batch_total > 0 {
                format!("步骤：批量更新已结束，完成 {} / {} 项", u.batch_done, u.batch_total)
            } else { String::new() };
            if !step_text.is_empty() { ui.text(super::wrap_long(&step_text)).text_size(11.5).muted().w_fill(); }
            if let Some(p) = &cur_dl {
                let phase = p.get("phase").and_then(Value::as_str).unwrap_or("idle");
                let downloaded = p.get("downloaded").and_then(Value::as_u64).unwrap_or(0);
                let total = p.get("total").and_then(Value::as_u64);
                let percent = p.get("percent").and_then(Value::as_u64);
                let dl_text = match phase {
                    "downloading" => Some(match (total, percent) {
                        (Some(tot), Some(pc)) => format!("当前安装包：正在下载 {} / {}（{}%）", stackcore::util::human_size(downloaded), stackcore::util::human_size(tot), pc),
                        _ => format!("当前安装包：正在下载 {}", stackcore::util::human_size(downloaded)),
                    }),
                    "verifying" => Some("当前安装包已下载完成，正在校验 SHA-256…".to_string()),
                    _ => None,
                };
                if let Some(dl) = dl_text { ui.text(dl).text_size(11.5).mono().muted().w_fill(); }
            }
        });
        if app.updates.batch_running { ui.request_repaint_after(std::time::Duration::from_millis(200)); }
    }
    if cancel_now { if let Some(c) = &app.updates.batch_cancel { c.store(true, std::sync::atomic::Ordering::SeqCst); } }
    // 单条升级 / 下载进度卡片：点详情里的「一键更新到」或「下载并校验」时显示，避免只有按钮置灰没有反馈。
    if app.updates.task_running {
        let t = ui.theme();
        let p = stackcore::features::download_progress(&app.updates.task_id);
        let phase = p.get("phase").and_then(Value::as_str).unwrap_or("idle");
        let downloaded = p.get("downloaded").and_then(Value::as_u64).unwrap_or(0);
        let total = p.get("total").and_then(Value::as_u64);
        let percent = p.get("percent").and_then(Value::as_u64);
        let (detail, ratio) = match phase {
            "downloading" => {
                let r = total.filter(|x| *x > 0).map(|x| (downloaded as f32 / x as f32).clamp(0.0, 1.0));
                let d = match (total, percent) {
                    (Some(tot), Some(pc)) => format!("正在下载 {} / {}（{}%）", stackcore::util::human_size(downloaded), stackcore::util::human_size(tot), pc),
                    _ => format!("正在下载 {}", stackcore::util::human_size(downloaded)),
                };
                (d, r)
            }
            "verifying" => ("下载完成，正在校验安装包…".to_string(), Some(1.0)),
            "error" => ("下载出错，请查看提醒".to_string(), None),
            _ => ("正在安装或等待安装程序…".to_string(), None),
        };
        let style = cpui::Style::column().w_fill().gap(8.0).px(14.0).py(12.0).bg(t.surface).border(1.0, t.border).rounded(10.0);
        ui.container(style).children(|ui| {
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                let _ = ui.spinner();
                let _ = ui.text(app.updates.task_title.clone()).text_size(12.0).font_medium().w_fill().truncate();
            });
            ui.container(cpui::Style::row().w_fill().h(6.0).rounded(3.0).bg(t.muted)).children(|ui| {
                if let Some(r) = ratio { ui.container(cpui::Style::row().w(cpui::Sizing::Percent((r * 100.0).max(2.0))).h(6.0).rounded(3.0).bg(t.accent)); }
            });
            ui.row().w_fill().items_center().children(|ui| {
                let _ = ui.text(detail).text_size(11.0).mono().muted();
                ui.spacer();
                if let Some(pc) = percent { if phase == "downloading" { let _ = ui.text(format!("{}%", pc)).text_size(11.0).mono().muted(); } }
            });
        });
        ui.request_repaint_after(std::time::Duration::from_millis(200));
    }

    let mut selected_idx: usize = app.updates.detail_key.as_ref().and_then(|k| rows.iter().position(|r| &key_of(r) == k)).unwrap_or(0);
    if selected_idx >= rows.len() { selected_idx = 0; }
    let mut verify_dl: Option<String> = None;
    let mut release_open: Option<String> = None;
    let mut toggle_key: Option<(String, bool)> = None;
    let mut toggle_all = false;
    let mut new_detail: Option<String> = None;
    let mut edit_source: Option<(u8, String)> = None;
    let mut move_order: Option<(String, i32)> = None;
    let mut goto_sources = false;
    let running_batch = app.updates.batch_running;
    let sel_count = app.updates.selected.len();
    let all_sel = !rows.is_empty() && rows.iter().all(|r| app.updates.selected.contains(&key_of(r)));
    let batch_ratio = if app.updates.batch_total > 0 { (app.updates.batch_done as f32 / app.updates.batch_total as f32).clamp(0.0, 1.0) } else { 0.0 };
    ui.row().w_fill().gap(14.0).items_start().children(|ui| {
        ui.column().w_fill().children(|ui| {
            list_toolbar_panel(ui, &format!("待升级 {} 个，已选中 {} 个", available, sel_count), "更新列表", |ui| {
                ui.row().w_fill().gap(10.0).items_center().px(14.0).py(8.0).children(|ui| {
                    let _ = ui.text("排序安装").text_size(12.0).muted();
                    ui.select(&mut app.updates.sort, &[(0u8, "手动顺序"), (1, "名称 A → Z"), (2, "名称 Z → A"), (3, "已下载优先"), (4, "未下载优先")]).w(140.0);
                    if ui.button(if all_sel { "清空" } else { "全选 / 清空" }).ghost().small().disabled(running_batch).clicked() { toggle_all = true; }
                    ui.spacer();
                });
                ui.container(cpui::Style::row().w_fill().h(1.0).bg(super::row_line(&ui.theme())));
                if rows.is_empty() {
                    empty_state(ui, if available == 0 { "目前没有可更新的软件" } else { "没有匹配的更新" }, "点右上角「重新核对」查询各更新源，或调整筛选条件。");
                } else {
                    ui.scroll().w_fill().max_h(560.0).children(|ui| {
                        ui.column().w_fill().gap(0.0).children(|ui| {
                            for (i, r) in rows.iter().enumerate() {
                                let key = key_of(r);
                                let checked = app.updates.selected.contains(&key);
                                let order = app.updates.manual_order.iter().position(|k| k == &key).map(|p| p + 1);
                                let running_this = app.updates.running_key.as_deref() == Some(key.as_str());
                                let result = app.updates.row_progress.get(&key);
                                let mut cb = checked;
                                let tags: Vec<(&str, Tone)> = vec![(r.kind, kind_tone(r.kind)), (if r.prerelease { "预发布" } else { "稳定版" }, if r.prerelease { Tone::Warn } else { Tone::Ok })];
                                let sub = update_row_sub(r);
                                let ver = format!("{} → {}",
                                    shorten_text(if r.local.is_empty() { "未知" } else { &r.local }, 16),
                                    shorten_text(if r.latest.is_empty() { "—" } else { &r.latest }, 16));
                                let progress = if running_this { Some(batch_ratio) } else { None };
                                let (clicked, toggled) = update_row(ui, &key, &r.program, &tags, &sub, &ver, &mut cb, order, selected_idx == i, running_this, progress, result);
                                if toggled { toggle_key = Some((key.clone(), cb)); }
                                if clicked { new_detail = Some(key.clone()); }
                            }
                        });
                    });
                }
                ui.container(cpui::Style::row().w_fill().h(1.0).bg(super::row_line(&ui.theme())));
                ui.row().w_fill().gap(8.0).items_center().px(14.0).py(10.0).children(|ui| {
                    ui.text(format!("共 {} 个待升级程序", available)).text_sm().muted();
                    ui.spacer();
                    if ui.button("查看更新源状态").small().link().icon(IconName::ArrowRight).clicked() { goto_sources = true; }
                });
            });
            if let Some((key, checked)) = toggle_key {
                if checked { app.updates.selected.insert(key.clone()); if !app.updates.manual_order.contains(&key) { app.updates.manual_order.push(key); } }
                else { app.updates.selected.remove(&key); }
            }
            if toggle_all {
                if all_sel {
                    for r in &rows { app.updates.selected.remove(&key_of(r)); }
                } else {
                    for r in &rows {
                        let k = key_of(r);
                        app.updates.selected.insert(k.clone());
                        if !app.updates.manual_order.contains(&k) { app.updates.manual_order.push(k); }
                    }
                }
            }
            if let Some(k) = new_detail { app.updates.detail_key = Some(k); }
        });
        ui.column().w(408.0).children(|ui| {
            if let Some(r) = rows.get(selected_idx) {
                let pub_line = if r.kind == "GitHub" && !r.repo.is_empty() {
                    format!("{} · {}", r.repo, if r.asset.is_empty() { if r.program.is_empty() { &r.id } else { &r.program } } else { &r.asset })
                } else {
                    format!("{} · {}", r.kind, if r.package_id.is_empty() { &r.id } else { &r.package_id })
                };
                let tags: Vec<(&str, Tone)> = vec![
                    (r.kind, kind_tone(r.kind)),
                    (if r.prerelease { "预发布" } else { "稳定版" }, if r.prerelease { Tone::Warn } else { Tone::Ok }),
                    (if r.kind == "GitHub" { if r.downloaded { "安装包已就绪" } else { "尚未下载" } } else { "由包管理器升级" }, Tone::Neutral),
                ];
                let key_cur = key_of(r);
                let pos = app.updates.manual_order.iter().position(|k| k == &key_cur);
                let can_up = pos.map(|p| p > 0).unwrap_or(false);
                let can_down = pos.map(|p| p + 1 < app.updates.manual_order.len()).unwrap_or(false);
                detail_panel(ui, IconName::Package, &r.program, &pub_line, &tags, |ui| {
                    ui.row().w_fill().gap(8.0).items_center().flex_wrap().children(|ui| {
                        if ui.button("↑").small().ghost().tooltip("上移一位").disabled(!can_up).clicked() {
                            move_order = Some((key_cur.clone(), -1));
                        }
                        if ui.button("↓").small().ghost().tooltip("下移一位").disabled(!can_down).clicked() {
                            move_order = Some((key_cur.clone(), 1));
                        }
                        if r.available && !app.updates.busy && !app.updates.batch_running {
                            if r.kind == "GitHub" {
                                if ui.button("下载并校验").outline().small().icon(IconName::ShieldCheck).clicked() {
                                    verify_dl = Some(r.id.clone());
                                }
                            }
                            if ui.button(format!("一键更新到 {}", if r.latest.is_empty() { "最新版" } else { &r.latest })).primary().icon(IconName::Download).clicked() {
                                app.updates.pending_upgrade = Some((r.kind.to_string(), r.id.clone(), r.package_id.clone(), r.program.clone(), r.latest.clone()));
                                ui.open_dialog("updates_single_confirm");
                            }
                        }
                        if ui.button("发布说明与资产").outline().small().icon(IconName::FileText).clicked() {
                            release_open = Some(key_of(r));
                        }
                    });
                }, |ui| {
                    kv(ui, "当前版本", if r.local.is_empty() { "未知" } else { &r.local });
                    kv(ui, "最新版本", if r.latest.is_empty() { "—" } else { &r.latest });
                    kv(ui, "发布通道", if r.prerelease { "预发布" } else { "稳定版" });
                    kv(ui, "下载状态", if r.kind == "GitHub" { if r.downloaded { "已下载" } else { "未下载" } } else { "由包管理器处理" });
                    kv(ui, "状态", &r.reason);
                    ui.container(cpui::Style::row().w_fill().pt(8.0)).children(|ui| { ui.text("版本差异").text_size(13.0).font_semibold(); });
                    let ver_line = format!("{}  →  {}", if r.local.is_empty() { "未知" } else { &r.local }, if r.latest.is_empty() { "—" } else { &r.latest });
                    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                        ui.text(ver_line).mono().text_size(13.0).text_color(cpui::Color::hex(0x35E0A4));
                        if !r.release_date.is_empty() { ui.text(format!("· {}", r.release_date)).text_sm().muted(); }
                    });
                    if !r.asset.is_empty() { ui.text(super::wrap_long(&format!("安装包：{}", r.asset))).text_sm().muted().w_fill(); }
                    if r.kind == "GitHub" { ui.text("核对 GitHub SHA-256 摘要").text_sm().muted(); }
                    if !r.release_notes.trim().is_empty() {
                        for line in clean_md_lines(&r.release_notes, 8) { ui.text(format!("• {}", line)).text_size(12.0).muted().w_fill(); }
                    }
                    ui.container(cpui::Style::row().w_fill().pt(8.0)).children(|ui| { ui.text("更新源").text_size(13.0).font_semibold(); });
                    kv(ui, "来源", r.kind);
                    if !r.package_id.is_empty() { kv(ui, "包 ID", &r.package_id); }
                    ui.row().w_fill().gap(8.0).items_center().pt(4.0).children(|ui| {
                        if ui.button("编辑更新源").outline().small().icon(IconName::Edit).clicked() {
                            let tab = match r.kind { "GitHub" => 0u8, "Winget" => 1, "Chocolatey" => 2, "Scoop" => 3, _ => 4 };
                            let query = if !r.program.is_empty() { r.program.clone() } else if !r.package_id.is_empty() { r.package_id.clone() } else { r.id.clone() };
                            edit_source = Some((tab, query));
                        }
                        let _ = ui.text("跳转到更新源页修改配置").text_sm().muted();
                    });
                });
            } else {
                panel(ui, "", "", |ui| empty_state(ui, "没有选中的更新", "在左侧选择一条更新查看详情。"));
            }
        });
    });
    if let Some((key, dir)) = move_order {
        let list = &mut app.updates.manual_order;
        if let Some(i) = list.iter().position(|k| k == &key) {
            let j = if dir < 0 { i.checked_sub(1) } else if i + 1 < list.len() { Some(i + 1) } else { None };
            if let Some(j) = j {
                list.swap(i, j);
                // 移动只在手动顺序下可见，顺手把排序切回手动。
                app.updates.sort = 0;
            }
        }
    }
    if let Some((tab, query)) = edit_source {
        app.sources.tab = tab;
        app.sources.query = query;
        app.page = crate::Page::Sources;
    }
    if goto_sources { app.page = crate::Page::Sources; }
    if let Some(k) = release_open {
        app.updates.release_key = Some(k);
        ui.open_dialog("update_release");
    }
    if let Some(id) = verify_dl {
        app.updates.task_running = true;
        app.updates.task_id = id.clone();
        app.updates.task_title = rows_all.iter().find(|r| r.kind == "GitHub" && r.id == id)
            .map(|r| format!("正在下载并校验 {} {}", r.program, r.latest))
            .unwrap_or_else(|| "正在下载并校验更新包".to_string());
        app.updates.busy = true;
        crate::spawn_job(ui, &app.tx, move || match stackcore::features::download_update(&id) {
            Ok(_) => Msg::Done(Ok("更新包已下载并通过校验".into())), Err(e) => Msg::Done(Err(format!("下载校验失败：{e}"))),
        });
    }
    if app.updates.release_key.is_some() {
        let rel = app.updates.release_key.clone().and_then(|k| rows_all.iter().find(|r| format!("{}-{}", r.kind, r.id) == k).cloned());
        if let Some(r) = rel {
            let mut close_release = false;
            let mut open_release_url: Option<String> = None;
            let mut release_download = false;
            let mut release_upgrade = false;
            let can_operate = r.available && !app.updates.busy && !app.updates.batch_running;
            let notes = clean_md_lines(&r.release_notes, 40);
            let asset_size = app.repo.iter().find(|it| {
                if !r.asset.is_empty() { it.file.eq_ignore_ascii_case(&r.asset) }
                else { it.program.eq_ignore_ascii_case(&r.program) && (r.latest.is_empty() || it.version == r.latest) }
            }).map(|it| stackcore::util::human_size(it.size));
            let _ = ui.dialog("update_release").title(format!("发布说明与资产 · {}", r.program)).children(|ui| {
                ui.text(format!("{} · {}", r.kind, if r.package_id.is_empty() { r.id.as_str() } else { r.package_id.as_str() })).text_sm().muted();
                ui.container(cpui::Style::row().w_fill().pt(4.0)).children(|ui| { ui.text("版本差异").text_size(13.0).font_semibold(); });
                ui.row().w_fill().gap(8.0).items_center().flex_wrap().children(|ui| {
                    ui.text(format!("{}  →  {}", if r.local.is_empty() { "未知" } else { &r.local }, if r.latest.is_empty() { "—" } else { &r.latest })).mono().text_size(13.0).text_color(cpui::Color::hex(0x35E0A4));
                    tag(ui, if r.prerelease { "预发布" } else { "稳定版" }, if r.prerelease { Tone::Warn } else { Tone::Ok });
                    if !r.release_date.is_empty() { let _ = ui.text(format!("发布于 {}", r.release_date)).text_sm().muted(); }
                });
                ui.container(cpui::Style::row().w_fill().pt(4.0)).children(|ui| { ui.text("发布说明要点").text_size(13.0).font_semibold(); });
                if notes.is_empty() {
                    ui.text(if r.kind == "GitHub" { "这个更新源没有提供发布说明。" } else { "这个更新源没有发布说明，升级由对应包管理器处理。" }).text_sm().muted();
                } else {
                    ui.scroll().w_fill().max_h(180.0).children(|ui| {
                        ui.column().w_fill().gap(3.0).children(|ui| {
                            for line in &notes { ui.text(super::wrap_long(&format!("• {}", line))).text_size(12.0).muted().w_fill(); }
                        });
                    });
                }
                ui.container(cpui::Style::row().w_fill().pt(4.0)).children(|ui| { ui.text("资产文件与校验").text_size(13.0).font_semibold(); });
                if r.asset.is_empty() && r.asset_url.is_empty() && r.asset_sha256.is_empty() {
                    ui.text("由对应包管理器升级，这个更新源没有直接给出资产文件。").text_sm().muted();
                } else {
                    if !r.asset.is_empty() { kv(ui, "文件", &r.asset); }
                    if let Some(size) = &asset_size { kv(ui, "大小", size); }
                    if !r.asset_url.is_empty() { kv(ui, "下载地址", &r.asset_url); }
                    if !r.asset_sha256.is_empty() { kv(ui, "SHA-256", &r.asset_sha256); }
                    else { kv(ui, "SHA-256", if r.kind == "GitHub" { "源未提供摘要，下载后核对仓库摘要" } else { "源未提供摘要" }); }
                    kv(ui, "下载状态", if r.kind == "GitHub" { if r.downloaded { "已下载到本地仓库" } else { "未下载" } } else { "由包管理器处理" });
                }
                ui.container(cpui::Style::row().w_fill().pt(4.0)).children(|ui| { ui.text("更新源").text_size(13.0).font_semibold(); });
                kv(ui, "来源", r.kind);
                if !r.repo.is_empty() { kv(ui, "仓库", &r.repo); }
                if !r.package_id.is_empty() { kv(ui, "包 ID", &r.package_id); }
                kv(ui, "源 ID", &r.id);
                kv(ui, "状态", if r.reason.is_empty() { "已核对" } else { &r.reason });
                if !r.source_url.is_empty() { kv(ui, "发布页", &r.source_url); }
                ui.row().w_fill().gap(8.0).items_center().flex_wrap().pt(6.0).children(|ui| {
                    if ui.button("打开发布页").outline().icon(IconName::ExternalLink).disabled(r.source_url.is_empty()).clicked() {
                        open_release_url = Some(r.source_url.clone());
                    }
                    if can_operate && r.kind == "GitHub" && !r.downloaded {
                        if ui.button("下载并校验").outline().icon(IconName::ShieldCheck).clicked() { release_download = true; }
                    }
                    if can_operate {
                        if ui.button(format!("升级到 {}", if r.latest.is_empty() { "最新版" } else { &r.latest })).primary().icon(IconName::Download).clicked() { release_upgrade = true; }
                    }
                    ui.spacer();
                    if ui.button("关闭").clicked() { close_release = true; }
                });
            });
            if let Some(url) = open_release_url {
                if !url.is_empty() { stackcore::util::open_url(&url); }
            }
            if release_download {
                let id = r.id.clone();
                app.updates.task_running = true;
                app.updates.task_id = id.clone();
                app.updates.task_title = format!("正在下载并校验 {} {}", r.program, r.latest);
                app.updates.busy = true;
                crate::spawn_job(ui, &app.tx, move || match stackcore::features::download_update(&id) {
                    Ok(_) => Msg::Done(Ok("更新包已下载并通过校验".into())), Err(e) => Msg::Done(Err(format!("下载校验失败：{e}"))),
                });
                close_release = true;
            }
            if release_upgrade {
                app.updates.pending_upgrade = Some((r.kind.to_string(), r.id.clone(), r.package_id.clone(), r.program.clone(), r.latest.clone()));
                ui.open_dialog("updates_single_confirm");
                close_release = true;
            }
            if close_release || ui.dialog_dismissed("update_release") {
                ui.close_dialog("update_release");
                app.updates.release_key = None;
            }
        } else {
            app.updates.release_key = None;
        }
    }
    if app.updates.confirm_batch {
        let n = app.updates.selected.len();
        let mut chosen: Vec<String> = rows_all.iter()
            .filter(|r| r.available && app.updates.selected.contains(&format!("{}-{}", r.kind, r.id)))
            .map(|r| format!("{}  {} → {}", r.program, if r.local.is_empty() { "未知" } else { &r.local }, if r.latest.is_empty() { "—" } else { &r.latest }))
            .collect();
        chosen.sort();
        let mut confirm_go = false;
        let mut confirm_cancel = false;
        let _ = ui.dialog("updates_batch_confirm").title(format!("升级这 {} 个程序？", n)).children(|ui| {
            ui.text(format!("将按当前顺序依次升级选中的 {} 个程序。升级前会写入操作快照，单个失败不会影响已完成的项。", n)).text_sm().muted().w_fill();
            ui.text("弹窗停留期间会自动核对最新版本，点「开始升级」时按当时的最新版下载和安装。").text_sm().muted().w_fill();
            if !chosen.is_empty() {
                ui.scroll().w_fill().max_h(140.0).children(|ui| {
                    ui.column().w_fill().gap(4.0).children(|ui| {
                        for line in &chosen { ui.text(format!("• {}", line)).text_size(12.0).muted().w_fill(); }
                    });
                });
            }
            let t = ui.theme();
            ui.container(cpui::Style::column().w_fill().gap(6.0).p(10.0).bg(t.muted).border(1.0, t.border).rounded(8.0)).children(|ui| {
                ui.checkbox(&mut app.updates.batch_fail_fast, "一个失败就停");
                ui.text("默认关掉：单个失败会继续装下一个；勾选后遇到失败立即停止，剩下的不再执行。").text_size(11.5).muted().w_fill();
                ui.checkbox(&mut app.updates.batch_auto_restart, "装完自动重启电脑");
                ui.text("不勾就等你点确认；勾选后只有全部成功才自动重启，30 秒倒计时内可用 shutdown /a 取消。").text_size(11.5).muted().w_fill();
            });
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.spacer();
                if ui.button("取消").outline().clicked() { confirm_cancel = true; }
                if ui.button("开始升级").primary().icon(IconName::Download).clicked() { confirm_go = true; }
            });
        });
        if confirm_go {
            app.updates.confirm_batch = false;
            app.updates.batch_request = true;
            ui.close_dialog("updates_batch_confirm");
        } else if confirm_cancel || ui.dialog_dismissed("updates_batch_confirm") {
            app.updates.confirm_batch = false;
            ui.close_dialog("updates_batch_confirm");
        }
    }
    if let Some((kind, id, pid, program, latest)) = app.updates.pending_upgrade.clone() {
        // 弹窗可能停留很久，期间核对到的新版本要立刻反映到提示文案。
        let latest = rows_all.iter().find(|r| r.kind == kind && r.id == id).map(|r| r.latest.clone()).filter(|v| !v.is_empty()).unwrap_or(latest);
        let desc = format!("将把 {} 升级到 {}。升级前会写入操作快照，失败可回滚；升级过程中请不要关闭程序。", program, if latest.is_empty() { "最新版本" } else { &latest });
        if ui.alert_dialog("updates_single_confirm", format!("升级 {}？", program))
            .description(desc).cancel("取消").confirm("开始升级").confirmed()
        {
            app.updates.pending_upgrade = None;
            app.updates.task_running = true;
            app.updates.task_id = id.clone();
            app.updates.task_title = format!("正在升级 {} 到 {}", program, if latest.is_empty() { "最新版本" } else { &latest });
            app.updates.busy = true;
            crate::spawn_job(ui, &app.tx, move || {
                match upgrade_row(&kind, &id, &pid) { Ok(text) => Msg::Done(Ok(format!("升级完成：{}", text))), Err(e) => Msg::Done(Err(format!("升级失败：{e}"))) }
            });
        } else if ui.dialog_dismissed("updates_single_confirm") {
            app.updates.pending_upgrade = None;
        }
    }
    if !app.updates.batch_running && app.updates.last_summary.is_some() {
        if !app.updates.result_shown {
            app.updates.result_shown = true;
            ui.open_dialog("updates_result");
        }
        if ui.is_dialog_open("updates_result") {
            let summary = app.updates.last_summary.clone().unwrap_or_default();
            let mut items: Vec<(String, bool, String)> = app.updates.row_progress.iter().map(|(k, (ok, text))| {
                let name = rows_all.iter().find(|r| format!("{}-{}", r.kind, r.id) == *k).map(|r| r.program.clone()).unwrap_or_else(|| k.clone());
                (name, *ok, text.clone())
            }).collect();
            items.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
            let is_manual = |ok: bool, text: &str| !ok && text.starts_with("需手动处理：");
            let ok_n = items.iter().filter(|i| i.1).count();
            let manual_n = items.iter().filter(|i| is_manual(i.1, &i.2)).count();
            let fail_n = items.len().saturating_sub(ok_n).saturating_sub(manual_n);
            let mut log = summary.clone();
            for (name, ok, text) in &items {
                log.push('\n');
                let status = if *ok { "成功" } else if is_manual(*ok, text) { "需手动处理" } else { "失败" };
                log.push_str(&format!("{} {}：{}", status, name, if text.is_empty() { if *ok { "升级成功" } else { "升级失败" } } else { text.as_str() }));
            }
            let _ = ui.dialog("updates_result").title("更新结果").children(|ui| {
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    ui.text(&summary).font_semibold().text_size(13.0).w_fill();
                    if ok_n > 0 { tag(ui, format!("成功 {}", ok_n), Tone::Ok); }
                    if manual_n > 0 { tag(ui, format!("需手动处理 {}", manual_n), Tone::Warn); }
                    if fail_n > 0 { tag(ui, format!("失败 {}", fail_n), Tone::Danger); }
                });
                ui.text(format!("本次选项：一个失败就停 {} · 装完自动重启电脑 {}", if app.updates.batch_run_fail_fast { "开启" } else { "关闭" }, if app.updates.batch_run_auto_restart { "开启" } else { "关闭" })).text_sm().muted();
                if items.is_empty() {
                    ui.text("本次没有逐项结果。").text_sm().muted();
                } else {
                    ui.scroll().w_fill().max_h(320.0).children(|ui| {
                        ui.column().w_fill().gap(6.0).children(|ui| {
                            for (name, ok, text) in &items {
                                let manual = is_manual(*ok, text);
                                let color = if *ok { Tone::Ok } else if manual { Tone::Warn } else { Tone::Danger };
                                let (_, fg) = super::tag_colors(&ui.theme(), color);
                                let status = if *ok { "升级成功" } else if manual { "需手动处理" } else { "升级失败" };
                                ui.row().w_fill().gap(8.0).items_start().children(|ui| {
                                    let _ = ui.icon(if *ok { IconName::Check } else { IconName::Warning }).size(14.0).text_color(fg);
                                    ui.column().w_fill().gap(1.0).children(|ui| {
                                        ui.text(format!("{} {}", name, status)).text_size(12.0).font_medium();
                                        if !text.is_empty() { ui.text(super::wrap_long(text)).text_size(12.0).muted().w_fill(); }
                                    });
                                });
                            }
                        });
                    });
                }
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    ui.spacer();
                    if ui.button("复制日志").outline().icon(IconName::Copy).clicked() { ui.copy_text(&log); }
                    if ui.button("关闭").primary().clicked() { ui.close_dialog("updates_result"); }
                });
            });
        }
    }
    ui.row().w_fill().items_center().children(|ui| {
        ui.text("所有升级先写快照，失败可回滚").text_sm().muted();
        ui.spacer();
        ui.text(format!("StackDeck v{}", env!("CARGO_PKG_VERSION"))).text_sm().mono().muted();
    });
}

pub fn history_ui(app: &mut AppState, ui: &mut Ui<'_>) {
    page_header(ui, "操作存根", "历史与回滚",
        "每次升级、卸载、迁移和驱动操作都会留下记录，写清改了什么、结果如何，以及能不能回滚。",
        |ui| {
            if ui.button("查看还原点").outline().icon(IconName::History).clicked() {
                let _ = stackcore::util::quiet_command("rstrui.exe").spawn();
            }
            if ui.button("创建系统还原点").primary().icon(IconName::ShieldCheck).clicked() {
                crate::spawn_job(ui, &app.tx, || match stackcore::features::restore_point("StackDeck 手动备份") {
                    Ok(m) => Msg::Done(Ok(m)), Err(e) => Msg::Done(Err(format!("创建还原点失败：{e}")))
                });
            }
        });
    if app.loading && app.db.history.is_empty() {
        super::loading_skeleton(ui, "正在读取操作记录…", 8);
        return;
    }
    callout(ui, "回滚只按当时的清单做逆操作。如果之后又装过同名的程序，回滚会先提示冲突，不会硬覆盖。", true, false);
    let all = &app.db.history;
    let count = |f: u8| all.iter().filter(|h| match f { 1 => h.rollback_state == "available", 2 => h.rollback_state == "rolled_back", 3 => h.rollback_state != "available" && h.rollback_state != "rolled_back", _ => true }).count();
    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
        ui.container(cpui::Style::row().w(420.0)).children(|ui| {
            let search = ui.text_input(&mut app.history_page.query).w_fill().placeholder("搜程序名或操作类型").icon(IconName::Search).clearable().response();
            if app.focus_search { app.focus_search = false; ui.focus(&search); }
            if app.history_page.query.is_empty() && !search.focused() { crate::search_kbd(ui); }
        });
        for (label, f) in [("全部", 0u8), ("可回滚", 1), ("已回滚", 2), ("不可回滚", 3)] {
            if super::chip_tab(ui, label, count(f), app.history_page.filter == f) { app.history_page.filter = f; }
        }
        ui.spacer();
        ui.text(format!("共 {} 条记录", all.len())).text_sm().muted();
    });
    let q = app.history_page.query.trim().to_lowercase();
    let list: Vec<&HistoryEntry> = all.iter().filter(|h| {
        let f_ok = match app.history_page.filter { 1 => h.rollback_state == "available", 2 => h.rollback_state == "rolled_back", 3 => h.rollback_state != "available" && h.rollback_state != "rolled_back", _ => true };
        f_ok && (q.is_empty() || h.title.to_lowercase().contains(&q) || h.program.to_lowercase().contains(&q) || h.detail.to_lowercase().contains(&q))
    }).collect();
    let mut selected = app.history_page.selected.clone();
    if selected.as_ref().map(|id| !list.iter().any(|h| h.id == *id)).unwrap_or(true) { selected = list.first().map(|h| h.id.clone()); }
    let sel_data = selected.as_ref().and_then(|id| list.iter().find(|h| h.id == *id)).map(|h| (*h).clone());
    let mut ask_rollback: Option<String> = None;
    let mut open_manifest = false;
    let mut create_rp = false;
    let mut reset_history_filter = false;
    ui.row().w_fill().gap(14.0).items_start().children(|ui| {
        ui.column().w_fill().children(|ui| {
            list_panel(ui, "操作记录", &format!("显示 {} 条", list.len()), |ui| {
                if list.is_empty() { empty_state(ui, if all.is_empty() { "还没有操作记录" } else { "没有匹配的记录" }, "完成一次安装、卸载或迁移后会出现在这里。"); return; }
                ui.scroll().w_fill().max_h(560.0).children(|ui| {
                    ui.column().w_fill().gap(0.0).children(|ui| {
                        for h in &list {
                            let tags = vec![rollback_tag(&h.rollback_state)];
                            let sub = history_sub(h);
                            let title = shorten_text(&history_title(h), 44);
                            let badge = history_badge(h);
                            if soft_row(ui, &h.id, history_icon(&h.action), &title, &tags, &sub, &badge, false, None, selected.as_deref() == Some(h.id.as_str())) {
                                selected = Some(h.id.clone());
                            }
                        }
                    });
                });
                ui.container(cpui::Style::row().w_fill().h(1.0).bg(super::row_line(&ui.theme())));
                ui.row().w_fill().gap(8.0).items_center().px(14.0).py(10.0).children(|ui| {
                    ui.text(format!("共 {} 条，显示 {} 条", all.len(), list.len())).text_sm().muted();
                    ui.spacer();
                    if ui.button("看全部").small().link().icon(IconName::ArrowRight).clicked() { reset_history_filter = true; }
                });
            });
        });
        ui.column().w(408.0).children(|ui| {
            if let Some(h) = &sel_data {
                let pub_line = format!("{} · {}", if h.program.is_empty() { "—" } else { &h.program }, short_time(h.created));
                let (result_text, result_tone) = match h.result.as_str() { "ok" => ("成功", Tone::Ok), "warn" => ("警告", Tone::Warn), _ => ("失败", Tone::Danger) };
                let tags: Vec<(&str, Tone)> = vec![(action_label(&h.action), Tone::Neutral), (result_text, result_tone)];
                detail_panel(ui, history_icon(&h.action), "选中这条改了什么", &pub_line, &tags, |ui| {
                    if h.rollback_state == "available" && h.undo.is_some() {
                        let label = h.undo.as_ref().map(|u| if u.old_version.is_empty() { "回滚到这条记录".to_string() } else { format!("回滚到 {}", u.old_version) }).unwrap_or_else(|| "回滚到这条记录".to_string());
                        if ui.button(label).primary().icon(IconName::Rollback).clicked() { ask_rollback = Some(h.id.clone()); }
                    }
                    if h.undo.is_some() {
                        if ui.button("看完整清单").outline().small().icon(IconName::FileText).clicked() { open_manifest = true; }
                    }
                }, |ui| {
                    kv(ui, "操作记录", &h.title);
                    kv(ui, "改动类型", history_change_type(&h.action));
                    if let Some(undo) = &h.undo {
                        kv(ui, "文件", &format!("{} 个", undo.moved.len()));
                        kv(ui, "注册表", &format!("{} 条键值", undo.regs.len()));
                        if !undo.created_dirs.is_empty() { kv(ui, "新建目录", &format!("{} 个", undo.created_dirs.len())); }
                        if !undo.old_version.is_empty() { kv(ui, "回滚目标版本", &undo.old_version); }
                        if !undo.rollback_asset.is_empty() { kv(ui, "旧安装包", &undo.rollback_asset); }
                    } else {
                        kv(ui, "改动清单", "没有可回滚的快照");
                    }
                    kv(ui, "服务 / 启动项", "未记录");
                    kv(ui, "可回滚", rollback_tag(&h.rollback_state).0);
                    ui.container(cpui::Style::row().w_fill().mt(11.0)).children(|ui| { ui.text("记录信息").text_size(11.0).font_semibold().muted().letter_spacing(1.32); });
                    kv(ui, "记录 ID", &h.id);
                    kv(ui, "动作", action_label(&h.action));
                    kv(ui, "程序", if h.program.is_empty() { "—" } else { &h.program });
                    kv(ui, "结果", result_text);
                    kv(ui, "回滚状态", rollback_tag(&h.rollback_state).0);
                    ui.container(cpui::Style::row().w_fill().mt(11.0)).children(|ui| { ui.text("详情").text_size(11.0).font_semibold().muted().letter_spacing(1.32); });
                    ui.text(super::wrap_long(&h.detail)).text_size(12.0).selectable().w_fill();
                    if !(h.rollback_state == "available" && h.undo.is_some()) {
                        ui.container(cpui::Style::row().w_fill().pt(4.0)).children(|ui| { ui.text("这条记录没有可用的回滚快照。").text_size(12.0).muted(); });
                    }
                    callout(ui, "回滚会关掉正在跑的程序再动手。没保存的文档会丢，先自己存一下。", false, true);
                    let t = ui.theme();
                    ui.container(cpui::Style::column().w_fill().gap(6.0).p(10.0).mt(2.0).bg(super::signal_wash(&t)).border(1.0, super::signal_border(&t)).rounded(8.0)).children(|ui| {
                        ui.text("系统还原点").text_size(12.0).font_semibold();
                        ui.text("可在 Windows 系统还原中查看最近一次的自动还原点与占用量。").text_sm().muted();
                        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                            if ui.button("创建还原点").outline().small().icon(IconName::ShieldCheck).clicked() { create_rp = true; }
                            if ui.button("查看还原点").outline().small().icon(IconName::History).clicked() {
                                let _ = stackcore::util::quiet_command("rstrui.exe").spawn();
                            }
                        });
                    });
                });
            } else {
                panel(ui, "", "", |ui| empty_state(ui, "还没有选中记录", "在左侧点一条操作记录查看详情。"));
            }
        });
    });
    if reset_history_filter {
        app.history_page.filter = 0;
        app.history_page.query.clear();
    }
    app.history_page.selected = selected;
    if open_manifest { ui.open_dialog("history_manifest"); }
    if let Some(id) = ask_rollback {
        app.history_page.pending_rollback = Some(id);
        ui.open_dialog("history_rollback_confirm");
    }
    if create_rp {
        crate::spawn_job(ui, &app.tx, || match stackcore::features::restore_point("StackDeck 手动备份") {
            Ok(m) => Msg::Done(Ok(m)), Err(e) => Msg::Done(Err(format!("创建还原点失败：{e}")))
        });
    }
    if let Some(id) = app.history_page.pending_rollback.clone() {
        let target = app.db.history.iter().find(|h| h.id == id).cloned();
        if let Some(h) = target {
            let confirmed = ui.alert_dialog("history_rollback_confirm", format!("回滚 {}？", h.program))
                .description(format!("按当时记下的清单做逆操作，把「{}」恢复到这条记录之前的状态。回滚会覆盖这之后对该目录的改动；回滚前会先拍一份当前状态，回滚本身也能撤销。", h.title))
                .cancel("取消").confirm("回滚").danger().confirmed();
            if confirmed {
                app.history_page.pending_rollback = None;
                crate::spawn_job(ui, &app.tx, move || match stackcore::features::rollback_operation(&id) {
                    Ok(_) => Msg::Done(Ok("已执行回滚".into())), Err(e) => Msg::Done(Err(format!("回滚失败：{e}")))
                });
            } else if ui.dialog_dismissed("history_rollback_confirm") {
                app.history_page.pending_rollback = None;
            }
        } else {
            app.history_page.pending_rollback = None;
        }
    }
    if ui.is_dialog_open("history_manifest") {
        if let Some(h) = &sel_data {
            let _ = ui.dialog("history_manifest").title(format!("完整清单 · {}", h.title)).children(|ui| {
                ui.text(format!("{} · {} · {}", h.action, h.program, format_time(h.created))).text_sm().muted();
                if let Some(undo) = &h.undo {
                    if !undo.old_version.is_empty() || !undo.rollback_asset.is_empty() {
                        ui.text(format!("回滚目标版本：{} · 旧安装包：{}", if undo.old_version.is_empty() { "—" } else { &undo.old_version }, if undo.rollback_asset.is_empty() { "—" } else { &undo.rollback_asset })).text_sm().muted();
                    }
                    ui.text(format!("移动的文件（{}）", undo.moved.len())).text_size(12.0).font_semibold();
                    if undo.moved.is_empty() {
                        ui.text("无").text_sm().muted();
                    } else {
                        ui.scroll().w_fill().max_h(150.0).children(|ui| {
                            ui.column().w_fill().gap(3.0).children(|ui| {
                                for (from, to) in &undo.moved {
                                    ui.text(super::wrap_long(&format!("{} → {}", from, to))).text_size(12.0).selectable().w_fill();
                                }
                            });
                        });
                    }
                    ui.text(format!("注册表（{}）", undo.regs.len())).text_size(12.0).font_semibold();
                    if undo.regs.is_empty() {
                        ui.text("无").text_sm().muted();
                    } else {
                        ui.scroll().w_fill().max_h(150.0).children(|ui| {
                            ui.column().w_fill().gap(3.0).children(|ui| {
                                for (path, name, old) in &undo.regs {
                                    ui.text(super::wrap_long(&format!("{} | {} = {}", path, name, if old.is_empty() { "（空）" } else { old.as_str() }))).text_size(12.0).selectable().w_fill();
                                }
                            });
                        });
                    }
                    if !undo.created_dirs.is_empty() {
                        ui.text(format!("新建目录（{}）", undo.created_dirs.len())).text_size(12.0).font_semibold();
                        ui.scroll().w_fill().max_h(100.0).children(|ui| {
                            ui.column().w_fill().gap(3.0).children(|ui| {
                                for dir in &undo.created_dirs {
                                    ui.text(super::wrap_long(dir)).text_size(12.0).selectable().w_fill();
                                }
                            });
                        });
                    }
                } else {
                    ui.text("这条记录没有可用的回滚快照。").text_sm().muted();
                }
                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                    ui.spacer();
                    if ui.button("关闭").primary().clicked() { ui.close_dialog("history_manifest"); }
                });
            });
        }
    }
}

pub fn activity_ui(app: &mut AppState, ui: &mut Ui<'_>) {
    page_header(ui, "运行记录", "活动记录",
        "升级、卸载、迁移、驱动操作和更新源核对都在这里留痕，每条记录写清时间、结果和细节。",
        |ui| {
            if ui.button("导出日志").outline().icon(IconName::Upload).clicked() {
                let history = app.db.history.clone();
                crate::spawn_job(ui, &app.tx, move || {
                    let dir = stackcore::diagnostics::log_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    let path = dir.join(format!("activity-export-{}.json", stackcore::util::now_unix()));
                    match serde_json::to_string_pretty(&history) {
                        Ok(text) => match std::fs::write(&path, text) { Ok(()) => Msg::Done(Ok(format!("已导出活动日志：{}", path.display()))), Err(e) => Msg::Done(Err(format!("导出失败：{e}"))) },
                        Err(e) => Msg::Done(Err(format!("导出失败：{e}"))),
                    }
                });
            }
            if ui.button("只看失败").outline().icon(IconName::Warning).clicked() { app.activity.kind = if app.activity.kind == "fail" { "all".into() } else { "fail".into() }; }
            if ui.button("刷新").primary().icon(IconName::Refresh).loading(app.loading).clicked() { app.need_reload = true; }
        });
    if app.loading && app.db.history.is_empty() {
        super::loading_skeleton(ui, "正在读取活动记录…", 8);
        return;
    }
    let all = &app.db.history;
    let q = app.activity.query.trim().to_lowercase();
    let kind_now = app.activity.kind.clone();
    let list: Vec<&HistoryEntry> = all.iter().filter(|h| {
        let ok_kind = match kind_now.as_str() {
            "fail" => h.result != "ok",
            "upgrade" => h.action == "upgrade", "uninstall" => h.action == "uninstall",
            "migrate" => h.action == "migrate", "capture" => h.action == "capture" || h.action == "install",
            _ => true,
        };
        ok_kind && (q.is_empty() || h.title.to_lowercase().contains(&q) || h.program.to_lowercase().contains(&q) || h.detail.to_lowercase().contains(&q))
    }).collect();
    let last_checked = history_last_checked(app);
    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
        ui.container(cpui::Style::row().w(420.0)).children(|ui| {
            let search = ui.text_input(&mut app.activity.query).w_fill().placeholder("搜程序名、路径或退出码").icon(IconName::Search).clearable().response();
            if app.focus_search { app.focus_search = false; ui.focus(&search); }
            if app.activity.query.is_empty() && !search.focused() { crate::search_kbd(ui); }
        });
        let kinds = [("全部", "all"), ("升级", "upgrade"), ("卸载", "uninstall"), ("录制", "capture"), ("失败", "fail")];
        for (label, kind) in kinds {
            let c = if kind == "fail" { all.iter().filter(|h| h.result != "ok").count() } else { all.iter().filter(|h| kind == "all" || h.action == kind || (kind == "capture" && h.action == "install")).count() };
            let on = app.activity.kind == kind;
            if super::chip_tab(ui, label, c, on) { app.activity.kind = kind.into(); }
        }
        ui.spacer();
        if let Some((text, tone)) = &last_checked { tag(ui, text, *tone); }
    });
    let upgrade_ok = all.iter().filter(|h| h.action == "upgrade" && h.result == "ok").count();
    let uninstall_ok = all.iter().filter(|h| h.action == "uninstall" && h.result == "ok").count();
    let fail_count = all.iter().filter(|h| h.result != "ok" && h.result != "warn").count();
    let rollback_count = all.iter().filter(|h| h.rollback_state == "available").count();
    let source_total = app.db.sources.len() + app.db.web_sources.len() + app.db.winget_sources.len()
        + app.db.chocolatey_sources.len() + app.db.scoop_sources.len();
    let mut open_log: Option<String> = None;
    let mut goto_history: Option<String> = None;
    let mut goto_rollback: Option<String> = None;
    let mut goto_sources = false;
    let mut goto_update: Option<String> = None;
    ui.row().w_fill().gap(14.0).items_start().children(|ui| {
        ui.column().w_fill().children(|ui| {
            card(ui, "活动记录", &format!("显示最近 {} 条", list.len()), |ui| {
                if list.is_empty() { empty_state(ui, "还没有操作记录", "升级、卸载、迁移等操作会写入这里。"); return; }
                ui.scroll().w_fill().max_h(620.0).children(|ui| {
                    ui.column().w_fill().gap(12.0).children(|ui| {
                        let mut last_date = String::new();
                        for h in &list {
                            let date = super::format_time(h.created).chars().take(10).collect::<String>();
                            if date != last_date {
                                ui.row().w_fill().items_center().children(|ui| { ui.text(&date).text_sm().font_semibold(); ui.spacer(); });
                                last_date = date;
                            }
                            let color = if h.result == "ok" { Tone::Ok } else if h.result == "warn" { Tone::Warn } else { Tone::Danger };
                            let (_, fg) = super::tag_colors(&ui.theme(), color);
                            ui.row().w_fill().gap(10.0).items_start().children(|ui| {
                                ui.container(cpui::Style::column().w(10.0).pt(5.0).gap(2.0)).children(|ui| { ui.container(cpui::Style::row().w(8.0).h(8.0).rounded(4.0).bg(fg)); });
                                ui.column().w_fill().gap(3.0).children(|ui| {
                                    ui.row().w_fill().items_center().children(|ui| {
                                        ui.text(&h.title).font_semibold().truncate().w_fill();
                                        ui.text(format_time(h.created)).text_sm().mono().muted();
                                    });
                                    ui.text(format!("{} · {}", action_label(&h.action), if h.program.is_empty() { "—" } else { &h.program })).text_sm().muted();
                                    ui.text(super::wrap_long(&history_brief(h))).text_size(12.0).selectable().w_fill();
                                    ui.row().w_fill().gap(8.0).items_center().flex_wrap().children(|ui| {
                                        if h.result != "ok" { tag(ui, if h.result == "warn" { "警告" } else { "失败" }, if h.result == "warn" { Tone::Warn } else { Tone::Danger }); }
                                        if ui.button("看这次改了什么").small().link().icon(IconName::ExternalLink).clicked() { goto_history = Some(h.id.clone()); }
                                        if h.rollback_state == "available" && h.undo.is_some() {
                                            if ui.button("恢复").small().link().icon(IconName::Rollback).clicked() { goto_rollback = Some(h.id.clone()); }
                                        }
                                        if matches!(h.action.as_str(), "repo_import" | "repo_prune" | "repo_clear" | "download") {
                                            if ui.button("看源清单").small().link().icon(IconName::Layers).clicked() { goto_sources = true; }
                                        }
                                        if matches!(h.action.as_str(), "upgrade" | "download" | "capture" | "install" | "rollback") {
                                            if ui.button("查看更新").small().link().icon(IconName::Download).clicked() { goto_update = Some(h.program.clone()); }
                                        }
                                        if ui.button("查看完整日志").small().link().icon(IconName::FileText).clicked() { open_log = Some(h.id.clone()); }
                                    });
                                });
                            });
                        }
                    });
                });
            });
        });
        ui.column().w(380.0).children(|ui| {
            card(ui, "统计", &format!("共 {} 条记录", all.len()), |ui| {
                kv(ui, "升级成功", &format!("{} 次", upgrade_ok));
                kv(ui, "卸载成功", &format!("{} 次", uninstall_ok));
                kv(ui, "失败", &format!("{} 次", fail_count));
                kv(ui, "可回滚", &format!("{} 条", rollback_count));
                kv(ui, "手动登记源", &format!("{} 个源已加入", source_total));
                kv(ui, "记录总数", &all.len().to_string());
            });
            callout(ui, "每条升级和卸载都会先写进可撤销的操作记录。失败的操作不会留下半截状态，能退就退。", true, false);
            callout(ui, "日志默认保留 90 天，删除清单和回滚快照单独存放，不受日志清理影响。", false, false);
        });
    });
    if let Some(id) = goto_history {
        app.history_page.query.clear();
        app.history_page.filter = 0;
        app.history_page.selected = Some(id);
        app.page = crate::Page::History;
    }
    if let Some(id) = goto_rollback {
        app.history_page.query.clear();
        app.history_page.filter = 0;
        app.history_page.selected = Some(id.clone());
        app.history_page.pending_rollback = Some(id);
        app.page = crate::Page::History;
        ui.open_dialog("history_rollback_confirm");
    }
    if goto_sources { app.page = crate::Page::Sources; }
    if let Some(program) = goto_update {
        let key = find_update_key(&collect_updates(app), &program);
        reveal_update(app, key);
    }
    if let Some(id) = open_log {
        app.activity.log_open = Some(id);
        ui.open_dialog("activity_log");
    }
    let log_entry = app.activity.log_open.as_ref().and_then(|id| app.db.history.iter().find(|h| &h.id == id)).cloned();
    if let Some(h) = log_entry {
        let mut close_log = false;
        let _ = ui.dialog("activity_log").title(format!("完整日志 · {}", h.title)).children(|ui| {
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                tag(ui, action_label(&h.action), Tone::Neutral);
                if h.result == "ok" { tag(ui, "成功", Tone::Ok); } else if h.result == "warn" { tag(ui, "警告", Tone::Warn); } else { tag(ui, "失败", Tone::Danger); }
                ui.spacer();
                ui.text(format_time(h.created)).text_sm().mono().muted();
            });
            ui.text(format!("{} · {}", h.program, h.title)).text_sm().muted();
            ui.scroll().w_fill().max_h(360.0).children(|ui| {
                ui.text(&h.detail).text_size(12.0).selectable().w_fill();
            });
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                if ui.button("复制日志").outline().icon(IconName::Copy).clicked() { ui.copy_text(&h.detail); }
                ui.spacer();
                if ui.button("关闭").primary().clicked() { close_log = true; }
            });
        });
        if close_log {
            ui.close_dialog("activity_log");
            app.activity.log_open = None;
        }
    }
    if ui.dialog_dismissed("activity_log") {
        app.activity.log_open = None;
    }
}

fn history_last_checked(app: &AppState) -> Option<(String, Tone)> {
    let mut latest = 0u64;
    for s in &app.db.sources { if s.checked_at > latest { latest = s.checked_at; } }
    for s in &app.db.web_sources { if s.checked_at > latest { latest = s.checked_at; } }
    for s in &app.db.winget_sources { if s.checked_at > latest { latest = s.checked_at; } }
    for s in &app.db.chocolatey_sources { if s.checked_at > latest { latest = s.checked_at; } }
    for s in &app.db.scoop_sources { if s.checked_at > latest { latest = s.checked_at; } }
    if latest > 0 { Some((format!("最近核对 {}", format_time(latest)), Tone::Ok)) } else { None }
}
