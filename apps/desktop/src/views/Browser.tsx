// Navigateur de l'écran Pro : icônes des sources, historique, et dossiers de l'ordinateur.
import { AudioLines, ChevronRight, CornerLeftUp, Disc3, Folder, FolderSearch, HardDrive, History, ListMusic, Plus, Radio, RefreshCw, Settings, ShoppingBag, Wand2, type LucideIcon } from 'lucide-react';
import { useState } from 'react';
import { openSettings } from '../lib/actions';
import { startDrag } from '../lib/drag';
import { dropFiles } from '../lib/files';
import { bytes, dateTime } from '../lib/format';
import { useAsync } from '../lib/hooks';
import { tr } from '../lib/i18n';
import { menuUnder, openMenu, openModal, type MenuItem } from '../lib/overlay';
import { rank } from '../lib/search';
import { setPrefs, usePrefs } from '../lib/prefs';
import { sourceName, SOURCES } from '../lib/sources';
import { freeDeck, run, useStore } from '../lib/store';
import { newCrate } from '../lib/trackMenu';
import { call } from '../lib/transport';
import type { FolderEntry, FolderView, SourceId, SourceInfo } from '../lib/types';
import { Btn, cx, Empty } from '../ui/controls';
import type { Place } from './Library';
import { OrganizeView, sessionName, type Session } from './LibraryTools';
import { SmartCrate } from './SmartCrate';
import { SOURCE_ICONS } from './Sources';

/** Initiales des services : leurs logos sont des marques, réservées à leurs partenaires. */
const MONOGRAM: Partial<Record<SourceId, string>> = { spotify: 'Sp', deezer: 'Dz', soundcloud: 'Sc' };

function RailBtn({ icon: Icon, mono, label, on, off, press, testid }: { icon: LucideIcon; mono?: string | undefined; label: string; on?: boolean; off?: boolean; press: (e: React.MouseEvent<HTMLButtonElement>) => void; testid?: string }) {
  return <button type="button" className={cx('icon', on && 'on', off && 'off')} aria-label={label} title={label} aria-pressed={on} data-testid={testid} onClick={press}>{mono ? <b>{mono}</b> : <Icon size={17} strokeWidth={1.8} />}</button>;
}

/** Colonne d'icônes : tout ce qui peut remplir la liste est à un clic. */
export function Rail({ place, go, sources }: { place: Place; go: (p: Place) => void; sources: SourceInfo[] }) {
  const open = usePrefs((s) => s.treeOpen);
  const tab = usePrefs((s) => s.treeTab);
  const column = (t: 'lists' | 'history') => () => setPrefs(open && tab === t ? { treeOpen: false } : { treeOpen: true, treeTab: t });
  const create = (): MenuItem[] => [
    { label: tr('Nouvelle playlist…', 'New playlist…'), run: () => void newCrate(null) },
    { label: tr('Nouvelle playlist intelligente…', 'New smart playlist…'), hint: tr('se remplit toute seule', 'fills itself'), run: () => openModal('smart', <SmartCrate crate={null} parent={null} />) },
  ];
  const at = (k: Place['kind']) => place.kind === k;
  return (
    <nav className="rail" aria-label={tr('Sources de musique', 'Music sources')}>
      <RailBtn icon={AudioLines} label={tr('Toute la musique', 'All music')} on={at('all')} press={() => go({ kind: 'all' })} />
      <RailBtn icon={Disc3} label="Albums" on={at('albums') || at('album')} press={() => go({ kind: 'albums' })} />
      <RailBtn icon={ListMusic} label={tr('Playlists', 'Playlists')} on={open && tab === 'lists'} press={column('lists')} />
      <RailBtn icon={History} label={tr('Historique', 'History')} on={open && tab === 'history'} press={column('history')} testid="rail-history" />
      <RailBtn icon={Plus} label={tr('Nouvelle playlist', 'New playlist')} press={(e) => menuUnder(e.currentTarget, create())} />
      <hr />
      <RailBtn icon={FolderSearch} label={tr('Dossiers de l’ordinateur', 'Computer folders')} on={at('folder')} press={() => go({ kind: 'folder', path: null })} testid="rail-folders" />
      <RailBtn icon={Radio} label={tr('Musique en ligne', 'Online music')} on={at('sources')} press={() => go({ kind: 'sources' })} />
      {SOURCES.map((id) => {
        const ready = sources.some((s) => s.id === id && s.ready);
        const label = ready ? sourceName(id) : tr(`${sourceName(id)} : à connecter`, `${sourceName(id)}: not connected`);
        return <RailBtn key={id} icon={SOURCE_ICONS[id]} mono={MONOGRAM[id]} label={label} off={!ready} on={place.kind === 'source' && place.id === id} press={() => go(ready ? { kind: 'source', id } : { kind: 'sources' })} />;
      })}
      <RailBtn icon={ShoppingBag} label={tr('Liste d’achats', 'Wanted list')} on={at('wanted')} press={() => go({ kind: 'wanted' })} />
      <span className="grow" />
      <RailBtn icon={Settings} label={tr('Réglages', 'Settings')} press={() => openSettings('library')} />
    </nav>
  );
}

