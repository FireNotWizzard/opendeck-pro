// Relier une source : le même parcours pour toutes, sans mot technique inutile.
import { Check, Copy, ExternalLink } from 'lucide-react';
import { useState, type ReactNode } from 'react';
import { useAsync } from '../lib/hooks';
import { tr } from '../lib/i18n';
import { confirm, fail, openModal, toast } from '../lib/overlay';
import { capability, openLink, sourceName, useSources } from '../lib/sources';
import { follow, patchSettings, run, useSettings } from '../lib/store';
import { call } from '../lib/transport';
import type { Listing, Settings, SourceId } from '../lib/types';
import { Btn, cx, Field, Row, Seg, Switch } from '../ui/controls';
import { Modal } from '../ui/overlays';
import { Secret } from '../ui/Secret';

const setSources = (v: Partial<Settings['sources']>) => patchSettings({ sources: v });
const copyText = (t: string) => void navigator.clipboard.writeText(t).then(() => toast('success', tr('Adresse copiée', 'Address copied')), () => toast('error', tr('Copie impossible : sélectionnez l’adresse à la main.', 'Could not copy: select the address by hand.')));

function Step({ n, title, done, off, children }: { n: number; title: string; done: boolean; off?: boolean; children: ReactNode }) {
  return (
    <li className={cx('connect-step', done && 'done', off && 'off')} aria-disabled={off || undefined}>
      <i>{done ? <Check size={13} /> : n}</i>
      <div><h3>{title}</h3>{children}</div>
    </li>
  );
}

