import { Disc3, FolderOpen, Headphones, Play, Square } from 'lucide-react';
import { useState } from 'react';
import { useDrop } from '../lib/drag';
import { mixer, pattern, sampler, useEngine } from '../lib/engine';
import { beats, db, percent, time } from '../lib/format';
import { num, tr } from '../lib/i18n';
import { askColor, audioExts, openMenu, pick, prompt, type MenuItem } from '../lib/overlay';
import { usePrefs } from '../lib/prefs';
import { catalog, run, useApp } from '../lib/store';
import { cueColor } from '../lib/theme';
import { Btn, Fader, Hold, Knob, Seg, cx } from '../ui/controls';
import type { SampleMode } from '../lib/types';

export const BANKS = ['A', 'B', 'C', 'D'];

function Slot({ bank, i, select, chosen }: { bank: number; i: number; select: (i: number) => void; chosen: boolean }) {
  const s = useApp((a) => a.sampler[bank]?.[i] ?? null);
  const on = useEngine((e) => ((e.samplerPlaying >> i) & 1) === 1);
  const wait = useEngine((e) => ((e.samplerPlaying >> (16 + i)) & 1) === 1);
  const pos = useEngine((e) => Math.round((e.samplerPos[i] ?? 0) * 60) / 60);
  const four = usePrefs((p) => p.layout === 'four');
  const drop = useDrop<HTMLDivElement>((p) => p.kind === 'tracks', (p) => p.kind === 'tracks' && void run({ op: 'samplerLoad', bank, slot: i, path: null, track: p.ids[0] }));
  const load = async () => {
    const [path] = await pick({ title: tr('Son à charger', 'Sound to load'), exts: audioExts });
    if (path) await run({ op: 'samplerLoad', bank, slot: i, path, track: null });
  };
  const menu = (): MenuItem[] => [
    { label: tr('Charger un fichier…', 'Load a file…'), run: () => void load() },
    ...(four ? [0, 1, 2, 3] : [0, 1]).map((d) => ({ label: tr(`Capturer la boucle du deck ${d + 1}`, `Capture deck ${d + 1} loop`), run: () => void run({ op: 'samplerCapture', deck: d, bank, slot: i }) })),
    ...(s ? [
      { sep: true, label: '' },
      { label: tr('Renommer…', 'Rename…'), run: () => void prompt(tr('Nom', 'Name'), s.name).then((name) => (name ? run({ op: 'samplerEdit', bank, slot: i, name, color: null }) : null)) },
      { label: tr('Couleur…', 'Colour…'), run: () => void askColor(tr('Couleur du pad', 'Pad colour'), cueColor(s.color, i)).then((color) => (color ? run({ op: 'samplerEdit', bank, slot: i, name: null, color }) : null)) },
      { label: tr('Vider', 'Clear'), danger: true, run: () => void run({ op: 'samplerClear', bank, slot: i }) },
    ] : []),
  ];
  return (
    <div ref={drop} className={cx('smp', chosen && 'chosen')} data-files={`sampler:${bank}:${i}`}>
      <Hold
        className={cx('pad', !s && 'empty', wait && 'wait')} on={on} data-filled={s ? '' : undefined} style={s ? ({ '--pad': cueColor(s.color, i) } as React.CSSProperties) : undefined}
        aria-label={`Sample ${i + 1} ${s?.name ?? ''}`} onContextMenu={(e) => openMenu(e, menu())}
        onDown={() => {
          select(i);
          if (s) sampler({ t: 'press', slot: i });
        }}
        onUp={() => (s ? sampler({ t: 'release', slot: i }) : void 0)}
      >
        <b>{s?.name ?? i + 1}</b>
        {s && <small>{time(s.seconds, true)}{s.bpm > 0 && ` · ${num(s.bpm, 1)}`}</small>}
        {on && <i className="smp-pos" style={{ transform: `scaleX(${pos})` }} />}
      </Hold>
    </div>
  );
}

