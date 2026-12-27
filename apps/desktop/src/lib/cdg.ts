// Décodeur CD+G : 300 paquets de 24 octets par seconde, image 300 x 216, 16 couleurs.
export const CDG_W = 300;
export const CDG_H = 216;
const PACKET = 24;
const RATE = 300;

export class Cdg {
  readonly pixels = new Uint8Array(CDG_W * CDG_H);
  readonly palette = new Uint32Array(16).fill(0xff000000);
  private next = 0;
  constructor(private readonly data: Uint8Array) {}

  /** Avance jusqu'à `sec` ; un retour en arrière rejoue depuis le début. Rend vrai si l'image a changé. */
  seek(sec: number): boolean {
    const target = Math.min(Math.floor(Math.max(0, sec) * RATE), Math.floor(this.data.length / PACKET));
    if (target < this.next) {
      this.next = 0;
      this.pixels.fill(0);
      this.palette.fill(0xff000000);
    }
    let changed = false;
    while (this.next < target) {
      const p = this.data.subarray(this.next * PACKET, (this.next + 1) * PACKET);
      this.next++;
      if (((p[0] ?? 0) & 0x3f) === 9) changed = this.packet((p[1] ?? 0) & 0x3f, p.subarray(4, 20)) || changed;
    }
    return changed;
  }

  private packet(op: number, d: Uint8Array): boolean {
    const b = (i: number) => (d[i] ?? 0) & 0x3f;
    switch (op) {
      case 1:
        // Répété plusieurs fois par le format : seul le premier passage efface.
        if ((b(1) & 0x0f) === 0) this.pixels.fill(b(0) & 0x0f);
        return true;
      case 2:
        this.border(b(0) & 0x0f);
        return true;
      case 6:
      case 38:
        this.tile(d, op === 38);
        return true;
      case 20:
      case 24:
        this.scroll(b(0) & 0x0f, b(1), b(2), op === 24);
        return true;
      case 30:
      case 31:
        for (let i = 0; i < 8; i++) {
          const hi = b(i * 2);
          const lo = b(i * 2 + 1);
          const r = (hi >> 2) & 15;
          const g = ((hi & 3) << 2) | ((lo >> 4) & 3);
          const bl = lo & 15;
          this.palette[i + (op === 31 ? 8 : 0)] = (0xff000000 | (bl * 17 * 65536) | (g * 17 * 256) | (r * 17)) >>> 0;
        }
        return true;
      default:
        return false;
    }
  }

  private border(c: number): void {
    for (let y = 0; y < CDG_H; y++) {
      for (let x = 0; x < CDG_W; x++) {
        if (y < 12 || y >= CDG_H - 12 || x < 6 || x >= CDG_W - 6) this.pixels[y * CDG_W + x] = c;
      }
    }
  }

  private tile(d: Uint8Array, xor: boolean): void {
    const b = (i: number) => (d[i] ?? 0) & 0x3f;
    const [c0, c1] = [b(0) & 15, b(1) & 15];
    const y0 = (b(2) & 31) * 12;
    const x0 = b(3) * 6;
    if (y0 > CDG_H - 12 || x0 > CDG_W - 6) return;
    for (let y = 0; y < 12; y++) {
      const row = b(4 + y);
      for (let x = 0; x < 6; x++) {
        const i = (y0 + y) * CDG_W + x0 + x;
        const c = (row >> (5 - x)) & 1 ? c1 : c0;
        this.pixels[i] = xor ? (this.pixels[i] ?? 0) ^ c : c;
      }
    }
  }

  private scroll(c: number, h: number, v: number, copy: boolean): void {
    const dir = (n: number) => ((n >> 4) & 3) === 1 ? 1 : ((n >> 4) & 3) === 2 ? -1 : 0;
    const dx = dir(h) * 6;
    const dy = dir(v) * 12;
    if (!dx && !dy) return;
    const src = this.pixels.slice();
    for (let y = 0; y < CDG_H; y++) {
      for (let x = 0; x < CDG_W; x++) {
        const [sx, sy] = [x - dx, y - dy];
        const inside = sx >= 0 && sx < CDG_W && sy >= 0 && sy < CDG_H;
        this.pixels[y * CDG_W + x] =
          inside || copy ? (src[((sy + CDG_H) % CDG_H) * CDG_W + ((sx + CDG_W) % CDG_W)] ?? 0) : c;
      }
    }
  }

  paint(out: Uint32Array): void {
    for (let i = 0; i < this.pixels.length; i++) out[i] = this.palette[(this.pixels[i] ?? 0) & 15] ?? 0xff000000;
  }
}
