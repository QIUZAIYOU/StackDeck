use cpui::{IconName, Style, Ui};
use stackcore::store::{self, GithubSource, WebSource, WingetSource, ChocolateySource, ScoopSource};
use stackcore::updates;

use crate::{AppState, Msg};
use super::{Tone, page_header, stats_row, panel, card, empty_state, callout, chip_tab, tag, format_time};

const SELF_SOURCE_ERR: &str = "StackDeck 自身的更新由软件内的检查更新负责，不能添加为更新源。";

#[derive(Default)]
pub struct SourcesState {
    pub tab: u8,
    pub filter: u8,
    pub guesses: Vec<(String, String, String)>,
    pub query: String,
    pub busy: bool,
    /// 手动添加更新源对话框：是否打开、从哪个页签打开、连通性测试结果与所测目标。
    pub add_open: bool,
    pub add_tab: u8,
    pub test_result: Option<(bool, String)>,
    pub test_target: String,
    pub new_repo: String,
    pub new_program: String,
    pub new_web_name: String,
    pub new_web_url: String,
    pub new_winget_id: String,
    pub new_winget_program: String,
    pub new_choco_id: String,
    pub new_choco_program: String,
    pub new_scoop_id: String,
    pub new_scoop_program: String,
    pub web_advanced: bool,
    pub new_web_program: String,
    pub new_web_version_regex: String,
    pub new_web_download_regex: String,
    pub new_web_version_source: String,
    pub new_web_version_source_regex: String,
    pub new_web_manual_version: String,
    pub new_web_direct_url: String,
    /// 网页源「绑定程序」选择器：当前正在绑定的网页源 id 与搜索词
    pub bind_web_id: String,
    pub bind_query: String,
    pub web_more: Option<String>,
    /// 单个更新源编辑对话框的草稿字段
    pub edit_kind: String,
    pub edit_id: String,
    pub edit_program: String,
    pub edit_repo: String,
    pub edit_asset: String,
    pub edit_prerelease: bool,
    pub edit_package_id: String,
    pub edit_web_name: String,
    pub edit_web_url: String,
    pub edit_web_version_regex: String,
    pub edit_web_download_regex: String,
    pub edit_web_version_source: String,
    pub edit_web_version_source_regex: String,
    pub edit_web_manual_version: String,
    pub edit_web_direct_url: String,
    /// GitHub 批量编辑对话框
    pub batch_open: bool,
    pub batch_checked: Vec<(String, bool)>,
    pub batch_set_pre: bool,
    pub batch_pre: bool,
    pub batch_set_program: bool,
    pub batch_program: String,
}

fn check_one(kind: &str, id: &str) -> Result<String, String> {
    let db = store::load();
    match kind {
        "github" => {
            let src = db.sources.iter().find(|s| s.id == id).cloned().ok_or("找不到这个 GitHub 更新源")?;
            let token = stackcore::features::stored_github_token();
            let checked = updates::check_source(&src, token.as_deref());
            let mut fresh = store::load();
            if let Some(slot) = fresh.sources.iter_mut().find(|s| s.id == id) { *slot = checked.clone(); }
            store::save(&fresh)?;
            Ok(format!("{}：源上 {}（本地 {}）", checked.program, if checked.latest_version.is_empty() { "—" } else { &checked.latest_version }, if checked.local_version.is_empty() { "未知" } else { &checked.local_version }))
        }
        "web" => {
            let src = db.web_sources.iter().find(|s| s.id == id).cloned().ok_or("找不到这个网页更新源")?;
            let checked = stackcore::web_updates::check_source(&src);
            let mut fresh = store::load();
            if let Some(slot) = fresh.web_sources.iter_mut().find(|s| s.id == id) { *slot = checked.clone(); }
            store::save(&fresh)?;
            Ok(format!("{}：源上 {}", checked.name, if checked.latest_version.is_empty() { "—" } else { &checked.latest_version }))
        }
        "winget" => {
            let src = db.winget_sources.iter().find(|s| s.id == id).cloned().ok_or("找不到这个 Winget 更新源")?;
            let latest = stackcore::winget::check_version(&src.package_id)?;
            let mut fresh = store::load();
            if let Some(slot) = fresh.winget_sources.iter_mut().find(|s| s.id == id) { slot.latest_version = latest.clone(); slot.status = "ok".into(); slot.reason = "已核对".into(); slot.held_version.clear(); slot.checked_at = stackcore::util::now_unix(); }
            store::save(&fresh)?;
            Ok(format!("{}：源上 {}", src.program, latest))
        }
        "choco" => {
            let src = db.chocolatey_sources.iter().find(|s| s.id == id).cloned().ok_or("找不到这个 Chocolatey 更新源")?;
            let latest = stackcore::chocolatey::check_version(&src.package_id)?;
            let mut fresh = store::load();
            if let Some(slot) = fresh.chocolatey_sources.iter_mut().find(|s| s.id == id) { slot.latest_version = latest.clone(); slot.status = "ok".into(); slot.reason = "已核对".into(); slot.checked_at = stackcore::util::now_unix(); }
            store::save(&fresh)?;
            Ok(format!("{}：源上 {}", src.program, latest))
        }
        "scoop" => {
            let src = db.scoop_sources.iter().find(|s| s.id == id).cloned().ok_or("找不到这个 Scoop 更新源")?;
            let (latest, _) = stackcore::scoop::check(&src.package_id)?;
            let mut fresh = store::load();
            if let Some(slot) = fresh.scoop_sources.iter_mut().find(|s| s.id == id) { slot.latest_version = latest.clone(); slot.status = "ok".into(); slot.reason = "已核对".into(); slot.checked_at = stackcore::util::now_unix(); }
            store::save(&fresh)?;
            Ok(format!("{}：源上 {}", src.program, latest))
        }
        _ => Err("未知更新源".into()),
    }
}

fn remove_one(kind: &str, id: &str) -> Result<String, String> {
    let mut db = store::load();
    let before = match kind {
        "github" => { let n = db.sources.len(); db.sources.retain(|s| s.id != id); n }
        "web" => { let n = db.web_sources.len(); db.web_sources.retain(|s| s.id != id); n }
        "winget" => { let n = db.winget_sources.len(); db.winget_sources.retain(|s| s.id != id); n }
        "choco" => { let n = db.chocolatey_sources.len(); db.chocolatey_sources.retain(|s| s.id != id); n }
        "scoop" => { let n = db.scoop_sources.len(); db.scoop_sources.retain(|s| s.id != id); n }
        _ => return Err("未知更新源".into()),
    };
    store::save(&db)?;
    Ok(format!("已移除更新源（{} → {} 条）", before, before.saturating_sub(1)))
}

fn add_github(repo: &str, program: &str) -> Result<String, String> {
    let Some(repo) = updates::normalize_repo_input(repo) else {
        return Err("请填写 owner/repo 或 GitHub 仓库链接（例如 https://github.com/owner/repo）".into());
    };
    let repo = repo.as_str();
    if store::is_self_text(repo) || store::is_self_text(program) { return Err(SELF_SOURCE_ERR.into()); }
    let mut db = store::load();
    let id = format!("src-{}", stackcore::util::slug(repo));
    if db.sources.iter().any(|s| s.id == id) { return Err("这个 GitHub 更新源已经存在".into()); }
    let programs = stackcore::inventory::list_programs().unwrap_or_default();
    let tail = repo.rsplit('/').next().unwrap_or(repo);
    let mut src = GithubSource {
        id, repo: repo.to_string(), program: if program.trim().is_empty() { tail.to_string() } else { program.trim().to_string() },
        local_version: String::new(), latest_version: String::new(), asset: String::new(), asset_url: String::new(), asset_sha256: String::new(),
        release_notes: String::new(), release_date: String::new(), prerelease: false, status: "pending".into(), confidence: "high".into(),
        reason: "手动添加".into(), checked_at: 0, download_ready: false,
    };
    if let Some(p) = programs.iter().find(|p| p.name.eq_ignore_ascii_case(&src.program)) { src.local_version = p.version.clone(); }
    let token = stackcore::features::stored_github_token();
    let checked = updates::check_source(&src, token.as_deref());
    db.sources.push(checked.clone());
    store::save(&db)?;
    Ok(format!("已添加并核对 GitHub 更新源：{}", checked.repo))
}

fn add_web_full(name: &str, url: &str, program: &str, version_regex: &str, download_regex: &str, version_source: &str, version_source_regex: &str, manual_version: &str, direct_url: &str) -> Result<String, String> {
    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) { return Err("链接必须以 http:// 或 https:// 开头".into()); }
    let auto_name = url.trim_start_matches("https://").trim_start_matches("http://").split('/').next().unwrap_or("网页更新源").to_string();
    let name = if name.trim().is_empty() { auto_name } else { name.trim().to_string() };
    if [name.as_str(), url, program, version_source, direct_url].iter().any(|s| store::is_self_text(s)) { return Err(SELF_SOURCE_ERR.into()); }
    let mut db = store::load();
    let id = format!("web-{}", stackcore::util::slug(&name));
    if db.web_sources.iter().any(|s| s.id == id) { return Err("这个网页更新源已经存在".into()); }
    let src = WebSource { id, name: name.clone(), url: url.to_string(), program: program.trim().to_string(), version_regex: version_regex.trim().to_string(), download_regex: download_regex.trim().to_string(), version_source_url: version_source.trim().to_string(), version_source_regex: version_source_regex.trim().to_string(), manual_version: manual_version.trim().to_string(), direct_download_url: direct_url.trim().to_string(), status: "未核对".into(), ..Default::default() };
    let checked = stackcore::web_updates::check_source(&src);
    db.web_sources.push(checked.clone());
    store::save(&db)?;
    Ok(format!("已添加并核对网页更新源：{}", checked.name))
}

