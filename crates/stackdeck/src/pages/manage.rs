use cpui::{FileDialog, IconName, Ui};
use serde_json::Value;
use stackcore::migrate::{Assessment, Feasibility, MigrateOptions};
use stackcore::model::Program;
use stackcore::store;
use stackcore::uninstall::{self, Residual};

use crate::{AppState, Msg};
use super::{Tone, page_header, stats_row, panel, card, list_panel, list_toolbar_panel, detail_panel, empty_state, callout, chip, chip_tab, soft_row, soft_row_action, tag, kv, steps, format_time};

#[derive(Default)]
pub struct UninstallState {
    pub query: String,
    pub select: Option<String>,
    pub filter: u8,
    pub busy: bool,
    pub residuals: Vec<Residual>,
    pub residual_checked: Vec<bool>,
    pub residual_program_id: String,
}

impl UninstallState {
    pub fn on_residuals(&mut self, r: Result<Vec<Residual>, String>) {
        match r {
            Ok(list) => {
                self.residual_checked = list.iter().map(|x| !matches!(x.confidence, stackcore::uninstall::Confidence::Guessed)).collect();
                self.residuals = list;
            }
            Err(_) => { self.residuals.clear(); self.residual_checked.clear(); }
        }
    }
}

fn confidence_text(c: &stackcore::uninstall::Confidence) -> &'static str {
    match c {
        stackcore::uninstall::Confidence::Traced => "追踪",
        stackcore::uninstall::Confidence::Derived => "推导",
        stackcore::uninstall::Confidence::Guessed => "猜测",
    }
}

fn do_uninstall(p: Program, silent: bool) -> Msg {
    let settings = store::load().settings;
    let killed = uninstall::kill_processes_using(&p.install_location);
    let restore_note = if settings.restore_point_before_reg {
        match stackcore::features::restore_point(&format!("StackDeck 卸载 {} 前备份", p.name)) { Ok(m) => m, Err(e) => format!("还原点未创建：{e}") }
    } else { "设置未要求卸载前创建还原点".into() };
    let (code, out) = uninstall::run_official(&p, silent);
    stackcore::inventory::invalidate_cache();
    let mut db = store::load();
    store::add_history(&mut db, store::HistoryEntry {
        id: format!("h-{}", stackcore::util::now_unix()),
        created: stackcore::util::now_unix(),
        title: format!("卸载 {}", p.name), action: "uninstall".into(), program: p.name.clone(),
        result: if code == Some(0) { "ok".into() } else { "warn".into() },
        detail: format!("退出码 {:?} · {} · 结束 {} 个占用进程 · 还原点：{}", code, out.chars().take(220).collect::<String>(), killed.len(), restore_note),
        undo: None, rollback_state: "none".into(),
    });
    let _ = store::save(&db);
    if code == Some(0) { Msg::Done(Ok(format!("{} 已卸载。可再点「重新扫描残留」继续清理。", p.name))) }
    else { Msg::Done(Err(format!("{} 卸载器退出码 {:?}：{}", p.name, code, out.chars().take(180).collect::<String>()))) }
}

