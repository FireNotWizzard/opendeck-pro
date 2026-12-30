import { num, tr } from './i18n';

export const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** `3:07` ou `1:02:09` ; avec `tenths`, `3:07.4`. */
export function time(sec: number, tenths = false): string {
  if (!Number.isFinite(sec)) return '--:--';
  const neg = sec < 0;
  // Tronqué, jamais arrondi : un compteur ne doit pas annoncer une seconde qui n'est pas atteinte.
  const t = Math.floor(Math.abs(sec) * 10 + 1e-6);
  const s = Math.floor(t / 10);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const two = (n: number) => String(n).padStart(2, '0');
  const base = h ? `${h}:${two(m)}:${two(s % 60)}` : `${m}:${two(s % 60)}`;
  return `${neg ? '-' : ''}${base}${tenths ? `.${t % 10}` : ''}`;
}

export function duration(sec: number): string {
  const all = Math.round(sec / 60);
  const [h, m] = [Math.floor(all / 60), all % 60];
  return h ? tr(`${h} h ${String(m).padStart(2, '0')}`, `${h} h ${String(m).padStart(2, '0')} m`) : `${m} min`;
}

export const bpm = (v: number | null | undefined, d = 1) => (v ? num(v, d) : '');
export const percent = (v: number, d = 0) => `${num(v * 100, d)} %`;

export function bytes(n: number): string {
  const u = [tr('o', 'B'), tr('Ko', 'KB'), tr('Mo', 'MB'), tr('Go', 'GB'), tr('To', 'TB')];
  let i = 0;
  while (n >= 1024 && i < u.length - 1) {
    n /= 1024;
    i++;
  }
  return `${num(n, i < 2 ? 0 : 1)} ${u[i]}`;
}

export function beats(b: number): string {
  return b >= 1 ? String(b) : `1/${Math.round(1 / b)}`;
}

export function date(sec: number | null): string {
  if (!sec) return '';
  return new Date(sec * 1000).toLocaleDateString(document.documentElement.lang, { day: '2-digit', month: '2-digit', year: '2-digit' });
}

export function dateTime(sec: number): string {
  return new Date(sec * 1000).toLocaleString(document.documentElement.lang, { dateStyle: 'medium', timeStyle: 'short' });
}

export const fileName = (p: string) => p.split(/[\\/]/).pop() ?? p;

export const db = (v: number, d = 1) => (v <= -90 ? '-∞ dB' : `${v > 0 ? '+' : ''}${num(v, d)} dB`);
export const linToDb = (v: number) => (v > 1e-5 ? 20 * Math.log10(v) : -100);

/** Bouton d'égaliseur 0..1 (0 = coupé, 0,5 = neutre, 1 = +6 dB) vers gain ; même courbe que `fx::iso_gain`. */
export const eqGain = (v: number) => (v <= 0.5 ? (v * 2) ** 2 : 1 + (v - 0.5) * 2);
export const eqKnob = (g: number) => (g <= 1 ? Math.sqrt(Math.max(0, g)) * 0.5 : 0.5 + (g - 1) * 0.5);
/** Heure du mur, « 21:07 ». */
export const clock = (ms: number) => new Date(ms).toLocaleTimeString('fr-FR', { hour: '2-digit', minute: '2-digit' });
