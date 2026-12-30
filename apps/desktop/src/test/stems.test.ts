import { beforeEach, describe, expect, it, vi } from 'vitest';
import { setLang } from '../lib/i18n';
import { DRUMS, INSTRUMENTAL, deckLabel, engineLabel, give, holder, only, present, speedText } from '../lib/stems';
import type { DeckStems, EngineCmd } from '../lib/types';

vi.mock('../lib/transport', () => ({ native: false, call: vi.fn(() => Promise.resolve(null)), blob: vi.fn(), subscribe: vi.fn() }));
beforeEach(() => setLang('fr'));

/** Coupures d'un deck après une série de commandes, comme le ferait le moteur. */
const after = (mutes: number, deck: number, cmds: EngineCmd[]) =>
  cmds.reduce((m, c) => (c.target === 'deck' && c.deck === deck && c.cmd.t === 'stemMute' ? (c.cmd.on ? m | (1 << c.cmd.stem) : m & ~(1 << c.cmd.stem)) : m), mutes);

describe('stems', () => {
  it('ne montre que les stems produits, et nomme l’instrumental des modèles de voix', () => {
    expect(present(0b01111).map((s) => s.name)).toEqual(['Voix', 'Batterie', 'Basse', 'Mélodie']);
    expect(present(0b10001)).toEqual([{ i: 0, name: 'Voix' }, { i: 4, name: 'Instrumental' }]);
    expect(present(0)).toHaveLength(5);
  });

  it('isole un groupe de stems', () => {
    expect(after(0, 1, only(1, INSTRUMENTAL))).toBe(0b00001);
    expect(after(0b11111, 1, only(1, DRUMS))).toBe(0b11101);
  });

  it('échange un stem entre deux decks sans toucher aux autres', () => {
    const [a, b] = [0b00010, 0b00001];
    expect(holder(a, b, 0)).toBe('a');
    const cmds = give(0, 1, 0, 'b');
    const [na, nb] = [after(a, 0, cmds), after(b, 1, cmds)];
    expect([na, nb]).toEqual([0b00011, 0b00000]);
    expect(holder(na, nb, 0)).toBe('b');
    for (const to of ['a', 'both', 'b', 'none'] as const) {
      const c = give(0, 1, 2, to);
      expect(holder(after(a, 0, c), after(b, 1, c), 2)).toBe(to);
    }
  });

  it('dit quel moteur a réellement calculé, et ne parle jamais d’IA pour un filtre', () => {
    const s: DeckStems = { state: 'ready', progress: 1, model: 'SCNet-large', ai: true, parts: 0b01111, backend: 'CPU INT8', cached: false, message: null };
    expect(deckLabel(s)).toBe('SCNet-large · 4 stems · CPU INT8');
    expect(deckLabel({ ...s, cached: true })).toBe('SCNet-large · 4 stems · CPU INT8 · déjà calculé');
    expect(engineLabel('Filtres', false, 4, 'DSP')).toBe('Filtres, sans IA');
    setLang('en');
    expect(engineLabel('Filters', false, 4, 'DSP')).toBe('Filters, no AI');
    expect(speedText(2.25)).toBe('2.3 times playback speed');
  });
});
