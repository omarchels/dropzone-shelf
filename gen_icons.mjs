import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';

const ICONS_DIR = path.resolve('src-tauri', 'icons');
fs.mkdirSync(ICONS_DIR, { recursive: true });

// Precompute CRC32 table for PNG chunks
const CRC_TABLE = new Uint32Array(256);
for (let n = 0; n < 256; n++) {
  let c = n;
  for (let k = 0; k < 8; k++) {
    c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  }
  CRC_TABLE[n] = c >>> 0;
}

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
  const typeBuf = Buffer.from(type, 'ascii');
  const lenBuf = Buffer.alloc(4);
  lenBuf.writeUInt32BE(data.length, 0);
  const crcBuf = Buffer.alloc(4);
  crcBuf.writeUInt32BE(crc32(Buffer.concat([typeBuf, data])), 0);
  return Buffer.concat([lenBuf, typeBuf, data, crcBuf]);
}

function encodePng(width, height, rgba) {
  const signature = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // RGBA
  ihdr[10] = 0;
  ihdr[11] = 0;
  ihdr[12] = 0;

  const stride = width * 4;
  const raw = Buffer.alloc((stride + 1) * height);
  for (let y = 0; y < height; y++) {
    raw[y * (stride + 1)] = 0; // filter: none
    rgba.copy(raw, y * (stride + 1) + 1, y * stride, (y + 1) * stride);
  }

  const idat = zlib.deflateSync(raw, { level: 9 });
  return Buffer.concat([
    signature,
    pngChunk('IHDR', ihdr),
    pngChunk('IDAT', idat),
    pngChunk('IEND', Buffer.alloc(0)),
  ]);
}

function encodeIco(entries) {
  // entries: [{ size, png }]
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0); // reserved
  header.writeUInt16LE(1, 2); // type: icon
  header.writeUInt16LE(entries.length, 4);

  let offset = 6 + entries.length * 16;
  const dirBuffers = [];
  for (const { size, png } of entries) {
    const dir = Buffer.alloc(16);
    dir[0] = size >= 256 ? 0 : size;
    dir[1] = size >= 256 ? 0 : size;
    dir[2] = 0; // palette colors
    dir[3] = 0; // reserved
    dir.writeUInt16LE(1, 4); // planes
    dir.writeUInt16LE(32, 6); // bpp
    dir.writeUInt32LE(png.length, 8);
    dir.writeUInt32LE(offset, 12);
    dirBuffers.push(dir);
    offset += png.length;
  }

  return Buffer.concat([header, ...dirBuffers, ...entries.map((e) => e.png)]);
}

// Signed distance functions in normalized [0, 1] icon space
function sdRoundRect(px, py, cx, cy, hw, hh, r) {
  const qx = Math.abs(px - cx) - hw + r;
  const qy = Math.abs(py - cy) - hh + r;
  const outside = Math.hypot(Math.max(qx, 0), Math.max(qy, 0));
  const inside = Math.min(Math.max(qx, qy), 0);
  return outside + inside - r;
}

function sdSegment(px, py, ax, ay, bx, by) {
  const pax = px - ax;
  const pay = py - ay;
  const bax = bx - ax;
  const bay = by - ay;
  const h = Math.max(0, Math.min(1, (pax * bax + pay * bay) / (bax * bax + bay * bay)));
  return Math.hypot(pax - bax * h, pay - bay * h);
}

function clamp01(v) {
  return v < 0 ? 0 : v > 1 ? 1 : v;
}

function blendOver(dst, sr, sg, sb, sa) {
  const a = clamp01(sa);
  const inv = 1 - a;
  dst[0] = sr * a + dst[0] * inv;
  dst[1] = sg * a + dst[1] * inv;
  dst[2] = sb * a + dst[2] * inv;
  dst[3] = a + dst[3] * inv;
}

