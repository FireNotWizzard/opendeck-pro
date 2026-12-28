import { existsSync, mkdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { answer, expect, row, Server, test } from './fixtures';
import { makeMusic, render, writeWav } from './music.mjs';

test('premier lancement : la musique s’ajoute depuis l’interface, tempos justes', async ({ page }) => {
  const s = new Server();
  try {
    await s.start();
    const songs = makeMusic(join(s.dir, 'ma musique'), 3, 0.5);
    await page.goto(s.url);
    const welcome = page.getByRole('dialog', { name: 'Bienvenue dans OpenDeck Pro' });
    await welcome.getByRole('button', { name: /Ajouter ma musique/ }).click();
    await answer(page, join(s.dir, 'ma musique'));
    await expect(page.getByTestId('track-count')).toContainText('3 morceaux', { timeout: 20_000 });
    await s.analysed(3);
    for (const t of await s.tracks()) {
      const want = songs.find((x) => x.title === t.title)?.bpm ?? 0;
      expect(Math.abs((t.bpm ?? 0) - want), t.title).toBeLessThan(0.5);
    }
    await page.reload();
    await expect(page.getByRole('dialog')).toHaveCount(0);
  } finally {
    await s.stop();
  }
});

test('playlist intelligente créée à la souris', async ({ app, server }) => {
  await app.getByTestId('new-smart').click();
  const m = app.getByRole('dialog');
  await m.getByLabel('Nom', { exact: true }).fill('Rapides');
  const n = (await server.tracks()).filter((t) => (t.bpm ?? 0) >= 123.5 && (t.bpm ?? 0) <= 128).length;
  await m.getByLabel('Valeur', { exact: true }).fill('123,5');
  await m.getByLabel('Valeur maximale').fill('128');
  await expect(m.getByTestId('rule-count')).toContainText(`${n} morceaux`);
  await m.getByRole('button', { name: 'Créer la playlist' }).click();
  await app.getByRole('treeitem', { name: /Rapides/ }).click();
  await expect(app.getByTestId('track-count')).toContainText(`${n} morceaux`);
});

test('recherche, note et annulation d’un filtre', async ({ app, server }) => {
  await app.getByRole('searchbox', { name: 'Rechercher' }).fill('nora');
  await expect(app.getByTestId('track-count')).toContainText('2 morceaux');
  await row(app, 'Marée basse').getByRole('button', { name: '4', exact: true }).click();
  await expect.poll(async () => (await server.tracks('Marée'))[0]?.rating).toBe(4);
  await app.getByRole('button', { name: 'Effacer' }).click();
  // D'autres parcours ajoutent des morceaux au même moteur.
  await expect(app.getByTestId('track-count')).toContainText(`${(await server.tracks()).length} morceaux`);
});

test('des métadonnées piégées restent du texte', async ({ app, server }) => {
  const dir = join(server.dir, 'pieges');
  mkdirSync(dir, { recursive: true });
  const evil = '<img src=x onerror="window.__pwned=1"><script>window.__pwned=1</script>';
  writeWav(join(dir, 'x.wav'), render({ bpm: 120, root: 57, bars: 0.12 }), { TIT2: evil, TPE1: "'; DROP TABLE tracks; --", TCON: '"><svg onload=alert(1)>' });
  await server.call('import', { paths: [join(dir, 'x.wav')] });
  await expect.poll(async () => (await server.tracks('DROP')).length).toBe(1);
  await app.getByRole('searchbox', { name: 'Rechercher' }).fill('DROP');
  await expect(app.getByTestId('track-count')).toContainText('1 morceau');
  await expect(app.getByRole('grid')).toContainText('<img src=x');
  await app.getByRole('grid').getByRole('row').first().click();
  await app.keyboard.press('Enter');
  await expect(app.locator('.deck').first()).toContainText('<img src=x');
  expect(await app.evaluate(() => (window as unknown as { __pwned?: number }).__pwned)).toBeUndefined();
  expect(await app.locator('img[src="x"], svg[onload]').count()).toBe(0);
  // La table existe toujours et le morceau se retire proprement.
  const [t] = await server.tracks('DROP');
  await server.call('eject', { deck: 0 });
  await server.call('tracksRemove', { ids: [t?.id] });
  expect(await server.tracks()).toHaveLength(6);
});

test('export rekordbox puis relecture', async ({ server }) => {
  const out = join(server.dir, 'export', 'collection');
  mkdirSync(join(server.dir, 'export'), { recursive: true });
  const r = await server.call<{ path: string }>('exportCrate', { id: null, path: out, format: 'rekordbox' });
  expect(existsSync(r.path)).toBe(true);
  expect(readFileSync(r.path, 'utf8')).toContain('Orage sec');
});
