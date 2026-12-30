import { ChevronLeft, FileUp, MoreHorizontal, RefreshCw, Speaker } from 'lucide-react';
import { useCallback, useState } from 'react';
import { emptyProfile, profileOf, soundCard } from '../lib/controllers';
import { useAsync } from '../lib/hooks';
import { num, tr } from '../lib/i18n';
import { confirm, fail, menuUnder, pick, prompt, toast, type MenuItem } from '../lib/overlay';
import { storeProfile } from '../lib/plug';
import { appState, catalog, patchSettings, run, useApp, useSettings } from '../lib/store';
import { call } from '../lib/transport';
import type { DeviceInfo, HwDevice, Mk2Config, Profile } from '../lib/types';
import { Btn, Empty, Field, Row, Seg, Switch } from '../ui/controls';
import { openBench } from './Bench';
import { openWizard } from './Console';
import { Guide } from './Guide';
import { ProfileEditor, TAKEOVER } from './Mapping';

type View = { at: 'list' } | { at: 'edit'; name: string } | { at: 'guide'; name: string; device: HwDevice };

const unique = (name: string) => {
  const used = new Set(appState().settings.profiles.map((p) => p.name));
  let n = name;
  for (let i = 2; used.has(n); i++) n = `${name} (${i})`;
  return n;
};

/** Contrôleurs branchés, réglages enregistrés et modèles reconnus. */
export function ControllersPage() {
  const [view, setView] = useState<View>({ at: 'list' });
  const profiles = useSettings((s) => s.profiles);
  const save = useCallback((p: Profile) => void storeProfile(p), []);
  const back = () => setView({ at: 'list' });

  if (view.at !== 'list') {
    const p = profiles.find((x) => x.name === view.name);
    if (view.at === 'guide') {
      const name = view.name;
      return <Guide key={name} device={view.device} profile={p ?? { ...emptyProfile(view.device), name }} onSave={save} onClose={(all) => setView(all ? { at: 'edit', name } : { at: 'list' })} />;
    }
    if (p) {
      return (
        <>
          <div className="line"><Btn small onClick={back}><ChevronLeft size={13} /> {tr('Contrôleurs', 'Controllers')}</Btn><h2 className="grow">{p.name}</h2></div>
          <ProfileEditor profile={p} onSave={save} />
        </>
      );
    }
  }
  return <List open={setView} />;
}

