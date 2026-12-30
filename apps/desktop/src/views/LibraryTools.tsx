import { useState } from 'react';
import { bytes, dateTime, fileName, time } from '../lib/format';
import { startDrag } from '../lib/drag';
import { useAsync } from '../lib/hooks';
import { num, tr } from '../lib/i18n';
import { closeModal, fail, pick, pickSave, toast } from '../lib/overlay';
import { freeDeck, job, load, patchSettings, useSettings, useStore } from '../lib/store';
import { makeCrate } from '../lib/trackMenu';
import { call } from '../lib/transport';
import type { Crate, Found, Page, Software, Track } from '../lib/types';
import { Btn, cx, Empty, Field, Row, Select } from '../ui/controls';
import { Modal } from '../ui/overlays';

const failures = (f: [string, string][]) => f.length > 0 && (
  <details className="failures"><summary>{tr(`${f.length} non traités`, `${f.length} skipped`)}</summary><ul>{f.slice(0, 50).map(([p, why]) => <li key={p}><b>{fileName(p)}</b> {why}</li>)}</ul></details>
);

interface Dup {
  kind: 'identical' | 'sameRecording';
  similarity: number;
  keep: number;
  tracks: Track[];
}
export function DuplicatesView() {
  const [groups, setGroups] = useState<Dup[] | null>(null);
  const [busy, setBusy] = useState(false);
  const scan = async () => {
    setBusy(true);
    try {
      setGroups(await job<Dup[]>({ op: 'duplicates' }));
    } catch (e) {
      fail(e);
    }
    setBusy(false);
  };
  const merge = async (g: Dup) => {
    try {
      await call({ op: 'duplicatesMerge', keep: g.keep, others: g.tracks.filter((t) => t.id !== g.keep).map((t) => t.id) });
      setGroups((v) => v?.filter((x) => x !== g) ?? null);
    } catch (e) {
      fail(e);
    }
  };
  return (
    <Modal title={tr('Doublons', 'Duplicates')} wide actions={<Btn className="primary" disabled={busy} onClick={() => void scan()}>{busy ? tr('Recherche…', 'Searching…') : tr('Chercher', 'Search')}</Btn>}>
      <p className="lead">{tr('Compare le contenu des fichiers et l’empreinte sonore : un même enregistrement est reconnu même en MP3 et en FLAC. Fusionner garde un seul morceau, avec les repères et les playlists de tous. Aucun fichier n’est effacé.', 'Compares file contents and audio fingerprints, so the same recording is spotted even across MP3 and FLAC. Merging keeps one track with everyone’s cues and playlists. No file is deleted.')}</p>
      {groups?.length === 0 && <Empty title={tr('Aucun doublon', 'No duplicates')} />}
      {groups?.map((g, i) => (
        <article className="dup" key={g.tracks.map((t) => t.id).join()}>
          <header><b>{g.kind === 'identical' ? tr('Fichiers identiques', 'Identical files') : tr(`Même enregistrement (${num(g.similarity * 100)} %)`, `Same recording (${num(g.similarity * 100)} %)`)}</b><span className="grow" /><Btn small onClick={() => void merge(g)}>{tr('Fusionner', 'Merge')}</Btn></header>
          {g.tracks.map((t) => (
            <label key={t.id} className={t.id === g.keep ? 'keep' : ''}>
              <input type="radio" name={`dup${i}`} checked={t.id === g.keep} onChange={() => setGroups((v) => v?.map((x) => (x === g ? { ...g, keep: t.id } : x)) ?? null)} />
              <span className="grow">{t.artist} · {t.title}<small>{t.path}</small></span>
              <span>{t.codec} {t.bitrate || ''}</span><span>{bytes(t.size)}</span>
            </label>
          ))}
        </article>
      ))}
    </Modal>
  );
}

