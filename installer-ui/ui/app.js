(function () {
  "use strict";
  let T;
  const $ = (s) => document.querySelector(s);
  let state = null;
  let timer = null;
  const views = ["welcome", "progress", "finish", "error"];
  function show(name) { views.forEach((v) => { $("#view-" + v).hidden = v !== name; }); }
  function close() { T.invoke("close_setup"); }
  $("#cancel").onclick = close; $("#finish-close").onclick = close; $("#error-close").onclick = close;
  $("#retry").onclick = () => { T.invoke("reset_gate").finally(() => { show("welcome"); bindWelcome(); }); };
  function bindWelcome() {
    const mode = state.mode;
    $("#welcome-title").textContent = mode === "repair" ? "修复 StackDeck 的安装。" : mode === "update" ? "把 StackDeck 升到新版本。" : "先把 StackDeck 装到这台电脑上。";
    $("#welcome-lede").textContent = mode === "install" ? "装好之后它会扫描已安装的程序、找可用的更新源，并在你装东西时拍快照。" : mode === "repair" ? "会重新写入当前版本的程序与界面资源，原有数据目录和记录不会删除。" : "安装会替换程序文件并保留数据目录里的记录。完成后可以在设置里检查后续更新。";
    $("#go-label").textContent = mode === "install" ? "安装" : mode === "repair" ? "修复安装" : "升级到 " + state.version;
    $("#mode-note").textContent = mode === "downgrade" ? "已安装的 v" + state.installedVersion + " 比这个安装程序更新，不能用它降级。" : state.installedVersion ? "已安装 v" + state.installedVersion + "，将" + (mode === "repair" ? "重新安装 v" : "升级到 v") + state.version + "。" + (state.running ? " StackDeck 正在运行，继续后会先关闭它。" : "") : "这是第一次安装 v" + state.version + "。安装前会核对目标目录和版本。";
    $("#go").disabled = mode === "downgrade";
    // 自更新由 StackDeck 更新器用 /UPDATE 调起，不需要再点一次确认，直接进入安装进度页。
    if (state.updateFlow && mode !== "downgrade") { start(); }
  }
  async function probe() {
    state = await T.invoke("probe");
    $("#rail-version").textContent = state.version;
    $("#done-version").textContent = state.version;
    $("#path").value = state.target || "";
    bindWelcome();
  }
  async function start() {
    const target = $("#path").value.trim();
    $("#go").disabled = true;
    try {
      await T.invoke("start_install", { target });
      show("progress"); poll();
    } catch (e) { $("#go").disabled = false; $("#error-message").textContent = String(e); show("error"); }
  }
  $("#browse").onclick = async () => {
    try {
      const picked = await T.invoke("pick_folder", { current: $("#path").value.trim() });
      if (picked) $("#path").value = picked;
    } catch (e) { $("#error-message").textContent = String(e); show("error"); }
  };
  function paintSteps(stage, percent) {
    const order = ["prepare", "replace", "register", "verify"];
    const current = stage === "done" ? order.length : Math.max(0, order.indexOf(stage));
    order.forEach((key, i) => {
      const li = document.querySelector('[data-step="' + key + '"]');
      if (!li) return;
      li.classList.toggle("is-done", stage === "done" || i < current);
      li.classList.toggle("is-current", stage !== "done" && i === current);
      li.classList.toggle("is-pending", stage !== "done" && i > current);
      li.querySelector(".step-state").textContent = stage === "done" || i < current ? "完成" : i === current ? "进行中" : "";
    });
  }
  function paintProgress(p) {
    const percent = Math.max(0, Math.min(100, Number(p.percent) || 0));
    $("#progress-title").textContent = p.title || "正在安装 StackDeck";
    $("#progress-caption").textContent = p.caption || "";
    $("#fill").style.width = percent + "%";
    $("#bar").setAttribute("aria-valuenow", String(percent));
    $("#percent").textContent = percent + "%";
    $("#stage-copy").textContent = p.stage === "prepare" ? "准备安装" : p.stage === "replace" ? "写入程序" : p.stage === "register" ? "登记信息" : p.stage === "verify" ? "核对结果" : p.stage === "done" ? "安装完成" : "安装失败";
    paintSteps(p.stage, percent);
  }
  async function tick() {
    let p;
    try { p = await T.invoke("poll_progress"); } catch (_) { p = null; }
    if (p && p.state === "failed") { clearInterval(timer); timer = null; $("#error-message").textContent = p.message || "安装没有完成，请重试。"; show("error"); return; }
    if (p && p.state === "complete") {
      clearInterval(timer); timer = null; paintProgress(p);
      $("#done-path").textContent = $("#path").value.trim();
      // 更新完成直接启动新版 StackDeck 并关闭安装器，不保留“安装完成”界面；首次安装/修复仍显示完成页。
      if (state && (state.mode === "update" || state.updateFlow)) {
        try { await T.invoke("launch_app", { target: $("#path").value.trim() }); }
        catch (e) { $("#error-message").textContent = String(e); show("error"); return; }
        close(); return;
      }
      show("finish"); return;
    }
    if (p) paintProgress(p);
  }
  function poll() { if (timer) clearInterval(timer); timer = setInterval(tick, 140); tick(); }
  $("#go").onclick = start;
  $("#launch").onclick = async () => { try { await T.invoke("launch_app", { target: $("#path").value.trim() }); close(); } catch (e) { $("#error-message").textContent = String(e); show("error"); } };
  $("#path").addEventListener("keydown", (e) => { if (e.key === "Enter" && !$("#go").disabled) start(); });
  function init() {
    if (!window.__TAURI__ || !window.__TAURI__.core) { setTimeout(init, 40); return; }
    T = window.__TAURI__.core;
    probe().catch((e) => { $("#mode-note").textContent = String(e); $("#go").disabled = true; });
  }
  init();
})();
