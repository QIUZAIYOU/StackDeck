// 通过 CDP 检查 WebView 里真实渲染出的东西
const list = await (await fetch("http://127.0.0.1:9222/json/list")).json();
const page = list.find((t) => t.type === "page");
if (!page) { console.log("没有页面"); process.exit(1); }
const ws = new WebSocket(page.webSocketDebuggerUrl);
let id = 0;
const pending = new Map();
const send = (method, params = {}) => new Promise((res) => {
  const i = ++id;
  pending.set(i, res);
  ws.send(JSON.stringify({ id: i, method, params }));
});
ws.addEventListener("message", (e) => {
  const m = JSON.parse(e.data);
  if (m.id && pending.has(m.id)) { pending.get(m.id)(m.result || m.error); pending.delete(m.id); }
  if (m.method === "Runtime.exceptionThrown") {
    console.log("!! JS 异常:", JSON.stringify(m.params.exceptionDetails.exception?.description || m.params.exceptionDetails.text));
  }
  if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") {
    console.log("!! console.error:", m.params.args.map((a) => a.value || a.description).join(" "));
  }
});
await new Promise((r) => ws.addEventListener("open", r));
await send("Runtime.enable");
await send("Log.enable");

const evalJs = async (expr) => {
  const r = await send("Runtime.evaluate", { expression: expr, returnByValue: true, awaitPromise: true });
  return r?.result?.value;
};

console.log("URL:", await evalJs("location.href"));
console.log("标题:", await evalJs("document.title"));
console.log("body 子元素数:", await evalJs("document.body.children.length"));
console.log("runtime 是否跑过:", await evalJs("typeof window.SD"));
console.log("左栏存在:", await evalJs("!!document.querySelector('.rail')"));
console.log("程序行数:", await evalJs("document.querySelectorAll('.soft').length"));
console.log("统计数字:", await evalJs("[...document.querySelectorAll('.stat-value')].map(e=>e.textContent).join(' | ')"));
console.log("顶栏 meta:", await evalJs("(document.querySelector('.topmeta')||{}).textContent"));
console.log("第一行名称:", await evalJs("(document.querySelector('.soft-name')||{}).textContent"));
console.log("详情标题:", await evalJs("(document.querySelector('.detail-name')||{}).textContent"));
const h = await evalJs("document.body.getBoundingClientRect().height");
const w = await evalJs("document.body.getBoundingClientRect().width");
console.log(`body 尺寸 ${w}x${h}`);
ws.close();
