// Paroles d'un morceau, lues une fois puis partagées entre le panneau, la forme d'onde et les visuels.
import { useEffect, useState } from 'react';
import { create } from 'zustand';
import { fail } from './overlay';
import { useSettings } from './store';
import { call } from './transport';
import type { LyricLine, Lyrics } from './types';

const useCache = create<{ byId: Record<number, Lyrics> }>(() => ({ byId: {} }));
const keep = (id: number, l: Lyrics) => useCache.setState((s) => ({ byId: { ...Object.fromEntries(Object.entries(s.byId).slice(-20)), [id]: l } }));

/** `find` cherche sur internet, seulement quand on le demande. */
export function useLyrics(id: number | null): { lyrics: Lyrics | null; find: () => Promise<void>; busy: boolean } {
  const online = useSettings((s) => s.library.lyricsOnline);
  const lyrics = useCache((s) => (id === null ? null : (s.byId[id] ?? null)));
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (id === null) return;
    const had = useCache.getState().byId[id];
    if (had && (had.source !== '' || !online)) return;
    // Sans réseau, l'absence de paroles n'est pas une panne à signaler en plein set.
    call<Lyrics>({ op: 'lyrics', id }).then((l) => keep(id, l)).catch(() => keep(id, { source: '', synced: false, lines: [] }));
  }, [id, online]);
  const find = async () => {
    if (id === null) return;
    setBusy(true);
    await call<Lyrics>({ op: 'lyrics', id, online: true }).then((l) => keep(id, l)).catch(fail);
    setBusy(false);
  };
  return { lyrics, find, busy };
}

/** Numéro de la ligne chantée à la seconde `at`, -1 avant la première. */
export function lineAt(lines: LyricLine[], at: number): number {
  let [a, b] = [0, lines.length];
  while (a < b) {
    const m = (a + b) >> 1;
    if ((lines[m]?.t ?? Infinity) <= at) a = m + 1;
    else b = m;
  }
  return a - 1;
}
