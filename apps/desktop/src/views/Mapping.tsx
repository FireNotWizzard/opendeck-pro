import { Trash2 } from 'lucide-react';
import { useEffect, useState } from 'react';
import { bind, bindingOf, fits, owner, same, sourceName, strip, unbind, type Act, type Need } from '../lib/controllers';
import { num, tr } from '../lib/i18n';
import { menuUnder, toast, type MenuItem } from '../lib/overlay';
import { learn } from '../lib/plug';
import { onEvent } from '../lib/store';
import type { Binding, CurveKind, Profile, Takeover } from '../lib/types';
import { Btn, Empty, Field, Select, Switch } from '../ui/controls';
import { STEMS } from './Stage';

/** Ce que fait un fader quand sa position ne correspond pas à la valeur affichée. */
export const TAKEOVER = (): { v: Takeover; label: string }[] => [
  { v: 'jump', label: tr('Immédiat', 'Jump') },
  { v: 'cross', label: tr('Croisement', 'Pickup') },
  { v: 'relative', label: tr('Relatif', 'Relative') },
];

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
      e('jog', tr('Jog : rattraper', 'Jog: nudge'), 'relative'), e('scratch', tr('Jog : scratch', 'Jog: scratch'), 'relative'), e('scratchTouch', tr('Plateau touché', 'Platter touched')), e('scratchMode', tr('Mode vinyle', 'Vinyl mode')), e('search', tr('Jog : recherche rapide', 'Jog: fast search'), 'relative'),
      ...Array.from({ length: 8 }, (_, index) => e('hotcue', `Hot cue ${index + 1}`, 'button', { index })), ...Array.from({ length: 8 }, (_, index) => e('hotcueClear', tr(`Effacer hot cue ${index + 1}`, `Clear hot cue ${index + 1}`), 'button', { index })),
      ...[1, 2, 4, 8, 16].map((beats) => e('loopAuto', tr(`Boucle de ${beats} temps`, `${beats}-beat loop`), 'button', { beats })),
      e('loopIn', tr('Début de boucle', 'Loop in')), e('loopOut', tr('Fin de boucle', 'Loop out')), e('loopToggle', tr('Activer la boucle', 'Toggle loop')), e('loopHalve', tr('Boucle / 2', 'Loop / 2')), e('loopDouble', tr('Boucle x 2', 'Loop x 2')),
      ...[0.125, 0.25, 0.5, 1].map((beats) => e('roll', `Roll 1/${1 / beats}`, 'button', { beats })), ...Array.from({ length: 8 }, (_, index) => e('slicer', `Slicer ${index + 1}`, 'button', { index })),
      ...[-16, -4, -1, 1, 4, 16].map((beats) => e('beatJump', tr(`Saut ${beats > 0 ? '+' : ''}${beats} temps`, `Jump ${beats > 0 ? '+' : ''}${beats} beats`), 'button', { beats })),
      e('keylock', tr('Verrouiller la tonalité', 'Key lock')), e('quantize', tr('Quantification', 'Quantize')), e('slip', 'Slip'), e('reverse', tr('Lecture inversée', 'Reverse')), e('censor', tr('Censure (tenir)', 'Censor (hold)')), e('brake', tr('Frein vinyle', 'Vinyl brake')), e('backspin', 'Backspin'), e('toStart', tr('Retour au début', 'To start')),
      ...[0, 1, 2].flatMap((slot) => [e('fxToggle', tr(`Effet ${slot + 1} : marche`, `Effect ${slot + 1}: on`), 'button', { slot }), e('fxWet', tr(`Effet ${slot + 1} : dosage`, `Effect ${slot + 1}: mix`), 'absolute', { slot })]),
      ...Array.from({ length: 8 }, (_, index) => e('padFx', tr(`Effet au pad ${index + 1} (tenir)`, `Pad effect ${index + 1} (hold)`), 'button', { index })),
      ...STEMS().flatMap((n, stem) => [e('stemMute', tr(`Couper ${n}`, `Mute ${n}`), 'button', { stem }), e('stemGain', tr(`Niveau ${n}`, `${n} level`), 'absolute', { stem })]),
    ];
  };
  const g = (action: string, label: string, need: Need = 'button', x: Omit<Act, 'action'> = {}): Entry => ({ a: { action, ...x }, label, need });
  return [
    ...[0, 1, 2, 3].map((d) => ({ group: `Deck ${d + 1}`, items: deck(d) })),
    { group: tr('Mixage', 'Mixer'), items: [
      g('crossfader', 'Crossfader', 'absolute'), g('crossfaderReverse', tr('Crossfader inversé', 'Crossfader reverse')), g('masterGain', 'Master', 'absolute'), g('boothGain', tr('Retour cabine', 'Booth'), 'absolute'), g('phonesGain', tr('Volume casque', 'Headphone level'), 'absolute'), g('phonesMix', tr('Mélange casque', 'Headphone mix'), 'absolute'),
      g('splitCue', 'Split cue'), g('mic', tr('Micro', 'Mic')), g('talkover', 'Talkover'), g('record', tr('Enregistrer', 'Record')), g('automix', 'Automix'), g('guideToggle', tr('Guide de calage', 'Beatmatch guide')), g('pattern', tr('Motif rythmique', 'Drum pattern')), ...Array.from({ length: 16 }, (_, slot) => g('sampler', `Sample ${slot + 1}`, 'button', { slot })),
    ] },
    { group: tr('Bibliothèque', 'Library'), items: [g('browseY', tr('Défiler dans la liste', 'Scroll list'), 'any'), g('browseUp', tr('Ligne précédente', 'Previous row')), g('browseDown', tr('Ligne suivante', 'Next row')), g('browseX', tr('Changer de panneau', 'Switch pane'), 'any'), g('browseEnter', tr('Ouvrir ou charger', 'Open or load')), g('suggest', tr('Suggestions', 'Suggestions')), g('prepare', tr('Mettre dans la file d’attente', 'Add to the queue'))] },
  ];
}
export function labelOf(b: Act): string {
  for (const g of catalogue()) for (const e of g.items) if (same(e.a, b)) return g.group.startsWith('Deck') ? `${g.group} · ${e.label}` : e.label;
  return b.action;
}

