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
  // Deux appuis à moins de 8 ms sont un doublon du contrôleur, pas un doigt : ils sont filtrés.
  await app.waitForTimeout(30);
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
  expect(v).toHaveProperty('engine.triggerPeakMs');
  expect(v).toHaveProperty('controllerTraffic.dropped', 0);
  for (const leak of [server.dir, 'musique', 'Marée', 'Nora']) expect(text).not.toContain(leak);
});

test('les mesures en direct suivent tous les écrans et comptent les messages MIDI', async ({ app, server }) => {
  const name = 'DJControl Inpulse 200 Mk2';
  await server.call('hwPlug', { name });
  await expect.poll(async () => (await server.state()).app.hardware.devices.find((d) => d.name === name)?.connected).toBe(true);
  await layout(app, 'Diagnostic');
  await app.getByText('Garder les mesures en bas').click();
  await layout(app, '2-Deck Pro');
  const bar = app.getByTestId('live-meters');
  await expect(bar).toContainText('Latence audio');
  await expect(bar).toContainText('trames');
  // Le filtre du deck 1 bouge pendant deux secondes : la bande donne le débit, et rien ne se perd.
  const seen: number[] = [];
  for (let i = 0; i < 40; i++) {
    await server.call('hwMidi', { bytes: Array.from({ length: 10 }, (_, k) => [0xb1, 1, (i * 10 + k) % 128]) });
    seen.push(Number(/([\d\s]+) msg\/s/.exec(await app.getByTestId('meters-midi').innerText())?.[1]?.replace(/\s/g, '')));
    await app.waitForTimeout(50);
  }
  expect(Math.max(...seen)).toBeGreaterThan(50);
  await expect(app.getByTestId('meters-midi')).toContainText('0 perdu');
  await server.call('hwMidi', { bytes: [[0xb1, 1, 64]] });
  await app.getByRole('button', { name: 'Cacher les mesures' }).click();
  await expect(bar).toBeHidden();
  await server.call('hwPlug', { name: null });
});

test('le serveur local refuse les autres sites', async ({ server }) => {
  const post = (headers: Record<string, string>) => fetch(`${server.url}/api/call`, { method: 'POST', headers, body: '{"op":"state"}' });
  expect((await post({ 'Content-Type': 'application/json' })).status).toBe(200);
  expect((await post({ 'Content-Type': 'application/json', Origin: 'https://exemple.test' })).status).toBe(403);
  expect((await post({ 'Content-Type': 'text/plain' })).status).toBe(415);
});

test('Inpulse 200 MK2 : flèches, moniteur et test des boutons et des voyants', async ({ app, server }) => {
  const name = 'DJControl Inpulse 200 Mk2';
  const midi = (...bytes: [number, number, number][]) => server.call<number[][]>('hwMidi', { bytes });
  await server.call('hwPlug', { name });
  await expect.poll(async () => (await server.state()).app.hardware.devices.find((d) => d.name === name)?.support).toBe('builtin');

  // Deux morceaux au tempo différent, le premier joue : le deck 2 montre quoi faire.
  const [a, b] = await server.tracks();
  await server.call('load', { deck: 0, id: a?.id });
  await server.call('load', { deck: 1, id: b?.id });
  await midi([0x91, 7, 127], [0x91, 7, 0]);
  await expect(deck(app, 1)).toContainText('MASTER');
  await expect(app.getByTestId('guide-1')).toBeVisible();
  await expect(app.getByTestId('guide-1')).toHaveAttribute('aria-label', /Ralentir|Accélérer/);
  await app.screenshot({ path: 'test-results/guide.png' });
  // Le bouton du contrôleur coupe le guide partout.
  await midi([0x90, 1, 127], [0x90, 1, 0]);
  await expect(app.getByTestId('guide-1')).toBeHidden();
  await app.getByTestId('guide-toggle').click();
  await expect(app.getByTestId('guide-1')).toBeVisible();
  // Les boutons de mode du contrôleur changent les pads affichés.
  await midi([0x92, 0x11, 127], [0x92, 0x11, 0]);
  await expect(deck(app, 2).getByRole('button', { name: /^Pad 1 Echo/ })).toBeVisible();
  await midi([0x91, 7, 127], [0x91, 7, 0]);

  await layout(app, 'Diagnostic');
  await app.getByText('Moniteur MIDI en direct').click();
  const live = app.getByTestId('midi-monitor');
  for (let v = 0; v < 128; v++) await midi([0xb1, 0, v], [0xb1, 32, v]);
  await expect(live).toContainText('B1 00 7F');
  await expect(live.locator('tr', { hasText: 'Volume' })).toContainText('100,0 %100,0 %suit');
  await expect(live.locator('.midi-stats')).toContainText('0perdus');

  await app.getByRole('button', { name: 'Tester les boutons et les voyants' }).click();
  const bench = app.getByTestId('bench');
  const line = (text: string) => bench.locator('.bench-row', { hasText: text }).first();
  await expect(line('Deck 1 · CUE')).not.toHaveClass(/ok/);
  await midi([0x91, 6, 127], [0x91, 6, 0]);
  await expect(line('Deck 1 · CUE')).toHaveClass(/ok/);
  // Un numéro qui diffère se corrige en montrant le bon bouton.
  await line('Deck 1 · CUE').getByRole('button', { name: 'Corriger' }).click();
  await expect(bench).toContainText('actionnez la bonne commande');
  await expect.poll(async () => {
    await midi([0x91, 0x40, 127], [0x91, 0x40, 0]);
    return (await server.state()).app.settings.profiles[0]?.bindings.some((x) => x.action === 'cue' && x.deck === 0 && 'number' in x.source && x.source.number === 0x40);
  }).toBe(true);
  // Un voyant s'allume à la demande.
  await midi();
  await bench.getByRole('button', { name: 'Allumer Deck 1 · Flèche ralentir' }).first().click();
  await expect.poll(async () => (await midi()).some((m) => m[0] === 0x91 && m[1] === 0x1e && m[2] === 127)).toBe(true);
  await app.screenshot({ path: 'test-results/bench.png' });
  await bench.getByRole('button', { name: 'Fermer' }).click();
  await server.call('hwPlug', { name: null });
  await server.call('settings', { patch: { profiles: [] } });
});