/** Haut de la colonne : listes ou historique, et relecture des dossiers. */
export function TreeTabs() {
  const tab = usePrefs((s) => s.treeTab);
  return (
    <header className="tree-tabs">
      <div role="tablist" aria-label={tr('Listes et historique', 'Lists and history')}>
        <button type="button" role="tab" aria-selected={tab === 'lists'} className={cx(tab === 'lists' && 'on')} onClick={() => setPrefs({ treeTab: 'lists' })}>{tr('Listes', 'Lists')}</button>
        <button type="button" role="tab" aria-selected={tab === 'history'} className={cx(tab === 'history' && 'on')} onClick={() => setPrefs({ treeTab: 'history' })}>{tr('Historique', 'History')}</button>
      </div>
      <button type="button" className="icon" aria-label={tr('Ranger les fichiers', 'Organize files')} title={tr('Ranger les fichiers dans des dossiers, avec retour en arrière', 'Sort files into folders, with undo')} onClick={() => openModal('organize', <OrganizeView ids={useStore.getState().selected.map((t) => t.id)} />)}><Wand2 size={14} /></button>
      <button type="button" className="icon" aria-label={tr('Actualiser', 'Refresh')} title={tr('Relire les dossiers surveillés', 'Rescan watched folders')} onClick={() => void run({ op: 'refresh' })}><RefreshCw size={14} /></button>
    </header>
  );
}

export function SessionList({ sessions, place, go }: { sessions: Session[]; place: Place; go: (p: Place) => void }) {
  if (!sessions.length) return <p className="hint">{tr('Vos soirées apparaîtront ici, avec chaque morceau joué.', 'Your sets will show up here, with every track played.')}</p>;
  return <>{sessions.map((s) => {
    const on = place.kind === 'session' && place.id === s.id;
    return <div key={s.id} className={cx('crate', on && 'on')} role="treeitem" aria-selected={on} onClick={() => go({ kind: 'session', id: s.id })}><span className="grow">{sessionName(s)}{s.name && <small>{dateTime(s.startedAt)}</small>}</span><small>{s.plays}</small></div>;
  })}</>;
}

/** Comptes en ligne connectés, au pied de la colonne. */
export function Accounts({ sources, go }: { sources: SourceInfo[]; go: (id: SourceId) => void }) {
  const on = sources.filter((s) => s.ready && s.account);
  return <>{on.map((s) => {
    const Icon = SOURCE_ICONS[s.id];
    return <button type="button" key={s.id} className="account" title={sourceName(s.id)} onClick={() => go(s.id)}><Icon size={14} /><span className="grow">{s.account}</span><i className="state-dot ok" /></button>;
  })}</>;
}

