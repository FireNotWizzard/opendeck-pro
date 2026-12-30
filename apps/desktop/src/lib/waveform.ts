// Formes d'onde : lecture du format ODW1, niveaux de détail, rendu WebGL2 ou Canvas 2D.
import { blob } from './transport';

export interface Level {
  data: Uint8Array;
  n: number;
  /** Colonnes par seconde. */
  rate: number;
}
export interface Wave {
  /** Niveaux normalisés, prêts à dessiner. */
  levels: Level[];
  /** Mesures d'origine, pour les visuels et les lumières. */
  raw: Level;
}

/** En dessous (−48 dB), un morceau est du silence : l'agrandir ne montrerait que du souffle. */
const FLOOR = 0.004;

/** Valeur que `p` % des colonnes non vides ne dépassent pas, au carré : une amplitude linéaire. */
function percentile(h: Uint32Array, p: number): number {
  let left = h.reduce((s, c, i) => (i ? s + c : s), 0) * (1 - p);
  let v = 255;
  while (v > 1 && (left -= h[v] ?? 0) >= 0) v--;
  return Math.max(FLOOR, (v / 255) ** 2);
}

/**
 * Remplit la hauteur du bandeau quel que soit le niveau du fichier : une échelle par morceau, une par bande, puis une
 * correction lente qui relève les passages calmes sans les rendre aussi hauts que les passages forts.
 */
export function normalize(data: Uint8Array, n: number, rate: number): Uint8Array {
  const at = (i: number) => data[i] ?? 0;
  const top = new Uint32Array(256);
  const bands = [new Uint32Array(256), new Uint32Array(256), new Uint32Array(256)] as const;
  const step = Math.max(1, Math.round(rate));
  const blocks = new Float32Array(Math.ceil(n / step) || 1);
  for (let i = 0; i < n; i++) {
    const k = i * 4;
    const m = Math.max(at(k + 1), at(k + 2), at(k + 3));
    top[m] = (top[m] ?? 0) + 1;
    bands.forEach((h, b) => {
      const v = at(k + 1 + b);
      h[v] = (h[v] ?? 0) + 1;
    });
    const j = Math.floor(i / step);
    blocks[j] = Math.max(blocks[j] ?? 0, (m / 255) ** 2);
  }
  const whole = percentile(top, 0.97);
  const scale = bands.map((h) => 1 / Math.sqrt(whole * Math.max(percentile(h, 0.97), whole * 0.02)));
  const lift = blocks.map((_, i) => {
    const near = blocks.subarray(Math.max(0, i - 4), i + 5);
    return Math.max(0.35, near.reduce((s, v) => s + v, 0) / near.length / whole) ** -0.55;
  });
  const out = new Uint8Array(n * 4);
  for (let i = 0; i < n; i++) {
    const x = Math.max(0, i / step - 0.5);
    const j = Math.floor(x);
    const a = lift[j] ?? 1;
    const g = a + ((lift[j + 1] ?? a) - a) * (x - j);
    out[i * 4] = at(i * 4);
    for (let b = 0; b < 3; b++) out[i * 4 + 1 + b] = Math.min(255, Math.round(at(i * 4 + 1 + b) * Math.sqrt((scale[b] ?? 1) * g)));
  }
  return out;
}

export function parseWave(buf: ArrayBuffer): Wave | null {
  if (buf.byteLength < 12) return null;
  const v = new DataView(buf);
  if (v.getUint32(0, false) !== 0x4f445731) return null;
  const rate = v.getFloat32(4, true);
  const n = v.getUint32(8, true);
  if (!(rate > 0) || buf.byteLength !== 12 + n * 4) return null;
  const raw = { data: new Uint8Array(buf, 12, n * 4), n, rate };
  const levels: Level[] = [{ data: normalize(raw.data, n, rate), n, rate }];
  // Chaque niveau garde la crête de deux colonnes : aucun transitoire ne disparaît au dézoom.
  for (let l = levels[0]; l && l.n > 512; l = levels.at(-1)) {
    const m = Math.ceil(l.n / 2);
    const d = new Uint8Array(m * 4);
    for (let i = 0; i < m * 4; i++) {
      const k = (i >> 2) * 8 + (i & 3);
      d[i] = Math.max(l.data[k] ?? 0, l.data[k + 4] ?? 0);
    }
    levels.push({ data: d, n: m, rate: l.rate / 2 });
  }
  return { levels, raw };
}

