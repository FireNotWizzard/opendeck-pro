// Panneau de droite de l'écran Pro : Automix, morceaux mis de côté, morceaux proches, fiche et paroles.
import { ArrowRight, ListPlus, Maximize2, Play, Plus, Search, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { openVisuals } from '../lib/actions';
import { startDrag, useDrop } from '../lib/drag';
import { deck, headOf } from '../lib/engine';
import { bpm, duration, time } from '../lib/format';
import { useAsync, useFrame } from '../lib/hooks';
import { tr } from '../lib/i18n';
import { lineAt, useLyrics } from '../lib/lyrics';
import { openMenu, openModal } from '../lib/overlay';
import { prefs, setPrefs, usePrefs, type Side } from '../lib/prefs';
import { freeDeck, load, patchSettings, preview, run, useApp, useSettings, useStore } from '../lib/store';
import { newCrate, trackMenu } from '../lib/trackMenu';
import { call } from '../lib/transport';
import type { Crate, Track } from '../lib/types';
import { Btn, cx, Empty, Switch } from '../ui/controls';
import { MatchRow, Queue, Radar, useLeadDeck, useMatches } from './Assistant';
import { KeyChip } from './Deck';
import { Thumb } from './LibraryViews';
import { TrackEditor } from './TrackEditor';

const TABS = (): { v: Side; label: string }[] => [
  { v: 'automix', label: 'Automix' }, { v: 'sidelist', label: 'Sidelist' }, { v: 'related', label: tr('Proches', 'Related') }, { v: 'info', label: tr('Infos', 'Info') }, { v: 'lyrics', label: tr('Paroles', 'Lyrics') },
];

export const addToSidelist = (ids: number[], at?: number) => {
  const rest = prefs().sidelist.filter((x) => !ids.includes(x));
  // Déplacer vers le bas : les lignes retirées au-dessus décalent le point de chute.
  const i = at === undefined ? rest.length : prefs().sidelist.slice(0, at).filter((x) => !ids.includes(x)).length;
  setPrefs({ sidelist: [...rest.slice(0, i), ...ids, ...rest.slice(i)].slice(0, 500) });
};

function Sidelist({ crates }: { crates: Crate[] }) {
  const ids = usePrefs((s) => s.sidelist);
  const version = useStore((s) => s.library);
  const selected = useStore((s) => s.selected);
  const [tracks] = useAsync(() => (ids.length ? call<Track[]>({ op: 'tracks', ids }) : Promise.resolve([])), [ids, version]);
  const list = (tracks ?? []).filter((t) => ids.includes(t.id));
  const drop = useDrop<HTMLDivElement>((p) => p.kind === 'tracks', (p, e) => {
    if (p.kind !== 'tracks') return;
    const rows = [...(drop.current?.querySelectorAll<HTMLElement>('.queue-row') ?? [])];
    const i = rows.findIndex((r) => e.clientY < r.getBoundingClientRect().top + r.offsetHeight / 2);
    addToSidelist(p.ids, i < 0 ? undefined : i);
  });
  return (
    <section className="queue-box">
      <header>
        <Btn small disabled={!selected.length} title={tr('Mettre de côté les morceaux sélectionnés', 'Set the selected tracks aside')} onClick={() => addToSidelist(selected.map((t) => t.id))}><Plus size={12} /> {tr('Sélection', 'Selection')}</Btn>
        <Btn small disabled={!list.length} title={tr('Tout ajouter à la file Automix', 'Add all to the Automix queue')} onClick={() => void run({ op: 'automixAdd', ids: list.map((t) => t.id), at: null })}><ListPlus size={13} /> Automix</Btn>
        <Btn small disabled={!list.length} onClick={() => void newCrate(null, list.map((t) => t.id))}>Playlist…</Btn>
        <span className="grow" />
        {ids.length > 0 && <button type="button" className="icon" aria-label={tr('Vider', 'Clear')} title={tr('Vider', 'Clear')} onClick={() => setPrefs({ sidelist: [] })}><X size={14} /></button>}
      </header>
      <div className="queue" ref={drop} data-testid="sidelist">
        {list.map((t) => (
          <div
            key={t.id} className="queue-row" onDoubleClick={() => void load(freeDeck(), t.id)} onPointerDown={(e) => startDrag(e, () => ({ kind: 'tracks', ids: [t.id], from: null }), () => t.title)}
            onContextMenu={(e) => openMenu(e, trackMenu([t], crates, null, (x) => openModal('edit', <TrackEditor tracks={x} />)))}
          >
            <span className="thumb"><Thumb id={t.id} /></span><span className="grow">{t.title}<small>{t.artist}</small></span><KeyChip camelot={t.camelot} /><span className="queue-bpm">{bpm(t.bpm)}<small>{time(t.duration)}</small></span>
            <button type="button" className="icon tiny" aria-label={tr('Pré-écouter', 'Preview')} onPointerDown={(e) => e.stopPropagation()} onClick={() => void preview(t.id, t.duration * 0.3)}><Play size={12} /></button>
            <button type="button" className="icon tiny" aria-label={tr('Charger', 'Load')} onPointerDown={(e) => e.stopPropagation()} onClick={() => void load(freeDeck(), t.id)}><ArrowRight size={13} /></button>
            <button type="button" className="icon tiny" aria-label={tr('Retirer', 'Remove')} onPointerDown={(e) => e.stopPropagation()} onClick={() => setPrefs({ sidelist: ids.filter((x) => x !== t.id) })}><X size={12} /></button>
          </div>
        ))}
        {!ids.length && <Empty title={tr('Rien de côté', 'Nothing set aside')}><p>{tr('Glissez ici les morceaux auxquels vous pensez pour plus tard. Ils restent d’une soirée à l’autre.', 'Drag tracks here to keep them for later. They stay from one night to the next.')}</p></Empty>}
      </div>
      {list.length > 0 && <small className="side-foot">{list.length} · {duration(list.reduce((s, t) => s + t.duration, 0))}</small>}
    </section>
  );
}

function Related() {
  const d = useLeadDeck();
  const ref = useApp((a) => a.decks[d]?.track ?? undefined);
  const selected = useStore((s) => s.selected[0]);
  const from = ref ?? selected;
  const list = useMatches(from, 40);
  const [hot, setHot] = useState<number | null>(null);
  const best = list.find((s) => s.track.id === hot) ?? list[0] ?? null;
  return (
    <section className="queue-box">
      <header><b className="grow">{from ? tr(`Après « ${from.title} »`, `After “${from.title}”`) : tr('Suggestions', 'Suggestions')}</b><Btn small onClick={() => setPrefs({ dock: 'assistant' })} title={tr('Roue des tonalités et importance des critères', 'Key wheel and weights')}>{tr('Roue', 'Wheel')}</Btn></header>
      {best && <Radar parts={best.parts} score={best.score} />}
      <div className="queue">
        {list.map((s) => <MatchRow key={s.track.id} s={s} on={best?.track.id === s.track.id} onHover={() => setHot(s.track.id)} />)}
        {!list.length && <Empty title={from ? tr('Rien d’assez proche', 'Nothing close enough') : tr('Chargez un morceau', 'Load a track')}><p>{tr('Les suggestions partent du deck qui joue.', 'Suggestions start from the playing deck.')}</p></Empty>}
      </div>
    </section>
  );
}

function Info() {
  const d = useLeadDeck();
  const selected = useStore((s) => s.selected);
  const loaded = useApp((a) => a.decks[d]?.track);
  const tracks = selected.length ? selected : loaded ? [loaded] : [];
  if (!tracks.length) return <Empty title={tr('Aucun morceau choisi', 'No track selected')}><p>{tr('Sélectionnez un morceau pour voir et corriger ses informations.', 'Select a track to see and edit its details.')}</p></Empty>;
  const one = tracks.length === 1 ? tracks[0] : undefined;
  return <div className="side-info"><TrackEditor key={tracks.map((t) => t.id).join()} tracks={tracks} inline />{one && <FileFacts id={one.id} />}</div>;
}

/** Où est le fichier, s'il existe en double, et si ses stems sont prêts. */
function FileFacts({ id }: { id: number }) {
  const version = useStore((s) => s.library);
  const [f] = useAsync(() => call<{ path: string; here: boolean; stems: string | null; twins: [number, string][] }>({ op: 'trackFile', id }), [id, version]);
  if (!f) return null;
  return (
    <dl className="file-facts" data-testid="file-facts">
      <dt>{tr('Fichier', 'File')}</dt><dd className={cx(!f.here && 'gone')} title={f.path}>{f.here ? f.path : tr(`Introuvable : ${f.path}`, `Not found: ${f.path}`)}</dd>
      <dt>Stems</dt><dd>{f.stems ? tr(`Prêts, ${f.stems}`, `Ready, ${f.stems}`) : tr('Pas encore séparés', 'Not separated yet')}</dd>
      <dt>{tr('Doublons', 'Duplicates')}</dt><dd>{f.twins.length ? f.twins.map(([i, p]) => <span key={i} title={p}>{p}</span>) : tr('Aucun', 'None')}</dd>
    </dl>
  );
}

function LyricsTab() {
  const d = useLeadDeck();
  const t = useApp((a) => a.decks[d]?.track);
  const { lyrics, find, busy } = useLyrics(t?.id ?? null);
  const auto = useSettings((s) => s.library.lyricsOnline);
  const strip = usePrefs((s) => s.lyricStrip);
  const [at, setAt] = useState(-1);
  const box = useRef<HTMLOListElement>(null);
  const lines = lyrics?.lines ?? [];
  // La molette de l'utilisateur suspend le défilement automatique.
  const free = useRef(0);
  useFrame(() => {
    const n = lyrics?.synced ? lineAt(lyrics.lines, headOf(d)) : -1;
    if (n !== at) setAt(n);
  });
  useEffect(() => {
    if (at < 0 || performance.now() < free.current) return;
    const el = box.current;
    const row = el?.children[at] as HTMLElement | undefined;
    if (el && row) el.scrollTo({ top: row.offsetTop - el.clientHeight / 2 + row.offsetHeight / 2, behavior: 'smooth' });
  }, [at]);
  if (!t) return <Empty title={tr('Chargez un morceau', 'Load a track')}><p>{tr('Les paroles suivent le deck qui joue.', 'Lyrics follow the playing deck.')}</p></Empty>;
  const from = { file: tr('Fichier à côté du morceau', 'File next to the track'), tags: tr('Dans le fichier audio', 'Inside the audio file'), online: 'LRCLIB', '': '' }[lyrics?.source ?? ''];
  return (
    <section className="queue-box">
      <header>
        <b className="grow">{t.title}</b>
        <button type="button" className={cx('btn small', strip && 'on')} aria-pressed={strip} title={tr('Montrer la ligne en cours sur la forme d’onde', 'Show the current line on the waveform')} onClick={() => setPrefs({ lyricStrip: !strip })}>{tr('Sur l’onde', 'On wave')}</button>
        <button type="button" className="icon" aria-label={tr('Paroles en grand', 'Big lyrics')} title={tr('Paroles en grand, dans la fenêtre des visuels', 'Big lyrics, in the visuals window')} onClick={() => {
          setPrefs({ karaoke: true });
          void openVisuals();
        }}><Maximize2 size={14} /></button>
      </header>
      {lines.length > 0 ? (
        <ol className={cx('lyrics', lyrics?.synced && 'synced')} ref={box} onWheel={() => {
          free.current = performance.now() + 4_000;
        }}>
          {lines.map((l, i) => {
            const sec = l.t;
            return <li key={i} className={cx(i === at && 'on')} {...(sec === null ? {} : { role: 'button', tabIndex: 0, title: time(sec), onClick: () => deck(d, { t: 'seek', sec }) })}>{l.text || '♪'}</li>;
          })}
        </ol>
      ) : lyrics && (
        <Empty title={tr('Pas de paroles', 'No lyrics')}>
          <p>{tr('Posez un fichier .lrc du même nom à côté du morceau, ou cherchez-les sur LRCLIB, une base libre et gratuite. Seuls le titre, l’artiste, l’album et la durée lui sont envoyés.', 'Put a .lrc file with the same name next to the track, or look them up on LRCLIB, a free and open database. Only the title, artist, album and length are sent.')}</p>
          <div className="actions center"><Btn className="primary" disabled={busy} onClick={() => void find()}><Search size={12} /> {busy ? tr('Recherche…', 'Searching…') : tr('Chercher sur LRCLIB', 'Search LRCLIB')}</Btn></div>
        </Empty>
      )}
      <footer><Switch on={auto} onChange={(lyricsOnline) => void patchSettings({ library: { lyricsOnline } })} label={tr('Toujours chercher en ligne', 'Always search online')} />{from && <small>{from}</small>}</footer>
    </section>
  );
}

export function SidePanel({ crates }: { crates: Crate[] }) {
  const tab = usePrefs((s) => s.side);
  return (
    <aside className="side-panel" aria-label={tr('Automix, infos et paroles', 'Automix, info and lyrics')}>
      <nav role="tablist">{TABS().map((t) => <button type="button" role="tab" key={t.v} aria-selected={tab === t.v} className={cx(tab === t.v && 'on')} onClick={() => setPrefs({ side: t.v })}>{t.label}</button>)}</nav>
      {tab === 'automix' && <Queue />}
      {tab === 'sidelist' && <Sidelist crates={crates} />}
      {tab === 'related' && <Related />}
      {tab === 'info' && <Info />}
      {tab === 'lyrics' && <LyricsTab />}
    </aside>
  );
}
