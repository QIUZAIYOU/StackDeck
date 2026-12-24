// 检查自绘标题栏、管理员标识、数据目录信息
const list = await (await fetch("http://127.0.0.1:9222/json/list")).json();
const page = list.find((t) => t.type === "page");
if (!page) { console.log("no page"); process.exit(1); }
const ws = new WebSocket(page.webSocketDebuggerUrl);
let id = 0;
const pending = new Map();
const send = (m, p = {}) => new Promise((res) => {
  const i = ++id; pending.set(i, res);
  ws.send(JSON.stringify({ id: i, method: m, params: p }));
});
ws.addEventListener("message", (e) => {
  const m = JSON.parse(e.data);
  if (m.id && pending.has(m.id)) { pending.get(m.id)(m.result || m.error); pending.delete(m.id); }
});
await new Promise((r) => ws.addEventListener("open", r));
await send("Runtime.enable");
const evalJs = async (expr) => {
  const r = await send("Runtime.evaluate", { expression: expr, returnByValue: true, awaitPromise: true });
  return r?.result?.value;
};
console.log("winctl 按钮数:", await evalJs("document.querySelectorAll('.winctl .winbtn').length"));
console.log("winbtn 文本:", await evalJs("[...document.querySelectorAll('.winctl .winbtn')].map(b=>b.getAttribute('aria-label')).join(',')"));
console.log("admin-chip 存在:", await evalJs("!!document.querySelector('.admin-chip')"));
console.log("html.is-admin:", await evalJs("document.documentElement.classList.contains('is-admin')"));
console.log("is_admin 命令:", await evalJs("window.__TAURI__.core.invoke('is_admin')"));
console.log("data_dir_info:", await evalJs("window.__TAURI__.core.invoke('data_dir_info').then(x=>JSON.stringify(x))"));
console.log("close_behavior:", await evalJs("window.__TAURI__.core.invoke('close_behavior').then(x=>JSON.stringify(x))"));
ws.close();
