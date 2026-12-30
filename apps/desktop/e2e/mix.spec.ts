import { beatAt } from '../src/lib/grid';
import type { Anchor } from '../src/lib/types';
import { deck, dock, drag, expect, layout, pull, row, test } from './fixtures';

test('charger, lire, caler, boucler', async ({ app, server }) => {
  await drag(app, row(app, 'Marée basse'), deck(app, 1));
  await expect(deck(app, 1)).toContainText('Nora Vell');
  await drag(app, row(app, 'Ligne 13'), deck(app, 2));
  await expect(deck(app, 2)).toContainText('Paul Ortega');
  await expect(app.getByTestId('bpm-0')).toContainText('122,0');

  await deck(app, 1).getByRole('button', { name: 'Lecture' }).click();
  await expect(deck(app, 1).getByRole('button', { name: 'Pause' })).toBeVisible();
  const p0 = (await server.deck(0)).position;
  await expect.poll(async () => (await server.deck(0)).position).toBeGreaterThan(p0 + 1);

  // Synchro : même tempo, et temps alignés au centième de temps près.
  await deck(app, 2).getByRole('button', { name: 'SYNC' }).click();
  await deck(app, 2).getByRole('button', { name: 'Lecture' }).click();
  const songs = await server.tracks();
  const grid = async (t: string) => (await server.call<{ anchors: Anchor[] }>('trackDetails', { id: songs.find((x) => x.title === t)?.id })).anchors;
  const [ga, gb] = [await grid('Marée basse'), await grid('Ligne 13')];
  await expect.poll(async () => {
    const e = (await server.state()).engine;
    const [a, b] = e.decks;
    if (!a || !b?.playing) return 1;
    const x = (beatAt(ga, a.position) ?? 0) - (beatAt(gb, b.position) ?? 0);
    return Math.abs(x - Math.round(x)) + Math.abs(a.bpm - b.bpm);
  }).toBeLessThan(0.03);

  await deck(app, 1).getByRole('button', { name: 'Boucle', exact: true }).click();
  await expect.poll(async () => (await server.deck(0)).loopActive).toBe(true);
  const l = await server.deck(0);
  expect(((l.loopOut ?? 0) - (l.loopIn ?? 0)) * l.bpm / 60).toBeCloseTo(4, 1);
  await deck(app, 1).getByRole('group', { name: 'Longueur de boucle, en temps' }).getByRole('button', { name: 'Diviser' }).click();
  await expect.poll(async () => {
    const s = await server.deck(0);
    return Math.round((((s.loopOut ?? 0) - (s.loopIn ?? 0)) * s.bpm) / 60);
  }).toBe(2);

  // Hot cue posé, puis rappelé.
  await deck(app, 1).getByRole('button', { name: /^Pad 3/ }).click();
  await expect.poll(async () => (await server.deck(0)).hotcues[2]).not.toBeNull();
});

test('table de mixage et effets', async ({ app, server }) => {
  await drag(app, row(app, 'Verre pilé'), deck(app, 1));
  await expect(deck(app, 1)).toContainText('Kassé');
  const low = app.getByRole('group', { name: 'Voie 1' }).getByRole('slider', { name: 'Grave' });
  await pull(app, low, -200);
  await expect.poll(async () => (await server.deck(0)).eq[0]).toBeLessThan(0.01);
  await low.dblclick();
  await expect.poll(async () => (await server.deck(0)).eq[0]).toBeCloseTo(1, 2);
  await pull(app, app.getByRole('slider', { name: 'Volume 1' }), -400);
  await expect.poll(async () => (await server.deck(0)).fader).toBe(0);
  const cross = app.getByRole('region', { name: 'Table de mixage' }).getByRole('slider', { name: 'Crossfader' });
  await cross.focus();
  for (let i = 0; i < 15; i++) await cross.press('ArrowRight');
  await expect.poll(async () => (await server.state()).engine.crossfader).toBeGreaterThan(0.5);
  await cross.press('Backspace');
  await expect.poll(async () => (await server.state()).engine.crossfader).toBe(0);

  await dock(app, 'Effets');
  const rack = app.locator('.fx-slot').first();
  await rack.locator('.fx-name').click();
  await app.getByRole('menuitem').filter({ hasText: /^Delay|^Écho|^Echo/ }).first().click();
  await app.getByRole('menuitem').filter({ hasText: /Echo/ }).first().click();
  await expect.poll(async () => (await server.state()).app.mirror.fx[0]?.[0]?.on).toBe(true);
  expect((await server.state()).app.mirror.fx[0]?.[0]?.setup.kind).not.toBe('none');
  await rack.getByRole('button', { name: 'Activer l’effet 1' }).click();
  await expect.poll(async () => (await server.state()).app.mirror.fx[0]?.[0]?.on).toBe(false);
});

