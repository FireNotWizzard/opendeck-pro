import { describe, expect, it, vi } from 'vitest';
import { setLang } from '../lib/i18n';
import { rank } from '../lib/search';
import type { Rule } from '../lib/types';
import { catalogue } from '../views/Mapping';
import { clean } from '../views/SmartCrate';
import { audible } from '../views/Visuals';

vi.mock('../lib/transport', () => ({ native: false, call: vi.fn(() => Promise.resolve(null)), blob: vi.fn(), subscribe: vi.fn() }));

describe('palette de commandes', () => {
  it('ignore les accents, exige tous les mots, préfère le début', () => {
    expect(rank('Réglages audio', 'regl aud')).toBeGreaterThan(0);
    expect(rank('Réglages audio', 'regl xyz')).toBe(0);
    expect(rank('Mode jour', 'mode')).toBeGreaterThan(rank('Commode', 'mode'));
    expect(rank('Tout', '')).toBe(1);
  });
});

describe('playlist intelligente', () => {
  it('convertit les nombres à virgule et retire les restes', () => {
    const r = clean({ type: 'group', all: true, rules: [
      { type: 'cond', field: 'bpm', op: 'between', value: '122,5', value2: '128' },
      { type: 'cond', field: 'bpm', op: 'gte', value: '120', value2: 99 },
      { type: 'cond', field: 'genre', op: 'isEmpty', value: 'x' },
      { type: 'cond', field: 'key', op: 'compatible', value: '8A', value2: 'boost' },
    ] } as unknown as Rule) as unknown as { rules: unknown[] };
    expect(r.rules).toEqual([
      { type: 'cond', field: 'bpm', op: 'between', value: 122.5, value2: 128 },
      { type: 'cond', field: 'bpm', op: 'gte', value: 120 },
      { type: 'cond', field: 'genre', op: 'isEmpty' },
      { type: 'cond', field: 'key', op: 'compatible', value: '8A', value2: 'boost' },
    ]);
  });
});

describe('visuels', () => {
  it('suivent ce que le public entend', () => {
    const d = { playing: true, fader: 0.8, assign: 0 } as const;
    expect(audible({ crossfader: -1 }, d)).toBeCloseTo(0.8);
    expect(audible({ crossfader: 0 }, d)).toBeCloseTo(0.8);
    expect(audible({ crossfader: 1 }, d)).toBe(0);
    expect(audible({ crossfader: 1 }, { ...d, assign: 1 })).toBeCloseTo(0.8);
    expect(audible({ crossfader: -1 }, { ...d, playing: false })).toBe(0);
  });
});

describe('MIDI Learn', () => {
  it('ne propose que des fonctions que le cœur sait lire', async () => {
    setLang('fr');
    const all = catalogue().flatMap((g) => g.items);
    const ids = all.map((e) => JSON.stringify(e.a));
    expect(new Set(ids).size).toBe(ids.length);
    // Même fichier relu par `crates/hardware/tests/ui_actions.rs` : les deux côtés restent d'accord.
    await expect(`${JSON.stringify(all.map((e) => e.a), null, 1)}\n`).toMatchFileSnapshot('../../../../crates/hardware/tests/ui-actions.json');
  });
});