function List({ open }: { open: (v: View) => void }) {
  const profiles = useSettings((s) => s.profiles);
  const devices = useApp((a) => a.hardware.devices);
  const [help, setHelp] = useState(false);
  const [cards] = useAsync(() => call<DeviceInfo[]>({ op: 'audioDevices' }), [devices.length]);

  const guide = (device: HwDevice, p: Profile) => open({ at: 'guide', name: p.name, device });
  const setup = (d: HwDevice) => guide(d, profileOf(d, profiles) ?? { ...emptyProfile(d), name: unique(d.name) });
  /** Copie un profil fourni pour pouvoir le modifier, sans toucher à l'original. */
  const customize = async (d: HwDevice) => {
    try {
      const given = await call<Profile | null>({ op: 'hwProfile', name: d.profile ?? '' });
      const p = { ...(given ?? emptyProfile(d)), name: unique(given?.name ?? d.name) };
      await storeProfile(p);
      open({ at: 'edit', name: p.name });
    } catch (e) {
      fail(e);
    }
  };
  const read = async (d?: HwDevice) => {
    const [path] = await pick({ title: tr('Profil OpenDeck ou Mixxx', 'OpenDeck or Mixxx mapping'), exts: ['xml', 'json'] });
    if (!path) return;
    try {
      const r = await call<{ profile: Profile; skipped: number }>({ op: 'profileRead', path });
      // Sans contrôleur désigné, un seul appareil à configurer lève le doute.
      const waiting = devices.filter((x) => x.connected && x.support === 'none');
      const to = d ?? (waiting.length === 1 && !devices.some((x) => profileOf(x, [r.profile])) ? waiting[0] : undefined);
      const p = { ...r.profile, ...(to ? { ...(to.usb ? { usb: to.usb } : { ports: [to.name] }) } : {}), name: unique(r.profile.name || to?.name || tr('Profil importé', 'Imported profile')) };
      await storeProfile(p);
      toast(r.skipped ? 'info' : 'success', r.skipped
        ? tr(`${p.bindings.length} commandes reprises. ${r.skipped} autres dépendent d’un script propre à Mixxx : l’assistant peut les compléter.`, `${p.bindings.length} controls imported. ${r.skipped} more rely on a Mixxx-only script: the assistant can fill them in.`)
        : tr(`${p.bindings.length} commandes reprises`, `${p.bindings.length} controls imported`));
      open({ at: 'edit', name: p.name });
    } catch (e) {
      fail(e);
    }
  };
  const more = (el: HTMLElement, p: Profile, d?: HwDevice) => menuUnder(el, [
    { label: tr('Voir et corriger chaque commande', 'View and fix each control'), run: () => open({ at: 'edit', name: p.name }) },
    ...(d ? [{ label: tr('Tout reprendre depuis le début', 'Start over'), run: () => void confirm(tr('Tout reprendre ?', 'Start over?'), tr('Les commandes déjà associées seront oubliées.', 'Controls already mapped will be forgotten.'), tr('Tout reprendre', 'Start over')).then(async (ok) => {
      if (!ok) return;
      const q = { ...p, shift: null, bindings: [], leds: [], script: null };
      await storeProfile(q);
      guide(d, q);
    }) }] : []),
    { label: tr('Renommer', 'Rename'), run: () => void prompt(tr('Nom', 'Name'), p.name).then((name) => {
      if (name && name !== p.name) void patchSettings({ profiles: appState().settings.profiles.map((x) => (x.name === p.name ? { ...x, name: unique(name) } : x)) });
    }) },
    { label: tr('Copier pour le partager', 'Copy to share'), run: () => void navigator.clipboard.writeText(JSON.stringify(p, null, 2)).then(() => toast('success', tr('Réglage copié : collez-le dans un fichier .json', 'Mapping copied: paste it into a .json file'))) },
    { sep: true, label: '' },
    { label: tr('Supprimer', 'Delete'), danger: true, run: () => void confirm(tr('Supprimer ce réglage ?', 'Delete this mapping?'), p.name, tr('Supprimer', 'Delete')).then((ok) => {
      if (ok) void patchSettings({ profiles: appState().settings.profiles.filter((x) => x.name !== p.name) });
    }) },
  ] satisfies MenuItem[]);

  const plugged = devices.filter((d) => d.connected || d.problem);
  const away = profiles.filter((p) => !plugged.some((d) => d.support === 'user' && profileOf(d, profiles) === p));
  const driver = plugged.find((d) => d.connected && d.support === 'driver');
  const models = catalog().controllers;

  return (
    <>
      <p className="lead">{tr('Branchez votre contrôleur en USB. S’il est connu, il marche tout de suite. Sinon, l’assistant vous demande de bouger chaque commande, une par une.', 'Plug your controller in over USB. If it is known, it works right away. If not, the assistant asks you to move each control, one by one.')}</p>
      {!catalog().hardware && <p className="result">{tr('Cette version a été compilée sans accès aux contrôleurs : seul le contrôleur virtuel répond.', 'This build has no controller access: only the virtual controller responds.')}</p>}
      <div className="ctl-list" data-testid="controllers">
        {plugged.map((d) => {
          const own = d.support === 'user' ? profileOf(d, profiles) : undefined;
          const card = d.transport === 'simulator' ? null : soundCard(d.name, cards ?? []);
          return (
            <section className="ctl-card" key={`${d.name}${d.transport}${d.usb ?? ''}`} data-state={d.problem ? 'bad' : d.support}>
              <div className="line">
                <span className="grow">
                  <b>{d.name}</b>
                  <small>{d.problem ?? {
                    none: tr('Pas encore configuré', 'Not set up yet'),
                    user: tr(`Votre réglage, ${num(own?.bindings.length ?? 0)} commandes`, `Your mapping, ${num(own?.bindings.length ?? 0)} controls`),
                    builtin: tr('Reconnu, prêt à jouer', 'Recognised, ready to play'),
                    driver: d.transport === 'simulator' ? tr('Pour essayer sans matériel', 'To try without hardware') : tr('Reconnu, prêt à jouer', 'Recognised, ready to play'),
                  }[d.support]}</small>
                </span>
                {d.support === 'none' && <Btn className="primary" onClick={() => setup(d)}>{tr('Configurer', 'Set up')}</Btn>}
                {d.support === 'none' && <Btn onClick={() => void read(d)}>{tr('Depuis un fichier', 'From a file')}</Btn>}
                {own && <Btn onClick={() => setup(d)}>{own.bindings.length ? tr('Compléter', 'Complete') : tr('Configurer', 'Set up')}</Btn>}
                {own && <button type="button" className="icon" aria-label={tr('Autres actions', 'More actions')} onClick={(e) => more(e.currentTarget, own, d)}><MoreHorizontal size={16} /></button>}
                {d.connected && (d.support === 'builtin' || d.support === 'user') && <Btn onClick={() => openBench(d.name)}>{tr('Tester et corriger', 'Test and fix')}</Btn>}
                {d.support === 'builtin' && <Btn onClick={() => void customize(d)}>{tr('Personnaliser', 'Customise')}</Btn>}
                {d.support === 'driver' && <Btn onClick={openWizard}>{tr('Tester et calibrer', 'Test and calibrate')}</Btn>}
                {d.support === 'driver' && d.transport !== 'hid' && <Btn onClick={() => setup(d)}>{tr('Faire mon réglage', 'Make my own mapping')}</Btn>}
              </div>
              {card && <SoundCard card={card} />}
            </section>
          );
        })}
        {!plugged.length && <Empty title={tr('Aucun contrôleur branché', 'No controller connected')}><p>{tr('Il apparaîtra ici de lui-même.', 'It will show up here by itself.')}</p></Empty>}
      </div>
      <div className="line wrap">
        <Btn small onClick={() => void run({ op: 'hwRescan' })}><RefreshCw size={12} /> {tr('Rechercher', 'Rescan')}</Btn>
        <Btn small aria-expanded={help} onClick={() => setHelp(!help)}>{tr('Mon contrôleur n’apparaît pas', 'My controller does not show up')}</Btn>
        <Btn small onClick={() => void read()}><FileUp size={12} /> {tr('Importer un réglage (OpenDeck, Mixxx)', 'Import a mapping (OpenDeck, Mixxx)')}</Btn>
      </div>
      {help && <Missing known={profiles} onPick={(d) => {
        const p = profileOf(d, profiles) ?? { ...emptyProfile(d), name: unique(d.name) };
        // L'appareil n'est ouvert qu'une fois désigné ici : le profil, même vide, sert d'accord.
        void storeProfile(p).then(() => guide(d, p));
      }} />}
      {away.length > 0 && <h3>{tr('Autres réglages enregistrés', 'Other saved mappings')}</h3>}
      {away.map((p) => <div className="device" key={p.name}><span className="grow">{p.name}<small>{tr(`${num(p.bindings.length)} commandes, contrôleur débranché`, `${num(p.bindings.length)} controls, controller unplugged`)}</small></span><button type="button" className="icon" aria-label={tr(`Actions sur ${p.name}`, `Actions on ${p.name}`)} onClick={(e) => more(e.currentTarget, p)}><MoreHorizontal size={16} /></button></div>)}
      <Behaviour />
      {driver && <Tuning name={driver.name} />}
      <h3>{tr('Reconnus dès le branchement', 'Recognised as soon as you plug them in')}</h3>
      <div className="ctl-models">{[...new Set(models.map((m) => m.maker))].map((maker) => <div key={maker}><b>{maker}</b><span>{models.filter((m) => m.maker === maker).map((m) => m.name).join(', ')}</span></div>)}</div>
      <p className="hint">{tr('Tous les autres se configurent avec l’assistant : MIDI, ou USB sans MIDI.', 'All others are set up with the assistant: MIDI, or USB without MIDI.')}</p>
    </>
  );
}