fn add_winget(package_id: &str, program: &str) -> Result<String, String> {
    let id_in = package_id.trim(); if id_in.is_empty() { return Err("请填写 Winget 包 ID".into()); }
    if store::is_self_text(id_in) || store::is_self_text(program) { return Err(SELF_SOURCE_ERR.into()); }
    let id = format!("winget-{}", stackcore::util::slug(id_in));
    let mut db = store::load(); if db.winget_sources.iter().any(|s| s.id == id) { return Err("这个 Winget 更新源已经存在".into()); }
    let installed = stackcore::winget::list_installed().unwrap_or_default();
    let row = stackcore::winget::best_row(&installed, id_in);
    let local = row.as_ref().map(|r| r.version.clone()).unwrap_or_default();
    let program = if program.trim().is_empty() { row.as_ref().map(|r| r.name.clone()).unwrap_or_else(|| id_in.to_string()) } else { program.trim().to_string() };
    let latest = stackcore::winget::check_version(id_in).unwrap_or_default();
    let status = if latest.is_empty() { "error".to_string() } else { "ok".to_string() };
    db.winget_sources.push(WingetSource { id, package_id: id_in.to_string(), program, local_version: local, latest_version: latest, status, reason: "手动添加".into(), checked_at: stackcore::util::now_unix(), upgrade_mode: String::new(), held_version: String::new() });
    store::save(&db)?; Ok(format!("已添加并核对 Winget 更新源：{}", id_in))
}

fn add_choco(package_id: &str, program: &str) -> Result<String, String> {
    let id_in = package_id.trim(); if id_in.is_empty() { return Err("请填写 Chocolatey 包 ID".into()); }
    if store::is_self_text(id_in) || store::is_self_text(program) { return Err(SELF_SOURCE_ERR.into()); }
    let id = format!("choco-{}", stackcore::util::slug(id_in));
    let mut db = store::load(); if db.chocolatey_sources.iter().any(|s| s.id == id) { return Err("这个 Chocolatey 更新源已经存在".into()); }
    let installed = stackcore::chocolatey::list_installed().unwrap_or_default();
    let local = installed.iter().find(|(n, _)| n.eq_ignore_ascii_case(id_in)).map(|(_, v)| v.clone()).unwrap_or_default();
    let latest = stackcore::chocolatey::check_version(id_in).unwrap_or_default();
    let status = if latest.is_empty() { "error".to_string() } else { "ok".to_string() };
    db.chocolatey_sources.push(ChocolateySource { id, package_id: id_in.to_string(), program: if program.trim().is_empty() { id_in.to_string() } else { program.trim().to_string() }, local_version: local, latest_version: latest, status, reason: "手动添加".into(), checked_at: stackcore::util::now_unix() });
    store::save(&db)?; Ok(format!("已添加并核对 Chocolatey 更新源：{}", id_in))
}

fn add_scoop(app_name: &str, program: &str) -> Result<String, String> {
    let id_in = app_name.trim(); if id_in.is_empty() { return Err("请填写 Scoop 应用名".into()); }
    if store::is_self_text(id_in) || store::is_self_text(program) { return Err(SELF_SOURCE_ERR.into()); }
    let id = format!("scoop-{}", stackcore::util::slug(id_in));
    let mut db = store::load(); if db.scoop_sources.iter().any(|s| s.id == id) { return Err("这个 Scoop 更新源已经存在".into()); }
    let installed = stackcore::scoop::list_installed().unwrap_or_default();
    let local = installed.iter().find(|(n, _)| n.eq_ignore_ascii_case(id_in)).map(|(_, v)| v.clone()).unwrap_or_default();
    let (latest, bucket) = stackcore::scoop::check(id_in).unwrap_or_else(|_| (String::new(), String::new()));
    let status = if latest.is_empty() { "error".to_string() } else { "ok".to_string() };
    db.scoop_sources.push(ScoopSource { id, package_id: id_in.to_string(), bucket, program: if program.trim().is_empty() { id_in.to_string() } else { program.trim().to_string() }, local_version: local, latest_version: latest, status, reason: "手动添加".into(), checked_at: stackcore::util::now_unix() });
    store::save(&db)?; Ok(format!("已添加并核对 Scoop 更新源：{}", id_in))
}

fn auto_match_pkg(kind: &str) -> Result<String, String> {
    let mut db = store::load(); let mut added = 0usize;
    match kind {
        "winget" => { for r in stackcore::winget::list_installed().unwrap_or_default() { if r.id.trim().is_empty() { continue; } if store::is_self_text(&r.id) || store::is_self_text(&r.name) { continue; } let id = format!("winget-{}", stackcore::util::slug(&r.id)); if db.winget_sources.iter().any(|s| s.id == id) { continue; } db.winget_sources.push(WingetSource { id, package_id: r.id.clone(), program: r.name.clone(), local_version: r.version.clone(), latest_version: String::new(), status: "ok".into(), reason: "自动匹配".into(), checked_at: 0, upgrade_mode: String::new(), held_version: String::new() }); added += 1; } }
        "choco" => { for (name, ver) in stackcore::chocolatey::list_installed().unwrap_or_default() { if store::is_self_text(&name) { continue; } let id = format!("choco-{}", stackcore::util::slug(&name)); if db.chocolatey_sources.iter().any(|s| s.id == id) { continue; } db.chocolatey_sources.push(ChocolateySource { id, package_id: name.clone(), program: name.clone(), local_version: ver, latest_version: String::new(), status: "ok".into(), reason: "自动匹配".into(), checked_at: 0 }); added += 1; } }
        _ => { for (name, ver) in stackcore::scoop::list_installed().unwrap_or_default() { if store::is_self_text(&name) { continue; } let id = format!("scoop-{}", stackcore::util::slug(&name)); if db.scoop_sources.iter().any(|s| s.id == id) { continue; } db.scoop_sources.push(ScoopSource { id, package_id: name.clone(), bucket: String::new(), program: name.clone(), local_version: ver, latest_version: String::new(), status: "ok".into(), reason: "自动匹配".into(), checked_at: 0 }); added += 1; } }
    }
    store::save(&db)?; Ok(format!("已自动匹配并绑定 {} 个 {} 更新源", added, kind))
}

pub fn ui(app: &mut AppState, ui: &mut Ui<'_>) {
    page_header(ui, "更新源清单", "更新源",
        "统一管理 GitHub、Winget、Chocolatey、Scoop 和网页更新源。GitHub 源可直接粘贴仓库名或链接添加；同一程序多源有更新时取最高版本，并以更新日志里的稳定版约束灰度版本。",
        |ui| {
            if app.sources.tab == 0 && ui.button("批量编辑").outline().icon(IconName::Edit).clicked() {
                app.sources.batch_checked = app.db.sources.iter().map(|s| (s.id.clone(), false)).collect();
                app.sources.batch_set_pre = false;
                app.sources.batch_pre = false;
                app.sources.batch_set_program = false;
                app.sources.batch_program.clear();
                app.sources.batch_open = true;
                ui.open_dialog("gh_batch");
            }
            if ui.button("添加").primary().icon(IconName::Plus).clicked() {
                app.sources.add_open = true;
                app.sources.add_tab = app.sources.tab;
                app.sources.test_result = None;
                app.sources.test_target.clear();
                ui.open_dialog("source_add");
            }
            if app.sources.tab == 0 && ui.button("猜仓库").outline().icon(IconName::Link).disabled(app.sources.busy).clicked() {
                app.sources.busy = true;
                crate::spawn_job(ui, &app.tx, || {
                    let programs = stackcore::inventory::list_programs().unwrap_or_default();
                    let mut out: Vec<(String, String, String)> = Vec::new();
                    for p in &programs {
                        if store::is_self_text(&p.name) || store::is_self_text(&p.publisher) { continue; }
                        if let Some(repo) = updates::lookup_known(&p.name) {
                            if !store::is_self_text(&repo) { out.push((p.name.clone(), repo, "已知清单命中".into())); }
                        } else {
                            for (repo, why) in updates::guess_repo(p) {
                                if !store::is_self_text(&repo) { out.push((p.name.clone(), repo, why)); }
                            }
                        }
                    }
                    Msg::SourceGuesses(out)
                });
            }
            if ui.button("全部核对").outline().icon(IconName::Sync).disabled(app.sources.busy).loading(app.sources.busy).clicked() {
                app.sources.busy = true;
                crate::spawn_job(ui, &app.tx, || match super::inventory::check_all_sources() { Ok(text) => Msg::Done(Ok(text)), Err(e) => Msg::Done(Err(e)) });
            }
        });
    let n_gh = app.db.sources.iter().filter(|s| !s.is_self()).count(); let n_wg = app.db.winget_sources.iter().filter(|s| !s.is_self()).count(); let n_ch = app.db.chocolatey_sources.iter().filter(|s| !s.is_self()).count(); let n_sc = app.db.scoop_sources.iter().filter(|s| !s.is_self()).count(); let n_web = app.db.web_sources.iter().filter(|s| !s.is_self()).count();
    if app.loading && n_gh + n_wg + n_ch + n_sc + n_web == 0 {
        super::loading_skeleton(ui, "正在读取更新源…", 8);
        return;
    }
    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
        for (label, tab, count) in [("GitHub", 0u8, n_gh), ("Winget", 1, n_wg), ("Chocolatey", 2, n_ch), ("Scoop", 3, n_sc), ("网页", 4, n_web)] {
            if chip_tab(ui, label, count, app.sources.tab == tab) { app.sources.tab = tab; app.sources.add_open = false; app.sources.filter = 0; }
        }
    });
    let (mut c_all, mut c_stable, mut c_pre, mut c_attn, mut c_paused) = (0usize, 0usize, 0usize, 0usize, 0usize);
    {
        let mut count = |prerelease: bool, status: &str| {
            c_all += 1;
            if prerelease { c_pre += 1 } else { c_stable += 1 }
            if needs_attention(status) { c_attn += 1 }
            if status == "paused" { c_paused += 1 }
        };
        match app.sources.tab {
            0 => for s in app.db.sources.iter().filter(|s| !s.is_self()) { count(s.prerelease, &s.status); },
            1 => for s in app.db.winget_sources.iter().filter(|s| !s.is_self()) { count(false, &s.status); },
            2 => for s in app.db.chocolatey_sources.iter().filter(|s| !s.is_self()) { count(false, &s.status); },
            3 => for s in app.db.scoop_sources.iter().filter(|s| !s.is_self()) { count(false, &s.status); },
            _ => for s in app.db.web_sources.iter().filter(|s| !s.is_self()) { count(false, &s.status); },
        }
    }
    ui.container(Style::row().w_fill().flex_wrap().gap(8.0).items_center()).children(|ui| {
        ui.container(Style::row().w(420.0)).children(|ui| {
            let search = ui.text_input(&mut app.sources.query).w_fill().placeholder("搜索全部更新源（GitHub / Winget / Chocolatey / Scoop / 网页）").icon(IconName::Search).clearable().response();
            if app.focus_search {
                app.focus_search = false;
                ui.focus(&search);
            }
            if app.sources.query.is_empty() && !search.focused() {
                crate::search_kbd(ui);
            }
        });
        if app.sources.tab == 0 {
            for (label, f, count) in [("全部", 0u8, c_all), ("稳定版", 1, c_stable), ("预发布", 2, c_pre), ("需处理", 3, c_attn), ("已暂停", 4, c_paused)] {
                if chip_tab(ui, label, count, app.sources.filter == f) { app.sources.filter = f; }
            }
        }
        ui.spacer();
        if app.sources.busy { let _ = ui.spinner(); ui.text("正在核对更新源…").text_sm().muted(); }
    });
    if !app.sources.guesses.is_empty() {
        let guesses = app.sources.guesses.clone();
        let mut add_pick: Option<(String, String)> = None;
        let mut dismiss = false;
        card(ui, "猜仓库结果", &format!("{} 条候选 · 核对后自动登记", guesses.len()), |ui| {
            ui.row().w_fill().items_center().children(|ui| {
                let _ = ui.text("按程序名/发布者/安装信息推测可能的 GitHub 仓库；低置信度结果请先确认再添加。").text_size(12.0).muted();
                ui.spacer();
                if ui.button("收起").ghost().small().clicked() { dismiss = true; }
            });
            ui.scroll().w_fill().max_h(240.0).children(|ui| {
                ui.column().w_fill().gap(0.0).children(|ui| {
                    for (program, repo, why) in guesses.iter().take(80) {
                        if store::is_self_text(program) || store::is_self_text(repo) { continue; }
                        ui.row().w_fill().gap(8.0).items_center().px(8.0).py(6.0).children(|ui| {
                            let _ = ui.text(program).text_size(12.0).w_fill().truncate();
                            let _ = ui.text(repo).text_size(12.0).mono().w(220.0).truncate();
                            let _ = ui.text(why).text_size(11.0).muted().w(180.0).truncate();
                            if ui.button("添加并核对").small().outline().disabled(app.sources.busy).clicked() { add_pick = Some((program.clone(), repo.clone())); }
                        });
                    }
                });
            });
        });
        if dismiss { app.sources.guesses.clear(); }
        if let Some((program, repo)) = add_pick {
            app.sources.busy = true;
            crate::spawn_job(ui, &app.tx, move || match add_github(&repo, &program) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) });
        }
    }
    let q = app.sources.query.trim().to_lowercase();
    match app.sources.tab {
        0 => github_tab(app, ui, &q),
        1 => package_tab(app, ui, &q, "winget", 1),
        2 => package_tab(app, ui, &q, "choco", 2),
        3 => package_tab(app, ui, &q, "scoop", 3),
        _ => web_tab(app, ui, &q),
    }
    edit_dialog(app, ui);
    web_bind_dialog(app, ui);
    batch_dialog(app, ui);
    add_dialog(app, ui);
}