pub fn uninstall_ui(app: &mut AppState, ui: &mut Ui<'_>) {
    page_header(ui, "卸载引擎", "卸载与残留",
        "先调用程序登记的卸载器，卸载后结合追踪记录和快照比对列出残留，逐条标明来源再清理。",
        |ui| {
            if ui.button("重新扫描残留").outline().icon(IconName::Refresh).disabled(app.uninstall.busy).clicked() {
                if let Some(p) = app.uninstall.select.as_ref().and_then(|id| app.programs.iter().find(|x| x.id == *id)).cloned() {
                    app.uninstall.busy = true;
                    app.uninstall.residual_program_id = p.id.clone();
                    crate::spawn_job(ui, &app.tx, move || Msg::Residuals(Ok(uninstall::scan_residual(&p))));
                } else { app.notify("先选中一个程序", true); }
            }
            if ui.button("静默卸载").danger().icon(IconName::Trash).disabled(app.uninstall.busy).clicked() {
                if let Some(p) = app.uninstall.select.as_ref().and_then(|id| app.programs.iter().find(|x| x.id == *id)).cloned() {
                    app.uninstall.busy = true;
                    app.uninstall.residual_program_id = p.id.clone(); app.uninstall.residuals.clear();
                    crate::spawn_job(ui, &app.tx, move || do_uninstall(p, true));
                } else { app.notify("先选中一个程序", true); }
            }
        });
    if app.loading && app.programs.is_empty() {
        super::loading_skeleton(ui, "正在读取已安装程序…", 8);
        return;
    }
    let with_uninstaller = app.programs.iter().filter(|p| !p.uninstall_string.is_empty()).count();
    let traced = app.programs.iter().filter(|p| p.traced).count();
    let untraced = app.programs.len().saturating_sub(traced);
    stats_row(ui, &[
        ("有官方卸载程序", with_uninstaller.to_string(), "走 MSI / Windows Installer / 厂商 setup".into(), false),
        ("已做安装追踪", traced.to_string(), "安装前后快照，残留判定最准".into(), false),
        ("无追踪记录", untraced.to_string(), "只能靠规则推测残留，默认不勾选".into(), true),
        ("隔离区", format!("{} 天", app.db.settings.quarantine_days), "隔离区可从历史恢复".into(), false),
    ]);
    let count_filter = |f: u8| app.programs.iter().filter(|p| match f { 1 => !p.uninstall_string.is_empty(), 2 => p.traced, 3 => !p.traced, _ => true }).count();
    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
        ui.text_input(&mut app.uninstall.query).w(420.0).placeholder("按名称、发布者、安装路径搜索").icon(IconName::Search).clearable();
        for (label, f) in [("全部", 0u8), ("有卸载器", 1), ("已追踪", 2), ("未追踪", 3)] {
            if chip_tab(ui, label, count_filter(f), app.uninstall.filter == f) { app.uninstall.filter = f; }
        }
        ui.spacer();
        if app.uninstall.busy { let _ = ui.spinner(); ui.text("正在处理…").text_sm().muted(); }
    });
    let q = app.uninstall.query.trim().to_lowercase();
    let filtered: Vec<usize> = app.programs.iter().enumerate().filter(|(_, p)| {
        let f_ok = match app.uninstall.filter { 1 => !p.uninstall_string.is_empty(), 2 => p.traced, 3 => !p.traced, _ => true };
        f_ok && (q.is_empty() || p.name.to_lowercase().contains(&q) || p.publisher.to_lowercase().contains(&q) || p.install_location.to_lowercase().contains(&q))
    }).map(|(i, _)| i).collect();
    let mut selected = app.uninstall.select.clone();
    if selected.as_ref().map(|id| !filtered.iter().any(|&i| app.programs[i].id == *id)).unwrap_or(true) {
        selected = filtered.first().map(|&i| app.programs[i].id.clone());
    }
    let selected_program = selected.as_ref().and_then(|id| app.programs.iter().find(|p| p.id == *id)).cloned();
    let mut action_uninstall = false; let mut action_window = false; let mut action_scan = false;
    ui.row().w_fill().gap(14.0).items_start().children(|ui| {
        ui.column().w_fill().children(|ui| {
            list_toolbar_panel(ui, &format!("共 {} 个程序，显示 {} 个", app.programs.len(), filtered.len()), "按名称排序", |ui| {
                if filtered.is_empty() { empty_state(ui, if app.programs.is_empty() { "没有读到已安装程序" } else { "没有匹配的程序" }, "换个关键词，或把筛选改回「全部」。"); return; }
                ui.scroll().w_fill().max_h(540.0).children(|ui| {
                    ui.column().w_fill().gap(0.0).children(|ui| {
                        let mut clicked_id: Option<String> = None;
                        for &i in &filtered {
                            let p = &app.programs[i];
                            let mut tags: Vec<(&str, Tone)> = Vec::new();
                            if let Some(t) = prov_tone(p) { tags.push(t); }
                            if !p.uninstall_string.is_empty() { tags.push(("有卸载器", Tone::Neutral)); }
                            let sub = format!("{} · {} · {}", if p.publisher.is_empty() { "发布者未知" } else { &p.publisher },
                                if p.size_kb > 0 { stackcore::util::human_size(p.size_kb * 1024) } else { "—".into() },
                                if p.install_location.is_empty() { "安装位置未登记" } else { &p.install_location });
                            let side = if p.traced { ("已追踪", Tone::Ok) } else { ("未追踪", Tone::Warn) };
                            if soft_row(ui, &p.id, IconName::Cube, &p.name, &tags, &sub, if p.version.is_empty() { "—" } else { &p.version }, false, Some(side), selected.as_deref() == Some(p.id.as_str())) {
                                clicked_id = Some(p.id.clone());
                            }
                        }
                        if let Some(id) = clicked_id { selected = Some(id); }
                    });
                });
            });
        });
        ui.column().w(408.0).children(|ui| {
            if let Some(p) = &selected_program {
                let pub_line = format!("{} · {}", if p.publisher.is_empty() { "发布者未知" } else { &p.publisher }, if p.version.is_empty() { "—" } else { &p.version });
                let mut tags: Vec<(&str, Tone)> = Vec::new();
                if p.traced { tags.push(("已做安装追踪", Tone::Ok)); } else { tags.push(("未追踪", Tone::Warn)); }
                if p.running { tags.push(("正在运行", Tone::Warn)); }
                detail_panel(ui, IconName::Trash, &p.name, &pub_line, &tags, |ui| {
                    if ui.button("静默卸载").danger().icon(IconName::Trash).disabled(app.uninstall.busy || p.uninstall_string.is_empty()).clicked() { action_uninstall = true; }
                    if ui.button("显示卸载窗口").outline().icon(IconName::WindowMaximize).disabled(app.uninstall.busy || p.uninstall_string.is_empty()).clicked() { action_window = true; }
                    if ui.button("扫描残留").outline().icon(IconName::FileSearch).disabled(app.uninstall.busy).clicked() { action_scan = true; }
                }, |ui| {
                    kv(ui, "安装位置", if p.install_location.is_empty() { "未登记" } else { &p.install_location });
                    kv(ui, "卸载命令", if p.uninstall_string.is_empty() { "未登记" } else { &p.uninstall_string });
                    kv(ui, "静默卸载", if p.quiet_uninstall_string.is_empty() { "未登记（将走交互式）" } else { &p.quiet_uninstall_string });
                    kv(ui, "注册表键", if p.registry_key.is_empty() { "—" } else { &p.registry_key });
                });
            } else {
                panel(ui, "", "", |ui| empty_state(ui, "还没有选中程序", "在左侧点一行查看卸载信息。"));
            }
        });
    });
    app.uninstall.select = selected;
    if let Some(p) = selected_program.clone() {
        if action_uninstall { app.uninstall.busy = true; app.uninstall.residual_program_id = p.id.clone(); app.uninstall.residuals.clear(); let p2 = p.clone(); crate::spawn_job(ui, &app.tx, move || do_uninstall(p2, true)); }
        if action_window { app.uninstall.busy = true; app.uninstall.residual_program_id = p.id.clone(); app.uninstall.residuals.clear(); let p2 = p.clone(); crate::spawn_job(ui, &app.tx, move || do_uninstall(p2, false)); }
        if action_scan { app.uninstall.busy = true; app.uninstall.residual_program_id = p.id.clone(); let p2 = p.clone(); crate::spawn_job(ui, &app.tx, move || Msg::Residuals(Ok(uninstall::scan_residual(&p2)))); }
    }

    if !app.uninstall.residuals.is_empty() {
        let residuals = app.uninstall.residuals.clone();
        let mut checked = app.uninstall.residual_checked.clone();
        let mut clean = false;
        panel(ui, "残留扫描结果", &format!("{} 项；默认勾选追踪与推导命中的项目", residuals.len()), |ui| {
            ui.row().w_fill().items_center().children(|ui| {
                ui.text("逐项标明来源，清理前会移入隔离区，可在历史里恢复。").text_sm().muted();
                ui.spacer();
                if ui.button("清理选中的残留").danger().small().icon(IconName::Trash).disabled(app.uninstall.busy).clicked() { clean = true; }
            });
            ui.scroll().w_fill().max_h(220.0).children(|ui| {
                ui.column().w_fill().gap(4.0).children(|ui| {
                    for (i, r) in residuals.iter().enumerate() {
                        ui.key(&r.id, |ui| {
                            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                                if let Some(flag) = checked.get_mut(i) { let _ = ui.checkbox(flag, ""); }
                                tag(ui, r.kind.clone(), Tone::Neutral);
                                tag(ui, confidence_text(&r.confidence), if matches!(r.confidence, stackcore::uninstall::Confidence::Guessed) { Tone::Warn } else { Tone::Ok });
                                ui.text(&r.path).text_sm().w_fill().truncate().selectable();
                                ui.text(stackcore::util::human_size(r.size)).text_sm().muted();
                            });
                        });
                    }
                });
            });
        });
        app.uninstall.residual_checked = checked.clone();
        if clean {
            let ids: Vec<String> = residuals.iter().zip(checked.iter()).filter(|(_, c)| **c).map(|(r, _)| r.id.clone()).collect();
            if !ids.is_empty() {
                app.uninstall.busy = true;
                let pid = app.uninstall.residual_program_id.clone();
                crate::spawn_job(ui, &app.tx, move || match stackcore::features::cleanup_residuals(&pid, ids) {
                    Ok(v) => Msg::Done(Ok(format!("已清理残留：{} 项", v["removed"].as_u64().unwrap_or(0)))),
                    Err(e) => Msg::Done(Err(format!("清理残留失败：{e}"))),
                });
            }
        }
    }
}