interface Move {
  trackId: number;
  from: string;
  to: string;
  skip: 'alreadyInPlace' | 'fileMissing' | null;
  renamed: boolean;
}
interface Batch {
  id: number;
  root: string;
  createdAt: number;
  state: string;
  moved: number;
}
export function OrganizeView({ ids }: { ids: number[] }) {
  const lib = useSettings((s) => s.library);
  const [scope, setScope] = useState<'sel' | 'all'>(ids.length > 1 ? 'sel' : 'all');
  const [moves, setMoves] = useState<Move[] | null>(null);
  const [batches, reload] = useAsync(() => call<Batch[]>({ op: 'organizeBatches' }), []);
  const [busy, setBusy] = useState(false);
  const target = async (): Promise<number[]> => {
    if (scope === 'sel') return ids;
    const out: number[] = [];
    for (;;) {
      const p = await call<Page>({ op: 'search', query: { limit: 1000, offset: out.length } });
      out.push(...p.tracks.map((t) => t.id));
      if (!p.tracks.length || out.length >= p.total) return out;
    }
  };
  const step = async (apply: boolean) => {
    if (!lib.organizeRoot) return;
    setBusy(true);
    try {
      const args = { ids: await target(), root: lib.organizeRoot, template: lib.template };
      if (!apply) setMoves(await call<Move[]>({ op: 'organizePreview', ...args }));
      else {
        const r = await job<{ done: number; failed: [string, string][] }>({ op: 'organizeApply', ...args });
        toast(r.failed.length ? 'warning' : 'success', tr(`${r.done} fichiers rangés`, `${r.done} files organized`));
        setMoves(null);
        reload();
      }
    } catch (e) {
      fail(e);
    }
    setBusy(false);
  };
  const real = moves?.filter((m) => !m.skip) ?? [];
  return (
    <Modal title={tr('Ranger les fichiers', 'Organize files')} wide>
      <p className="lead">{tr('Déplace les fichiers dans des dossiers selon vos tags. Rien ne bouge avant votre accord, et chaque rangement peut être annulé.', 'Moves files into folders based on your tags. Nothing moves until you agree, and every run can be undone.')}</p>
      <Row label={tr('Dossier de destination', 'Destination folder')}>
        <span className="path">{lib.organizeRoot ?? tr('aucun', 'none')}</span>
        <Btn small onClick={() => void pick({ title: tr('Dossier de destination', 'Destination folder'), folder: true }).then((p) => (p[0] ? patchSettings({ library: { organizeRoot: p[0] } }) : null))}>{tr('Choisir…', 'Choose…')}</Btn>
      </Row>
      <Row label={tr('Modèle', 'Template')} hint={tr('Champs : {genre} {annee} {artiste} {titre} {album} {label} {bpm} {tonalite} {energie}', 'Fields: {genre} {year} {artist} {title} {album} {label} {bpm} {key} {energy}')}>
        <Field className="grow" label={tr('Modèle', 'Template')} value={lib.template} onCommit={(v) => {
          setMoves(null);
          void patchSettings({ library: { template: v } });
        }} />
      </Row>
      {ids.length > 1 && <Row label={tr('Morceaux', 'Tracks')}><Select label={tr('Morceaux', 'Tracks')} value={scope} options={[{ v: 'sel', label: tr(`Les ${ids.length} sélectionnés`, `The ${ids.length} selected`) }, { v: 'all', label: tr('Toute la bibliothèque', 'Whole library') }]} onChange={setScope} /></Row>}
      <div className="actions">
        <Btn disabled={!lib.organizeRoot || busy} onClick={() => void step(false)}>{tr('Voir l’aperçu', 'Preview')}</Btn>
        <Btn className="primary" disabled={!real.length || busy} onClick={() => void step(true)}>{real.length ? tr(`Déplacer ${real.length} fichiers`, `Move ${real.length} files`) : tr('Déplacer', 'Move')}</Btn>
      </div>
      {moves && !real.length && <Empty title={tr('Tout est déjà à sa place', 'Everything is already in place')} />}
      {real.length > 0 && <ul className="moves">{real.slice(0, 200).map((m) => <li key={m.trackId}><small>{m.from}</small>{m.to}{m.renamed && <em>{tr('renommé : ce nom existait déjà', 'renamed: name already taken')}</em>}</li>)}</ul>}
      {!!batches?.length && (
        <>
          <h3>{tr('Rangements précédents', 'Previous runs')}</h3>
          {batches.map((b) => (
            <div className="line" key={b.id}>
              <span className="grow">{dateTime(b.createdAt)} · {tr(`${b.moved} fichiers`, `${b.moved} files`)} · {b.root}</span>
              {b.moved > 0 && b.state !== 'undone' ? <Btn small disabled={busy} onClick={() => void call<{ done: number }>({ op: 'organizeUndo', batch: b.id }).then((r) => {
                toast('success', tr(`${r.done} fichiers remis à leur place`, `${r.done} files put back`));
                reload();
              }).catch(fail)}>{tr('Annuler ce rangement', 'Undo')}</Btn> : <small>{tr('annulé', 'undone')}</small>}
            </div>
          ))}
        </>
      )}
    </Modal>
  );
}

