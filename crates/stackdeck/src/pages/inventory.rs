use cpui::{IconName, Ui};
use serde_json::Value;
use stackcore::model::Program;
use stackcore::store::{self, GithubSource, HistoryEntry};

use crate::{AppState, Msg};
use super::{Tone, panel, card, list_panel, list_toolbar_panel, detail_panel, kv, empty_state, page_header, stats_row, callout, chip, soft_row, soft_row_action, tag, format_time};

#[derive(Default)]
pub struct SoftwareState { pub query: String, pub selected: Option<String>, pub filter: u8 }
#[derive(Default)]
pub struct UpdatesState { pub query: String, pub show_all: bool, pub busy: bool, pub kind_filter: u8 }
#[derive(Default)]
pub struct HistoryState { pub query: String, pub selected: Option<String>, pub filter: u8 }
#[derive(Default)]
pub struct ActivityState { pub query: String, pub kind: String, pub fail_only: bool }

fn prov_tag(p: &Program) -> Option<(&'static str, Tone)> {
    match p.provenance {
        Some(stackcore::model::Provenance::Github) => Some(("GitHub", Tone::Github)),
        Some(stackcore::model::Provenance::Msi) => Some(("MSI", Tone::Msi)),
        Some(stackcore::model::Provenance::Store) => Some(("商店", Tone::Store)),
        Some(stackcore::model::Provenance::Winget) => Some(("winget", Tone::Winget)),
        _ => None,
    }
}

