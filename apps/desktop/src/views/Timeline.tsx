import { ChevronDown, Magnet, Play, Redo2, Scissors, Square, Trash2, Undo2, ZoomIn, ZoomOut } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useDrop } from '../lib/drag';
import { previewPos } from '../lib/engine';
import { bpm, clamp, db, fileName, percent, time } from '../lib/format';
import { beatAt, timeAt } from '../lib/grid';
import { useAsync, useCanvasSize, useFrame } from '../lib/hooks';
import { num, tr } from '../lib/i18n';
import { confirm, fail, menuUnder, openMenu, pick, prompt, toast, type MenuItem } from '../lib/overlay';
import { usePrefs } from '../lib/prefs';
import { job, run, useApp, useStore } from '../lib/store';
import { CANVAS_FONT, SECTION_COLORS, useDeckPaint } from '../lib/theme';
import {
  PARAMS, clipEnd, clipLen, emptyAutomation, getCurve, projectLen, setCurve, snapTo, split, trimStart, valueAt, type ParamId,
} from '../lib/timeline';
import { call } from '../lib/transport';
import type { AudioFormat, Clip, FxSetup, Point, Project, StemsInfo, TransitionStyle } from '../lib/types';
import { detailsOf, edit, forgetDetails, freshProject, openProject, paramLabel, redo, saveProject, studio, undo, useStudio, type Details } from '../lib/studio';
import { drawSpan, loadWave, type Wave } from '../lib/waveform';
import { Btn, Empty, Field, Knob, Seg, Select, cx } from '../ui/controls';
import { nameOf, presetMenu, useUserFx } from './Fx';

const LANE = 92;
const RULER = 24;
type Assets = Record<number, { wave: Wave | null; info: Details | null }>;

/** Formes d'onde et grilles des morceaux présents, chargées une fois chacune. */
function useAssets(clips: Clip[]): Assets {
  const [a, setA] = useState<Assets>({});
  const version = useStore((s) => s.library);
  useEffect(() => forgetDetails(), [version]);
  const ids = [...new Set(clips.map((c) => c.trackId))].sort((x, y) => x - y).join(',');
  useEffect(() => {
    let live = true;
    ids.split(',').filter(Boolean).map(Number).forEach((id) => {
      Promise.all([loadWave(id).catch(() => null), detailsOf(id)]).then(([wave, info]) => live && setA((o) => ({ ...o, [id]: { wave, info } }))).catch(fail);
    });
    return () => {
      live = false;
    };
  }, [ids, version]);
  return a;
}

const play = (from: number) => run({ op: 'timelinePlay', project: studio().project, from });
export function togglePlay(playing: boolean): void {
  if (!playing) return void play(studio().cursor);
  useStudio.setState({ cursor: previewPos() });
  void run({ op: 'timelineStop' });
}

async function addTracks(ids: number[], at: number | null, lane: number, beats: number, style: TransitionStyle): Promise<void> {
  try {
    const cur = studio().project;
    // En fin de montage, la suite s'enchaîne d'elle-même ; ailleurs, le morceau va là où on le lâche.
    const last = cur.clips.at(-1);
    const built = await call<Project>({ op: 'timelineBuild', name: cur.name, ids, beats, style });
    const stamp = Date.now().toString(36);
    const fresh = built.clips.map((c, i) => ({ ...c, id: `${stamp}-${i}` }));
    if (!last || at !== null) {
      const start = at ?? 0;
      edit((p) => ({ ...p, clips: [...p.clips, ...fresh.map((c, i) => ({ ...c, start: c.start + start, lane: (lane + i) % 4 }))] }));
      return;
    }
    const base = [...cur.clips, ...fresh.map((c, i) => ({ ...c, start: c.start + clipEnd(last), lane: (last.lane + 1 + i) % 2 }))];
    const joined = await call<Project>({ op: 'timelineTransition', project: { ...cur, clips: base }, from: cur.clips.length - 1, to: cur.clips.length, beats, style });
    const move = (joined.clips.find((c) => c.id === fresh[0]?.id)?.start ?? 0) - clipEnd(last);
    edit((p) => ({ ...p, clips: joined.clips.map((c) => (fresh.some((f, i) => i > 0 && f.id === c.id) ? { ...c, start: c.start + move } : c)) }));
  } catch (e) {
    fail(e);
  }
}

