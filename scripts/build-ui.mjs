// 把设计稿展开成可直接加载的静态 UI：
//  - 展开 <c-rail active="…"/> <c-topbar section="…" meta="…" tone="…"/>
//  - 复制 tokens.css / app.css / installer.css / icons.svg
//  - 注入 runtime.js（数据绑定层）
import fs from "node:fs";
import path from "node:path";

const ROOT = "D:/Github/SoftwareManager";
const SRC = path.join(ROOT, "design/stackdeck");
const OUT = path.join(ROOT, "ui");

const comps = {};
for (const f of fs.readdirSync(path.join(SRC, "components"))) {
  comps[f.replace(/\.html$/, "")] = fs.readFileSync(path.join(SRC, "components", f), "utf8");
}

const ATTR = /<c-([a-z-]+)((?:\s+[a-z-]+="[^"]*")*)\s*\/>/g;

function attrs(s) {
  const o = {};
  for (const m of s.matchAll(/([a-z-]+)="([^"]*)"/g)) o[m[1]] = m[2];
  return o;
}

function expand(html) {
  return html.replace(ATTR, (_, name, raw) => {
    const def = comps[name];
    if (!def) throw new Error("未定义的组件: " + name);
    const a = attrs(raw);
    return def
      .replace(/\{\{\s*([a-z-]+)\s*\|\s*([^}]*)\}\}/g, (_, k, d) => (a[k] !== undefined ? a[k] : d.trim()))
      .replace(/\{\{\s*([a-z-]+)\s*\}\}/g, (_, k) => (a[k] !== undefined ? a[k] : ""));
  });
}

fs.mkdirSync(OUT, { recursive: true });
fs.mkdirSync(path.join(OUT, "components"), { recursive: true });

let n = 0;
for (const f of fs.readdirSync(SRC)) {
  if (!f.endsWith(".html")) continue;
  const html = expand(fs.readFileSync(path.join(SRC, f), "utf8"));
  let withJs = html;
  if (!f.startsWith("installer-")) {
    // 在样式和任何正文绘制之前先进入加载态，设计稿样例不得出现在正式窗口的第一帧。
    const bootStyle = '<style id="sd-boot-style">html[data-booting] .app{visibility:hidden}html[data-booting] #sd-boot{display:flex}#sd-boot{display:none;position:fixed;inset:0;z-index:9999;align-items:center;justify-content:center;background:var(--rail);color:var(--rail-text);font:14px "Microsoft YaHei UI",system-ui,sans-serif;letter-spacing:.02em}#sd-boot .box{display:flex;align-items:center;gap:12px;max-width:440px;padding:18px 22px;border:1px solid var(--rail-line);border-radius:14px;background:var(--rail-2)}#sd-boot i{width:18px;height:18px;border:2px solid rgba(53,224,164,.25);border-top-color:#35E0A4;border-radius:50%;animation:sdspin .8s linear infinite}#sd-boot strong{display:block;font-size:14px}#sd-boot small{display:block;margin-top:3px;color:var(--rail-muted);font-size:12px}@keyframes sdspin{to{transform:rotate(360deg)}}@media(prefers-reduced-motion:reduce){#sd-boot i{animation:none}}</style><script>document.documentElement.setAttribute("data-booting","1");</script>';
    const bootMarkup = '<div id="sd-boot" role="status" aria-live="polite"><div class="box"><i aria-hidden="true"></i><div><strong>StackDeck 正在读取本机数据</strong><small>真实结果准备好后才会显示这一页。</small></div></div></div>';
    withJs = withJs.replace("</head>", "  " + bootStyle + "\n</head>").replace("<body>", "<body>\n" + bootMarkup);
  }
  // 注入运行时代码（Tauri 可用时才启用）
  withJs = withJs.replace("</body>", '  <script src="i18n-en.js"></script>\n  <script src="runtime.js"></script>\n</body>');
  fs.writeFileSync(path.join(OUT, f), withJs);
  n++;
}

for (const f of ["tokens.css", "app.css", "installer.css", "theme.js", "icons.svg"]) {
  fs.copyFileSync(path.join(SRC, f), path.join(OUT, f));
}

// Tauri 的 frontendDist 只认 index.html 作入口，缺了它窗口就是白屏。
// 入口直接用「全部软件」这一屏，和设计稿一致，不额外加中转页。
fs.copyFileSync(path.join(OUT, "all.html"), path.join(OUT, "index.html"));

console.log(`展开 ${n} 屏 → ${OUT}（index.html 指向全部软件）`);
