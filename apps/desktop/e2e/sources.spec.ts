import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { join } from 'node:path';
import type { Listing, SourceInfo } from '../src/lib/types';
import { answer, deck, expect, row, test } from './fixtures';

const SHOTS = process.env.SHOTS;

test('serveur personnel : relier, jouer en flux, copier', async ({ app, server }) => {
  const before = (await server.tracks()).map((t) => t.id);
  const song = { id: 's1', title: 'Contre-jour', artist: 'Nora Vell', album: 'Rives', year: 2021, genre: 'House', duration: 12, size: 1, suffix: 'wav', isDir: false };
  const audio = readFileSync(server.songs[1]?.path ?? '');
  const asked: string[] = [];
  // Le strict nécessaire de l'API Subsonic, telle que Navidrome la sert.
  const remote = createServer((q, r) => {
    const path = new URL(q.url ?? '/', 'http://x').pathname;
    asked.push(q.url ?? '');
    if (path.includes('download')) return void r.setHeader('content-type', 'audio/wav').end(audio);
    const body = path.includes('search3') ? { searchResult3: { song: [song] } }
      : path.includes('getAlbumList2') ? { albumList2: { album: [{ id: 'a1', name: 'Rives', artist: 'Nora Vell', year: 2021, songCount: 1 }] } }
        : path.includes('getAlbum') ? { album: { song: [song] } } : {};
    r.setHeader('content-type', 'application/json').end(JSON.stringify({ 'subsonic-response': { status: 'ok', version: '1.16.1', ...body } }));
  });
  await new Promise<void>((ok) => remote.listen(0, '127.0.0.1', ok));
  try {
    await app.getByRole('treeitem', { name: 'Toutes les sources' }).click();
    if (SHOTS) await app.screenshot({ path: join(SHOTS, 'hub.png') });
    await app.getByTestId('connect-server').click();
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
    await app.getByRole('button', { name: /^Rives/ }).click();
    await expect(app.getByText('0 sur 1 dans votre bibliothèque')).toBeVisible();
    if (SHOTS) await app.screenshot({ path: join(SHOTS, 'album.png') });
    // Chargé depuis le serveur : le deck joue, et le morceau devient un morceau comme les autres.
    await app.getByRole('button', { name: 'Charger', exact: true }).click();
    await expect(deck(app, 1)).toContainText('Contre-jour');
    await expect(app.getByText('Local OK')).toBeVisible();
    await server.call('engine', { cmds: [{ target: 'deck', deck: 0, cmd: { t: 'play' } }] });
    await expect.poll(async () => (await server.deck(0)).position).toBeGreaterThan(0.3);
    await expect.poll(async () => (await server.deck(0)).bpm).toBeGreaterThan(60);

    await app.getByRole('searchbox', { name: 'Rechercher' }).fill('contre');
    await app.getByRole('button', { name: 'Copier sur cet ordinateur' }).click();
    await expect.poll(async () => (await server.tracks('Néon')).length).toBeGreaterThan(1);
    // Le mot de passe ne voyage jamais en clair.
    expect(asked.join('\n')).not.toContain('secret-de-test');
  } finally {
    // Les parcours suivants partagent ce moteur : la copie s'appelle comme l'original et les gênerait.
    const known = new Set(before);
    await server.call('tracksRemove', { ids: (await server.tracks()).map((t) => t.id).filter((id) => !known.has(id)) });
    await server.call('settings', { patch: { server: { kind: 'off', url: '', user: '' } } });
    await server.call('secretSet', { name: 'server', value: '' });
    remote.closeAllConnections();
    remote.close();
  }
});