fn needs_attention(status: &str) -> bool {
    matches!(status, "error" | "confirm" | "prerelease_only") || status.contains("失败") || status.contains("错误")
}

fn source_filter_ok(filter: u8, prerelease: bool, status: &str) -> bool {
    match filter { 1 => !prerelease, 2 => prerelease, 3 => needs_attention(status), 4 => status == "paused", _ => true }
}

fn github_tab(app: &mut AppState, ui: &mut Ui<'_>, q: &str) {
    let sf = app.sources.filter;
    let all_rows: Vec<(String, String, String, String, String, String, bool, bool, u64, bool, String)> = app.db.sources.iter()
        .filter(|s| !s.is_self())
        .map(|s| {
            let avail = std::cmp::Ordering::Greater == updates::compare_version(&s.latest_version, &s.local_version) && !s.latest_version.is_empty() && !s.local_version.is_empty();
            (s.id.clone(), s.program.clone(), s.repo.clone(), s.local_version.clone(), s.latest_version.clone(), s.reason.clone(), s.status == "ok", avail, s.checked_at, s.prerelease, s.status.clone())
        }).collect();
    let rows: Vec<(String, String, String, String, String, String, bool, bool, u64, bool, String)> = all_rows.iter().filter(|r| {
        let (id, program, repo, _local, latest, _reason, _ok, _avail, _checked, prerelease, status) = r;
        let text_ok = q.is_empty() || program.to_lowercase().contains(q) || repo.to_lowercase().contains(q) || latest.to_lowercase().contains(q) || id.to_lowercase().contains(q);
        text_ok && source_filter_ok(sf, *prerelease, status)
    }).cloned().collect();
    let avail_n = all_rows.iter().filter(|r| r.7).count();
    let err_n = all_rows.iter().filter(|r| !r.6).count();
    let latest_checked = all_rows.iter().map(|r| r.8).max().unwrap_or(0);
    stats_row(ui, &[
        ("已绑定源", all_rows.len().to_string(), "由手动添加、猜仓库确认或安装时登记".into(), false),
        ("有新版本", avail_n.to_string(), "本地版本低于源上最新版".into(), true),
        ("需要处理", err_n.to_string(), "源不可达，或需要填写凭据".into(), false),
        ("最近核对", if latest_checked > 0 { format_time(latest_checked) } else { "—".into() }, "本机记录的最近核对时间".into(), false),
    ]);
    if rows.is_empty() {
        empty_state(ui, if all_rows.is_empty() { "还没有 GitHub 更新源" } else { "没有匹配的更新源" }, "点右上角「添加」填写 owner/repo，或调整搜索/筛选条件。");
        callout(ui, GITHUB_HELP, false, false);
        return;
    }
    let mut action: Option<(&'static str, String)> = None;
    ui.container(Style::grid_cols(2).w_fill().gap(12.0)).children(|ui| {
        for r in &rows {
            let (id, program, repo, local, latest, reason, ok, avail, checked, _pre, _st) = r;
            let local_text = if local.is_empty() { "—" } else { local.as_str() };
            let latest_text = if latest.is_empty() { "—" } else { latest.as_str() };
            let version_text = format!("{} → {}", local_text, latest_text);
            let subtitle = format!("本地 {} {}", program, if local.is_empty() { "—" } else { local });
            let (status_label, status_tone) = if *ok && *avail { ("正常", Tone::Ok) } else if *ok { ("已是最新", Tone::Ok) } else { ("源不可达", Tone::Danger) };
            let reason_text: String = if reason.is_empty() { if *ok { "已核对".into() } else { "尚未核对".into() } } else { reason.clone() };
            let meta = if *checked > 0 { format_time(*checked) } else { "未核对".into() };
            let repo_url = format!("https://github.com/{}", repo);
            let card = SourceCard {
                id: id.as_str(),
                icon: IconName::GitBranch,
                title: repo.as_str(),
                title_mono: true,
                title_href: Some(repo_url.as_str()),
                tags: &[],
                subtitle: &subtitle,
                status: (status_label, status_tone),
                version: &version_text,
                meta: Some(&meta),
                bottom: &reason_text,
            };
            source_card(ui, &card, |ui| {
                if ui.button("编辑").small().outline().disabled(app.sources.busy).clicked() { action = Some(("edit", id.clone())); }
                if ui.button("核对").small().outline().disabled(app.sources.busy).clicked() { action = Some(("check", id.clone())); }
                if ui.button("移除").small().ghost().icon(IconName::Trash).disabled(app.sources.busy).clicked() { action = Some(("remove", id.clone())); }
            }, |_| {});
        }
    });
    if let Some((kind, id)) = action {
        if kind == "edit" {
            open_edit(app, ui, "github", &id);
        } else {
            app.sources.busy = true;
            crate::spawn_job(ui, &app.tx, move || match kind {
                "check" => match check_one("github", &id) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) },
                _ => match remove_one("github", &id) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) },
            });
        }
    }
    callout(ui, GITHUB_HELP, false, false);
}

const GITHUB_HELP: &str = "GitHub 源怎么用：点右上角「猜仓库」只会扫描一次，结果直接弹出，确认后写入更新源；平时由后台按核对间隔检查，也可以手动「全部核对」。";

/// 连通性测试：GitHub 校验仓库格式并读取 releases；网页 URL 发 HEAD；包管理器源查一次最新版。
fn probe_source(kind: &str, target: &str) -> Result<String, String> {
    let target = target.trim();
    if target.is_empty() { return Err("请先填写要测试的仓库、链接或包 ID".into()); }
    match kind {
        "github" => {
            let Some(repo) = updates::normalize_repo_input(target) else { return Err("请填写 owner/repo 或 GitHub 仓库链接（例如 https://github.com/owner/repo）".into()); };
            let token = stackcore::features::stored_github_token();
            match updates::fetch_releases(&repo, token.as_deref()) {
                Ok(list) => Ok(format!("连通正常：GitHub 返回 {} 个发布", list.len())),
                Err(e) => Err(format!("仓库不可达：{e}")),
            }
        }
        "web" => {
            if !(target.starts_with("http://") || target.starts_with("https://")) { return Err("链接必须以 http:// 或 https:// 开头".into()); }
            let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(12))).http_status_as_error(false).build().into();
            let resp = agent.head(target).header("User-Agent", concat!("StackDeck/", env!("CARGO_PKG_VERSION"))).call().map_err(|e| format!("连接失败：{e}"))?;
            let code = resp.status().as_u16();
            if (200..400).contains(&code) { Ok(format!("连通正常：HTTP {code}")) } else { Err(format!("服务器返回 HTTP {code}")) }
        }
        "winget" | "choco" | "scoop" => {
            match kind {
                "winget" => { stackcore::winget::check_version(target)?; }
                "choco" => { stackcore::chocolatey::check_version(target)?; }
                _ => { stackcore::scoop::check(target)?; }
            }
            Ok(format!("连通正常：已查到 {} 的最新版本", target))
        }
        _ => Err("未知更新源类型".into()),
    }
}

