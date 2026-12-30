// Sources musicales : noms, capacités affichées, boutiques et chargement d'un morceau en ligne.
import { useEffect, useState } from 'react';
import { useAsync } from './hooks';
import { lang, tr } from './i18n';
import { load, onEvent, run, useSettings, useStore } from './store';
import { call } from './transport';
import type { Capability, RemoteList, RemoteTrack, SourceId, SourceInfo } from './types';

export const SOURCES: SourceId[] = ['server', 'webdav', 'spotify', 'deezer', 'soundcloud'];
export const sourceName = (id: string): string =>
  ({ server: tr('Mon serveur', 'My server'), webdav: tr('Dossier en ligne', 'Online folder'), spotify: 'Spotify', deezer: 'Deezer', soundcloud: 'SoundCloud' })[id] ?? '';

/** Ce que la source permet vraiment, en deux mots puis en une phrase. */
export const capability = (c: Capability | 'local'): { label: string; text: string } =>
  ({
    local: { label: tr('Local complet', 'Fully local'), text: tr('Les fichiers sont sur cet ordinateur : toutes les fonctions, même hors ligne.', 'Files are on this computer: every feature, even offline.') },
    full: { label: tr('Streaming complet', 'Full streaming'), text: tr('Vos propres fichiers, dans leur qualité d’origine : repères, grille, stems et Automix compris.', 'Your own files in original quality: cues, grid, stems and Automix included.') },
    lists: { label: 'Playlists + match local', text: tr('Vos playlists retrouvent vos fichiers. Ce service interdit de mixer ses morceaux.', 'Your playlists find your files. This service does not allow mixing its tracks.') },
    listsAndClips: { label: tr('Playlists + match local + extraits', 'Playlists + match local + clips'), text: tr('Vos playlists retrouvent vos fichiers, avec un extrait de 30 secondes au casque.', 'Your playlists find your files, with a 30-second clip in your headphones.') },
  })[c];

export const listTitle = (l: RemoteList) => l.title || tr('Favoris', 'Favourites');

export interface Shop {
  name: string;
  url: string;
}
/** Pages de recherche des boutiques qui vendent des fichiers à garder. */
export function shops(t: { title: string; artist: string }): Shop[] {
  const q = encodeURIComponent(`${t.artist} ${t.title}`.trim());
  return [
    { name: 'Bandcamp', url: `https://bandcamp.com/search?q=${q}&item_type=t` },
    { name: 'Beatport', url: `https://www.beatport.com/search/tracks?q=${q}` },
    { name: 'Qobuz', url: `https://www.qobuz.com/${lang() === 'fr' ? 'fr-fr' : 'gb-en'}/search/tracks/${q}` },
  ];
}
export const openLink = (url: string) => run({ op: 'openLink', url });

/** Ce que le cœur attend d'un morceau affiché : le reste ne lui est pas renvoyé. */
export const wanted = ({ id, title, artist, album, genre, year, duration, format, link }: RemoteTrack) => ({ id, title, artist, album, genre, year, duration, format, link });

export const canLoad = (t: RemoteTrack, c: Capability) => t.local !== null || c === 'full';
export function loadRemote(source: SourceId, t: RemoteTrack, deck: number): Promise<unknown> {
  if (t.local !== null) return load(deck, t.local);
  useStore.setState({ focusDeck: deck });
  return run({ op: 'sourceLoad', source, track: wanted(t), deck });
}

/** État des sources, relu quand un réglage ou une connexion change. Aucun appel réseau. */
export function useSources(): SourceInfo[] {
  const key = useSettings((s) => JSON.stringify([s.sources, s.server, s.lang]));
  const library = useStore((s) => s.library);
  const [n, setN] = useState(0);
  useEffect(() => onEvent('job', (e) => {
    if (e.job.kind === 'source' && e.job.state !== 'running') setN((x) => x + 1);
  }), []);
  const [v] = useAsync(() => call<SourceInfo[]>({ op: 'sources' }), [key, library, n]);
  return v ?? [];
}
