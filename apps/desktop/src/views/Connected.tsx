// Réglages de ce qui passe par le réseau local : téléphone et serveur de musique personnel.
import { MonitorSmartphone, Upload } from 'lucide-react';
import { useState } from 'react';
import { duration } from '../lib/format';
import { tr } from '../lib/i18n';
import { patchSettings, run, useApp, useSettings } from '../lib/store';
import { call } from '../lib/transport';
import type { RemoteAlbum, Settings } from '../lib/types';
import { Btn, Field, Row, Seg } from '../ui/controls';
import { Secret } from '../ui/Secret';

const whole = (v: string, lo: number, hi: number, f: (n: number) => void) => {
  const n = Math.round(Number(v));
  if (Number.isFinite(n)) f(Math.min(hi, Math.max(lo, n)));
};

export function PhonePage() {
  const portal = useApp((a) => a.portal);
  const p = useSettings((s) => s.portal);
  const set = (v: Partial<Settings['portal']>) => void patchSettings({ portal: v });
  return (
    <>
      <p className="lead">{tr('Photographiez le code avec votre téléphone, sur le même Wi-Fi. Rien à installer. L’adresse est secrète, ne marche que chez vous et s’éteint toute seule.', 'Point your phone camera at the code, on the same Wi-Fi. Nothing to install. The address is secret, only works on your network and switches off by itself.')}</p>
      {portal ? (
        <div className="portal">
          <img src={portal.qr.startsWith('data:') ? portal.qr : `data:image/svg+xml;utf8,${encodeURIComponent(portal.qr)}`} alt={tr('Code QR de la page', 'QR code of the page')} />
          <div>
            <h2>{portal.remote ? tr('Télécommande ouverte', 'Remote is open') : tr('Envoi de morceaux ouvert', 'Track upload is open')}</h2>
            <span className="live-dot" data-on={(portal.remote ? portal.connected : portal.received > 0) || undefined}>{portal.remote ? (portal.connected ? tr('Téléphone connecté', 'Phone connected') : tr('En attente du téléphone', 'Waiting for the phone')) : tr(`${portal.received} fichiers reçus`, `${portal.received} files received`)}</span>
            <p className="path">{portal.url}</p>
            <small>{tr(`Fermeture dans ${duration(portal.secondsLeft)}`, `Closes in ${duration(portal.secondsLeft)}`)}</small>
            <Btn onClick={() => void run({ op: 'portalClose' })}>{tr('Fermer', 'Close')}</Btn>
          </div>
        </div>
      ) : (
        <div className="choices">
          <button type="button" data-testid="remote-open" onClick={() => void run({ op: 'portalOpen', remote: true })}><b><MonitorSmartphone size={16} /> {tr('Télécommande', 'Remote control')}</b><span>{tr('Lancer, caler, régler les volumes et chercher un morceau depuis la piste.', 'Play, sync, set levels and find tracks from the dance floor.')}</span></button>
          <button type="button" data-testid="portal-open" onClick={() => void run({ op: 'portalOpen' })}><b><Upload size={16} /> {tr('Envoyer des morceaux', 'Send tracks')}</b><span>{tr('Un ami a le morceau sur son téléphone : il l’envoie dans votre bibliothèque.', 'A friend has the track on their phone: they send it to your library.')}</span></button>
        </div>
      )}
      <h3>{tr('Fermeture automatique', 'Automatic closing')}</h3>
      <Row label={tr('Télécommande', 'Remote control')}><Field type="number" min={1} max={24} width={70} label={tr('Durée de la télécommande', 'Remote duration')} value={p.remoteHours} onCommit={(v) => whole(v, 1, 24, (remoteHours) => set({ remoteHours }))} /> {tr('heures', 'hours')}</Row>
      <Row label={tr('Envoi de morceaux', 'Track upload')}><Field type="number" min={1} max={240} width={70} label={tr('Durée', 'Duration')} value={p.minutes} onCommit={(v) => whole(v, 1, 240, (minutes) => set({ minutes }))} /> minutes, <Field type="number" min={10} max={20000} width={80} label={tr('Taille maximale', 'Maximum size')} value={p.maxMb} onCommit={(v) => whole(v, 10, 20_000, (maxMb) => set({ maxMb }))} /> {tr('Mo par fichier', 'MB per file')}</Row>
    </>
  );
}

/** Serveur personnel : rien n'est demandé au réseau avant « Vérifier » ou l'ouverture de « Mon serveur ». */
export function ServerSection() {
  const s = useSettings((x) => x.server);
  const [state, setState] = useState<{ ok: boolean; text: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const set = (v: Partial<Settings['server']>) => {
    setState(null);
    void patchSettings({ server: v });
  };
  const test = async () => {
    setBusy(true);
    try {
      const r = await call<{ albums: RemoteAlbum[] }>({ op: 'serverSearch', text: '' });
      setState({ ok: true, text: r.albums.length ? tr('Connecté. « Mon serveur » est dans la colonne de gauche de la bibliothèque.', 'Connected. “My server” is in the left column of the library.') : tr('Connecté, mais ce serveur n’a aucun album.', 'Connected, but this server has no albums.') });
    } catch (e) {
      setState({ ok: false, text: e instanceof Error ? e.message : String(e) });
    }
    setBusy(false);
  };
  return (
    <>
      <h3>{tr('Serveur de musique personnel', 'Personal music server')}</h3>
      <Row label={tr('Type', 'Type')}><Seg<Settings['server']['kind']> label={tr('Type de serveur', 'Server type')} value={s.kind} options={[{ v: 'off', label: tr('Aucun', 'None') }, { v: 'subsonic', label: 'Navidrome, Subsonic' }, { v: 'jellyfin', label: 'Jellyfin' }]} onChange={(kind) => set({ kind })} /></Row>
      {s.kind !== 'off' && (
        <>
          <Row label={tr('Adresse', 'Address')}><Field label={tr('Adresse du serveur', 'Server address')} width={320} value={s.url} placeholder="https://musique.exemple.fr" onCommit={(v) => set({ url: v.trim() })} /></Row>
          <Row label={tr('Utilisateur', 'User')}><Field label={tr('Utilisateur du serveur', 'Server user')} width={220} value={s.user} onCommit={(v) => set({ user: v.trim() })} /></Row>
          <Secret name="server" label={tr('Mot de passe', 'Password')} onSaved={() => setState(null)} />
          <div className="actions">{state && <span className={state.ok ? 'grow' : 'grow bad-text'}>{state.text}</span>}<Btn disabled={busy || !s.url} onClick={() => void test()}>{busy ? tr('Vérification…', 'Checking…') : tr('Vérifier la connexion', 'Check connection')}</Btn></div>
        </>
      )}
    </>
  );
}
