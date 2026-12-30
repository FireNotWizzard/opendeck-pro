#!/usr/bin/env node
// Refait toutes les icônes de l'application à partir de assets/brand/app-icon*.svg, sur fond transparent.
// Usage : node scripts/icons.mjs   (dessin par le Chromium de Playwright, présent dans les dépendances de l'interface)
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { decodePng } from './png.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const desktop = join(root, 'apps/desktop');
const { chromium } = createRequire(join(desktop, 'package.json'))('@playwright/test');
const full = readFileSync(join(root, 'assets/brand/app-icon.svg'), 'utf8');
const small = readFileSync(join(root, 'assets/brand/app-icon-small.svg'), 'utf8');
// Zone de notification : pas de liseré, la couleur suit celle de la barre. macOS veut une silhouette noire qu'il teinte.
const bare = small.replace(/ {2}<g id="lisere"[\s\S]*?<\/g>\n/, '');
const tray = {
  dark: bare,
  light: bare.replace('color="#FFFFFF"', 'color="#111827"'),
  template: bare.replace('color="#FFFFFF"', 'color="#000000"').replace(/fill="#(005BB8|DE162C|FFD000)"/g, (_, c) => (c === 'FFD000' ? 'fill="#000000"' : 'fill="#000000" fill-opacity="0"')).replace('r="113" fill="currentColor"', 'r="105" fill="none" stroke="currentColor" stroke-width="16"'),
};

const browser = await chromium.launch(process.env.OPENDECK_CHROMIUM ? { executablePath: process.env.OPENDECK_CHROMIUM } : {});
const page = await browser.newPage({ deviceScaleFactor: 1 });
/** Dessiné à la taille exacte plutôt que réduit : c'est ce qui garde les petites tailles nettes. */
async function draw(size, svg = size <= 40 ? small : full) {
  await page.setViewportSize({ width: size, height: size });
  const body = svg.slice(svg.indexOf('<svg')).replace(/(<svg[^>]*?) width="\d+" height="\d+"/, `$1 width="${size}" height="${size}"`);
  await page.setContent(`<!doctype html><style>html,body{margin:0;background:transparent}svg{display:block}</style>${body}`);
  return page.screenshot({ omitBackground: true, type: 'png' });
}

const out = join(desktop, 'src-tauri/icons');
mkdirSync(out, { recursive: true });
const cache = new Map();
const png = async (n) => cache.get(n) ?? cache.set(n, await draw(n)).get(n);

for (const [name, n] of [['32x32', 32], ['64x64', 64], ['128x128', 128], ['128x128@2x', 256], ['256x256', 256], ['512x512', 512], ['icon', 1024]]) {
  writeFileSync(join(out, `${name}.png`), await png(n));
}
for (const [name, svg] of Object.entries(tray)) writeFileSync(join(out, `tray-${name}.png`), await draw(name === 'template' ? 44 : 32, svg));

/** Bitmap 32 bits : seul format compris partout par Windows pour les petites tailles. */
function bitmap(buf) {
  const { width: w, height: h, data } = decodePng(buf);
  const mask = Math.ceil(w / 32) * 4;
  const b = Buffer.alloc(40 + w * h * 4 + mask * h);
  b.writeUInt32LE(40, 0);
  b.writeInt32LE(w, 4);
  b.writeInt32LE(h * 2, 8);
  b.writeUInt16LE(1, 12);
  b.writeUInt16LE(32, 14);
  b.writeUInt32LE(w * h * 4 + mask * h, 20);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const from = (y * w + x) * 4;
      const row = h - 1 - y;
      b.set([data[from + 2], data[from + 1], data[from], data[from + 3]], 40 + (row * w + x) * 4);
      if (data[from + 3] < 128) b[40 + w * h * 4 + row * mask + (x >> 3)] |= 0x80 >> (x & 7);
    }
  }
  return b;
}
// Toutes les tailles que Windows demande de 100 à 400 % : il n'a jamais à en étirer une autre.
const sizes = [16, 20, 24, 30, 32, 36, 40, 48, 60, 64, 72, 80, 96, 128, 256];
const images = [];
for (const n of sizes) images.push(n === 256 ? await png(n) : bitmap(await png(n)));
const dir = Buffer.alloc(6 + 16 * sizes.length);
dir.writeUInt16LE(1, 2);
dir.writeUInt16LE(sizes.length, 4);
let at = dir.length;
sizes.forEach((n, i) => {
  const e = 6 + i * 16;
  dir[e] = dir[e + 1] = n % 256;
  dir.writeUInt16LE(1, e + 4);
  dir.writeUInt16LE(32, e + 6);
  dir.writeUInt32LE(images[i].length, e + 8);
  dir.writeUInt32LE(at, e + 12);
  at += images[i].length;
});
writeFileSync(join(out, 'icon.ico'), Buffer.concat([dir, ...images]));

const icns = [];
for (const [type, n] of [['ic11', 32], ['ic12', 64], ['ic07', 128], ['ic13', 256], ['ic08', 256], ['ic14', 512], ['ic09', 512], ['ic10', 1024]]) {
  const body = await png(n);
  const head = Buffer.alloc(8);
  head.write(type, 'latin1');
  head.writeUInt32BE(body.length + 8, 4);
  icns.push(head, body);
}
const head = Buffer.alloc(8);
head.write('icns', 'latin1');
head.writeUInt32BE(8 + icns.reduce((s, b) => s + b.length, 0), 4);
writeFileSync(join(out, 'icon.icns'), Buffer.concat([head, ...icns]));

copyFileSync(join(root, 'assets/brand/app-icon.svg'), join(desktop, 'public/icon.svg'));
await browser.close();
console.log(`Icônes refaites dans ${out}`);