fn prov_tone(p: &Program) -> Option<(&'static str, Tone)> {
    match p.provenance {
        Some(stackcore::model::Provenance::Github) => Some(("GitHub", Tone::Github)),
        Some(stackcore::model::Provenance::Msi) => Some(("MSI", Tone::Msi)),
        Some(stackcore::model::Provenance::Store) => Some(("商店", Tone::Store)),
        Some(stackcore::model::Provenance::Winget) => Some(("winget", Tone::Winget)),
        _ => None,
    }
}

#[derive(Default)]
pub struct MigrateState {
    pub program: String,
    pub target: String,
    pub query: String,
    pub filter: u8,
    pub busy: bool,
    pub assessment: Option<Assessment>,
    pub keep_junction: bool,
    pub overwrite: bool,
    pub last_log: Vec<String>,
    pub last_error: Option<String>,
    pub last_ok: Option<bool>,
}

impl MigrateState {
    pub fn on_assessment(&mut self, r: Result<Assessment, String>) {
        match r { Ok(a) => { self.last_error = None; self.assessment = Some(a); } Err(e) => { self.assessment = None; self.last_error = Some(e); } }
    }
}

fn migrate_worker(name: String, target: String, keep_junction: bool, overwrite: bool) -> Msg {
    let a = match stackcore::migrate::assess(&name, &target) { Ok(a) => a, Err(e) => return Msg::Migration(Err(e)) };
    if !a.blockers.is_empty() { return Msg::Migration(Err(a.blockers.join("；"))); }
    let killed = uninstall::kill_processes_using(&a.source);
    if !killed.is_empty() { std::thread::sleep(std::time::Duration::from_millis(400)); }
    let opts = MigrateOptions { keep_junction, overwrite };
    let mut r = stackcore::migrate::execute_with_progress(&a, &opts, &mut |_p| {});
    if !killed.is_empty() { r.log.insert(0, format!("迁移前结束了 {} 个占用进程（PID：{}）", killed.len(), killed.join(", "))); }
    stackcore::inventory::invalidate_cache();
    if r.ok {
        let detail = format!("{} → {}；搬移 {} 个文件，改写 {} 处引用，文件大小与 SHA-256 已核对{}", a.source, a.target, r.moved_files, r.rewritten, if r.warnings.is_empty() { String::new() } else { format!("；{} 项警告", r.warnings.len()) });
        let now = stackcore::util::now_unix();
        let mut db = store::load();
        store::add_history(&mut db, store::HistoryEntry {
            id: format!("h-{}-migrate", now), created: now, title: format!("迁移 {}", a.program), action: "migrate".into(),
            program: a.program.clone(), result: "ok".into(), detail, undo: None, rollback_state: "none".into(),
        });
        let _ = store::save(&db);
    }
    Msg::Migration(Ok(r))
}

