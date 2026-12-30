// Lecture minimale des images d'icônes : PNG RGBA 8 bits non entrelacés, conteneurs .ico et .icns.
import { inflateSync } from 'node:zlib';

const MAGIC = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

/** Décode un PNG en { width, height, data }, quatre octets par pixel. Refuse tout ce qui n'a pas de vrai canal alpha. */
export function decodePng(buf) {
  if (!buf.subarray(0, 8).equals(MAGIC)) throw new Error('ce n’est pas un PNG');
  const parts = [];
  let head = null;
  for (let at = 8; at < buf.length; ) {
    const len = buf.readUInt32BE(at);
    const type = buf.toString('latin1', at + 4, at + 8);
    const body = buf.subarray(at + 8, at + 8 + len);
    if (type === 'IHDR') head = body;
    if (type === 'IDAT') parts.push(body);
    at += 12 + len;
  }
  if (!head || head[8] !== 8 || head[9] !== 6 || head[12] !== 0) throw new Error('PNG attendu : RGBA, 8 bits, non entrelacé');
  const [width, height] = [head.readUInt32BE(0), head.readUInt32BE(4)];
  const raw = inflateSync(Buffer.concat(parts));
  const row = width * 4;
  const data = new Uint8Array(row * height);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (row + 1)];
    for (let x = 0; x < row; x++) {
      const i = y * row + x;
      const a = x >= 4 ? data[i - 4] : 0;
      const b = y ? data[i - row] : 0;
      const c = x >= 4 && y ? data[i - row - 4] : 0;
      const p = a + b - c;
      const [pa, pb, pc] = [Math.abs(p - a), Math.abs(p - b), Math.abs(p - c)];
      const guess = [0, a, b, (a + b) >> 1, pa <= pb && pa <= pc ? a : pb <= pc ? b : c][filter];
      data[i] = raw[y * (row + 1) + 1 + x] + guess;
    }
  }
  return { width, height, data };
}

/** Images d'un .ico, dans l'ordre du fichier. */
export function decodeIco(buf) {
  return Array.from({ length: buf.readUInt16LE(4) }, (_, i) => {
    const e = 6 + i * 16;
    const body = buf.subarray(buf.readUInt32LE(e + 12), buf.readUInt32LE(e + 12) + buf.readUInt32LE(e + 8));
    const size = buf[e] || 256;
    if (body.subarray(0, 8).equals(MAGIC)) return { size, ...decodePng(body) };
    // Bitmap 32 bits : lignes de bas en haut, bleu en premier.
    const [width, height] = [body.readInt32LE(4), body.readInt32LE(8) / 2];
    if (body.readUInt16LE(14) !== 32) throw new Error('bitmap 32 bits attendu');
    const data = new Uint8Array(width * height * 4);
    for (let y = 0; y < height; y++) {
      for (let x = 0; x < width; x++) {
        const from = 40 + ((height - 1 - y) * width + x) * 4;
        data.set([body[from + 2], body[from + 1], body[from], body[from + 3]], (y * width + x) * 4);
      }
    }
    return { size, width, height, data };
  });
}

/** Images PNG d'un .icns, avec leur code. */
export function decodeIcns(buf) {
  const out = [];
  for (let at = 8; at < buf.length; at += buf.readUInt32BE(at + 4)) {
    const body = buf.subarray(at + 8, at + buf.readUInt32BE(at + 4));
    if (body.subarray(0, 8).equals(MAGIC)) out.push({ type: buf.toString('latin1', at, at + 4), ...decodePng(body) });
  }
  return out;
}

/** Cadre des pixels visibles, en fraction de l'image, et opacité des quatre coins. */
export function measure({ width, height, data }) {
  const alpha = (x, y) => data[(y * width + x) * 4 + 3];
  let [l, t, r, b] = [width, height, -1, -1];
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      if (alpha(x, y) < 32) continue;
      [l, t, r, b] = [Math.min(l, x), Math.min(t, y), Math.max(r, x), Math.max(b, y)];
    }
  }
  return {
    corners: [alpha(0, 0), alpha(width - 1, 0), alpha(0, height - 1), alpha(width - 1, height - 1)],
    across: (r - l + 1) / width,
    down: (b - t + 1) / height,
  };
}
