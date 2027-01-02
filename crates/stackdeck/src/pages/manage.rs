use cpui::{Color, FileDialog, IconName, Style, Ui};
use serde_json::Value;
use stackcore::migrate::{Assessment, Feasibility, MigrateOptions, MigrateProgress, MigrateResult};
use stackcore::model::Program;
use stackcore::store;
use stackcore::uninstall::{self, Residual};

use crate::{AppState, Msg};
use super::{Tone, page_header, stats_row, panel, card, list_panel, list_toolbar_panel, detail_panel, empty_state, callout, chip_tab, soft_row, soft_row_action, tag, kv, steps, version_chip};

#[derive(Default)]
pub struct UninstallState {
    pub query: String,
    pub select: Option<String>,
    pub filter: u8,
    pub busy: bool,
    pub residuals: Vec<Residual>,
    pub residual_checked: Vec<bool>,
    pub residual_program_id: String,
    pub residual_program: Option<Program>,
    /// 卸载前确认框对应的程序 id；pending_silent 区分静默卸载与官方窗口。
    pub pending_confirm: Option<String>,
    pub pending_silent: bool,
    /// 强制删除确认框对应的程序 id。
    pub pending_force: Option<String>,
    /// 残留扫描完成后请求打开一次残留确认对话框。
    pub residual_dialog: bool,
}

impl UninstallState {
    pub fn on_residuals(&mut self, r: Result<Vec<Residual>, String>) {
        match r {
            Ok(list) => {
                self.residual_checked = list.iter().map(|x| !matches!(x.confidence, stackcore::uninstall::Confidence::Guessed)).collect();
                self.residual_dialog = !list.is_empty();
                self.residuals = list;
            }
            Err(_) => { self.residuals.clear(); self.residual_checked.clear(); self.residual_dialog = false; }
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

fn block_title(ui: &mut Ui<'_>, text: &str) {
    ui.text(text).text_size(12.0).font_semibold().muted();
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

fn is_unsafe_force_path(path: &str) -> bool {
    let p = path.trim().trim_end_matches(['\\', '/']);
    let lower = p.to_lowercase();
    let b = p.as_bytes();
    if (b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':') || lower.is_empty() { return true; }
    let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()).to_lowercase();
    let sys_root = sys_root.trim_end_matches(['\\', '/']);
    if lower == sys_root || lower == "c:\\windows" || lower == "c:\\program files" || lower == "c:\\program files (x86)" || lower == "c:\\users" { return true; }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        if lower == profile.trim_end_matches(['\\', '/']).to_lowercase() { return true; }
    }
    false
}

/// 没有官方卸载流程时的强制删除：结束占用进程 → 还原点 → 把追踪/登记命中的文件与目录移入待删区 → 移除卸载登记。
fn force_delete_worker(p: Program, restore_first: bool) -> Msg {
    let killed = uninstall::kill_processes_using(&p.install_location);
    let restore_note = if restore_first {
        match stackcore::features::restore_point(&format!("StackDeck 强制删除 {} 前备份", p.name)) {
            Ok(m) => m,
            Err(e) => return Msg::Done(Err(format!("未能创建还原点，未删除 {}：{e}", p.name))),
        }
    } else { "未要求创建还原点".into() };
    let residuals = uninstall::scan_residual(&p);
    let date = stackcore::util::now_unix().to_string();
    let mut moved: Vec<(String, String)> = Vec::new();
    let mut cleaned: Vec<String> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    for item in &residuals {
        if matches!(item.confidence, stackcore::uninstall::Confidence::Guessed) {
            skipped.push(format!("{}（规则猜测项，不自动删除）", item.path));
            continue;
        }
        if !matches!(item.kind.as_str(), "file" | "dir") {
            skipped.push(format!("{}（{} 暂不自动删除）", item.path, item.kind));
            continue;
        }
        if is_unsafe_force_path(&item.path) {
            skipped.push(format!("{}（系统或磁盘根目录，拒绝删除）", item.path));
            continue;
        }
        match uninstall::quarantine(item, &date) {
            Ok(undos) => {
                for u in undos { if let uninstall::UndoItem::Moved { from, to } = u { moved.push((from, to)); } }
                cleaned.push(item.path.clone());
            }
            Err(e) => skipped.push(format!("{}：{e}", item.path)),
        }
    }
    let mut entry_removed = false;
    if !p.registry_key.is_empty() && uninstall::remove_entry(&p).is_ok() { entry_removed = true; }
    stackcore::inventory::invalidate_cache();
    let now = stackcore::util::now_unix();
    let mut db = store::load();
    store::add_history(&mut db, store::HistoryEntry {
        id: format!("h-{now}-force-delete"),
        created: now,
        title: format!("强制删除 {}", p.name),
        action: "uninstall".into(),
        program: p.name.clone(),
        result: if skipped.is_empty() && !cleaned.is_empty() { "ok".into() } else { "warn".into() },
        detail: format!("结束 {} 个占用进程 · 还原点：{} · 移入待删区 {} 项{} · 移除卸载登记：{}", killed.len(), restore_note, cleaned.len(), if skipped.is_empty() { String::new() } else { format!(" · 跳过：{}", skipped.join("；")) }, if entry_removed { "是" } else { "否" }),
        undo: if moved.is_empty() { None } else { Some(store::UndoSnapshot { moved, regs: Vec::new(), created_dirs: Vec::new(), old_version: String::new(), rollback_asset: String::new() }) },
        rollback_state: if cleaned.is_empty() { "none".into() } else { "available".into() },
    });
    let _ = store::save(&db);
    if cleaned.is_empty() {
        Msg::Done(Err(format!("{} 没有可删除的目录或残留项{}", p.name, if skipped.is_empty() { String::new() } else { format!("：{}", skipped.join("；")) })))
    } else {
        Msg::Done(Ok(format!("已强制删除 {}：移入待删区 {} 项{}", p.name, cleaned.len(), if skipped.is_empty() { String::new() } else { format!("，跳过 {} 项", skipped.len()) })))
    }
}

fn start_scan_residual(app: &mut AppState, ui: &mut Ui<'_>, p: Program) {
    app.uninstall.busy = true;
    app.uninstall.residual_dialog = false;
    app.uninstall.residual_program_id = p.id.clone();
    app.uninstall.residual_program = Some(p.clone());
    app.uninstall.residuals.clear();
    app.uninstall.residual_checked.clear();
    crate::spawn_job(ui, &app.tx, move || Msg::Residuals(Ok(uninstall::scan_residual(&p))));
}

fn start_uninstall(app: &mut AppState, ui: &mut Ui<'_>, p: Program, silent: bool) {
    app.uninstall.busy = true;
    app.uninstall.residual_dialog = false;
    app.uninstall.residual_program_id = p.id.clone();
    app.uninstall.residual_program = Some(p.clone());
    app.uninstall.residuals.clear();
    app.uninstall.residual_checked.clear();
    crate::spawn_job(ui, &app.tx, move || do_uninstall(p, silent));
}

/// 卸载列表行：程序名占满剩余宽度并截断，标签保持固定单行，长名称不会把标签挤到换行。
fn uninstall_row(ui: &mut Ui<'_>, key: &str, title: &str, tags: &[(&str, Tone)], sub: &str, version: &str, side_tag: Option<(&str, Tone)>, active: bool) -> bool {
    let t = ui.theme();
    let row_bg = if active { if t.is_dark() { Color::hex(0x122C23) } else { Color::hex(0xEFF8F4) } } else { t.surface };
    let hover_bg = if t.is_dark() { Color::hex(0x14211C) } else { Color::hex(0xF8FBFA) };
    let bar = if active { super::signal_ink(&t) } else { row_bg };
    let (icon_bg, icon_fg, icon_border) = if active {
        (super::signal_soft(&t), super::signal_ink(&t), super::signal_border_soft(&t))
    } else { (super::surface3(&t), super::ink2(&t), super::row_line(&t)) };
    let clicked = ui.key(key, |ui| {
        let outer = Style::row().w_fill().gap(0.0).items_stretch().bg(row_bg);
        let (_, resp) = ui.container(outer).hover(move |s| s.bg(if active { row_bg } else { hover_bg })).children_with_response(|ui| {
            ui.container(Style::row().w(2.0).self_stretch().bg(bar));
            ui.row().w_fill().gap(11.0).items_center().pl(12.0).pr(14.0).py(9.0).children(|ui| {
                ui.container(Style::row().w(32.0).h(32.0).center().rounded(8.0).bg(icon_bg).border(1.0, icon_border))
                    .children(|ui| { let _ = ui.icon(IconName::Cube).size(18.0).text_color(icon_fg); });
                ui.column().w_fill().gap(0.0).children(|ui| {
                    ui.row().w_fill().gap(7.0).items_center().children(|ui| {
                        ui.text(title).font_semibold().text_size(13.0).truncate().w_fill();
                        for (text, tone) in tags { tag(ui, *text, *tone); }
                    });
                    if !sub.is_empty() {
                        ui.container(Style::row().w_fill().pt(2.0)).children(|ui| {
                            ui.text(sub).text_size(12.0).muted().truncate().w_fill();
                        });
                    }
                });
                ui.column().gap(4.0).items_end().children(|ui| {
                    if !version.is_empty() { version_chip(ui, version, false); }
                    if let Some((text, tone)) = side_tag { tag(ui, text, tone); }
                });
                let _ = ui.icon(IconName::ChevronRight).size(14.0).text_color(t.border_strong);
            });
        });
        resp.clicked()
    });
    ui.container(Style::row().w_fill().h(1.0).bg(super::row_line(&t)));
    clicked
}

pub fn uninstall_ui(app: &mut AppState, ui: &mut Ui<'_>) {
    let header_program = app.uninstall.select.as_ref()
        .and_then(|id| app.programs.iter().find(|x| x.id == *id))
        .or_else(|| app.programs.first())
        .cloned();
    page_header(ui, "卸载引擎", "卸载与残留",
        "先调用程序登记的卸载器，卸载后结合追踪记录和快照比对列出残留，逐条标明来源再清理。",
        |ui| {
            if ui.button("重新扫描残留").outline().icon(IconName::Refresh).disabled(app.uninstall.busy).clicked() {
                if let Some(p) = header_program.clone() { start_scan_residual(app, ui, p); }
                else { app.notify("先选中一个程序", true); }
            }
            if ui.button("强制删除").danger().icon(IconName::Trash).disabled(app.uninstall.busy).clicked() {
                if let Some(p) = header_program.clone() {
                    app.uninstall.pending_force = Some(p.id.clone());
                    ui.open_dialog("force_delete");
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
    let mut open_residuals_now = false;
    let has_residuals = !app.uninstall.residuals.is_empty();
    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
        ui.container(cpui::Style::row().w(420.0)).children(|ui| {
            let search = ui.text_input(&mut app.uninstall.query).w_fill().placeholder("按名称、发布者、安装路径搜索").icon(IconName::Search).clearable().response();
            if app.focus_search { app.focus_search = false; ui.focus(&search); }
            if app.uninstall.query.is_empty() && !search.focused() { crate::search_kbd(ui); }
        });
        for (label, f) in [("全部", 0u8), ("有卸载器", 1), ("已追踪", 2), ("未追踪", 3)] {
            if chip_tab(ui, label, count_filter(f), app.uninstall.filter == f) { app.uninstall.filter = f; }
        }
        ui.spacer();
        if app.uninstall.busy { let _ = ui.spinner(); ui.text("正在处理…").text_sm().muted(); }
        if has_residuals && ui.button("查看残留结果").outline().small().clicked() { open_residuals_now = true; }
    });
    if open_residuals_now { ui.open_dialog("uninstall_residuals"); }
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
                            if uninstall_row(ui, &p.id, &p.name, &tags, &sub, if p.version.is_empty() { "—" } else { &p.version }, Some(side), selected.as_deref() == Some(p.id.as_str())) {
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
                if !p.uninstall_string.is_empty() { tags.push(("有卸载命令", Tone::Ok)); }
                detail_panel(ui, IconName::Trash, &p.name, &pub_line, &tags, |ui| {
                    if ui.button("静默卸载").danger().icon(IconName::Trash).disabled(app.uninstall.busy || p.uninstall_string.is_empty()).clicked() { action_uninstall = true; }
                    if ui.button("显示卸载窗口").outline().icon(IconName::WindowMaximize).disabled(app.uninstall.busy || p.uninstall_string.is_empty()).clicked() { action_window = true; }
                    if ui.button("扫描残留").outline().icon(IconName::FileSearch).disabled(app.uninstall.busy).clicked() { action_scan = true; }
                }, |ui| {
                    block_title(ui, "登记信息");
                    kv(ui, "安装目录", if p.install_location.is_empty() { "未登记" } else { &p.install_location });
                    kv(ui, "卸载命令", if p.uninstall_string.is_empty() { "未登记" } else { &p.uninstall_string });
                    kv(ui, "静默卸载", if p.quiet_uninstall_string.is_empty() { "未登记（将走交互式）" } else { &p.quiet_uninstall_string });
                    kv(ui, "注册表项", if p.registry_key.is_empty() { "—" } else { &p.registry_key });
                    block_title(ui, "残留检查");
                    ui.text("选择「扫描残留」检查追踪记录与登记路径；清理前会移入隔离区，可在历史里恢复。").text_size(12.0).muted();
                });
            } else {
                panel(ui, "", "", |ui| empty_state(ui, "还没有选中程序", "在左侧点一行查看卸载信息。"));
            }
        });
    });
    app.uninstall.select = selected;
    if let Some(p) = selected_program.clone() {
        if action_uninstall {
            app.uninstall.pending_confirm = Some(p.id.clone());
            app.uninstall.pending_silent = true;
            ui.open_dialog("uninstall_confirm");
        } else if action_window {
            app.uninstall.pending_confirm = Some(p.id.clone());
            app.uninstall.pending_silent = false;
            ui.open_dialog("uninstall_confirm");
        }
        if action_scan { start_scan_residual(app, ui, p); }
    }