pub fn migrate_ui(app: &mut AppState, ui: &mut Ui<'_>) {
    if app.migrate.target.trim().is_empty() { app.migrate.target = stackcore::migrate::default_target_root(); }
    page_header(ui, "换个地方放", "无损迁移",
        "把已安装的程序从 C 盘迁到别的盘：选择父目录后自动评估，可逐项调整目标路径。迁移保留目录内容与引用，用户数据原地保留，失败自动回滚。",
        |ui| {
            if ui.button("重新评估").outline().icon(IconName::Refresh).disabled(app.migrate.busy || app.migrate.program.is_empty()).clicked() {
                app.migrate.busy = true; app.migrate.assessment = None; app.migrate.last_error = None; app.migrate.last_log.clear();
                let name = app.migrate.program.clone(); let target = app.migrate.target.trim().to_string();
                crate::spawn_job(ui, &app.tx, move || match stackcore::migrate::assess(&name, &target) { Ok(a) => Msg::Assessment(Ok(a)), Err(e) => Msg::Assessment(Err(e)) });
            }
            let label = if app.migrate.assessment.is_some() { "迁移选中的 1 个" } else { "评估选中" };
            if ui.button(label).primary().icon(IconName::GitFork).disabled(app.migrate.busy || app.migrate.program.is_empty()).clicked() {
                if let Some(a) = &app.migrate.assessment {
                    if a.blockers.is_empty() && (app.migrate.overwrite || !a.target_non_empty) {
                        app.migrate.busy = true; app.migrate.last_log.clear(); app.migrate.last_error = None; app.migrate.last_ok = None;
                        let name = app.migrate.program.clone(); let target = app.migrate.target.trim().to_string();
                        let keep = app.migrate.keep_junction; let over = app.migrate.overwrite;
                        crate::spawn_job(ui, &app.tx, move || migrate_worker(name, target, keep, over));
                    } else if a.target_non_empty && !app.migrate.overwrite { app.notify("目标目录非空且未确认覆盖，无法开始迁移", true); }
                } else {
                    app.migrate.busy = true; app.migrate.assessment = None; app.migrate.last_error = None;
                    let name = app.migrate.program.clone(); let target = app.migrate.target.trim().to_string();
                    crate::spawn_job(ui, &app.tx, move || match stackcore::migrate::assess(&name, &target) { Ok(a) => Msg::Assessment(Ok(a)), Err(e) => Msg::Assessment(Err(e)) });
                }
            }
        });
    if app.loading && app.programs.is_empty() {
        super::loading_skeleton(ui, "正在读取已安装程序…", 8);
        return;
    }
    if app.programs.is_empty() { empty_state(ui, "没有可迁移的已安装程序", "等「全部软件」读到本机程序后再来。"); return; }
    let migratable = app.programs.iter().filter(|p| !p.install_location.is_empty()).count();
    stats_row(ui, &[
        ("可迁移", migratable.to_string(), "有安装目录可评估".into(), false),
        ("高风险", "—".into(), "评估后显示高风险项".into(), true),
        ("不可迁移", "—".into(), "MSI、商店应用等会标为不可迁移".into(), false),
        ("可腾出 C 盘", "—".into(), "按已登记大小估算".into(), false),
    ]);
    steps(ui, &["可行性评估", "看迁移计划", "停服务与进程", "搬文件", "改引用并校验", "写进历史"], if app.migrate.assessment.is_some() { 1 } else { 0 });
    let q = app.migrate.query.trim().to_lowercase();
    let filtered: Vec<usize> = app.programs.iter().enumerate().filter(|(_, p)| {
        super::app_matches_filter(p, app.migrate.filter) && (q.is_empty() || p.name.to_lowercase().contains(&q) || p.publisher.to_lowercase().contains(&q) || p.install_location.to_lowercase().contains(&q))
    }).map(|(i, _)| i).collect();
    if app.migrate.program.is_empty() || !app.programs.iter().any(|p| p.name == app.migrate.program) {
        if let Some(&i) = filtered.first() { app.migrate.program = app.programs[i].name.clone(); }
        else if let Some(p) = app.programs.first() { app.migrate.program = p.name.clone(); }
    }
    let mut select_program: Option<String> = None;
    let mut assess_program: Option<String> = None;
    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
        ui.text_input(&mut app.migrate.query).w(420.0).placeholder("按名称、发布者、安装路径搜索").icon(IconName::Search).clearable();
        for (label, f, count) in [
            ("应用程序", 0u8, app.programs.iter().filter(|p| super::app_category(p) == 0).count()),
            ("系统组件", 1, app.programs.iter().filter(|p| super::app_category(p) == 1).count()),
            ("隐藏组件", 2, app.programs.iter().filter(|p| super::app_category(p) == 2).count()),
            ("商店应用", 3, app.programs.iter().filter(|p| super::app_category(p) == 3).count()),
            ("最近安装", 4, app.programs.iter().filter(|p| super::is_recent_install(p)).count()),
        ] {
            if chip_tab(ui, label, count, app.migrate.filter == f) { app.migrate.filter = f; }
        }
    });
    if let Some(paths) = ui.file_dialog_result("migrate_dir").map(|p| p.to_vec()) {
        if let Some(path) = paths.first() { app.migrate.target = path.to_string_lossy().to_string(); app.migrate.assessment = None; }
    }
    ui.row().w_fill().gap(14.0).items_start().children(|ui| {
        ui.column().w_fill().children(|ui| {
            list_panel(ui, "评估结果", &format!("共 {} 个程序 · 当前显示 {}", app.programs.len(), filtered.len()), |ui| {
                ui.scroll().w_fill().max_h(500.0).children(|ui| {
                    ui.column().w_fill().gap(0.0).children(|ui| {
                        for &i in &filtered {
                            let p = &app.programs[i];
                            let ass = app.migrate.assessment.as_ref().filter(|a| a.program.eq_ignore_ascii_case(&p.name));
                            let mut tags: Vec<(&str, Tone)> = Vec::new();
                            if let Some(a) = ass {
                                match a.feasibility { Feasibility::Ok => tags.push(("可迁移", Tone::Ok)), Feasibility::Risky => tags.push(("高风险", Tone::Warn)), Feasibility::Blocked => tags.push(("不可迁移", Tone::Danger)) };
                            }
                            if let Some(t) = prov_tone(p) { tags.push(t); }
                            let sub = format!("{} · {}", if p.install_location.is_empty() { "未登记安装目录" } else { &p.install_location },
                                ass.map(|a| if a.blockers.is_empty() { a.reasons.first().cloned().unwrap_or_else(|| "没有额外说明".into()) } else { a.blockers.join("；") }).unwrap_or_else(|| "点击「看计划」评估".into()));
                            let side = if p.name == app.migrate.program { Some(("已选中", Tone::Primary)) } else { None };
                            let (clicked, act) = soft_row_action(ui, &p.id, IconName::GitFork, &p.name, &tags, &sub, if p.version.is_empty() { "—" } else { &p.version }, false, side, Some("看计划"), p.name == app.migrate.program);
                            if clicked { select_program = Some(p.name.clone()); }
                            if act { select_program = Some(p.name.clone()); assess_program = Some(p.name.clone()); }
                        }
                    });
                });
            });
            callout(ui, "点「选择目录并应用」选好父目录后默认按原安装目录名追加并去重；目标目录非空时会要求确认覆盖；跨卷会完整保留目录结构、空目录、文件时间与属性，失败自动回滚。", false, false);
        });
        ui.column().w(392.0).children(|ui| {
            card(ui, "迁移计划", if app.migrate.program.is_empty() { "先在左侧选一个程序" } else { &app.migrate.program }, |ui| {
                ui.text("目标根目录").text_sm().muted();
                ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                    ui.text_input(&mut app.migrate.target).w_fill().placeholder("例如 D:\\Apps\\StackDeckMoved").icon(IconName::Folder);
                    if ui.button("选择目录…").outline().small().icon(IconName::FolderOpen).clicked() {
                        ui.show_file_dialog("migrate_dir", FileDialog::open_folder().title("选择迁移父目录"));
                    }
                });
                ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                    ui.checkbox(&mut app.migrate.keep_junction, "保留旧路径目录联结");
                });
                if let Some(a) = &app.migrate.assessment {
                    ui.separator();
                    kv(ui, "源目录", &a.source);
                    kv(ui, "目标目录", &a.target);
                    kv(ui, "目录大小", &stackcore::util::human_size(a.size));
                    kv(ui, "引用数量", &format!("{} 处引用，{} 个用户数据目录", a.references.len(), a.user_data.len()));
                    if !a.blockers.is_empty() {
                        callout(ui, &a.blockers.join("；"), false, true);
                    }
                    for r in &a.reasons { let line = format!("· {}", r); ui.text(super::wrap_long(&line)).text_size(12.0).muted().w_fill(); }
                    if a.target_non_empty { ui.checkbox(&mut app.migrate.overwrite, "目标目录非空，允许整体备份后覆盖"); }
                    if ui.button("开始迁移").primary().icon(IconName::GitFork).disabled(app.migrate.busy || !a.blockers.is_empty() || (a.target_non_empty && !app.migrate.overwrite)).clicked() {
                        app.migrate.busy = true; app.migrate.last_log.clear(); app.migrate.last_error = None; app.migrate.last_ok = None;
                        let name = app.migrate.program.clone(); let target = app.migrate.target.trim().to_string();
                        let keep = app.migrate.keep_junction; let over = app.migrate.overwrite;
                        crate::spawn_job(ui, &app.tx, move || migrate_worker(name, target, keep, over));
                    }
                } else {
                    ui.text("填好目标根目录后点左侧「看计划」或右上角「评估选中」。").text_sm().muted();
                }
                if app.migrate.busy { ui.row().gap(6.0).items_center().children(|ui| { let _ = ui.spinner(); ui.text("迁移处理中，请勿关闭程序…").text_sm().muted(); }); }
            });
            if let Some(err) = &app.migrate.last_error { callout(ui, err, false, true); }
            if !app.migrate.last_log.is_empty() || app.migrate.last_ok.is_some() {
                card(ui, "迁移日志", if app.migrate.last_ok == Some(true) { "已完成" } else { "失败" }, |ui| {
                    ui.scroll().w_fill().max_h(180.0).children(|ui| {
                        ui.column().w_fill().gap(2.0).children(|ui| { for line in &app.migrate.last_log { ui.text(super::wrap_long(line)).text_size(12.0).mono().selectable().w_fill(); } });
                    });
                });
            }
        });
    });
    if let Some(name) = select_program { app.migrate.program = name; app.migrate.assessment = None; }
    if let Some(_name) = assess_program {
        app.migrate.busy = true; app.migrate.assessment = None; app.migrate.last_error = None; app.migrate.last_log.clear();
        let name = app.migrate.program.clone(); let target = app.migrate.target.trim().to_string();
        crate::spawn_job(ui, &app.tx, move || match stackcore::migrate::assess(&name, &target) { Ok(a) => Msg::Assessment(Ok(a)), Err(e) => Msg::Assessment(Err(e)) });
    }
}