const ROWS = 400;
/** Dossiers et morceaux du disque : charger un titre l'ajoute à la bibliothèque, rien d'autre ne bouge. */
export function Explorer({ path, text, go }: { path: string | null; text: string; go: (path: string | null) => void }) {
  const version = useStore((s) => s.library);
  const [v, reload] = useAsync(() => call<FolderView>({ op: 'browse', path }), [path, version]);
  const [pick, setPick] = useState<Set<string>>(new Set());
  // Un dossier de milliers de fichiers s'affiche par tranches.
  const [shown, setShown] = useState(ROWS);
  const q = text.trim();
  const keep = (e: FolderEntry) => !q || rank(e.name, q) > 0;
  const stale = v?.path !== path && !(v?.path === null && path === null);
  if (!v) return <div className="explorer" />;
  const [dirs, files] = [v.dirs.filter(keep), v.files.filter(keep)];
  const open = (p: string | null) => {
    setPick(new Set());
    setShown(ROWS);
    go(p);
  };
  const chosen = files.filter((f) => pick.has(f.path)).map((f) => f.path);
  const add = (paths: string[]) => void dropFiles(paths, 'library');
  const onto = (f: FolderEntry, d: number) => void (f.track === null ? dropFiles([f.path], `deck:${d}`) : run({ op: 'load', deck: d, id: f.track, play: false }));
  const menu = (f: FolderEntry): MenuItem[] => [
    ...[0, 1].map((d) => ({ label: tr(`Charger sur le deck ${d + 1}`, `Load to deck ${d + 1}`), run: () => onto(f, d) })),
    { label: tr('Ajouter à la bibliothèque', 'Add to library'), disabled: f.track !== null, run: () => add(chosen.includes(f.path) ? chosen : [f.path]) },
  ];
  return (
    <div className="explorer" aria-busy={stale} onScroll={(e) => {
      const el = e.currentTarget;
      if (shown < files.length && el.scrollTop + el.clientHeight > el.scrollHeight - 400) setShown(shown + ROWS);
    }}>
      <header>
        <button type="button" className="icon" disabled={path === null} aria-label={tr('Dossier parent', 'Parent folder')} title={tr('Dossier parent', 'Parent folder')} onClick={() => open(v.parent)}><CornerLeftUp size={15} /></button>
        <b className="grow" title={v.path ?? undefined}>{v.path ?? tr('Cet ordinateur', 'This computer')}</b>
        {chosen.length > 0 && <Btn small className="primary" onClick={() => add(chosen)}>{tr(`Ajouter ${chosen.length} titres`, `Add ${chosen.length} tracks`)}</Btn>}
        {v.path !== null && !chosen.length && <Btn small onClick={() => add([v.path ?? ''])} title={tr('Ajoute ce dossier et ses sous-dossiers à la bibliothèque', 'Adds this folder and its subfolders to the library')}>{tr('Ajouter ce dossier', 'Add this folder')}</Btn>}
        <button type="button" className="icon" aria-label={tr('Relire le dossier', 'Reload folder')} onClick={reload}><RefreshCw size={14} /></button>
      </header>
      {dirs.map((d) => {
        const Icon = v.path === null && /^([A-Z]:|\/)/.test(d.name) ? HardDrive : Folder;
        return <button type="button" key={d.path} className="folder-row" title={d.path} onClick={() => open(d.path)}><Icon size={15} /><span className="grow">{d.name}</span><ChevronRight size={13} /></button>;
      })}
      {files.slice(0, shown).map((f) => (
        <div
          key={f.path} className={cx('folder-row', pick.has(f.path) && 'on')} data-testid="folder-file" onDoubleClick={() => onto(f, freeDeck())} onContextMenu={(e) => openMenu(e, menu(f))}
          onPointerDown={(e) => {
            const id = f.track;
            if (id !== null) startDrag(e, () => ({ kind: 'tracks', ids: [id], from: null }), () => f.name);
          }}
          onClick={() => setPick((s) => {
            const n = new Set(s);
            if (!n.delete(f.path)) n.add(f.path);
            return n;
          })}
        >
          <i className={cx('state-dot', f.track !== null && 'ok')} title={f.track !== null ? tr('Dans la bibliothèque', 'In library') : tr('Pas encore dans la bibliothèque', 'Not in library yet')} />
          <span className="grow">{f.name}</span><small>{bytes(f.size)}</small>
          {[0, 1].map((d) => <Btn small key={d} title={tr(`Charger sur le deck ${d + 1}`, `Load to deck ${d + 1}`)} onClick={(e) => {
            e.stopPropagation();
            onto(f, d);
          }}>{d + 1}</Btn>)}
        </div>
      ))}
      {v.cut && <p className="hint">{tr('Ce dossier est très grand : seule une partie est montrée. Ajoutez-le à la bibliothèque pour tout parcourir.', 'This folder is very large: only part of it is shown. Add it to the library to browse everything.')}</p>}
      {!dirs.length && !files.length && <Empty title={q ? tr('Aucun nom ne correspond', 'No matching name') : tr('Pas de musique ici', 'No music here')} />}
    </div>
  );
}