    // 卸载前确认对话框
    if let Some(pid) = app.uninstall.pending_confirm.clone() {
        if let Some(p) = app.programs.iter().find(|x| x.id == pid).cloned() {
            let silent = app.uninstall.pending_silent;
            let path = if p.install_location.is_empty() { "安装目录未登记".to_string() } else { p.install_location.clone() };
            let size = if p.size_kb > 0 { stackcore::util::human_size(p.size_kb * 1024) } else { "大小未登记".into() };
            let desc = format!("先跑官方卸载程序，卸载后按追踪记录和快照比对清理残留。\n{} · {}\n{}；卸载前会创建系统还原点（可在设置中关闭），过程可能需要管理员权限。", path, size, if silent { "本次为静默卸载，执行中请不要关闭 StackDeck" } else { "本次会打开官方卸载窗口，请按向导操作" });
            let confirmed = ui.alert_dialog("uninstall_confirm", format!("卸载 {}？", p.name))
                .description(desc)
                .cancel("取消")
                .confirm("卸载")
                .danger()
                .confirmed();
            if confirmed {
                app.uninstall.pending_confirm = None;
                start_uninstall(app, ui, p, silent);
            } else if ui.dialog_dismissed("uninstall_confirm") {
                app.uninstall.pending_confirm = None;
            }
        } else { app.uninstall.pending_confirm = None; }
    }

    // 强制删除确认对话框
    if let Some(pid) = app.uninstall.pending_force.clone() {
        if let Some(p) = app.programs.iter().find(|x| x.id == pid).cloned() {
            let path = if p.install_location.is_empty() { "安装目录未登记".to_string() } else { p.install_location.clone() };
            let desc = format!("它没有可用的官方卸载流程，只能按追踪记录和登记路径硬删。删错了可能要重装系统组件。\n删除前会先创建系统还原点、结束占用进程，把安装目录和已确认残留移入待删区（保留 {} 天，可从历史恢复），并移除卸载登记。\n{}", app.db.settings.quarantine_days, path);
            let confirmed = ui.alert_dialog("force_delete", format!("强制删除“{}”？", p.name))
                .description(desc)
                .cancel("取消")
                .confirm("创建还原点并删除")
                .danger()
                .confirmed();
            if confirmed {
                app.uninstall.busy = true;
                app.uninstall.residual_program_id = p.id.clone();
                app.uninstall.residual_program = Some(p.clone());
                app.uninstall.residuals.clear();
                app.uninstall.residual_checked.clear();
                app.uninstall.pending_force = None;
                app.uninstall.residual_dialog = false;
                let p2 = p.clone();
                crate::spawn_job(ui, &app.tx, move || force_delete_worker(p2, true));
            } else if ui.dialog_dismissed("force_delete") {
                app.uninstall.pending_force = None;
            }
        } else { app.uninstall.pending_force = None; }
    }

    // 残留确认对话框
    if app.uninstall.residual_dialog {
        app.uninstall.residual_dialog = false;
        ui.open_dialog("uninstall_residuals");
    }
    if !app.uninstall.residuals.is_empty() {
        let residuals = app.uninstall.residuals.clone();
        let total: u64 = residuals.iter().map(|r| r.size).sum();
        let program_name = app.uninstall.residual_program.as_ref().map(|p| p.name.clone())
            .or_else(|| app.programs.iter().find(|p| p.id == app.uninstall.residual_program_id).map(|p| p.name.clone()))
            .unwrap_or_else(|| "该程序".into());
        let traced = app.uninstall.residual_program.as_ref().map(|p| p.traced)
            .or_else(|| app.programs.iter().find(|p| p.id == app.uninstall.residual_program_id).map(|p| p.traced));
        let busy = app.uninstall.busy;
        let title = if total > 0 { format!("{} 还有 {} 没清掉", program_name, stackcore::util::human_size(total)) }
            else { format!("{} 的残留确认", program_name) };
        let mut checked = app.uninstall.residual_checked.clone();
        let dialog_result = ui.dialog("uninstall_residuals").title(title).children(|ui| {
            let mut action: u8 = 0;
            ui.text(format!("共 {} 项残留{}。下面这些是扫描判断的残留，默认只勾选追踪与推导命中的项目。", residuals.len(), if total > 0 { format!("，合计 {}", stackcore::util::human_size(total)) } else { String::new() })).text_size(12.0).muted().w_fill();
            if traced == Some(false) {
                callout(ui, "这个程序没有安装追踪记录，残留是按规则猜的。你确认过的部分才会删。", false, true);
            }
            ui.scroll().w_fill().max_h(260.0).children(|ui| {
                ui.column().w_fill().gap(4.0).children(|ui| {
                    for (i, r) in residuals.iter().enumerate() {
                        ui.key(&r.id, |ui| {
                            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                                if let Some(flag) = checked.get_mut(i) { let _ = ui.checkbox(flag, ""); }
                                tag(ui, r.kind.clone(), Tone::Neutral);
                                tag(ui, confidence_text(&r.confidence), if matches!(r.confidence, stackcore::uninstall::Confidence::Guessed) { Tone::Warn } else { Tone::Ok });
                                ui.column().w_fill().gap(0.0).children(|ui| {
                                    ui.text(super::wrap_long(&r.path)).text_sm().selectable().w_fill();
                                    let reason = if r.reason.is_empty() { confidence_text(&r.confidence).to_string() } else { r.reason.clone() };
                                    ui.text(format!("{} · {}", reason, if r.size > 0 { stackcore::util::human_size(r.size) } else { "无文件大小".into() })).text_size(11.0).muted();
                                });
                            });
                        });
                    }
                });
            });
            ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                if ui.button("全部保留").outline().small().clicked() { action = 1; }
                ui.spacer();
                if ui.button("稍后再说").outline().small().clicked() { action = 2; }
                if ui.button("删除勾选的").primary().small().disabled(busy).clicked() { action = 3; }
            });
            action
        });
        app.uninstall.residual_checked = checked.clone();
        if let Some(action) = dialog_result {
            match action {
                1 => {
                    ui.close_dialog("uninstall_residuals");
                    app.uninstall.residuals.clear();
                    app.uninstall.residual_checked.clear();
                    app.notify("已保留全部残留，未删除任何项目", false);
                }
                2 => { ui.close_dialog("uninstall_residuals"); }
                3 => {
                    let ids: Vec<String> = residuals.iter().zip(checked.iter()).filter(|(_, c)| **c).map(|(r, _)| r.id.clone()).collect();
                    if ids.is_empty() {
                        app.notify("没有勾选任何残留项，未删除", true);
                    } else {
                        ui.close_dialog("uninstall_residuals");
                        app.uninstall.busy = true;
                        app.uninstall.residuals.clear();
                        app.uninstall.residual_checked.clear();
                        if let Some(p) = app.uninstall.residual_program.clone() {
                            crate::spawn_job(ui, &app.tx, move || match stackcore::features::cleanup_residuals_for(&p, ids) {
                                Ok(v) => {
                                    let cleaned = v["cleaned"].as_array().map(|a| a.len()).unwrap_or(0);
                                    let skipped = v["skipped"].as_array().map(|a| a.len()).unwrap_or(0);
                                    if v["ok"].as_bool() == Some(true) {
                                        Msg::Done(Ok(format!("已清理残留：{} 项{}", cleaned, if skipped > 0 { format!("，跳过 {} 项", skipped) } else { String::new() })))
                                    } else { Msg::Done(Err(format!("清理残留失败：{}", v["error"].as_str().unwrap_or("没有可清理项")))) }
                                }
                                Err(e) => Msg::Done(Err(format!("清理残留失败：{e}"))),
                            });
                        } else {
                            let pid = app.uninstall.residual_program_id.clone();
                            crate::spawn_job(ui, &app.tx, move || match stackcore::features::cleanup_residuals(&pid, ids) {
                                Ok(v) => {
                                    let cleaned = v["cleaned"].as_array().map(|a| a.len()).unwrap_or(0);
                                    let skipped = v["skipped"].as_array().map(|a| a.len()).unwrap_or(0);
                                    if v["ok"].as_bool() == Some(true) {
                                        Msg::Done(Ok(format!("已清理残留：{} 项{}", cleaned, if skipped > 0 { format!("，跳过 {} 项", skipped) } else { String::new() })))
                                    } else { Msg::Done(Err(format!("清理残留失败：{}", v["error"].as_str().unwrap_or("没有可清理项")))) }
                                }
                                Err(e) => Msg::Done(Err(format!("清理残留失败：{e}"))),
                            });
                        }
                    }
                }
                _ => {}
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
    /// 默认开启：选择父目录时追加原安装目录末级名称；关闭时按程序名生成目录。
    pub use_orig_name: bool,
    /// 迁移前确认对话框对应的程序名。
    pub pending_confirm: Option<String>,
    /// 已弹过「迁移不可行」对话框的评估指纹（程序|目标|阻断原因），避免同一评估反复弹窗。
    pub blocked_shown: Option<String>,
    /// 迁移执行进度：是否在跑、百分比、当前阶段与步骤文本、步骤日志、阶段序号/总数。
    pub running: bool,
    pub percent: u32,
    pub stage: String,
    pub step_text: String,
    pub step_index: u32,
    pub step_total: u32,
    pub steps: Vec<String>,
    /// 最近一次迁移结果（成功摘要或失败回滚信息），弹窗关闭后清空。
    pub result: Option<MigrateResult>,
}

impl Default for MigrateState {
    fn default() -> Self {
        Self {
            program: String::new(),
            target: String::new(),
            query: String::new(),
            filter: 0,
            busy: false,
            assessment: None,
            keep_junction: false,
            overwrite: false,
            last_log: Vec::new(),
            last_error: None,
            last_ok: None,
            use_orig_name: true,
            pending_confirm: None,
            blocked_shown: None,
            running: false,
            percent: 0,
            stage: String::new(),
            step_text: String::new(),
            step_index: 0,
            step_total: 0,
            steps: Vec::new(),
            result: None,
        }
    }
}

impl MigrateState {
    pub fn on_assessment(&mut self, r: Result<Assessment, String>) {
        match r { Ok(a) => { self.last_error = None; self.assessment = Some(a); } Err(e) => { self.assessment = None; self.last_error = Some(e); } }
    }

    /// 开始一次迁移：清空上一轮结果，进入“正在迁移”状态。
    pub fn start_migration(&mut self) {
        self.running = true;
        self.percent = 0;
        self.stage = "准备迁移".into();
        self.step_text = "正在重新核对迁移计划".into();
        self.step_index = 1;
        self.step_total = MIGRATE_STEP_TOTAL;
        self.steps.clear();
        self.result = None;
    }

    /// 收到 worker 回调的进度：更新当前阶段/百分比/步骤文本并记录步骤日志。
    pub fn on_progress(&mut self, p: MigrateProgress) {
        let stage_changed = self.stage != p.stage;
        if stage_changed {
            self.stage = p.stage.clone();
            let (idx, total) = migrate_stage_position(&p.stage);
            if idx > 0 {
                self.step_index = idx;
                self.step_total = total;
            } else if self.step_total == 0 {
                self.step_total = MIGRATE_STEP_TOTAL;
            }
        }
        self.running = true;
        self.percent = p.percent.min(100);
        self.step_text = p.detail.clone();
        // 复制文件阶段每个文件都会回调：只在阶段切换时记一行，避免日志刷屏。
        // 其余阶段逐条记录，同一行连续重复时跳过。
        let line = if p.detail.trim().is_empty() { p.stage.clone() } else { p.detail.clone() };
        let same_as_last = self.steps.last().map(|x| x == &line).unwrap_or(false);
        if !same_as_last && (stage_changed || p.stage != "复制文件") {
            self.steps.push(line);
        }
    }

    /// 迁移成功结束：进度收口到 100%。
    pub fn mark_done(&mut self) {
        self.running = false;
        self.percent = 100;
        self.stage = "完成".into();
        self.step_text.clear();
        if self.step_total > 0 { self.step_index = self.step_total; }
    }

    /// 迁移失败结束：保留失败时的进度百分比，记录失败阶段与原因。
    pub fn mark_failed(&mut self, error: Option<&str>) {
        self.running = false;
        self.stage = "失败".into();
        if let Some(e) = error { self.step_text = e.to_string(); }
    }
}

const MIGRATE_STEP_TOTAL: u32 = 7;

/// 把 migrate 回调里的阶段名映射为「阶段序号 / 总阶段数」。
fn migrate_stage_position(stage: &str) -> (u32, u32) {
    let idx = match stage {
        "准备迁移" => 1,
        "检查目录" => 2,
        "备份目标" | "复制文件" | "移动文件" | "校验文件" => 3,
        "改写引用" => 4,
        "保留用户数据" => 5,
        "创建联结" => 6,
        "核对结果" => 7,
        _ => 0,
    };
    if idx == 0 { (0, 0) } else { (idx, MIGRATE_STEP_TOTAL) }
}

fn migrate_worker(tx: std::sync::mpsc::Sender<Msg>, waker: cpui::Waker, name: String, target: String, keep_junction: bool, overwrite: bool) -> Msg {
    let send_progress = |p: MigrateProgress| {
        let _ = tx.send(Msg::MigrationProgress(p));
        waker.wake();
    };
    send_progress(MigrateProgress::new(1, "准备迁移", "重新评估源目录与目标目录"));
    let a = match stackcore::migrate::assess(&name, &target) { Ok(a) => a, Err(e) => return Msg::Migration(Err(e)) };
    if !a.blockers.is_empty() { return Msg::Migration(Err(a.blockers.join("；"))); }
    send_progress(MigrateProgress::new(2, "准备迁移", "检查并结束占用进程"));
    let killed = uninstall::kill_processes_using(&a.source);
    if !killed.is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(400));
        send_progress(MigrateProgress::new(3, "准备迁移", format!("已结束 {} 个占用进程（PID：{}）", killed.len(), killed.join(", "))));
    }
    let opts = MigrateOptions { keep_junction, overwrite };
    // 进度回调可能每复制一个文件触发一次：节流到阶段切换或 50ms 一次，避免消息刷屏拖慢界面。
    let mut last_stage = String::new();
    let mut last_sent_at: Option<std::time::Instant> = None;
    let mut progress_cb = |p: MigrateProgress| {
        let now = std::time::Instant::now();
        let stage_changed = p.stage != last_stage;
        let due = last_sent_at.map(|t| now.duration_since(t) >= std::time::Duration::from_millis(50)).unwrap_or(true);
        if stage_changed || due {
            last_stage = p.stage.clone();
            last_sent_at = Some(now);
            let _ = tx.send(Msg::MigrationProgress(p));
            waker.wake();
        }
    };
    let mut r = stackcore::migrate::execute_with_progress(&a, &opts, &mut progress_cb);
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

