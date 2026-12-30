// Sources musicales : hub, contenu d'une source, liste d'achats. Les mêmes gestes pour toutes.
import { AppWindow, ArrowLeft, Check, Cloud, Copy, Disc3, Download, ExternalLink, FileText, Folder, Headphones, Heart, HardDrive, ListMusic, ListPlus, Music, Play, Plus, Server, Settings2, ShoppingBag, Smartphone, Square, Trash2, type LucideIcon } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { openSettings } from '../lib/actions';
import { useRemoteCard, useRemoteThumb } from '../lib/cover';
import { startDrag } from '../lib/drag';
import { clamp, time } from '../lib/format';
import { useAsync } from '../lib/hooks';
import { num, tr } from '../lib/i18n';
import { confirm, fail, openMenu, openModal, pick, pickSave, toast, type MenuItem } from '../lib/overlay';
import { prefs } from '../lib/prefs';
import { rank } from '../lib/search';
import { canLoad, capability, listTitle, loadRemote, openLink, shops, sourceName, useSources, wanted } from '../lib/sources';
import { freeDeck, job, onEvent, preview, run, useApp, useStore } from '../lib/store';
import { call } from '../lib/transport';
import type { Crate, Listing, RemoteList, RemoteTrack, SourceId, SourceInfo, Wish } from '../lib/types';
import { Btn, cx, Empty } from '../ui/controls';
import { ImportCollection } from './LibraryTools';
import { Connect } from './SourceConnect';

export const SOURCE_ICONS: Record<SourceId, LucideIcon> = { server: Server, webdav: Cloud, spotify: ListMusic, deezer: Music, soundcloud: Cloud };
const configure = (id: SourceId) => openModal('source', <Connect id={id} />);
const message = (e: unknown) => (e instanceof Error ? e.message : String(e));

interface Synced {
  crate: number;
  total: number;
  matched: number;
  missing: number;
}
const told = (r: { total: number; matched: number; missing: number }, full: boolean) =>
  toast('success', full
    ? tr(`${num(r.total)} morceaux prêts à jouer dans la playlist`, `${num(r.total)} tracks ready to play in the playlist`)
    : tr(`${num(r.matched)} morceaux trouvés chez vous sur ${num(r.total)}. ${num(r.missing)} à acheter.`, `${num(r.matched)} of ${num(r.total)} tracks found on your computer. ${num(r.missing)} to buy.`));

async function importList(): Promise<void> {
  const [path] = await pick({ title: tr('Liste de titres', 'Track list'), exts: ['csv', 'tsv', 'json', 'txt', 'm3u', 'm3u8'] });
  if (!path) return;
  await job<{ total: number; matched: number; missing: number }>({ op: 'listImport', path }).then((r) => told(r, false), fail);
}

// --- Hub ---------------------------------------------------------------------------------------------------

function Card({ icon: Icon, title, badge, text, state, children }: { icon: LucideIcon; title: string; badge?: { label: string; text: string; tone?: string }; text: string; state?: React.ReactNode; children: React.ReactNode }) {
  return (
    <article className="source-card">
      <header><Icon size={18} /><h3>{title}</h3>{badge && <span className={cx('chip', badge.tone)} title={badge.text}>{badge.label}</span>}</header>
      <p>{text}</p>
      <footer><span className="grow">{state}</span>{children}</footer>
    </article>
  );
}

const ABOUT: Record<SourceId, () => string> = {
  server: () => tr('Navidrome, Jellyfin ou tout serveur Subsonic. Les morceaux jouent pendant qu’ils arrivent.', 'Navidrome, Jellyfin or any Subsonic server. Tracks play while they arrive.'),
  webdav: () => tr('La musique de votre Nextcloud ou de votre NAS, par WebDAV.', 'Music on your Nextcloud or NAS, over WebDAV.'),
  spotify: () => tr('Titres likés et playlists, reliés aux fichiers que vous avez déjà.', 'Liked songs and playlists, linked to files you already own.'),
  deezer: () => tr('Playlists publiques et recherche, sans compte.', 'Public playlists and search, no account needed.'),
  soundcloud: () => tr('Titres likés et playlists, reliés aux fichiers que vous avez déjà.', 'Likes and playlists, linked to files you already own.'),
};
const TITLES: Record<SourceId, () => string> = {
  server: () => 'Navidrome, Jellyfin, Subsonic', webdav: () => 'Nextcloud, NAS (WebDAV)', spotify: () => 'Spotify', deezer: () => 'Deezer', soundcloud: () => 'SoundCloud',
};