interface Relocation {
  trackId: number;
  from: string;
  to: string;
  confidence: number;
}
export function RelocateView() {
  const [found, setFound] = useState<Relocation[] | null>(null);
  const [busy, setBusy] = useState(false);
  const search = async () => {
    const roots = await pick({ title: tr('Où chercher ?', 'Where to look?'), folder: true, multiple: true });
    if (!roots.length) return;
    setBusy(true);
    try {
      setFound(await job<Relocation[]>({ op: 'relocate', roots }));
    } catch (e) {
      fail(e);
    }
    setBusy(false);
  };
  return (
    <Modal title={tr('Retrouver les fichiers déplacés', 'Relocate missing files')} wide actions={<Btn className="primary" disabled={busy} onClick={() => void search()}>{busy ? tr('Recherche…', 'Searching…') : tr('Choisir les dossiers…', 'Choose folders…')}</Btn>}>
      <p className="lead">{tr('Cherche les morceaux introuvables par leur contenu, même si le fichier a changé de nom. Repères et playlists sont conservés.', 'Finds missing tracks by their contents, even if the file was renamed. Cues and playlists are kept.')}</p>
      {found?.length === 0 && <Empty title={tr('Rien à retrouver dans ces dossiers', 'Nothing to relocate in these folders')} />}
      {!!found?.length && (
        <>
          <ul className="moves">{found.map((m) => <li key={m.trackId}><small>{m.from}</small>{m.to}<em>{num(m.confidence * 100)} %</em></li>)}</ul>
          <div className="actions"><Btn className="primary" onClick={() => void call({ op: 'relocateApply', moves: found.map((m) => [m.trackId, m.to]) }).then(() => {
            toast('success', tr(`${found.length} morceaux retrouvés`, `${found.length} tracks relocated`));
            closeModal();
          }).catch(fail)}>{tr(`Corriger ${found.length} emplacements`, `Fix ${found.length} locations`)}</Btn></div>
        </>
      )}
    </Modal>
  );
}

