use cpui::{FileDialog, IconName, Ui};
use stackcore::store::RepoItem;
use stackcore::util;

use crate::{AppState, Msg};
use super::{Tone, page_header, stats_row, panel, list_panel, list_toolbar_panel, card, empty_state, chip_tab, soft_row, soft_row_action, kv, callout, steps};

#[derive(Default)]
pub struct InstallState {
    pub tab: u8,
    pub query: String,
    pub busy: bool,
    pub show_capture: bool,
    pub capture_path: String,
    pub selected: Option<String>,
}

pub fn ui(app: &mut AppState, ui: &mut Ui<'_>) {
    page_header(ui, "装进来 · 本地仓库", "安装与仓库",
        "从本地仓库挑安装包带追踪安装，也可以导入、校验和清理安装包。安装记录、仓库文件和校验结果都在同一个板块里。",
        |ui| {
            if ui.button("导入安装包").outline().icon(IconName::Plus).disabled(app.install.busy).clicked() {
                ui.show_file_dialog("import_repo", FileDialog::open_file().title("选择要导入仓库的安装包").filter("安装程序", &["exe", "msi", "msix"]));
            }
            if ui.button("校验全部").outline().icon(IconName::ShieldCheck).disabled(app.install.busy).clicked() { verify_all(ui, app); }
            if ui.button("清理全部安装包").outline().icon(IconName::Trash).disabled(app.install.busy).clicked() { ui.open_dialog("repo_clear"); }
            if ui.button("捕获安装").primary().icon(IconName::Play).clicked() { app.install.show_capture = !app.install.show_capture; }
        });
    if app.loading && app.repo.is_empty() {
        super::loading_skeleton(ui, "正在读取安装包仓库…", 6);
        return;
    }
    let total_bytes: u64 = app.repo.iter().map(|r| r.size).sum();
    let last = app.db.history.iter().find(|h| h.action == "install" || h.action == "capture");
    stats_row(ui, &[
        ("仓库安装包", app.repo.len().to_string(), "本地仓库中可安装、可重装的包".into(), false),
        ("带追踪安装", "开启".into(), "拍快照 → 安装 → 比对 → 写入追踪".into(), true),
        ("追踪记录", app.db.captures.len().to_string(), "安装与自动更新都会记入追踪".into(), false),
        ("最近一次安装", last.map(|h| super::format_time(h.created)).unwrap_or_else(|| "—".into()), last.map(|h| h.title.clone()).unwrap_or_else(|| "还没有安装记录".into()), false),
    ]);

    if let Some(paths) = ui.file_dialog_result("import_repo").map(|p| p.to_vec()) {
        if let Some(path) = paths.first() {
            let path = path.to_string_lossy().to_string();
            app.install.busy = true;
            crate::spawn_job(ui, &app.tx, move || match stackcore::features::import_repo(&path) {
                Ok(v) => {
                    let item = v.get("item").cloned().unwrap_or(serde_json::Value::Null);
                    Msg::Done(Ok(format!("已导入安装包：{}", item["file"].as_str().unwrap_or(&path))))
                }
                Err(e) => Msg::Done(Err(format!("导入安装包失败：{e}"))),
            });
        }
    }
    if ui.alert_dialog("repo_clear", "清空安装包仓库？")
        .description("会删除仓库目录下所有安装包；已安装的程序不受影响。")
        .confirm("清空").danger().confirmed()
    {
        app.install.busy = true;
        crate::spawn_job(ui, &app.tx, || match stackcore::features::clear_repo() {
            Ok(v) => Msg::Done(Ok(format!("仓库已清空：移除 {} 个安装包", v["removed"].as_u64().unwrap_or(0)))),
            Err(e) => Msg::Done(Err(format!("清空仓库失败：{e}"))),
        });
    }

    if app.install.show_capture { capture_panel(app, ui); }

    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
        if chip_tab(ui, "安装", app.repo.len(), app.install.tab == 0) { app.install.tab = 0; }
        if chip_tab(ui, "仓库管理", app.repo.len(), app.install.tab == 1) { app.install.tab = 1; }
        ui.spacer();
        if app.install.busy { let _ = ui.spinner(); ui.text("正在处理安装包…").text_sm().muted(); }
    });

    if app.install.tab == 0 { install_view(app, ui, total_bytes); } else { repo_view(app, ui, total_bytes); }
}

