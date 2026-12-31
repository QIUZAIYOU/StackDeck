use cpui::{IconName, Style, Ui};
use stackcore::store::{self, GithubSource, WebSource, WingetSource, ChocolateySource, ScoopSource};
use stackcore::updates;

use crate::{AppState, Msg};
use super::{Tone, page_header, stats_row, panel, card, empty_state, callout, chip_tab, tag, format_time};

#[derive(Default)]
pub struct SourcesState {
    pub tab: u8,
    pub filter: u8,
    pub guesses: Vec<(String, String, String)>,
    pub query: String,
    pub busy: bool,
    pub show_add: bool,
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
            if let Some(slot) = fresh.winget_sources.iter_mut().find(|s| s.id == id) { slot.latest_version = latest.clone(); slot.status = "ok".into(); slot.reason = "已核对".into(); slot.checked_at = stackcore::util::now_unix(); }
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
    let repo = repo.trim();
    if !updates::valid_repo(repo) { return Err("仓库名应为 owner/repo，只能包含英文字母、数字和 - _ .".into()); }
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
    let id = format!("winget-{}", stackcore::util::slug(id_in));
    let mut db = store::load(); if db.winget_sources.iter().any(|s| s.id == id) { return Err("这个 Winget 更新源已经存在".into()); }
    let installed = stackcore::winget::list_installed().unwrap_or_default();
    let row = stackcore::winget::best_row(&installed, id_in);
    let local = row.as_ref().map(|r| r.version.clone()).unwrap_or_default();
    let program = if program.trim().is_empty() { row.as_ref().map(|r| r.name.clone()).unwrap_or_else(|| id_in.to_string()) } else { program.trim().to_string() };
    let latest = stackcore::winget::check_version(id_in).unwrap_or_default();
    let status = if latest.is_empty() { "error".to_string() } else { "ok".to_string() };
    db.winget_sources.push(WingetSource { id, package_id: id_in.to_string(), program, local_version: local, latest_version: latest, status, reason: "手动添加".into(), checked_at: stackcore::util::now_unix(), upgrade_mode: String::new() });
    store::save(&db)?; Ok(format!("已添加并核对 Winget 更新源：{}", id_in))
}

fn add_choco(package_id: &str, program: &str) -> Result<String, String> {
    let id_in = package_id.trim(); if id_in.is_empty() { return Err("请填写 Chocolatey 包 ID".into()); }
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
        "winget" => { for r in stackcore::winget::list_installed().unwrap_or_default() { if r.id.trim().is_empty() { continue; } let id = format!("winget-{}", stackcore::util::slug(&r.id)); if db.winget_sources.iter().any(|s| s.id == id) { continue; } db.winget_sources.push(WingetSource { id, package_id: r.id.clone(), program: r.name.clone(), local_version: r.version.clone(), latest_version: String::new(), status: "ok".into(), reason: "自动匹配".into(), checked_at: 0, upgrade_mode: String::new() }); added += 1; } }
        "choco" => { for (name, ver) in stackcore::chocolatey::list_installed().unwrap_or_default() { let id = format!("choco-{}", stackcore::util::slug(&name)); if db.chocolatey_sources.iter().any(|s| s.id == id) { continue; } db.chocolatey_sources.push(ChocolateySource { id, package_id: name.clone(), program: name.clone(), local_version: ver, latest_version: String::new(), status: "ok".into(), reason: "自动匹配".into(), checked_at: 0 }); added += 1; } }
        _ => { for (name, ver) in stackcore::scoop::list_installed().unwrap_or_default() { let id = format!("scoop-{}", stackcore::util::slug(&name)); if db.scoop_sources.iter().any(|s| s.id == id) { continue; } db.scoop_sources.push(ScoopSource { id, package_id: name.clone(), bucket: String::new(), program: name.clone(), local_version: ver, latest_version: String::new(), status: "ok".into(), reason: "自动匹配".into(), checked_at: 0 }); added += 1; } }
    }
    store::save(&db)?; Ok(format!("已自动匹配并绑定 {} 个 {} 更新源", added, kind))
}