function Toolbar({ playing, trans, setTrans }: { playing: boolean; trans: { beats: number; style: TransitionStyle }; setTrans: (t: { beats: number; style: TransitionStyle }) => void }) {
  const { project, past, future, sel, tool, param, snap, saved } = useStudio();
  const selected = useStore((s) => s.selected);
  const [busy, setBusy] = useState(false);
  const set = useStudio.setState;
  const files = (el: HTMLElement) => {
    void call<{ name: string; updatedAt: number; data: Project }[]>({ op: 'docList', kind: 'timeline' }).then((docs) => menuUnder(el, [
      { label: tr('Nouveau montage', 'New project'), run: () => void saveProject().then(() => openProject(freshProject())) },
      { label: tr('Renommer…', 'Rename…'), run: () => void rename() },
      ...(docs.length ? [{ sep: true, label: '' }] : []),
      ...docs.map((d): MenuItem => ({
        label: d.name, checked: d.name === project.name, items: [
          { label: tr('Ouvrir', 'Open'), run: () => void saveProject().then(() => openProject({ ...d.data, name: d.name })) },
          { label: tr('Supprimer', 'Delete'), danger: true, run: () => void confirm(tr('Supprimer ce montage ?', 'Delete this project?'), d.name, tr('Supprimer', 'Delete')).then((ok) => {
            if (!ok) return;
            void run({ op: 'docDelete', kind: 'timeline', name: d.name });
            if (d.name === project.name) openProject(freshProject());
          }) },
        ],
      })),
    ])).catch(fail);
  };
  const rename = async () => {
    const old = studio().project.name;
    const name = await prompt(tr('Nom du montage', 'Project name'), old);
    if (!name || name === old) return;
    edit((p) => ({ ...p, name }));
    await saveProject();
    await run({ op: 'docDelete', kind: 'timeline', name: old });
  };
  const build = async () => {
    if (project.clips.length && !(await confirm(tr('Remplacer le montage ?', 'Replace the project?'), tr('Vous pourrez annuler avec Ctrl+Z.', 'You can undo with Ctrl+Z.'), tr('Remplacer', 'Replace'), false))) return;
    call<Project>({ op: 'timelineBuild', name: project.name, ids: selected.map((t) => t.id), ...trans }).then((p) => edit(() => p)).catch(fail);
  };
  const link = async () => {
    const i = project.clips.flatMap((c, k) => (sel.includes(c.id) ? [k] : []));
    const pairs = i.length > 1 ? i.slice(1).map((b, k) => [i[k] ?? 0, b] as const) : i[0] !== undefined && i[0] > 0 ? [[i[0] - 1, i[0]] as const] : [];
    try {
      let p = project;
      for (const [from, to] of pairs) p = await call<Project>({ op: 'timelineTransition', project: p, from, to, ...trans });
      edit(() => p);
    } catch (e) {
      fail(e);
    }
  };
  const out = async (format: AudioFormat) => {
    const [dir] = await pick({ title: tr('Dossier de l’export', 'Export folder'), folder: true });
    if (!dir) return;
    setBusy(true);
    try {
      const r = await job<{ file: string; seconds: number }>({ op: 'timelineExport', project, format, dir });
      toast('success', tr(`${fileName(r.file)} exporté, avec sa feuille CUE et sa liste de morceaux`, `${fileName(r.file)} exported, with its CUE sheet and tracklist`));
    } catch (e) {
      fail(e);
    }
    setBusy(false);
  };
  const styles: { v: TransitionStyle; label: string }[] = [
    { v: 'bassSwap', label: tr('Échange des basses', 'Bass swap') }, { v: 'crossfade', label: tr('Fondu', 'Fade') }, { v: 'filter', label: tr('Filtre', 'Filter') }, { v: 'stemBlend', label: tr('Stems', 'Stems') },
  ];
  return (
    <div className="tl-bar">
      <Btn onClick={(e) => files(e.currentTarget)}>{project.name} <ChevronDown size={13} /></Btn>
      <small className="tl-saved">{project.clips.length ? (saved ? tr('Enregistré', 'Saved') : tr('Modifié', 'Edited')) : ''}</small>
      <Btn on={playing} disabled={!project.clips.length} data-testid="tl-play" aria-label={playing ? tr('Arrêter', 'Stop') : tr('Lire le montage', 'Play project')} onClick={() => togglePlay(playing)}>{playing ? <Square size={13} fill="currentColor" /> : <Play size={13} fill="currentColor" />}</Btn>
      <Btn small disabled={!past.length} aria-label={tr('Annuler', 'Undo')} title={tr('Annuler (Ctrl Z)', 'Undo (Ctrl Z)')} onClick={undo}><Undo2 size={13} /></Btn>
      <Btn small disabled={!future.length} aria-label={tr('Rétablir', 'Redo')} title={tr('Rétablir (Ctrl Y)', 'Redo (Ctrl Y)')} onClick={redo}><Redo2 size={13} /></Btn>
      <Seg<'clips' | 'curves'> label={tr('Outil', 'Tool')} value={tool} options={[{ v: 'clips', label: tr('Clips', 'Clips') }, { v: 'curves', label: tr('Courbes', 'Curves') }]} onChange={(v) => set({ tool: v })} />
      <Select label={tr('Courbe affichée', 'Displayed curve')} value={param} options={(Object.keys(PARAMS) as ParamId[]).map((p) => ({ v: p, label: paramLabel(p) }))} onChange={(p) => set({ param: p })} />
      <span className="tl-snap"><Magnet size={13} /><Select<number> label={tr('Aimantation', 'Snap')} value={snap} options={[{ v: 0, label: tr('Libre', 'Off') }, { v: 1, label: tr('Temps', 'Beat') }, { v: 4, label: tr('Mesure', 'Bar') }, { v: 16, label: tr('Phrase', 'Phrase') }]} onChange={(v) => set({ snap: v as 0 })} /></span>
      <Btn small disabled={!sel.length} title={tr('Couper à la tête de lecture (S)', 'Split at the playhead (S)')} onClick={splitHere}><Scissors size={13} /></Btn>
      <Btn small disabled={!sel.length} title={tr('Supprimer (Suppr)', 'Delete (Del)')} onClick={removeSel}><Trash2 size={13} /></Btn>
      <span className="grow" />
      <Select<TransitionStyle> label={tr('Style de transition', 'Transition style')} value={trans.style} options={styles} onChange={(style) => setTrans({ ...trans, style })} />
      <Select label={tr('Longueur', 'Length')} value={trans.beats} options={[8, 16, 32, 64, 128].map((b) => ({ v: b, label: tr(`${b} temps`, `${b} beats`) }))} onChange={(beats) => setTrans({ ...trans, beats })} />
      <Btn small disabled={!sel.length || project.clips.length < 2} title={tr('Enchaîne les clips sélectionnés, ou le clip choisi avec le précédent', 'Blend the selected clips, or the chosen clip with the previous one')} onClick={() => void link()}>{tr('Enchaîner', 'Blend')}</Btn>
      <Btn disabled={!selected.length} onClick={() => void build()}>{tr(`Monter la sélection (${selected.length})`, `Build from selection (${selected.length})`)}</Btn>
      <Btn className="primary" disabled={!project.clips.length || busy} onClick={(e) => menuUnder(e.currentTarget, (['wav', 'flac', 'ogg', 'mp3'] as const).map((f) => ({ label: f.toUpperCase(), run: () => void out(f) })))}>{busy ? <span className="spin" /> : null} {tr('Exporter', 'Export')}</Btn>
    </div>
  );
}