test('clavier, palette et raccourci modifié', async ({ app, server }) => {
  await row(app, 'Dernier métro').click();
  await app.keyboard.press('Enter');
  await expect(deck(app, 1)).toContainText('Dernier métro');
  // Touche physique W, soit Z sur un clavier français : lecture du deck 1.
  await app.keyboard.press('KeyW');
  await expect.poll(async () => (await server.deck(0)).playing).toBe(true);
  await app.keyboard.press('Control+KeyK');
  await app.getByRole('combobox').fill('mode jour');
  await app.keyboard.press('Enter');
  await expect(app.locator('html')).toHaveAttribute('data-theme', 'day');

  await app.getByTestId('settings').click();
  await app.getByRole('tab', { name: 'Raccourcis' }).click();
  await app.getByPlaceholder('Chercher une action').fill('lecture deck 1');
  await app.locator('.key-row').first().locator('.key-cap').click();
  await app.keyboard.press('Numpad5');
  await app.keyboard.press('Escape');
  await app.keyboard.press('KeyW');
  await app.waitForTimeout(300);
  expect((await server.deck(0)).playing).toBe(true);
  await app.keyboard.press('Numpad5');
  await expect.poll(async () => (await server.deck(0)).playing).toBe(false);
});

test('jour, langue et disposition survivent au rechargement', async ({ app }) => {
  await app.getByTestId('day').click();
  await expect(app.locator('html')).toHaveAttribute('data-theme', 'day');
  await layout(app, '4-Deck');
  await expect(app.getByRole('region', { name: /^Deck \d$/ })).toHaveCount(4);
  await app.getByTestId('settings').click();
  await app.getByRole('tab', { name: 'Apparence' }).click();
  await app.getByRole('radio', { name: 'English' }).click();
  await expect(app.getByRole('tab', { name: 'Appearance' })).toBeVisible();
  await app.waitForTimeout(700);
  await app.reload();
  await expect(app.locator('html')).toHaveAttribute('data-theme', 'day');
  await expect(app.locator('html')).toHaveAttribute('lang', 'en');
  await expect(app.getByRole('region', { name: /^Deck \d$/ })).toHaveCount(4);
  await expect(app.getByTestId('views')).toHaveAccessibleName('Screen : 4-Deck');
});

test('la forme d’onde est dessinée et défile', async ({ app, server }) => {
  await row(app, 'Orage sec').click();
  await app.keyboard.press('Enter');
  await expect(deck(app, 1)).toContainText('Orage sec');
  await expect.poll(async () => (await server.state()).app.decks[0]?.decoding).toBe(false);
  await server.call('engine', { cmds: [{ target: 'deck', deck: 0, cmd: { t: 'seek', sec: 20 } }] });
  await app.waitForTimeout(400);
  const wave = app.locator('.wave, .strip-wave, .wave-strip').first();
  const a = await wave.screenshot();
  await deck(app, 1).getByRole('button', { name: 'Lecture' }).click();
  await app.waitForTimeout(500);
  const b = await wave.screenshot();
  expect(a.length).toBeGreaterThan(4_000);
  expect(a.equals(b)).toBe(false);
});
