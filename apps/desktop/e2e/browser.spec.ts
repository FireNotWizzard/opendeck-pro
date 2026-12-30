// Navigateur de l'écran Pro : listes, historique, dossiers, Automix, morceaux mis de côté, paroles.
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { deck, expect, layout, row, test } from './fixtures';

const side = (p: import('@playwright/test').Page) => p.getByRole('complementary', { name: 'Automix, infos et paroles' });

test.beforeEach(async ({ app, server }) => {
  await server.call('automixClear');
  await server.call('settings', { patch: { ui: { sidelist: [], side: 'automix', sideOpen: true, treeOpen: true, treeTab: 'lists', lyricStrip: false, karaoke: true }, automix: { repeat: false, beats: 32 } } });
  await app.reload();
  await layout(app, '2-Deck Pro');
});

test('la file Automix se remplit, se range et se règle à côté de la liste', async ({ app, server }) => {
  const am = async () => (await server.state()).app;
  await row(app, 'Verre pilé').click();
  await app.keyboard.down('Control');
  for (const t of ['Dernier métro', 'Ligne 13']) await row(app, t).click();
  await app.keyboard.up('Control');
  await row(app, 'Ligne 13').dragTo(side(app).getByText('File vide'));
  await expect(side(app).locator('[data-uid]')).toHaveCount(3);
  await side(app).getByRole('button', { name: 'Ordre' }).click();
  await app.getByRole('menuitem', { name: 'Tempo croissant' }).click();
  await expect.poll(async () => (await am()).automix.queue.map((q) => q.title)).toEqual(['Dernier métro', 'Ligne 13', 'Verre pilé']);
  await side(app).getByRole('button', { name: 'Passer' }).click();
  await expect(side(app).locator('[data-uid]').first()).toContainText('Ligne 13');
  await side(app).getByLabel('Durée de la transition').selectOption({ label: '16 mesures' });
  await side(app).getByRole('button', { name: 'Répéter la file' }).click();
  await expect.poll(async () => (await am()).settings.automix).toMatchObject({ beats: 64, repeat: true });
});

test('un morceau mis de côté revient au prochain démarrage', async ({ app }) => {
  await side(app).getByRole('tab', { name: 'Sidelist' }).click();
  await row(app, 'Marée basse').dragTo(side(app).getByTestId('sidelist'));
  await row(app, 'Orage sec').click();
  await side(app).getByRole('button', { name: 'Sélection' }).click();
  await expect(side(app).locator('.queue-row')).toHaveCount(2);
  await app.waitForTimeout(700);
  await app.reload();
  await expect(side(app).locator('.queue-row').first()).toContainText('Marée basse');
  await side(app).locator('.queue-row').first().getByRole('button', { name: 'Retirer' }).click();
  await expect(side(app).locator('.queue-row')).toHaveText([/Orage sec/]);
});

test('morceaux proches et fiche suivent le deck et la sélection', async ({ app, server }) => {
  const songs = await server.tracks();
  await server.call('load', { deck: 0, id: songs.find((t) => t.title === 'Marée basse')?.id });
  await side(app).getByRole('tab', { name: 'Proches' }).click();
  await expect(side(app).getByText('Après « Marée basse »')).toBeVisible();
  await expect(side(app).locator('.sug').first()).toBeVisible();
  await side(app).getByRole('tab', { name: 'Infos' }).click();
  await row(app, 'Ligne 13').click();
  await expect(side(app).getByLabel('Titre')).toHaveValue('Ligne 13');
  await expect(side(app).getByTestId('file-facts')).toContainText('Pas encore séparés');
  await expect(side(app).getByTestId('file-facts')).toContainText('musique');
});

test('les paroles suivent la lecture, se cliquent et passent en grand', async ({ app, server, context }) => {
  const t = (await server.tracks()).find((x) => x.title === 'Orage sec');
  if (!t) throw new Error('morceau absent');
  writeFileSync(t.path.replace(/\.\w+$/, '.lrc'), '[00:01.00]Première ligne\n[00:10.00]Deuxième ligne\n[00:20.00]Troisième ligne\n');
  await server.call('load', { deck: 0, id: t.id });
  await side(app).getByRole('tab', { name: 'Paroles' }).click();
  await expect(side(app).getByRole('button', { name: 'Première ligne' })).toBeVisible();
  await side(app).getByRole('button', { name: 'Deuxième ligne' }).click();
  await expect.poll(async () => (await server.deck(0)).position).toBeCloseTo(10, 1);
  await expect(side(app).locator('.lyrics .on')).toHaveText('Deuxième ligne');
  await side(app).getByRole('button', { name: 'Sur l’onde' }).click();
  await expect(app.getByTestId('lyric-0')).toHaveText('Deuxième ligne');
  const [big] = await Promise.all([context.waitForEvent('page'), side(app).getByRole('button', { name: 'Paroles en grand' }).click()]);
  await expect(big.getByTestId('karaoke').locator('.now')).toHaveText('Deuxième ligne');
  await expect(big.getByTestId('karaoke')).toContainText('Troisième ligne');
  await big.close();
});

test('un fichier du disque se charge sans passer par un import', async ({ app, server }) => {
  await app.getByTestId('rail-folders').click();
  await expect(app.getByText('Cet ordinateur')).toBeVisible();
  // Descendre jusqu'au dossier de test demanderait de lire tout /tmp : on l'ouvre depuis la racine, pas à pas.
  await app.locator('.folder-row', { hasText: /^\/$/ }).click();
  for (const part of join(server.dir, 'musique').split('/').filter(Boolean)) {
    await app.getByLabel('Rechercher').fill(part);
    await app.locator('.folder-row').filter({ has: app.getByText(part, { exact: true }) }).click();
  }
  await expect(app.getByTestId('folder-file')).toHaveCount(6);
  const file = app.getByTestId('folder-file').first();
  await file.hover();
  await file.getByRole('button', { name: '2' }).click();
  await expect.poll(async () => (await server.state()).app.decks[1]?.track?.path).toContain('musique');
  await expect(deck(app, 2)).toBeVisible();
});

test('l’historique montre une soirée et la transforme en playlist', async ({ app, server }) => {
  const t = (await server.tracks())[0];
  await server.call('load', { deck: 0, id: t?.id, play: true });
  await expect.poll(async () => (await server.call<{ plays: number }[]>('sessions')).some((s) => s.plays > 0), { timeout: 45_000 }).toBe(true);
  await app.getByTestId('rail-history').click();
  await app.getByRole('treeitem').first().click();
  await expect(app.locator('.session .plays li').first()).toContainText(t?.title ?? '');
  await app.getByRole('button', { name: 'En faire une playlist' }).click();
  await app.getByRole('tab', { name: 'Listes', exact: true }).click();
  await expect.poll(async () => (await server.call<{ count: number }[]>('crates')).length).toBeGreaterThan(0);
  for (const c of await server.call<{ id: number }[]>('crates')) await server.call('crateDelete', { id: c.id });
});