fn add_dialog(app: &mut AppState, ui: &mut Ui<'_>) {
    if !app.sources.add_open { return; }
    let tab = app.sources.add_tab;
    let busy = app.sources.busy;
    let mut test = false;
    let mut submit = false;
    let mut cancel = false;
    {
        let SourcesState { new_repo, new_program, new_web_name, new_web_url, new_web_program, new_winget_id, new_winget_program, new_choco_id, new_choco_program, new_scoop_id, new_scoop_program, test_result, test_target, .. } = &mut app.sources;
        let _ = ui.dialog("source_add").title("手动添加更新源").children(|ui| {
            match tab {
                0 => {
                    ui.text("仓库（owner/repo 或 GitHub 链接）").text_sm().muted();
                    ui.text_input(new_repo).w_fill().placeholder("microsoft/PowerToys 或 https://github.com/microsoft/PowerToys").icon(IconName::GitBranch);
                    ui.text("对应的本机程序（可留空，按仓库名自动匹配）").text_sm().muted();
                    ui.text_input(new_program).w_fill().placeholder("例如 PowerToys");
                    callout(ui, "不填令牌时，GitHub 每小时只给 60 次请求。源多了建议在设置里加令牌。", false, false);
                }
                4 => {
                    ui.text("下载页 / 直链 URL").text_sm().muted();
                    ui.text_input(new_web_url).w_fill().placeholder("https://example.com/download").icon(IconName::Link);
                    ui.text("名称（可留空，自动识别）").text_sm().muted();
                    ui.text_input(new_web_name).w_fill().placeholder("名称，例如 某某输入法");
                    ui.text("对应的本机程序（可留空，自动匹配）").text_sm().muted();
                    ui.text_input(new_web_program).w_fill().placeholder("本机程序名");
                }
                _ => {
                    let (label, ph) = match tab { 1 => ("Winget 包 ID", "例如 Git.Git"), 2 => ("Chocolatey 包 ID", "例如 git"), _ => ("Scoop 应用名", "例如 git") };
                    ui.text(label).text_sm().muted();
                    let id_ref = match tab { 1 => &mut *new_winget_id, 2 => &mut *new_choco_id, _ => &mut *new_scoop_id };
                    ui.text_input(id_ref).w_fill().placeholder(ph);
                    ui.text("对应的本机程序（可留空，自动匹配）").text_sm().muted();
                    let prog_ref = match tab { 1 => &mut *new_winget_program, 2 => &mut *new_choco_program, _ => &mut *new_scoop_program };
                    ui.text_input(prog_ref).w_fill().placeholder("本机程序名");
                }
            }
            let target = match tab { 0 => new_repo.trim().to_string(), 4 => new_web_url.trim().to_string(), 1 => new_winget_id.trim().to_string(), 2 => new_choco_id.trim().to_string(), _ => new_scoop_id.trim().to_string() };
            if let Some((ok, msg)) = test_result.as_ref() {
                if !target.is_empty() && *test_target == target {
                    if *ok { ui.alert(msg).success().title("连通正常"); } else { ui.alert(msg).danger().title("连通失败"); }
                }
            }
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                if ui.button("先测试连通").outline().small().disabled(busy).clicked() { test = true; }
                ui.spacer();
                if ui.button("取消").outline().small().clicked() { cancel = true; }
                if ui.button("添加").primary().small().disabled(busy).clicked() { submit = true; }
            });
        });
    }
    if cancel || ui.dialog_dismissed("source_add") {
        ui.close_dialog("source_add");
        app.sources.add_open = false;
        app.sources.test_result = None;
        app.sources.test_target.clear();
        return;
    }
    let kind = match tab { 0 => "github", 4 => "web", 1 => "winget", 2 => "choco", _ => "scoop" };
    let target = match tab {
        0 => app.sources.new_repo.trim().to_string(),
        4 => app.sources.new_web_url.trim().to_string(),
        1 => app.sources.new_winget_id.trim().to_string(),
        2 => app.sources.new_choco_id.trim().to_string(),
        _ => app.sources.new_scoop_id.trim().to_string(),
    };
    if test {
        if target.is_empty() { app.notify("请先填写要测试的仓库、链接或包 ID", true); }
        else {
            app.sources.busy = true;
            app.sources.test_result = None;
            app.sources.test_target = target.clone();
            let k = kind.to_string();
            crate::spawn_job(ui, &app.tx, move || match probe_source(&k, &target) { Ok(t) => Msg::SourceTest(Ok(t)), Err(e) => Msg::SourceTest(Err(e)) });
        }
        return;
    }
    if !submit { return; }
    let program = match tab { 0 => app.sources.new_program.trim().to_string(), 4 => app.sources.new_web_program.trim().to_string(), 1 => app.sources.new_winget_program.trim().to_string(), 2 => app.sources.new_choco_program.trim().to_string(), _ => app.sources.new_scoop_program.trim().to_string() };
    if target.is_empty() { app.notify("请先填写要添加的仓库、链接或包 ID", true); return; }
    let (name, url) = (app.sources.new_web_name.trim().to_string(), app.sources.new_web_url.trim().to_string());
    ui.close_dialog("source_add");
    app.sources.add_open = false;
    app.sources.test_result = None;
    app.sources.test_target.clear();
    app.sources.busy = true;
    match tab {
        0 => crate::spawn_job(ui, &app.tx, move || match add_github(&target, &program) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) }),
        4 => crate::spawn_job(ui, &app.tx, move || match add_web_full(&name, &url, &program, "", "", "", "", "", "") { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) }),
        1 => crate::spawn_job(ui, &app.tx, move || match add_winget(&target, &program) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) }),
        2 => crate::spawn_job(ui, &app.tx, move || match add_choco(&target, &program) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) }),
        _ => crate::spawn_job(ui, &app.tx, move || match add_scoop(&target, &program) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) }),
    }
}