#[derive(Default)]
pub struct DriversState {
    pub busy: bool,
    pub tab: u8,
    pub query: String,
    pub pending_remove: Option<String>,
}

fn scan_worker() -> Msg {
    let scan = match stackcore::features::scan_drivers() { Ok(v) => v, Err(e) => return Msg::Drivers(Err(e)) };
    let packages = stackcore::features::driver_packages().unwrap_or_else(|_| serde_json::json!({"packages":[],"firmware":[]}));
    Msg::Drivers(Ok(serde_json::json!({"scan": scan, "packages": packages})))
}

pub fn drivers_ui(app: &mut AppState, ui: &mut Ui<'_>) {
    if app.drivers.is_null() && !app.drivers_page.busy {
        app.drivers_page.busy = true;
        crate::spawn_job(ui, &app.tx, scan_worker);
    }
    page_header(ui, "硬件这一层", "驱动与固件",
        "查看本机驱动、未内嵌签名和设备异常，管理第三方驱动包与固件设备。安装或卸载驱动前会先创建系统还原点。",
        |ui| {
            if ui.button("扫描硬件").primary().icon(IconName::Refresh).loading(app.drivers_page.busy).clicked() {
                app.drivers_page.busy = true; crate::spawn_job(ui, &app.tx, scan_worker);
            }
            if ui.button("安装驱动…").outline().icon(IconName::Plus).clicked() {
                ui.show_file_dialog("driver_inf", FileDialog::open_file().title("选择要安装的驱动 INF 文件").filter("驱动信息文件", &["inf"]));
            }
        });
    if let Some(paths) = ui.file_dialog_result("driver_inf").map(|p| p.to_vec()) {
        if let Some(path) = paths.first() {
            let path = path.to_string_lossy().to_string();
            app.drivers_page.busy = true;
            crate::spawn_job(ui, &app.tx, move || match stackcore::features::install_driver_package(&path) {
                Ok(v) => { app_notify_msg(v["message"].as_str().unwrap_or("驱动包安装完成").to_string()) }
                Err(e) => Msg::Done(Err(format!("安装驱动失败：{e}"))),
            });
        }
    }
    if app.drivers_page.busy && app.drivers.is_null() {
        super::loading_skeleton(ui, "正在扫描驱动并校验数字签名，约需几分钟…", 8);
        return;
    }
    if app.drivers.is_null() { empty_state(ui, "还没有驱动扫描结果", "点右上角「扫描硬件」开始。"); return; }
    let drivers = app.drivers["scan"]["drivers"].as_array().cloned().unwrap_or_default();
    let problems = app.drivers["scan"]["problems"].as_array().cloned().unwrap_or_default();
    let packages = app.drivers["packages"]["packages"].as_array().cloned().unwrap_or_default();
    let firmware = app.drivers["packages"]["firmware"].as_array().cloned().unwrap_or_default();
    let unsigned = drivers.iter().filter(|d| d["signed"].as_bool() != Some(true)).count();
    stats_row(ui, &[
        ("已安装驱动", drivers.len().to_string(), format!("其中 {} 个是厂商驱动包", packages.len()), false),
        ("未内嵌签名", unsigned.to_string(), "非微软 WHQL 或签名无效的驱动".into(), true),
        ("状态异常设备", problems.len().to_string(), "设备管理器有感叹号".into(), false),
        ("第三方驱动包", packages.len().to_string(), format!("固件设备 {} 个 · 点击查看清单", firmware.len()), false),
    ]);
    if unsigned > 0 { callout(ui, &format!("本地 {} 个驱动没有经过微软 WHQL 签名。升级它们需要谨慎确认，风险由你决定。", unsigned), false, true); }
    let n_all = drivers.len() + firmware.len() + packages.len();
    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
        ui.text_input(&mut app.drivers_page.query).w(420.0).placeholder("搜设备名、厂商或驱动文件").icon(IconName::Search).clearable();
        for (label, tab, count) in [("全部", 0u8, n_all), ("驱动", 1, drivers.len()), ("固件", 2, firmware.len()), ("驱动包", 3, packages.len()), ("缺驱动", 5, problems.len()), ("未内嵌签名", 4, unsigned)] {
            if chip_tab(ui, label, count, app.drivers_page.tab == tab) { app.drivers_page.tab = tab; }
        }
        ui.spacer();
    });
    let q = app.drivers_page.query.trim().to_lowercase();
    let mut remove_pkg: Option<String> = None;
    list_toolbar_panel(ui, &format!("显示 {} 项，需要处理的排在最前", match app.drivers_page.tab { 1 | 4 => drivers.len(), 2 => firmware.len(), 3 => packages.len(), 5 => problems.len(), _ => n_all }), "按设备类别", |ui| {
        ui.scroll().w_fill().max_h(520.0).children(|ui| {
            ui.column().w_fill().gap(0.0).children(|ui| {
                if app.drivers_page.tab == 0 || app.drivers_page.tab == 1 || app.drivers_page.tab == 4 {
                    for (i, d) in drivers.iter().enumerate() {
                        if app.drivers_page.tab == 4 && d["signed"].as_bool() == Some(true) { continue; }
                        let name = d["name"].as_str().unwrap_or("—").to_string();
                        let provider = d["provider"].as_str().unwrap_or("—").to_string();
                        let class = d["class"].as_str().unwrap_or("—").to_string();
                        let ver = d["version"].as_str().unwrap_or("—").to_string();
                        let date = d["date"].as_str().unwrap_or("").to_string();
                        if !q.is_empty() && !name.to_lowercase().contains(&q) && !provider.to_lowercase().contains(&q) && !class.to_lowercase().contains(&q) { continue; }
                        let signed = d["signed"].as_bool() == Some(true);
                        let tags = vec![(class.as_str(), Tone::Neutral), if signed { ("内嵌签名", Tone::Ok) } else { ("未内嵌签名", Tone::Warn) }];
                        let sub = format!("{} · {} · {}", provider, ver, if date.is_empty() { "日期未知".to_string() } else { date.chars().take(10).collect() });
                        let _ = soft_row(ui, format!("drv-{}", i), IconName::Cpu, &name, &tags, &sub, &ver, false, Some(if signed { ("正常", Tone::Ok) } else { ("需确认", Tone::Warn) }), false);
                    }
                }
                if app.drivers_page.tab == 0 || app.drivers_page.tab == 2 {
                    for (i, f) in firmware.iter().enumerate() {
                        let name = f["name"].as_str().unwrap_or("—").to_string();
                        let status = f["status"].as_str().unwrap_or("Unknown").to_string();
                        let inst = f["instance"].as_str().unwrap_or("").to_string();
                        if !q.is_empty() && !name.to_lowercase().contains(&q) && !inst.to_lowercase().contains(&q) { continue; }
                        let _ = soft_row(ui, format!("fw-{}", i), IconName::HardDrive, &name, &[("固件", Tone::Neutral)], &inst, &status, false, Some((if status == "OK" { "正常" } else { "需处理" }, if status == "OK" { Tone::Ok } else { Tone::Warn })), false);
                    }
                }
                if app.drivers_page.tab == 5 {
                    for (i, p) in problems.iter().enumerate() {
                        let name = p["name"].as_str().unwrap_or("—").to_string();
                        let status = p["status"].as_str().unwrap_or("—").to_string();
                        let class = p["class"].as_str().unwrap_or("—").to_string();
                        let inst = p["instance"].as_str().unwrap_or("").to_string();
                        if !q.is_empty() && !name.to_lowercase().contains(&q) && !inst.to_lowercase().contains(&q) { continue; }
                        let _ = soft_row(ui, format!("prob-{}", i), IconName::Warning, &name, &[("缺驱动", Tone::Warn), (class.as_str(), Tone::Neutral)], &inst, &status, false, Some(("需处理", Tone::Warn)), false);
                    }
                }
                if app.drivers_page.tab == 0 || app.drivers_page.tab == 3 {
                    for (i, p) in packages.iter().enumerate() {
                        let published = p["published"].as_str().unwrap_or("—").to_string();
                        let original = p["original"].as_str().unwrap_or("—").to_string();
                        let provider = p["provider"].as_str().unwrap_or("—").to_string();
                        let class = p["class"].as_str().unwrap_or("—").to_string();
                        if !q.is_empty() && !original.to_lowercase().contains(&q) && !provider.to_lowercase().contains(&q) && !published.to_lowercase().contains(&q) { continue; }
                        let sub = format!("{} · {} · {} · {}", published, provider, class, p["version"].as_str().unwrap_or("—"));
                        let (_, act) = soft_row_action(ui, format!("pkg-{}", i), IconName::Package, &original, &[("驱动包", Tone::Msi)], &sub, &published, false, None, Some("卸载"), false);
                        if act { remove_pkg = Some(published.clone()); }
                    }
                }
            });
        });
    });
    if let Some(published) = remove_pkg {
        app.drivers_page.pending_remove = Some(published);
        ui.open_dialog("driver_remove");
    }
    if let Some(published) = app.drivers_page.pending_remove.clone() {
        if ui.alert_dialog("driver_remove", format!("卸载驱动包 {}？", published))
            .description("会先创建系统还原点，再调用 pnputil 删除驱动包并卸载设备绑定；使用它的设备可能提示重启。")
            .confirm("卸载").danger().confirmed()
        {
            app.drivers_page.busy = true;
            app.drivers_page.pending_remove = None;
            crate::spawn_job(ui, &app.tx, move || match stackcore::features::uninstall_driver_package(&published) {
                Ok(v) => Msg::Done(Ok(v["message"].as_str().unwrap_or("驱动包已卸载").to_string())),
                Err(e) => Msg::Done(Err(format!("卸载驱动包失败：{e}"))),
            });
        }
    }
}

fn app_notify_msg(text: String) -> Msg { Msg::Done(Ok(text)) }