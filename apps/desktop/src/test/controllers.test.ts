import { describe, expect, it, vi } from 'vitest';
import { bind, bindingOf, deduce, emptyProfile, JOG_STEP, owner, padRow, position, sameSource, soundCard, ticker, unbind, type Act, type Learned } from '../lib/controllers';
import { settled, steps } from '../lib/guide';
import { setLang } from '../lib/i18n';
import type { Binding, ControlSource, DeviceInfo, Profile } from '../lib/types';
import { catalogue } from '../views/Mapping';

vi.mock('../lib/transport', () => ({ native: false, call: vi.fn(() => Promise.resolve(null)), blob: vi.fn(), subscribe: vi.fn() }));

const blank = emptyProfile({ name: 'Boîte', usb: null });
const note = (channel: number, number: number): Learned => ({ source: { type: 'note', channel, number }, kind: { type: 'button', invert: false } });
const cc = (channel: number, number: number): Learned => ({ source: { type: 'cc', channel, number }, kind: { type: 'absolute', curve: 'linear', invert: false, softTakeover: true } });
const wheel = (channel: number, number: number): Learned => ({ source: { type: 'cc', channel, number }, kind: { type: 'relative', encoder: 'offset64', step: 0.01 } });
const build = (...all: [Act, Learned][]): Profile => all.reduce((p, [a, l]) => bind(p, a, l), blank);

describe('profil de contrôleur', () => {
  it('donne une fonction par commande, une commande par fonction, et le voyant suit', () => {
    let p = build([{ action: 'play', deck: 0 }, note(0, 11)], [{ action: 'cue', deck: 0 }, note(0, 12)]);
    expect(p.leds).toHaveLength(2);
    p = bind(p, { action: 'play', deck: 0 }, note(0, 12));
    expect(p.bindings).toHaveLength(1);
    expect(p.leds).toEqual([{ action: 'play', deck: 0, target: { type: 'note', channel: 0, number: 12 }, on: 127, off: 0 }]);
    const b = p.bindings[0] as Binding;
    expect(unbind(p, b)).toMatchObject({ bindings: [], leds: [] });
    // Rien à allumer pour un fader, ni pour une commande sans état.
    expect(build([{ action: 'fader', deck: 0 }, cc(0, 1)], [{ action: 'load', deck: 0 }, note(0, 3)]).leds).toEqual([]);
  });

  it('garde la même commande physique pour deux fonctions séparées par Shift', () => {
    const p = build([{ action: 'play', deck: 0 }, note(0, 11)]);
    const shifted: Profile = { ...p, bindings: p.bindings.map((b) => ({ ...b, shift: false })) };
    expect(owner(shifted, note(0, 11).source, { action: 'cue', deck: 0 })).toBeUndefined();
    expect(bind(shifted, { action: 'cue', deck: 0 }, note(0, 11)).bindings).toHaveLength(2);
  });

  it('reconnaît un réglage fin à ses deux numéros', () => {
    const fine: ControlSource = { type: 'cc14', channel: 0, number: 4 };
    expect(sameSource(fine, cc(0, 36).source)).toBe(true);
    expect(sameSource(fine, cc(1, 36).source)).toBe(false);
    expect(sameSource(cc(0, 4).source, note(0, 4).source)).toBe(false);
  });

  it('déduit le deck 2 du deck 1 dès que deux commandes concordent', () => {
    const one = build(
      [{ action: 'play', deck: 0 }, note(0, 11)], [{ action: 'fader', deck: 0 }, cc(0, 19)], [{ action: 'eq', deck: 0, band: 2 }, cc(0, 7)],
      [{ action: 'jog', deck: 0 }, wheel(0, 34)], [{ action: 'filter', deck: 0 }, cc(6, 23)],
    );
    const turned = { ...one, bindings: one.bindings.map((b) => (b.action === 'jog' ? { ...b, kind: { ...b.kind, step: -1 / 720 } } : b)) };
    const first = bind(turned, { action: 'play', deck: 1 }, note(1, 11));
    expect(deduce(first, 0, 1).added).toBe(0);
    const r = deduce(bind(first, { action: 'fader', deck: 1 }, cc(1, 19)), 0, 1);
    expect(r.added).toBe(2);
    expect(bindingOf(r.profile, { action: 'eq', deck: 1, band: 2 })?.source).toEqual(cc(1, 7).source);
    expect(bindingOf(r.profile, { action: 'jog', deck: 1 })?.kind.step).toBe(-1 / 720);
    // Le filtre est sur un canal partagé : il reste à demander.
    expect(bindingOf(r.profile, { action: 'filter', deck: 1 })).toBeUndefined();
  });

  it('ne déduit rien si une commande contredit les autres', () => {
    const p = build(
      [{ action: 'play', deck: 0 }, note(0, 11)], [{ action: 'cue', deck: 0 }, note(0, 12)], [{ action: 'sync', deck: 0 }, note(0, 13)], [{ action: 'pfl', deck: 0 }, note(0, 14)],
      [{ action: 'play', deck: 1 }, note(1, 11)], [{ action: 'cue', deck: 1 }, note(1, 12)], [{ action: 'sync', deck: 1 }, note(0, 23)],
    );
    expect(deduce(p, 0, 1).added).toBe(0);
  });

  it('déduit une rangée de pads', () => {
    expect(padRow(note(7, 0).source, note(7, 7).source)).toHaveLength(8);
    expect(padRow(note(7, 0).source, note(7, 3).source)?.[3]).toEqual(note(7, 3).source);
    expect(padRow(note(7, 0).source, note(8, 7).source)).toBeNull();
    expect(padRow(note(7, 0).source, note(7, 5).source)).toBeNull();
    const bit = (n: number): ControlSource => ({ type: 'hid', report: 1, bit: n, size: 1, max: 0 });
    expect(padRow(bit(9), bit(16))?.map((s) => 'bit' in s && s.bit)).toEqual([9, 10, 11, 12, 13, 14, 15, 16]);
  });

  it('compte les crans et lit les positions comme le cœur', () => {
    const at = (l: Learned): Binding => ({ ...l, action: 'jog', deck: 0 });
    const t = ticker(at(wheel(2, 6)));
    expect([[0xb2, 6, 65], [0xb2, 6, 62], [0xb1, 6, 65], [0x92, 6, 65]].map(t)).toEqual([1, -2, 0, 0]);
    const hid = ticker({ ...at(wheel(0, 0)), source: { type: 'hid', report: 1, bit: 4, size: 12, max: 0 } });
    // Compteur de 12 bits qui repasse par zéro ; le premier rapport sert de repère.
    expect([[1, 0xe0, 0xff], [1, 0x10, 0x00], [2, 0, 0], [1, 0xf0, 0xff]].map(hid)).toEqual([0, 3, 0, -2]);
    expect(position({ type: 'cc14', channel: 0, number: 0 }, [0xb0, 0, 127])).toBe(1);
    expect(position({ type: 'cc14', channel: 0, number: 0 }, [0xb0, 32, 127])).toBeNull();
    expect(position({ type: 'hid', report: 0, bit: 8, size: 16, max: 4095 }, [9, 0xff, 0x0f])).toBe(1);
  });

  it('retrouve la carte son du contrôleur, en ASIO de préférence', () => {
    const d = (host: string, name: string, outputs: number, known = true): DeviceInfo => ({ host, id: `${host}:${name}`, name, known, outputs, inputs: 0, defaultOutput: false, defaultInput: false, sampleRates: [] });
    const all = [d('WASAPI', 'Haut-parleurs (Realtek Audio)', 2), d('WASAPI', 'Haut-parleurs (DDJ-FLX4 Audio Out)', 4), d('ASIO', 'PIONEER DDJ-FLX4 ASIO', 4), d('WASAPI', 'Écouteurs (DJControl Inpulse 500)', 4), d('WASAPI', 'Micro (DJControl Inpulse 300)', 0)];
    expect(soundCard('DDJ-FLX4', all)?.host).toBe('ASIO');
    expect(soundCard('DJControl Inpulse 500 MIDI', all)?.name).toContain('500');
    expect(soundCard('DJControl Inpulse 300', all)).toBeNull();
    expect(soundCard('DJControl Inpulse 300', [...all, d('ASIO', 'DJControl Inpulse 300 ASIO', 0, false)])?.host).toBe('ASIO');
    expect(soundCard('USB MIDI Controller', all)).toBeNull();
  });
});

