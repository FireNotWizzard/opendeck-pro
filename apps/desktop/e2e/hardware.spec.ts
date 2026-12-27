import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Catalog } from '../src/lib/types';
import { answer, deck, expect, layout, row, test } from './fixtures';

test('Mk2 virtuel : un bouton de la console agit sur le deck et son voyant s’allume', async ({ app, server }) => {
  await row(app, 'Marée basse').click();
  await app.keyboard.press('Enter');
  await expect(deck(app, 1)).toContainText('Marée basse');
  await layout(app, 'Diagnostic');
  await app.getByRole('radiogroup', { name: 'Simulateur' }).getByText('HID').click();
  const play = app.locator('.mk2').getByRole('button', { name: 'Lecture A', exact: true });
  await play.click();
  await expect.poll(async () => (await server.deck(0)).playing).toBe(true);
  await expect(play).toHaveClass(/\bon\b/);
  await play.click();
  await expect.poll(async () => (await server.deck(0)).playing).toBe(false);
  await app.getByRole('radiogroup', { name: 'Simulateur' }).getByText('Arrêté').click();
});

for (const transport of ['hid', 'midi'] as const) {
  test(`assistant de calibration complet, en ${transport.toUpperCase()}`, async ({ app, server }) => {
    await layout(app, 'Diagnostic');
    await app.getByRole('radiogroup', { name: 'Simulateur' }).getByText(transport.toUpperCase()).click();
    await expect.poll(async () => (await server.state()).app.hardware.devices.some((d) => d.connected)).toBe(true);
    await app.getByRole('button', { name: 'Tester et calibrer le Mk2' }).click();
    await app.getByRole('button', { name: 'Commencer' }).click();
    const all = (await server.call<Catalog>('catalog')).mk2.controls.filter((c) => transport === 'hid' || c.midi !== null);
    expect(all.length).toBeGreaterThan(35);
    const sim = (input: Record<string, unknown>) => server.call('hwSim', { input });
    const wiz = app.locator('.wiz');
    for (const [i, c] of all.entries()) {
      await expect(wiz).toContainText(`${i + 1} / ${all.length}`);
      await expect(wiz).toContainText(c.label);
      if (c.type === 'button') {
        await sim({ type: 'button', id: c.id, down: true });
        await sim({ type: 'button', id: c.id, down: false });
        continue;
      }
      if (c.type === 'absolute') for (const value of [0, 128, 255, 128]) await sim({ type: 'absolute', id: c.id, value });
      else for (let k = 0; k < 8; k++) await sim({ type: 'relative', id: c.id, ticks: 16 });
      await expect(wiz.getByRole('button', { name: 'Valider' })).toBeEnabled();
      await wiz.getByRole('button', { name: 'Valider' }).click();
    }
    await expect(wiz).toContainText(`${all.length} commandes sur ${all.length} répondent correctement`);
    // Le test de la console ne laisse aucune trace sur les decks.
    for (const n of [0, 1]) expect(await server.deck(n)).toMatchObject({ tempo: 1, playing: false, pfl: false, fader: 1 });
    await app.getByRole('radiogroup', { name: 'Simulateur' }).getByText('Arrêté').click();
  });
}

test('autotest et rapport de diagnostic sans donnée personnelle', async ({ app, server }) => {
  await layout(app, 'Diagnostic');
  await app.getByTestId('self-test').click();
  await expect(app.locator('.diag')).toContainText('Distorsion et bruit', { timeout: 20_000 });
  await app.getByTestId('diag-export').click();
  const path = join(server.dir, 'rapport.json');
  await answer(app, path);
  await expect(app.locator('.toast').filter({ hasText: 'Diagnostic écrit' })).toBeVisible();
  const text = readFileSync(path, 'utf8');
  const v = JSON.parse(text) as Record<string, unknown>;
  expect(v).toHaveProperty('audio');
  for (const leak of [server.dir, 'musique', 'Marée', 'Nora']) expect(text).not.toContain(leak);
});

test('le serveur local refuse les autres sites', async ({ server }) => {
  const post = (headers: Record<string, string>) => fetch(`${server.url}/api/call`, { method: 'POST', headers, body: '{"op":"state"}' });
  expect((await post({ 'Content-Type': 'application/json' })).status).toBe(200);
  expect((await post({ 'Content-Type': 'application/json', Origin: 'https://exemple.test' })).status).toBe(403);
  expect((await post({ 'Content-Type': 'text/plain' })).status).toBe(415);
});