fn web_tab(app: &mut AppState, ui: &mut Ui<'_>, q: &str) {
    let sf = app.sources.filter;
    let mut url = std::mem::take(&mut app.sources.new_web_url);
    let mut name = std::mem::take(&mut app.sources.new_web_name);
    let mut program = std::mem::take(&mut app.sources.new_web_program);
    let mut vre = std::mem::take(&mut app.sources.new_web_version_regex);
    let mut dre = std::mem::take(&mut app.sources.new_web_download_regex);
    let mut vsrc = std::mem::take(&mut app.sources.new_web_version_source);
    let mut vsre = std::mem::take(&mut app.sources.new_web_version_source_regex);
    let mut mver = std::mem::take(&mut app.sources.new_web_manual_version);
    let mut durl = std::mem::take(&mut app.sources.new_web_direct_url);
    let mut adv = app.sources.web_advanced;
    let mut add = false; let mut check_all = false; let mut toggle_adv = false;
    panel(ui, "网页更新源", "适用于没有 GitHub 仓库的官网/下载页", |ui| {
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            ui.text_input(&mut url).w_fill().placeholder("粘贴下载直链或官网下载页 URL，自动识别版本和安装包").icon(IconName::Link);
            if ui.button("添加并识别").primary().small().icon(IconName::Plus).clicked() { add = true; }
            if ui.button("核对全部").outline().small().clicked() { check_all = true; }
        });
        ui.text("只需提供一个下载链接或官网下载页；版本号、安装包文件名和下载地址由程序自动分析。下载页不带版本号时，可在高级设置填写更新日志/Release Notes 作为「版本来源页」。").text_sm().muted().w_fill();
        if ui.button(if adv { "收起高级设置" } else { "高级设置（可选）" }).link().small().clicked() { toggle_adv = true; }
        if adv {
            ui.row().w_fill().gap(8.0).children(|ui| { ui.text_input(&mut name).w(200.0).placeholder("名称（自动识别，可空）"); ui.text_input(&mut program).w(220.0).placeholder("本机程序名（自动匹配，可空）"); });
            ui.row().w_fill().gap(8.0).children(|ui| { ui.text_input(&mut vre).w_fill().placeholder("版本正则（仅自动识别失败时）"); ui.text_input(&mut dre).w_fill().placeholder("下载链接正则（仅自动识别失败时）"); });
            ui.row().w_fill().gap(8.0).children(|ui| { ui.text_input(&mut vsrc).w_fill().placeholder("版本来源页（可选：更新日志 / Release Notes URL）"); ui.text_input(&mut vsre).w(300.0).placeholder("版本号正则（仅解析失败时，捕获组 1 为版本）"); });
            ui.row().w_fill().gap(8.0).children(|ui| { ui.text_input(&mut mver).w_fill().placeholder("固定版本号（不推荐，优先用版本来源页）"); ui.text_input(&mut durl).w_fill().placeholder("备用安装包直链（可选）"); });
            ui.text("高级项留空即可。下载页没有版本号时填「版本来源页」即可自动获取最新版本；下载链接仍从下载页/直链获取。").text_sm().muted().w_fill();
        }
        if toggle_adv { adv = !adv; }
    });
    app.sources.new_web_url = url; app.sources.new_web_name = name; app.sources.new_web_program = program;
    app.sources.new_web_version_regex = vre; app.sources.new_web_download_regex = dre; app.sources.new_web_version_source = vsrc;
    app.sources.new_web_version_source_regex = vsre; app.sources.new_web_manual_version = mver; app.sources.new_web_direct_url = durl;
    app.sources.web_advanced = adv;
    if add {
        let (n, u, p, vr, dr, vs, vrs, mv, du) = (app.sources.new_web_name.clone(), app.sources.new_web_url.clone(), app.sources.new_web_program.clone(), app.sources.new_web_version_regex.clone(), app.sources.new_web_download_regex.clone(), app.sources.new_web_version_source.clone(), app.sources.new_web_version_source_regex.clone(), app.sources.new_web_manual_version.clone(), app.sources.new_web_direct_url.clone());
        app.sources.busy = true;
        crate::spawn_job(ui, &app.tx, move || match add_web_full(&n, &u, &p, &vr, &dr, &vs, &vrs, &mv, &du) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) });
    }
    if check_all { app.sources.busy = true; crate::spawn_job(ui, &app.tx, || match super::inventory::check_all_sources() { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) }); }
    let rows: Vec<(String, String, String, String, String, String, String, String)> = app.db.web_sources.iter()
        .filter(|s| !s.is_self() && (q.is_empty() || s.name.to_lowercase().contains(q) || s.program.to_lowercase().contains(q) || s.url.to_lowercase().contains(q)) && source_filter_ok(sf, false, &s.status))
        .map(|s| {
            let bound = if let Some(p) = app.programs.iter().find(|p| !s.bound_program_id.is_empty() && p.id == s.bound_program_id) {
                format!("已绑定：{} · {}", p.name, if p.version.is_empty() { "—".to_string() } else { p.version.clone() })
            } else if !s.program.is_empty() {
                format!("已绑定：{} · {}", s.program, if s.local_version.is_empty() { "—".to_string() } else { s.local_version.clone() })
            } else if !s.bound_program_id.is_empty() {
                format!("已绑定：程序 ID {}", s.bound_program_id)
            } else {
                "未绑定程序".to_string()
            };
            (s.id.clone(), if s.name.is_empty() { s.url.clone() } else { s.name.clone() }, s.url.clone(), s.local_version.clone(), s.latest_version.clone(), if s.reason.is_empty() { s.status.clone() } else { s.reason.clone() }, s.status.clone(), bound)
        }).collect();
    panel(ui, "网页更新源列表", &format!("共 {} 个", rows.len()), |ui| {
        if rows.is_empty() { empty_state(ui, "还没有网页更新源", "粘贴官网下载页或直链后点「添加并识别」。"); return; }
        ui.scroll().w_fill().max_h(460.0).children(|ui| {
            ui.container(Style::grid_cols(2).w_fill().gap(12.0)).children(|ui| {
                for (id, name, url, local, latest, reason, status, bound) in &rows {
                    let mut check = false; let mut remove = false; let mut open_page = false; let mut bind = false; let mut dl_track = false; let mut edit = false; let mut toggle_more = false;
                    let failed = status == "error" || needs_attention(status);
                    let has_update = !failed && updates::is_newer(local, latest);
                    let (status_label, status_tone) = if failed { ("核对失败", Tone::Danger) } else if has_update { ("有更新", Tone::Ok) } else { ("已是最新", Tone::Neutral) };
                    let local_text = if local.is_empty() { "—" } else { local.as_str() };
                    let latest_text = if latest.is_empty() { "—" } else { latest.as_str() };
                    let version_text = format!("{} → {}", local_text, latest_text);
                    let open_more = app.sources.web_more.as_deref() == Some(id.as_str());
                    let bottom = if reason.is_empty() { bound.clone() } else { format!("{} · {}", bound, reason) };
                    let tags = [("网页", Tone::Neutral)];
                    let card = SourceCard {
                        id: id.as_str(),
                        icon: IconName::Globe,
                        title: name.as_str(),
                        title_mono: false,
                        title_href: None,
                        tags: &tags,
                        subtitle: url.as_str(),
                        status: (status_label, status_tone),
                        version: &version_text,
                        meta: None,
                        bottom: &bottom,
                    };
                    source_card(ui, &card, |ui| {
                        if ui.button("核对").small().outline().disabled(app.sources.busy).clicked() { check = true; }
                        if ui.button("下载并追踪安装").small().primary().disabled(app.sources.busy).clicked() { dl_track = true; }
                        if ui.button(if open_more { "收起" } else { "更多" }).small().ghost().clicked() { toggle_more = true; }
                    }, |ui| {
                        if open_more {
                            let t = ui.theme();
                            ui.container(Style::row().w_fill().h(1.0).bg(super::row_line(&t)));
                            ui.row().w_fill().flex_wrap().gap(6.0).items_center().children(|ui| {
                                if ui.button("打开页面").small().outline().clicked() { open_page = true; }
                                if ui.button("绑定程序").small().outline().clicked() { bind = true; }
                                if ui.button("编辑").small().outline().disabled(app.sources.busy).clicked() { edit = true; }
                                if ui.button("移除").small().ghost().icon(IconName::Trash).disabled(app.sources.busy).clicked() { remove = true; }
                            });
                        }
                    });
                    if toggle_more { app.sources.web_more = if open_more { None } else { Some(id.clone()) }; }
                    if open_page { stackcore::util::open_url(url); }
                    if bind {
                        app.sources.bind_web_id = id.clone();
                        app.sources.bind_query.clear();
                        ui.open_dialog("web_bind");
                    }
                    if edit { open_edit(app, ui, "web", id); }
                    if dl_track {
                        let src = app.db.web_sources.iter().find(|s| &s.id == id).cloned();
                        if let Some(src) = src {
                            app.sources.busy = true; let id2 = id.clone();
                            crate::spawn_job(ui, &app.tx, move || {
                                if let Err(e) = stackcore::web_updates::download(&src) { return Msg::Done(Err(format!("下载失败：{e}"))); }
                                match stackcore::web_updates::install_downloaded(&id2) { Ok(v) => Msg::Done(Ok(v.get("message").and_then(|m| m.as_str()).unwrap_or("已下载并开始追踪安装").to_string())), Err(e) => Msg::Done(Err(format!("安装失败：{e}"))) }
                            });
                        }
                    }
                    if check { app.sources.busy = true; let id2 = id.clone(); crate::spawn_job(ui, &app.tx, move || match check_one("web", &id2) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) }); }
                    if remove { app.sources.busy = true; let id2 = id.clone(); crate::spawn_job(ui, &app.tx, move || match remove_one("web", &id2) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) }); }
                }
            });
        });
    });
}

fn package_tab(app: &mut AppState, ui: &mut Ui<'_>, q: &str, kind: &'static str, tab: u8) {
    let sf = app.sources.filter;
    let (title, label, hint) = match kind {
        "winget" => ("Winget 更新源", "Winget", "通过系统 winget 查询最新版；同一软件多个来源有更新时只保留最高版本"),
        "choco" => ("Chocolatey 更新源", "Chocolatey", "通过 Chocolatey 社区源查询最新稳定版；同一软件多个来源有更新时只保留最高版本"),
        _ => ("Scoop 更新源", "Scoop", "读取 Scoop 官方 Main / Extras 桶的 manifest 查询最新版；同一软件多个来源有更新时只保留最高版本"),
    };
    let mut id_val = match kind { "winget" => std::mem::take(&mut app.sources.new_winget_id), "choco" => std::mem::take(&mut app.sources.new_choco_id), _ => std::mem::take(&mut app.sources.new_scoop_id) };
    let mut prog_val = match kind { "winget" => std::mem::take(&mut app.sources.new_winget_program), "choco" => std::mem::take(&mut app.sources.new_choco_program), _ => std::mem::take(&mut app.sources.new_scoop_program) };
    let mut add = false; let mut check_all = false; let mut automatch = false;
    panel(ui, title, hint, |ui| {
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            let ph = match kind { "winget" => "Winget 包 ID，例如 Git.Git", "choco" => "Chocolatey 包 ID，例如 git", _ => "Scoop 应用名，例如 git" };
            ui.text_input(&mut id_val).w_fill().placeholder(ph);
            ui.text_input(&mut prog_val).w(220.0).placeholder("本机程序名（可空，自动匹配）");
            if ui.button("添加并核对").primary().small().icon(IconName::Plus).clicked() { add = true; }
            if ui.button("核对全部").outline().small().clicked() { check_all = true; }
            if ui.button("自动匹配已安装程序").outline().small().clicked() { automatch = true; }
        });
        let help = match kind {
            "winget" => "不知道 Winget 包 ID？点「自动匹配已安装程序」读取 winget list 里识别到的已安装程序并自动绑定；也可以手动填写包 ID（winget search 软件名的 ID 列）。核对时只查询版本，不会自动安装未确认的更新。",
            "choco" => "包 ID 可在 Chocolatey 社区包页面找到，例如 git、7zip、googlechrome；也可以点「自动匹配已安装程序」。查询走社区源 OData 接口，不依赖本机是否安装 Chocolatey；升级需要本机有 choco。",
            _ => "不知道 Scoop 应用名？点「自动匹配已安装程序」，有 scoop 时读取本地已安装应用，没有时按已安装程序名查询 Main / Extras 桶 manifest 自动绑定；也可以手动填写应用名（例如 git、7zip、vscode）。",
        };
        ui.text(help).text_sm().muted().w_fill();
    });
    match kind { "winget" => { app.sources.new_winget_id = id_val.clone(); app.sources.new_winget_program = prog_val.clone(); }, "choco" => { app.sources.new_choco_id = id_val.clone(); app.sources.new_choco_program = prog_val.clone(); }, _ => { app.sources.new_scoop_id = id_val.clone(); app.sources.new_scoop_program = prog_val.clone(); } }
    if add {
        app.sources.busy = true;
        let (k, id2, p2) = (kind.to_string(), id_val.trim().to_string(), prog_val.trim().to_string());
        crate::spawn_job(ui, &app.tx, move || {
            let r = match k.as_str() { "winget" => add_winget(&id2, &p2), "choco" => add_choco(&id2, &p2), _ => add_scoop(&id2, &p2) };
            match r { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) }
        });
    }
    if check_all { app.sources.busy = true; crate::spawn_job(ui, &app.tx, || match super::inventory::check_all_sources() { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) }); }
    if automatch {
        app.sources.busy = true; let k = kind.to_string();
        crate::spawn_job(ui, &app.tx, move || match auto_match_pkg(&k) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) });
    }
    let rows: Vec<(String, String, String, String, String, String, String)> = match kind {
        "winget" => app.db.winget_sources.iter().filter(|s| !s.is_self() && (q.is_empty() || s.program.to_lowercase().contains(q) || s.package_id.to_lowercase().contains(q)) && source_filter_ok(sf, false, &s.status))
            .map(|s| (s.id.clone(), if s.program.is_empty() { s.package_id.clone() } else { s.program.clone() }, s.package_id.clone(), s.local_version.clone(), s.latest_version.clone(), if s.reason.is_empty() { if s.status == "ok" { "已核对".to_string() } else { "尚未核对".to_string() } } else { s.reason.clone() }, s.status.clone())).collect(),
        "choco" => app.db.chocolatey_sources.iter().filter(|s| !s.is_self() && (q.is_empty() || s.program.to_lowercase().contains(q) || s.package_id.to_lowercase().contains(q)) && source_filter_ok(sf, false, &s.status))
            .map(|s| (s.id.clone(), if s.program.is_empty() { s.package_id.clone() } else { s.program.clone() }, s.package_id.clone(), s.local_version.clone(), s.latest_version.clone(), if s.reason.is_empty() { if s.status == "ok" { "已核对".to_string() } else { "尚未核对".to_string() } } else { s.reason.clone() }, s.status.clone())).collect(),
        _ => app.db.scoop_sources.iter().filter(|s| !s.is_self() && (q.is_empty() || s.program.to_lowercase().contains(q) || s.package_id.to_lowercase().contains(q)) && source_filter_ok(sf, false, &s.status))
            .map(|s| (s.id.clone(), if s.program.is_empty() { s.package_id.clone() } else { s.program.clone() }, s.package_id.clone(), s.local_version.clone(), s.latest_version.clone(), if s.reason.is_empty() { if s.status == "ok" { "已核对".to_string() } else { "尚未核对".to_string() } } else { s.reason.clone() }, s.status.clone())).collect(),
    };
    if rows.is_empty() { empty_state(ui, &format!("还没有 {} 更新源", label), "在上方填写包名后点「添加并核对」，或点「自动匹配已安装程序」。"); return; }
    panel(ui, &format!("{} 列表", title), &format!("共 {} 个", rows.len()), |ui| {
        ui.scroll().w_fill().max_h(420.0).children(|ui| {
            ui.container(Style::grid_cols(2).w_fill().gap(12.0)).children(|ui| {
                for r in &rows {
                    let (id, title, package_id, local, latest, reason, status) = r;
                    let tone = match kind { "winget" => Tone::Winget, "choco" => Tone::Msi, _ => Tone::Store };
                    let up_label = "升级".to_string();
                    let local_text = if local.is_empty() { "—" } else { local.as_str() };
                    let latest_text = if latest.is_empty() { "—" } else { latest.as_str() };
                    let version_text = format!("{} → {}", local_text, latest_text);
                    let (status_label, status_tone) = if status == "ok" { ("已核对", Tone::Ok) } else if needs_attention(status) { ("需要处理", Tone::Danger) } else { ("需要处理", Tone::Neutral) };
                    let tags = [(label, tone)];
                    let mut edit = false; let mut check = false; let mut upgrade = false; let mut remove = false;
                    let card = SourceCard {
                        id: id.as_str(),
                        icon: IconName::Package,
                        title: title.as_str(),
                        title_mono: false,
                        title_href: None,
                        tags: &tags,
                        subtitle: package_id.as_str(),
                        status: (status_label, status_tone),
                        version: &version_text,
                        meta: None,
                        bottom: reason.as_str(),
                    };
                    source_card(ui, &card, |ui| {
                        if ui.button("编辑").small().outline().disabled(app.sources.busy).clicked() { edit = true; }
                        if ui.button("核对").small().outline().disabled(app.sources.busy).clicked() { check = true; }
                        if ui.button(&up_label).small().primary().disabled(app.sources.busy).clicked() { upgrade = true; }
                        if ui.button("移除").small().ghost().icon(IconName::Trash).disabled(app.sources.busy).clicked() { remove = true; }
                    }, |_| {});
                    if edit { open_edit(app, ui, kind, id); }
                    if check { app.sources.busy = true; let id2 = id.clone(); let k = kind.to_string(); crate::spawn_job(ui, &app.tx, move || match check_one(&k, &id2) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) }); }
                    if remove { app.sources.busy = true; let id2 = id.clone(); let k = kind.to_string(); crate::spawn_job(ui, &app.tx, move || match remove_one(&k, &id2) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) }); }
                    if upgrade { app.sources.busy = true; let pid = package_id.clone(); let inv_id = id.clone(); let k = kind.to_string(); crate::spawn_job(ui, &app.tx, move || { let kind_name = match k.as_str() { "winget" => "Winget", "choco" => "Chocolatey", _ => "Scoop" }; match super::inventory::upgrade_row(kind_name, &inv_id, &pid) { Ok(t) => Msg::Done(Ok(format!("升级完成：{t}"))), Err(e) => Msg::Done(Err(format!("升级失败：{e}"))) } }); }
                }
            });
        });
    });
    let _ = tab;
}

