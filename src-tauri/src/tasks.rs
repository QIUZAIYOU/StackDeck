//! 后台任务中心：批量/单个更新等长任务在后端线程运行，切换页面不会中断；前端标题栏任务面板通过 list_tasks 轮询展示。
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone)]
pub struct TaskStep { pub id: String, pub name: String, pub status: String, pub detail: String }

#[derive(Clone)]
pub struct Task {
    pub id: String, pub kind: String, pub title: String, pub detail: String,
    pub status: String, // running | done (all ok) | partial | error
    pub current: usize, pub total: usize, pub progress: u32,
    pub steps: Vec<TaskStep>,
    pub created_at: u64, pub updated_at: u64, pub finished_at: u64,
}

static TASKS: OnceLock<Mutex<Vec<Task>>> = OnceLock::new();
static SEQ: AtomicU64 = AtomicU64::new(1);
fn now_ms() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0) }
fn store() -> &'static Mutex<Vec<Task>> { TASKS.get_or_init(|| Mutex::new(Vec::new())) }

fn to_json(t: &Task) -> Value {
    json!({
        "id": t.id, "kind": t.kind, "title": t.title, "detail": t.detail, "status": t.status,
        "current": t.current, "total": t.total, "progress": t.progress,
        "created_at": t.created_at, "updated_at": t.updated_at, "finished_at": t.finished_at,
        "steps": t.steps.iter().map(|s| json!({"id": s.id, "name": s.name, "status": s.status, "detail": s.detail})).collect::<Vec<_>>()
    })
}

pub fn create(kind: &str, title: &str, items: &[(String, String)]) -> String {
    let id = format!("task-{}-{}", now_ms(), SEQ.fetch_add(1, Ordering::SeqCst));
    let now = now_ms();
    let steps: Vec<TaskStep> = items.iter().map(|(sid, name)| TaskStep { id: sid.clone(), name: name.clone(), status: "pending".into(), detail: String::new() }).collect();
    let task = Task { id: id.clone(), kind: kind.into(), title: title.into(), detail: "准备开始…".into(), status: "running".into(), current: 0, total: steps.len(), progress: 0, steps, created_at: now, updated_at: now, finished_at: 0 };
    if let Ok(mut g) = store().lock() {
        g.insert(0, task);
        // 最多保留 40 条历史，优先保留进行中的最新任务
        if g.len() > 40 {
            let mut running: Vec<Task> = g.iter().filter(|t| t.status == "running").cloned().collect();
            let mut finished: Vec<Task> = g.iter().filter(|t| t.status != "running").cloned().collect();
            finished.truncate(40usize.saturating_sub(running.len()));
            running.truncate(40);
            running.extend(finished);
            *g = running;
        }
    }
    id
}

pub fn set_detail(id: &str, detail: &str) {
    if let Ok(mut g) = store().lock() { if let Some(t) = g.iter_mut().find(|t| t.id == id) { t.detail = detail.into(); t.updated_at = now_ms(); } }
}

/// 更新任务总体进度与描述；用于单条更新内部的下载/校验/安装阶段实时反馈。
pub fn set_progress(id: &str, progress: u32, detail: &str) {
    if let Ok(mut g) = store().lock() {
        if let Some(t) = g.iter_mut().find(|t| t.id == id) {
            t.progress = progress.min(100);
            if !detail.is_empty() { t.detail = detail.into(); }
            t.updated_at = now_ms();
        }
    }
}

/// 更新当前运行步骤的详情文字。
pub fn step_detail(id: &str, idx: usize, detail: &str) {
    if let Ok(mut g) = store().lock() {
        if let Some(t) = g.iter_mut().find(|t| t.id == id) {
            if let Some(s) = t.steps.get_mut(idx) { s.detail = detail.into(); }
            t.updated_at = now_ms();
        }
    }
}

pub fn step_start(id: &str, idx: usize) {
    if let Ok(mut g) = store().lock() {
        if let Some(t) = g.iter_mut().find(|t| t.id == id) {
            if let Some(s) = t.steps.get_mut(idx) { s.status = "running".into(); s.detail = "正在准备…".into(); }
            t.current = idx + 1;
            if t.total > 0 { t.progress = (idx as u32 * 100) / t.total as u32; }
            t.updated_at = now_ms();
        }
    }
}