function splitHere(): void {
  const { sel, cursor } = studio();
  edit((p) => {
    let done = false;
    const clips = p.clips.flatMap((c) => {
      const r = sel.includes(c.id) ? split(c, cursor, `${c.id}-${Math.round(cursor * 1000)}`) : null;
      if (r) done = true;
      return r ?? [c];
    });
    return done ? { ...p, clips } : p;
  });
}
function removeSel(): void {
  const { sel } = studio();
  if (sel.length) edit((p) => ({ ...p, clips: p.clips.filter((c) => !sel.includes(c.id)) }));
}
const patchClip = (id: string, f: (c: Clip) => Clip, merge = false) => edit((p) => ({ ...p, clips: p.clips.map((c) => (c.id === id ? f(c) : c)) }), merge);

function Inspector({ assets }: { assets: Assets }) {
  const { project, sel, param } = useStudio();
  const c = project.clips.find((x) => x.id === sel[0]);
  const user = useUserFx();
  if (!c) {
    return (
      <aside className="tl-side">
        <h3>{tr('Montage', 'Project')}</h3>
        <dl><dt>{tr('Durée', 'Length')}</dt><dd>{time(projectLen(project))}</dd><dt>Clips</dt><dd>{project.clips.length}</dd></dl>
        <Knob size={44} label="Master" value={project.masterDb} min={-24} max={12} reset={0} format={(v) => db(v)} onChange={(masterDb) => edit((p) => ({ ...p, masterDb }), true)} />
        <p className="hint">{tr('Cliquez un clip pour le régler. Maj + clic pour en choisir plusieurs.', 'Click a clip to adjust it. Shift + click to select several.')}</p>
      </aside>
    );
  }
  const info = assets[c.trackId]?.info;
  const curve = getCurve(c.automation, param);
  const fx: FxSetup = c.fx ?? { kind: 'none', params: [0, 0, 0], wet: 0, beats: 1 };
  return (
    <aside className="tl-side">
      <strong>{c.title}</strong><small>{c.artist}</small>
      <dl>
        <dt>{tr('Début', 'Start')}</dt><dd>{time(c.start, true)}</dd>
        <dt>{tr('Durée', 'Length')}</dt><dd>{time(clipLen(c), true)}</dd>
        <dt>{tr('Extrait', 'Range')}</dt><dd>{time(c.sourceIn)} – {time(c.sourceOut)}</dd>
        {info?.track.camelot && <><dt>{tr('Tonalité', 'Key')}</dt><dd>{info.track.camelot}</dd></>}
      </dl>
      {c.bpm > 0 && (
        <label className="line">BPM
          <Field type="number" step={0.1} min={40} max={250} width={82} label="BPM" value={num(c.bpm * c.rate, 2).replace(',', '.')} onCommit={(v) => {
            const b = Number(v.replace(',', '.'));
            if (b >= 40 && b <= 250) patchClip(c.id, (x) => ({ ...x, rate: clamp(b / x.bpm, 0.25, 4) }));
          }} />
          <small>{tr('origine', 'original')} {bpm(c.bpm)}</small>
        </label>
      )}
      <div className="line">
        <Knob size={40} label="Gain" value={c.gainDb} min={-24} max={18} reset={0} format={(v) => db(v)} onChange={(gainDb) => patchClip(c.id, (x) => ({ ...x, gainDb }), true)} />
        <Knob size={40} label={tr('Tonalité', 'Key')} value={c.keyShift} min={-12} max={12} reset={0} step={1} format={(v) => `${v > 0 ? '+' : ''}${num(Math.round(v))}`} onChange={(v) => patchClip(c.id, (x) => ({ ...x, keyShift: Math.round(v) }), true)} />
      </div>
      <Btn small onClick={(e) => menuUnder(e.currentTarget, presetMenu(user.presets, (s) => patchClip(c.id, (x) => ({ ...x, fx: s.kind === 'none' ? null : s })), fx, user.reload))}>FX : {nameOf(fx)} <ChevronDown size={11} /></Btn>
      <Btn small disabled={!curve.length} onClick={() => patchClip(c.id, (x) => ({ ...x, automation: setCurve(x.automation, param, []) }))}>{tr(`Effacer la courbe ${paramLabel(param)}`, `Clear ${paramLabel(param)} curve`)}</Btn>
      <Btn small disabled={!Object.keys(PARAMS).some((p) => getCurve(c.automation, p as ParamId).length)} onClick={() => patchClip(c.id, (x) => ({ ...x, automation: emptyAutomation() }))}>{tr('Effacer toutes les courbes', 'Clear all curves')}</Btn>
    </aside>
  );
}