pub fn ui(app: &mut AppState, ui: &mut Ui<'_>) {
    page_header(ui, "更新源清单", "更新源",
        "统一管理 GitHub、Winget、Chocolatey、Scoop 和网页更新源。GitHub 源可直接粘贴仓库名或链接添加；同一程序多源有更新时取最高版本，并以更新日志里的稳定版约束灰度版本。",
        |ui| {
            if ui.button("添加").primary().icon(IconName::Plus).clicked() { app.sources.show_add = !app.sources.show_add; }
            if app.sources.tab == 0 && ui.button("猜仓库").outline().icon(IconName::Link).disabled(app.sources.busy).clicked() {
                app.sources.busy = true;
                crate::spawn_job(ui, &app.tx, || {
                    let programs = stackcore::inventory::list_programs().unwrap_or_default();
                    let mut out: Vec<(String, String, String)> = Vec::new();
                    for p in &programs {
                        if let Some(repo) = updates::lookup_known(&p.name) { out.push((p.name.clone(), repo, "已知清单命中".into())); }
                        else { for (repo, why) in updates::guess_repo(p) { out.push((p.name.clone(), repo, why)); } }
                    }
                    Msg::SourceGuesses(out)
                });
            }
            if ui.button("全部核对").outline().icon(IconName::Sync).disabled(app.sources.busy).loading(app.sources.busy).clicked() {
                app.sources.busy = true;
                crate::spawn_job(ui, &app.tx, || match super::inventory::check_all_sources() { Ok(text) => Msg::Done(Ok(text)), Err(e) => Msg::Done(Err(e)) });
            }
        });
    let n_gh = app.db.sources.len(); let n_wg = app.db.winget_sources.len(); let n_ch = app.db.chocolatey_sources.len(); let n_sc = app.db.scoop_sources.len(); let n_web = app.db.web_sources.len();
    if app.loading && n_gh + n_wg + n_ch + n_sc + n_web == 0 {
        super::loading_skeleton(ui, "正在读取更新源…", 8);
        return;
    }
    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
        for (label, tab, count) in [("GitHub", 0u8, n_gh), ("Winget", 1, n_wg), ("Chocolatey", 2, n_ch), ("Scoop", 3, n_sc), ("网页", 4, n_web)] {
            if chip_tab(ui, label, count, app.sources.tab == tab) { app.sources.tab = tab; app.sources.show_add = false; app.sources.filter = 0; }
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
            0 => for s in &app.db.sources { count(s.prerelease, &s.status); },
            1 => for s in &app.db.winget_sources { count(false, &s.status); },
            2 => for s in &app.db.chocolatey_sources { count(false, &s.status); },
            3 => for s in &app.db.scoop_sources { count(false, &s.status); },
            _ => for s in &app.db.web_sources { count(false, &s.status); },
        }
    }
    if app.sources.tab == 0 {
        ui.container(Style::row().w_fill().flex_wrap().gap(8.0).items_center()).children(|ui| {
            ui.text_input(&mut app.sources.query).w(420.0).placeholder("搜索全部更新源（GitHub / Winget / Chocolatey / Scoop / 网页）").icon(IconName::Search).clearable();
            for (label, f, count) in [("全部", 0u8, c_all), ("稳定版", 1, c_stable), ("预发布", 2, c_pre), ("需处理", 3, c_attn), ("已暂停", 4, c_paused)] {
                if chip_tab(ui, label, count, app.sources.filter == f) { app.sources.filter = f; }
            }
            ui.spacer();
            if app.sources.busy { let _ = ui.spinner(); ui.text("正在核对更新源…").text_sm().muted(); }
        });
    }
    if app.sources.show_add { add_panels(app, ui); }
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
}