/** Niveau le plus grossier qui garde au moins une colonne par pixel. */
export function pickLevel(w: Wave, pxPerSec: number): number {
  let i = 0;
  while (i + 1 < w.levels.length && (w.levels[i + 1]?.rate ?? 0) >= pxPerSec) i++;
  return i;
}

const cache = new Map<string, Promise<Wave | null>>();
/** Garde les seize dernières ; un résultat vide n'est pas retenu, l'analyse peut arriver plus tard. */
export function loadWave(id: number, overview = false): Promise<Wave | null> {
  const k = `${id}${overview ? 'o' : ''}`;
  const hit = cache.get(k);
  if (hit) {
    cache.delete(k);
    cache.set(k, hit);
    return hit;
  }
  const p = blob({ blob: 'waveform', id, overview }).then((b) => {
    const w = b && parseWave(b);
    if (!w) cache.delete(k);
    return w;
  });
  p.catch(() => cache.delete(k));
  cache.set(k, p);
  if (cache.size > 160) {
    const first = cache.keys().next().value;
    if (first !== undefined) cache.delete(first);
  }
  return p;
}
export function forgetWave(id: number): void {
  cache.delete(`${id}`);
  cache.delete(`${id}o`);
}

export type Rgb = [number, number, number];
export interface Paint {
  low: Rgb;
  mid: Rgb;
  high: Rgb;
}
export interface View {
  /** Temps affiché sous la tête de lecture, et position de celle-ci dans le canevas (0..1). */
  sec: number;
  head: number;
  pxPerSec: number;
  vertical: boolean;
  eq: Rgb;
  paint: Paint;
  /** 1 = bandes superposées, 0 = couleur unique mélangée. */
  bands: boolean;
}

const VERT = `#version 300 es
in vec2 p; void main(){ gl_Position = vec4(p, 0., 1.); }`;
const FRAG = `#version 300 es
precision highp float; precision highp int; precision highp sampler2D;
uniform sampler2D tex; uniform int w, base, n, first; uniform float frac, step_, px, split;
uniform vec2 size; uniform bool vert; uniform vec3 eq, cl, cm, ch;
out vec4 o;
vec4 at(int i){ if(i<0||i>=n) return vec4(0.); int k=base+i; return texelFetch(tex, ivec2(k%w, k/w), 0); }
void main(){
  vec2 f = gl_FragCoord.xy;
  float x = vert ? size.y - f.y : f.x;
  float y = vert ? f.x/size.x : f.y/size.y;
  float c = frac + x*step_;
  int i = int(floor(c)) + first;
  vec4 v = mix(at(i), at(i+1), fract(c));
  v *= v;
  vec3 b = pow(v.yzw, vec3(.78))*eq*vec3(.94,.8,.72);
  float d = abs(y*2.-1.);
  float e = px*1.5;
  vec3 col = vec3(0.); float a = 0.;
  if(split > .5){
    vec3 m = 1. - smoothstep(b-e, b+e, vec3(d));
    col = mix(col, cl*(.72+.28*(1.-d)), m.x); a = max(a, m.x);
    col = mix(col, cm, m.y*.92); a = max(a, m.y);
    col = mix(col, ch, m.z*.95); a = max(a, m.z);
  } else {
    float h = max(max(b.x,b.y),b.z);
    a = 1. - smoothstep(h-e, h+e, d);
    vec3 r = b/(b.x+b.y+b.z+1e-4);
    col = cl*r.x*1.5 + cm*r.y*1.4 + ch*r.z*1.4;
  }
  o = vec4(col*a, a);
}`;

interface Uniforms {
  [k: string]: WebGLUniformLocation | null;
}

/** Dessine une forme d'onde ; choisit Canvas 2D si la carte graphique n'est pas disponible. */
export class WaveRenderer {
  private gl: WebGL2RenderingContext | null = null;
  private u: Uniforms = {};
  private tex: WebGLTexture | null = null;
  private width = 4096;
  private bases: number[] = [];
  private wave: Wave | null = null;
  private readonly ctx: CanvasRenderingContext2D | null = null;
  private dirty = false;

  constructor(private readonly canvas: HTMLCanvasElement) {
    const gl = canvas.getContext('webgl2', { alpha: true, antialias: false, premultipliedAlpha: true });
    if (gl) {
      this.gl = gl;
      this.init(gl);
      canvas.addEventListener('webglcontextlost', this.lost);
      canvas.addEventListener('webglcontextrestored', this.restored);
    } else {
      this.ctx = canvas.getContext('2d');
    }
  }

