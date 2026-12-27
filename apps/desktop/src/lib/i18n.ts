// Les deux langues sont écrites côte à côte : une traduction ne peut pas manquer.
export type Lang = 'fr' | 'en';
let current: Lang = 'fr';

export const setLang = (l: Lang) => {
  current = l;
  document.documentElement.lang = l;
};
export const lang = () => current;
export const tr = (fr: string, en: string) => (current === 'fr' ? fr : en);

const nf = new Map<string, Intl.NumberFormat>();
export function num(v: number, digits = 0): string {
  const k = `${current}${digits}`;
  let f = nf.get(k);
  if (!f) {
    f = new Intl.NumberFormat(current, { minimumFractionDigits: digits, maximumFractionDigits: digits });
    nf.set(k, f);
  }
  return f.format(v);
}
