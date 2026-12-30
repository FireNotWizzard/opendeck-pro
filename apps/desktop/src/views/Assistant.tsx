import { ArrowDownWideNarrow, ArrowRight, History, Infinity as InfinityIcon, ListPlus, Play, Repeat, SkipForward, X } from 'lucide-react';
import { useMemo, useState } from 'react';
import { keyColor, musical, name as camName, parse, relation, type Cam } from '../lib/camelot';
import { startDrag, useDrop } from '../lib/drag';
import { useEngine } from '../lib/engine';
import { bpm, duration, time } from '../lib/format';
import { useAsync } from '../lib/hooks';
import { num, tr } from '../lib/i18n';
import { menuUnder, type MenuItem } from '../lib/overlay';
import { usePrefs } from '../lib/prefs';
import { freeDeck, load, patchSettings, preview, run, useApp, useSettings, useStore } from '../lib/store';
import { useDeckStyle } from '../lib/theme';
import { call } from '../lib/transport';
import type { Parts, Suggestion, Track, TransitionStyle } from '../lib/types';
import { Btn, Empty, Select, cx } from '../ui/controls';
import { KeyChip } from './Deck';
import { Thumb } from './LibraryViews';

const seg = (n: number, r0: number, r1: number) => {
  const a = (t: number, r: number) => `${(100 + r * Math.sin(t)).toFixed(1)} ${(100 - r * Math.cos(t)).toFixed(1)}`;
  const [t0, t1] = [((n - 0.5) * Math.PI) / 6 + 0.012, ((n + 0.5) * Math.PI) / 6 - 0.012];
  return `M${a(t0, r0)}L${a(t0, r1)}A${r1} ${r1} 0 0 1 ${a(t1, r1)}L${a(t1, r0)}A${r0} ${r0} 0 0 0 ${a(t0, r0)}Z`;
};

/** Roue Camelot : tonalité de référence, voisines compatibles, et position de chaque deck. */
function Wheel({ from, pick, filter }: { from: Cam | null; pick: (k: string) => void; filter: string }) {
  const day = usePrefs((s) => s.day);
  const decks = useApp((a) => a.decks);
  const colors = usePrefs((s) => s.colors);
  return (
    <svg className="wheel" viewBox="0 0 200 200" role="group" aria-label={tr('Roue des tonalités', 'Key wheel')}>
      {Array.from({ length: 24 }, (_, i) => {
        const c = { n: (i >> 1) + 1, minor: i % 2 === 0 };
        const k = camName(c);
        const rel = from ? relation(from, c) : 'same';
        const [r0, r1] = c.minor ? [38, 66] : [68, 97];
        const t = (c.n * Math.PI) / 6;
        const rm = (r0 + r1) / 2;
        const on = decks.map((d, x) => ({ x, k: d.track?.camelot })).filter((d) => d.k === k);
        return (
          <g key={k} className={cx('wedge', rel, filter === k && 'picked')} role="button" tabIndex={0} aria-label={`${k} ${musical(c)}`} aria-pressed={filter === k} onClick={() => pick(k)} onKeyDown={(e) => {
            if (e.key === 'Enter' || e.key === ' ') {
              e.preventDefault();
              pick(k);
            }
          }}>
            <path d={seg(c.n, r0, r1)} fill={keyColor(c, day)} />
            <text x={100 + rm * Math.sin(t)} y={100 - rm * Math.cos(t) - 1}>{k}</text>
            <text className="mus" x={100 + rm * Math.sin(t)} y={100 - rm * Math.cos(t) + 8}>{musical(c)}</text>
            {on.map((d, j) => <circle key={d.x} cx={100 + (r1 - 3) * Math.sin(t + j * 0.12 - 0.17)} cy={100 - (r1 - 3) * Math.cos(t + j * 0.12 - 0.17)} r="4" fill={colors[d.x as 0]} stroke="#000" strokeWidth="0.8" />)}
          </g>
        );
      })}
      <text className="center" x="100" y="98">{from ? camName(from) : '--'}</text>
      <text className="center mus" x="100" y="110">{from ? musical(from) : ''}</text>
    </svg>
  );
}

const AXES = (): [keyof Parts, string][] => [['key', tr('Tonalité', 'Key')], ['bpm', 'Tempo'], ['energy', tr('Énergie', 'Energy')], ['genre', 'Genre'], ['mood', tr('Humeur', 'Mood')], ['vocal', tr('Voix', 'Vocals')]];

