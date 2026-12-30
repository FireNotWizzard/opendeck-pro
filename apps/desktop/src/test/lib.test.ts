import { readFileSync } from 'node:fs';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { actions } from '../lib/actions';
import * as cam from '../lib/camelot';
import { CDG_W, Cdg } from '../lib/cdg';
import { busIndex, coalesce, coalesceKey, follow } from '../lib/engine';
import { beats, bytes, db, duration, eqGain, eqKnob, fileName, time } from '../lib/format';
import { beatAt, bpmAt, eachBeat, placeAt, timeAt } from '../lib/grid';
import { setLang } from '../lib/i18n';
import { degree, notesOf, SCALES, scaleOf } from '../lib/jam';
import { bindings, combo, keyLabel } from '../lib/keys';
import { Mk2Reader } from '../lib/mk2';
import { DEFAULTS, restore } from '../lib/prefs';
import { share } from '../lib/share';
import { newTaps, tap } from '../lib/tap';
import { clipEnd, clipLen, emptyAutomation, getCurve, PARAMS, setCurve, snapTo, split, trimStart, valueAt } from '../lib/timeline';
import type { Anchor, Catalog, Clip, EngineCmd } from '../lib/types';
import { hexRgb, levelsAt, parseWave, pickLevel } from '../lib/waveform';
import { spanOf, stepZoom } from '../lib/zoom';

vi.mock('../lib/transport', () => ({ native: false, call: vi.fn(() => Promise.resolve(null)), blob: vi.fn(), subscribe: vi.fn() }));
beforeEach(() => setLang('fr'));

describe('format', () => {
  it('écrit les durées sans jamais arrondir vers le haut', () => {
    expect(time(187.99)).toBe('3:07');
    expect(time(187.99, true)).toBe('3:07.9');
    expect(time(3729)).toBe('1:02:09');
    expect(time(-4.25, true)).toBe('-0:04.2');
    expect(time(NaN)).toBe('--:--');
  });
  it('écrit tailles, niveaux et fractions de temps', () => {
    expect(bytes(512)).toBe('512 o');
    expect(bytes(5 * 1024 ** 3)).toBe('5,0 Go');
    expect(db(-90)).toBe('-∞ dB');
    expect(db(3)).toBe('+3,0 dB');
    expect(beats(0.03125)).toBe('1/32');
    expect(beats(16)).toBe('16');
    expect(duration(3 * 3600 + 5 * 60)).toBe('3 h 05');
    expect(duration(8 * 3600 - 10)).toBe('8 h 00');
    expect(fileName('C:\\Musique\\a.mp3')).toBe('a.mp3');
    expect(fileName('/m/a.mp3')).toBe('a.mp3');
  });
  it('aller-retour du bouton d’égaliseur', () => {
    expect(eqGain(0)).toBe(0);
    expect(eqGain(0.5)).toBe(1);
    expect(eqGain(1)).toBe(2);
    for (let v = 0; v <= 1; v += 0.05) expect(eqKnob(eqGain(v))).toBeCloseTo(v, 6);
  });
});

describe('grille', () => {
  // 120 BPM jusqu'au temps 8, puis 60 BPM.
  const a: Anchor[] = [{ pos: 1, beat: 0, bpm: 120 }, { pos: 5, beat: 8, bpm: 60 }] as Anchor[];
  it('convertit secondes et temps dans les deux sens, avec changement de tempo', () => {
    expect(beatAt(a, 1.5)).toBeCloseTo(1);
    expect(beatAt(a, 0)).toBeCloseTo(-2);
    expect(beatAt(a, 7)).toBeCloseTo(10);
    for (const s of [0, 1.3, 4.9, 5, 9.7]) expect(timeAt(a, beatAt(a, s) ?? 0)).toBeCloseTo(s, 9);
    expect(bpmAt(a, 6)).toBe(60);
    expect(beatAt([], 3)).toBeNull();
  });
  it('énumère les temps visibles et rien d’autre', () => {
    const seen: number[] = [];
    eachBeat(a, 4, 8, 1, (_s, b) => seen.push(b));
    expect(seen).toEqual([6, 7, 8, 9, 10, 11]);
    const bars: number[] = [];
    eachBeat(a, 0, 8, 4, (_s, b) => bars.push(b + 0));
    expect(bars).toEqual([0, 4, 8]);
    let n = 0;
    eachBeat(a, 0, 1e9, 1, () => n++, 50);
    expect(n).toBe(50);
  });
});

