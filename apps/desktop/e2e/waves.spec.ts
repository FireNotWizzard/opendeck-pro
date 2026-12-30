import type { Page } from '@playwright/test';
import { deck, expect, row, test } from './fixtures';

/** Part des pixels du bandeau `n` dans chaque famille de couleurs, telle qu'affichée à l'écran. */
async function colours(app: Page, n: number): Promise<{ red: number; green: number; blue: number }> {
  const shot = await app.getByRole('img', { name: `Forme d’onde du deck ${n}` }).screenshot({ path: process.env.WAVE_SHOTS ? `${process.env.WAVE_SHOTS}/bandeau-${n}.png` : undefined });
  return app.evaluate(async (b64) => {
    const bytes = Uint8Array.from(atob(b64), (c) => c.charCodeAt(0));
    const img = await createImageBitmap(new Blob([bytes], { type: 'image/png' }));
    const g = new OffscreenCanvas(img.width, img.height).getContext('2d');
    if (!g) throw new Error('canevas');
    g.drawImage(img, 0, 0);
    const { data } = g.getImageData(0, 0, img.width, img.height);
    const n = { red: 0, green: 0, blue: 0 };
    for (let i = 0; i < data.length; i += 4) {
      const [r = 0, v = 0, b = 0] = [data[i], data[i + 1], data[i + 2]];
      if (r > 150 && r > v * 1.7 && r > b * 1.7) n.red++;
      else if (v > 110 && v > r * 1.4 && v > b * 1.25) n.green++;
      else if (b > 150 && b > r * 1.25) n.blue++;
    }
    const all = data.length / 4;
    return { red: n.red / all, green: n.green / all, blue: n.blue / all };
  }, shot.toString('base64'));
}

test('deux formes d’onde en couleurs, au même zoom, sur une même ligne de lecture', async ({ app, server }) => {
  const songs = await server.tracks();
  for (const [t, n] of [['Marée basse', 1], ['Ligne 13', 2]] as const) {
    await server.call('load', { deck: n - 1, id: songs.find((x) => x.title === t)?.id });
    await expect(deck(app, n)).toContainText(t);
  }
  await expect.poll(async () => (await server.state()).app.decks.slice(0, 2).every((d) => d?.track && !d.decoding)).toBe(true);
  for (const d of [0, 1]) await server.call('engine', { cmds: [{ target: 'deck', deck: d, cmd: { t: 'seek', sec: 30 } }] });
  await app.waitForTimeout(500);
  for (const n of [1, 2]) {
    const c = await colours(app, n);
    expect(c.red, `graves du deck ${n}`).toBeGreaterThan(0.02);
    expect(c.green, `médiums du deck ${n}`).toBeGreaterThan(0.01);
    expect(c.blue, `aigus du deck ${n}`).toBeGreaterThan(0.002);
  }

  // Phrase, mesure, temps : tenus à jour pendant la lecture.
  const place = app.getByTestId('place-0');
  await expect(place).toHaveText(/^\d+\.\d+\.[1-4]$/);
  const before = await place.textContent();
  await deck(app, 1).getByRole('button', { name: 'Lecture' }).click();
  await expect(place).not.toHaveText(before ?? '');

  // Le zoom se compte en mesures, à la molette, aux boutons et au clavier ; il est gardé.
  const zoom = app.getByRole('group', { name: 'Zoom des formes d’onde' });
  await expect(zoom).toContainText('8 mes.');
  await zoom.getByRole('button', { name: 'Voir moins de mesures' }).click();
  await expect(zoom).toContainText('6 mes.');
  await app.getByRole('img', { name: 'Forme d’onde du deck 1' }).hover();
  await app.mouse.wheel(0, 120);
  await expect(zoom).toContainText('8 mes.');
  await app.keyboard.press('Minus');
  await expect(zoom).toContainText('12 mes.');
  await expect.poll(async () => ((await server.state()).app.settings.ui as { bars?: number }).bars).toBe(12);
  if (process.env.WAVE_SHOTS) await app.screenshot({ path: `${process.env.WAVE_SHOTS}/ecran.png` });
  await server.call('settings', { patch: { ui: { bars: 8 } } });
});

test('le tempo se tape et la grille le suit', async ({ app, server }) => {
  await row(app, 'Orage sec').click();
  await app.keyboard.press('Enter');
  await expect(deck(app, 1)).toContainText('Orage sec');
  await expect(app.getByTestId('place-0')).not.toBeEmpty();
  const old = (await server.state()).app.decks[0]?.anchors[0]?.bpm ?? 0;
  await app.getByRole('button', { name: 'Corriger la grille rythmique et taper le tempo' }).click();
  const tools = app.locator('.wave').first().getByRole('group', { name: 'Grille rythmique' });
  const tap = tools.getByRole('button', { name: 'Tap', exact: true });
  // Appuis réguliers dans la page, à 100 BPM : le trajet de Playwright n'entre pas dans la mesure.
  await tap.evaluate(async (el) => {
    const t0 = performance.now();
    for (let i = 0; i < 8; i++) {
      while (performance.now() < t0 + i * 600) await new Promise((ok) => setTimeout(ok, 1));
      el.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0 }));
    }
  });
  const bpm = async () => (await server.state()).app.decks[0]?.anchors[0]?.bpm ?? 0;
  await expect.poll(async () => Math.abs((await bpm()) - 100)).toBeLessThan(1);
  const id = (await server.state()).app.decks[0]?.track?.id;
  await server.call('grid', { deck: 0, edit: { edit: 'bpm', bpm: old } });
  await expect.poll(async () => (await server.tracks()).find((t) => t.id === id)?.bpm).toBeCloseTo(old, 1);
});