describe('assistant de configuration', () => {
  it('ne pose que des questions que le cœur comprend, une fois chacune', () => {
    setLang('fr');
    const known = new Set(catalogue().flatMap((g) => g.items).map((e) => JSON.stringify(e.a)));
    const all = steps(4);
    expect(new Set(all.map((s) => s.id)).size).toBe(all.length);
    for (const s of all) expect(known, s.id).toContain(JSON.stringify(s.a));
  });

  it('saute ce qui dépend d’une commande absente, et ce que le deck 1 a déjà réglé', () => {
    const all = steps(2);
    const left = (p: Profile, done: string[]) => all.filter((s) => !settled(s, p, new Set(done))).map((s) => s.id);
    const start = left(blank, []);
    expect(start).toContain('0.play');
    expect(start).not.toContain('0.turn');
    expect(start).not.toContain('0.scratch');
    expect(start).not.toContain('0.pads');
    const p = build([{ action: 'jog', deck: 0 }, wheel(0, 34)], [{ action: 'scratchTouch', deck: 0 }, note(0, 54)], [{ action: 'hotcue', deck: 0, index: 0 }, note(7, 0)], [{ action: 'tempo', deck: 0 }, cc(0, 9)]);
    expect(bindingOf(p, { action: 'jog', deck: 0 })?.kind.step).toBe(JOG_STEP);
    expect(left(p, [])).toEqual(expect.arrayContaining(['0.turn', '0.plus', '0.scratch', '0.pads', '0.hotcue1']));
    const second = bind(p, { action: 'jog', deck: 1 }, wheel(0, 35));
    expect(left(second, ['0.sync', '0.turn'])).not.toEqual(expect.arrayContaining(['1.sync']));
    expect(left(second, ['0.sync', '0.turn'])).not.toContain('1.turn');
  });
});