interface Imported {
  tracks: number;
  cues: number;
  grids: number;
  crates: number;
  missing: number;
}
const SOFTWARE: Record<Software, string> = { rekordbox: 'rekordbox', serato: 'Serato', traktor: 'Traktor', virtualdj: 'VirtualDJ', mixxx: 'Mixxx', enginedj: 'Engine DJ' };
export function ImportCollection() {
  const [r, setR] = useState<Imported | null>(null);
  const [busy, setBusy] = useState(false);
  const [found] = useAsync(() => call<Found[]>({ op: 'detectLibraries' }), []);
  const go = async (folder: boolean, exts?: string[]) => {
    const [path] = await pick({ title: tr('Collection à importer', 'Collection to import'), folder, exts });
    if (path) await bring(path);
  };
  const bring = async (path: string) => {
    setBusy(true);
    try {
      setR(await job<Imported>({ op: 'importCollection', path }));
    } catch (e) {
      fail(e);
    }
    setBusy(false);
  };
  return (
    <Modal title={tr('Importer une collection', 'Import a collection')}>
      <p className="lead">{tr('Reprend les morceaux, repères, boucles, grilles et playlists. Votre logiciel actuel n’est jamais modifié.', 'Brings over tracks, cues, loops, grids and playlists. Your current software is never modified.')}</p>
      {!!found?.length && (
        <>
          <h3>{tr('Trouvé sur cet ordinateur', 'Found on this computer')}</h3>
          <div className="found">
            {found.map((f) => (
              <div key={`${f.software}${f.path ?? ''}`}>
                <span className="grow"><b>{SOFTWARE[f.software]}</b><small>{f.path ?? tr('Dans rekordbox : Fichier, Exporter la collection au format xml, dans vos Documents. Puis revenez ici.', 'In rekordbox: File, Export Collection in xml format, to your Documents. Then come back here.')}</small></span>
                {f.path && <Btn className="primary" disabled={busy} onClick={() => f.path && void bring(f.path)}>{tr('Importer', 'Import')}</Btn>}
              </div>
            ))}
          </div>
          <h3>{tr('Ou choisir un fichier', 'Or choose a file')}</h3>
        </>
      )}
      <div className="choices">
        <button type="button" disabled={busy} onClick={() => void go(false, ['xml'])}><b>rekordbox</b><span>{tr('Fichier XML : Fichier, Exporter la collection au format xml', 'XML file: File, Export Collection in xml format')}</span></button>
        <button type="button" disabled={busy} onClick={() => void go(false, ['nml'])}><b>Traktor</b><span>{tr('collection.nml, dans Documents/Native Instruments', 'collection.nml, in Documents/Native Instruments')}</span></button>
        <button type="button" disabled={busy} onClick={() => void go(true)}><b>Serato</b><span>{tr('Dossier _Serato_, dans Musique', '_Serato_ folder, in Music')}</span></button>
        <button type="button" disabled={busy} onClick={() => void go(false, ['xml'])}><b>VirtualDJ</b><span>{tr('database.xml, dans le dossier VirtualDJ', 'database.xml, in the VirtualDJ folder')}</span></button>
        <button type="button" disabled={busy} onClick={() => void go(false, ['sqlite'])}><b>Mixxx</b><span>{tr('mixxxdb.sqlite, dans les réglages de Mixxx', 'mixxxdb.sqlite, in the Mixxx settings folder')}</span></button>
        <button type="button" disabled={busy} onClick={() => void go(false, ['db'])}><b>Engine DJ</b><span>{tr('m.db, dans Engine Library/Database2', 'm.db, in Engine Library/Database2')}</span></button>
        <button type="button" disabled={busy} onClick={() => void go(false, ['cue'])}><b>CUE</b><span>{tr('Feuille CUE d’un mix ou d’un album : chaque plage devient un repère', 'CUE sheet of a mix or album: every part becomes a cue')}</span></button>
        <button type="button" disabled={busy} onClick={() => void go(false, ['m3u', 'm3u8'])}><b>M3U</b><span>{tr('Playlist de n’importe quel lecteur', 'Playlist from any player')}</span></button>
      </div>
      {busy && <p>{tr('Import en cours…', 'Importing…')}</p>}
      {r && <p className="result">{tr(`${r.tracks} morceaux, ${r.cues} repères, ${r.grids} grilles et ${r.crates} playlists importés. ${r.missing} fichiers introuvables sur ce disque.`, `${r.tracks} tracks, ${r.cues} cues, ${r.grids} grids and ${r.crates} playlists imported. ${r.missing} files not found on this disk.`)}</p>}
    </Modal>
  );
}

