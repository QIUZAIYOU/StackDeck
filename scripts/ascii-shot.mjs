// 把截图压成 ASCII 色块图，用来判断窗口里画了什么
import fs from "node:fs";
import zlib from "node:zlib";

const file = process.argv[2] || "D:/Github/SoftwareManager/window.png";
const buf = fs.readFileSync(file);

// 解析 PNG
let pos = 8;
let w = 0, h = 0, bitDepth = 0, colorType = 0;
const idat = [];
while (pos < buf.length) {
  const len = buf.readUInt32BE(pos);
  const type = buf.toString("ascii", pos + 4, pos + 8);
  const data = buf.subarray(pos + 8, pos + 8 + len);
  if (type === "IHDR") {
    w = data.readUInt32BE(0); h = data.readUInt32BE(4);
    bitDepth = data[8]; colorType = data[9];
  } else if (type === "IDAT") idat.push(data);
  pos += 12 + len;
}
const raw = zlib.inflateSync(Buffer.concat(idat));
const channels = colorType === 6 ? 4 : colorType === 2 ? 3 : 1;
const stride = w * channels;

// 反滤波
const out = Buffer.alloc(h * stride);
let p = 0;
for (let y = 0; y < h; y++) {
  const filter = raw[p++];
  const row = raw.subarray(p, p + stride); p += stride;
  const prev = y > 0 ? out.subarray((y - 1) * stride, y * stride) : Buffer.alloc(stride);
  const cur = out.subarray(y * stride, (y + 1) * stride);
  for (let x = 0; x < stride; x++) {
    let a = x >= channels ? cur[x - channels] : 0;
    let b = prev[x];
    let c = x >= channels ? prev[x - channels] : 0;
    let v = row[x];
    if (filter === 1) v = (v + a) & 255;
    else if (filter === 2) v = (v + b) & 255;
    else if (filter === 3) v = (v + ((a + b) >> 1)) & 255;
    else if (filter === 4) {
      const pp = a + b - c;
      const pa = Math.abs(pp - a), pb = Math.abs(pp - b), pc = Math.abs(pp - c);
      const pr = pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
      v = (v + pr) & 255;
    }
    cur[x] = v;
  }
}
function px(x, y) {
  const i = y * stride + x * channels;
  return [out[i], out[i + 1], out[i + 2]];
}
function classify(r, g, b) {
  if (r < 45 && g < 60 && b < 55) return "#";     // 深色（左栏/文字）
  if (r > 240 && g > 240 && b > 240) return ".";  // 纯白
  if (r > 225 && g > 230 && b > 230) return ":";  // 纸面
  if (g > r + 25 && g > 80) return "G";           // 信号绿
  if (r > 200 && g < 200 && b < 200) return "R";  // 红
  if (r > 200 && g > 160 && b < 140) return "Y";  // 黄
  if (r < 120 && g < 140 && b < 160) return "b";  // 蓝灰
  return "-";
}
const cols = 100, rows = 46;
let art = "";
for (let ry = 0; ry < rows; ry++) {
  let line = "";
  for (let rx = 0; rx < cols; rx++) {
    const x0 = Math.floor(rx * w / cols), x1 = Math.floor((rx + 1) * w / cols);
    const y0 = Math.floor(ry * h / rows), y1 = Math.floor((ry + 1) * h / rows);
    // 取区域里最"亮"的像素代表（界面以浅色为主）
    let best = null, bestScore = -1;
    for (let y = y0; y < y1; y += 2) for (let x = x0; x < x1; x += 2) {
      const [r, g, b] = px(x, y);
      const sc = g * 2 + r + b;
      if (sc > bestScore) { bestScore = sc; best = [r, g, b]; }
    }
    line += classify(best[0], best[1], best[2]);
  }
  art += line + "\n";
}
console.log(`尺寸 ${w}x${h}  通道 ${channels}`);
console.log(art);