/** Match Radar : pourquoi deux morceaux vont ensemble, critère par critère. */
export function Radar({ parts, score }: { parts: Parts | null; score: number | null }) {
  const p = (i: number, r: number) => {
    const t = (i * Math.PI) / 3;
    return [80 + r * Math.sin(t), 66 - r * Math.cos(t)] as const;
  };
  const ring = (r: number) => Array.from({ length: 6 }, (_, i) => p(i, r).map((v) => v.toFixed(1)).join(',')).join(' ');
  return (
    <svg className="radar" viewBox="0 0 160 134" role="img" aria-label={score === null ? tr('Aucune comparaison', 'No comparison') : tr(`Compatibilité ${num(score * 100)} %`, `Match ${num(score * 100)} %`)}>
      {[16, 32, 48].map((r) => <polygon key={r} className="grid" points={ring(r)} />)}
      {parts && <polygon className="area" points={AXES().map(([k], i) => p(i, 5 + parts[k] * 43).map((v) => v.toFixed(1)).join(',')).join(' ')} />}
      {AXES().map(([k, l], i) => {
        const [x, y] = p(i, 57);
        return <text key={k} x={x} y={y + 3} textAnchor={i === 0 || i === 3 ? 'middle' : i < 3 ? 'start' : 'end'}>{l}</text>;
      })}
      {score !== null && <text className="score" x="80" y="71">{num(score * 100)}</text>}
    </svg>
  );
}