/** Carte son intégrée : salle sur les sorties 1-2, casque sur 3-4, comme sur la façade de presque tous les contrôleurs. */
function SoundCard({ card }: { card: DeviceInfo }) {
  const now = useSettings((s) => s.audio.output);
  // Les sorties d'un pilote ASIO se découvrent à l'ouverture : la répartition habituelle convient aussi à une paire seule.
  const four = !card.known || card.outputs >= 4;
  return (
    <div className="line ctl-sound">
      <Speaker size={14} />
      <span className="grow">{tr('Carte son intégrée', 'Built-in sound card')}<small>{card.host} · {four ? tr('salle sur 1-2, casque sur 3-4', 'room on 1-2, headphones on 3-4') : tr(`${card.outputs} sorties`, `${card.outputs} outputs`)}</small></span>
      {now === card.id ? <span className="chip">{tr('utilisée', 'in use')}</span> : <Btn small onClick={() => void patchSettings({
        audio: { output: card.id, phones: null },
        ...(four ? { mixer: { outputs: [{ kind: 'master' }, { kind: 'phones' }] } } : {}),
      })}>{tr('Utiliser cette carte son', 'Use this sound card')}</Btn>}
    </div>
  );
}

/** Pistes quand rien n'apparaît, puis choix de l'appareil USB pour les modèles sans MIDI. */
function Missing({ known, onPick }: { known: Profile[]; onPick: (d: HwDevice) => void }) {
  const [list, setList] = useState<{ usb: string; name: string }[] | null>(null);
  const [busy, setBusy] = useState(false);
  const win = navigator.userAgent.includes('Windows');
  const mac = navigator.userAgent.includes('Mac');
  const look = () => {
    setBusy(true);
    call<{ usb: string; name: string }[]>({ op: 'hwUsb' }).then(setList).catch(fail).finally(() => setBusy(false));
  };
  return (
    <div className="guide ctl-help">
      <p>{tr('Branchez-le directement sur l’ordinateur, sans multiprise USB, et allumez-le s’il a une alimentation.', 'Plug it straight into the computer, without a USB hub, and switch it on if it has a power supply.')}</p>
      {win && <p>{tr('Installez le pilote Windows depuis le site du fabricant, puis redémarrez. C’est lui aussi qui apporte la carte son ASIO du contrôleur.', 'Install the Windows driver from the manufacturer’s website, then restart. It also brings the controller’s ASIO sound card.')}</p>}
      {mac && <p>{tr('Installez le pilote macOS du fabricant s’il en propose un, puis redémarrez.', 'Install the manufacturer’s macOS driver if there is one, then restart.')}</p>}
      <p>{tr('Fermez les autres logiciels DJ : ils peuvent garder le contrôleur pour eux.', 'Close other DJ software: it may be holding on to the controller.')}</p>
      <p>{tr('Certains modèles n’utilisent pas le MIDI. Cherchez-les parmi les appareils USB, puis choisissez le vôtre.', 'Some models do not use MIDI. Look for them among USB devices, then pick yours.')}</p>
      <div className="line"><Btn small disabled={busy} onClick={look}>{busy && <span className="spin" />} {tr('Chercher parmi les appareils USB', 'Look among USB devices')}</Btn></div>
      {list?.map((d) => <div className="device" key={d.usb}><span className="grow">{d.name}<small>{d.usb}</small></span><Btn small onClick={() => onPick({ name: d.name, usb: d.usb, transport: 'hid', connected: true, profile: null, problem: null, support: 'none' })}>{known.some((p) => p.usb === d.usb) ? tr('Compléter', 'Complete') : tr('C’est lui', 'That’s it')}</Btn></div>)}
      {list?.length === 0 && <p>{tr('Aucun appareil de ce type. Claviers, souris et clés de sécurité ne sont jamais lus.', 'No such device. Keyboards, mice and security keys are never read.')}</p>}
    </div>
  );
}