describe('camelot', () => {
  const k = (s: string) => cam.parse(s) as cam.Cam;
  it('ne lit que des tonalités valides', () => {
    expect(cam.parse('12A')).toEqual({ n: 12, minor: true });
    for (const s of ['13A', '0B', '8C', '', null, '8a']) expect(cam.parse(s)).toBeNull();
  });
  it('classe les relations harmoniques', () => {
    expect(cam.relation(k('8A'), k('8A'))).toBe('same');
    expect(cam.relation(k('8A'), k('8B'))).toBe('relative');
    expect(cam.relation(k('12A'), k('1A'))).toBe('next');
    expect(cam.relation(k('1A'), k('12A'))).toBe('next');
    expect(cam.relation(k('8A'), k('3A'))).toBe('boost');
    expect(cam.relation(k('8A'), k('9B'))).toBe('none');
  });
  it('transpose : la mineur + 2 demi-tons = si mineur', () => {
    expect(cam.musical(k('8A'))).toBe('Am');
    expect(cam.name(cam.shift(k('8A'), 2))).toBe('10A');
    expect(cam.musical(cam.shift(k('8A'), 2))).toBe('Bm');
    expect(cam.shift(k('5B'), 12)).toEqual(k('5B'));
    expect(cam.shift(cam.shift(k('5B'), -5), 5)).toEqual(k('5B'));
  });
});

describe('accord des tonalités', () => {
  const all = Array.from({ length: 24 }, (_, i) => ({ n: (i >> 1) + 1, minor: i % 2 === 0 }));
  it('accorde n’importe quel morceau en deux demi-tons au plus', () => {
    for (const mine of all) {
      for (const ref of all) {
        const s = cam.matchShift(mine, ref);
        expect(Math.abs(s)).toBeLessThanOrEqual(2);
        expect(cam.blends(ref, cam.shift(mine, s))).toBe(true);
      }
    }
  });
  it('ne touche pas à un morceau déjà compatible', () => {
    expect(cam.matchShift({ n: 8, minor: true }, { n: 9, minor: true })).toBe(0);
    expect(cam.matchShift({ n: 8, minor: true }, { n: 8, minor: false })).toBe(0);
  });
  it('donne la tonique : 8A = la, 8B = do, 5A = do mineur', () => {
    expect(['8A', '8B', '5A'].map((k) => cam.tonic(cam.parse(k) as cam.Cam))).toEqual([9, 0, 0]);
  });
});

describe('synthé Jam', () => {
  it('suit la tonalité entendue, transposition comprise', () => {
    expect(scaleOf('8A', 0)).toEqual({ root: 9, scale: 'minor' });
    expect(scaleOf('8A', 3)).toEqual({ root: 0, scale: 'minor' });
    expect(scaleOf(null, 0)).toBeNull();
  });
  it('ne joue que des notes de la gamme, accords compris', () => {
    for (const [name, steps] of Object.entries(SCALES)) {
      for (let i = 0; i < 16; i++) {
        for (const n of notesOf(9, name, 4, i, true)) expect(steps).toContain((n - 9 + 120) % 12);
      }
    }
  });
  it('monte d’une octave après le dernier degré et reste dans le MIDI', () => {
    expect(degree(9, 'minor', 4, 0)).toBe(69);
    expect(degree(9, 'minor', 4, 7)).toBe(81);
    expect(degree(11, 'pentaMinor', 9, 15)).toBeLessThanOrEqual(127);
  });
});

