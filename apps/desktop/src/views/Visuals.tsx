import { useEffect, useRef, useState } from 'react';
import { CDG_H, CDG_W, Cdg } from '../lib/cdg';
import { engineState, headOf } from '../lib/engine';
import { clamp } from '../lib/format';
import { useCanvasSize, useFrame } from '../lib/hooks';
import { setLang, tr } from '../lib/i18n';
import { lineAt, useLyrics } from '../lib/lyrics';
import { prefs, setPrefs, usePrefs, type Prefs } from '../lib/prefs';
import { useApp } from '../lib/store';
import { blob } from '../lib/transport';
import type { DeckState, EngineState } from '../lib/types';
import { hexRgb, levelsAt, type Rgb, type Wave } from '../lib/waveform';
import { Btn, Seg } from '../ui/controls';
import { useWave } from './Waves';

type Scene = Prefs['visual'];
export const SCENES = (): { v: Scene; label: string }[] => [{ v: 'tunnel', label: 'Tunnel' }, { v: 'spectrum', label: tr('Relief', 'Ridges') }, { v: 'liquid', label: tr('Liquide', 'Liquid') }, { v: 'grid', label: tr('Grille', 'Grid') }];

/** Part d'un deck dans ce que le public entend, 0 à 1. */
export function audible(e: Pick<EngineState, 'crossfader'>, d: Pick<DeckState, 'playing' | 'fader' | 'assign'>): number {
  if (!d.playing) return 0;
  const side = d.assign === 0 ? Math.min(1, 1 - e.crossfader) : d.assign === 2 ? Math.min(1, 1 + e.crossfader) : 1;
  return d.fader * Math.max(0, side);
}

const VERT = '#version 300 es\nin vec2 p; void main(){ gl_Position=vec4(p,0.,1.); }';
const FRAG = `#version 300 es
precision highp float;
uniform vec2 res; uniform float t, beat, travel; uniform vec3 lv, a, b; uniform int scene; uniform sampler2D hist;
out vec4 o;
float h(vec2 p){ return fract(sin(dot(p,vec2(41.3,289.1)))*43758.5453); }
float n(vec2 p){ vec2 i=floor(p), f=fract(p); f=f*f*(3.-2.*f);
  return mix(mix(h(i),h(i+vec2(1,0)),f.x),mix(h(i+vec2(0,1)),h(i+vec2(1,1)),f.x),f.y); }
float fbm(vec2 p){ float s=0., k=.5; for(int i=0;i<5;i++){ s+=k*n(p); p=mat2(1.6,1.2,-1.2,1.6)*p; k*=.5; } return s; }
vec3 lev(float x){ return texture(hist, vec2(x,.5)).rgb; }
void main(){
  vec2 uv=(gl_FragCoord.xy*2.-res)/res.y;
  vec3 c=vec3(0.);
  float kick=lv.x*exp(-beat*2.6);
  if(scene==0){
    float r=length(uv), g=atan(uv.y,uv.x);
    float z=.55/max(r,.04)+travel*.9;
    float sides=g+sin(z*.25+t*.1)*.6;
    float ring=smoothstep(.34,.5,abs(fract(z)-.5));
    float spoke=smoothstep(.46,.5,abs(fract(sides*8./3.14159)-.5));
    vec3 l=lev(clamp(1.-r*.5,0.,1.));
    float fog=smoothstep(.03,.9,r);
    c=mix(a,b,.5+.5*sin(z*.6))*ring*(.25+l.x*1.5)*fog;
    c+=b*spoke*(.1+l.z*1.3)*fog;
    c+=a*kick*.35*smoothstep(.55,.0,r);
  } else if(scene==1){
    c=vec3(0.);
    float y=uv.y*.5+.5;
    for(int i=0;i<26;i++){
      float k=1.-float(i)/25.;
      float base=.08+k*.66;
      float x=uv.x*(.62+k*.22);
      float env=exp(-x*x*3.2);
      vec3 l=lev(clamp(1.-k*.92-abs(x)*.05,0.,1.));
      float w=(n(vec2(x*7.+float(i)*3.1, float(i)*1.7))*l.y*.9+n(vec2(x*26.,float(i)))*l.z*.5+l.x*.55)*env*.26;
      float line=base+w;
      if(y<line-.0015){ c=vec3(0.); }
      float e=smoothstep(3.2/res.y,0.,abs(y-line));
      c=mix(c, mix(a,b,k)*(1.15-k*.6), e);
    }
  } else if(scene==2){
    vec2 p=uv*1.3;
    vec2 q=vec2(fbm(p+t*.06),fbm(p+vec2(5.2,1.3)-t*.05));
    float f=fbm(p+q*(1.8+lv.y*1.6)+travel*.05);
    float ink=smoothstep(.35,.75,f);
    c=mix(b*.16,a,ink)*(.35+lv.x*.8+kick*.25);
    c=mix(c,b,smoothstep(.62,.9,q.x+lv.z*.25)*.85);
    c*=1.-.35*dot(uv,uv)*.4;
  } else {
    float hor=.08;
    if(uv.y<hor){
      float z=.42/(hor-uv.y+.012);
      vec2 g=vec2(uv.x*z, z+travel*1.6);
      vec2 w=fwidth(g)*1.4;
      vec2 l=smoothstep(w,vec2(0.),abs(fract(g-.5)-.5));
      float fog=exp(-z*.11);
      vec3 ll=lev(clamp(1.-z*.04,0.,1.));
      c=a*max(l.x,l.y)*fog*(.35+ll.x*1.3)+a*.05*fog;
    } else {
      float d=length(uv-vec2(0.,.42));
      float sun=smoothstep(.42+kick*.05,.41+kick*.05,d);
      float cut=step(.0,sin((uv.y-.06)*70.)+(uv.y-.12)*5.);
      c=mix(b,a,clamp((uv.y-.1)*1.3,0.,1.))*sun*mix(cut,1.,step(.42,uv.y))*(.7+lv.y*.4);
      c+=b*.35*exp(-(uv.y-hor)*7.)*(.4+lv.x);
      c+=vec3(1.)*step(.9975,h(floor(gl_FragCoord.xy/3.)))*lv.z*.8*(1.-sun);
    }
  }
  c+=(h(gl_FragCoord.xy+t)-.5)/160.;
  o=vec4(pow(max(c,0.),vec3(.85)),1.);
}`;