/** Toutes les commandes d'un contrôleur : ajouter, corriger, retirer. */
export function ProfileEditor({ profile: p, onSave }: { profile: Profile; onSave: (p: Profile) => void }) {
  const [target, setTarget] = useState<Entry | 'shift' | null>(null);

  useEffect(() => {
    if (!target) return;
    learn(target === 'shift' ? 'button' : target.need);
    const off = onEvent('learned', (e) => {
      if (target === 'shift') onSave({ ...p, shift: e.source });
      else {
        const old = owner(p, e.source, target.a);
        if (!fits(target.need, e.kind.type)) {
          toast('warning', target.need === 'button' ? tr('Cette fonction attend un bouton.', 'This function needs a button.') : tr('Cette fonction attend un potentiomètre, un fader ou un encodeur adapté.', 'This function needs a matching knob, fader or encoder.'));
          learn(target.need);
          return;
        }
        onSave(bind(p, target.a, e));
        toast('success', `${sourceName(e.source)} : ${target.label}${old ? tr(` (à la place de ${labelOf(old)})`, ` (instead of ${labelOf(old)})`) : ''}`);
      }
      setTarget(null);
    });
    return () => {
      off();
      learn(null);
    };
  }, [target, p, onSave]);

  const choose = (el: HTMLElement) => menuUnder(el, catalogue().map((g): MenuItem => ({ label: g.group, items: g.items.map((e) => ({ label: e.label, checked: !!bindingOf(p, e.a), run: () => setTarget(e) })) })));
  // Dans l'ordre du catalogue, comme sur l'appareil, plutôt que dans celui de l'apprentissage.
  const order = new Map(catalogue().flatMap((g) => g.items).map((e, i) => [JSON.stringify(e.a), i]));
  const place = (b: Binding) => order.get(JSON.stringify(strip(b))) ?? order.size;
  const rows = p.bindings.map((b, i) => ({ b, i })).sort((x, y) => place(x.b) - place(y.b));

  return (
    <>
      <div className="line wrap">
        <span>Shift : {p.shift ? sourceName(p.shift) : tr('aucun', 'none')}</span>
        <Btn small onClick={() => setTarget('shift')}>{tr('Choisir', 'Set')}</Btn>
        {p.shift && <Btn small onClick={() => onSave({ ...p, shift: null })}>{tr('Retirer', 'Remove')}</Btn>}
        <span className="grow" />
        {p.usb ? <span>USB {p.usb}</span> : <label>{tr('Nom du port contient', 'Port name contains')} <Field label={tr('Ports', 'Ports')} width={220} value={p.ports.join(', ')} onCommit={(v) => onSave({ ...p, ports: v.split(',').map((s) => s.trim()).filter(Boolean) })} /></label>}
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
        {rows.map(({ b, i }) => {
          const patch = (n: Partial<Binding>) => onSave({ ...p, bindings: p.bindings.map((y, k) => (k === i ? { ...y, ...n } : y)) });
          const kind = (n: Record<string, unknown>) => patch({ kind: { ...b.kind, ...n } });
          const wheel = b.action === 'jog' || b.action === 'scratch';
          const step = Number(b.kind.step ?? 0.01);
          return (
            <div className="map" key={JSON.stringify([b.source, b.action, b.deck, b.shift, i])}>
              <span className="grow">{labelOf(b)}<small>{sourceName(b.source)}</small></span>
              {b.kind.type === 'absolute' && (
                <>
                  <Select<CurveKind> label={tr('Courbe', 'Curve')} value={(b.kind.curve as CurveKind | undefined) ?? 'linear'} options={[{ v: 'linear', label: tr('Linéaire', 'Linear') }, { v: 'slow', label: tr('Douce', 'Slow') }, { v: 'fast', label: tr('Rapide', 'Fast') }, { v: 'sCurve', label: tr('En S', 'S curve') }]} onChange={(curve) => kind({ curve })} />
                  <Select<Takeover | ''> label={tr('Reprise', 'Takeover')} value={(b.kind.takeover as Takeover | null | undefined) ?? ''} options={[{ v: '', label: tr('Réglage général', 'General setting') }, ...TAKEOVER()]} onChange={(v) => kind({ takeover: v || null })} />
                </>
              )}
              {b.kind.type === 'relative' && (
                <>
                  {b.source.type !== 'hid' && <Select<string> label={tr('Encodage', 'Encoding')} value={String(b.kind.encoder ?? 'twosComplement')} options={[{ v: 'twosComplement', label: '1 / 127' }, { v: 'signMagnitude', label: '65 / 1' }, { v: 'offset64', label: '65 / 63' }]} onChange={(encoder) => kind({ encoder })} />}
                  {wheel
                    ? <label>{tr('Crans par tour', 'Ticks per turn')} <Field type="number" min={8} max={20_000} width={76} label={tr('Crans par tour', 'Ticks per turn')} value={Math.round(1 / Math.abs(step || 1))} onCommit={(v) => Number(v) >= 8 && kind({ step: Math.sign(step || 1) / Number(v) })} /></label>
                    : <label>{tr('Pas', 'Step')} <Field type="number" step={0.001} width={76} label={tr('Pas', 'Step')} value={Math.abs(step)} onCommit={(v) => Number(v) > 0 && kind({ step: Math.sign(step || 1) * Number(v) })} /></label>}
                </>
              )}
              <Switch on={b.kind.type === 'relative' ? step < 0 : b.kind.invert === true} onChange={(invert) => kind(b.kind.type === 'relative' ? { step: Math.abs(step) * (invert ? -1 : 1) } : { invert })} label={tr('Inversé', 'Invert')} />
              {p.shift && <Select<string> label="Shift" value={b.shift === undefined ? 'any' : b.shift ? 'on' : 'off'} options={[{ v: 'any', label: tr('Toujours', 'Always') }, { v: 'off', label: tr('Sans Shift', 'No Shift') }, { v: 'on', label: tr('Avec Shift', 'With Shift') }]} onChange={(v) => patch({ shift: v === 'any' ? undefined : v === 'on' })} />}
              <button type="button" className="icon tiny" aria-label={tr(`Retirer ${labelOf(b)}`, `Remove ${labelOf(b)}`)} onClick={() => onSave(unbind(p, b))}><Trash2 size={13} /></button>
            </div>
          );
        })}
        {!p.bindings.length && <Empty title={tr('Aucune commande associée', 'Nothing mapped yet')} />}
      </div>
      <p className="hint">{tr(`${num(p.bindings.length)} commandes, ${num(p.leds.length)} voyants${p.script ? ', script actif' : ''}.`, `${num(p.bindings.length)} controls, ${num(p.leds.length)} LEDs${p.script ? ', script active' : ''}.`)}</p>
    </>
  );
}