  private lost = (e: Event) => e.preventDefault();
  private restored = () => {
    if (this.gl) this.init(this.gl);
    this.dirty = true;
  };

  private init(gl: WebGL2RenderingContext): void {
    const prog = gl.createProgram();
    for (const [type, src] of [[gl.VERTEX_SHADER, VERT], [gl.FRAGMENT_SHADER, FRAG]] as const) {
      const s = gl.createShader(type);
      if (!s) return;
      gl.shaderSource(s, src);
      gl.compileShader(s);
      gl.attachShader(prog, s);
    }
    gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
      console.error('shader', gl.getProgramInfoLog(prog));
      return;
    }
    gl.useProgram(prog);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    const loc = gl.getAttribLocation(prog, 'p');
    gl.enableVertexAttribArray(loc);
    gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);
    this.u = {};
    for (const k of ['w', 'base', 'n', 'first', 'frac', 'step_', 'px', 'split', 'size', 'vert', 'eq', 'cl', 'cm', 'ch']) {
      this.u[k] = gl.getUniformLocation(prog, k);
    }
    this.width = Math.min(8192, gl.getParameter(gl.MAX_TEXTURE_SIZE) as number);
    this.tex = gl.createTexture();
  }

  setWave(w: Wave | null): void {
    if (w === this.wave) return;
    this.wave = w;
    this.dirty = true;
  }

  private upload(gl: WebGL2RenderingContext, w: Wave): void {
    const total = w.levels.reduce((s, l) => s + l.n, 0);
    const rows = Math.max(1, Math.ceil(total / this.width));
    const all = new Uint8Array(this.width * rows * 4);
    this.bases = [];
    let at = 0;
    for (const l of w.levels) {
      this.bases.push(at);
      all.set(l.data, at * 4);
      at += l.n;
    }
    gl.bindTexture(gl.TEXTURE_2D, this.tex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, this.width, rows, 0, gl.RGBA, gl.UNSIGNED_BYTE, all);
    for (const p of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D, p, gl.NEAREST);
    for (const p of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, p, gl.CLAMP_TO_EDGE);
  }

  draw(v: View): void {
    const { width: cw, height: ch } = this.canvas;
    const w = this.wave;
    const len = v.vertical ? ch : cw;
    if (!w) {
      this.gl?.viewport(0, 0, cw, ch);
      this.gl?.clear(this.gl.COLOR_BUFFER_BIT);
      this.ctx?.clearRect(0, 0, cw, ch);
      return;
    }
    const li = pickLevel(w, v.pxPerSec);
    const level = w.levels[li];
    if (!level) return;
    const start = (v.sec - (len * v.head) / v.pxPerSec) * level.rate;
    const first = Math.floor(start);
    const step = level.rate / v.pxPerSec;
    const gl = this.gl;
    if (gl) {
      if (this.dirty) {
        this.upload(gl, w);
        this.dirty = false;
      }
      const u = this.u;
      gl.viewport(0, 0, cw, ch);
      gl.uniform1i(u.w ?? null, this.width);
      gl.uniform1i(u.base ?? null, this.bases[li] ?? 0);
      gl.uniform1i(u.n ?? null, level.n);
      gl.uniform1i(u.first ?? null, first);
      gl.uniform1f(u.frac ?? null, start - first);
      gl.uniform1f(u.step_ ?? null, step);
      gl.uniform1f(u.px ?? null, 2 / (v.vertical ? cw : ch));
      gl.uniform1f(u.split ?? null, v.bands ? 1 : 0);
      gl.uniform2f(u.size ?? null, cw, ch);
      gl.uniform1i(u.vert ?? null, v.vertical ? 1 : 0);
      gl.uniform3fv(u.eq ?? null, v.eq);
      gl.uniform3fv(u.cl ?? null, v.paint.low);
      gl.uniform3fv(u.cm ?? null, v.paint.mid);
      gl.uniform3fv(u.ch ?? null, v.paint.high);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    } else if (this.ctx) {
      this.ctx.clearRect(0, 0, cw, ch);
      strokeWave(this.ctx, 1, level, first, step, len, v.vertical ? cw : ch, v);
    }
  }

  dispose(): void {
    this.canvas.removeEventListener('webglcontextlost', this.lost);
    this.canvas.removeEventListener('webglcontextrestored', this.restored);
    // Pas de `loseContext` : React peut remonter le même canevas aussitôt après.
    if (this.gl && this.tex) this.gl.deleteTexture(this.tex);
    this.tex = null;
  }
}

