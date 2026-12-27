/** Réutilise les branches inchangées de l'ancien état : seuls les composants concernés se redessinent. */
export function share<T>(prev: T, next: T): T {
  if (Object.is(prev, next)) return prev;
  if (Array.isArray(prev) && Array.isArray(next)) {
    let same = prev.length === next.length;
    const out = next.map((v, i) => {
      const s = share(prev[i] as unknown, v as unknown);
      if (!Object.is(s, prev[i])) same = false;
      return s;
    });
    return same ? prev : (out as T);
  }
  if (prev && next && typeof prev === 'object' && typeof next === 'object' && !Array.isArray(prev) && !Array.isArray(next)) {
    const p = prev as Record<string, unknown>;
    const n = next as Record<string, unknown>;
    const keys = Object.keys(n);
    let same = keys.length === Object.keys(p).length;
    const out: Record<string, unknown> = {};
    for (const k of keys) {
      out[k] = share(p[k], n[k]);
      if (!Object.is(out[k], p[k]) || !(k in p)) same = false;
    }
    return same ? prev : (out as T);
  }
  return next;
}