export function ExportCrate({ crate, all }: { crate: Crate | null; all: Crate[] }) {
  const [usb, setUsb] = useState<{ copied: number; reused: number; bytes: number; failed: [string, string][] } | null>(null);
  const [chosen, setChosen] = useState<number[]>(crate ? [crate.id] : []);
  const [busy, setBusy] = useState(false);
  const formats = [
    { v: 'm3u8', ext: 'm3u8', label: tr('Playlist M3U8', 'M3U8 playlist') }, { v: 'rekordbox', ext: 'xml', label: 'rekordbox XML' }, { v: 'traktor', ext: 'nml', label: 'Traktor NML' }, { v: 'serato', ext: '', label: tr('Crate Serato', 'Serato crate') }, { v: 'cue', ext: 'cue', label: 'CUE' }, { v: 'txt', ext: 'txt', label: 'Tracklist texte' },
    { v: 'markdown', ext: 'md', label: 'Markdown' }, { v: 'csv', ext: 'csv', label: 'CSV' }, { v: 'json', ext: 'json', label: 'JSON' },
  ];
  const name = (crate?.name ?? 'OpenDeck').replace(/[^\p{L}\p{N} _-]/gu, '_');
  const file = async (f: (typeof formats)[number]) => {
    // Serato lit un dossier `_Serato_`, à la racine du disque ou dans Musique : on choisit où il se trouve.
    const path = f.ext ? await pickSave(f.label, `${name}.${f.ext}`, f.ext) : (await pick({ title: tr('Dossier Musique, ou disque qui contient _Serato_', 'Music folder, or drive holding _Serato_'), folder: true }))[0];
    if (!path) return;
    call<{ path: string; tracks: number }>({ op: 'exportCrate', id: crate?.id ?? null, path, format: f.v }).then((r) => toast('success', tr(`${r.tracks} morceaux écrits dans ${fileName(r.path)}`, `${r.tracks} tracks written to ${fileName(r.path)}`))).catch(fail);
  };
  const toUsb = async () => {
    const [dir] = await pick({ title: tr('Clé USB', 'USB drive'), folder: true });
    if (!dir) return;
    setBusy(true);
    try {
      setUsb(await job({ op: 'exportUsb', dir, crates: chosen }));
    } catch (e) {
      fail(e);
    }
    setBusy(false);
  };
  return (
    <Modal title={tr('Exporter', 'Export')}>
      <h3>{crate ? tr(`« ${crate.name} » dans un fichier`, `“${crate.name}” to a file`) : tr('Toute la bibliothèque dans un fichier', 'Whole library to a file')}</h3>
      <div className="line wrap">{formats.map((f) => <Btn key={f.v} onClick={() => void file(f)}>{f.label}</Btn>)}</div>
      <h3>{tr('Clé USB', 'USB drive')}</h3>
      <p className="lead">{tr('Copie les morceaux choisis avec des playlists M3U8 et un fichier rekordbox XML. Les fichiers déjà présents ne sont pas recopiés.', 'Copies the chosen tracks with M3U8 playlists and a rekordbox XML file. Files already there are not copied again.')}</p>
      <div className="checks">{all.map((c) => <label className="check" key={c.id}><input type="checkbox" checked={chosen.includes(c.id)} onChange={(e) => setChosen(e.target.checked ? [...chosen, c.id] : chosen.filter((x) => x !== c.id))} /> {c.name} <small>{c.count}</small></label>)}</div>
      <div className="actions"><Btn className="primary" disabled={!chosen.length || busy} onClick={() => void toUsb()}>{busy ? tr('Copie en cours…', 'Copying…') : tr('Copier sur la clé…', 'Copy to drive…')}</Btn></div>
      {usb && <><p className="result">{tr(`${usb.copied} fichiers copiés (${bytes(usb.bytes)}), ${usb.reused} déjà présents.`, `${usb.copied} files copied (${bytes(usb.bytes)}), ${usb.reused} already there.`)}</p>{failures(usb.failed)}</>}
    </Modal>
  );
}

export interface Session {
  id: number;
  name: string;
  startedAt: number;
  plays: number;
}
interface Play {
  trackId: number | null;
  title: string;
  artist: string;
  deck: number;
  playedAt: number;
}