describe('commandes moteur', () => {
  const fader = (deck: number, value: number): EngineCmd => ({ target: 'deck', deck, cmd: { t: 'fader', value } });
  const play: EngineCmd = { target: 'deck', deck: 0, cmd: { t: 'play' } } as EngineCmd;
  it('ne garde que la dernière valeur d’un réglage continu', () => {
    const q: EngineCmd[] = [];
    [fader(0, 0.1), fader(0, 0.2), fader(0, 0.3)].forEach((c) => coalesce(q, c));
    expect(q).toEqual([fader(0, 0.3)]);
  });
  it('garde l’ordre : une commande intercalée empêche la fusion', () => {
    const q: EngineCmd[] = [];
    [fader(0, 0.1), play, fader(0, 0.2), fader(1, 0.2)].forEach((c) => coalesce(q, c));
    expect(q).toHaveLength(4);
    expect(coalesceKey(play)).toBeNull();
  });
  it('ne confond pas deux bandes d’égaliseur', () => {
    const eq = (band: number): EngineCmd => ({ target: 'deck', deck: 0, cmd: { t: 'eq', band, value: 1 } }) as unknown as EngineCmd;
    expect(coalesceKey(eq(0))).not.toBe(coalesceKey(eq(1)));
  });
  it('additionne les déplacements de scratch', () => {
    const mv = (sec: number): EngineCmd => ({ target: 'deck', deck: 1, cmd: { t: 'scratchMove', sec } });
    const q: EngineCmd[] = [];
    [mv(0.1), mv(0.2), mv(-0.05)].forEach((c) => coalesce(q, c));
    expect(q).toHaveLength(1);
    expect((q[0]?.cmd as { sec: number }).sec).toBeCloseTo(0.25);
  });
  it('lisse la tête de lecture mais saute lors d’un vrai déplacement', () => {
    expect(follow(10, 10.03, 0.02)).toBeCloseTo(10.0212, 6);
    expect(follow(10, 42, 0.02)).toBe(42);
  });
  it('range les bus comme le moteur', () => {
    expect(busIndex({ kind: 'deck', index: 3 })).toBe(3);
    expect(busIndex({ kind: 'master' })).toBe(4);
    expect(busIndex({ kind: 'stem', index: 4 })).toBe(11);
  });
});

describe('raccourcis', () => {
  it('un choix de l’utilisateur prend la touche à l’action par défaut', () => {
    const b = bindings([['b', 'KeyA']], [{ id: 'a', key: 'KeyA' }, { id: 'b', key: 'KeyB' }, { id: 'c', key: 'KeyC' }]);
    expect(b.get('KeyA')).toBe('b');
    expect(b.has('KeyB')).toBe(false);
    expect(b.get('KeyC')).toBe('c');
  });
  it('un raccourci vidé ne revient pas', () => {
    expect(bindings([['a', '']], [{ id: 'a', key: 'KeyA' }]).size).toBe(0);
  });
  it('aucune touche par défaut n’est donnée deux fois', () => {
    const keys = actions().map((a) => a.key).filter(Boolean);
    expect(new Set(keys).size).toBe(keys.length);
    const ids = actions().map((a) => a.id);
    expect(new Set(ids).size).toBe(ids.length);
  });
  it('compose et affiche', () => {
    const e = (o: object) => ({ key: 'k', code: 'KeyK', ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...o }) as KeyboardEvent;
    expect(combo(e({ metaKey: true }))).toBe('Ctrl+KeyK');
    expect(combo(e({ key: 'Shift', shiftKey: true }))).toBeNull();
    expect(keyLabel('KeyQ')).toBe('A');
    expect(keyLabel('Shift+Digit3')).toBe('Maj 3');
    setLang('en');
    expect(keyLabel('KeyQ')).toBe('Q');
    expect(keyLabel('Shift+Space')).toBe('Shift Space');
  });
});