fn original_folder_name(install_location: &str) -> Option<String> {
    let trimmed = install_location.trim().trim_end_matches(['\\', '/']);
    let name = trimmed.rsplit(['\\', '/']).next().unwrap_or("").trim();
    if name.is_empty() { None } else { Some(name.to_string()) }
}

fn migrate_folder_name(p: &Program, use_orig: bool) -> String {
    if use_orig { original_folder_name(&p.install_location).unwrap_or_else(|| p.name.clone()) } else { p.name.clone() }
}

fn resolve_migrate_target(p: &Program, raw: &str, use_orig: bool) -> Result<String, String> {
    let folder = migrate_folder_name(p, use_orig);
    stackcore::migrate::normalize_target_path_with_folder(&folder, raw).map(|(t, _created, _folder)| t)
}

fn start_assess_target(app: &mut AppState, ui: &mut Ui<'_>, name: String, target: String) {
    app.migrate.busy = true;
    app.migrate.assessment = None;
    app.migrate.last_error = None;
    app.migrate.last_log.clear();
    crate::spawn_job(ui, &app.tx, move || match stackcore::migrate::assess(&name, &target) {
        Ok(a) => Msg::Assessment(Ok(a)),
        Err(e) => Msg::Assessment(Err(e)),
    });
}

fn begin_assess(app: &mut AppState, ui: &mut Ui<'_>, p: Program) {
    let raw = app.migrate.target.trim().to_string();
    match resolve_migrate_target(&p, &raw, app.migrate.use_orig_name) {
        Ok(target) => {
            app.migrate.target = target.clone();
            app.migrate.program = p.name.clone();
            start_assess_target(app, ui, p.name, target);
        }
        Err(e) => { app.migrate.assessment = None; app.migrate.last_error = Some(e); }
    }
}

fn begin_migrate(app: &mut AppState, ui: &mut Ui<'_>, name: String, target: String, keep_junction: bool, overwrite: bool) {
    app.migrate.busy = true;
    app.migrate.last_log.clear();
    app.migrate.last_error = None;
    app.migrate.last_ok = None;
    app.migrate.start_migration();
    ui.open_dialog("migrate_progress");
    let tx = app.tx.clone();
    let waker = ui.waker();
    crate::spawn_job(ui, &app.tx, move || migrate_worker(tx, waker, name, target, keep_junction, overwrite));
}

fn reference_summary(assessment: Option<&Assessment>) -> String {
    let Some(a) = assessment else { return "评估后显示将改写的引用".into(); };
    if a.references.is_empty() { return "未发现需要改写的引用".into(); }
    let mut counts: Vec<(String, usize)> = Vec::new();
    for r in &a.references {
        let label = match r.kind.as_str() {
            "uninstall" => "卸载登记",
            "app_paths" => "App Paths",
            "service" => "服务",
            "run" => "启动项",
            "env" => "PATH 环境变量",
            "shortcut" => "快捷方式",
            other => other,
        };
        if let Some(entry) = counts.iter_mut().find(|(k, _)| k == label) { entry.1 += 1; }
        else { counts.push((label.to_string(), 1)); }
    }
    counts.iter().map(|(k, n)| format!("{} {}", k, n)).collect::<Vec<_>>().join(" · ")
}

fn user_data_summary(assessment: Option<&Assessment>) -> String {
    let Some(a) = assessment else { return "评估后显示用户数据目录".into(); };
    if a.user_data.is_empty() { return "未发现独立的用户数据目录（若程序把数据放在安装目录内，会随安装目录一起迁移）".into(); }
    a.user_data.iter().map(|u| format!("{}（{} 个文件，{}，{} 处旧路径引用；原地保留并核对）", u.path, u.files, stackcore::util::human_size(u.bytes), u.path_refs)).collect::<Vec<_>>().join("；")
}

fn migrate_row(ui: &mut Ui<'_>, key: &str, p: &Program, ass: Option<&Assessment>, selected: bool, busy: bool) -> (bool, bool, bool) {
    let t = ui.theme();
    let row_bg = if selected { if t.is_dark() { Color::hex(0x122C23) } else { Color::hex(0xEFF8F4) } } else { t.surface };
    let hover_bg = if t.is_dark() { Color::hex(0x14211C) } else { Color::hex(0xF8FBFA) };
    let bar = if selected { super::signal_ink(&t) } else { row_bg };
    let (icon_bg, icon_fg, icon_border) = if selected {
        (super::signal_soft(&t), super::signal_ink(&t), super::signal_border_soft(&t))
    } else { (super::surface3(&t), super::ink2(&t), super::row_line(&t)) };
    let mut plan = false;
    let mut go = false;
    let resp = ui.key(key, |ui| {
        let (_, resp) = ui.container(Style::row().w_fill().items_stretch().bg(row_bg))
            .hover(move |s| s.bg(if selected { row_bg } else { hover_bg }))
            .children_with_response(|ui| {
                ui.container(Style::row().w(2.0).self_stretch().bg(bar));
                ui.row().w_fill().gap(11.0).items_center().pl(12.0).pr(14.0).py(9.0).children(|ui| {
                    ui.container(Style::row().w(32.0).h(32.0).center().rounded(8.0).bg(icon_bg).border(1.0, icon_border))
                        .children(|ui| { let _ = ui.icon(IconName::GitFork).size(18.0).text_color(icon_fg); });
                    ui.column().w_fill().gap(1.0).children(|ui| {
                        ui.row().w_fill().gap(7.0).items_center().children(|ui| {
                            ui.text(&p.name).font_semibold().text_size(13.0);
                            if !p.version.is_empty() { ui.text(&p.version).text_size(12.0).muted().mono(); }
                            if let Some(a) = ass {
                                match a.feasibility {
                                    Feasibility::Ok => tag(ui, "可迁移", Tone::Ok),
                                    Feasibility::Risky => tag(ui, "高风险", Tone::Warn),
                                    Feasibility::Blocked => tag(ui, "不可迁移", Tone::Danger),
                                }
                            }
                            if let Some((label, tone)) = prov_tone(p) { tag(ui, label, tone); }
                        });
                        ui.container(Style::row().w_fill().pt(2.0)).children(|ui| {
                            ui.text(if p.install_location.is_empty() { "未登记安装目录" } else { &p.install_location }).text_size(12.0).muted().truncate();
                        });
                        let desc = if let Some(a) = ass {
                            if !a.blockers.is_empty() { format!("不能迁移：{}", a.blockers.join("；")) }
                            else if a.reasons.is_empty() { "可以迁移 · 没有额外说明".to_string() }
                            else { a.reasons.join("；") }
                        } else { "点击「看计划」评估".to_string() };
                        ui.container(Style::row().w_fill().pt(1.0)).children(|ui| {
                            ui.text(desc).text_size(12.0).muted().truncate();
                        });
                    });
                    ui.row().gap(6.0).items_center().children(|ui| {
                        if ui.button("看计划").small().outline().clicked() { plan = true; }
                        let can = ass.is_some_and(|a| a.blockers.is_empty());
                        if ui.button(if selected { "迁移选中" } else { "迁移" }).small().primary().disabled(busy || !can).clicked() { go = true; }
                    });
                });
            });
        resp
    });
    let clicked = resp.clicked();
    ui.container(Style::row().w_fill().h(1.0).bg(super::row_line(&t)));
    (clicked, plan, go)
}