fn verify_all(ui: &mut Ui<'_>, app: &mut AppState) {
    app.install.busy = true;
    crate::spawn_job(ui, &app.tx, || match stackcore::features::verify_repo() {
        Ok(list) => {
            let signed = list.iter().filter(|v| v["signed"].as_bool() == Some(true)).count();
            Msg::Done(Ok(format!("已校验 {} 个安装包，其中 {} 个有有效数字签名", list.len(), signed)))
        }
        Err(e) => Msg::Done(Err(format!("校验仓库失败：{e}"))),
    });
}

fn capture_panel(app: &mut AppState, ui: &mut Ui<'_>) {
    panel(ui, "捕获安装", "拍安装前快照 → 运行安装器 → 对比文件 / 登记表 / 服务", |ui| {
        ui.row().w_fill().gap(8.0).items_end().children(|ui| {
            ui.column().w_fill().gap(3.0).children(|ui| {
                ui.text("安装程序路径").text_sm().muted();
                ui.text_input(&mut app.install.capture_path).w_fill().placeholder("例如 C:\\Downloads\\setup.exe").icon(IconName::FilePackage);
            });
            if ui.button("选择安装程序…").outline().icon(IconName::FolderOpen).clicked() {
                ui.show_file_dialog("pick_capture", FileDialog::open_file().title("选择要捕获安装的安装程序").filter("安装程序", &["exe", "msi", "msix"]));
            }
            let path = app.install.capture_path.trim().to_string();
            if ui.button("开始捕获安装").primary().icon(IconName::Play).disabled(path.is_empty() || app.install.busy).clicked() {
                app.install.busy = true;
                crate::spawn_job(ui, &app.tx, move || match stackcore::features::capture_install(&path) {
                    Ok(v) => {
                        let program = v.get("program").and_then(|p| p.as_str()).unwrap_or("").to_string();
                        Msg::Done(Ok(format!("捕获安装完成{}", if program.is_empty() { String::new() } else { format!("：{}", program) })))
                    }
                    Err(e) => Msg::Done(Err(format!("捕获安装失败：{e}"))),
                });
            }
        });
        if let Some(paths) = ui.file_dialog_result("pick_capture").map(|p| p.to_vec()) {
            if let Some(path) = paths.first() { app.install.capture_path = path.to_string_lossy().to_string(); }
        }
        ui.text("捕获安装只支持 exe / msi / msix；安装完成后记录会写入追踪与历史，可稍后回滚。").text_sm().muted();
    });
}