export function SourcesHub({ onOpen }: { onOpen: (id: SourceId | 'wanted') => void }) {
  const all = useSources();
  const local = capability('local');
  return (
    <div className="sources" data-testid="sources-hub">
      <h2>{tr('Vos services et serveurs', 'Your services and servers')}</h2>
      <div className="source-cards">
        {all.map((s) => (
          <Card key={s.id} icon={SOURCE_ICONS[s.id]} title={TITLES[s.id]()} badge={{ ...capability(s.capability), tone: s.capability === 'full' ? 'good' : undefined }} text={ABOUT[s.id]()}
            state={s.ready && <span className="linked"><Check size={13} /> {s.account ? tr(`Connecté en tant que ${s.account}`, `Connected as ${s.account}`) : tr('Prêt', 'Ready')}</span>}>
            {s.ready ? <><Btn small aria-label={tr(`Régler ${TITLES[s.id]()}`, `Set up ${TITLES[s.id]()}`)} onClick={() => configure(s.id)}><Settings2 size={13} /></Btn><Btn small className="primary" onClick={() => onOpen(s.id)}>{tr('Ouvrir', 'Open')}</Btn></>
              : <Btn small data-testid={`connect-${s.id}`} onClick={() => configure(s.id)}>{tr('Relier', 'Connect')}</Btn>}
          </Card>
        ))}
      </div>
      <h2>{tr('Vos fichiers', 'Your files')}</h2>
      <div className="source-cards">
        <Card icon={Smartphone} title={tr('Téléphone, en Wi-Fi', 'Phone, over Wi-Fi')} badge={{ ...local, tone: 'good' }} text={tr('Un code à photographier, et les morceaux du téléphone arrivent dans la bibliothèque.', 'Scan a code and tracks on the phone land in your library.')}>
          <Btn small onClick={() => openSettings('phone')}>{tr('Ouvrir', 'Open')}</Btn>
        </Card>
        <Card icon={AppWindow} title={tr('Un autre logiciel DJ', 'Another DJ app')} badge={{ ...local, tone: 'good' }} text={tr('rekordbox, Serato, Traktor, VirtualDJ, Mixxx, Engine DJ, M3U et CUE, avec repères et grilles.', 'rekordbox, Serato, Traktor, VirtualDJ, Mixxx, Engine DJ, M3U and CUE, with cues and grids.')}>
          <Btn small onClick={() => openModal('import', <ImportCollection />)}>{tr('Importer', 'Import')}</Btn>
        </Card>
        <Card icon={FileText} title={tr('Une liste de titres', 'A track list')} badge={capability('lists')} text={tr('Un fichier CSV, JSON, M3U8 ou texte de n’importe quel service : vos fichiers sont retrouvés, le reste va dans la liste d’achats.', 'A CSV, JSON, M3U8 or text file from any service: your files are found, the rest goes to the wanted list.')}>
          <Btn small onClick={() => void importList()}>{tr('Choisir le fichier', 'Choose file')}</Btn>
        </Card>
        <Card icon={ShoppingBag} title={tr('Liste d’achats', 'Wanted list')} text={tr('Les titres qui vous manquent, avec un lien vers Bandcamp, Beatport et Qobuz.', 'The tracks you are missing, with links to Bandcamp, Beatport and Qobuz.')}>
          <Btn small onClick={() => onOpen('wanted')}>{tr('Ouvrir', 'Open')}</Btn>
        </Card>
      </div>
    </div>
  );
}

// --- Contenu d'une source ------------------------------------------------------------------------------------

interface Shown extends Listing {
  key: string;
  busy: boolean;
  error: string;
}
const NOTHING: Shown = { key: '', lists: [], tracks: [], next: null, busy: true, error: '' };

