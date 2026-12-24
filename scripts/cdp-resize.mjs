// 在 WebView 里模拟多种窗口尺寸，检查有没有横向溢出、元素被挤没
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

const sizes = [[1600, 900], [1440, 900], [1280, 800], [1120, 760], [1080, 700], [1024, 690]];
const pages = (process.argv[2] || "all,uninstall,migrate,settings").split(",");

for (const [w, h] of sizes) {
  await send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 1, mobile: false });
  for (const name of pages) {
    await send("Page.navigate", { url: `http://tauri.localhost/${name}.html` });
    await new Promise((r) => setTimeout(r, 500));
    const probe = '(() => {'
      + 'const de = document.documentElement;'
      + 'const rail = document.querySelector(".rail");'
      + 'const h1 = document.querySelector(".page-heading h1");'
      + 'const ov = de.scrollWidth - innerWidth;'
      + 'return [de.scrollWidth > innerWidth ? ("溢出" + ov + "px") : "ok",'
      + '"rail=" + (rail ? Math.round(rail.getBoundingClientRect().width) : "-"),'
      + '"h1=" + (h1 ? Math.round(h1.getBoundingClientRect().width) : "-")]'
      + '.join(" "); })()';
    const m = await evalJs(probe);
    console.log(`${w}x${h}`.padEnd(10), name.padEnd(11), m);
  }
}
await send("Emulation.clearDeviceMetricsOverride");
ws.close();
