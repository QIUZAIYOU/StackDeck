/* StackDeck 运行时：把设计稿的静态页面接到后端命令上。
   在 Tauri 里跑时替换数据；在设计台/浏览器里打开时什么都不做，保持设计稿原样。 */
(function () {
  "use strict";
  const T = window.__TAURI__ && window.__TAURI__.core;
  let page = (location.pathname.split("/").pop() || "").replace(".html", "");
  if (page === "index" || page === "") page = "all"; // 入口就是「全部软件」这一屏
  if (page === "installers") page = "install"; // 安装包仓库已合并到安装与仓库的仓库管理页签
  if (!T || !T.invoke) { window.SD = { preview: true }; return; }

  const rawInvoke = T.invoke;
  const invokeInFlight = new Map();
  const SHARED_READ_CMDS = new Set(["list_programs", "list_github_sources", "list_web_sources", "list_winget_sources", "list_chocolatey_sources", "list_scoop_sources", "index_repo"]);
  /* ── 会话级只读数据缓存：切页复用上次读到的本机数据，不再重复扫描与闪骨架屏 ── */
  const DATA_CACHE_PREFIX = "sd.cache.v3.";
  const PAGE_CACHE_PREFIX = "sd.cache.page.v3.";
  const NAV_CACHE_KEY = "sd.cache.nav.v3";
  const CACHEABLE_READS = new Set([
    "app_info", "get_settings", "is_admin", "repo_dir_info", "data_dir_info", "startup_enabled", "close_behavior",
    "github_token_status", "migration_default_root", "diagnostics_info",
    "list_programs", "list_github_sources", "list_web_sources", "list_winget_sources", "list_chocolatey_sources",
    "list_scoop_sources", "index_repo", "list_history", "list_history_detailed", "list_traces", "driver_packages", "scan_drivers", "discovery_feed", "discovery_detail"
  ]);
  const PASSIVE_CMDS = new Set([
    "win_minimize", "win_maximize", "win_close", "log_frontend", "open_external_url", "open_project_link", "open_system_page",
    "open_diagnostics_dir", "pick_migration_folder", "migration_progress", "download_progress", "capture_status", "list_tasks",
    "clear_finished_tasks", "clear_diagnostics", "assess_migration", "normalize_migration_target", "capture_preview",
    "scan_residuals", "scan_residuals_detached", "load_trace", "winget_upgrade_plan", "notify_updates_if_needed", "get_update_state"
  ]);
  let cacheGen = 0;
  let pageInvokeKeys = new Set();
  let pageCleanups = [];
  let updateStateUnlisten = null;
  let navSeq = 0;
  function onPageLeave(fn) { pageCleanups.push(fn); }
  const cacheKeyOf = (cmd, args) => cmd + "|" + JSON.stringify(args || {});
  const cacheEnabled = (cmd, args) => CACHEABLE_READS.has(cmd) && !(cmd === "scan_drivers" && args && args.force === true);
  function cacheReadRaw(key) { try { return sessionStorage.getItem(DATA_CACHE_PREFIX + key); } catch (_) { return null; } }
  function cacheSet(key, value) { try { const raw = JSON.stringify(value); if (raw.length <= 4 * 1024 * 1024) sessionStorage.setItem(DATA_CACHE_PREFIX + key, raw); } catch (_) { /* 存储不可用或超限时退回重新读取 */ } }
  function invalidateDataCache() {
    cacheGen++;
    try { const kill = []; for (let i = 0; i < sessionStorage.length; i++) { const k = sessionStorage.key(i); if (k && k.startsWith(DATA_CACHE_PREFIX)) kill.push(k); } kill.forEach((k) => sessionStorage.removeItem(k)); } catch (_) {}
  }
  // 手动刷新/重试/写操作后的重载：先清缓存再刷新，保证重新读取最新本机数据。
  function reloadFresh() {
    invalidateDataCache();
    if (routerReady) { goPage(location.href, { replace: true }); return; }
    window.location.reload();
  }
  // 同一时刻多个页面区域请求同一份只读清单时共用一次后端调用与同一份返回数据；只读结果写入会话缓存。
  const invoke = (cmd, args) => {
    const cacheable = cacheEnabled(cmd, args);
    const key = cacheKeyOf(cmd, args);
    if (cacheable) {
      pageInvokeKeys.add(key);
      const raw = cacheReadRaw(key);
      if (raw != null) { try { return Promise.resolve(JSON.parse(raw)); } catch (_) {} }
    }
    const useDedupe = SHARED_READ_CMDS.has(cmd) || cacheable;
    const gen = cacheGen;
    const run = () => Promise.resolve().then(() => rawInvoke(cmd, args)).then((res) => {
      if (cacheable && res !== undefined && !(res && res.ok === false) && gen === cacheGen) cacheSet(key, res);
      if (!cacheable && !PASSIVE_CMDS.has(cmd)) invalidateDataCache();
      return res;
    }, (err) => { if (!cacheable && !PASSIVE_CMDS.has(cmd)) invalidateDataCache(); throw err; });
    if (!useDedupe) return run();
    const running = invokeInFlight.get(key);
    if (running) return running;
    const task = run().finally(() => { if (invokeInFlight.get(key) === task) invokeInFlight.delete(key); });
    invokeInFlight.set(key, task);
    return task;
  };
  const PAGE_SHARED_WARM = {
    all: ["list_programs", "list_github_sources", "index_repo", "list_web_sources", "list_winget_sources", "list_chocolatey_sources", "list_scoop_sources"],
    updates: ["list_github_sources", "list_web_sources", "list_winget_sources", "list_chocolatey_sources", "list_scoop_sources"],
    uninstall: ["list_programs"],
    install: ["index_repo", "list_traces"],
    installers: ["index_repo"],
    migrate: ["list_programs", "migration_default_root"],
    sources: ["list_github_sources", "github_token_status"],
    discover: ["discovery_feed"],
  };
  function isPageWarm(p) {
    try {
      const raw = sessionStorage.getItem(PAGE_CACHE_PREFIX + p);
      if (raw) {
        const keys = JSON.parse(raw);
        if (Array.isArray(keys) && keys.length && keys.every((k) => cacheReadRaw(k) != null)) return true;
      }
    } catch (_) {}
    const shared = PAGE_SHARED_WARM[p];
    return !!(shared && shared.every((cmd) => cacheReadRaw(cacheKeyOf(cmd, {})) != null));
  }
  function savePageCacheKeys() {
    try { sessionStorage.setItem(PAGE_CACHE_PREFIX + page, JSON.stringify([...pageInvokeKeys])); } catch (_) {}
  }
  const NAV_COUNTS = { all: ".n-all .nav-count", updates: ".n-updates .nav-count", install: ".n-install .nav-count", installers: ".n-installers .nav-count", migrate: ".n-migrate .nav-count", sources: ".n-sources .nav-count", uninstall: ".n-uninstall .nav-count", drivers: ".n-drivers .nav-count", discover: ".n-discover .nav-count" };
  function saveNavCounts() {
    const out = {};
    for (const k of Object.keys(NAV_COUNTS)) { const el = $(NAV_COUNTS[k]); if (el) { const t = (el.textContent || "").trim(); if (/^\d+$/.test(t)) out[k] = t; } }
    try { sessionStorage.setItem(NAV_CACHE_KEY, JSON.stringify(out)); } catch (_) {}
  }
  function restoreNavCounts() {
    let out = null;
    try { out = JSON.parse(sessionStorage.getItem(NAV_CACHE_KEY) || "null"); } catch (_) {}
    let any = false;
    for (const k of Object.keys(NAV_COUNTS)) {
      const val = out && out[k] != null ? String(out[k]) : "…";
      $$(NAV_COUNTS[k]).forEach((e) => { e.textContent = val; });
      if (val !== "…") any = true;
    }
    return any;
  }
  window.addEventListener("pagehide", saveNavCounts);
  const $ = (s, r) => (r || document).querySelector(s);
  const $$ = (s, r) => Array.from((r || document).querySelectorAll(s));
  const listen = window.__TAURI__.event && window.__TAURI__.event.listen;

  /* English UI: exact dictionary generated from real rendered pages plus static runtime messages. */
  function trText(s) { const d = window.__SD_I18N || {}; const t = String(s).trim(); if (!t) return s; let hit = d[t]; if (hit === undefined) { const p = window.__SD_I18N_PATTERNS || []; for (const pair of p) { const m = t.match(pair[0]); if (m) { hit = t.replace(pair[0], pair[1]); break; } } } if (hit === undefined) return s; return String(s).replace(t, hit); }
  function applyLanguage(root) { if (window.__sdLang !== "en-US") return; const d = window.__SD_I18N || {}; const base = root || document.body; const w = document.createTreeWalker(base, NodeFilter.SHOW_TEXT); let n; while ((n = w.nextNode())) { if (!/[一-鿿]/.test(n.nodeValue)) continue; const v = trText(n.nodeValue); if (v !== n.nodeValue) n.nodeValue = v; } const all = base.querySelectorAll ? base.querySelectorAll("[placeholder],[title],[aria-label]") : []; for (const el of all) { for (const a of ["placeholder", "title", "aria-label"]) { const val = el.getAttribute(a); if (val && /[一-鿿]/.test(val)) { const v = trText(val); if (v !== val) el.setAttribute(a, v); } } } if (/[一-鿿]/.test(document.title)) document.title = trText(document.title); document.documentElement.lang = "en-US"; }
  let langObserver = null;
  function translateNode(n) { if (!n) return; if (n.nodeType === 3) { if (/[\u4e00-\u9fff]/.test(n.nodeValue)) { const v = trText(n.nodeValue); if (v !== n.nodeValue) n.nodeValue = v; } } else if (n.nodeType === 1) { applyLanguage(n); for (const a of ["placeholder", "title", "aria-label"]) { const val = n.getAttribute(a); if (val && /[\u4e00-\u9fff]/.test(val)) n.setAttribute(a, trText(val)); } } }
  function startLanguageObserver() { if (window.__sdLang !== "en-US" || langObserver) return; langObserver = new MutationObserver((mutations) => { langObserver.disconnect(); try { for (const m of mutations) { if (m.type === "characterData") { translateNode(m.target); } else { for (const n of m.addedNodes) translateNode(n); } } } finally { langObserver.observe(document.body, { childList: true, subtree: true, characterData: true }); } }); langObserver.observe(document.body, { childList: true, subtree: true, characterData: true }); }
  window.applyLanguage = applyLanguage;


  /* 设计稿里的样例只属于设计台。正式窗口在后端返回前不展示任何样例数字、程序名或活动。 */
  function loadingText(text) { return `<p class="small muted" style="padding:16px;margin:0">${esc(text)}</p>`; }
  function skeletonListHtml(label, rows) {
    const n = Math.max(1, Number(rows) || 4);
    return '<div class="sd-inline-skeleton" role="status" aria-live="polite"><p class="sd-load-title"><i class="sd-spinner" aria-hidden="true"></i><span>' + esc(label || "正在读取…") + '</span></p><div class="sd-skel-rows">' + '<i class="sd-skel"></i>'.repeat(n) + '</div></div>';
  }
  function emptyHtml(title, desc) { return `<div class="state-card" style="margin:14px;border:0;box-shadow:none"><h3>${esc(title)}</h3><p>${esc(desc)}</p></div>`; }
  function loadingHtml() {
    const stat = '<i class="sd-skel"></i>'.repeat(4);
    const row = '<i class="sd-skel"></i>'.repeat(5);
    return '<p class="sd-load-title"><i class="sd-spinner" aria-hidden="true"></i><span>正在读取本机数据…</span></p>'
      + '<div class="sd-skel is-heading"></div><div class="sd-skel is-line"></div><div class="sd-skel is-line is-short"></div>'
      + '<div class="sd-skel-stats">' + stat + '</div><div class="sd-skel-rows">' + row + '</div>';
  }
  function showDataLoading() {
    document.documentElement.setAttribute("data-booting", "1");
    const pageInner = $(".page-inner");
    if (!pageInner || $(".sd-data-loading", pageInner)) return;
    pageInner.setAttribute("aria-busy", "true");
    const box = document.createElement("div");
    box.className = "sd-data-loading";
    box.setAttribute("role", "status");
    box.setAttribute("aria-live", "polite");
    box.setAttribute("aria-label", "正在读取本机数据");
    box.innerHTML = loadingHtml();
    const heading = $(".page-heading", pageInner);
    if (heading && heading.parentNode === pageInner) pageInner.insertBefore(box, heading.nextSibling);
    else pageInner.appendChild(box);
  }
  function clearDemo() {
    restoreNavCounts();
    // 这些设计稿专属区块无论冷暖都要清理，避免缓存命中时把设计稿里的侧栏/按钮一起带出来。
    if (page === "activity" || page === "history") {
      const side = $(".split-2 > .stack-sm"); if (side) side.remove();
      $$(".heading-actions").forEach((e) => e.remove());
    }
    if (isPageWarm(page)) { document.documentElement.removeAttribute("data-booting"); return; }
    showDataLoading();
    const meta = $(".topmeta"); if (meta) meta.textContent = "正在读取本机数据…";
    if (page === "sources") {
      const grid = $(".gh-grid"); if (grid) grid.innerHTML = skeletonListHtml("正在读取更新源…", 4);
      $$(".stats .stat-value").forEach((e) => { e.textContent = "—"; });
      $$(".stats .stat-foot").forEach((e) => { e.textContent = ""; });
      $$(".chips").forEach((e) => { e.innerHTML = ""; });
      const add = $$(".heading-actions .btn-primary")[0]; if (add) add.style.display = "none";
    }
    if (page === "activity") {
      const tl = $(".timeline"); if (tl) tl.innerHTML = skeletonListHtml("正在读取活动记录…", 6);
    }
    if (page === "history") {
      const list = $(".split-2 > .panel .panel-body"); if (list) list.innerHTML = skeletonListHtml("正在读取历史记录…", 5);
      const foot = $(".split-2 > .panel .panel-foot"); if (foot) foot.innerHTML = "";
    }
  }

  /* 自绘标题栏：按钮、最大化图标切换、管理员标识 */
  function setupTaskCenter() {
    if (window.__sdTaskCenter || window.__sdTaskCenterReady) return;
    const btn = $("[data-task-toggle]"); if (!btn) return;
    window.__sdTaskCenterReady = true;
    const pop = document.createElement("section"); pop.className = "task-pop"; pop.id = "task-pop"; pop.hidden = true; pop.setAttribute("aria-label", "当前任务");
    pop.innerHTML = '<div class="task-pop-head"><div><strong>当前任务</strong><span class="small muted" data-task-summary></span></div><button class="link-btn" type="button" data-task-clear>清理已完成</button></div><div class="task-pop-list" data-task-list></div>';
    document.body.appendChild(pop);
    const listEl = $("[data-task-list]", pop), sumEl = $("[data-task-summary]", pop);
    let open = false, timer = null, running = 0, tasks = [];
    const cancelling = new Set();
    const label = (st, progress) => st === "running" ? ("进行中 " + Number(progress || 0) + "%") : st === "done" ? "已完成" : st === "partial" ? "部分完成" : st === "cancelled" ? "已停止" : "失败";
    let taskListSig = "";
    const render = (out) => {
      const prevRunning = running;
      tasks = out.tasks || []; running = Number(out.running || 0);
      if (prevRunning > 0 && running === 0) { invalidateDataCache(); refreshNavCounts().catch(() => {}); }
      const badge = $("[data-task-badge]", btn);
      if (badge) { const bt = running > 0 ? String(running) : ""; if (badge.textContent !== bt) badge.textContent = bt; if (badge.hidden !== (running <= 0)) badge.hidden = running <= 0; }
      btn.classList.toggle("is-busy", running > 0);
      if (!open) return;
      const sumText = running + " 个进行中 · " + Math.max(0, tasks.length - running) + " 个已结束";
      if (sumEl.textContent !== sumText) sumEl.textContent = sumText;
      const elapsedOf = (t) => { const from = Number(t.created_at || 0); if (!from) return ""; const end = t.status === "running" ? Date.now() : Number(t.finished_at || Date.now()); return durationText(Math.max(0, end - from)); };
      for (const id of Array.from(cancelling)) { if (!tasks.some((t) => t.id === id && t.status === "running")) cancelling.delete(id); }
      const shown = tasks.slice(0, 12);
      // 结构签名：任务集合、标题、状态、步骤状态变化时才重建节点；进度与耗时只原地改文字/宽度，避免 700ms 轮询闪烁。
      const sig = shown.map((t) => [t.id, t.title || "", t.status, (t.steps || []).map((st) => st.status + ":" + (st.name || st.id || "")).join(",")].join(":")).join("|");
      if (sig !== taskListSig || listEl.children.length === 0) {
        taskListSig = sig;
        listEl.innerHTML = shown.length ? shown.map((t) => {
          const run = t.status === "running";
          const stopping = cancelling.has(t.id) || /正在停止/.test(t.detail || "");
          const stopBtn = run ? '<button class="btn btn-sm btn-danger task-stop-btn" type="button" data-task-cancel="' + esc(t.id) + '"' + (stopping ? " disabled" : "") + '>' + (stopping ? "正在停止…" : "停止更新") + '</button>' : "";
          const stepsHtml = Array.isArray(t.steps) && t.steps.length ? '<div class="task-steps">' + t.steps.map((st) => '<div class="task-step is-' + esc(st.status) + '"><span class="task-step-dot"></span><div class="task-step-main"><strong>' + esc(st.name || st.id) + '</strong><span data-task-step-text></span></div></div>').join("") + '</div>' : "";
          return '<article class="task-item is-' + esc(t.status) + '" data-task-id="' + esc(t.id) + '"><div class="task-item-top"><strong>' + esc(t.title) + '</strong><span class="task-status is-' + esc(t.status) + '" data-task-status></span></div><div class="task-item-detail"><span data-task-detail></span><span data-task-elapsed></span></div><div class="task-bar"><i data-task-bar></i></div>' + (stopBtn ? '<div class="task-item-actions">' + stopBtn + '</div>' : "") + stepsHtml + '</article>';
        }).join("") : '<div class="task-empty">没有正在进行的任务。批量更新和单个更新会在后台运行，切换页面不会中断。</div>';
      }
      if (!shown.length) return;
      const itemById = new Map();
      $$(".task-item", listEl).forEach((el) => itemById.set(el.getAttribute("data-task-id"), el));
      shown.forEach((t) => {
        const el = itemById.get(t.id); if (!el) return;
        const run = t.status === "running";
        const status = label(t.status, t.progress);
        const statusEl = $("[data-task-status]", el); if (statusEl && statusEl.textContent !== status) statusEl.textContent = status;
        const detailEl = $("[data-task-detail]", el); const dt = t.detail || ""; if (detailEl && detailEl.textContent !== dt) detailEl.textContent = dt;
        const elapsed = elapsedOf(t);
        const elapsedEl = $("[data-task-elapsed]", el); const et = elapsed ? ((run ? " · 已用时 " : " · 耗时 ") + elapsed) : ""; if (elapsedEl && elapsedEl.textContent !== et) elapsedEl.textContent = et;
        const barEl = $("[data-task-bar]", el); const w = Math.max(0, Math.min(100, Number(t.progress || 0))) + "%"; if (barEl && barEl.style.width !== w) barEl.style.width = w;
        const stopBtn = $("[data-task-cancel]", el);
        if (stopBtn) { const stopping = cancelling.has(t.id) || /正在停止/.test(t.detail || ""); const txt = stopping ? "正在停止…" : "停止更新"; if (stopBtn.textContent !== txt) stopBtn.textContent = txt; if (stopBtn.disabled !== stopping) stopBtn.disabled = stopping; }
        const stepEls = $$(".task-step", el);
        (t.steps || []).forEach((st, i) => {
          const sEl = stepEls[i]; if (!sEl) return;
          const stepText = st.detail || (st.status === "pending" ? "等待中" : st.status === "running" ? "进行中…" : st.status === "cancelled" ? "已停止，未执行" : "");
          const tx = stepText ? " · " + stepText : "";
          const tEl = $("[data-task-step-text]", sEl);
          if (tEl && tEl.textContent !== tx) tEl.textContent = tx;
        });
      });
    };
    const poll = async () => {
      try { const out = await invoke("list_tasks"); if (out && out.ok) render(out); } catch (_) {}
      schedule();
    };
    const schedule = () => { clearTimeout(timer); timer = setTimeout(poll, open ? 700 : (running > 0 ? 900 : 2800)); };
    btn.onclick = (e) => { e.stopPropagation(); open = !open; pop.hidden = !open; btn.classList.toggle("is-open", open); if (open) poll(); else schedule(); };
    pop.addEventListener("click", (e) => {
      if (e.target.closest("[data-task-clear]")) { invoke("clear_finished_tasks").then(poll).catch(() => {}); return; }
      const stopBtn = e.target.closest("[data-task-cancel]"); if (!stopBtn || stopBtn.disabled) return;
      const id = stopBtn.dataset.taskCancel; if (!id || cancelling.has(id)) return;
      cancelling.add(id); stopBtn.disabled = true; stopBtn.textContent = "正在停止…";
      invoke("cancel_update_batch", { taskId: id }).then((out) => {
        if (!out || !out.ok) { cancelling.delete(id); toast((out && out.error) || "停止失败", true); }
        else toast("正在停止更新，等待当前步骤完成…");
        poll();
      }).catch((err) => { cancelling.delete(id); toast(String(err), true); });
    });
    document.addEventListener("click", (e) => { if (open && !pop.contains(e.target) && !btn.contains(e.target)) { open = false; pop.hidden = true; btn.classList.remove("is-open"); schedule(); } });
    document.addEventListener("keydown", (e) => { if (e.key === "Escape" && open) { open = false; pop.hidden = true; btn.classList.remove("is-open"); schedule(); } });
    window.__sdTaskCenter = { poll, open: () => { open = true; pop.hidden = false; btn.classList.add("is-open"); poll(); } };
    poll();
  }

  function wireChrome() {
    const controls = {
      minimize: () => invoke("win_minimize"),
      maximize: async () => {
        const r = await invoke("win_maximize");
        const btn = $('.winbtn[data-win="maximize"]');
        if (btn && r && r.ok) {
          const name = r.maximized ? "ic-restore" : "ic-maximize";
          const use = $("use", btn);
          if (use) use.setAttribute("href", "icons.svg#" + name);
          btn.setAttribute("aria-label", r.maximized ? "还原" : "最大化");
          btn.setAttribute("title", r.maximized ? "还原" : "最大化");
        }
      },
      close: () => invoke("win_close"),
    };
    $$(".winbtn").forEach((b) => {
      const act = b.dataset.win;
      if (!controls[act]) return;
      b.addEventListener("click", async (e) => {
        e.preventDefault();
        e.stopPropagation();
        await controls[act]();
      });
    });
    document.addEventListener("keydown", (e) => {
      if ((e.ctrlKey || e.metaKey) && String(e.key || "").toLowerCase() === "k") {
        const inp = $(".toolbar .search input");
        if (inp && inp.offsetParent !== null) { e.preventDefault(); inp.focus(); inp.select(); }
      }
    });
    // 双击顶栏空白处 = 最大化/还原
    const bar = $(".topbar");
    if (bar) bar.addEventListener("dblclick", (e) => {
      if (e.target.closest(".winbtn, .admin-chip, a, button")) return;
      controls.maximize();
    });
  }

  async function markAdmin() {
    try {
      const admin = await invoke("is_admin");
      if (admin) document.documentElement.classList.add("is-admin");
    } catch (_) { /* 取不到就当非管理员 */ }
  }
  const esc = (s) => String(s == null ? "" : s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
  function logDiag(level, scope, message) {
    try { invoke("log_frontend", { level: String(level || "info"), scope: String(scope || "runtime"), message: String(message == null ? "" : message).slice(0, 4000) }).catch(() => {}); } catch (_) {}
  }
  window.addEventListener("error", (e) => logDiag("error", "window", (e.message || "script error") + (e.filename ? " @ " + e.filename + ":" + e.lineno : "")));
  window.addEventListener("unhandledrejection", (e) => logDiag("error", "promise", (e.reason && (e.reason.stack || e.reason.message)) || String(e.reason)));

  /* ── 自绘居中弹窗：替代 WebView 原生 confirm / alert / prompt ── */
  function sdOpenDialog(opts) {
    return new Promise((resolve) => {
      const o = opts || {};
      let mask = document.getElementById("sd-dialog-mask");
      if (mask) mask.remove();
      mask = document.createElement("div");
      mask.id = "sd-dialog-mask";
      mask.className = "sd-dialog-mask";
      mask.setAttribute("role", "dialog");
      mask.setAttribute("aria-modal", "true");
      mask.setAttribute("aria-label", o.title || "确认");
      const hasInput = o.input === true;
      const showCancel = o.cancel !== false;
      const okText = o.okText || "确定";
      const cancelText = o.cancelText || "取消";
      mask.innerHTML = '<div class="sd-dialog-card"><div class="sd-dialog-head"><h3>' + esc(o.title || "请确认") + '</h3></div>'
        + '<div class="sd-dialog-body">' + (o.html || esc(o.message || "").replace(/\n/g, "<br>")) + '</div>'
        + (hasInput ? '<input class="input sd-dialog-input" type="text" aria-label="输入" value="' + esc(o.defaultValue || "") + '" spellcheck="false">' : "")
        + '<div class="sd-dialog-actions">' + (showCancel ? '<button class="btn btn-sm" type="button" data-sd-dialog-cancel>' + esc(cancelText) + '</button>' : "")
        + '<button class="btn btn-sm ' + (o.danger ? "btn-danger" : "btn-signal") + '" type="button" data-sd-dialog-ok>' + esc(okText) + '</button></div></div>';
      document.body.appendChild(mask);
      const input = hasInput ? $(".sd-dialog-input", mask) : null;
      let done = false;
      const finish = (val) => {
        if (done) return; done = true;
        document.removeEventListener("keydown", onKey, true);
        mask.remove();
        resolve(val);
      };
      const accept = () => finish(hasInput ? (input ? input.value.trim() : "") : true);
      const cancel = () => finish(hasInput ? null : false);
      const onKey = (e) => {
        if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); cancel(); }
        else if (e.key === "Enter") { const tag = (e.target && e.target.tagName) || ""; if (hasInput || tag !== "TEXTAREA") { e.preventDefault(); e.stopPropagation(); accept(); } }
      };
      $$("[data-sd-dialog-ok]", mask).forEach((b) => { b.onclick = accept; });
      $$("[data-sd-dialog-cancel]", mask).forEach((b) => { b.onclick = cancel; });
      mask.addEventListener("mousedown", (e) => { if (e.target === mask) cancel(); });
      document.addEventListener("keydown", onKey, true);
      setTimeout(() => { if (input) { input.focus(); input.select(); } else { const b = $("[data-sd-dialog-ok]", mask); if (b) b.focus(); } }, 0);
    });
  }
  function sdConfirm(message, opts) { return sdOpenDialog(Object.assign({ title: "请确认", message: String(message == null ? "" : message) }, opts || {}, { input: false })); }
  function sdAlert(message, opts) { return sdOpenDialog(Object.assign({ title: "提示", message: String(message == null ? "" : message), cancel: false }, opts || {}, { input: false })); }
  function sdPrompt(message, defaultValue, opts) { return sdOpenDialog(Object.assign({ title: "请输入", message: String(message == null ? "" : message), defaultValue: defaultValue == null ? "" : String(defaultValue) }, opts || {}, { input: true })); }
  // 通用弹窗：带标题、可滚动正文、关闭按钮与自定义操作区，供捕获安装、追踪清单、更新提示与驱动统计复用。
  function sdShowModal(opts) {
    const o = opts || {};
    const id = o.id || "sd-modal";
    const old = document.getElementById(id); if (old) old.remove();
    const mask = document.createElement("div");
    mask.id = id; mask.className = "sd-dialog-mask";
    mask.setAttribute("role", "dialog"); mask.setAttribute("aria-modal", "true"); mask.setAttribute("aria-label", o.title || "对话框");
    mask.innerHTML = '<div class="sd-dialog-card"' + (o.width ? ' style="width:' + o.width + '"' : "") + '><div class="sd-dialog-head" style="display:flex;align-items:center;gap:12px"><h3 style="flex:1;min-width:0;margin:0">' + esc(o.title || "") + '</h3>' + (o.closable === false ? "" : '<button class="icon-btn" type="button" data-sd-modal-close aria-label="关闭"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-x"></use></svg></button>') + '</div><div class="sd-dialog-body">' + (o.html || "") + '</div>' + (o.actions ? '<div class="sd-dialog-actions">' + o.actions + '</div>' : "") + '</div>';
    document.body.appendChild(mask);
    let closed = false;
    let onKey = null;
    const close = () => {
      if (closed) return; closed = true;
      if (onKey) document.removeEventListener("keydown", onKey, true);
      mask.remove();
      if (typeof o.onClose === "function") { try { o.onClose(); } catch (_) {} }
    };
    onKey = (e) => {
      if (e.key !== "Escape") return;
      const top = Array.prototype.slice.call(document.querySelectorAll(".sd-dialog-mask")).pop();
      if (top !== mask) return;
      e.preventDefault(); e.stopPropagation(); close();
    };
    document.addEventListener("keydown", onKey, true);
    $$("[data-sd-modal-close]", mask).forEach((b) => { b.onclick = close; });
    mask.addEventListener("mousedown", (e) => { if (e.target === mask) close(); });
    setTimeout(() => { const first = $("input, select, textarea, button", mask); if (first && first.offsetParent !== null) { try { first.focus(); } catch (_) {} } }, 0);
    return { mask, body: $(".sd-dialog-body", mask), actions: $(".sd-dialog-actions", mask), close };
  }
  /* ── 所有搜索框聚焦时在右侧显示清空按钮，清空后重新触发页面筛选 ── */
  const ensureSearchClear = (target) => {
    const inp = target && target.closest ? target.closest(".search input") : null;
    if (!inp) return;
    const box = inp.closest(".search"); if (!box) return;
    let btn = box.querySelector(".sd-search-clear");
    if (!btn) {
      btn = document.createElement("button");
      btn.type = "button"; btn.className = "sd-search-clear"; btn.setAttribute("aria-label", "清空搜索"); btn.title = "清空搜索";
      btn.innerHTML = '<svg class="icon" aria-hidden="true"><use href="icons.svg#ic-x"></use></svg>';
      box.appendChild(btn);
    }
    box.classList.add("is-focused");
  };
  document.addEventListener("focusin", (e) => ensureSearchClear(e.target));
  document.addEventListener("focus", (e) => ensureSearchClear(e.target), true);
  document.addEventListener("pointerdown", (e) => ensureSearchClear(e.target));
  document.addEventListener("focusout", (e) => {
    const box = e.target && e.target.closest ? e.target.closest(".search") : null; if (!box) return;
    setTimeout(() => { if (!box.contains(document.activeElement)) box.classList.remove("is-focused"); }, 0);
  });
  document.addEventListener("click", (e) => {
    const btn = e.target && e.target.closest ? e.target.closest(".sd-search-clear") : null;
    if (!btn) return;
    const box = btn.closest(".search"); const inp = box ? box.querySelector("input") : null;
    if (!inp) return;
    if (inp.value !== "") { inp.value = ""; inp.dispatchEvent(new Event("input", { bubbles: true })); inp.dispatchEvent(new Event("change", { bubbles: true })); }
    inp.focus();
  });

  // 屏蔽 WebView2 原生右键菜单（刷新、另存为、打印、更多工具等），输入框仍可用 Ctrl+C / Ctrl+V。
  document.addEventListener("contextmenu", (e) => { e.preventDefault(); }, true);
  let sdResizeTimer = 0;
  window.addEventListener("resize", () => {
    const rootEl = document.documentElement;
    if (!rootEl.classList.contains("sd-resizing")) rootEl.classList.add("sd-resizing");
    clearTimeout(sdResizeTimer);
    sdResizeTimer = setTimeout(() => rootEl.classList.remove("sd-resizing"), 180);
  }, { passive: true });
  /* ── 页面切换/重载时的输入草稿与视图状态（sessionStorage，只保留当前应用会话） ── */
  function uiSessionGet(key, fallback) { try { const raw = sessionStorage.getItem("sd.ui." + key); return raw == null ? fallback : JSON.parse(raw); } catch (_) { return fallback; } }
  function uiSessionSet(key, value) { try { sessionStorage.setItem("sd.ui." + key, JSON.stringify(value)); } catch (_) { /* 无存储时忽略 */ } }
  function bindDraftInput(el, key) {
    if (!el) return;
    const saved = uiSessionGet("draft." + key, null);
    if (typeof saved === "string" && el.value === "") el.value = saved;
    const save = () => uiSessionSet("draft." + key, el.value);
    el.addEventListener("input", save); el.addEventListener("change", save);
  }
  function clearDraft(keys) { (keys || []).forEach((k) => uiSessionSet("draft." + k, "")); }
  let PAGE_TEMPLATE = (($(".page-inner") || {}).innerHTML) || "";
  clearDemo();

  function human(bytes) {
    const u = ["B", "KB", "MB", "GB", "TB"];
    let n = Number(bytes || 0), i = 0;
    while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
    return i === 0 ? n + " " + u[i] : n.toFixed(1) + " " + u[i];
  }
  function timeText(unix) {
    if (!unix) return "";
    const d = new Date(unix * 1000);
    const p = (n) => String(n).padStart(2, "0");
    return `${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`;
  }
  function durationText(ms) {
    const total = Math.max(0, Math.floor(Number(ms || 0) / 1000));
    const h = Math.floor(total / 3600), m = Math.floor((total % 3600) / 60), sec = total % 60;
    const pp = (n) => String(n).padStart(2, "0");
    return h > 0 ? (h + ":" + pp(m) + ":" + pp(sec)) : (pp(m) + ":" + pp(sec));
  }
  function toast(msg, bad) {
    let el = $("#sd-toast");
    if (!el) {
      el = document.createElement("div");
      el.id = "sd-toast";
      el.style.cssText = "position:fixed;left:50%;bottom:28px;transform:translateX(-50%);z-index:99;padding:9px 16px;border-radius:9px;font-size:12.5px;box-shadow:0 8px 26px rgba(8,22,17,.28);background:#0D1A16;color:#EAF7F1;max-width:70vw;";
      document.body.appendChild(el);
    }
    el.style.background = bad ? "#9E352B" : "#0D1A16";
    el.textContent = msg;
    if (bad) logDiag("error", "toast", msg);
    el.style.opacity = "1";
    clearTimeout(el._t);
    el._t = setTimeout(() => { el.style.opacity = "0"; }, 2600);
  }

  /* ── 页面骨架填充 ─────────────────────────────── */
  function setNavCounts(state) {
    const c = state.counts || {};
    const set = (sel, v) => { const e = $(sel); if (e) e.textContent = v; };
    set(".n-all .nav-count", c.programs ?? 0);
    set(".n-updates .nav-count", c.updates ?? 0);
    set(".n-install .nav-count", (state.repo || []).length);
    set(".n-sources .nav-count", (state.sources || []).length);
    set(".n-installers .nav-count", (state.repo || []).length);
    set(".n-uninstall .nav-count", (state.programs || []).length);
  }
  let sdGithubSourceCount = 0, sdWebSourceCount = 0, sdWingetSourceCount = 0, sdChocolateySourceCount = 0, sdScoopSourceCount = 0;
  let webSourcesRefresh = null;
  let sdGithubUpdateCount = 0, sdWebUpdateCount = 0, sdWingetUpdateCount = 0, sdChocolateyUpdateCount = 0, sdScoopUpdateCount = 0;
  let sdPendingUpdateCount = null;
  let sourceQuery = "";
  let navRefreshSeq = 0;
  const isPendingWebSource = (w) => !!(w && w.status === "ok" && w.update_available && w.download_url);
  function syncUpdateCounts() {
    const total = sdPendingUpdateCount !== null ? sdPendingUpdateCount : (sdGithubUpdateCount + sdWebUpdateCount + sdWingetUpdateCount + sdChocolateyUpdateCount + sdScoopUpdateCount);
    $$(".n-updates .nav-count").forEach((e) => { e.textContent = String(total); });
    saveNavCounts();
  }
  function syncSourceCounts() {
    const total = sdGithubSourceCount + sdWebSourceCount + sdWingetSourceCount + sdChocolateySourceCount + sdScoopSourceCount;
    $$(".n-sources .nav-count").forEach((e) => { e.textContent = String(total); });
    const gh = $("#source-tabs [data-src-count='github']"); if (gh) gh.textContent = String(sdGithubSourceCount);
    const web = $("#source-tabs [data-src-count='web']"); if (web) web.textContent = String(sdWebSourceCount);
    const wg = $("#source-tabs [data-src-count='winget']"); if (wg) wg.textContent = String(sdWingetSourceCount);
    const choco = $("#source-tabs [data-src-count='chocolatey']"); if (choco) choco.textContent = String(sdChocolateySourceCount);
    const scoopEl = $("#source-tabs [data-src-count='scoop']"); if (scoopEl) scoopEl.textContent = String(sdScoopSourceCount);
    saveNavCounts();
  }
  async function refreshNavCounts() {
    const seq = ++navRefreshSeq;
    const set = (sel, n, all) => { (all ? $(sel) : [$(sel)]).forEach((e) => { if (e && e.textContent !== n) e.textContent = n; }); };
    const results = await Promise.all([
      invoke("list_programs").catch(() => null),
      invoke("list_github_sources").catch(() => null),
      invoke("index_repo").catch(() => null),
      invoke("list_web_sources").catch(() => null),
      invoke("list_winget_sources").catch(() => null),
      invoke("list_chocolatey_sources").catch(() => null),
      invoke("list_scoop_sources").catch(() => null),
      invoke("migration_default_root").catch(() => null),
      invoke("github_token_status").catch(() => null),
    ]);
    const progs = (results[0] && results[0].ok && results[0].items) || [];
    const srcs = (results[1] && results[1].ok && results[1].items) || [];
    const repo = (results[2] && results[2].ok && results[2].items) || [];
    const webs = (results[3] && results[3].ok && results[3].items) || [];
    const wgs = (results[4] && results[4].ok && results[4].items) || [];
    const chs = (results[5] && results[5].ok && results[5].items) || [];
    const scs = (results[6] && results[6].ok && results[6].items) || [];
    // 页面渲染期间如果有更新的计数写入（syncUpdateCounts/syncSourceCounts 会递增 seq），丢弃这次旧结果，避免旧计数覆盖新计数。
    if (seq !== navRefreshSeq) return;
    sdGithubSourceCount = srcs.length; sdWebSourceCount = webs.length; sdWingetSourceCount = wgs.length; sdChocolateySourceCount = chs.length; sdScoopSourceCount = scs.length;
    sdGithubUpdateCount = srcs.filter(hasNewer).length;
    sdWebUpdateCount = webs.filter(isPendingWebSource).length;
    sdWingetUpdateCount = wgs.filter((w) => w && w.status === "ok" && w.update_available).length;
    sdChocolateyUpdateCount = chs.filter((c) => c && c.status === "ok" && c.update_available).length;
    sdScoopUpdateCount = scs.filter((c) => c && c.status === "ok" && c.update_available).length;
    sdPendingUpdateCount = dedupePendingSources(srcs, webs, wgs, chs, scs).length;
    set(".n-all .nav-count", progs.length);
    set(".n-uninstall .nav-count", progs.length);
    set(".n-migrate .nav-count", progs.filter((p) => String(p.install_location || "").trim()).length);
    syncUpdateCounts();
    syncSourceCounts();
    set(".n-install .nav-count", repo.length);
    set(".n-installers .nav-count", repo.length);
    saveNavCounts();
  }
  function setTopMeta(text) { const e = $(".topmeta"); if (e && e.textContent !== text) e.textContent = text; }

  /* ── 行渲染（与设计稿 DOM 一致） ───────────────── */
  function rowSoft(p, active, update) {
    const prov = p.provenance || "";
    const tag =
      prov === "github" ? '<span class="tag tag-github"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-github"></use></svg>GitHub</span>' :
      prov === "msi" ? '<span class="tag tag-msi">MSI</span>' :
      prov === "store" ? '<span class="tag tag-store">商店</span>' :
      prov === "winget" ? '<span class="tag tag-winget">winget</span>' :
      prov === "untraced" ? '<span class="tag tag-untraced">未追踪</span>' : "";
    const ver = update
      ? `<span class="version-chip is-update">${esc(p.version || "?")} → ${esc(update)}</span>`
      : `<span class="version-chip">${esc(p.version || "—")}</span>`;
    const status = update ? '<span class="tag tag-ok">有更新</span>' :
      (p.traced ? '<span class="tag tag-muted">已最新</span>' : '<span class="tag tag-warn">未追踪</span>');
    const sub = [p.publisher, p.size_kb ? human(p.size_kb * 1024) : "", p.install_location || p.install_date].filter(Boolean);
    return `<article class="soft${active ? " is-active" : ""}" data-id="${esc(p.id)}" data-name="${esc(p.name)}">
      <span class="soft-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-${/visual studio|code/i.test(p.name) ? "cube" : /git/i.test(p.name) ? "terminal" : "window"}"></use></svg></span>
      <div class="soft-main">
        <div class="soft-title"><span class="soft-name">${esc(p.name)}</span>${tag}</div>
        <div class="soft-sub">${sub.map((s) => `<span>${esc(s)}</span>`).join('<span class="dot"></span>')}</div>
      </div>
      <div class="soft-side">${ver}${status}</div>
      <svg class="soft-caret icon" aria-hidden="true"><use href="icons.svg#ic-chevron-right"></use></svg>
    </article>`;
  }

  /* ── 各页 ─────────────────────────────────────── */
  async function pageAll(state) {
    const list = $(".soft-list");
    const progs = state.programs || [];
    const upd = new Map((state.sources || []).filter((s) => s.latest_version).map((s) => [s.program.toLowerCase(), s.latest_version]));
    if (list) {
      list.innerHTML = progs.slice(0, 60).map((p, i) => rowSoft(p, i === 0, upd.get(p.name.toLowerCase()))).join("");
    }
    const stat = $$(".stat-value");
    if (stat[0]) stat[0].textContent = progs.length;
    if (stat[1]) stat[1].textContent = (state.counts && state.counts.updates) || 0;
    if (stat[2]) stat[2].textContent = progs.filter((p) => !p.traced).length;
    if (stat[3]) stat[3].innerHTML = (state.repo || []).length + "<small>个</small>";
    setTopMeta(`共 ${progs.length} 个程序 · 核对 ${timeText(Date.now() / 1000)}`);

    // 选中行 → 详情
    const detail = $(".detail");
    function show(p) {
      if (!detail) return;
      const updV = upd.get(p.name.toLowerCase());
      $(".detail-name", detail).textContent = p.name;
      $(".detail-pub", detail).textContent = [p.publisher, p.size_kb ? human(p.size_kb * 1024) : ""].filter(Boolean).join(" · ");
      const kv = $(".kv", detail);
      if (kv) {
        kv.innerHTML = [
          ["当前版本", `<span class="mono">${esc(p.version || "—")}</span>`],
          ["安装日期", esc(p.install_date || "未知")],
          ["安装目录", `<span class="mono">${esc(p.install_location || "未登记")}</span>`],
          ["卸载命令", `<span class="mono">${esc((p.uninstall_string || "未登记").slice(0, 60))}</span>`],
          ["注册表项", `<span class="mono">${esc((p.registry_key || "").replace(/^.*::/, "").slice(0, 44))}</span>`],
          ["位数", p.is_64 ? "64 位" : "32 位"],
        ].map(([k, v]) => `<dt>${k}</dt><dd>${v}</dd>`).join("");
      }
      const btn = $(".detail-actions .btn-signal span", detail);
      if (btn) btn.textContent = updV ? `更新到 ${updV}` : "检查更新";
      const del = $(".detail-actions .btn-danger", detail);
      if (del) del.onclick = () => { try { sessionStorage.setItem("sd_uninstall_target", JSON.stringify({ id: p.id, name: p.name })); } catch (_) {} goPage("uninstall.html#" + encodeURIComponent(p.id)); };
    }
    $$(".soft").forEach((el) => {
      el.style.cursor = "pointer";
      el.addEventListener("click", () => {
        $$(".soft").forEach((x) => x.classList.remove("is-active"));
        el.classList.add("is-active");
        const p = progs.find((x) => x.id === el.dataset.id);
        if (p) show(p);
      });
    });
    if (progs[0]) show(progs[0]);

    const search = $(".search input");
    if (search) search.addEventListener("input", () => {
      const q = search.value.trim().toLowerCase();
      $$(".soft").forEach((el) => {
        el.style.display = !q || (el.dataset.name || "").toLowerCase().includes(q) ? "" : "none";
      });
    });
  }

  async function pageUninstall(state) {
    const list = $(".soft-list");
    const progs = state.programs || [];
    if (list) list.innerHTML = progs.slice(0, 40).map((p, i) => rowSoft(p, i === 0, null)).join("");
    setTopMeta(`共 ${progs.length} 个程序可卸载`);
    const doUninstall = async (id, silent) => {
      const r = await invoke("run_uninstall", { programId: id, silent: silent !== false });
      toast(r.ok ? `卸载程序退出码 ${r.code ?? "无"}` : (r.error || "卸载失败"), !r.ok);
      if (r.ok) setTimeout(() => reloadFresh(), 900);
    };
    const mainBtn = $$(".detail-actions .btn")[0];
    if (mainBtn) mainBtn.onclick = () => {
      const el = $(".soft.is-active");
      if (el && el.dataset.id) doUninstall(el.dataset.id, true);
    };
    $$(".soft").forEach((el) => {
      el.style.cursor = "pointer";
      el.addEventListener("click", async () => {
        $$(".soft").forEach((x) => x.classList.remove("is-active"));
        el.classList.add("is-active");
        const id = el.dataset.id;
        const r = await invoke("scan_residuals", { programId: id });
        const body = $(".detail-body");
        if (body && r && r.ok) {
          const items = r.items || [];
          const rows = items.map((it) => `<div class="tree-row tree-l1">
            <svg class="icon" aria-hidden="true"><use href="icons.svg#ic-${it.kind === "file" ? "file" : it.kind === "dir" ? "folder" : "database"}"></use></svg>
            <span class="name">${esc(it.path)}</span><span class="size">${it.size ? human(it.size) : ""}</span>
            <span class="check${it.checked ? " is-on" : ""}" role="checkbox" aria-checked="${it.checked}"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-check"></use></svg></span></div>`).join("");
          const tree = $(".tree", body);
          if (tree) tree.innerHTML = rows || '<p class="small muted">没有查到残留</p>';
        }
      });
    });
  }

  async function pageUpdates(state) {
    const list = $(".soft-list");
    const srcs = (state.sources || []).filter((s) => s.latest_version);
    const progs = state.programs || [];
    const byName = new Map(progs.map((p) => [p.name.toLowerCase(), p]));
    if (list) {
      list.innerHTML = srcs.slice(0, 8).map((s, i) => {
        const p = byName.get(s.program.toLowerCase()) || {};
        const pre = s.prerelease ? '<span class="tag tag-warn">预发布</span>' : '<span class="tag tag-ok">稳定版</span>';
        return `<article class="soft${i === 0 ? " is-active" : ""}" data-repo="${esc(s.repo)}">
          <span class="soft-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-window"></use></svg></span>
          <div class="soft-main">
            <div class="soft-title"><span class="soft-name">${esc(s.program || "未命名")}</span><span class="tag tag-github"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-github"></use></svg>GitHub</span>${pre}</div>
            <div class="soft-sub"><span>${esc(s.repo)}</span><span class="dot"></span><span>${esc(p.install_location || s.reason || "")}</span></div>
          </div>
          <div class="soft-side"><span class="version-chip is-update">${esc(s.local_version || "?")} → ${esc(s.latest_version)}</span><span class="tag tag-muted">未选中</span></div>
          <svg class="soft-caret icon" aria-hidden="true"><use href="icons.svg#ic-chevron-right"></use></svg>
        </article>`;
      }).join("") || '<p class="small muted" style="padding:16px">还没有可升级的项。去「更新源」核对一遍 GitHub 与网页更新源。</p>';
    }
    const n = srcs.length;
    setTopMeta(`上次核对 ${timeText(Date.now() / 1000)} · ${n} 个待升级`);
    const strong = $(".list-toolbar strong");
    if (strong) strong.textContent = n;
    const foot = $(".panel-foot .small");
    if (foot) foot.textContent = `共 ${n} 个，列表只显示前 ${Math.min(n, 8)} 个`;
    const st = $(".stats .stat-value");
    if (st) st.textContent = n;
  }

  async function pageInstall(state) {
    const repo = state.repo || [];
    const rows = $$(".detect-row");
    if (repo.length && rows.length) {
      const host = rows[0].parentElement;
      const extra = repo.slice(0, 3).map((it) => `<div class="detect-row">
        <span class="detect-ico is-signal" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-file"></use></svg></span>
        <div class="detect-main">
          <div class="detect-name">${esc(it.program)} <span class="tag tag-ok">仓库就绪</span></div>
          <div class="detect-path">${esc(it.file)} · ${human(it.size)}</div>
        </div>
        <div class="detect-side"><span class="version-chip">${esc(it.version || "—")}</span></div>
      </div>`).join("");
      if (extra) rows[0].insertAdjacentHTML("afterend", extra);
    }
    setTopMeta(`仓库待装 ${repo.length} 个 · 安装追踪已开启`);
    const stat = $$(".stat-value");
    if (stat[1]) stat[1].textContent = repo.length;
  }

  async function pageCapture() {
    const r = await invoke("capture_preview");
    const stat = $$(".stat-value");
    if (r && r.ok) {
      setTopMeta(`快照可读 ${r.files} 个文件 · ${r.keys} 个注册表键 · ${r.services} 个服务`);
      if (stat[3]) stat[3].innerHTML = r.files + "<small>个文件</small>";
    }
  }

  const SOURCE_STATUS = {
    ok: ["正常", ""], confirm: ["需要确认", "is-amber"], prerelease_only: ["仅预发布", "is-amber"],
    paused: ["已暂停", "is-red"], error: ["核对失败", "is-red"],
  };
  function hasNewer(s) {
    if (typeof s.update_available === "boolean") return s.update_available;
    if (!s.latest_version || !s.local_version) return false;
    if (s.status !== "ok") return false;
    const parse = (v) => { let t = String(v).trim().replace(/^[vV]/, ""); let digits = ""; for (const c of t) { if (/[0-9.]/.test(c)) digits += c; else break; } return digits.split(".").filter(Boolean).map((n) => parseInt(n, 10) || 0); };
    const a = parse(s.local_version), b = parse(s.latest_version);
    const common = Math.min(a.length, b.length);
    for (let i = 0; i < common; i++) { if (a[i] !== b[i]) return b[i] > a[i]; }
    if (a.length === b.length) return false;
    // 3 段及以上前缀一致：本机登记省略了构建号/修订号（如 8.11.7 vs 8.11.7.101），视为同一版本
    if (common >= 3) return false;
    for (let i = common; i < Math.max(a.length, b.length); i++) { if ((a[i] || 0) !== (b[i] || 0)) return (b[i] || 0) > (a[i] || 0); }
    return false;
  }
  function parseVersionParts(v) {
    let t = String(v || "").trim().replace(/^[vV]/, ""); let digits = "";
    for (const c of t) { if (/[0-9.]/.test(c)) digits += c; else break; }
    return digits.split(".").filter(Boolean).map((n) => parseInt(n, 10) || 0);
  }
  function compareVersionText(a, b) {
    const pa = parseVersionParts(a), pb = parseVersionParts(b); const n = Math.max(pa.length, pb.length);
    for (let i = 0; i < n; i++) { const x = pa[i] || 0, y = pb[i] || 0; if (x !== y) return x > y ? 1 : -1; }
    return 0;
  }
  // 更新源列表统一排序：有可用更新的源排在前面，其余保持原有顺序。
  function sortSourcesUpdateFirst(items) {
    return (items || []).map((s, i) => ({ s, i })).sort((a, b) => Number(hasNewer(b.s)) - Number(hasNewer(a.s)) || a.i - b.i).map((x) => x.s);
  }
  function pendingProgramKey(name) { return String(name || "").toLowerCase().replace(/[\s\-_.·()（）【】\[\]]/g, ""); }
  function sourceKindLabel(s) { return s && s.__scoop ? "Scoop 源" : s && s.__choco ? "Chocolatey 源" : s && s.__winget ? "Winget 源" : s && s.__web ? "网页源" : "GitHub 源"; }
  /// 汇总三类更新源的待更新项，同一程序只保留版本号最高的来源；版本号相同按 GitHub > Winget > 网页 优先。
  function dedupePendingSources(ghItems, webItems, wingetItems, chocoItems, scoopItems) {
    const map = new Map();
    const consider = (kind, program, localVersion, latestVersion, raw) => {
      if (!latestVersion || !program) return;
      const key = pendingProgramKey(program); if (!key) return;
      const prev = map.get(key);
      if (!prev || compareVersionText(latestVersion, prev.latest_version) > 0) map.set(key, { kind, program, local_version: localVersion || "", latest_version: latestVersion, raw });
    };
    for (const s of ghItems || []) if (hasNewer(s)) consider("github", s.program || s.repo || "", s.local_version, s.latest_version, s);
    for (const w of wingetItems || []) if (w && w.status === "ok" && w.update_available && w.latest_version) consider("winget", w.program || w.package_id || "", w.local_version, w.latest_version, w);
    for (const c of chocoItems || []) if (c && c.status === "ok" && c.update_available && c.latest_version) consider("choco", c.program || c.package_id || "", c.local_version, c.latest_version, c);
    for (const sc of scoopItems || []) if (sc && sc.status === "ok" && sc.update_available && sc.latest_version) consider("scoop", sc.program || sc.package_id || "", sc.local_version, sc.latest_version, sc);
    for (const w of webItems || []) if (isPendingWebSource(w)) consider("web", w.program || w.name || "", w.local_version, w.latest_version, w);
    return [...map.values()];
  }

  function normalizeGithubRepo(input) {
    let s = String(input || "").trim();
    s = s.replace(/^git@github\.com:/i, "");
    s = s.replace(/^https?:\/\/(www\.)?github\.com\//i, "");
    s = s.replace(/^github\.com\//i, "");
    s = s.split(/[?#]/)[0].replace(/\/+$/, "").replace(/\.git$/i, "").replace(/\/+$/, "");
    const parts = s.split("/").filter(Boolean);
    return parts.length >= 2 ? parts[0] + "/" + parts[1] : s;
  }
  // 通过仓库名、GitHub 链接或 .git 地址直接添加 GitHub 更新源；已存在则重新核对。
  async function addGithubSourceByRepo(raw, existingRepos) {
    const repo = normalizeGithubRepo(raw);
    if (!/^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/.test(repo)) { toast("仓库名应为 owner/repo，例如 microsoft/PowerToys，或粘贴 GitHub 仓库链接", true); return { ok: false }; }
    const existing = (existingRepos || []).some((x) => String(x || "").toLowerCase() === repo.toLowerCase());
    try {
      if (!existing) {
        let progs = [];
        try { const pr = await invoke("list_programs"); progs = (pr && pr.items) || []; } catch (_) { progs = []; }
        const norm = (x) => String(x || "").toLowerCase().replace(/[^a-z0-9]+/g, "");
        const rn = norm(repo.split("/")[1]);
        let match = null;
        for (const p of progs) { const pn = norm(p.name); if (!pn || pn.length < 2) continue; if (pn === rn || ((rn.includes(pn) || pn.includes(rn)) && Math.min(pn.length, rn.length) >= 3)) { match = p; break; } }
        const out = await invoke("add_source", { repo, program: match ? match.name : (repo.split("/")[1] || repo), localVersion: match ? (match.version || "") : "" });
        if (!out || !out.ok) throw new Error((out && out.error) || "添加失败");
        toast(match ? ("已添加 " + repo + "，正在核对最新发布…") : ("已添加 " + repo + "；未匹配到本机已安装程序，仅加入更新源"));
      } else {
        toast("更新源已存在，正在重新核对…");
      }
      const res = await invoke("check_sources", { token: null });
      if (res && res.ok) { toast((existing ? "已重新核对 " : "已添加并核对 ") + repo); return { ok: true, repo, existing }; }
      toast("已添加，但核对失败：" + ((res && res.error) || "未知错误"), true);
      return { ok: false, repo, existing, error: res && res.error };
    } catch (e) {
      toast(String(e), true); logDiag("error", "add-update-source", repo + "：" + String(e)); return { ok: false, repo, error: String(e) };
    }
  }
  function openGuessDialog(items, existing) {
    const seen = new Set(); const rows = (items || []).filter((it) => { const key = (String(it.program || "") + "|" + String(it.repo || "")).toLowerCase(); if (seen.has(key) || existing.has(String(it.repo || "").toLowerCase())) return false; seen.add(key); return true; }).sort((a, b) => (a.confidence === "high" ? 0 : 1) - (b.confidence === "high" ? 0 : 1) || String(a.program).localeCompare(String(b.program))).slice(0, 80);
    const old = $("#guess-dialog"); if (old) old.remove();
    const mask = document.createElement("div"); mask.id = "guess-dialog"; mask.className = "sd-dialog-mask";
    let added = 0;
    mask.innerHTML = '<div class="sd-dialog-card" style="width:min(700px,100%);max-height:min(84vh,760px)"><div style="display:flex;align-items:center;justify-content:space-between;padding:16px 20px;border-bottom:1px solid var(--line)"><h3 style="margin:0;font-size:15px">猜仓库结果</h3><button class="icon-btn" id="guess-close" type="button" aria-label="关闭">✕</button></div><div class="sd-dialog-body" style="overflow:auto;max-height:min(58vh,520px);padding-top:8px">' + (rows.length ? rows.map((it) => { const high = it.confidence === "high"; return '<div class="trace-row"><span class="tag ' + (high ? "tag-ok" : "tag-warn") + '">' + (high ? "高置信" : "低置信") + '</span><span class="trace-main"><strong>' + esc(it.program) + '</strong><span class="small muted" style="display:block">' + esc(it.repo) + ' · 本地 ' + esc(it.local_version || "—") + ' · ' + esc(it.reason || "") + '</span></span><button class="btn btn-sm ' + (high ? "btn-signal" : "") + '" data-guess-add="' + esc(it.repo) + '" data-guess-program="' + esc(it.program) + '" data-guess-version="' + esc(it.local_version || "") + '" data-guess-high="' + (high ? "1" : "") + '" type="button">加入更新源</button></div>'; }).join("") : '<p class="small muted">没有发现新的可加入仓库。已存在的源不会重复列出。</p>') + '</div><div style="display:flex;align-items:center;justify-content:space-between;gap:8px;padding:12px 20px 16px;border-top:1px solid var(--line)"><span class="small muted">仅本次结果，不保存待确认列表</span><span class="inline"><button class="btn btn-sm" id="guess-add-high" type="button"' + (rows.some((it) => it.confidence === "high") ? "" : " disabled") + '>加入全部高置信</button><button class="btn btn-sm btn-signal" id="guess-done" type="button">完成</button></span></div></div>';
    document.body.appendChild(mask);
    const close = () => { mask.remove(); if (added > 0) reloadFresh(); };
    const add = async (btn) => { if (!btn || btn.disabled) return false; const repo = btn.dataset.guessAdd, program = btn.dataset.guessProgram, localVersion = btn.dataset.guessVersion || ""; btn.disabled = true; const oldText = btn.textContent; btn.textContent = "加入中…"; try { const res = await invoke("add_source", { repo, program, localVersion }); if (!res || !res.ok) { toast((res && res.error) || "加入失败", true); btn.disabled = false; btn.textContent = oldText; return false; } existing.add(repo.toLowerCase()); added++; btn.textContent = "已加入"; return true; } catch (e) { toast(String(e), true); btn.disabled = false; btn.textContent = oldText; return false; } };
    $$("[data-guess-add]", mask).forEach((b) => { b.onclick = () => add(b); });
    const highBtn = $("#guess-add-high", mask); if (highBtn) highBtn.onclick = async () => { if (highBtn.disabled) return; highBtn.disabled = true; const all = $$("[data-guess-add][data-guess-high='1']", mask).filter((b) => !b.disabled); for (const b of all) { if (!(await add(b))) break; } toast("已加入 " + added + " 个高置信更新源"); highBtn.textContent = "已处理"; };
    const done = $("#guess-done", mask); if (done) done.onclick = close; const closeX = $("#guess-close", mask); if (closeX) closeX.onclick = close;
    mask.addEventListener("click", (e) => { if (e.target === mask) close(); });
  }

  async function openBindDialog(source) {
    const old = $("#bind-dialog"); if (old) old.remove();
    let progs = [];
    try { const r = await invoke("list_programs"); progs = (r && r.ok && r.items) || []; } catch (e) { toast("读取已安装程序失败：" + String(e), true); return; }
    const mask = document.createElement("div"); mask.id = "bind-dialog"; mask.className = "sd-dialog-mask";
    mask.innerHTML = '<div class="sd-dialog-card" style="width:min(720px,100%);max-height:min(84vh,780px)"><div style="display:flex;align-items:center;justify-content:space-between;padding:16px 20px;border-bottom:1px solid var(--line)"><h3 style="margin:0;font-size:15px">绑定已安装程序 · ' + esc(source.name || source.program || "网页源") + '</h3><button class="icon-btn" id="bind-close" type="button" aria-label="关闭">✕</button></div><div style="padding:10px 20px 0"><input id="bind-search" class="input" style="width:100%" placeholder="搜索程序名、发布者或安装目录"><div class="small muted" style="margin:6px 0 8px">绑定后直接读取所选程序的安装版本，用来判断网页源是否有更新；安装后也会优先回写这个程序。</div></div><div id="bind-list" class="sd-dialog-body" style="max-height:min(56vh,500px);overflow:auto;padding-top:4px"></div><div style="display:flex;align-items:center;justify-content:space-between;gap:8px;padding:12px 20px 16px;border-top:1px solid var(--line)"><button class="btn btn-sm btn-quiet" id="bind-unbind" type="button" ' + (source.bound_program_id ? '' : 'disabled ') + '>解除绑定</button><button class="btn btn-sm btn-signal" id="bind-done" type="button">关闭</button></div></div>';
    document.body.appendChild(mask);
    let boundId = source.bound_program_id || "";
    const list = $("#bind-list", mask);
    const paint = () => {
      const q = ($("#bind-search", mask) ? $("#bind-search", mask).value : "").trim().toLowerCase();
      const shown = progs.filter((p) => !q || (String(p.name || "") + " " + String(p.publisher || "") + " " + String(p.install_location || "") + " " + String(p.version || "")).toLowerCase().includes(q)).slice(0, 120);
      list.innerHTML = shown.map((p) => '<div class="trace-row"><span class="trace-main"><strong>' + esc(p.name) + '</strong><span class="small muted" style="display:block">' + esc(p.version || "未登记版本") + ' · ' + esc(p.publisher || "未知发布者") + ' · ' + esc(p.install_location || "无安装目录") + '</span></span>' + (boundId === p.id ? '<span class="tag tag-ok">当前绑定</span>' : '<button class="btn btn-sm btn-signal" data-bind-program="' + esc(p.id) + '" type="button">绑定</button>') + '</div>').join("") || '<p class="small muted">没有匹配的已安装程序。</p>';
      $$("[data-bind-program]", list).forEach((b) => { b.onclick = async () => { if (b.disabled) return; b.disabled = true; try { const out = await invoke("bind_web_source_program", { id: source.id, programId: b.dataset.bindProgram }); if (!out || !out.ok) { toast((out && out.error) || "绑定失败", true); b.disabled = false; return; } toast("已绑定本机程序，正在重新核对…"); mask.remove(); await invoke("check_web_sources"); if (webSourcesRefresh) await webSourcesRefresh(); } catch (e) { toast(String(e), true); b.disabled = false; } }; });
    };
    const unbind = $("#bind-unbind", mask);
    if (unbind) unbind.onclick = async () => { if (unbind.disabled) return; unbind.disabled = true; try { const out = await invoke("bind_web_source_program", { id: source.id, programId: "" }); if (!out || !out.ok) { toast((out && out.error) || "解除绑定失败", true); unbind.disabled = false; return; } toast("已解除程序绑定，正在重新核对…"); mask.remove(); await invoke("check_web_sources"); if (webSourcesRefresh) await webSourcesRefresh(); } catch (e) { toast(String(e), true); unbind.disabled = false; } };
    const close = () => mask.remove();
    $("#bind-close", mask).onclick = close; $("#bind-done", mask).onclick = close;
    mask.addEventListener("click", (e) => { if (e.target === mask) close(); });
    const search = $("#bind-search", mask); if (search) search.oninput = paint;
    paint();
  }

  async function pageSources() {
    $$("[data-design-preview]").forEach((e) => e.remove());
    const grid = $(".gh-grid");
    let srcs = [];
    let filter = "all";
    let query = "";
    let tokenSet = true;
    sourceQuery = ""; // 与空搜索框保持一致，避免旧搜索词残留筛空其它来源
    const paint = () => {
      const visible = sortSourcesUpdateFirst(srcs.filter((s) => {
        const typeOk = filter === "all" || (filter === "attention" ? s.status !== "ok" : filter === "stable" ? (s.status === "ok" && !s.prerelease) : filter === "pre" ? (s.prerelease || s.status === "prerelease_only") : filter === "paused" ? s.status === "paused" : true);
        const hay = (s.repo + " " + s.program + " " + (s.reason || "")).toLowerCase();
        return typeOk && (!query || hay.includes(query));
      }));
      const needToken = !tokenSet && visible.some((s) => /HTTP (401|403)|匿名额度|令牌调用额度/.test(s.reason || ""));
      const tokenBanner = needToken ? (window.__sdLang === "en-US"
        ? '<div class="callout is-warn" style="grid-column:1/-1"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-alert"></use></svg><div><strong>GitHub anonymous limit reached.</strong> Open <a class="link-btn" href="settings.html#sources">Settings → Updates &amp; discovery</a> and add a personal access token. The anonymous limit is 60 requests per hour.</div></div>'
        : '<div class="callout is-warn" style="grid-column:1/-1"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-alert"></use></svg><div><strong>GitHub 匿名额度用完了。</strong> 到 <a class="link-btn" href="settings.html#sources">设置 → 更新与发现</a> 填写个人访问令牌。匿名额度每小时只有 60 次。</div></div>') : "";
      if (grid) grid.innerHTML = tokenBanner + (visible.map((s) => {
        const info = SOURCE_STATUS[s.status] || [s.status || "未知", "is-red"];
        const dot = info[1] ? `<span class="live-dot ${info[1]}"></span>` : "";
        const versions = s.latest_version ? `${esc(s.local_version || "?")} → ${esc(s.latest_version)}` : `本地 ${esc(s.local_version || "?")}`;
        return `<article class="gh-card">
          <div class="gh-top">
            <span class="gh-logo" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-github"></use></svg></span>
            <div style="flex:1;min-width:0"><a class="gh-repo gh-repo-link" href="https://github.com/${esc(s.repo)}" target="_blank" rel="noopener noreferrer" data-open-repo="${esc(s.repo)}" title="在浏览器打开 ${esc(s.repo)}">${esc(s.repo)}</a><div class="gh-sub">本地 ${esc(s.program)} ${esc(s.local_version || "")}</div></div>
            <span class="status-chip">${dot}${esc(info[0])}</span>
          </div>
          <div class="gh-body"><span class="mono">${versions}</span><span class="gh-flag">${s.checked_at ? esc(timeText(s.checked_at)) : "尚未核对"} <button class="btn btn-sm btn-quiet" data-edit-source="${esc(s.id)}" data-repo="${esc(s.repo)}" type="button">${window.__sdLang === "en-US" ? "Edit" : "编辑"}</button><button class="btn btn-sm btn-quiet" data-remove-source="${esc(s.id)}" type="button">${window.__sdLang === "en-US" ? "Remove" : "移除"}</button></span></div>
          ${s.reason ? `<div class="small muted" title="${esc(s.reason)}" style="overflow-wrap:anywhere">${esc(s.reason)}</div>` : ""}
        </article>`;
      }).join("") || emptyHtml(srcs.length ? "没有符合条件的更新源" : "还没有更新源", srcs.length ? "换个筛选条件或清空搜索。" : "点右上角「猜仓库」，从本机程序里找可能的 GitHub 仓库。"));
      $$("[data-open-repo]", grid).forEach((a) => { a.onclick = async (e) => { e.preventDefault(); const repo = a.dataset.openRepo || ""; if (!/^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/.test(repo)) return; try { const out = await invoke("open_external_url", { url: "https://github.com/" + repo }); if (!out || !out.ok) toast("没能打开浏览器", true); } catch (_) { toast("没能打开浏览器", true); } }; });
      $$("[data-edit-source]", grid).forEach((b) => { b.onclick = async () => {
        const en = window.__sdLang === "en-US";
        const input = await sdPrompt(en ? "GitHub repository (owner/repo) or repository URL:" : "填写正确的 GitHub 仓库（owner/repo）或仓库链接：", b.dataset.repo, { title: en ? "Edit GitHub update source" : "编辑 GitHub 更新源" });
        if (input == null) return;
        const repo = normalizeGithubRepo(input);
        if (!/^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/.test(repo)) return toast(en ? "Repository must be owner/repo" : "仓库名应为 owner/repo", true);
        b.disabled = true;
        try {
          const out = await invoke("update_source_repo", { id: b.dataset.editSource, repo });
          if (!out || !out.ok) { toast((out && out.error) || (en ? "Could not update the repository" : "保存失败"), true); b.disabled = false; return; }
          toast(en ? "Saved, checking…" : "已保存，正在重新核对…");
          const res = await invoke("check_sources", { token: null });
          await refreshGithubData(true);
          toast(res && res.ok ? (en ? "Saved and checked" : "已保存并完成核对") : ((res && res.error) || (en ? "Saved, but check failed" : "已保存，但核对失败")), !(res && res.ok));
        } catch (e) { toast(String(e), true); b.disabled = false; }
      }; });
      $$("[data-remove-source]", grid).forEach((b) => { b.onclick = async () => {
        const en = window.__sdLang === "en-US";
        if (!await sdConfirm(en ? "Remove this update source?" : "移除这个更新源？")) return;
        b.disabled = true;
        try {
          const out = await invoke("remove_source", { id: b.dataset.removeSource });
          if (!out || !out.ok) { toast((out && out.error) || (en ? "Could not remove the source" : "移除失败"), true); b.disabled = false; return; }
          toast(en ? "Update source removed" : "已移除更新源");
          setTimeout(() => reloadFresh(), 250);
        } catch (e) { toast(String(e), true); b.disabled = false; }
      }; });
      const footNote = $(".toolbar .small, .page-heading .small"); if (footNote) footNote.textContent = "";
    };
    const refreshGithubData = async (preserveScroll) => {
      const scroller = $(".page-inner");
      const top = scroller ? scroller.scrollTop : 0;
      let rr; try { rr = await invoke("list_github_sources"); } catch (_) { rr = null; }
      if (rr && rr.ok) {
        srcs = rr.items || [];
        const n = srcs.length, newer = srcs.filter(hasNewer).length, attention = srcs.filter((s) => s.status !== "ok").length, latest = Math.max(0, ...srcs.map((s) => Number(s.checked_at) || 0));
        sdGithubSourceCount = n; sdGithubUpdateCount = newer; syncSourceCounts(); syncUpdateCounts();
        setTopMeta(n + " 个源 · " + (latest ? "上次核对 " + timeText(latest) : "尚未核对"));
        const vals = $$(".stats .stat-value"); const foots = $$(".stats .stat-foot");
        if (vals[0]) vals[0].textContent = n; if (foots[0]) foots[0].textContent = "全部来自本机保存的更新源";
        if (vals[1]) vals[1].textContent = newer; if (foots[1]) foots[1].textContent = "只统计已核对且有更新版本的源";
        if (vals[2]) vals[2].textContent = attention; if (foots[2]) foots[2].textContent = "核对失败、需要确认或已暂停";
        if (vals[3]) vals[3].innerHTML = latest ? esc(timeText(latest)) : "尚未"; if (foots[3]) foots[3].textContent = latest ? "本机记录的最近核对时间" : "还没有完成过一次核对";
        const chips = $(".chips");
        if (chips) {
          const defs = [["all", "全部", n], ["stable", "稳定版", srcs.filter((s) => s.status === "ok" && !s.prerelease).length], ["pre", "预发布", srcs.filter((s) => s.prerelease || s.status === "prerelease_only").length], ["attention", "需处理", attention], ["paused", "已暂停", srcs.filter((s) => s.status === "paused").length]];
          chips.innerHTML = defs.map(([k, label, count]) => '<button class="chip' + (k === filter ? " is-on" : "") + '" data-source-filter="' + k + '" type="button">' + label + '<span class="count">' + count + '</span></button>').join("");
        }
        paint();
      }
      if (preserveScroll && scroller) { scroller.scrollTop = top; requestAnimationFrame(() => { scroller.scrollTop = top; }); }
    };
    const openBatchEditSources = () => {
      if (!srcs.length) return toast("还没有可编辑的 GitHub 更新源", true);
      const old = $("#source-batch-mask"); if (old) old.remove();
      const mask = document.createElement("div"); mask.id = "source-batch-mask"; mask.className = "sd-dialog-mask";
      mask.innerHTML = '<div class="sd-dialog-card" role="dialog" aria-modal="true" aria-label="批量编辑 GitHub 更新源" style="width:min(720px,100%);max-height:min(86vh,820px)">'        + '<div class="sd-dialog-head"><h3>批量编辑 GitHub 更新源</h3><p class="small muted" style="margin:4px 0 0">共 ' + srcs.length + ' 个条目。修改仓库后点击「保存并核对」，会先保存全部改动，再统一核对 GitHub 更新源。</p></div>'        + '<div class="sd-dialog-body" style="padding-top:8px"><div id="source-batch-list" style="display:flex;flex-direction:column;gap:8px"></div></div>'        + '<div class="sd-dialog-actions"><span id="source-batch-status" class="small muted" style="margin-right:auto"></span><button class="btn btn-sm" type="button" data-batch-cancel>取消</button><button class="btn btn-sm btn-signal" type="button" data-batch-save>保存并核对</button></div></div>';
      document.body.appendChild(mask);
      const list = $("#source-batch-list", mask);
      list.innerHTML = srcs.map((s) => '<label class="source-batch-row" data-batch-row data-id="' + esc(s.id) + '" data-orig="' + esc(s.repo) + '" style="display:grid;grid-template-columns:minmax(0,1fr) minmax(0,1.35fr);gap:10px;align-items:center;padding:8px 10px;border:1px solid var(--line);border-radius:10px;background:var(--surface-2)"><span style="min-width:0"><strong style="display:block;font-size:12.5px;overflow-wrap:anywhere">' + esc(s.program || s.repo) + '</strong><span class="small muted">本地 ' + esc(s.local_version || "未识别") + '</span></span><input class="input code-field" type="text" value="' + esc(s.repo) + '" aria-label="GitHub 仓库" spellcheck="false" autocomplete="off"></label>').join("");
      const statusEl = $("#source-batch-status", mask), saveBtn = $("[data-batch-save]", mask), cancelBtn = $("[data-batch-cancel]", mask);
      let busy = false;
      const onKey = (e) => { if (e.key === "Escape" && !busy) close(); };
      const close = () => { mask.remove(); document.removeEventListener("keydown", onKey); };
      document.addEventListener("keydown", onKey);
      mask.addEventListener("click", (e) => { if (e.target === mask && !busy) close(); });
      cancelBtn.onclick = () => { if (!busy) close(); };
      saveBtn.onclick = async () => {
        if (busy) return;
        const rows = $$("[data-batch-row]", mask);
        const items = rows.map((row) => {
          const inp = $("input", row);
          const orig = row.dataset.orig || "";
          const repo = normalizeGithubRepo((inp && inp.value || "").trim());
          return { id: row.dataset.id, orig, repo, inp };
        });
        const invalid = items.find((x) => !/^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/.test(x.repo));
        if (invalid) { invalid.inp.focus(); return toast("仓库名应为 owner/repo：" + (invalid.inp.value || "（空）"), true); }
        const changed = items.filter((x) => x.repo !== x.orig);
        if (!changed.length) { close(); return toast("没有需要保存的修改"); }
        busy = true; saveBtn.disabled = true; cancelBtn.disabled = true;
        let saved = 0;
        try {
          for (const x of changed) {
            statusEl.textContent = "正在保存 " + (saved + 1) + " / " + changed.length + "…";
            const out = await invoke("update_source_repo", { id: x.id, repo: x.repo });
            if (!out || !out.ok) { toast((out && out.error) || "保存失败", true); statusEl.textContent = "保存失败，请检查后重试"; x.inp.focus(); saveBtn.disabled = false; cancelBtn.disabled = false; busy = false; return; }
            saved++;
          }
          statusEl.textContent = "已保存 " + saved + " 项，正在统一核对 GitHub 更新源…";
          const res = await invoke("check_sources", { token: null });
          await refreshGithubData(true);
          close();
          toast(res && res.ok ? ("已保存并核对 " + saved + " 个 GitHub 更新源") : ((res && res.error) || "已保存，但统一核对失败"), !(res && res.ok));
        } catch (e) { toast(String(e), true); statusEl.textContent = "操作失败，请重试"; saveBtn.disabled = false; cancelBtn.disabled = false; busy = false; }
      };
    };
    let r;
    try { r = await invoke("list_github_sources"); } catch (e) { r = { ok: false, error: String(e) }; }
    if (!r || !r.ok) {
      if (grid) grid.innerHTML = emptyHtml("更新源没有读出来", (r && r.error) || "请稍后重试。");
      return;
    }
    srcs = r.items || [];
    try { const ts = await invoke("github_token_status"); tokenSet = !!(ts && ts.ok && ts.set); } catch (_) { tokenSet = true; }
    const n = srcs.length;
    const newer = srcs.filter(hasNewer).length;
    const attention = srcs.filter((s) => s.status !== "ok").length;
    const latest = Math.max(0, ...srcs.map((s) => Number(s.checked_at) || 0));
    sdGithubSourceCount = n; sdGithubUpdateCount = newer; syncSourceCounts(); syncUpdateCounts();
    setTopMeta(`${n} 个源 · ${latest ? "上次核对 " + timeText(latest) : "尚未核对"}`);
    const labels = $$(".stats .stat-label");
    if (labels[0]) labels[0].lastChild.textContent = "已绑定源";
    if (labels[1]) labels[1].lastChild.textContent = "有新版本";
    if (labels[2]) labels[2].lastChild.textContent = "需要处理";
    if (labels[3]) labels[3].lastChild.textContent = "最近核对";
    const vals = $$(".stats .stat-value"); const foots = $$(".stats .stat-foot");
    if (vals[0]) vals[0].textContent = n; if (foots[0]) foots[0].textContent = "全部来自本机保存的更新源";
    if (vals[1]) vals[1].textContent = newer; if (foots[1]) foots[1].textContent = "只统计已核对且有更新版本的源";
    if (vals[2]) vals[2].textContent = attention; if (foots[2]) foots[2].textContent = "核对失败、需要确认或已暂停";
    if (vals[3]) vals[3].innerHTML = latest ? esc(timeText(latest)) : "尚未"; if (foots[3]) foots[3].textContent = latest ? "本机记录的最近核对时间" : "还没有完成过一次核对";
    const chips = $(".chips");
    if (chips) {
      const defs = [["all", "全部", n], ["stable", "稳定版", srcs.filter((s) => s.status === "ok" && !s.prerelease).length], ["pre", "预发布", srcs.filter((s) => s.prerelease || s.status === "prerelease_only").length], ["attention", "需处理", attention], ["paused", "已暂停", srcs.filter((s) => s.status === "paused").length]];
      chips.innerHTML = defs.map(([k, label, count]) => `<button class="chip${k === filter ? " is-on" : ""}" data-source-filter="${k}" type="button">${label}<span class="count">${count}</span></button>`).join("");
      chips.onclick = (e) => { const b = e.target.closest("[data-source-filter]"); if (!b) return; filter = b.dataset.sourceFilter; $$("[data-source-filter]", chips).forEach((x) => x.classList.toggle("is-on", x === b)); paint(); };
    }
    const search = $(".toolbar .search input");
    if (search) search.oninput = () => {
      query = search.value.trim().toLowerCase();
      sourceQuery = query;
      paint();
      ["#web-sources-panel", "#winget-sources-panel", "#chocolatey-sources-panel", "#scoop-sources-panel"].forEach((sel) => { const panel = $(sel); if (panel && panel.__sdLoaded && typeof panel.__sdPaint === "function") { Promise.resolve(panel.__sdPaint()).catch(() => {}); } });
    };
    const sort = $(".toolbar-right .icon-btn"); if (sort) sort.style.display = "none";
    paint();
    const addGithub = $("#add-github-source");
    if (addGithub) addGithub.onclick = async () => {
      if (addGithub.disabled) return;
      const raw = await sdPrompt("输入 GitHub 仓库（owner/repo）或仓库链接：", "", { title: "添加 GitHub 更新源", okText: "添加并核对" });
      if (raw == null) return;
      addGithub.disabled = true;
      try { const out = await addGithubSourceByRepo(raw, srcs.map((s) => s.repo)); if (out && out.ok) await refreshGithubData(true); }
      finally { addGithub.disabled = false; }
    };
    const guess = $("#guess-sources");
    if (guess) guess.onclick = async () => {
      if (guess.disabled) return;
      guess.disabled = true; const lbl = guess.querySelector("span"); if (lbl) lbl.textContent = "正在猜测…";
      try {
        const [r, saved] = await Promise.all([invoke("discover_sources"), invoke("list_github_sources")]);
        if (!r || !r.ok) throw new Error((r && r.error) || "扫描失败");
        const existing = new Set(((saved && saved.ok && saved.items) || []).map((s) => String(s.repo || "").toLowerCase()));
        openGuessDialog(r.items || [], existing);
      } catch (e) { toast("猜仓库失败：" + String(e), true); } finally { guess.disabled = false; if (lbl) lbl.textContent = "猜仓库"; }
    };
    const batchEditBtn = $("#batch-edit-sources");
    if (batchEditBtn) batchEditBtn.onclick = openBatchEditSources;
    const check = $$(".heading-actions .btn").find((b) => /核对/.test(b.textContent));
    if (check) check.onclick = async () => {
      if (check.disabled) return;
      check.disabled = true; setTopMeta(`正在核对 ${n} 个源…`);
      try {
        const [res, wgres, cres, sres] = await Promise.all([invoke("check_sources", { token: null }).catch((e) => ({ ok: false, error: String(e) })), invoke("check_winget_sources").catch((e) => ({ ok: false, error: String(e) })), invoke("check_chocolatey_sources").catch((e) => ({ ok: false, error: String(e) })), invoke("check_scoop_sources").catch((e) => ({ ok: false, error: String(e) }))]);
        const g = res && res.ok ? res.checked : 0, w = wgres && wgres.ok ? wgres.checked : 0, c = cres && cres.ok ? cres.checked : 0, sc = sres && sres.ok ? sres.checked : 0; const okAll = !!(res && res.ok) && !!(wgres && wgres.ok) && !!(cres && cres.ok) && !!(sres && sres.ok);
        toast(okAll ? ("核对完成：GitHub " + g + " 个，Winget " + w + " 个，Chocolatey " + c + " 个，Scoop " + sc + " 个") : ((res && res.error) || (wgres && wgres.error) || (cres && cres.error) || (sres && sres.error) || "核对失败"), !okAll);
        if (g + w + c + sc > 0) reloadFresh();
      } catch (e) { toast("核对失败：" + String(e), true); } finally { check.disabled = false; }
    };
    await mountWebSources();
    await mountWingetSources();
    await mountChocolateySources();
    await mountScoopSources();
    mountSourceTabs();
  }

  async function mountWingetSources() {
    const root = $(".page-inner"); if (!root || $("#winget-sources-panel")) return;
    const panel = document.createElement("section"); panel.id = "winget-sources-panel"; panel.className = "panel"; panel.style.marginTop = "14px"; panel.setAttribute("aria-label", "Winget 更新源");
    panel.innerHTML = '<div class="panel-head"><h2>Winget 更新源</h2><span class="small muted" style="margin-left:auto">通过系统 winget 查询最新版；同一软件多个来源有更新时只保留最高版本</span></div><div class="panel-body" style="padding:12px 14px"><div class="inline" style="flex-wrap:wrap;margin-bottom:6px"><input id="winget-package-id" class="input code-field" style="flex:1;min-width:260px" placeholder="Winget 包 ID，例如 Git.Git" aria-label="Winget 包 ID"><input id="winget-program" class="input" style="width:200px" placeholder="本机程序名（可空，自动匹配）" aria-label="本机程序名"><button id="winget-add" class="btn btn-sm btn-signal" type="button">添加并核对</button><button id="winget-check" class="btn btn-sm" type="button">核对全部</button><button id="winget-autobind" class="btn btn-sm btn-signal" type="button">自动匹配已安装程序</button></div><div class="small muted" id="winget-hint">不知道 Winget 包 ID？点「自动匹配已安装程序」，会读取 <span class="mono">winget list</span> 里识别到的已安装程序并自动绑定；也可以手动填写包 ID（<span class="mono">winget search 软件名</span> 的 ID 列）。核对时只查询版本，不会自动安装未确认的更新。</div><div id="winget-list"></div></div>';
    root.appendChild(panel);
    const list = $("#winget-list", panel); let checkingIds = new Set(); let lastItems = [];
    const setChecking = (id, on) => { if (on) checkingIds.add(id); else checkingIds.delete(id); };
    const paint = async () => {
      let r; try { r = await invoke("list_winget_sources"); } catch (e) { r = { ok: false, error: String(e) }; }
      if (!r || !r.ok) { list.innerHTML = emptyHtml("Winget 更新源读取失败", (r && r.error) || "请稍后重试"); return; }
      const all = r.items || []; const items = sortSourcesUpdateFirst(all.filter((w) => !sourceQuery || (String(w.program || "") + " " + String(w.package_id || "") + " " + String(w.status || "")).toLowerCase().includes(sourceQuery))); lastItems = all;
      sdWingetSourceCount = all.length; sdWingetUpdateCount = all.filter((w) => w && w.status === "ok" && w.update_available).length; sdPendingUpdateCount = null; syncSourceCounts(); syncUpdateCounts();
      const hint = $("#winget-hint", panel); if (hint && r.winget_available === false) hint.innerHTML = '<strong style="color:var(--danger)">未检测到 winget 命令</strong>：请先在 Microsoft Store 安装「应用安装程序（App Installer）」，或把 winget 加入 PATH。';
      list.innerHTML = '<div class="callout" style="margin:0 0 10px;display:flex;gap:10px;align-items:flex-start"><div style="flex:1;min-width:0"><strong>允许 Winget 灰度/预发布版本</strong><div class="small muted">关闭（默认）：Winget 标注的最新版高于更新日志里的稳定版时，以稳定版为准，不提示也不允许升级。打开：这个页面里此类条目会显示「灰度可用」，并可以在「可更新」页一起升级；选择权交给你。</div></div><button class="switch" type="button" role="switch" id="winget-allow-pre" aria-checked="' + (r.allow_prerelease ? "true" : "false") + '" aria-label="允许 Winget 灰度/预发布版本"></button></div>' + list.innerHTML;
      if (!items.length) { list.innerHTML = all.length ? emptyHtml("没有匹配的 Winget 更新源", "换个关键词或清空搜索。") : '<p class="small muted">还没有 Winget 更新源。填写 Winget 包 ID（例如 <span class="mono">Git.Git</span>），核对时会调用本机 winget 查询最新版并与已安装程序版本比较。</p>'; return; }
      list.innerHTML = items.map((w) => {
        const checking = checkingIds.has(w.id);
        const chip = checking ? "核对中…" : w.clamped_by_stable ? "稳定版为准" : (w.over_stable && w.update_available ? "灰度可用" : w.status === "ok" ? (w.update_available ? "有更新" : (w.local_version ? "已是最新" : "已获取版本")) : (w.status === "error" ? "核对失败" : "未核对"));
        return '<div class="gh-card" style="margin-top:8px"><div class="gh-top"><span class="gh-logo" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-layers"></use></svg></span><div style="flex:1;min-width:0"><div class="gh-repo">' + esc(w.program || w.package_id) + '<span class="tag tag-msi" style="margin-left:6px">Winget</span></div><div class="gh-sub mono" style="overflow-wrap:anywhere">' + esc(w.package_id) + '</div></div><span class="status-chip">' + esc(chip) + '</span></div><div class="gh-body"><span class="mono">本地 ' + esc(w.local_version || "未识别") + ' → ' + esc(w.latest_version || "?") + '</span><span class="gh-flag"><button class="btn btn-sm btn-quiet" data-wg-check="' + esc(w.id) + '" type="button">核对</button><button class="btn btn-sm btn-signal" data-wg-upgrade="' + esc(w.id) + '" ' + ((!w.update_available || checking) ? "disabled " : "") + 'type="button">用 Winget 升级</button><button class="btn btn-sm btn-quiet" data-wg-edit="' + esc(w.id) + '" type="button">编辑</button><button class="btn btn-sm btn-quiet" data-wg-remove="' + esc(w.id) + '" type="button">移除</button></span></div>' + (w.reason ? '<div class="small muted" style="overflow-wrap:anywhere;margin-top:4px">' + esc(w.reason) + '</div>' : "") + (w.upgrade_mode === "uninstall_first" ? '<div class="small" style="margin-top:4px;color:var(--warn)">升级方式：先卸载旧版再安装（升级前会弹窗确认）</div>'   : w.upgrade_mode === "interactive" ? '<div class="small" style="margin-top:4px;color:var(--warn)">升级方式：需要交互式安装（升级前会弹窗确认，会出现安装器窗口）</div>' : "") + '</div>';
      }).join("");
      const allowSw = $("#winget-allow-pre", list); if (allowSw) allowSw.onclick = async () => { const next = allowSw.getAttribute("aria-checked") !== "true"; allowSw.disabled = true; try { const out = await invoke("set_general_setting", { key: "winget_allow_prerelease", value: next }); if (out && out.ok) { toast(next ? "已允许 Winget 灰度/预发布版本" : "已改回只升稳定版"); await paint(); } else toast((out && out.error) || "保存失败", true); } catch (e) { toast(String(e), true); } finally { allowSw.disabled = false; } };
      $$("[data-wg-check]", list).forEach((b) => { b.onclick = async () => { if (b.disabled) return; const id = b.dataset.wgCheck; b.disabled = true; setChecking(id, true); paint(); try { const out = await invoke("check_winget_sources", { ids: [id] }); toast(out && out.ok ? "Winget 核对完成" : ((out && out.error) || "Winget 核对失败"), !(out && out.ok)); } catch (e) { toast(String(e), true); } finally { setChecking(id, false); await paint(); } }; });
      $$("[data-wg-upgrade]", list).forEach((b) => { b.onclick = async () => { const w = lastItems.find((x) => x.id === b.dataset.wgUpgrade); if (!w || b.disabled) return; const plan = await invoke("winget_upgrade_plan", { packageId: w.package_id }).catch(() => null); const mode = plan && plan.ok ? String(plan.mode || "silent") : "silent"; const modeText = mode === "uninstall_first" ? "这个包的新版安装方式与当前不同，会先卸载旧版再安装新版，可能需要管理员权限。" : mode === "interactive" ? "这个包需要交互式安装：会弹出安装器窗口，按提示确认；装完可能要求重启。" : "会调用 winget upgrade --id " + w.package_id + " --exact --silent，可能需要管理员权限或应用自身确认。"; if (!(await sdConfirm("用 Winget 升级 " + (w.program || w.package_id) + " 到 " + w.latest_version + "？\n" + modeText, { title: "用 Winget 升级" }))) return; b.disabled = true; toast(mode === "interactive" ? "正在通过 Winget 交互式安装，请留意弹出的安装器窗口…" : "正在通过 Winget 升级，请稍候…"); try { const out = await invoke("upgrade_winget_source", { id: w.id, mode: mode === "silent" ? null : mode }); toast(out && out.ok ? (out.message || "Winget 升级完成") : ((out && out.error) || "Winget 升级失败"), !(out && out.ok)); } catch (e) { toast(String(e), true); } await paint(); }; });
      $$("[data-wg-edit]", list).forEach((b) => { b.onclick = async () => { const w = lastItems.find((x) => x.id === b.dataset.wgEdit); if (!w) return; const pid = await sdPrompt("Winget 包 ID（例如 Git.Git）：", w.package_id, { title: "编辑 Winget 更新源" }); if (pid == null) return; if (!pid.trim()) return toast("Winget 包 ID 不能为空", true); const prog = await sdPrompt("本机程序名（留空保持当前）：", w.program || "", { title: "编辑 Winget 更新源" }); if (prog == null) return; try { const out = await invoke("update_winget_source", { id: w.id, packageId: pid.trim(), program: prog.trim() }); if (!out || !out.ok) return toast((out && out.error) || "保存失败", true); toast("已保存，正在重新核对…"); setChecking(w.id, true); await paint(); invoke("check_winget_sources", { ids: [w.id] }).catch(() => null).finally(async () => { setChecking(w.id, false); await paint(); }); } catch (e) { toast(String(e), true); } }; });
      $$("[data-wg-remove]", list).forEach((b) => { b.onclick = async () => { const w = lastItems.find((x) => x.id === b.dataset.wgRemove); if (!w) return; if (!(await sdConfirm("移除 Winget 更新源 " + (w.program || w.package_id) + "？", { title: "移除 Winget 源" }))) return; try { const out = await invoke("remove_winget_source", { id: w.id }); if (!out || !out.ok) return toast((out && out.error) || "移除失败", true); toast("已移除"); await paint(); } catch (e) { toast(String(e), true); } }; });
    };
    const addBtn = $("#winget-add", panel); if (addBtn) addBtn.onclick = async () => {
      const pid = ($("#winget-package-id", panel).value || "").trim(), prog = ($("#winget-program", panel).value || "").trim();
      if (!pid) return toast("请填写 Winget 包 ID，例如 Git.Git", true);
      if (addBtn.disabled) return; addBtn.disabled = true;
      try {
        const out = await invoke("add_winget_source", { packageId: pid, program: prog || null });
        if (!out || !out.ok) return toast((out && out.error) || "添加失败", true);
        $("#winget-package-id", panel).value = ""; $("#winget-program", panel).value = "";
        setChecking(out.id, true); await paint();
        toast("已添加到列表，后台正在通过 Winget 核对最新版…");
        invoke("check_winget_sources", { ids: [out.id] }).then((res) => { toast(res && res.ok ? "Winget 核对完成" : ((res && res.error) || "Winget 核对失败"), !(res && res.ok)); }).catch((e) => toast(String(e), true)).finally(async () => { setChecking(out.id, false); try { await paint(); } catch (_) {} });
      } catch (e) { toast(String(e), true); } finally { addBtn.disabled = false; }
    };
    const checkBtn = $("#winget-check", panel); if (checkBtn) checkBtn.onclick = async () => { if (checkBtn.disabled) return; checkBtn.disabled = true; try { toast("正在核对 Winget 更新源…"); const out = await invoke("check_winget_sources"); toast(out && out.ok ? ("已核对 " + out.checked + " 个 Winget 源") : ((out && out.error) || "核对失败"), !(out && out.ok)); await paint(); } catch (e) { toast(String(e), true); } finally { checkBtn.disabled = false; } };
    const runAutoBind = async (auto) => {
      const btn = $("#winget-autobind", panel); if (btn) btn.disabled = true;
      try {
        toast(auto ? "正在用已安装程序自动匹配 Winget 包…" : "正在重新匹配已安装程序…");
        const out = await invoke("auto_bind_winget_sources");
        if (out && out.ok) { toast("自动绑定完成：新增 " + out.added + " 个，匹配 " + out.matched + " 个" + (out.skipped ? "，跳过 " + out.skipped + " 个已存在" : "")); await paint(); }
        else toast((out && out.error) || "自动匹配失败", true);
      } catch (e) { toast(String(e), true); } finally { if (btn) btn.disabled = false; }
    };
    const bindBtn = $("#winget-autobind", panel); if (bindBtn) bindBtn.onclick = () => runAutoBind(false);
    panel.__sdPaint = paint;
  }


  async function mountChocolateySources() {
    const root = $(".page-inner"); if (!root || $("#chocolatey-sources-panel")) return;
    const panel = document.createElement("section"); panel.id = "chocolatey-sources-panel"; panel.className = "panel"; panel.style.marginTop = "14px"; panel.setAttribute("aria-label", "Chocolatey 更新源");
    panel.innerHTML = '<div class="panel-head"><h2>Chocolatey 更新源</h2><span class="small muted" style="margin-left:auto">通过 Chocolatey 社区源 OData 接口查询最新稳定版；同一软件多个来源有更新时只保留最高版本</span></div><div class="panel-body" style="padding:12px 14px"><div class="inline" style="flex-wrap:wrap;margin-bottom:6px"><input id="chocolatey-package-id" class="input code-field" style="flex:1;min-width:260px" placeholder="Chocolatey 包 ID，例如 git" aria-label="Chocolatey 包 ID"><input id="chocolatey-program" class="input" style="width:200px" placeholder="本机程序名（可空，自动匹配）" aria-label="本机程序名"><button id="chocolatey-add" class="btn btn-sm btn-signal" type="button">添加并核对</button><button id="chocolatey-check" class="btn btn-sm" type="button">核对全部</button><button id="chocolatey-autobind" class="btn btn-sm btn-signal" type="button">自动匹配已安装程序</button></div><div class="small muted" id="chocolatey-hint">不知道 Chocolatey 包 ID？点「自动匹配已安装程序」，有 choco 时读取本地已安装包，没有时按已安装程序名查询 Chocolatey 社区源自动绑定；也可以手动填写包 ID（例如 <span class="mono">git</span>、<span class="mono">7zip</span>、<span class="mono">googlechrome</span>）。查询走社区源 OData 接口，升级需要本机有 <span class="mono">choco</span> 命令。</div><div id="chocolatey-list"></div></div>';
    root.appendChild(panel);
    const list = $("#chocolatey-list", panel); let checkingIds = new Set(); let lastItems = [];
    const setChecking = (id, on) => { if (on) checkingIds.add(id); else checkingIds.delete(id); };
    const paint = async () => {
      let r; try { r = await invoke("list_chocolatey_sources"); } catch (e) { r = { ok: false, error: String(e) }; }
      if (!r || !r.ok) { list.innerHTML = emptyHtml("Chocolatey 更新源读取失败", (r && r.error) || "请稍后重试"); return; }
      const all = r.items || []; const items = sortSourcesUpdateFirst(all.filter((w) => !sourceQuery || (String(w.program || "") + " " + String(w.package_id || "") + " " + String(w.status || "")).toLowerCase().includes(sourceQuery))); lastItems = all;
      sdChocolateySourceCount = all.length; sdChocolateyUpdateCount = all.filter((w) => w && w.status === "ok" && w.update_available).length; sdPendingUpdateCount = null; syncSourceCounts(); syncUpdateCounts();
      const hint = $("#chocolatey-hint", panel); if (hint && r.choco_available === false) { hint.innerHTML = '<strong style="color:var(--danger)">未检测到 choco 命令</strong>：版本查询仍可通过 Chocolatey 社区源完成；执行「用 Chocolatey 升级」前需要先安装 Chocolatey。<button class="link-btn" id="choco-install-link" type="button">打开 Chocolatey 安装说明</button>'; const il = $("#choco-install-link", panel); if (il) il.onclick = () => invoke("open_external_url", { url: "https://chocolatey.org/install" }); }
      if (!items.length) { list.innerHTML = all.length ? emptyHtml("没有匹配的 Chocolatey 更新源", "换个关键词或清空搜索。") : '<p class="small muted">还没有 Chocolatey 更新源。填写 Chocolatey 包 ID（例如 <span class="mono">git</span>、<span class="mono">7zip</span>），核对时会调用 Chocolatey 社区源查询最新稳定版并与已安装程序版本比较。</p>'; return; }
      list.innerHTML = items.map((w) => {
        const checking = checkingIds.has(w.id);
        const chip = checking ? "核对中…" : w.clamped_by_stable ? "稳定版为准" : (w.over_stable && w.update_available ? "灰度可用" : w.status === "ok" ? (w.update_available ? "有更新" : (w.local_version ? "已是最新" : "已获取版本")) : (w.status === "error" ? "核对失败" : "未核对"));
        return '<div class="gh-card" style="margin-top:8px"><div class="gh-top"><span class="gh-logo" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-cube"></use></svg></span><div style="flex:1;min-width:0"><div class="gh-repo">' + esc(w.program || w.package_id) + '<span class="tag tag-msi" style="margin-left:6px">Chocolatey</span></div><div class="gh-sub mono" style="overflow-wrap:anywhere">' + esc(w.package_id) + '</div></div><span class="status-chip">' + esc(chip) + '</span></div><div class="gh-body"><span class="mono">本地 ' + esc(w.local_version || "未识别") + ' → ' + esc(w.latest_version || "?") + '</span><span class="gh-flag"><button class="btn btn-sm btn-quiet" data-choco-check="' + esc(w.id) + '" type="button">核对</button><button class="btn btn-sm btn-signal" data-choco-upgrade="' + esc(w.id) + '" ' + ((!w.update_available || checking) ? "disabled " : "") + 'type="button">用 Chocolatey 升级</button><button class="btn btn-sm btn-quiet" data-choco-edit="' + esc(w.id) + '" type="button">编辑</button><button class="btn btn-sm btn-quiet" data-choco-remove="' + esc(w.id) + '" type="button">移除</button></span></div>' + (w.reason ? '<div class="small muted" style="overflow-wrap:anywhere;margin-top:4px">' + esc(w.reason) + '</div>' : "") + (w.upgrade_mode === "uninstall_first" ? '<div class="small" style="margin-top:4px;color:var(--warn)">升级方式：先卸载旧版再安装（升级前会弹窗确认）</div>'   : w.upgrade_mode === "interactive" ? '<div class="small" style="margin-top:4px;color:var(--warn)">升级方式：需要交互式安装（升级前会弹窗确认，会出现安装器窗口）</div>' : "") + '</div>';
      }).join("");
      $$("[data-choco-check]", list).forEach((b) => { b.onclick = async () => { if (b.disabled) return; const id = b.dataset.chocoCheck; b.disabled = true; setChecking(id, true); paint(); try { const out = await invoke("check_chocolatey_sources", { ids: [id] }); toast(out && out.ok ? "Chocolatey 核对完成" : ((out && out.error) || "Chocolatey 核对失败"), !(out && out.ok)); } catch (e) { toast(String(e), true); } finally { setChecking(id, false); await paint(); } }; });
      $$("[data-choco-upgrade]", list).forEach((b) => { b.onclick = async () => { const w = lastItems.find((x) => x.id === b.dataset.chocoUpgrade); if (!w || b.disabled) return; if (!(await sdConfirm("用 Chocolatey 升级 " + (w.program || w.package_id) + " 到 " + w.latest_version + "？\n会调用 choco upgrade " + w.package_id + " -y，可能需要管理员权限；本机需已安装 Chocolatey。", { title: "用 Chocolatey 升级" }))) return; b.disabled = true; toast("正在通过 Chocolatey 升级，请稍候…"); try { const out = await invoke("upgrade_chocolatey_source", { id: w.id }); toast(out && out.ok ? (out.message || "Chocolatey 升级完成") : ((out && out.error) || "Chocolatey 升级失败"), !(out && out.ok)); } catch (e) { toast(String(e), true); } await paint(); }; });
      $$("[data-choco-edit]", list).forEach((b) => { b.onclick = async () => { const w = lastItems.find((x) => x.id === b.dataset.chocoEdit); if (!w) return; const pid = await sdPrompt("Chocolatey 包 ID（例如 git、7zip）：", w.package_id, { title: "编辑 Chocolatey 更新源" }); if (pid == null) return; if (!pid.trim()) return toast("Chocolatey 包 ID 不能为空", true); const prog = await sdPrompt("本机程序名（留空保持当前）：", w.program || "", { title: "编辑 Chocolatey 更新源" }); if (prog == null) return; try { const out = await invoke("update_chocolatey_source", { id: w.id, packageId: pid.trim(), program: prog.trim() }); if (!out || !out.ok) return toast((out && out.error) || "保存失败", true); toast("已保存，正在重新核对…"); setChecking(w.id, true); await paint(); invoke("check_chocolatey_sources", { ids: [w.id] }).catch(() => null).finally(async () => { setChecking(w.id, false); await paint(); }); } catch (e) { toast(String(e), true); } }; });
      $$("[data-choco-remove]", list).forEach((b) => { b.onclick = async () => { const w = lastItems.find((x) => x.id === b.dataset.chocoRemove); if (!w) return; if (!(await sdConfirm("移除 Chocolatey 更新源 " + (w.program || w.package_id) + "？", { title: "移除 Chocolatey 源" }))) return; try { const out = await invoke("remove_chocolatey_source", { id: w.id }); if (!out || !out.ok) return toast((out && out.error) || "移除失败", true); toast("已移除"); await paint(); } catch (e) { toast(String(e), true); } }; });
    };
    const addBtn = $("#chocolatey-add", panel); if (addBtn) addBtn.onclick = async () => {
      const pid = ($("#chocolatey-package-id", panel).value || "").trim(), prog = ($("#chocolatey-program", panel).value || "").trim();
      if (!pid) return toast("请填写 Chocolatey 包 ID，例如 git、7zip", true);
      if (addBtn.disabled) return; addBtn.disabled = true;
      try {
        const out = await invoke("add_chocolatey_source", { packageId: pid, program: prog || null });
        if (!out || !out.ok) return toast((out && out.error) || "添加失败", true);
        $("#chocolatey-package-id", panel).value = ""; $("#chocolatey-program", panel).value = "";
        setChecking(out.id, true); await paint();
        toast("已添加到列表，后台正在通过 Chocolatey 核对最新版…");
        invoke("check_chocolatey_sources", { ids: [out.id] }).then((res) => { toast(res && res.ok ? "Chocolatey 核对完成" : ((res && res.error) || "Chocolatey 核对失败"), !(res && res.ok)); }).catch((e) => toast(String(e), true)).finally(async () => { setChecking(out.id, false); try { await paint(); } catch (_) {} });
      } catch (e) { toast(String(e), true); } finally { addBtn.disabled = false; }
    };
    const checkBtn = $("#chocolatey-check", panel); if (checkBtn) checkBtn.onclick = async () => { if (checkBtn.disabled) return; checkBtn.disabled = true; try { toast("正在核对 Chocolatey 更新源…"); const out = await invoke("check_chocolatey_sources"); toast(out && out.ok ? ("已核对 " + out.checked + " 个 Chocolatey 源") : ((out && out.error) || "核对失败"), !(out && out.ok)); await paint(); } catch (e) { toast(String(e), true); } finally { checkBtn.disabled = false; } };
    const runAutoBind = async (auto) => {
      const btn = $("#chocolatey-autobind", panel); if (btn) btn.disabled = true;
      try {
        toast(auto ? "正在用已安装程序自动匹配 Chocolatey 包…" : "正在重新匹配已安装程序…");
        const out = await invoke("auto_bind_chocolatey_sources");
        if (out && out.ok) { toast("自动绑定完成：新增 " + out.added + " 个，匹配 " + out.matched + " 个" + (out.skipped ? "，跳过 " + out.skipped + " 个已存在" : "")); await paint(); }
        else toast((out && out.error) || "自动匹配失败", true);
      } catch (e) { toast(String(e), true); } finally { if (btn) btn.disabled = false; }
    };
    const bindBtn = $("#chocolatey-autobind", panel); if (bindBtn) bindBtn.onclick = () => runAutoBind(false);
    panel.__sdPaint = paint;
  }

  async function mountScoopSources() {
    const root = $(".page-inner"); if (!root || $("#scoop-sources-panel")) return;
    const panel = document.createElement("section"); panel.id = "scoop-sources-panel"; panel.className = "panel"; panel.style.marginTop = "14px"; panel.setAttribute("aria-label", "Scoop 更新源");
    panel.innerHTML = '<div class="panel-head"><h2>Scoop 更新源</h2><span class="small muted" style="margin-left:auto">读取 Scoop 官方 Main / Extras 桶的 manifest 查询最新版；同一软件多个来源有更新时只保留最高版本</span></div><div class="panel-body" style="padding:12px 14px"><div class="inline" style="flex-wrap:wrap;margin-bottom:6px"><input id="scoop-package-id" class="input code-field" style="flex:1;min-width:260px" placeholder="Scoop 应用名，例如 git" aria-label="Scoop 包 ID"><input id="scoop-program" class="input" style="width:200px" placeholder="本机程序名（可空，自动匹配）" aria-label="本机程序名"><button id="scoop-add" class="btn btn-sm btn-signal" type="button">添加并核对</button><button id="scoop-check" class="btn btn-sm" type="button">核对全部</button><button id="scoop-autobind" class="btn btn-sm btn-signal" type="button">自动匹配已安装程序</button></div><div class="small muted" id="scoop-hint">不知道 Scoop 应用名？点「自动匹配已安装程序」，有 scoop 时读取本地已安装应用，没有时按已安装程序名查询 Main / Extras 桶 manifest 自动绑定；也可以手动填写应用名（例如 <span class="mono">git</span>、<span class="mono">7zip</span>、<span class="mono">vscode</span>）。查询走官方 manifest，升级需要本机有 <span class="mono">scoop</span> 命令。</div><div id="scoop-list"></div></div>';
    root.appendChild(panel);
    const list = $("#scoop-list", panel); let checkingIds = new Set(); let lastItems = [];
    const setChecking = (id, on) => { if (on) checkingIds.add(id); else checkingIds.delete(id); };
    const paint = async () => {
      let r; try { r = await invoke("list_scoop_sources"); } catch (e) { r = { ok: false, error: String(e) }; }
      if (!r || !r.ok) { list.innerHTML = emptyHtml("Scoop 更新源读取失败", (r && r.error) || "请稍后重试"); return; }
      const all = r.items || []; const items = sortSourcesUpdateFirst(all.filter((w) => !sourceQuery || (String(w.program || "") + " " + String(w.package_id || "") + " " + String(w.status || "")).toLowerCase().includes(sourceQuery))); lastItems = all;
      sdScoopSourceCount = all.length; sdScoopUpdateCount = all.filter((w) => w && w.status === "ok" && w.update_available).length; sdPendingUpdateCount = null; syncSourceCounts(); syncUpdateCounts();
      const hint = $("#scoop-hint", panel); if (hint && r.scoop_available === false) { hint.innerHTML = '<strong style="color:var(--danger)">未检测到 scoop 命令</strong>：版本查询仍可通过 Scoop 官方 manifest 完成；执行「用 Scoop 升级」前需要先安装 Scoop。<button class="link-btn" id="scoop-install-link" type="button">打开 Scoop 安装说明</button>'; const il = $("#scoop-install-link", panel); if (il) il.onclick = () => invoke("open_external_url", { url: "https://scoop.sh" }); }
      if (!items.length) { list.innerHTML = all.length ? emptyHtml("没有匹配的 Scoop 更新源", "换个关键词或清空搜索。") : '<p class="small muted">还没有 Scoop 更新源。填写 Scoop 应用名（例如 <span class="mono">git</span>、<span class="mono">7zip</span>、<span class="mono">vscode</span>），核对时会读取 Scoop 官方 manifest 的最新版并与已安装程序版本比较。</p>'; return; }
      list.innerHTML = items.map((w) => {
        const checking = checkingIds.has(w.id);
        const chip = checking ? "核对中…" : w.clamped_by_stable ? "稳定版为准" : (w.over_stable && w.update_available ? "灰度可用" : w.status === "ok" ? (w.update_available ? "有更新" : (w.local_version ? "已是最新" : "已获取版本")) : (w.status === "error" ? "核对失败" : "未核对"));
        return '<div class="gh-card" style="margin-top:8px"><div class="gh-top"><span class="gh-logo" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-cube"></use></svg></span><div style="flex:1;min-width:0"><div class="gh-repo">' + esc(w.program || w.package_id) + '<span class="tag tag-msi" style="margin-left:6px">Scoop</span></div><div class="gh-sub mono" style="overflow-wrap:anywhere">' + esc(w.package_id) + '</div></div><span class="status-chip">' + esc(chip) + '</span></div><div class="gh-body"><span class="mono">本地 ' + esc(w.local_version || "未识别") + ' → ' + esc(w.latest_version || "?") + '</span><span class="gh-flag"><button class="btn btn-sm btn-quiet" data-scoop-check="' + esc(w.id) + '" type="button">核对</button><button class="btn btn-sm btn-signal" data-scoop-upgrade="' + esc(w.id) + '" ' + ((!w.update_available || checking) ? "disabled " : "") + 'type="button">用 Scoop 升级</button><button class="btn btn-sm btn-quiet" data-scoop-edit="' + esc(w.id) + '" type="button">编辑</button><button class="btn btn-sm btn-quiet" data-scoop-remove="' + esc(w.id) + '" type="button">移除</button></span></div>' + (w.reason ? '<div class="small muted" style="overflow-wrap:anywhere;margin-top:4px">' + esc(w.reason) + '</div>' : "") + (w.upgrade_mode === "uninstall_first" ? '<div class="small" style="margin-top:4px;color:var(--warn)">升级方式：先卸载旧版再安装（升级前会弹窗确认）</div>'   : w.upgrade_mode === "interactive" ? '<div class="small" style="margin-top:4px;color:var(--warn)">升级方式：需要交互式安装（升级前会弹窗确认，会出现安装器窗口）</div>' : "") + '</div>';
      }).join("");
      $$("[data-scoop-check]", list).forEach((b) => { b.onclick = async () => { if (b.disabled) return; const id = b.dataset.scoopCheck; b.disabled = true; setChecking(id, true); paint(); try { const out = await invoke("check_scoop_sources", { ids: [id] }); toast(out && out.ok ? "Scoop 核对完成" : ((out && out.error) || "Scoop 核对失败"), !(out && out.ok)); } catch (e) { toast(String(e), true); } finally { setChecking(id, false); await paint(); } }; });
      $$("[data-scoop-upgrade]", list).forEach((b) => { b.onclick = async () => { const w = lastItems.find((x) => x.id === b.dataset.scoopUpgrade); if (!w || b.disabled) return; if (!(await sdConfirm("用 Scoop 升级 " + (w.program || w.package_id) + " 到 " + w.latest_version + "？\n会调用 scoop update " + w.package_id + "，本机需已安装 Scoop。", { title: "用 Scoop 升级" }))) return; b.disabled = true; toast("正在通过 Scoop 升级，请稍候…"); try { const out = await invoke("upgrade_scoop_source", { id: w.id }); toast(out && out.ok ? (out.message || "Scoop 升级完成") : ((out && out.error) || "Scoop 升级失败"), !(out && out.ok)); } catch (e) { toast(String(e), true); } await paint(); }; });
      $$("[data-scoop-edit]", list).forEach((b) => { b.onclick = async () => { const w = lastItems.find((x) => x.id === b.dataset.scoopEdit); if (!w) return; const pid = await sdPrompt("Scoop 包 ID（例如 git、7zip）：", w.package_id, { title: "编辑 Scoop 更新源" }); if (pid == null) return; if (!pid.trim()) return toast("Scoop 包 ID 不能为空", true); const prog = await sdPrompt("本机程序名（留空保持当前）：", w.program || "", { title: "编辑 Scoop 更新源" }); if (prog == null) return; try { const out = await invoke("update_scoop_source", { id: w.id, packageId: pid.trim(), program: prog.trim() }); if (!out || !out.ok) return toast((out && out.error) || "保存失败", true); toast("已保存，正在重新核对…"); setChecking(w.id, true); await paint(); invoke("check_scoop_sources", { ids: [w.id] }).catch(() => null).finally(async () => { setChecking(w.id, false); await paint(); }); } catch (e) { toast(String(e), true); } }; });
      $$("[data-scoop-remove]", list).forEach((b) => { b.onclick = async () => { const w = lastItems.find((x) => x.id === b.dataset.scoopRemove); if (!w) return; if (!(await sdConfirm("移除 Scoop 更新源 " + (w.program || w.package_id) + "？", { title: "移除 Scoop 源" }))) return; try { const out = await invoke("remove_scoop_source", { id: w.id }); if (!out || !out.ok) return toast((out && out.error) || "移除失败", true); toast("已移除"); await paint(); } catch (e) { toast(String(e), true); } }; });
    };
    const addBtn = $("#scoop-add", panel); if (addBtn) addBtn.onclick = async () => {
      const pid = ($("#scoop-package-id", panel).value || "").trim(), prog = ($("#scoop-program", panel).value || "").trim();
      if (!pid) return toast("请填写 Scoop 包 ID，例如 git、7zip", true);
      if (addBtn.disabled) return; addBtn.disabled = true;
      try {
        const out = await invoke("add_scoop_source", { packageId: pid, program: prog || null });
        if (!out || !out.ok) return toast((out && out.error) || "添加失败", true);
        $("#scoop-package-id", panel).value = ""; $("#scoop-program", panel).value = "";
        setChecking(out.id, true); await paint();
        toast("已添加到列表，后台正在通过 Scoop 核对最新版…");
        invoke("check_scoop_sources", { ids: [out.id] }).then((res) => { toast(res && res.ok ? "Scoop 核对完成" : ((res && res.error) || "Scoop 核对失败"), !(res && res.ok)); }).catch((e) => toast(String(e), true)).finally(async () => { setChecking(out.id, false); try { await paint(); } catch (_) {} });
      } catch (e) { toast(String(e), true); } finally { addBtn.disabled = false; }
    };
    const checkBtn = $("#scoop-check", panel); if (checkBtn) checkBtn.onclick = async () => { if (checkBtn.disabled) return; checkBtn.disabled = true; try { toast("正在核对 Scoop 更新源…"); const out = await invoke("check_scoop_sources"); toast(out && out.ok ? ("已核对 " + out.checked + " 个 Scoop 源") : ((out && out.error) || "核对失败"), !(out && out.ok)); await paint(); } catch (e) { toast(String(e), true); } finally { checkBtn.disabled = false; } };
    const runAutoBind = async (auto) => {
      const btn = $("#scoop-autobind", panel); if (btn) btn.disabled = true;
      try {
        toast(auto ? "正在用已安装程序自动匹配 Scoop 包…" : "正在重新匹配已安装程序…");
        const out = await invoke("auto_bind_scoop_sources");
        if (out && out.ok) { toast("自动绑定完成：新增 " + out.added + " 个，匹配 " + out.matched + " 个" + (out.skipped ? "，跳过 " + out.skipped + " 个已存在" : "")); await paint(); }
        else toast((out && out.error) || "自动匹配失败", true);
      } catch (e) { toast(String(e), true); } finally { if (btn) btn.disabled = false; }
    };
    const bindBtn = $("#scoop-autobind", panel); if (bindBtn) bindBtn.onclick = () => runAutoBind(false);
    panel.__sdPaint = paint;
  }
  function mountSourceTabs() {
    const root = $(".page-inner"); const tabs = $("#source-tabs", root); if (!tabs) return;
    const webPanel = $("#web-sources-panel", root);
    const wingetPanel = $("#winget-sources-panel", root);
    const chocoPanel = $("#chocolatey-sources-panel", root);
    const scoopPanel = $("#scoop-sources-panel", root);
    const ghRoot = $("#design-github-view", root);
    const ghParts = ghRoot ? [ghRoot] : $(".stats, .gh-grid, .callout", root);
    const guessBtn = $("#guess-sources", root);
    const addGithubBtn = $("#add-github-source", root);
    const setTab = (mode) => {
      $$("[data-src-tab]", tabs).forEach((b) => { const on = b.dataset.srcTab === mode; b.classList.toggle("is-on", on); b.setAttribute("aria-selected", on ? "true" : "false"); });
      ghParts.forEach((el) => { el.style.display = mode === "github" ? "" : "none"; });
      if (webPanel) webPanel.style.display = mode === "web" ? "" : "none";
      if (wingetPanel) wingetPanel.style.display = mode === "winget" ? "" : "none";
      if (chocoPanel) chocoPanel.style.display = mode === "chocolatey" ? "" : "none";
      if (scoopPanel) scoopPanel.style.display = mode === "scoop" ? "" : "none";
      // 「猜仓库」与 GitHub 使用说明只属于 GitHub 标签，其他标签下不显示
      if (guessBtn) guessBtn.style.display = mode === "github" ? "" : "none";
      const batchBtn = $("#batch-edit-sources", root); if (batchBtn) batchBtn.style.display = mode === "github" ? "" : "none";
      if (addGithubBtn) addGithubBtn.style.display = mode === "github" ? "" : "none";
      const ghChips = $(".toolbar .chips", root); if (ghChips) ghChips.style.display = mode === "github" ? "" : "none";
      // 只渲染当前标签页内容：其它更新源面板在首次切换到对应标签时才请求列表并构建卡片，减少首屏 DOM 与 IPC。
      const targetPanel = mode === "web" ? webPanel : mode === "winget" ? wingetPanel : mode === "chocolatey" ? chocoPanel : mode === "scoop" ? scoopPanel : null;
      if (targetPanel && !targetPanel.__sdLoaded && typeof targetPanel.__sdPaint === "function") {
        targetPanel.__sdLoaded = true;
        Promise.resolve(targetPanel.__sdPaint()).catch(() => {});
      }
    };
    tabs.onclick = (e) => { const b = e.target.closest("[data-src-tab]"); if (b) { setTab(b.dataset.srcTab); uiSessionSet("sources.tab", b.dataset.srcTab); } };
    setTab(uiSessionGet("sources.tab", "github"));
  }

  async function mountWebSources() {
    const root = $(".page-inner"); if (!root || $("#web-sources-panel")) return;
    const panel = document.createElement("section"); panel.id = "web-sources-panel"; panel.className = "panel"; panel.style.marginTop = "14px"; panel.setAttribute("aria-label", "网页更新源");
    panel.innerHTML = "<div class=\"panel-head\"><h2>网页更新源</h2><span class=\"tip-wrap\" tabindex=\"0\" role=\"note\" aria-label=\"网页更新源填写教程\"><svg class=\"icon icon-sm\" aria-hidden=\"true\"><use href=\"icons.svg#ic-info\"></use></svg><span class=\"tip-pop\" role=\"tooltip\"><strong>填写教程：</strong>① 稳定直链或官网下载页（例如 <code>https://cn.3dhome.life/download/windows</code>）：填页面 URL，版本、安装包文件名和下载地址会自动识别；官网发新版后保持同一 URL 即可。② 普通静态下载页：填页面 URL 自动提取版本号和 exe/msi 链接；自动失败时再用版本/下载正则。③ JS 动态页（如夸克、即梦、ego lite）：会解析页面脚本与配置接口拿到真实安装包地址；下载页不带版本号时，在高级设置填「版本来源页」（更新日志 / Release Notes）即可自动获取最新版本，不必手填固定版本号。④ 绑定本机程序：点卡片「绑定程序」选择已安装程序，自动读取真实版本参与比较；追踪安装完成后也会回写程序名和版本。</span></span><span class=\"small muted\" style=\"margin-left:auto\">只填一个链接，自动识别版本与安装包</span></div><div class=\"panel-body\" style=\"padding:12px 14px\"><div class=\"inline\" style=\"flex-wrap:wrap;margin-bottom:6px\"><input id=\"web-url\" class=\"input code-field\" style=\"flex:1;min-width:280px\" placeholder=\"粘贴下载直链或官网下载页 URL，自动识别版本和安装包\" aria-label=\"下载链接\"><button id=\"web-add\" class=\"btn btn-sm btn-signal\" type=\"button\">添加并识别</button><button id=\"web-check\" class=\"btn btn-sm\" type=\"button\">核对全部</button><button id=\"web-cancel-edit\" class=\"btn btn-sm btn-quiet\" type=\"button\" style=\"display:none\">取消编辑</button></div><div class=\"small muted\" style=\"margin-bottom:8px\">只需提供一个下载链接或官网下载页；版本号、安装包文件名和下载地址由程序自动分析。下载页不带版本号时，可在高级设置填写更新日志 / Release Notes 作为「版本来源页」。<button class=\"link-btn\" id=\"web-toggle-advanced\" type=\"button\" style=\"margin-left:6px\">高级设置（可选）</button></div><div id=\"web-advanced\" style=\"display:none;border-top:1px solid var(--line);padding-top:8px;margin-bottom:8px\"><div class=\"inline\" style=\"flex-wrap:wrap;margin-bottom:8px\"><input id=\"web-name\" class=\"input\" style=\"width:180px\" placeholder=\"名称（自动识别，可空）\"><input id=\"web-program\" class=\"input\" style=\"width:200px\" placeholder=\"本机程序名（自动匹配，可空）\"></div><div class=\"inline\" style=\"flex-wrap:wrap;margin-bottom:8px\"><input id=\"web-ver-re\" class=\"input code-field\" style=\"flex:1;min-width:220px\" placeholder=\"版本正则（仅自动识别失败时）\"><input id=\"web-dl-re\" class=\"input code-field\" style=\"flex:1;min-width:220px\" placeholder=\"下载链接正则（仅自动识别失败时）\"></div><div class=\"inline\" style=\"flex-wrap:wrap;margin-bottom:8px\"><input id=\"web-version-source\" class=\"input code-field\" style=\"flex:1;min-width:300px\" placeholder=\"版本来源页（可选：更新日志 / Release Notes URL，适合下载页不带版本号的软件）\"><input id=\"web-version-source-re\" class=\"input code-field\" style=\"width:280px\" placeholder=\"版本号正则（仅解析失败时，捕获组 1 为版本）\"></div><div class=\"inline\" style=\"flex-wrap:wrap;margin-bottom:4px\"><input id=\"web-manual-ver\" class=\"input code-field\" style=\"flex:1;min-width:220px\" placeholder=\"固定版本号（不推荐，优先用版本来源页）\"><input id=\"web-direct-dl\" class=\"input code-field\" style=\"flex:1;min-width:260px\" placeholder=\"备用安装包直链（可选）\"></div><div class=\"small muted\">高级项留空即可。下载页没有版本号（如只给稳定安装包或版本在更新日志里）时，填「版本来源页」即可自动获取最新版本；下载链接仍从下载页/直链获取。</div></div><div id=\"web-list\"></div></div>";
    root.appendChild(panel);
    [["web-name", "web.name"], ["web-program", "web.program"], ["web-url", "web.url"], ["web-ver-re", "web.ver"], ["web-dl-re", "web.dl"], ["web-manual-ver", "web.manual"], ["web-direct-dl", "web.direct"], ["web-version-source", "web.versionSource"], ["web-version-source-re", "web.versionSourceRe"]].forEach(([id, key]) => bindDraftInput($("#" + id, panel), key));
    const list = $("#web-list", panel);
    const cancelEditBtn = $("#web-cancel-edit", panel);
    const toggleAdv = $("#web-toggle-advanced", panel);
    const advBox = $("#web-advanced", panel);
    let advOpen = false;
    const setAdv = (open) => { advOpen = !!open; if (advBox) advBox.style.display = advOpen ? "" : "none"; if (toggleAdv) toggleAdv.textContent = advOpen ? "收起高级设置" : "高级设置（可选）"; };
    if (toggleAdv) toggleAdv.onclick = () => setAdv(!advOpen);
    let editingId = null;
    let lastItems = [];
    const checkingIds = new Set();
  const openWebEditDialog = (s) => {
    const old = $("#web-edit-dialog"); if (old) old.remove();
    const mask = document.createElement("div"); mask.id = "web-edit-dialog"; mask.className = "sd-dialog-mask";
    const field = (id, label, value, placeholder) => '<label style="display:block;margin-bottom:10px"><span class="small muted" style="display:block;margin-bottom:4px">' + label + '</span><input id="' + id + '" class="input" style="width:100%" value="' + esc(value || "") + '" placeholder="' + esc(placeholder || "") + '"></label>';
    mask.innerHTML = '<div class="sd-dialog-card" style="width:min(680px,100%);max-height:min(88vh,820px);display:flex;flex-direction:column"><div style="display:flex;align-items:center;justify-content:space-between;padding:16px 20px;border-bottom:1px solid var(--line)"><h3 style="margin:0;font-size:15px">编辑网页更新源 · ' + esc(s.name || s.program || "网页源") + '</h3><button class="icon-btn" id="wed-close" type="button" aria-label="关闭">✕</button></div><div style="padding:16px 20px;overflow:auto;flex:1">' + field("wed-url", "页面链接 / 下载直链 *", s.url, "https://example.com/download") + field("wed-name", "显示名称（留空可自动识别）", s.name, "例如 夸克网盘") + field("wed-program", "程序名（一般不用填，绑定后自动同步）", s.program, "例如 Quark") + '<button class="btn btn-sm btn-quiet" id="wed-toggle-adv" type="button" style="margin:2px 0 8px">高级设置（可选）</button><div id="wed-advanced" style="display:none">' + field("wed-version-source", "版本来源页（可选：更新日志 / Release Notes URL）", s.version_source_url, "例如 https://example.com/changelog，适合下载页不带版本号的软件") + field("wed-version-source-re", "版本号正则（仅解析版本来源页失败时，捕获组 1 为版本）", s.version_source_regex, "") + field("wed-ver-re", "版本号正则（捕获组 1 为版本）", s.version_regex, "例如 version=([0-9.]+)") + field("wed-dl-re", "下载链接正则（捕获组 1 为链接）", s.download_regex, "") + field("wed-manual-ver", "固定版本号", s.manual_version, "例如 7.7.5.841") + field("wed-direct-dl", "安装包直链", s.direct_download_url, "https://.../setup.exe") + '</div></div><div style="display:flex;justify-content:flex-end;gap:8px;padding:12px 20px 16px;border-top:1px solid var(--line)"><button class="btn btn-sm btn-quiet" id="wed-cancel" type="button">取消</button><button class="btn btn-sm btn-signal" id="wed-save" type="button">保存修改</button></div></div>';
    document.body.appendChild(mask);
    const q = (id) => $("#" + id, mask);
    const adv = q("wed-advanced"); if (s.version_source_url || s.version_source_regex || s.version_regex || s.download_regex || s.manual_version || s.direct_download_url) adv.style.display = "";
    q("wed-toggle-adv").onclick = () => { const open = adv.style.display === "none"; adv.style.display = open ? "" : "none"; q("wed-toggle-adv").textContent = open ? "收起高级设置" : "高级设置（可选）"; };
    const close = () => mask.remove(); q("wed-close").onclick = close; q("wed-cancel").onclick = close; mask.addEventListener("click", (e) => { if (e.target === mask) close(); });
    q("wed-save").onclick = async () => {
      const url = q("wed-url").value.trim(), directDl = q("wed-direct-dl").value.trim();
      if (!url && !directDl) return toast("请填写页面链接或安装包直链", true);
      const saveBtn = q("wed-save"); saveBtn.disabled = true;
      try {
        const out = await invoke("update_web_source", { id: s.id, name: q("wed-name").value.trim(), program: q("wed-program").value.trim(), url, versionRegex: q("wed-ver-re").value.trim(), downloadRegex: q("wed-dl-re").value.trim(), manualVersion: q("wed-manual-ver").value.trim(), directDownloadUrl: directDl, versionSourceUrl: q("wed-version-source").value.trim(), versionSourceRegex: q("wed-version-source-re").value.trim() });
        if (!out || !out.ok) { toast((out && out.error) || "保存失败", true); saveBtn.disabled = false; return; }
        toast("已保存修改，正在重新核对…"); mask.remove();
        await invoke("check_web_sources"); await paint();
      } catch (e) { toast(String(e), true); saveBtn.disabled = false; }
    };
  };

    const paint = async () => {
      webSourcesRefresh = paint;
      let r; try { r = await invoke("list_web_sources"); } catch (e) { r = { ok: false, error: String(e) }; }
      if (!r || !r.ok) { list.innerHTML = emptyHtml("网页更新源读取失败", (r && r.error) || "请稍后重试"); return; }
      const all = r.items || [];
      const items = sortSourcesUpdateFirst(all.filter((s) => !sourceQuery || (String(s.name || "") + " " + String(s.program || "") + " " + String(s.url || "") + " " + String(s.bound_program_id || "")).toLowerCase().includes(sourceQuery)));
      lastItems = all;
      sdWebSourceCount = all.length; sdWebUpdateCount = all.filter(isPendingWebSource).length; syncSourceCounts(); syncUpdateCounts();
      if (!items.length) { list.innerHTML = all.length ? emptyHtml("没有匹配的网页更新源", "换个关键词或清空搜索。") : '<p class="small muted">还没有网页更新源。填写官网或下载页链接，可选填版本/下载链接正则；留空时会自动查找页面里的版本号和 exe/msi 下载链接。</p>'; return; }
      list.innerHTML = items.map((s) => '<div class="gh-card" style="margin-top:8px"><div class="gh-top"><span class="gh-logo" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-window"></use></svg></span><div style="flex:1;min-width:0"><div class="gh-repo">' + esc(s.name || s.program || "网页更新源") + (s.fixed_link ? '<span class="tag tag-warn" style="margin-left:6px">固定版本直链</span>' : '') + '</div><div class="gh-sub mono" style="overflow-wrap:anywhere">' + esc(s.url) + '</div>' + (s.bound_program_id ? '<div class="small" style="margin-top:3px;color:var(--signal-ink)">已绑定本机程序：' + esc(s.program) + ' ' + esc(s.local_version || "") + '</div>' : '') + '</div><span class="status-chip">' + esc(checkingIds.has(s.id) ? "核对中…" : s.status === "ok" ? (!s.local_version ? (s.download_ready ? "已下载待安装" : "已获取版本") : (s.update_available ? "有更新" : "已是最新")) : (s.status === "error" ? "核对失败" : "未核对")) + '</span></div><div class="gh-body"><span class="mono">本地 ' + esc(s.local_version || "未识别") + ' → ' + esc(s.latest_version || "?") + '</span><span class="gh-flag"><button class="btn btn-sm btn-quiet" data-web-check="' + esc(s.id) + '" type="button">核对</button><button class="btn btn-sm btn-signal" data-web-install="' + esc(s.id) + '" ' + (!s.download_url ? "disabled " : "") + 'type="button">下载并追踪安装</button>' + '<a class="btn btn-sm" href="' + esc(s.url) + '" target="_blank" rel="noreferrer">打开页面</a><button class="btn btn-sm btn-quiet" data-web-bind="' + esc(s.id) + '" type="button">' + (s.bound_program_id ? "更换绑定" : "绑定程序") + '</button><button class="btn btn-sm btn-quiet" data-web-edit="' + esc(s.id) + '" type="button">编辑</button><button class="btn btn-sm btn-quiet" data-web-remove="' + esc(s.id) + '" type="button">移除</button></span></div>' + (s.reason ? '<div class="small muted" style="overflow-wrap:anywhere;margin-top:4px">' + esc(s.reason) + '</div>' : "") + '<div class="up-progress" data-web-progress="' + esc(s.id) + '" hidden><div class="up-progress-bar"><div class="up-progress-fill"></div></div><span class="up-progress-text"></span></div></div>').join("");
      $$("[data-web-check]", list).forEach((b) => { b.onclick = async () => { b.disabled = true; try { toast("正在核对网页更新源…"); const out = await invoke("check_web_sources"); toast(out && out.ok ? ("已核对 " + out.checked + " 个网页源") : ((out && out.error) || "核对失败"), !(out && out.ok)); await paint(); } finally { b.disabled = false; } }; });
      const setWebBar = (id, p) => { const box = $("[data-web-progress=\"" + id + "\"]", list); if (!box) return; box.hidden = false; const fill = $(".up-progress-fill", box); const txt = $(".up-progress-text", box); const phase = (p && p.phase) || "downloading"; const total = Number((p && p.total) || 0); const dl = Number((p && p.downloaded) || 0); box.classList.remove("is-indeterminate"); if (phase === "done") { fill.style.width = "100%"; txt.textContent = "下载完成，正在追踪安装…"; } else if (phase === "verifying") { fill.style.width = "100%"; txt.textContent = "已下载，正在核对 SHA-256…"; } else if (p && p.percent != null) { const pct = Math.max(0, Math.min(100, Number(p.percent))); fill.style.width = pct + "%"; txt.textContent = pct + "%" + (total > 0 ? " · " + human(dl) + " / " + human(total) : " · " + human(dl)); } else { box.classList.add("is-indeterminate"); fill.style.width = "35%"; txt.textContent = dl > 0 ? ("已下载 " + human(dl) + (total > 0 ? " / " + human(total) : "")) : "正在连接下载源…"; } };
      const hideWebBar = (id) => { const box = $("[data-web-progress=\"" + id + "\"]", list); if (box) box.hidden = true; };
      $$("[data-web-install]", list).forEach((b) => { b.onclick = async () => { if (b.disabled) return; const s = lastItems.find((x) => x.id === b.dataset.webInstall); if (!s) return; if (!s.download_url) return toast("还没有解析到安装包下载链接", true); if (!(await sdConfirm("下载并追踪安装 " + (s.name || s.program || "网页源") + "？会先下载安装包（已下载则直接使用），再执行静默安装并记录安装前后的系统变化。", { title: "下载并追踪安装", okText: "开始" }))) return; b.disabled = true; const old = b.textContent; try { if (!s.download_ready) { b.textContent = "下载中…"; toast("正在下载安装包…"); setWebBar(s.id, { phase: "downloading", downloaded: 0, total: null, percent: null }); const poll = setInterval(async () => { try { const p = await invoke("download_progress", { id: s.id }); if (p && p.ok) setWebBar(s.id, p); } catch (_) {} }, 250); let dl; try { dl = await invoke("download_web_update", { id: s.id }); } finally { clearInterval(poll); } if (!dl || !dl.ok) { hideWebBar(s.id); toast((dl && dl.error) || "下载失败", true); return; } s.download_ready = true; setWebBar(s.id, { phase: "done", downloaded: 1, total: 1, percent: 100 }); } else { setWebBar(s.id, { phase: "done" }); } b.textContent = "安装中…"; toast("正在追踪安装，请稍候…"); const out = await invoke("install_web_update", { id: s.id }); if (!out || !out.ok) hideWebBar(s.id); toast(out && out.ok ? (out.message || "追踪安装完成") : ((out && out.error) || "安装失败"), !(out && out.ok)); await paint(); } catch (e) { toast(String(e), true); } finally { b.disabled = false; b.textContent = old; } }; });
      $$("[data-web-edit]", list).forEach((b) => { b.onclick = () => { const s = lastItems.find((x) => x.id === b.dataset.webEdit); if (s) openWebEditDialog(s); }; });
      $$("[data-web-bind]", list).forEach((b) => { b.onclick = () => { const s = lastItems.find((x) => x.id === b.dataset.webBind); if (s) openBindDialog(s); }; });
      $$("[data-web-remove]", list).forEach((b) => { b.onclick = async () => { if (!(await sdConfirm("移除这个网页更新源？", { title: "移除网页源" }))) return; try { const out = await invoke("remove_web_source", { id: b.dataset.webRemove }); if (!out || !out.ok) toast((out && out.error) || "移除失败", true); await paint(); } catch (e) { toast(String(e), true); } }; });
    };
    const checkInBackground = (ids) => {
      const listIds = (ids || []).filter(Boolean);
      listIds.forEach((id) => checkingIds.add(id));
      return (listIds.length ? invoke("check_web_sources", { ids: listIds }) : invoke("check_web_sources"))
        .then((out) => { if (out && out.ok) toast("核对完成：" + out.checked + " 个网页源已更新"); else toast((out && out.error) || "核对失败", true); })
        .catch((e) => toast("核对失败：" + String(e), true))
        .finally(async () => { listIds.forEach((id) => checkingIds.delete(id)); try { await paint(); } catch (_) {} });
    };
    const add = async () => {
      const name = $("#web-name", panel).value.trim(), program = $("#web-program", panel).value.trim(), url = $("#web-url", panel).value.trim(), ver = $("#web-ver-re", panel).value.trim(), dl = $("#web-dl-re", panel).value.trim();
      const manualVersion = $("#web-manual-ver", panel).value.trim(), directDl = $("#web-direct-dl", panel).value.trim();
      const vsrcEl = $("#web-version-source", panel), vsrcReEl = $("#web-version-source-re", panel);
      const versionSource = vsrcEl ? vsrcEl.value.trim() : "", versionSourceRe = vsrcReEl ? vsrcReEl.value.trim() : "";
      if (!url && !directDl) return toast("请填写官网/下载页 URL，或填写安装包直链", true);
      if (addBtn && addBtn.disabled) return; if (addBtn) addBtn.disabled = true;
      try {
        const wasEdit = !!editingId;
        const out = wasEdit ? await invoke("update_web_source", { id: editingId, name, program, url, versionRegex: ver, downloadRegex: dl, manualVersion, directDownloadUrl: directDl, versionSourceUrl: versionSource, versionSourceRegex: versionSourceRe }) : await invoke("add_web_source", { name, program, url, versionRegex: ver, downloadRegex: dl, localVersion: "", manualVersion, directDownloadUrl: directDl, versionSourceUrl: versionSource, versionSourceRegex: versionSourceRe });
        if (!out || !out.ok) return toast((out && out.error) || (wasEdit ? "保存失败" : "添加失败"), true);
        const addedId = out.id || "";
        if (wasEdit) { editingId = null; if (addBtn) addBtn.textContent = "添加并识别"; if (cancelEditBtn) cancelEditBtn.style.display = "none"; }
        setAdv(false);
        ["web-name", "web-program", "web-url", "web-ver-re", "web-dl-re", "web-manual-ver", "web-direct-dl", "web-version-source", "web-version-source-re"].forEach((id) => { const el = $("#" + id, panel); if (el) el.value = ""; });
        clearDraft(["web.name", "web.program", "web.url", "web.ver", "web.dl", "web.manual", "web.direct", "web.versionSource", "web.versionSourceRe"]);
        if (addedId) checkingIds.add(addedId);
        await paint();
        toast(wasEdit ? "已保存到列表，后台正在核对…" : "已添加到列表，后台正在核对最新版本…");
        checkInBackground(addedId ? [addedId] : []);
      } catch (e) { toast(String(e), true); }
      finally { if (addBtn) addBtn.disabled = false; }
    };
    const addBtn = $("#web-add", panel); if (addBtn) addBtn.onclick = add;
    if (cancelEditBtn) cancelEditBtn.onclick = () => { editingId = null; if (addBtn) addBtn.textContent = "添加并识别"; cancelEditBtn.style.display = "none"; setAdv(false); ["web-name", "web-program", "web-url", "web-ver-re", "web-dl-re", "web-manual-ver", "web-direct-dl", "web-version-source", "web-version-source-re"].forEach((id) => { const el = $("#" + id, panel); if (el) el.value = ""; }); clearDraft(["web.name", "web.program", "web.url", "web.ver", "web.dl", "web.manual", "web.direct", "web.versionSource", "web.versionSourceRe"]); toast("已取消编辑"); };
    const checkBtn = $("#web-check", panel); if (checkBtn) checkBtn.onclick = async () => { checkBtn.disabled = true; try { const out = await invoke("check_web_sources"); toast(out && out.ok ? ("已核对 " + out.checked + " 个网页源") : ((out && out.error) || "核对失败"), !(out && out.ok)); await paint(); } finally { checkBtn.disabled = false; } };
    const urlInput = $("#web-url", panel); if (urlInput) urlInput.onkeydown = (e) => { if (e.key === "Enter") { e.preventDefault(); if (addBtn) addBtn.click(); } };
    panel.__sdPaint = paint;
  }

  async function pageHistory() {
    const list = $(".split-2 > .panel .panel-body");
    let hist = [];
    try { const r = await invoke("list_history_detailed"); if (r && r.ok) hist = r.items || []; } catch (_) { hist = []; }
    let filter = "all", query = "", desc = true;
    const chipsEl = $(".toolbar .chips");
    const search = $(".toolbar .search input");
    const canRollback = (h) => !!(h.undo && h.rollback_state === "available");
    const stateOf = (h) => h.rollback_state === "rolled_back" ? "rolled" : (canRollback(h) ? "can" : "cannot");
    const rowHtml = (h) => '<div class="soft"><span class="soft-icon"><svg class="icon"><use href="icons.svg#ic-history"></use></svg></span><div class="soft-main"><div class="soft-title"><span class="soft-name">' + esc(h.title) + '</span><span class="tag tag-' + (h.result === "ok" ? "ok" : "warn") + '">' + (h.result === "ok" ? "已完成" : "有提示") + '</span></div><div class="soft-sub"><span>' + esc(h.program) + '</span><span class="dot"></span><span>' + timeText(h.created) + '</span></div><div class="small muted" style="margin-top:5px;overflow-wrap:anywhere">' + esc(h.detail || "") + '</div></div><div class="soft-side">' + (canRollback(h) ? '<button class="btn btn-sm" data-rollback="' + esc(h.id) + '" type="button">' + (h.action === "upgrade" ? "回滚到旧版" : "恢复文件") + '</button>' : '<span class="small muted">' + (h.rollback_state === "rolled_back" ? "已回滚" : "已记录") + '</span>') + '</div></div>';
    const paintChips = () => {
      if (!chipsEl) return;
      const defs = [["all", "全部", hist.length], ["can", "可回滚", hist.filter(canRollback).length], ["rolled", "已回滚", hist.filter((h) => stateOf(h) === "rolled").length], ["cannot", "不可回滚", hist.filter((h) => stateOf(h) === "cannot").length]];
      chipsEl.innerHTML = defs.map(([k, l, n]) => '<button class="chip' + (filter === k ? " is-on" : "") + '" data-hist-chip="' + k + '" type="button">' + l + '<span class="count">' + n + '</span></button>').join("");
    };
    const render = () => {
      const vis = hist.filter((h) => {
        if (filter !== "all" && stateOf(h) !== filter) return false;
        if (!query) return true;
        return (String(h.title || "") + " " + String(h.program || "") + " " + String(h.action || "") + " " + String(h.detail || "") + " " + String(h.result || "")).toLowerCase().includes(query);
      }).slice().sort((a, b) => desc ? (Number(b.created) || 0) - (Number(a.created) || 0) : (Number(a.created) || 0) - (Number(b.created) || 0));
      if (list) {
        list.innerHTML = vis.map(rowHtml).join("") || emptyHtml(hist.length ? "没有匹配的历史记录" : "还没有历史记录", hist.length ? "换个筛选条件或清空搜索。" : "卸载、迁移、升级、捕获和清理真正执行之后，记录会出现在这里。");
        $$("[data-rollback]", list).forEach((b) => { b.onclick = async () => { if (!await sdConfirm("执行这次回滚？清理记录会恢复移入隔离区的文件；升级记录会在验签后运行仓库里保留的旧版本安装包。")) return; b.disabled = true; try { const out = await invoke("rollback_operation", { historyId: b.dataset.rollback }); toast(out.message || out.error || (out.ok ? "已恢复" : "部分恢复"), !out.ok); if (out.ok) await pageHistory(); else b.disabled = false; } catch (e) { toast(String(e), true); b.disabled = false; } }; });
      }
      const note = $(".split-2 > .panel .panel-head .small"); if (note) note.textContent = "共 " + hist.length + " 条 · 显示 " + vis.length + " 条";
      const foot = $(".split-2 > .panel .panel-foot"); if (foot) foot.innerHTML = hist.length ? '<span class="small muted">共 ' + hist.length + ' 条，当前显示 ' + vis.length + ' 条</span>' : "";
    };
    paintChips();
    render();
    setTopMeta("共 " + hist.length + " 条历史记录");
    if (search) search.oninput = () => { query = search.value.trim().toLowerCase(); render(); };
    if (chipsEl) chipsEl.onclick = (e) => { const b = e.target.closest("[data-hist-chip]"); if (!b) return; filter = b.dataset.histChip; paintChips(); render(); };
    const sortBtn = $(".toolbar-right .icon-btn"); if (sortBtn) sortBtn.onclick = () => { desc = !desc; render(); };
  }

  async function pageActivity() {
    const body = $(".timeline");
    let hist = [];
    try { const r = await invoke("list_history"); if (r && r.ok) hist = r.items || []; } catch (_) { hist = []; }
    let filter = "all", query = "", desc = true;
    const chipsEl = $(".toolbar .chips");
    const search = $(".toolbar .search input");
    const kindOf = (h) => { const a = String(h.action || "").toLowerCase(); if (/uninstall|remove|cleanup/.test(a)) return "uninstall"; if (/upgrade|update|download|install/.test(a)) return "upgrade"; if (/capture|trace|record/.test(a)) return "capture"; return "other"; };
    const paintChips = () => {
      if (!chipsEl) return;
      const defs = [["all", "全部", hist.length], ["upgrade", "升级", hist.filter((h) => kindOf(h) === "upgrade").length], ["uninstall", "卸载", hist.filter((h) => kindOf(h) === "uninstall").length], ["capture", "录制", hist.filter((h) => kindOf(h) === "capture").length], ["fail", "失败", hist.filter((h) => h.result !== "ok").length]];
      chipsEl.innerHTML = defs.map(([k, l, n]) => '<button class="chip' + (filter === k ? " is-on" : "") + '" data-act-chip="' + k + '" type="button">' + l + '<span class="count">' + n + '</span></button>').join("");
    };
    const render = () => {
      const vis = hist.filter((h) => {
        if (filter === "fail") { if (h.result === "ok") return false; }
        else if (filter !== "all" && kindOf(h) !== filter) return false;
        if (!query) return true;
        return (String(h.title || "") + " " + String(h.detail || "") + " " + String(h.program || "") + " " + String(h.action || "") + " " + String(h.result || "")).toLowerCase().includes(query);
      }).slice().sort((a, b) => desc ? (Number(b.created) || 0) - (Number(a.created) || 0) : (Number(a.created) || 0) - (Number(b.created) || 0));
      if (body) {
        body.innerHTML = vis.map((h) => '<div class="tl-item ' + (h.result === "ok" ? "is-ok" : h.result === "error" ? "is-danger" : "is-warn") + '"><span class="tl-dot"><svg class="icon"><use href="icons.svg#ic-' + (h.result === "ok" ? "check" : h.result === "error" ? "x" : "alert") + '"></use></svg></span><div class="tl-head"><span class="tl-title">' + esc(h.title) + '</span><span class="tl-time">' + timeText(h.created) + '</span></div><p class="tl-desc">' + esc(h.detail || "") + '</p></div>').join("") || emptyHtml(hist.length ? "没有匹配的活动记录" : "还没有活动记录", hist.length ? "换个筛选条件或清空搜索。" : "卸载、迁移或回滚完成后，这里会留下真实记录。");
      }
      const note = $(".split-2 .card-head .card-note"); if (note) note.textContent = hist.length ? (vis.length + " / " + hist.length + " 条") : "暂无记录";
    };
    paintChips();
    render();
    setTopMeta("共 " + hist.length + " 条活动记录");
    if (search) search.oninput = () => { query = search.value.trim().toLowerCase(); render(); };
    if (chipsEl) chipsEl.onclick = (e) => { const b = e.target.closest("[data-act-chip]"); if (!b) return; filter = b.dataset.actChip; paintChips(); render(); };
    const sortBtn = $(".toolbar-right .icon-btn"); if (sortBtn) sortBtn.onclick = () => { desc = !desc; render(); };
  }

  function updateRegionParts(view, prefs, info) {
    const v = view || { phase: "idle", currentVersion: info.version };
    const checked = v.checkedAtMs || prefs.last_checked_at_ms;
    let title = "检查 StackDeck 更新";
    let sub = checked ? `上次检查：${timeText(Math.floor(checked / 1000))}。新版本从本项目的 GitHub Releases 获取，安装前校验发布签名。` : "从本项目的 GitHub Releases 获取新版本，安装前校验发布签名。";
    let action = '<button class="btn btn-sm btn-signal" data-update-action="check" type="button">检查更新</button>';
    let bar = "";
    if (v.phase === "checking") { title = "正在检查更新"; sub = "正在向 GitHub Releases 查询最新版本…"; action = '<button class="btn btn-sm" type="button" disabled>检查中</button>'; }
    else if (v.phase === "upToDate") { title = `已是最新版本 · v${esc(info.version)}`; sub = `当前没有可用更新${checked ? " · 上次检查 " + timeText(Math.floor(checked / 1000)) : ""}。`; action = '<button class="btn btn-sm" data-update-action="check" type="button">重新检查</button>'; }
    else if (v.phase === "available") { title = `发现新版本 v${esc(v.version || "")}`; sub = `当前 v${esc(info.version)}，下载并安装后应用会重启。`; action = '<button class="btn btn-sm btn-signal" data-update-action="install" type="button">下载并安装</button>'; }
    else if (v.phase === "downloading") { title = `正在下载 v${esc(v.version || "")}`; sub = v.total ? `${(v.downloaded / 1048576).toFixed(1)} / ${(v.total / 1048576).toFixed(1)} MB · ${v.progress ?? 0}%` : ((v.downloaded || 0) > 0 ? `已下载 ${(v.downloaded / 1048576).toFixed(1)} MB…` : '<i class="sd-spinner" style="display:inline-block;vertical-align:-2px;margin-right:6px" aria-hidden="true"></i>正在连接下载源…'); action = ""; }
    else if (v.phase === "downloaded") { title = `v${esc(v.version || "")} 已下载并通过签名校验`; sub = "点击立即安装，程序会自动重启。"; action = '<button class="btn btn-sm btn-signal" data-update-action="install" type="button">立即安装</button>'; }
    else if (v.phase === "installing") { title = "正在安装，应用会重新启动"; sub = "更新包已通过签名校验，请稍候。"; action = ""; }
    else if (v.phase === "error") { title = "更新没有完成"; sub = esc(v.error || "请稍后重试。"); action = v.version ? '<button class="btn btn-sm btn-signal" data-update-action="install" type="button">重试安装</button>' : '<button class="btn btn-sm" data-update-action="check" type="button">重试</button>'; }
    if (v.phase === "installing") {
      bar = '<div role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="100" aria-label="正在安装更新" style="height:6px;border-radius:3px;background:var(--surface-3);overflow:hidden;margin-top:8px"><i style="display:block;height:100%;border-radius:3px;background:var(--signal-deep);width:100%"></i></div>';
    } else if (v.phase === "downloading") {
      const dl = Number(v.downloaded || 0);
      const pct = Math.max(0, Math.min(100, Number(v.progress ?? 0)));
      if (v.total && (dl > 0 || pct > 0)) {
        const barPct = Math.max(dl > 0 ? 1 : 0, pct);
        bar = '<div role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="' + barPct + '" aria-label="正在下载更新" style="height:6px;border-radius:3px;background:var(--surface-3);overflow:hidden;margin-top:8px"><i style="display:block;height:100%;border-radius:3px;background:var(--signal-deep);width:' + barPct + '%"></i></div>';
      } else if (dl > 0) {
        bar = '<div role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="' + pct + '" aria-label="正在下载更新" style="height:6px;border-radius:3px;background:var(--surface-3);overflow:hidden;margin-top:8px"><i style="display:block;height:100%;width:35%;border-radius:3px;background:var(--signal-deep);animation:up-indeterminate 1.1s ease-in-out infinite"></i></div>';
      }
    }
    return { title, sub, action, bar };
  }
  function updateRegion(view, prefs, info) {
    const parts = updateRegionParts(view, prefs, info);
    const toggle = (on, key, label, note) => `<div class="setting-row"><div class="setting-txt"><div class="setting-name">${label}</div><div class="setting-desc">${note}</div></div><div class="setting-ctl"><button class="switch" type="button" role="switch" aria-checked="${on}" aria-label="${label}" data-update-pref="${key}"></button></div></div>`;
    const opts = [[6,"每 6 小时"],[12,"每 12 小时"],[24,"每天一次"],[168,"每周一次"]];
    return `<div class="setting-row"><div class="setting-txt"><div class="setting-name" data-upd-title>${parts.title}</div><div class="setting-desc" role="status" data-upd-sub>${parts.sub}</div><div data-upd-bar>${parts.bar}</div></div><div class="setting-ctl" data-upd-action>${parts.action}</div></div>
      ${toggle(prefs.auto_check, "autoCheck", "自动检查更新", "在后台按下面的间隔查询新版本，只提示，不自动安装。")}
      <div class="setting-row"><div class="setting-txt"><div class="setting-name">检查间隔</div><div class="setting-desc">关闭自动检查时，只能手动检查。</div></div><div class="setting-ctl"><select class="select" aria-label="检查更新间隔" data-update-interval>${opts.map(([h, label]) => `<option value="${h}"${Number(prefs.interval_hours) === h ? " selected" : ""}>${label}</option>`).join("")}</select></div></div>
      ${toggle(prefs.auto_download, "autoDownload", "自动下载更新", "后台发现新版本时先下载并通过签名校验；安装仍由你确认。")}`;
  }

  async function pageSettings() {
    // 设计稿样例行同步清掉，放在第一个 await 之前，避免导航进来先闪一帧样例内容再换成真实设置。
    $$(".settings-card").forEach((card) => {
      if (["update", "about", "startup", "diagnostics"].includes(card.id)) return;
      $$(".setting-row", card).forEach((row) => {
        const keep = row.querySelector("#theme-select, #data-dir-input, #data-dir-save, #data-dir-reset, select[aria-label='关闭窗口时']");
        if (!keep) row.remove();
      });
    });
    const r = await invoke("app_info");
    if (r && r.ok) setTopMeta(`v${r.version} · 数据目录 ${r.data_dir}`);
    const info = (r && r.ok) ? r : { version: "FIELD_UNKNOWN", data_dir: "", repo_dir: "" };
    // 关于卡片是设计稿自带的静态版本号，SPA 进入设置页时不会经过启动时的更新逻辑，这里每次渲染都同步成真实版本。
    if (r && r.ok) $$("#about .version-chip").forEach(function (el) { el.textContent = "v" + r.version; });
    const nav = $(".side-nav");
    if (nav && !$("#update")) nav.insertAdjacentHTML("beforeend", '<a class="side-link" href="#update"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-refresh"></use></svg><span>更新</span></a><a class="side-link" href="#about"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-info"></use></svg><span>关于</span></a>');
    const col = $(".settings-col");
    let settingsQuery = "";
    function applySettingsSearch() {
      const q = settingsQuery.trim().toLowerCase();
      const colEl = $(".settings-col");
      if (!colEl) return;
      let shown = 0, total = 0;
      $$(".settings-card", colEl).forEach((card) => {
        const title = ((card.querySelector("h3") || {}).textContent || "").toLowerCase();
        const rows = $$(".setting-row", card);
        if (!rows.length) { card.style.display = q ? "none" : ""; return; }
        total += rows.length;
        const titleMatch = !!q && title.includes(q);
        let cardShown = 0;
        rows.forEach((row) => {
          const on = !q || titleMatch || (row.textContent || "").toLowerCase().includes(q);
          row.style.display = on ? "" : "none";
          if (on) cardShown++;
        });
        card.style.display = (q && !cardShown) ? "none" : "";
        shown += cardShown;
      });
      const count = $("#settings-search-count");
      if (count) count.textContent = q ? ("显示 " + shown + " / " + total + " 项") : "";
      const empty = $("#settings-empty");
      if (empty) {
        if (q && shown === 0) { empty.hidden = false; empty.innerHTML = emptyHtml("没有匹配的设置项", "换个关键词，或清空搜索。"); }
        else { empty.hidden = true; empty.innerHTML = ""; }
      }
    }
    const generalHtml = '<section class="settings-card" id="runtime-general"><h3>系统与更新源</h3>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">卸载后自动扫描残留</div><div class="setting-desc">关闭后，卸载结束只记录结果，不自动展开残留清单；仍可稍后手动扫描。</div></div><div class="setting-ctl"><button class="switch" type="button" role="switch" data-gen-bool="scan_residual_after_uninstall" aria-label="卸载后自动扫描残留"></button></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">卸载前创建系统还原点</div><div class="setting-desc">官方卸载程序会改注册表；开启时先调用 Windows 还原点，失败原因会写入历史。</div></div><div class="setting-ctl"><button class="switch" type="button" role="switch" data-gen-bool="restore_point_before_reg" aria-label="卸载前创建系统还原点"></button></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">GitHub 个人访问令牌</div><div class="setting-desc" id="gh-token-status">正在读取凭据状态…</div><div class="setting-desc gh-token-help"><p>不填时按匿名额度请求：每小时 60 次，用完会收到 HTTP 403。令牌用当前用户的 Windows 凭据加密保存，不进配置文件。</p><p>Classic 令牌（ghp_…）：至少勾选 public_repo；要核对私有仓库再勾 repo。 <button class="link-btn" type="button" data-project-link="github_pat_classic">生成 Classic 令牌</button></p><p>Fine-grained 令牌（github_pat_…）：Repository access 选 Public repositories，Repository permissions → Contents 设为 Read-only；要核对私有仓库时改选对应仓库。 <button class="link-btn" type="button" data-project-link="github_pat_fine">生成 Fine-grained 令牌</button></p></div></div><div class="setting-ctl"><input class="input code-field" id="gh-token-input" type="password" autocomplete="off" placeholder="ghp_… 或 github_pat_…" aria-label="GitHub 个人访问令牌" style="width:190px"><button class="btn btn-sm btn-signal" id="gh-token-save" type="button">保存</button><button class="btn btn-sm btn-quiet" id="gh-token-clear" type="button">清除</button></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">校验下载签名</div><div class="setting-desc">开启时，下载的更新资产会重新计算 Authenticode 并记录 SHA-256；关闭后跳过签名校验，按无签名策略处理。</div></div><div class="setting-ctl"><button class="switch" type="button" role="switch" data-gen-bool="verify_signature" aria-label="校验下载签名"></button></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">无签名安装包</div><div class="setting-desc">拦截：签名未通过就不能升级；确认：下载后每次升级都要再次确认；允许：按策略直接进入升级队列。</div></div><div class="setting-ctl"><select class="select" data-gen-select="unsigned_policy" aria-label="无签名安装包"><option value="block">拦截</option><option value="confirm">升级前确认</option><option value="allow">允许</option></select></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">下载代理</div><div class="setting-desc">更新源 API 与资产下载使用的代理，例如 http://127.0.0.1:7890 或 socks5://127.0.0.1:1080；留空直连或使用系统环境。</div></div><div class="setting-ctl"><input class="input code-field" type="text" data-gen-text="proxy_url" value="" aria-label="下载代理" placeholder="http://127.0.0.1:7890" style="width:230px"></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">GitHub 镜像</div><div class="setting-desc">只改写 github.com 资产下载地址，例如 https://ghproxy.net；API 核对仍走 GitHub。使用镜像时不会向第三方发送令牌。</div></div><div class="setting-ctl"><input class="input code-field" type="text" data-gen-text="mirror_url" value="" aria-label="GitHub 镜像" placeholder="https://mirror.example" style="width:230px"></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">界面语言</div><div class="setting-desc">简体中文或 English。切换后立即应用；英文界面会翻译页面正文、按钮、标签和前端提示，系统命令原始输出保持原文。</div></div><div class="setting-ctl"><select class="select" id="language-select" aria-label="界面语言"><option value="zh-CN">简体中文</option><option value="en-US">English</option></select></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">安装包仓库位置</div><div class="setting-desc" id="repo-loc-status">正在读取仓库位置…</div></div><div class="setting-ctl"><input class="input code-field" id="repo-dir-input" type="text" spellcheck="false" aria-label="仓库位置" style="width:210px"><button class="btn btn-sm" id="repo-dir-save" type="button">迁移</button><button class="btn btn-sm btn-quiet" id="repo-dir-reset" type="button">默认</button></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">每个程序保留几个版本</div><div class="setting-desc">下载更新后自动清理超出数量的旧安装包；正在安装的当前版本和更新源指向的待安装包会保留。</div></div><div class="setting-ctl"><select class="select" data-gen-number="repo_keep" aria-label="每个程序保留几个版本"><option value="1">只留当前版本</option><option value="2">最近 2 个</option><option value="3">最近 3 个</option><option value="5">最近 5 个</option></select></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">仓库上限</div><div class="setting-desc">下载更新后若仓库总大小超过上限，从最旧的安装包开始移出，直到不超限；至少保留最新一个文件。</div></div><div class="setting-ctl"><select class="select" data-gen-number="repo_max_mb" aria-label="仓库上限"><option value="512">512 MB</option><option value="1024">1 GB</option><option value="2048">2 GB</option><option value="4096">4 GB</option><option value="8192">8 GB</option></select></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">管理员权限</div><div class="setting-desc" id="admin-status">安装驱动、写入系统目录等操作需要管理员令牌。软件启动时会自动请求管理员权限，取消 UAC 时以当前权限继续运行。</div></div><div class="setting-ctl"><button class="btn btn-sm" id="admin-restart" type="button">以管理员身份重启</button></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">预发布版本</div><div class="setting-desc">仅稳定版时只采用正式发布；采用最新预发布时按仓库最新发布选取，包括预发布。</div></div><div class="setting-ctl"><select class="select" data-gen-select="prerelease_policy" aria-label="预发布版本"><option value="show">仅稳定版</option><option value="allow">采用最新预发布</option></select></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">允许 Winget 灰度/预发布版本</div><div class="setting-desc">Winget 给出的最新版高于更新日志里的稳定版时（通常是灰度或预发布），默认以稳定版为准、不提示也不允许升级；打开后按 Winget 给出的最新版提示并允许升级。也可以直接在「更新源 → Winget」面板里切换。</div></div><div class="setting-ctl"><button class="switch" type="button" role="switch" data-gen-bool="winget_allow_prerelease" aria-label="允许 Winget 灰度/预发布版本"></button></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">隔离区保留天数</div><div class="setting-desc">超过天数的残留隔离目录会在下次启动时删除，用于恢复的原始文件也随之清除。</div></div><div class="setting-ctl"><select class="select" data-gen-number="quarantine_days" aria-label="隔离区保留天数"><option value="1">1 天</option><option value="3">3 天</option><option value="7">7 天</option><option value="14">14 天</option><option value="30">30 天</option><option value="90">90 天</option></select></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">更新源核对间隔</div><div class="setting-desc">保存到本机设置，作为更新源周期核对的间隔；手动核对不受间隔限制。</div></div><div class="setting-ctl"><select class="select" data-gen-number="check_interval_hours" aria-label="更新源核对间隔"><option value="1">每 1 小时</option><option value="6">每 6 小时</option><option value="12">每 12 小时</option><option value="24">每 24 小时</option><option value="168">每 7 天</option></select></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">桌面更新提醒</div><div class="setting-desc">后台或手动核对发现新版本时，在桌面弹出提醒；同一批更新只提醒一次，出现新版本后会再次提醒。更新完成后会单独提醒「哪些软件更新成功、哪些失败」，不会再把检查结果重复弹一遍。</div></div><div class="setting-ctl"><button class="switch" type="button" role="switch" data-gen-bool="desktop_notify" aria-label="桌面更新提醒"></button></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">提醒出现位置</div><div class="setting-desc">选择提醒在桌面主屏幕上的停靠位置；设置后立即生效，可用下方「发送测试提醒」预览。</div></div><div class="setting-ctl"><select class="select" data-gen-select="notify_position" aria-label="提醒出现位置"><option value="top-right">右上角</option><option value="top-left">左上角</option><option value="bottom-right">右下角</option><option value="bottom-left">左下角</option><option value="top-center">顶部居中</option><option value="bottom-center">底部居中</option></select></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">提醒停留时间</div><div class="setting-desc">没有操作时提醒自动收起的时间；选择「不自动消失」时需手动关闭，鼠标悬停会暂停计时。</div></div><div class="setting-ctl"><select class="select" data-gen-number="notify_duration_secs" aria-label="提醒停留时间"><option value="0">不自动消失</option><option value="5">5 秒</option><option value="10">10 秒</option><option value="15">15 秒</option><option value="30">30 秒</option><option value="60">60 秒</option></select></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">预览提醒</div><div class="setting-desc">立即弹出一条提醒，用来确认当前位置、样式和停留时间是否符合预期。</div></div><div class="setting-ctl"><button class="btn btn-sm" type="button" id="notify-test">发送测试提醒</button></div></div>' +
      '</section>';
    if (col) {
      // 把真实控件分配到对应分组，避免所有内容挤在「系统与更新源」而其他卡片空白。
      const tpl = document.createElement("template");
      tpl.innerHTML = generalHtml;
      const rows = Array.from(tpl.content.querySelectorAll(".setting-row"));
      const groups = [
        ["general", "#language-select"],
        ["uninstall", "[data-gen-bool='scan_residual_after_uninstall'], [data-gen-bool='restore_point_before_reg'], [data-gen-number='quarantine_days']"],
        ["sources", "[data-gen-select='prerelease_policy'], [data-gen-bool='winget_allow_prerelease'], #gh-token-input, [data-gen-number='check_interval_hours']"],
        ["repo", "#repo-dir-input, [data-gen-number='repo_keep'], [data-gen-number='repo_max_mb']"],
        ["security", "[data-gen-bool='verify_signature'], [data-gen-select='unsigned_policy'], #admin-restart"],
        ["network", "[data-gen-text='proxy_url'], [data-gen-text='mirror_url']"],
        ["notify", "[data-gen-bool='desktop_notify'], [data-gen-select='notify_position'], [data-gen-number='notify_duration_secs'], #notify-test"],
      ];
      const placed = new Set();
      for (const [id, sel] of groups) {
        const card = $("#" + id, col);
        if (!card) continue;
        for (const row of rows) {
          if (placed.has(row) || !row.querySelector(sel)) continue;
          card.appendChild(row);
          placed.add(row);
        }
      }
      for (const row of rows) {
        if (placed.has(row)) continue;
        const fallback = $("#general", col);
        if (fallback) fallback.appendChild(row);
      }
      $$(".settings-card", col).forEach((card) => {
        if (["update", "about", "startup", "diagnostics"].includes(card.id)) return;
        if (!card.querySelector(".setting-row")) card.remove();
      });
    }
    try {
      const gs = await invoke("get_settings"); const gset = gs && gs.ok ? gs.settings : {}; const langSel = $("#language-select"); if (langSel) { langSel.value = gset.language === "en-US" ? "en-US" : "zh-CN"; langSel.onchange = async () => { const out = await invoke("set_general_setting", { key: "language", value: langSel.value }); if (!out.ok) { toast(out.error || "保存失败", true); return; } if (langSel.value === "en-US") { window.__sdLang = "en-US"; applyLanguage(); toast("Language set to English"); } else { toast("界面语言已切换为简体中文"); setTimeout(() => reloadFresh(), 250); } }; }
      const themeSel = $("#theme-select");
      if (themeSel) {
        const normTheme = (v) => ["system", "light", "dark"].includes(v) ? v : "system";
        let savedTheme = normTheme(gset.theme);
        themeSel.value = savedTheme;
        themeSel.dataset.sdThemeBound = "1";
        themeSel.onchange = async () => {
          const next = normTheme(themeSel.value);
          if (window.SDTheme) window.SDTheme.apply(next);
          try {
            const out = await invoke("set_general_setting", { key: "theme", value: next });
            if (out && out.ok) {
              savedTheme = next;
              toast(window.__sdLang === "en-US" ? "Theme updated" : "主题已切换");
            } else {
              if (window.SDTheme) window.SDTheme.apply(savedTheme);
              themeSel.value = savedTheme;
              toast((out && out.error) || (window.__sdLang === "en-US" ? "Could not save the theme" : "主题没有保存"), true);
            }
          } catch (e) {
            if (window.SDTheme) window.SDTheme.apply(savedTheme);
            themeSel.value = savedTheme;
            toast(String(e), true);
          }
        };
      }
      $$("[data-gen-bool]", col).forEach((sw) => { const k = sw.dataset.genBool; sw.setAttribute("aria-checked", String(!!gset[k])); sw.onclick = async () => { const next = sw.getAttribute("aria-checked") !== "true"; sw.disabled = true; try { const out = await invoke("set_general_setting", { key: k, value: next }); if (out.ok) { sw.setAttribute("aria-checked", String(next)); toast("设置已保存"); } else toast(out.error || "保存失败", true); } finally { sw.disabled = false; } }; });
      $$("[data-gen-select]", col).forEach((sel) => { const k = sel.dataset.genSelect; const allowed = [...sel.options].map((o) => o.value); const fallback = k === "unsigned_policy" ? "block" : k === "notify_position" ? "top-right" : "show"; sel.value = allowed.includes(gset[k]) ? gset[k] : fallback; sel.onchange = async () => { const out = await invoke("set_general_setting", { key: k, value: sel.value }); if (!out.ok) { toast(out.error || "保存失败", true); } else toast("设置已保存"); }; });
      $$("[data-gen-text]", col).forEach((inp) => { inp.value = gset[inp.dataset.genText] || ""; inp.onchange = async () => { const out = await invoke("set_general_setting", { key: inp.dataset.genText, value: inp.value.trim() }); if (!out.ok) { toast(out.error || "保存失败", true); } else { inp.value = (out.settings && out.settings[inp.dataset.genText]) || ""; toast("设置已保存"); } }; });
      $$("[data-gen-number]", col).forEach((sel) => { const k = sel.dataset.genNumber; const cur = gset[k] === undefined || gset[k] === null ? "" : String(gset[k]); if (![...sel.options].some((o) => o.value === cur)) { const o = document.createElement("option"); o.value = cur; o.textContent = cur + (k === "quarantine_days" ? " 天" : k === "notify_duration_secs" ? " 秒" : " 小时"); sel.appendChild(o); } sel.value = cur; sel.onchange = async () => { const out = await invoke("set_general_setting", { key: k, value: Number(sel.value) }); if (!out.ok) { toast(out.error || "保存失败", true); } else toast("设置已保存"); }; });
      const notifyTest = $("#notify-test", col); if (notifyTest) notifyTest.onclick = async () => { notifyTest.disabled = true; try { const out = await Promise.race([invoke("notify_updates_if_needed", { force: true }), new Promise((_, rej) => setTimeout(() => rej(new Error("提醒命令超时，请重试")), 8000))]); if (!out || !out.ok) toast((out && out.error) || "测试提醒失败", true); else toast(out.test ? "已发送测试提醒" : ("发现 " + out.count + " 个更新，已发送提醒")); } catch (e) { toast(String(e), true); } finally { notifyTest.disabled = false; } };
    const ghPaint = async () => { const st = $("#gh-token-status"); try { const o = await invoke("github_token_status"); st.textContent = o.ok ? (o.set ? "已保存令牌（DPAPI 当前用户加密）。核对更新源和下载资产时会自动使用；页面不会回显明文。" : "未保存令牌。公开仓库仍可匿名核对，受每小时额度限制。") : (o.error || "状态读取失败"); } catch (e) { st.textContent = String(e); } };
    try { const ri = await invoke("repo_dir_info"); if (ri && ri.ok) { const inp = $("#repo-dir-input"); inp.value = ri.current; $("#repo-loc-status").textContent = (ri.custom ? "自定义位置" : "默认位置（数据目录下的 repo）") + " · " + ri.current + (ri.env_fixed ? " · 由 STACKDECK_REPO 固定" : ""); inp.disabled = !!ri.env_fixed; $("#repo-dir-save").disabled = !!ri.env_fixed; $("#repo-dir-reset").disabled = !ri.custom; $("#repo-dir-save").onclick = async () => { const to = inp.value.trim(); if (!to) return toast("先填写仓库目录", true); if (!await sdConfirm("把安装包仓库完整复制到新目录，核对文件数后切换并删除旧目录？")) return; const b = $("#repo-dir-save"); b.disabled = true; b.textContent = "迁移中…"; try { const out = await invoke("move_repo_dir", { to }); toast(out.ok ? ("已迁移 " + out.moved_files + " 个文件") : (out.error || "迁移失败"), !out.ok); if (out.ok) setTimeout(() => reloadFresh(), 800); } finally { b.disabled = false; b.textContent = "迁移"; } }; $("#repo-dir-reset").onclick = async () => { if (!await sdConfirm("把仓库迁回默认位置？")) return; const b = $("#repo-dir-reset"); b.disabled = true; try { const out = await invoke("reset_repo_dir"); toast(out.ok ? ("已迁回默认位置，移动 " + out.moved_files + " 个文件") : (out.error || "重置失败"), !out.ok); if (out.ok) setTimeout(() => reloadFresh(), 800); } finally { b.disabled = false; } }; } } catch (e) { const s = $("#repo-loc-status"); if (s) s.textContent = String(e); }
    (async () => { try { const ea = await invoke("is_admin"); const b = $("#admin-restart"); if (ea) { b.disabled = true; b.textContent = "已是管理员"; $("#admin-status").textContent = "当前进程已具有管理员权限。"; } else { b.onclick = async () => { if (!await sdConfirm("Windows 会弹出 UAC 确认。同意后 StackDeck 将以管理员身份重新启动，当前未保存的输入会丢失。继续吗？")) return; b.disabled = true; try { const out = await invoke("restart_as_admin"); if (!out.ok) { toast(out.error || "提权失败", true); b.disabled = false; } } catch (e) { toast(String(e), true); b.disabled = false; } }; } } catch (_) {} })();
    if ($("#gh-token-save")) { $("#gh-token-save").onclick = async () => { const inp = $("#gh-token-input"); const t = inp.value.trim(); if (!t) return toast("先粘贴令牌", true); const b = $("#gh-token-save"); b.disabled = true; try { const out = await invoke("set_github_token", { token: t }); if (out.ok) { inp.value = ""; toast(out.message || "令牌已保存"); } else { inp.value = ""; toast(out.error || "保存失败", true); } } finally { b.disabled = false; await ghPaint(); } }; $("#gh-token-clear").onclick = async () => { if (!await sdConfirm("清除本机保存的 GitHub 令牌？之后核对更新源将匿名访问。")) return; const out = await invoke("clear_github_token"); if (!out.ok) toast(out.error || "清除失败", true); else toast("令牌已清除"); await ghPaint(); }; await ghPaint(); }
    } catch (e) { console.warn("general settings:", e); logDiag("warn", "general-settings", (e && (e.stack || e.message)) || e); }
    if (col && !$("#update")) col.insertAdjacentHTML("beforeend", `<section class="settings-card" id="update"><h3>更新</h3><div id="update-region"></div></section>
      <section class="settings-card" id="about"><h3>关于</h3>
        <div class="setting-row"><div class="setting-txt"><div class="setting-name">StackDeck · 栈台</div><div class="setting-desc">本机软件清单、无损迁移与可回滚的软件管家。</div></div><div class="setting-ctl"><span class="version-chip">v${esc(info.version)}</span></div></div>
        <div class="setting-row"><div class="setting-txt"><div class="setting-name">项目仓库</div><div class="setting-desc">QIUZAIYOU/StackDeck · 源代码和问题反馈都在 GitHub。</div></div><div class="setting-ctl"><button class="btn btn-sm" type="button" data-project-link="repo">打开仓库</button><button class="btn btn-sm btn-quiet" type="button" data-project-link="issues">问题反馈</button></div></div>
        <div class="setting-row"><div class="setting-txt"><div class="setting-name">发布说明</div><div class="setting-desc">Windows x64 · 正式版 · 每次发布都附带可校验的更新包。</div></div><div class="setting-ctl"><button class="btn btn-sm" type="button" data-project-link="releases">查看发布记录</button></div></div>
      </section>`);
    if (col && !$("#startup")) col.insertAdjacentHTML("beforeend", '<section class="settings-card" id="startup"><h3>启动与托盘</h3><div class="setting-row"><div class="setting-txt"><div class="setting-name">登录 Windows 后自动启动 StackDeck</div><div class="setting-desc">登记当前用户的登录计划任务，登录后以最高权限自动启动（带 --tray 参数）并驻留托盘；关闭后不会开机启动，也不影响手动打开。</div></div><div class="setting-ctl"><button class="switch" id="startup-switch" type="button" role="switch" aria-checked="false" aria-label="登录后自动启动"></button></div></div><div class="setting-row"><div class="setting-txt"><div class="setting-name">登录启动项状态</div><div class="setting-desc" id="startup-copy">正在读取当前用户的启动项…</div></div></div><div class="setting-row"><div class="setting-txt"><div class="setting-name">修复安装登记</div><div class="setting-desc">重建开始菜单快捷方式、卸载登记、应用搜索登记和登录启动项。如果卸载其他副本后系统搜不到 StackDeck 或开机自启失败，点这里修复。</div><div class="small muted" id="repair-install-copy" style="margin-top:4px"></div></div><div class="setting-ctl"><button class="btn btn-sm" id="repair-install" type="button">修复安装登记</button></div></div></section>');
    try { const st = await invoke("startup_enabled"); const sw = $("#startup-switch"); if (sw && st && st.ok) { sw.setAttribute("aria-checked", String(st.enabled)); $("#startup-copy").textContent = st.enabled ? ("已登记：" + st.value) : "当前用户没有 StackDeck 登录启动项。"; sw.onclick = async () => { const next = sw.getAttribute("aria-checked") !== "true"; sw.disabled = true; try { const out = await invoke("set_startup_enabled", { enabled: next }); if (out.ok) { sw.setAttribute("aria-checked", String(out.enabled)); $("#startup-copy").textContent = out.message || (out.enabled ? "已登记登录启动项" : "已移除登录启动项"); toast(out.message || (out.enabled ? "已开启登录启动" : "已关闭登录启动")); } else toast(out.error || "启动项更新失败", true); } finally { sw.disabled = false; } }; } } catch (e) { const c = $("#startup-copy"); if (c) c.textContent = String(e); }
    const repairBtn = $("#repair-install");
    if (repairBtn) repairBtn.onclick = async () => {
      const copyEl = $("#repair-install-copy");
      repairBtn.disabled = true; if (copyEl) copyEl.textContent = "正在修复安装登记…";
      try {
        const out = await invoke("repair_install_registration");
        if (out && out.ok) {
          toast(out.message || "安装登记已修复");
          if (copyEl) copyEl.textContent = out.message || "安装登记已修复";
          try { const st2 = await invoke("startup_enabled"); const sw2 = $("#startup-switch"); if (st2 && st2.ok && sw2) { sw2.setAttribute("aria-checked", String(st2.enabled)); const c = $("#startup-copy"); if (c) c.textContent = st2.enabled ? ("已登记：" + st2.value) : "当前用户没有 StackDeck 登录启动项。"; } } catch (_) {}
        } else {
          const msg = (out && (out.message || out.error)) || "修复失败";
          toast(msg, true); if (copyEl) copyEl.textContent = msg;
        }
      } catch (e) { const msg = String(e); toast(msg, true); if (copyEl) copyEl.textContent = msg; }
      finally { repairBtn.disabled = false; }
    };
    $$("[data-project-link]").forEach((b) => { b.onclick = async () => { const res = await invoke("open_project_link", { kind: b.dataset.projectLink }); if (!res || !res.ok) toast("没能打开浏览器", true); }; });

    // 更新配置与状态：全部走后端的真实命令，不再从页面样例回填。
    let saved;
    try { saved = await invoke("get_settings"); } catch (_) { saved = null; }
    let prefs = (saved && saved.ok && saved.settings && saved.settings.update) || { auto_check: true, auto_download: false, interval_hours: 24, last_checked_at_ms: 0 };
    let view;
    try { view = await invoke("get_update_state"); } catch (_) { view = null; }
    const region = $("#update-region");
    let updateLastSig = "";
    let updateLayoutSig = "";
    let updatePartsCache = null;
    let updatePollTimer = null;
    const stopUpdatePoll = () => { if (updatePollTimer) { clearTimeout(updatePollTimer); updatePollTimer = null; } };
    // 只在结构变化（偏好项/版本）时重建区域；状态轮询与下载进度只原地更新文字和进度条，避免整块重绘闪烁。
    const paint = (force) => {
      if (!region) return;
      const layout = JSON.stringify([prefs.auto_check, prefs.auto_download, prefs.interval_hours, info.version]);
      if (force || layout !== updateLayoutSig || !$("[data-upd-title]", region)) {
        region.innerHTML = updateRegion(view, prefs, info);
        updateLayoutSig = layout; updatePartsCache = updateRegionParts(view, prefs, info);
        bindUpdate(); applySettingsSearch();
      } else {
        const parts = updateRegionParts(view, prefs, info); const prev = updatePartsCache || {};
        let changed = false;
        if (parts.title !== prev.title) { const el = $("[data-upd-title]", region); if (el) el.textContent = parts.title; changed = true; }
        if (parts.sub !== prev.sub) { const el = $("[data-upd-sub]", region); if (el) el.innerHTML = parts.sub; changed = true; }
        if (parts.bar !== prev.bar) { const el = $("[data-upd-bar]", region); if (el) el.innerHTML = parts.bar; changed = true; }
        if (parts.action !== prev.action) { const el = $("[data-upd-action]", region); if (el) { el.innerHTML = parts.action; bindUpdate(); } changed = true; }
        updatePartsCache = parts;
        if (changed && settingsQuery) applySettingsSearch();
      }
      updateLastSig = JSON.stringify(view || {});
    };
    const refreshUpdateView = async () => {
      try {
        const v = await invoke("get_update_state");
        if (!v || !v.phase) return;
        const sig = JSON.stringify(v);
        if (sig !== updateLastSig) { view = v; paint(); }
      } catch (_) {}
    };
    const scheduleUpdatePoll = () => {
      stopUpdatePoll();
      const active = !!(view && (view.phase === "checking" || view.phase === "downloading" || view.phase === "installing"));
      updatePollTimer = setTimeout(async () => { await refreshUpdateView(); scheduleUpdatePoll(); }, active ? 200 : 1000);
    };
    const persist = async () => {
      try {
        const res = await invoke("set_update_preferences", { autoCheck: prefs.auto_check, autoDownload: prefs.auto_download, intervalHours: Number(prefs.interval_hours) });
        if (res && res.ok) { prefs = res.preferences; toast("更新设置已保存"); } else toast((res && res.error) || "更新设置没有保存", true);
      } catch (e) { toast(String(e), true); }
      paint();
    };
    const bindUpdate = () => {
      if (!region) return;
      $$("[data-update-action]", region).forEach((b) => { b.onclick = async () => {
        if (b.disabled) return; b.disabled = true;
        if (b.dataset.updateAction === "check") {
          view = { ...(view || {}), phase: "checking", error: null }; paint(); scheduleUpdatePoll();
          try { view = await invoke("check_for_update", { manual: true }); }
          catch (e) { if (!view || view.phase !== "error") view = { ...(view || {}), phase: "error", error: String(e) }; toast(String(e), true); }
          paint(); scheduleUpdatePoll();
        } else {
          const cached = view && view.phase === "downloaded";
          view = { ...(view || {}), phase: cached ? "installing" : "downloading", downloaded: 0, total: null, progress: cached ? 100 : null }; paint(); scheduleUpdatePoll();
          try { view = await invoke("install_update"); }
          catch (e) { if (!view || view.phase !== "error") view = { ...(view || {}), phase: "error", error: String(e) }; toast(String(e), true); }
          paint(); scheduleUpdatePoll();
        }
      }; });
      $$("[data-update-pref]", region).forEach((b) => { b.onclick = () => {
        const key = b.dataset.updatePref;
        if (key === "autoCheck") prefs.auto_check = !prefs.auto_check;
        if (key === "autoDownload") prefs.auto_download = !prefs.auto_download;
        persist();
      }; });
      const sel = $("[data-update-interval]", region);
      if (sel) sel.onchange = () => { prefs.interval_hours = Number(sel.value); persist(); };
    };
    if (listen) {
      const seqAtRender = navSeq;
      Promise.resolve(listen("update-state", (e) => { if (page === "settings" && navSeq === seqAtRender) { const sig = JSON.stringify(e.payload || {}); if (sig !== updateLastSig) { view = e.payload; paint(); } scheduleUpdatePoll(); } })).then((un) => {
        if (typeof un !== "function") return;
        if (page === "settings" && navSeq === seqAtRender) updateStateUnlisten = un; else { try { un(); } catch (_) {} }
      }).catch(() => {});
      onPageLeave(() => { if (updateStateUnlisten) { try { updateStateUnlisten(); } catch (_) {} updateStateUnlisten = null; } });
    }
    paint();
    // 更新状态不走缓存；即使 event.listen 被 ACL 拒绝，也靠这个轻量轮询实时刷新下载进度。
    scheduleUpdatePoll();
    onPageLeave(stopUpdatePoll);

    // 数据目录：显示当前位置，改位置时自动迁移
    try {
      const infoDir = await invoke("data_dir_info");
      const input = $("#data-dir-input");
      if (input && infoDir && infoDir.ok) input.value = infoDir.current;
      const saveBtn = $("#data-dir-save");
      if (saveBtn) saveBtn.onclick = async () => {
        const to = (input && input.value || "").trim();
        if (!to) return toast("先填一个目录", true);
        saveBtn.disabled = true; toast("正在迁移数据…");
        try {
          const mv = await invoke("move_data_dir", { to });
          if (mv && mv.ok) { toast(`已迁移 ${mv.moved_files} 个文件到 ${mv.to}`); setTimeout(() => reloadFresh(), 800); }
          else toast((mv && mv.error) || "迁移失败", true);
        } finally { saveBtn.disabled = false; }
      };
      const resetBtn = $("#data-dir-reset");
      if (resetBtn) resetBtn.onclick = async () => {
        const mv = await invoke("reset_data_dir");
        if (mv && mv.ok) { toast("已恢复默认位置"); setTimeout(() => reloadFresh(), 800); }
        else toast((mv && mv.error) || "恢复失败", true);
      };
    } catch (e) { console.warn("data dir:", e); logDiag("warn", "data-dir", (e && (e.stack || e.message)) || e); }

    try {
      const closeSel = $('select[aria-label="关闭窗口时"]');
      if (closeSel) {
        const cb = await invoke("close_behavior");
        if (cb && cb.ok) closeSel.value = cb.to_tray ? "退回托盘" : "直接退出";
        closeSel.onchange = async () => {
          const toTray = closeSel.value === "退回托盘";
          await invoke("set_close_behavior", { toTray });
          toast(toTray ? "关闭窗口会退回托盘" : "关闭窗口会直接退出");
        };
      }
    } catch (e) { console.warn("close behavior:", e); logDiag("warn", "close-behavior", (e && (e.stack || e.message)) || e); }

    try {
      const di = await invoke("diagnostics_info");
      const logPath = $("#diag-log-path");
      if (logPath && di && di.ok) logPath.textContent = di.file || di.dir || "FIELD_UNKNOWN";
      const openDiag = $("#diag-open-dir");
      if (openDiag) openDiag.onclick = async () => {
        const out = await invoke("open_diagnostics_dir");
        toast(out && out.ok ? "已打开日志目录" : ((out && out.error) || "没能打开日志目录"), !(out && out.ok));
      };
      const clearDiag = $("#diag-clear");
      if (clearDiag) clearDiag.onclick = async () => {
        if (!await sdConfirm("清空诊断日志？之前的错误记录会被删除。")) return;
        const out = await invoke("clear_diagnostics");
        toast(out && out.ok ? "诊断日志已清空" : ((out && out.error) || "清空失败"), !(out && out.ok));
      };
    } catch (e) { console.warn("diagnostics:", e); logDiag("warn", "diagnostics", (e && (e.stack || e.message)) || e); }

    if (nav) {
      $$(".side-link", nav).forEach((link) => {
        const target = (link.getAttribute("href") || "").replace(/^#/, "");
        if (target && !document.getElementById(target)) link.remove();
      });
      // 侧栏高亮跟随右侧内容滚动：取滚到阅读线以上的最后一张卡片作为当前分组
      const scrollRoot = $(".page-inner") || col;
      const links = $$(".side-link", nav);
      const cards = $$(".settings-card", scrollRoot).filter((c) => c.id);
      const hasLink = (id) => links.some((l) => (l.getAttribute("href") || "") === "#" + id);
      const setActive = (id) => { links.forEach((l) => l.classList.toggle("is-active", (l.getAttribute("href") || "") === "#" + id)); };
      let spyTicking = false;
      const updateScrollSpy = () => {
        spyTicking = false;
        if (!cards.length || !links.length) return;
        const probe = scrollRoot.getBoundingClientRect().top + Math.min(140, Math.max(70, scrollRoot.clientHeight * 0.26));
        let current = "";
        for (const card of cards) { const rc = card.getBoundingClientRect(); if (rc.height > 0 && rc.top <= probe) current = card.id; }
        if (scrollRoot.scrollTop + scrollRoot.clientHeight >= scrollRoot.scrollHeight - 4) {
          const last = [...cards].reverse().find((c) => c.height > 0 && hasLink(c.id)); if (last) current = last.id;
        }
        if (current && !hasLink(current)) {
          const idx = cards.findIndex((c) => c.id === current);
          for (let i = idx; i >= 0; i--) { if (hasLink(cards[i].id)) { current = cards[i].id; break; } }
        }
        if (!current) { const first = cards.find((c) => hasLink(c.id)); current = first ? first.id : ""; }
        if (current) setActive(current);
      };
      scrollRoot.addEventListener("scroll", () => { if (!spyTicking) { spyTicking = true; requestAnimationFrame(updateScrollSpy); } }, { passive: true });
      links.forEach((link) => link.addEventListener("click", () => { const id = (link.getAttribute("href") || "").replace(/^#/, ""); if (id) { setActive(id); setTimeout(updateScrollSpy, 100); } }));
      updateScrollSpy();
    }
    const settingsSearch = $("#settings-search");
    if (settingsSearch) {
      settingsSearch.value = "";
      settingsSearch.oninput = () => { settingsQuery = settingsSearch.value; applySettingsSearch(); };
    }
    applySettingsSearch();
  }

  async function pageInstallers() {
    const r = await invoke("index_repo");
    if (!r.ok) return;
    const list = $(".soft-list");
    if (list) {
      list.innerHTML = (r.items || []).slice(0, 40).map((it) => `<article class="soft">
        <span class="soft-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-file"></use></svg></span>
        <div class="soft-main">
          <div class="soft-title"><span class="soft-name">${esc(it.program)}</span><span class="tag tag-ok">本地仓库</span></div>
          <div class="soft-sub"><span class="mono">${esc(it.file)}</span><span class="dot"></span><span>${human(it.size)}</span></div>
        </div>
        <div class="soft-side"><span class="version-chip">${esc(it.version || "—")}</span></div>
        <svg class="soft-caret icon" aria-hidden="true"><use href="icons.svg#ic-chevron-right"></use></svg>
      </article>`).join("") || '<p class="small muted" style="padding:16px">仓库还是空的。</p>';
    }
  }

  async function pageMigrate(state) {
    setTopMeta(`已枚举 ${(state.programs || []).length} 个程序`);
    const rows = $$(".detect-row");
    rows.forEach((row) => {
      const name = ($(".detect-name", row) || {}).textContent || "";
      const btn = $(".btn", row);
      if (!btn) return;
      btn.onclick = async () => {
        const target = "D:\\StackDeckMoved\\" + name.split(" ")[0];
        const r = await invoke("assess_migration", { program: name.split(" ")[0], target });
        toast(r.ok ? `评估：${JSON.stringify(r.assessment.feasibility)}` : (r.error || "评估失败"), !r.ok);
      };
    });
  }

  function ready() {
    document.documentElement.removeAttribute("data-booting");
    const pageInner = $(".page-inner"); if (pageInner) pageInner.removeAttribute("aria-busy");
    $$(".sd-data-loading").forEach((box) => box.remove());
    saveNavCounts();
  }
  function bootError(error) {
    logDiag("error", "boot", (error && (error.stack || error.message)) || String(error));
    showDataLoading();
    const box = $(".sd-data-loading");
    const message = esc((error && error.message) || error || "请稍后重试。");
    if (box) {
      box.classList.add("is-error");
      box.removeAttribute("role"); box.removeAttribute("aria-live"); box.removeAttribute("aria-label");
      box.innerHTML = `<div class="sd-load-error"><strong>这一页没有读出来</strong><p>${message}</p><button type="button">重试</button></div>`;
      const retry = $("button", box); if (retry) retry.onclick = () => reloadFresh();
    }
    document.documentElement.setAttribute("data-booting", "1");
  }
  function pageHeader(eyebrow, title, lede) {
    return `<header class="page-heading"><div><p class="eyebrow">${esc(eyebrow)}</p><h1>${esc(title)}</h1><p class="page-lede">${esc(lede)}</p></div></header>`;
  }
  function statCard(label, value, foot, signal) {
    return `<div class="stat${signal ? " is-signal" : ""}"><div class="stat-label">${esc(label)}</div><div class="stat-value">${esc(value)}</div><div class="stat-foot">${esc(foot)}</div></div>`;
  }
  function resultError(r, fallback) { if (!r || !r.ok) throw new Error((r && r.error) || fallback || "读取失败"); return r; }


  function designLoadingShell(label, rows) {
    const root = $(".page-inner");
    if (isPageWarm(page)) { root.innerHTML = PAGE_TEMPLATE; return; }
    root.innerHTML = PAGE_TEMPLATE;
    $$(".soft, .detect-row, .log-line, .tree-row", root).forEach((el) => el.remove());
    $$(".stat-value", root).forEach((e) => { e.textContent = "—"; });
    const lib = $(".library", root);
    if (lib) { lib.style.display = "block"; lib.innerHTML = '<div class="panel"><div class="panel-body" style="max-height:none">' + skeletonListHtml(label, rows || 6) + '</div></div>'; }
    else {
      const target = $(".wizard .panel .panel-body", root) || $(".wizard", root) || $(".panel-body", root);
      if (target) target.innerHTML = skeletonListHtml(label, rows || 6);
    }
    const tb = $(".toolbar", root); if (tb) tb.style.display = "none";
    ready();
  }
  function setStats(root, values, feet) {
    const vals = $$(".stats .stat-value", root); values.forEach((v, i) => { if (vals[i] != null && v != null) vals[i].innerHTML = v; });
    const fs = $$(".stats .stat-foot", root); (feet || []).forEach((v, i) => { if (fs[i] && v != null) fs[i].textContent = v; });
  }
  function provTag(p) {
    const prov = p.provenance || "";
    return prov === "github" ? '<span class="tag tag-github"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-github"></use></svg>GitHub</span>' : prov === "msi" ? '<span class="tag tag-msi">MSI</span>' : prov === "store" ? '<span class="tag tag-store">商店</span>' : prov === "winget" ? '<span class="tag tag-winget">winget</span>' : p.traced ? '' : '<span class="tag tag-untraced">未追踪</span>';
  }

  async function renderAllPage() {
    const root = $(".page-inner");
    designLoadingShell("正在读取本机程序…", 8);
    const results = await Promise.all([invoke("list_programs"), invoke("list_github_sources").catch(() => ({ ok: true, items: [] })), invoke("index_repo").catch(() => ({ ok: true, items: [] })), invoke("list_web_sources").catch(() => ({ ok: true, items: [] })), invoke("list_winget_sources").catch(() => ({ ok: true, items: [] })), invoke("list_chocolatey_sources").catch(() => ({ ok: true, items: [] })), invoke("list_scoop_sources").catch(() => ({ ok: true, items: [] }))]);
    const pr = resultError(results[0], "程序清单读取失败");
    const progs = pr.items || []; const sources = (results[1] && results[1].items) || []; const repo = (results[2] && results[2].items) || []; const webs = (results[3] && results[3].items) || []; const wgs = (results[4] && results[4].items) || []; const chs = (results[5] && results[5].items) || []; const scs = (results[6] && results[6].items) || [];
    root.innerHTML = PAGE_TEMPLATE;
    const readySources = sources.filter((s) => hasNewer(s));
    const webReady = webs.filter(isPendingWebSource).map((w) => ({ program: w.program || w.name || "网页更新源", latest_version: w.latest_version, __web: true }));
    const wingetReady = wgs.filter((w) => w && w.status === "ok" && w.update_available && w.latest_version).map((w) => ({ program: w.program || w.package_id || "Winget 软件", latest_version: w.latest_version, local_version: w.local_version || "", __winget: true }));
    // 同一软件多源去重：保留最高版本，版本相同按 GitHub > Winget > 网页
    const chocoReady = chs.filter((w) => w && w.status === "ok" && w.update_available && w.latest_version).map((w) => ({ program: w.program || w.package_id || "Chocolatey 软件", latest_version: w.latest_version, local_version: w.local_version || "", __choco: true }));
    const scoopReady = scs.filter((w) => w && w.status === "ok" && w.update_available && w.latest_version).map((w) => ({ program: w.program || w.package_id || "Scoop 软件", latest_version: w.latest_version, local_version: w.local_version || "", __scoop: true }));
    const rawReadyAll = readySources.concat(wingetReady, chocoReady, scoopReady, webReady);
    const readyAll = []; const readyAllMap = new Map();
    for (const s of rawReadyAll) { const key = pendingProgramKey(s.program || ""); if (!key) { readyAll.push(s); continue; } const idx = readyAllMap.get(key); if (idx == null) { readyAllMap.set(key, readyAll.length); readyAll.push(s); } else if (compareVersionText(s.latest_version, readyAll[idx].latest_version) > 0) { readyAll[idx] = s; } }
    const upd = new Map(readyAll.map((s) => [String(s.program).toLowerCase(), s.latest_version]));
    const untraced = progs.filter((p) => !p.traced).length;
    const repoBytes = repo.reduce((a, it) => a + Number(it.size || 0), 0);
    const readyGh = readyAll.filter((s) => !s.__web && !s.__winget && !s.__choco && !s.__scoop).length, readyWg = readyAll.filter((s) => s.__winget).length, readyCh = readyAll.filter((s) => s.__choco).length, readySc = readyAll.filter((s) => s.__scoop).length, readyWeb = readyAll.filter((s) => s.__web).length;
    const readyFootParts = []; if (readyGh) readyFootParts.push("GitHub 源 " + readyGh + " 个"); if (readyWg) readyFootParts.push("Winget 源 " + readyWg + " 个"); if (readyCh) readyFootParts.push("Chocolatey 源 " + readyCh + " 个"); if (readySc) readyFootParts.push("Scoop 源 " + readySc + " 个"); if (readyWeb) readyFootParts.push("网页源 " + readyWeb + " 个");
    setStats(root, [String(progs.length), String(readyAll.length), String(untraced), repo.length + "<small>个</small>"], ["来自本机注册表与安装登记", readyFootParts.length ? readyFootParts.join(" · ") : "GitHub / Winget / Chocolatey / Scoop / 网页源均无待更新", "未做安装追踪", "占 " + human(repoBytes) + "，断网也能重装"]);
    setTopMeta("共 " + progs.length + " 个程序 · 刚刚读取");
    const nav = $(".n-all .nav-count"); if (nav) nav.textContent = progs.length;
    const acts = $$(".page-heading .heading-actions .btn", root);
    if (acts[0]) acts[0].onclick = async () => { acts[0].disabled = true; toast("正在核对更新源…"); try { const [res, wout] = await Promise.all([invoke("check_sources", { token: null }).catch((e) => ({ ok: false, error: String(e) })), invoke("check_web_sources").catch((e) => ({ ok: false, error: String(e) }))]); const g = res && res.ok ? res.checked : 0, w = wout && wout.ok ? wout.checked : 0; const bothOk = !!(res && res.ok) && !!(wout && wout.ok); toast(bothOk ? ("核对完成：GitHub " + g + " 个，网页源 " + w + " 个") : ((res && res.error) || (wout && wout.error) || "核对失败"), !bothOk); if (g + w > 0) setTimeout(() => reloadFresh(), 800); } catch (e) { toast("核对失败：" + String(e), true); } finally { acts[0].disabled = false; } };
    if (acts[1]) { acts[1].innerHTML = '<svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-plus"></use></svg><span>添加更新源</span>'; acts[1].classList.remove("btn-primary"); acts[1].onclick = () => { goPage("sources.html"); }; }
    let filter = "app", query = "", asc = true;
    const parseDate = (s) => { s = String(s || "").trim(); if (/^\d{8}$/.test(s)) return s.slice(0, 4) + "-" + s.slice(4, 6) + "-" + s.slice(6, 8); if (/^\d{4}[-/]\d{1,2}[-/]\d{1,2}/.test(s)) return s.replace(/\//g, "-").slice(0, 10); return ""; };
    const isRecent = (p) => { const d = parseDate(p.install_date); if (!d) return false; const t = Date.parse(d + "T00:00:00"); return Number.isFinite(t) && (Date.now() - t) >= 0 && (Date.now() - t) <= 30 * 86400000; };
    const isSystemName = (p) => { const t = String(p.name || "") + " " + String(p.publisher || ""); return /update for|security update|hotfix|\bKB\d+|visual c\+\+.*redistributable|\.net.*(runtime|hosting|sdk)|windows sdk|windows driver|microsoft edge|directx/i.test(t); };
    const categoryOf = (p) => { if (p.provenance === "store") return "store"; const sys = isSystemName(p); if (p.system_component) return sys ? "system" : "hidden"; if (sys) return "system"; return "app"; };
    const cats = [["app", "应用程序"], ["system", "系统组件"], ["hidden", "隐藏组件"], ["store", "商店应用"], ["recent", "最近安装"]];
    const inCategory = (p, cat) => cat === "recent" ? isRecent(p) : categoryOf(p) === cat;
    const chipsEl = $(".toolbar .chips", root);
    const paintChips = () => { if (!chipsEl) return; chipsEl.innerHTML = cats.map(([k, l]) => '<button class="chip' + (filter === k ? " is-on" : "") + '" data-all-chip="' + k + '" type="button">' + l + '<span class="count">' + progs.filter((p) => inCategory(p, k)).length + '</span></button>').join(""); };
    const list = $(".library .soft-list", root); const detail = $(".library .detail", root); const ltb = $(".library .list-toolbar", root);
    let activeId = null;
    const showDetail = (p) => {
      if (!detail) return;
      if (!p) { detail.innerHTML = emptyHtml("没有匹配的程序", "换个筛选条件或清空搜索。"); return; }
      activeId = p.id; const u = upd.get(String(p.name).toLowerCase());
      detail.innerHTML = '<div class="detail-head"><div class="detail-id"><span class="detail-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-window"></use></svg></span><div><h2 class="detail-name">' + esc(p.name) + '</h2><p class="detail-pub">' + esc([p.publisher, p.version].filter(Boolean).join(" · ") || "未登记发布者") + '</p><div class="detail-tags">' + provTag(p) + '<span class="tag ' + (p.traced ? "tag-ok" : "tag-warn") + '">' + (p.traced ? "已做安装追踪" : "未追踪") + '</span><span class="tag tag-muted">' + (p.is_64 ? "x64" : "x86") + '</span></div></div></div><div class="detail-actions">' + (u ? '<button class="btn btn-signal" data-all-update type="button"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-download"></use></svg><span>更新到 ' + esc(u) + '</span></button>' : '') + '<button class="btn btn-danger" data-all-uninstall type="button"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-trash"></use></svg><span>卸载</span></button></div></div><div class="detail-body"><div class="block-title">程序信息</div><dl class="kv"><dt>当前版本</dt><dd><span class="mono">' + esc(p.version || "未登记") + '</span></dd><dt>安装日期</dt><dd>' + esc(p.install_date || "未登记") + '</dd><dt>发布者</dt><dd>' + esc(p.publisher || "未登记") + '</dd><dt>安装目录</dt><dd><span class="mono" style="overflow-wrap:anywhere">' + esc(p.install_location || "未登记") + '</span></dd><dt>卸载命令</dt><dd><span class="mono" style="overflow-wrap:anywhere">' + esc(p.uninstall_string || "未登记") + '</span></dd><dt>注册表项</dt><dd><span class="mono" style="overflow-wrap:anywhere">' + esc((p.registry_key || "未登记").replace(/^.*::/, "")) + '</span></dd></dl></div>';
      const ub = $("[data-all-update]", detail); if (ub) ub.onclick = () => { goPage("updates.html"); };
      const db = $("[data-all-uninstall]", detail); if (db) db.onclick = () => { try { sessionStorage.setItem("sd_uninstall_target", JSON.stringify({ id: p.id, name: p.name })); } catch (_) {} goPage("uninstall.html#" + encodeURIComponent(p.id)); };
    };
    const render = () => {
      const visible = progs.filter((p) => { if (!inCategory(p, filter)) return false; if (query && !(String(p.name || "") + " " + String(p.publisher || "") + " " + String(p.install_location || "")).toLowerCase().includes(query)) return false; return true; }).sort((a, b) => { const c = String(a.name || "").localeCompare(String(b.name || ""), "zh-CN", { numeric: true }); return asc ? c : -c; });
      if (list) { list.innerHTML = visible.slice(0, 120).map((p) => rowSoft(p, p.id === activeId, upd.get(String(p.name).toLowerCase()))).join("") || emptyHtml("没有匹配的程序", "换个筛选条件或清空搜索。"); }
      if (ltb) ltb.innerHTML = '<span>共 <strong>' + progs.length + '</strong> 个程序，显示 <strong>' + visible.length + '</strong> 个</span><span class="inline"><span class="muted">排序</span><span class="muted-strong">名称 ' + (asc ? "A→Z" : "Z→A") + '</span></span>';
      if (!activeId || !visible.some((p) => p.id === activeId)) activeId = visible[0] ? visible[0].id : null;
      if (list) $$(".soft", list).forEach((el) => el.classList.toggle("is-active", el.dataset.id === activeId));
      showDetail(visible.find((p) => p.id === activeId) || visible[0] || null);
    };
    const tbl = $(".toolbar", root); if (tbl) { tbl.style.display = ""; }
    const search = $(".toolbar .search input", root); if (search) { search.value = query; search.oninput = () => { query = search.value.trim().toLowerCase(); render(); }; }
    paintChips(); if (chipsEl) chipsEl.onclick = (e) => { const b = e.target.closest("[data-all-chip]"); if (!b) return; filter = b.dataset.allChip; paintChips(); render(); };
    if (list) list.onclick = (e) => { const row = e.target.closest(".soft"); if (!row) return; activeId = row.dataset.id; render(); };
    const tbtns = $$(".toolbar .toolbar-right .icon-btn", root);
    if (tbtns[0]) tbtns[0].onclick = () => { asc = !asc; render(); };
    if (tbtns[1]) tbtns[1].onclick = () => reloadFresh();
    render();
  }

  function renderReleaseNotes(text) {
    const t = String(text || "").trim();
    if (!t) return '<p class="small muted" style="margin:4px 0">尚未获取发布说明。点标题栏「重新核对」后显示 GitHub Release 更新内容。</p>';
    const lines = t.split(/\r?\n/).map((x) => x.trim()).filter(Boolean).slice(0, 80);
    let html = "", inList = false;
    for (const line of lines) {
      if (/^[-*+]\s+/.test(line)) {
        if (!inList) { html += "<ul>"; inList = true; }
        html += "<li>" + esc(line.replace(/^[-*+]\s+/, "").replace(/\*\*(.+?)\*\*/g, "$1").replace(/`(.+?)`/g, "$1")) + "</li>";
      } else {
        if (inList) { html += "</ul>"; inList = false; }
        const clean = line.replace(/^#+\s*/, "").replace(/\*\*(.+?)\*\*/g, "$1").replace(/`(.+?)`/g, "$1");
        html += '<p style="margin:4px 0">' + esc(clean) + "</p>";
      }
    }
    if (inList) html += "</ul>";
    return html;
  }
  // 点击版本号检查到新版本时直接弹出下载安装提示，不再跳转设置页。
  async function openUpdateDialog(initialView, currentVersion) {
    let view = initialView || {};
    let busy = false;
    let timer = null;
    const stop = () => { if (timer) { clearTimeout(timer); timer = null; } };
    const ref = sdShowModal({
      id: "sd-update-modal",
      title: "StackDeck 更新",
      width: "min(620px,100%)",
      html: '<div id="sd-upd-summary"></div><div id="sd-upd-notes" style="margin-top:10px"></div><div id="sd-upd-status" class="small muted" role="status" style="margin-top:10px;line-height:1.6"></div><div id="sd-upd-bar" style="display:none;height:6px;border-radius:3px;background:var(--surface-3);overflow:hidden;margin-top:8px"><i style="display:block;height:100%;width:0%;border-radius:3px;background:var(--signal-deep)"></i></div>',
      actions: '<button class="btn btn-sm" type="button" id="sd-upd-later">稍后</button><button class="btn btn-sm btn-signal" type="button" id="sd-upd-install">下载并安装</button>',
      onClose: () => { busy = false; stop(); }
    });
    const summary = $("#sd-upd-summary", ref.mask); const notes = $("#sd-upd-notes", ref.mask); const status = $("#sd-upd-status", ref.mask); const bar = $("#sd-upd-bar", ref.mask); const fill = bar ? bar.querySelector("i") : null; const later = $("#sd-upd-later", ref.mask); const install = $("#sd-upd-install", ref.mask);
    if (notes && view.notes) notes.innerHTML = '<div class="card" style="padding:10px 12px;max-height:200px;overflow:auto"><div class="small muted" style="margin-bottom:6px">更新说明</div>' + renderReleaseNotes(view.notes) + '</div>';
    let lastViewSig = "";
    const paint = () => {
      lastViewSig = JSON.stringify(view || {});
      const phase = view.phase || "available";
      const ver = view.version ? String(view.version) : "";
      let head = "发现新版本";
      if (phase === "downloaded") head = "新版本已就绪";
      else if (phase === "downloading") head = "正在下载更新";
      else if (phase === "installing") head = "正在安装更新";
      else if (phase === "error") head = "更新没有完成";
      const setText = (el, t) => { if (el && el.textContent !== t) el.textContent = t; };
      const sumHtml = '<div style="font-size:15px;font-weight:600">' + head + (ver ? " v" + esc(ver) : "") + '</div><div class="small muted" style="margin-top:4px">当前版本 v' + esc(currentVersion || view.currentVersion || "—") + (ver ? ' → v' + esc(ver) : '') + '</div>';
      if (summary && summary.innerHTML !== sumHtml) summary.innerHTML = sumHtml;
      let statusText = "下载并安装后会自动重启 StackDeck，安装过程不需要再手动确认。";
      if (phase === "downloading") statusText = view.total ? ("正在下载更新包：" + (Number(view.downloaded || 0) / 1048576).toFixed(1) + " / " + (Number(view.total) / 1048576).toFixed(1) + " MB · " + (view.progress ?? 0) + "%") : (Number(view.downloaded || 0) > 0 ? ("已下载 " + (Number(view.downloaded) / 1048576).toFixed(1) + " MB…") : "正在连接下载源…");
      else if (phase === "installing") statusText = "更新包已下载并通过签名校验，正在启动安装程序；StackDeck 会自动重启。";
      else if (phase === "downloaded") statusText = "更新包已下载并通过签名校验，点击立即安装即可重启更新。";
      else if (phase === "error") statusText = "更新没有完成：" + (view.error || "请稍后重试。");
      setText(status, statusText);
      const active = phase === "downloading" || phase === "installing";
      if (bar) { const disp = phase === "downloading" ? "" : "none"; if (bar.style.display !== disp) bar.style.display = disp; if (fill) { const pct = Math.max(0, Math.min(100, Number(view.progress ?? 0))); const w = (view.total && Number(view.total) > 0 ? Math.max(1, pct) : 35) + "%"; if (fill.style.width !== w) fill.style.width = w; } }
      if (install) { install.disabled = active; setText(install, phase === "downloading" ? "正在下载…" : phase === "installing" ? "正在安装…" : phase === "downloaded" ? "立即安装" : phase === "error" ? "重试下载" : "下载并安装"); }
      setText(later, active ? "后台继续" : "稍后");
    };
    const poll = async () => {
      if (!busy) return;
      try { const v = await invoke("get_update_state"); if (v && v.phase) { const sig = JSON.stringify(v); if (sig !== lastViewSig) { view = v; lastViewSig = sig; paint(); } } } catch (_) {}
      if (busy) timer = setTimeout(poll, 350);
    };
    const runInstall = async () => {
      if (busy) return;
      busy = true;
      const cached = view.phase === "downloaded";
      view = Object.assign({}, view, { phase: cached ? "installing" : "downloading", downloaded: 0, total: null, progress: cached ? 100 : null, error: null });
      paint(); timer = setTimeout(poll, 300);
      try { const v = await invoke("install_update"); if (v && v.phase) view = v; }
      catch (e) {
        let v = null; try { v = await invoke("get_update_state"); } catch (_) {}
        if (v && v.phase === "error") view = v; else view = Object.assign({}, view, { phase: "error", error: String(e || "更新没有完成") });
      }
      busy = false; stop(); paint();
    };
    if (install) install.onclick = runInstall;
    if (later) later.onclick = () => ref.close();
    paint();
  }

  async function renderUpdates() {
    const root = $(".page-inner");
    // 先保留设计稿的标题、工具栏与卡片布局，仅把列表区换成行内骨架。
    root.innerHTML = PAGE_TEMPLATE;
    if (!isPageWarm("updates")) {
      const skLib = $(".library", root);
      if (skLib) { skLib.style.display = "block"; skLib.innerHTML = '<div class="panel"><div class="panel-body" style="max-height:none">' + skeletonListHtml("正在读取待更新程序…", 6) + '</div></div>'; }
      const skCallout = $(".callout", root); if (skCallout) skCallout.style.display = "none";
      const skToolbar = $(".toolbar", root); if (skToolbar) skToolbar.style.display = "none";
      ready();
    }
    const [r, wres, wgres, chocres, scoopes] = await Promise.all([invoke("list_github_sources"), invoke("list_web_sources").catch(() => ({ ok: true, items: [] })), invoke("list_winget_sources").catch(() => ({ ok: true, items: [] })), invoke("list_chocolatey_sources").catch(() => ({ ok: true, items: [] })), invoke("list_scoop_sources").catch(() => ({ ok: true, items: [] }))]);
    const allSources = (r && r.items) || [];
    const webSources = (wres && wres.ok && wres.items) || [];
    const wingetSources = (wgres && wgres.ok && wgres.items) || [];
    const chocolateySources = (chocres && chocres.ok && chocres.items) || [];
    const scoopSources = (scoopes && scoopes.ok && scoopes.items) || [];
    const webReady = webSources.filter(isPendingWebSource).map((w) => Object.assign({}, w, { __web: true, program: w.program || w.name || "网页更新源", repo: "网页源 · " + (w.name || w.program || w.url || "未命名"), asset: w.asset || w.download_filename || "安装包待下载", asset_url: w.download_url, link_url: w.url || w.direct_download_url || "", release_notes: w.reason || "", release_date: "", prerelease: false, download_ready: !!w.download_ready, done: false }));
    const wingetReady = wingetSources.filter((w) => w && w.status === "ok" && w.update_available && w.latest_version).map((w) => Object.assign({}, w, { __winget: true, program: w.program || "Winget 软件", repo: "Winget 源 · " + w.package_id, asset: "winget upgrade --id " + w.package_id, asset_url: "", link_url: "https://winget.run/pkg/" + encodeURIComponent(w.package_id || ""), release_notes: w.reason || "", release_date: "", prerelease: false, download_ready: false, done: false }));
    // 同一软件多个来源都待更新时，只保留版本号最高的来源；版本相同按 GitHub > Winget > 网页 优先，其余来源记入 __other_sources
    const chocoReady = chocolateySources.filter((w) => w && w.status === "ok" && w.update_available && w.latest_version).map((w) => Object.assign({}, w, { __choco: true, program: w.program || "Chocolatey 软件", repo: "Chocolatey 源 · " + w.package_id, asset: "choco upgrade " + w.package_id + " -y", asset_url: "", link_url: "https://community.chocolatey.org/packages/" + encodeURIComponent(w.package_id || ""), release_notes: w.reason || "", release_date: "", prerelease: false, download_ready: false, done: false }));
    const scoopReady = scoopSources.filter((w) => w && w.status === "ok" && w.update_available && w.latest_version).map((w) => Object.assign({}, w, { __scoop: true, program: w.program || "Scoop 软件", repo: "Scoop 源 · " + w.package_id, asset: "scoop update " + w.package_id, asset_url: "", link_url: "https://scoop.sh/#/apps?q=" + encodeURIComponent(w.package_id || ""), release_notes: w.reason || "", release_date: "", prerelease: false, download_ready: false, done: false }));
    const rawReady = allSources.filter((s) => hasNewer(s)).concat(wingetReady, chocoReady, scoopReady, webReady);
    const dedupedReady = []; const dedupeMap = new Map();
    const sourcePriority = (s) => s.__scoop ? 4 : s.__choco ? 3 : s.__winget ? 2 : s.__web ? 5 : 1;
    for (const s of rawReady) {
      const key = pendingProgramKey(s.program || s.repo || s.name || "");
      if (!key) { dedupedReady.push(s); continue; }
      const prevIdx = dedupeMap.get(key);
      if (prevIdx == null) { s.__other_sources = []; dedupeMap.set(key, dedupedReady.length); dedupedReady.push(s); continue; }
      const prev = dedupedReady[prevIdx];
      const cmp = compareVersionText(s.latest_version, prev.latest_version);
      if (cmp > 0 || (cmp === 0 && sourcePriority(s) < sourcePriority(prev))) {
        s.__other_sources = (prev.__other_sources || []).concat([{ label: sourceKindLabel(prev), version: prev.latest_version }]);
        dedupedReady[prevIdx] = s;
      } else {
        prev.__other_sources = (prev.__other_sources || []).concat([{ label: sourceKindLabel(s), version: s.latest_version }]);
      }
    }
    const readyItems = dedupedReady;
    sdGithubUpdateCount = rawReady.filter((s) => !s.__web && !s.__winget && !s.__choco && !s.__scoop).length; sdWebUpdateCount = webReady.length; sdWingetUpdateCount = wingetReady.length; sdChocolateyUpdateCount = chocoReady.length; sdScoopUpdateCount = scoopReady.length; sdPendingUpdateCount = readyItems.length; syncUpdateCounts();
    setTopMeta(readyItems.length + " 个待升级");
    root.innerHTML = PAGE_TEMPLATE;
    const callout = $(".callout", root);
    const headingActions = $(".page-heading .heading-actions", root);
    const searchInput = $(".toolbar .search input", root);
    const chipsEl = $(".toolbar .chips", root);
    const toolbarRight = $(".toolbar .toolbar-right", root);
    const SORT_KEY = "sd.update.sort";
    const ORDER_KEY = "sd.update.order";
    let manual = [];
    try { const saved = JSON.parse(localStorage.getItem(ORDER_KEY) || "[]"); if (Array.isArray(saved)) manual = saved.map(String); } catch (_) { manual = []; }
    let sortMode = "manual";
    try { const savedSort = localStorage.getItem(SORT_KEY); if (["name", "name-desc", "ready", "pending"].includes(savedSort)) sortMode = savedSort; } catch (_) { sortMode = "manual"; }
    let ordered = [];
    let filterMode = "all";
    let query = "";
    let busy = false;
    let activeTask = null;
    let summary = "";
    let lastResults = [];
    let selectedDetail = null;
    const states = new Map();
    const progressTimers = new Map();
    for (const s of readyItems) { const rs = String(s.reason || ""); if (/升级失败|升级未完成|升级后无法确认/.test(rs)) states.set(s.id, rs); }
    const selected = new Set(readyItems.map((s) => s.id));
    const persistManual = (ids) => { manual = ids.slice(); try { localStorage.setItem(ORDER_KEY, JSON.stringify(manual)); } catch (_) { /* 本地排序不可用不影响更新 */ } };
    const sortItems = (items) => {
      const indexed = items.map((s, i) => ({ s, i }));
      if (sortMode === "name") return indexed.sort((a, b) => String(a.s.program || "").localeCompare(String(b.s.program || ""), "zh-CN", { numeric: true }) || a.i - b.i).map((x) => x.s);
      if (sortMode === "name-desc") return indexed.sort((a, b) => String(b.s.program || "").localeCompare(String(a.s.program || ""), "zh-CN", { numeric: true }) || a.i - b.i).map((x) => x.s);
      if (sortMode === "ready") return indexed.sort((a, b) => Number(!!b.s.download_ready) - Number(!!a.s.download_ready) || a.i - b.i).map((x) => x.s);
      if (sortMode === "pending") return indexed.sort((a, b) => Number(!!a.s.download_ready) - Number(!!b.s.download_ready) || a.i - b.i).map((x) => x.s);
      const pos = new Map(manual.map((id, idx) => [id, idx]));
      return indexed.sort((a, b) => { const pa = pos.has(a.s.id) ? pos.get(a.s.id) : 1e9 + a.i; const pb = pos.has(b.s.id) ? pos.get(b.s.id) : 1e9 + b.i; return pa - pb; }).map((x) => x.s);
    };
    const matches = (s) => {
      if (filterMode === "stable" && s.prerelease) return false;
      if (filterMode === "pre" && !s.prerelease) return false;
      if (filterMode === "ready" && !s.download_ready) return false;
      if (filterMode === "pending" && s.download_ready) return false;
      if (query && !(String(s.program || "") + " " + String(s.repo || "") + " " + String(s.asset || "")).toLowerCase().includes(query)) return false;
      return true;
    };
    const shortMsg = (m) => { const t = String(m || ""); return t.length > 96 ? t.slice(0, 94) + "…" : t; };
    const sigFailure = (out) => {
      const o = out || {};
      if (o.error) return String(o.error);
      const sig = o.signature_status || "Unknown";
      const detail = String(o.signature_detail || "").replace(/[。.]+$/, "");
      if (sig === "DigestMismatch") return "SHA-256 与仓库提供的摘要不一致，已删除下载文件并拒绝升级" + (detail ? "：" + detail : "");
      return "下载校验失败（" + sig + "）" + (detail ? "：" + detail : "");
    };
    const doneText = (dl) => dl.digest_ok ? ("SHA-256 与仓库提供的摘要一致，可以升级。 SHA-256 " + (dl.sha256 || "")) : (dl.signed ? ("Windows 签名有效，可以升级。 SHA-256 " + (dl.sha256 || "")) : ("仓库未提供 SHA-256 摘要，已跳过 Windows 签名拦截，可以升级。 SHA-256 " + (dl.sha256 || "")));
    const rowFor = (id) => $$("[data-up-row]", root).find((el) => el.dataset.upRow === id);
    const listEl = () => $(".library .soft-list", root);
    const detailEl = () => $(".library .detail", root);
    const setState = (id, text) => {
      states.set(id, text);
      const row = rowFor(id); const el = row && $("[data-up-state]", row); if (el && el.textContent !== text) el.textContent = text;
      const d = $("[data-up-detail-state]", root); if (d && selectedDetail === id && d.textContent !== text) d.textContent = text;
    };
    const setBar = (id, p) => {
      const row = rowFor(id); const box = row && $("[data-up-progress]", row); if (!box) return;
      box.hidden = false;
      const fill = $(".up-progress-fill", box); const txt = $(".up-progress-text", box);
      const phase = (p && p.phase) || "downloading"; const total = Number((p && p.total) || 0); const dl = Number((p && p.downloaded) || 0);
      box.classList.remove("is-indeterminate", "is-error");
      if (phase === "verifying") { fill.style.width = "100%"; txt.textContent = "已下载，正在核对 SHA-256…"; }
      else if (p && p.percent != null) { const pct = Math.max(0, Math.min(100, Number(p.percent))); fill.style.width = pct + "%"; txt.textContent = pct + "%" + (total > 0 ? " · " + human(dl) + " / " + human(total) : " · " + human(dl)); }
      else { box.classList.add("is-indeterminate"); fill.style.width = "35%"; txt.textContent = dl > 0 ? ("已下载 " + human(dl) + (total > 0 ? " / " + human(total) : "")) : "正在连接下载源…"; }
    };
    const stopPoll = (id) => { const t = progressTimers.get(id); if (t) { clearInterval(t); progressTimers.delete(id); } };
    const hideBar = (id) => { stopPoll(id); const row = rowFor(id); const box = row && $("[data-up-progress]", row); if (box) box.hidden = true; };
    const startPoll = (id) => {
      hideBar(id); setBar(id, { phase: "downloading", downloaded: 0, total: null, percent: null });
      const tick = async () => { try { const p = await invoke("download_progress", { id }); if (p && p.ok) setBar(id, p); } catch (_) { /* 进度轮询失败不影响下载 */ } };
      tick(); progressTimers.set(id, setInterval(tick, 250));
    };
    const showResultDialog = (results, title) => {
      let mask = $("#up-result-mask"); if (mask) mask.remove();
      const okCount = results.filter((x) => x.ok).length; const cancelCount = results.filter((x) => !x.ok && x.cancelled).length; const failCount = results.filter((x) => !x.ok && !x.cancelled).length;
      mask = document.createElement("div"); mask.id = "up-result-mask"; mask.className = "up-result-mask";
      mask.setAttribute("role", "dialog"); mask.setAttribute("aria-modal", "true"); mask.setAttribute("aria-label", title || "更新结果");
      mask.innerHTML = '<div class="up-result-card"><div class="up-result-head"><div><h3>' + esc(title || "更新结果") + '</h3><p class="small muted">' + esc(summary || "") + '</p></div><div class="up-result-head-actions"><button class="btn btn-sm" type="button" data-up-result-copy-log>复制日志</button><button class="icon-btn" type="button" data-up-result-close aria-label="关闭">✕</button></div></div>'
        + '<div class="up-result-summary"><span class="tag tag-ok">成功 ' + okCount + '</span><span class="tag ' + (failCount ? "tag-warn" : "tag-ok") + '">失败 ' + failCount + '</span>' + (cancelCount ? '<span class="tag tag-muted">已停止 ' + cancelCount + '</span>' : "") + '</div>'
        + '<div class="up-result-list">' + results.map((x) => '<div class="up-result-item ' + (x.ok ? "is-ok" : (x.cancelled ? "is-cancel" : "is-fail")) + '"><span class="up-result-mark" aria-hidden="true">' + (x.ok ? "✓" : (x.cancelled ? "–" : "!")) + '</span><div class="up-result-main"><strong>' + esc(x.program) + '</strong><p>' + esc(x.message || (x.ok ? "升级完成" : (x.cancelled ? "已停止，未执行" : "失败"))) + '</p></div></div>').join("") + '</div>'
        + '<div class="up-result-foot"><button class="btn btn-sm btn-signal" type="button" data-up-result-close>关闭</button></div></div>';
      document.body.appendChild(mask);
      const close = () => { mask.remove(); document.removeEventListener("keydown", onKey); };
      const onKey = (e) => { if (e.key === "Escape") close(); };
      $$("[data-up-result-close]", mask).forEach((b) => { b.onclick = close; });
      const upLogText = () => {
        const lines = [];
        lines.push("StackDeck " + (title || "更新结果"));
        lines.push("时间：" + new Date().toLocaleString());
        if (summary) lines.push("摘要：" + summary);
        lines.push("成功：" + okCount + "　失败：" + failCount + (cancelCount ? "　已停止：" + cancelCount : ""));
        lines.push("--- 明细 ---");
        if (!results.length) lines.push("（无明细）");
        results.forEach((x, i) => {
          const state = x.ok ? "成功" : (x.cancelled ? "已停止" : "失败");
          lines.push((i + 1) + ". [" + state + "] " + (x.program || "未知程序"));
          lines.push("   " + (x.message || (x.ok ? "升级完成" : (x.cancelled ? "已停止，未执行" : "失败"))));
        });
        return lines.join("\n");
      };
      const copyLogBtn = $("[data-up-result-copy-log]", mask);
      if (copyLogBtn) copyLogBtn.onclick = async () => {
        const text = upLogText();
        let copied = false;
        try { if (navigator.clipboard && navigator.clipboard.writeText) { await navigator.clipboard.writeText(text); copied = true; } } catch (_) {}
        if (!copied) {
          try {
            const ta = document.createElement("textarea");
            ta.value = text; ta.style.position = "fixed"; ta.style.left = "-9999px"; ta.style.top = "0"; ta.style.opacity = "0";
            document.body.appendChild(ta); ta.focus(); ta.select();
            copied = document.execCommand("copy");
            ta.remove();
          } catch (_) { copied = false; }
        }
        toast(copied ? "日志已复制到剪贴板" : "复制失败，请手动选择内容复制", !copied);
      };
      mask.addEventListener("click", (e) => { if (e.target === mask) close(); });
      document.addEventListener("keydown", onKey);
    };
    const sourceTag = (s) => s.__scoop ? '<span class="tag tag-msi"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-cube"></use></svg>Scoop</span>' : s.__choco ? '<span class="tag tag-msi"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-cube"></use></svg>Chocolatey</span>' : s.__winget ? '<span class="tag tag-msi"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-layers"></use></svg>Winget</span>' : s.__web ? '<span class="tag tag-store"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-window"></use></svg>网页</span>' : '<span class="tag tag-github"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-github"></use></svg>GitHub</span>';
    const renderCallout = () => {
      if (!callout) return;
      callout.style.display = "";
      if (activeTask && activeTask.status === "running") {
        const taskElapsed = activeTask.created_at ? durationText(Math.max(0, Date.now() - Number(activeTask.created_at))) : "";
        const stopping = /正在停止/.test(activeTask.detail || "");
        const sig = activeTask.id + "|" + (stopping ? "1" : "0");
        // 轮询时只改文字，不重绘整个提示条，避免停止按钮和提示区每秒闪一下。
        if (callout.dataset.taskSig !== sig) {
          callout.dataset.taskSig = sig;
          callout.innerHTML = '<svg class="icon" aria-hidden="true"><use href="icons.svg#ic-refresh"></use></svg><div style="flex:1;min-width:0" data-up-callout-msg></div><button class="btn btn-sm btn-danger" type="button" data-up-stop-task="' + esc(activeTask.id) + '"' + (stopping ? " disabled" : "") + ' style="flex:none;align-self:center;white-space:nowrap">' + (stopping ? "正在停止…" : "停止更新") + '</button>';
        }
        const msg = $("[data-up-callout-msg]", callout);
        const msgHtml = '<strong>后台更新中：' + esc(activeTask.title) + '（' + Number(activeTask.progress || 0) + '%）</strong> ' + esc(activeTask.detail || "") + (taskElapsed ? " · 已用时 " + taskElapsed : "") + ' · 切换到其他页面不会中断，可在标题栏任务图标查看进度。';
        if (msg && msg.innerHTML !== msgHtml) msg.innerHTML = msgHtml;
        return;
      }
      if (callout.dataset.taskSig) delete callout.dataset.taskSig;
      if (summary) {
        callout.innerHTML = '<svg class="icon" aria-hidden="true"><use href="icons.svg#ic-check"></use></svg><div><strong>' + esc(summary) + '</strong>' + (lastResults.length ? ' <button class="link-btn" type="button" data-up-show-result>查看结果</button>' : '') + '</div>';
      } else {
        const ghCount = readyItems.filter((s) => !s.__web && !s.__winget && !s.__choco && !s.__scoop).length, webCount = readyItems.filter((s) => s.__web).length, wgCount = readyItems.filter((s) => s.__winget).length, chCount = readyItems.filter((s) => s.__choco).length, scCount = readyItems.filter((s) => s.__scoop).length;
        const parts = []; if (ghCount) parts.push('GitHub 更新源 ' + ghCount + ' 个'); if (wgCount) parts.push('Winget 更新源 ' + wgCount + ' 个'); if (chCount) parts.push('Chocolatey 更新源 ' + chCount + ' 个'); if (scCount) parts.push('Scoop 更新源 ' + scCount + ' 个'); if (webCount) parts.push('网页更新源 ' + webCount + ' 个');
        callout.innerHTML = '<svg class="icon" aria-hidden="true"><use href="icons.svg#ic-layers"></use></svg><div><strong>' + readyItems.length + ' 个更新：' + (parts.join('，') || '无') + '。</strong>同一软件多个来源只保留版本号最高的来源；GitHub 源下载后核对 SHA-256，Winget、Chocolatey、Scoop 源通过各自包管理器升级，网页源下载后执行追踪安装。</div>';
      }
    };
    const selectedSource = () => ordered.find((s) => s.id === selectedDetail) || ordered.find(matches) || ordered[0];
    const renderDetail = () => {
      const detail = detailEl(); if (!detail) return;
      const s = selectedSource();
      if (!s) { detail.style.display = "none"; return; }
      detail.style.display = "";
      selectedDetail = s.id;
      detail.innerHTML = '<div class="detail-head"><div class="detail-id"><span class="detail-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-window"></use></svg></span><div><h2 class="detail-name">' + esc(s.program) + '</h2><p class="detail-pub">' + esc(s.repo) + ' · ' + esc(s.asset || "未匹配资产") + '</p><div class="detail-tags">' + sourceTag(s) + (s.prerelease ? '<span class="tag tag-warn">预发布</span>' : '<span class="tag tag-ok">稳定版</span>') + '<span class="tag ' + (s.download_ready ? "tag-ok" : "tag-muted") + '">' + (s.__scoop ? "由 Scoop 升级" : s.__choco ? "由 Chocolatey 升级" : s.__winget ? "由 Winget 升级" : (s.download_ready ? "安装包已就绪" : "尚未下载")) + '</span>' + (s.__other_sources && s.__other_sources.length ? '<span class="tag tag-muted" title="' + esc(s.__other_sources.map((x) => x.label + ' ' + x.version).join('；')) + '">已合并 ' + s.__other_sources.length + ' 个其它来源</span>' : '') + (s.done ? '<span class="tag tag-ok">已更新</span>' : '') + '</div></div></div><div class="detail-actions">'
        + '<button class="btn btn-sm btn-quiet" data-up-move="up" data-up-id="' + esc(s.id) + '" title="上移一位" type="button">↑</button>'
        + '<button class="btn btn-sm btn-quiet" data-up-move="down" data-up-id="' + esc(s.id) + '" title="下移一位" type="button">↓</button>'
        + ((s.__winget || s.__choco || s.__scoop)
          ? '<button class="btn btn-signal" data-up-one="' + esc(s.id) + '" ' + ((busy || s.done) ? "disabled " : "") + 'type="button"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-refresh"></use></svg><span>' + (s.done ? "已更新" : ((s.__scoop ? "用 Scoop 升级到 " : s.__choco ? "用 Chocolatey 升级到 " : "用 Winget 升级到 ") + esc(s.latest_version))) + '</span></button>'
          : s.__web
          ? '<button class="btn btn-signal" data-up-one="' + esc(s.id) + '" ' + ((busy || s.done) ? "disabled " : "") + 'type="button"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-download"></use></svg><span>' + (s.done ? "已更新" : ("下载并追踪安装到 " + esc(s.latest_version))) + '</span></button>'
          : '<button class="btn btn-sm" data-up-dl="' + esc(s.id) + '" ' + ((!s.asset_url || busy || s.done) ? "disabled " : "") + 'type="button">下载并校验</button>'
            + '<button class="btn btn-sm" data-up-run="' + esc(s.id) + '" ' + ((!s.download_ready || busy || s.done) ? "disabled " : "") + 'type="button">升级</button>'
            + '<button class="btn btn-signal" data-up-one="' + esc(s.id) + '" ' + ((busy || s.done) ? "disabled " : "") + 'type="button"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-download"></use></svg><span>' + (s.done ? "已更新" : ("一键更新到 " + esc(s.latest_version))) + '</span></button>')
        + '</div></div><div class="detail-body"><div class="block-title">版本差异</div><div class="update-card"><div class="update-top"><span class="label"><span class="live-dot"></span>' + (s.done ? "已更新" : "发现新版本") + '</span><span class="muted small">' + esc(s.release_date || "") + '</span></div><div class="version-compare"><span class="from">' + esc(s.local_version || "?") + '</span><span class="arrow">→</span><span class="to">' + esc(s.latest_version) + '</span></div><div class="release-meta"><span class="tag tag-msi">' + esc(s.asset || "未匹配") + '</span><span>' + (s.__scoop ? "由系统 Scoop 升级" : s.__choco ? "由系统 Chocolatey 静默升级" : s.__winget ? "由系统 Winget 静默升级" : s.__web ? "下载后核对 SHA-256" : "核对 GitHub SHA-256 摘要") + '</span></div><div class="release-note">' + renderReleaseNotes(s.release_notes) + '</div></div><div class="block-title">更新源</div><div class="source-card"><svg class="icon" aria-hidden="true"><use href="icons.svg#' + (s.__web ? "ic-window" : "ic-github") + '"></use></svg><div class="src-main"><div class="src-repo">' + esc(s.repo) + '</div><div class="src-sub">' + esc(s.reason || (s.__web ? "网页更新源" : "GitHub Release 更新源")) + '</div></div><a class="btn btn-sm" href="sources.html">编辑</a></div><div class="block-title">升级计划</div><div class="steps"><span class="step is-done"><span class="step-num"><svg class="icon icon-xs" aria-hidden="true"><use href="icons.svg#ic-check"></use></svg></span>下载</span><i class="step-line is-done"></i><span class="step is-current"><span class="step-num">2</span>核对 SHA-256</span><i class="step-line"></i><span class="step"><span class="step-num">3</span>静默安装</span><i class="step-line"></i><span class="step"><span class="step-num">4</span>写入追踪</span></div><div class="block-title">当前状态</div><p class="small muted" data-up-detail-state style="overflow-wrap:anywhere">' + esc(states.get(s.id) || "等待操作。") + '</p><div class="block-title">其他操作</div><div class="stack-sm"><a class="link-btn" href="sources.html"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-external"></use></svg>' + (s.__web ? "打开更新源" : "打开 GitHub 更新源") + '</a><button class="link-btn" type="button" data-up-toggle-one="' + esc(s.id) + '">' + (selected.has(s.id) ? "从批量更新中取消勾选" : "加入批量更新") + '</button></div></div>';
    };
    const paint = () => {
      const prevSelected = selectedDetail;
      const prevListScroll = listEl() ? { top: listEl().scrollTop, left: listEl().scrollLeft } : null;
      const prevDetailBody = $(".library .detail .detail-body", root);
      const prevDetailScroll = prevDetailBody ? { top: prevDetailBody.scrollTop, left: prevDetailBody.scrollLeft } : null;
      ordered = sortItems(readyItems);
      const visible = ordered.filter(matches);
      if (!selectedDetail || !ordered.some((s) => s.id === selectedDetail)) selectedDetail = visible[0] ? visible[0].id : (ordered[0] ? ordered[0].id : null);
      const selCount = ordered.filter((s) => selected.has(s.id) && !s.done).length;
      const pendingCount = readyItems.filter((s) => !s.done).length;
      $$(".n-updates .nav-count").forEach((e) => { e.textContent = String(pendingCount); });
      const runBtn = $("#up-run-selected", headingActions || root);
      if (runBtn) { runBtn.disabled = busy || selCount === 0; const span = $("span", runBtn); if (span) span.textContent = busy ? "正在按顺序更新…" : ("一键更新选中（" + selCount + "）"); }
      const listBody = listEl();
      // 列表工具栏
      const listToolbar = $(".library .list-toolbar", root);
      if (listToolbar) listToolbar.innerHTML = '<span>待升级 <strong>' + readyItems.length + '</strong> 个，已选中 <strong>' + selCount + '</strong> 个</span><span class="inline"><span class="muted">排序安装</span><select id="up-sort" class="input up-inline-select" aria-label="排序安装顺序"><option value="manual">手动顺序</option><option value="name">名称 A → Z</option><option value="name-desc">名称 Z → A</option><option value="ready">已下载优先</option><option value="pending">未下载优先</option></select><button class="btn btn-sm btn-quiet" id="up-toggle-all" type="button">全选 / 清空</button></span>';
      const sortSel = $("#up-sort", root); if (sortSel) sortSel.value = sortMode;
      // 筛选标签
      if (chipsEl) {
        const counts = { all: readyItems.length, stable: readyItems.filter((s) => !s.prerelease).length, pre: readyItems.filter((s) => s.prerelease).length, ready: readyItems.filter((s) => s.download_ready).length, pending: readyItems.filter((s) => !s.download_ready).length };
        chipsEl.innerHTML = [["all", "全部"], ["stable", "稳定版"], ["pre", "预发布"], ["ready", "已下载"], ["pending", "未下载"]].map(([k, label]) => '<button class="chip' + (filterMode === k ? " is-on" : "") + '" data-up-chip="' + k + '" type="button">' + label + '<span class="count">' + counts[k] + '</span></button>').join("");
      }
      const foot = $(".library .panel-foot .muted", root); if (foot) foot.textContent = "共 " + readyItems.length + " 个待升级程序";
      renderCallout();
      if (listBody) {
        listBody.innerHTML = visible.map((s) => {
          const idx = ordered.indexOf(s) + 1;
          const icon = /git/i.test(s.program) ? "terminal" : /code|visual/i.test(s.program) ? "cube" : "window";
          return '<article class="soft' + (s.id === selectedDetail ? " is-active" : "") + '" data-up-row="' + esc(s.id) + '">'
            + '<label class="up-check-wrap" title="加入一键更新"><input type="checkbox" data-up-check="' + esc(s.id) + '" ' + (selected.has(s.id) ? "checked " : "") + ((busy || s.done) ? "disabled " : "") + 'aria-label="选择 ' + esc(s.program) + '"><span class="up-order">#' + idx + '</span></label>'
            + '<span class="soft-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-' + icon + '"></use></svg></span>'
            + '<div class="soft-main"><div class="soft-title"><span class="soft-name">' + esc(s.program) + '</span>' + sourceTag(s) + (s.prerelease ? '<span class="tag tag-warn">预发布</span>' : '<span class="tag tag-ok">稳定版</span>') + (s.done ? '<span class="tag tag-ok">已更新</span>' : '') + '</div>'
            + '<div class="soft-sub">' + ((s.__scoop || s.__choco || s.__winget) ? ('<span>' + esc(s.repo) + '</span><span class="dot"></span><span>由 ' + (s.__scoop ? "Scoop" : s.__choco ? "Chocolatey" : "Winget") + ' 升级</span>') : ('<span>' + esc(s.repo) + '</span><span class="dot"></span><span>' + esc(s.asset || "未匹配") + '</span><span class="dot"></span><span>' + (s.download_ready ? "安装包已就绪" : "尚未下载") + '</span>')) + '</div>'
            + '<div class="small muted" data-up-state>' + esc(states.get(s.id) || "") + '</div>'
            + '<div class="up-progress" data-up-progress hidden><div class="up-progress-bar"><div class="up-progress-fill"></div></div><span class="up-progress-text"></span></div></div>'
            + '<div class="soft-side"><span class="version-chip is-update">' + esc(s.local_version || "?") + ' → ' + esc(s.latest_version) + '</span><span class="tag ' + (s.done ? "tag-ok" : selected.has(s.id) ? "tag-ok" : "tag-muted") + '">' + (s.done ? "已完成" : selected.has(s.id) ? "已选中" : "未选中") + '</span></div>'
            + '<svg class="soft-caret icon" aria-hidden="true"><use href="icons.svg#ic-chevron-right"></use></svg></article>';
        }).join("") || emptyHtml("没有待升级的程序", "目前没有已核对到更高版本的已安装程序。可以用标题栏的「添加更新」输入 GitHub 仓库，或到「更新源」添加/核对 GitHub、网页与 Winget 更新源。");
      }
      renderDetail();
      // 轮询重绘时保留列表与详情滚动位置，避免更新过程中每秒被拉回顶部。
      if (listBody && prevListScroll) { listBody.scrollTop = prevListScroll.top; listBody.scrollLeft = prevListScroll.left; }
      if (selectedDetail === prevSelected && prevDetailScroll) {
        const db = $(".library .detail .detail-body", root);
        if (db) { db.scrollTop = prevDetailScroll.top; db.scrollLeft = prevDetailScroll.left; }
      }
    };
    const runPipeline = async (s) => {
      if (s.__scoop) {
        setState(s.id, "正在通过 Scoop 升级…");
        try {
          const out = await invoke("upgrade_scoop_source", { id: s.id });
          if (out && out.ok) {
            const msg = out.message || "Scoop 升级完成"; setState(s.id, "已更新：" + msg); s.done = true;
            const ix = readyItems.indexOf(s); if (ix >= 0) readyItems.splice(ix, 1); selected.delete(s.id); if (selectedDetail === s.id) selectedDetail = null; paint();
            return { ok: true, msg };
          }
          const msg = (out && (out.message || out.error)) || "Scoop 升级失败"; setState(s.id, "失败：" + shortMsg(msg)); return { ok: false, msg };
        } catch (e) { const msg = String(e); setState(s.id, "失败：" + shortMsg(msg)); return { ok: false, msg }; }
      }
      if (s.__choco) {
        setState(s.id, "正在通过 Chocolatey 升级…");
        try {
          const out = await invoke("upgrade_chocolatey_source", { id: s.id });
          if (out && out.ok) {
            const msg = out.message || "Chocolatey 升级完成"; setState(s.id, "已更新：" + msg); s.done = true;
            const ix = readyItems.indexOf(s); if (ix >= 0) readyItems.splice(ix, 1); selected.delete(s.id); if (selectedDetail === s.id) selectedDetail = null; paint();
            return { ok: true, msg };
          }
          const msg = (out && (out.message || out.error)) || "Chocolatey 升级失败"; setState(s.id, "失败：" + shortMsg(msg)); return { ok: false, msg };
        } catch (e) { const msg = String(e); setState(s.id, "失败：" + shortMsg(msg)); return { ok: false, msg }; }
      }
      if (s.__winget) {
        const plan = await invoke("winget_upgrade_plan", { packageId: s.package_id }).catch(() => null);
        const wgMode = plan && plan.ok ? String(plan.mode || "silent") : "silent";
        setState(s.id, wgMode === "interactive" ? "正在通过 Winget 交互式安装，请留意安装器窗口…" : wgMode === "uninstall_first" ? "正在先卸载旧版再安装新版…" : "正在通过 Winget 升级…");
        try {
          const out = await invoke("upgrade_winget_source", { id: s.id, mode: wgMode === "silent" ? null : wgMode });
          if (out && out.ok) {
            const msg = out.message || "Winget 升级完成"; setState(s.id, "已更新：" + msg); s.done = true;
            const ix = readyItems.indexOf(s); if (ix >= 0) readyItems.splice(ix, 1); selected.delete(s.id); if (selectedDetail === s.id) selectedDetail = null; paint();
            return { ok: true, msg };
          }
          const msg = (out && (out.message || out.error)) || "Winget 升级失败"; setState(s.id, "失败：" + shortMsg(msg)); return { ok: false, msg };
        } catch (e) { const msg = String(e); setState(s.id, "失败：" + shortMsg(msg)); return { ok: false, msg }; }
      }
      if (s.__web) {
        setState(s.id, s.download_ready ? "正在追踪安装…" : "正在下载安装包…");
        try {
          if (!s.download_ready) {
            setState(s.id, "正在下载…"); startPoll(s.id);
            let dl;
            try { dl = await invoke("download_web_update", { id: s.id }); } catch (e) { hideBar(s.id); const msg = String(e); setState(s.id, "失败：" + shortMsg(msg)); return { ok: false, msg }; }
            hideBar(s.id);
            if (!dl || !dl.ok) { const msg = (dl && dl.error) || "下载失败"; setState(s.id, "失败：" + shortMsg(msg)); return { ok: false, msg }; }
            s.download_ready = true; setState(s.id, "下载完成，正在追踪安装…");
          }
          const up = await invoke("install_web_update", { id: s.id });
          if (up && up.ok) { const msg = up.message || "追踪安装完成"; s.download_ready = false; setState(s.id, "已更新：" + msg + (up.restart ? "（需重启）" : "")); s.done = true; const ix = readyItems.indexOf(s); if (ix >= 0) readyItems.splice(ix, 1); selected.delete(s.id); if (selectedDetail === s.id) selectedDetail = null; paint(); return { ok: true, msg }; }
          const msg = (up && (up.message || up.error)) || "追踪安装失败"; setState(s.id, "失败：" + shortMsg(msg)); return { ok: false, msg };
        } catch (e) { const msg = String(e); setState(s.id, "失败：" + shortMsg(msg)); return { ok: false, msg }; }
      }
      setState(s.id, "正在下载…"); startPoll(s.id);
      let dl;
      try { dl = await invoke("download_update", { id: s.id }); } catch (e) { hideBar(s.id); const msg = String(e); setState(s.id, "失败：" + shortMsg(msg)); logDiag("error", "update-pipeline", s.program + " 下载失败：" + msg); return { ok: false, msg }; }
      hideBar(s.id);
      if (!dl || !dl.ok) { const msg = sigFailure(dl); setState(s.id, "失败：" + shortMsg(msg)); logDiag("error", "update-pipeline", s.program + "：" + msg); return { ok: false, msg }; }
      const sig = dl.digest_ok ? "SHA-256 与仓库一致" : (dl.signed ? "Windows 签名有效" : "未提供摘要，跳过 Windows 签名拦截");
      setState(s.id, "下载完成（" + sig + "），正在安装…");
      let up;
      try { up = await invoke("run_upgrade", { id: s.id, allowUnsigned: true }); } catch (e) { const msg = String(e); setState(s.id, "失败：" + shortMsg(msg)); logDiag("error", "update-pipeline", s.program + " 升级失败：" + msg); return { ok: false, msg }; }
      if (up && up.ok) { const msg = up.message || "升级完成"; setState(s.id, "已更新：" + msg + (up.restart ? "（需重启）" : "")); s.done = true; const ix = readyItems.indexOf(s); if (ix >= 0) readyItems.splice(ix, 1); selected.delete(s.id); if (selectedDetail === s.id) selectedDetail = null; paint(); return { ok: true, msg }; }
      const msg = (up && (up.ok === false ? (up.error || up.message) : (up.message || up.error))) || "升级失败"; setState(s.id, "失败：" + shortMsg(msg)); logDiag("error", "update-pipeline", s.program + "：" + msg); return { ok: false, msg };
    };
    const withBusy = async (fn) => { if (busy) return; busy = true; paint(); try { await fn(); } catch (e) { toast(String(e), true); logDiag("error", "update-action", (e && (e.stack || e.message)) || e); } finally { busy = false; paint(); } };
    const addSourceAction = async () => {
      const raw = await sdPrompt("输入 GitHub 仓库（owner/repo）或仓库链接：", "", { title: "添加更新", okText: "添加并核对" });
      if (raw == null) return;
      const repo = normalizeGithubRepo(raw);
      if (!/^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/.test(repo)) { toast("仓库名应为 owner/repo", true); return; }
      try {
        const existing = allSources.find((x) => String(x.repo || "").toLowerCase() === repo.toLowerCase());
        if (!existing) {
          let progs = [];
          try { const pr = await invoke("list_programs"); progs = (pr && pr.items) || []; } catch (_) { progs = []; }
          const norm = (x) => String(x || "").toLowerCase().replace(/[^a-z0-9]+/g, "");
          const rn = norm(repo.split("/")[1]);
          let match = null;
          for (const p of progs) { const pn = norm(p.name); if (!pn || pn.length < 2) continue; if (pn === rn || (rn.includes(pn) || pn.includes(rn)) && Math.min(pn.length, rn.length) >= 3) { match = p; break; } }
          const out = await invoke("add_source", { repo, program: match ? match.name : (repo.split("/")[1] || repo), localVersion: match ? (match.version || "") : "" });
          if (!out || !out.ok) throw new Error((out && out.error) || "添加失败");
          toast(match ? ("已添加 " + repo + "，正在核对最新发布…") : ("已添加 " + repo + "；未匹配到本机已安装程序，仅加入更新源"));
        } else { toast("更新源已存在，正在重新核对…"); }
        const res = await invoke("check_sources", { token: null });
        if (res && res.ok) { toast((existing ? "已重新核对 " : "更新源已添加并核对 ") + repo); setTimeout(() => reloadFresh(), 700); }
        else { toast("已添加，但核对失败：" + ((res && res.error) || "未知错误"), true); }
      } catch (e) { toast(String(e), true); logDiag("error", "add-update-source", repo + "：" + String(e)); }
    };
    if (headingActions) {
      headingActions.innerHTML = '<button class="btn" type="button" id="up-add"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-plus"></use></svg><span>添加更新</span></button><button class="btn" type="button" id="up-recheck"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-refresh"></use></svg><span>重新核对</span></button><button class="btn btn-signal" type="button" id="up-run-selected"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-download"></use></svg><span>一键更新选中</span></button>';
      const addBtn = $("#up-add", root); if (addBtn) addBtn.onclick = addSourceAction;
      const recheck = $("#up-recheck", root);
      if (recheck) recheck.onclick = async () => { if (recheck.disabled) return; recheck.disabled = true; setTopMeta("正在重新核对 " + (allSources.length + webSources.length) + " 个源…"); try { const [res, wout] = await Promise.all([invoke("check_sources", { token: null }).catch((e) => ({ ok: false, error: String(e) })), invoke("check_web_sources").catch((e) => ({ ok: false, error: String(e) }))]); const ghOk = !!(res && res.ok), webOk = !!(wout && wout.ok); if (ghOk || webOk) { toast("核对完成：GitHub " + (ghOk ? res.checked : "部分失败") + "，网页源 " + (webOk ? wout.checked : "部分失败")); setTimeout(() => reloadFresh(), 600); } else { toast((res && res.error) || (wout && wout.error) || "核对失败", true); } } catch (e) { toast("核对失败：" + String(e), true); } finally { recheck.disabled = false; } };
    }
    if (toolbarRight) toolbarRight.innerHTML = '<button class="icon-btn" type="button" id="up-refresh-list" aria-label="刷新列表" title="刷新列表"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-refresh"></use></svg></button>';
    const refreshList = $("#up-refresh-list", root); if (refreshList) refreshList.onclick = () => reloadFresh();
    if (searchInput) { searchInput.value = query; searchInput.oninput = () => { query = searchInput.value.trim().toLowerCase(); paint(); }; }
    if (chipsEl) chipsEl.onclick = (e) => { const b = e.target.closest("[data-up-chip]"); if (!b || busy) return; filterMode = b.dataset.upChip; paint(); };
    // 委托事件：列表行、详情区、工具栏、复选框、排序
    root.addEventListener("click", async (e) => {
      if (e.target.closest("[data-up-chip]")) return;
      const showRes = e.target.closest("[data-up-show-result]"); if (showRes) { showResultDialog(lastResults, lastResults.some((x) => x.cancelled) ? "更新已停止" : "更新结果"); return; }
      const stopTaskBtn = e.target.closest("[data-up-stop-task]"); if (stopTaskBtn) { if (stopTaskBtn.disabled) return; stopTaskBtn.disabled = true; stopTaskBtn.textContent = "正在停止…"; try { const out = await invoke("cancel_update_batch", { taskId: stopTaskBtn.dataset.upStopTask }); toast(out && out.ok ? "正在停止更新，等待当前步骤完成…" : ((out && out.error) || "停止失败"), !(out && out.ok)); } catch (err) { toast(String(err), true); } return; }
      const toggleOne = e.target.closest("[data-up-toggle-one]"); if (toggleOne) { if (busy) return; const id = toggleOne.dataset.upToggleOne; if (selected.has(id)) selected.delete(id); else selected.add(id); paint(); return; }
      const row = e.target.closest("[data-up-row]");
      if (row && !e.target.closest("button") && !e.target.closest("input")) { selectedDetail = row.dataset.upRow; paint(); return; }
      if (busy) return;
      const move = e.target.closest("[data-up-move]");
      if (move) {
        const ids = ordered.map((s) => s.id); const i = ids.indexOf(move.dataset.upId); const j = move.dataset.upMove === "up" ? i - 1 : i + 1;
        if (i < 0 || j < 0 || j >= ids.length) return;
        [ids[i], ids[j]] = [ids[j], ids[i]]; persistManual(ids); sortMode = "manual"; try { localStorage.setItem(SORT_KEY, "manual"); } catch (_) { /* 忽略存储异常 */ } paint(); return;
      }
      const toggleAll = e.target.closest("#up-toggle-all"); if (toggleAll) { const active = ordered.filter((s) => !s.done && matches(s)); const allOn = active.length > 0 && active.every((s) => selected.has(s.id)); active.forEach((s) => { if (allOn) selected.delete(s.id); else selected.add(s.id); }); paint(); return; }
      const btn = e.target.closest("[data-up-dl],[data-up-run],[data-up-one]"); if (!btn) return;
      const id = btn.dataset.upDl || btn.dataset.upRun || btn.dataset.upOne; const s = readyItems.find((x) => x.id === id); if (!s) return;
      if (btn.hasAttribute("data-up-dl")) {
        await withBusy(async () => {
          setState(s.id, "正在下载…"); startPoll(s.id);
          try { const out = await invoke("download_update", { id: s.id }); hideBar(s.id); if (out && out.ok) { s.download_ready = true; setState(s.id, doneText(out)); toast(out.digest_ok ? "SHA-256 校验完成，可以升级" : "下载并校验完成", false); } else { const msg = sigFailure(out); setState(s.id, shortMsg(msg)); toast(out && out.signature_status === "DigestMismatch" ? "SHA-256 不一致，已拒绝" : "下载校验失败", true); } }
          catch (err) { hideBar(s.id); setState(s.id, String(err)); toast(String(err), true); logDiag("error", "download-update", s.program + "：" + String(err)); }
        });
        return;
      }
      if (btn.hasAttribute("data-up-run")) {
        await withBusy(async () => {
          if (!(await sdConfirm("运行已下载的安装包进行静默升级？MSI 使用 /qn，EXE 使用 /S；需要重启的结果会明确标记。", { title: "静默升级" }))) return;
          setState(s.id, "正在安装升级，请保持程序运行…");
          try { const out = await invoke("run_upgrade", { id: s.id, allowUnsigned: true }); if (out && out.ok) { s.done = true; setState(s.id, "已更新：" + (out.message || "升级完成") + (out.restart ? "（需重启）" : "")); toast(out.message || "升级完成"); const ix = readyItems.indexOf(s); if (ix >= 0) readyItems.splice(ix, 1); selected.delete(s.id); if (selectedDetail === s.id) selectedDetail = null; paint(); } else { const msg = (out && (out.message || out.error)) || "升级失败"; setState(s.id, "失败：" + shortMsg(msg)); toast(msg, true); } }
          catch (err) { setState(s.id, String(err)); toast(String(err), true); logDiag("error", "run-upgrade", s.program + "：" + String(err)); }
        });
        return;
      }
      if (btn.hasAttribute("data-up-one")) {
        const okText = s.__scoop ? ("用 Scoop 升级 " + s.program + " 到 " + s.latest_version + "？\n会调用 scoop update " + (s.package_id || "") + "，本机需已安装 Scoop。") : s.__choco ? ("用 Chocolatey 升级 " + s.program + " 到 " + s.latest_version + "？\n会调用 choco upgrade " + (s.package_id || "") + " -y，可能需要管理员权限；本机需已安装 Chocolatey。") : s.__winget ? ("用 Winget 升级 " + s.program + " 到 " + s.latest_version + "？\n会调用 winget upgrade --id " + (s.package_id || "") + " --exact --silent，可能需要管理员权限或应用自身确认。") : s.__web ?  ("下载并追踪安装 " + s.program + " " + s.latest_version + "？\n会下载安装包（已下载则直接使用），静默安装并记录安装前后的系统变化。") : ("一键更新 " + s.program + "：下载 → 验证 SHA-256 → 静默安装，继续吗？");
        await startBackendUpdate([s], okText, s.__scoop ? "用 Scoop 升级" : s.__choco ? "用 Chocolatey 升级" : s.__winget ? "用 Winget 升级" : s.__web ? "下载并追踪安装" : "一键更新", "开始更新");
      }
    });
    root.addEventListener("change", (e) => {
      const cb = e.target.closest("[data-up-check]"); if (cb) { if (busy || !cb.dataset.upCheck) return; if (cb.checked) selected.add(cb.dataset.upCheck); else selected.delete(cb.dataset.upCheck); paint(); return; }
      const sortSel = e.target.closest("#up-sort"); if (sortSel) { if (busy) { sortSel.value = sortMode; return; } sortMode = sortSel.value; try { localStorage.setItem(SORT_KEY, sortMode); } catch (_) { /* 忽略存储异常 */ } if (sortMode === "manual") persistManual(ordered.map((s) => s.id)); paint(); }
    });
    const taskItemsFor = (targets, modes) => targets.map((s) => ({ id: s.id, program: s.program, kind: s.__scoop ? "scoop" : s.__choco ? "choco" : s.__winget ? "winget" : s.__web ? "web" : "github", mode: (modes && s.__winget && modes[s.id]) || "" }));
    // Winget 条目升级前先问 winget 清单：需要“先卸载再安装”（安装技术不同）或需要交互式安装的，收集起来给用户一次性确认。
    const planWingetTargets = async (targets) => {
      const wg = targets.filter((s) => s.__winget);
      const modes = {}; const need = [];
      if (!wg.length) return { modes, need };
      const plans = await Promise.all(wg.map((s) => {
        const cached = String(s.upgrade_mode || "");
        if (cached === "silent" || cached === "uninstall_first" || cached === "interactive") return Promise.resolve({ ok: true, mode: cached, reason: "" });
        return invoke("winget_upgrade_plan", { packageId: s.package_id }).catch(() => null);
      }));
      wg.forEach((s, i) => {
        const p = plans[i];
        if (p && p.ok && p.mode && p.mode !== "silent") {
          modes[s.id] = p.mode;
          need.push({ s, mode: p.mode, reason: p.reason || "" });
        }
      });
      return { modes, need };
    };
    const describeNeed = (need) => need.map((x, i) => (i + 1) + ". " + x.s.program + "  " + (x.s.local_version || "?") + " → " + x.s.latest_version + "：" + (x.mode === "uninstall_first" ? "先卸载旧版，再安装新版（程序自动完成，可能需要管理员权限）" : "交互式安装（程序会调起 winget，弹出安装器窗口，按提示确认；装完可能要求重启）") + (x.reason ? "。原因：" + x.reason : "")).join("\n");
    let activeTaskId = null, taskTimer = null;
    const stopTaskWatch = () => { if (taskTimer) { clearInterval(taskTimer); taskTimer = null; } };
    onPageLeave(() => { try { stopTaskWatch(); } catch (_) {} for (const t of progressTimers.values()) clearInterval(t); progressTimers.clear(); });
    const applyTaskToRows = (task) => {
      const elapsed = task && task.created_at ? durationText(Math.max(0, (task.status === "running" ? Date.now() : Number(task.finished_at || Date.now())) - Number(task.created_at))) : "";
      for (const st of task.steps || []) {
        if (st.status === "running") {
          const base = st.detail && st.detail !== "进行中…" ? st.detail : "正在处理…";
          setState(st.id, base + (elapsed && task.status === "running" ? " · 已用时 " + elapsed : ""));
        }
        else if (st.status === "pending") setState(st.id, "排队等待更新…");
        else if (st.status === "cancelled") setState(st.id, "已停止，未执行");
        else if (st.status === "ok") setState(st.id, "已更新：" + (st.detail || "升级完成"));
        else if (st.status === "error") setState(st.id, "失败：" + shortMsg(st.detail || "升级失败"));
      }
    };
    const watchTask = (taskId) => {
      stopTaskWatch(); activeTaskId = taskId;
      // 任务完成后只处理一次：防止定时器还在跑时反复弹结果弹窗、刷提示和写错误日志。
      let finished = false;
      const tick = async () => {
        if (finished || activeTaskId !== taskId) return;
        let out; try { out = await invoke("list_tasks"); } catch (_) { return; }
        const task = out && out.ok && (out.tasks || []).find((t) => t.id === taskId); if (!task) return;
        activeTask = task; applyTaskToRows(task);
        if (task.status === "running") { const wasBusy = busy; busy = true; setTopMeta("后台更新中：" + String(task.progress || 0) + "% · 第 " + Math.min(task.current || 1, task.total || 1) + "/" + (task.total || 1) + " 个"); if (!wasBusy) paint(); else renderCallout(); return; }
        finished = true; activeTaskId = null;
        busy = false; activeTask = null; stopTaskWatch();
        const results = (task.steps || []).map((st) => { const it = readyItems.find((x) => x.id === st.id); return { program: (it && it.program) || st.name || st.id, ok: st.status === "ok", cancelled: st.status === "cancelled", message: st.detail || "" }; });
        for (const st of task.steps || []) { if (st.status === "ok") { const ix = readyItems.findIndex((x) => x.id === st.id); if (ix >= 0) { const rid = readyItems[ix].id; readyItems[ix].done = true; readyItems.splice(ix, 1); selected.delete(rid); if (selectedDetail === rid) selectedDetail = null; } } }
        setTopMeta(readyItems.length + " 个待升级");
        const okCount = results.filter((x) => x.ok).length, failCount = results.filter((x) => !x.ok && !x.cancelled).length, cancelCount = results.filter((x) => x.cancelled).length;
        const okNames = results.filter((x) => x.ok).map((x) => x.program).filter(Boolean);
        const stopped = task.status === "cancelled" || cancelCount > 0;
        summary = stopped
          ? ("已停止更新：成功 " + okCount + " 个" + (failCount ? "，失败 " + failCount + " 个" : "") + "，未执行 " + cancelCount + " 个")
          : (failCount
            ? ("更新完成：成功 " + okCount + " 个，失败 " + failCount + " 个")
            : (okCount === 1 && okNames[0] ? (okNames[0] + " 更新成功") : (okCount + " 个软件更新成功")));
        lastResults = results; paint();
        toast(failCount ? (summary + (okNames.length ? "：" + okNames.join("、") : "")) : summary, failCount > 0);
        showResultDialog(results, stopped ? "更新已停止" : "更新结果"); if (window.__sdTaskCenter && window.__sdTaskCenter.poll) window.__sdTaskCenter.poll();
      };
      tick(); taskTimer = setInterval(() => { if (!finished) tick(); }, 750);
    };
    const startBackendUpdate = async (targets, confirmText, confirmTitle, okText) => {
      if (busy) return;
      // 先立即弹出确认框，不等待任何 Winget 清单查询。
      const firstOk = await sdConfirm(confirmText, { title: confirmTitle, okText: okText });
      if (!firstOk) return;
      busy = true; paint();
      const hasWinget = targets.some((s) => s.__winget);
      let modes = {}, need = [];
      if (hasWinget) {
        setTopMeta("正在准备更新…");
        toast("正在检查 Winget 升级方式…");
        try { const pl = await planWingetTargets(targets); modes = pl.modes; need = pl.need; } catch (_) { modes = {}; need = []; }
        if (need.length) {
          const extra = "\n\n下面 " + need.length + " 个 Winget 条目不能直接静默升级，确认后由程序接着完成：\n" + describeNeed(need);
          const ok = await sdConfirm("继续前请确认这些升级方式" + extra, { title: confirmTitle || "更新确认", okText: okText || "开始更新" });
          if (!ok) { busy = false; setTopMeta(readyItems.length + " 个待升级"); paint(); return; }
        }
      }
      summary = ""; lastResults = []; activeTask = null; paint();
      try {
        const out = await invoke("start_update_batch", { items: taskItemsFor(targets, modes) });
        if (!out || !out.ok) { busy = false; setTopMeta(readyItems.length + " 个待升级"); toast((out && out.error) || "启动后台任务失败", true); paint(); return; }
        toast("已转入后台任务，切换页面不会中断"); watchTask(out.task_id);
      } catch (e) { busy = false; setTopMeta(readyItems.length + " 个待升级"); toast(String(e), true); paint(); }
    };
    const runSelected = async () => {
      if (busy) return;
      const targets = ordered.filter((s) => selected.has(s.id) && !s.done);
      if (!targets.length) { toast("没有选中待更新的程序", true); return; }
      const lines = targets.map((s, i) => (i + 1) + ". " + s.program + "  " + (s.local_version || "?") + " → " + s.latest_version).join("\n");
      await startBackendUpdate(targets, "按当前列表顺序一键更新 " + targets.length + " 个程序？\n\n" + lines + "\n\n将依次执行更新，单个失败不会中断后面的项目。任务会转到后台运行，切换页面可在标题栏任务图标查看进度。", "一键更新", "开始更新");
    };
    const runBtn = $("#up-run-selected", root); if (runBtn) runBtn.onclick = runSelected;
    paint();
    invoke("list_tasks").then((out) => { if (!out || !out.ok) return; const run = (out.tasks || []).find((t) => t.kind === "update" && t.status === "running" && (t.steps || []).some((st) => readyItems.some((s) => s.id === st.id))); if (run) { busy = true; watchTask(run.id); } }).catch(() => {});
  }

  async function renderUninstall() {
    const root = $(".page-inner");
    designLoadingShell("正在读取本机程序…", 8);
    const pr = resultError(await invoke("list_programs"), "程序清单读取失败");
    let progs = pr.items || [];
    root.innerHTML = PAGE_TEMPLATE;
    const nav = $(".n-uninstall .nav-count"); if (nav) nav.textContent = progs.length;
    setTopMeta("共 " + progs.length + " 个程序");
    const withUn = progs.filter((p) => (p.uninstall_string || "").trim() || p.provenance === "store").length;
    const traced = progs.filter((p) => p.traced).length;
    setStats(root, [String(withUn), String(traced), String(progs.length - traced), "—"], ["走 MSI / Windows Installer / 厂商 setup", "安装前后快照，残留判定最准", "只能靠规则推测残留，默认不勾选", "隔离区可从历史恢复"]);
    let pendingTarget = null; try { const raw = sessionStorage.getItem("sd_uninstall_target"); if (raw) { sessionStorage.removeItem("sd_uninstall_target"); pendingTarget = JSON.parse(raw); } } catch (_) {}
    const hashId = decodeURIComponent((location.hash || "").replace(/^#/, ""));
    const wantedId = (pendingTarget && pendingTarget.id) || hashId; const wantedName = (pendingTarget && pendingTarget.name) || "";
    let filter = "all", query = "", activeId = (progs.find((p) => p.id === wantedId) || progs.find((p) => wantedName && p.name === wantedName) || null)?.id || null, residualItems = [];
    let pendingScroll = !!(wantedId || wantedName);
    const chipsEl = $(".toolbar .chips", root); const list = $(".library .soft-list", root); const detail = $(".library .detail", root); const ltb = $(".library .list-toolbar", root);
    const paintChips = () => { if (!chipsEl) return; const defs = [["all", "全部", progs.length], ["uninstall", "有卸载器", withUn], ["traced", "已追踪", traced], ["untraced", "未追踪", progs.length - traced]]; chipsEl.innerHTML = defs.map(([k, l, n]) => '<button class="chip' + (filter === k ? " is-on" : "") + '" data-un-chip="' + k + '" type="button">' + l + '<span class="count">' + n + '</span></button>').join(""); };
    const showDetail = async (p) => {
      if (!detail) return;
      if (!p) { detail.innerHTML = emptyHtml("没有可列出的程序", "注册表和安装登记里暂时没有程序。"); return; }
      detail.innerHTML = '<div class="detail-head"><div class="detail-id"><span class="detail-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-trash"></use></svg></span><div><h2 class="detail-name">' + esc(p.name) + '</h2><p class="detail-pub">' + esc(p.publisher || "未登记发布者") + ' · ' + esc(p.version || "—") + '</p><div class="detail-tags">' + provTag(p) + '<span class="tag ' + ((p.uninstall_string || "").trim() ? "tag-ok" : "tag-warn") + '">' + ((p.uninstall_string || "").trim() ? "有卸载命令" : "没有登记卸载器") + '</span></div></div></div><div class="detail-actions"><button class="btn btn-sm" data-un-scan="' + esc(p.id) + '" type="button">扫描残留</button>' + (((p.uninstall_string || "").trim() || p.provenance === "store") ? '<button class="btn btn-danger" data-un-run="' + esc(p.id) + '" type="button"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-trash"></use></svg><span>卸载</span></button>' : '') + '</div></div><div class="detail-body"><div class="block-title">登记信息</div><dl class="kv"><dt>安装目录</dt><dd><span class="mono" style="overflow-wrap:anywhere">' + esc(p.install_location || "未登记") + '</span></dd><dt>卸载命令</dt><dd><span class="mono" style="overflow-wrap:anywhere">' + esc(p.uninstall_string || "未登记") + '</span></dd><dt>注册表项</dt><dd><span class="mono" style="overflow-wrap:anywhere">' + esc((p.registry_key || "未登记").replace(/^.*::/, "")) + '</span></dd></dl><div class="block-title">残留检查</div><div class="sd-un-residuals small muted">选择「扫描残留」检查追踪记录与登记路径。</div></div>';
      const sb = $("[data-un-scan]", detail); if (sb) sb.onclick = () => scan(p.id, p);
      const rb = $("[data-un-run]", detail); if (rb) rb.onclick = () => doUninstall(p);
    };
    const paintResiduals = (box, p, items) => {
      residualItems = items;
      box.innerHTML = items.map((x) => { const can = x.kind === "file" || x.kind === "dir"; const conf = x.confidence === "traced" ? "追踪记录" : x.confidence === "derived" ? "登记路径" : "规则推测"; return '<label class="tree-row tree-l1" style="display:flex;gap:8px;align-items:flex-start;padding:6px 0"><input type="checkbox" data-res="' + esc(x.id) + '" ' + (x.checked && x.confidence !== "guessed" && can ? "checked" : "") + ' ' + (!can ? "disabled" : "") + '><span style="flex:1;min-width:0"><strong>' + esc(conf) + '</strong> · ' + esc(x.kind) + ' · ' + esc(x.reason) + '<span class="mono" style="display:block;overflow-wrap:anywhere">' + esc(x.path) + '</span></span><span class="mono small">' + human(x.size) + '</span></label>'; }).join("") || '<p class="small muted">没有发现这个程序的残留文件或登记项。</p>';
      if (items.some((x) => (x.kind === "file" || x.kind === "dir") && x.checked && x.confidence !== "guessed")) box.insertAdjacentHTML("beforeend", '<div class="inline mt-2"><button class="btn btn-sm btn-danger" id="res-clean" type="button">清理选中的文件残留</button></div>');
      const clean = $("#res-clean", root);
      if (clean) clean.onclick = async () => {
        const ids = $$("[data-res]:checked", root).map((x) => x.dataset.res);
        if (!ids.length) return toast("没有选中可清理的残留", true);
        if (!(await sdConfirm("把选中的文件/目录移入隔离区？历史里会保留恢复记录。", { title: "清理残留" }))) return;
        clean.disabled = true;
        try { const out = await invoke("cleanup_residuals_detached", { program: p, ids }); toast(out.ok ? "已隔离 " + out.cleaned.length + " 项" : (out.error || "清理失败"), !out.ok); if (out.ok) await scan(p.id, p); } catch (e) { toast(String(e), true); } finally { clean.disabled = false; }
      };
    };
    const scan = async (id, target) => {
      const p = target || progs.find((x) => x.id === id); const box = $(".sd-un-residuals", root); if (!box || !p) return;
      box.innerHTML = skeletonListHtml("正在深度扫描 " + p.name + " 的残留…", 3);
      try {
        const rr = await invoke("scan_residuals_detached", { program: p }); if (!rr.ok) throw new Error(rr.error || "扫描失败");
        paintResiduals(box, p, rr.items || []);
      } catch (e) { box.innerHTML = '<span class="muted">残留扫描失败：' + esc(String(e)) + '</span>'; }
    };
    const doUninstall = async (p) => {
      if (!(await sdConfirm("卸载 " + p.name + "？\n会先关闭占用该目录的进程并调用程序登记的卸载器，卸载完成后自动刷新列表并深度扫描残留，是否成功以退出码和实际残留为准。", { title: "卸载程序", danger: true, okText: "开始卸载" }))) return;
      $$("[data-un-run]", root).forEach((b) => { b.disabled = true; });
      const hBtns = $$(".page-heading .heading-actions .btn", root); if (hBtns[1]) hBtns[1].disabled = true;
      const preBox = $(".sd-un-residuals", root); if (preBox) preBox.innerHTML = '<span class="muted">正在调用官方卸载器，请稍候…卸载完成后会自动刷新列表并深度扫描残留。</span>';
      toast("正在卸载 " + p.name + "…");
      try {
        const rr = await invoke("run_uninstall", { programId: p.id, silent: true });
        const ok = rr.ok && (rr.code === 0 || rr.code === 3010 || rr.code === 1641);
        toast(ok ? "卸载完成，正在刷新列表并深度扫描残留…" : ("卸载返回 " + (rr.code == null ? "失败" : rr.code)), !ok);
        try { const fresh = await invoke("list_programs"); if (fresh && fresh.ok) { progs = fresh.items || []; const nav2 = $(".n-uninstall .nav-count"); if (nav2) nav2.textContent = progs.length; setTopMeta("共 " + progs.length + " 个程序"); } } catch (_) {}
        render();
        if (list) list.querySelectorAll(".soft.is-active").forEach((row) => row.classList.remove("is-active"));
        if (detail) {
          detail.innerHTML = '<div class="detail-head"><div class="detail-id"><span class="detail-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-trash"></use></svg></span><div><h2 class="detail-name">' + esc(p.name) + '</h2><p class="detail-pub">' + esc(p.publisher || "未登记发布者") + ' · ' + esc(p.version || "—") + '</p><div class="detail-tags"><span class="tag ' + (ok ? "tag-ok" : "tag-warn") + '">' + (ok ? "已卸载" : "卸载未确认完成") + '</span><span class="tag">卸载后深度扫描</span></div></div></div></div><div class="detail-body"><div class="block-title">残留与深度清理</div><div class="sd-un-residuals small muted">正在深度扫描残留…</div></div>';
        }
        if (ok && rr.scan_residual !== false) await scan(p.id, p);
        else { const box2 = $(".sd-un-residuals", root); if (box2) box2.innerHTML = '<span class="muted">已关闭或未完成自动残留扫描；可在设置里开启卸载后自动扫描残留。</span>'; }
      } catch (e) { toast(String(e), true); }
      finally { $$("[data-un-run]", root).forEach((b) => { b.disabled = false; }); const hb = $$(".page-heading .heading-actions .btn", root); if (hb[1]) hb[1].disabled = false; }
    };
    const render = () => {
      const visible = progs.filter((p) => { const has = !!(p.uninstall_string || "").trim() || p.provenance === "store"; if (filter === "uninstall" && !has) return false; if (filter === "traced" && !p.traced) return false; if (filter === "untraced" && p.traced) return false; if (query && !(String(p.name || "") + " " + String(p.publisher || "") + " " + String(p.install_location || "")).toLowerCase().includes(query)) return false; return true; });
      if (list) list.innerHTML = visible.slice(0, 150).map((p) => rowSoft(p, p.id === activeId, null)).join("") || emptyHtml("没有匹配的程序", "换个筛选条件或清空搜索。");
      if (ltb) ltb.innerHTML = '<span>共 <strong>' + progs.length + '</strong> 个程序，显示 <strong>' + visible.length + '</strong> 个</span><span class="inline"><span class="muted">按名称排序</span></span>';
      if (!activeId || !visible.some((p) => p.id === activeId)) activeId = visible[0] ? visible[0].id : null;
      showDetail(visible.find((p) => p.id === activeId) || null);
      if (pendingScroll) {
        pendingScroll = false;
        const row = list && list.querySelector(".soft.is-active");
        if (row && typeof row.scrollIntoView === "function") setTimeout(() => { try { row.scrollIntoView({ block: "center", behavior: "smooth" }); } catch (_) { row.scrollIntoView(); } }, 0);
      }
    };
    const search = $(".toolbar .search input", root); if (search) search.oninput = () => { query = search.value.trim().toLowerCase(); render(); };
    paintChips(); if (chipsEl) chipsEl.onclick = (e) => { const b = e.target.closest("[data-un-chip]"); if (!b) return; filter = b.dataset.unChip; paintChips(); render(); };
    if (list) list.onclick = (e) => { const row = e.target.closest(".soft"); if (!row) return; activeId = row.dataset.id; render(); };
    const acts = $$(".page-heading .heading-actions .btn", root);
    if (acts[0]) acts[0].onclick = () => { const p = progs.find((x) => x.id === activeId); if (p) scan(p.id); };
    if (acts[1]) acts[1].onclick = () => { const p = progs.find((x) => x.id === activeId); if (p) doUninstall(p); };
    const tbtns = $$(".toolbar .toolbar-right .icon-btn", root); if (tbtns[0]) tbtns[0].onclick = () => goPage("history.html");
    render();
  }

  async function bindCapturePanel(root, onTraces, onViewTrace) {
    const input = $("#cap-path", root); const st = $("#cap-status", root); const go = $("#cap-go", root); const wrap = $("#cap-list", root);
    if (!wrap || !st || !go) return;
    bindDraftInput(input, "capture.path");
    const pick = $("#cap-pick", root);
    if (pick) pick.onclick = async () => {
      try {
        const picked = await invoke("pick_installer_file", { current: input ? input.value.trim() : "" });
        if (picked && input) { input.value = picked; input.dispatchEvent(new Event("input", { bubbles: true })); input.dispatchEvent(new Event("change", { bubbles: true })); }
      } catch (e) { toast(String(e), true); }
    };
    const traces = async () => {
      wrap.innerHTML = skeletonListHtml("正在读取追踪记录…", 3);
      try { const rr = await invoke("list_traces"); const arr = (rr && rr.items) || [];
        if (typeof onTraces === "function") { try { onTraces(arr); } catch (_) {} }
        wrap.innerHTML = arr.map((t) => { const name = String(t.installer || "").split(/[\\/]/).pop(); const when = t.created ? new Date(t.created * 1000).toLocaleString() : "—"; return '<div class="trace-row"><span class="log-i is-ok"><svg class="icon"><use href="icons.svg#ic-check"></use></svg></span><span class="trace-main"><strong>' + esc(name) + '</strong><span class="small muted" style="display:block">' + esc(when) + ' · ' + ((t.events && t.events.length) || 0) + ' 条变化 · ' + esc(t.note || "") + '</span></span><button class="btn btn-sm" data-trace="' + esc(t.id) + '" type="button">查看清单</button></div>'; }).join("") || emptyHtml("还没有追踪记录", "录制一次安装后，新增、改写和删除项会出现在这里。");
        $$("[data-trace]", wrap).forEach((b) => { b.onclick = async () => {
          if (typeof onViewTrace === "function") { await onViewTrace(b.dataset.trace); return; }
          try { const rr = await invoke("load_trace", { id: b.dataset.trace }); if (!rr || !rr.ok) return toast((rr && rr.error) || "读取失败", true); st.innerHTML = '<div class="small muted" style="padding:8px 0">追踪 ' + esc(rr.trace.id) + ' · ' + (rr.trace.events || []).length + ' 条事件</div><pre style="white-space:pre-wrap;overflow-wrap:anywhere;font-size:12px;max-height:280px;overflow:auto">' + esc(JSON.stringify(rr.trace.events || [], null, 2)) + '</pre>'; } catch (e) { toast(String(e), true); }
        }; });
      } catch (e) { wrap.innerHTML = emptyHtml("追踪记录读取失败", String(e)); }
    };
    go.onclick = async () => {
      const path = input && input.value.trim(); if (!path) return toast("先填写本地安装程序的完整路径", true);
      if (!(await sdConfirm("将运行所选安装程序，并在安装前后拍快照比对。安装程序由子进程托管，录制期间不要同时运行其他安装器。继续吗？", { title: "捕获安装", okText: "开始录制" }))) return;
      try { const res = await runTrackedCapture(path, st, go); if (!res || (res.ok === false && res.error)) throw new Error((res && res.error) || "捕获失败"); st.innerHTML = emptyHtml("捕获完成", (res.events.length || 0) + " 条变化 · 安装包 SHA-256 已记录 · " + (res.note || "")); toast("追踪记录已保存"); await traces(); }
      catch (e) { st.innerHTML = emptyHtml("捕获没有完成", String(e)); toast("捕获没有完成", true); }
    };
    if (input) input.onkeydown = (e) => { if (e.key === "Enter") { e.preventDefault(); go.click(); } };
    await traces();
  }

  async function renderRepoPage(mode) {
    const isInstall = mode !== "repo";
    const root = $(".page-inner");
    designLoadingShell("正在读取安装包仓库…", 5);
    const rr = resultError(await invoke("index_repo"), "仓库读取失败");
    const items = rr.items || [];
    let centerTraces = [];
    if (isInstall) { try { const tr = await invoke("list_traces"); centerTraces = (tr && tr.items) || []; } catch (_) { centerTraces = []; } }
    root.innerHTML = PAGE_TEMPLATE;
    setTopMeta("仓库里有 " + items.length + " 个安装包" + (isInstall ? " · " + centerTraces.length + " 条追踪记录" : ""));
    const total = items.reduce((a, it) => a + Number(it.size || 0), 0);
    let sigs = {};
    let activeFile = items[0] ? items[0].file : null;
    const nav = $(".n-install .nav-count", root) || $(".n-installers .nav-count", root);
    if (nav) nav.textContent = items.length;
    const switchRepoMode = (next) => { try { history.replaceState(null, "", next === "repo" ? (location.pathname + location.search + "#repo") : (location.pathname + location.search)); } catch (_) {} renderRepoPage(next); };
    $$("#repo-tabs [data-repo-tab]", root).forEach((b) => {
      const on = (b.dataset.repoTab === "repo") === (!isInstall);
      b.classList.toggle("is-on", on);
      b.setAttribute("aria-selected", on ? "true" : "false");
      b.onclick = () => switchRepoMode(b.dataset.repoTab === "repo" ? "repo" : "install");
    });
    const iv = $("#repo-install-view", root), rv = $("#repo-repo-view", root);
    if (iv) iv.hidden = !isInstall;
    if (rv) rv.hidden = isInstall;
    const actImport = $("#repo-import", root), actVerify = $("#repo-verify", root), actClear = $("#repo-clear", root), actCapture = $("#install-capture", root);
    if (actImport) actImport.style.display = "";
    if (actVerify) actVerify.style.display = isInstall ? "none" : "";
    if (actClear) actClear.style.display = isInstall ? "none" : "";
    if (actCapture) actCapture.style.display = isInstall ? "" : "none";
    const importPkg = async () => { const path = await sdPrompt("输入要导入的安装包完整路径：", "", { title: "导入安装包", okText: "导入" }); if (!path) return; try { const r = await invoke("import_repo", { path }); toast(r.ok ? "已导入 " + r.item.file : (r.error || "导入失败"), !r.ok); if (r.ok) reloadFresh(); } catch (e) { toast(String(e), true); } };
    const prune = async () => { const txt = await sdPrompt("每个程序保留最近几个版本？当前正在安装的版本会保留。", "3", { title: "清理旧版本" }); if (txt == null) return; const keep = Number(txt); if (!Number.isInteger(keep) || keep < 1 || keep > 20) return toast("保留数量应为 1 到 20 的整数", true); if (!(await sdConfirm("将清理超出保留数量的旧安装包，确定继续？", { title: "清理旧版本" }))) return; try { const r = await invoke("prune_repo", { keep }); toast(r.ok ? "移出 " + r.removed.length + " 个旧版本，保留 " + r.retained.length + " 个" : (r.error || "清理失败"), !r.ok); if (r.ok) reloadFresh(); } catch (e) { toast(String(e), true); } };
    const reinstall = async (file) => { const info = await invoke("app_info"); const path = (info.repo_dir || "").replace(/[\\/]+$/, "") + "\\" + file; if (!(await sdConfirm("运行 " + file + " 并捕获安装前后变化？", { title: "带追踪安装" }))) return; toast("正在录制安装，请在安装器里完成操作…"); const bar = document.createElement("div"); bar.className = "panel"; bar.style.marginTop = "10px"; const host = $("#repo-progress", root) || root; host.appendChild(bar); const r = await runTrackedCapture(path, bar, null); toast(r && r.id ? "安装完成，追踪已保存" : ((r && r.error) || "未完成"), !(r && r.id)); if (r && r.id) setTimeout(() => reloadFresh(), 800); };
    if (isInstall) {
      const paintInstallStats = (arr) => {
        const list = (arr || centerTraces || []).slice().sort((a, b) => Number(b.created || 0) - Number(a.created || 0));
        centerTraces = list;
        const latest = list[0];
        let recent = "—", recentFoot = "还没有安装追踪记录";
        if (latest) {
          const d = new Date(Number(latest.created || 0) * 1000);
          const pad = (n) => String(n).padStart(2, "0");
          recent = pad(d.getMonth() + 1) + "-" + pad(d.getDate()) + " " + pad(d.getHours()) + ":" + pad(d.getMinutes());
          const installer = String(latest.installer || "未知安装程序").split(/[\\/]/).pop();
          recentFoot = installer + " · " + ((latest.events && latest.events.length) || 0) + " 条变化";
        }
        setStats(root, [String(items.length), "开启", String(list.length), recent], [
          "本地仓库中可安装、可重装的包",
          "拍快照 → 安装 → 比对 → 写入追踪",
          "安装与自动更新都会记入追踪",
          recentFoot
        ]);
      };
      paintInstallStats(centerTraces);
      const openTraceDialog = async (id) => {
        try {
          const rr = await invoke("load_trace", { id });
          if (!rr || !rr.ok) return toast((rr && rr.error) || "读取失败", true);
          const tr = rr.trace || {}; const ev = tr.events || [];
          const when = tr.created ? new Date(Number(tr.created) * 1000).toLocaleString() : "—";
          const html = '<div class="small muted" style="margin-bottom:8px">' + esc(when) + ' · ' + ev.length + ' 条事件' + (tr.installer ? ' · ' + esc(String(tr.installer).split(/[\\/]/).pop()) : '') + (tr.note ? ' · ' + esc(tr.note) : '') + '</div>'
            + '<pre style="white-space:pre-wrap;overflow-wrap:anywhere;font-size:12px;max-height:380px;overflow:auto;margin:0">' + esc(JSON.stringify(ev, null, 2)) + '</pre>';
          sdShowModal({ id: "sd-trace-modal", title: "追踪记录 · " + (tr.id || id), width: "min(760px,100%)", html, actions: '<button class="btn btn-sm" type="button" data-sd-modal-close>关闭</button>' });
        } catch (e) { toast(String(e), true); }
      };
      const paintTraces = () => {
        const wrap = $("#install-traces-body", root); if (!wrap) return;
        const list = (centerTraces || []).slice().sort((a, b) => Number(b.created || 0) - Number(a.created || 0)).slice(0, 4);
        if (!list.length) { wrap.innerHTML = '<div class="small muted" style="padding:4px 0">还没有追踪记录。带追踪安装或捕获一次安装后会出现在这里。</div>'; return; }
        wrap.innerHTML = list.map((t) => '<div class="detect-row" style="padding:8px 0"><span class="detect-ico is-signal" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-history"></use></svg></span><div class="detect-main"><div class="detect-name" style="font-size:12px">' + esc(String(t.installer || "安装").split(/[\\/]/).pop()) + '</div><div class="detect-path">' + esc(t.note || (((t.events || []).length) + " 条变化")) + '</div></div><div class="detect-side"><button class="btn btn-sm btn-quiet" data-trace="' + esc(t.id) + '" type="button">查看</button></div></div>').join("");
        $$("[data-trace]", wrap).forEach((b) => { b.onclick = () => openTraceDialog(b.dataset.trace); });
      };
      const openCaptureDialog = () => {
        const ref = sdShowModal({ id: "sd-capture-modal", title: "捕获安装", width: "min(760px,100%)",
          html: '<div class="inline" style="flex-wrap:wrap;margin-bottom:10px"><input id="cap-path" class="input code-field" style="flex:1;min-width:220px" placeholder="本地安装程序完整路径，例如 D:\\Downloads\\AppSetup.exe" spellcheck="false"><button id="cap-pick" class="btn btn-sm" type="button"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-folder"></use></svg><span>选择文件</span></button><button id="cap-go" class="btn btn-sm btn-signal" type="button">开始录制</button></div><div id="cap-status" class="small muted">选择任意本地安装程序，录制安装前后变化；追踪记录保存在本机。</div><div id="cap-list" style="margin-top:10px"></div>',
          actions: '<button class="btn btn-sm" type="button" data-sd-modal-close>关闭</button>' });
        bindCapturePanel(ref.mask, paintInstallStats, (id) => openTraceDialog(id));
      };
      let selectedFile = items[0] ? items[0].file : null;
      let instQuery = "";
      const headingActions = $(".page-heading .heading-actions", root);
      if (headingActions) {
        headingActions.innerHTML = '<button class="btn" type="button" id="install-import"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-folder"></use></svg><span>导入安装包</span></button><button class="btn" type="button" id="install-capture"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-scan"></use></svg><span>捕获安装</span></button>';
        const ib = $("#install-import", root); if (ib) ib.onclick = importPkg;
        const cb = $("#install-capture", root); if (cb) cb.onclick = openCaptureDialog;
      }
      const w = $(".wizard", root);
      const left = w ? w.children[0] : null; const right = w ? w.children[1] : null;
      if (left) {
        const panel = $(".panel", left);
        if (panel) panel.innerHTML = '<div class="panel-head"><h2>仓库里的包</h2><span class="small muted">共 ' + items.length + ' 个 · 点击一行选中</span></div><div class="panel-body" style="max-height:none"><div style="padding:12px 14px 10px"><div class="search" style="max-width:none;min-width:0;width:100%"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-search"></use></svg><input id="install-search" type="search" placeholder="按名称、版本或文件名搜索安装包" aria-label="搜索安装包"></div></div><div id="install-package-body"></div></div><div class="panel-foot"><span class="small muted">带追踪安装：拍快照 → 安装 → 比对并写入追踪记录</span><button class="link-btn" type="button" id="install-go-repo">去仓库管理<svg class="icon icon-xs" aria-hidden="true"><use href="icons.svg#ic-arrow-right"></use></svg></button></div>';
      }
      const goRepo = $("#install-go-repo", root); if (goRepo) goRepo.onclick = () => switchRepoMode("repo");
      if (right) {
        right.innerHTML = '<section class="card" id="install-plan-card"></section>'
          + '<section class="card"><div class="card-head"><h2>安装时要做的事</h2><span class="card-note">每一项都写日志</span></div><div class="card-body"><div class="checkline"><span class="box is-on"><svg class="icon"><use href="icons.svg#ic-check"></use></svg></span><span>录制安装追踪<span class="hint">拍快照 → 装 → 比对，写入一条追踪记录</span></span></div><div class="checkline"><span class="box is-on"><svg class="icon"><use href="icons.svg#ic-check"></use></svg></span><span>安装包来自本地仓库，已记录 SHA-256</span></div><div class="checkline"><span class="box is-on"><svg class="icon"><use href="icons.svg#ic-check"></use></svg></span><span>安装包留一份进本地仓库，重装不用再下载</span></div><div class="checkline"><span class="box"><svg class="icon"><use href="icons.svg#ic-check"></use></svg></span><span>捕获记录可随时回放与导出</span></div></div></section>'
          + '<section class="card" id="install-traces-card"><div class="card-head"><h2>最近追踪</h2><span class="card-note">安装与自动更新</span></div><div class="card-body" id="install-traces-body"></div></section>';
      }
      const paintCenter = () => {
        const body = $("#install-package-body", root);
        const vis = items.filter((it) => !instQuery || (String(it.program || "") + " " + String(it.version || "") + " " + String(it.file || "")).toLowerCase().includes(instQuery));
        if (!vis.some((x) => x.file === selectedFile)) selectedFile = vis[0] ? vis[0].file : null;
        if (body) {
          body.innerHTML = vis.map((it) => '<div class="detect-row' + (it.file === selectedFile ? " is-active" : "") + '" data-repo-item="' + esc(it.file) + '"><span class="detect-ico is-signal" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-file"></use></svg></span><div class="detect-main"><div class="detect-name">' + esc(it.program) + ' <span class="tag tag-ok">仓库就绪</span><span class="tag tag-muted">' + esc(it.version || "未识别") + '</span></div><div class="detect-path">' + esc(it.file) + ' · ' + human(it.size) + ' · 已入库</div><div class="small muted mono" style="overflow-wrap:anywhere">SHA-256 ' + esc(it.sha256 || "") + '</div></div><div class="detect-side"><span class="version-chip">' + esc(it.version || "—") + '</span><button class="btn btn-sm btn-signal" data-reinstall="' + esc(it.file) + '" type="button">带追踪安装</button></div></div>').join("") || (items.length ? emptyHtml("没有匹配的安装包", "换个关键词或清空搜索。") : emptyHtml("仓库还是空的", "点右上角「选本地安装包」把真实存在的安装文件复制进仓库。"));
          $$("[data-reinstall]", body).forEach((b) => { b.onclick = (e) => { e.stopPropagation(); selectedFile = b.dataset.reinstall; paintCenter(); reinstall(b.dataset.reinstall); }; });
          body.onclick = (e) => { const row = e.target.closest("[data-repo-item]"); if (!row || e.target.closest("button")) return; selectedFile = row.dataset.repoItem; paintCenter(); };
        }
        if (right) {
          const it = vis.find((x) => x.file === selectedFile) || vis[0] || null;
          const planCard = $("#install-plan-card", right);
          if (planCard) {
            planCard.innerHTML = '<div class="card-head"><h2>这次怎么装</h2><span class="card-note">' + esc(it ? it.program : "未选择安装包") + '</span></div><div class="card-body">' + (it ? '<dl class="kv"><dt>安装包</dt><dd class="mono" style="overflow-wrap:anywhere">' + esc(it.file) + '</dd><dt>版本</dt><dd>' + esc(it.version || "未识别") + '</dd><dt>大小</dt><dd>' + human(it.size) + '</dd><dt>SHA-256</dt><dd class="mono" style="overflow-wrap:anywhere">' + esc(it.sha256 || "") + '</dd><dt>安装方式</dt><dd>带追踪安装：安装前后各拍快照并比对，失败按记录回滚</dd></dl><div class="inline mt-2"><button class="btn btn-signal" id="install-selected-go" type="button"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-play"></use></svg><span>带追踪安装选中包</span></button></div>' : '<p class="small muted">先在左侧选中一个待安装的包。</p>') + '</div>';
            const go = $("#install-selected-go", planCard); if (go && it) go.onclick = () => reinstall(it.file);
          }
        }
      };
      const instSearch = $("#install-search", root); if (instSearch) instSearch.oninput = () => { instQuery = instSearch.value.trim().toLowerCase(); paintCenter(); };
      paintCenter();
      paintTraces();
      return;
    }
    const repoLabels = $$(".stats .stat-label", root);
    const repoLabelHtml = [
      '<svg class="icon" aria-hidden="true"><use href="icons.svg#ic-database"></use></svg>仓库安装包',
      '<svg class="icon" aria-hidden="true"><use href="icons.svg#ic-database"></use></svg>仓库占用',
      '<svg class="icon" aria-hidden="true"><use href="icons.svg#ic-shield"></use></svg>签名校验',
      '<svg class="icon" aria-hidden="true"><use href="icons.svg#ic-history"></use></svg>可重装'
    ];
    repoLabels.forEach((el, i) => { if (repoLabelHtml[i]) el.innerHTML = repoLabelHtml[i]; });
    setStats(root, [String(items.length), human(total), "—", String(items.length)], ["共 " + items.length + " 个安装包", "断网也能重装", "点「校验全部」检查哈希与 Windows 签名", "按保留策略清理旧版本"]);
    if (actImport) actImport.onclick = importPkg;
    if (actVerify) actVerify.onclick = async () => { actVerify.disabled = true; try { const r = await invoke("verify_repo"); if (!r || !r.ok) throw new Error((r && r.error) || "校验失败"); sigs = {}; for (const it of r.items || []) sigs[it.file] = it; toast("已校验 " + (r.items || []).length + " 个安装包"); paint(); } catch (e) { toast(String(e), true); } finally { actVerify.disabled = false; } };
    if (actClear) actClear.onclick = async () => {
      if (!items.length) return toast("仓库里没有安装包可清理");
      const totalText = human(total);
      if (!(await sdConfirm("清理全部安装包？\n将删除仓库里的 " + items.length + " 个安装包（" + totalText + "），删除后无法恢复。\n历史回滚、断网重装和带追踪重装会需要重新下载或导入安装包。", { title: "清理全部安装包", danger: true, okText: "全部清理" }))) return;
      actClear.disabled = true; toast("正在清理全部安装包…");
      try {
        const r = await invoke("clear_repo");
        if (r && (r.removed || []).length) {
          toast("已清理 " + r.removed.length + " 个安装包，释放 " + human(r.freed || 0) + ((r.failed && r.failed.length) ? "；" + r.failed.length + " 个失败：" + r.failed.join("；") : ""), !!(r.failed && r.failed.length));
          setTimeout(() => reloadFresh(), 600);
        } else { toast((r && r.error) || "没有可清理的安装包", !(r && r.ok)); }
      } catch (e) { toast(String(e), true); } finally { actClear.disabled = false; }
    };

    const lib = $(".library", root); const libSoft = $(".library .soft-list", lib); const detail = $(".library .detail", lib); const ltb = $(".library .list-toolbar", lib);
    const renderDetail = () => { if (!detail) return; const it = items.find((x) => x.file === activeFile) || items[0]; if (!it) { detail.innerHTML = emptyHtml("还没有安装包", "先导入一个安装包。"); return; } const sig = sigs[it.file]; detail.innerHTML = '<div class="detail-head"><div class="detail-id"><span class="detail-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-file"></use></svg></span><div><h2 class="detail-name">' + esc(it.program) + '</h2><p class="detail-pub">' + esc(it.file) + ' · ' + human(it.size) + '</p><div class="detail-tags"><span class="tag ' + (sig && sig.signed ? "tag-ok" : "tag-muted") + '">' + (sig ? (sig.signed ? "签名有效" : "签名 " + esc(sig.signature_status)) : "尚未校验签名") + '</span><span class="tag tag-muted">' + esc(it.version || "未识别版本") + '</span></div></div></div><div class="detail-actions"><button class="btn btn-signal" data-reinstall="' + esc(it.file) + '" type="button"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-play"></use></svg><span>带追踪重装</span></button></div></div><div class="detail-body"><div class="block-title">安装包信息</div><dl class="kv"><dt>文件名</dt><dd class="mono" style="overflow-wrap:anywhere">' + esc(it.file) + '</dd><dt>版本</dt><dd>' + esc(it.version || "未识别") + '</dd><dt>大小</dt><dd>' + human(it.size) + '</dd><dt>来源</dt><dd>' + esc(it.source || "本地仓库") + '</dd><dt>SHA-256</dt><dd class="mono" style="overflow-wrap:anywhere">' + esc(it.sha256 || "") + '</dd></dl></div>'; const b = $("[data-reinstall]", detail); if (b) b.onclick = () => reinstall(it.file); };
    const paint = () => { if (libSoft) libSoft.innerHTML = items.map((it) => { const sig = sigs[it.file]; const sigText = sig ? (sig.signed ? "签名有效" : "签名 " + esc(sig.signature_status)) : "尚未校验"; return '<article class="soft' + (it.file === activeFile ? " is-active" : "") + '" data-repo-file="' + esc(it.file) + '"><span class="soft-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-file"></use></svg></span><div class="soft-main"><div class="soft-title"><span class="soft-name">' + esc(it.program) + '</span><span class="tag ' + (sig ? (sig.signed ? "tag-ok" : "tag-warn") : "tag-muted") + '">' + sigText + '</span></div><div class="soft-sub"><span class="mono">' + esc(it.file) + '</span><span class="dot"></span><span>' + human(it.size) + '</span><span class="dot"></span><span>版本 ' + esc(it.version || "未识别") + '</span></div></div><div class="soft-side"><span class="version-chip">' + esc(it.version || "—") + '</span></div><svg class="soft-caret icon" aria-hidden="true"><use href="icons.svg#ic-chevron-right"></use></svg></article>'; }).join("") || emptyHtml("仓库还是空的", "点右上角「导入安装包」把真实存在的安装文件复制进仓库。"); if (ltb) ltb.innerHTML = '<span>全部安装包 <strong>' + items.length + '</strong> 个</span><span class="inline"><button class="btn btn-sm btn-quiet" id="repo-prune" type="button">清理旧版本</button></span>'; const pb = $("#repo-prune", root); if (pb) pb.onclick = prune; renderDetail(); };
    if (libSoft) libSoft.onclick = (e) => { const row = e.target.closest("[data-repo-file]"); if (!row) return; activeFile = row.dataset.repoFile; paint(); };
    const search = $(".toolbar .search input", root); const chips = $(".toolbar .chips", root); if (chips) chips.innerHTML = '<button class="chip is-on" type="button">全部<span class="count">' + items.length + '</span></button>'; if (search) search.oninput = () => { const q = search.value.trim().toLowerCase(); $$("[data-repo-file]", root).forEach((el) => { el.style.display = !q || el.textContent.toLowerCase().includes(q) ? "" : "none"; }); };
    paint();
  }

  async function renderInstall() { const mode = (/installers\.html$/i.test(location.pathname) || location.hash === "#repo") ? "repo" : "install"; await renderRepoPage(mode); }
  async function renderInstallers() { await renderRepoPage("repo"); }


  async function runTrackedCapture(path, st, go) {
    if (go) go.disabled = true; let finished = false;
    st.innerHTML = ""; st.removeAttribute("data-cap-ui");
    // 进度轮询只改文字与进度条宽度，取消按钮只建一次，避免每 400ms 整块重绘。
    const draw = (s) => {
      if (!st.dataset.capUi) {
        st.dataset.capUi = "1";
        st.innerHTML = '<div style="padding:12px"><div class="small" style="display:flex;justify-content:space-between;margin-bottom:6px"><span data-cap-msg></span><span data-cap-pct></span></div><div style="height:6px;border-radius:3px;background:var(--line,#e5e7eb);overflow:hidden"><div data-cap-fill style="height:100%;width:0%;background:var(--signal,#2563eb);transition:width .25s"></div></div><div style="margin-top:10px"><button class="btn btn-sm btn-danger" type="button" data-cap-cancel>取消录制</button></div></div>';
        const c = $("[data-cap-cancel]", st);
        if (c) c.onclick = async () => { c.disabled = true; c.textContent = "正在取消…"; try { await invoke("cancel_capture"); } catch (e) { toast(String(e), true); } };
      }
      const msgEl = $("[data-cap-msg]", st); const msg = String(s.message || "正在准备捕获"); if (msgEl && msgEl.textContent !== msg) msgEl.textContent = msg;
      const pctEl = $("[data-cap-pct]", st); const pctText = String(s.progress || 0) + "%"; if (pctEl && pctEl.textContent !== pctText) pctEl.textContent = pctText;
      const fill = $("[data-cap-fill]", st); const w = Math.max(0, Math.min(100, Number(s.progress) || 0)) + "%"; if (fill && fill.style.width !== w) fill.style.width = w;
    };
    const timer = setInterval(async () => { if (finished) return; try { const s = await invoke("capture_status"); if (!finished && s && s.ok) draw(s); } catch (_) {} }, 400);
    try { draw({ progress: 0, message: "正在准备捕获" }); return await invoke("capture_install", { installer: path }); } finally { finished = true; clearInterval(timer); if (go) go.disabled = false; }
  }
  async function renderCapture() { location.replace("install.html"); }

  async function renderDrivers() {
    const root = $(".page-inner");
    designLoadingShell("正在读取设备与驱动签名…", 6);
    const results = await Promise.all([invoke("scan_drivers", { force: false }), invoke("driver_packages").catch((e) => ({ ok: false, error: String(e) }))]);
    const r = results[0]; const pk = results[1];
    if (!r || !r.ok) throw new Error((r && r.error) || "驱动扫描失败");
    const data = r.data || {}; const drivers = Array.isArray(data.drivers) ? data.drivers : []; const problems = Array.isArray(data.problems) ? data.problems : [];
    const drvBadge = $(".n-drivers .nav-count"); if (drvBadge) drvBadge.textContent = String(problems.length);
    const d = pk && pk.ok ? (pk.data || {}) : {}; const packs = Array.isArray(d.packages) ? d.packages : []; const fw = Array.isArray(d.firmware) ? d.firmware : [];
    root.innerHTML = PAGE_TEMPLATE;
    const signed = drivers.filter((x) => x.signed).length; const unsigned = drivers.length - signed;
    setTopMeta(drivers.length + " 个驱动 · " + problems.length + " 个设备需要处理 · " + fw.length + " 个固件");
    setStats(root, [String(drivers.length), String(unsigned), String(problems.length), String(packs.length)], ["Windows PnP 驱动", "仅通过目录签名的系统驱动会显示为未内嵌", "设备状态不是 OK", "固件设备 " + fw.length + " 个 · 点击查看清单"]);
    const callout = $(".callout", root); if (callout) callout.style.display = "none";
    const acts = $$(".page-heading .heading-actions .btn", root);
    if (acts[0]) acts[0].onclick = () => reloadFresh();
    if (acts[1]) acts[1].onclick = async () => { acts[1].disabled = true; try { const out = await invoke("create_restore_point", { description: "StackDeck 驱动操作前备份" }); toast(out && out.ok ? "已创建系统还原点" : ((out && out.error) || "还原点创建失败"), !(out && out.ok)); } catch (e) { toast(String(e), true); } finally { acts[1].disabled = false; } };
    const list = $(".library .soft-list", root); const detail = $(".library .detail", root); const ltb = $(".library .list-toolbar", root);
    let filter = "all", query = "";
    const entries = [];
    drivers.forEach((dr, i) => entries.push({ key: "driver:" + i, kind: "driver", dr, i }));
    problems.forEach((x, i) => entries.push({ key: "problem:" + i, kind: "problem", prob: x, i }));
    packs.forEach((x, i) => entries.push({ key: "package:" + i, kind: "package", pkg: x, i }));
    fw.forEach((x, i) => entries.push({ key: "firmware:" + i, kind: "firmware", fw: x, i }));
    let activeKey = entries[0] ? entries[0].key : null;
    const textOf = (e) => {
      if (e.kind === "driver") { const x = e.dr; return [x.name, x.provider, x.inf, x.version, x.class, x.signer].filter(Boolean).join(" "); }
      if (e.kind === "problem") { const x = e.prob; return [x.name, x.status, x.class, x.instance].filter(Boolean).join(" "); }
      if (e.kind === "package") { const x = e.pkg; return [x.published, x.original, x.provider, x.class, x.version, x.signer].filter(Boolean).join(" "); }
      const x = e.fw || {}; return [x.name, x.status, x.instance].filter(Boolean).join(" ");
    };
    const bindDetailActions = () => {
      const ib = $("[data-drv-install]", detail); if (ib) ib.onclick = async () => { const path = await sdPrompt("输入驱动 INF 文件的完整路径，或包含 INF 的驱动解压目录：", "", { title: "安装或更新驱动" }); if (!path) return; if (!(await sdConfirm("先创建系统还原点，再用 pnputil /add-driver /install 安装或更新驱动。部分设备需要重启后生效。继续吗？", { title: "安装驱动" }))) return; try { const out = await invoke("install_driver_package", { path }); toast(out.ok ? "驱动安装或更新完成" : (out.error || "驱动安装失败"), !out.ok); if (out.ok) await sdAlert(out.output || out.message || "完成", { title: "驱动安装结果" }); } catch (e) { toast(String(e), true); } };
      const ub = $("[data-drv-update]", detail); if (ub) ub.onclick = async () => { const out = await invoke("open_system_page", { kind: "windows_update" }); if (!out || !out.ok) toast("系统没有打开 Windows 更新", true); };
      $$("[data-drv-remove]", detail).forEach((b) => { b.onclick = async () => { const pub = b.dataset.drvRemove; if (!(await sdConfirm("卸载驱动包 " + pub + "？\n这会从系统驱动存储删除它并卸载绑定设备，相关硬件可能停止工作，直到重启或重新安装驱动。继续前会创建系统还原点。", { title: "卸载驱动包", danger: true }))) return; b.disabled = true; try { const out = await invoke("uninstall_driver_package", { published: pub }); toast(out && out.ok ? "驱动包已卸载" : ((out && out.error) || "卸载失败"), !(out && out.ok)); if (out && out.ok) await sdAlert(out.output || out.message || "完成", { title: "驱动卸载结果" }); } catch (e) { toast(String(e), true); } finally { b.disabled = false; } }; });
    };
    const showDetail = (entry) => {
      if (!detail) return;
      if (!entry) { detail.innerHTML = emptyHtml("没有匹配的项目", "换个筛选条件或清空搜索。"); return; }
      if (entry.kind === "driver") {
        const dr = entry.dr;
      const prob = problems.length ? problems.map((x) => esc(x.name || x.instance) + "（" + esc(x.status) + "）").join("、") : "没有发现异常设备";
      detail.innerHTML = '<div class="detail-head"><div class="detail-id"><span class="detail-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-cpu"></use></svg></span><div><h2 class="detail-name">' + esc(dr.name || "未命名设备") + '</h2><p class="detail-pub">' + esc(dr.provider || "未登记") + ' · ' + esc(dr.version || "—") + '</p><div class="detail-tags"><span class="tag ' + (dr.signed ? "tag-ok" : "tag-warn") + '">' + (dr.signed ? "内嵌签名有效" : "未内嵌签名") + '</span><span class="tag tag-muted">' + esc(dr.class || "") + '</span></div></div></div><div class="detail-actions"><button class="btn btn-sm" data-drv-install type="button">从本地安装或更新驱动</button><button class="btn btn-sm" data-drv-update type="button">打开 Windows 更新</button></div></div><div class="detail-body"><div class="block-title">驱动信息</div><dl class="kv"><dt>设备</dt><dd>' + esc(dr.name || "—") + '</dd><dt>厂商</dt><dd>' + esc(dr.provider || "—") + '</dd><dt>版本</dt><dd class="mono">' + esc(dr.version || "—") + '</dd><dt>INF</dt><dd class="mono">' + esc(dr.inf || "—") + '</dd><dt>签名</dt><dd>' + esc(dr.signer || "—") + '</dd></dl><div class="block-title">问题设备</div><p class="small muted">' + prob + '</p><div class="block-title">第三方驱动包（' + packs.length + '）</div><div class="small">' + (packs.map((x) => '<div class="inline" style="justify-content:space-between;gap:8px;padding:5px 0;border-bottom:1px solid var(--line)"><span class="mono">' + esc(x.published) + ' · ' + esc(x.original || x.provider || "") + '</span><button class="btn btn-sm btn-danger" data-drv-remove="' + esc(x.published) + '" type="button">卸载</button></div>').join("") || '<span class="muted">没有第三方驱动包</span>') + '</div><div class="block-title">固件设备（' + fw.length + '）</div><p class="small muted">' + (fw.map((x) => esc(x.name || "未命名固件") + "（" + esc(x.status || "未知") + "）").join("、") || "没有发现固件设备") + '</p></div>';
      } else if (entry.kind === "firmware") {
        const x = entry.fw || {};
        detail.innerHTML = '<div class="detail-head"><div class="detail-id"><span class="detail-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-cpu"></use></svg></span><div><h2 class="detail-name">' + esc(x.name || "未命名固件") + '</h2><p class="detail-pub">' + esc(x.status || "未知状态") + '</p><div class="detail-tags"><span class="tag tag-muted">固件设备</span></div></div></div></div><div class="detail-body"><div class="block-title">固件信息</div><dl class="kv"><dt>设备</dt><dd>' + esc(x.name || "—") + '</dd><dt>状态</dt><dd>' + esc(x.status || "—") + '</dd><dt>实例 ID</dt><dd class="mono" style="overflow-wrap:anywhere">' + esc(x.instance || "—") + '</dd></dl><p class="small muted" style="margin-top:10px">这里只读取 Windows 的固件设备清单，不附带在线升级信息；需要更新固件时请使用设备厂商的工具。</p></div>';
      } else if (entry.kind === "package") {
        const x = entry.pkg || {};
        detail.innerHTML = '<div class="detail-head"><div class="detail-id"><span class="detail-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-shield"></use></svg></span><div><h2 class="detail-name">' + esc(x.original || x.published || "驱动包") + '</h2><p class="detail-pub">' + esc(x.provider || "未登记厂商") + ' · ' + esc(x.version || "—") + '</p><div class="detail-tags"><span class="tag tag-ok">第三方驱动包</span><span class="tag tag-muted">' + esc(x.class || "") + '</span></div></div></div><div class="detail-actions"><button class="btn btn-sm btn-danger" data-drv-remove="' + esc(x.published || "") + '" type="button">卸载驱动包</button></div></div><div class="detail-body"><div class="block-title">驱动包信息</div><dl class="kv"><dt>发布名称</dt><dd class="mono">' + esc(x.published || "—") + '</dd><dt>原始名称</dt><dd class="mono">' + esc(x.original || "—") + '</dd><dt>厂商</dt><dd>' + esc(x.provider || "—") + '</dd><dt>类别</dt><dd>' + esc(x.class || "—") + '</dd><dt>版本</dt><dd class="mono">' + esc(x.version || "—") + '</dd><dt>签名</dt><dd>' + esc(x.signer || "—") + '</dd></dl></div>';
      } else {
        const x = entry.prob || {};
        detail.innerHTML = '<div class="detail-head"><div class="detail-id"><span class="detail-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-alert"></use></svg></span><div><h2 class="detail-name">' + esc(x.name || x.instance || "未命名设备") + '</h2><p class="detail-pub">' + esc(x.status || "异常") + '</p><div class="detail-tags"><span class="tag tag-danger">缺驱动或设备异常</span><span class="tag tag-muted">' + esc(x.class || "") + '</span></div></div></div><div class="detail-actions"><button class="btn btn-sm" data-drv-update type="button">打开 Windows 更新</button></div></div><div class="detail-body"><div class="block-title">设备信息</div><dl class="kv"><dt>设备</dt><dd>' + esc(x.name || "—") + '</dd><dt>状态</dt><dd>' + esc(x.status || "—") + '</dd><dt>类别</dt><dd>' + esc(x.class || "—") + '</dd><dt>实例 ID</dt><dd class="mono" style="overflow-wrap:anywhere">' + esc(x.instance || "—") + '</dd></dl></div>';
      }
      bindDetailActions();
    };
    const rowHtml = (e) => {
      const activeClass = e.key === activeKey ? " is-active" : "";
      if (e.kind === "driver") { const dr = e.dr; return '<article class="soft' + activeClass + '" data-driver-key="' + esc(e.key) + '"><span class="soft-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-cpu"></use></svg></span><div class="soft-main"><div class="soft-title"><span class="soft-name">' + esc(dr.name || "未命名设备") + '</span><span class="tag ' + (dr.signed ? "tag-ok" : "tag-warn") + '">' + (dr.signed ? "内嵌签名" : "未内嵌") + '</span><span class="tag tag-muted">' + esc(dr.class || "") + '</span></div><div class="soft-sub"><span>' + esc(dr.provider || "未登记厂商") + '</span><span class="dot"></span><span class="mono">' + esc(dr.version || "—") + '</span><span class="dot"></span><span class="mono">' + esc(dr.inf || "") + '</span></div></div><div class="soft-side"><span class="version-chip">' + esc(dr.version || "—") + '</span></div><svg class="soft-caret icon" aria-hidden="true"><use href="icons.svg#ic-chevron-right"></use></svg></article>'; }
      if (e.kind === "firmware") { const x = e.fw || {}; return '<article class="soft' + activeClass + '" data-driver-key="' + esc(e.key) + '"><span class="soft-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-cpu"></use></svg></span><div class="soft-main"><div class="soft-title"><span class="soft-name">' + esc(x.name || "未命名固件") + '</span><span class="tag tag-muted">固件</span></div><div class="soft-sub"><span>' + esc(x.status || "未知状态") + '</span><span class="dot"></span><span class="mono" style="overflow-wrap:anywhere">' + esc(x.instance || "") + '</span></div></div><div class="soft-side"><span class="version-chip">固件</span></div><svg class="soft-caret icon" aria-hidden="true"><use href="icons.svg#ic-chevron-right"></use></svg></article>'; }
      if (e.kind === "package") { const x = e.pkg || {}; return '<article class="soft' + activeClass + '" data-driver-key="' + esc(e.key) + '"><span class="soft-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-shield"></use></svg></span><div class="soft-main"><div class="soft-title"><span class="soft-name">' + esc(x.original || x.published || "驱动包") + '</span><span class="tag tag-muted">驱动包</span></div><div class="soft-sub"><span>' + esc(x.provider || "未登记厂商") + '</span><span class="dot"></span><span class="mono">' + esc(x.published || "") + '</span></div></div><div class="soft-side"><span class="version-chip">' + esc(x.version || "—") + '</span></div><svg class="soft-caret icon" aria-hidden="true"><use href="icons.svg#ic-chevron-right"></use></svg></article>'; }
      const x = e.prob || {}; return '<article class="soft' + activeClass + '" data-driver-key="' + esc(e.key) + '"><span class="soft-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-alert"></use></svg></span><div class="soft-main"><div class="soft-title"><span class="soft-name">' + esc(x.name || x.instance || "未命名设备") + '</span><span class="tag tag-danger">' + esc(x.status || "异常") + '</span><span class="tag tag-muted">' + esc(x.class || "") + '</span></div><div class="soft-sub"><span class="mono" style="overflow-wrap:anywhere">' + esc(x.instance || "") + '</span></div></div><div class="soft-side"><span class="version-chip">异常</span></div><svg class="soft-caret icon" aria-hidden="true"><use href="icons.svg#ic-chevron-right"></use></svg></article>';
    };
    const paint = () => {
      const visible = entries.filter((e) => {
        if (filter === "unsigned") { if (e.kind !== "driver" || e.dr.signed) return false; }
        else if (filter !== "all" && e.kind !== filter) return false;
        if (query && !textOf(e).toLowerCase().includes(query)) return false;
        return true;
      });
      if (!visible.some((e) => e.key === activeKey)) activeKey = visible[0] ? visible[0].key : null;
      if (ltb) ltb.innerHTML = '<span>共 <strong>' + entries.length + '</strong> 项，显示 <strong>' + visible.length + '</strong> 项</span><span class="small muted">' + (data.scanned_at ? "驱动读取于 " + new Date(data.scanned_at * 1000).toLocaleTimeString() : "") + '</span>';
      if (list) list.innerHTML = visible.map(rowHtml).join("") || emptyHtml("没有匹配的项目", "换个筛选条件或清空搜索。");
      showDetail(visible.find((e) => e.key === activeKey) || null);
    };
    if (list) list.onclick = (e) => { const row = e.target.closest("[data-driver-key]"); if (!row) return; activeKey = row.dataset.driverKey; paint(); };
    const search = $(".toolbar .search input", root); if (search) search.oninput = () => { query = search.value.trim().toLowerCase(); paint(); };
    const chips = $(".toolbar .chips", root);
    const paintChips = () => { if (!chips) return; const defs = [["all", "全部", entries.length], ["driver", "驱动", drivers.length], ["firmware", "固件", fw.length], ["package", "驱动包", packs.length], ["problem", "缺驱动", problems.length], ["unsigned", "未内嵌签名", unsigned]]; chips.innerHTML = defs.map(([k, l, n]) => '<button class="chip' + (filter === k ? " is-on" : "") + '" data-drv-chip="' + k + '" type="button">' + l + '<span class="count">' + n + '</span></button>').join(""); };
    if (chips) chips.onclick = (e) => { const b = e.target.closest("[data-drv-chip]"); if (!b) return; filter = b.dataset.drvChip; paintChips(); paint(); };
    const statCards = $$(".stats .stat", root);
    const itemRow = (title, meta, tag) => '<div style="padding:6px 8px;border:1px solid var(--line);border-radius:8px;background:var(--surface-2);overflow-wrap:anywhere"><div class="inline" style="justify-content:space-between;gap:8px"><strong style="font-size:12.5px">' + esc(title) + '</strong>' + (tag || "") + '</div>' + (meta ? '<div class="small muted mono" style="margin-top:2px">' + esc(meta) + '</div>' : "") + '</div>';
    const openList = (title, rows) => sdOpenDialog({ title, html: rows.length ? '<div class="small" style="display:flex;flex-direction:column;gap:6px">' + rows.join("") + '</div>' : '<p class="small muted" style="margin:0">没有符合条件的条目。</p>', cancel: false, okText: "关闭" });
    const bindStat = (card, handler) => { if (!card) return; card.classList.add("is-clickable"); card.setAttribute("role", "button"); card.setAttribute("tabindex", "0"); card.onclick = handler; card.onkeydown = (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); handler(); } }; };
    bindStat(statCards[0], () => openList("已安装驱动（" + drivers.length + "）", drivers.map((dr) => itemRow(dr.name || "未命名设备", [dr.provider || "未登记厂商", dr.version || "—", dr.inf || ""].filter(Boolean).join(" · "), '<span class="tag ' + (dr.signed ? "tag-ok" : "tag-warn") + '">' + (dr.signed ? "内嵌签名" : "未内嵌") + '</span>'))));
    bindStat(statCards[1], () => openList("未内嵌签名（" + unsigned + "）", drivers.filter((dr) => !dr.signed).map((dr) => itemRow(dr.name || "未命名设备", [dr.provider || "未登记厂商", dr.version || "—", dr.inf || ""].filter(Boolean).join(" · "), '<span class="tag tag-warn">未内嵌</span>'))));
    bindStat(statCards[2], () => openList("设备异常（" + problems.length + "）", problems.map((x) => itemRow(x.name || x.instance || "未命名设备", [x.status || "未知状态", x.class || "", x.instance || ""].filter(Boolean).join(" · "), '<span class="tag tag-danger">' + esc(x.status || "异常") + '</span>'))));
    bindStat(statCards[3], () => {
      const rows = [];
      packs.forEach((x) => rows.push(itemRow(x.original || x.published || "驱动包", [x.provider || "", x.version || "", x.published || ""].filter(Boolean).join(" · "), '<span class="tag tag-muted">驱动包</span>')));
      fw.forEach((x) => rows.push(itemRow(x.name || "未命名固件", [x.status || "", x.instance || ""].filter(Boolean).join(" · "), '<span class="tag tag-muted">固件</span>')));
      openList("驱动包与固件（" + packs.length + " 个包 · " + fw.length + " 个固件）", rows);
    });
    paintChips();
    paint();
  }

  async function renderMigrate() {
    const root = $(".page-inner");
    designLoadingShell("正在读取已安装程序…", 6);
    const pr = resultError(await invoke("list_programs"), "程序读取失败");
    const progs = (pr.items || []).filter((p) => p.install_location);
    root.innerHTML = PAGE_TEMPLATE;
    setTopMeta(progs.length + " 个带安装目录的程序可评估");
    setStats(root, [String(progs.length), "—", "—", human(progs.reduce((a, p) => a + Number(p.size_kb || 0) * 1024, 0))], ["有安装目录可评估", "评估后显示高风险项", "MSI、商店应用等会标为不可迁移", "按已登记大小估算"]);

    let selectedId = null, results = new Map(), targets = new Map(), busy = false, progressTimer = null;
    let useOriginalName = !!uiSessionGet("migrate.useOriginalName", true);
    let keepJunction = !!uiSessionGet("migrate.keepJunction", false);
    onPageLeave(() => { if (progressTimer) { clearTimeout(progressTimer); progressTimer = null; } });
    let targetRoot = uiSessionGet("migrate.root", "");
    if (!targetRoot) {
      try { targetRoot = await invoke("migration_default_root"); } catch (_) { targetRoot = ""; }
      if (!targetRoot) targetRoot = "C:\\StackDeckMoved";
      uiSessionSet("migrate.root", targetRoot);
    }
    const parseDate = (s) => { s = String(s || "").trim(); if (/^\d{8}$/.test(s)) return s.slice(0, 4) + "-" + s.slice(4, 6) + "-" + s.slice(6, 8); if (/^\d{4}[-/]\d{1,2}[-/]\d{1,2}/.test(s)) return s.replace(/\//g, "-").slice(0, 10); return ""; };
    const isRecent = (p) => { const d = parseDate(p.install_date); if (!d) return false; const t = Date.parse(d + "T00:00:00"); return Number.isFinite(t) && (Date.now() - t) >= 0 && (Date.now() - t) <= 30 * 86400000; };
    const isSystemName = (p) => { const t = String(p.name || "") + " " + String(p.publisher || ""); return /update for|security update|hotfix|\bKB\d+|visual c\+\+.*redistributable|\.net.*(runtime|hosting|sdk)|windows sdk|windows driver|microsoft edge|directx/i.test(t); };
    const categoryOf = (p) => { if (p.provenance === "store") return "store"; const sys = isSystemName(p); if (p.system_component) return sys ? "system" : "hidden"; if (sys) return "system"; return "app"; };
    const cats = [["app", "应用程序"], ["system", "系统组件"], ["hidden", "隐藏组件"], ["store", "商店应用"], ["recent", "最近安装"]];
    const inCategory = (p, cat) => cat === "recent" ? isRecent(p) : categoryOf(p) === cat;
    let filter = "app", query = "", asc = true;
    const chipsEl = $(".toolbar .chips", root);
    const paintChips = () => { if (!chipsEl) return; chipsEl.innerHTML = cats.map(([k, l]) => '<button class="chip' + (filter === k ? " is-on" : "") + '" data-mig-chip="' + k + '" type="button">' + l + '<span class="count">' + progs.filter((p) => inCategory(p, k)).length + '</span></button>').join(""); };
    const visibleProgs = () => progs.filter((p) => { if (!query && !inCategory(p, filter)) return false; if (query && !(String(p.name || "") + " " + String(p.publisher || "") + " " + String(p.install_location || "")).toLowerCase().includes(query)) return false; return true; }).sort((a, b) => { const c = String(a.name || "").localeCompare(String(b.name || ""), "zh-CN", { numeric: true }); return asc ? c : -c; });
    const safeName = (p) => String(p.name || "app").replace(/[<>:"/\\|?*\u0000-\u001f]/g, "_").replace(/[. ]+$/g, "").trim() || "app";
    const originalFolderName = (p) => {
      const raw = String((p && p.install_location) || "").trim().replace(/^["']|["']$/g, "").replace(/[\\/]+$/g, "");
      const seg = raw.split(/[\\/]/).pop() || "";
      const cleaned = seg.replace(/[<>:"/\\|?*\u0000-\u001f]/g, "_").replace(/[. ]+$/g, "").trim();
      return cleaned || safeName(p);
    };
    const folderNameWith = (p, orig) => orig ? originalFolderName(p) : safeName(p);
    const folderNameFor = (p) => folderNameWith(p, useOriginalName);
    const defaultTarget = (p) => String(targetRoot).replace(/[\\/]+$/g, "") + "\\" + folderNameFor(p);
    const parentFromTarget = (p, target, origMode) => {
      const t = String(target || "").replace(/[\\/]+$/g, "");
      const seg = t.split(/[\\/]/).pop() || "";
      const names = [folderNameWith(p, origMode), folderNameWith(p, !origMode)].map((x) => x.toLowerCase());
      if (!seg || !names.includes(seg.toLowerCase())) return "";
      const idx = Math.max(t.lastIndexOf("\\"), t.lastIndexOf("/"));
      if (idx < 2) return "";
      const parent = t.slice(0, idx).replace(/[\\/]+$/g, "");
      return parent.length >= 3 ? parent : "";
    };
    const targetOf = (p) => targets.get(p.id) || defaultTarget(p);
    const w = $(".wizard", root);
    const left = w ? w.children[0] : null; const right = w ? w.children[1] : null;
    if (left) {
      const panel = $(".panel", left);
      if (panel) panel.innerHTML = '<div class="panel-head"><h2>评估结果</h2><span class="small muted" id="mig-count">共 ' + progs.length + ' 个程序 · 点击一行选中</span></div><div class="panel-body" id="mig-body"></div><div class="panel-foot"><span class="small muted">先选中一行，再点「看计划」评估后迁移</span><a class="link-btn" href="all.html">回到全部软件<svg class="icon icon-xs" aria-hidden="true"><use href="icons.svg#ic-arrow-right"></use></svg></a></div>';
    }
    const body = $("#mig-body", root);

    const ensureProgressUi = () => {
      let mask = $("#mig-progress-mask");
      if (!mask) {
        mask = document.createElement("div");
        mask.id = "mig-progress-mask"; mask.className = "sd-dialog-mask";
        mask.innerHTML = '<div class="sd-dialog-card" role="dialog" aria-modal="true" aria-label="迁移进度"><div class="sd-dialog-head"><h3 id="mig-progress-title">正在迁移</h3></div><div class="sd-dialog-body"><div style="display:flex;justify-content:space-between;align-items:baseline;gap:12px"><strong id="mig-progress-stage" style="font-size:13px;color:var(--ink)"></strong><span id="mig-progress-percent" class="mono" style="font-size:13px"></span></div><div style="margin-top:10px;height:8px;border-radius:999px;background:var(--surface-2);overflow:hidden"><i id="mig-progress-fill" style="display:block;height:100%;width:0%;border-radius:999px;background:var(--signal-deep,var(--signal));transition:width .18s ease"></i></div><p id="mig-progress-detail" class="small muted" style="margin-top:8px;min-height:18px;overflow-wrap:anywhere"></p><div id="mig-progress-summary" class="mig-summary" hidden></div><details id="mig-progress-details" style="margin-top:10px"><summary class="small muted" style="cursor:pointer">查看步骤日志</summary><div id="mig-progress-log" class="mig-log-list"></div></details></div><div class="sd-dialog-actions" id="mig-progress-actions"></div></div>';
        document.body.appendChild(mask);
      }
      return mask;
    };
    const renderMigrationLogList = (logs) => {
      const arr = Array.isArray(logs) ? logs : [];
      if (!arr.length) return '<div class="mig-log-empty">暂无步骤日志</div>';
      return arr.map((line) => {
        const t = String(line || "");
        let tone = "ok", icon = "check";
        if (/失败|未完成|错误|无法|回滚存在问题/.test(t)) { tone = "error"; icon = "x"; }
        else if (/迁移完成|已完成|已恢复|已自动回滚/.test(t)) { tone = "done"; icon = "check"; }
        else if (/警告|未能更新|不影响迁移/.test(t)) { tone = "warn"; icon = "alert"; }
        else if (/未创建|跳过/.test(t)) { tone = "info"; icon = "info"; }
        return '<div class="mig-log-item is-' + tone + '"><span class="mig-log-ico" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-' + icon + '"></use></svg></span><span class="mig-log-text">' + esc(t) + '</span></div>';
      }).join("");
    };
    const renderMigrationSummary = (result, assessment) => {
      const ud = (assessment && Array.isArray(assessment.user_data)) ? assessment.user_data : [];
      const udFiles = ud.reduce((sum, u) => sum + Number(u.files || 0), 0);
      const cards = [
        ["搬移文件", (Number(result.moved_files) || 0) + " 个", "目录结构与文件内容已核对"],
        ["改写引用", (Number(result.rewritten) || 0) + " 处", "注册表、快捷方式、环境变量等"],
        ["用户数据", ud.length ? (ud.length + " 个目录") : "未发现独立目录", ud.length ? (udFiles + " 个文件原地保留") : "随安装目录一起迁移"],
        ["旧路径目录联结", result.junction_created ? "已保留" : "不保留", result.junction_created ? "旧路径继续指向新位置" : "迁移后旧路径不再保留"]
      ];
      if (Array.isArray(result.warnings) && result.warnings.length) cards.push(["警告", result.warnings.length + " 项", "详见下方步骤日志"]);
      return cards.map(([label, value, note]) => '<div class="mig-summary-card"><span class="mig-summary-label">' + esc(label) + '</span><strong class="mig-summary-value">' + esc(value) + '</strong><span class="mig-summary-note">' + esc(note) + '</span></div>').join("");
    };
    const setMigText = (el, text) => { if (el && el.textContent !== text) el.textContent = text; };
    const paintProgress = (p, result, assessment) => {
      const mask = ensureProgressUi();
      const pct = Math.max(0, Math.min(100, Number(p && p.percent) || 0));
      setMigText($("#mig-progress-title", mask), p && p.running ? "正在迁移" : (p && p.error ? "迁移未完成" : "迁移完成"));
      setMigText($("#mig-progress-stage", mask), p && p.stage ? p.stage : "");
      setMigText($("#mig-progress-percent", mask), pct + "%");
      const fill = $("#mig-progress-fill", mask); const fw = pct + "%"; if (fill && fill.style.width !== fw) fill.style.width = fw;
      setMigText($("#mig-progress-detail", mask), (p && p.detail) || "");
      const logs = p && Array.isArray(p.logs) ? p.logs : [];
      const logsSig = JSON.stringify(logs);
      const logEl = $("#mig-progress-log", mask);
      if (logEl && logEl.dataset.sig !== logsSig) { logEl.dataset.sig = logsSig; logEl.innerHTML = renderMigrationLogList(logs); }
      const details = $("#mig-progress-details", mask);
      if (details && p && !p.running) details.open = true;
      const summaryEl = $("#mig-progress-summary", mask);
      if (summaryEl) {
        if (result && result.ok) {
          const sumHtml = renderMigrationSummary(result, assessment);
          if (summaryEl.dataset.sig !== sumHtml) { summaryEl.dataset.sig = sumHtml; summaryEl.innerHTML = sumHtml; }
          if (summaryEl.hidden) summaryEl.hidden = false;
        } else if (!summaryEl.hidden || summaryEl.innerHTML) { summaryEl.hidden = true; summaryEl.innerHTML = ""; delete summaryEl.dataset.sig; }
      }
    };
    const closeProgress = () => { const m = $("#mig-progress-mask"); if (m) m.remove(); };
    const copyTextToClipboard = async (text) => {
      try { if (navigator.clipboard && navigator.clipboard.writeText) { await navigator.clipboard.writeText(text); return true; } } catch (_) {}
      try {
        const ta = document.createElement("textarea");
        ta.value = text; ta.style.position = "fixed"; ta.style.left = "-9999px"; ta.style.top = "0"; ta.style.opacity = "0";
        document.body.appendChild(ta); ta.focus(); ta.select();
        const ok = document.execCommand("copy");
        ta.remove();
        return ok;
      } catch (_) { return false; }
    };
    const buildMigrationLog = (p, target, errText, pg, r) => {
      const lines = [];
      lines.push("StackDeck 无损迁移日志");
      lines.push("程序：" + ((p && p.name) || ""));
      lines.push("源目录：" + ((p && p.install_location) || ""));
      lines.push("目标目录：" + (target || ""));
      lines.push("时间：" + new Date().toLocaleString());
      lines.push("错误：" + (errText || "无"));
      if (pg) lines.push("进度：" + (pg.percent ?? 0) + "% · " + (pg.stage || "") + (pg.detail ? " · " + pg.detail : ""));
      const logs = (pg && Array.isArray(pg.logs) && pg.logs.length) ? pg.logs : ((r && r.result && r.result.log) || []);
      lines.push("--- 步骤日志 ---");
      if (logs.length) lines.push(...logs); else lines.push("（无步骤日志）");
      return lines.join("\n");
    };

    const refLabel = { uninstall: "卸载登记", app_paths: "App Paths", service: "服务", run: "启动项", env: "PATH 环境变量", shortcut: "快捷方式" };
    const renderRight = () => {
      if (!right) return;
      const p = progs.find((x) => x.id === selectedId) || null;
      const done = p ? results.get(p.id) : null;
      const a = done && done.assessment;
      const blocked = a ? (a.blockers || []) : [];
      const status = !p ? "先选中一个程序" : !a ? "尚未评估，点左侧「看计划」或点「选择目录并应用」自动评估" : blocked.length ? "不可迁移：" + blocked.join("；") : "可以迁移" + (a.target_non_empty ? " · 目标目录非空（迁移时会弹窗确认是否覆盖）" : "") + (a.needs_restart ? " · 需要重启" : "") + (a.needs_admin ? " · 需要管理员" : "");
      const ud = (a && Array.isArray(a.user_data)) ? a.user_data : [];
      const userDataSummary = ud.length
        ? ud.map((u) => u.path + "（" + u.files + " 个文件 · " + human(u.bytes) + (u.path_refs ? " · " + u.path_refs + " 个文件引用旧路径" : "") + "）").join("；") + "。用户数据原地保留；迁移时文本配置里的旧安装路径会改写并记录备份，失败自动恢复。"
        : (a ? "未发现独立的用户数据目录（若程序把数据放在安装目录内，会随安装目录一起迁移）" : "—");
      const refSummary = a && a.references && a.references.length
        ? Object.entries(a.references.reduce((m, r) => { m[r.kind] = (m[r.kind] || 0) + 1; return m; }, {})).map(([k, n]) => (refLabel[k] || k) + " " + n).join(" · ")
        : (a ? "未发现需要改写的路径引用（只搬文件）" : "—");
      right.innerHTML = '<section class="card"><div class="card-head"><h2>' + esc(p ? p.name + " 的迁移计划" : "迁移计划") + '</h2><span class="card-note">' + (a ? (blocked.length ? "存在阻断项" : "评估通过") : "等待选择") + '</span></div><div class="card-body"><dl class="kv"><dt>现在的位置</dt><dd class="mono" style="overflow-wrap:anywhere">' + esc(p ? p.install_location : "—") + '</dd><dt>迁到</dt><dd><div class="inline" style="display:flex;gap:6px;align-items:center"><input id="mig-target" class="input code-field" type="text" value="' + esc(p ? targetOf(p) : "") + '" aria-label="迁移目标目录" placeholder="例如 D:\\Apps\\Arke" spellcheck="false" autocomplete="off" style="flex:1;min-width:0"><button class="btn btn-sm" id="mig-pick-target" type="button" style="flex:none">选择目录并应用</button></div><div class="small muted" style="margin-top:6px">点「选择目录并应用」选父目录：会自动在末尾追加' + (p ? esc(useOriginalName ? ("原安装目录名「" + folderNameFor(p) + "」") : ("程序名「" + safeName(p) + "」")) : "目录名") + '并去重，目标目录不存在会自动创建并立即重新评估；也可以直接改上面的路径后按回车。</div></dd><dt>将改写的引用</dt><dd>' + esc(refSummary) + '</dd><dt>用户数据</dt><dd>' + esc(userDataSummary) + '</dd><dt>评估状态</dt><dd>' + esc(status) + '</dd><dt>说明</dt><dd>' + esc(a && a.reasons && a.reasons.length ? a.reasons.join("；") : (a ? "没有额外说明" : "点击「看计划」检查服务、MSI、目标目录和占用情况")) + '</dd></dl><div id="mig-name-switch" style="display:flex;align-items:center;justify-content:space-between;gap:12px;margin-top:12px;padding:10px 12px;border:1px solid var(--line);border-radius:10px;background:var(--surface-2)"><div style="min-width:0"><div style="font-size:12.5px;font-weight:600;color:var(--ink)">以原安装目录名作为迁移目录</div><div class="small muted" id="mig-name-switch-desc" style="margin-top:3px">' + (useOriginalName ? ("当前开启：选择父目录会追加原安装目录名「" + esc(p ? originalFolderName(p) : "") + "」而不是程序名；默认目录、去重和创建也按该目录名处理。") : ("当前关闭：选择父目录会追加程序名「" + esc(p ? safeName(p) : "") + "」；开启后默认目录、去重和创建也按原安装目录名处理。")) + '</div></div><button class="switch" id="mig-use-orig-name" type="button" role="switch" aria-checked="' + (useOriginalName ? "true" : "false") + '" aria-label="以原安装目录名作为迁移目录"></button></div></div></section><section class="card"><div class="card-head"><h2>评估时逐项查过</h2><span class="card-note">任何一项阻断就不给搬</span></div><div class="card-body"><div class="stack-sm">' + (a ? '<div class="checkline"><span class="box ' + (blocked.length ? "" : "is-on") + '"><svg class="icon"><use href="icons.svg#ic-' + (blocked.length ? "x" : "check") + '"></use></svg></span><span>' + (blocked.length ? "阻断项：" + esc(blocked.join("；")) : "没有阻断项") + '</span></div><div class="checkline"><span class="box is-on"><svg class="icon"><use href="icons.svg#ic-check"></use></svg></span><span>目标目录：<span class="mono">' + esc(done.target) + '</span></span></div><div class="checkline"><span class="box is-on"><svg class="icon"><use href="icons.svg#ic-check"></use></svg></span><span>迁移前会结束占用进程，失败自动回滚</span></div>' : '<div class="checkline"><span class="box"><svg class="icon"><use href="icons.svg#ic-check"></use></svg></span><span>选中程序后点「看计划」开始评估</span></div>') + '</div></div></section><section class="card"><div class="card-head"><h2>迁移选项</h2><span class="card-note">默认值就是最稳的做法</span></div><div class="card-body"><div class="checkline"><span class="box is-on"><svg class="icon"><use href="icons.svg#ic-check"></use></svg></span><span>完整保留目录结构、空目录、文件时间与属性，逐文件核对大小与 SHA-256，再换位并保留源目录备份直到全部完成<span class="hint">同卷则用原子改名，不重复拷贝</span></span></div><div id="mig-junction-option" style="display:flex;align-items:center;justify-content:space-between;gap:12px;margin-bottom:10px;padding:10px 12px;border:1px solid var(--line);border-radius:10px;background:var(--surface-2)"><div style="min-width:0"><div style="font-size:12.5px;font-weight:600;color:var(--ink)">在旧路径保留目录联结</div><div class="small muted" style="margin-top:3px">关闭（默认）：迁移后旧路径不再保留，结果更干净；开启：旧路径留下一个指向新位置的目录联结，兼容写死旧路径的组件。</div></div><button class="switch" id="mig-keep-junction" type="button" role="switch" aria-checked="false" aria-label="在旧路径保留目录联结"></button></div><div class="checkline"><span class="box is-on"><svg class="icon"><use href="icons.svg#ic-check"></use></svg></span><span>目标目录已存在且非空时会弹窗确认覆盖；原目标先整体备份，迁移失败自动恢复<span class="hint">不会未经确认直接覆盖或删除已有文件</span></span></div><div class="checkline"><span class="box is-on"><svg class="icon"><use href="icons.svg#ic-check"></use></svg></span><span>迁移记录写入历史，失败自动回滚</span></div></div></section>';
      const inp = $("#mig-target", right);
      const apply = null;
      const pick = $("#mig-pick-target", right);
      let applyingTarget = false;
      const applyTarget = async (fromClick) => {
        if (!p || !inp || busy || applyingTarget) return;
        const val = inp.value.trim();
        if (!val) { toast("请填写迁移目标目录", true); return; }
        applyingTarget = true; if (apply) apply.disabled = true; if (pick) pick.disabled = true;
        try {
          const r = await invoke("normalize_migration_target", { program: p.name, target: val, useOriginalName });
          if (!r || !r.ok) throw new Error((r && r.error) || "目标目录处理失败");
          const finalTarget = r.target;
          inp.value = finalTarget;
          targets.set(p.id, finalTarget); results.delete(p.id);
          renderRows(); renderRight();
          await assess(p);
          toast(r.created ? ("已创建目标目录并完成评估：" + finalTarget) : ("已应用目标目录并完成评估：" + finalTarget));
        } catch (e) {
          applyingTarget = false;
          if (apply) apply.disabled = false; if (pick) pick.disabled = false;
          toast("目标目录处理失败：" + String(e), true);
          return;
        }
        applyingTarget = false;
      };
      if (apply) apply.onclick = () => applyTarget(true);
      if (pick) pick.onclick = async () => {
        if (busy || applyingTarget) return;
        try {
          const picked = await invoke("pick_migration_folder", { current: inp ? inp.value.trim() : "" });
          if (picked && inp) { inp.value = picked; await applyTarget(false); }
        } catch (e) { toast("无法打开文件夹选择窗口：" + String(e), true); }
      };
      if (inp) inp.onkeydown = (e) => { if (e.key === "Enter") { e.preventDefault(); applyTarget(true); } };
      const junctionSwitch = $("#mig-keep-junction", right);
      if (junctionSwitch) {
        junctionSwitch.setAttribute("aria-checked", keepJunction ? "true" : "false");
        junctionSwitch.onclick = () => {
          if (busy) return;
          keepJunction = !keepJunction;
          uiSessionSet("migrate.keepJunction", keepJunction);
          junctionSwitch.setAttribute("aria-checked", keepJunction ? "true" : "false");
          toast(keepJunction ? "迁移后会在旧路径保留目录联结" : "迁移后不再保留旧路径，结果更干净");
        };
      }
      const nameSwitch = $("#mig-use-orig-name", right);
      if (nameSwitch) nameSwitch.onclick = async () => {
        if (busy || applyingTarget) return;
        const oldOrig = useOriginalName;
        const nextOrig = !oldOrig;
        const selected = p;
        const oldTargets = Array.from(targets.entries()).map(([id, t]) => ({ p: progs.find((x) => x.id === id), t })).filter((x) => x.p);
        applyingTarget = true; nameSwitch.disabled = true;
        useOriginalName = nextOrig;
        uiSessionSet("migrate.useOriginalName", useOriginalName);
        results.clear();
        const selectedNeedsNormalize = !!(selected && !oldTargets.some((x) => x.p.id === selected.id));
        const jobs = [];
        for (const { p: prog, t } of oldTargets) {
          const parent = parentFromTarget(prog, t, oldOrig);
          if (!parent) { targets.delete(prog.id); continue; }
          jobs.push((async () => {
            try {
              const rr = await invoke("normalize_migration_target", { program: prog.name, target: parent, useOriginalName });
              if (rr && rr.ok) targets.set(prog.id, rr.target); else targets.delete(prog.id);
            } catch (_) { targets.delete(prog.id); }
          })());
        }
        await Promise.all(jobs);
        if (selected && selectedNeedsNormalize) {
          jobs.push((async () => {
            try {
              const rr = await invoke("normalize_migration_target", { program: selected.name, target: targetRoot, useOriginalName });
              if (rr && rr.ok) targets.set(selected.id, rr.target); else targets.delete(selected.id);
            } catch (_) {}
          })());
        }
        await Promise.all(jobs);
        applyingTarget = false;
        renderRows(); renderRight();
        if (selected) {
          await assess(selected);
          toast(useOriginalName ? ("已切换为按原安装目录名生成迁移目录：" + folderNameFor(selected)) : "已切换为按程序名生成迁移目录");
        } else {
          toast(useOriginalName ? "已切换为按原安装目录名生成迁移目录" : "已切换为按程序名生成迁移目录");
        }
      };
    };
    const renderRows = () => {
      const vis = visibleProgs();
      const countEl = $("#mig-count", root); if (countEl) countEl.textContent = "共 " + progs.length + " 个程序 · 当前显示 " + vis.length + " 个" + (query ? " · 搜索覆盖全部分类" : "");
      if (body) body.innerHTML = vis.map((p) => {
        const done = results.get(p.id); const a = done && done.assessment; const blocked = a ? (a.blockers || []) : [];
        return '<div class="detect-row' + (p.id === selectedId ? " is-active" : "") + '" data-mig-row="' + esc(p.id) + '" data-mig-name="' + esc(p.name) + '"><span class="detect-ico ' + (a && !blocked.length ? "is-signal" : "") + '" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-fork"></use></svg></span><div class="detect-main"><div class="detect-name">' + esc(p.name) + ' <span class="mono small">' + esc(p.version || "") + '</span>' + (a ? (blocked.length ? ' <span class="tag tag-danger">不可迁移</span>' : '<span class="tag tag-ok">可迁移</span>' + (a.needs_restart ? '<span class="tag tag-warn">需重启</span>' : '')) : '') + '</div><div class="detect-path">' + esc(p.install_location || "") + '</div><div class="small muted" data-mig-result>' + (a ? (blocked.length ? "不能迁移：" + esc(blocked.join("；")) : "可以迁移 · 目标 " + esc(done.target) + (a.reasons && a.reasons.length ? " · " + esc(a.reasons.join("；")) : "")) : "点击「看计划」评估") + '</div></div><div class="detect-side"><button class="btn btn-sm" data-mig-assess="' + esc(p.id) + '" type="button">看计划</button><button class="btn btn-sm ' + (a && !blocked.length && p.id === selectedId ? "btn-signal" : "") + '" data-mig-run="' + esc(p.id) + '" ' + (!(a && !blocked.length) ? "disabled " : "") + 'type="button">' + (p.id === selectedId ? "迁移选中" : "迁移") + '</button></div></div>';
      }).join("") || emptyHtml(progs.length ? "没有匹配的程序" : "没有可评估的程序", progs.length ? "换个筛选条件或清空搜索。" : "本机程序没有登记可用的安装目录。");
      const acts = $$(".page-heading .heading-actions .btn", root);
      if (acts[1]) { const sp = acts[1].querySelector("span"); if (sp) sp.textContent = selectedId ? "迁移选中的 1 个" : "先选中一个程序"; acts[1].disabled = false; }
    };
    const select = (id) => { selectedId = id; renderRows(); renderRight(); const row = $('[data-mig-row="' + id + '"]', root); if (row) row.scrollIntoView({ block: "nearest" }); };
    const inputValueFor = (p) => { const inp = right && $("#mig-target", right); return (selectedId === p.id && inp && inp.value.trim()) ? inp.value.trim() : ""; };
    const assess = async (p) => {
      if (busy) return;
      const edited = inputValueFor(p); if (edited) targets.set(p.id, edited);
      select(p.id);
      const target = targetOf(p);
      const rowEl = $('[data-mig-row="' + p.id + '"]', root); const out = rowEl && $("[data-mig-result]", rowEl);
      if (out) out.textContent = "正在评估…";
      try {
        const r = await invoke("assess_migration", { program: p.name, target });
        if (!r || !r.ok) throw new Error((r && r.error) || "评估失败");
        results.set(p.id, { assessment: r.assessment || {}, target });
        renderRows(); renderRight();
      } catch (e) { if (out) out.textContent = "评估失败：" + String(e); toast("评估失败：" + String(e), true); }
    };
    const migrate = async (p) => {
      if (busy) return;
      const edited = inputValueFor(p); if (edited) targets.set(p.id, edited);
      const done = results.get(p.id);
      if (!done) return toast("请先点「看计划」完成评估", true);
      if (done.target !== targetOf(p)) return toast("目标目录已改动，请重新点「看计划」评估", true);
      const blocked = done.assessment && done.assessment.blockers || [];
      if (blocked.length) return toast("不能迁移：" + blocked.join("；"), true);
      const nonEmptyTarget = !!(done.assessment && done.assessment.target_non_empty);
      const confirmMsg = nonEmptyTarget
        ? ("目标目录已存在且不为空：\n" + done.target + "\n\n继续会把 " + p.name + " 的完整安装目录迁移到该位置，并覆盖目标目录原有内容；原目标内容会先整体备份，迁移失败会自动恢复。是否覆盖并迁移？")
        : ("把 " + p.name + " 迁移到 " + done.target + "？\n迁移前会结束占用进程；会完整保留目录结构、空目录、文件时间与属性并逐文件核对哈希，失败会自动回滚。");
      if (!(await sdConfirm(confirmMsg, { title: nonEmptyTarget ? "覆盖非空目标目录并迁移" : "无损迁移", okText: nonEmptyTarget ? "覆盖并迁移" : "开始迁移", danger: nonEmptyTarget }))) return;
      busy = true;
      const rowEl = $('[data-mig-row="' + p.id + '"]', root); const out = rowEl && $("[data-mig-result]", rowEl);
      if (out) out.textContent = "正在迁移…";
      const mask = ensureProgressUi();
      paintProgress({ percent: 0, stage: "准备", detail: "正在校验源目录与目标目录", running: true, error: null, logs: [] });
      const poll = async () => {
        if (!busy) return;
        try { const pg = await invoke("migration_progress"); if (pg) paintProgress(pg); } catch (_) {}
        if (busy) progressTimer = setTimeout(poll, 120);
      };
      progressTimer = setTimeout(poll, 60);
      try {
        const r = await invoke("run_migration", { program: p.name, target: done.target, keepJunction, allowOverwrite: nonEmptyTarget });
        busy = false; if (progressTimer) { clearTimeout(progressTimer); progressTimer = null; }
        let pg = null; try { pg = await invoke("migration_progress"); } catch (_) {}
        const ok = !!(r && r.ok);
        const errText = !ok ? ((r && (r.error || (r.result && r.result.error))) || "迁移失败") : "";
        paintProgress(pg || { percent: ok ? 100 : 0, stage: ok ? "完成" : "失败", detail: ok ? "" : errText, running: false, error: ok ? null : errText, logs: (r && r.result && r.result.log) || [] }, (r && r.result) ? r.result : null, done.assessment);
        const actions = $("#mig-progress-actions", mask);
        if (ok) {
          if (actions) actions.innerHTML = '<button class="btn btn-sm btn-signal" type="button" id="mig-progress-ok">完成</button>';
          const btn = $("#mig-progress-ok", mask);
          if (btn) btn.onclick = () => reloadFresh();
        } else {
          const fullLog = buildMigrationLog(p, done.target, errText, pg, r);
          if (actions) actions.innerHTML = '<button class="btn btn-sm" type="button" id="mig-copy-log">复制日志</button><button class="btn btn-sm btn-signal" type="button" id="mig-progress-ok">关闭</button>';
          const copyBtn = $("#mig-copy-log", mask);
          if (copyBtn) copyBtn.onclick = async () => { const doneCopy = await copyTextToClipboard(fullLog); toast(doneCopy ? "迁移日志已复制到剪贴板" : "复制失败，请展开步骤日志手动复制", !doneCopy); };
          const btn = $("#mig-progress-ok", mask);
          if (btn) btn.onclick = () => { closeProgress(); renderRows(); renderRight(); };
        }
        if (out) out.textContent = ok ? "迁移完成" : ("迁移未完成：" + errText);
        toast(ok ? "迁移完成" : "迁移未完成", !ok);
      } catch (e) {
        busy = false; if (progressTimer) { clearTimeout(progressTimer); progressTimer = null; }
        const msg = String(e);
        paintProgress({ percent: 0, stage: "失败", title: "迁移未完成", detail: msg, running: false, error: msg, logs: [] }, null, done.assessment);
        const actions = $("#mig-progress-actions", mask);
        const fullLog = buildMigrationLog(p, done.target, msg, null, null);
        if (actions) actions.innerHTML = '<button class="btn btn-sm" type="button" id="mig-copy-log">复制日志</button><button class="btn btn-sm btn-signal" type="button" id="mig-progress-ok">关闭</button>';
        const copyBtn = $("#mig-copy-log", mask);
        if (copyBtn) copyBtn.onclick = async () => { const doneCopy = await copyTextToClipboard(fullLog); toast(doneCopy ? "迁移日志已复制到剪贴板" : "复制失败，请展开步骤日志手动复制", !doneCopy); };
        const btn = $("#mig-progress-ok", mask);
        if (btn) btn.onclick = () => { closeProgress(); renderRows(); renderRight(); };
        if (out) out.textContent = "迁移失败：" + msg;
        toast("迁移失败：" + msg, true);
      }
    };
    if (body) body.onclick = (e) => {
      if (busy) return;
      const row = e.target.closest("[data-mig-row]"); if (!row) return;
      const p = progs.find((x) => x.id === row.dataset.migRow); if (!p) return;
      const assessBtn = e.target.closest("[data-mig-assess]"); const runBtn = e.target.closest("[data-mig-run]");
      if (assessBtn) { assess(p); return; }
      if (runBtn) { if (!runBtn.disabled) migrate(p); return; }
      select(p.id);
    };
    const acts = $$(".page-heading .heading-actions .btn", root);
    if (acts[0]) acts[0].onclick = () => { if (!busy) reloadFresh(); };
    if (acts[1]) acts[1].onclick = () => { if (busy) return; const p = progs.find((x) => x.id === selectedId); if (!p) return toast("先点击选中一个程序", true); if (!results.has(p.id)) { assess(p); return; } migrate(p); };
    const applyFilter = () => { const vis = visibleProgs(); if (!vis.some((p) => p.id === selectedId)) selectedId = vis[0] ? vis[0].id : null; paintChips(); renderRows(); renderRight(); };
    const searchInput = $(".toolbar .search input", root); if (searchInput) searchInput.oninput = () => { query = searchInput.value.trim().toLowerCase(); applyFilter(); };
    if (chipsEl) chipsEl.onclick = (e) => { const b = e.target.closest("[data-mig-chip]"); if (!b) return; filter = b.dataset.migChip; applyFilter(); };
    const tbtns = $$(".toolbar .toolbar-right .icon-btn", root); if (tbtns[0]) tbtns[0].onclick = () => { asc = !asc; renderRows(); }; if (tbtns[1]) tbtns[1].onclick = () => { if (!busy) reloadFresh(); };
    paintChips(); applyFilter();
  }
  /* ── 软件发现：真实 GitHub Release 数据 + 本地目录 ─────────────── */
  function discoveryTopicLabel(t) {
    return ({ system: "系统", productivity: "效率", files: "文件", network: "网络", media: "影音", dev: "开发" })[t] || t || "开源";
  }
  function discoveryTone(t) { return /^(green|blue|violet|teal|slate|amber|red)$/.test(String(t || "")) ? t : "green"; }
  function discoveryIcon(i) { const v = String(i || "cube").replace(/[^a-z0-9-]/gi, ""); return v ? ("ic-" + v) : "ic-cube"; }
  function discoveryStars(n) {
    const x = Number(n || 0);
    if (x >= 1000) { const v = Math.round(x / 100) / 10; return (String(v).replace(/\.0$/, "")) + "k"; }
    return String(x);
  }
  function discoverySavedSet() {
    try { const a = JSON.parse(localStorage.getItem("sd.discover.saved") || "[]"); return new Set((Array.isArray(a) ? a : []).map(function (x) { return String(x).toLowerCase(); })); } catch (_) { return new Set(); }
  }
  function discoverySavedSnapshots() {
    try { const o = JSON.parse(localStorage.getItem("sd.discover.saved.items") || "{}"); return (o && typeof o === "object" && !Array.isArray(o)) ? o : {}; } catch (_) { return {}; }
  }
  function discoverySnapshotItem(it) {
    return {
      repo: it.repo, program: it.program, description: it.description || "",
      topics: Array.isArray(it.topics) ? it.topics : [], stars: Number(it.stars || 0),
      license: it.license || "", icon: it.icon || "cube", tone: it.tone || "slate",
      collections: Array.isArray(it.collections) ? it.collections : [],
      latest_version: it.latest_version || "", tag: it.tag || "", release_date: it.release_date || "",
      prerelease: !!it.prerelease, html_url: it.html_url || "", status: it.status || "ok", error: it.error || ""
    };
  }
  function discoveryToggleSaved(repo, item) {
    const key = String(repo).toLowerCase();
    const set = discoverySavedSet();
    const on = !set.has(key);
    if (on) set.add(key); else set.delete(key);
    try { localStorage.setItem("sd.discover.saved", JSON.stringify(Array.from(set))); } catch (_) {}
    try {
      const snaps = discoverySavedSnapshots();
      if (on && item) snaps[key] = discoverySnapshotItem(item);
      else if (!on) delete snaps[key];
      localStorage.setItem("sd.discover.saved.items", JSON.stringify(snaps));
    } catch (_) {}
    return on;
  }
  function discoveryReleaseBullets(notes, fallback) {
    const lines = String(notes || "").split(/\r?\n/)
      .map(function (l) { return l.replace(/^\s*[-*+]\s+/, "").replace(/^#+\s*/, "").replace(/^>\s*/, "").trim(); })
      .filter(function (l) { return l && !/^\x60{3}/.test(l) && !/^!\[/.test(l) && !/^\[!/.test(l) && !/^<img/i.test(l); });
    const picked = lines.slice(0, 6);
    if (!picked.length) picked.push(fallback || "这个版本没有附带发布说明。");
    return '<ul>' + picked.map(function (l) { return '<li>' + esc(l.slice(0, 260)) + '</li>'; }).join("") + '</ul>';
  }
  function discoveryMarkdownHtml(md, fallback) {
    const text = String(md || "").trim();
    if (!text) return '<p>' + esc(fallback || "这个仓库还没有提供 README。") + '</p>';
    const lines = text.split(/\r?\n/);
    let html = "", inList = false, n = 0;
    for (const raw of lines) {
      const t = raw.trim();
      if (!t) { if (inList) { html += "</ul>"; inList = false; } continue; }
      if (n++ > 120) break;
      if (/^#{1,6}\s+/.test(t)) { if (inList) { html += "</ul>"; inList = false; } html += "<h3>" + esc(t.replace(/^#{1,6}\s+/, "")) + "</h3>"; }
      else if (/^[-*+]\s+/.test(t)) { if (!inList) { html += "<ul>"; inList = true; } html += "<li>" + esc(t.replace(/^[-*+]\s+/, "")) + "</li>"; }
      else { if (inList) { html += "</ul>"; inList = false; } if (/^!\[/.test(t) || /^\[!/.test(t) || /^\x60{3}/.test(t) || /^<img/i.test(t) || /^<a\s/i.test(t)) continue; html += "<p>" + esc(t.slice(0, 500)) + "</p>"; }
    }
    if (inList) html += "</ul>";
    return html || '<p>' + esc(fallback || "") + '</p>';
  }
  function discoveryAssetKind(a) {
    const plat = a.platform === "windows" ? "Windows" : (a.platform || "Unknown");
    const arch = a.arch === "x64" ? "x64" : a.arch === "arm64" ? "ARM64" : a.arch === "x86" ? "x86" : "";
    const l = String(a.name || "").toLowerCase();
    const form = /\.msi$/.test(l) ? "MSI" : /\.msix$/.test(l) ? "MSIX" : /\.zip$/.test(l) ? "便携压缩包" : /\.exe$/.test(l) ? "安装程序" : "资产";
    return [plat, arch, form].filter(Boolean).join(" ");
  }
  function discoveryCardHtml(item, installed, inSource, isSaved, isExtra) {
    const topics = Array.isArray(item.topics) ? item.topics : [];
    const collections = Array.isArray(item.collections) ? item.collections : [];
    const href = "discover-app.html?repo=" + encodeURIComponent(item.repo);
    const localVersion = installed ? String(installed.version || "") : "";
    const rec = (item.assets || []).find(function (a) { return a.recommended; });
    let badge = "", statusText = "", dotClass = "is-muted";
    if (inSource) { badge = '<span class="tag tag-ok">在更新源</span>'; statusText = "已在更新源"; dotClass = ""; }
    else if (installed) { badge = '<span class="tag tag-ok">已装</span>'; statusText = "已装" + (localVersion ? " " + localVersion : ""); dotClass = ""; }
    else if (!item.latest_version) { const err = item.status === "error"; badge = '<span class="tag ' + (err ? "tag-danger" : "tag-muted") + '">' + (err ? "读取失败" : "待刷新") + '</span>'; statusText = err ? "发布读取失败" : "等待刷新发布"; dotClass = err ? "is-red" : "is-muted"; }
    else if (item.prerelease) { badge = '<span class="tag tag-warn">预发布</span>'; statusText = "未安装 · 预发布"; dotClass = "is-muted"; }
    else { badge = '<span class="tag tag-muted">新入库</span>'; statusText = "未安装 · " + (rec ? "推荐安装包" : "待选资产"); dotClass = "is-muted"; }
    const ver = item.latest_version ? (esc(item.latest_version) + (item.release_date ? " · " + esc(String(item.release_date).slice(5)) : "")) : "等待刷新";
    const tags = topics.slice(0, 2).map(function (t) { return '<span class="tag tag-muted">' + esc(discoveryTopicLabel(t)) + '</span>'; }).join("") + (item.license ? '<span class="tag tag-muted">' + esc(item.license) + '</span>' : "");
    return '<article class="disc-card" data-repo="' + esc(item.repo) + '"' + (isExtra ? ' data-saved-extra="1"' : '') + ' data-topic="' + esc(topics[0] || "all") + '" data-stars="' + Number(item.stars || 0) + '" data-date="' + esc(item.release_date || "") + '" data-installed="' + (installed ? "1" : "0") + '" data-collections="' + esc(collections.join(" ")) + '">'
      + '<div class="disc-card-top"><span class="disc-cover tone-' + discoveryTone(item.tone) + '" aria-hidden="true"><svg class="icon"><use href="icons.svg#' + discoveryIcon(item.icon) + '"></use></svg></span>'
      + '<div class="disc-card-head"><div class="disc-card-name"><a href="' + href + '">' + esc(item.program) + '</a>' + badge + '</div><div class="disc-card-repo">' + esc(item.repo) + '</div></div></div>'
      + '<p class="disc-card-desc">' + esc(item.description || "") + '</p>'
      + '<div class="disc-card-tags">' + tags + '</div>'
      + '<div class="disc-card-meta"><span class="stars">★ ' + discoveryStars(item.stars) + '</span><span class="ver">' + ver + '</span></div>'
      + '<div class="disc-card-foot"><span class="disc-card-status"><span class="live-dot ' + dotClass + '"></span>' + esc(statusText) + '</span>'
      + '<span class="disc-card-actions"><a class="btn btn-sm btn-quiet" href="' + href + '">看发布</a>'
      + '<button class="icon-btn disc-save' + (isSaved ? " is-on" : "") + '" type="button" data-disc-save data-save-repo="' + esc(item.repo) + '" aria-pressed="' + (isSaved ? "true" : "false") + '" aria-label="' + (isSaved ? "移出合集" : "收进合集") + '" title="' + (isSaved ? "移出合集" : "收进合集") + '"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-tag"></use></svg></button></span></div>'
      + '</article>';
  }
  function discoveryHeroHtml(item, installed, inSource, isSaved) {
    const topics = Array.isArray(item.topics) ? item.topics : [];
    const rec = (item.assets || []).find(function (a) { return a.recommended; });
    const href = "discover-app.html?repo=" + encodeURIComponent(item.repo);
    const localVersion = installed ? String(installed.version || "") : "";
    let badge = "", badgeClass = "tag-muted";
    if (inSource) { badge = "已在更新源"; badgeClass = "tag-ok"; }
    else if (installed) { badge = "已装" + (localVersion ? " " + localVersion : ""); badgeClass = "tag-ok"; }
    else if (!item.latest_version) { badge = item.status === "error" ? "读取失败" : "等待刷新"; badgeClass = item.status === "error" ? "tag-danger" : "tag-muted"; }
    else if (item.prerelease) { badge = "预发布"; badgeClass = "tag-warn"; }
    else { badge = "未安装"; badgeClass = "tag-muted"; }
    const points = [];
    topics.slice(0, 2).forEach(function (t) { points.push('<span class="disc-point"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-check"></use></svg>' + esc(discoveryTopicLabel(t)) + '</span>'); });
    if (rec) points.push('<span class="disc-point"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-check"></use></svg>推荐安装包已标出</span>');
    if (points.length < 3) points.push('<span class="disc-point"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-check"></use></svg>' + esc(item.license || "开源许可") + '</span>');
    const meta = '<span>★ <strong>' + discoveryStars(item.stars) + '</strong> stars</span><span class="dot-sep">·</span><span>最新 <span class="mono">' + esc(item.latest_version || "—") + '</span></span>'
      + (item.release_date ? '<span class="dot-sep">·</span><span>发布于 ' + esc(item.release_date) + '</span>' : '')
      + (installed ? '<span class="dot-sep">·</span><span>本地 ' + esc(localVersion || "已安装") + '</span>' : '');
    return '<span class="disc-cover is-hero tone-' + discoveryTone(item.tone) + '" aria-hidden="true"><svg class="icon"><use href="icons.svg#' + discoveryIcon(item.icon) + '"></use></svg></span>'
      + '<div><div class="disc-hero-kicker"><span class="dot"></span><span>本周精选 · ' + esc(discoveryTopicLabel(topics[0])) + '</span><span class="tag ' + badgeClass + '">' + esc(badge) + '</span></div>'
      + '<div class="disc-hero-title-row"><h2 class="disc-hero-title">' + esc(item.program) + '</h2><span class="tag tag-github"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-github"></use></svg>GitHub Release</span></div>'
      + '<div class="disc-hero-repo">' + esc(item.repo) + ' · ' + esc(item.license || "—") + ' · Windows x64</div>'
      + '<p class="disc-hero-desc">' + esc(item.description || "") + '</p>'
      + '<div class="disc-hero-points">' + points.slice(0, 3).join("") + '</div>'
      + '<div class="disc-hero-meta">' + meta + '</div>'
      + '<div class="disc-hero-actions"><a class="btn btn-signal" href="' + href + '"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-arrow-right"></use></svg><span>查看发布与安装包</span></a>'
      + '<button class="btn' + (isSaved ? " is-on" : "") + '" type="button" data-disc-save data-save-repo="' + esc(item.repo) + '" aria-pressed="' + (isSaved ? "true" : "false") + '"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-tag"></use></svg><span>' + (isSaved ? "移出合集" : "收进合集") + '</span></button>'
      + '<span class="small muted">' + (inSource ? "已在更新源，每 6 小时核对一次" : "来自 GitHub Release，先校验再安装") + '</span></div></div>';
  }
  function discoveryPaintMirrors(root, settings) {
    const list = $("#disc-mirrors", root); if (!list) return;
    const mirror = String((settings && settings.mirror_url) || "").trim();
    const rows = [];
    if (mirror) rows.push({ id: "configured", name: "已配置下载镜像", tag: "当前", sub: mirror, active: true });
    rows.push({ id: "direct", name: "直连 GitHub", tag: "官方", sub: "release-assets.githubusercontent.com", active: !mirror });
    list.innerHTML = rows.map(function (r) {
      return '<div class="disc-mirror' + (r.active ? ' is-on' : '') + '" data-mirror="' + esc(r.id) + '" role="radio" aria-checked="' + (r.active ? 'true' : 'false') + '"><span class="disc-mirror-radio"></span><span class="disc-mirror-main"><span class="disc-mirror-name">' + esc(r.name) + '<span class="tag ' + (r.id === "configured" ? "tag-warn" : "tag-ok") + '">' + esc(r.tag) + '</span></span><span class="disc-mirror-sub">' + esc(r.sub) + '</span></span><span class="disc-mirror-latency">' + (r.active ? "当前" : "回退") + '</span></div>';
    }).join("");
    const now = $("#disc-mirror-now", root); if (now) now.textContent = mirror ? "当前：已配置镜像（失败回直连）" : "当前：直连 GitHub（官方）";
    const speed = $("#disc-speed-test", root); if (speed) { speed.textContent = "镜像设置"; speed.onclick = function () { goPage("settings.html"); }; }
  }
  async function renderDiscovery(opts) {
    const root = $(".page-inner");
    if (!root) return;
    const silent = !!(opts && opts.silent);
    if (!silent) {
      designLoadingShell("正在读取软件发现…", 6);
      const skGrid = $("#disc-grid", root); if (skGrid) skGrid.innerHTML = skeletonListHtml("正在读取开源软件上新…", 6);
      const skHero = $(".disc-hero", root); if (skHero) skHero.style.display = "none";
    }
    let data, progs = [], sources = [], settings = {};
    try {
      const res = await Promise.all([
        invoke("discovery_feed").catch(function (e) { return { ok: false, error: String(e) }; }),
        invoke("list_programs").catch(function () { return { ok: true, items: [] }; }),
        invoke("list_github_sources").catch(function () { return { ok: true, items: [] }; }),
        invoke("get_settings").catch(function () { return { ok: false }; })
      ]);
      data = res[0]; progs = (res[1] && res[1].items) || []; sources = (res[2] && res[2].items) || []; settings = (res[3] && res[3].settings) || {};
    } catch (e) { data = { ok: false, error: String(e) }; }
    root.innerHTML = PAGE_TEMPLATE;
    const items = (data && data.ok && Array.isArray(data.items)) ? data.items.slice() : [];
    const batchPage = Number((data && data.page) || 0);
    const batchHasMore = !!(data && data.has_more);
    const catalogSource = (data && data.source) || "seeds";
    const navBadge = $(".n-discover .nav-count"); if (navBadge) navBadge.textContent = String(items.length);
    if (!data || !data.ok) {
      const grid = $("#disc-grid", root); if (grid) grid.innerHTML = emptyHtml("发现读取失败", (data && data.error) || "请稍后重试");
      const hero = $(".disc-hero", root); if (hero) hero.style.display = "none";
      const cnt = $("#disc-count", root); if (cnt) cnt.textContent = "共 0 个，显示 0 个";
      return;
    }
    setTopMeta((catalogSource === "seeds" ? "后备目录" : "在线目录") + (batchPage ? " · 第 " + batchPage + " 批" : "") + " · 本批 " + items.length + " 个开源软件" + (data.checked_at ? " · 更新于 " + new Date(Number(data.checked_at) * 1000).toLocaleString() : " · 等待首次刷新"));
    const headingActions = $(".page-heading .heading-actions", root);
    if (headingActions) headingActions.innerHTML = '<button class="btn" type="button" id="disc-shuffle" title="从在线目录加载下一批仓库"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-refresh"></use></svg><span>换一批</span></button><button class="btn btn-signal" type="button" id="disc-refresh" title="刷新当前这一批的仓库信息"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-scan"></use></svg><span>刷新发布</span></button>';
    const installedByRepo = new Map();
    items.forEach(function (it) {
      const p = progs.find(function (x) { return String(x.name || "").trim().toLowerCase() === String(it.program || "").trim().toLowerCase(); });
      installedByRepo.set(String(it.repo || "").toLowerCase(), p || null);
    });
    const sourceSet = new Set(sources.map(function (s) { return String(s.repo || "").toLowerCase(); }));
    const saved = discoverySavedSet();
    const savedSnaps = discoverySavedSnapshots();
    const batchLower = new Set(items.map(function (it) { return String(it.repo || "").toLowerCase(); }));
    const extraItems = [];
    saved.forEach(function (repoKey) {
      if (batchLower.has(repoKey)) return;
      const snap = savedSnaps[repoKey];
      if (snap && snap.repo) { extraItems.push(snap); return; }
      const tail = repoKey.split("/").pop() || repoKey;
      extraItems.push({ repo: repoKey, program: tail, description: "已收进合集的软件；点「看发布」读取最新信息。", topics: [], stars: 0, license: "", icon: "cube", tone: "slate", collections: [], latest_version: "", tag: "", release_date: "", prerelease: false, html_url: "", status: "pending", error: "", assets: [] });
    });
    const installedFor = function (it) {
      const byRepo = installedByRepo.get(String(it.repo || "").toLowerCase()); if (byRepo) return byRepo;
      return progs.find(function (x) { return String(x.name || "").trim().toLowerCase() === String(it.program || "").trim().toLowerCase(); }) || null;
    };
    const featured = items.find(function (it) { return String(it.repo).toLowerCase() === "microsoft/powertoys" && it.latest_version; }) || items.find(function (it) { return it.latest_version; }) || items[0];
    const hero = $(".disc-hero", root);
    if (hero && featured) { hero.style.display = ""; hero.innerHTML = discoveryHeroHtml(featured, installedFor(featured), sourceSet.has(String(featured.repo).toLowerCase()), saved.has(String(featured.repo).toLowerCase())); }
    else if (hero) hero.style.display = "none";
    const grid = $("#disc-grid", root);
    if (grid) grid.innerHTML = items.map(function (it) { return discoveryCardHtml(it, installedFor(it), sourceSet.has(String(it.repo).toLowerCase()), saved.has(String(it.repo).toLowerCase())); }).join("")
      + extraItems.map(function (it) { return discoveryCardHtml(it, installedFor(it), sourceSet.has(String(it.repo).toLowerCase()), true, true); }).join("");
    if (grid && !items.length && !extraItems.length) grid.innerHTML = emptyHtml("这一批目录是空的", "点「换一批」看看下一批，或稍后再刷新。");
    const hotCount = items.filter(function (it) { return Number(it.stars || 0) >= 40000; }).length;
    const gemCount = items.filter(function (it) { return Number(it.stars || 0) < 40000; }).length;
    $$("[data-feed-count]", root).forEach(function (el) { const k = el.getAttribute("data-feed-count"); el.textContent = k === "hot" ? String(hotCount) : k === "gems" ? String(gemCount) : String(items.length); });
    const savedNow = discoverySavedSet();
    $$("#disc-collections [data-collection]", root).forEach(function (b) {
      const col = b.getAttribute("data-collection");
      const count = col === "all" ? items.length : col === "saved" ? discoverySavedSet().size : items.filter(function (it) { return (it.collections || []).indexOf(col) !== -1; }).length;
      const c = b.querySelector(".disc-coll-count"); if (c) c.textContent = String(count);
    });
    const recent = $(".disc-recent", root);
    if (recent) {
      const top3 = items.slice().sort(function (a, b) { return String(b.release_date || "").localeCompare(String(a.release_date || "")); }).slice(0, 3);
      recent.innerHTML = '<div class="block-title">目录里的最近更新</div>' + top3.map(function (it) {
        return '<a class="disc-recent-row" href="discover-app.html?repo=' + encodeURIComponent(it.repo) + '"><span class="disc-recent-ico"><svg class="icon" aria-hidden="true"><use href="icons.svg#' + discoveryIcon(it.icon) + '"></use></svg></span><span>' + esc(it.program) + '</span><span class="small">' + esc(it.release_date ? String(it.release_date).slice(5) : "待刷新") + '</span></a>';
      }).join("");
    }
    discoveryPaintMirrors(root, settings);
    const countEl = $("#disc-count", root);
    const cards = grid ? $$(".disc-card", grid) : [];
    let feed = "recent", topic = "all", collection = "all", query = "", hideInstalled = false;
    function apply() {
      if (!grid) return;
      cards.forEach(function (c) { c.hidden = true; });
      let list = cards.slice();
      if (feed === "hot") list.sort(function (a, b) { return Number(b.dataset.stars) - Number(a.dataset.stars); });
      else if (feed === "gems") list = list.filter(function (c) { return Number(c.dataset.stars) < 40000; }).sort(function (a, b) { return Number(b.dataset.stars) - Number(a.dataset.stars); });
      else list.sort(function (a, b) { return String(b.dataset.date || "").localeCompare(String(a.dataset.date || "")); });
      let visible = 0;
      list.forEach(function (c) {
        const okTopic = topic === "all" || c.dataset.topic === topic;
        const okColl = collection === "all" || (collection === "saved" ? discoverySavedSet().has(String(c.dataset.repo || "").toLowerCase()) : String(c.dataset.collections || "").split(/\s+/).indexOf(collection) !== -1);
        const okExtra = c.dataset.savedExtra !== "1" || collection === "saved";
        const okInstalled = !hideInstalled || c.dataset.installed !== "1";
        const okQuery = !query || String(c.textContent || "").toLowerCase().indexOf(query) !== -1;
        const show = okTopic && okColl && okInstalled && okQuery && okExtra;
        c.hidden = !show; if (show) visible++;
        grid.appendChild(c);
      });
      if (countEl) countEl.textContent = collection === "saved" ? ("已收进 " + discoverySavedSet().size + " 个，显示 " + visible + " 个") : ("本批 " + items.length + " 个，显示 " + visible + " 个" + (batchPage ? " · 第 " + batchPage + " 批" : ""));
      const emptyEl = $("#disc-empty", root);
      if (emptyEl) {
        const showEmpty = visible === 0 && !query;
        emptyEl.hidden = !showEmpty;
        if (showEmpty) emptyEl.textContent = collection === "saved" ? "还没有收进的软件。点任意软件上的「收进合集」，它就会出现在这里，只保存在本机。" : "本批没有匹配这个筛选的软件。换一批看看，或者把筛选改回「全部」。";
      }
    }
    const tabs = $$("#disc-tabs [data-feed]", root);
    tabs.forEach(function (b) { b.onclick = function () { feed = b.getAttribute("data-feed"); tabs.forEach(function (x) { const on = x === b; x.classList.toggle("is-on", on); x.setAttribute("aria-selected", on ? "true" : "false"); }); apply(); }; });
    const topicEls = $$("#disc-topics [data-topic]", root);
    topicEls.forEach(function (b) { b.onclick = function () { topic = b.getAttribute("data-topic"); topicEls.forEach(function (x) { x.classList.toggle("is-on", x === b); }); apply(); }; });
    const collEls = $$("#disc-collections [data-collection]", root);
    collEls.forEach(function (b) { b.onclick = function () { collection = b.getAttribute("data-collection"); collEls.forEach(function (x) { x.classList.toggle("is-on", x === b); }); apply(); }; });
    const search = $("#disc-search", root); if (search) search.oninput = function () { query = search.value.trim().toLowerCase(); apply(); };
    const hide = $("#disc-hide-installed", root); if (hide) hide.onchange = function () { hideInstalled = hide.checked; apply(); };
    const shuffle = $("#disc-shuffle", root);
    if (shuffle) shuffle.onclick = async function () {
      if (shuffle.disabled) return;
      shuffle.disabled = true; const old = shuffle.innerHTML; shuffle.textContent = "换一批中…";
      const willWrap = !!batchPage && !batchHasMore;
      const nextPage = (!batchPage || batchHasMore) ? (batchPage || 0) + 1 : 1;
      setTopMeta("正在加载第 " + nextPage + " 批仓库…");
      try {
        const r = await invoke("discovery_refresh", { page: nextPage });
        if (r && r.ok) {
          if (page === "discover") { await renderDiscovery({ silent: true }); if (willWrap) toast("已经是最后一批，回到第 1 批"); }
        } else {
          toast((r && r.error) || "换一批失败", true);
          setTopMeta((catalogSource === "seeds" ? "后备目录" : "在线目录") + (batchPage ? " · 第 " + batchPage + " 批" : "") + " · 本批 " + items.length + " 个开源软件");
          shuffle.disabled = false; shuffle.innerHTML = old;
        }
      } catch (e) {
        toast("换一批失败：" + String(e), true);
        shuffle.disabled = false; shuffle.innerHTML = old;
      }
    };
    const refresh = $("#disc-refresh", root);
    if (refresh) refresh.onclick = async function () {
      if (refresh.disabled) return; refresh.disabled = true; const old = refresh.innerHTML; refresh.textContent = "刷新中…";
      setTopMeta("正在刷新这一批仓库信息…");
      try {
        const r = await invoke("discovery_refresh");
        if (r && r.ok) { toast("已刷新本批 " + (r.fetched || 0) + " 个仓库" + (r.page ? "（第 " + r.page + " 批）" : "")); if (page === "discover") await renderDiscovery({ silent: true }); }
        else { toast((r && r.error) || "刷新发现失败", true); refresh.disabled = false; refresh.innerHTML = old; }
      } catch (e) { toast("刷新发现失败：" + String(e), true); refresh.disabled = false; refresh.innerHTML = old; }
    };
    root.onclick = function (e) {
      const b = e.target.closest ? e.target.closest("[data-disc-save]") : null;
      if (!b) return;
      const repo = b.getAttribute("data-save-repo") || ""; if (!repo) return;
      const savedItem = items.find(function (it) { return String(it.repo || "").toLowerCase() === repo.toLowerCase(); }) || extraItems.find(function (it) { return String(it.repo || "").toLowerCase() === repo.toLowerCase(); }) || null;
      const on = discoveryToggleSaved(repo, savedItem);
      $$("[data-save-repo]", root).forEach(function (x) {
        if (String(x.getAttribute("data-save-repo") || "").toLowerCase() !== repo.toLowerCase()) return;
        x.classList.toggle("is-on", on); x.setAttribute("aria-pressed", on ? "true" : "false");
        const lab = x.querySelector("span"); if (lab) lab.textContent = on ? "移出合集" : "收进合集";
        x.setAttribute("aria-label", on ? "移出合集" : "收进合集"); x.setAttribute("title", on ? "移出合集" : "收进合集");
      });
      const sc = $("#disc-saved-count", root);
      if (sc) sc.textContent = String(discoverySavedSet().size);
      toast(on ? ("已收进合集：" + repo.split("/").pop() + " · 在右侧「我的合集 → 我收进的」查看") : ("已移出合集：" + repo.split("/").pop()));
      if (collection === "saved") apply();
    };
    apply();
    if (data.stale) {
      window.setTimeout(async function () {
        if (page !== "discover") return;
        try {
          setTopMeta("正在从在线目录更新软件发现…");
          const r = await invoke("discovery_refresh");
          if (page !== "discover") return;
          if (r && r.ok) await renderDiscovery({ silent: true });
          else { toast((r && r.error) || "刷新发现失败", true); setTopMeta((catalogSource === "seeds" ? "后备目录" : "在线目录") + " " + items.length + " 个 · 刷新失败"); }
        } catch (e) { toast("刷新发现失败：" + String(e), true); }
      }, 120);
    }
  }
  function discoverySetKv(container, label, value) {
    if (!container) return;
    const dts = $$("dt", container);
    for (const dt of dts) {
      if (dt.textContent.trim() === label) { const dd = dt.nextElementSibling; if (dd) dd.textContent = value; return; }
    }
  }
  async function renderDiscoveryApp() {
    const root = $(".page-inner"); if (!root) return;
    designLoadingShell("正在读取软件详情…", 6);
    const repo = (new URLSearchParams(location.search).get("repo") || "microsoft/PowerToys").trim();
    let res, progs = [], sources = [], settings = {};
    try {
      const all = await Promise.all([
        invoke("discovery_detail", { repo }).catch(function (e) { return { ok: false, error: String(e) }; }),
        invoke("list_github_sources").catch(function () { return { ok: true, items: [] }; }),
        invoke("list_programs").catch(function () { return { ok: true, items: [] }; }),
        invoke("get_settings").catch(function () { return { ok: false }; })
      ]);
      res = all[0]; sources = (all[1] && all[1].items) || []; progs = (all[2] && all[2].items) || []; settings = (all[3] && all[3].settings) || {};
    } catch (e) { res = { ok: false, error: String(e) }; }
    root.innerHTML = PAGE_TEMPLATE;
    if (!res || !res.ok) {
      const w = $(".wizard", root); if (w) w.innerHTML = emptyHtml("软件详情读取失败", (res && res.error) || "请稍后重试");
      const hero = $(".disc-apphero", root); if (hero) hero.style.display = "none";
      return;
    }
    const item = res.item || {};
    const installed = progs.find(function (p) { return String(p.name || "").trim().toLowerCase() === String(item.program || "").trim().toLowerCase(); }) || null;
    const inSource = sources.some(function (s) { return String(s.repo || "").toLowerCase() === String(item.repo || "").toLowerCase(); });
    const savedSet = discoverySavedSet();
    document.title = (item.program || "软件详情") + " · 软件详情 · StackDeck";
    setTopMeta((item.repo || "") + " · GitHub Release");
    const h1 = $("h1", root); if (h1) h1.textContent = item.program || "软件详情";
    const lede = $(".page-lede", root); if (lede) lede.textContent = item.description || "来自 GitHub Release 的软件详情。";
    const headingActions = $(".page-heading .heading-actions", root);
    if (headingActions) headingActions.innerHTML = '<a class="btn" href="discover.html"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-arrow-back"></use></svg><span>返回发现</span></a><button class="btn" type="button" id="disc-open-repo" title="在浏览器打开 GitHub 仓库"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-github"></use></svg><span>仓库直达</span></button><button class="btn" type="button" id="disc-add-source"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-plus"></use></svg><span>' + (inSource ? "重新写入更新源" : "加入更新源") + '</span></button><button class="btn btn-signal" type="button" id="disc-install"><svg class="icon icon-sm" aria-hidden="true"><use href="icons.svg#ic-download"></use></svg><span>安装</span></button>';
    // 仓库直达：直接打开 GitHub 仓库首页（与更新源里的仓库入口一致）。
    const repoUrl = /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(String(item.repo || "")) ? ("https://github.com/" + String(item.repo).trim()) : "";
    const openRepo = async function () {
      if (!repoUrl) return;
      try { const out = await invoke("open_external_url", { url: repoUrl }); if (!out || !out.ok) toast("没能打开仓库页面", true); } catch (_) { toast("没能打开仓库页面", true); }
    };
    ["#disc-open-repo", "#disc-open-repo-card"].forEach(function (sel) {
      const b = $(sel, root); if (!b) return;
      if (!repoUrl) b.disabled = true; else b.onclick = openRepo;
    });
    const hero = $(".disc-apphero", root);
    const rec = (item.assets || []).find(function (a) { return a.recommended; });
    if (hero) {
      hero.innerHTML = '<span class="disc-cover is-lg tone-' + discoveryTone(item.tone) + '" aria-hidden="true"><svg class="icon"><use href="icons.svg#' + discoveryIcon(item.icon) + '"></use></svg></span>'
        + '<div class="disc-apphero-main"><div class="disc-apphero-title"><h2>' + esc(item.program || "") + '</h2><span class="tag tag-github"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-github"></use></svg>GitHub Release</span>'
        + (installed ? '<span class="tag tag-ok">已装 ' + esc(installed.version || "") + '</span>' : '') + (inSource ? '<span class="tag tag-ok">已在更新源</span>' : '') + '</div>'
        + '<div class="disc-apphero-repo">' + esc(item.repo || "") + ' · ' + esc(item.license || "—") + ' · Windows x64</div>'
        + '<p class="disc-apphero-desc">' + esc(item.description || "") + '</p>'
        + '<div class="disc-apphero-stats"><span><strong>' + discoveryStars(item.stars) + '</strong>Stars</span><span><strong>' + esc(item.latest_version || "—") + '</strong>最新稳定版</span><span><strong>' + (rec ? human(rec.size) : "—") + '</strong>推荐安装包</span><span><strong>' + esc(item.release_date || "—") + '</strong>发布日期</span><span><strong>' + String((item.assets || []).length) + '</strong>发布资产</span></div></div>';
    }
    const cols = $$(".wizard > .stack-sm", root);
    const mainCol = cols[0], sideCol = cols[1];
    let selectedAssetId = 0;
    if (mainCol) {
      const mcards = $$(":scope > .card", mainCol);
      const releaseCard = mcards[0], assetsCard = mcards[1], readmeCard = mcards[2], versionsCard = mcards[3];
      if (releaseCard) {
        const t = $(".card-head h2", releaseCard); if (t) t.textContent = (item.latest_version || "最新") + " 更新了什么";
        const note = $(".card-head .card-note", releaseCard); if (note) note.textContent = (item.release_date || "日期未提供") + (item.prerelease ? " · 预发布" : " · 稳定版") + (installed ? " · 本地 " + (installed.version || "已安装") : "");
        const cmp = $(".version-compare", releaseCard);
        if (cmp) cmp.innerHTML = installed && installed.version ? '<span class="from">' + esc(installed.version) + '</span><span class="arrow">→</span><span class="to">' + esc(item.latest_version || "未知") + '</span>' : '<span class="to">' + esc(item.tag || item.latest_version || "尚未刷新") + '</span>';
        const rn = $(".release-note", releaseCard); if (rn) rn.innerHTML = discoveryReleaseBullets(item.release_notes, item.description);
        const lk = $(".link-btn", releaseCard);
        if (lk) { if (item.html_url) lk.onclick = function () { invoke("open_external_url", { url: item.html_url }); }; else { lk.disabled = true; lk.style.display = "none"; } }
      }
      selectedAssetId = rec ? rec.id : (((item.assets || [])[0] || {}).id || 0);
      if (assetsCard) {
        const h = $(".card-head h2", assetsCard); if (h) h.textContent = "这版提供了 " + String((item.assets || []).length) + " 个资产";
        const n = $(".card-head .card-note", assetsCard); if (n) n.textContent = "本机 Windows x64 · 已默认选中推荐资产";
        const box = $("#disc-assets", assetsCard);
        const assets = (item.assets || []).slice().sort(function (a, b) { return ((b.recommended ? 1 : 0) - (a.recommended ? 1 : 0)) || ((a.platform === "windows" ? 0 : 1) - (b.platform === "windows" ? 0 : 1)) || String(a.name || "").localeCompare(String(b.name || "")); });
        if (box) {
          box.innerHTML = assets.length ? assets.map(function (a) {
            const on = a.id === selectedAssetId;
            const kind = discoveryAssetKind(a);
            return '<button class="disc-asset' + (on ? " is-on" : "") + '" type="button" data-asset-id="' + Number(a.id || 0) + '" data-asset="' + esc(a.name || "") + '" data-size="' + esc(human(a.size || 0)) + '" data-kind="' + esc(kind) + '"><span class="disc-asset-radio" aria-hidden="true"></span><span class="disc-asset-main"><span class="disc-asset-name">' + esc(a.name || "") + '</span><span class="disc-asset-sub">' + (a.recommended ? '<span class="tag tag-ok">推荐</span>' : '') + (a.platform === "windows" ? '<span class="tag tag-muted">Windows</span>' : '<span class="tag tag-warn">' + esc(a.platform || "其他平台") + '</span>') + (a.sha256 ? '<span>有 SHA-256</span>' : '<span class="tag tag-warn">缺摘要</span>') + '</span></span><span class="disc-asset-size">' + esc(human(a.size || 0)) + '</span></button>';
          }).join("") : '<p class="small muted" style="margin:0">这个发布没有资产。</p>';
          const selected = assets.find(function (a) { return a.id === selectedAssetId; }) || assets[0] || null;
          const sumName = $("#disc-summary-name", root); if (sumName && selected) sumName.textContent = selected.name || "";
          const sumKind = $("#disc-summary-kind", root); if (sumKind && selected) sumKind.textContent = discoveryAssetKind(selected);
          const sumSize = $("#disc-summary-size", root); if (sumSize && selected) sumSize.textContent = human(selected.size || 0);
          $$(".disc-asset", box).forEach(function (b) {
            b.onclick = function () {
              selectedAssetId = Number(b.getAttribute("data-asset-id") || 0);
              $$(".disc-asset", box).forEach(function (x) { x.classList.toggle("is-on", x === b); });
              const n2 = $("#disc-summary-name", root); if (n2) n2.textContent = b.getAttribute("data-asset") || "";
              const s2 = $("#disc-summary-size", root); if (s2) s2.textContent = b.getAttribute("data-size") || "";
              const k2 = $("#disc-summary-kind", root); if (k2) k2.textContent = b.getAttribute("data-kind") || "";
            };
          });
        }
        const foot = $(".panel-foot", assetsCard);
        if (foot) foot.innerHTML = '<span class="small muted">资产列表来自 GitHub Release；加入更新源前会保留选中文件与 SHA-256。</span>';
      }
      if (readmeCard) {
        const rm = $(".disc-readme", readmeCard);
        if (rm) rm.innerHTML = discoveryMarkdownHtml(item.readme, item.description || "这个仓库还没有提供 README。");
        const n = $(".card-head .card-note", readmeCard); if (n) n.textContent = "仓库原文节选 · 图片与外部链接不在此加载";
      }
      if (versionsCard) {
        const body = $(".card-body", versionsCard);
        if (body) body.innerHTML = '<div class="disc-version"><div class="disc-version-main"><div class="disc-version-tag">' + esc(item.tag || ("v" + (item.latest_version || ""))) + ' <span class="tag tag-ok">当前</span></div><div class="disc-version-note">' + esc(item.release_date || "日期未提供") + (item.prerelease ? " · 预发布" : " · 稳定版") + '</div></div>' + (item.html_url ? '<button class="btn btn-sm btn-quiet" type="button" id="disc-open-release">打开发布页</button>' : '') + '</div><p class="small muted" style="margin:8px 0 0">这里只展示当前拉取到的最新发布；其它历史版本请到 GitHub Release 页面查看。</p>';
        const ob = $("#disc-open-release", versionsCard); if (ob) ob.onclick = function () { invoke("open_external_url", { url: item.html_url }); };
      }
    }
    if (sideCol) {
      const scards = $$(":scope > .card", sideCol);
      const sourceCard = scards[0], dlCard = scards[1];
      if (sourceCard) {
        const sr = $(".src-repo", sourceCard); if (sr) sr.textContent = item.repo || "";
        const ss = $(".src-sub", sourceCard); if (ss) ss.textContent = "github.com/" + (item.repo || "");
        discoverySetKv(sourceCard, "许可证", item.license || "—");
        discoverySetKv(sourceCard, "Stars", discoveryStars(item.stars));
        discoverySetKv(sourceCard, "最新标签", item.tag || ("v" + (item.latest_version || "")) || "—");
        discoverySetKv(sourceCard, "发布时间", item.release_date || "—");
        discoverySetKv(sourceCard, "平台", "Windows · x64 / ARM64");
        discoverySetKv(sourceCard, "所在合集", (item.collections || []).map(function (c) { return ({ basics: "装机必备", productivity: "效率工具", dev: "开发环境", media: "影音转码" })[c] || c; }).join(" · ") || "未分类");
      }
      if (dlCard) {
        const mirror = String(settings.mirror_url || "").trim();
        discoverySetKv(dlCard, "下载源", mirror ? "已配置镜像（失败回直连）" : "直连 GitHub（官方）");
        discoverySetKv(dlCard, "镜像策略", mirror ? "使用设置中的镜像前缀" : "直连（未配置镜像）");
        discoverySetKv(dlCard, "完整性", "SHA-256 对照 GitHub digest");
        discoverySetKv(dlCard, "签名", "Windows 代码签名 · 发布者匹配");
      }
    }
    const addBtn = $("#disc-add-source", root);
    if (addBtn) {
      if (!item.assets || !item.assets.length) { addBtn.disabled = true; addBtn.textContent = "没有可用资产"; }
      addBtn.onclick = async function () {
        if (addBtn.disabled) return;
        addBtn.disabled = true; const old = addBtn.textContent; addBtn.textContent = "写入中…";
        try {
          const out = await invoke("discovery_add_source", { repo: item.repo, assetId: selectedAssetId });
          if (out && out.ok) { toast("已加入更新源：" + item.program + " · " + (out.asset || "")); addBtn.textContent = "已在更新源"; }
          else { toast((out && out.error) || "加入更新源失败", true); addBtn.textContent = old; addBtn.disabled = false; }
        } catch (e) { toast("加入更新源失败：" + String(e), true); addBtn.textContent = old; addBtn.disabled = false; }
      };
    }
    const installBtn = $("#disc-install", root);
    if (installBtn) {
      if (!item.assets || !item.assets.length) { installBtn.disabled = true; installBtn.textContent = "没有可用资产"; }
      installBtn.onclick = async function () {
        if (installBtn.disabled) return;
        const old = installBtn.innerHTML;
        installBtn.disabled = true; if (addBtn) addBtn.disabled = true;
        const label = function (text) { const sp = installBtn.querySelector("span"); const el = sp || installBtn; if (el.textContent !== text) el.textContent = text; };
        try {
          label("加入更新源…");
          const out = await invoke("discovery_add_source", { repo: item.repo, assetId: selectedAssetId });
          if (!out || !out.ok) throw new Error((out && out.error) || "加入更新源失败");
          if (addBtn) { addBtn.textContent = "已在更新源"; addBtn.disabled = false; }
          label("下载中…");
          let timer = null;
          try {
            timer = window.setInterval(async function () {
              try { const p = await invoke("download_progress", { id: out.id }); if (p && p.ok && p.percent != null) label("下载中 " + Math.max(0, Math.min(100, Number(p.percent))) + "%"); } catch (_) {}
            }, 500);
            const dl = await invoke("download_update", { id: out.id });
            if (!dl || !dl.ok) throw new Error((dl && (dl.message || dl.error)) || "下载或校验失败");
          } finally { if (timer) window.clearInterval(timer); }
          label("正在安装…");
          setTopMeta("正在安装 " + (item.program || "") + "…");
          const up = await invoke("run_upgrade", { id: out.id, allowUnsigned: true });
          if (!up || !up.ok) throw new Error((up && (up.error || up.message)) || "安装失败");
          label("已安装");
          toast((item.program || "软件") + " " + (up.message || "安装完成"));
          setTopMeta((item.repo || "") + " · 已安装");
          if (window.__sdTaskCenter && window.__sdTaskCenter.poll) window.__sdTaskCenter.poll();
        } catch (e) {
          toast("安装失败：" + String((e && e.message) || e), true);
          installBtn.innerHTML = old; installBtn.disabled = false;
          if (addBtn && addBtn.textContent === "已在更新源") addBtn.disabled = false;
        }
      };
    }
  }

  /* ── 无刷新页面切换（页内路由）：只替换内容区，保留侧栏/顶栏/导航计数与脚本状态 ── */
  const routes = {
    all: renderAllPage, updates: renderUpdates, uninstall: renderUninstall, install: renderInstall,
    installers: renderInstallers, capture: renderCapture, migrate: renderMigrate, drivers: renderDrivers,
    sources: pageSources, discover: renderDiscovery, "discover-app": renderDiscoveryApp, history: pageHistory, activity: pageActivity, settings: pageSettings,
  };
  let routerReady = false;
  let routeKey = location.pathname + location.search;
  const PAGE_ALIASES = { index: "all", capture: "install" };
  function pageNameFromUrl(u) {
    let name = (u.pathname.split("/").pop() || "").replace(/\.html$/i, "");
    if (!name) name = "all";
    return PAGE_ALIASES[name] || name;
  }
  function runPageCleanups() {
    const list = pageCleanups; pageCleanups = [];
    for (const fn of list) { try { fn(); } catch (_) {} }
  }
  async function goPage(rawHref, opts) {
    opts = opts || {};
    let url;
    try { url = new URL(rawHref, location.href); } catch (_) { if (opts.replace) location.replace(rawHref); else location.href = rawHref; return; }
    if (url.origin !== location.origin) { if (opts.replace) location.replace(url.href); else location.href = url.href; return; }
    const targetPage = pageNameFromUrl(url);
    if (!routes[targetPage]) { if (opts.replace) location.replace(url.href); else location.href = url.href; return; }
    const fetchUrl = url.origin + url.pathname + url.search;
    const seq = ++navSeq;
    let html;
    try {
      const res = await fetch(fetchUrl, { cache: "no-store" });
      if (!res.ok) throw new Error("HTTP " + res.status);
      html = await res.text();
    } catch (_) {
      if (opts.replace) location.replace(url.href); else location.href = url.href;
      return;
    }
    if (seq !== navSeq) return;
    const doc = new DOMParser().parseFromString(html, "text/html");
    const newInner = doc.querySelector(".page-inner");
    const oldInner = $(".page-inner");
    if (!newInner || !oldInner) { if (opts.replace) location.replace(url.href); else location.href = url.href; return; }
    saveNavCounts();
    runPageCleanups();
    if (updateStateUnlisten) { try { updateStateUnlisten(); } catch (_) {} updateStateUnlisten = null; }
    $$("#sd-dialog-mask, #web-edit-dialog, #up-result-mask, #mig-progress-mask, #sd-capture-modal, #sd-trace-modal, #sd-update-modal").forEach((el) => el.remove());
    const rail = $(".rail"); const newRail = doc.querySelector(".rail");
    if (rail && newRail) { const act = newRail.getAttribute("data-active"); if (act != null) rail.setAttribute("data-active", act); }
    const crumb = $(".topbar .crumb-current"); const newCrumb = doc.querySelector(".topbar .crumb-current");
    if (crumb && newCrumb) crumb.textContent = newCrumb.textContent;
    const topbar = $(".topbar"); const newTopbar = doc.querySelector(".topbar");
    if (topbar && newTopbar) { const tone = newTopbar.getAttribute("data-tone"); if (tone != null) topbar.setAttribute("data-tone", tone); }
    const topmeta = $(".topmeta"); if (topmeta) topmeta.textContent = "";
    if (doc.title) document.title = doc.title;
    const imported = document.importNode(newInner, true);
    oldInner.replaceWith(imported);
    PAGE_TEMPLATE = newInner.innerHTML;
    page = targetPage;
    routeKey = url.pathname + url.search;
    pageInvokeKeys = new Set();
    try { if (opts.replace) history.replaceState({ sdPage: page }, "", url.href); else history.pushState({ sdPage: page }, "", url.href); } catch (_) {}
    refreshNavCounts().catch(() => {});
    imported.scrollTop = 0;
    window.scrollTo(0, 0);
    try {
      clearDemo();
      await routes[page]();
      if (seq !== navSeq) return;
      ready();
      savePageCacheKeys();
      saveNavCounts();
      if (window.__sdLang === "en-US") { applyLanguage(); startLanguageObserver(); }
      if (url.hash) { let anchor = null; try { anchor = document.getElementById(decodeURIComponent(url.hash.slice(1))); } catch (_) {} if (anchor) anchor.scrollIntoView({ block: "start" }); }
    } catch (e) {
      console.warn("StackDeck runtime:", e);
      logDiag("error", "route", (e && (e.stack || e.message)) || e);
      if (opts.replace) location.replace(url.href); else location.href = url.href;
    }
  }
  function initRouter() {
    document.addEventListener("click", (e) => {
      if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
      const a = e.target && e.target.closest ? e.target.closest("a[href]") : null;
      if (!a) return;
      if (a.target && a.target !== "_self") return;
      if (a.hasAttribute("download")) return;
      const raw = a.getAttribute("href") || "";
      if (!raw || raw.charAt(0) === "#" || /^(mailto:|tel:|javascript:)/i.test(raw)) return;
      let url; try { url = new URL(raw, location.href); } catch (_) { return; }
      if (url.origin !== location.origin) return;
      if (!/\.html$/i.test(url.pathname)) return;
      if (url.pathname === location.pathname && url.search === location.search) {
        if (url.hash && url.hash !== location.hash) return;
        e.preventDefault();
        return;
      }
      if (!routes[pageNameFromUrl(url)]) return;
      e.preventDefault();
      goPage(url.href);
    });
    window.addEventListener("popstate", () => {
      if (!routerReady) return;
      // 同一页面里的 hash 切换（设置页分组、页内锚点）由浏览器自己滚动定位；整页重渲染会闪屏。
      if (location.pathname + location.search === routeKey) return;
      goPage(location.href, { replace: true });
    });
  }
  /* ── 启动 ─────────────────────────────────────── */
  (async function boot() {
    wireChrome();
    markAdmin();
    setupTaskCenter();
    try {
      try {
        const ls = await invoke("get_settings");
        if (ls && ls.ok && ls.settings) {
          if (ls.settings.theme && window.SDTheme) window.SDTheme.apply(ls.settings.theme);
          if (ls.settings.language === "en-US") window.__sdLang = "en-US";
        }
      } catch (_) {}
      const bindRailVersionCheck = (version) => {
        let checking = false;
        $$(".rail-version").forEach((el) => {
          el.textContent = "v" + version;
          el.setAttribute("role", "button");
          el.setAttribute("tabindex", "0");
          el.setAttribute("title", "点击检查 StackDeck 更新");
          el.setAttribute("aria-label", "当前版本 v" + version + "，点击检查更新");
          el.classList.add("is-checkable");
          const run = async () => {
            if (checking) return;
            checking = true;
            const original = el.textContent;
            el.textContent = "检查中…";
            toast("正在检查 StackDeck 更新…");
            try {
              const v = await invoke("check_for_update", { manual: true });
              const ver = v && v.version ? String(v.version) : "";
              if (v && (v.phase === "available" || v.phase === "downloaded" || v.phase === "downloading" || v.phase === "installing")) {
                openUpdateDialog(v, version);
              } else if (v && v.phase === "upToDate") {
                toast("已是最新版本 v" + version);
              } else if (v && v.phase === "checking") {
                toast("正在检查更新…");
              } else if (v && v.phase === "error") {
                toast("检查更新失败：" + (v.error || "请稍后重试"), true);
              } else {
                toast("检查更新完成");
              }
            } catch (e) {
              toast("检查更新失败：" + String(e || "请稍后重试"), true);
            } finally {
              checking = false;
              el.textContent = original;
            }
          };
          el.onclick = run;
          el.onkeydown = (e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); run(); } };
        });
      };
      try {
        const ai = await invoke("app_info");
        if (ai && ai.ok && ai.version) {
          const version = String(ai.version);
          bindRailVersionCheck(version);
          const aboutVer = $("#about .version-chip"); if (aboutVer) aboutVer.textContent = "v" + version;
          $$(".footer-bar .mono").forEach((el) => { if (el.textContent.startsWith("StackDeck v")) el.textContent = el.textContent.replace(/StackDeck v\S+/, "StackDeck v" + version); });
        }
      } catch (_) {}

      if (!routes[page]) throw new Error("没有找到这一页的渲染器。");
      initRouter();
      routerReady = true;
      try { history.replaceState({ sdPage: page }, "", location.href); } catch (_) {}
      // 侧栏计数与当前页面并行加载，不再阻塞首屏；refreshNavCounts 内部用 navRefreshSeq 防旧结果覆盖页面新计数。
      const navTask = refreshNavCounts();
      await routes[page]();
      ready();
      savePageCacheKeys();
      saveNavCounts();
      navTask.catch(() => {});
      // 驱动扫描耗时较长（约 240 次验签），只在打开「驱动」页面时执行，不在每次启动时后台扫。
      if (window.__sdLang === "en-US") { applyLanguage(); startLanguageObserver(); }
    } catch (e) {
      console.warn("StackDeck runtime:", e);
      logDiag("error", "route", (e && (e.stack || e.message)) || e);
      bootError(e);
    }
  })();
})();
