// 拦截从 GUI 进程直接构造、未设置 CREATE_NO_WINDOW 的 Command::new。
// 允许：同样走 quiet_command；同语句显式 creation_flags(CREATE_NO_WINDOW / 0x0800_0000)；
// 本行或上一行标 // no-flash-ok: 原因（只用于 util::quiet_command 自身、GUI 子系统程序、有意显示窗口的分支）。
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const skip = new Set(['target', 'node_modules', '.git', 'dist', '.qa']);
const hits = [];

function walk(dir) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    if (skip.has(e.name)) continue;
    const p = path.join(dir, e.name);
    if (e.isDirectory()) walk(p);
    else if (e.name.endsWith('.rs')) scan(p);
  }
}

function scan(file) {
  const lines = fs.readFileSync(file, 'utf8').split(/\r?\n/);
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (/^\s*\/\//.test(line)) continue;
    if (!/(?:^|[^\w])Command\s*::\s*new\s*\(/.test(line)) continue;
    // 累积到语句结束，覆盖跨行链式调用
    let stmt = line;
    let j = i;
    while (!stmt.includes(';') && j + 1 < lines.length && j - i < 12) stmt += '\n' + lines[++j];
    const prev = lines[i - 1] ?? '';
    if (stmt.includes('quiet_command')) continue;
    if (/\.creation_flags\s*\([^)]*(?:CREATE_NO_WINDOW|0x0800_?0000)/i.test(stmt)) continue;
    if (line.includes('no-flash-ok') || prev.includes('no-flash-ok')) continue;
    hits.push(`${path.relative(root, file)}:${i + 1}: ${line.trim()}`);
  }
}

walk(root);
if (hits.length) {
  console.error('裸 Command::new 会从 GUI 进程弹出控制台窗口，改用 util::quiet_command 或设置 CREATE_NO_WINDOW：');
  for (const h of hits) console.error('  ' + h);
  process.exit(1);
}
console.log('check-no-flash: ok');
