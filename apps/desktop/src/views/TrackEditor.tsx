import { Disc3 } from 'lucide-react';
import { useState } from 'react';
import { useCover } from '../lib/cover';
import { bpm, bytes, dateTime, time } from '../lib/format';
import { tr } from '../lib/i18n';
import { closeModal, fail, toast } from '../lib/overlay';
import { load, preview, run } from '../lib/store';
import { cueColor, SECTION_COLORS } from '../lib/theme';
import { useAsync } from '../lib/hooks';
import { call } from '../lib/transport';
import { usePrefs } from '../lib/prefs';
import type { Cue, Section, Track } from '../lib/types';
import { Btn, Switch } from '../ui/controls';
import { Modal } from '../ui/overlays';
import { KeyChip } from './Deck';

const FIELDS = ['title', 'artist', 'album', 'genre', 'year', 'label', 'remixer', 'comment'] as const;
type F = (typeof FIELDS)[number];

function common(tracks: Track[], f: F): string | null {
  const v = tracks.map((t) => String(t[f] ?? ''));
  return v.every((x) => x === v[0]) ? (v[0] ?? '') : null;
}

export function TrackEditor({ tracks, inline }: { tracks: Track[]; inline?: boolean }) {
  const t = tracks[0];
  const [edit, setEdit] = useState<Partial<Record<F | 'tags' | 'key', string>>>({});
  const [write, setWrite] = useState(false);
  const cover = useCover(tracks.length === 1 && t ? t.id : null);
  const [more] = useAsync(() => (tracks.length === 1 && t ? call<{ cues: Cue[]; sections: Section[] }>({ op: 'trackDetails', id: t.id }) : Promise.resolve(null)), [t?.id, t?.analyzed]);
  const four = usePrefs((s) => s.layout === 'four');
  if (!t) return null;
  const names: Record<F, string> = {
    title: tr('Titre', 'Title'), artist: tr('Artiste', 'Artist'), album: 'Album', genre: 'Genre', year: tr('Année', 'Year'), label: 'Label', remixer: 'Remixer', comment: tr('Commentaire', 'Comment'),
  };
  const save = async () => {
    try {
      for (const x of tracks) {
        const patch: Record<string, unknown> = {};
        for (const f of FIELDS) {
          const v = edit[f];
          if (v === undefined) continue;
          if (f === 'year') {
            if (/^\d{4}$/.test(v.trim())) patch.year = Number(v);
          } else patch[f] = v;
        }
        if (edit.tags !== undefined) patch.tags = edit.tags.split(',').map((s) => s.trim()).filter(Boolean);
        if (edit.key?.trim()) patch.key = edit.key.trim();
        await call({ op: 'trackUpdate', id: x.id, patch, writeFile: write });
      }
      toast('success', write ? tr('Enregistré, fichier compris', 'Saved, file included') : tr('Enregistré dans la bibliothèque', 'Saved to library'));
      setEdit({});
      if (!inline) closeModal();
    } catch (e) {
      fail(e);
    }
  };
  const dirty = Object.keys(edit).length > 0;
  const body = (
    <form className="editor" onSubmit={(e) => {
      e.preventDefault();
      void save();
    }}>
      {tracks.length === 1 && (
        <div className="editor-top">
          <div className="cover" style={cover ? { backgroundImage: `url(${cover})` } : undefined}>{!cover && <Disc3 size={34} />}</div>
          <dl>
            <dt>BPM</dt><dd>{bpm(t.bpm, 2) || '--'}</dd>
            <dt>{tr('Tonalité', 'Key')}</dt><dd><KeyChip camelot={t.camelot} /></dd>
            <dt>{tr('Durée', 'Time')}</dt><dd>{time(t.duration)}</dd>
            <dt>Format</dt><dd>{t.codec} {t.bitrate ? `${t.bitrate} kb/s` : ''} {bytes(t.size)}</dd>
            <dt>{tr('Volume', 'Loudness')}</dt><dd>{t.lufs === null ? '--' : `${t.lufs.toFixed(1)} LUFS`}</dd>
            <dt>{tr('Joué', 'Played')}</dt><dd>{t.playCount ? `${t.playCount} × ${t.lastPlayed ? dateTime(t.lastPlayed) : ''}` : tr('jamais', 'never')}</dd>
          </dl>
        </div>
      )}
      {inline && tracks.length === 1 && (
        <div className="line wrap">
          {(four ? [0, 1, 2, 3] : [0, 1]).map((d) => <Btn small key={d} onClick={() => void load(d, t.id)}>Deck {d + 1}</Btn>)}
          <Btn small onClick={() => void preview(t.id, t.duration * 0.3)}>{tr('Pré-écouter', 'Preview')}</Btn>
          <Btn small onClick={() => void run({ op: 'analyze', ids: [t.id], unlock: t.analyzed })}>{t.analyzed ? tr('Réanalyser', 'Re-analyze') : tr('Analyser', 'Analyze')}</Btn>
        </div>
      )}
      {FIELDS.map((f) => {
        const c = common(tracks, f);
        return (
          <label key={f}>
            <span>{names[f]}</span>
            <input className="field" name={f} value={edit[f] ?? c ?? ''} placeholder={c === null ? tr('valeurs différentes', 'mixed values') : ''} onChange={(e) => setEdit({ ...edit, [f]: e.target.value })} />
          </label>
        );
      })}
      <label>
        <span>{tr('Tonalité', 'Key')}</span>
        <input className="field" value={edit.key ?? (tracks.length === 1 ? (t.camelot ?? '') : '')} placeholder="8A, Am, 1m" onChange={(e) => setEdit({ ...edit, key: e.target.value })} />
      </label>
      <label>
        <span>{tr('Étiquettes', 'Tags')}</span>
        <input className="field" value={edit.tags ?? (tracks.length === 1 ? t.tags.join(', ') : '')} placeholder={tr('séparées par des virgules', 'comma separated')} onChange={(e) => setEdit({ ...edit, tags: e.target.value })} />
      </label>
      {more && more.sections.length > 0 && (
        <div className="editor-map" aria-label={tr('Structure', 'Structure')}>
          {more.sections.map((s, i) => <i key={i} title={`${s.kind} ${time(s.start)}`} style={{ flexGrow: s.end - s.start, background: SECTION_COLORS[s.kind] }} />)}
        </div>
      )}
      {more && more.cues.length > 0 && (
        <ul className="cue-list">
          {more.cues.map((c) => <li key={`${c.kind}${c.idx}`}><i style={{ background: cueColor(c.color, c.idx) }} />{c.kind === 'hot' ? 'Cue' : c.kind === 'loop' ? tr('Boucle', 'Loop') : 'Memo'} {c.idx + 1} {c.name}<small>{time(c.sec, true)}</small></li>)}
        </ul>
      )}
      <Switch on={write} onChange={setWrite} label={tr('Écrire aussi dans le fichier', 'Also write to the file')} hint={tr('Modifie les tags du fichier audio', 'Changes the audio file’s tags')} />
      <div className="actions">
        {inline ? <Btn disabled={!dirty} onClick={() => setEdit({})}>{tr('Annuler', 'Revert')}</Btn> : <Btn onClick={closeModal}>{tr('Annuler', 'Cancel')}</Btn>}
        <Btn className="primary" type="submit" disabled={!dirty}>{tr('Enregistrer', 'Save')}</Btn>
      </div>
    </form>
  );
  if (inline) return body;
  return <Modal title={tracks.length > 1 ? tr(`Modifier ${tracks.length} morceaux`, `Edit ${tracks.length} tracks`) : tr('Modifier le morceau', 'Edit track')}>{body}</Modal>;
}