test('Spotify : assistant en trois étapes, puis playlist rapprochée des fichiers', async ({ app, server }) => {
  const mine = (await server.tracks('Marée')).find((t) => t.title === 'Marée basse');
  expect(mine).toBeDefined();
  let ready = false;
  const link = 'https://open.spotify.com/track/1';
  const track = (id: string, title: string, artist: string, local: number | null) => ({ id, title, artist, album: 'Rives', year: 2021, genre: '', duration: 201, size: null, format: '', link, cover: '', clip: false, local });
  const home: Listing = { tracks: [], next: null, lists: [
    { id: 'liked', kind: 'likes', title: 'Titres likés', artist: '', year: null, tracks: 312, link: 'https://open.spotify.com/collection/tracks', cover: '', synced: null },
    { id: 'pl', kind: 'playlist', title: 'Samedi soir', artist: 'DJ', year: null, tracks: 3, link: 'https://open.spotify.com/playlist/1', cover: '', synced: null },
  ] };
  const inside: Listing = { lists: [], next: null, tracks: [track('1', 'Marée basse', 'Nora Vell', mine?.id ?? 0), track('2', 'Lagon', 'Zoé Marin', null), track('3', 'Grand large', 'Ida Roche', null)] };
  // Seules les réponses de Spotify sont fausses ; tout le reste passe par le vrai cœur.
  await app.route('**/api/call', async (r) => {
    const q = r.request().postDataJSON() as { op: string; source?: string; list?: string | null };
    if (q.op === 'sources' && ready) {
      const v = (await (await r.fetch()).json()) as SourceInfo[];
      return r.fulfill({ json: v.map((s) => (s.id === 'spotify' ? { ...s, ready, account: 'DJ Milieu' } : s)) });
    }
    if (q.op === 'sourceBrowse') return r.fulfill({ json: q.list ? inside : home });
    return r.fallback();
  });
  await app.getByRole('treeitem', { name: 'Toutes les sources' }).click();
  await app.getByTestId('connect-spotify').click();
  await expect(app.getByText('http://127.0.0.1:18457/callback')).toBeVisible();
  await expect(app.getByRole('button', { name: 'Se connecter' })).toBeDisabled();
  await app.getByLabel('Client ID').fill('abc123');
  await app.getByLabel('Client ID').press('Enter');
  await expect(app.getByRole('button', { name: 'Se connecter' })).toBeEnabled();
  if (SHOTS) await app.screenshot({ path: join(SHOTS, 'assistant.png') });
  ready = true;
  await server.call('settings', { patch: { sources: { spotifyClient: 'abc124' } } });
  await expect(app.getByText('Connecté en tant que DJ Milieu').first()).toBeVisible();
  await app.keyboard.press('Escape');

  try {
    await app.getByRole('treeitem', { name: 'Spotify' }).click();
    await app.getByRole('button', { name: /^Samedi soir/ }).click();
    await expect(app.getByText('Local OK')).toHaveCount(1);
    await expect(app.getByText('Manquant', { exact: true })).toHaveCount(2);
    if (SHOTS) await app.screenshot({ path: join(SHOTS, 'spotify.png') });
    // Un seul morceau se charge : celui dont le fichier est ici.
    await expect(app.getByRole('button', { name: 'Charger', exact: true })).toHaveCount(1);
    await app.getByRole('button', { name: 'Charger', exact: true }).click();
    await expect(deck(app, 1)).toContainText('Marée basse');
    await app.getByRole('button', { name: 'Acheter les manquants' }).click();
    await app.getByRole('treeitem', { name: 'Liste d’achats' }).click();
    await expect(app.getByText('Grand large')).toBeVisible();
    await expect(app.getByRole('button', { name: 'Beatport' })).toHaveCount(2);
    if (SHOTS) await app.screenshot({ path: join(SHOTS, 'achats.png') });
    await app.getByRole('button', { name: 'Retirer Lagon' }).click();
    await expect(app.getByRole('button', { name: 'Beatport' })).toHaveCount(1);
    const out = join(server.dir, 'achats.csv');
    await app.getByRole('button', { name: 'CSV' }).click();
    await answer(app, out);
    await expect.poll(() => (existsSync(out) ? readFileSync(out, 'utf8') : '')).toContain('Grand large');

    // Une liste venue d'un fichier suit le même chemin.
    const list = join(server.dir, 'Vacances.csv');
    writeFileSync(list, 'Track Name,Artist Name(s)\nMarée basse,Nora Vell\nInconnue,Personne\n');
    await app.getByRole('button', { name: 'Importer une liste' }).click();
    await answer(app, list);
    await expect(app.getByText('1 morceaux trouvés chez vous sur 2')).toBeVisible();
    await app.getByRole('treeitem', { name: /^Vacances/ }).click();
    await expect(row(app, 'Marée basse')).toBeVisible();
  } finally {
    const crate = (await server.call<{ id: number; name: string }[]>('crates')).find((c) => c.name === 'Vacances');
    if (crate) await server.call('crateDelete', { id: crate.id });
    await server.call('wantedRemove', { ids: (await server.call<{ id: number }[]>('wanted')).map((w) => w.id) });
    await server.call('settings', { patch: { sources: { spotifyClient: '' } } });
  }
});