export function SamplerDock({ big }: { big?: boolean }) {
  const bank = useEngine((e) => e.samplerBank);
  const [sel, setSel] = useState(0);
  const prefs = useApp((a) => a.mirror.slots[bank]?.[sel]);
  const meta = useApp((a) => a.sampler[bank]?.[sel] ?? null);
  const vol = useApp((a) => a.mirror.samplerDb);
  const cue = useApp((a) => a.mirror.samplerCue);
  const q = useApp((a) => a.mirror.quantize);
  return (
    <div className={cx('sampler', big && 'big')}>
      <div className="dock-side left">
        <Seg<number> label={tr('Banque', 'Bank')} value={bank} options={BANKS.map((b, i) => ({ v: i, label: b }))} onChange={(index) => sampler({ t: 'bank', index })} />
        <Btn small press={() => sampler({ t: 'stopAll' })} action="samplerStop"><Square size={11} fill="currentColor" /> {tr('Tout arrêter', 'Stop all')}</Btn>
        <Seg<number> label={tr('Calage', 'Quantize')} value={q} onChange={(v) => sampler({ t: 'quantize', beats: v })} options={[{ v: 0, label: tr('Libre', 'Free') }, ...(q > 0 && q < 1 ? [{ v: q, label: beats(q) }] : []), { v: 1, label: '1' }, { v: 4, label: '4' }]} />
        <div className="line">
          <Knob size={34} value={vol} min={-40} max={12} reset={0} label="Volume" format={(v) => db(v)} onChange={(v) => mixer({ t: 'samplerGain', db: v })} />
          <Btn small on={cue} aria-label={tr('Écouter le sampler au casque', 'Cue sampler')} title={tr('Écouter au casque', 'Headphone cue')} onClick={() => mixer({ t: 'samplerCue', on: !cue })}><Headphones size={13} /></Btn>
        </div>
      </div>
      <div className="smp-grid">{Array.from({ length: 16 }, (_, i) => <Slot key={`${bank}${i}`} bank={bank} i={i} select={setSel} chosen={i === sel} />)}</div>
      <div className="dock-side">
        <b>{meta?.name ?? `Pad ${sel + 1}`}</b>
        {prefs && (
          <>
            <Seg<SampleMode> label="Mode" value={prefs.mode} onChange={(mode) => sampler({ t: 'mode', slot: sel, mode })} options={[
              { v: 'oneShot', label: tr('Coup', 'Shot'), title: tr('Joue jusqu’au bout', 'Plays to the end') }, { v: 'gate', label: tr('Tenu', 'Gate'), title: tr('Joue tant que le pad est enfoncé', 'Plays while held') }, { v: 'loop', label: tr('Boucle', 'Loop') },
            ]} />
            <Btn small on={prefs.sync} onClick={() => sampler({ t: 'sync', slot: sel, on: !prefs.sync })} title={tr('Suit le tempo général', 'Follows the master tempo')}>Sync</Btn>
            <div className="line">
              <Knob size={34} value={prefs.gain} min={0} max={2} reset={1} label="Gain" format={(v) => percent(v)} onChange={(value) => sampler({ t: 'gain', slot: sel, value })} />
              <Knob size={34} value={prefs.pan} min={-1} max={1} reset={0} label="Pan" format={(v) => num(v * 100)} onChange={(value) => sampler({ t: 'pan', slot: sel, value })} />
              <Knob size={34} value={prefs.filter} min={-1} max={1} reset={0} label={tr('Filtre', 'Filter')} format={(v) => num(v * 100)} onChange={(value) => sampler({ t: 'filter', slot: sel, value })} />
            </div>
          </>
        )}
        {!meta && <p className="hint"><FolderOpen size={12} /> {tr('Clic droit sur un pad pour charger un son, ou glissez un morceau dessus.', 'Right-click a pad to load a sound, or drag a track onto it.')}</p>}
      </div>
    </div>
  );
}

export function PatternDock() {
  const { tracks, steps, count } = catalog().pattern;
  const drums = catalog().drums;
  const running = useEngine((e) => e.patternRunning);
  const step = useEngine((e) => (e.patternRunning ? e.patternStep : -1));
  const cur = useApp((a) => a.mirror.pattern);
  const grid = useApp((a) => a.mirror.patterns[cur]);
  const gains = useApp((a) => a.mirror.trackGains);
  const vol = useApp((a) => a.mirror.patternDb);
  const swing = useApp((a) => a.mirror.swing);
  const set = (track: number, s: number, velocity: number) => pattern({ t: 'step', pattern: cur, track, step: s, velocity });
  // Peindre à la souris : la première case décide si l'on allume ou si l'on éteint.
  const [paint, setPaint] = useState<number | null>(null);
  return (
    <div className="pattern">
      <div className="dock-side left">
        <Btn on={running} action="pattern" press={() => pattern({ t: 'run', on: !running })}>{running ? <Square size={13} fill="currentColor" /> : <Play size={13} fill="currentColor" />} {running ? tr('Arrêter', 'Stop') : tr('Lancer', 'Start')}</Btn>
        <Seg<number> label={tr('Motif', 'Pattern')} value={cur} options={Array.from({ length: Math.min(count, 8) }, (_, i) => ({ v: i, label: i + 1 }))} onChange={(p) => pattern({ t: 'select', pattern: p })} />
        <div className="line">
          <Knob size={34} value={vol} min={-40} max={12} reset={0} label="Volume" format={(v) => db(v)} onChange={(v) => pattern({ t: 'gain', db: v })} />
          <Knob size={34} value={swing} min={0} max={1} reset={0} label="Swing" format={percent} onChange={(value) => pattern({ t: 'swing', value })} />
        </div>
        <Btn small onClick={() => pattern({ t: 'clear', pattern: cur })}>{tr('Vider le motif', 'Clear pattern')}</Btn>
      </div>
      <div className="steps" role="grid" aria-label={tr('Grille des pas', 'Step grid')} onPointerUp={() => setPaint(null)} onPointerLeave={() => setPaint(null)}>
        {Array.from({ length: tracks }, (_, t) => (
          <div className="step-row" role="row" key={t}>
            <span className="step-name"><Disc3 size={11} /> {drums[t]}</span>
            <Fader horizontal className="mini" value={gains[t] ?? 1} min={0} max={1.5} reset={1} label={tr(`Volume ${drums[t] ?? ''}`, `${drums[t] ?? ''} volume`)} format={percent} onChange={(value) => pattern({ t: 'trackGain', track: t, value })} />
            {Array.from({ length: steps }, (_, s) => {
              const v = grid?.[t]?.[s] ?? 0;
              return (
                <button
                  type="button" key={s} role="gridcell" aria-label={`${drums[t] ?? ''} ${s + 1}`} aria-pressed={v > 0} className={cx('step', s % 4 === 0 && 'beat', v > 0 && 'on', step === s && 'now')} style={{ '--vel': v / 127 } as React.CSSProperties}
                  onPointerDown={(e) => {
                    e.currentTarget.releasePointerCapture(e.pointerId);
                    // Maj : coup accentué ou doux.
                    const next = e.shiftKey ? (v === 0 || v > 100 ? 60 : 127) : v > 0 ? 0 : 110;
                    setPaint(next);
                    set(t, s, next);
                  }}
                  onPointerEnter={() => paint !== null && paint !== v && set(t, s, paint)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' || e.key === ' ') {
                      e.preventDefault();
                      set(t, s, v > 0 ? 0 : 110);
                    }
                  }}
                />
              );
            })}
          </div>
        ))}
      </div>
    </div>
  );
}
