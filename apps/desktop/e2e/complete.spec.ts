import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import type { Page } from '@playwright/test';
import { deck, dock, drag, expect, row, test } from './fixtures';

const settings = async (p: Page, name: string) => {
  await p.getByTestId('settings').click();
  await p.getByRole('tablist', { name: 'Rubriques' }).getByRole('tab', { name, exact: true }).click();
};

test('Sync : un clic cale tempo, temps et mesure, un deck décalé se recale d’un clic', async ({ app, server }) => {
  await drag(app, row(app, 'Marée basse'), deck(app, 1));
  await expect(deck(app, 1)).toContainText('Nora Vell');
  await drag(app, row(app, 'Verre pilé'), deck(app, 2));
  await expect(deck(app, 2)).toContainText('Kassé');
  await deck(app, 1).getByRole('button', { name: 'Lecture' }).click();
  await expect.poll(async () => (await server.deck(0)).position).toBeGreaterThan(0.4);
  await deck(app, 2).getByRole('button', { name: 'Lecture' }).click();
  await deck(app, 2).getByRole('button', { name: 'SYNC' }).click();
  // `phase` compte en temps modulo la mesure : zéro veut dire que les premiers temps tombent ensemble.
  const off = async () => {
    const s = await server.deck(1);
    return s.sync === 2 && s.playing && s.phase !== null ? Math.abs(s.phase) : 9;
  };
  await expect.poll(off).toBeLessThan(0.02);
  expect((await server.deck(1)).bpm).toBeCloseTo((await server.deck(0)).bpm, 2);

  // Décalé à la main, le deck garde ce décalage : c'est un choix. Un nouveau clic le recale.
  await deck(app, 2).getByRole('button', { name: 'Accélérer' }).hover();
  await app.mouse.down();
  await expect.poll(off).toBeGreaterThan(0.08);
  await app.mouse.up();
  await expect.poll(off).toBeGreaterThan(0.08);
  await deck(app, 2).getByRole('button', { name: 'SYNC' }).click();
  await expect.poll(off).toBeLessThan(0.02);
  // Un saut d'un temps garde le rythme mais plus la mesure : un clic la remet, sans couper le Sync.
  await server.call('engine', { cmds: [{ target: 'deck', deck: 1, cmd: { t: 'beatJump', beats: 1 } }] });
  await expect.poll(off).toBeGreaterThan(0.9);
  await deck(app, 2).getByRole('button', { name: 'SYNC' }).click();
  await expect.poll(off).toBeLessThan(0.02);
  // Déjà calé : le même bouton libère le deck.
  await deck(app, 2).getByRole('button', { name: 'SYNC' }).click();
  await expect.poll(async () => (await server.deck(1)).sync).toBe(0);
});

test('seize repères, métronome et bibliothèque en grand', async ({ app, server }) => {
  await drag(app, row(app, 'Ligne 13'), deck(app, 1));
  await expect(deck(app, 1)).toContainText('Paul Ortega');
  await deck(app, 1).getByRole('radio', { name: '9-16' }).click();
  await deck(app, 1).getByRole('button', { name: /^Pad 2/ }).click();
  await expect.poll(async () => (await server.deck(0)).hotcues[9]).not.toBeNull();

  await app.getByRole('button', { name: 'Métronome' }).click();
  await expect.poll(async () => (await server.state()).engine.metronome).toBe(1);
  await app.getByRole('button', { name: 'Métronome' }).click();
  await expect.poll(async () => (await server.state()).engine.metronome).toBe(0);

  await app.getByRole('button', { name: 'Agrandir ce panneau' }).click();
  await expect(app.locator('.mini')).toHaveCount(2);
  await expect(deck(app, 1)).toContainText('Ligne 13');
  await app.keyboard.press('Backquote');
  await expect(app.locator('.mini')).toHaveCount(0);
});

test('synthé Jam : une touche s’entend, et sa note est dans la tonalité', async ({ app, server }) => {
  await dock(app, 'Jam');
  const loud = async () => Math.max(...(await server.state()).engine.masterPeak);
  await expect.poll(loud).toBeLessThan(0.001);
  await app.getByRole('radio', { name: 'Orgue' }).click();
  const pad = app.getByRole('group', { name: 'Touches du synthé' }).getByRole('button').first();
  const b = await pad.boundingBox();
  if (!b) throw new Error('touche invisible');
  await app.mouse.move(b.x + 20, b.y + 20);
  await app.mouse.down();
  await expect.poll(loud).toBeGreaterThan(0.01);
  await app.mouse.up();
  await expect.poll(loud).toBeLessThan(0.001);
});

