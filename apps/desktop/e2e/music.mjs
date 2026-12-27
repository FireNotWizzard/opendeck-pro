// Morceaux de synthèse pour les tests et les captures : aucun fichier audio n'est livré avec le projet.
import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const SR = 44100;
/** Intro, montée, drop, pause, drop, outro ; en mesures de quatre temps. */
const PARTS = [['intro', 8], ['verse', 8], ['build', 8], ['drop', 16], ['break', 8], ['drop', 16], ['outro', 8]];

function id3(tags) {
  const frames = Object.entries(tags).map(([id, text]) => {
    const body = Buffer.concat([Buffer.from([3]), Buffer.from(text, 'utf8')]);
    const h = Buffer.alloc(10);
    h.write(id, 0, 'latin1');
    h.writeUInt32BE(body.length, 4);
    return Buffer.concat([h, body]);
  });
  const body = Buffer.concat(frames);
  const h = Buffer.from([0x49, 0x44, 0x33, 3, 0, 0, 0, 0, 0, 0]);
  for (let i = 0; i < 4; i++) h[6 + i] = (body.length >> (7 * (3 - i))) & 127;
  return Buffer.concat([h, body]);
}

export function render({ bpm, root, bars = 1, seed = 1, minor = true }) {
  const beat = 60 / bpm;
  const parts = PARTS.map(([k, n]) => [k, Math.max(1, Math.round(n * bars))]);
  const total = parts.reduce((s, p) => s + p[1], 0) * 4;
  const n = Math.ceil(total * beat * SR);
  const L = new Float32Array(n);
  const R = new Float32Array(n);
  let s = seed * 7919 + 1;
  const rnd = () => ((s = (s * 16807) % 2147483647) / 2147483647) * 2 - 1;
  const hz = (m) => 440 * 2 ** ((m - 69) / 12);
  const add = (at, len, f, pan = 0) => {
    const a = Math.floor(at * SR);
    const m = Math.min(n - a, Math.floor(len * SR));
    for (let i = 0; i < m; i++) {
      const v = f(i / SR);
      L[a + i] += v * (1 - Math.max(0, pan));
      R[a + i] += v * (1 + Math.min(0, pan));
    }
  };
  const third = minor ? 3 : 4;
  const chords = minor ? [0, -4, 3, -2] : [0, 5, -3, 7];
  let b0 = 0;
  for (const [kind, len] of parts) {
    for (let b = 0; b < len * 4; b++) {
      const t = (b0 + b) * beat;
      const bar = Math.floor(b / 4);
      const ch = root + chords[Math.floor(bar / 2) % 4];
      const kick = kind !== 'break' && !(kind === 'build' && bar >= len - 1);
      if (kick) add(t, 0.28, (x) => Math.sin(2 * Math.PI * (48 * x + 9 * (1 - Math.exp(-x * 38)))) * Math.exp(-x * 9) * 0.62);
      if (kind !== 'intro' && b % 2) add(t, 0.16, (x) => rnd() * Math.exp(-x * 26) * 0.24);
      if (kind !== 'break') add(t + beat / 2, 0.06, (x) => rnd() * Math.exp(-x * 75) * 0.2, 0.3);
      if (kind === 'drop' || kind === 'verse') {
        for (const o of [0.5, 0.75]) add(t + o * beat, beat * 0.23, (x) => Math.tanh(2 * Math.sin(2 * Math.PI * hz(ch - 24) * x)) * Math.exp(-x * 5) * 0.27);
      }
      if (kind === 'build') add(t, beat, (x) => rnd() * 0.02 * (1 + (b + x / beat) / len / 1.2));
      if (kind === 'break' || kind === 'drop' || kind === 'build') {
        const g = kind === 'break' ? 0.05 : 0.035;
        [0, third, 7].forEach((iv, k) => add(t, beat, (x) => {
          const f = hz(ch + 12 + iv);
          const env = kind === 'break' ? 1 : Math.min(1, x / beat);
          return (((f * x) % 1) - 0.5 + (((f * 1.004 * x) % 1) - 0.5)) * g * env;
        }, (k - 1) * 0.6));
      }
      if (kind === 'drop' && b % 4 !== 3) add(t + beat * 0.25, beat * 0.4, (x) => Math.sin(2 * Math.PI * hz(root + 24 + [0, third, 7, 10][(b * 5 + bar) % 4]) * x) * Math.exp(-x * 11) * 0.13, -0.35);
    }
    b0 += len * 4;
  }
  return { L, R, seconds: n / SR };
}