struct SourceCard<'a> {
    id: &'a str,
    icon: IconName,
    title: &'a str,
    title_mono: bool,
    /// 标题可点击时打开的链接。
    title_href: Option<&'a str>,
    tags: &'a [(&'a str, Tone)],
    subtitle: &'a str,
    status: (&'a str, Tone),
    version: &'a str,
    meta: Option<&'a str>,
    bottom: &'a str,
}

/// 更新源清单的共用卡片：GitHub、Winget/Chocolatey/Scoop、网页三种来源都走这一套外观。
fn source_card(
    ui: &mut Ui<'_>,
    c: &SourceCard<'_>,
    actions: impl FnOnce(&mut Ui<'_>),
    expanded: impl FnOnce(&mut Ui<'_>),
) {
    let t = ui.theme();
    let style = Style::column().w_fill().gap(9.0).px(14.0).py(13.0).bg(t.surface).border(1.0, t.border).rounded(11.0)
        .shadow(6.0, 1.0, cpui::Color::hex(0x0D1E18).alpha(if t.is_dark() { 0.3 } else { 0.05 }));
    ui.key(c.id, |ui| {
        ui.container(style).children(|ui| {
            ui.row().w_fill().gap(10.0).items_center().children(|ui| {
                ui.container(Style::row().w(34.0).h(34.0).center().rounded(9.0).bg(super::surface3(&t)).border(1.0, super::row_line(&t))).children(|ui| { let _ = ui.icon(c.icon).size(19.0); });
                ui.column().w_fill().gap(1.0).children(|ui| {
                    ui.row().gap(6.0).items_center().children(|ui| {
                        if let Some(href) = c.title_href {
                            // 标题做成链接：悬停变色并显示手型，点击直接打开仓库。
                            let hover_bg = if t.is_dark() { cpui::Color::hex(0x233A31) } else { cpui::Color::hex(0xE4F3ED) };
                            let link_ink = super::signal_ink(&t);
                            let (_, resp) = ui.container(Style::row().px(4.0).py(1.0).mx(-4.0).rounded(4.0))
                                .hover(move |s| s.bg(hover_bg))
                                .children_with_response(|ui| {
                                    if c.title_mono {
                                        let _ = ui.text(c.title).font_semibold().text_size(12.0).mono().truncate().text_color(link_ink);
                                    } else {
                                        let _ = ui.text(c.title).font_semibold().text_size(12.0).truncate().text_color(link_ink);
                                    }
                                    let _ = ui.icon(IconName::ExternalLink).size(11.0).text_color(t.muted_foreground);
                                });
                            if resp.hovered() { ui.set_cursor(cpui::CursorIcon::Pointer); }
                            if resp.clicked() { stackcore::util::open_url(href); }
                        } else if c.title_mono {
                            ui.text(c.title).font_semibold().text_size(12.0).mono().truncate();
                        } else {
                            ui.text(c.title).font_semibold().text_size(12.0).truncate();
                        }
                        for (label, tone) in c.tags { tag(ui, *label, *tone); }
                    });
                    ui.text(c.subtitle).text_sm().muted().truncate();
                });
                let (label, tone) = c.status;
                tag(ui, label, tone);
            });
            ui.container(Style::row().w_fill().h(1.0).bg(super::row_line(&t)));
            // 操作行固定单行：只放版本号和操作按钮，版本过长时收缩并省略，按钮永不换行。
            ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                let _ = ui.text(c.version).mono().text_size(12.0).text_color(super::ink2(&t)).truncate().layout_priority(-1.0);
                ui.spacer();
                actions(ui);
            });
            expanded(ui);
            // 底部说明固定一行：左边是说明/原因，右边是核对时间等 meta，避免撑高卡片。
            ui.container(Style::row().w_fill().h(18.0).items_center().gap(8.0)).children(|ui| {
                let _ = ui.text(super::wrap_long(c.bottom)).text_size(12.0).muted().w_fill().truncate();
                if let Some(meta) = c.meta { let _ = ui.text(meta).text_size(12.0).muted().truncate(); }
            });
        });
    });
}

#[derive(Default, Clone)]
struct EditFields {
    program: String,
    repo: String,
    asset: String,
    prerelease: bool,
    package_id: String,
    web_name: String,
    web_url: String,
    web_version_regex: String,
    web_download_regex: String,
    web_version_source: String,
    web_version_source_regex: String,
    web_manual_version: String,
    web_direct_url: String,
}

fn open_edit(app: &mut AppState, ui: &mut Ui<'_>, kind: &str, id: &str) {
    let s = &mut app.sources;
    s.edit_kind = kind.to_string();
    s.edit_id = id.to_string();
    s.edit_program.clear();
    s.edit_repo.clear();
    s.edit_asset.clear();
    s.edit_prerelease = false;
    s.edit_package_id.clear();
    s.edit_web_name.clear();
    s.edit_web_url.clear();
    s.edit_web_version_regex.clear();
    s.edit_web_download_regex.clear();
    s.edit_web_version_source.clear();
    s.edit_web_version_source_regex.clear();
    s.edit_web_manual_version.clear();
    s.edit_web_direct_url.clear();
    match kind {
        "github" => {
            if let Some(src) = app.db.sources.iter().find(|x| x.id == id) {
                s.edit_program = src.program.clone();
                s.edit_repo = src.repo.clone();
                s.edit_asset = src.asset.clone();
                s.edit_prerelease = src.prerelease;
            }
        }
        "winget" => {
            if let Some(src) = app.db.winget_sources.iter().find(|x| x.id == id) {
                s.edit_program = src.program.clone();
                s.edit_package_id = src.package_id.clone();
            }
        }
        "choco" => {
            if let Some(src) = app.db.chocolatey_sources.iter().find(|x| x.id == id) {
                s.edit_program = src.program.clone();
                s.edit_package_id = src.package_id.clone();
            }
        }
        "scoop" => {
            if let Some(src) = app.db.scoop_sources.iter().find(|x| x.id == id) {
                s.edit_program = src.program.clone();
                s.edit_package_id = src.package_id.clone();
            }
        }
        _ => {
            if let Some(src) = app.db.web_sources.iter().find(|x| x.id == id) {
                s.edit_program = src.program.clone();
                s.edit_web_name = src.name.clone();
                s.edit_web_url = src.url.clone();
                s.edit_web_version_regex = src.version_regex.clone();
                s.edit_web_download_regex = src.download_regex.clone();
                s.edit_web_version_source = src.version_source_url.clone();
                s.edit_web_version_source_regex = src.version_source_regex.clone();
                s.edit_web_manual_version = src.manual_version.clone();
                s.edit_web_direct_url = src.direct_download_url.clone();
            }
        }
    }
    ui.open_dialog("source_edit");
}

