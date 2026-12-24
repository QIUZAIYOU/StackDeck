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

  /* 设计稿里的样例只属于设计台。正式窗口在后端返回前不展示任何样例数字、程序名或活动。 */
  function loadingText(text) { return `<p class="small muted" style="padding:16px;margin:0">${esc(text)}</p>`; }
  function emptyHtml(title, desc) { return `<div class="state-card" style="margin:14px;border:0;box-shadow:none"><h3>${esc(title)}</h3><p>${esc(desc)}</p></div>`; }
  function clearDemo() {
    $$(".nav-count").forEach((e) => { e.textContent = ""; });
    const meta = $(".topmeta"); if (meta) meta.textContent = "正在读取本机数据…";
    if (page === "sources") {
      const grid = $(".gh-grid"); if (grid) grid.innerHTML = loadingText("正在读取更新源…");
      $$(".stats .stat-value").forEach((e) => { e.textContent = "—"; });
      $$(".stats .stat-foot").forEach((e) => { e.textContent = ""; });
      $$(".chips").forEach((e) => { e.innerHTML = ""; });
      const add = $$(".heading-actions .btn-primary")[0]; if (add) add.style.display = "none";
    }
    if (page === "discover") {
      const panel = $(".panel-body"); if (panel) panel.innerHTML = loadingText("正在查看已安装程序并匹配仓库…");
      $$(".chips").forEach((e) => { e.innerHTML = ""; });
      const foot = $(".panel-foot"); if (foot) foot.innerHTML = "";
    }
    if (page === "activity") {
      const tl = $(".timeline"); if (tl) tl.innerHTML = loadingText("正在读取活动记录…");
      const side = $(".split-2 > .stack-sm"); if (side) side.remove();
      $$(".heading-actions, .toolbar").forEach((e) => { e.remove(); });
    }
    if (page === "history") {
      const list = $(".split-2 > .panel .panel-body"); if (list) list.innerHTML = loadingText("正在读取历史记录…");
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
  async function pageSources() {
    const grid = $(".gh-grid");
    let srcs = [];
    let filter = "all";
    let query = "";
    const paint = () => {
      const visible = srcs.filter((s) => {
        const typeOk = filter === "all" || (filter === "attention" ? s.status !== "ok" : filter === "stable" ? (s.status === "ok" && !s.prerelease) : filter === "pre" ? (s.prerelease || s.status === "prerelease_only") : filter === "paused" ? s.status === "paused" : true);
        const hay = (s.repo + " " + s.program + " " + (s.reason || "")).toLowerCase();
        return typeOk && (!query || hay.includes(query));
      });
      if (grid) grid.innerHTML = visible.map((s) => {
        const info = SOURCE_STATUS[s.status] || [s.status || "未知", "is-red"];
        const dot = info[1] ? `<span class="live-dot ${info[1]}"></span>` : "";
        const versions = s.latest_version ? `${esc(s.local_version || "?")} → ${esc(s.latest_version)}` : `本地 ${esc(s.local_version || "?")}`;
        return `<article class="gh-card">
          <div class="gh-top">
            <span class="gh-logo" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-github"></use></svg></span>
            <div style="flex:1;min-width:0"><div class="gh-repo" title="${esc(s.repo)}">${esc(s.repo)}</div><div class="gh-sub">本地 ${esc(s.program)} ${esc(s.local_version || "")}</div></div>
            <span class="status-chip">${dot}${esc(info[0])}</span>
          </div>
          <div class="gh-body"><span class="mono">${versions}</span><span class="gh-flag">${s.checked_at ? esc(timeText(s.checked_at)) : "尚未核对"}</span></div>
          ${s.reason ? `<div class="small muted" title="${esc(s.reason)}" style="overflow-wrap:anywhere">${esc(s.reason)}</div>` : ""}
        </article>`;
      }).join("") || emptyHtml(srcs.length ? "没有符合条件的更新源" : "还没有更新源", srcs.length ? "换个筛选条件或清空搜索。" : "去「自动发现」看看本机程序能匹配到哪些仓库。");
      const footNote = $(".toolbar .small, .page-heading .small"); if (footNote) footNote.textContent = "";
    };
    let r;
    try { r = await invoke("list_github_sources"); } catch (e) { r = { ok: false, error: String(e) }; }
    if (!r || !r.ok) {
      if (grid) grid.innerHTML = emptyHtml("更新源没有读出来", (r && r.error) || "请稍后重试。");
      return;
    }
    srcs = r.items || [];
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
      panel.innerHTML = loadingText("正在查看已安装程序并匹配仓库…");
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
    try { const r = await invoke("list_history"); if (r && r.ok) hist = r.items || []; } catch (_) { hist = []; }
    if (list) {
      list.innerHTML = hist.map((h) => `<div class="soft">
        <span class="soft-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-${h.action === "uninstall" ? "trash" : h.action === "migrate" ? "fork" : "download"}"></use></svg></span>
        <div class="soft-main">
          <div class="soft-title"><span class="soft-name">${esc(h.title)}</span><span class="tag tag-${h.result === "ok" ? "ok" : "warn"}">${h.result === "ok" ? "已完成" : "有提示"}</span></div>
          <div class="soft-sub"><span>${esc(h.program)}</span><span class="dot"></span><span>${timeText(h.created)}</span></div>
        </div></div>`).join("") || emptyHtml("还没有历史记录", "卸载、迁移和回滚真正执行之后，记录会出现在这里。");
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
    // 这些卡片的设计稿控件还没有后端。保留说明，去除假令牌、假代理和会误导当前状态的开关值。
    $$(".settings-card").forEach((card) => {
      $$(".setting-row", card).forEach((row) => {
        const keep = row.querySelector("#data-dir-input, #data-dir-save, #data-dir-reset, select[aria-label='关闭窗口时']");
        const ctl = $(".setting-ctl", row);
        if (!keep && ctl && $(".switch, select, input, button", ctl)) ctl.innerHTML = '<span class="tag tag-muted">尚未接入</span>';
      });
    });
    const nav = $(".side-nav");
    if (nav && !$("#update")) nav.insertAdjacentHTML("beforeend", '<a class="side-link" href="#update"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-refresh"></use></svg><span>更新</span></a><a class="side-link" href="#about"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-info"></use></svg><span>关于</span></a>');
    const col = $(".settings-col");
    if (col && !$("#update")) col.insertAdjacentHTML("beforeend", `<section class="settings-card" id="update"><h3>更新</h3><div id="update-region"></div></section>
      <section class="settings-card" id="about"><h3>关于</h3>
        <div class="setting-row"><div class="setting-txt"><div class="setting-name">StackDeck · 栈台</div><div class="setting-desc">本机软件清单、无损迁移与可回滚的软件管家。</div></div><div class="setting-ctl"><span class="version-chip">v${esc(info.version)}</span></div></div>
        <div class="setting-row"><div class="setting-txt"><div class="setting-name">项目仓库</div><div class="setting-desc">QIUZAIYOU/StackDeck · 源代码和问题反馈都在 GitHub。</div></div><div class="setting-ctl"><button class="btn btn-sm" type="button" data-project-link="repo">打开仓库</button><button class="btn btn-sm btn-quiet" type="button" data-project-link="issues">问题反馈</button></div></div>
        <div class="setting-row"><div class="setting-txt"><div class="setting-name">发布说明</div><div class="setting-desc">Windows x64 · 正式版 · 每次发布都附带可校验的更新包。</div></div><div class="setting-ctl"><button class="btn btn-sm" type="button" data-project-link="releases">查看发布记录</button></div></div>
      </section>`);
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
    } catch (e) { console.warn("data dir:", e); }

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
    } catch (e) { console.warn("close behavior:", e); }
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

  function ready() { document.documentElement.removeAttribute("data-booting"); }
  function bootError(error) {
    const boot = $("#sd-boot");
    const message = esc((error && error.message) || error || "请稍后重试。");
    if (boot) boot.innerHTML = `<div class="box" style="display:block"><strong>这一页没有读出来</strong><small style="margin:8px 0 12px;white-space:pre-wrap">${message}</small><button type="button" onclick="location.reload()" style="height:32px;padding:0 14px;border-radius:8px;border:0;background:#35E0A4;color:#06231A;font-weight:600;cursor:pointer">重试</button></div>`;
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
    const r = resultError(await invoke("list_github_sources"), "更新源读取失败");
    const progs = resultError(await invoke("list_programs"), "程序清单读取失败").items || [];
    const byName = new Map(progs.map((p) => [String(p.name).toLowerCase(), p]));
    const ready = (r.items || []).filter((s) => hasNewer(s));
    const nav = $(".n-updates .nav-count"); if (nav) nav.textContent = ready.length;
    setTopMeta(`${ready.length} 个待升级`);
    root.innerHTML = pageHeader("更新队列", "可更新", "只列已经核对到更高版本、且本机确实装着的程序。还没核对的源不在这里冒充更新。")
      + `<div class="library" style="margin-top:14px"><section class="panel"><div class="list-toolbar"><span>待升级 <strong>${ready.length}</strong> 个</span><span class="small muted">全部列出</span></div><div class="panel-body soft-list"></div></section><aside class="panel detail"><div class="detail-body">${emptyHtml("先核对更新源", "到「GitHub 更新源」完成核对后，确实有新版本的程序会进入这里。")}</div></aside></div>`;
    const list = $(".soft-list", root);
    list.innerHTML = ready.map((s) => {
      const p = byName.get(String(s.program).toLowerCase()) || { name: s.program, version: s.local_version, publisher: s.repo, traced: true, id: s.id };
      return rowSoft(p, false, s.latest_version);
    }).join("") || emptyHtml("没有待升级的程序", "目前没有已核对到更高版本的已安装程序。");
  }

  async function renderUninstall() {
    const root = $(".page-inner");
    const r = resultError(await invoke("list_programs"), "程序清单读取失败");
    const progs = r.items || [];
    const nav = $(".n-uninstall .nav-count"); if (nav) nav.textContent = progs.length;
    setTopMeta(`共 ${progs.length} 个程序可查看`);
    root.innerHTML = pageHeader("卸载与残留", "卸载与残留", "列出本机实际登记的程序。卸载会调用它自己的卸载程序；没有登记卸载命令的条目不会在这里假装能一键卸载。")
      + `<div class="panel" style="margin-top:14px"><div class="list-toolbar"><span>本机程序 <strong>${progs.length}</strong> 个</span><span class="small muted">全部列出</span></div><div class="panel-body soft-list" style="max-height:none"></div></div>`;
    const list = $(".soft-list", root);
    list.innerHTML = progs.map((p, i) => rowSoft(p, i === 0, null)).join("") || emptyHtml("没有可列出的程序", "注册表和安装登记里暂时没有程序。");
  }

  async function renderInstall() {
    const root = $(".page-inner");
    const r = resultError(await invoke("index_repo"), "安装包仓库读取失败");
    const items = r.items || [];
    for (const sel of [".n-install .nav-count", ".n-installers .nav-count"]) { const e = $(sel); if (e) e.textContent = items.length; }
    setTopMeta(`仓库里有 ${items.length} 个安装包`);
    root.innerHTML = pageHeader("安装中心", "安装中心", "这里只显示扫描到的本地安装包，不会把还没有下载到仓库的程序列成可安装。")
      + `<div class="panel" style="margin-top:14px"><div class="list-toolbar"><span>仓库就绪 <strong>${items.length}</strong> 个</span><span class="small muted">全部列出</span></div><div class="panel-body soft-list" style="max-height:none"></div></div>`;
    const list = $(".soft-list", root);
    list.innerHTML = items.map((it) => `<article class="soft"><span class="soft-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-file"></use></svg></span><div class="soft-main"><div class="soft-title"><span class="soft-name">${esc(it.program)}</span><span class="tag tag-ok">本地仓库</span></div><div class="soft-sub"><span class="mono">${esc(it.file)}</span><span class="dot"></span><span>${human(it.size)}</span></div></div><div class="soft-side"><span class="version-chip">${esc(it.version || "未识别版本")}</span></div></article>`).join("") || emptyHtml("仓库还是空的", "下载或放入安装包后，这里会列出真实文件。");
  }

  async function renderInstallers() {
    const root = $(".page-inner");
    const r = resultError(await invoke("index_repo"), "安装包仓库读取失败");
    const items = r.items || [];
    const nav = $(".n-installers .nav-count"); if (nav) nav.textContent = items.length;
    setTopMeta(`仓库里有 ${items.length} 个安装包`);
    root.innerHTML = pageHeader("本地仓库", "安装包仓库", "安装包实际存放在这里。每一行对应磁盘上的一个文件，版本只从文件名里能确认的部分提取。")
      + `<div class="panel" style="margin-top:14px"><div class="list-toolbar"><span>安装包 <strong>${items.length}</strong> 个</span><span class="small muted">全部列出</span></div><div class="panel-body soft-list" style="max-height:none"></div></div>`;
    const list = $(".soft-list", root);
    list.innerHTML = items.map((it) => `<article class="soft"><span class="soft-icon" aria-hidden="true"><svg class="icon"><use href="icons.svg#ic-file"></use></svg></span><div class="soft-main"><div class="soft-title"><span class="soft-name">${esc(it.program)}</span><span class="tag tag-ok">本地仓库</span></div><div class="soft-sub"><span class="mono">${esc(it.file)}</span><span class="dot"></span><span>${human(it.size)}</span></div></div><div class="soft-side"><span class="version-chip">${esc(it.version || "未识别版本")}</span></div></article>`).join("") || emptyHtml("仓库还是空的", "这个目录里目前没有安装包文件。");
  }

  async function renderCapture() {
    const root = $(".page-inner");
    root.innerHTML = pageHeader("安装前后", "捕获安装", "这里显示一次实际快照预览读到的文件、注册表键和服务数量。") + '<div class="stats"><div class="stat"><div class="stat-label">文件</div><div class="stat-value">…</div><div class="stat-foot">正在读取真实快照</div></div></div>';
    const r = resultError(await invoke("capture_preview"), "快照读取失败");
    setTopMeta(`快照可读 ${r.files} 个文件 · ${r.keys} 个注册表键 · ${r.services} 个服务`);
    root.innerHTML = pageHeader("安装前后", "捕获安装", "下面的数字来自刚刚实际拍到的快照预览，不是示例会话。")
      + `<div class="stats">${statCard("文件", r.files, "本次快照实际读到的文件", true)}${statCard("注册表键", r.keys, "本次快照实际读到的键")}${statCard("服务", r.services, "本次快照实际读到的服务")}</div><div class="callout mt-2"><svg class="icon" aria-hidden="true"><use href="icons.svg#ic-info"></use></svg><div>当前版本只提供快照预览，完整的录制会话与回滚流程尚未接入，因此这里不显示示例会话或未实现的操作。</div></div>`;
  }

  function renderUnavailable(eyebrow, title, lede, reason) {
    const root = $(".page-inner");
    root.innerHTML = pageHeader(eyebrow, title, lede) + `<div class="state-card" style="margin-top:20px"><div class="state-glyph"><svg class="icon"><use href="icons.svg#ic-info"></use></svg></div><h3>这一页还没有接入真实数据</h3><p>${esc(reason)}</p></div>`;
  }
  async function renderDrivers() {
    setTopMeta("驱动与固件尚未接入");
    renderUnavailable("驱动与固件", "驱动与固件", "这里不会显示设计稿里的示例硬件。", "当前后端还没有读取驱动和固件信息的接口。接入真实读取后才会显示本机设备。");
  }
  async function renderMigrate() {
    setTopMeta("无损迁移尚未接入完整流程");
    renderUnavailable("无损迁移", "无损迁移", "这里不会显示示例迁移对象或模拟结果。", "当前版本只有迁移评估命令，还没有完整的候选列表、执行记录与回滚界面，因此暂不提供操作入口。");
  }

  /* ── 启动 ─────────────────────────────────────── */
  (async function boot() {
    // 标题栏和窗口按钮先接上，不等程序清单（清单要花一两秒）
    wireChrome();
    markAdmin();
    try {
      // 每页只取自己需要的真实数据；首次完整渲染后才揭开加载壳，样例永远不是可见回退。
      const routes = {
        all: renderAllPage, updates: renderUpdates, uninstall: renderUninstall, install: renderInstall,
        installers: renderInstallers, capture: renderCapture, migrate: renderMigrate, drivers: renderDrivers,
        sources: pageSources, discover: pageDiscover, history: pageHistory, activity: pageActivity, settings: pageSettings,
      };
      if (!routes[page]) throw new Error("没有找到这一页的渲染器。");
      await routes[page]();
      ready();
    } catch (e) {
      console.warn("StackDeck runtime:", e);
      bootError(e);
    }
  })();
})();