fn add_panels(app: &mut AppState, ui: &mut Ui<'_>) {
    card(ui, "添加 GitHub 更新源", "owner/repo · 添加后立即核对", |ui| {
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            ui.text_input(&mut app.sources.new_repo).w(260.0).placeholder("例如 microsoft/PowerToys").icon(IconName::GitBranch);
            ui.text_input(&mut app.sources.new_program).w(220.0).placeholder("对应本机程序名（可留空）");
            if ui.button("添加并核对").primary().icon(IconName::Plus).disabled(app.sources.busy).clicked() {
                let repo = app.sources.new_repo.trim().to_string();
                let program = app.sources.new_program.trim().to_string();
                if repo.is_empty() { app.notify("请输入 owner/repo 形式的仓库名", true); }
                else {
                    app.sources.busy = true;
                    crate::spawn_job(ui, &app.tx, move || match add_github(&repo, &program) { Ok(text) => Msg::Done(Ok(text)), Err(e) => Msg::Done(Err(e)) });
                }
            }
        });
    });
    card(ui, "添加网页更新源", "从官网 / 下载页自动提取版本与安装包直链", |ui| {
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            ui.text_input(&mut app.sources.new_web_name).w(220.0).placeholder("名称，例如 某某输入法");
            ui.text_input(&mut app.sources.new_web_url).w_fill().placeholder("https://example.com/download").icon(IconName::Link);
            if ui.button("添加并核对").primary().icon(IconName::Plus).disabled(app.sources.busy).clicked() {
                let name = app.sources.new_web_name.trim().to_string();
                let url = app.sources.new_web_url.trim().to_string();
                if name.is_empty() || url.is_empty() { app.notify("请填写网页源名称与链接", true); }
                else {
                    app.sources.busy = true;
                    crate::spawn_job(ui, &app.tx, move || match add_web_full(&name, &url, "", "", "", "", "", "", "") { Ok(text) => Msg::Done(Ok(text)), Err(e) => Msg::Done(Err(e)) });
                }
            }
        });
    });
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
    if rows.is_empty() { empty_state(ui, if all_rows.is_empty() { "还没有 GitHub 更新源" } else { "没有匹配的更新源" }, "点右上角「添加」填写 owner/repo，或调整搜索/筛选条件。"); return; }
    let mut action: Option<(&'static str, String)> = None;
    ui.container(Style::grid_cols(2).w_fill().gap(12.0)).children(|ui| {
        for r in &rows {
            let (id, program, repo, local, latest, reason, ok, avail, checked, _pre, _st) = r;
            let t = ui.theme();
            let style = Style::column().w_fill().gap(9.0).px(14.0).py(13.0).bg(t.surface).border(1.0, t.border).rounded(11.0)
                .shadow(6.0, 1.0, cpui::Color::hex(0x0D1E18).alpha(if t.is_dark() { 0.3 } else { 0.05 }));
            ui.key(id, |ui| {
                ui.container(style).children(|ui| {
                    ui.row().w_fill().gap(10.0).items_center().children(|ui| {
                        ui.container(Style::row().w(34.0).h(34.0).center().rounded(9.0).bg(super::surface3(&t)).border(1.0, super::row_line(&t))).children(|ui| { let _ = ui.icon(IconName::GitBranch).size(19.0); });
                        ui.column().w_fill().gap(1.0).children(|ui| {
                            ui.text(repo).font_semibold().text_size(12.0).mono().truncate();
                            ui.text(format!("本地 {} {}", program, if local.is_empty() { "—" } else { local })).text_sm().muted().truncate();
                        });
                        let (label, tone) = if *ok && *avail { ("正常", Tone::Ok) } else if *ok { ("已是最新", Tone::Ok) } else { ("源不可达", Tone::Danger) };
                        tag(ui, label, tone);
                    });
                    ui.container(Style::row().w_fill().h(1.0).bg(super::row_line(&t)));
                    ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                        ui.text(format!("{} → {}", if local.is_empty() { "—" } else { local }, if latest.is_empty() { "—" } else { latest })).mono().text_size(12.0).text_color(super::ink2(&t));
                        ui.spacer();
                        ui.text(if *checked > 0 { format_time(*checked) } else { "未核对".into() }).text_sm().muted();
                        if ui.button("核对").small().outline().disabled(app.sources.busy).clicked() { action = Some(("check", id.clone())); }
                        if ui.button("移除").small().ghost().icon(IconName::Trash).disabled(app.sources.busy).clicked() { action = Some(("remove", id.clone())); }
                    });
                    let reason_text: String = if reason.is_empty() { if *ok { "已核对".into() } else { "尚未核对".into() } } else { reason.clone() };
                    ui.text(super::wrap_long(&reason_text)).text_size(12.0).muted().w_fill();
                });
            });
        }
    });
    if let Some((kind, id)) = action {
        app.sources.busy = true;
        crate::spawn_job(ui, &app.tx, move || match kind {
            "check" => match check_one("github", &id) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) },
            _ => match remove_one("github", &id) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) },
        });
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
    let rows: Vec<(String, String, String, String, String, String)> = app.db.web_sources.iter()
        .filter(|s| (q.is_empty() || s.name.to_lowercase().contains(q) || s.program.to_lowercase().contains(q) || s.url.to_lowercase().contains(q)) && source_filter_ok(sf, false, &s.status))
        .map(|s| (s.id.clone(), if s.name.is_empty() { s.url.clone() } else { s.name.clone() }, s.url.clone(), s.local_version.clone(), s.latest_version.clone(), if s.reason.is_empty() { s.status.clone() } else { s.reason.clone() })).collect();
    panel(ui, "网页更新源列表", &format!("共 {} 个", rows.len()), |ui| {
        if rows.is_empty() { empty_state(ui, "还没有网页更新源", "粘贴官网下载页或直链后点「添加并识别」。"); return; }
        ui.scroll().w_fill().max_h(460.0).children(|ui| {
            ui.column().w_fill().gap(8.0).children(|ui| {
                for (id, name, url, local, latest, status) in &rows {
                    let mut check = false; let mut remove = false; let mut open_page = false; let mut bind = false; let mut dl_track = false;
                    let t = ui.theme();
                    ui.key(id, |ui| {
                        ui.container(Style::row().w_fill().gap(12.0).items_center().px(14.0).py(10.0).bg(t.surface).border(1.0, t.border).rounded(11.0)).children(|ui| {
                            ui.container(Style::row().w(36.0).h(36.0).center().rounded(9.0).bg(t.muted)).children(|ui| { let _ = ui.icon(IconName::Globe); });
                            ui.column().w_fill().gap(2.0).children(|ui| {
                                ui.row().w_fill().gap(6.0).items_center().children(|ui| { ui.text(name).font_semibold(); tag(ui, "网页", Tone::Neutral); });
                                ui.text(url).text_sm().muted().truncate();
                            });
                            ui.column().gap(4.0).items_end().children(|ui| {
                                super::version_chip(ui, &format!("{} → {}", if local.is_empty() { "—" } else { local }, if latest.is_empty() { "—" } else { latest }), updates::is_newer(local, latest));
                                ui.row().gap(4.0).items_center().children(|ui| {
                                    if ui.button("下载并追踪安装").small().primary().clicked() { dl_track = true; }
                                    if ui.button("打开页面").small().outline().clicked() { open_page = true; }
                                    if ui.button("绑定程序").small().outline().clicked() { bind = true; }
                                    if ui.button("核对").small().outline().clicked() { check = true; }
                                    if ui.button("移除").small().ghost().icon(IconName::Trash).clicked() { remove = true; }
                                });
                            });
                        });
                    });
                    if open_page { stackcore::util::open_url(url); }
                    if bind {
                        let wanted = app.db.web_sources.iter().find(|s| &s.id == id).map(|s| s.program.clone()).unwrap_or_default();
                        let hit = app.programs.iter().find(|p| !wanted.is_empty() && p.name.eq_ignore_ascii_case(&wanted)).or_else(|| app.programs.iter().find(|p| p.name.eq_ignore_ascii_case(name))).or_else(|| app.programs.iter().find(|p| p.name.to_lowercase().contains(&name.to_lowercase()) || name.to_lowercase().contains(&p.name.to_lowercase()))).cloned();
                        if let Some(p) = hit {
                            if let Some(slot) = app.db.web_sources.iter_mut().find(|s| &s.id == id) { slot.bound_program_id = p.id.clone(); if slot.program.is_empty() { slot.program = p.name.clone(); } slot.local_version = p.version.clone(); }
                            let db = app.db.clone();
                            crate::spawn_job(ui, &app.tx, move || match store::save(&db) { Ok(()) => Msg::Done(Ok(format!("已绑定程序：{}", p.name))), Err(e) => Msg::Done(Err(format!("保存绑定失败：{e}"))) });
                        } else { app.notify(format!("没有找到与「{}」匹配的已安装程序，请先把程序名改成与已安装程序一致", name), true); }
                    }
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
    let rows: Vec<(String, String, String, String, String, String)> = match kind {
        "winget" => app.db.winget_sources.iter().filter(|s| (q.is_empty() || s.program.to_lowercase().contains(q) || s.package_id.to_lowercase().contains(q)) && source_filter_ok(sf, false, &s.status))
            .map(|s| (s.id.clone(), if s.program.is_empty() { s.package_id.clone() } else { s.program.clone() }, s.package_id.clone(), s.local_version.clone(), s.latest_version.clone(), if s.status == "ok" { "已核对".to_string() } else { s.reason.clone() })).collect(),
        "choco" => app.db.chocolatey_sources.iter().filter(|s| q.is_empty() || s.program.to_lowercase().contains(q) || s.package_id.to_lowercase().contains(q))
            .map(|s| (s.id.clone(), if s.program.is_empty() { s.package_id.clone() } else { s.program.clone() }, s.package_id.clone(), s.local_version.clone(), s.latest_version.clone(), if s.status == "ok" { "已核对".to_string() } else { s.reason.clone() })).collect(),
        _ => app.db.scoop_sources.iter().filter(|s| q.is_empty() || s.program.to_lowercase().contains(q) || s.package_id.to_lowercase().contains(q))
            .map(|s| (s.id.clone(), if s.program.is_empty() { s.package_id.clone() } else { s.program.clone() }, s.package_id.clone(), s.local_version.clone(), s.latest_version.clone(), if s.status == "ok" { "已核对".to_string() } else { s.reason.clone() })).collect(),
    };
    if rows.is_empty() { empty_state(ui, &format!("还没有 {} 更新源", label), "在上方填写包名后点「添加并核对」，或点「自动匹配已安装程序」。"); return; }
    panel(ui, &format!("{} 列表", title), &format!("共 {} 个", rows.len()), |ui| {
        ui.scroll().w_fill().max_h(420.0).children(|ui| {
            ui.column().w_fill().gap(8.0).children(|ui| {
                for r in &rows {
                    let tone = match kind { "winget" => Tone::Winget, "choco" => Tone::Msi, _ => Tone::Store };
                    let up_label = format!("用 {} 升级", label);
                    let (check, remove, upgrade) = source_row(ui, &r.0, IconName::Package, &r.1, &[(label, tone)], &r.2, &r.3, &r.4, &r.5, Some(&up_label));
                    if check { app.sources.busy = true; let id2 = r.0.clone(); let k = kind.to_string(); crate::spawn_job(ui, &app.tx, move || match check_one(&k, &id2) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) }); }
                    if remove { app.sources.busy = true; let id2 = r.0.clone(); let k = kind.to_string(); crate::spawn_job(ui, &app.tx, move || match remove_one(&k, &id2) { Ok(t) => Msg::Done(Ok(t)), Err(e) => Msg::Done(Err(e)) }); }
                    if upgrade { app.sources.busy = true; let pid = r.2.clone(); let k = kind.to_string(); crate::spawn_job(ui, &app.tx, move || { let res = match k.as_str() { "winget" => stackcore::winget::upgrade(&pid), "choco" => stackcore::chocolatey::upgrade(&pid), _ => stackcore::scoop::upgrade(&pid) }; match res { Ok(t) => Msg::Done(Ok(format!("升级完成：{t}"))), Err(e) => Msg::Done(Err(format!("升级失败：{e}"))) } }); }
                }
            });
        });
    });
    let _ = tab;
}

fn source_row(ui: &mut Ui<'_>, id: &str, icon: IconName, title: &str, tags: &[(&str, Tone)], sub: &str, local: &str, latest: &str, status: &str, extra: Option<&str>) -> (bool, bool, bool) {
    let t = ui.theme();
    let style = Style::row().w_fill().gap(12.0).items_center().px(14.0).py(10.0).bg(t.surface).border(1.0, t.border).rounded(t.radius);
    let mut check = false; let mut remove = false; let mut upgrade = false;
    ui.key(id, |ui| {
        ui.container(style).children(|ui| {
            ui.container(Style::row().w(38.0).h(38.0).center().rounded(10.0).bg(t.muted)).children(|ui| { let _ = ui.icon(icon); });
            ui.column().w_fill().gap(2.0).children(|ui| {
                ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                    ui.text(title).font_semibold();
                    for (text, tone) in tags { tag(ui, *text, *tone); }
                    if !status.is_empty() { tag(ui, status.chars().take(18).collect::<String>(), if status == "ok" || status == "已核对" { Tone::Ok } else if status == "error" { Tone::Danger } else { Tone::Neutral }); }
                });
                ui.text(sub).text_sm().muted().truncate();
            });
            ui.column().gap(4.0).items_end().children(|ui| {
                super::version_chip(ui, &format!("{} → {}", if local.is_empty() { "—" } else { local }, if latest.is_empty() { "—" } else { latest }), updates::is_newer(local, latest));
                ui.row().gap(4.0).items_center().children(|ui| {
                    if ui.button("核对").small().outline().clicked() { check = true; }
                    if let Some(label) = extra { if ui.button(label).small().primary().clicked() { upgrade = true; } }
                    if ui.button("移除").small().ghost().icon(IconName::Trash).clicked() { remove = true; }
                });
            });
        });
    });
    (check, remove, upgrade)
}