pub fn step_done(id: &str, idx: usize, ok: bool, detail: &str) {
    if let Ok(mut g) = store().lock() {
        if let Some(t) = g.iter_mut().find(|t| t.id == id) {
            if let Some(s) = t.steps.get_mut(idx) { s.status = if ok { "ok".into() } else { "error".into() }; s.detail = detail.to_string(); }
            if t.total > 0 { t.progress = (((idx + 1) as u32 * 100) / t.total as u32).min(100); }
            t.updated_at = now_ms();
        }
    }
}

pub fn finish(id: &str) {
    if let Ok(mut g) = store().lock() {
        if let Some(t) = g.iter_mut().find(|t| t.id == id) {
            let ok = t.steps.iter().filter(|s| s.status == "ok").count();
            let bad = t.steps.iter().filter(|s| s.status == "error").count();
            t.current = t.total; t.progress = 100; t.updated_at = now_ms(); t.finished_at = t.updated_at;
            t.status = if bad == 0 { "done".into() } else if ok == 0 { "error".into() } else { "partial".into() };
            t.detail = format!("完成：成功 {} 个，失败 {} 个", ok, bad);
        }
    }
}

pub fn fail(id: &str, detail: &str) {
    if let Ok(mut g) = store().lock() {
        if let Some(t) = g.iter_mut().find(|t| t.id == id) {
            t.status = "error".into(); t.detail = detail.to_string(); t.updated_at = now_ms(); t.finished_at = t.updated_at;
        }
    }
}

/// 是否有正在进行的更新/安装类任务：升级过程中不要再插播「发现 N 个更新」提醒。
pub fn has_running_update() -> bool {
    match store().lock() { Ok(g) => g.iter().any(|t| t.status == "running" && t.kind == "update"), Err(_) => false }
}

pub fn list() -> Value {
    let g = match store().lock() { Ok(g) => g, Err(_) => return json!({"ok": false, "error": "任务列表锁失效"}) };
    let mut tasks: Vec<&Task> = g.iter().collect();
    tasks.sort_by(|a, b| {
        let ar = if a.status == "running" { 0 } else { 1 }; let br = if b.status == "running" { 0 } else { 1 };
        ar.cmp(&br).then_with(|| b.updated_at.cmp(&a.updated_at))
    });
    let running = g.iter().filter(|t| t.status == "running").count();
    json!({"ok": true, "running": running, "tasks": tasks.iter().map(|t| to_json(t)).collect::<Vec<_>>()})
}

pub fn clear_finished() -> Value {
    if let Ok(mut g) = store().lock() { g.retain(|t| t.status == "running"); }
    json!({"ok": true})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn task_lifecycle_records_progress_and_clears_finished() {
        let id = create("update", "更新 2 个程序", &[("a".into(), "A".into()), ("b".into(), "B".into())]);
        step_start(&id, 0);
        step_done(&id, 0, true, "升级完成");
        step_start(&id, 1);
        step_done(&id, 1, false, "下载失败");
        finish(&id);
        let snapshot = list();
        let tasks = snapshot["tasks"].as_array().unwrap();
        let t = tasks.iter().find(|t| t["id"] == id.as_str()).unwrap();
        assert_eq!(t["status"], "partial");
        assert_eq!(t["progress"], 100);
        assert_eq!(t["steps"][0]["status"], "ok");
        assert_eq!(t["steps"][1]["status"], "error");
        clear_finished();
        let after = list();
        assert!(after["tasks"].as_array().unwrap().iter().all(|t| t["id"] != id.as_str()));
    }

    #[test]
    fn task_tracks_intra_item_progress_and_stage_detail() {
        let id = create("update", "更新 2 个程序", &[("a".into(), "A".into()), ("b".into(), "B".into())]);
        step_start(&id, 0);
        step_detail(&id, 0, "正在下载 A（50%）");
        set_progress(&id, 4, "第 1/2 个 · 正在下载 A（50%）");
        let snapshot = list();
        let tasks = snapshot["tasks"].as_array().unwrap();
        let t = tasks.iter().find(|t| t["id"] == id.as_str()).unwrap();
        assert_eq!(t["progress"], 4);
        assert!(t["detail"].as_str().unwrap().contains("正在下载 A"));
        assert_eq!(t["steps"][0]["detail"], "正在下载 A（50%）");
        step_done(&id, 0, true, "升级完成");
        let snapshot = list();
        let t = snapshot["tasks"].as_array().unwrap().iter().find(|t| t["id"] == id.as_str()).unwrap().clone();
        assert_eq!(t["progress"], 50);
        assert_eq!(t["steps"][0]["status"], "ok");
        clear_finished();
    }
}

