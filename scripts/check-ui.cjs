// 轻量 UI 门禁：语法检查 + 抓 $(...) 直接链 .forEach 的单元素误用（$$ 才是数组）。
const fs = require('fs');
const { execFileSync } = require('child_process');
for (const f of ['ui/runtime.js', 'ui/theme.js']) { if (fs.existsSync(f)) execFileSync(process.execPath, ['--check', f], { stdio: 'inherit' }); }
const runtime = fs.readFileSync('ui/runtime.js', 'utf8');
const lines = runtime.split(/\r?\n/);
let bad = 0;
lines.forEach((line, i) => { line.replace(/\$\$\s*\(/g, '  ').replace(/\$\$\s*\(/g, '  '); for (const m of line.matchAll(/(^|[^$])\$\([^)]*\)\s*\.forEach/g)) { bad++; console.log('单元素 forEach 误用 runtime.js:' + (i + 1) + ': ' + m[0].slice(0, 90)); } });
if (bad) { console.error('check-ui 失败：' + bad + ' 处'); process.exit(1); }
console.log('check-ui 通过：语法正常，没有 $(...).forEach 误用');