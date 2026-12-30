import { useEffect, useState } from 'react';
import { blob } from './transport';

type Url = Promise<string | null>;

/** Cache d'URL locales ; les plus anciennes sont libérées. */
function keeper<K extends number | string>(max: number, make: (id: K) => Url) {
  const cache = new Map<K, Url>();
  return (id: K): Url => {
    const hit = cache.get(id);
    if (hit) return hit;
    const p = make(id).catch(() => null);
    cache.set(id, p);
    if (cache.size > max) {
      const [old, url] = cache.entries().next().value ?? [];
      if (old !== undefined) cache.delete(old);
      void url?.then((u) => u && URL.revokeObjectURL(u));
    }
    return p;
  };
}
const file = async (id: number) => {
  const b = await blob({ blob: 'cover', id });
  return b && new Blob([b]);
};

/** Pochette d'une source en ligne, relayée par le cœur : la fenêtre n'a pas accès à Internet. Clé : « source référence ». */
const online = async (key: string) => {
  const i = key.indexOf(' ');
  const b = await blob({ blob: 'sourceCover', source: key.slice(0, i), reference: key.slice(i + 1) });
  return b && new Blob([b]);
};

export const blobUrl = keeper<number>(60, async (id) => {
  const b = await file(id);
  return b && URL.createObjectURL(b);
});

/** Au plus quatre lectures à la fois : un défilement rapide ne doit pas faire la queue devant les decks. */
const MAX = 4;
let running = 0;
const line: (() => void)[] = [];
async function turn<T>(f: () => Promise<T>): Promise<T> {
  if (running >= MAX) await new Promise<void>((ok) => line.push(ok));
  running++;
  try {
    return await f();
  } finally {
    running--;
    line.shift()?.();
  }
}

/** Vignette : une pochette de 3000 pixels par ligne de liste remplirait la mémoire. */
const sized = <K extends number | string>(px: number, max: number, read: (id: K) => Promise<Blob | null>) => keeper<K>(max, (id) => turn(async () => {
  const b = await read(id);
  if (!b) return null;
  const full = await createImageBitmap(b);
  const k = Math.min(1, px / Math.min(full.width, full.height));
  const c = document.createElement('canvas');
  [c.width, c.height] = [Math.max(1, Math.round(full.width * k)), Math.max(1, Math.round(full.height * k))];
  const g = c.getContext('2d');
  if (!g) return null;
  g.imageSmoothingQuality = 'high';
  g.drawImage(full, 0, 0, c.width, c.height);
  full.close();
  const small = await new Promise<Blob | null>((ok) => c.toBlob(ok, 'image/jpeg', 0.85));
  return small && URL.createObjectURL(small);
}));
const thumbUrl = sized(64, 600, file);
const cardUrl = sized(300, 200, file);
const remoteThumb = sized(64, 600, online);
const remoteCard = sized(300, 200, online);

function useUrl<K extends number | string>(id: K | null, get: (id: K) => Url, wait: number): string | null {
  const [v, setV] = useState<{ id: K; url: string | null } | null>(null);
  useEffect(() => {
    if (id === null) return;
    let live = true;
    const t = setTimeout(() => void get(id).then((url) => live && setV({ id, url })), wait);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [id, get, wait]);
  return v && v.id === id ? v.url : null;
}
export const useCover = (id: number | null) => useUrl(id, blobUrl, 0);
/** Un court délai : une ligne qui ne fait que passer pendant le défilement ne lit rien. */
export const useThumb = (id: number | null) => useUrl(id, thumbUrl, 60);
export const useCard = (id: number | null) => useUrl(id, cardUrl, 60);
export const useRemoteThumb = (source: string, reference: string) => useUrl(reference ? `${source} ${reference}` : null, remoteThumb, 60);
export const useRemoteCard = (source: string, reference: string) => useUrl(reference ? `${source} ${reference}` : null, remoteCard, 60);
