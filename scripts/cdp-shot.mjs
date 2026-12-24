// 通过 CDP 截 WebView 真实画面，并收集控制台报错
import fs from "node:fs";
const list = await (await fetch("http://127.0.0.1:9222/json/list")).json();
const page = list.find((t) => t.type === "page");
if (!page) { console.log("没有页面"); process.exit(1); }
const ws = new WebSocket(page.webSocketDebuggerUrl);
let id = 0;
const pending = new Map();
const errors = [];
const send = (method, params = {}) => new Promise((res) => {
  const i = ++id;
  pending.set(i, res);
  ws.send(JSON.stringify({ id: i, method, params }));
});
ws.addEventListener("message", (e) => {
  const m = JSON.parse(e.data);
  if (m.id && pending.has(m.id)) { pending.get(m.id)(m.result || m.error); pending.delete(m.id); }
  if (m.method === "Runtime.exceptionThrown") {
    errors.push("异常: " + (m.params.exceptionDetails.exception?.description || m.params.exceptionDetails.text));
  }
  if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") {
    errors.push("console.error: " + m.params.args.map((a) => a.value || a.description).join(" "));
  }
});
await new Promise((r) => ws.addEventListener("open", r));
await send("Runtime.enable");
await send("Page.enable");
const shot = await send("Page.captureScreenshot", { format: "png" });
if (shot?.data) {
  fs.writeFileSync("D:/Github/SoftwareManager/webview.png", Buffer.from(shot.data, "base64"));
  console.log("截图已保存 webview.png");
} else {
  console.log("截图失败", JSON.stringify(shot).slice(0, 200));
}
const evalJs = async (expr) => {
  const r = await send("Runtime.evaluate", { expression: expr, returnByValue: true, awaitPromise: true });
  return r?.result?.value;
};
console.log("可见文字片段:", String(await evalJs("document.body.innerText.slice(0,300)")).replace(/\n+/g, " | "));
console.log("报错:", errors.length ? errors.join(" ;; ") : "无");
ws.close();