/** Réglages communs à tous les contrôleurs. */
function Behaviour() {
  const c = useSettings((s) => s.controllers);
  const set = (p: Partial<typeof c>) => void patchSettings({ controllers: p });
  const hints = {
    jump: tr('Le réglage suit tout de suite la position du fader. Rien ne se bloque jamais.', 'The setting follows the fader at once. Nothing ever gets stuck.'),
    cross: tr('Le fader n’agit qu’après être passé par la valeur affichée : aucun saut de son.', 'The fader only acts once it has passed the displayed value: no jump in sound.'),
    relative: tr('Le mouvement du fader s’ajoute à la valeur affichée.', 'Fader movement is added to the displayed value.'),
  };
  return (
    <>
      <h3>{tr('Comportement', 'Behaviour')}</h3>
      <Row label={tr('Reprise des faders', 'Fader takeover')} hint={hints[c.takeover]}><Seg label={tr('Reprise des faders', 'Fader takeover')} value={c.takeover} options={TAKEOVER()} onChange={(takeover) => set({ takeover })} /></Row>
      <Row label={tr('Guide de calage', 'Beatmatch guide')} hint={tr('Flèches pour régler le tempo et le plateau, à l’écran et sur le contrôleur.', 'Arrows for tempo and platter, on screen and on the controller.')}><Switch on={c.guide} onChange={(guide) => set({ guide })} label={tr('Actif', 'On')} /></Row>
      <Row label={tr('Ignorer les appuis en double', 'Ignore double presses')} hint={tr('En millisecondes. Certains contrôleurs envoient deux fois le même appui. 0 : aucun filtre.', 'In milliseconds. Some controllers send the same press twice. 0: no filter.')}><Field type="number" min={0} max={100} width={90} label={tr('Ignorer les appuis en double', 'Ignore double presses')} value={c.doubleMs} onCommit={(v) => Number(v) >= 0 && set({ doubleMs: Math.min(100, Math.round(Number(v))) })} /></Row>
    </>
  );
}