describe('zoom, tempo tapé et position', () => {
  it('avance par crans de mesures', () => {
    expect(stepZoom(8, 1)).toBe(6);
    expect(stepZoom(8, -1)).toBe(12);
    expect(stepZoom(2, 1)).toBe(2);
    expect(stepZoom(32, -1)).toBe(32);
    expect(stepZoom(110, -1)).toBe(32);
    expect(spanOf(8, 120)).toBe(16);
    expect(spanOf(4, 0)).toBe(8);
  });
  it('trouve le tempo malgré des appuis irréguliers', () => {
    const t = newTaps();
    const late = [0, 12, -9, 7, -14, 10, 3, -6];
    const got = late.map((e, i) => tap(t, 1000 + (i * 60_000) / 126 + e));
    expect(got.slice(0, 3)).toEqual([null, null, null]);
    expect(got.at(-1)).toBeGreaterThan(125);
    expect(got.at(-1)).toBeLessThan(127);
    expect(tap(t, 60_000)).toBeNull();
    expect(t.at).toHaveLength(1);
  });
  it('compte la phrase, la mesure et le temps', () => {
    const a = [{ pos: 0.5, beat: 0, bpm: 120 }];
    const s = [{ start: 0, end: 16.5, bars: 8, energy: 3, kind: 'intro' as const }, { start: 16.5, end: 40, bars: 12, energy: 9, kind: 'drop' as const }];
    expect(placeAt(a, [], 0.5)?.text).toBe('1.1');
    expect(placeAt(a, s, 18.1)).toEqual({ text: '2.9.4', section: s[1] });
    expect(placeAt(a, s, 0)?.text).toBe('1.0.4');
    expect(placeAt([], s, 3)).toBeNull();
  });
});

describe('préférences', () => {
  it('écarte ce qui est abîmé ou inconnu', () => {
    const p = restore({ day: 'oui', bars: 16, colors: ['#fff'], inconnu: 1, keys: [['a', 'KeyA']] });
    expect(p.day).toBe(false);
    expect(p.bars).toBe(16);
    expect(p.colors).toEqual(DEFAULTS.colors);
    expect(p.keys).toEqual([['a', 'KeyA']]);
    expect(p).not.toHaveProperty('inconnu');
    expect(restore(null)).toEqual(DEFAULTS);
  });
});

describe('partage de structure', () => {
  it('garde les branches inchangées', () => {
    const a = { d: [{ x: 1 }, { x: 2 }], s: 'k' };
    const b = share(a, { d: [{ x: 1 }, { x: 3 }], s: 'k' });
    expect(b.d[0]).toBe(a.d[0]);
    expect(b.d[1]).not.toBe(a.d[1]);
    expect(share(a, structuredClone(a))).toBe(a);
    expect(share<Record<string, number>>({ a: 1, b: 2 }, { a: 1 })).toEqual({ a: 1 });
  });
});

describe('forme d’onde', () => {
  const file = (n: number, f: (i: number) => number[]) => {
    const b = new ArrayBuffer(12 + n * 4);
    const v = new DataView(b);
    v.setUint32(0, 0x4f445731, false);
    v.setFloat32(4, 150, true);
    v.setUint32(8, n, true);
    const d = new Uint8Array(b, 12);
    for (let i = 0; i < n; i++) d.set(f(i), i * 4);
    return b;
  };
  it('refuse un fichier abîmé', () => {
    expect(parseWave(new ArrayBuffer(4))).toBeNull();
    expect(parseWave(file(10, () => [0, 0, 0, 0]).slice(0, 40))).toBeNull();
    const bad = file(2, () => [0, 0, 0, 0]);
    new DataView(bad).setUint8(0, 0);
    expect(parseWave(bad)).toBeNull();
  });
  it('garde les crêtes à tous les niveaux de zoom', () => {
    const w = parseWave(file(5000, (i) => (i === 3777 ? [255, 7, 9, 200] : [1, 1, 1, 1])));
    expect(w).not.toBeNull();
    if (!w) return;
    expect(w.levels.length).toBeGreaterThan(3);
    for (const l of w.levels) expect(Math.max(...l.data)).toBe(255);
    expect(pickLevel(w, 150)).toBe(0);
    expect(pickLevel(w, 1)).toBe(w.levels.length - 1);
    // Grave, médium, aigu : l'octet 0 est la crête, hors spectre.
    expect(levelsAt(w, 3777.5 / 150)[2]).toBeGreaterThan(0.5);
    expect(levelsAt(w, 3777.5 / 150)[0]).toBeLessThan(0.01);
    expect(levelsAt(w, -1)).toEqual([0, 0, 0]);
  });
  it('remplit le bandeau quel que soit le niveau du fichier', () => {
    // Dix secondes calmes, dix secondes fortes ; le même morceau 18 dB plus bas doit donner le même dessin.
    const song = (db: number) => {
      const g = 10 ** (db / 40);
      return parseWave(file(3000, (i) => {
        const loud = i < 1500 ? 0.35 : 1;
        const beat = i % 75 < 25 ? 1 : 0.5;
        return [220, 230, 120, 60].map((v) => Math.round(v * loud * beat * g));
      }));
    };
    const peak = (w: ReturnType<typeof parseWave>, from: number, band: number) => {
      let m = 0;
      for (let i = from; i < from + 600; i++) m = Math.max(m, w?.levels[0]?.data[i * 4 + band] ?? 0);
      return m / 255;
    };
    const [hot, quiet] = [song(0), song(-18)];
    for (const w of [hot, quiet]) {
      expect(peak(w, 2200, 1)).toBeGreaterThan(0.9);
      expect(peak(w, 2200, 3)).toBeGreaterThan(0.35);
      // Un passage calme reste visible, et plus bas que le passage fort.
      expect(peak(w, 300, 1)).toBeGreaterThan(0.4);
      expect(peak(w, 300, 1)).toBeLessThan(0.75);
    }
    expect(Math.abs(peak(hot, 2200, 2) - peak(quiet, 2200, 2))).toBeLessThan(0.05);
    const silence = parseWave(file(900, () => [2, 2, 1, 1]));
    expect(peak(silence, 0, 1)).toBeLessThan(0.2);
  });
  it('lit les couleurs', () => expect(hexRgb('#ff8000').map((v) => Math.round(v * 255))).toEqual([255, 128, 0]));
});

