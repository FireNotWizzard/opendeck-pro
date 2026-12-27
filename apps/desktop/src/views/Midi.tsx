import { Plus, Trash2 } from 'lucide-react';
import { useEffect, useState } from 'react';
import { num, tr } from '../lib/i18n';
import { confirm, fail, menuUnder, prompt, toast, type MenuItem } from '../lib/overlay';
import { onEvent, patchSettings, run, useApp, useSettings } from '../lib/store';
import { call } from '../lib/transport';
import type { Binding, CurveKind, MidiSource, Profile } from '../lib/types';
import { Btn, Empty, Field, Select, Switch } from '../ui/controls';
import { STEMS } from './Stage';

type Act = { action: string } & Pick<Binding, 'deck' | 'index' | 'slot' | 'band' | 'stem' | 'beats'>;
type Need = 'button' | 'absolute' | 'relative' | 'any';
interface Entry { a: Act; label: string; need: Need }

/** Tout ce qu'un contrôle peut piloter, avec son nom. */
export function catalogue(): { group: string; items: Entry[] }[] {
  const bands = [tr('grave', 'low'), tr('médium', 'mid'), tr('aigu', 'high')];
  const deck = (d: number): Entry[] => {
    const e = (action: string, label: string, need: Need = 'button', x: Omit<Act, 'action'> = {}): Entry => ({ a: { action, deck: d, ...x }, label, need });
    return [
      e('play', tr('Lecture / pause', 'Play / pause')), e('cue', 'CUE'), e('sync', 'Sync'), e('leader', tr('Deck maître', 'Set leader')), e('load', tr('Charger la sélection', 'Load selection')), e('eject', tr('Éjecter', 'Eject')),
      e('fader', 'Volume', 'absolute'), e('trim', 'Gain', 'absolute'), ...bands.map((b, band) => e('eq', tr(`Égaliseur ${b}`, `EQ ${b}`), 'absolute', { band })), ...bands.map((b, band) => e('eqKill', tr(`Coupure ${b}`, `Kill ${b}`), 'button', { band })),
      e('filter', tr('Filtre', 'Filter'), 'absolute'), e('pfl', tr('Écoute au casque', 'Headphone cue')),
      e('tempo', 'Tempo', 'any'), e('tempoReset', tr('Tempo d’origine', 'Reset tempo')), e('bendUp', tr('Accélérer (tenir)', 'Bend up (hold)')), e('bendDown', tr('Ralentir (tenir)', 'Bend down (hold)')),
      e('jog', tr('Jog : rattraper', 'Jog: nudge'), 'relative'), e('scratch', tr('Jog : scratch', 'Jog: scratch'), 'relative'), e('scratchTouch', tr('Plateau touché', 'Platter touched')), e('scratchMode', tr('Mode vinyle', 'Vinyl mode')),
      ...Array.from({ length: 8 }, (_, index) => e('hotcue', `Hot cue ${index + 1}`, 'button', { index })), ...Array.from({ length: 8 }, (_, index) => e('hotcueClear', tr(`Effacer hot cue ${index + 1}`, `Clear hot cue ${index + 1}`), 'button', { index })),
      ...[1, 2, 4, 8, 16].map((beats) => e('loopAuto', tr(`Boucle de ${beats} temps`, `${beats}-beat loop`), 'button', { beats })),
      e('loopIn', tr('Début de boucle', 'Loop in')), e('loopOut', tr('Fin de boucle', 'Loop out')), e('loopToggle', tr('Activer la boucle', 'Toggle loop')), e('loopHalve', tr('Boucle / 2', 'Loop / 2')), e('loopDouble', tr('Boucle x 2', 'Loop x 2')),
      ...[0.125, 0.25, 0.5, 1].map((beats) => e('roll', `Roll 1/${1 / beats}`, 'button', { beats })), ...Array.from({ length: 8 }, (_, index) => e('slicer', `Slicer ${index + 1}`, 'button', { index })),
      ...[-16, -4, -1, 1, 4, 16].map((beats) => e('beatJump', tr(`Saut ${beats > 0 ? '+' : ''}${beats} temps`, `Jump ${beats > 0 ? '+' : ''}${beats} beats`), 'button', { beats })),
      e('keylock', tr('Verrouiller la tonalité', 'Key lock')), e('quantize', tr('Quantification', 'Quantize')), e('slip', 'Slip'), e('reverse', tr('Lecture inversée', 'Reverse')), e('censor', tr('Censure (tenir)', 'Censor (hold)')), e('toStart', tr('Retour au début', 'To start')),
      ...[0, 1, 2].flatMap((slot) => [e('fxToggle', tr(`Effet ${slot + 1} : marche`, `Effect ${slot + 1}: on`), 'button', { slot }), e('fxWet', tr(`Effet ${slot + 1} : dosage`, `Effect ${slot + 1}: mix`), 'absolute', { slot })]),
      ...STEMS().flatMap((n, stem) => [e('stemMute', tr(`Couper ${n}`, `Mute ${n}`), 'button', { stem }), e('stemGain', tr(`Niveau ${n}`, `${n} level`), 'absolute', { stem })]),
    ];
  };
  const g = (action: string, label: string, need: Need = 'button', x: Omit<Act, 'action'> = {}): Entry => ({ a: { action, ...x }, label, need });
  return [
    ...[0, 1, 2, 3].map((d) => ({ group: `Deck ${d + 1}`, items: deck(d) })),
    { group: tr('Mixage', 'Mixer'), items: [
      g('crossfader', 'Crossfader', 'absolute'), g('crossfaderReverse', tr('Crossfader inversé', 'Crossfader reverse')), g('masterGain', 'Master', 'absolute'), g('boothGain', tr('Retour cabine', 'Booth'), 'absolute'), g('phonesGain', tr('Volume casque', 'Headphone level'), 'absolute'), g('phonesMix', tr('Mélange casque', 'Headphone mix'), 'absolute'),
      g('splitCue', 'Split cue'), g('mic', tr('Micro', 'Mic')), g('talkover', 'Talkover'), g('record', tr('Enregistrer', 'Record')), g('automix', 'Automix'), g('pattern', tr('Motif rythmique', 'Drum pattern')), ...Array.from({ length: 16 }, (_, slot) => g('sampler', `Sample ${slot + 1}`, 'button', { slot })),
    ] },
    { group: tr('Bibliothèque', 'Library'), items: [g('browseY', tr('Défiler dans la liste', 'Scroll list'), 'any'), g('browseUp', tr('Ligne précédente', 'Previous row')), g('browseDown', tr('Ligne suivante', 'Next row')), g('browseX', tr('Changer de panneau', 'Switch pane'), 'any'), g('browseEnter', tr('Ouvrir ou charger', 'Open or load'))] },
  ];
}
const same = (a: Act, b: Act) => (['action', 'deck', 'index', 'slot', 'band', 'stem', 'beats'] as const).every((k) => a[k] === b[k]);
function labelOf(b: Act): string {
  for (const g of catalogue()) for (const e of g.items) if (same(e.a, b)) return g.group.startsWith('Deck') ? `${g.group} · ${e.label}` : e.label;
  return b.action;
}
const sourceName = (s: MidiSource) => (s.type === 'pitchBend' ? `Pitch bend, ${tr('canal', 'channel')} ${s.channel + 1}` : `${s.type === 'note' ? 'Note' : s.type === 'cc' ? 'CC' : 'CC 14 bits'} ${s.number}, ${tr('canal', 'channel')} ${s.channel + 1}`);
const fits = (need: Need, kind: string) => need === 'any' || need === kind;
const strip = (a: Act): Act => Object.fromEntries(Object.entries(a).filter(([, v]) => v !== undefined)) as Act;