const BARS = [16, 32, 64, 128];
/** File Automix : réglages de l'enchaînement, puis les titres à venir. */
export function Queue() {
  const am = useApp((a) => a.automix);
  const set = useSettings((s) => s.automix);
  const patch = (p: Record<string, unknown>) => void patchSettings({ automix: p });
  const total = am.queue.reduce((s, q) => s + q.duration, 0);
  const drop = useDrop<HTMLDivElement>((p) => p.kind === 'tracks' || p.kind === 'queue', (p, e) => {
    const rows = [...(drop.current?.querySelectorAll<HTMLElement>('[data-uid]') ?? [])];
    const i = rows.findIndex((r) => e.clientY < r.getBoundingClientRect().top + r.offsetHeight / 2);
    const at = i < 0 ? rows.length : i;
    if (p.kind === 'tracks') void run({ op: 'automixAdd', ids: p.ids, at });
    if (p.kind === 'queue') {
      const from = am.queue.findIndex((q) => q.uid === p.uid);
      void run({ op: 'automixMove', uid: p.uid, to: at > from ? at - 1 : at });
    }
  });
  const styles: { v: TransitionStyle; label: string }[] = [
    { v: 'bassSwap', label: tr('Échange des basses', 'Bass swap') }, { v: 'crossfade', label: tr('Fondu sur le temps', 'Beat-matched fade') }, { v: 'filter', label: tr('Balayage de filtre', 'Filter sweep') }, { v: 'stemBlend', label: tr('Fusion des stems', 'Stem blend') },
  ];
  const sort = (by: string) => () => void run({ op: 'automixSort', by });
  const orders = (): MenuItem[] => [
    { label: tr('Meilleur enchaînement', 'Best flow'), hint: tr('tonalité, tempo, énergie', 'key, tempo, energy'), run: sort('match') },
    { label: tr('Tempo croissant', 'Rising tempo'), run: sort('tempo') },
    { label: tr('Énergie croissante', 'Rising energy'), run: sort('energy') },
    { label: tr('Au hasard', 'Shuffle'), run: sort('shuffle') },
  ];
  const phase = { idle: tr('Prêt', 'Ready'), playing: tr(`Deck ${am.deck + 1} joue`, `Deck ${am.deck + 1} playing`), mixing: tr('Transition en cours', 'Mixing') }[am.phase];
  const lengths = BARS.includes(set.beats) ? BARS : [set.beats, ...BARS];
  return (
    <section className="queue-box">
      <header>
        <Btn on={am.on} action="automix" data-testid="automix" onClick={() => void run({ op: 'automixSet', on: !am.on })}><Play size={12} fill="currentColor" /> Automix</Btn>
        <Btn small disabled={!am.on || am.phase === 'mixing'} onClick={() => void run({ op: 'automixSkip' })} title={tr('Lancer la transition maintenant', 'Start the transition now')}>{tr('Mixer', 'Mix now')}</Btn>
        <Btn small disabled={am.phase === 'mixing' || (!am.queue.length && !set.endless)} onClick={() => void run({ op: 'automixNext' })} title={tr('Écarter le titre prévu et prendre le suivant', 'Drop the next track and take the one after')}><SkipForward size={12} /> {tr('Passer', 'Skip')}</Btn>
        <small className="grow">{am.on && phase}</small>
      </header>
      <div className="queue-opts">
        <Select label={tr('Durée de la transition', 'Transition length')} value={set.beats} options={lengths.map((b) => ({ v: b, label: tr(`${b / 4} mesures`, `${b / 4} bars`) }))} onChange={(beats) => patch({ beats })} />
        <Select label={tr('Style de transition', 'Transition style')} value={set.style} options={styles} onChange={(style) => patch({ style })} />
        <button type="button" className={cx('icon', set.repeat && 'on')} aria-pressed={set.repeat} aria-label={tr('Répéter la file', 'Repeat the queue')} title={tr('Répéter la file : chaque titre joué revient à la fin', 'Repeat: every played track goes back to the end')} onClick={() => patch({ repeat: !set.repeat })}><Repeat size={14} /></button>
        <button type="button" className={cx('icon', set.endless && 'on')} aria-pressed={set.endless} aria-label={tr('Sans fin', 'Endless')} title={tr('Sans fin : quand la file est vide, l’assistant choisit la suite', 'Endless: when the queue is empty, the assistant picks what follows')} onClick={() => patch({ endless: !set.endless })}><InfinityIcon size={15} /></button>
      </div>
      <div className="queue-title">
        <b>{tr('À suivre', 'Up next')}</b><small className="grow">{am.queue.length > 0 && `${am.queue.length} · ${duration(total)}`}</small>
        <Btn small disabled={am.queue.length < 2} onClick={(e) => menuUnder(e.currentTarget, orders())}><ArrowDownWideNarrow size={12} /> {tr('Ordre', 'Order')}</Btn>
        {am.queue.length > 0 && <Btn small onClick={() => void run({ op: 'automixClear' })}>{tr('Vider', 'Clear')}</Btn>}
      </div>
      <div className="queue" ref={drop}>
        {am.queue.map((q, i) => (
          <div key={q.uid} data-uid={q.uid} className="queue-row" onPointerDown={(e) => startDrag(e, () => ({ kind: 'queue', uid: q.uid }), () => q.title)} onDoubleClick={() => void load(freeDeck(), q.trackId)}>
            <small>{i + 1}</small><span className="thumb"><Thumb id={q.trackId} /></span><span className="grow">{q.title}<small>{q.artist}</small></span><KeyChip camelot={q.camelot} /><span className="queue-bpm">{bpm(q.bpm)}<small>{time(q.duration)}</small></span>
            <button type="button" className="icon tiny" aria-label={tr('Retirer', 'Remove')} onPointerDown={(e) => e.stopPropagation()} onClick={() => void run({ op: 'automixRemove', uid: q.uid })}><X size={12} /></button>
          </div>
        ))}
        {!am.queue.length && <Empty title={tr('File vide', 'Empty queue')}><p>{tr('Glissez des morceaux ici, ou choisissez « Sans fin » pour laisser l’assistant enchaîner.', 'Drag tracks here, or pick “Endless” to let the assistant carry on.')}</p></Empty>}
      </div>
    </section>
  );
}

/** Suggestions après `id`, relues quand la bibliothèque, les poids ou les decks changent. */
export function useMatches(ref: Track | undefined, limit: number): Suggestion[] {
  const version = useStore((s) => s.library);
  const weights = useSettings((s) => s.automix.weights);
  const others = useApp((a) => a.decks.map((x) => x.track?.id ?? 0).join());
  const [list] = useAsync(() => (ref ? call<Suggestion[]>({ op: 'suggest', id: ref.id, limit, crateId: null }) : Promise.resolve([])), [ref?.id, ref?.key, version, weights, others, limit]);
  return useMemo(() => list ?? [], [list]);
}

