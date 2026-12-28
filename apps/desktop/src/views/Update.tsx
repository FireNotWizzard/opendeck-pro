import { useEffect } from 'react';
import { num, tr } from '../lib/i18n';
import { usePrefs } from '../lib/prefs';
import { native } from '../lib/transport';
import { allowUpdates, checkUpdate, hideUpdate, installUpdate, parseNotes, startUpdates, useUpdate } from '../lib/update';
import { Btn, Row, Switch } from '../ui/controls';
import './Update.css';

function Consent() {
  return (
    <aside className="update" aria-label={tr('Mises à jour', 'Updates')}>
      <h2>{tr('Être prévenu des nouvelles versions ?', 'Get notified about new versions?')}</h2>
      <p>{tr('À chaque démarrage, OpenDeck Pro demandera à GitHub s’il existe une version plus récente. Rien d’autre n’est envoyé.', 'At every start, OpenDeck Pro will ask GitHub whether a newer version exists. Nothing else is sent.')}</p>
      <div className="actions">
        <Btn onClick={() => allowUpdates(false)}>{tr('Non', 'No')}</Btn>
        <Btn className="primary" onClick={() => allowUpdates(true)}>{tr('Oui, me prévenir', 'Yes, notify me')}</Btn>
      </div>
    </aside>
  );
}

function Offer() {
  const { step, release, progress } = useUpdate();
  if (!release) return null;
  const v = release.version;
  const busy = step === 'download' || step === 'install';
  const notes = parseNotes(release.notes);
  return (
    <aside className="update" aria-label={tr('Mise à jour', 'Update')} aria-busy={busy}>
      <h2>{step === 'ready' ? tr(`Version ${v} prête à installer`, `Version ${v} ready to install`) : busy ? tr(`Mise à jour vers la version ${v}`, `Updating to version ${v}`) : tr(`Version ${v} disponible`, `Version ${v} available`)}</h2>
      <p role="status">{step === 'ready'
        ? tr('La musique joue ou un enregistrement est en cours. Arrêtez-les, puis installez.', 'Music is playing or a recording is running. Stop them, then install.')
        : step === 'install'
          ? tr('Installation en cours. L’application va redémarrer.', 'Installing. The application will restart.')
          : step === 'download'
            ? tr(`Téléchargement : ${num(progress * 100)} %`, `Downloading: ${num(progress * 100)}%`)
            : tr('L’application redémarrera toute seule. Vos morceaux et vos réglages ne changent pas.', 'The application will restart by itself. Your tracks and settings stay the same.')}</p>
      {busy && <div className="update-bar" data-wait={step === 'install' || undefined}><i style={{ transform: `scaleX(${step === 'install' ? 1 : progress})` }} /></div>}
      {!busy && notes.length > 0 && (
        <details>
          <summary>{tr('Nouveautés', 'What’s new')}</summary>
          <div className="update-notes">{notes.map((n, i) => <section key={i}>{n.title && <h3>{n.title}</h3>}<ul>{n.items.map((t, k) => <li key={k}>{t}</li>)}</ul></section>)}</div>
        </details>
      )}
      {!busy && (
        <div className="actions">
          <Btn onClick={hideUpdate}>{tr('Plus tard', 'Later')}</Btn>
          <Btn className="primary" onClick={() => void installUpdate()}>{step === 'ready' ? tr('Installer et redémarrer', 'Install and restart') : tr('Mettre à jour', 'Update')}</Btn>
        </div>
      )}
    </aside>
  );
}

/** Message de mise à jour, posé par-dessus l'interface sans la décaler. Vide dans un navigateur. */
export function UpdateNotice() {
  const allowed = usePrefs((p) => p.updates);
  const welcomed = usePrefs((p) => p.welcomed);
  const { step, hidden } = useUpdate();
  useEffect(startUpdates, []);
  if (!native) return null;
  if (step !== 'idle' && step !== 'checking') return hidden ? null : <Offer />;
  return allowed === 'ask' && welcomed ? <Consent /> : null;
}

/** Ligne de la page « À propos » des réglages. */
export function UpdateSettings() {
  const allowed = usePrefs((p) => p.updates);
  const checking = useUpdate((u) => u.step === 'checking');
  if (!native) return null;
  return (
    <Row label={tr('Mises à jour', 'Updates')} hint={tr('La recherche interroge GitHub, sans rien envoyer d’autre.', 'Checking asks GitHub and sends nothing else.')}>
      <Switch on={allowed === 'on'} onChange={allowUpdates} label={tr('Chercher au démarrage', 'Check at startup')} />
      <Btn small disabled={checking} onClick={() => void checkUpdate(true)}>{checking ? tr('Recherche…', 'Checking…') : tr('Chercher maintenant', 'Check now')}</Btn>
    </Row>
  );
}
