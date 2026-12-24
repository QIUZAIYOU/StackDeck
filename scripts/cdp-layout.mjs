// 量几个代表性屏幕的真实几何尺寸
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
const names = (process.argv[2] || "all,updates,uninstall").split(",");
for (const name of names) {
  await send("Page.navigate", { url: `http://tauri.localhost/${name}.html` });
  await new Promise((r) => setTimeout(r, 800));
  const m = await evalJs(`(() => {
    const q = (s) => document.querySelector(s);
    const box = (s) => { const e = q(s); if (!e) return null; const r = e.getBoundingClientRect(); return Math.round(r.width) + "x" + Math.round(r.height); };
    const de = document.documentElement;
    return [innerWidth + "x" + innerHeight, "rail=" + box(".rail"), "top=" + box(".topbar, .topbar-quiet"),
      "list=" + box(".soft-list"), "detail=" + box(".detail"),
      "rows=" + document.querySelectorAll(".soft").length,
      "scrollW=" + de.scrollWidth, de.scrollWidth > innerWidth ? "横向溢出" : "ok"].join(" ");
  })()`);
  console.log(name.padEnd(12), m);
}
ws.close();
