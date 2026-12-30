import { readdirSync, readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { decodeIcns, decodeIco, decodePng, measure } from '../../../../scripts/png.mjs';

const dir = new URL('../../src-tauri/icons/', import.meta.url);
const read = (f: string) => readFileSync(new URL(f, dir));
type Image = Parameters<typeof measure>[0];

function transparentAndWellFramed(name: string, img: Image): void {
  const m = measure(img);
  expect(m.corners, `${name} : coins`).toEqual([0, 0, 0, 0]);
  // Le casque est plus large que haut : au moins 80 % dans les deux sens, 90 % en largeur.
  expect(m.across, `${name} : largeur`).toBeGreaterThanOrEqual(0.9);
  expect(m.down, `${name} : hauteur`).toBeGreaterThanOrEqual(0.8);
}

describe('icônes de l’application', () => {
  const pngs = readdirSync(dir).filter((f) => f.endsWith('.png'));

  it('toutes les tailles attendues existent', () => {
    for (const [f, n] of Object.entries({ '32x32.png': 32, '128x128.png': 128, '128x128@2x.png': 256, '256x256.png': 256, '512x512.png': 512, 'icon.png': 1024 })) {
      expect(decodePng(read(f)).width, f).toBe(n);
    }
    expect(pngs).toEqual(expect.arrayContaining(['tray-dark.png', 'tray-light.png', 'tray-template.png']));
  });

  it.each(pngs)('%s : coins transparents, cadre rempli', (f) => transparentAndWellFramed(f, decodePng(read(f))));

  it('icon.ico : chaque couche', () => {
    const layers = decodeIco(read('icon.ico'));
    const sizes = layers.map((l) => l.size);
    for (const n of [16, 24, 32, 48, 64, 128, 256]) expect(sizes).toContain(n);
    for (const l of layers) {
      expect([l.width, l.height]).toEqual([l.size, l.size]);
      transparentAndWellFramed(`icon.ico ${l.size}`, l);
    }
  });

  it('icon.icns : chaque couche', () => {
    const layers = decodeIcns(read('icon.icns'));
    expect(layers.map((l) => l.width)).toEqual(expect.arrayContaining([32, 64, 128, 256, 512, 1024]));
    for (const l of layers) transparentAndWellFramed(`icon.icns ${l.type}`, l);
  });

  it('lisible sur fond clair comme sur fond sombre, et percée au centre', () => {
    const { width: w, data } = decodePng(read('icon.png'));
    const at = (x: number, y: number) => [...data.subarray((Math.round(y) * w + Math.round(x)) * 4).subarray(0, 4)];
    const u = w / 363.4;
    expect(at((200 - 18.3) * u, (224 - 11.3) * u)[3], 'trou d’axe').toBe(0);
    // En descendant au milieu : liseré sombre, puis casque blanc. Le contraste existe donc sur tout fond.
    const rim = at((200 - 18.3) * u, (49 - 11.3) * u);
    const band = at((200 - 18.3) * u, (58 - 11.3) * u);
    expect(rim[3]).toBe(255);
    expect(Math.max(...rim.slice(0, 3))).toBeLessThan(60);
    expect(band).toEqual([255, 255, 255, 255]);
  });

  it('aucun fond dans les sources', () => {
    for (const f of ['app-icon.svg', 'app-icon-small.svg']) {
      const svg = readFileSync(new URL(`../../../../assets/brand/${f}`, import.meta.url), 'utf8');
      expect(svg).not.toMatch(/<rect[^>]*(width|height)="(1024|400|36\d|100%)/);
    }
  });
});
