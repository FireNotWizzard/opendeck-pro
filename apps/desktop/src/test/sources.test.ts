import { beforeEach, describe, expect, it, vi } from 'vitest';
import { setLang } from '../lib/i18n';
import { SOURCES, canLoad, capability, loadRemote, shops, sourceName, wanted } from '../lib/sources';
import type { RemoteTrack } from '../lib/types';

const { call } = vi.hoisted(() => ({ call: vi.fn((_: Record<string, unknown>) => Promise.resolve(null)) }));
vi.mock('../lib/transport', () => ({ native: true, call, blob: vi.fn(), subscribe: vi.fn() }));
vi.stubGlobal('window', globalThis);

const track: RemoteTrack = {
  id: 'abc', title: 'Où est l’été ? & co', artist: 'Mïra/Nova', album: 'Rivages', year: 2021, genre: 'House', duration: 200, size: 1000,
  format: 'mp3', link: 'https://open.spotify.com/track/abc', cover: 'x', clip: false, local: null,
};
beforeEach(() => {
  setLang('fr');
  call.mockClear();
});

describe('sources musicales', () => {
  it('nomme chaque source, dans les deux langues', () => {
    expect(SOURCES.map(sourceName)).toEqual(['Mon serveur', 'Dossier en ligne', 'Spotify', 'Deezer', 'SoundCloud']);
    setLang('en');
    expect(SOURCES.every((s) => sourceName(s) !== '')).toBe(true);
    expect(capability('lists').text).toContain('does not allow');
  });

  it('cherche dans les boutiques sans laisser un titre casser l’adresse', () => {
    const [bandcamp, beatport, qobuz] = shops(track).map((s) => new URL(s.url));
    const words = 'Mïra/Nova Où est l’été ? & co';
    expect(bandcamp!.searchParams.get('q')).toBe(words);
    expect(beatport!.searchParams.get('q')).toBe(words);
    expect(decodeURIComponent(qobuz!.pathname)).toBe(`/fr-fr/search/tracks/${words}`);
    expect([bandcamp, beatport, qobuz].map((u) => u!.protocol)).toEqual(['https:', 'https:', 'https:']);
  });

  it('ne charge un morceau de Spotify ou de Deezer que s’il est sur l’ordinateur', () => {
    expect(canLoad(track, 'lists')).toBe(false);
    expect(canLoad(track, 'listsAndClips')).toBe(false);
    expect(canLoad(track, 'full')).toBe(true);
    expect(canLoad({ ...track, local: 4 }, 'lists')).toBe(true);
  });

  it('préfère toujours le fichier local au serveur', async () => {
    await loadRemote('server', track, 1);
    expect(call.mock.lastCall![0]).toEqual({ op: 'sourceLoad', source: 'server', track: wanted(track), deck: 1 });
    await loadRemote('server', { ...track, local: 7 }, 0);
    expect(call.mock.lastCall![0]).toMatchObject({ op: 'load', deck: 0, id: 7 });
  });

  it('n’envoie au moteur que ce qu’il attend', () => {
    expect(Object.keys(wanted(track)).sort()).toEqual(['album', 'artist', 'duration', 'format', 'genre', 'id', 'link', 'title', 'year']);
  });
});