const yOf = (p: ParamId, v: number, h: number) => (1 - (v - PARAMS[p].min) / (PARAMS[p].max - PARAMS[p].min)) * (h - 10) + 5;
const vOf = (p: ParamId, y: number, h: number) => clamp(PARAMS[p].min + (1 - (y - 5) / (h - 10)) * (PARAMS[p].max - PARAMS[p].min), PARAMS[p].min, PARAMS[p].max);

export function TimelineView({ children }: { children: React.ReactNode }) {
  const { project, sel, pps, param, tool, snap } = useStudio();
  const playing = useApp((a) => a.timeline.playing);
  const day = usePrefs((s) => s.day);
  const [trans, setTrans] = useState<{ beats: number; style: TransitionStyle }>({ beats: 32, style: 'bassSwap' });
  const assets = useAssets(project.clips);
  const [p0, p1, p2, p3] = [useDeckPaint(0), useDeckPaint(1), useDeckPaint(2), useDeckPaint(3)];
  const paints = useMemo(() => [p0, p1, p2, p3], [p0, p1, p2, p3]);
  const colors = usePrefs((s) => s.colors);
  const lanes = Math.min(8, Math.max(2, 1 + project.clips.reduce((m, c) => Math.max(m, c.lane), 0) + 1));
  const len = projectLen(project);
  const width = Math.max(600, (len + 60) * pps);

  const scroller = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement | null>(null);
  const head = useRef<HTMLDivElement>(null);
  const [, redraw] = useState(0);
  const draw = useCallback(() => {
    const cv = canvas.current;
    const el = scroller.current;
    const g = cv?.getContext('2d');
    if (!cv || !el || !g) return;
    const dpr = cv.width / Math.max(1, cv.clientWidth);
    const x0 = el.scrollLeft;
    const ink = day ? '20,22,26' : '255,255,255';
    g.setTransform(1, 0, 0, 1, 0, 0);
    g.clearRect(0, 0, cv.width, cv.height);
    g.font = `400 ${10.5 * dpr}px ${CANVAS_FONT}`;
    g.textBaseline = 'middle';
    const step = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600].find((s) => s * pps > 62) ?? 1200;
    for (let t = Math.floor(x0 / pps / step) * step; t * pps < x0 + cv.clientWidth; t += step) {
      const x = Math.round((t * pps - x0) * dpr);
      g.fillStyle = `rgba(${ink},.09)`;
      g.fillRect(x, RULER * dpr, dpr, cv.height);
      g.fillStyle = `rgba(${ink},.55)`;
      g.fillText(time(t), x + 4 * dpr, (RULER / 2) * dpr);
    }
    for (const c of studio().project.clips) {
      const a = (c.start * pps - x0) * dpr;
      const b = (clipEnd(c) * pps - x0) * dpr;
      if (b < 0 || a > cv.width) continue;
      const y = (RULER + c.lane * LANE + 3) * dpr;
      const h = (LANE - 6) * dpr;
      const on = studio().sel.includes(c.id);
      g.fillStyle = on ? `rgba(${ink},.13)` : `rgba(${ink},.06)`;
      g.fillRect(a, y, b - a, h);
      const left = Math.max(0, a);
      const right = Math.min(cv.width, b);
      const asset = assets[c.trackId];
      const srcPps = (pps * dpr) / c.rate;
      const paint = paints[c.lane % 4];
      if (asset?.wave && paint) drawSpan(g, asset.wave, paint, 1.2, { x: left, y: y + 18 * dpr, w: right - left, h: h - 22 * dpr }, c.sourceIn + (left - a) / srcPps, srcPps);
      for (const s of asset?.info?.sections ?? []) {
        const s0 = Math.max(left, a + (s.start - c.sourceIn) * srcPps);
        const s1 = Math.min(right, a + (s.end - c.sourceIn) * srcPps);
        if (s1 <= s0) continue;
        g.fillStyle = SECTION_COLORS[s.kind];
        g.fillRect(s0, y + h - 3 * dpr, s1 - s0 - dpr, 3 * dpr);
      }
      // Courbe choisie : pleine si elle a des points, pointillée à sa valeur neutre sinon.
      const pts = getCurve(c.automation, param);
      const cy = (v: number) => y + 18 * dpr + yOf(param, v, (LANE - 6 - 22)) * dpr;
      g.strokeStyle = pts.length ? (colors[c.lane % 4] ?? '#fff') : `rgba(${ink},.3)`;
      g.lineWidth = 2 * dpr;
      g.setLineDash(pts.length ? [] : [4 * dpr, 4 * dpr]);
      g.beginPath();
      g.moveTo(a, cy(valueAt(pts, 0, PARAMS[param].base)));
      for (const p of pts) g.lineTo(a + p.t * pps * dpr, cy(p.v));
      g.lineTo(b, cy(valueAt(pts, clipLen(c), PARAMS[param].base)));
      g.stroke();
      g.setLineDash([]);
      if (tool === 'curves') {
        for (const p of pts) {
          g.beginPath();
          g.arc(a + p.t * pps * dpr, cy(p.v), 4.5 * dpr, 0, 7);
          g.fillStyle = day ? '#14171a' : '#fff';
          g.fill();
        }
      }
    }
  }, [assets, colors, day, paints, param, pps, tool]);
  useEffect(draw);
  const size = useCanvasSize(draw);

  useFrame(() => {
    const el = scroller.current;
    const h = head.current;
    if (!el || !h) return;
    const t = playing ? previewPos() : studio().cursor;
    const x = t * pps;
    h.style.transform = `translateX(${x}px)`;
    if (playing && (x < el.scrollLeft || x > el.scrollLeft + el.clientWidth - 60)) el.scrollLeft = Math.max(0, x - el.clientWidth * 0.2);
  });

  const at = (e: { clientX: number; clientY: number }) => {
    const el = scroller.current;
    const r = el?.getBoundingClientRect();
    if (!el || !r) return { t: 0, lane: 0 };
    return { t: Math.max(0, (e.clientX - r.left + el.scrollLeft) / pps), lane: clamp(Math.floor((e.clientY - r.top + el.scrollTop - RULER) / LANE), 0, 7) };
  };
  const drop = useDrop<HTMLDivElement>((p) => p.kind === 'tracks', (p, e) => {
    if (p.kind !== 'tracks') return;
    const { t, lane } = at(e);
    void addTracks(p.ids, t > len + 1 && project.clips.length ? null : t < 2 ? 0 : t, lane, trans.beats, trans.style);
  });
  const both = useCallback((el: HTMLDivElement | null) => {
    scroller.current = el;
    drop.current = el;
  }, [drop]);

  const seek = (t: number) => {
    useStudio.setState({ cursor: t });
    if (playing) void play(t);
  };
  const zoom = (k: number, around?: number) => {
    const el = scroller.current;
    const x = around ?? (el?.clientWidth ?? 0) / 2;
    const t = ((el?.scrollLeft ?? 0) + x) / pps;
    const next = clamp(pps * k, 0.3, 200);
    useStudio.setState({ pps: next });
    requestAnimationFrame(() => el && (el.scrollLeft = t * next - x));
  };

  const drag = (e: React.PointerEvent, begin: (m: { dt: number; dy: number; lane: number; t: number; fine: boolean }) => void) => {
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    const [x, y] = [e.clientX, e.clientY];
    const base = studio().project;
    let moved = false;
    const move = (m: PointerEvent) => {
      if (!moved && Math.hypot(m.clientX - x, m.clientY - y) < 3) return;
      // Une seule entrée d'historique pour tout le geste.
      if (!moved) useStudio.setState((s) => ({ past: [...s.past.slice(-99), base], future: [] }));
      moved = true;
      begin({ dt: (m.clientX - x) / pps, dy: m.clientY - y, ...at(m), fine: m.altKey });
    };
    const end = () => {
      el.removeEventListener('pointermove', move);
      el.removeEventListener('pointerup', end);
      el.removeEventListener('pointercancel', end);
    };
    el.addEventListener('pointermove', move);
    el.addEventListener('pointerup', end);
    el.addEventListener('pointercancel', end);
  };
  const anchorsOf = (c: Clip) => assets[c.trackId]?.info?.anchors ?? [];
  const placed = (c: Clip, start: number, lane: number): Clip => {
    let s = Math.max(0, start);
    const near = (x: number) => Math.abs(x - s) * pps < 9;
    const others = studio().project.clips.filter((o) => o.id !== c.id && !studio().sel.includes(o.id));
    if (snap) {
      const over = others.filter((o) => o.start < s + clipLen(c) && clipEnd(o) > s).sort((a, b) => Math.min(clipEnd(b), s + clipLen(c)) - Math.max(b.start, s) - (Math.min(clipEnd(a), s + clipLen(c)) - Math.max(a.start, s)))[0];
      if (over && Math.abs(over.bpm * over.rate - c.bpm * c.rate) < 0.6) s = snapTo(c, anchorsOf(c), over, anchorsOf(over), s, snap);
      else s = [0, ...others.flatMap((o) => [o.start, clipEnd(o)])].find(near) ?? s;
    }
    return { ...c, start: s, lane };
  };
  const cut = (c: Clip, src: number) => {
    const a = anchorsOf(c);
    const b = beatAt(a, src);
    return snap && b !== null ? (timeAt(a, Math.round(b / snap) * snap) ?? src) : src;
  };

  const onClip = (e: React.PointerEvent, c: Clip) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    const r = e.currentTarget.getBoundingClientRect();
    const x = e.clientX - r.left;
    if (tool === 'curves') {
      const h = LANE - 6 - 22;
      const y0 = r.top + 18;
      const pts = getCurve(c.automation, param);
      const near = pts.findIndex((p) => Math.hypot(p.t * pps - x, yOf(param, p.v, h) - (e.clientY - y0)) < 9);
      if (near >= 0 && (e.altKey || e.detail === 2)) {
        patchClip(c.id, (k) => ({ ...k, automation: setCurve(k.automation, param, pts.filter((_, i) => i !== near)) }));
        return;
      }
      let id = near;
      let base = pts;
      if (near < 0) {
        const add: Point = { t: clamp(x / pps, 0, clipLen(c)), v: vOf(param, e.clientY - y0, h) };
        base = [...pts, add].sort((a, b) => a.t - b.t);
        id = base.indexOf(add);
        patchClip(c.id, (k) => ({ ...k, automation: setCurve(k.automation, param, base) }));
      }
      const p0 = base[id];
      if (!p0) return;

      drag(e, (m) => {
        // Un point reste entre ses voisins : l'ordre de la courbe ne change pas sous la main.
        const lo = base[id - 1]?.t ?? 0;
        const hi = base[id + 1]?.t ?? clipLen(c);
        const v = vOf(param, yOf(param, p0.v, h) + m.dy, h);
        const flat = Math.abs(v - PARAMS[param].base) < (PARAMS[param].max - PARAMS[param].min) * 0.03;
        const np = { t: clamp(p0.t + m.dt, lo, hi), v: flat ? PARAMS[param].base : v };
        patchClip(c.id, (k) => ({ ...k, automation: setCurve(k.automation, param, base.map((q, i) => (i === id ? np : q))) }), true);
      });

      return;
    }
    const was = studio().sel;
    const mine = e.shiftKey || e.ctrlKey || e.metaKey ? (was.includes(c.id) ? was.filter((i) => i !== c.id) : [...was, c.id]) : was.includes(c.id) ? was : [c.id];
    useStudio.setState({ sel: mine });
    const info = assets[c.trackId]?.info;
    const max = info?.track.duration ?? c.sourceOut;
    if (x < 8 && r.width > 24) {
      drag(e, (m) => patchClip(c.id, () => {
        const src = cut(c, c.sourceIn + m.dt * c.rate);
        return trimStart(c, c.start + (src - c.sourceIn) / c.rate);
      }, true));
    } else if (x > r.width - 8 && r.width > 24) {
      drag(e, (m) => patchClip(c.id, () => ({ ...c, sourceOut: clamp(cut(c, c.sourceOut + m.dt * c.rate), c.sourceIn + 0.2, max) }), true));
    } else {
      const group = studio().project.clips.filter((k) => mine.includes(k.id));
      drag(e, (m) => edit((p) => {
        const lead = placed(c, c.start + m.dt, m.lane);
        const [dt, dl] = [lead.start - c.start, lead.lane - c.lane];
        return { ...p, clips: p.clips.map((k) => {
          const o = group.find((g) => g.id === k.id);
          return o ? { ...o, start: Math.max(0, o.start + dt), lane: clamp(o.lane + dl, 0, 7) } : k;
        }) };
      }, true));
    }
  };
  const clipMenu = (c: Clip): MenuItem[] => [
    { label: tr('Couper ici', 'Split here'), run: () => {
      useStudio.setState({ sel: [c.id] });
      splitHere();
    } },
    { label: tr('Dupliquer', 'Duplicate'), run: () => edit((p) => ({ ...p, clips: [...p.clips, { ...c, id: `${c.id}-d${p.clips.length}`, start: clipEnd(c) }] })) },
    { label: tr('Même tempo que le précédent', 'Match previous tempo'), disabled: c.bpm <= 0, run: () => {
      const all = studio().project.clips;
      const prev = all[all.findIndex((k) => k.id === c.id) - 1];
      if (prev && prev.bpm > 0) patchClip(c.id, (k) => ({ ...k, rate: clamp((prev.bpm * prev.rate) / k.bpm, 0.25, 4) }));
    } },
    { sep: true, label: '' },
    { label: tr('Supprimer', 'Delete'), danger: true, run: () => {
      useStudio.setState({ sel: [c.id] });
      removeSel();
    } },
  ];
  const keys = (e: React.KeyboardEvent) => {
    if ((e.target as HTMLElement).closest('input, select, .library')) return;
    const mod = e.ctrlKey || e.metaKey;
    const k = e.key.toLowerCase();
    if (k === 'delete' || k === 'backspace') removeSel();
    else if (k === 's' && !mod) splitHere();
    else if (k === ' ') togglePlay(playing);
    else if (mod && (k === 'y' || (k === 'z' && e.shiftKey))) redo();
    else if (mod && k === 'z') undo();
    else if (mod && k === 'a') useStudio.setState({ sel: project.clips.map((c) => c.id) });
    else if (k === '+' || k === '=') zoom(1.25);
    else if (k === '-') zoom(0.8);
    else if (k === 'home') seek(0);
    else return;
    e.preventDefault();
    e.stopPropagation();
  };
  const stemsUsed = useMemo(() => project.clips.some((c) => c.automation.stems.some((s) => s.length)), [project]);
  const [models] = useAsync(() => call<StemsInfo>({ op: 'stemsInfo' }), [stemsUsed]);
  return (
    <main className="tl" onKeyDown={keys}>
      <section className="panel tl-panel">
        <Toolbar playing={playing} trans={trans} setTrans={setTrans} />
        <div className="tl-main">
          <div className="tl-area">
            <canvas ref={(c) => {
              canvas.current = c;
              size(c);
            }} />
            <div
              ref={both} className="tl-scroll" data-testid="timeline" tabIndex={0} role="application" aria-label={tr('Montage', 'Timeline')} onScroll={draw}
              onWheel={(e) => {
                if (!e.ctrlKey && !e.metaKey) return;
                e.preventDefault();
                zoom(e.deltaY < 0 ? 1.15 : 0.87, e.clientX - e.currentTarget.getBoundingClientRect().left);
              }}
              onPointerDown={(e) => {
                if (e.button !== 0) return;
                const r = e.currentTarget.getBoundingClientRect();
                // Clic sur l'ascenseur horizontal : ce n'est pas un déplacement de la tête.
                if (e.clientY - r.top > e.currentTarget.clientHeight) return;
                seek(at(e).t);
                if (e.clientY - r.top > RULER) useStudio.setState({ sel: [] });
              }}
            >
              <div className="tl-space" style={{ width, height: RULER + lanes * LANE }}>
                {project.clips.map((c) => (
                  <div
                    key={c.id} className={cx('tl-clip', sel.includes(c.id) && 'on', tool)} data-clip={c.id} style={{ left: c.start * pps, width: clipLen(c) * pps, top: RULER + c.lane * LANE + 3, height: LANE - 6, '--deck': colors[c.lane % 4] } as React.CSSProperties}
                    onPointerDown={(e) => onClip(e, c)} onContextMenu={(e) => {
                      if (tool === 'clips') openMenu(e, clipMenu(c));
                      else e.preventDefault();
                    }}
                  >
                    <span>{c.title}{c.bpm > 0 && <small>{bpm(c.bpm * c.rate)}{Math.abs(c.rate - 1) > 1e-4 && ` (${c.rate > 1 ? '+' : ''}${num((c.rate - 1) * 100, 1)} %)`}</small>}</span>
                  </div>
                ))}
                <div className="tl-head" ref={head} />
              </div>
            </div>
            {!project.clips.length && <div className="tl-empty"><Empty title={tr('Montez un mix sans jouer en direct', 'Build a mix without playing live')}><p>{tr('Glissez des morceaux de la bibliothèque ici, ou sélectionnez-en plusieurs puis « Monter la sélection » : tempo, calage et transitions sont posés pour vous, et tout reste modifiable.', 'Drag tracks from the library here, or select several and choose “Build from selection”: tempo, alignment and transitions are set for you, and everything stays editable.')}</p></Empty></div>}
          </div>
          <Inspector assets={assets} />
        </div>
        <div className="tl-foot">
          <Btn small aria-label={tr('Dézoomer', 'Zoom out')} onClick={() => zoom(0.7)}><ZoomOut size={13} /></Btn>
          <Btn small aria-label={tr('Zoomer', 'Zoom in')} onClick={() => zoom(1.4)}><ZoomIn size={13} /></Btn>
          <Btn small onClick={() => {
            const w = scroller.current?.clientWidth ?? 800;
            useStudio.setState({ pps: clamp((w - 30) / Math.max(10, len), 0.3, 200) });
            redraw((x) => x + 1);
          }}>{tr('Tout voir', 'Fit')}</Btn>
          <small>{tool === 'curves' ? tr('Clic : ajouter un point. Glisser : le déplacer. Alt + clic ou double-clic : le supprimer.', 'Click: add a point. Drag: move it. Alt + click or double-click: remove it.') : tr('Glisser : déplacer. Bords : rogner. S : couper. Ctrl + molette : zoomer.', 'Drag: move. Edges: trim. S: split. Ctrl + wheel: zoom.')}</small>
          <span className="grow" />
          {stemsUsed && models && models.engine.state !== 'ready' && <small className="bad-text">{tr('Ce montage utilise des stems, mais aucun modèle IA n’est installé : il ne pourra pas être rendu.', 'This edit uses stems but no AI model is installed: it cannot be rendered.')}</small>}
          {stemsUsed && models?.engine.state === 'ready' && !models.engine.ai && <small>{tr('Les stems de ce montage viennent des filtres, sans IA.', 'The stems in this edit come from filters, not AI.')}</small>}
          <small>{percent(pps / 6)}</small>
        </div>
      </section>
      {children}
    </main>
  );
}