function renderIcon(size) {
  const rgba = Buffer.alloc(size * size * 4);
  const aa = 1.25 / size;
  const isSmall = size <= 32;

  // Squircle geometry
  const sqHalf = 0.455;
  const sqRadius = 0.19;
  const borderWidth = isSmall ? 0.048 : 0.026;

  // Shelf tray U-shape geometry (slightly thicker at small sizes for tray clarity)
  const trayStroke = isSmall ? 0.068 : 0.046;
  const trayHalfW = 0.255;
  const trayTopY = 0.56;
  const trayBotY = 0.72;
  const trayCornerR = 0.045;

  // Downward arrow geometry
  const arrowStroke = isSmall ? 0.066 : 0.044;
  const arrowTopY = 0.255;
  const arrowTipY = 0.55;
  const arrowWingW = 0.135;
  const arrowWingTopY = 0.425;

  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const px = (x + 0.5) / size;
      const py = (y + 0.5) / size;

      const out = [0, 0, 0, 0]; // normalized RGBA

      // 1. Squircle background (#0A1410 -> #0F291E)
      const dBg = sdRoundRect(px, py, 0.5, 0.5, sqHalf, sqHalf, sqRadius);
      const bgAlpha = clamp01(0.5 - dBg / aa);
      if (bgAlpha > 0) {
        const t = clamp01(px * 0.45 + py * 0.75 - 0.08);
        // Subtle radial emerald glow behind the symbol
        const glowDist = Math.hypot(px - 0.5, py - 0.46);
        const glow = clamp01(1 - glowDist / 0.42) * 0.22;

        // #0A1410 = (10, 20, 16), #0F291E = (15, 41, 30)
        let r = 10 + (15 - 10) * t + glow * 16;
        let g = 20 + (41 - 20) * t + glow * 185;
        let b = 16 + (30 - 16) * t + glow * 129;

        // Subtle inner rim highlight near top edge
        if (py < 0.35) {
          const innerTop = clamp01(1 - (py - (0.5 - sqHalf)) / 0.12) * 0.08;
          r += innerTop * 16;
          g += innerTop * 185;
          b += innerTop * 129;
        }

        blendOver(out, clamp01(r / 255), clamp01(g / 255), clamp01(b / 255), bgAlpha);

        // 2. Thin glowing mint border (#10B981 = 16, 185, 129)
        const dBorderInner = dBg + borderWidth;
        const borderMask = clamp01(0.5 - Math.abs(dBg + borderWidth * 0.5) / (borderWidth * 0.5 + aa * 0.5));
        const softGlow = clamp01(1 - Math.abs(dBorderInner) / 0.06) * 0.18;
        if (softGlow > 0 && dBg < 0) {
          blendOver(out, 16 / 255, 185 / 255, 129 / 255, softGlow * bgAlpha);
        }
        if (borderMask > 0) {
          const borderAlpha = borderMask * (isSmall ? 0.95 : 0.85) * bgAlpha;
          blendOver(out, 16 / 255, 185 / 255, 129 / 255, borderAlpha);
        }
      }

      // 3. Soft emerald drop halo under icon symbol
      const dArrow = Math.min(
        sdSegment(px, py, 0.5, arrowTopY, 0.5, arrowTipY),
        sdSegment(px, py, 0.5 - arrowWingW, arrowWingTopY, 0.5, arrowTipY),
        sdSegment(px, py, 0.5 + arrowWingW, arrowWingTopY, 0.5, arrowTipY),
      );
      const trayBoxTop = trayTopY - 0.25;
      const trayBoxMidY = (trayBoxTop + trayBotY) * 0.5;
      const trayBoxHalfH = (trayBotY - trayBoxTop) * 0.5;
      const dTrayRect = Math.abs(
        sdRoundRect(px, py, 0.5, trayBoxMidY, trayHalfW, trayBoxHalfH, trayCornerR),
      );
      const dTray =
        py >= trayTopY
          ? dTrayRect
          : Math.min(
              Math.hypot(px - (0.5 - trayHalfW), py - trayTopY),
              Math.hypot(px - (0.5 + trayHalfW), py - trayTopY),
            );

      // Soft outer glow behind arrow
      const arrowGlow = clamp01(1 - dArrow / (arrowStroke + 0.08)) * 0.24 * bgAlpha;
      if (arrowGlow > 0) {
        blendOver(out, 16 / 255, 185 / 255, 129 / 255, arrowGlow);
      }

      // Crisp tray/shelf in mint-white (#A7F3D0 / #ECFDF5)
      const trayAlpha = clamp01(0.5 - (dTray - trayStroke * 0.5) / aa);
      if (trayAlpha > 0) {
        blendOver(out, 236 / 255, 253 / 255, 245 / 255, trayAlpha);
      }

      // Crisp downward arrow in bright mint (#34D399 -> #10B981)
      const arrowAlpha = clamp01(0.5 - (dArrow - arrowStroke * 0.5) / aa);
      if (arrowAlpha > 0) {
        const at = clamp01((py - arrowTopY) / (arrowTipY - arrowTopY));
        const ar = (52 + (16 - 52) * at) / 255;
        const ag = (211 + (185 - 211) * at) / 255;
        const ab = (153 + (129 - 153) * at) / 255;
        blendOver(out, ar, ag, ab, arrowAlpha);
      }

      const idx = (y * size + x) * 4;
      rgba[idx] = Math.round(clamp01(out[0]) * 255);
      rgba[idx + 1] = Math.round(clamp01(out[1]) * 255);
      rgba[idx + 2] = Math.round(clamp01(out[2]) * 255);
      rgba[idx + 3] = Math.round(clamp01(out[3]) * 255);
    }
  }

  return rgba;
}

const targets = [
  { name: '32x32.png', size: 32 },
  { name: '128x128.png', size: 128 },
  { name: '128x128@2x.png', size: 256 },
  { name: 'icon.png', size: 512 },
];

for (const { name, size } of targets) {
  const rgba = renderIcon(size);
  const png = encodePng(size, size, rgba);
  fs.writeFileSync(path.join(ICONS_DIR, name), png);
  console.log(`Generated ${name} (${size}x${size}, ${png.length} bytes)`);
}

const icoSizes = [16, 32, 48, 256];
const icoEntries = icoSizes.map((size) => {
  const rgba = renderIcon(size);
  return { size, png: encodePng(size, size, rgba) };
});
const ico = encodeIco(icoEntries);
fs.writeFileSync(path.join(ICONS_DIR, 'icon.ico'), ico);
console.log(`Generated icon.ico (${icoSizes.join(', ')} px, ${ico.length} bytes)`);
