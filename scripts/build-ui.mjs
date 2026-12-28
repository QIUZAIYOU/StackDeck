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
// 独立提醒窗口自带内联样式和脚本，不注入主界面的 i18n / runtime。
const STANDALONE_PAGES = new Set(["notify.html"]);
for (const f of fs.readdirSync(SRC)) {
  if (!f.endsWith(".html")) continue;
  const html = expand(fs.readFileSync(path.join(SRC, f), "utf8"));
  if (STANDALONE_PAGES.has(f)) {
    fs.writeFileSync(path.join(OUT, f), html);
    n++;
    continue;
  }
  let withJs = html;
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
