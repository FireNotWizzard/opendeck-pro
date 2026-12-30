// Autres façons d'entrer dans la musique : albums, santé des fichiers.
import { ArrowRight, Disc3 } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useCard, useThumb } from '../lib/cover';
import { dateTime, time } from '../lib/format';
import { useAsync } from '../lib/hooks';
import { num, tr } from '../lib/i18n';
import { closeModal, fail, toast } from '../lib/overlay';
import { prefs, usePrefs } from '../lib/prefs';
import { useStore } from '../lib/store';
import { rank } from '../lib/search';
import { call } from '../lib/transport';
import type { Album, Health, TagBatch, TagFix, Track } from '../lib/types';
import { drawOverview, loadWave, paintFor, spectrum } from '../lib/waveform';
import { Btn, Empty, cx } from '../ui/controls';
import { Modal } from '../ui/overlays';

/** Forme d'onde d'une ligne : rien n'est lu tant que la ligne ne reste pas affichée. */
export function MiniWave({ t }: { t: Track }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const day = usePrefs((s) => s.day);
  const rgb = usePrefs((s) => s.waveColor === 'rgb');
  useEffect(() => {
    if (!t.analyzed) return;
    let live = true;
    const timer = setTimeout(() => void loadWave(t.id, true).then((w) => {
      const c = ref.current;
      if (!live || !c) return;
      const r = Math.min(2, window.devicePixelRatio || 1);
      [c.width, c.height] = [Math.max(1, Math.round(c.clientWidth * r)), Math.max(1, Math.round(c.clientHeight * r))];
      drawOverview(c, w, rgb ? spectrum(day) : paintFor(day ? '#5b6472' : '#8c95a4', day));
    }).catch(() => undefined), 90);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [t.id, t.analyzed, day, rgb]);
  return t.analyzed ? <canvas ref={ref} className="mini-wave" aria-hidden /> : null;
}

export function Thumb({ id }: { id: number }) {
  const url = useThumb(id);
  return <span className="thumb-art" style={url ? { backgroundImage: `url(${url})` } : undefined}>{!url && <Disc3 size={13} />}</span>;
}

function AlbumCard({ a, onOpen }: { a: Album; onOpen: () => void }) {
  const url = useCard(a.cover);
  return (
    <button type="button" className="album" onClick={onOpen} title={`${a.album}, ${time(a.secs)}`}>
      <span className="album-art" style={url ? { backgroundImage: `url(${url})` } : undefined}>{!url && <Disc3 size={30} strokeWidth={1.2} />}</span>
      <b>{a.album}</b>
      <small>{a.artist || tr('Artistes divers', 'Various artists')}{a.year ? `, ${a.year}` : ''}</small>
    </button>
  );
}

const STEP = 60;
export function Albums({ text, onOpen }: { text: string; onOpen: (album: string) => void }) {
  const version = useStore((s) => s.library);
  const [all] = useAsync(() => call<Album[]>({ op: 'albums' }), [version]);
  const [shown, setShown] = useState(STEP);
  const list = (all ?? []).filter((a) => !text || rank(`${a.album} ${a.artist} ${a.year ?? ''}`, text) > 0);
  if (!all) return <div className="albums" />;
  if (!list.length) {
    return <Empty title={text ? tr('Aucun album ne correspond', 'No matching album') : tr('Aucun album', 'No albums')}>{!text && <p>{tr('Les albums viennent des informations de vos fichiers. Complétez le champ Album d’un morceau pour le voir ici.', 'Albums come from your file information. Fill in a track’s Album field to see it here.')}</p>}</Empty>;
  }
  return (
    <div className="albums" onScroll={(e) => {
      const el = e.currentTarget;
      if (shown < list.length && el.scrollTop + el.clientHeight > el.scrollHeight - 400) setShown(shown + STEP);
    }}>
      {list.slice(0, shown).map((a) => <AlbumCard key={a.album} a={a} onOpen={() => onOpen(a.album)} />)}
    </div>
  );
}

/** Raccourcis de la page Santé : chaque case ouvre la liste des morceaux concernés. */
export type HealthId = 'missing' | 'raw' | 'noArtist' | 'noGenre' | 'noYear' | 'noKey' | 'lowQuality';

const REASONS = (): Record<TagFix['reason'], string> => ({
  encoding: tr('Lettres abîmées', 'Broken letters'), spacing: tr('Espaces en trop', 'Extra spaces'), junk: tr('Publicité', 'Advertising'), artistInTitle: tr('Artiste dans le titre', 'Artist in title'),
  trackNumber: tr('Numéro dans le titre', 'Number in title'), genreSpelling: tr('Genre mal accordé', 'Genre spelling'), capitals: tr('Tout en majuscules', 'All capitals'),
});

export function HealthView({ onPick }: { onPick: (id: HealthId) => void }) {
  const version = useStore((s) => s.library);
  const [h] = useAsync(() => call<Health>({ op: 'health' }), [version]);
  const [fixes, again] = useAsync(() => call<TagFix[]>({ op: 'tagFixes' }), [version]);
  const [batches, reload] = useAsync(() => call<TagBatch[]>({ op: 'tagBatches' }), [version]);
  // On retient ce que la personne a changé par rapport au choix proposé : seules les corrections sûres sont cochées.
  const [flip, setFlip] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const id = (f: TagFix) => `${f.track}:${f.field}`;
  const isOn = (f: TagFix) => f.sure !== flip.has(id(f));
  const chosen = (fixes ?? []).filter(isOn);
  const names = REASONS();
  const apply = async () => {
    setBusy(true);
    try {
      const b = await call<TagBatch>({ op: 'tagFixesApply', items: chosen.map((f) => [f.track, f.field]) });
      toast('success', tr(`${b.count} informations corrigées`, `${b.count} details fixed`), { label: tr('Annuler', 'Undo'), run: () => void undo(b.id) });
      setFlip(new Set());
      again();
      reload();
    } catch (e) {
      fail(e);
    }
    setBusy(false);
  };
  const undo = (batch: number) => call({ op: 'tagUndo', batch }).then(() => {
    toast('success', tr('Anciennes informations remises', 'Previous details restored'));
    again();
    reload();
  }).catch(fail);
  const tiles: { id: HealthId; n: number; label: string }[] = h ? [
    { id: 'missing', n: h.missing, label: tr('fichiers introuvables', 'missing files') }, { id: 'raw', n: h.unanalyzed, label: tr('non analysés', 'not analyzed') },
    { id: 'lowQuality', n: h.lowQuality, label: tr('sous 192 kb/s', 'under 192 kb/s') }, { id: 'noKey', n: h.noKey, label: tr('sans tonalité', 'without key') },
    { id: 'noArtist', n: h.noArtist, label: tr('sans artiste', 'without artist') }, { id: 'noGenre', n: h.noGenre, label: tr('sans genre', 'without genre') }, { id: 'noYear', n: h.noYear, label: tr('sans année', 'without year') },
  ] : [];
  return (
    <Modal title={tr('Santé de la bibliothèque', 'Library health')} wide>
      <div className="tiles">
        {h && <div className="tile"><b>{num(h.tracks)}</b><span>{tr('morceaux', 'tracks')}</span></div>}
        {tiles.map((t) => (
          <button type="button" key={t.id} className={cx('tile', !t.n && 'zero')} disabled={!t.n} onClick={() => {
            closeModal();
            onPick(t.id);
          }}><b>{num(t.n)}</b><span>{t.label}</span></button>
        ))}
      </div>
      {fixes && !fixes.length && <Empty title={tr('Les informations sont propres', 'Track details are clean')}><p>{tr('Aucune lettre abîmée, aucun titre à nettoyer.', 'No broken letters, no title to tidy up.')}</p></Empty>}
      {!!fixes?.length && (
        <>
          <h3>{tr('Corrections proposées', 'Suggested fixes')}</h3>
          <p className="lead">{tr('Seules les corrections sûres sont cochées. Vos fichiers ne sont pas modifiés, et tout peut être annulé.', 'Only safe fixes are ticked. Your files are not changed, and everything can be undone.')}</p>
          <div className="fixes">
            {fixes.slice(0, 500).map((f) => (
              <label className="fix" key={id(f)}>
                <input type="checkbox" checked={isOn(f)} onChange={() => setFlip((s) => {
                  const n = new Set(s);
                  if (!n.delete(id(f))) n.add(id(f));
                  return n;
                })} />
                <small>{names[f.reason]}</small><span className="from" title={f.from}>{f.from || tr('vide', 'empty')}</span><ArrowRight size={13} /><span title={f.to}>{f.to || tr('vide', 'empty')}</span>
              </label>
            ))}
          </div>
          {fixes.length > 500 && <p className="hint">{tr(`Les 500 premières sur ${num(fixes.length)}. Les suivantes viendront après.`, `First 500 of ${num(fixes.length)}. The rest will follow.`)}</p>}
          <div className="actions"><Btn className="primary" disabled={busy || !chosen.length} onClick={() => void apply()}>{tr(`Corriger ${num(chosen.length)} informations`, `Fix ${num(chosen.length)} details`)}</Btn></div>
        </>
      )}
      {!!batches?.length && (
        <>
          <h3>{tr('Corrections précédentes', 'Previous fixes')}</h3>
          {batches.slice(0, 6).map((b) => <div className="line" key={b.id}><span className="grow">{dateTime(b.createdAt)}, {tr(`${b.count} informations`, `${b.count} details`)}</span>{b.undone ? <small>{tr('annulées', 'undone')}</small> : <Btn small onClick={() => void undo(b.id)}>{tr('Annuler', 'Undo')}</Btn>}</div>)}
        </>
      )}
    </Modal>
  );
}

/** Mots-clés de la recherche, à essayer d'un clic. */
export function SearchHelp({ onTry }: { onTry: (text: string) => void }) {
  const camelot = prefs().keyNotation === 'camelot';
  const rows: [string, string][] = [
    ['bpm:120-126', tr('entre deux tempos', 'between two tempos')],
    [camelot ? tr('clé:~8A', 'key:~8A') : tr('clé:~Am', 'key:~Am'), tr('tonalités qui vont avec', 'keys that go together')],
    [tr('énergie:>6', 'energy:>6'), tr('au-dessus d’une valeur', 'above a value')],
    [tr('année:2015-2020', 'year:2015-2020'), tr('d’une période', 'from a period')],
    ['genre:house -remix', tr('un genre, sans un mot', 'a genre, minus a word')],
    [tr('artiste:"Nora Vell"', 'artist:"Nora Vell"'), tr('une expression exacte', 'an exact phrase')],
    [tr('note:>=4', 'rating:>=4'), tr('vos préférés', 'your favourites')],
    [tr('durée:<4:00', 'duration:<4:00'), tr('les morceaux courts', 'short tracks')],
    [tr('ajouté:<30', 'added:<30'), tr('ajoutés depuis moins de 30 jours', 'added within 30 days')],
    ['#ouverture', tr('une de vos étiquettes', 'one of your tags')],
  ];
  return (
    <Modal title={tr('Chercher plus précisément', 'Search with precision')}>
      <p className="lead">{tr('Tapez ces mots-clés dans la recherche, seuls ou à la suite.', 'Type these keywords in the search box, alone or together.')}</p>
      <div className="help-search">
        {rows.map(([q, what]) => [<button type="button" key={q} onClick={() => {
          closeModal();
          onTry(q);
        }}><code>{q}</code></button>, <span key={`${q}t`}>{what}</span>])}
      </div>
    </Modal>
  );
}
