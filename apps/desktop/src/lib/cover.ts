import { useEffect, useState } from 'react';
import { blob } from './transport';

const cache = new Map<number, Promise<string | null>>();

/** Pochette en URL locale ; les plus anciennes sont libérées. */
export function blobUrl(id: number): Promise<string | null> {
  const hit = cache.get(id);
  if (hit) return hit;
  const p = blob({ blob: 'cover', id }).then((b) => (b ? URL.createObjectURL(new Blob([b])) : null)).catch(() => null);
  cache.set(id, p);
  if (cache.size > 200) {
    const [old, url] = cache.entries().next().value ?? [];
    if (old !== undefined) cache.delete(old);
    void url?.then((u) => u && URL.revokeObjectURL(u));
  }
  return p;
}

export function useCover(id: number | null): string | null {
  const [v, setV] = useState<{ id: number; url: string | null } | null>(null);
  useEffect(() => {
    if (id === null) return;
    let live = true;
    void blobUrl(id).then((url) => live && setV({ id, url }));
    return () => {
      live = false;
    };
  }, [id]);
  return v && v.id === id ? v.url : null;
}