/** Pages successives d'une liste ou d'une recherche ; les réponses périmées sont ignorées. */
function useListing(source: SourceId, list: string | null, text: string, on: boolean) {
  const key = JSON.stringify([source, list, list === null ? text : '']);
  const [v, setV] = useState<Shown>(NOTHING);
  const asked = useRef('');
  const ask = useCallback((cursor: string | null) => {
    const id = `${key}${cursor ?? ''}`;
    if (asked.current === id) return;
    asked.current = id;
    setV((o) => (o.key === key ? { ...o, busy: true, error: '' } : { ...NOTHING, key }));
    const [, l, t] = JSON.parse(key) as [SourceId, string | null, string];
    call<Listing>({ op: 'sourceBrowse', source, list: l, text: t, cursor }).then((r) => {
      if (asked.current !== id) return;
      // Un service peut renvoyer deux fois le même élément d'une page à l'autre.
      const add = <T extends { id: string }>(a: T[], b: T[]) => [...a, ...b.filter((x) => !a.some((y) => y.id === x.id))];
      setV((o) => ({ key, busy: false, error: '', next: r.next, lists: cursor ? add(o.lists, r.lists) : r.lists, tracks: cursor ? add(o.tracks, r.tracks) : r.tracks }));
    }, (e: unknown) => {
      if (asked.current !== id) return;
      asked.current = '';
      setV((o) => ({ ...(cursor ? o : NOTHING), key, busy: false, error: message(e) }));
    });
  }, [key, source]);
  useEffect(() => {
    if (on) ask(null);
  }, [ask, on]);
  const again = useCallback(() => {
    asked.current = '';
    ask(null);
  }, [ask]);

  // Un import, un achat ou une copie : les morceaux affichés retrouvent leur fichier sans rien redemander au service.
  const library = useStore((s) => s.library);
  const seen = useRef(library);
  const tracks = useRef(v.tracks);
  useEffect(() => {
    tracks.current = v.tracks;
  });
  useEffect(() => {
    if (seen.current === library || !tracks.current.length) return;
    const t = setTimeout(() => {
      seen.current = library;
      const ask = tracks.current;
      call<(number | null)[]>({ op: 'sourceMatch', source, tracks: ask.map(wanted) }).then((ids) => {
        const found = new Map(ask.map((x, i) => [x.id, ids[i] ?? null]));
        setV((o) => ({ ...o, tracks: o.tracks.map((x) => (found.has(x.id) ? { ...x, local: found.get(x.id) ?? null } : x)) }));
      }, () => undefined);
    }, 400);
    return () => clearTimeout(t);
  }, [library, source]);
  return { v: v.key === key ? v : { ...NOTHING, key }, ask, again };
}

const KINDS: Record<RemoteList['kind'], LucideIcon> = { playlist: ListMusic, album: Disc3, folder: Folder, likes: Heart };

function ListCard({ source, l, onOpen }: { source: SourceId; l: RemoteList; onOpen: () => void }) {
  const url = useRemoteCard(source, l.cover);
  const Icon = KINDS[l.kind];
  const count = l.tracks === null ? '' : tr(`${num(l.tracks)} morceaux`, `${num(l.tracks)} tracks`);
  return (
    <button type="button" className="album" onClick={onOpen} title={listTitle(l)}>
      <span className="album-art whole" style={url ? { backgroundImage: `url(${url})` } : undefined}>{!url && <Icon size={30} strokeWidth={1.2} />}{l.synced !== null && <i className="synced" title={tr('Suivie dans vos playlists', 'Followed in your playlists')}><Check size={12} /></i>}</span>
      <b>{listTitle(l)}</b>
      <small>{[l.kind === 'album' ? l.artist : '', l.year ? String(l.year) : '', count].filter(Boolean).join(', ')}</small>
    </button>
  );
}

function Art({ source, t }: { source: SourceId; t: RemoteTrack }) {
  const url = useRemoteThumb(source, t.cover);
  return <span className="thumb-art whole" style={url ? { backgroundImage: `url(${url})` } : undefined}>{!url && <Disc3 size={13} />}</span>;
}

function useCratesOnce(): Crate[] {
  const n = useStore((s) => s.library);
  const [v] = useAsync(() => call<Crate[]>({ op: 'crates' }), [n]);
  return useMemo(() => (v ?? []).filter((c) => !c.rules), [v]);
}

/** `active` : la molette et les boutons du contrôleur parcourent cette liste. */
export function SourceView({ id, text, active, onHub }: { id: SourceId; text: string; active: boolean; onHub: () => void }) {
  const all = useSources();
  const info = all.find((s) => s.id === id);
  if (!info) return <Empty title={tr('Chargement…', 'Loading…')} />;
  if (!info.ready) {
    return (
      <Empty title={tr(`${TITLES[id]()} n’est pas relié`, `${TITLES[id]()} is not connected`)}>
        <p>{ABOUT[id]()}</p>
        <div className="actions center"><Btn onClick={onHub}>{tr('Toutes les sources', 'All sources')}</Btn><Btn className="primary" onClick={() => configure(id)}>{tr('Relier', 'Connect')}</Btn></div>
      </Empty>
    );
  }
  return <Content info={info} text={text} active={active} />;
}

