// 更稳的测量：按颜色分区找边界，不假设原点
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

// 左栏判定：接近 #0D1A16
const isRail = (x, y) => { const [r, g, b] = at(x, y); return r < 45 && g < 60 && b < 55; };

// 找左栏的矩形范围
let minX = 1e9, maxX = -1, minY = 1e9, maxY = -1;
for (let y = 0; y < h; y++) {
  for (let x = 0; x < Math.min(w, 700); x++) {
    if (isRail(x, y)) {
      if (x < minX) minX = x;
      if (x > maxX) maxX = x;
      if (y < minY) minY = y;
      if (y > maxY) maxY = y;
    }
  }
}
console.log(`左栏范围 x=${minX}..${maxX} y=${minY}..${maxY}`);
console.log(`左栏宽 ${maxX - minX + 1}px  高 ${maxY - minY + 1}px  （设计稿 232 宽）`);

// 逐行看左栏宽度，确认是整栏不是零散像素
for (const y of [minY, minY + 50, minY + 200, (minY + maxY) >> 1]) {
  let l = -1, r = -1;
  for (let x = 0; x < 700; x++) { if (isRail(x, y)) { if (l < 0) l = x; r = x; } }
  console.log(`  行 y=${y}: 深绿 x=${l}..${r} 宽=${r >= 0 ? r - l + 1 : 0}`);
}

// 顶栏：内容区顶部那条 #F6F8F7
const ox = minX, oy = minY;
console.log(`内容区原点 ${ox},${oy}`);
for (let y = 0; y < 90; y++) {
  const [r, g, b] = at(ox + 700, oy + y);
  if (r > 235 && g > 240) { console.log(`顶栏高 ${y}px（设计稿 48）`); break; }
}
console.log(`窗口尺寸 ${w}x${h}，内容区 ${w - ox}x${h - oy}`);