fn save_edit(kind: &str, id: &str, f: EditFields) -> Result<String, String> {
    let mut db = store::load();
    let program = f.program.trim().to_string();
    let saved = match kind {
        "github" => {
            let src = db.sources.iter_mut().find(|s| s.id == id).ok_or("找不到这个 GitHub 更新源")?;
            src.program = program;
            let repo = updates::normalize_repo_input(&f.repo).ok_or_else(|| "请填写 owner/repo 或 GitHub 仓库链接（例如 https://github.com/owner/repo）".to_string())?;
            src.repo = repo.clone();
            src.asset = f.asset.trim().to_string();
            src.prerelease = f.prerelease;
            if src.is_self() { return Err(SELF_SOURCE_ERR.into()); }
            repo
        }
        "winget" => {
            let src = db.winget_sources.iter_mut().find(|s| s.id == id).ok_or("找不到这个 Winget 更新源")?;
            src.program = program;
            src.package_id = f.package_id.trim().to_string();
            if src.is_self() { return Err(SELF_SOURCE_ERR.into()); }
            src.package_id.clone()
        }
        "choco" => {
            let src = db.chocolatey_sources.iter_mut().find(|s| s.id == id).ok_or("找不到这个 Chocolatey 更新源")?;
            src.program = program;
            src.package_id = f.package_id.trim().to_string();
            if src.is_self() { return Err(SELF_SOURCE_ERR.into()); }
            src.package_id.clone()
        }
        "scoop" => {
            let src = db.scoop_sources.iter_mut().find(|s| s.id == id).ok_or("找不到这个 Scoop 更新源")?;
            src.program = program;
            src.package_id = f.package_id.trim().to_string();
            if src.is_self() { return Err(SELF_SOURCE_ERR.into()); }
            src.package_id.clone()
        }
        "web" => {
            let src = db.web_sources.iter_mut().find(|s| s.id == id).ok_or("找不到这个网页更新源")?;
            src.name = f.web_name.trim().to_string();
            src.program = program;
            src.url = f.web_url.trim().to_string();
            src.version_regex = f.web_version_regex.trim().to_string();
            src.download_regex = f.web_download_regex.trim().to_string();
            src.version_source_url = f.web_version_source.trim().to_string();
            src.version_source_regex = f.web_version_source_regex.trim().to_string();
            src.manual_version = f.web_manual_version.trim().to_string();
            src.direct_download_url = f.web_direct_url.trim().to_string();
            if src.is_self() { return Err(SELF_SOURCE_ERR.into()); }
            src.name.clone()
        }
        _ => return Err("未知更新源".into()),
    };
    store::save(&db)?;
    Ok(format!("已保存更新源：{}", if saved.is_empty() { id.to_string() } else { saved }))
}

fn bind_web_source(web_id: &str, program_id: &str, program_name: &str, version: &str) -> Result<String, String> {
    let mut db = store::load();
    let src = db.web_sources.iter_mut().find(|s| s.id == web_id).ok_or("找不到这个网页更新源")?;
    src.bound_program_id = program_id.to_string();
    src.program = program_name.to_string();
    src.local_version = version.to_string();
    store::save(&db)?;
    Ok(format!("已绑定程序：{}", program_name))
}

fn batch_apply_github(ids: &[String], set_pre: bool, pre: bool, set_program: bool, program: &str, check: bool) -> Result<String, String> {
    let mut db = store::load();
    let token = stackcore::features::stored_github_token();
    let want_program = program.trim();
    if set_program && !want_program.is_empty() && store::is_self_text(want_program) { return Err(SELF_SOURCE_ERR.into()); }
    let mut changed = 0usize;
    for slot in db.sources.iter_mut() {
        if !ids.iter().any(|id| id == &slot.id) { continue; }
        if slot.is_self() { continue; }
        if set_program && !want_program.is_empty() { slot.program = want_program.to_string(); }
        if check {
            let checked = updates::check_source(slot, token.as_deref());
            *slot = checked;
        }
        if set_pre { slot.prerelease = pre; }
        changed += 1;
    }
    store::save(&db)?;
    Ok(format!("已{} {} 个 GitHub 更新源", if check { "保存并核对" } else { "保存" }, changed))
}

fn batch_remove_github(ids: &[String]) -> Result<String, String> {
    let mut db = store::load();
    let before = db.sources.len();
    db.sources.retain(|s| !ids.iter().any(|id| id == &s.id));
    store::save(&db)?;
    Ok(format!("已移除 {} 个 GitHub 更新源", before.saturating_sub(db.sources.len())))
}

fn edit_dialog(app: &mut AppState, ui: &mut Ui<'_>) {
    if app.sources.edit_kind.is_empty() { return; }
    let kind = app.sources.edit_kind.clone();
    let id = app.sources.edit_id.clone();
    let title = match kind.as_str() {
        "github" => "编辑 GitHub 更新源",
        "winget" => "编辑 Winget 更新源",
        "choco" => "编辑 Chocolatey 更新源",
        "scoop" => "编辑 Scoop 更新源",
        _ => "编辑网页更新源",
    };
    let mut action: u8 = 0;
    {
        let SourcesState { edit_program, edit_repo, edit_asset, edit_prerelease, edit_package_id, edit_web_name, edit_web_url, edit_web_version_regex, edit_web_download_regex, edit_web_version_source, edit_web_version_source_regex, edit_web_manual_version, edit_web_direct_url, .. } = &mut app.sources;
        let _ = ui.dialog("source_edit").title(title).children(|ui| {
            ui.text("保存后点「核对」刷新版本与下载信息。").text_size(12.0).muted().w_fill();
            match kind.as_str() {
                "github" => {
                    ui.text("仓库（owner/repo 或 GitHub 链接）").text_sm().muted();
                    ui.text_input(edit_repo).w_fill().placeholder("microsoft/PowerToys 或 https://github.com/microsoft/PowerToys").icon(IconName::GitBranch);
                    ui.text("对应本机程序名").text_sm().muted();
                    ui.text_input(edit_program).w_fill().placeholder("对应本机程序名");
                    ui.text("发布资产筛选（留空自动选择）").text_sm().muted();
                    ui.text_input(edit_asset).w_fill().placeholder("例如 PowerToysUserSetup-x64.exe");
                    let _ = ui.switch(edit_prerelease, "允许预发布版本");
                }
                "winget" | "choco" | "scoop" => {
                    ui.text("对应本机程序名").text_sm().muted();
                    ui.text_input(edit_program).w_fill().placeholder("对应本机程序名（可空，自动匹配）");
                    ui.text("包 ID").text_sm().muted();
                    let ph = match kind.as_str() {
                        "winget" => "Winget 包 ID，例如 Git.Git",
                        "choco" => "Chocolatey 包 ID，例如 git",
                        _ => "Scoop 应用名，例如 git",
                    };
                    ui.text_input(edit_package_id).w_fill().placeholder(ph);
                }
                _ => {
                    ui.text("名称").text_sm().muted();
                    ui.text_input(edit_web_name).w_fill().placeholder("名称，例如 某某输入法");
                    ui.text("对应本机程序名").text_sm().muted();
                    ui.text_input(edit_program).w_fill().placeholder("本机程序名（可空，自动匹配）");
                    ui.text("下载页 / 直链 URL").text_sm().muted();
                    ui.text_input(edit_web_url).w_fill().placeholder("https://example.com/download").icon(IconName::Link);
                    ui.text("版本正则").text_sm().muted();
                    ui.text_input(edit_web_version_regex).w_fill().placeholder("版本正则（仅自动识别失败时）");
                    ui.text("下载链接正则").text_sm().muted();
                    ui.text_input(edit_web_download_regex).w_fill().placeholder("下载链接正则（仅自动识别失败时）");
                    ui.text("版本来源页").text_sm().muted();
                    ui.text_input(edit_web_version_source).w_fill().placeholder("版本来源页（更新日志 / Release Notes URL）");
                    ui.text("版本来源页正则").text_sm().muted();
                    ui.text_input(edit_web_version_source_regex).w_fill().placeholder("版本号正则（捕获组 1 为版本）");
                    ui.text("固定版本号").text_sm().muted();
                    ui.text_input(edit_web_manual_version).w_fill().placeholder("固定版本号（不推荐，优先用版本来源页）");
                    ui.text("备用安装包直链").text_sm().muted();
                    ui.text_input(edit_web_direct_url).w_fill().placeholder("备用安装包直链（可空）");
                }
            }
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.spacer();
                if ui.button("取消").outline().small().clicked() { action = 2; }
                if ui.button("保存").primary().small().clicked() { action = 1; }
            });
            action
        });
    }
    if ui.dialog_dismissed("source_edit") {
        app.sources.edit_kind.clear();
        app.sources.edit_id.clear();
        return;
    }
    if action == 2 {
        ui.close_dialog("source_edit");
        app.sources.edit_kind.clear();
        app.sources.edit_id.clear();
        return;
    }
    if action != 1 { return; }
    let err: Option<String> = match kind.as_str() {
        "github" if updates::normalize_repo_input(app.sources.edit_repo.trim()).is_none() => Some("请填写 owner/repo 或 GitHub 仓库链接（例如 https://github.com/owner/repo）".into()),
        "winget" | "choco" | "scoop" if app.sources.edit_package_id.trim().is_empty() => Some("请填写包 ID".into()),
        "web" if !(app.sources.edit_web_url.trim().starts_with("http://") || app.sources.edit_web_url.trim().starts_with("https://")) => Some("链接必须以 http:// 或 https:// 开头".into()),
        _ => None,
    };
    if let Some(e) = err {
        app.notify(e, true);
        return;
    }
    if kind == "github" {
        if let Some(repo) = updates::normalize_repo_input(app.sources.edit_repo.trim()) { app.sources.edit_repo = repo; }
    }
    let self_hit = match kind.as_str() {
        "github" => store::is_self_text(app.sources.edit_repo.trim()) || store::is_self_text(app.sources.edit_program.trim()),
        "winget" | "choco" | "scoop" => store::is_self_text(app.sources.edit_package_id.trim()) || store::is_self_text(app.sources.edit_program.trim()),
        _ => store::is_self_text(&app.sources.edit_web_name) || store::is_self_text(&app.sources.edit_program) || store::is_self_text(&app.sources.edit_web_url) || store::is_self_text(&app.sources.edit_web_version_source) || store::is_self_text(&app.sources.edit_web_direct_url),
    };
    if self_hit { app.notify(SELF_SOURCE_ERR, true); return; }
    let fields = EditFields {
        program: app.sources.edit_program.clone(),
        repo: app.sources.edit_repo.clone(),
        asset: app.sources.edit_asset.clone(),
        prerelease: app.sources.edit_prerelease,
        package_id: app.sources.edit_package_id.clone(),
        web_name: app.sources.edit_web_name.clone(),
        web_url: app.sources.edit_web_url.clone(),
        web_version_regex: app.sources.edit_web_version_regex.clone(),
        web_download_regex: app.sources.edit_web_download_regex.clone(),
        web_version_source: app.sources.edit_web_version_source.clone(),
        web_version_source_regex: app.sources.edit_web_version_source_regex.clone(),
        web_manual_version: app.sources.edit_web_manual_version.clone(),
        web_direct_url: app.sources.edit_web_direct_url.clone(),
    };
    ui.close_dialog("source_edit");
    app.sources.edit_kind.clear();
    app.sources.edit_id.clear();
    app.sources.busy = true;
    let (k, id2) = (kind.clone(), id.clone());
    crate::spawn_job(ui, &app.tx, move || match save_edit(&k, &id2, fields) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) });
}