/** Une soirée sans nom porte celui de sa date. */
export const sessionName = (s: Session) => s.name || tr(`Set du ${dateTime(s.startedAt)}`, `Set of ${dateTime(s.startedAt)}`);

/** Soirées où un morceau au moins a été joué, de la plus récente à la plus ancienne. */
export function useSessions(): Session[] | null {
  const version = useStore((s) => s.library);
  const [v] = useAsync(() => call<Session[]>({ op: 'sessions' }), [version]);
  return v && v.filter((s) => s.plays > 0);
}

/** Ce qui a été joué pendant une soirée, à exporter ou à transformer en playlist. */
export function SessionPlays({ session: s }: { session: Session | undefined }) {
  const id = s?.id ?? null;
  const [plays] = useAsync(() => (id === null ? Promise.resolve([]) : call<Play[]>({ op: 'sessionPlays', id })), [id, s?.plays]);
  const save = async (format: string, ext: string) => {
    const path = await pickSave(tr('Exporter la tracklist', 'Export tracklist'), `${(s ? sessionName(s) : 'session').replace(/[\\/:]/g, '-')}.${ext}`, ext);
    if (path && id !== null) call<{ path: string }>({ op: 'sessionExport', id, path, format }).then((r) => toast('success', r.path)).catch(fail);
  };
  const toCrate = async () => {
    const tracks = [...new Set((plays ?? []).map((p) => p.trackId).filter((x): x is number => x !== null))];
    try {
      await makeCrate(s ? sessionName(s) : 'Session', null, tracks);
      toast('success', tr('Playlist créée depuis la session', 'Playlist created from session'));
    } catch (e) {
      fail(e);
    }
  };
  if (!plays?.length) return <Empty title={tr('Aucune lecture enregistrée', 'No plays recorded')}><p>{tr('Un morceau entre dans l’historique après une vraie lecture, pas une simple écoute au casque.', 'A track enters history once it is really played, not just previewed.')}</p></Empty>;
  return (
    <>
      <div className="line wrap">
        <Btn small onClick={() => void save('txt', 'txt')}>{tr('Texte', 'Text')}</Btn><Btn small onClick={() => void save('markdown', 'md')}>Markdown</Btn><Btn small onClick={() => void save('csv', 'csv')}>CSV</Btn><Btn small onClick={() => void save('json', 'json')}>JSON</Btn>
        <span className="grow" /><Btn small onClick={() => void toCrate()}>{tr('En faire une playlist', 'Turn into playlist')}</Btn>
      </div>
      <ol className="plays">
        {plays.map((p, i) => (
          <li key={i} className={cx(p.trackId === null && 'gone')} onDoubleClick={() => p.trackId !== null && void load(freeDeck(), p.trackId)} onPointerDown={(e) => {
            const track = p.trackId;
            if (track !== null) startDrag(e, () => ({ kind: 'tracks', ids: [track], from: null }), () => p.title);
          }}>
            <time>{time(p.playedAt - (plays[0]?.playedAt ?? 0))}</time><span className="grow">{p.artist && `${p.artist} · `}{p.title}</span><small>Deck {p.deck + 1}</small>
          </li>
        ))}
      </ol>
    </>
  );
}

export function HistoryView() {
  const sessions = useSessions();
  const [open, setOpen] = useState<number | null>(null);
  const s = sessions?.find((x) => x.id === open) ?? sessions?.[0];
  return (
    <Modal title={tr('Historique des sessions', 'Session history')} wide>
      <div className="split">
        <div className="split-list">{sessions?.map((x) => <button type="button" key={x.id} className={x.id === s?.id ? 'on' : ''} onClick={() => setOpen(x.id)}><b>{sessionName(x)}</b><small>{x.name && `${dateTime(x.startedAt)} · `}{tr(`${x.plays} titres`, `${x.plays} tracks`)}</small></button>)}</div>
        <div className="split-main"><SessionPlays session={s} /></div>
      </div>
    </Modal>
  );
}