/** Demande la première page à la source : la réponse, ou la raison de l'échec. */
function Check1({ id, ready }: { id: SourceId; ready: boolean }) {
  const [state, setState] = useState<{ ok: boolean; text: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const test = async () => {
    setBusy(true);
    try {
      await call<Listing>({ op: 'sourceBrowse', source: id, list: null, text: '', cursor: null });
      setState({ ok: true, text: tr('Connecté. La source est dans la colonne de gauche de la bibliothèque.', 'Connected. The source is in the left column of the library.') });
    } catch (e) {
      setState({ ok: false, text: e instanceof Error ? e.message : String(e) });
    }
    setBusy(false);
  };
  return <div className="actions">{state && <span className={state.ok ? 'grow' : 'grow bad-text'} role="status">{state.text}</span>}<Btn className="primary" disabled={busy || !ready} onClick={() => void test()}>{busy ? tr('Vérification…', 'Checking…') : tr('Vérifier la connexion', 'Check connection')}</Btn></div>;
}

function ServerForm() {
  const s = useSettings((x) => x.server);
  const set = (v: Partial<Settings['server']>) => void patchSettings({ server: v });
  return (
    <>
      <Row label={tr('Type', 'Type')}><Seg<Settings['server']['kind']> label={tr('Type de serveur', 'Server type')} value={s.kind} options={[{ v: 'off', label: tr('Aucun', 'None') }, { v: 'subsonic', label: 'Navidrome, Subsonic' }, { v: 'jellyfin', label: 'Jellyfin' }]} onChange={(kind) => set({ kind })} /></Row>
      {s.kind !== 'off' && (
        <>
          <Row label={tr('Adresse', 'Address')}><Field label={tr('Adresse du serveur', 'Server address')} width={320} value={s.url} placeholder="https://musique.exemple.fr" onCommit={(v) => set({ url: v.trim() })} /></Row>
          <Row label={tr('Utilisateur', 'User')}><Field label={tr('Utilisateur du serveur', 'Server user')} width={220} value={s.user} onCommit={(v) => set({ user: v.trim() })} /></Row>
          <Secret name="server" label={tr('Mot de passe', 'Password')} />
          <Check1 id="server" ready={!!s.url} />
        </>
      )}
    </>
  );
}

function DavForm() {
  const s = useSettings((x) => x.sources);
  return (
    <>
      <Row label={tr('Adresse du dossier', 'Folder address')} hint={tr('Nextcloud : Fichiers, puis Paramètres, en bas à gauche.', 'Nextcloud: Files, then Settings, bottom left.')}><Field label={tr('Adresse WebDAV', 'WebDAV address')} width={360} value={s.davUrl} placeholder="https://nuage.exemple.fr/remote.php/dav/files/moi/Musique" onCommit={(v) => void setSources({ davUrl: v.trim() })} /></Row>
      <Row label={tr('Utilisateur', 'User')}><Field label={tr('Utilisateur WebDAV', 'WebDAV user')} width={220} value={s.davUser} onCommit={(v) => void setSources({ davUser: v.trim() })} /></Row>
      <Secret name="dav" label={tr('Mot de passe', 'Password')} />
      <Check1 id="webdav" ready={!!s.davUrl} />
    </>
  );
}

function DeezerForm() {
  const s = useSettings((x) => x.sources);
  const profile = async (v: string) => {
    await setSources({ deezerProfile: v, deezer: true });
    // Le cœur ne garde que le numéro du profil : rien n'est resté, l'adresse n'était pas la bonne.
    const now = await call<Settings>({ op: 'settings', patch: {} }).catch(() => null);
    if (v.trim() && now && !now.sources.deezerProfile) toast('warning', tr('Adresse de profil non reconnue. Exemple : https://www.deezer.com/fr/profile/2529', 'Profile address not recognised. Example: https://www.deezer.com/en/profile/2529'));
  };
  return (
    <>
      <Row label="Deezer" hint={tr('Rien n’est demandé à Deezer tant que c’est éteint.', 'Nothing is asked of Deezer while this is off.')}><Switch on={s.deezer} onChange={(deezer) => void setSources({ deezer })} label={tr('Actif', 'On')} /></Row>
      <Row label={tr('Votre profil public', 'Your public profile')} hint={tr('Facultatif. Sur deezer.com, ouvrez votre profil et copiez l’adresse. Vos playlists doivent être publiques.', 'Optional. On deezer.com, open your profile and copy the address. Your playlists must be public.')}><Field label={tr('Adresse du profil Deezer', 'Deezer profile address')} width={320} value={s.deezerProfile} placeholder="https://www.deezer.com/fr/profile/…" onCommit={(v) => void profile(v)} /></Row>
      <p className="hint">{tr('Deezer n’accepte plus de nouvelles applications : la connexion à un compte est impossible, et l’accès public peut fermer. L’import d’une liste CSV marchera toujours.', 'Deezer no longer accepts new applications: signing in to an account is not possible, and public access may close. Importing a CSV list will always work.')}</p>
      <Check1 id="deezer" ready={s.deezer} />
    </>
  );
}

const PORTAL: Record<'spotify' | 'soundcloud', { url: string; how: () => string; note: () => string }> = {
  spotify: {
    url: 'https://developer.spotify.com/dashboard',
    how: () => tr('Sur la page de Spotify : « Create app », un nom au choix, cochez « Web API », collez l’adresse de retour ci-dessous dans « Redirect URIs », puis enregistrez.', 'On Spotify’s page: “Create app”, any name, tick “Web API”, paste the redirect address below into “Redirect URIs”, then save.'),
    note: () => tr('Spotify demande un compte Premium. L’application vous appartient : personne d’autre n’y a accès.', 'Spotify requires a Premium account. The application is yours: nobody else has access to it.'),
  },
  soundcloud: {
    url: 'https://soundcloud.com/you/apps',
    how: () => tr('Sur la page de SoundCloud, demandez une application et collez l’adresse de retour ci-dessous dans « Redirect URI ».', 'On SoundCloud’s page, request an application and paste the redirect address below into “Redirect URI”.'),
    note: () => tr('SoundCloud examine chaque demande : la réponse peut prendre quelques jours.', 'SoundCloud reviews every request: the answer can take a few days.'),
  },
};

function Account({ id }: { id: 'spotify' | 'soundcloud' }) {
  const info = useSources().find((s) => s.id === id);
  const s = useSettings((x) => x.sources);
  const key = id === 'spotify' ? 'spotifyClient' : 'soundcloudClient';
  const client = s[key];
  const [has, reload] = useAsync(() => call<Record<string, boolean>>({ op: 'secrets' }), [client]);
  const [wait, setWait] = useState<{ job: number; url: string } | null>(null);
  const [error, setError] = useState('');
  const name = sourceName(id);
  const known = !!client && (id === 'spotify' || !!has?.['soundcloud-secret']);
  const sign = async () => {
    setError('');
    try {
      const w = await call<{ job: number; url: string }>({ op: 'sourceConnect', source: id });
      setWait(w);
      const r = await follow<{ account: string; kept: boolean }>(w.job);
      toast('success', tr(`Connecté en tant que ${r.account}`, `Connected as ${r.account}`));
      if (!r.kept) toast('warning', tr('Trousseau du système indisponible : il faudra vous reconnecter au prochain lancement.', 'System keychain unavailable: you will have to sign in again next time.'));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
    setWait(null);
  };
  const leave = async () => {
    if (await confirm(tr(`Se déconnecter de ${name} ?`, `Sign out of ${name}?`), tr('Le jeton et le nom du compte sont effacés de cet ordinateur. Vos playlists et vos fichiers restent.', 'The token and account name are erased from this computer. Your playlists and files stay.'), tr('Se déconnecter', 'Sign out'))) await run({ op: 'sourceDisconnect', source: id });
  };
  if (info?.ready) {
    return (
      <>
        <p className="linked big"><Check size={16} /> {info.account ? tr(`Connecté en tant que ${info.account}`, `Connected as ${info.account}`) : tr('Connecté', 'Connected')}</p>
        <div className="actions"><Btn tone="danger" onClick={() => void leave()}>{tr('Se déconnecter', 'Sign out')}</Btn></div>
      </>
    );
  }
  const back = info?.callback ?? '';
  return (
    <ol className="connect-steps">
      <Step n={1} title={tr(`Créez votre application ${name}, une seule fois`, `Create your ${name} application, just once`)} done={!!client}>
        <p>{PORTAL[id].how()}</p>
        <div className="line wrap"><code className="copyable">{back}</code><Btn small onClick={() => copyText(back)}><Copy size={12} /> {tr('Copier', 'Copy')}</Btn><Btn small onClick={() => void openLink(PORTAL[id].url)}><ExternalLink size={12} /> {tr(`Ouvrir la page de ${name}`, `Open ${name}’s page`)}</Btn></div>
        <small>{PORTAL[id].note()}</small>
      </Step>
      <Step n={2} title={id === 'spotify' ? tr('Collez son « Client ID »', 'Paste its “Client ID”') : tr('Collez son « Client ID » et son « Client Secret »', 'Paste its “Client ID” and “Client Secret”')} done={known}>
        <Row label="Client ID"><Field label="Client ID" width={300} value={client} onCommit={(v) => void setSources({ [key]: v })} /></Row>
        {id === 'soundcloud' && <Secret name="soundcloud-secret" label="Client Secret" onSaved={reload} />}
      </Step>
      <Step n={3} title={tr(`Connectez-vous à ${name}`, `Sign in to ${name}`)} done={false} off={!known}>
        <p>{tr('Votre navigateur s’ouvre. Votre mot de passe reste chez le service, l’application ne le voit pas.', 'Your browser opens. Your password stays with the service, the app never sees it.')}</p>
        {wait ? (
          <div className="line wrap"><i className="spin" /> <span className="grow">{tr('En attente de votre réponse dans le navigateur…', 'Waiting for your answer in the browser…')}</span><Btn small onClick={() => copyText(wait.url)}><Copy size={12} /> {tr('Copier l’adresse', 'Copy address')}</Btn><Btn small onClick={() => void run({ op: 'jobCancel', id: wait.job })}>{tr('Annuler', 'Cancel')}</Btn></div>
        ) : <Btn className="primary" disabled={!known} onClick={() => void sign()}>{tr('Se connecter', 'Sign in')}</Btn>}
        {error && <p className="bad-text" role="alert">{error}</p>}
      </Step>
    </ol>
  );
}

const HEADS: Record<SourceId, () => string> = {
  server: () => tr('Votre serveur de musique', 'Your music server'),
  webdav: () => tr('Un dossier en ligne', 'An online folder'),
  spotify: () => 'Spotify',
  deezer: () => 'Deezer',
  soundcloud: () => 'SoundCloud',
};

export function Connect({ id }: { id: SourceId }) {
  const cap = capability(id === 'server' || id === 'webdav' ? 'full' : id === 'deezer' ? 'listsAndClips' : 'lists');
  return (
    <Modal title={HEADS[id]()} wide>
      <p className="lead"><span className={cx('chip', (id === 'server' || id === 'webdav') && 'good')}>{cap.label}</span> {cap.text}</p>
      {id === 'server' ? <ServerForm /> : id === 'webdav' ? <DavForm /> : id === 'deezer' ? <DeezerForm /> : <Account id={id} />}
    </Modal>
  );
}

/** Page Bibliothèque des réglages : l'état de chaque source, et la place accordée aux morceaux lus en ligne. */
export function SourcesSection() {
  const all = useSources();
  const mb = useSettings((s) => s.sources.cacheMb);
  return (
    <>
      <h3>{tr('Sources musicales', 'Music sources')}</h3>
      {all.map((s) => (
        <Row key={s.id} label={HEADS[s.id]()} hint={capability(s.capability).label}>
          <span className="grow">{s.ready ? (s.account ? tr(`Connecté en tant que ${s.account}`, `Connected as ${s.account}`) : tr('Prêt', 'Ready')) : ''}</span>
          <Btn small onClick={() => openModal('source', <Connect id={s.id} />)}>{s.ready ? tr('Régler', 'Set up') : tr('Relier', 'Connect')}</Btn>
        </Row>
      ))}
      <Row label={tr('Morceaux lus en ligne', 'Tracks played online')} hint={tr('Gardés pour rejouer sans attendre, les plus anciens sont effacés.', 'Kept so they replay without waiting, oldest ones are erased.')}>
        <Field type="number" min={1} max={1000} width={80} label={tr('Place en Go', 'Space in GB')} value={Math.round(mb / 1024)} onCommit={(v) => {
          const n = Math.round(Number(v));
          if (Number.isFinite(n)) void setSources({ cacheMb: Math.min(1000, Math.max(1, n)) * 1024 }).catch(fail);
        }} /> {tr('Go', 'GB')}
      </Row>
    </>
  );
}