describe('montage', () => {
  const clip = (o: Partial<Clip> = {}): Clip =>
    ({ id: 'a', trackId: 1, lane: 0, start: 10, sourceIn: 5, sourceOut: 65, rate: 1.2, bpm: 100, automation: emptyAutomation(), ...o }) as Clip;
  it('calcule les durées à la vitesse du clip', () => {
    expect(clipLen(clip())).toBeCloseTo(50);
    expect(clipEnd(clip())).toBeCloseTo(60);
  });
  it('interpole les courbes', () => {
    const c = [{ t: 2, v: 0 }, { t: 4, v: 1 }];
    expect(valueAt([], 3, 0.7)).toBe(0.7);
    expect(valueAt(c, 0, 9)).toBe(0);
    expect(valueAt(c, 3, 9)).toBeCloseTo(0.5);
    expect(valueAt(c, 9, 9)).toBe(1);
  });
  it('coupe sans trou ni saut', () => {
    let a = setCurve(emptyAutomation(), 'volume', [{ t: 0, v: 0 }, { t: 40, v: 1 }]);
    a = setCurve(a, 'stem2', [{ t: 10, v: 0 }, { t: 30, v: 1 }]);
    const c = clip({ automation: a });
    const r = split(c, 30, 'b');
    expect(r).not.toBeNull();
    if (!r) return;
    const [l, m] = r;
    expect(clipEnd(l)).toBeCloseTo(m.start);
    expect(l.sourceOut).toBeCloseTo(m.sourceIn);
    expect(clipLen(l) + clipLen(m)).toBeCloseTo(clipLen(c));
    for (const p of ['volume', 'stem2'] as const)
      for (let t = 0; t < 50; t += 2.5) {
        const part = t < 20 ? valueAt(getCurve(l.automation, p), t, PARAMS[p].base) : valueAt(getCurve(m.automation, p), t - 20, PARAMS[p].base);
        expect(part).toBeCloseTo(valueAt(getCurve(a, p), t, PARAMS[p].base), 6);
      }
    expect(split(c, 10.01, 'b')).toBeNull();
    expect(split(c, 90, 'b')).toBeNull();
  });
  it('rogne le début en gardant le son et les courbes à leur place', () => {
    const a = setCurve(emptyAutomation(), 'low', [{ t: 0, v: 0 }, { t: 20, v: 1 }]);
    const c = trimStart(clip({ automation: a }), 20);
    expect(c.start).toBe(20);
    expect(c.sourceIn).toBeCloseTo(17);
    expect(clipEnd(c)).toBeCloseTo(60);
    expect(valueAt(c.automation.low, 5, 1)).toBeCloseTo(0.75);
    // Impossible de commencer avant le début du fichier.
    expect(trimStart(clip(), 0).sourceIn).toBeCloseTo(0);
  });
  it('cale les temps de deux clips', () => {
    const g = (pos: number, bpm: number): Anchor[] => [{ pos, beat: 0, bpm }] as Anchor[];
    const other = clip({ id: 'o', start: 0, sourceIn: 0, sourceOut: 240, rate: 1, bpm: 120 });
    const mine = clip({ start: 0, sourceIn: 0, sourceOut: 200, rate: 1.2, bpm: 100 });
    for (const at of [31.13, 47.9, 60.01]) {
      const s = snapTo(mine, g(0.31, 100), other, g(0.1, 120), at, 4);
      expect(Math.abs(s - at)).toBeLessThanOrEqual(1.0001);
      const d = ((beatAt(g(0.31, 100), 0) ?? 0) - (beatAt(g(0.1, 120), s) ?? 0)) / 4;
      expect(Math.abs(d - Math.round(d))).toBeLessThan(1e-6);
    }
  });
});

