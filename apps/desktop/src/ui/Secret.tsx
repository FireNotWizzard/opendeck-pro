import { useState } from 'react';
import { useAsync } from '../lib/hooks';
import { tr } from '../lib/i18n';
import { fail, toast } from '../lib/overlay';
import { call } from '../lib/transport';
import { Btn, Row } from './controls';

/** Saisie d'un secret : jamais relu, seulement remplacé ou effacé. */
export function Secret({ name, label, onSaved }: { name: 'broadcast' | 'cloud' | 'cloud-secret-key' | 'cloud-passphrase' | 'server' | 'dav' | 'soundcloud-secret'; label: string; onSaved?: () => void }) {
  const [set, reload] = useAsync(() => call<Record<string, boolean>>({ op: 'secrets' }), []);
  const [v, setV] = useState('');
  const save = (value: string) => call<boolean>({ op: 'secretSet', name, value }).then((kept) => {
    setV('');
    reload();
    onSaved?.();
    if (!kept) toast('warning', tr('Trousseau du système indisponible : le mot de passe sera oublié à la fermeture.', 'System keychain unavailable: the password will be forgotten on exit.'));
  }).catch(fail);
  return (
    <Row label={label} hint={tr('Gardé dans le trousseau du système', 'Kept in the system keychain')}>
      <input className="field" type="password" autoComplete="off" aria-label={label} placeholder={set?.[name] ? '••••••••' : ''} value={v} onChange={(e) => setV(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && v && void save(v)} />
      <Btn small disabled={!v} onClick={() => void save(v)}>{tr('Enregistrer', 'Save')}</Btn>
      {set?.[name] && <Btn small onClick={() => void save('')}>{tr('Effacer', 'Clear')}</Btn>}
    </Row>
  );
}