class Stage {
  private readonly u: Record<string, WebGLUniformLocation | null> = {};
  constructor(private readonly gl: WebGL2RenderingContext) {
    const prog = gl.createProgram();
    for (const [type, src] of [[gl.VERTEX_SHADER, VERT], [gl.FRAGMENT_SHADER, FRAG]] as const) {
      const s = gl.createShader(type);
      if (!s) continue;
      gl.shaderSource(s, src);
      gl.compileShader(s);
      gl.attachShader(prog, s);
    }
    gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(prog) ?? 'shader');
    gl.useProgram(prog);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    const loc = gl.getAttribLocation(prog, 'p');
    gl.enableVertexAttribArray(loc);
    gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);
    for (const k of ['res', 't', 'beat', 'travel', 'lv', 'a', 'b', 'scene']) this.u[k] = gl.getUniformLocation(prog, k);
    gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
    for (const p of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D, p, gl.LINEAR);
    for (const p of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, p, gl.CLAMP_TO_EDGE);
  }

  draw(s: { t: number; beat: number; travel: number; lv: Rgb; a: Rgb; b: Rgb; scene: number; hist: Uint8Array }): void {
    const { gl, u } = this;
    gl.viewport(0, 0, gl.drawingBufferWidth, gl.drawingBufferHeight);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, s.hist.length / 4, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, s.hist);
    gl.uniform2f(u.res ?? null, gl.drawingBufferWidth, gl.drawingBufferHeight);
    gl.uniform1f(u.t ?? null, s.t);
    gl.uniform1f(u.beat ?? null, s.beat);
    gl.uniform1f(u.travel ?? null, s.travel);
    gl.uniform3fv(u.lv ?? null, s.lv);
    gl.uniform3fv(u.a ?? null, s.a);
    gl.uniform3fv(u.b ?? null, s.b);
    gl.uniform1i(u.scene ?? null, s.scene);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }
}

/** Image vidéo du morceau, demandée au rythme où elle arrive et fondue selon le mixage. */
function VideoLayer({ d, weight }: { d: number; weight: React.RefObject<number[]> }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    let live = true;
    const loop = async () => {
      while (live) {
        const t0 = performance.now();
        if ((weight.current[d] ?? 0) > 0.01) {
          const b = await blob({ blob: 'video', deck: d }).catch(() => null);
          const c = ref.current;
          if (b && c && live) {
            const img = await createImageBitmap(new Blob([b], { type: 'image/jpeg' })).catch(() => null);
            if (img) {
              if (c.width !== img.width) [c.width, c.height] = [img.width, img.height];
              c.getContext('2d')?.drawImage(img, 0, 0);
              img.close();
            }
          }
        }
        await new Promise((r) => setTimeout(r, Math.max(8, 40 - (performance.now() - t0))));
      }
    };
    void loop();
    return () => {
      live = false;
    };
  }, [d, weight]);
  useFrame(() => {
    if (ref.current) ref.current.style.opacity = String(weight.current[d] ?? 0);
  });
  return <canvas ref={ref} className="vis-video" width={16} height={9} />;
}