/** Réglage fin des contrôleurs qui ont un pilote dédié. */
function Tuning({ name }: { name: string }) {
  const m = useSettings((s) => s.mk2);
  const set = (p: Partial<Mk2Config>) => void patchSettings({ mk2: p });
  const n = (k: keyof Mk2Config, label: string, hint: string, min: number, max: number, step = 1) => (
    <Row label={label} hint={hint}><Field type="number" min={min} max={max} step={step} width={90} label={label} value={m[k] as number} onCommit={(v) => {
      const x = Number(v.replace(',', '.'));
      if (Number.isFinite(x)) set({ [k]: Math.min(max, Math.max(min, x)) });
    }} /></Row>
  );
  return (
    <details className="tuning">
      <summary>{tr(`Réglage fin de ${name}`, `Fine tuning for ${name}`)}</summary>
      {n('jogTicks', tr('Crans par tour de jog', 'Jog ticks per turn'), tr('Mesuré par le test', 'Measured by the test'), 8, 4096)}
      {n('jogSensitivity', tr('Sensibilité des jogs', 'Jog sensitivity'), '0,1 – 10', 0.1, 10, 0.1)}
      {n('jogInertia', tr('Inertie des jogs', 'Jog inertia'), tr('0 = aucune', '0 = none'), 0, 1, 0.05)}
      {n('scratchReleaseMs', tr('Fin du scratch', 'Scratch release'), tr('Millisecondes sans mouvement', 'Milliseconds without movement'), 10, 1000)}
      {n('pitchTicks', tr('Crans par tour de pitch', 'Pitch ticks per turn'), tr('Mesuré par le test', 'Measured by the test'), 4, 4096)}
      {n('beatJump', tr('Saut Précédent / Suivant', 'Previous / Next jump'), tr('En temps', 'In beats'), 1, 64)}
      {n('autoLoop', tr('Boucle automatique', 'Auto loop'), tr('En temps', 'In beats'), 0.25, 64, 0.25)}
      {n('longPressMs', tr('Appui long', 'Long press'), tr('Millisecondes', 'Milliseconds'), 200, 2000)}
      <Row label="Crossfader"><Switch on={m.crossfaderReverse} onChange={(crossfaderReverse) => set({ crossfaderReverse })} label={tr('Inversé (hamster)', 'Reversed (hamster)')} /></Row>
    </details>
  );
}