export function writeWav(path, { L, R }, tags) {
  const n = L.length;
  const data = Buffer.alloc(n * 4);
  for (let i = 0; i < n; i++) {
    data.writeInt16LE(Math.round(Math.tanh(L[i]) * 32000), i * 4);
    data.writeInt16LE(Math.round(Math.tanh(R[i]) * 32000), i * 4 + 2);
  }
  const tag = id3(tags);
  const pad = tag.length % 2;
  const h = Buffer.alloc(44);
  h.write('RIFF', 0);
  h.writeUInt32LE(36 + data.length + 8 + tag.length + pad, 4);
  h.write('WAVEfmt ', 8);
  h.writeUInt32LE(16, 16);
  h.writeUInt16LE(1, 20);
  h.writeUInt16LE(2, 22);
  h.writeUInt32LE(SR, 24);
  h.writeUInt32LE(SR * 4, 28);
  h.writeUInt16LE(4, 32);
  h.writeUInt16LE(16, 34);
  h.write('data', 36);
  h.writeUInt32LE(data.length, 40);
  const c = Buffer.alloc(8);
  c.write('id3 ', 0);
  c.writeUInt32LE(tag.length, 4);
  writeFileSync(path, Buffer.concat([h, data, c, tag, Buffer.alloc(pad)]));
}

const SONGS = [
  ['Marée basse', 'Nora Vell', 'Deep House', 122, 57, true, 2021],
  ['Néon sur le quai', 'Atelier 9', 'House', 124, 52, true, 2023],
  ['Ligne 13', 'Paul Ortega', 'Tech House', 126, 57, true, 2024],
  ['Verre pilé', 'Kassé', 'Techno', 132, 59, true, 2022],
  ['Dernier métro', 'Nora Vell', 'Deep House', 121, 62, true, 2020],
  ['Orage sec', 'Sable Noir', 'Melodic Techno', 125, 50, true, 2024],
  ['Citron', 'Les Pianistes', 'House', 124, 60, false, 2019],
  ['Hangar', 'Kassé', 'Techno', 134, 54, true, 2023],
  ['Lumière rasante', 'Sable Noir', 'Melodic Techno', 123, 55, true, 2021],
  ['Boulevard', 'Atelier 9', 'Disco', 118, 65, false, 2018],
  ['Sous la grille', 'Paul Ortega', 'Tech House', 127, 64, true, 2022],
  ['Après', 'Mina Dürst', 'Ambient', 100, 57, false, 2017],
];

/** Écrit `count` morceaux dans `dir` ; `bars` raccourcit la structure pour des tests rapides. */
export function makeMusic(dir, count = SONGS.length, bars = 1) {
  mkdirSync(dir, { recursive: true });
  return SONGS.slice(0, count).map(([title, artist, genre, bpm, root, minor, year], i) => {
    const path = join(dir, `${String(i + 1).padStart(2, '0')} ${title}.wav`);
    writeWav(path, render({ bpm, root, bars, seed: i + 1, minor }), { TIT2: title, TPE1: artist, TCON: genre, TYER: String(year) });
    return { path, title, artist, bpm };
  });
}

if (process.argv[1]?.endsWith('music.mjs') && process.argv[2]) console.log(makeMusic(process.argv[2], Number(process.argv[3] ?? 12), Number(process.argv[4] ?? 1)).length);
