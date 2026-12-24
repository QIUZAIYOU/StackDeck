// 从窗口截图里量出关键布局尺寸，和设计稿的数值对上
import fs from "node:fs";
import zlib from "node:zlib";

const file = process.argv[2] || "D:/Github/SoftwareManager/window.png";
const buf = fs.readFileSync(file);
let pos = 8, w = 0, h = 0, ct = 0;
const idat = [];
while (pos < buf.length) {
  const len = buf.readUInt32BE(pos);
  const ty = buf.toString("ascii", pos + 4, pos + 8);
  const d = buf.subarray(pos + 8, pos + 8 + len);
  if (ty === "IHDR") { w = d.readUInt32BE(0); h = d.readUInt32BE(4); ct = d[9]; }
  else if (ty === "IDAT") idat.push(d);
  pos += 12 + len;
}
const raw = zlib.inflateSync(Buffer.concat(idat));
const ch = ct === 6 ? 4 : ct === 2 ? 3 : 1;
const stride = w * ch;
const out = Buffer.alloc(h * stride);
let p = 0;
for (let y = 0; y < h; y++) {
  const f = raw[p++];
  const row = raw.subarray(p, p + stride); p += stride;
  const prev = y > 0 ? out.subarray((y - 1) * stride, y * stride) : Buffer.alloc(stride);
  const cur = out.subarray(y * stride, (y + 1) * stride);
  for (let x = 0; x < stride; x++) {
    const a = x >= ch ? cur[x - ch] : 0, b = prev[x], c = x >= ch ? prev[x - ch] : 0;
    let v = row[x];
    if (f === 1) v = (v + a) & 255;
    else if (f === 2) v = (v + b) & 255;
    else if (f === 3) v = (v + ((a + b) >> 1)) & 255;
    else if (f === 4) {
      const pp = a + b - c;
      const pa = Math.abs(pp - a), pb = Math.abs(pp - b), pc = Math.abs(pp - c);
      v = (v + (pa <= pb && pa <= pc ? a : pb <= pc ? b : c)) & 255;
    }
    cur[x] = v;
  }
}
const at = (x, y) => { const i = y * stride + x * ch; return [out[i], out[i + 1], out[i + 2]]; };
const hex = (c) => "#" + c.map((v) => v.toString(16).padStart(2, "0")).join("");

// 找内容区左上角：左栏的深绿 #0D1A16
let ox = -1, oy = -1;
outer:
for (let y = 0; y < 60; y++) {
  for (let x = 0; x < 60; x++) {
    const [r, g, b] = at(x, y);
    if (r < 40 && g < 55 && b < 50) { ox = x; oy = y; break outer; }
  }
}
console.log(`截图 ${w}x${h}，内容区起点 ${ox},${oy}`);

// 左栏宽度：在 y=oy+400 处找从深色到浅色的跳变
let railW = 0;
for (let x = 200; x < 320; x++) {
  const [r, g, b] = at(ox + x, oy + 400);
  if (r > 100) { railW = x; break; }
}
console.log(`左栏宽 ${railW}px（设计稿 232）`);

// 顶栏高：在 x=ox+700 处找深色顶栏结束的位置
for (let y = 30; y < 90; y++) {
  const [r, g, b] = at(ox + 700, oy + y);
  if (r > 235 && g > 240) { console.log(`顶栏高 ${y}px（设计稿 48）`); break; }
}

// 详情栏宽度：找右侧白底开始的位置
for (let x = 600; x < 900; x++) {
  const [r, g, b] = at(ox + x, oy + 500);
  if (r > 250 && g > 250 && b > 250) {
    console.log(`内容区 ${x}px 之后是白底详情栏（1280-408=872 时开始）`);
    break;
  }
}

// 抽几个设计稿里确定颜色的点
const pts = [
  ["左栏底色", 100, 400],
  ["顶栏底色", 700, 20],
  ["页面纸面", 700, 110],
  ["详情栏白底", 1050, 500],
];
for (const [name, x, y] of pts) {
  console.log(`${name.padEnd(12)} ${hex(at(ox + x, oy + y))}`);
}
