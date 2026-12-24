// 按设计稿的确定位置取样，验证真实窗口的布局
import fs from "node:fs";
import zlib from "node:zlib";

const file = process.argv[2] || "D:/Github/SoftwareManager/window.png";
const buf = fs.readFileSync(file);
let pos = 8, w = 0, h = 0, colorType = 0;
const idat = [];
while (pos < buf.length) {
  const len = buf.readUInt32BE(pos);
  const type = buf.toString("ascii", pos + 4, pos + 8);
  const data = buf.subarray(pos + 8, pos + 8 + len);
  if (type === "IHDR") { w = data.readUInt32BE(0); h = data.readUInt32BE(4); colorType = data[9]; }
  else if (type === "IDAT") idat.push(data);
  pos += 12 + len;
}
const raw = zlib.inflateSync(Buffer.concat(idat));
const ch = colorType === 6 ? 4 : colorType === 2 ? 3 : 1;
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

// 窗口有边框，先找到内容区起点：左侧深绿栏的左上角
let ox = -1, oy = -1;
for (let y = 0; y < 60 && ox < 0; y++) {
  for (let x = 0; x < 60; x++) {
    const [r, g, b] = at(x, y);
    if (r < 40 && g < 55 && b < 50) { ox = x; oy = y; break; }
  }
}
console.log(`内容区起点 ${ox},${oy}  画布 ${w}x${h}`);
if (ox < 0) { console.log("没找到深色左栏"); process.exit(1); }

const probe = (label, dx, dy) => {
  const [r, g, b] = at(ox + dx, oy + dy);
  console.log(`${label.padEnd(22)} (${dx},${dy}) ${hex([r, g, b])}`);
};
// 设计稿里这些位置的颜色是确定的
probe("左栏背景", 100, 400);          // #0D1A16
probe("品牌块", 20, 26);               // 信号绿 #0F9B6E
probe("顶栏底色", 700, 20);            // #F6F8F7
probe("内容纸面", 700, 120);           // #ECEFEF
probe("统计卡白底", 700, 190);         // #FFFFFF
probe("详情栏", 1000, 500);            // #FFFFFF
console.log("画布右侧 232px 之外是内容区，左栏应为 232px 宽");
// 左栏右边界的确认：扫描 y=400 找颜色跳变
for (let x = 200; x < 260; x++) {
  const [r, g, b] = at(ox + x, oy + 400);
  if (r > 100) { console.log(`左栏在 x=${x} 结束（设计稿 232）`); break; }
}
