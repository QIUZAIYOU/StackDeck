/* StackDeck 运行时：把设计稿的静态页面接到后端命令上。
   在 Tauri 里跑时替换数据；在设计台/浏览器里打开时什么都不做，保持设计稿原样。 */
(function () {
  "use strict";
  const T = window.__TAURI__ && window.__TAURI__.core;
  let page = (location.pathname.split("/").pop() || "").replace(".html", "");
  if (page === "index" || page === "") page = "all"; // 入口就是「全部软件」这一屏
  if (!T || !T.invoke) { window.SD = { preview: true }; return; }

  const invoke = T.invoke;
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
    showDataLoading();
    $$(".nav-count").forEach((e) => { e.textContent = ""; });
    const meta = $(".topmeta"); if (meta) meta.textContent = "正在读取本机数据…";
    if (page === "sources") {
      const grid = $(".gh-grid"); if (grid) grid.innerHTML = skeletonListHtml("正在读取更新源…", 4);
      $$(".stats .stat-value").forEach((e) => { e.textContent = "—"; });
      $$(".stats .stat-foot").forEach((e) => { e.textContent = ""; });
      $$(".chips").forEach((e) => { e.innerHTML = ""; });
      const add = $$(".heading-actions .btn-primary")[0]; if (add) add.style.display = "none";
    }
    if (page === "discover") {
      const panel = $(".panel-body"); if (panel) panel.innerHTML = skeletonListHtml("正在查看已安装程序并匹配仓库…", 5);
      $$(".chips").forEach((e) => { e.innerHTML = ""; });
      const foot = $(".panel-foot"); if (foot) foot.innerHTML = "";
    }
    if (page === "activity") {
      const tl = $(".timeline"); if (tl) tl.innerHTML = skeletonListHtml("正在读取活动记录…", 6);
      const side = $(".split-2 > .stack-sm"); if (side) side.remove();
      $$(".heading-actions, .toolbar").forEach((e) => { e.remove(); });
    }
    if (page === "history") {
      const list = $(".split-2 > .panel .panel-body"); if (list) list.innerHTML = skeletonListHtml("正在读取历史记录…", 5);
      const side = $(".split-2 > .stack-sm"); if (side) side.remove();
      const foot = $(".split-2 > .panel .panel-foot"); if (foot) foot.innerHTML = "";
      $$(".heading-actions, .toolbar").forEach((e) => { e.remove(); });
    }
  }

  /* 自绘标题栏：按钮、最大化图标切换、管理员标识 */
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
  async function refreshNavCounts() {
    const set = (sel, n) => { const e = $(sel); if (e) e.textContent = n; };
    const results = await Promise.all([
      invoke("list_programs").catch(() => null),
      invoke("list_github_sources").catch(() => null),
      invoke("index_repo").catch(() => null),
      invoke("discover_sources").catch(() => null),
    ]);
    const progs = (results[0] && results[0].ok && results[0].items) || [];
    const srcs = (results[1] && results[1].ok && results[1].items) || [];
    const repo = (results[2] && results[2].ok && results[2].items) || [];
    const discovered = (results[3] && results[3].ok && results[3].items) || [];
    set(".n-all .nav-count", progs.length);
    set(".n-uninstall .nav-count", progs.length);
    set(".n-migrate .nav-count", progs.filter((p) => String(p.install_location || "").trim()).length);
    set(".n-updates .nav-count", srcs.filter(hasNewer).length);
    set(".n-sources .nav-count", srcs.length);
    set(".n-install .nav-count", repo.length);
    set(".n-installers .nav-count", repo.length);
    const existing = new Set(srcs.map((s) => String(s.repo || "").toLowerCase()));
    const seen = new Set();
    let pending = 0;
    for (const it of discovered) {
      const key = String(it.program || "") + "|" + String(it.repo || "");
      if (seen.has(key.toLowerCase())) continue;
      seen.add(key.toLowerCase());
      if (!existing.has(String(it.repo || "").toLowerCase())) pending++;
    }
    set(".n-discover .nav-count", pending);
  }
  async function refreshDriverCount() {
    try {
      const r = await invoke("scan_drivers", { force: false });
      if (r && r.ok) {
        const data = r.data || {};
        const el = $(".n-drivers .nav-count"); if (el) el.textContent = (data.problems || []).length;
      }
    } catch (_) {}
  }
  function setTopMeta(text) { const e = $(".topmeta"); if (e) e.textContent = text; }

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
      if (del) del.onclick = () => { location.href = "uninstall.html#" + encodeURIComponent(p.id); };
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
      if (r.ok) setTimeout(() => location.reload(), 900);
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
      }).join("") || '<p class="small muted" style="padding:16px">还没有可升级的项。去「GitHub 更新源」核对一遍。</p>';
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
    if (!s.latest_version || !s.local_version) return false;
    if (s.status !== "ok") return false;
    const a = String(s.local_version).replace(/^v/i, "").split(".").map((n) => parseInt(n, 10) || 0);
    const b = String(s.latest_version).replace(/^v/i, "").split(".").map((n) => parseInt(n, 10) || 0);
    for (let i = 0; i < Math.max(a.length, b.length); i++) { if ((a[i] || 0) !== (b[i] || 0)) return (b[i] || 0) > (a[i] || 0); }
    return false;
  }
  function normalizeGithubRepo(input) {
    let s = String(input || "").trim();
    s = s.replace(/^git@github\.com:/i, "");
    s = s.replace(/^https?:\/\/(www\.)?github\.com\//i, "");
    s = s.replace(/^github\.com\//i, "");
    s = s.split(/[?#]/)[0].replace(/\.git$/i, "").replace(/\/+$/, "");
    const parts = s.split("/").filter(Boolean);
    return parts.length >= 2 ? parts[0] + "/" + parts[1] : s;
  }
  async function pageSources() {
    const grid = $(".gh-grid");
    let srcs = [];
    let filter = "all";
    let query = "";
    let tokenSet = true;
    const paint = () => {
      const visible = srcs.filter((s) => {
        const typeOk = filter === "all" || (filter === "attention" ? s.status !== "ok" : filter === "stable" ? (s.status === "ok" && !s.prerelease) : filter === "pre" ? (s.prerelease || s.status === "prerelease_only") : filter === "paused" ? s.status === "paused" : true);
        const hay = (s.repo + " " + s.program + " " + (s.reason || "")).toLowerCase();
        return typeOk && (!query || hay.includes(query));
      });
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
            <div style="flex:1;min-width:0"><div class="gh-repo" title="${esc(s.repo)}">${esc(s.repo)}</div><div class="gh-sub">本地 ${esc(s.program)} ${esc(s.local_version || "")}</div></div>
            <span class="status-chip">${dot}${esc(info[0])}</span>
          </div>
          <div class="gh-body"><span class="mono">${versions}</span><span class="gh-flag">${s.checked_at ? esc(timeText(s.checked_at)) : "尚未核对"} <button class="btn btn-sm btn-quiet" data-rename-source="${esc(s.id)}" data-repo="${esc(s.repo)}" type="button">${window.__sdLang === "en-US" ? "Rename" : "改名"}</button><button class="btn btn-sm btn-quiet" data-remove-source="${esc(s.id)}" type="button">${window.__sdLang === "en-US" ? "Remove" : "移除"}</button></span></div>
          ${s.reason ? `<div class="small muted" title="${esc(s.reason)}" style="overflow-wrap:anywhere">${esc(s.reason)}</div>` : ""}
        </article>`;
      }).join("") || emptyHtml(srcs.length ? "没有符合条件的更新源" : "还没有更新源", srcs.length ? "换个筛选条件或清空搜索。" : "去「自动发现」看看本机程序能匹配到哪些仓库。"));
      $$("[data-rename-source]", grid).forEach((b) => { b.onclick = async () => {
        const en = window.__sdLang === "en-US";
        const input = prompt(en ? "GitHub repository (owner/repo) or repository URL:" : "填写正确的 GitHub 仓库（owner/repo）或仓库链接：", b.dataset.repo);
        if (input == null) return;
        const repo = normalizeGithubRepo(input);
        if (!/^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/.test(repo)) return toast(en ? "Repository must be owner/repo" : "仓库名应为 owner/repo", true);
        b.disabled = true;
        try {
          const out = await invoke("update_source_repo", { id: b.dataset.renameSource, repo });
          if (!out || !out.ok) { toast((out && out.error) || (en ? "Could not update the repository" : "改名失败"), true); b.disabled = false; return; }
          toast(en ? "Repository updated, checking…" : "仓库已更新，正在重新核对…");
          const res = await invoke("check_sources", { token: null });
          toast(res && res.ok ? (en ? "Repository updated and checked" : "仓库已更新并完成核对") : ((res && res.error) || (en ? "Updated, but check failed" : "已改名，但核对失败")), !(res && res.ok));
          setTimeout(() => location.reload(), 300);
        } catch (e) { toast(String(e), true); b.disabled = false; }
      }; });
      $$("[data-remove-source]", grid).forEach((b) => { b.onclick = async () => {
        const en = window.__sdLang === "en-US";
        if (!confirm(en ? "Remove this update source?" : "移除这个更新源？")) return;
        b.disabled = true;
        try {
          const out = await invoke("remove_source", { id: b.dataset.removeSource });
          if (!out || !out.ok) { toast((out && out.error) || (en ? "Could not remove the source" : "移除失败"), true); b.disabled = false; return; }
          toast(en ? "Update source removed" : "已移除更新源");
          setTimeout(() => location.reload(), 250);
        } catch (e) { toast(String(e), true); b.disabled = false; }
      }; });
      const footNote = $(".toolbar .small, .page-heading .small"); if (footNote) footNote.textContent = "";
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
    const navCount = $(".n-sources .nav-count"); if (navCount) navCount.textContent = n;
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
    const search = $(".toolbar .search input"); if (search) search.oninput = () => { query = search.value.trim().toLowerCase(); paint(); };
    const sort = $(".toolbar-right .icon-btn"); if (sort) sort.style.display = "none";
    paint();
    const check = $$(".heading-actions .btn")[0];
    if (check) check.onclick = async () => {
      if (check.disabled) return;
      check.disabled = true; setTopMeta(`正在核对 ${n} 个源…`);
      try {
        const res = await invoke("check_sources", { token: null });
        toast(res.ok ? `核对完成：${res.checked} 个` : (res.error || "核对失败"), !res.ok);
        if (res.ok) location.reload();
      } catch (e) { toast("核对失败：" + String(e), true); } finally { check.disabled = false; }
    };
  }

  async function pageDiscover() {
    const panel = $(".panel-body");
    if (!panel) return;
    let all = [], existing = new Set(), confidence = "all", query = "";
    const rescan = $$(".heading-actions .btn")[0];
    const addAll = $$(".heading-actions .btn")[1];
    const addOne = async (it) => {
      const res = await invoke("add_source", { repo: it.repo, program: it.program, localVersion: it.local_version || "" });
      if (!res || !res.ok) { toast((res && res.error) || "加入失败", true); return false; }
      existing.add(it.repo.toLowerCase()); return true;
    };
    const pending = () => all.filter((it) => !existing.has(it.repo.toLowerCase()));
    const paint = () => {
      const rows = pending();
      const counts = { all: rows.length, high: rows.filter((it) => it.confidence === "high").length, low: rows.filter((it) => it.confidence !== "high").length };
      const chips = $(".chips");
      if (chips) {
        chips.innerHTML = [["all", "待确认"], ["high", "高置信"], ["low", "低置信"]].map(([k, label]) => `<button class="chip${confidence === k ? " is-on" : ""}" data-conf="${k}" type="button">${label}<span class="count">${counts[k]}</span></button>`).join("");
        chips.onclick = (e) => { const b = e.target.closest("[data-conf]"); if (!b) return; confidence = b.dataset.conf; paint(); };
      }
      const shown = rows.filter((it) => (confidence === "all" || (confidence === "high" ? it.confidence === "high" : it.confidence !== "high")) && (!query || (it.program + " " + it.repo + " " + (it.reason || "")).toLowerCase().includes(query)));
      panel.innerHTML = shown.map((it) => {
        const high = it.confidence === "high";
        return `<div class="detect-row" data-repo="${esc(it.repo)}">
          <span class="detect-ico ${high ? "is-signal" : ""}" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-window"></use></svg></span>
          <div class="detect-main"><div class="detect-name">${esc(it.program)} <span class="tag ${high ? "tag-ok" : "tag-warn"}">${high ? "高置信" : "低置信"}</span></div>
          <div class="detect-path" title="${esc(it.reason || "")}">${esc(it.repo)} · ${esc(it.reason || "")}</div></div>
          <div class="detect-side"><span class="mono small">${esc(it.local_version || "")}</span><button class="btn btn-sm ${high ? "btn-signal" : ""}" data-add="${esc(it.repo)}" type="button">加入</button></div></div>`;
      }).join("") || emptyHtml(rows.length ? "没有符合条件的发现项" : "没有待确认的发现项", rows.length ? "换个置信度或清空搜索。" : "本机程序暂时没有匹配到新的 GitHub 仓库。可以稍后重新扫描。");
      $$("[data-add]", panel).forEach((b) => {
        b.onclick = async () => {
          const it = all.find((x) => x.repo === b.dataset.add); if (!it || b.disabled) return;
          b.disabled = true;
          if (await addOne(it)) { toast(`已加入更新源 ${it.repo}`); paint(); } else b.disabled = false;
        };
      });
      const foot = $(".panel-foot"); if (foot) foot.innerHTML = `<span class="small muted">共 ${rows.length} 个待确认，已全部列出</span>`;
      const nav = $(".n-discover .nav-count"); if (nav) nav.textContent = rows.length;
      setTopMeta(`已扫描本机程序 · ${rows.length} 个待确认`);
      if (addAll) addAll.disabled = counts.high === 0;
      if (rescan) rescan.disabled = false;
    };
    const scan = async () => {
      panel.innerHTML = skeletonListHtml("正在查看已安装程序并匹配仓库…", 5);
      if (rescan) rescan.disabled = true;
      if (addAll) addAll.disabled = true;
      const chips = $(".chips"); if (chips) chips.innerHTML = "";
      try {
        const [r, saved] = await Promise.all([invoke("discover_sources"), invoke("list_github_sources")]);
        if (!r || !r.ok) { panel.innerHTML = emptyHtml("扫描没有完成", (r && r.error) || "请稍后重试。"); if (rescan) rescan.disabled = false; return; }
        existing = new Set(((saved && saved.ok && saved.items) || []).map((s) => s.repo.toLowerCase()));
        const seen = new Set();
        all = (r.items || []).filter((it) => {
          const key = (it.program + "|" + it.repo).toLowerCase();
          if (seen.has(key)) return false; seen.add(key); return true;
        }).sort((a, b) => (a.confidence === "high" ? 0 : 1) - (b.confidence === "high" ? 0 : 1) || String(a.program).localeCompare(String(b.program)));
        paint();
      } catch (e) { panel.innerHTML = emptyHtml("扫描没有完成", String(e)); if (rescan) rescan.disabled = false; }
    };
    if (rescan) rescan.onclick = scan;
    if (addAll) addAll.onclick = async () => {
      if (addAll.disabled) return;
      const high = pending().filter((it) => it.confidence === "high");
      addAll.disabled = true;
      for (const it of high) { if (!(await addOne(it))) break; }
      toast(`已加入 ${high.length} 个高置信更新源`); paint();
    };
    const search = $(".toolbar .search input"); if (search) search.oninput = () => { query = search.value.trim().toLowerCase(); paint(); };
    const sort = $(".toolbar-right .icon-btn"); if (sort) sort.style.display = "none";
    await scan();
  }

  async function pageHistory() {
    const list = $(".split-2 > .panel .panel-body");
    let hist = [];
    try { const r = await invoke("list_history_detailed"); if (r && r.ok) hist = r.items || []; } catch (_) { hist = []; }
    if (list) {
      list.innerHTML = hist.map((h) => '<div class="soft"><span class="soft-icon"><svg class="icon"><use href="icons.svg#ic-history"></use></svg></span><div class="soft-main"><div class="soft-title"><span class="soft-name">' + esc(h.title) + '</span><span class="tag tag-' + (h.result === "ok" ? "ok" : "warn") + '">' + (h.result === "ok" ? "已完成" : "有提示") + '</span></div><div class="soft-sub"><span>' + esc(h.program) + '</span><span class="dot"></span><span>' + timeText(h.created) + '</span></div><div class="small muted" style="margin-top:5px;overflow-wrap:anywhere">' + esc(h.detail || "") + '</div></div><div class="soft-side">' + (h.rollback_state === "available" && h.undo ? '<button class="btn btn-sm" data-rollback="' + esc(h.id) + '" type="button">' + (h.action === "upgrade" ? "回滚到旧版" : "恢复文件") + '</button>' : '<span class="small muted">' + (h.rollback_state === "rolled_back" ? "已回滚" : "已记录") + '</span>') + '</div></div>').join("") || emptyHtml("还没有历史记录", "卸载、迁移、升级、捕获和清理真正执行之后，记录会出现在这里。");
      $$("[data-rollback]", list).forEach((b) => { b.onclick = async () => { if (!confirm("执行这次回滚？清理记录会恢复移入隔离区的文件；升级记录会在验签后运行仓库里保留的旧版本安装包。")) return; b.disabled = true; try { const out = await invoke("rollback_operation", { historyId: b.dataset.rollback }); toast(out.message || out.error || (out.ok ? "已恢复" : "部分恢复"), !out.ok); if (out.ok) await pageHistory(); else b.disabled = false; } catch (e) { toast(String(e), true); b.disabled = false; } }; });
    }
    setTopMeta(`共 ${hist.length} 条历史记录`);
    const note = $(".split-2 > .panel .panel-head .small"); if (note) note.textContent = `共 ${hist.length} 条`;
    const foot = $(".split-2 > .panel .panel-foot"); if (foot) foot.innerHTML = hist.length ? `<span class="small muted">共 ${hist.length} 条，已全部列出</span>` : "";
  }


  async function pageActivity() {
    const body = $(".timeline");
    let hist = [];
    try { const r = await invoke("list_history"); if (r && r.ok) hist = r.items || []; } catch (_) { hist = []; }
    if (body) {
      body.innerHTML = hist.map((h) => `<div class="tl-item ${h.result === "ok" ? "is-ok" : h.result === "error" ? "is-danger" : "is-warn"}">
        <span class="tl-dot"><svg class="icon"><use href="icons.svg#ic-${h.result === "ok" ? "check" : h.result === "error" ? "x" : "alert"}"></use></svg></span>
        <div class="tl-head"><span class="tl-title">${esc(h.title)}</span><span class="tl-time">${timeText(h.created)}</span></div>
        <p class="tl-desc">${esc(h.detail || "")}</p></div>`).join("") || emptyHtml("还没有活动记录", "卸载、迁移或回滚完成后，这里会留下真实记录。");
    }
    setTopMeta(`共 ${hist.length} 条活动记录`);
    const note = $(".split-2 .card-head .card-note"); if (note) note.textContent = hist.length ? `${hist.length} 条` : "暂无记录";
  }

  function updateRegion(view, prefs, info) {
    const v = view || { phase: "idle", currentVersion: info.version };
    const checked = v.checkedAtMs || prefs.last_checked_at_ms;
    let title = "检查 StackDeck 更新";
    let sub = checked ? `上次检查：${timeText(Math.floor(checked / 1000))}。新版本从本项目的 GitHub Releases 获取，安装前校验发布签名。` : "从本项目的 GitHub Releases 获取新版本，安装前校验发布签名。";
    let action = '<button class="btn btn-sm btn-signal" data-update-action="check" type="button">检查更新</button>';
    let bar = "";
    if (v.phase === "checking") { title = "正在检查更新"; sub = "正在向 GitHub Releases 查询最新版本…"; action = '<button class="btn btn-sm" type="button" disabled>检查中</button>'; }
    else if (v.phase === "upToDate") { title = `已是最新版本 · v${esc(info.version)}`; sub = `当前没有可用更新${checked ? " · 上次检查 " + timeText(Math.floor(checked / 1000)) : ""}。`; action = '<button class="btn btn-sm" data-update-action="check" type="button">重新检查</button>'; }
    else if (v.phase === "available") { title = `发现新版本 v${esc(v.version || "")}`; sub = `当前 v${esc(info.version)}，下载并安装后应用会重启。`; action = '<button class="btn btn-sm btn-signal" data-update-action="install" type="button">下载并安装</button>'; }
    else if (v.phase === "downloading") { title = `正在下载 v${esc(v.version || "")}`; sub = v.total ? `${(v.downloaded / 1048576).toFixed(1)} / ${(v.total / 1048576).toFixed(1)} MB · ${v.progress ?? 0}%` : `已下载 ${(v.downloaded / 1048576).toFixed(1)} MB · ${v.progress ?? 0}%`; action = ""; }
    else if (v.phase === "downloaded") { title = `v${esc(v.version || "")} 已下载并通过签名校验`; sub = "点击立即安装，程序会自动重启。"; action = '<button class="btn btn-sm btn-signal" data-update-action="install" type="button">立即安装</button>'; }
    else if (v.phase === "installing") { title = "正在安装，应用会重新启动"; sub = "更新包已通过签名校验，请稍候。"; action = ""; }
    else if (v.phase === "error") { title = "更新没有完成"; sub = esc(v.error || "请稍后重试。"); action = v.version ? '<button class="btn btn-sm btn-signal" data-update-action="install" type="button">重试安装</button>' : '<button class="btn btn-sm" data-update-action="check" type="button">重试</button>'; }
    if (v.phase === "downloading" || v.phase === "installing") {
      const pct = v.phase === "installing" ? 100 : (v.progress ?? 0);
      bar = `<div role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${pct}" style="height:6px;border-radius:3px;background:var(--surface-3);overflow:hidden;margin-top:8px"><i style="display:block;height:100%;border-radius:3px;background:var(--signal-deep);width:${pct}%"></i></div>`;
    }
    const toggle = (on, key, label, note) => `<div class="setting-row"><div class="setting-txt"><div class="setting-name">${label}</div><div class="setting-desc">${note}</div></div><div class="setting-ctl"><button class="switch" type="button" role="switch" aria-checked="${on}" aria-label="${label}" data-update-pref="${key}"></button></div></div>`;
    const opts = [[6,"每 6 小时"],[12,"每 12 小时"],[24,"每天一次"],[168,"每周一次"]];
    return `<div class="setting-row"><div class="setting-txt"><div class="setting-name">${title}</div><div class="setting-desc" role="status">${sub}</div>${bar}</div><div class="setting-ctl">${action}</div></div>
      ${toggle(prefs.auto_check, "autoCheck", "自动检查更新", "在后台按下面的间隔查询新版本，只提示，不自动安装。")}
      <div class="setting-row"><div class="setting-txt"><div class="setting-name">检查间隔</div><div class="setting-desc">关闭自动检查时，只能手动检查。</div></div><div class="setting-ctl"><select class="select" aria-label="检查更新间隔" data-update-interval>${opts.map(([h, label]) => `<option value="${h}"${Number(prefs.interval_hours) === h ? " selected" : ""}>${label}</option>`).join("")}</select></div></div>
      ${toggle(prefs.auto_download, "autoDownload", "自动下载更新", "后台发现新版本时先下载并通过签名校验；安装仍由你确认。")}`;
  }

  async function pageSettings() {
    const r = await invoke("app_info");
    if (r && r.ok) setTopMeta(`v${r.version} · 数据目录 ${r.data_dir}`);
    const info = (r && r.ok) ? r : { version: "FIELD_UNKNOWN", data_dir: "", repo_dir: "" };
    // 设计稿里的样例控件只保留已接通真实数据的行；其余真实设置按分组放进现有卡片。
    $$(".settings-card").forEach((card) => {
      if (["update", "about", "startup", "diagnostics"].includes(card.id)) return;
      $$(".setting-row", card).forEach((row) => {
        const keep = row.querySelector("#theme-select, #data-dir-input, #data-dir-save, #data-dir-reset, select[aria-label='关闭窗口时']");
        if (!keep) row.remove();
      });
    });
    const nav = $(".side-nav");
    if (nav && !$("#update")) nav.insertAdjacentHTML("beforeend", '<a class="side-link" href="#update"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-refresh"></use></svg><span>更新</span></a><a class="side-link" href="#about"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-info"></use></svg><span>关于</span></a>');
    const col = $(".settings-col");
    const generalHtml = '<section class="settings-card" id="runtime-general"><h3>系统与更新源</h3>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">卸载后自动扫描残留</div><div class="setting-desc">关闭后，卸载结束只记录结果，不自动展开残留清单；仍可稍后手动扫描。</div></div><div class="setting-ctl"><button class="switch" type="button" role="switch" data-gen-bool="scan_residual_after_uninstall" aria-label="卸载后自动扫描残留"></button></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">卸载前创建系统还原点</div><div class="setting-desc">官方卸载程序会改注册表；开启时先调用 Windows 还原点，失败原因会写入历史。</div></div><div class="setting-ctl"><button class="switch" type="button" role="switch" data-gen-bool="restore_point_before_reg" aria-label="卸载前创建系统还原点"></button></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">自动发现 GitHub 更新源</div><div class="setting-desc">启动时按内置官方仓库映射登记高置信来源，已有来源不重复。后台到期的来源按核对间隔逐个检查并保存结果。</div></div><div class="setting-ctl"><button class="switch" type="button" role="switch" data-gen-bool="auto_discover" aria-label="自动发现 GitHub 更新源"></button></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">GitHub 个人访问令牌</div><div class="setting-desc" id="gh-token-status">正在读取凭据状态…</div><div class="setting-desc gh-token-help"><p>不填时按匿名额度请求：每小时 60 次，用完会收到 HTTP 403。令牌用当前用户的 Windows 凭据加密保存，不进配置文件。</p><p>Classic 令牌（ghp_…）：至少勾选 public_repo；要核对私有仓库再勾 repo。 <button class="link-btn" type="button" data-project-link="github_pat_classic">生成 Classic 令牌</button></p><p>Fine-grained 令牌（github_pat_…）：Repository access 选 Public repositories，Repository permissions → Contents 设为 Read-only；要核对私有仓库时改选对应仓库。 <button class="link-btn" type="button" data-project-link="github_pat_fine">生成 Fine-grained 令牌</button></p></div></div><div class="setting-ctl"><input class="input code-field" id="gh-token-input" type="password" autocomplete="off" placeholder="ghp_… 或 github_pat_…" aria-label="GitHub 个人访问令牌" style="width:190px"><button class="btn btn-sm btn-signal" id="gh-token-save" type="button">保存</button><button class="btn btn-sm btn-quiet" id="gh-token-clear" type="button">清除</button></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">校验下载签名</div><div class="setting-desc">开启时，下载的更新资产会重新计算 Authenticode 并记录 SHA-256；关闭后跳过签名校验，按无签名策略处理。</div></div><div class="setting-ctl"><button class="switch" type="button" role="switch" data-gen-bool="verify_signature" aria-label="校验下载签名"></button></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">无签名安装包</div><div class="setting-desc">拦截：签名未通过就不能升级；确认：下载后每次升级都要再次确认；允许：按策略直接进入升级队列。</div></div><div class="setting-ctl"><select class="select" data-gen-select="unsigned_policy" aria-label="无签名安装包"><option value="block">拦截</option><option value="confirm">升级前确认</option><option value="allow">允许</option></select></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">下载代理</div><div class="setting-desc">更新源 API 与资产下载使用的代理，例如 http://127.0.0.1:7890 或 socks5://127.0.0.1:1080；留空直连或使用系统环境。</div></div><div class="setting-ctl"><input class="input code-field" type="text" data-gen-text="proxy_url" value="" aria-label="下载代理" placeholder="http://127.0.0.1:7890" style="width:230px"></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">GitHub 镜像</div><div class="setting-desc">只改写 github.com 资产下载地址，例如 https://ghproxy.net；API 核对仍走 GitHub。使用镜像时不会向第三方发送令牌。</div></div><div class="setting-ctl"><input class="input code-field" type="text" data-gen-text="mirror_url" value="" aria-label="GitHub 镜像" placeholder="https://mirror.example" style="width:230px"></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">界面语言</div><div class="setting-desc">简体中文或 English。切换后立即应用；英文界面会翻译页面正文、按钮、标签和前端提示，系统命令原始输出保持原文。</div></div><div class="setting-ctl"><select class="select" id="language-select" aria-label="界面语言"><option value="zh-CN">简体中文</option><option value="en-US">English</option></select></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">安装包仓库位置</div><div class="setting-desc" id="repo-loc-status">正在读取仓库位置…</div></div><div class="setting-ctl"><input class="input code-field" id="repo-dir-input" type="text" spellcheck="false" aria-label="仓库位置" style="width:210px"><button class="btn btn-sm" id="repo-dir-save" type="button">迁移</button><button class="btn btn-sm btn-quiet" id="repo-dir-reset" type="button">默认</button></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">每个程序保留几个版本</div><div class="setting-desc">下载更新后自动清理超出数量的旧安装包；正在安装的当前版本和更新源指向的待安装包会保留。</div></div><div class="setting-ctl"><select class="select" data-gen-number="repo_keep" aria-label="每个程序保留几个版本"><option value="1">只留当前版本</option><option value="2">最近 2 个</option><option value="3">最近 3 个</option><option value="5">最近 5 个</option></select></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">仓库上限</div><div class="setting-desc">下载更新后若仓库总大小超过上限，从最旧的安装包开始移出，直到不超限；至少保留最新一个文件。</div></div><div class="setting-ctl"><select class="select" data-gen-number="repo_max_mb" aria-label="仓库上限"><option value="512">512 MB</option><option value="1024">1 GB</option><option value="2048">2 GB</option><option value="4096">4 GB</option><option value="8192">8 GB</option></select></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">管理员权限</div><div class="setting-desc" id="admin-status">安装驱动、写入系统目录等操作需要管理员令牌。需要时由 Windows UAC 确认后以管理员身份重启。</div></div><div class="setting-ctl"><button class="btn btn-sm" id="admin-restart" type="button">以管理员身份重启</button></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">预发布版本</div><div class="setting-desc">仅稳定版时只采用正式发布；采用最新预发布时按仓库最新发布选取，包括预发布。</div></div><div class="setting-ctl"><select class="select" data-gen-select="prerelease_policy" aria-label="预发布版本"><option value="show">仅稳定版</option><option value="allow">采用最新预发布</option></select></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">隔离区保留天数</div><div class="setting-desc">超过天数的残留隔离目录会在下次启动时删除，用于恢复的原始文件也随之清除。</div></div><div class="setting-ctl"><select class="select" data-gen-number="quarantine_days" aria-label="隔离区保留天数"><option value="1">1 天</option><option value="3">3 天</option><option value="7">7 天</option><option value="14">14 天</option><option value="30">30 天</option><option value="90">90 天</option></select></div></div>' +
      '<div class="setting-row"><div class="setting-txt"><div class="setting-name">更新源核对间隔</div><div class="setting-desc">保存到本机设置，作为更新源周期核对的间隔；手动核对不受间隔限制。</div></div><div class="setting-ctl"><select class="select" data-gen-number="check_interval_hours" aria-label="更新源核对间隔"><option value="1">每 1 小时</option><option value="6">每 6 小时</option><option value="12">每 12 小时</option><option value="24">每 24 小时</option><option value="168">每 7 天</option></select></div></div></section>';
    if (col) {
      // 把真实控件分配到对应分组，避免所有内容挤在「系统与更新源」而其他卡片空白。
      const tpl = document.createElement("template");
      tpl.innerHTML = generalHtml;
      const rows = Array.from(tpl.content.querySelectorAll(".setting-row"));
      const groups = [
        ["general", "#language-select"],
        ["uninstall", "[data-gen-bool='scan_residual_after_uninstall'], [data-gen-bool='restore_point_before_reg'], [data-gen-number='quarantine_days']"],
        ["sources", "[data-gen-bool='auto_discover'], [data-gen-select='prerelease_policy'], #gh-token-input, [data-gen-number='check_interval_hours']"],
        ["repo", "#repo-dir-input, [data-gen-number='repo_keep'], [data-gen-number='repo_max_mb']"],
        ["security", "[data-gen-bool='verify_signature'], [data-gen-select='unsigned_policy'], #admin-restart"],
        ["network", "[data-gen-text='proxy_url'], [data-gen-text='mirror_url']"],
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
      const gs = await invoke("get_settings"); const gset = gs && gs.ok ? gs.settings : {}; const langSel = $("#language-select"); if (langSel) { langSel.value = gset.language === "en-US" ? "en-US" : "zh-CN"; langSel.onchange = async () => { const out = await invoke("set_general_setting", { key: "language", value: langSel.value }); if (!out.ok) { toast(out.error || "保存失败", true); return; } if (langSel.value === "en-US") { window.__sdLang = "en-US"; applyLanguage(); toast("Language set to English"); } else { toast("界面语言已切换为简体中文"); setTimeout(() => location.reload(), 250); } }; }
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
      $$("[data-gen-select]", col).forEach((sel) => { const k = sel.dataset.genSelect; const allowed = [...sel.options].map((o) => o.value); const fallback = k === "unsigned_policy" ? "block" : "show"; sel.value = allowed.includes(gset[k]) ? gset[k] : fallback; sel.onchange = async () => { const out = await invoke("set_general_setting", { key: k, value: sel.value }); if (!out.ok) { toast(out.error || "保存失败", true); } else toast("设置已保存"); }; });
      $$("[data-gen-text]", col).forEach((inp) => { inp.value = gset[inp.dataset.genText] || ""; inp.onchange = async () => { const out = await invoke("set_general_setting", { key: inp.dataset.genText, value: inp.value.trim() }); if (!out.ok) { toast(out.error || "保存失败", true); } else { inp.value = (out.settings && out.settings[inp.dataset.genText]) || ""; toast("设置已保存"); } }; });
      $$("[data-gen-number]", col).forEach((sel) => { const k = sel.dataset.genNumber; const cur = String(gset[k] || ""); if (![...sel.options].some((o) => o.value === cur)) { const o = document.createElement("option"); o.value = cur; o.textContent = cur + (k === "quarantine_days" ? " 天" : " 小时"); sel.appendChild(o); } sel.value = cur; sel.onchange = async () => { const out = await invoke("set_general_setting", { key: k, value: Number(sel.value) }); if (!out.ok) { toast(out.error || "保存失败", true); } else toast("设置已保存"); }; });
    const ghPaint = async () => { const st = $("#gh-token-status"); try { const o = await invoke("github_token_status"); st.textContent = o.ok ? (o.set ? "已保存令牌（DPAPI 当前用户加密）。核对更新源和下载资产时会自动使用；页面不会回显明文。" : "未保存令牌。公开仓库仍可匿名核对，受每小时额度限制。") : (o.error || "状态读取失败"); } catch (e) { st.textContent = String(e); } };
    try { const ri = await invoke("repo_dir_info"); if (ri && ri.ok) { const inp = $("#repo-dir-input"); inp.value = ri.current; $("#repo-loc-status").textContent = (ri.custom ? "自定义位置" : "默认位置（数据目录下的 repo）") + " · " + ri.current + (ri.env_fixed ? " · 由 STACKDECK_REPO 固定" : ""); inp.disabled = !!ri.env_fixed; $("#repo-dir-save").disabled = !!ri.env_fixed; $("#repo-dir-reset").disabled = !ri.custom; $("#repo-dir-save").onclick = async () => { const to = inp.value.trim(); if (!to) return toast("先填写仓库目录", true); if (!confirm("把安装包仓库完整复制到新目录，核对文件数后切换并删除旧目录？")) return; const b = $("#repo-dir-save"); b.disabled = true; b.textContent = "迁移中…"; try { const out = await invoke("move_repo_dir", { to }); toast(out.ok ? ("已迁移 " + out.moved_files + " 个文件") : (out.error || "迁移失败"), !out.ok); if (out.ok) setTimeout(() => location.reload(), 800); } finally { b.disabled = false; b.textContent = "迁移"; } }; $("#repo-dir-reset").onclick = async () => { if (!confirm("把仓库迁回默认位置？")) return; const b = $("#repo-dir-reset"); b.disabled = true; try { const out = await invoke("reset_repo_dir"); toast(out.ok ? ("已迁回默认位置，移动 " + out.moved_files + " 个文件") : (out.error || "重置失败"), !out.ok); if (out.ok) setTimeout(() => location.reload(), 800); } finally { b.disabled = false; } }; } } catch (e) { const s = $("#repo-loc-status"); if (s) s.textContent = String(e); }
    (async () => { try { const ea = await invoke("is_admin"); const b = $("#admin-restart"); if (ea) { b.disabled = true; b.textContent = "已是管理员"; $("#admin-status").textContent = "当前进程已具有管理员权限。"; } else { b.onclick = async () => { if (!confirm("Windows 会弹出 UAC 确认。同意后 StackDeck 将以管理员身份重新启动，当前未保存的输入会丢失。继续吗？")) return; b.disabled = true; try { const out = await invoke("restart_as_admin"); if (!out.ok) { toast(out.error || "提权失败", true); b.disabled = false; } } catch (e) { toast(String(e), true); b.disabled = false; } }; } } catch (_) {} })();
    if ($("#gh-token-save")) { $("#gh-token-save").onclick = async () => { const inp = $("#gh-token-input"); const t = inp.value.trim(); if (!t) return toast("先粘贴令牌", true); const b = $("#gh-token-save"); b.disabled = true; try { const out = await invoke("set_github_token", { token: t }); if (out.ok) { inp.value = ""; toast(out.message || "令牌已保存"); } else { inp.value = ""; toast(out.error || "保存失败", true); } } finally { b.disabled = false; await ghPaint(); } }; $("#gh-token-clear").onclick = async () => { if (!confirm("清除本机保存的 GitHub 令牌？之后核对更新源将匿名访问。")) return; const out = await invoke("clear_github_token"); if (!out.ok) toast(out.error || "清除失败", true); else toast("令牌已清除"); await ghPaint(); }; await ghPaint(); }
    } catch (e) { console.warn("general settings:", e); logDiag("warn", "general-settings", (e && (e.stack || e.message)) || e); }
    if (col && !$("#update")) col.insertAdjacentHTML("beforeend", `<section class="settings-card" id="update"><h3>更新</h3><div id="update-region"></div></section>
      <section class="settings-card" id="about"><h3>关于</h3>
        <div class="setting-row"><div class="setting-txt"><div class="setting-name">StackDeck · 栈台</div><div class="setting-desc">本机软件清单、无损迁移与可回滚的软件管家。</div></div><div class="setting-ctl"><span class="version-chip">v${esc(info.version)}</span></div></div>
        <div class="setting-row"><div class="setting-txt"><div class="setting-name">项目仓库</div><div class="setting-desc">QIUZAIYOU/StackDeck · 源代码和问题反馈都在 GitHub。</div></div><div class="setting-ctl"><button class="btn btn-sm" type="button" data-project-link="repo">打开仓库</button><button class="btn btn-sm btn-quiet" type="button" data-project-link="issues">问题反馈</button></div></div>
        <div class="setting-row"><div class="setting-txt"><div class="setting-name">发布说明</div><div class="setting-desc">Windows x64 · 正式版 · 每次发布都附带可校验的更新包。</div></div><div class="setting-ctl"><button class="btn btn-sm" type="button" data-project-link="releases">查看发布记录</button></div></div>
      </section>`);
    if (col && !$("#startup")) col.insertAdjacentHTML("beforeend", '<section class="settings-card" id="startup"><h3>启动与托盘</h3><div class="setting-row"><div class="setting-txt"><div class="setting-name">登录 Windows 后自动启动 StackDeck</div><div class="setting-desc">写入当前用户的登录启动项，带 --tray 参数启动并驻留托盘；关闭后不会开机启动，也不影响手动打开。</div></div><div class="setting-ctl"><button class="switch" id="startup-switch" type="button" role="switch" aria-checked="false" aria-label="登录后自动启动"></button></div></div><div class="setting-row"><div class="setting-txt"><div class="setting-name">登录启动项状态</div><div class="setting-desc" id="startup-copy">正在读取当前用户的启动项…</div></div></div></section>');
    try { const st = await invoke("startup_enabled"); const sw = $("#startup-switch"); if (sw && st && st.ok) { sw.setAttribute("aria-checked", String(st.enabled)); $("#startup-copy").textContent = st.enabled ? ("已登记：" + st.value) : "当前用户没有 StackDeck 登录启动项。"; sw.onclick = async () => { const next = sw.getAttribute("aria-checked") !== "true"; sw.disabled = true; try { const out = await invoke("set_startup_enabled", { enabled: next }); if (out.ok) { sw.setAttribute("aria-checked", String(out.enabled)); $("#startup-copy").textContent = out.message || (out.enabled ? "已登记登录启动项" : "已移除登录启动项"); toast(out.message || (out.enabled ? "已开启登录启动" : "已关闭登录启动")); } else toast(out.error || "启动项更新失败", true); } finally { sw.disabled = false; } }; } } catch (e) { const c = $("#startup-copy"); if (c) c.textContent = String(e); }
    $$("[data-project-link]").forEach((b) => { b.onclick = async () => { const res = await invoke("open_project_link", { kind: b.dataset.projectLink }); if (!res || !res.ok) toast("没能打开浏览器", true); }; });

    // 更新配置与状态：全部走后端的真实命令，不再从页面样例回填。
    let saved;
    try { saved = await invoke("get_settings"); } catch (_) { saved = null; }
    let prefs = (saved && saved.ok && saved.settings && saved.settings.update) || { auto_check: true, auto_download: false, interval_hours: 24, last_checked_at_ms: 0 };
    let view;
    try { view = await invoke("get_update_state"); } catch (_) { view = null; }
    const region = $("#update-region");
    const paint = () => { if (region) region.innerHTML = updateRegion(view, prefs, info); bindUpdate(); };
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
          view = { ...(view || {}), phase: "checking", error: null }; paint();
          try { view = await invoke("check_for_update", { manual: true }); }
          catch (e) { if (!view || view.phase !== "error") view = { ...(view || {}), phase: "error", error: String(e) }; toast(String(e), true); }
          paint();
        } else {
          view = { ...(view || {}), phase: "downloading", downloaded: 0, progress: 0 }; paint();
          try { view = await invoke("install_update"); }
          catch (e) { if (!view || view.phase !== "error") view = { ...(view || {}), phase: "error", error: String(e) }; toast(String(e), true); }
          paint();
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
    if (listen) listen("update-state", (e) => { view = e.payload; if (page === "settings") paint(); });
    paint();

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
          if (mv && mv.ok) { toast(`已迁移 ${mv.moved_files} 个文件到 ${mv.to}`); setTimeout(() => location.reload(), 800); }
          else toast((mv && mv.error) || "迁移失败", true);
        } finally { saveBtn.disabled = false; }
      };
      const resetBtn = $("#data-dir-reset");
      if (resetBtn) resetBtn.onclick = async () => {
        const mv = await invoke("reset_data_dir");
        if (mv && mv.ok) { toast("已恢复默认位置"); setTimeout(() => location.reload(), 800); }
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
        if (!confirm("清空诊断日志？之前的错误记录会被删除。")) return;
        const out = await invoke("clear_diagnostics");
        toast(out && out.ok ? "诊断日志已清空" : ((out && out.error) || "清空失败"), !(out && out.ok));
      };
    } catch (e) { console.warn("diagnostics:", e); logDiag("warn", "diagnostics", (e && (e.stack || e.message)) || e); }

    if (nav) {
      $$(".side-link", nav).forEach((link) => {
        const target = (link.getAttribute("href") || "").replace(/^#/, "");
        if (target && !document.getElementById(target)) link.remove();
      });
    }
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
      const retry = $("button", box); if (retry) retry.onclick = () => location.reload();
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

  async function renderAllPage() {
    const root = $(".page-inner");
    root.innerHTML = pageHeader("本机清单", "全部软件", "只列这台电脑当前登记的程序。点一行查看它实际登记的发布者、版本、安装目录和卸载命令。")
      + '<div class="panel" style="margin-top:14px"><div class="list-toolbar"><span>本机程序</span><span class="small muted">正在读取程序清单</span></div><div class="panel-body" style="max-height:none">' + skeletonListHtml("正在读取本机程序…", 8) + '</div></div>';
    ready();
    const r = resultError(await invoke("list_programs"), "程序清单读取失败");
    const progs = r.items || [];
    const running = progs.filter((p) => p.running).length;
    const traced = progs.filter((p) => p.traced).length;
    const setCount = (sel, n) => { const e = $(sel); if (e) e.textContent = n; };
    setCount(".n-all .nav-count", progs.length); setCount(".n-uninstall .nav-count", progs.length);
    setTopMeta(`共 ${progs.length} 个程序 · 刚刚读取`);
    root.innerHTML = pageHeader("本机清单", "全部软件", "只列这台电脑当前登记的程序。点一行查看它实际登记的发布者、版本、安装目录和卸载命令。")
      + `<div class="stats">${statCard("已安装", progs.length, "来自本机注册表与安装登记")}${statCard("正在运行", running, "当前有进程在运行", running > 0)}${statCard("已追踪", traced, "带有追踪记录的程序")}${statCard("未追踪", progs.length - traced, "没有追踪记录")}</div>`
      + `<div class="library" style="margin-top:14px"><section class="panel" aria-label="程序清单"><div class="list-toolbar"><span>已安装程序 <strong>${progs.length}</strong> 个</span><span class="small muted">全部列出</span></div><div class="panel-body soft-list"></div></section><aside class="panel detail" aria-label="程序详情"><div class="detail-body"></div></aside></div>`;
    const list = $(".soft-list", root); const detail = $(".detail-body", root);
    const show = (p) => {
      detail.innerHTML = p ? `<div class="block-title">程序信息</div><dl class="kv"><dt>名称</dt><dd>${esc(p.name)}</dd><dt>发布者</dt><dd>${esc(p.publisher || "未登记")}</dd><dt>当前版本</dt><dd class="mono">${esc(p.version || "未登记")}</dd><dt>安装日期</dt><dd>${esc(p.install_date || "未登记")}</dd><dt>安装目录</dt><dd class="mono" style="overflow-wrap:anywhere">${esc(p.install_location || "未登记")}</dd><dt>卸载命令</dt><dd class="mono" style="overflow-wrap:anywhere">${esc(p.uninstall_string || "未登记")}</dd><dt>位数</dt><dd>${p.is_64 ? "64 位" : "32 位"}</dd></dl>` : emptyHtml("还没有程序", "本机登记的程序会出现在这里。");
    };
    list.innerHTML = progs.map((p, i) => rowSoft(p, i === 0, null)).join("") || emptyHtml("没有读到已安装程序", "注册表和安装登记里暂时没有可列出的程序。");
    $$(".soft", list).forEach((el) => { el.addEventListener("click", () => { $$(".soft", list).forEach((x) => x.classList.remove("is-active")); el.classList.add("is-active"); show(progs.find((p) => p.id === el.dataset.id)); }); });
    show(progs[0]);
  }

  async function renderUpdates() {
    const root = $(".page-inner");
    const LEDE = "只列已经核对到更高版本的已安装程序。优先核对 GitHub 仓库提供的 SHA-256 摘要；Windows 签名状态仅作参考，没有 Windows 签名不再阻止升级。";
    // 先渲染页面骨架和列表占位，避免等待更新源返回时下半部分空白。
    root.innerHTML = pageHeader("更新队列", "可更新", LEDE)
      + '<div class="panel" style="margin-top:14px"><div class="list-toolbar"><span>待升级队列</span><span class="small muted">正在读取更新源</span></div><div class="panel-body" style="max-height:none">' + skeletonListHtml("正在读取待更新程序…", 6) + '</div></div>';
    ready();
    const r = resultError(await invoke("list_github_sources"), "更新源读取失败");
    const readyItems = (r.items || []).filter((s) => hasNewer(s));
    const allSources = r.items || [];
    const nav = $(".n-updates .nav-count"); if (nav) nav.textContent = readyItems.length;
    setTopMeta(readyItems.length + " 个待升级");
    const en = window.__sdLang === "en-US";
    const SORT_KEY = "sd.update.sort";
    const ORDER_KEY = "sd.update.order";
    let manual = [];
    try { const saved = JSON.parse(localStorage.getItem(ORDER_KEY) || "[]"); if (Array.isArray(saved)) manual = saved.map(String); } catch (_) { manual = []; }
    let sortMode = "manual";
    try { const savedSort = localStorage.getItem(SORT_KEY); if (["name", "name-desc", "ready", "pending"].includes(savedSort)) sortMode = savedSort; } catch (_) { sortMode = "manual"; }
    let view = [];
    let busy = false;
    let summary = "";
    let lastResults = [];
    const states = new Map();
    const progressTimers = new Map();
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
    root.innerHTML = pageHeader("更新队列", "可更新", LEDE)
      + '<div class="panel" style="margin-top:14px"><div class="list-toolbar" style="gap:8px;flex-wrap:wrap">'
      + '<input id="up-add-repo" class="input code-field" style="flex:1;min-width:240px;max-width:540px" placeholder="添加更新源：owner/repo 或 GitHub 链接" spellcheck="false" aria-label="添加 GitHub 更新源">'
      + '<button id="up-add-btn" class="btn btn-sm btn-signal" type="button">添加更新</button>'
      + '<span class="small muted">添加仓库后立即核对发布；匹配到本机程序会进入可更新队列</span>'
      + '</div></div>'
      + '<div class="panel" style="margin-top:12px"><div class="list-toolbar" style="gap:8px;flex-wrap:wrap">'
      + '<span>排序安装</span>'
      + '<select id="up-sort" class="input" style="width:auto;min-width:140px" aria-label="排序安装顺序">'
      + '<option value="manual">手动顺序</option><option value="name">名称 A → Z</option><option value="name-desc">名称 Z → A</option><option value="ready">已下载优先</option><option value="pending">未下载优先</option>'
      + '</select>'
      + '<button id="up-toggle-all" class="btn btn-sm btn-quiet" type="button">全选 / 清空</button>'
      + '<span style="flex:1"></span>'
      + '<button id="up-run-selected" class="btn btn-sm btn-signal" type="button">一键更新选中</button>'
      + '</div>'
      + '<div id="up-summary" class="small muted up-summary" style="padding:0 16px 10px"></div>'
      + '<div class="panel-body" id="up-list" style="max-height:none"></div>'
      + '</div>';
    const listEl = $("#up-list");
    const summaryEl = $("#up-summary");
    const runBtn = $("#up-run-selected");
    const sortSel = $("#up-sort");
    const toggleAllBtn = $("#up-toggle-all");
    const addInput = $("#up-add-repo");
    const addBtn = $("#up-add-btn");
    if (sortSel) sortSel.value = sortMode;
    const rowFor = (id) => $$("[data-up-row]", listEl || root).find((el) => el.dataset.upRow === id);
    const setState = (id, text) => { states.set(id, text); const row = rowFor(id); const el = row && $("[data-up-state]", row); if (el) el.textContent = text; };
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
      const okCount = results.filter((x) => x.ok).length; const failCount = results.length - okCount;
      mask = document.createElement("div"); mask.id = "up-result-mask"; mask.className = "up-result-mask";
      mask.setAttribute("role", "dialog"); mask.setAttribute("aria-modal", "true"); mask.setAttribute("aria-label", title || "更新结果");
      mask.innerHTML = '<div class="up-result-card"><div class="up-result-head"><div><h3>' + esc(title || "更新结果") + '</h3><p class="small muted">' + esc(summary || "") + '</p></div><button class="icon-btn" type="button" data-up-result-close aria-label="关闭">✕</button></div>'
        + '<div class="up-result-summary"><span class="tag tag-ok">成功 ' + okCount + '</span><span class="tag ' + (failCount ? "tag-warn" : "tag-ok") + '">失败 ' + failCount + '</span></div>'
        + '<div class="up-result-list">' + results.map((x) => '<div class="up-result-item ' + (x.ok ? "is-ok" : "is-fail") + '"><span class="up-result-mark" aria-hidden="true">' + (x.ok ? "✓" : "!") + '</span><div class="up-result-main"><strong>' + esc(x.program) + '</strong><p>' + esc(x.message || (x.ok ? "升级完成" : "失败")) + '</p></div></div>').join("") + '</div>'
        + '<div class="up-result-foot"><button class="btn btn-sm btn-signal" type="button" data-up-result-close>关闭</button></div></div>';
      document.body.appendChild(mask);
      const close = () => { mask.remove(); document.removeEventListener("keydown", onKey); };
      const onKey = (e) => { if (e.key === "Escape") close(); };
      $$("[data-up-result-close]", mask).forEach((b) => { b.onclick = close; });
      mask.addEventListener("click", (e) => { if (e.target === mask) close(); });
      document.addEventListener("keydown", onKey);
    };
    const renderSummary = () => {
      if (!summaryEl) return;
      if (!summary) { summaryEl.innerHTML = esc("按列表顺序逐个处理：下载 → 验证 SHA-256 → 静默安装；单个失败不会中断后面的项目。"); return; }
      const ok = lastResults.filter((x) => x.ok).length; const fail = lastResults.length - ok;
      summaryEl.innerHTML = '<div class="up-summary-line"><span>' + esc(summary) + '</span>' + (lastResults.length ? '<button class="link-btn" id="up-show-result" type="button">查看结果</button>' : "") + '</div>';
      const b = $("#up-show-result", summaryEl); if (b) b.onclick = () => showResultDialog(lastResults, "更新结果");
    };
    const paint = () => {
      view = sortItems(readyItems);
      const targets = view.filter((s) => selected.has(s.id) && !s.done);
      if (runBtn) { runBtn.disabled = busy || targets.length === 0; runBtn.textContent = busy ? "正在按顺序更新…" : ("一键更新选中（" + targets.length + "）"); }
      renderSummary();
      if (!listEl) return;
      listEl.innerHTML = view.map((s, idx) => {
        const checked = selected.has(s.id);
        const lock = busy || s.done;
        return '<div class="detect-row" data-up-row="' + esc(s.id) + '"' + (s.done ? ' style="opacity:.72"' : '') + '>'
          + '<input type="checkbox" data-up-check="' + esc(s.id) + '" ' + (checked ? 'checked ' : '') + (lock ? 'disabled ' : '') + 'aria-label="选择 ' + esc(s.program) + '" style="margin-right:4px">'
          + '<span class="detect-ico is-signal" title="安装顺序 ' + (idx + 1) + '"><svg class="icon"><use href="icons.svg#ic-download"></use></svg></span>'
          + '<div class="detect-main"><div class="detect-name"><span class="tag" style="margin-right:6px">#' + (idx + 1) + '</span>' + esc(s.program) + ' <span class="version-chip">' + esc(s.local_version || "?") + ' → ' + esc(s.latest_version) + '</span></div>'
          + '<div class="detect-path">' + esc(s.repo) + ' · 资产 ' + esc(s.asset || "未匹配") + (s.download_ready ? ' · 已下载就绪' : '') + '</div>'
          + '<div class="small muted" data-up-state>' + esc(states.get(s.id) || "") + '</div>'
          + '<div class="up-progress" data-up-progress hidden><div class="up-progress-bar"><div class="up-progress-fill"></div></div><span class="up-progress-text"></span></div>'
          + '</div>'
          + '<div class="detect-side" style="gap:6px;flex-wrap:wrap;justify-content:flex-end">'
          + '<button class="btn btn-sm btn-quiet" data-up-move="up" data-up-id="' + esc(s.id) + '" title="上移一位" ' + (lock ? 'disabled ' : '') + 'type="button">↑</button>'
          + '<button class="btn btn-sm btn-quiet" data-up-move="down" data-up-id="' + esc(s.id) + '" title="下移一位" ' + (lock ? 'disabled ' : '') + 'type="button">↓</button>'
          + '<button class="btn btn-sm" data-up-dl="' + esc(s.id) + '" ' + ((!s.asset_url || lock) ? 'disabled ' : '') + 'type="button">下载并校验</button>'
          + '<button class="btn btn-sm" data-up-run="' + esc(s.id) + '" ' + ((!s.download_ready || lock) ? 'disabled ' : '') + 'type="button">升级</button>'
          + '<button class="btn btn-sm btn-signal" data-up-one="' + esc(s.id) + '" ' + (lock ? 'disabled ' : '') + 'type="button">一键更新</button>'
          + '</div></div>';
      }).join("") || emptyHtml("没有待升级的程序", "目前没有已核对到更高版本的已安装程序。可以直接在上方输入 GitHub 仓库添加更新源，或到「GitHub 更新源」核对。");
    };
    const runPipeline = async (s) => {
      setState(s.id, "正在下载…");
      startPoll(s.id);
      let dl;
      try { dl = await invoke("download_update", { id: s.id }); } catch (e) { hideBar(s.id); const msg = String(e); setState(s.id, "失败：" + shortMsg(msg)); logDiag("error", "update-pipeline", s.program + " 下载失败：" + msg); return { ok: false, msg }; }
      stopPoll(s.id);
      if (!dl || !dl.ok) { hideBar(s.id); const msg = sigFailure(dl); setState(s.id, "失败：" + shortMsg(msg)); logDiag("error", "update-pipeline", s.program + "：" + msg); return { ok: false, msg }; }
      hideBar(s.id);
      const sig = dl.digest_ok ? "SHA-256 与仓库一致" : (dl.signed ? "Windows 签名有效" : "未提供摘要，跳过 Windows 签名拦截");
      setState(s.id, "下载完成（" + sig + "），正在安装…");
      let up;
      try { up = await invoke("run_upgrade", { id: s.id, allowUnsigned: true }); } catch (e) { const msg = String(e); setState(s.id, "失败：" + shortMsg(msg)); logDiag("error", "update-pipeline", s.program + " 升级失败：" + msg); return { ok: false, msg }; }
      if (up && up.ok) { const msg = up.message || "升级完成"; setState(s.id, "已更新：" + msg + (up.restart ? "（需重启）" : "")); s.done = true; return { ok: true, msg }; }
      const msg = (up && (up.message || up.error)) || "升级失败"; setState(s.id, "失败：" + shortMsg(msg)); logDiag("error", "update-pipeline", s.program + "：" + msg); return { ok: false, msg };
    };
    const withBusy = async (fn) => { if (busy) return; busy = true; paint(); try { await fn(); } catch (e) { toast(String(e), true); logDiag("error", "update-action", (e && (e.stack || e.message)) || e); } finally { busy = false; paint(); } };
    if (listEl) {
      listEl.onchange = (e) => {
        const cb = e.target.closest("[data-up-check]"); if (!cb || busy || !cb.dataset.upCheck) return;
        if (cb.checked) selected.add(cb.dataset.upCheck); else selected.delete(cb.dataset.upCheck);
        paint();
      };
      listEl.onclick = async (e) => {
        const move = e.target.closest("[data-up-move]");
        if (move) {
          if (busy) return;
          const ids = view.map((s) => s.id); const i = ids.indexOf(move.dataset.upId); const j = move.dataset.upMove === "up" ? i - 1 : i + 1;
          if (i < 0 || j < 0 || j >= ids.length) return;
          [ids[i], ids[j]] = [ids[j], ids[i]];
          persistManual(ids); sortMode = "manual"; if (sortSel) sortSel.value = "manual"; try { localStorage.setItem(SORT_KEY, "manual"); } catch (_) { /* 忽略存储异常 */ }
          paint(); return;
        }
        const btn = e.target.closest("[data-up-dl],[data-up-run],[data-up-one]"); if (!btn) return;
        const id = btn.dataset.upDl || btn.dataset.upRun || btn.dataset.upOne; const s = readyItems.find((x) => x.id === id);
        if (!s || busy) return;
        if (btn.hasAttribute("data-up-dl")) {
          await withBusy(async () => {
            setState(s.id, "正在下载…"); startPoll(s.id);
            try {
              const out = await invoke("download_update", { id: s.id }); stopPoll(s.id);
              if (out && out.ok) { hideBar(s.id); s.download_ready = true; setState(s.id, doneText(out)); toast(out.digest_ok ? "SHA-256 校验完成，可以升级" : "下载并校验完成", false); }
              else { hideBar(s.id); const msg = sigFailure(out); setState(s.id, shortMsg(msg)); toast((out && out.signature_status === "DigestMismatch") ? "SHA-256 不一致，已拒绝" : "下载校验失败", true); }
            } catch (e) { hideBar(s.id); setState(s.id, String(e)); toast(String(e), true); logDiag("error", "download-update", s.program + "：" + String(e)); }
          });
          return;
        }
        if (btn.hasAttribute("data-up-run")) {
          await withBusy(async () => {
            if (!confirm("运行已下载的安装包进行静默升级？MSI 使用 /qn，EXE 使用 /S；需要重启的结果会明确标记。")) return;
            setState(s.id, "正在安装升级，请保持程序运行…");
            try {
              const out = await invoke("run_upgrade", { id: s.id, allowUnsigned: true });
              if (out && out.ok) { s.done = true; setState(s.id, "已更新：" + (out.message || "升级完成") + (out.restart ? "（需重启）" : "")); toast(out.message || "升级完成"); setTimeout(() => location.reload(), 1100); }
              else { const msg = (out && (out.message || out.error)) || "升级失败"; setState(s.id, "失败：" + shortMsg(msg)); toast(msg, true); }
            } catch (e) { setState(s.id, String(e)); toast(String(e), true); logDiag("error", "run-upgrade", s.program + "：" + String(e)); }
          });
          return;
        }
        if (btn.hasAttribute("data-up-one")) {
          await withBusy(async () => {
            if (!confirm("一键更新 " + s.program + "：下载 → 验证 SHA-256 → 静默安装，继续吗？")) return;
            summary = ""; lastResults = []; paint();
            const res = await runPipeline(s);
            const r = { program: s.program, ok: res.ok, message: res.ok ? ("已更新：" + res.msg) : res.msg };
            lastResults = [r]; summary = res.ok ? "更新完成：成功 1 个" : "更新失败：失败 1 个"; paint();
            if (res.ok) toast("已更新 " + s.program); else toast(s.program + " 更新失败：" + res.msg, true);
            showResultDialog(lastResults, "更新结果");
          });
        }
      };
    }
    if (sortSel) {
      sortSel.onchange = () => {
        if (busy) { sortSel.value = sortMode; return; }
        sortMode = sortSel.value;
        try { localStorage.setItem(SORT_KEY, sortMode); } catch (_) { /* 忽略存储异常 */ }
        if (sortMode === "manual") persistManual(view.map((s) => s.id));
        paint();
      };
    }
    if (toggleAllBtn) {
      toggleAllBtn.onclick = () => {
        if (busy) return;
        const active = view.filter((s) => !s.done);
        const allOn = active.length > 0 && active.every((s) => selected.has(s.id));
        active.forEach((s) => { if (allOn) selected.delete(s.id); else selected.add(s.id); });
        paint();
      };
    }
    if (runBtn) {
      runBtn.onclick = async () => {
        if (busy) return;
        const targets = view.filter((s) => selected.has(s.id) && !s.done);
        if (!targets.length) { toast("没有选中待更新的程序", true); return; }
        const lines = targets.map((s, i) => (i + 1) + ". " + s.program + "  " + (s.local_version || "?") + " → " + s.latest_version).join("\n");
        if (!confirm("按当前列表顺序一键更新 " + targets.length + " 个程序？\n\n" + lines + "\n\n将依次下载、验证 SHA-256 并静默安装；单个失败不会中断后面的项目。")) return;
        busy = true; summary = ""; lastResults = []; paint();
        const results = [];
        for (let i = 0; i < targets.length; i++) {
          const s = targets[i];
          if (summaryEl) summaryEl.textContent = "正在按顺序更新：第 " + (i + 1) + " / " + targets.length + " 个 · " + s.program;
          let res;
          try { res = await runPipeline(s); } catch (e) { const msg = String(e); setState(s.id, "失败：" + shortMsg(msg)); logDiag("error", "batch-update", s.program + "：" + msg); res = { ok: false, msg }; }
          results.push({ program: s.program, ok: res.ok, message: res.ok ? (res.msg || "升级完成") : res.msg });
        }
        busy = false;
        const okCount = results.filter((x) => x.ok).length; const failCount = results.length - okCount;
        lastResults = results; summary = "按顺序安装完成：成功 " + okCount + " 个，失败 " + failCount + " 个";
        paint();
        toast(failCount ? ("批量更新完成：成功 " + okCount + "，失败 " + failCount) : ("批量更新完成：已成功更新 " + okCount + " 个"), failCount > 0);
        showResultDialog(results, "更新结果");
      };
    }
    if (addBtn && addInput) {
      const addSource = async () => {
        if (addBtn.disabled) return;
        const raw = addInput.value.trim();
        if (!raw) { toast("请输入 GitHub 仓库（owner/repo）或仓库链接", true); return; }
        const repo = normalizeGithubRepo(raw);
        if (!/^[A-Za-z0-9-]+\/[A-Za-z0-9._-]+$/.test(repo)) { toast("仓库名应为 owner/repo", true); return; }
        addBtn.disabled = true; addBtn.textContent = "正在添加并核对…";
        try {
          const existing = allSources.find((x) => String(x.repo || "").toLowerCase() === repo.toLowerCase());
          if (!existing) {
            let progs = [];
            try { const pr = await invoke("list_programs"); progs = (pr && pr.items) || []; } catch (_) { progs = []; }
            const norm = (x) => String(x || "").toLowerCase().replace(/[^a-z0-9]+/g, "");
            const rn = norm(repo.split("/")[1]);
            let match = null;
            for (const p of progs) { const pn = norm(p.name); if (!pn || pn.length < 2) continue; if (pn === rn || (rn.includes(pn) || pn.includes(rn)) && Math.min(pn.length, rn.length) >= 3) { match = p; break; } }
            const program = match ? match.name : (repo.split("/")[1] || repo);
            const localVersion = match ? (match.version || "") : "";
            const out = await invoke("add_source", { repo, program, localVersion });
            if (!out || !out.ok) throw new Error((out && out.error) || "添加失败");
            toast(match ? ("已添加 " + repo + "，正在核对最新发布…") : ("已添加 " + repo + "；未匹配到本机已安装程序，仅加入更新源"));
          } else { toast("更新源已存在，正在重新核对…"); }
          const res = await invoke("check_sources", { token: null });
          if (res && res.ok) { toast((existing ? "已重新核对 " : "更新源已添加并核对 ") + repo); setTimeout(() => location.reload(), 700); }
          else { toast("已添加，但核对失败：" + ((res && res.error) || "未知错误"), true); addBtn.disabled = false; addBtn.textContent = "添加更新"; }
        } catch (e) { toast(String(e), true); logDiag("error", "add-update-source", repo + "：" + String(e)); addBtn.disabled = false; addBtn.textContent = "添加更新"; }
      };
      addBtn.onclick = addSource;
      addInput.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); addSource(); } });
    }
    paint();
  }

  async function renderUninstall() {
    const root = $(".page-inner");
    root.innerHTML = pageHeader("卸载与残留", "卸载与残留", "调用程序自己登记的卸载器，退出后立即按追踪记录、登记路径和规则扫描残留。文件进入隔离区，可从历史恢复；注册表删除只勾选有依据的项。")
      + '<div class="panel" style="margin-top:14px"><div class="list-toolbar"><span>本机程序</span><span class="small muted">正在读取程序清单</span></div><div class="panel-body" style="max-height:none">' + skeletonListHtml("正在读取本机程序…", 8) + '</div></div>';
    ready();
    const r = resultError(await invoke("list_programs"), "程序清单读取失败");
    const progs = r.items || [];
    const nav = $(".n-uninstall .nav-count"); if (nav) nav.textContent = progs.length;
    setTopMeta("共 " + progs.length + " 个程序");
    root.innerHTML = pageHeader("卸载与残留", "卸载与残留", "调用程序自己登记的卸载器，退出后立即按追踪记录、登记路径和规则扫描残留。文件进入隔离区，可从历史恢复；注册表删除只勾选有依据的项。")
      + '<div class="panel" style="margin-top:14px"><div class="list-toolbar"><span>本机程序 <strong>' + progs.length + '</strong> 个</span><span class="small muted">全部列出</span></div><div id="un-body" class="panel-body" style="max-height:none"></div></div><div id="un-residuals" class="mt-2"></div>';
    const body = $("#un-body"); const resWrap = $("#un-residuals");
    const paint = () => {
      body.innerHTML = progs.map((p) => {
        const has = !!(p.uninstall_string || "").trim();
        return '<div class="detect-row"><span class="detect-ico"><svg class="icon"><use href="icons.svg#ic-trash"></use></svg></span><div class="detect-main"><div class="detect-name">' + esc(p.name) + ' <span class="mono small">' + esc(p.version || "") + '</span></div><div class="detect-path">' + esc(p.publisher || "未登记发布者") + ' · ' + esc(p.install_location || "无安装目录") + '</div></div><div class="detect-side"><button class="btn btn-sm" data-un-scan="' + esc(p.id) + '" type="button">扫描残留</button>' + (has || p.provenance === "store" ? '<button class="btn btn-sm btn-danger" data-un-run="' + esc(p.id) + '" type="button">卸载</button>' : '<span class="small muted">没有登记卸载器</span>') + '</div></div>';
      }).join("") || emptyHtml("没有可列出的程序", "注册表和安装登记里暂时没有程序。");
      $$("[data-un-run]", body).forEach((b) => { b.onclick = async () => {
        const p = progs.find((x) => x.id === b.dataset.unRun); if (!p || !confirm("卸载 " + p.name + "？\n会先关闭占用该目录的进程并调用程序登记的卸载器，是否成功以退出码和实际残留为准。")) return;
        b.disabled = true; toast("正在卸载 " + p.name + "…");
        try { const rr = await invoke("run_uninstall", { programId: p.id, silent: true }); const ok = rr.ok && (rr.code === 0 || rr.code === 3010 || rr.code === 1641); toast(ok ? (rr.scan_residual ? "卸载程序已退出，正在扫描残留" : "卸载程序已退出；设置已关闭卸载后自动扫描") : ("卸载返回 " + (rr.code == null ? "失败" : rr.code)), !ok); if (rr.scan_residual) await scan(p.id); }
        catch (e) { toast(String(e), true); } finally { b.disabled = false; }
      }; });
      $$("[data-un-scan]", body).forEach((b) => { b.onclick = () => { const p = progs.find((x) => x.id === b.dataset.unScan); if (p) scan(p.id); }; });
    };
    const scan = async (id) => {
      const p = progs.find((x) => x.id === id); resWrap.innerHTML = skeletonListHtml("正在扫描 " + (p ? p.name : "") + " 的残留…", 4);
      try {
        const rr = await invoke("scan_residuals", { programId: id }); if (!rr.ok) throw new Error(rr.error || "扫描失败"); const items = rr.items || [];
        resWrap.innerHTML = '<div class="panel"><div class="list-toolbar"><span>' + esc(p ? p.name : "") + ' · 残留 <strong>' + items.length + '</strong> 项</span><span class="small muted">规则推测项默认不勾</span></div><div class="panel-body" style="max-height:420px">' + (items.map((x) => {
          const conf = x.confidence === "traced" ? "追踪记录" : x.confidence === "derived" ? "登记路径" : "规则推测"; const can = x.kind === "file" || x.kind === "dir";
          return '<label class="checkline" style="display:flex;padding:8px 12px"><input type="checkbox" data-res="' + esc(x.id) + '" ' + (x.checked && x.confidence !== "guessed" && can ? "checked" : "") + ' ' + (!can ? "disabled" : "") + '><span style="flex:1"><strong>' + esc(conf) + '</strong> · ' + esc(x.kind) + ' · ' + esc(x.reason) + '<span class="mono" style="display:block;overflow-wrap:anywhere">' + esc(x.path) + '</span></span><span class="mono small">' + human(x.size) + '</span></label>';
        }).join("") || '<p class="small muted" style="padding:14px">没有发现这个程序的残留文件或登记项。</p>') + '</div>' + (items.some((x) => x.kind === "file" || x.kind === "dir") ? '<div class="panel-foot"><span class="small muted">文件会移入隔离区，注册表与服务项保留人工核对</span><button class="btn btn-sm btn-danger" id="res-clean" type="button">清理选中的文件残留</button></div>' : "") + '</div>';
        const clean = $("#res-clean");
        if (clean) clean.onclick = async () => { const ids = $$("[data-res]:checked", resWrap).map((x) => x.dataset.res); if (!ids.length) return toast("没有选中可清理的残留", true); if (!confirm("把选中的文件/目录移入隔离区？历史里会保留恢复记录。")) return; clean.disabled = true; try { const out = await invoke("cleanup_residuals", { programId: id, ids }); toast(out.ok ? "已隔离 " + out.cleaned.length + " 项" : (out.error || "清理失败"), !out.ok); if (out.ok) await scan(id); } finally { clean.disabled = false; } };
      } catch (e) { resWrap.innerHTML = emptyHtml("残留扫描失败", String(e)); }
    };
    paint();
  }

  async function renderRepoPage(center) {
    const root = $(".page-inner");
    const title = center ? "安装中心" : "安装包仓库";
    const lede = center ? "从本地仓库里实际存在的安装包开始带追踪安装：先拍快照，再运行安装器，退出后比对并留下记录。" : "导入、校验和管理磁盘上真实的安装包。每次校验重新计算哈希并验证 Authenticode 签名；清理只移出超出保留数量的旧包。";
    root.innerHTML = pageHeader(center ? "装进来" : "来源与还原", title, lede) + '<div class="inline mt-2"><button id="repo-import" class="btn btn-sm btn-signal" type="button">导入安装包</button><button id="repo-verify" class="btn btn-sm" type="button">校验全部</button><button id="repo-prune" class="btn btn-sm" type="button">清理旧版本</button></div><div id="repo-body" class="mt-2"></div>';
    ready();
    const body = $("#repo-body"); let sigs = {};
    const paint = async () => {
      body.innerHTML = skeletonListHtml("正在读取安装包仓库…", 5);
      try {
        const r = resultError(await invoke("index_repo"), "仓库读取失败"); const items = r.items || [];
        for (const sel of [".n-install .nav-count", ".n-installers .nav-count"]) { const e = $(sel); if (e) e.textContent = items.length; }
        setTopMeta("仓库里有 " + items.length + " 个安装包"); window.__sdRepo = items;
        body.innerHTML = items.length ? '<div class="panel"><div class="list-toolbar"><span>全部安装包 <strong>' + items.length + '</strong> 个</span><span class="small muted">哈希来自本次索引</span></div><div class="panel-body soft-list" style="max-height:none">' + items.map((it) => {
          const sig = sigs[it.file]; const sigText = sig ? (sig.signed ? "签名有效" : "签名 " + esc(sig.signature_status)) : "尚未校验签名"; const sigCls = sig ? (sig.signed ? "tag-ok" : "tag-warn") : "";
          return '<article class="soft"><span class="soft-icon"><svg class="icon"><use href="icons.svg#ic-file"></use></svg></span><div class="soft-main"><div class="soft-title"><span class="soft-name">' + esc(it.program) + '</span><span class="tag ' + sigCls + '">' + esc(sigText) + '</span></div><div class="soft-sub"><span class="mono">' + esc(it.file) + '</span><span class="dot"></span><span>' + human(it.size) + '</span><span class="dot"></span><span>版本 ' + esc(it.version || "未识别") + '</span></div><div class="small muted mono" style="margin-top:4px;overflow-wrap:anywhere">SHA-256 ' + esc(it.sha256) + '</div>' + (sig && sig.signature_detail ? '<div class="small muted" style="overflow-wrap:anywhere">' + esc(sig.signature_detail) + '</div>' : "") + '</div><div class="soft-side"><button class="btn btn-sm ' + (center ? "btn-signal" : "") + '" data-reinstall="' + esc(it.file) + '" type="button">' + (center ? "带追踪安装" : "用它重装") + '</button></div></article>';
        }).join("") + '</div></div>' : emptyHtml("仓库还是空的", "点「导入安装包」把真实存在的安装文件复制进仓库。");
        $$("[data-reinstall]", body).forEach((b) => { b.onclick = async () => {
          const info = await invoke("app_info"); const path = (info.repo_dir || "").replace(/[\\/]+$/, "") + "\\" + b.dataset.reinstall;
          if (!confirm("运行 " + b.dataset.reinstall + " 并捕获安装前后变化？")) return; b.disabled = true; toast("正在录制安装，请在安装器里完成操作…");
          try { const bar = document.createElement("div"); bar.className = "panel"; bar.style.marginTop = "10px"; body.prepend(bar); const rr = await runTrackedCapture(path, bar, b); toast(rr && rr.id ? "安装完成，追踪已保存" : ((rr && rr.error) || "未完成"), !(rr && rr.id)); if (rr && rr.id) await paint(); } finally { b.disabled = false; }
        }; });
      } catch (e) { body.innerHTML = emptyHtml("仓库读取失败", String(e)); }
    };
    $("#repo-import").onclick = async () => { const path = prompt("输入要导入的安装包完整路径："); if (!path) return; try { const r = await invoke("import_repo", { path }); toast(r.ok ? "已导入 " + r.item.file : (r.error || "导入失败"), !r.ok); if (r.ok) await paint(); } catch (e) { toast(String(e), true); } };
    $("#repo-verify").onclick = async () => { const b = $("#repo-verify"); b.disabled = true; b.textContent = "校验中…"; try { const r = await invoke("verify_repo"); if (!r.ok) throw new Error(r.error || "校验失败"); sigs = {}; for (const it of r.items || []) sigs[it.file] = it; toast("已校验 " + r.items.length + " 个安装包"); await paint(); } catch (e) { toast(String(e), true); } finally { b.disabled = false; b.textContent = "校验全部"; } };
    $("#repo-prune").onclick = async () => { const keepText = prompt("每个程序保留最近几个版本？当前正在安装的版本会保留。", "3"); if (!keepText) return; const keep = Number(keepText); if (!Number.isInteger(keep) || keep < 1 || keep > 20) return toast("保留数量应为 1 到 20 的整数", true); if (!confirm("将清理超出保留数量的旧安装包，确定继续？")) return; try { const r = await invoke("prune_repo", { keep }); toast(r.ok ? "移出 " + r.removed.length + " 个旧版本，保留 " + r.retained.length + " 个" : (r.error || "清理失败"), !r.ok); if (r.ok) await paint(); } catch (e) { toast(String(e), true); } };
    await paint();
  }
  async function renderInstall() { await renderRepoPage(true); }
  async function renderInstallers() { await renderRepoPage(false); }


  async function runTrackedCapture(path, st, go) {
    if (go) go.disabled = true; let finished = false;
    const draw = (s) => { st.innerHTML = '<div style="padding:12px"><div class="small" style="display:flex;justify-content:space-between;margin-bottom:6px"><span>' + esc(s.message || "正在准备捕获") + '</span><span>' + esc(String(s.progress || 0)) + '%</span></div><div style="height:6px;border-radius:3px;background:var(--line,#e5e7eb);overflow:hidden"><div style="height:100%;width:' + Math.max(0, Math.min(100, Number(s.progress) || 0)) + '%;background:var(--signal,#2563eb);transition:width .25s"></div></div><div style="margin-top:10px"><button class="btn btn-sm btn-danger" id="cap-cancel" type="button">取消录制</button></div></div>'; const c = $("[id=cap-cancel]", st); if (c) c.onclick = async () => { c.disabled = true; c.textContent = "正在取消…"; try { await invoke("cancel_capture"); } catch (e) { toast(String(e), true); } }; };
    const timer = setInterval(async () => { if (finished) return; try { const s = await invoke("capture_status"); if (!finished && s && s.ok) draw(s); } catch (_) {} }, 400);
    try { draw({ progress: 0, message: "正在准备捕获" }); return await invoke("capture_install", { installer: path }); } finally { finished = true; clearInterval(timer); if (go) go.disabled = false; }
  }
  async function renderCapture() {
    const root = $(".page-inner");
    root.innerHTML = pageHeader("安装追踪", "捕获安装", "路线 A：先拍程序目录与卸载登记的快照，再运行你选的安装程序，退出后重新拍快照并逐项比对。安装器自建又自删的临时对象看不见，其余真实新增、改写和删除都会写入追踪记录。")
      + `<div class="panel" style="margin-top:14px"><div class="list-toolbar"><input id="cap-path" class="input code-field" style="flex:1" placeholder="安装包完整路径，例如 D:\\Downloads\\AppSetup.exe" spellcheck="false"><button id="cap-go" class="btn btn-sm btn-signal" type="button">开始录制</button></div><div id="cap-status" class="panel-body"></div></div><div class="panel mt-2"><div class="list-toolbar"><span>追踪记录 <strong id="cap-count">0</strong> 条</span><span class="small muted">保存在本机 traces 目录</span></div><div id="cap-list" class="panel-body" style="max-height:none"></div></div>`;
    ready();
    const traces = async () => {
      const wrap = $("#cap-list"); const st = $("#cap-status");
      wrap.innerHTML = skeletonListHtml("正在读取追踪记录…", 4);
      try {
        const r = await invoke("list_traces"); const items = (r && r.items) || []; $("#cap-count").textContent = items.length; setTopMeta(`${items.length} 条安装追踪记录`);
        wrap.innerHTML = items.map((t) => `<div class="soft"><span class="soft-icon"><svg class="icon"><use href="icons.svg#ic-activity"></use></svg></span><div class="soft-main"><div class="soft-title"><span class="soft-name">${esc(t.installer.split(/[\\/]/).pop())}</span><span class="tag tag-ok">${t.events.length} 条变化</span></div><div class="soft-sub"><span>${timeText(t.created)}</span><span class="dot"></span><span>${human(Math.abs(t.net_bytes))} 净变化</span><span class="dot"></span><span>${esc(t.note || "")}</span></div></div><div class="soft-side"><button class="btn btn-sm" data-trace="${esc(t.id)}" type="button">查看清单</button></div></div>`).join("") || emptyHtml("还没有追踪记录", "录制一次安装后，新增、改写和删除的文件与注册表会出现在这里。");
        $$("[data-trace]", wrap).forEach((b) => { b.onclick = async () => { const rr = await invoke("load_trace", { id: b.dataset.trace }); if (!rr.ok) return toast(rr.error || "读取失败", true); st.innerHTML = `<div class="small muted" style="padding:10px">追踪 ${esc(rr.trace.id)} · ${rr.trace.events.length} 条事件</div><pre style="white-space:pre-wrap;overflow-wrap:anywhere;padding:0 12px 14px;font-size:12px">${esc(JSON.stringify(rr.trace.events, null, 2))}</pre>`; st.scrollIntoView({ behavior: "smooth", block: "nearest" }); }; });
      } catch (e) { wrap.innerHTML = emptyHtml("追踪记录读取失败", String(e)); }
    };
    $("#cap-go").onclick = async () => {
      const path = $("#cap-path").value.trim(); const st = $("#cap-status"); const go = $("#cap-go");
      if (!path) return toast("先填写安装程序路径", true);
      if (!confirm("将运行所选安装程序。安装前后的全盘约定目录和注册表快照会用于比对，过程可能需要一段时间。继续吗？")) return;
      try { const r = await runTrackedCapture(path, st, go); if (!r || r.ok === false && r.error) throw new Error(r.error || "捕获失败"); st.innerHTML = emptyHtml("捕获完成", `${r.events.length} 条变化 · 安装包 SHA-256 已记录 · ${r.note || ""}`); toast("追踪记录已保存"); await traces(); }
      catch (e) { st.innerHTML = emptyHtml("捕获没有完成", String(e)); toast("捕获没有完成", true); }
    };
    await traces();
  }

  async function renderDrivers() {
    const root = $(".page-inner");
    root.innerHTML = pageHeader("驱动与固件", "驱动与固件", "读取 Windows 当前实际登记的 PnP 驱动、签名状态和有问题的设备。驱动更新由 Windows Update 管理，避免用不明来源的内核文件替换系统驱动。")
      + '<div class="inline mt-2"><button class="btn btn-sm btn-signal" id="drv-scan" type="button">重新扫描</button><button class="btn btn-sm" id="drv-rp" type="button">创建系统还原点</button><button class="btn btn-sm" id="drv-update" type="button">打开 Windows 更新</button><button class="btn btn-sm" id="drv-install" type="button">从本地安装或更新驱动</button></div><div id="drv-body" class="mt-2"></div>';
    ready();
    const body = $("#drv-body");
    const load = async () => {
      body.innerHTML = skeletonListHtml("正在读取设备与驱动签名…", 6);
      $("#drv-scan").disabled = true;
      try {
        const force = window.__drvForce === true; const results = await Promise.all([invoke("scan_drivers", { force }), invoke("driver_packages", { force }).catch((e) => ({ ok: false, error: String(e) }))]);
        const r = results[0]; let pk = results[1];
        if (!r || !r.ok) throw new Error((r && r.error) || "驱动扫描失败");
        const data = r.data || {}; const drivers = data.drivers || []; const problems = data.problems || [];
        const unsigned = drivers.filter((d) => !d.signed).length;
        setTopMeta(`${drivers.length} 个驱动 · ${problems.length} 个设备需要处理`);
        body.innerHTML = `<div class="stats">${statCard("已登记驱动", drivers.length, "Windows PnP 驱动")}${statCard("无内嵌签名", unsigned, "部分系统驱动使用目录签名，不视为无效", unsigned > 0)}${statCard("问题设备", problems.length, "设备状态不是 OK", problems.length > 0)}</div>`
          + (problems.length ? `<div class="callout mt-2"><svg class="icon"><use href="icons.svg#ic-alert"></use></svg><div><strong>需要处理的设备：</strong>${problems.map((p) => esc(p.name || p.instance) + "（" + esc(p.status) + "）").join("、")}</div></div>` : "")
          + `<div class="panel mt-2"><div class="list-toolbar"><span>驱动清单 <strong>${drivers.length}</strong> 条</span><span class="small muted">全部列出${data.scanned_at ? " · 读取于 " + new Date(data.scanned_at * 1000).toLocaleTimeString() : ""}</span></div><div class="panel-body" style="max-height:none"><table style="width:100%;border-collapse:collapse;font-size:12.5px"><thead><tr><th style="text-align:left;padding:8px">设备 / 驱动</th><th style="text-align:left">厂商</th><th style="text-align:left">版本</th><th style="text-align:left">签名</th><th style="text-align:left">INF</th></tr></thead><tbody>${drivers.map((d) => `<tr style="border-top:1px solid var(--line)"><td style="padding:8px">${esc(d.name || "未命名设备")}<div class="small muted">${esc(d.class || "")}</div></td><td>${esc(d.provider || "未登记")}</td><td class="mono">${esc(d.version || "—")}</td><td><span class="tag ${d.signed ? "tag-ok" : "tag-warn"}">${d.signed ? "有效" : "未内嵌"}</span></td><td class="mono">${esc(d.inf || "—")}</td></tr>`).join("")}</tbody></table></div></div>`;
        const d = pk && pk.ok ? pk.data : {}; const packs = d.packages || []; const fw = d.firmware || [];
        const extra = `<div class="panel mt-2"><div class="list-toolbar"><span>第三方驱动包 <strong>${packs.length}</strong> 个</span><span class="small muted">pnputil 读取 · 卸载前自动创建还原点</span></div><div class="panel-body" style="max-height:none">${packs.map((p) => `<div class="soft"><div class="soft-main"><div class="soft-title"><span class="soft-name mono">${esc(p.published)}</span><span class="tag">${esc(p.original)}</span></div><div class="soft-sub"><span>${esc(p.provider || "未知厂商")}</span><span class="dot"></span><span>${esc(p.class || "")}</span><span class="dot"></span><span class="mono">${esc(p.version || "")}</span></div><div class="small muted">${esc(p.signer || "")}</div></div><div class="soft-side"><button class="btn btn-sm btn-danger" data-drv-remove="${esc(p.published)}" type="button">卸载驱动包</button></div></div>`).join("") || (pk && pk.ok ? emptyHtml("没有第三方驱动包", "系统只登记了 Windows 自带驱动，或 pnputil 没有返回可管理的 OEM 包。") : emptyHtml("驱动包读取失败", (pk && pk.error) || "pnputil 没有返回结果"))}</div></div><div class="panel mt-2"><div class="list-toolbar"><span>固件设备 <strong>${fw.length}</strong> 个</span><span class="small muted">固件更新仍由 Windows 更新和厂商工具提供；这里列出系统实际登记的固件设备与状态</span></div><div class="panel-body">${fw.map((f) => `<div class="soft"><div class="soft-main"><div class="soft-title"><span class="soft-name">${esc(f.name || "未命名固件")}</span><span class="tag ${f.status === "OK" ? "tag-ok" : "tag-warn"}">${esc(f.status || "未知")}</span></div><div class="small muted mono">${esc(f.instance || "")}</div></div></div>`).join("") || emptyHtml("没有发现固件设备", "这台机器的 PnP 固件类没有登记设备。")}</div></div>`;
        body.insertAdjacentHTML("beforeend", extra);
        $$("[data-drv-remove]", body).forEach((b) => { b.onclick = async () => { const p = b.dataset.drvRemove; if (!confirm("卸载驱动包 " + p + "？\n这会从系统驱动存储删除它并卸载绑定设备，相关硬件可能停止工作，直到重启或重新安装驱动。继续前会创建系统还原点。")) return; b.disabled = true; b.textContent = "正在处理…"; try { const out = await invoke("uninstall_driver_package", { published: p }); if (out.ok) { toast("驱动包已卸载"); alert(out.output || out.message || "完成"); await load(); } else { toast(out.error || "卸载失败", true); alert(out.error || "卸载失败"); b.disabled = false; b.textContent = "卸载驱动包"; } } catch (e) { toast(String(e), true); alert(String(e)); b.disabled = false; b.textContent = "卸载驱动包"; } }; });
      } catch (e) { body.innerHTML = emptyHtml("驱动读取失败", String(e)); } finally { const b = $("#drv-scan"); if (b) b.disabled = false; }
    };
    $("#drv-scan").onclick = () => { window.__drvForce = true; load().finally(() => { window.__drvForce = false; }); };
    $("#drv-rp").onclick = async () => { const b = $("#drv-rp"); b.disabled = true; try { const r = await invoke("create_restore_point", { description: "StackDeck 驱动操作前备份" }); toast(r.ok ? r.message : (r.error || "还原点创建失败"), !r.ok); } finally { b.disabled = false; } };
    $("#drv-update").onclick = async () => { const r = await invoke("open_system_page", { kind: "windows_update" }); if (!r || !r.ok) toast("系统没有打开 Windows 更新", true); };
    await load();
    $("#drv-install").onclick = async () => { const path = prompt("输入驱动 INF 文件的完整路径，或包含 INF 的驱动解压目录："); if (!path) return; if (!confirm("先创建系统还原点，再用 pnputil /add-driver /install 安装或更新驱动。部分设备需要重启后生效。继续吗？")) return; const b = $("#drv-install"); b.disabled = true; b.textContent = "正在安装…"; try { const out = await invoke("install_driver_package", { path }); if (out.ok) { toast("驱动安装或更新完成"); alert(out.output || out.message || "完成"); await load(); } else { toast(out.error || "驱动安装失败", true); alert(out.error || "驱动安装失败"); } } catch (e) { toast(String(e), true); alert(String(e)); } finally { b.disabled = false; b.textContent = "从本地安装或更新驱动"; } };
  }

  async function renderMigrate() {
    const root = $(".page-inner");
    root.innerHTML = pageHeader("无损迁移", "无损迁移", "选择已安装程序，先评估服务、驱动、MSI、运行状态和目标盘空间。只有评估没有阻断项的程序才能开始迁移，过程写入历史。")
      + `<div class="panel" style="margin-top:14px"><div class="list-toolbar"><label for="mig-target" class="small">目标根目录</label><input id="mig-target" class="input code-field" style="flex:1;max-width:420px" value="D:\\StackDeckMoved" spellcheck="false"><button id="mig-scan" class="btn btn-sm" type="button">读取候选程序</button></div><div id="mig-body" class="panel-body" style="max-height:none"></div></div>`;
    ready();
    const body = $("#mig-body")
    const load = async () => {
      body.innerHTML = skeletonListHtml("正在读取已安装程序…", 6);
      try {
        const r = resultError(await invoke("list_programs"), "程序读取失败");
        const progs = (r.items || []).filter((p) => p.install_location);
        setTopMeta(`${progs.length} 个带安装目录的程序可评估`);
        body.innerHTML = progs.map((p) => `<div class="detect-row" data-mig-row="${esc(p.id)}"><span class="detect-ico"><svg class="icon"><use href="icons.svg#ic-fork"></use></svg></span><div class="detect-main"><div class="detect-name">${esc(p.name)} <span class="mono small">${esc(p.version || "")}</span></div><div class="detect-path">${esc(p.install_location)}</div><div class="small muted" data-mig-result></div></div><div class="detect-side"><button class="btn btn-sm" data-mig-assess="${esc(p.name)}" type="button">评估</button><button class="btn btn-sm btn-signal" data-mig-run="${esc(p.name)}" type="button" disabled>迁移</button></div></div>`).join("") || emptyHtml("没有可评估的程序", "本机程序没有登记可用的安装目录。");
        $$("[data-mig-assess]", body).forEach((b) => { b.onclick = async () => {
          const row = b.closest("[data-mig-row]"); const out = $("[data-mig-result]", row); const run = $("[data-mig-run]", row);
          b.disabled = true; out.textContent = "正在评估…";
          const targetRoot = $("#mig-target").value.trim().replace(/[\\/]+$/, "") + "\\" + b.dataset.migAssess.replace(/[<>:"/\\|?*]/g, "_");
          try { const r = await invoke("assess_migration", { program: b.dataset.migAssess, target: targetRoot }); const a = r.assessment; if (!r.ok) { out.textContent = r.error || "评估失败"; return; } const blocked = a.blockers || []; out.textContent = (blocked.length ? "不能迁移：" + blocked.join("；") : "可以迁移") + (a.reasons && a.reasons.length ? " · " + a.reasons.join("；") : "") + (a.needs_restart ? " · 需要重启" : ""); run.disabled = blocked.length > 0; run.dataset.target = targetRoot; }
          catch (e) { out.textContent = String(e); } finally { b.disabled = false; }
        }; });
        $$("[data-mig-run]", body).forEach((b) => { b.onclick = async () => {
          const name = b.dataset.migRun; const target = b.dataset.target; if (!target || !confirm(`把 ${name} 迁移到 ${target}？\n程序会先停止相关进程，修改引用并试启动；失败时按记录回滚。`)) return;
          b.disabled = true; const out = $("[data-mig-result]", b.closest("[data-mig-row]")); out.textContent = "正在迁移，请保持程序运行…";
          try { const r = await invoke("run_migration", { program: name, target, probe: true }); out.textContent = r.ok ? "迁移完成，记录已写入历史" : (r.error || (r.result && r.result.error) || "迁移失败"); toast(r.ok ? "迁移完成" : "迁移未完成", !r.ok); }
          catch (e) { out.textContent = String(e); } finally { b.disabled = false; }
        }; });
      } catch (e) { body.innerHTML = emptyHtml("候选程序读取失败", String(e)); }
    };
    $("#mig-scan").onclick = load; await load();
  }

  /* ── 启动 ─────────────────────────────────────── */
  (async function boot() {
    // 标题栏和窗口按钮先接上，不等程序清单（清单要花一两秒）
    wireChrome();
    markAdmin();
    try {
      try {
        const ls = await invoke("get_settings");
        if (ls && ls.ok && ls.settings) {
          if (ls.settings.theme && window.SDTheme) window.SDTheme.apply(ls.settings.theme);
          if (ls.settings.language === "en-US") window.__sdLang = "en-US";
        }
      } catch (_) {}
      try {
        const ai = await invoke("app_info");
        if (ai && ai.ok && ai.version) {
          const version = String(ai.version);
          $$(".rail-version").forEach((el) => { el.textContent = "v" + version; });
          const aboutVer = $("#about .version-chip"); if (aboutVer) aboutVer.textContent = "v" + version;
          $$(".footer-bar .mono").forEach((el) => { if (el.textContent.startsWith("StackDeck v")) el.textContent = el.textContent.replace(/StackDeck v\S+/, "StackDeck v" + version); });
        }
      } catch (_) {}
      // 每页只取自己需要的真实数据；首次完整渲染后才揭开加载壳，样例永远不是可见回退。
      const routes = {
        all: renderAllPage, updates: renderUpdates, uninstall: renderUninstall, install: renderInstall,
        installers: renderInstallers, capture: renderCapture, migrate: renderMigrate, drivers: renderDrivers,
        sources: pageSources, discover: pageDiscover, history: pageHistory, activity: pageActivity, settings: pageSettings,
      };
      if (!routes[page]) throw new Error("没有找到这一页的渲染器。");
      const navCounts = refreshNavCounts();
      await routes[page]();
      await navCounts;
      ready();
      refreshDriverCount();
      if (window.__sdLang === "en-US") { applyLanguage(); startLanguageObserver(); }
    } catch (e) {
      console.warn("StackDeck runtime:", e);
      logDiag("error", "route", (e && (e.stack || e.message)) || e);
      bootError(e);
    }
  })();
})();
