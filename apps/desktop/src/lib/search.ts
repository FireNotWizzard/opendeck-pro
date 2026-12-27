const flat = (s: string) => s.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase();

/** Note une correspondance : tous les mots doivent y être, le début d'un mot vaut plus. */
export function rank(text: string, query: string): number {
  const t = flat(text);
  let score = 0;
  for (const w of flat(query).split(/\s+/).filter(Boolean)) {
    const i = t.indexOf(w);
    if (i < 0) return 0;
    score += i === 0 ? 4 : /\W/.test(t[i - 1] ?? '') ? 3 : 1;
  }
  return score || 1;
}