describe('Mk2', () => {
  const profile = JSON.parse(readFileSync(new URL('../../../../crates/hardware/profiles/hercules-mk2.json', import.meta.url), 'utf8')) as Catalog['mk2'];
  const c = (id: string) => {
    const r = profile.controls.find((x) => x.id === id);
    if (!r) throw new Error(id);
    return r;
  };
  const button = profile.controls.find((x) => x.type === 'button');
  const fader = profile.controls.find((x) => x.type === 'absolute');
  const jog = profile.controls.find((x) => x.type === 'relative');
  it('lit les rapports HID', () => {
    if (!button || !fader || !jog) throw new Error('profil');
    const r = new Mk2Reader(profile);
    const base = Array<number>(profile.hid.length).fill(0);
    base[0] = profile.hid.reportId;
    r.read(base);
    const next = [...base];
    next[button.hid.byte] = button.hid.mask ?? 0;
    next[fader.hid.byte] = 200;
    next[jog.hid.byte] = 254;
    const e = r.read(next);
    expect(e).toContainEqual({ id: button.id, type: 'button', down: true });
    expect(e).toContainEqual({ id: fader.id, type: 'absolute', value: 200 });
    // Passage par zéro : deux crans en arrière, pas 254 en avant.
    expect(e).toContainEqual({ id: jog.id, type: 'relative', ticks: -2 });
    expect(r.read(next)).toEqual([]);
  });
  it('lit les messages MIDI', () => {
    if (!button || !fader || !jog) throw new Error('profil');
    const r = new Mk2Reader(profile);
    const cc = (id: string, v: number) => r.read([profile.midi.status, c(id).midi ?? -1, v]);
    expect(cc(button.id, 127)).toEqual([{ id: button.id, type: 'button', down: true }]);
    expect(cc(fader.id, 127)).toEqual([{ id: fader.id, type: 'absolute', value: 255 }]);
    expect(cc(jog.id, 127)).toEqual([{ id: jog.id, type: 'relative', ticks: -1 }]);
    expect(r.read([0x90, 1, 1])).toEqual([]);
  });
});

describe('CD+G', () => {
  const pkt = (op: number, d: number[]) => [9, op, 0, 0, ...d, ...Array<number>(20 - d.length).fill(0)];
  it('efface, dessine une tuile, change la palette et revient en arrière', () => {
    const data = new Uint8Array([
      ...pkt(1, [2, 0]),
      ...pkt(6, [1, 5, 1, 1, ...Array<number>(12).fill(0b100000)]),
      ...pkt(30, [0x3c, 0, 0, 0]),
      ...pkt(38, [0, 5, 1, 1, ...Array<number>(12).fill(0b100000)]),
    ]);
    const g = new Cdg(data);
    const at = (x: number, y: number) => g.pixels[y * CDG_W + x];
    expect(g.seek(2 / 300 + 1e-6)).toBe(true);
    expect([at(6, 12), at(7, 12), at(0, 0)]).toEqual([5, 1, 2]);
    g.seek(1);
    expect(at(6, 12)).toBe(0);
    expect((g.palette[0] ?? 0) & 0xff).toBe(255);
    g.seek(1 / 300 + 1e-6);
    expect(at(6, 12)).toBe(2);
    expect(g.palette[0]).toBe(0xff000000);
    expect(g.seek(1 / 300 + 1e-6)).toBe(false);
  });
});