function LyricsLayer({ d, weight }: { d: number; weight: React.RefObject<number[]> }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [g, setG] = useState<Cdg | null>(null);
  useEffect(() => {
    let live = true;
    blob({ blob: 'cdg', deck: d }).then((b) => live && b && setG(new Cdg(new Uint8Array(b)))).catch(() => undefined);
    return () => {
      live = false;
    };
  }, [d]);
  useFrame(() => {
    const c = ref.current;
    if (!c || !g) return;
    c.style.opacity = String(weight.current[d] ?? 0);
    if (!g.seek(headOf(d))) return;
    const x = c.getContext('2d');
    const img = x?.createImageData(CDG_W, CDG_H);
    if (!x || !img) return;
    g.paint(new Uint32Array(img.data.buffer));
    x.putImageData(img, 0, 0);
  });
  return <canvas ref={ref} className="vis-lyrics" width={CDG_W} height={CDG_H} />;
}

/** Paroles en grand : la ligne chantée au centre, la précédente et la suivante autour. */
function Karaoke({ d, id }: { d: number; id: number }) {
  const { lyrics } = useLyrics(id);
  const [at, setAt] = useState(-1);
  const bar = useRef<HTMLElement>(null);
  const lines = lyrics?.synced ? lyrics.lines : [];
  useFrame(() => {
    const head = headOf(d);
    const n = lineAt(lines, head);
    if (n !== at) setAt(n);
    // Une barre avance jusqu'à la ligne suivante : on sait quand reprendre après un passage instrumental.
    const [a, b] = [lines[n]?.t ?? 0, lines[n + 1]?.t ?? null];
    if (bar.current) bar.current.style.transform = `scaleX(${b === null || b - a < 0.1 ? 0 : clamp((head - a) / (b - a), 0, 1)})`;
  });
  if (!lines.length) return null;
  return (
    <div className="karaoke" data-testid="karaoke">
      <p>{lines[at - 1]?.text}</p>
      <p className="now" key={at}>{lines[at]?.text || '♪'}</p>
      <i ref={bar} />
      <p>{lines[at + 1]?.text}</p>
    </div>
  );
}

const HIST = 128;