export function MatchRow({ s, on, onHover }: { s: Suggestion; on: boolean; onHover: () => void }) {
  return (
    <div
      className={cx('sug', on && 'on')} onPointerEnter={onHover} onDoubleClick={() => void load(freeDeck(), s.track.id)}
      onPointerDown={(e) => startDrag(e, () => ({ kind: 'tracks', ids: [s.track.id], from: null }), () => s.track.title)}
    >
      <b className="sug-score">{num(s.score * 100)}</b>
      <span className="grow">{s.track.title}<small>{s.track.artist}</small></span>
      {s.followed > 0 && <span className="again" title={tr(`Déjà enchaîné ${s.followed} fois après ce titre`, `Already played ${s.followed} times after this track`)}><History size={12} /></span>}
      <KeyChip camelot={s.track.camelot} />
      <span className="sug-bpm">{bpm(s.track.bpm)}<small>{s.tempoShift > 0 ? '+' : ''}{num(s.tempoShift, 1)} %</small></span>
      <button type="button" className="icon tiny" aria-label={tr('Pré-écouter', 'Preview')} onClick={() => void preview(s.track.id, s.track.duration * 0.3)}><Play size={12} /></button>
      <button type="button" className="icon tiny" aria-label={tr('Ajouter à l’Automix', 'Add to Automix')} onClick={() => void run({ op: 'automixAdd', ids: [s.track.id], at: null })}><ListPlus size={13} /></button>
      <button type="button" className="icon tiny" aria-label={tr('Charger', 'Load')} onClick={() => void load(freeDeck(), s.track.id)}><ArrowRight size={13} /></button>
    </div>
  );
}

/** Deck de référence : celui qui mène, sinon le deck choisi, sinon le premier chargé. */
export function useLeadDeck(): number {
  const focus = useStore((s) => s.focusDeck);
  const decks = useApp((a) => a.decks);
  const lead = useEngine((e) => e.decks.findIndex((d) => d.playing && d.leader));
  return lead >= 0 ? lead : decks[focus]?.track ? focus : Math.max(0, decks.findIndex((x) => x.track));
}

const WEIGHTS = 6;
export function AssistantDock() {
  const decks = useApp((a) => a.decks);
  const d = useLeadDeck();
  const selected = useStore((s) => s.selected[0]);
  const [mode, setMode] = useState<'deck' | 'sel'>('deck');
  const ref = mode === 'sel' ? selected : (decks[d]?.track ?? selected);
  const style = useDeckStyle(d);
  const weights = useSettings((s) => s.automix.weights);
  const [key, setKey] = useState('');
  const list = useMatches(ref, 60);
  const [hot, setHot] = useState<number | null>(null);
  const shown = useMemo(() => list.filter((s) => !key || s.track.camelot === key), [list, key]);
  const target = shown.find((s) => s.track.id === hot) ?? shown[0] ?? null;
  const from = parse(ref?.camelot);
  const names = AXES();
  return (
    <div className="assistant" style={style}>
      <section className="wheel-box">
        <Wheel from={from} filter={key} pick={(k) => setKey(key === k ? '' : k)} />
      </section>
      <section className="suggest">
        <header>
          <b>{ref ? tr(`Après « ${ref.title} »`, `After “${ref.title}”`) : tr('Suggestions', 'Suggestions')}</b>
          <span className="grow" />
          {key && <Btn small on onClick={() => setKey('')}>{key} <X size={11} /></Btn>}
          <Btn small on={mode === 'sel'} title={tr('Partir du morceau sélectionné plutôt que du deck', 'Start from the selected track instead of the deck')} onClick={() => setMode(mode === 'sel' ? 'deck' : 'sel')}>{tr('Sélection', 'Selection')}</Btn>
        </header>
        <div className="suggest-list">
          {shown.map((s) => (
            <MatchRow key={s.track.id} s={s} on={target?.track.id === s.track.id} onHover={() => setHot(s.track.id)} />
          ))}
          {!shown.length && <Empty title={ref ? tr('Rien d’assez proche', 'Nothing close enough') : tr('Chargez un morceau', 'Load a track')}><p>{ref ? tr('Analysez plus de morceaux, ou retirez le filtre de tonalité.', 'Analyze more tracks, or remove the key filter.') : tr('Les suggestions partent du deck qui joue.', 'Suggestions start from the playing deck.')}</p></Empty>}
        </div>
      </section>
      <section className="radar-box">
        <Radar parts={target?.parts ?? null} score={target?.score ?? null} />
        <div className="weights" aria-label={tr('Importance de chaque critère', 'Weight of each criterion')}>
          {names.slice(0, WEIGHTS).map(([k, l]) => (
            <label key={k}>{l}<input type="range" min={0} max={1} step={0.05} value={weights[k]} onChange={(e) => void patchSettings({ automix: { weights: { [k]: Number(e.target.value) } } })} /></label>
          ))}
        </div>
      </section>
      <Queue />
    </div>
  );
}
