import { AudioLines, ChevronDown, ChevronRight, CircleHelp, Clock, Disc3, FileQuestion, Folder, FolderPlus, HeartPulse, FolderSearch, ListMusic, PanelRight, Pause, Play, Search, Radio, ShoppingBag, SlidersHorizontal, Sparkles, Star, Wand2, Wrench, X, type LucideIcon } from 'lucide-react';
import { memo, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { importFiles } from '../lib/actions';
import { name as camName, parse } from '../lib/camelot';
import { startDrag, useDrop } from '../lib/drag';
import { engineState } from '../lib/engine';
import { bpm, clamp, date, duration, time } from '../lib/format';
import { useAsync, useDebounced } from '../lib/hooks';
import { num, tr } from '../lib/i18n';
import { askColor, confirm, fail, menuUnder, openMenu, openModal, prompt, type MenuItem } from '../lib/overlay';
import { setPrefs, usePrefs } from '../lib/prefs';
import { sourceName, useSources } from '../lib/sources';
import { freeDeck, load, onEvent, preview, run, useApp, useStore } from '../lib/store';
import { newCrate, removeTracks, trackMenu } from '../lib/trackMenu';
import { call } from '../lib/transport';
import type { Crate, Page, Query, Rule, SortKey, SourceId, Track } from '../lib/types';
import { Btn, cx, Empty } from '../ui/controls';
import { KeyChip } from './Deck';
import { SmartCrate } from './SmartCrate';
import { Albums, HealthView, MiniWave, SearchHelp, Thumb, type HealthId } from './LibraryViews';
import { DuplicatesView, ExportCrate, HistoryView, ImportCollection, OrganizeView, RelocateView, SessionPlays, useSessions } from './LibraryTools';
import { Accounts, Explorer, Rail, SessionList, TreeTabs } from './Browser';
import { SidePanel } from './Side';
import { SOURCE_ICONS, SourcesHub, SourceView, WantedView } from './Sources';
import { TrackEditor } from './TrackEditor';

const PAGE = 200;

interface Column {
  id: string;
  label: string;
  width: string;
  sort?: SortKey;
  num?: boolean;
  /** `i` : rang du morceau dans la liste affichée. */
  cell: (t: Track, i: number) => React.ReactNode;
}
const Bar = ({ v, max }: { v: number | null; max: number }) => (v === null ? null : <span className="bar" title={`${v} / ${max}`}><i style={{ width: `${clamp(v / max, 0, 1) * 100}%` }} /></span>);

function Stars({ t }: { t: Track }) {
  return (
    <span className="stars" role="group" aria-label={tr('Note', 'Rating')}>
      {[1, 2, 3, 4, 5].map((n) => (
        <button
          type="button" key={n} tabIndex={-1} className={cx(n <= t.rating && 'on')} aria-label={`${n}`}
          onPointerDown={(e) => e.stopPropagation()}
          onClick={(e) => {
            e.stopPropagation();
            void run({ op: 'trackUpdate', id: t.id, patch: { rating: n === t.rating ? 0 : n } });
          }}
        ><Star size={11} fill={n <= t.rating ? 'currentColor' : 'none'} /></button>
      ))}
    </span>
  );
}

/** Prêt à mixer, encore à analyser, ou introuvable sur le disque. */
function State({ t }: { t: Track }) {
  const [tone, text] = t.missing ? ['bad', tr('Fichier introuvable', 'File not found')] : t.analyzed ? ['ok', tr('Analysé, prêt à mixer', 'Analyzed, ready to mix')] : ['', tr('Pas encore analysé', 'Not analyzed yet')];
  return <i className={cx('state-dot', tone)} role="img" aria-label={text} title={text} />;
}

export const COLUMNS = (): Column[] => [
  { id: 'no', label: '#', width: '34px', num: true, cell: (_, i) => i + 1 },
  { id: 'state', label: tr('État', 'Status'), width: '30px', cell: (t) => <State t={t} /> },
  { id: 'title', label: tr('Titre', 'Title'), width: 'minmax(120px,3fr)', sort: 'title', cell: (t) => t.title },
  { id: 'artist', label: tr('Artiste', 'Artist'), width: 'minmax(90px,2fr)', sort: 'artist', cell: (t) => t.artist },
  { id: 'wave', label: tr('Onde', 'Wave'), width: 'minmax(60px,1.5fr)', cell: (t) => <MiniWave t={t} /> },
  { id: 'bpm', label: 'BPM', width: '52px', sort: 'bpm', num: true, cell: (t) => bpm(t.bpm) },
  { id: 'key', label: tr('Tonalité', 'Key'), width: '58px', sort: 'key', cell: (t) => (t.camelot ? <KeyChip camelot={t.camelot} /> : '') },
  { id: 'energy', label: tr('Énergie', 'Energy'), width: '58px', sort: 'energy', cell: (t) => <Bar v={t.energy} max={10} /> },
  { id: 'duration', label: tr('Durée', 'Time'), width: '48px', sort: 'duration', num: true, cell: (t) => time(t.duration) },
  { id: 'genre', label: 'Genre', width: 'minmax(70px,1fr)', sort: 'genre', cell: (t) => t.genre },
  { id: 'rating', label: tr('Note', 'Rating'), width: '78px', sort: 'rating', cell: (t) => <Stars t={t} /> },
  { id: 'tags', label: tr('Étiquettes', 'Tags'), width: 'minmax(80px,1fr)', cell: (t) => t.tags.map((x) => <span className="tag" key={x}>{x}</span>) },
  { id: 'album', label: 'Album', width: 'minmax(90px,1.4fr)', sort: 'album', cell: (t) => t.album },
  { id: 'year', label: tr('Année', 'Year'), width: '48px', sort: 'year', num: true, cell: (t) => t.year ?? '' },
  { id: 'danceability', label: tr('Dansant', 'Dance'), width: '66px', sort: 'danceability', cell: (t) => <Bar v={t.danceability} max={100} /> },
  { id: 'vocal', label: tr('Voix', 'Vocal'), width: '60px', sort: 'vocal', cell: (t) => <Bar v={t.vocal} max={100} /> },
  { id: 'mood', label: tr('Humeur', 'Mood'), width: '60px', sort: 'mood', cell: (t) => <Bar v={t.mood} max={100} /> },
  { id: 'label', label: 'Label', width: 'minmax(70px,1fr)', cell: (t) => t.label },
  { id: 'comment', label: tr('Commentaire', 'Comment'), width: 'minmax(80px,1.2fr)', cell: (t) => t.comment },
  { id: 'playCount', label: tr('Lectures', 'Plays'), width: '58px', sort: 'playCount', num: true, cell: (t) => t.playCount || '' },
  { id: 'lastPlayed', label: tr('Joué le', 'Last played'), width: '70px', sort: 'lastPlayed', cell: (t) => date(t.lastPlayed) },
  { id: 'addedAt', label: tr('Ajouté le', 'Added'), width: '70px', sort: 'addedAt', cell: (t) => date(t.addedAt) },
  { id: 'codec', label: 'Format', width: '92px', cell: (t) => `${t.codec} ${t.bitrate || ''}` },
];

const cond = (field: string, op: string, value?: unknown, value2?: unknown): Rule => ({ type: 'cond', field, op, value, value2 }) as Rule;

interface Virtual {
  id: string;
  label: string;
  rule: Rule;
  icon: LucideIcon;
}
/** Dossiers toujours présents, calculés à la demande. */
const VIRTUAL = (): Virtual[] => [
  { id: 'recent', label: tr('Ajoutés récemment', 'Recently added'), rule: cond('addedDays', 'lte', 30), icon: Clock },
  { id: 'never', label: tr('Jamais joués', 'Never played'), rule: cond('playCount', 'is', 0), icon: Sparkles },
];
/** Listes ouvertes depuis la page Santé : elles n'encombrent pas la colonne de gauche. */
const HEALTH = (): (Virtual & { id: HealthId })[] => [
  { id: 'raw', label: tr('Non analysés', 'Not analyzed'), rule: cond('analyzed', 'is', false), icon: AudioLines },
  { id: 'missing', label: tr('Fichiers introuvables', 'Missing files'), rule: cond('missing', 'is', true), icon: FileQuestion },
  { id: 'noArtist', label: tr('Sans artiste', 'Without artist'), rule: cond('artist', 'isEmpty'), icon: FileQuestion },
  { id: 'noGenre', label: tr('Sans genre', 'Without genre'), rule: cond('genre', 'isEmpty'), icon: FileQuestion },
  { id: 'noYear', label: tr('Sans année', 'Without year'), rule: cond('year', 'isEmpty'), icon: FileQuestion },
  { id: 'noKey', label: tr('Sans tonalité', 'Without key'), rule: { type: 'group', join: 'and', rules: [cond('key', 'isEmpty'), cond('analyzed', 'is', true)] }, icon: FileQuestion },
  {
    id: 'lowQuality', label: tr('Sous 192 kb/s', 'Under 192 kb/s'), icon: FileQuestion,
    rule: { type: 'group', join: 'and', rules: [cond('bitrate', 'gt', 0), cond('bitrate', 'lt', 192), { type: 'group', join: 'not', rules: ['wav', 'flac', 'aiff'].map((c) => cond('codec', 'is', c)) }] },
  },
];
const virtual = (id: string) => [...VIRTUAL(), ...HEALTH()].find((v) => v.id === id);

interface Filters {
  bpm: [string, string];
  key: string;
  energy: [string, string];
}
const NONE: Filters = { bpm: ['', ''], key: '', energy: ['', ''] };
const range = (field: string, [a, b]: [string, string]): Rule[] => {
  const [x, y] = [a, b].map((v) => (v.trim() ? Number(v.replace(',', '.')) : NaN));
  if (x !== undefined && y !== undefined && !Number.isNaN(x) && !Number.isNaN(y)) return [cond(field, 'between', x, y)];
  if (x !== undefined && !Number.isNaN(x)) return [cond(field, 'gte', x)];
  if (y !== undefined && !Number.isNaN(y)) return [cond(field, 'lte', y)];
  return [];
};

const trackOn = (d: number) => useStore.getState().app?.decks[d]?.track;

export type Place = { kind: 'all' } | { kind: 'albums' } | { kind: 'sources' } | { kind: 'source'; id: SourceId } | { kind: 'wanted' } | { kind: 'album'; name: string } | { kind: 'crate'; id: number } | { kind: 'virtual'; id: string } | { kind: 'folder'; path: string | null } | { kind: 'session'; id: number };

export function useCrates(): Crate[] {
  const n = useStore((s) => s.library);
  const [v] = useAsync(() => call<Crate[]>({ op: 'crates' }), [n]);
  return useMemo(() => v ?? [], [v]);
}

const editTracks = (t: Track[]) => openModal('edit', <TrackEditor tracks={t} />);

function CrateRow({ c, all, depth, place, go }: { c: Crate; all: Crate[]; depth: number; place: Place; go: (p: Place) => void }) {
  const [open, setOpen] = useState(true);
  const kids = all.filter((x) => x.parentId === c.id);
  const ref = useDrop<HTMLDivElement>(
    (p) => (p.kind === 'tracks' && !c.rules) || (p.kind === 'crate' && p.id !== c.id),
    (p) => {
      if (p.kind === 'tracks') void run({ op: 'crateAdd', id: c.id, tracks: p.ids });
      if (p.kind === 'crate') void run({ op: 'crateMove', id: p.id, parent: c.id, position: 0 });
    },
  );
  const on = place.kind === 'crate' && place.id === c.id;
  const Icon = c.rules ? Sparkles : kids.length ? Folder : ListMusic;
  const menu = (): MenuItem[] => [
    ...(c.rules ? [{ label: tr('Modifier les règles…', 'Edit rules…'), run: () => openModal('smart', <SmartCrate crate={c} parent={c.parentId} />) }] : []),
    { label: tr('Renommer…', 'Rename…'), run: () => void prompt(tr('Renommer', 'Rename'), c.name).then((n) => (n ? run({ op: 'crateUpdate', id: c.id, name: n, rules: null, color: null }) : null)) },
    { label: tr('Couleur…', 'Colour…'), run: () => void askColor(tr('Couleur', 'Colour'), c.color || '#8a929b').then((v) => (v ? run({ op: 'crateUpdate', id: c.id, name: null, rules: null, color: v }) : null)) },
    { label: tr('Nouvelle playlist dedans…', 'New playlist inside…'), run: () => void newCrate(c.id) },
    ...(c.parentId !== null ? [{ label: tr('Sortir du dossier', 'Move to top level'), run: () => void run({ op: 'crateMove', id: c.id, parent: null, position: 0 }) }] : []),
    { sep: true, label: '' },
    { label: tr('Ajouter le tout à l’Automix', 'Add all to Automix'), run: () => void call<Page>({ op: 'search', query: { crateId: c.id, recursive: true, limit: 500, sort: 'position' } }).then((p) => run({ op: 'automixAdd', ids: p.tracks.map((t) => t.id), at: null })).catch(fail) },
    { label: tr('Exporter…', 'Export…'), run: () => openModal('export', <ExportCrate crate={c} all={all} />) },
    { sep: true, label: '' },
    { label: tr('Supprimer…', 'Delete…'), danger: true, run: () => void confirm(tr(`Supprimer « ${c.name} » ?`, `Delete “${c.name}”?`), tr('Les morceaux restent dans la bibliothèque.', 'Tracks stay in the library.'), tr('Supprimer', 'Delete')).then((ok) => {
      if (!ok) return;
      if (on) go({ kind: 'all' });
      void run({ op: 'crateDelete', id: c.id });
    }) },
  ];
  return (
    <>
      <div
        ref={ref} className={cx('crate', on && 'on')} role="treeitem" aria-selected={on} aria-expanded={kids.length ? open : undefined} style={{ paddingLeft: 8 + depth * 14 }}
        onClick={() => go({ kind: 'crate', id: c.id })} onContextMenu={(e) => openMenu(e, menu())}
        onPointerDown={(e) => startDrag(e, () => ({ kind: 'crate', id: c.id }), () => c.name)}
      >
        {kids.length > 0 && (
          <button type="button" className="icon tiny" aria-label={open ? tr('Replier', 'Collapse') : tr('Déplier', 'Expand')} onClick={(e) => {
            e.stopPropagation();
            setOpen(!open);
          }}>{open ? <ChevronDown size={12} /> : <ChevronRight size={12} />}</button>
        )}
        <Icon size={13} style={c.color ? { color: c.color } : undefined} />
        <span className="grow">{c.name}</span>
        <small>{c.count}</small>
      </div>
      {open && kids.map((k) => <CrateRow key={k.id} c={k} all={all} depth={depth + 1} place={place} go={go} />)}
    </>
  );
}

/** Entrée fixe de la colonne de gauche. */
function Fixed({ to, icon: Icon, label, place, go }: { to: Place; icon: LucideIcon; label: string; place: Place; go: (p: Place) => void }) {
  const on = JSON.stringify(to) === JSON.stringify(place) || (to.kind === 'albums' && place.kind === 'album');
  return <div className={cx('crate', on && 'on')} role="treeitem" aria-selected={on} onClick={() => go(to)}><Icon size={14} /><span className="grow">{label}</span></div>;
}

const Row = memo(function Row({ t, cols, grid, selected, deckNo, now, onDown, onOpen, onMenu, top, crate, index }: {
  t: Track; cols: Column[]; grid: string; selected: boolean; deckNo: number; now: boolean; top: number; crate: number | null; index: number;
  onDown: (e: React.PointerEvent, t: Track, i: number) => void; onOpen: (t: Track) => void; onMenu: (e: React.MouseEvent, t: Track, i: number) => void;
}) {
  return (
    <div
      className={cx('tr', selected && 'sel', t.missing && 'missing', t.playCount > 0 && 'played', deckNo >= 0 && 'loaded')} role="row" aria-selected={selected} data-id={t.id}
      style={{ gridTemplateColumns: grid, transform: `translateY(${top}px)`, ...(deckNo >= 0 ? { '--deck': `var(--deck-${deckNo + 1})` } : {}) } as React.CSSProperties}
      onPointerDown={(e) => {
        onDown(e, t, index);
        startDrag(e, () => {
          const sel = useStore.getState().selected;
          const ids = sel.some((x) => x.id === t.id) ? sel.map((x) => x.id) : [t.id];
          return { kind: 'tracks', ids, from: crate };
        }, () => {
          const n = useStore.getState().selected.length;
          return n > 1 ? tr(`${n} morceaux`, `${n} tracks`) : `${t.artist ? `${t.artist} · ` : ''}${t.title}`;
        });
      }}
      onDoubleClick={() => onOpen(t)} onContextMenu={(e) => onMenu(e, t, index)}
    >
      <span className="td first">
        <span className="thumb">
          <Thumb id={t.id} />
          {deckNo >= 0 && <b title={tr(`Sur le deck ${deckNo + 1}`, `On deck ${deckNo + 1}`)}>{deckNo + 1}</b>}
          <button type="button" tabIndex={-1} className={cx('play', now && 'now')} aria-label={tr('Pré-écouter', 'Preview')} title={tr('Pré-écouter au casque', 'Preview in headphones')} onPointerDown={(e) => e.stopPropagation()} onClick={(e) => {
            e.stopPropagation();
            void preview(t.id, t.duration * 0.3);
          }}>{now ? <Pause size={12} fill="currentColor" strokeWidth={0} /> : <Play size={12} fill="currentColor" strokeWidth={0} />}</button>
        </span>
      </span>
      {cols.map((c) => <span key={c.id} className={cx('td', c.id === 'title' && 'title', c.num && 'num')} role="cell">{c.cell(t, index)}</span>)}
    </div>
  );
});

export function Library({ prep, pro }: { prep?: boolean; pro?: boolean }) {
  const crates = useCrates();
  const version = useStore((s) => s.library);
  const [place, setPlace] = useState<Place>({ kind: 'all' });
  const [text, setText] = useState('');
  const ROW = usePrefs((s) => s.dense) ? 26 : 34;
  const sources = useSources();
  const ready = sources.filter((s) => s.ready).map((s) => s.id);
  const sessions = useSessions();
  const treeOpen = usePrefs((s) => s.treeOpen);
  const treeTab = usePrefs((s) => s.treeTab);
  const sideOpen = usePrefs((s) => s.sideOpen);
  // Contenu venu d'ailleurs : la liste locale reste en place derrière, sans réagir aux commandes.
  const online = place.kind === 'sources' || place.kind === 'source' || place.kind === 'wanted' || place.kind === 'folder' || place.kind === 'session';
  const [filters, setFilters] = useState<Filters>(NONE);
  const [showFilters, setShowFilters] = useState(false);
  const sort = usePrefs((s) => s.sort);
  const desc = usePrefs((s) => s.desc);
  const [manual, setManual] = useState(true);
  const colIds = usePrefs((s) => s.columns);
  const lang = useApp((a) => a.settings.lang);
  const notation = usePrefs((s) => s.keyNotation);
  const cols = useMemo(() => {
    const all = COLUMNS();
    return colIds.map((i) => all.find((c) => c.id === i)).filter((c): c is Column => !!c);
    // La langue et la notation changent le contenu des cellules, sans changer la liste.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [colIds, lang, notation]);
  const grid = `36px ${cols.map((c) => c.width).join(' ')}`;
  const q = useDebounced(text, 120);
  // Un serveur distant n'a pas à recevoir une question par lettre tapée.
  const slow = useDebounced(text.trim(), 450);
  const crate = place.kind === 'crate' ? crates.find((c) => c.id === place.id) ?? null : null;
  const ordered = !!crate && !crate.rules && manual;

  const query = useMemo<Query>(() => {
    const rules: Rule[] = [...range('bpm', filters.bpm), ...range('energy', filters.energy)];
    if (parse(filters.key)) rules.push(cond('key', 'compatible', filters.key));
    if (place.kind === 'virtual') {
      const v = virtual(place.id);
      if (v) rules.push(v.rule);
    }
    if (place.kind === 'album') rules.push(cond('album', 'is', place.name));
    return {
      text: q, crateId: place.kind === 'crate' ? place.id : null, recursive: true, sort: ordered ? 'position' : sort, desc: ordered ? false : desc,
      rule: rules.length ? { type: 'group', join: 'and', rules } : null,
    };
  }, [q, filters, place, sort, desc, ordered]);
  const queryKey = JSON.stringify(query);

  const [data, setData] = useState<{ key: string; total: number; secs: number; pages: Record<number, Track[]> }>({ key: '', total: 0, secs: 0, pages: {} });
  const box = useRef<HTMLDivElement>(null);
  const [view, setView] = useState({ top: 0, h: 400 });
  const cursor = useRef(0);
  const first = Math.max(0, Math.floor(view.top / ROW) - 6);
  const lastRow = Math.ceil((view.top + view.h) / ROW) + 6;
  const need = `${Math.floor(first / PAGE)}-${Math.floor(lastRow / PAGE)}`;

  useEffect(() => {
    if (box.current) box.current.scrollTop = 0;
    cursor.current = 0;
  }, [queryKey]);
  useEffect(() => {
    let live = true;
    const [a = 0, b = 0] = need.split('-').map(Number);
    for (let p = a; p <= b; p++) {
      call<Page>({ op: 'search', query: { ...(JSON.parse(queryKey) as Query), offset: p * PAGE, limit: PAGE } }).then((r) => {
        if (!live) return;
        setData((d) => ({ key: queryKey, total: r.total, secs: r.totalSecs, pages: { ...(d.key === queryKey ? d.pages : {}), [p]: r.tracks } }));
      }).catch(fail);
    }
    return () => {
      live = false;
    };
  }, [queryKey, need, version]);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const o = new ResizeObserver(() => setView((v) => ({ ...v, h: el.clientHeight })));
    o.observe(el);
    return () => o.disconnect();
  }, []);

  const at = useCallback((i: number) => data.pages[Math.floor(i / PAGE)]?.[i % PAGE], [data]);
  const selected = useStore((s) => s.selected);
  const selIds = useMemo(() => new Set(selected.map((t) => t.id)), [selected]);
  const anchor = useRef(0);

  // Les objets sélectionnés suivent les modifications faites dans la bibliothèque.
  useEffect(() => {
    const byId = new Map(Object.values(data.pages).flat().map((t) => [t.id, t]));
    const cur = useStore.getState().selected;
    const next = cur.map((t) => byId.get(t.id) ?? t);
    if (next.some((t, i) => t !== cur[i])) useStore.setState({ selected: next });
  }, [data]);

  const reveal = useCallback((i: number) => {
    const el = box.current;
    if (!el) return;
    const y = i * ROW;
    if (y < el.scrollTop) el.scrollTop = y;
    else if (y + ROW > el.scrollTop + el.clientHeight) el.scrollTop = y + ROW - el.clientHeight;
  }, [ROW]);
  const moveBy = useCallback((n: number) => {
    const i = clamp(cursor.current + n, 0, Math.max(0, data.total - 1));
    const t = at(i);
    if (!t) return reveal(i);
    cursor.current = i;
    anchor.current = i;
    useStore.setState({ selected: [t] });
    reveal(i);
  }, [at, data.total, reveal]);

  const [pane, setPane] = useState<'tree' | 'list'>('list');
  const readyKey = ready.join();
  const flat = useMemo(() => {
    const sources = readyKey ? readyKey.split(',').map((id): Place => ({ kind: 'source', id: id as SourceId })) : [];
    const out: Place[] = [{ kind: 'all' }, { kind: 'albums' }, ...VIRTUAL().map((v): Place => ({ kind: 'virtual', id: v.id })), { kind: 'sources' }, ...sources, { kind: 'wanted' }];
    const walk = (p: number | null) => crates.filter((c) => c.parentId === p).forEach((c) => {
      out.push({ kind: 'crate', id: c.id });
      walk(c.id);
    });
    walk(null);
    return out;
  }, [crates, readyKey]);
  const go = useCallback((p: Place) => {
    setPlace(p);
    setManual(true);
  }, []);

  useEffect(() => {
    const step = (n: number) => {
      if (pane === 'list') return online ? undefined : moveBy(n);
      const i = flat.findIndex((p) => JSON.stringify(p) === JSON.stringify(place));
      const p = flat[clamp(i + n, 0, flat.length - 1)];
      if (p) go(p);
    };
    const key = (e: Event) => step((e as CustomEvent<number>).detail);
    window.addEventListener('od-browse', key);
    const off = onEvent('ui', (e) => {
      if (e.action === 'browse') step(Math.sign(e.value) * Math.max(1, Math.round(Math.abs(e.value))));
      else if (e.action === 'pane') setPane(e.value < 0 ? 'tree' : 'list');
      else if (e.action === 'enter') setPane((p) => (p === 'tree' ? 'list' : 'tree'));
      else if (e.action === 'load' && !online) {
        const t = useStore.getState().selected[0];
        if (t && e.deck !== null) void load(e.deck, t.id);
      }
    });
    return () => {
      window.removeEventListener('od-browse', key);
      off();
    };
  }, [pane, flat, place, go, moveBy, online]);

  const onDown = useCallback((e: React.PointerEvent, t: Track, i: number) => {
    if (e.button !== 0) return;
    setPane('list');
    const cur = useStore.getState().selected;
    cursor.current = i;
    if (e.shiftKey) {
      const [a, b] = [Math.min(anchor.current, i), Math.max(anchor.current, i)];
      const pick: Track[] = [];
      for (let k = a; k <= b; k++) {
        const x = at(k);
        if (x) pick.push(x);
      }
      useStore.setState({ selected: pick });
      return;
    }
    anchor.current = i;
    if (e.ctrlKey || e.metaKey) useStore.setState({ selected: cur.some((x) => x.id === t.id) ? cur.filter((x) => x.id !== t.id) : [...cur, t] });
    else if (!cur.some((x) => x.id === t.id) || cur.length === 1) useStore.setState({ selected: [t] });
  }, [at]);
  const crateRef = useRef({ crates, crate });
  useEffect(() => {
    crateRef.current = { crates, crate };
  });
  const onMenu = useCallback((e: React.MouseEvent, t: Track, i: number) => {
    let cur = useStore.getState().selected;
    if (!cur.some((x) => x.id === t.id)) {
      cur = [t];
      cursor.current = i;
      useStore.setState({ selected: cur });
    }
    openMenu(e, trackMenu([t, ...cur.filter((x) => x.id !== t.id)], crateRef.current.crates, crateRef.current.crate, editTracks));
  }, []);
  const onOpen = useCallback((t: Track) => void load(freeDeck(), t.id), []);

  const d0 = useApp((a) => a.decks[0]?.track?.id);
  const d1 = useApp((a) => a.decks[1]?.track?.id);
  const d2 = useApp((a) => a.decks[2]?.track?.id);
  const d3 = useApp((a) => a.decks[3]?.track?.id);
  const pre = useApp((a) => a.timeline.track);

  // Réordonner une playlist : on lâche les morceaux entre deux lignes.
  const list = useDrop<HTMLDivElement>((p) => p.kind === 'tracks' && ordered && p.from === crate?.id, (p, e) => {
    const el = box.current;
    if (p.kind !== 'tracks' || !el || !crate) return;
    const row = Math.round((e.clientY - el.getBoundingClientRect().top + el.scrollTop) / ROW);
    void call<Page>({ op: 'search', query: { crateId: crate.id, sort: 'position', limit: 1000 } }).then((all) => {
      const ids = all.tracks.map((t) => t.id);
      const before = ids.slice(0, row).filter((x) => !p.ids.includes(x));
      const after = ids.slice(row).filter((x) => !p.ids.includes(x));
      return call({ op: 'crateReorder', id: crate.id, tracks: [...before, ...p.ids, ...after] });
    }).catch(fail);
  });

  const matchKey = () => {
    const e = engineState();
    const lead = e.decks.findIndex((s) => s.leader && s.playing);
    const t = trackOn(lead >= 0 ? lead : 0);
    const c = parse(t?.camelot);
    return { key: c ? camName(c) : '', bpm: t?.bpm ? ([String(Math.floor(t.bpm * 0.94)), String(Math.ceil(t.bpm * 1.06))] as [string, string]) : NONE.bpm };
  };
  const active = !!(filters.key || filters.bpm.some(Boolean) || filters.energy.some(Boolean));

  const sortBy = (c: Column) => {
    if (!c.sort) return;
    if (ordered || c.sort !== sort) {
      setManual(false);
      setPrefs({ sort: c.sort, desc: false });
    } else if (!desc) setPrefs({ desc: true });
    else if (crate && !crate.rules) setManual(true);
    else setPrefs({ desc: false });
  };

  const rows: React.ReactNode[] = [];
  for (let i = first; i <= Math.min(lastRow, data.total - 1); i++) {
    const t = at(i);
    if (!t) continue;
    rows.push(
      <Row key={t.id} t={t} index={i} cols={cols} grid={grid} top={i * ROW} selected={selIds.has(t.id)} deckNo={[d0, d1, d2, d3].indexOf(t.id)} now={pre === t.id} crate={crate?.id ?? null} onDown={onDown} onOpen={onOpen} onMenu={onMenu} />,
    );
  }
  const analyzed = useApp((a) => a.analysis.pending + a.analysis.running);
  const health = () => openModal('health', <HealthView onPick={(id) => {
    setText('');
    setFilters(NONE);
    go({ kind: 'virtual', id });
  }} />);
  const songs = place.kind !== 'albums' && !online;
  // Un album ou une liste de la page Santé n'est pas dans la colonne de gauche : on dit où l'on est, et comment en sortir.
  const inside = place.kind === 'album' ? place.name : place.kind === 'virtual' ? HEALTH().find((v) => v.id === place.id)?.label : undefined;
  const tools = (): MenuItem[] => [
    { label: tr('Ajouter des fichiers…', 'Add files…'), run: () => void importFiles(false) },
    { label: tr('Ajouter un dossier…', 'Add a folder…'), run: () => void importFiles(true) },
    { label: tr('Reprendre un autre logiciel DJ…', 'Bring over another DJ app…'), run: () => openModal('import', <ImportCollection />) },
    { sep: true, label: '' },
    { label: tr('Analyser tout ce qui ne l’est pas', 'Analyze everything new'), disabled: analyzed > 0, run: () => void run({ op: 'analyzeAll' }) },
    { label: tr('Santé de la bibliothèque…', 'Library health…'), run: health },
    { label: tr('Chercher les doublons…', 'Find duplicates…'), run: () => openModal('dup', <DuplicatesView />) },
    { label: tr('Ranger les fichiers…', 'Organize files…'), run: () => openModal('organize', <OrganizeView ids={selected.map((t) => t.id)} />) },
    { label: tr('Retrouver les fichiers déplacés…', 'Relocate missing files…'), run: () => openModal('relocate', <RelocateView />) },
    { sep: true, label: '' },
    { label: tr('Exporter vers une clé USB ou un fichier…', 'Export to USB or file…'), run: () => openModal('export', <ExportCrate crate={crate} all={crates} />) },
    { label: tr('Historique des sessions…', 'Session history…'), run: () => openModal('history', <HistoryView />) },
  ];

  const history = pro && treeTab === 'history';
  return (
    <section className={cx('library', prep && 'prep', pro && 'pro-lib')} style={{ '--row': `${ROW}px` } as React.CSSProperties} aria-label={tr('Bibliothèque', 'Library')} data-files="library">
      {pro && <Rail place={place} go={go} sources={sources} />}
      {(!pro || treeOpen) && <aside className={cx('tree', pane === 'tree' && 'active')}>
        {pro && <TreeTabs />}
        {history ? <div className="tree-list" role="tree"><SessionList sessions={sessions ?? []} place={place} go={go} /></div> : <div className="tree-list" role="tree">
          <Fixed to={{ kind: 'all' }} icon={AudioLines} label={tr('Toute la musique', 'All music')} place={place} go={go} />
          <Fixed to={{ kind: 'albums' }} icon={Disc3} label="Albums" place={place} go={go} />
          {VIRTUAL().map((v) => <Fixed key={v.id} to={{ kind: 'virtual', id: v.id }} icon={v.icon} label={v.label} place={place} go={go} />)}
          {!pro && <>
            <h3>Sources</h3>
            <Fixed to={{ kind: 'sources' }} icon={Radio} label={tr('Toutes les sources', 'All sources')} place={place} go={go} />
            {ready.map((id) => <Fixed key={id} to={{ kind: 'source', id }} icon={SOURCE_ICONS[id]} label={sourceName(id)} place={place} go={go} />)}
            <Fixed to={{ kind: 'wanted' }} icon={ShoppingBag} label={tr('Liste d’achats', 'Wanted list')} place={place} go={go} />
            <Fixed to={{ kind: 'folder', path: null }} icon={FolderSearch} label={tr('Dossiers de l’ordinateur', 'Computer folders')} place={place} go={go} />
          </>}
          <h3>Playlists</h3>
          {crates.filter((c) => c.parentId === null).map((c) => <CrateRow key={c.id} c={c} all={crates} depth={0} place={place} go={go} />)}
          {!crates.length && <p className="hint">{tr('Créez une playlist ou une playlist intelligente ci-dessous.', 'Create a playlist or a smart playlist below.')}</p>}
        </div>}
        {pro && <Accounts sources={sources} go={(id) => go({ kind: 'source', id })} />}
        {!history && <div className="tree-foot">
          <Btn small onClick={() => void newCrate(null)}><FolderPlus size={13} /> Playlist</Btn>
          <Btn small data-testid="new-smart" onClick={() => openModal('smart', <SmartCrate crate={null} parent={null} />)}><Wand2 size={12} /> {tr('Intelligente', 'Smart')}</Btn>
        </div>}
      </aside>}
      <div className="list">
        <div className="list-bar">
          <label className="search">
            <Search size={14} />
            <input data-search type="search" value={text} placeholder={place.kind === 'source' ? tr(`Chercher dans ${sourceName(place.id)}`, `Search ${sourceName(place.id)}`) : place.kind === 'wanted' ? tr('Chercher un titre', 'Find a track') : place.kind === 'albums' ? tr('Chercher un album', 'Find an album') : place.kind === 'folder' ? tr('Filtrer ce dossier', 'Filter this folder') : tr('Titre, artiste, bpm:120-126, clé:~8A', 'Title, artist, bpm:120-126, key:~8A')} aria-label={tr('Rechercher', 'Search')} onChange={(e) => {
              setText(e.target.value);
              // Le hub n'a rien à chercher : on retrouve toute la musique.
              if (place.kind === 'sources') go({ kind: 'all' });
            }} onKeyDown={(e) => {
              if (e.key === 'ArrowDown') {
                e.preventDefault();
                e.currentTarget.blur();
                moveBy(0);
              }
              if (e.key === 'Escape') {
                setText('');
                e.currentTarget.blur();
              }
            }} />
            {text ? <button type="button" className="icon tiny" aria-label={tr('Effacer', 'Clear')} onClick={() => setText('')}><X size={12} /></button>
              : songs && <button type="button" className="icon tiny" aria-label={tr('Aide à la recherche', 'Search help')} title={tr('Chercher par tempo, tonalité, année…', 'Search by tempo, key, year…')} onClick={() => openModal('search', <SearchHelp onTry={setText} />)}><CircleHelp size={13} /></button>}
          </label>
          {inside !== undefined && <button type="button" className="chip on" title={tr('Revenir', 'Go back')} onClick={() => go({ kind: place.kind === 'album' ? 'albums' : 'all' })}>{inside} <X size={11} /></button>}
          {songs && <><Btn small on={showFilters || active} onClick={() => setShowFilters(!showFilters)}><SlidersHorizontal size={12} /> {tr('Filtres', 'Filters')}</Btn>
          <Btn small title={tr('Tempo et tonalité compatibles avec le deck qui joue', 'Tempo and key that fit the playing deck')} onClick={() => {
            const m = matchKey();
            if (!m.key && !m.bpm[0]) return;
            setShowFilters(true);
            setFilters({ ...filters, ...m });
          }}><Sparkles size={12} /> {tr('Compatible', 'Match')}</Btn></>}
          <span className="grow" />
          <button type="button" className="icon" aria-label={tr('Santé de la bibliothèque', 'Library health')} title={tr('Santé de la bibliothèque', 'Library health')} onClick={health}><HeartPulse size={15} /></button>
          {songs && <span className="count" data-testid="track-count">{tr(`${num(data.total)} titre${data.total > 1 ? 's' : ''}`, `${num(data.total)} track${data.total === 1 ? '' : 's'}`)}{data.secs > 0 && ` · ${duration(data.secs)}`}</span>}
          <Btn small data-testid="library-tools" onClick={(e) => menuUnder(e.currentTarget, tools())}><Wrench size={12} /> {tr('Outils', 'Tools')} <ChevronDown size={11} /></Btn>
          {pro && <button type="button" className={cx('icon', sideOpen && 'on')} aria-pressed={sideOpen} aria-label={tr('Panneau Automix, infos et paroles', 'Automix, info and lyrics panel')} title={tr('Panneau Automix, infos et paroles', 'Automix, info and lyrics panel')} onClick={() => setPrefs({ sideOpen: !sideOpen })}><PanelRight size={15} /></button>}
        </div>
        {place.kind === 'albums' && <Albums text={q} onOpen={(name) => {
          setText('');
          go({ kind: 'album', name });
        }} />}
        {place.kind === 'sources' && <SourcesHub onOpen={(id) => go(id === 'wanted' ? { kind: 'wanted' } : { kind: 'source', id })} />}
        {place.kind === 'source' && <SourceView key={place.id} id={place.id} text={slow} active={pane === 'list'} onHub={() => go({ kind: 'sources' })} />}
        {place.kind === 'wanted' && <WantedView text={text} />}
        {place.kind === 'folder' && <Explorer path={place.path} text={text} go={(path) => {
          setText('');
          go({ kind: 'folder', path });
        }} />}
        {place.kind === 'session' && <div className="session"><SessionPlays session={sessions?.find((x) => x.id === place.id)} /></div>}
        {songs && showFilters && (
          <div className="filters">
            {([['bpm', 'BPM'], ['energy', tr('Énergie', 'Energy')]] as const).map(([k, l]) => (
              <label key={k}>{l}
                <input className="field" inputMode="decimal" aria-label={`${l} min`} placeholder="min" value={filters[k][0]} onChange={(e) => setFilters({ ...filters, [k]: [e.target.value, filters[k][1]] })} />
                <input className="field" inputMode="decimal" aria-label={`${l} max`} placeholder="max" value={filters[k][1]} onChange={(e) => setFilters({ ...filters, [k]: [filters[k][0], e.target.value] })} />
              </label>
            ))}
            <label>{tr('Compatible avec', 'Compatible with')}
              <select className="select" value={filters.key} onChange={(e) => setFilters({ ...filters, key: e.target.value })}>
                <option value="">{tr('toute tonalité', 'any key')}</option>
                {Array.from({ length: 24 }, (_, i) => `${(i >> 1) + 1}${i % 2 ? 'B' : 'A'}`).map((k) => <option key={k}>{k}</option>)}
              </select>
            </label>
            {active && <Btn small onClick={() => setFilters(NONE)}>{tr('Tout effacer', 'Clear all')}</Btn>}
          </div>
        )}
        {/* La liste reste en place derrière les albums : on la retrouve là où on l'avait laissée. */}
        <div hidden={!songs} className="thead" role="row" style={{ gridTemplateColumns: grid }} onContextMenu={(e) => openMenu(e, COLUMNS().map((c) => ({
          label: c.label, checked: colIds.includes(c.id),
          run: () => setPrefs({ columns: colIds.includes(c.id) ? (colIds.length > 1 ? colIds.filter((x) => x !== c.id) : colIds) : [...colIds, c.id] }),
        })))}>
          <span />
          {cols.map((c) => (
            <button type="button" key={c.id} role="columnheader" className={cx(c.num && 'num', !ordered && c.sort === sort && 'on')} aria-sort={!ordered && c.sort === sort ? (desc ? 'descending' : 'ascending') : undefined} disabled={!c.sort} onClick={() => sortBy(c)}>
              {c.label}{!ordered && c.sort === sort && (desc ? ' ▾' : ' ▴')}
            </button>
          ))}
        </div>
        <div ref={box} hidden={!songs} className={cx('tbody', pane === 'list' && 'active')} role="grid" aria-rowcount={data.total} onScroll={(e) => setView({ top: e.currentTarget.scrollTop, h: e.currentTarget.clientHeight })}
          onKeyDown={(e) => {
            if (e.key === 'Delete' && selected.length) {
              if (crate && !crate.rules) void run({ op: 'crateRemove', id: crate.id, tracks: selected.map((t) => t.id) });
              else void removeTracks(selected.map((t) => t.id));
            }
          }} tabIndex={-1}
        >
          <div ref={list} className="tspace" style={{ height: Math.max(data.total * ROW, view.h - 2) }}>{rows}</div>
          {data.key !== '' && data.total === 0 && (
            <Empty title={q || active ? tr('Aucun morceau ne correspond', 'No matching track') : tr('Rien ici pour l’instant', 'Nothing here yet')}>
              {place.kind === 'all' && !q && !active ? (
                <>
                  <p>{tr('Ajoutez un dossier de musique : MP3, FLAC, WAV, AIFF, AAC, Ogg. Les fichiers restent où ils sont.', 'Add a music folder: MP3, FLAC, WAV, AIFF, AAC, Ogg. Files stay where they are.')}</p>
                  <div className="actions center">
                    <Btn className="primary" onClick={() => void importFiles(true)}>{tr('Ajouter un dossier', 'Add a folder')}</Btn>
                    <Btn onClick={() => void importFiles(false)}>{tr('Ajouter des fichiers', 'Add files')}</Btn>
                  </div>
                </>
              ) : (
                <p>{q || active ? tr('Élargissez la recherche ou effacez les filtres.', 'Broaden the search or clear the filters.') : tr('Glissez des morceaux sur la playlist pour la remplir.', 'Drag tracks onto the playlist to fill it.')}</p>
              )}
            </Empty>
          )}
        </div>
      </div>
      {pro && sideOpen && <SidePanel crates={crates} />}
      {prep && <aside className="inspector">{selected.length ? <TrackEditor key={selected.map((t) => t.id).join()} tracks={selected} inline /> : <Empty title={tr('Aucun morceau choisi', 'No track selected')}><p>{tr('Sélectionnez un morceau pour corriger ses informations.', 'Select a track to edit its details.')}</p></Empty>}</aside>}
    </section>
  );
}