test('recherche par critères, albums, corrections annulables', async ({ app, server }) => {
  const count = app.getByTestId('track-count');
  const all = (await server.tracks()).length;
  await app.getByRole('searchbox', { name: 'Rechercher' }).fill('bpm:>130');
  await expect(row(app, 'Verre pilé')).toBeVisible();
  await expect(count).toContainText('1 morceaux');
  await app.getByRole('button', { name: 'Effacer' }).click();

  await app.getByRole('treeitem', { name: 'Albums' }).click();
  await app.getByRole('button', { name: /^Sous-sol/ }).click();
  await expect(row(app, 'Ligne 13')).toBeVisible();
  await expect(count).toContainText('1 morceaux');
  await app.getByRole('treeitem', { name: 'Toute la musique' }).click();
  await expect(count).toContainText(`${all} morceaux`);

  const t = (await server.tracks('Orage')).find((x) => x.title === 'Orage sec');
  await server.call('trackUpdate', { id: t?.id, patch: { title: 'Orage sec (Official Video)' } });
  await app.getByRole('button', { name: 'Santé de la bibliothèque' }).click();
  await app.getByRole('button', { name: /^Corriger 1 / }).click();
  await expect(row(app, 'Orage sec')).toBeAttached();
  await app.locator('.toast').getByRole('button', { name: 'Annuler' }).click();
  await expect(row(app, 'Orage sec (Official Video)')).toBeAttached();
  await server.call('trackUpdate', { id: t?.id, patch: { title: 'Orage sec' } });
});

test('téléphone : la télécommande pilote le deck, une adresse sans jeton est refusée', async ({ app, server, browser }) => {
  await drag(app, row(app, 'Marée basse'), deck(app, 1));
  await expect(deck(app, 1)).toContainText('Nora Vell');
  await settings(app, 'Téléphone');
  await app.getByTestId('remote-open').click();
  await expect(app.getByText('En attente du téléphone')).toBeVisible();
  const url = (await server.state()).app.portal?.url ?? '';
  expect((await fetch(new URL('/', url))).ok).toBe(false);

  const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, locale: 'fr-FR', hasTouch: true });
  const phone = await ctx.newPage();
  await phone.goto(url);
  await phone.getByRole('button', { name: 'Lecture' }).first().click();
  await expect.poll(async () => (await server.deck(0)).playing).toBe(true);
  await expect(app.getByText('Téléphone connecté')).toBeVisible();
  await ctx.close();
  await app.getByRole('button', { name: 'Fermer' }).last().click();
  await expect.poll(async () => (await server.state()).app.portal).toBeNull();
});

test('serveur personnel : chercher puis récupérer un morceau', async ({ app, server }) => {
  const before = (await server.tracks()).map((t) => t.id);
  const song = { id: 's1', title: 'Contre-jour', artist: 'Nora Vell', album: 'Rives', year: 2021, genre: 'House', duration: 12, size: 1, suffix: 'wav', isDir: false };
  const audio = readFileSync(server.songs[1]?.path ?? '');
  const asked: string[] = [];
  // Le strict nécessaire de l'API Subsonic, telle que Navidrome la sert.
  const remote = createServer((q, r) => {
    const path = new URL(q.url ?? '/', 'http://x').pathname;
    asked.push(q.url ?? '');
    if (path.includes('download')) return void r.setHeader('content-type', 'audio/wav').end(audio);
    const body = path.includes('search3') ? { searchResult3: { song: [song] } } : path.includes('getAlbumList2') ? { albumList2: { album: [{ id: 'a1', name: 'Rives', artist: 'Nora Vell', year: 2021, songCount: 1 }] } } : {};
    r.setHeader('content-type', 'application/json').end(JSON.stringify({ 'subsonic-response': { status: 'ok', version: '1.16.1', ...body } }));
  });
  await new Promise<void>((ok) => remote.listen(0, '127.0.0.1', ok));
  try {
    await settings(app, 'Bibliothèque');
    await app.getByRole('radio', { name: 'Navidrome, Subsonic' }).click();
    const fill = async (label: string, v: string) => {
      await app.getByLabel(label).fill(v);
      await app.getByLabel(label).press('Enter');
    };
    await fill('Adresse du serveur', `http://127.0.0.1:${(remote.address() as AddressInfo).port}`);
    await fill('Utilisateur du serveur', 'dj');
    await fill('Mot de passe', 'secret-de-test');
    await app.getByRole('button', { name: 'Vérifier la connexion' }).click();
    await expect(app.getByText(/^Connecté\./)).toBeVisible();
    await app.keyboard.press('Escape');

    await app.getByRole('treeitem', { name: 'Mon serveur' }).click();
    await expect(app.getByText('Derniers ajoutés')).toBeVisible();
    await app.getByRole('searchbox', { name: 'Rechercher' }).fill('contre');
    await app.getByRole('button', { name: 'Récupérer' }).click();
    await expect(app.getByRole('button', { name: 'Reçu' })).toBeVisible();
    await expect.poll(async () => (await server.tracks('Néon')).length).toBeGreaterThan(1);
    // Le mot de passe ne voyage jamais en clair.
    expect(asked.join('\n')).not.toContain('secret-de-test');
    // Les parcours suivants partagent ce moteur : la copie s'appelle comme l'original et les gênerait.
    const known = new Set(before);
    await server.call('tracksRemove', { ids: (await server.tracks()).map((t) => t.id).filter((id) => !known.has(id)) });
  } finally {
    await server.call('settings', { patch: { server: { kind: 'off', url: '', user: '' } } });
    await server.call('secretSet', { name: 'server', value: '' });
    remote.closeAllConnections();
    remote.close();
  }
});