function Content({ info, text, active }: { info: SourceInfo; text: string; active: boolean }) {
  const { id, capability: cap } = info;
  const full = cap === 'full';
  const [path, setPath] = useState<RemoteList[]>([]);
  const at = path[path.length - 1] ?? null;
  const { v, ask, again } = useListing(id, at?.id ?? null, text, true);
  const [cursor, setCursor] = useState(0);
  const [busy, setBusy] = useState<Record<string, 'busy' | 'done'>>({});
  const crates = useCratesOnce();
  const pre = useApp((a) => a.timeline.track);
  const box = useRef<HTMLDivElement>(null);
  // Une nouvelle recherche repart de l'accueil de la source.
  const [asked, setAsked] = useState(text);
  if (asked !== text) {
    setAsked(text);
    setPath([]);
    setCursor(0);
  }
  const { tracks } = v;
  const missing = tracks.filter((t) => t.local === null);

  const go = (p: RemoteList[]) => {
    setPath(p);
    setCursor(0);
    if (box.current) box.current.scrollTop = 0;
  };
  const mark = (list: RemoteTrack[], s: 'busy' | 'done' | null) => setBusy((b) => {
    const n = { ...b };
    for (const t of list) {
      if (s) n[t.id] = s;
      else delete n[t.id];
    }
    return n;
  });
  const wish = (list: RemoteTrack[]) => call<number>({ op: 'wantedAdd', source: id, tracks: list.map(wanted) }).then((n) => {
    mark(list, 'done');
    toast('success', n ? tr(`${num(n)} titres ajoutés à la liste d’achats`, `${num(n)} tracks added to the wanted list`) : tr('Déjà dans la liste d’achats', 'Already in the wanted list'));
  }, fail);
  const copy = async (list: RemoteTrack[]) => {
    mark(list, 'busy');
    try {
      const r = await job<{ received: number; failed: string[] }>({ op: 'sourceFetch', source: id, tracks: list.map(wanted) });
      mark(list, null);
      if (r.failed.length) toast('warning', tr(`${r.failed.length} non reçus : ${r.failed[0] ?? ''}`, `${r.failed.length} not received: ${r.failed[0] ?? ''}`));
      else toast('success', tr(`${num(r.received)} morceaux copiés sur cet ordinateur`, `${num(r.received)} tracks copied to this computer`));
    } catch (e) {
      mark(list, null);
      fail(e);
    }
  };
  const sync = async (l: RemoteList) => {
    mark([], null);
    setBusy((b) => ({ ...b, [l.id]: 'busy' }));
    try {
      told(await job<Synced>({ op: 'sourceSync', source: id, list: l.id, name: listTitle(l) }), full);
      setPath((p) => p.map((x) => (x.id === l.id ? { ...x, synced: Date.now() / 1000 } : x)));
    } catch (e) {
      fail(e);
    }
    setBusy(({ [l.id]: _, ...b }) => b);
  };
  const listen = (t: RemoteTrack) => {
    if (pre === `${id}:${t.id}`) return void run({ op: 'previewStop' });
    if (t.local !== null) return void preview(t.local, t.duration * 0.3);
    if (t.clip) void run({ op: 'sourceClip', source: id, id: t.id });
  };
  const toCrate = (t: RemoteTrack, c: number) => void (t.local !== null ? run({ op: 'crateAdd', id: c, tracks: [t.local] }) : run({ op: 'sourceAdd', source: id, tracks: [wanted(t)], crateId: c }));
  const menu = (t: RemoteTrack): MenuItem[] => [
    ...(canLoad(t, cap) ? [
      ...(prefs().layout === 'four' ? [0, 1, 2, 3] : [0, 1]).map((d): MenuItem => ({ label: tr(`Charger sur le deck ${d + 1}`, `Load to deck ${d + 1}`), run: () => void loadRemote(id, t, d) })),
      { label: tr('Ajouter à une playlist', 'Add to playlist'), disabled: !crates.length, items: crates.map((c) => ({ label: c.name, run: () => toCrate(t, c.id) })) },
    ] : []),
    ...(full ? [{ label: tr('Copier sur cet ordinateur', 'Copy to this computer'), run: () => void copy([t]) }] : []),
    ...(!full && t.local === null ? [{ label: tr('Ajouter à la liste d’achats', 'Add to wanted list'), run: () => void wish([t]) }, { label: tr('Acheter', 'Buy'), items: shops(t).map((s) => ({ label: s.name, run: () => void openLink(s.url) })) }] : []),
    ...(t.link ? [{ sep: true, label: '' }, { label: tr(`Ouvrir dans ${sourceName(id)}`, `Open in ${sourceName(id)}`), run: () => void openLink(t.link) }] : []),
  ];

  // Molette et boutons du contrôleur, flèches du clavier : comme dans la bibliothèque.
  const step = useRef<(n: number) => void>(() => undefined);
  const enter = useRef<(deck: number) => void>(() => undefined);
  useEffect(() => {
    step.current = (n) => {
      const i = clamp(cursor + n, 0, Math.max(0, tracks.length - 1));
      setCursor(i);
      box.current?.querySelector(`[data-row="${i}"]`)?.scrollIntoView({ block: 'nearest' });
    };
    enter.current = (deck) => {
      const t = tracks[cursor];
      if (t && canLoad(t, cap)) void loadRemote(id, t, deck);
    };
  });
  useEffect(() => {
    if (!active) return;
    const key = (e: Event) => step.current((e as CustomEvent<number>).detail);
    window.addEventListener('od-browse', key);
    const off = onEvent('ui', (e) => {
      if (e.action === 'browse') step.current(Math.sign(e.value) * Math.max(1, Math.round(Math.abs(e.value))));
      if (e.action === 'load' && e.deck !== null) enter.current(e.deck);
    });
    return () => {
      window.removeEventListener('od-browse', key);
      off();
    };
  }, [active]);

  const folders = v.lists.filter((l) => l.kind === 'folder');
  const cards = v.lists.filter((l) => l.kind !== 'folder');
  const syncing = !!at && busy[at.id] === 'busy';
  return (
    <div ref={box} className="source" data-testid="source" onScroll={(e) => {
      const el = e.currentTarget;
      if (v.next && !v.busy && el.scrollTop + el.clientHeight > el.scrollHeight - 500) ask(v.next);
    }}>
      {at && (
        <div className="source-head">
          <Btn small onClick={() => go(path.slice(0, -1))}><ArrowLeft size={13} /> {tr('Retour', 'Back')}</Btn>
          <span className="grow"><b>{listTitle(at)}</b><small>{path.length > 1 ? path.slice(0, -1).map(listTitle).join(' / ') : at.artist}</small></span>
          {!!tracks.length && <span className="hint">{tr(`${num(tracks.length - missing.length)} sur ${num(tracks.length)}${v.next ? '+' : ''} dans votre bibliothèque`, `${num(tracks.length - missing.length)} of ${num(tracks.length)}${v.next ? '+' : ''} in your library`)}</span>}
          {!full && missing.length > 0 && <Btn small onClick={() => void wish(missing)}><ShoppingBag size={13} /> {tr('Acheter les manquants', 'Want the missing ones')}</Btn>}
          {full && tracks.length > 0 && <Btn small onClick={() => void copy(tracks)}><Download size={13} /> {tr('Tout copier', 'Copy all')}</Btn>}
          {tracks.length > 0 && <Btn small className="primary" disabled={syncing} title={full ? tr('Une playlist dont les morceaux jouent depuis le serveur', 'A playlist whose tracks play from the server') : tr('Une playlist avec vos fichiers ; les manquants vont dans la liste d’achats', 'A playlist with your files; missing ones go to the wanted list')} onClick={() => void sync(at)}>{syncing ? <i className="spin" /> : <ListPlus size={13} />} {at.synced !== null ? tr('Mettre à jour ma playlist', 'Update my playlist') : tr('En faire ma playlist', 'Make it my playlist')}</Btn>}
          {at.link && <button type="button" className="icon" aria-label={tr(`Ouvrir dans ${sourceName(id)}`, `Open in ${sourceName(id)}`)} title={tr(`Ouvrir dans ${sourceName(id)}`, `Open in ${sourceName(id)}`)} onClick={() => void openLink(at.link)}><ExternalLink size={14} /></button>}
        </div>
      )}
      {folders.map((l) => <button type="button" key={l.id} className="server-row" onClick={() => go([...path, l])}><Folder size={16} /><span className="grow">{l.title}</span></button>)}
      {cards.length > 0 && <div className="albums inline">{cards.map((l) => <ListCard key={l.id} source={id} l={l} onOpen={() => go([...path, l])} />)}</div>}
      {tracks.map((t, i) => {
        const now = pre === `${id}:${t.id}` || (t.local !== null && pre === t.local);
        const state = busy[t.id];
        return (
          <div
            key={t.id} data-row={i} className={cx('source-row', active && i === cursor && 'sel')} onContextMenu={(e) => openMenu(e, menu(t))}
            onDoubleClick={() => canLoad(t, cap) && void loadRemote(id, t, freeDeck())}
            onPointerDown={(e) => {
              setCursor(i);
              startDrag(e, () => (t.local === null ? null : { kind: 'tracks', ids: [t.local], from: null }), () => t.title);
            }}
          >
            <span className="thumb">
              <Art source={id} t={t} />
              {(t.local !== null || t.clip) && <button type="button" className={cx('play', now && 'now')} aria-label={tr('Écouter au casque', 'Listen in headphones')} title={t.local === null ? tr('Extrait de 30 secondes au casque', '30-second clip in headphones') : tr('Pré-écouter au casque', 'Preview in headphones')} onPointerDown={(e) => e.stopPropagation()} onClick={() => listen(t)}>{now ? <Square size={11} fill="currentColor" strokeWidth={0} /> : <Headphones size={12} />}</button>}
            </span>
            <span className="name"><b>{t.title}</b><small>{t.artist}</small></span>
            <span className="from">{t.album}</span>
            <time>{t.duration ? time(t.duration) : ''}</time>
            {t.local !== null ? <span className="chip good" title={tr('Votre fichier est reconnu : il se charge tout de suite.', 'Your file is recognised: it loads instantly.')}>Local OK</span>
              : full ? <span className="chip" title={tr('Joue depuis le serveur, sans copie à faire.', 'Plays from the server, no copy needed.')}>{t.format.toUpperCase()}</span>
                : <span className="chip off" title={tr('Pas encore dans votre bibliothèque.', 'Not in your library yet.')}>{tr('Manquant', 'Missing')}</span>}
            <span className="does">
              {canLoad(t, cap) && <button type="button" className="icon" aria-label={tr('Charger', 'Load')} title={tr('Charger sur un deck libre', 'Load to a free deck')} onClick={() => void loadRemote(id, t, freeDeck())}><Play size={14} /></button>}
              {full && <button type="button" className="icon" disabled={state === 'busy'} aria-label={tr('Copier sur cet ordinateur', 'Copy to this computer')} title={tr('Copier sur cet ordinateur', 'Copy to this computer')} onClick={() => void copy([t])}>{state === 'busy' ? <i className="spin" /> : <Download size={14} />}</button>}
              {!full && t.local === null && <button type="button" className="icon" disabled={state === 'done'} aria-label={tr('Ajouter à la liste d’achats', 'Add to wanted list')} title={tr('Ajouter à la liste d’achats', 'Add to wanted list')} onClick={() => void wish([t])}>{state === 'done' ? <Check size={14} /> : <Plus size={14} />}</button>}
              {t.link && <button type="button" className="icon" aria-label={tr(`Ouvrir dans ${sourceName(id)}`, `Open in ${sourceName(id)}`)} title={tr(`Ouvrir dans ${sourceName(id)}`, `Open in ${sourceName(id)}`)} onClick={() => void openLink(t.link)}><ExternalLink size={13} /></button>}
            </span>
          </div>
        );
      })}
      {v.busy && <div className="source-wait"><i className="spin" /> {tr('Lecture…', 'Reading…')}</div>}
      {v.error && <Empty title={tr(`${sourceName(id)} n’a pas répondu`, `${sourceName(id)} did not answer`)}><p>{v.error}</p><div className="actions center"><Btn onClick={() => configure(id)}>{tr('Vérifier les réglages', 'Check settings')}</Btn><Btn className="primary" onClick={again}>{tr('Réessayer', 'Try again')}</Btn></div></Empty>}
      {!v.busy && !v.error && !v.lists.length && !tracks.length && (
        <Empty title={text ? tr('Aucun résultat', 'No results') : tr('Rien ici', 'Nothing here')}>
          {id === 'deezer' && !text && !at && <><p>{tr('Collez l’adresse d’une playlist Deezer dans la recherche, ou indiquez votre profil public pour voir toutes vos playlists.', 'Paste the address of a Deezer playlist in the search box, or enter your public profile to see all your playlists.')}</p><div className="actions center"><Btn className="primary" onClick={() => configure(id)}>{tr('Indiquer mon profil', 'Enter my profile')}</Btn></div></>}
        </Empty>
      )}
      {!full && (tracks.length > 0 || cards.length > 0) && <p className="hint">{tr(`Titres, images et liens fournis par ${sourceName(id)}.`, `Titles, images and links provided by ${sourceName(id)}.`)}</p>}
    </div>
  );
}

