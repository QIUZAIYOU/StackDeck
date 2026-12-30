// 生成 StackDeck 图标：正方形圆角底 + 一个「栈」的三层砖块。
// 只用 Node 内置 zlib，手写 PNG / ICO 编码。
import fs from "node:fs";
import zlib from "node:zlib";

const S = 256;

function pixel(x, y, size) {
  // 归一化到 0..1
  const u = (x + 0.5) / size;
  const v = (y + 0.5) / size;

  // 圆角矩形（半径 0.22）
  const r = 0.22;
  const dx = Math.abs(u - 0.5);
  const dy = Math.abs(v - 0.5);
  const qx = Math.max(dx - (0.5 - r), 0);
  const qy = Math.max(dy - (0.5 - r), 0);
  const inside = Math.hypot(qx, qy) <= r;
  if (!inside) return [0, 0, 0, 0];

  // 底：深绿 #0D1A16 → 稍亮的下半部
  let cr = 13, cg = 26, cb = 22;
  const g = 1 - v;
  cr = Math.round(13 + 8 * g);
  cg = Math.round(26 + 14 * g);
  cb = Math.round(22 + 12 * g);

  // 三层砖块（从下往上，宽度递减），颜色是信号绿
  const layers = [
    [0.5, 0.66, 0.46, 0.075],
    [0.5, 0.52, 0.39, 0.075],
    [0.5, 0.38, 0.32, 0.075],
  ];
  for (const [cx, cy, w, h] of layers) {
    if (Math.abs(u - cx) <= w / 2 && Math.abs(v - cy) <= h / 2) {
      // 边缘圆角化
      const ex = Math.abs(u - cx) - (w / 2 - h / 2);
      const ey = Math.abs(v - cy);
      const rr = h / 2;
      const d = Math.hypot(Math.max(ex, 0), Math.max(ey, 0));
      if (d <= rr) return [53, 224, 164, 255];
    }
  }
  return [cr, cg, cb, 255];
}

function png(size) {
  const raw = Buffer.alloc((size * 4 + 1) * size);
  for (let y = 0; y < size; y++) {
    raw[y * (size * 4 + 1)] = 0;
    for (let x = 0; x < size; x++) {
      const c = pixel(x, y, size);
      const o = y * (size * 4 + 1) + 1 + x * 4;
      raw[o] = c[0]; raw[o + 1] = c[1]; raw[o + 2] = c[2]; raw[o + 3] = c[3];
    }
  }
  const idat = zlib.deflateSync(raw, { level: 9 });
  const chunks = [];
  const sig = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  chunks.push(sig);
  function chunk(type, data) {
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const td = Buffer.concat([Buffer.from(type, "ascii"), data]);
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(td) >>> 0);
    return Buffer.concat([len, td, crc]);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0); ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8; ihdr[9] = 6; ihdr[10] = 0; ihdr[11] = 0; ihdr[12] = 0;
  chunks.push(chunk("IHDR", ihdr));
  chunks.push(chunk("IDAT", idat));
  chunks.push(chunk("IEND", Buffer.alloc(0)));
  return Buffer.concat(chunks);
}

let table = null;
function crc32(buf) {
  if (!table) {
    table = new Int32Array(256);
    for (let n = 0; n < 256; n++) {
      let c = n;
      for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
      table[n] = c;
    }
  }
  let c = -1;
  for (let i = 0; i < buf.length; i++) c = table[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  return c ^ -1;
}

function ico(pngBuf, size) {
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(1, 4);
  const dir = Buffer.alloc(16);
  dir[0] = size >= 256 ? 0 : size;
  dir[1] = size >= 256 ? 0 : size;
  dir[2] = 0; dir[3] = 0;
  dir.writeUInt16LE(1, 4);   // planes
  dir.writeUInt16LE(32, 6);  // bpp
  dir.writeUInt32LE(pngBuf.length, 8);
  dir.writeUInt32LE(22, 12);
  return Buffer.concat([header, dir, pngBuf]);
}

const dir = "D:/Github/SoftwareManager/crates/stackdeck/assets";
fs.mkdirSync(dir, { recursive: true });
fs.writeFileSync(dir + "/icon-32.png", png(32));
fs.writeFileSync(dir + "/icon-128.png", png(128));
fs.writeFileSync(dir + "/icon.png", png(128));
const setupDir = "D:/Github/SoftwareManager/installer-ui/assets";
fs.mkdirSync(setupDir, { recursive: true });
fs.writeFileSync(setupDir + "/icon.png", png(128));
console.log("icons ok");