fn install_view(app: &mut AppState, ui: &mut Ui<'_>, total_bytes: u64) {
    steps(ui, &["选安装包", "拍安装前快照", "运行安装程序", "比对并写追踪"], if app.install.selected.is_some() { 1 } else { 0 });
    let q = app.install.query.trim().to_lowercase();
    let items: Vec<RepoItem> = app.repo.iter().filter(|r| q.is_empty() || r.file.to_lowercase().contains(&q) || r.program.to_lowercase().contains(&q) || r.version.to_lowercase().contains(&q)).cloned().collect();
    let mut selected = app.install.selected.clone();
    if selected.as_ref().map(|f| !items.iter().any(|r| r.file == *f)).unwrap_or(true) { selected = items.first().map(|r| r.file.clone()); }
    let mut track: Option<String> = None;
    let mut direct: Option<String> = None;
    let selected_data = selected.as_ref().and_then(|f| items.iter().find(|r| r.file == *f)).cloned();
    ui.row().w_fill().gap(14.0).items_start().children(|ui| {
        ui.column().w_fill().children(|ui| {
            list_panel(ui, "仓库里的包", &format!("共 {} 个 · 点击一行选中", items.len()), |ui| {
                ui.container(cpui::Style::row().w_fill().px(14.0).pt(12.0).pb(10.0)).children(|ui| { ui.text_input(&mut app.install.query).w_fill().placeholder("按名称、版本或文件名搜索安装包").icon(IconName::Search).clearable(); });
                if items.is_empty() {
                    empty_state(ui, if app.repo.is_empty() { "仓库里还没有安装包" } else { "没有匹配的安装包" }, "点右上角「导入安装包」把安装包装进仓库。");
                    return;
                }
                ui.scroll().w_fill().max_h(360.0).children(|ui| {
                    ui.column().w_fill().gap(0.0).children(|ui| {
                        for r in &items {
                            let title = if r.program.is_empty() { r.file.clone() } else { r.program.clone() };
                            let tags: Vec<(&str, Tone)> = vec![("仓库就绪", Tone::Ok)];
                            let sub = format!("{} · {} · 已入库", r.file, util::human_size(r.size));
                            let (clicked, act) = soft_row_action(ui, &r.file, IconName::Package, &title, &tags, &sub, if r.version.is_empty() { "—" } else { &r.version }, false, None, Some("带追踪安装"), selected.as_deref() == Some(r.file.as_str()));
                            if clicked { selected = Some(r.file.clone()); }
                            if act { track = Some(r.file.clone()); }
                        }
                    });
                });
                ui.text(format!("仓库总计 {} · {} 个安装包", util::human_size(total_bytes), app.repo.len())).text_sm().muted();
            });
            callout(ui, "安装追踪靠安装前后两份快照比对。安装程序自己清理掉的临时文件看不见，所以记录里只会有留下来的改动。", false, false);
        });
        ui.column().w(392.0).children(|ui| {
            card(ui, "这次怎么装", if app.install.selected.is_some() { "带追踪安装会自动记录下来" } else { "先在左侧选一个安装包" }, |ui| {
                if let Some(r) = &selected_data {
                    kv(ui, "文件名", &r.file);
                    kv(ui, "识别软件", if r.program.is_empty() { "—" } else { &r.program });
                    kv(ui, "版本", if r.version.is_empty() { "—" } else { &r.version });
                    kv(ui, "大小", &util::human_size(r.size));
                    kv(ui, "SHA-256", &r.sha256);
                    ui.row().w_fill().gap(8.0).items_center().children(|ui| {
                        if ui.button("带追踪安装").primary().icon(IconName::Play).disabled(app.install.busy).clicked() { track = Some(r.file.clone()); }
                        if ui.button("直接安装").outline().icon(IconName::Download).disabled(app.install.busy).clicked() { direct = Some(r.file.clone()); }
                    });
                } else {
                    ui.text("从左侧选一个安装包，这里会显示文件名、版本与 SHA-256。").text_sm().muted();
                }
            });
            callout(ui, "带追踪安装：拍快照 → 安装 → 比对并写入追踪记录。", true, false);
        });
    });
    app.install.selected = selected;
    if let Some(file) = track { start_install_repo(ui, app, file, true); }
    if let Some(file) = direct { start_install_repo(ui, app, file, false); }
}