const css = (c: Rgb, a = 1) => `rgba(${c.map((x) => Math.round(x * 255)).join(',')},${a})`;

/** `soft` : sur une vue très dézoomée, les crêtes d'aigu recouvriraient tout ; on les laisse au second plan. */
function strokeWave(g: CanvasRenderingContext2D, soft: number, l: Level, first: number, step: number, len: number, across: number, v: Pick<View, 'eq' | 'paint' | 'vertical'>): void {
  const mid = across / 2;
  const share = [0.94, 0.8 * soft, 0.72 * soft * soft];
  [v.paint.low, v.paint.mid, v.paint.high].forEach((c, k) => {
    g.fillStyle = css(c, k ? 0.92 : 0.85);
    g.beginPath();
    for (let x = 0; x < len; x++) {
      const i = first + Math.floor(x * step);
      if (i < 0 || i >= l.n) continue;
      const a = (l.data[i * 4 + k + 1] ?? 0) / 255;
      const h = Math.min(1, (a * a) ** 0.78 * (v.eq[k] ?? 1) * (share[k] ?? 1)) * mid;
      if (v.vertical) g.rect(mid - h, x, h * 2, 1);
      else g.rect(x, mid - h, 1, h * 2);
    }
    g.fill();
  });
}

const softness = (w: Wave, l: Level) => Math.max(0.55, 1 - 0.09 * w.levels.indexOf(l));

/** Vue d'ensemble du morceau entier, dessinée une seule fois. */
export function drawOverview(c: HTMLCanvasElement, w: Wave | null, paint: Paint, from = 0, to = 1): void {
  const g = c.getContext('2d');
  if (!g) return;
  g.clearRect(0, 0, c.width, c.height);
  const l = w && w.levels[pickLevel(w, (c.width * (w.levels[0]?.rate ?? 1)) / Math.max(1, (w.levels[0]?.n ?? 1) * (to - from)))];
  if (!l) return;
  strokeWave(g, softness(w, l), l, Math.floor(from * l.n), (l.n * (to - from)) / c.width, c.width, c.height, { eq: [1, 1, 1], paint, vertical: false });
}

/** Portion de morceau dans un rectangle : clips du montage, échelle et décalage libres. */
export function drawSpan(g: CanvasRenderingContext2D, w: Wave, paint: Paint, box: { x: number; y: number; w: number; h: number }, sec: number, pxPerSec: number): void {
  const l = w.levels[pickLevel(w, pxPerSec)];
  if (!l || box.w < 1) return;
  g.save();
  g.translate(Math.round(box.x), Math.round(box.y));
  strokeWave(g, softness(w, l), l, Math.floor(sec * l.rate), l.rate / pxPerSec, Math.round(box.w), box.h, { eq: [1, 1, 1], paint, vertical: false });
  g.restore();
}

/** Niveaux grave, médium, aigu à un instant : anime les visuels sans analyse supplémentaire. */
export function levelsAt(w: Wave, sec: number): Rgb {
  const l = w.raw;
  const i = Math.floor(sec * l.rate) * 4;
  const f = (k: number) => ((l.data[i + k] ?? 0) / 255) ** 2;
  return sec < 0 ? [0, 0, 0] : [f(1), f(2), f(3)];
}

export function hexRgb(hex: string): Rgb {
  const n = parseInt(hex.slice(1), 16);
  return Number.isFinite(n) ? [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255] : [1, 1, 1];
}
export const mixRgb = (a: Rgb, b: Rgb, t: number): Rgb => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];

export function paintFor(hex: string, day: boolean): Paint {
  const c = hexRgb(hex);
  return day
    ? { low: mixRgb(c, [0.1, 0.1, 0.12], 0.1), mid: mixRgb(c, [0.1, 0.1, 0.12], 0.45), high: [0.1, 0.1, 0.12] }
    : { low: mixRgb(c, [0, 0, 0], 0.32), mid: mixRgb(c, [1, 1, 1], 0.1), high: mixRgb(c, [1, 1, 1], 0.86) };
}

/** Couleurs par fréquence : graves en rouge orangé, médiums en vert, aigus en bleu clair. */
const SPECTRUM = {
  night: { low: hexRgb('#ff4b26'), mid: hexRgb('#35c96b'), high: hexRgb('#7fd8ff') },
  day: { low: hexRgb('#dd3a17'), mid: hexRgb('#14985a'), high: hexRgb('#1668b8') },
} satisfies Record<string, Paint>;
export const spectrum = (day: boolean): Paint => (day ? SPECTRUM.day : SPECTRUM.night);