/** MIDI Learn : on choisit la fonction, on bouge la commande, c'est appris. */
export function MidiPage() {
  const profiles = useSettings((s) => s.profiles);
  const devices = useApp((a) => a.hardware.devices);
  const [at, setAt] = useState(0);
  const p = profiles[at] ?? profiles[0];
  const [target, setTarget] = useState<Entry | 'shift' | null>(null);
  const save = (next: Profile[]) => patchSettings({ profiles: next });
  const put = (f: (x: Profile) => Profile) => p && void save(profiles.map((x) => (x === p ? f(x) : x)));

  useEffect(() => {
    if (!target) return;
    void run({ op: 'hwLearn', on: true });
    const off = onEvent('learned', (e) => {
      if (!p) return;
      if (target === 'shift') put((x) => ({ ...x, shift: e.source }));
      else {
        const kind = e.kind;
        if (!fits(target.need, kind.type)) {
          toast('warning', target.need === 'button' ? tr('Cette fonction attend un bouton.', 'This function needs a button.') : tr('Cette fonction attend un potentiomètre, un fader ou un encodeur adapté.', 'This function needs a matching knob, fader or encoder.'));
          return;
        }
        put((x) => ({ ...x, bindings: [...x.bindings.filter((b) => !same(b, target.a) && JSON.stringify([b.source, b.shift]) !== JSON.stringify([e.source, undefined])), { source: e.source, kind, ...strip(target.a) }] }));
        toast('success', `${sourceName(e.source)} : ${target.label}`);
      }
      setTarget(null);
    });
    return () => {
      off();
      void run({ op: 'hwLearn', on: false });
    };
    // Une écoute par fonction choisie ; le profil courant est relu à chaque changement.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [target, p]);

  const create = async () => {
    const name = await prompt(tr('Nom du profil', 'Profile name'), devices.find((d) => d.transport.toLowerCase() === 'midi')?.name ?? '');
    if (!name) return;
    const port = await prompt(tr('Nom du port MIDI, ou une partie', 'MIDI port name, or part of it'), name);
    if (!port) return;
    await save([...profiles, { name, ports: [port], shift: null, bindings: [], leds: [], script: null }]);
    setAt(profiles.length);
  };
  const paste = async () => {
    const json = await prompt(tr('Coller un profil JSON', 'Paste a JSON profile'), '', { multiline: true });
    if (!json) return;
    call<Profile>({ op: 'profileCheck', json }).then((x) => save([...profiles, x])).catch(fail);
  };
  const choose = (el: HTMLElement) => menuUnder(el, catalogue().map((g): MenuItem => ({ label: g.group, items: g.items.map((e) => ({ label: e.label, checked: !!p?.bindings.some((b) => same(b, e.a)), run: () => setTarget(e) })) })));

  return (
    <>
      <p className="lead">{tr('Le Hercules DJ Console Mk2 marche sans réglage. Cette page sert à tout autre contrôleur MIDI.', 'The Hercules DJ Console Mk2 works out of the box. This page is for any other MIDI controller.')}</p>
      <div className="line wrap">
        {profiles.length > 0 && <Select label={tr('Profil', 'Profile')} value={Math.min(at, profiles.length - 1)} options={profiles.map((x, i) => ({ v: i, label: x.name }))} onChange={setAt} />}
        <Btn small onClick={() => void create()}><Plus size={12} /> {tr('Nouveau profil', 'New profile')}</Btn>
        <Btn small onClick={() => void paste()}>{tr('Importer (JSON)', 'Import (JSON)')}</Btn>
        {p && <Btn small onClick={() => void navigator.clipboard.writeText(JSON.stringify(p, null, 2)).then(() => toast('success', tr('Profil copié', 'Profile copied')))}>{tr('Copier (JSON)', 'Copy (JSON)')}</Btn>}
        {p && <Btn small tone="danger" onClick={() => void confirm(tr('Supprimer ce profil ?', 'Delete this profile?'), p.name, tr('Supprimer', 'Delete')).then((ok) => (ok ? save(profiles.filter((x) => x !== p)) : null))}><Trash2 size={12} /></Btn>}
      </div>
      {p ? (
        <>
          <div className="line">
            <label>{tr('Ports', 'Ports')} <Field label="Ports" width={260} value={p.ports.join(', ')} onCommit={(v) => put((x) => ({ ...x, ports: v.split(',').map((s) => s.trim()).filter(Boolean) }))} /></label>
            <span>Shift : {p.shift ? sourceName(p.shift) : tr('aucun', 'none')}</span>
            <Btn small onClick={() => setTarget('shift')}>{tr('Choisir', 'Set')}</Btn>
          </div>
          <div className={target ? 'learn on' : 'learn'} data-testid="learn">
            {target ? (
              <>
                <b>{target === 'shift' ? tr('Appuyez sur le bouton qui servira de Shift', 'Press the button to use as Shift') : tr(`« ${target.label} » : bougez la commande du contrôleur`, `“${target.label}”: move the control on your controller`)}</b>
                <Btn small onClick={() => setTarget(null)}>{tr('Annuler', 'Cancel')}</Btn>
              </>
            ) : <Btn className="primary" onClick={(e) => choose(e.currentTarget)}>{tr('Choisir une fonction à associer', 'Choose a function to map')}</Btn>}
          </div>
          <div className="maps">
            {p.bindings.map((b, i) => {
              const patch = (n: Partial<Binding>) => put((x) => ({ ...x, bindings: x.bindings.map((y, k) => (k === i ? { ...y, ...n } : y)) }));
              const kind = (n: Record<string, unknown>) => patch({ kind: { ...b.kind, ...n } });
              return (
                <div className="map" key={JSON.stringify([b.source, b.action, b.deck, b.shift, i])}>
                  <span className="grow">{labelOf(b)}<small>{sourceName(b.source)}</small></span>
                  {b.kind.type === 'absolute' && (
                    <>
                      <Select<CurveKind> label={tr('Courbe', 'Curve')} value={(b.kind.curve as CurveKind | undefined) ?? 'linear'} options={[{ v: 'linear', label: tr('Linéaire', 'Linear') }, { v: 'slow', label: tr('Douce', 'Slow') }, { v: 'fast', label: tr('Rapide', 'Fast') }, { v: 'sCurve', label: tr('En S', 'S curve') }]} onChange={(curve) => kind({ curve })} />
                      <Switch on={b.kind.softTakeover === true} onChange={(softTakeover) => kind({ softTakeover })} label={tr('Reprise douce', 'Soft takeover')} />
                    </>
                  )}
                  {b.kind.type === 'relative' && (
                    <>
                      <Select<string> label={tr('Encodage', 'Encoding')} value={String(b.kind.encoder ?? 'twosComplement')} options={[{ v: 'twosComplement', label: '1 / 127' }, { v: 'signMagnitude', label: '65 / 1' }, { v: 'offset64', label: '63 / 65' }]} onChange={(encoder) => kind({ encoder })} />
                      <label>{tr('Pas', 'Step')} <Field type="number" step={0.001} width={76} label={tr('Pas', 'Step')} value={Number(b.kind.step ?? 0)} onCommit={(v) => Number.isFinite(Number(v)) && kind({ step: Number(v) })} /></label>
                    </>
                  )}
                  {b.kind.type !== 'relative' && <Switch on={b.kind.invert === true} onChange={(invert) => kind({ invert })} label={tr('Inversé', 'Invert')} />}
                  {p.shift && <Select<string> label="Shift" value={b.shift === undefined ? 'any' : b.shift ? 'on' : 'off'} options={[{ v: 'any', label: tr('Toujours', 'Always') }, { v: 'off', label: tr('Sans Shift', 'No Shift') }, { v: 'on', label: tr('Avec Shift', 'With Shift') }]} onChange={(v) => patch({ shift: v === 'any' ? undefined : v === 'on' })} />}
                  <button type="button" className="icon tiny" aria-label={tr('Retirer', 'Remove')} onClick={() => put((x) => ({ ...x, bindings: x.bindings.filter((_, k) => k !== i) }))}><Trash2 size={13} /></button>
                </div>
              );
            })}
            {!p.bindings.length && <Empty title={tr('Aucune commande associée', 'Nothing mapped yet')} />}
          </div>
          <p className="hint">{tr(`${num(p.bindings.length)} associations, ${num(p.leds.length)} voyants${p.script ? ', script Rhai actif' : ''}. Voyants et scripts s’écrivent dans le JSON du profil, décrit dans la documentation.`, `${num(p.bindings.length)} mappings, ${num(p.leds.length)} LEDs${p.script ? ', Rhai script active' : ''}. LEDs and scripts are written in the profile JSON, described in the documentation.`)}</p>
        </>
      ) : <Empty title={tr('Aucun profil', 'No profile')}><p>{tr('Créez un profil, puis associez les commandes une à une.', 'Create a profile, then map controls one by one.')}</p></Empty>}
    </>
  );
}