/** Fenêtre des visuels : à glisser sur un second écran ou un projecteur. */
export function Visuals() {
  const lang = useApp((a) => a.settings.lang);
  setLang(lang);
  const scene = usePrefs((s) => s.visual);
  const karaoke = usePrefs((s) => s.karaoke);
  const colors = usePrefs((s) => s.colors);
  const decks = useApp((a) => a.decks);
  const waves: (Wave | null)[] = [
    useWave(decks[0]?.track?.id ?? null, decks[0]?.track?.analyzed ?? false), useWave(decks[1]?.track?.id ?? null, decks[1]?.track?.analyzed ?? false),
    useWave(decks[2]?.track?.id ?? null, decks[2]?.track?.analyzed ?? false), useWave(decks[3]?.track?.id ?? null, decks[3]?.track?.analyzed ?? false),
  ];
  const ref = useRef<HTMLCanvasElement | null>(null);
  const size = useCanvasSize();
  const stage = useRef<Stage | null>(null);
  const [error, setError] = useState('');
  const weight = useRef<number[]>([0, 0, 0, 0]);
  const st = useRef({ travel: 0, last: 0, lv: [0, 0, 0] as Rgb, a: hexRgb(colors[0]), b: hexRgb(colors[1]), hist: new Uint8Array(HIST * 4), title: -1 });
  const [lead, setLead] = useState(0);
  const [idle, setIdle] = useState(false);
  const timer = useRef(0);

  useEffect(() => {
    const gl = ref.current?.getContext('webgl2', { alpha: false, antialias: false });
    if (!gl) return setError(tr('Cet ordinateur n’affiche pas de WebGL : seuls la vidéo et les paroles sont disponibles.', 'WebGL is not available on this computer: only video and lyrics can be shown.'));
    try {
      stage.current = new Stage(gl);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }, []);

  useFrame((now) => {
    const e = engineState();
    const s = st.current;
    const dt = Math.min(0.1, (now - s.last) / 1000);
    s.last = now;
    const w = e.decks.map((d) => audible(e, d));
    const sum = w.reduce((x, y) => x + y, 0);
    weight.current = w.map((x, i) => {
      const t = sum > 0 ? x / sum : 0;
      return (weight.current[i] ?? 0) + (t - (weight.current[i] ?? 0)) * Math.min(1, dt * 6);
    });
    const best = w.indexOf(Math.max(...w));
    if (sum > 0 && best !== lead && (w[best] ?? 0) > (w[lead] ?? 0) * 1.25) setLead(best);
    const mixAt = (back: number): Rgb => {
      const r: Rgb = [0, 0, 0];
      w.forEach((x, i) => {
        const wave = waves[i];
        if (!wave || x <= 0) return;
        const l = levelsAt(wave, headOf(i) - back);
        for (const k of [0, 1, 2] as const) r[k] += l[k] * x;
      });
      return r;
    };
    const lv = mixAt(0);
    // Montée rapide, descente lente : ça pulse sans clignoter.
    for (const k of [0, 1, 2] as const) s.lv[k] += (Math.min(1, lv[k]) - s.lv[k]) * Math.min(1, dt * (lv[k] > s.lv[k] ? 18 : 5));
    s.travel += dt * (0.12 + (e.clockBpm / 60) * 0.35 * Math.min(1, sum) + s.lv[0] * 0.8);
    for (let i = 0; i < HIST; i++) {
      const l = mixAt((1 - i / (HIST - 1)) * 2.4);
      for (const k of [0, 1, 2] as const) s.hist[i * 4 + k] = Math.min(255, l[k] * 255);
    }
    const other = w.map((x, i) => ({ x: i === best ? -1 : x, i })).sort((p, q) => q.x - p.x)[0]?.i ?? 1;
    for (const [to, from] of [[s.a, hexRgb(colors[best as 0] ?? colors[0])], [s.b, hexRgb(colors[other as 0] ?? colors[1])]] as const) for (const k of [0, 1, 2] as const) to[k] += (from[k] - to[k]) * Math.min(1, dt * 2);
    const beat = e.clockBeat - Math.floor(e.clockBeat);
    stage.current?.draw({ t: now / 1000, beat, travel: s.travel, lv: s.lv, a: s.a, b: s.b, scene: SCENES().findIndex((x) => x.v === scene), hist: s.hist });
  });

  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      const n = SCENES()[Number(e.key) - 1];
      if (n) setPrefs({ visual: n.v });
      if (e.key === 'p') setPrefs({ karaoke: !prefs().karaoke });
      if (e.key === 'f' || e.key === 'F11') {
        e.preventDefault();
        void (document.fullscreenElement ? document.exitFullscreen() : document.documentElement.requestFullscreen()).catch(() => undefined);
      }
    };
    window.addEventListener('keydown', key);
    return () => window.removeEventListener('keydown', key);
  }, []);
  const wake = () => {
    setIdle(false);
    clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setIdle(true), 2_500);
  };
  const t = decks[lead]?.track;
  return (
    <div className="visuals" data-idle={idle || undefined} onPointerMove={wake} onDoubleClick={() => void document.documentElement.requestFullscreen().catch(() => undefined)}>
      <canvas ref={(c) => {
        ref.current = c;
        size(c);
      }} />
      {decks.map((d, i) => (d.hasVideo ? <VideoLayer key={`v${i}-${d.loadId}`} d={i} weight={weight} /> : null))}
      {decks.map((d, i) => (d.hasLyrics ? <LyricsLayer key={`l${i}-${d.loadId}`} d={i} weight={weight} /> : null))}
      {karaoke && t && !decks[lead]?.hasLyrics && <Karaoke key={t.id} d={lead} id={t.id} />}
      {error && <p className="vis-error">{error}</p>}
      {t && !decks[lead]?.hasLyrics && <div className="vis-title" key={t.id}><b>{t.title}</b><span>{t.artist}</span></div>}
      <div className="vis-bar"><Seg<Scene> label={tr('Scène', 'Scene')} value={scene} options={SCENES()} onChange={(visual) => setPrefs({ visual })} /><Btn small on={karaoke} onClick={() => setPrefs({ karaoke: !karaoke })}>{tr('Paroles', 'Lyrics')}</Btn><small>{tr('F : plein écran. 1 à 4 : scène. P : paroles.', 'F: full screen. 1 to 4: scene. P: lyrics.')}</small></div>
    </div>
  );
}