fn repo_view(app: &mut AppState, ui: &mut Ui<'_>, total_bytes: u64) {
    let q = app.install.query.trim().to_lowercase();
    let items: Vec<RepoItem> = app.repo.iter().filter(|r| q.is_empty() || r.file.to_lowercase().contains(&q) || r.program.to_lowercase().contains(&q)).cloned().collect();
    let mut install: Option<String> = None;
    let mut verify_one: Option<String> = None;
    list_toolbar_panel(ui, &format!("{} 个安装包 · 共 {}", app.repo.len(), util::human_size(total_bytes)), "仓库管理", |ui| {
        ui.container(cpui::Style::row().w_fill().px(14.0).pt(12.0).pb(10.0)).children(|ui| {
        ui.row().w_fill().gap(8.0).items_center().children(|ui| {
            ui.text_input(&mut app.install.query).w(420.0).placeholder("按名称、版本或文件名搜索安装包").icon(IconName::Search).clearable();
            let _ = super::chip_tab(ui, "全部", items.len(), true);
            ui.spacer();
            if ui.button("清理旧版本").outline().small().icon(IconName::Archive).clicked() { ui.open_dialog("repo_prune"); }
            if ui.button("校验全部").outline().small().icon(IconName::ShieldCheck).disabled(app.install.busy).clicked() { verify_all(ui, app); }
        });
        });
        if items.is_empty() {
            empty_state(ui, "没有匹配的安装包", "换个关键词再试。");
            return;
        }
        ui.scroll().w_fill().max_h(460.0).children(|ui| {
            ui.column().w_fill().gap(0.0).children(|ui| {
                for r in &items {
                    let title = if r.program.is_empty() { r.file.clone() } else { r.program.clone() };
                    let sub = format!("{} · {} · SHA-256 {}…", r.file, util::human_size(r.size), &r.sha256[..r.sha256.len().min(16)]);
                    let (_, act) = soft_row_action(ui, &r.file, IconName::FilePackage, &title, &[], &sub, if r.version.is_empty() { "—" } else { &r.version }, false, None, Some("安装"), false);
                    if act { install = Some(r.file.clone()); }
                    let _ = &mut verify_one;
                }
            });
        });
    });
    if ui.alert_dialog("repo_prune", "清理旧版本安装包？")
        .description(format!("每个软件只保留最近 {} 个版本，其余安装包会被删除。", app.db.settings.repo_keep))
        .confirm("清理").confirmed()
    {
        let keep = app.db.settings.repo_keep.max(1) as usize;
        app.install.busy = true;
        crate::spawn_job(ui, &app.tx, move || match stackcore::features::prune_repo(keep) {
            Ok(v) => Msg::Done(Ok(format!("已清理 {} 个旧安装包，释放 {}", v["removed"].as_u64().unwrap_or(0), util::human_size(v["freed"].as_u64().unwrap_or(0))))),
            Err(e) => Msg::Done(Err(format!("清理旧版本失败：{e}"))),
        });
    }
    if let Some(file) = install { start_install_repo(ui, app, file, false); }
    card(ui, "仓库位置", "", |ui| {
        kv(ui, "安装包目录", &stackcore::paths::repo_dir().to_string_lossy());
        kv(ui, "数据目录", &stackcore::paths::data_dir().to_string_lossy());
        kv(ui, "保留策略", &format!("每个软件保留 {} 个版本，上限 {} MB", app.db.settings.repo_keep, app.db.settings.repo_max_mb));
    });
}

fn start_install_repo(ui: &mut Ui<'_>, app: &mut AppState, file: String, tracked: bool) {
    app.install.busy = true;
    app.install.selected = Some(file.clone());
    crate::spawn_job(ui, &app.tx, move || {
        let path = stackcore::paths::repo_dir().join(&file);
        if tracked {
            match stackcore::features::capture_install(&path.to_string_lossy()) {
                Ok(v) => {
                    let program = v.get("program").and_then(|p| p.as_str()).unwrap_or("").to_string();
                    Msg::Done(Ok(format!("带追踪安装完成{}", if program.is_empty() { String::new() } else { format!("：{}", program) })))
                }
                Err(e) => Msg::Done(Err(format!("带追踪安装失败：{e}"))),
            }
        } else {
            match stackcore::installer::run(&path, true) {
                Ok((_silent, code, note)) => if code == 0 { Msg::Done(Ok(format!("{} 安装完成", file))) } else { Msg::Done(Err(format!("{} 安装未完成（退出码 {}）：{}", file, code, note))) },
                Err(e) => Msg::Done(Err(format!("启动 {} 失败：{e}", file))),
            }
        }
    });
}