pub fn migrate_ui(app: &mut AppState, ui: &mut Ui<'_>) {
    if app.migrate.target.trim().is_empty() { app.migrate.target = stackcore::migrate::default_target_root(); }
    migrate_progress_dialog(app, ui);
    page_header(ui, "换个地方放", "无损迁移",
        "把已安装的程序从 C 盘迁到别的盘：选择父目录后自动评估，可逐项调整目标路径。迁移保留目录内容与引用，用户数据原地保留，失败自动回滚。",
        |ui| {
            if ui.button("重新评估").outline().icon(IconName::Refresh).disabled(app.migrate.busy || app.migrate.program.is_empty()).clicked() {
                if let Some(p) = app.programs.iter().find(|x| x.name == app.migrate.program).cloned() { begin_assess(app, ui, p); }
            }
            let label = if app.migrate.assessment.is_some() { "迁移选中的 1 个" } else { "评估选中" };
            if ui.button(label).primary().icon(IconName::GitFork).disabled(app.migrate.busy || app.migrate.program.is_empty()).clicked() {
                if let Some(a) = app.migrate.assessment.clone() {
                    if a.program.eq_ignore_ascii_case(&app.migrate.program) {
                        if a.blockers.is_empty() {
                            if a.target_non_empty && !app.migrate.overwrite {
                                app.notify("目标目录非空且未确认覆盖，无法开始迁移", true);
                            } else {
                                app.migrate.pending_confirm = Some(app.migrate.program.clone());
                                ui.open_dialog("migrate_confirm");
                            }
                        } else {
                            app.migrate.blocked_shown = None;
                            ui.open_dialog("migrate_blocked");
                        }
                    } else if let Some(p) = app.programs.iter().find(|x| x.name == app.migrate.program).cloned() {
                        begin_assess(app, ui, p);
                    }
                } else if let Some(p) = app.programs.iter().find(|x| x.name == app.migrate.program).cloned() {
                    begin_assess(app, ui, p);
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
    let mut select_only: Option<String> = None;
    let mut plan_program: Option<String> = None;
    let mut migrate_program: Option<String> = None;
    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
        ui.container(cpui::Style::row().w(420.0)).children(|ui| {
            let search = ui.text_input(&mut app.migrate.query).w_fill().placeholder("按名称、发布者、安装路径搜索").icon(IconName::Search).clearable().response();
            if app.focus_search { app.focus_search = false; ui.focus(&search); }
        });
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
        if let Some(path) = paths.first() {
            let raw = path.to_string_lossy().to_string();
            if let Some(p) = app.programs.iter().find(|x| x.name == app.migrate.program).cloned() {
                match resolve_migrate_target(&p, &raw, app.migrate.use_orig_name) {
                    Ok(target) => {
                        app.migrate.target = target.clone();
                        app.migrate.assessment = None;
                        app.migrate.last_error = None;
                        start_assess_target(app, ui, p.name.clone(), target);
                    }
                    Err(e) => {
                        app.migrate.target = raw;
                        app.migrate.assessment = None;
                        app.migrate.last_error = Some(e);
                    }
                }
            } else { app.migrate.target = raw; app.migrate.assessment = None; }
        }
    }
    let assessment = app.migrate.assessment.clone();
    let program_for_plan = app.programs.iter().find(|p| p.name == app.migrate.program).cloned();
    ui.row().w_fill().gap(14.0).items_start().children(|ui| {
        ui.column().w_fill().children(|ui| {
            list_panel(ui, "评估结果", &format!("共 {} 个程序 · 当前显示 {}", app.programs.len(), filtered.len()), |ui| {
                ui.scroll().w_fill().max_h(500.0).children(|ui| {
                    ui.column().w_fill().gap(0.0).children(|ui| {
                        for &i in &filtered {
                            let p = &app.programs[i];
                            let ass = assessment.as_ref().filter(|a| a.program.eq_ignore_ascii_case(&p.name));
                            let (clicked, plan, go) = migrate_row(ui, &format!("mig-{}", p.id), p, ass, p.name == app.migrate.program, app.migrate.busy);
                            if clicked && !plan && !go { select_only = Some(p.name.clone()); }
                            if plan { plan_program = Some(p.name.clone()); }
                            if go { migrate_program = Some(p.name.clone()); }
                        }
                    });
                });
                let t = ui.theme();
                ui.container(Style::row().w_fill().h(1.0).bg(t.border));
                ui.row().w_fill().gap(8.0).items_center().px(14.0).py(10.0).children(|ui| {
                    ui.text("先选中一行，再点「看计划」评估后迁移").text_size(12.0).muted().truncate();
                    ui.spacer();
                    if ui.button("回到全部软件 →").link().small().clicked() { app.page = crate::Page::All; }
                });
            });
            callout(ui, "点「选择目录并应用」选好父目录后默认按原安装目录名追加并去重（可切换为程序名），目录不存在时自动创建并立即评估。目标目录非空时会要求确认覆盖；跨卷会完整保留目录结构、空目录、文件时间与属性，逐文件核对 SHA-256 与引用；发现的应用用户数据目录原地保留并核对，文本配置里的旧安装路径引用会带备份改写，失败自动回滚到原位。迁移完成后默认不保留旧路径目录联结。", false, false);
        });
        ui.column().w(392.0).children(|ui| {
            let plan_note = match &assessment {
                Some(a) if !a.blockers.is_empty() => "评估未通过",
                Some(a) => match a.feasibility { Feasibility::Ok => "评估通过", Feasibility::Risky => "高风险", Feasibility::Blocked => "不可迁移" },
                None => "待评估",
            };
            let plan_title = if app.migrate.program.is_empty() { "迁移计划".to_string() } else { format!("{} 的迁移计划", app.migrate.program) };
            card(ui, &plan_title, plan_note, |ui| {
                let source = assessment.as_ref().map(|a| a.source.clone()).or_else(|| program_for_plan.as_ref().map(|p| p.install_location.clone())).unwrap_or_default();
                kv(ui, "现在的位置", if source.is_empty() { "未登记安装目录" } else { &source });
                ui.row().w_fill().gap(12.0).items_start().children(|ui| {
                    ui.text("迁到").text_size(13.0).muted().w(88.0);
                    ui.column().w_fill().gap(4.0).children(|ui| {
                        ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                            if ui.text_input(&mut app.migrate.target).w_fill().placeholder("例如 D:\\Apps\\Git").icon(IconName::Folder).changed() {
                                app.migrate.assessment = None;
                            }
                            if ui.button("选择目录并应用").outline().small().icon(IconName::FolderOpen).clicked() {
                                ui.show_file_dialog("migrate_dir", FileDialog::open_folder().title("选择迁移父目录"));
                            }
                        });
                        ui.text("点「选择目录并应用」选父目录：会自动在末尾追加目录名并去重，目录不存在会自动创建并立即重新评估；也可以直接改上面的路径后点「看计划」。").text_size(11.0).muted().w_fill();
                    });
                });
                let refs_text = reference_summary(assessment.as_ref());
                kv(ui, "将改写的引用", &refs_text);
                let ud_text = user_data_summary(assessment.as_ref());
                kv(ui, "用户数据", &ud_text);
                let status_text = match &assessment {
                    Some(a) => match a.feasibility {
                        Feasibility::Ok => "可以迁移".to_string(),
                        Feasibility::Risky => "可以迁移（有需要确认的高风险项）".to_string(),
                        Feasibility::Blocked => format!("不可迁移（{} 项阻断）", a.blockers.len()),
                    },
                    None => "待评估".into(),
                };
                kv(ui, "评估状态", &status_text);
                let note_text = match &assessment {
                    Some(a) => {
                        let mut bits: Vec<String> = Vec::new();
                        if !a.blockers.is_empty() { bits.push(format!("阻断：{}", a.blockers.join("；"))); }
                        bits.extend(a.reasons.iter().cloned());
                        if a.needs_restart { bits.push("迁移后需要重启".into()); }
                        if a.needs_admin { bits.push("需要管理员权限".into()); }
                        if bits.is_empty() { "没有额外说明".into() } else { bits.join("；") }
                    }
                    None => "评估后显示说明".into(),
                };
                kv(ui, "说明", &note_text);
                ui.row().w_fill().gap(12.0).items_center().pt(4.0).children(|ui| {
                    ui.column().w_fill().gap(2.0).children(|ui| {
                        ui.text("在旧路径保留目录联结").font_semibold().text_size(12.5);
                        ui.text("关闭（默认）：迁移后旧路径不再保留；开启：旧路径留下指向新位置的目录联结，兼容写死旧路径的组件。").text_size(12.0).muted().w_fill();
                    });
                    let _ = ui.switch(&mut app.migrate.keep_junction, "").aria_label("在旧路径保留目录联结");
                });
                if let Some(a) = &assessment {
                    if !a.blockers.is_empty() { callout(ui, &a.blockers.join("；"), false, true); }
                    if a.target_non_empty { ui.checkbox(&mut app.migrate.overwrite, "目标目录非空，允许整体备份后覆盖"); }
                    let disabled = app.migrate.busy || !a.blockers.is_empty() || (a.target_non_empty && !app.migrate.overwrite);
                    if ui.button("开始迁移").primary().icon(IconName::GitFork).disabled(disabled).clicked() {
                        app.migrate.pending_confirm = Some(app.migrate.program.clone());
                        ui.open_dialog("migrate_confirm");
                    }
                } else {
                    ui.text("填好目标目录后点左侧「看计划」或右上角「评估选中」。").text_sm().muted();
                }
                if app.migrate.busy { ui.row().gap(6.0).items_center().children(|ui| { let _ = ui.spinner(); ui.text("迁移处理中，请勿关闭程序…").text_sm().muted(); }); }
            });
            let use_orig = app.migrate.use_orig_name;
            let folder_desc = match &program_for_plan {
                Some(p) => migrate_folder_name(p, use_orig),
                None => if use_orig { "原安装目录名".into() } else { "程序名".into() },
            };
            card(ui, "以原安装目录名作为迁移目录", if use_orig { "已开启" } else { "已关闭" }, |ui| {
                ui.row().w_fill().gap(12.0).items_center().children(|ui| {
                    ui.column().w_fill().gap(2.0).children(|ui| {
                        ui.text("以原安装目录名作为迁移目录").font_semibold().text_size(12.5);
                        ui.text(format!("{}：选择父目录会追加{}「{}」；默认目录、去重和创建也按该目录名处理。", if use_orig { "当前开启" } else { "当前关闭" }, if use_orig { "原安装目录名" } else { "程序名" }, folder_desc)).text_size(12.0).muted().w_fill();
                    });
                    if ui.switch(&mut app.migrate.use_orig_name, "").aria_label("以原安装目录名作为迁移目录").changed() {
                        app.migrate.assessment = None;
                    }
                });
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
    if let Some(name) = select_only {
        if app.migrate.program != name { app.migrate.assessment = None; }
        app.migrate.program = name;
    }
    if let Some(name) = plan_program {
        app.migrate.program = name.clone();
        if let Some(p) = app.programs.iter().find(|x| x.name == name).cloned() { begin_assess(app, ui, p); }
    }
    if let Some(name) = migrate_program {
        app.migrate.program = name.clone();
        let ready = app.migrate.assessment.as_ref().is_some_and(|a| a.program.eq_ignore_ascii_case(&name) && a.blockers.is_empty());
        if ready {
            if app.migrate.assessment.as_ref().is_some_and(|a| a.target_non_empty) && !app.migrate.overwrite {
                app.notify("目标目录非空且未确认覆盖，无法开始迁移", true);
            } else {
                app.migrate.pending_confirm = Some(name);
                ui.open_dialog("migrate_confirm");
            }
        } else { app.notify("先点「看计划」完成评估后再迁移", true); }
    }
    if let Some(name) = app.migrate.pending_confirm.clone() {
        let target = app.migrate.target.clone();
        if let Some(p) = app.programs.iter().find(|x| x.name == name).cloned() {
            let desc = format!("迁移前会结束占用进程；会完整保留目录结构、空目录、文件时间与属性并逐文件核对哈希，失败会自动回滚。\n源目录：{} → 目标目录：{}", p.install_location, target);
            let confirmed = ui.alert_dialog("migrate_confirm", format!("把 {} 迁移到 {}？", p.name, target))
                .description(desc)
                .cancel("取消")
                .confirm("开始迁移")
                .confirmed();
            if confirmed {
                app.migrate.pending_confirm = None;
                let keep = app.migrate.keep_junction;
                let overwrite = app.migrate.overwrite;
                begin_migrate(app, ui, p.name.clone(), target, keep, overwrite);
            } else if ui.dialog_dismissed("migrate_confirm") {
                app.migrate.pending_confirm = None;
            }
        } else { app.migrate.pending_confirm = None; }
    }

    // 迁移不可行专用对话框：评估出现阻断时弹出一次，说明原因，也可直接去安装页重装。
    let blocked = app.migrate.assessment.clone().filter(|a| !a.blockers.is_empty());
    if let Some(a) = &blocked {
        let key = format!("{}|{}|{}", a.program, a.target, a.blockers.join("；"));
        if app.migrate.blocked_shown.as_deref() != Some(key.as_str()) {
            app.migrate.blocked_shown = Some(key);
            ui.open_dialog("migrate_blocked");
        }
    }
    if let Some(a) = blocked {
        let go_reinstall = ui.alert_dialog("migrate_blocked", format!("{} 不能这样搬", a.program))
            .description(format!("{}\n可以改为卸载后在新目录重装；也可以先点「知道了」暂不迁移。", a.blockers.join("；")))
            .cancel("知道了")
            .confirm("去重装")
            .confirmed();
        if go_reinstall {
            app.migrate.pending_confirm = None;
            app.page = crate::Page::Install;
            app.install.tab = 0;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MigLogKind { Ok, Info, Warn, Error, Done }

fn migrate_log_kind(line: &str) -> MigLogKind {
    if line.starts_with("迁移完成") || line.starts_with("已自动回滚") { MigLogKind::Done }
    else if line.starts_with("回滚存在问题") || line.starts_with("失败") { MigLogKind::Error }
    else if line.contains("失败") || line.contains("未能") || line.contains("警告") || line.starts_with("跳过") { MigLogKind::Warn }
    else if line.starts_with("未创建") { MigLogKind::Info }
    else { MigLogKind::Ok }
}

fn migrate_log_item(ui: &mut Ui<'_>, kind: MigLogKind, text: &str) {
    let t = ui.theme();
    let (icon_bg, icon_fg, icon, item_bg, item_border) = match kind {
        MigLogKind::Ok => (super::signal_soft(&t), super::signal_ink(&t), IconName::Check, t.muted, t.border),
        MigLogKind::Done => (super::signal_soft(&t), super::signal_ink(&t), IconName::Check, super::signal_wash(&t), super::signal_border_soft(&t)),
        MigLogKind::Info => (super::surface3(&t), t.muted_foreground, IconName::Info, t.muted, t.border),
        MigLogKind::Warn => {
            let (bg, fg) = super::tag_colors(&t, Tone::Warn);
            (fg, bg, IconName::Warning, bg, fg)
        }
        MigLogKind::Error => {
            let (bg, fg) = super::tag_colors(&t, Tone::Danger);
            (fg, bg, IconName::Close, t.muted, t.danger)
        }
    };
    ui.container(Style::row().w_fill().gap(8.0).items_start().px(9.0).py(7.0).rounded(8.0).bg(item_bg).border(1.0, item_border)).children(|ui| {
        ui.container(Style::row().w(18.0).h(18.0).center().rounded(9.0).bg(icon_bg).mt(1.0))
            .children(|ui| { let _ = ui.icon(icon).size(11.0).text_color(icon_fg); });
        ui.text(super::wrap_long(text)).text_size(12.0).text_color(super::ink2(&t)).w_fill();
    });
}

fn migrate_log_list(ui: &mut Ui<'_>, lines: &[String]) {
    if lines.is_empty() {
        ui.text("暂无步骤日志").text_size(12.0).muted();
        return;
    }
    ui.scroll().w_fill().max_h(220.0).children(|ui| {
        ui.column().w_fill().gap(6.0).children(|ui| {
            for line in lines {
                migrate_log_item(ui, migrate_log_kind(line), line);
            }
        });
    });
}

fn migrate_summary_card(ui: &mut Ui<'_>, label: &str, value: &str, note: &str) {
    let t = ui.theme();
    ui.container(Style::column().w_fill().gap(2.0).px(12.0).py(10.0).rounded(10.0).bg(t.muted).border(1.0, t.border)).children(|ui| {
        ui.text(label).text_size(11.0).muted();
        ui.text(value).font_semibold().text_size(14.0);
        ui.text(super::wrap_long(note)).text_size(11.0).muted().w_fill();
    });
}

fn migrate_summary_grid(ui: &mut Ui<'_>, res: &MigrateResult) {
    ui.container(Style::grid_cols(2).w_fill().gap(8.0)).children(|ui| {
        migrate_summary_card(ui, "搬移文件", &format!("{} 个", res.moved_files), "目录结构与文件内容已核对");
        migrate_summary_card(ui, "改写引用", &format!("{} 处", res.rewritten), "注册表、快捷方式、环境变量等");
        let ud_note = if res.user_data_dirs == 0 {
            "未发现独立的用户数据目录".to_string()
        } else if res.user_data_rewritten > 0 {
            format!("{} 个文本文件中的旧路径已改写", res.user_data_rewritten)
        } else if res.user_data_binary_refs > 0 {
            format!("{} 个二进制文件保留原样", res.user_data_binary_refs)
        } else {
            "原地保留并已核对".to_string()
        };
        migrate_summary_card(ui, "用户数据", &format!("{} 个目录", res.user_data_dirs), &ud_note);
        let (jv, jn) = if res.junction_created { ("已保留", "旧路径继续指向新位置") } else { ("不保留", "迁移后旧路径不再保留") };
        migrate_summary_card(ui, "旧路径目录联结", jv, jn);
        if !res.warnings.is_empty() {
            migrate_summary_card(ui, "警告", &format!("{} 项", res.warnings.len()), "详见下方步骤日志");
        }
    });
}

/// 失败时的日志：在回滚行之前插入失败原因，供日志列表与“复制日志”共用。
fn migrate_failure_log(res: &MigrateResult) -> Vec<String> {
    let reason = res.error.clone().unwrap_or_else(|| "迁移未完成，原因未知".into());
    let mut lines = res.log.clone();
    let at = lines.iter().position(|l| l.starts_with("已自动回滚") || l.starts_with("回滚存在问题")).unwrap_or(lines.len());
    lines.insert(at, format!("失败：{}", reason));
    lines
}

/// 迁移进度与结果弹窗：进行中 / 成功摘要 / 失败回滚三态共用一个模态框。
fn migrate_progress_dialog(app: &mut AppState, ui: &mut Ui<'_>) {
    let has_result = app.migrate.result.is_some();
    if !app.migrate.running && !has_result { return; }
    let running = app.migrate.running;
    let percent = app.migrate.percent.min(100);
    let stage = app.migrate.stage.clone();
    let step_text = app.migrate.step_text.clone();
    let step_index = app.migrate.step_index;
    let step_total = app.migrate.step_total;
    let steps = app.migrate.steps.clone();
    let result = app.migrate.result.clone();
    let mut close = false;
    if !ui.is_dialog_open("migrate_progress") { ui.open_dialog("migrate_progress"); }
    let title = if running {
        "正在迁移"
    } else if result.as_ref().is_some_and(|r| r.ok) {
        "迁移完成"
    } else {
        "迁移未完成"
    };
    let _ = ui.dialog("migrate_progress").title(title).children(|ui| {
        ui.column().w_fill().gap(10.0).children(|ui| {
            if running {
                ui.row().w_fill().items_center().gap(12.0).children(|ui| {
                    let stage_label = if stage.trim().is_empty() { "准备迁移" } else { stage.as_str() };
                    ui.text(stage_label).font_semibold().text_size(13.0).w_fill();
                    ui.text(format!("{}%", percent)).text_size(13.0).mono().tabular_nums(true);
                });
                ui.progress(percent as f64 / 100.0);
                let mut live = String::new();
                if step_total > 0 { live.push_str(&format!("步骤 {}/{}", step_index.clamp(1, step_total), step_total)); }
                if !step_text.trim().is_empty() {
                    if !live.is_empty() { live.push_str(" · "); }
                    live.push_str(&step_text);
                } else if live.is_empty() {
                    live.push_str("正在准备迁移…");
                }
                ui.text(super::wrap_long(&live)).text_size(12.0).muted().w_fill();
                ui.text("步骤日志").text_size(12.0).font_semibold().muted();
                migrate_log_list(ui, &steps);
                ui.row().w_fill().gap(6.0).items_center().children(|ui| {
                    let _ = ui.spinner();
                    ui.text("迁移进行中，请勿关闭程序…").text_size(12.0).muted();
                });
            } else if let Some(res) = result.as_ref() {
                if res.ok {
                    ui.row().w_fill().items_center().gap(12.0).children(|ui| {
                        ui.text("完成").font_semibold().text_size(13.0).w_fill();
                        ui.text("100%").text_size(13.0).mono().tabular_nums(true);
                    });
                    ui.progress(1.0);
                    migrate_summary_grid(ui, res);
                    ui.text("步骤日志").text_size(12.0).font_semibold().muted();
                    migrate_log_list(ui, &res.log);
                    ui.row().w_fill().items_center().children(|ui| {
                        ui.spacer();
                        if ui.button("完成").primary().clicked() { close = true; }
                    });
                } else {
                    let reason = res.error.clone().unwrap_or_else(|| "迁移未完成，原因未知".into());
                    ui.row().w_fill().items_center().gap(12.0).children(|ui| {
                        ui.text("失败").font_semibold().text_size(13.0).w_fill();
                        ui.text(format!("{}%", percent)).text_size(13.0).mono().tabular_nums(true);
                    });
                    ui.progress(percent as f64 / 100.0);
                    callout(ui, &format!("失败原因：{}", reason), false, true);
                    let rollback = if res.rolled_back {
                        "自动回滚结果：已自动回滚，文件与引用已恢复原位".to_string()
                    } else if reason.contains("回滚存在问题") {
                        "自动回滚结果：回滚存在问题，部分内容未能恢复，请查看下方日志".to_string()
                    } else if reason.contains("源目录未改动") {
                        "自动回滚结果：源目录未改动，无需回滚".to_string()
                    } else {
                        "自动回滚结果：尚未改动文件与引用，无需回滚".to_string()
                    };
                    callout(ui, &rollback, res.rolled_back, false);
                    ui.text("步骤日志").text_size(12.0).font_semibold().muted();
                    let lines = migrate_failure_log(res);
                    migrate_log_list(ui, &lines);
                    let log_text = lines.join("\n");
                    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                        if ui.button("复制日志").outline().icon(IconName::Copy).clicked() { ui.copy_text(&log_text); }
                        ui.spacer();
                        if ui.button("关闭").primary().clicked() { close = true; }
                    });
                }
            }
        });
    });
    if !running && (close || ui.dialog_dismissed("migrate_progress")) {
        ui.close_dialog("migrate_progress");
        app.migrate.result = None;
    }
}

#[derive(Default)]
pub struct DriversState {
    pub busy: bool,
    pub tab: u8,
    pub query: String,
    pub pending_remove: Option<String>,
    pub selected: Option<String>,
    /// 升级任务结束后触发一次驱动重新扫描，刷新详情面板与版本号。
    pub pending_refresh: bool,
}

#[derive(Clone)]
enum DriverUpdateAction {
    Github { id: String },
    Winget { package_id: String },
    Web { id: String },
    Chocolatey { package_id: String },
    Scoop { package_id: String },
}

#[derive(Clone)]
struct DriverUpdate {
    action: DriverUpdateAction,
    kind: &'static str,
    program: String,
    source: String,
    local_version: String,
    latest_version: String,
}

/// 把名称拆成稳定的专有词：丢弃通用词与纯数字，中文按分隔符切开。
fn significant_tokens(text: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "the", "and", "for", "with", "of", "by", "to", "in", "on", "a", "an",
        "driver", "drivers", "device", "devices", "software", "system", "systems", "service", "services",
        "windows", "window", "microsoft", "corporation", "corp", "inc", "incorporated", "ltd", "limited",
        "llc", "co", "company", "gmbh", "group", "international", "technology", "technologies", "tech",
        "electronics", "electronic", "semiconductor", "semiconductors", "kernel", "package", "control",
        "controller", "firmware", "update", "updates", "version", "edition", "suite", "app", "application",
        "x64", "x86", "win64", "win32", "amd64", "arm64", "bit", "pro", "plus", "standard", "generic",
        "unknown", "oem", "basic", "display", "adapter", "adapters", "high", "definition", "audio", "network",
        "graphics", "usb", "pci", "acpi", "bluetooth", "support", "assistant", "runtime", "redistributable",
        "visual", "sdk", "api", "tool", "tools", "manager", "center", "hub", "community", "preview",
        "portable", "setup", "installer", "desktop", "web", "www", "com", "github", "releases", "release",
        "source", "src", "winget", "choco", "scoop",
    ];
    let lower = text.to_lowercase();
    let mut out: Vec<String> = Vec::new();
    for tok in lower.split(|c: char| !c.is_ascii_alphanumeric()) {
        if tok.len() < 3 || tok.chars().all(|c| c.is_ascii_digit()) || STOP.contains(&tok) { continue; }
        let t = tok.to_string();
        if !out.contains(&t) { out.push(t); }
    }
    out
}

/// 驱动与更新源的匹配分：2 = 专有词命中设备名，1 = 仅厂商命中，0 = 不匹配。
fn driver_source_match_score(name: &str, provider: &str, source_text: &str) -> u8 {
    let src = significant_tokens(source_text);
    if src.is_empty() { return 0; }
    let name_tokens = significant_tokens(name);
    let provider_tokens = significant_tokens(provider);
    if src.iter().any(|t| name_tokens.contains(t) && !provider_tokens.contains(t)) { return 2; }
    if src.iter().any(|t| provider_tokens.contains(t)) { return 1; }
    0
}

/// 从已核对的更新源里挑出这个驱动能用的升级；只承认确实有新版的源，版本号全部来自源数据。
fn find_driver_update(db: &store::Db, d: &Value) -> Option<DriverUpdate> {
    let name = d["name"].as_str().unwrap_or("");
    let provider = d["provider"].as_str().unwrap_or("");
    let mut best: Option<(u8, DriverUpdate)> = None;
    let mut consider = |score: u8, upd: DriverUpdate| {
        if score == 0 { return; }
        let replace = match &best {
            None => true,
            Some((cur_score, cur)) => score > *cur_score || (score == *cur_score && stackcore::updates::is_newer(&cur.latest_version, &upd.latest_version)),
        };
        if replace { best = Some((score, upd)); }
    };
    for s in &db.sources {
        if s.status != "ok" || !stackcore::updates::is_newer(&s.local_version, &s.latest_version) { continue; }
        let score = driver_source_match_score(name, provider, &format!("{} {} {}", s.program, s.repo, s.id));
        consider(score, DriverUpdate {
            action: DriverUpdateAction::Github { id: s.id.clone() },
            kind: "GitHub",
            program: s.program.clone(),
            source: if s.repo.trim().is_empty() { s.id.clone() } else { s.repo.clone() },
            local_version: s.local_version.clone(),
            latest_version: s.latest_version.clone(),
        });
    }
    for w in &db.winget_sources {
        if w.status != "ok" || !stackcore::updates::is_newer(&w.local_version, &w.latest_version) { continue; }
        let score = driver_source_match_score(name, provider, &format!("{} {} {}", w.program, w.package_id, w.id));
        consider(score, DriverUpdate {
            action: DriverUpdateAction::Winget { package_id: w.package_id.clone() },
            kind: "Winget",
            program: w.program.clone(),
            source: w.package_id.clone(),
            local_version: w.local_version.clone(),
            latest_version: w.latest_version.clone(),
        });
    }
    for w in &db.web_sources {
        if !stackcore::updates::is_newer(&w.local_version, &w.latest_version) { continue; }
        let score = driver_source_match_score(name, provider, &format!("{} {} {} {}", w.program, w.name, w.url, w.id));
        consider(score, DriverUpdate {
            action: DriverUpdateAction::Web { id: w.id.clone() },
            kind: "网页",
            program: if w.program.trim().is_empty() { w.name.clone() } else { w.program.clone() },
            source: if w.url.trim().is_empty() { w.id.clone() } else { w.url.clone() },
            local_version: w.local_version.clone(),
            latest_version: w.latest_version.clone(),
        });
    }
    for c in &db.chocolatey_sources {
        if c.status != "ok" || !stackcore::updates::is_newer(&c.local_version, &c.latest_version) { continue; }
        let score = driver_source_match_score(name, provider, &format!("{} {} {}", c.program, c.package_id, c.id));
        consider(score, DriverUpdate {
            action: DriverUpdateAction::Chocolatey { package_id: c.package_id.clone() },
            kind: "Chocolatey",
            program: c.program.clone(),
            source: c.package_id.clone(),
            local_version: c.local_version.clone(),
            latest_version: c.latest_version.clone(),
        });
    }
    for s in &db.scoop_sources {
        if !stackcore::updates::is_newer(&s.local_version, &s.latest_version) { continue; }
        let score = driver_source_match_score(name, provider, &format!("{} {} {} {}", s.program, s.package_id, s.bucket, s.id));
        consider(score, DriverUpdate {
            action: DriverUpdateAction::Scoop { package_id: s.package_id.clone() },
            kind: "Scoop",
            program: s.program.clone(),
            source: s.package_id.clone(),
            local_version: s.local_version.clone(),
            latest_version: s.latest_version.clone(),
        });
    }
    best.map(|(_, u)| u)
}

/// 升级成功后把非 GitHub 更新源的本地版本推进到刚装上的版本，避免详情页继续显示旧版本差。
fn update_source_after_upgrade(action: &DriverUpdateAction) {
    let mut db = store::load();
    let mut changed = false;
    match action {
        DriverUpdateAction::Github { .. } => return,
        DriverUpdateAction::Winget { package_id } => {
            for w in db.winget_sources.iter_mut().filter(|w| &w.package_id == package_id) {
                if !w.latest_version.trim().is_empty() && w.local_version != w.latest_version { w.local_version = w.latest_version.clone(); changed = true; }
            }
        }
        DriverUpdateAction::Web { id } => {
            for w in db.web_sources.iter_mut().filter(|w| &w.id == id) {
                if !w.latest_version.trim().is_empty() && w.local_version != w.latest_version { w.local_version = w.latest_version.clone(); changed = true; }
            }
        }
        DriverUpdateAction::Chocolatey { package_id } => {
            for c in db.chocolatey_sources.iter_mut().filter(|c| &c.package_id == package_id) {
                if !c.latest_version.trim().is_empty() && c.local_version != c.latest_version { c.local_version = c.latest_version.clone(); changed = true; }
            }
        }
        DriverUpdateAction::Scoop { package_id } => {
            for s in db.scoop_sources.iter_mut().filter(|s| &s.package_id == package_id) {
                if !s.latest_version.trim().is_empty() && s.local_version != s.latest_version { s.local_version = s.latest_version.clone(); changed = true; }
            }
        }
    }
    if changed { let _ = store::save(&db); }
}

fn upgrade_worker(u: DriverUpdate) -> Msg {
    // 页面承诺安装或卸载驱动前先创建还原点；升级沿用同一保护，还原点失败就不动驱动。
    if let Err(e) = stackcore::features::restore_point("StackDeck 升级驱动前备份") {
        return Msg::Done(Err(format!("未能创建还原点，未升级驱动：{e}")));
    }
    let result: Result<String, String> = match &u.action {
        DriverUpdateAction::Github { id } => match stackcore::features::download_update(id) {
            Err(e) => Err(format!("下载失败：{e}")),
            Ok(v) if v.get("ok").and_then(Value::as_bool) == Some(false) => Err(v.get("message").and_then(Value::as_str).unwrap_or("安装包校验未通过").to_string()),
            Ok(_) => match stackcore::features::run_upgrade(id, false) {
                Err(e) => Err(e),
                Ok(v) if v.get("ok").and_then(Value::as_bool) == Some(false) => Err(v.get("error").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or("升级失败").to_string()),
                Ok(v) => Ok(v.get("message").and_then(Value::as_str).unwrap_or("升级已完成").to_string()),
            },
        },
        DriverUpdateAction::Winget { package_id } => stackcore::winget::upgrade(package_id),
        DriverUpdateAction::Web { id } => {
            let db = store::load();
            match db.web_sources.iter().find(|s| &s.id == id).cloned() {
                None => Err("找不到网页更新源".into()),
                Some(src) => match stackcore::web_updates::download(&src) {
                    Err(e) => Err(format!("下载失败：{e}")),
                    Ok(_) => match stackcore::web_updates::install_downloaded(id) {
                        Ok(v) => Ok(v.get("message").and_then(Value::as_str).unwrap_or("升级已完成").to_string()),
                        Err(e) => Err(format!("安装失败：{e}")),
                    },
                },
            }
        }
        DriverUpdateAction::Chocolatey { package_id } => stackcore::chocolatey::upgrade(package_id),
        DriverUpdateAction::Scoop { package_id } => stackcore::scoop::upgrade(package_id),
    };
    match result {
        Ok(text) => {
            update_source_after_upgrade(&u.action);
            stackcore::features::invalidate_driver_caches();
            stackcore::inventory::invalidate_cache();
            Msg::Done(Ok(format!("{} 升级完成：{}", u.program, if text.trim().is_empty() { "已完成" } else { text.as_str() })))
        }
        Err(e) => Msg::Done(Err(format!("升级 {} 失败：{e}", u.program))),
    }
}

fn scan_worker() -> Msg {
    let scan = match stackcore::features::scan_drivers() { Ok(v) => v, Err(e) => return Msg::Drivers(Err(e)) };
    let packages = stackcore::features::driver_packages().unwrap_or_else(|_| serde_json::json!({"packages":[],"firmware":[]}));
    Msg::Drivers(Ok(serde_json::json!({"scan": scan, "packages": packages})))
}

fn driver_class_label(class: &str) -> String {
    let c = class.trim();
    if c.is_empty() { return "—".into(); }
    if c.eq_ignore_ascii_case("NET") { return "网络".into(); }
    if c.eq_ignore_ascii_case("DISPLAY") { return "显示".into(); }
    if c.eq_ignore_ascii_case("AUDIO") { return "声音".into(); }
    if c.eq_ignore_ascii_case("SYSTEM") { return "系统".into(); }
    if c.eq_ignore_ascii_case("HIDClass") { return "输入".into(); }
    if c.eq_ignore_ascii_case("USB") { return "USB".into(); }
    if c.eq_ignore_ascii_case("Bluetooth") { return "蓝牙".into(); }
    if c.eq_ignore_ascii_case("Firmware") { return "固件".into(); }
    c.to_string()
}

fn show_driver_detail(ui: &mut Ui<'_>, d: &Value, update: Option<&DriverUpdate>, busy: bool) -> bool {
    let name = d["name"].as_str().unwrap_or("—");
    let provider = d["provider"].as_str().unwrap_or("—");
    let class = d["class"].as_str().unwrap_or("—");
    let class_label = driver_class_label(class);
    let ver = d["version"].as_str().unwrap_or("—");
    let date = d["date"].as_str().unwrap_or("");
    let inf = d["inf"].as_str().unwrap_or("");
    let signed = d["signed"].as_bool() == Some(true);
    let signer = d["signer"].as_str().unwrap_or("");
    let sys = if inf.is_empty() { "—".to_string() } else {
        let stem = inf.strip_suffix(".inf").or_else(|| inf.strip_suffix(".INF")).unwrap_or(inf);
        format!("{}.sys", stem)
    };
    let pub_line = format!("{} · 驱动", provider);
    let mut tags = vec![
        (class_label.as_str(), Tone::Neutral),
        if signed { ("内嵌签名", Tone::Ok) } else { ("未内嵌签名", Tone::Warn) },
    ];
    if update.is_some() { tags.push(("有新版", Tone::Ok)); }
    let mut upgrade = false;
    detail_panel(ui, IconName::Cpu, name, &pub_line, &tags, |ui| {
        if let Some(u) = update {
            if ui.button(format!("升级到 {}", u.latest_version)).primary().icon(IconName::Download).disabled(busy).clicked() { upgrade = true; }
        }
    }, |ui| {
        block_title(ui, "版本");
        kv(ui, "当前版本", ver);
        kv(ui, "发布日期", if date.is_empty() { "日期未知" } else { date });
        kv(ui, "签名状态", if signed { "内嵌签名有效" } else { "未内嵌签名，需要确认" });
        kv(ui, "签名者", if signer.is_empty() { "—" } else { signer });
        block_title(ui, "可用更新");
        match update {
            Some(u) => {
                kv(ui, "最新版本", &u.latest_version);
                kv(ui, "更新源", &format!("{} · {}", u.kind, u.source));
                if !u.local_version.trim().is_empty() { kv(ui, "源内版本", &format!("{} → {}", u.local_version, u.latest_version)); }
                kv(ui, "升级对象", &u.program);
            }
            None => { ui.text("暂无可用更新").text_size(12.0).muted().w_fill(); }
        }
        block_title(ui, "设备与文件");
        kv(ui, "设备名称", name);
        kv(ui, "设备类别", &class_label);
        kv(ui, "驱动文件", &sys);
        kv(ui, "INF", if inf.is_empty() { "—" } else { inf });
    });
    upgrade
}

fn show_firmware_detail(ui: &mut Ui<'_>, f: &Value) {
    let name = f["name"].as_str().unwrap_or("—");
    let status = f["status"].as_str().unwrap_or("Unknown");
    let inst = f["instance"].as_str().unwrap_or("—");
    let ok = status == "OK";
    let tags = vec![("固件", Tone::Neutral), if ok { ("正常", Tone::Ok) } else { ("需处理", Tone::Warn) }];
    detail_panel(ui, IconName::HardDrive, name, "固件设备", &tags, |_ui| {}, |ui| {
        block_title(ui, "固件信息");
        kv(ui, "设备名称", name);
        kv(ui, "状态", status);
        block_title(ui, "设备与文件");
        kv(ui, "设备实例", inst);
        kv(ui, "类别", "固件");
        if !ok { ui.text("设备状态异常，可在设备管理器中查看详情，或重新扫描硬件确认。").text_size(12.0).muted().w_fill(); }
    });
}

fn show_problem_detail(ui: &mut Ui<'_>, p: &Value) {
    let name = p["name"].as_str().unwrap_or("—");
    let status = p["status"].as_str().unwrap_or("—");
    let class = p["class"].as_str().unwrap_or("—");
    let class_label = driver_class_label(class);
    let inst = p["instance"].as_str().unwrap_or("—");
    let pub_line = format!("{} · {}", class_label, status);
    let tags = vec![("缺驱动", Tone::Warn), (class_label.as_str(), Tone::Neutral), ("需处理", Tone::Warn)];
    detail_panel(ui, IconName::Warning, name, &pub_line, &tags, |_ui| {}, |ui| {
        block_title(ui, "设备信息");
        kv(ui, "设备名称", name);
        kv(ui, "状态", status);
        kv(ui, "设备类别", &class_label);
        block_title(ui, "设备与文件");
        kv(ui, "设备实例", inst);
        ui.text("设备管理器有感叹号。点右上角「安装驱动…」选择对应的 INF 文件安装，或先重新扫描硬件。").text_size(12.0).muted().w_fill();
    });
}

pub fn drivers_ui(app: &mut AppState, ui: &mut Ui<'_>) {
    if app.drivers_page.pending_refresh && !app.drivers_page.busy {
        app.drivers_page.pending_refresh = false;
        app.drivers_page.busy = true;
        crate::spawn_job(ui, &app.tx, scan_worker);
    }
    if app.drivers.is_null() && !app.drivers_page.busy {
        app.drivers_page.busy = true;
        crate::spawn_job(ui, &app.tx, scan_worker);
    }
    page_header(ui, "硬件这一层", "驱动与固件",
        "查看本机驱动、未内嵌签名和设备异常，管理第三方驱动包与固件设备。安装或卸载驱动前会先创建系统还原点。",
        |ui| {
            if ui.button("扫描硬件").outline().icon(IconName::Refresh).loading(app.drivers_page.busy).clicked() {
                app.drivers_page.busy = true;
                crate::spawn_job(ui, &app.tx, scan_worker);
            }
            if ui.button("创建还原点").outline().icon(IconName::History).disabled(app.drivers_page.busy).clicked() {
                app.drivers_page.busy = true;
                crate::spawn_job(ui, &app.tx, || match stackcore::features::restore_point("StackDeck 手动备份") {
                    Ok(m) => Msg::Done(Ok(m)),
                    Err(e) => Msg::Done(Err(format!("创建还原点失败：{e}"))),
                });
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
        ("缺驱动", problems.len().to_string(), "设备管理器有感叹号".into(), false),
        ("第三方驱动包", packages.len().to_string(), format!("固件设备 {} 个 · 点击查看清单", firmware.len()), false),
    ]);
    if unsigned > 0 { callout(ui, &format!("本地 {} 个驱动没有经过微软 WHQL 签名。升级它们需要重启进入禁用驱动签名检查的模式，风险由你决定。默认不勾选。", unsigned), false, true); }
    let n_all = drivers.len() + firmware.len() + packages.len();
    ui.row().w_fill().gap(8.0).items_center().flex_wrap().children(|ui| {
        ui.container(cpui::Style::row().w(360.0)).children(|ui| {
            let search = ui.text_input(&mut app.drivers_page.query).w_fill().placeholder("搜设备名、厂商或驱动文件").icon(IconName::Search).clearable().response();
            if app.focus_search { app.focus_search = false; ui.focus(&search); }
            if app.drivers_page.query.is_empty() && !search.focused() { crate::search_kbd(ui); }
        });
        for (label, tab, count) in [("全部", 0u8, n_all), ("驱动", 1, drivers.len()), ("固件", 2, firmware.len()), ("驱动包", 3, packages.len()), ("缺驱动", 5, problems.len()), ("未内嵌签名", 4, unsigned)] {
            if chip_tab(ui, label, count, app.drivers_page.tab == tab) { app.drivers_page.tab = tab; }
        }
    });
    let q = app.drivers_page.query.trim().to_lowercase();
    let tab = app.drivers_page.tab;
    let mut visible: Vec<String> = Vec::new();
    if tab == 0 || tab == 1 || tab == 4 {
        for (i, d) in drivers.iter().enumerate() {
            if tab == 4 && d["signed"].as_bool() == Some(true) { continue; }
            let name = d["name"].as_str().unwrap_or("—");
            let provider = d["provider"].as_str().unwrap_or("—");
            let class = d["class"].as_str().unwrap_or("—");
            if !q.is_empty() && !name.to_lowercase().contains(&q) && !provider.to_lowercase().contains(&q) && !class.to_lowercase().contains(&q) { continue; }
            visible.push(format!("drv-{}", i));
        }
    }
    if tab == 0 || tab == 2 {
        for (i, f) in firmware.iter().enumerate() {
            let name = f["name"].as_str().unwrap_or("—");
            let inst = f["instance"].as_str().unwrap_or("");
            if !q.is_empty() && !name.to_lowercase().contains(&q) && !inst.to_lowercase().contains(&q) { continue; }
            visible.push(format!("fw-{}", i));
        }
    }
    if tab == 5 {
        for (i, p) in problems.iter().enumerate() {
            let name = p["name"].as_str().unwrap_or("—");
            let inst = p["instance"].as_str().unwrap_or("");
            if !q.is_empty() && !name.to_lowercase().contains(&q) && !inst.to_lowercase().contains(&q) { continue; }
            visible.push(format!("prob-{}", i));
        }
    }
    if tab == 0 || tab == 3 {
        for (i, p) in packages.iter().enumerate() {
            let original = p["original"].as_str().unwrap_or("—");
            let provider = p["provider"].as_str().unwrap_or("—");
            let published = p["published"].as_str().unwrap_or("—");
            if !q.is_empty() && !original.to_lowercase().contains(&q) && !provider.to_lowercase().contains(&q) && !published.to_lowercase().contains(&q) { continue; }
            visible.push(format!("pkg-{}", i));
        }
    }
    let mut selected = app.drivers_page.selected.clone();
    if selected.as_ref().map(|k| !visible.iter().any(|v| v == k)).unwrap_or(true) {
        selected = visible.first().cloned();
    }
    app.drivers_page.selected = selected.clone();
    let busy = app.drivers_page.busy;
    let mut remove_pkg: Option<String> = None;
    let mut clicked_key: Option<String> = None;
    let selected_update = match selected.as_deref() {
        Some(k) if k.starts_with("drv-") => k[4..].parse::<usize>().ok().and_then(|i| drivers.get(i)).and_then(|d| find_driver_update(&app.db, d)),
        _ => None,
    };
    let mut upgrade_click: Option<DriverUpdate> = None;

    ui.row().w_fill().gap(14.0).items_start().children(|ui| {
        // 左列容器裁掉横向溢出的最小内容宽度，避免长行把右列详情挤出 1280 窗口。
        ui.row().w_fill().overflow_hidden().children(|ui| {
        ui.column().w(cpui::Sizing::Percent(1.0)).children(|ui| {
            list_toolbar_panel(ui, &format!("显示 {} 项，需要处理的排在最前", visible.len()), "按设备类别", |ui| {
                if visible.is_empty() { empty_state(ui, "没有匹配的驱动或固件", "换个关键词，或把筛选改回「全部」。"); return; }
                ui.scroll().w_fill().max_h(560.0).children(|ui| {
                    ui.column().w_fill().gap(0.0).children(|ui| {
                        if tab == 0 || tab == 1 || tab == 4 {
                            for (i, d) in drivers.iter().enumerate() {
                                if tab == 4 && d["signed"].as_bool() == Some(true) { continue; }
                                let name = d["name"].as_str().unwrap_or("—").to_string();
                                let provider = d["provider"].as_str().unwrap_or("—").to_string();
                                let class = d["class"].as_str().unwrap_or("—").to_string();
                                let ver = d["version"].as_str().unwrap_or("—").to_string();
                                let date = d["date"].as_str().unwrap_or("").to_string();
                                if !q.is_empty() && !name.to_lowercase().contains(&q) && !provider.to_lowercase().contains(&q) && !class.to_lowercase().contains(&q) { continue; }
                                let key = format!("drv-{}", i);
                                let signed = d["signed"].as_bool() == Some(true);
                                let class_label = driver_class_label(&class);
                                let tags = vec![(class_label.as_str(), Tone::Neutral), if signed { ("内嵌签名", Tone::Ok) } else { ("未内嵌签名", Tone::Warn) }];
                                let sub = format!("{} · {} · {}", provider, ver, if date.is_empty() { "日期未知".to_string() } else { date.chars().take(10).collect() });
                                if soft_row(ui, key.clone(), IconName::Cpu, &name, &tags, &sub, &ver, false, Some(if signed { ("正常", Tone::Ok) } else { ("需确认", Tone::Warn) }), selected.as_deref() == Some(key.as_str())) {
                                    clicked_key = Some(key);
                                }
                            }
                        }
                        if tab == 0 || tab == 2 {
                            for (i, f) in firmware.iter().enumerate() {
                                let name = f["name"].as_str().unwrap_or("—").to_string();
                                let status = f["status"].as_str().unwrap_or("Unknown").to_string();
                                let inst = f["instance"].as_str().unwrap_or("").to_string();
                                if !q.is_empty() && !name.to_lowercase().contains(&q) && !inst.to_lowercase().contains(&q) { continue; }
                                let key = format!("fw-{}", i);
                                if soft_row(ui, key.clone(), IconName::HardDrive, &name, &[("固件", Tone::Neutral)], &inst, &status, false, Some((if status == "OK" { "正常" } else { "需处理" }, if status == "OK" { Tone::Ok } else { Tone::Warn })), selected.as_deref() == Some(key.as_str())) {
                                    clicked_key = Some(key);
                                }
                            }
                        }
                        if tab == 5 {
                            for (i, p) in problems.iter().enumerate() {
                                let name = p["name"].as_str().unwrap_or("—").to_string();
                                let status = p["status"].as_str().unwrap_or("—").to_string();
                                let class = p["class"].as_str().unwrap_or("—").to_string();
                                let inst = p["instance"].as_str().unwrap_or("").to_string();
                                if !q.is_empty() && !name.to_lowercase().contains(&q) && !inst.to_lowercase().contains(&q) { continue; }
                                let key = format!("prob-{}", i);
                                let class_label = driver_class_label(&class);
                                let tags = vec![("缺驱动", Tone::Warn), (class_label.as_str(), Tone::Neutral)];
                                if soft_row(ui, key.clone(), IconName::Warning, &name, &tags, &inst, &status, false, Some(("需处理", Tone::Warn)), selected.as_deref() == Some(key.as_str())) {
                                    clicked_key = Some(key);
                                }
                            }
                        }
                        if tab == 0 || tab == 3 {
                            for (i, p) in packages.iter().enumerate() {
                                let published = p["published"].as_str().unwrap_or("—").to_string();
                                let original = p["original"].as_str().unwrap_or("—").to_string();
                                let provider = p["provider"].as_str().unwrap_or("—").to_string();
                                let class = p["class"].as_str().unwrap_or("—").to_string();
                                if !q.is_empty() && !original.to_lowercase().contains(&q) && !provider.to_lowercase().contains(&q) && !published.to_lowercase().contains(&q) { continue; }
                                let key = format!("pkg-{}", i);
                                let class_label = driver_class_label(&class);
                                let tags = vec![("驱动包", Tone::Msi), (class_label.as_str(), Tone::Neutral)];
                                let sub = format!("{} · {} · {} · {}", published, provider, class_label, p["version"].as_str().unwrap_or("—"));
                                let (clicked, act) = soft_row_action(ui, key.clone(), IconName::Package, &original, &tags, &sub, &published, false, None, Some("卸载"), selected.as_deref() == Some(key.as_str()));
                                if clicked { clicked_key = Some(key); }
                                if act { remove_pkg = Some(published); }
                            }
                        }
                    });
                });
            });
        });
        });
        if let Some(k) = clicked_key.clone() {
            selected = Some(k.clone());
            app.drivers_page.selected = Some(k);
        }
        ui.column().w(408.0).children(|ui| {
            match selected.as_deref() {
                Some(k) if k.starts_with("drv-") => {
                    if let Some(d) = k[4..].parse::<usize>().ok().and_then(|i| drivers.get(i)) {
                        if show_driver_detail(ui, d, selected_update.as_ref(), busy) { upgrade_click = selected_update.clone(); }
                    }
                    else { panel(ui, "", "", |ui| empty_state(ui, "驱动不存在", "重新扫描硬件后再试。")); }
                }
                Some(k) if k.starts_with("fw-") => {
                    if let Some(f) = k[3..].parse::<usize>().ok().and_then(|i| firmware.get(i)) { show_firmware_detail(ui, f); }
                    else { panel(ui, "", "", |ui| empty_state(ui, "固件设备不存在", "重新扫描硬件后再试。")); }
                }
                Some(k) if k.starts_with("prob-") => {
                    if let Some(p) = k[5..].parse::<usize>().ok().and_then(|i| problems.get(i)) { show_problem_detail(ui, p); }
                    else { panel(ui, "", "", |ui| empty_state(ui, "设备不存在", "重新扫描硬件后再试。")); }
                }
                Some(k) if k.starts_with("pkg-") => {
                    if let Some(p) = k[4..].parse::<usize>().ok().and_then(|i| packages.get(i)) {
                        let published = p["published"].as_str().unwrap_or("—");
                        let original = p["original"].as_str().unwrap_or("—");
                        let provider = p["provider"].as_str().unwrap_or("—");
                        let class = p["class"].as_str().unwrap_or("—");
                        let class_label = driver_class_label(class);
                        let ver = p["version"].as_str().unwrap_or("—");
                        let signer = p["signer"].as_str().unwrap_or("—");
                        let guid = p["guid"].as_str().unwrap_or("—");
                        let pub_line = format!("{} · {} · {}", provider, class_label, ver);
                        let tags = vec![("驱动包", Tone::Msi), (class_label.as_str(), Tone::Neutral)];
                        let published_for_action = published.to_string();
                        detail_panel(ui, IconName::Package, original, &pub_line, &tags, |ui| {
                            if ui.button("卸载").danger().icon(IconName::Trash).disabled(busy).clicked() {
                                remove_pkg = Some(published_for_action.clone());
                            }
                        }, |ui| {
                            block_title(ui, "驱动包信息");
                            kv(ui, "发布名称", published);
                            kv(ui, "原始名称", original);
                            kv(ui, "提供程序", provider);
                            kv(ui, "版本", ver);
                            kv(ui, "签名者", signer);
                            block_title(ui, "设备与文件");
                            kv(ui, "设备类别", &class_label);
                            kv(ui, "INF", published);
                            kv(ui, "类 GUID", guid);
                        });
                    } else { panel(ui, "", "", |ui| empty_state(ui, "驱动包不存在", "重新扫描硬件后再试。")); }
                }
                _ => { panel(ui, "", "", |ui| empty_state(ui, "还没有选中驱动或固件", "在左侧点一行查看详情。")); }
            }
        });
    });
    if let Some(u) = upgrade_click {
        app.drivers_page.busy = true;
        app.drivers_page.pending_refresh = true;
        crate::spawn_job(ui, &app.tx, move || upgrade_worker(u));
    }
    if let Some(published) = remove_pkg {
        app.drivers_page.pending_remove = Some(published);
        ui.open_dialog("driver_remove");
    }
    if let Some(published) = app.drivers_page.pending_remove.clone() {
        if ui.alert_dialog("driver_remove", format!("卸载驱动包 {}？", published))
            .description("会先创建系统还原点，再调用 pnputil 删除驱动包并卸载设备绑定；使用它的设备可能提示重启。")
            .cancel("取消")
            .confirm("卸载").danger().confirmed()
        {
            app.drivers_page.busy = true;
            app.drivers_page.pending_remove = None;
            crate::spawn_job(ui, &app.tx, move || match stackcore::features::uninstall_driver_package(&published) {
                Ok(v) => Msg::Done(Ok(v["message"].as_str().unwrap_or("驱动包已卸载").to_string())),
                Err(e) => Msg::Done(Err(format!("卸载驱动包失败：{e}"))),
            });
        } else if ui.dialog_dismissed("driver_remove") {
            app.drivers_page.pending_remove = None;
        }
    }
}

fn app_notify_msg(text: String) -> Msg { Msg::Done(Ok(text)) }

#[cfg(test)]
mod driver_update_tests {
    use super::*;
    use stackcore::store::{Db, GithubSource, WingetSource};

    fn gh(program: &str, repo: &str, local: &str, latest: &str, status: &str) -> GithubSource {
        GithubSource { id: format!("src-{repo}"), repo: repo.into(), program: program.into(), local_version: local.into(), latest_version: latest.into(), asset: String::new(), asset_url: String::new(), asset_sha256: String::new(), release_notes: String::new(), release_date: String::new(), prerelease: false, status: status.into(), confidence: "high".into(), reason: String::new(), checked_at: 0, download_ready: false }
    }

    fn winget(package_id: &str, program: &str, local: &str, latest: &str, status: &str) -> WingetSource {
        WingetSource { id: format!("winget-{package_id}"), package_id: package_id.into(), program: program.into(), local_version: local.into(), latest_version: latest.into(), status: status.into(), reason: String::new(), checked_at: 0, upgrade_mode: String::new(), held_version: String::new() }
    }

    #[test]
    fn matches_driver_by_name_and_requires_a_newer_version() {
        let driver = serde_json::json!({"name": "FanControl 内核驱动", "provider": "Rem0o"});
        let mut db = Db::default();
        db.sources.push(gh("FanControl", "Rem0o/FanControl.Releases", "291", "V291", "ok"));
        assert!(find_driver_update(&db, &driver).is_none());
        db.sources[0].latest_version = "300".into();
        let upd = find_driver_update(&db, &driver).expect("newer source should match");
        assert_eq!(upd.kind, "GitHub");
        assert_eq!(upd.latest_version, "300");
    }

    #[test]
    fn matches_vendor_source_but_not_generic_tokens() {
        let driver = serde_json::json!({"name": "NVIDIA GeForce RTX 2080 SUPER", "provider": "NVIDIA"});
        let mut db = Db::default();
        db.winget_sources.push(winget("Nvidia.CUDA", "NVIDIA CUDA Toolkit 13.1", "13.1", "13.5", "ok"));
        let upd = find_driver_update(&db, &driver).expect("vendor match");
        assert_eq!(upd.kind, "Winget");
        assert_eq!(upd.source, "Nvidia.CUDA");
        assert_eq!(upd.latest_version, "13.5");

        let ms_driver = serde_json::json!({"name": "Microsoft Basic Display Driver", "provider": "Microsoft"});
        db.sources.push(gh("PowerToys", "microsoft/PowerToys", "1.0", "2.0", "ok"));
        assert!(find_driver_update(&db, &ms_driver).is_none());
    }
}