fn latest_for(app: &AppState, p: &Program) -> Option<String> {
    for s in &app.db.sources {
        if s.status != "ok" { continue; }
        if stackcore::updates::installed_program_for(s, std::slice::from_ref(p)).is_some()
            && stackcore::updates::is_newer(&p.version, &s.latest_version)
        {
            return Some(s.latest_version.clone());
        }
    }
    None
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
            if ui.button("核对更新").outline().icon(IconName::Sync).clicked() { app.page = crate::Page::Updates; }
            if ui.button("刷新清单").primary().icon(IconName::Refresh).loading(app.loading).clicked() {
                stackcore::inventory::invalidate_cache();
                app.need_reload = true;
            }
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
        ("未做安装追踪", untraced.to_string(), "卸载后可能留残留".into(), false),
        ("本地安装包仓库", format!("{} 个", app.repo.len()), format!("占 {}，断网也能重装", stackcore::util::human_size(repo_bytes)), false),
    ]);

    let total = app.programs.len();
    let mut rows: Vec<SoftData> = Vec::new();
    let q = app.software.query.trim().to_lowercase();
    for p in &app.programs {
        let latest = latest_for(app, p);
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
    let cat_count = |f: u8| app.programs.iter().filter(|p| super::app_category(p) == f).count();
    let recent_n = app.programs.iter().filter(|p| super::is_recent_install(p)).count();
    let chips: [(&str, u8, usize); 5] = [
        ("应用程序", 0, cat_count(0)), ("系统组件", 1, cat_count(1)), ("隐藏组件", 2, cat_count(2)),
        ("商店应用", 3, cat_count(3)), ("最近安装", 4, recent_n),
    ];
    ui.container(cpui::Style::row().w_fill().flex_wrap().gap(10.0).items_center()).children(|ui| {
        ui.text_input(&mut app.software.query).w(420.0).placeholder("按名称、发布者、安装路径搜索").icon(IconName::Search).clearable();
        for (label, f, count) in chips {
            if super::chip_tab(ui, label, count, app.software.filter == f) { app.software.filter = f; }
        }
        ui.spacer();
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
            list_toolbar_panel(ui, &format!("共 {} 个程序，显示 {} 个", total, rows.len()), "排序 名称 A→Z", |ui| {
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
                            app.page = crate::Page::Updates;
                        }
                    }
                    if ui.button("卸载").danger().outline().icon(IconName::Trash).clicked() {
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
}

fn collect_updates(app: &AppState) -> Vec<UpRow> {
    let mut out = Vec::new();
    for s in &app.db.sources {
        let avail = s.status == "ok" && stackcore::updates::is_newer(&s.local_version, &s.latest_version);
        out.push(UpRow { kind: "GitHub", id: s.id.clone(), package_id: String::new(), program: s.program.clone(),
            local: s.local_version.clone(), latest: s.latest_version.clone(),
            reason: if s.reason.is_empty() { s.status.clone() } else { s.reason.clone() }, available: avail, prerelease: s.prerelease, downloaded: s.download_ready });
    }
    for s in &app.db.web_sources {
        let avail = stackcore::updates::is_newer(&s.local_version, &s.latest_version);
        out.push(UpRow { kind: "网页", id: s.id.clone(), package_id: String::new(),
            program: if s.program.is_empty() { s.name.clone() } else { s.program.clone() },
            local: s.local_version.clone(), latest: s.latest_version.clone(),
            reason: if s.reason.is_empty() { s.status.clone() } else { s.reason.clone() }, available: avail, prerelease: false, downloaded: false });
    }
    for s in &app.db.winget_sources {
        let avail = s.status == "ok" && stackcore::updates::is_newer(&s.local_version, &s.latest_version);
        out.push(UpRow { kind: "Winget", id: s.id.clone(), package_id: s.package_id.clone(),
            program: if s.program.is_empty() { s.package_id.clone() } else { s.program.clone() },
            local: s.local_version.clone(), latest: s.latest_version.clone(),
            reason: if s.reason.is_empty() { s.status.clone() } else { s.reason.clone() }, available: avail, prerelease: false, downloaded: false });
    }
    for s in &app.db.chocolatey_sources {
        let avail = s.status == "ok" && stackcore::updates::is_newer(&s.local_version, &s.latest_version);
        out.push(UpRow { kind: "Chocolatey", id: s.id.clone(), package_id: s.package_id.clone(),
            program: if s.program.is_empty() { s.package_id.clone() } else { s.program.clone() },
            local: s.local_version.clone(), latest: s.latest_version.clone(),
            reason: if s.reason.is_empty() { s.status.clone() } else { s.reason.clone() }, available: avail, prerelease: false, downloaded: false });
    }
    for s in &app.db.scoop_sources {
        let avail = stackcore::updates::is_newer(&s.local_version, &s.latest_version);
        out.push(UpRow { kind: "Scoop", id: s.id.clone(), package_id: s.package_id.clone(),
            program: if s.program.is_empty() { s.package_id.clone() } else { s.program.clone() },
            local: s.local_version.clone(), latest: s.latest_version.clone(),
            reason: if s.reason.is_empty() { s.status.clone() } else { s.reason.clone() }, available: avail, prerelease: false, downloaded: false });
    }
    out
}

pub(crate) fn check_all_sources() -> Result<String, String> {
    let db = store::load();
    let token = stackcore::features::stored_github_token();
    let mut n = 0usize;
    if !db.sources.is_empty() {
        let checked: Vec<GithubSource> = std::thread::scope(|scope| {
            let handles: Vec<_> = db.sources.iter().map(|s| {
                let s = s.clone(); let tok = token.clone();
                scope.spawn(move || stackcore::updates::check_source(&s, tok.as_deref()))
            }).collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        let mut fresh = store::load();
        for c in checked { if let Some(slot) = fresh.sources.iter_mut().find(|s| s.id == c.id) { *slot = c; n += 1; } }
        let _ = store::save(&fresh);
    }
    if !db.web_sources.is_empty() {
        let checked: Vec<store::WebSource> = std::thread::scope(|scope| {
            let handles: Vec<_> = db.web_sources.iter().map(|s| { let s = s.clone(); scope.spawn(move || stackcore::web_updates::check_source(&s)) }).collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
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

fn upgrade_row(kind: &str, id: &str, package_id: &str) -> Result<String, String> {
    match kind {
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
            stackcore::web_updates::download(&src)?;
            let v = stackcore::web_updates::install_downloaded(id)?;
            Ok(v.get("message").and_then(Value::as_str).unwrap_or("升级已完成").to_string())
        }
        "Winget" => stackcore::winget::upgrade(package_id),
        "Chocolatey" => stackcore::chocolatey::upgrade(package_id),
        "Scoop" => stackcore::scoop::upgrade(package_id),
        _ => Err("未知的更新源类型".into()),
    }
}

fn kind_tone(kind: &str) -> Tone {
    match kind { "GitHub" => Tone::Github, "Winget" => Tone::Winget, "Chocolatey" => Tone::Msi, "Scoop" => Tone::Store, _ => Tone::Neutral }
}

fn kind_filter_num(kind: &str) -> u8 {
    match kind { "GitHub" => 1, "网页" => 2, "Winget" => 3, "Chocolatey" => 4, "Scoop" => 5, _ => 0 }
}

pub fn updates_ui(app: &mut AppState, ui: &mut Ui<'_>) {
    page_header(ui, "更新队列", "可更新",
        "列出核对到更高版本的已安装程序。GitHub 源优先核对 SHA-256 摘要，Windows 签名仅作参考；其余来源通过各自包管理器升级。",
        |ui| {
            if ui.button("添加更新").outline().icon(IconName::Plus).clicked() { app.page = crate::Page::Sources; }
            if ui.button("重新核对").primary().icon(IconName::Refresh).loading(app.updates.busy).clicked() {
                app.updates.busy = true;
                crate::spawn_job(ui, &app.tx, || match check_all_sources() { Ok(text) => Msg::Done(Ok(text)), Err(e) => Msg::Done(Err(e)) });
            }
        });
    let rows_all = collect_updates(app);
    if (app.loading || app.updates.busy) && rows_all.is_empty() {
        super::loading_skeleton(ui, "正在核对更新源…", 8);
        return;
    }
    let (gh, web, wg, ch, sk) = crate::update_counts(&app.db);
    let available = gh + web + wg + ch + sk;
    callout(ui, &format!("{} 个更新：GitHub 更新源 {} 个，Winget 更新源 {} 个，网页更新源 {} 个，Chocolatey 更新源 {} 个，Scoop 更新源 {} 个。同一软件多个来源只保留版本号最高的来源；GitHub 源下载后核对 SHA-256，其余来源通过各自包管理器升级。", available, gh, wg, web, ch, sk), true, false);

    ui.container(cpui::Style::row().w_fill().flex_wrap().gap(8.0).items_center()).children(|ui| {
        ui.text_input(&mut app.updates.query).w(420.0).placeholder("搜索程序名、更新源或安装包").icon(IconName::Search).clearable();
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
        if app.updates.busy { let _ = ui.spinner(); }
    });

    let q = app.updates.query.trim().to_lowercase();
    let rows: Vec<&UpRow> = rows_all.iter()
        .filter(|r| r.available
            && match app.updates.kind_filter { 1 => !r.prerelease, 2 => r.prerelease, 3 => r.downloaded, 4 => !r.downloaded, _ => true }
            && (q.is_empty() || r.program.to_lowercase().contains(&q) || r.package_id.to_lowercase().contains(&q) || r.kind.to_lowercase().contains(&q)))
        .collect();
    let mut upgrade: Option<(String, String, String)> = None;
    let mut selected_idx: usize = 0;
    ui.row().w_fill().gap(14.0).items_start().children(|ui| {
        ui.column().w_fill().children(|ui| {
            list_toolbar_panel(ui, &format!("待升级 {} 个，共 {} 个更新源", available, rows_all.len()), "更新列表", |ui| {
                if rows.is_empty() {
                    empty_state(ui, if available == 0 { "目前没有可更新的软件" } else { "没有匹配的更新" }, "点右上角「重新核对」查询各更新源，或调整筛选条件。");
                    return;
                }
                ui.scroll().w_fill().max_h(560.0).children(|ui| {
                    ui.column().w_fill().gap(0.0).children(|ui| {
                        for (i, r) in rows.iter().enumerate() {
                            let tags = vec![(r.kind, kind_tone(r.kind)), (if r.prerelease { "预发布" } else { "稳定版" }, if r.prerelease { Tone::Warn } else { Tone::Ok })];
                            let dl = if r.kind == "GitHub" { if r.downloaded { " · 已下载" } else { " · 未下载" } } else { "" };
                            let sub = format!("{}{}", if r.reason.is_empty() { format!("{} → {}", r.local, r.latest) } else { format!("{} · 本地 {} → 源上 {}", r.reason, r.local, r.latest) }, dl);
                            let ver = format!("{} → {}", if r.local.is_empty() { "未知" } else { &r.local }, if r.latest.is_empty() { "—" } else { &r.latest });
                            let side = if r.available { Some(("可更新", Tone::Ok)) } else { Some(("已是最新", Tone::Neutral)) };
                            let action: Option<&str> = None;
                            let (clicked, act) = soft_row_action(ui, format!("{}-{}", r.kind, r.id), IconName::Package, &r.program, &tags, &sub, &ver, r.available, side, action, selected_idx == i);
                            if clicked { selected_idx = i; }
                            if act { upgrade = Some((r.kind.to_string(), r.id.clone(), r.package_id.clone())); }
                        }
                    });
                });
            });
        });
        ui.column().w(408.0).children(|ui| {
            if let Some(r) = rows.get(selected_idx) {
                let pub_line = format!("{} · {}", r.kind, if r.package_id.is_empty() { &r.id } else { &r.package_id });
                let status_tag = if r.available { ("可更新", Tone::Ok) } else { ("已是最新", Tone::Neutral) };
                let tags: Vec<(&str, Tone)> = vec![(r.kind, kind_tone(r.kind)), status_tag];
                detail_panel(ui, IconName::Package, &r.program, &pub_line, &tags, |ui| {
                    if r.available && !app.updates.busy {
                        if ui.button("升级").primary().icon(IconName::Download).clicked() {
                            upgrade = Some((r.kind.to_string(), r.id.clone(), r.package_id.clone()));
                        }
                    }
                }, |ui| {
                    kv(ui, "当前版本", if r.local.is_empty() { "未知" } else { &r.local });
                    kv(ui, "最新版本", if r.latest.is_empty() { "—" } else { &r.latest });
                    kv(ui, "更新源", r.kind);
                    kv(ui, "状态", &r.reason);
                });
            } else {
                panel(ui, "", "", |ui| empty_state(ui, "没有选中的更新", "在左侧选择一条更新查看详情。"));
            }
        });
    });
    if let Some((kind, id, pid)) = upgrade {
        app.updates.busy = true;
        crate::spawn_job(ui, &app.tx, move || {
            match upgrade_row(&kind, &id, &pid) { Ok(text) => Msg::Done(Ok(format!("升级完成：{}", text))), Err(e) => Msg::Done(Err(format!("升级失败：{e}"))) }
        });
    }
}

pub fn history_ui(app: &mut AppState, ui: &mut Ui<'_>) {
    page_header(ui, "操作存根", "历史与回滚",
        "每次升级、卸载、迁移和驱动操作都会留下记录，写清改了什么、结果如何，以及能不能回滚。",
        |ui| {
            if ui.button("刷新").outline().icon(IconName::Refresh).loading(app.loading).clicked() { app.need_reload = true; }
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
        ui.text_input(&mut app.history_page.query).w(420.0).placeholder("搜程序名或操作类型").icon(IconName::Search).clearable();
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
    let mut rollback: Option<String> = None;
    ui.row().w_fill().gap(14.0).items_start().children(|ui| {
        ui.column().w_fill().children(|ui| {
            list_panel(ui, "操作记录", &format!("显示 {} 条", list.len()), |ui| {
                if list.is_empty() { empty_state(ui, if all.is_empty() { "还没有操作记录" } else { "没有匹配的记录" }, "完成一次安装、卸载或迁移后会出现在这里。"); return; }
                ui.scroll().w_fill().max_h(560.0).children(|ui| {
                    ui.column().w_fill().gap(0.0).children(|ui| {
                        for h in &list {
                            let (side_text, side_tone) = match h.result.as_str() { "ok" => ("成功", Tone::Ok), "warn" => ("警告", Tone::Warn), _ => ("失败", Tone::Danger) };
                            let tags = vec![(h.action.as_str(), Tone::Neutral)];
                            let sub = format!("{} · {}", h.program, if h.detail.is_empty() { String::new() } else { h.detail.chars().take(100).collect::<String>() });
                            if soft_row(ui, &h.id, IconName::History, &h.title, &tags, &sub, &format_time(h.created), false, Some((side_text, side_tone)), selected.as_deref() == Some(h.id.as_str())) {
                                selected = Some(h.id.clone());
                            }
                        }
                    });
                });
            });
        });
        ui.column().w(408.0).children(|ui| {
            if let Some(h) = &sel_data {
                let pub_line = format!("{} · {}", h.program, format_time(h.created));
                let (result_text, result_tone) = match h.result.as_str() { "ok" => ("成功", Tone::Ok), "warn" => ("警告", Tone::Warn), _ => ("失败", Tone::Danger) };
                let tags: Vec<(&str, Tone)> = vec![(h.action.as_str(), Tone::Neutral), (result_text, result_tone)];
                detail_panel(ui, IconName::History, &h.title, &pub_line, &tags, |ui| {
                    if h.rollback_state == "available" && h.undo.is_some() {
                        if ui.button("回滚到这条记录").primary().icon(IconName::Rollback).clicked() { rollback = Some(h.id.clone()); }
                    }
                }, |ui| {
                    kv(ui, "记录 ID", &h.id);
                    kv(ui, "动作", &h.action);
                    kv(ui, "程序", &h.program);
                    kv(ui, "结果", result_text);
                    kv(ui, "回滚状态", &h.rollback_state);
                    ui.container(cpui::Style::row().w_fill().mt(11.0)).children(|ui| { ui.text("详情").text_size(11.0).font_semibold().muted().letter_spacing(1.32); });
                    ui.text(super::wrap_long(&h.detail)).text_size(12.0).selectable().w_fill();
                    if !(h.rollback_state == "available" && h.undo.is_some()) {
                        ui.container(cpui::Style::row().w_fill().pt(4.0)).children(|ui| { ui.text("这条记录没有可用的回滚快照。").text_size(12.0).muted(); });
                    }
                });
            } else {
                panel(ui, "", "", |ui| empty_state(ui, "还没有选中记录", "在左侧点一条操作记录查看详情。"));
            }
        });
    });
    app.history_page.selected = selected;
    if let Some(id) = rollback {
        crate::spawn_job(ui, &app.tx, move || match stackcore::features::rollback_operation(&id) {
            Ok(_) => Msg::Done(Ok("已执行回滚".into())), Err(e) => Msg::Done(Err(format!("回滚失败：{e}")))
        });
    }
}

pub fn activity_ui(app: &mut AppState, ui: &mut Ui<'_>) {
    page_header(ui, "运行记录", "活动记录",
        "升级、卸载、迁移、驱动操作和更新源核对都在这里留痕，每条记录写清时间、结果和细节。",
        |ui| {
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
        ui.text_input(&mut app.activity.query).w(420.0).placeholder("搜程序名、路径或退出码").icon(IconName::Search).clearable();
        let kinds = [("全部", "all"), ("升级", "upgrade"), ("卸载", "uninstall"), ("录制", "capture"), ("失败", "fail")];
        for (label, kind) in kinds {
            let c = if kind == "fail" { all.iter().filter(|h| h.result != "ok").count() } else { all.iter().filter(|h| kind == "all" || h.action == kind || (kind == "capture" && h.action == "install")).count() };
            let on = app.activity.kind == kind;
            if super::chip_tab(ui, label, c, on) { app.activity.kind = kind.into(); }
        }
        ui.spacer();
        if let Some((text, tone)) = &last_checked { tag(ui, text, *tone); }
    });
    let ok_count = all.iter().filter(|h| h.result == "ok").count();
    let warn_count = all.iter().filter(|h| h.result == "warn").count();
    let fail_count = all.iter().filter(|h| h.result != "ok" && h.result != "warn").count();
    let rollback_count = all.iter().filter(|h| h.rollback_state == "available").count();
    ui.row().w_fill().gap(14.0).items_start().children(|ui| {
        ui.column().w_fill().children(|ui| {
            card(ui, "活动记录", &format!("显示最近 {} 条", list.len()), |ui| {
                if list.is_empty() { empty_state(ui, "还没有操作记录", "升级、卸载、迁移等操作会写入这里。"); return; }
                ui.scroll().w_fill().max_h(620.0).children(|ui| {
                    ui.column().w_fill().gap(12.0).children(|ui| {
                        for h in &list {
                            let color = if h.result == "ok" { Tone::Ok } else if h.result == "warn" { Tone::Warn } else { Tone::Danger };
                            let (_, fg) = super::tag_colors(&ui.theme(), color);
                            ui.row().w_fill().gap(10.0).items_start().children(|ui| {
                                ui.container(cpui::Style::column().w(10.0).pt(5.0).gap(2.0)).children(|ui| { ui.container(cpui::Style::row().w(8.0).h(8.0).rounded(4.0).bg(fg)); });
                                ui.column().w_fill().gap(3.0).children(|ui| {
                                    ui.row().w_fill().items_center().children(|ui| {
                                        ui.text(&h.title).font_semibold();
                                        ui.spacer();
                                        ui.text(format_time(h.created)).text_sm().mono().muted();
                                    });
                                    ui.text(format!("{} · {}", h.action, h.program)).text_sm().muted();
                                    ui.text(super::wrap_long(&h.detail)).text_size(12.0).selectable().w_fill();
                                    if h.result != "ok" { tag(ui, if h.result == "warn" { "警告" } else { "失败" }, if h.result == "warn" { Tone::Warn } else { Tone::Danger }); }
                                });
                            });
                        }
                    });
                });
            });
        });
        ui.column().w(380.0).children(|ui| {
            card(ui, "统计", &format!("共 {} 条记录", all.len()), |ui| {
                kv(ui, "成功", &format!("{} 次", ok_count));
                kv(ui, "警告", &format!("{} 次", warn_count));
                kv(ui, "失败", &format!("{} 次", fail_count));
                kv(ui, "可回滚", &format!("{} 条", rollback_count));
                kv(ui, "记录总数", &all.len().to_string());
            });
            callout(ui, "每条升级和卸载都会先写进可撤销的操作记录。失败的操作不会留下半截状态，能退就退。", true, false);
            callout(ui, "日志默认保留 90 天，删除清单和回滚快照单独存放，不受日志清理影响。", false, false);
        });
    });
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