import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Catalog } from '../src/lib/types';
import { answer, deck, expect, layout, row, test } from './fixtures';

test('contrôleur virtuel : un bouton de la console agit sur le deck et son voyant s’allume', async ({ app, server }) => {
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
    await app.getByRole('button', { name: 'Tester et calibrer', exact: true }).click();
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

test('assistant : un contrôleur se configure en bougeant ses commandes, puis pilote les decks', async ({ app, server }) => {
  await server.call('settings', { patch: { profiles: [] } });
  await server.call('hwSimulator', { transport: 'midi' });
  await row(app, 'Marée basse').click();
  await app.keyboard.press('Enter');
  await expect(deck(app, 1)).toContainText('Marée basse');
  await app.getByTestId('settings').click();
  await app.getByRole('tab', { name: 'Contrôleurs' }).click();
  await app.getByRole('button', { name: 'Faire mon réglage' }).click();
  const guide = app.getByTestId('guide');
  const step = (id: string) => expect(guide.locator('h2')).toHaveAttribute('data-step', id);
  const sim = (input: Record<string, unknown>) => server.call('hwSim', { input });
  const press = async (id: string) => {
    await sim({ type: 'button', id, down: true });
    await sim({ type: 'button', id, down: false });
  };
  const sweep = async (id: string) => {
    for (const value of [0, 30, 70, 110, 150, 190, 230, 255]) await sim({ type: 'absolute', id, value });
  };
  const learning = () => expect.poll(async () => (await server.state()).app.hardware.learning).toBe(true);
  await step('0.play');
  await learning();
  // Volontairement une autre touche que celle du vrai pilote : c'est bien le réglage appris qui agit.
  await press('a.sync');
  await step('0.fader');
  await learning();
  await press('a.cue');
  await sweep('b.volume');
  await step('0.cue');
  await learning();
  await press('a.sync');
  await expect(guide).toContainText('Cette commande sert déjà à « Deck 1 · Lecture / pause »');
  await learning();
  await press('a.play');
  await step('0.sync');
  await guide.getByRole('button', { name: 'pas cette commande' }).click();
  await step('0.jog');
  await learning();
  for (let k = 0; k < 8; k++) await sim({ type: 'relative', id: 'a.jog', ticks: k % 3 ? 2 : -1 });
  await step('0.turn');
  for (let k = 0; k < 10; k++) await sim({ type: 'relative', id: 'a.jog', ticks: 20 });
  await expect(guide).toContainText('200 crans');
  // Pendant l'assistant, le contrôleur ne pilote rien.
  expect((await server.deck(0)).playing).toBe(false);
  await guide.getByRole('button', { name: 'Valider' }).click();
  await guide.getByRole('button', { name: 'Arrêter là' }).click();
  await app.getByRole('alertdialog').getByRole('button', { name: 'Arrêter' }).click();
  await expect(app.getByTestId('controllers')).toContainText('Votre réglage, 4 commandes');
  const [profile] = (await server.state()).app.settings.profiles;
  expect(profile?.bindings.find((b) => b.action === 'jog')?.kind.step).toBeCloseTo(1 / 200, 5);
  await expect.poll(async () => {
    const { learning, monitor } = (await server.state()).app.hardware;
    return learning || monitor;
  }).toBe(false);
  await press('a.sync');
  await expect.poll(async () => (await server.deck(0)).playing).toBe(true);
  await press('a.sync');
  await expect.poll(async () => (await server.deck(0)).playing).toBe(false);
  await server.call('settings', { patch: { profiles: [] } });
  await server.call('hwSimulator', { transport: null });
});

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