// --- Liste d'achats --------------------------------------------------------------------------------------------

export function WantedView({ text }: { text: string }) {
  const n = useStore((s) => s.library);
  const [all] = useAsync(() => call<Wish[]>({ op: 'wanted' }), [n]);
  const list = (all ?? []).filter((w) => !text || rank(`${w.title} ${w.artist} ${w.album}`, text) > 0);
  const save = async (ext: 'csv' | 'm3u8') => {
    const path = await pickSave(tr('Exporter la liste d’achats', 'Export wanted list'), `${tr('Liste d’achats', 'Wanted list')}.${ext}`, ext);
    if (path) await call<{ tracks: number }>({ op: 'wantedExport', path }).then((r) => toast('success', tr(`${num(r.tracks)} titres écrits`, `${num(r.tracks)} tracks written`)), fail);
  };
  const clear = async () => {
    if (await confirm(tr('Vider la liste d’achats ?', 'Clear the wanted list?'), tr('Vos playlists et vos fichiers ne changent pas.', 'Your playlists and files do not change.'), tr('Vider', 'Clear'))) await run({ op: 'wantedRemove', ids: (all ?? []).map((w) => w.id) });
  };
  if (!all) return <div className="source" />;
  return (
    <div className="source" data-testid="wanted">
      <div className="source-head">
        <span className="grow"><b>{tr('Liste d’achats', 'Wanted list')}</b><small>{tr('Un titre acheté rejoint tout seul ses playlists, puis quitte cette liste.', 'Once bought, a track joins its playlists by itself and leaves this list.')}</small></span>
        <Btn small onClick={() => void importList()}><FileText size={13} /> {tr('Importer une liste', 'Import a list')}</Btn>
        <Btn small disabled={!all.length} onClick={() => void save('csv')}><Copy size={13} /> CSV</Btn>
        <Btn small disabled={!all.length} onClick={() => void save('m3u8')}><HardDrive size={13} /> M3U8</Btn>
        <Btn small disabled={!all.length} onClick={() => void clear()}><Trash2 size={13} /> {tr('Vider', 'Clear')}</Btn>
      </div>
      {list.map((w) => (
        <div key={w.id} className="source-row wish">
          <span className="name"><b>{w.title}</b><small>{w.artist}</small></span>
          <span className="from">{w.album || sourceName(w.source)}</span>
          <time>{w.duration ? time(w.duration) : ''}</time>
          <span className="shops">{shops(w).map((s) => <Btn small key={s.name} onClick={() => void openLink(s.url)}>{s.name}</Btn>)}</span>
          <span className="does">
            {w.link && <button type="button" className="icon" aria-label={tr(`Ouvrir dans ${sourceName(w.source)}`, `Open in ${sourceName(w.source)}`)} title={tr(`Ouvrir dans ${sourceName(w.source)}`, `Open in ${sourceName(w.source)}`)} onClick={() => void openLink(w.link)}><ExternalLink size={13} /></button>}
            <button type="button" className="icon" aria-label={tr(`Retirer ${w.title}`, `Remove ${w.title}`)} title={tr('Retirer', 'Remove')} onClick={() => void run({ op: 'wantedRemove', ids: [w.id] })}><Trash2 size={13} /></button>
          </span>
        </div>
      ))}
      {!list.length && <Empty title={text ? tr('Aucun titre ne correspond', 'No matching track') : tr('Rien à acheter', 'Nothing to buy')}>{!text && <p>{tr('Les titres d’une playlist en ligne absents de votre bibliothèque arrivent ici.', 'Tracks from an online playlist that are not in your library land here.')}</p>}</Empty>}
    </div>
  );
}
