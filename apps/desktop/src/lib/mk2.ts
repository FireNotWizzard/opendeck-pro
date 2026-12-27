// Lecture des octets bruts du Mk2, pour l'assistant de test et de calibration.
import type { Catalog, Mk2Control } from './types';

export type Mk2Event =
  | { id: string; type: 'button'; down: boolean }
  | { id: string; type: 'absolute'; value: number }
  | { id: string; type: 'relative'; ticks: number };

const signed = (v: number, bits: number) => (v >= 1 << (bits - 1) ? v - (1 << bits) : v);

export class Mk2Reader {
  private last: number[] | null = null;
  constructor(private readonly layout: Catalog['mk2']) {}

  read(b: number[]): Mk2Event[] {
    return b.length >= this.layout.hid.length && b[0] === this.layout.hid.reportId ? this.hid(b) : this.midi(b);
  }

  private hid(b: number[]): Mk2Event[] {
    const prev = this.last;
    this.last = b;
    const out: Mk2Event[] = [];
    for (const c of this.layout.controls) {
      const v = b[c.hid.byte] ?? 0;
      const p = prev?.[c.hid.byte];
      if (c.type === 'button') {
        const mask = c.hid.mask ?? 0;
        const down = (v & mask) !== 0;
        if (down !== (((p ?? 0) & mask) !== 0)) out.push({ id: c.id, type: 'button', down });
      } else if (c.type === 'absolute') {
        if (p !== v) out.push({ id: c.id, type: 'absolute', value: v });
      } else if (p !== undefined && p !== v) {
        out.push({ id: c.id, type: 'relative', ticks: signed((v - p) & 255, 8) });
      }
    }
    return out;
  }

  private midi(b: number[]): Mk2Event[] {
    const [status = 0, cc = -1, v = 0] = b;
    if ((status & 0xf0) !== this.layout.midi.status) return [];
    const c: Mk2Control | undefined = this.layout.controls.find((x) => x.midi === cc);
    if (!c) return [];
    if (c.type === 'button') return [{ id: c.id, type: 'button', down: v > 0 }];
    if (c.type === 'absolute') return [{ id: c.id, type: 'absolute', value: (v << 1) | (v >> 6) }];
    const ticks = signed(v & 127, 7);
    return ticks ? [{ id: c.id, type: 'relative', ticks }] : [];
  }
}