fn web_bind_dialog(app: &mut AppState, ui: &mut Ui<'_>) {
    if app.sources.bind_web_id.is_empty() { return; }
    let web_id = app.sources.bind_web_id.clone();
    let Some(src) = app.db.web_sources.iter().find(|s| s.id == web_id).cloned() else {
        ui.close_dialog("web_bind");
        app.sources.bind_web_id.clear();
        app.sources.bind_query.clear();
        return;
    };
    let programs = app.programs.clone();
    let display_name = if src.name.is_empty() { src.url.clone() } else { src.name.clone() };
    let bound_text = if let Some(p) = programs.iter().find(|p| !src.bound_program_id.is_empty() && p.id == src.bound_program_id) {
        format!("当前绑定：{} {}", p.name, if p.version.is_empty() { "—".to_string() } else { p.version.clone() })
    } else if !src.program.is_empty() {
        format!("当前绑定：{} {}", src.program, if src.local_version.is_empty() { "—".to_string() } else { src.local_version.clone() })
    } else if !src.bound_program_id.is_empty() {
        format!("当前绑定：程序 ID {}", src.bound_program_id)
    } else {
        "当前未绑定程序".to_string()
    };
    let mut picked: Option<(String, String, String)> = None;
    let mut cancel = false;
    {
        let SourcesState { bind_query, .. } = &mut app.sources;
        let _ = ui.dialog("web_bind").title(format!("选择要绑定的程序 · {}", display_name)).children(|ui| {
            ui.text(bound_text.clone()).text_sm().muted().w_fill();
            ui.text("点选一个已安装程序，将写入绑定程序并保存本地版本。").text_size(12.0).muted().w_fill();
            ui.text_input(bind_query).w_fill().placeholder("搜索已安装程序名或版本").icon(IconName::Search).clearable();
            let q = bind_query.trim().to_lowercase();
            let filtered: Vec<_> = programs.iter().filter(|p| q.is_empty() || p.name.to_lowercase().contains(&q) || p.version.to_lowercase().contains(&q)).collect();
            if programs.is_empty() {
                callout(ui, &format!("没有找到与「{}」匹配的已安装程序，请先把程序名改成与已安装程序一致", display_name), false, true);
            } else if filtered.is_empty() {
                ui.text(format!("没有找到匹配「{}」的已安装程序，请调整搜索词", bind_query.trim())).text_sm().muted().w_fill();
            }
            ui.scroll().w_fill().max_h(320.0).children(|ui| {
                ui.column().w_fill().gap(4.0).children(|ui| {
                    for p in &filtered {
                        ui.key(&p.id, |ui| {
                            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                                ui.column().w_fill().gap(0.0).children(|ui| {
                                    ui.text(&p.name).font_semibold().text_size(12.0).truncate();
                                    ui.text(format!("版本 {}", if p.version.is_empty() { "未知" } else { &p.version })).text_size(11.0).muted();
                                });
                                if ui.button("绑定").small().outline().clicked() { picked = Some((p.id.clone(), p.name.clone(), p.version.clone())); }
                            });
                        });
                    }
                });
            });
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                ui.spacer();
                if ui.button("取消").outline().small().clicked() { cancel = true; }
            });
        });
    }
    let dismissed = ui.dialog_dismissed("web_bind");
    if let Some((pid, pname, pver)) = picked {
        ui.close_dialog("web_bind");
        app.sources.bind_web_id.clear();
        app.sources.bind_query.clear();
        app.sources.busy = true;
        crate::spawn_job(ui, &app.tx, move || match bind_web_source(&web_id, &pid, &pname, &pver) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) });
    } else if cancel || dismissed {
        ui.close_dialog("web_bind");
        app.sources.bind_web_id.clear();
        app.sources.bind_query.clear();
    }
}

fn batch_dialog(app: &mut AppState, ui: &mut Ui<'_>) {
    if !app.sources.batch_open { return; }
    let sources: Vec<(String, String, String, bool)> = app.db.sources.iter().filter(|s| !s.is_self()).map(|s| (s.id.clone(), s.repo.clone(), s.program.clone(), s.prerelease)).collect();
    if app.sources.batch_checked.len() != sources.len() || app.sources.batch_checked.iter().zip(&sources).any(|((id, _), (sid, ..))| id != sid) {
        app.sources.batch_checked = sources.iter().map(|(id, ..)| (id.clone(), false)).collect();
    }
    let mut action: u8 = 0;
    let mut select_all = false;
    let mut deselect_all = false;
    {
        let SourcesState { batch_checked, batch_set_pre, batch_pre, batch_set_program, batch_program, .. } = &mut app.sources;
        let _ = ui.dialog("gh_batch").title("批量编辑 GitHub 更新源").children(|ui| {
            ui.text(format!("共 {} 个 GitHub 更新源，勾选要处理的项。", sources.len())).text_size(12.0).muted().w_fill();
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                if ui.button("全选").small().outline().clicked() { select_all = true; }
                if ui.button("取消全选").small().outline().clicked() { deselect_all = true; }
                ui.spacer();
                ui.text(format!("已选 {} 项", batch_checked.iter().filter(|(_, c)| *c).count())).text_sm().muted();
            });
            if sources.is_empty() {
                ui.text("还没有 GitHub 更新源").text_sm().muted();
            } else {
                ui.scroll().w_fill().max_h(240.0).children(|ui| {
                    ui.column().w_fill().gap(2.0).children(|ui| {
                        for ((id, repo, program_name, prerelease), (_, flag)) in sources.iter().zip(batch_checked.iter_mut()) {
                            ui.key(id, |ui| {
                                ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                                    let _ = ui.checkbox(flag, "");
                                    tag(ui, if *prerelease { "预发布" } else { "稳定版" }, if *prerelease { Tone::Warn } else { Tone::Neutral });
                                    ui.column().w_fill().gap(0.0).children(|ui| {
                                        ui.text(repo).font_semibold().text_size(12.0).mono().truncate();
                                        ui.text(program_name).text_sm().muted().truncate();
                                    });
                                });
                            });
                        }
                    });
                });
            }
            ui.container(Style::row().w_fill().flex_wrap().gap(8.0).items_center()).children(|ui| {
                let _ = ui.checkbox(batch_set_pre, "统一设置预发布");
                let _ = ui.switch(batch_pre, "允许预发布版本");
                let _ = ui.checkbox(batch_set_program, "统一修改程序名");
                ui.text_input(batch_program).w(220.0).placeholder("统一程序名（留空不改）");
            });
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                if ui.button("删除所选").small().outline().clicked() { action = 2; }
                ui.spacer();
                if ui.button("取消").small().outline().clicked() { action = 3; }
                if ui.button("保存并核对").primary().small().clicked() { action = 1; }
            });
            action
        });
    }
    if select_all { for (_, c) in app.sources.batch_checked.iter_mut() { *c = true; } }
    if deselect_all { for (_, c) in app.sources.batch_checked.iter_mut() { *c = false; } }
    if ui.dialog_dismissed("gh_batch") {
        app.sources.batch_open = false;
        app.sources.batch_checked.clear();
        return;
    }
    let ids: Vec<String> = app.sources.batch_checked.iter().filter(|(_, c)| *c).map(|(id, _)| id.clone()).collect();
    match action {
        1 => {
            if ids.is_empty() {
                app.notify("请先勾选要处理的 GitHub 更新源", true);
            } else {
                let (set_pre, pre, set_program) = (app.sources.batch_set_pre, app.sources.batch_pre, app.sources.batch_set_program);
                let program = app.sources.batch_program.trim().to_string();
                ui.close_dialog("gh_batch");
                app.sources.batch_open = false;
                app.sources.batch_checked.clear();
                app.sources.busy = true;
                crate::spawn_job(ui, &app.tx, move || match batch_apply_github(&ids, set_pre, pre, set_program, &program, true) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) });
            }
        }
        2 => {
            if ids.is_empty() {
                app.notify("请先勾选要删除的 GitHub 更新源", true);
            } else {
                ui.close_dialog("gh_batch");
                app.sources.batch_open = false;
                app.sources.batch_checked.clear();
                app.sources.busy = true;
                crate::spawn_job(ui, &app.tx, move || match batch_remove_github(&ids) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) });
            }
        }
        3 => {
            ui.close_dialog("gh_batch");
            app.sources.batch_open = false;
            app.sources.batch_checked.clear();
        }
        _ => {}
    }
}
