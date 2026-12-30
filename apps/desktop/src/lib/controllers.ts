// Profils de contrôleur : associations, voyants, déduction d'un deck à partir d'un autre, lecture des gestes.
import type { Binding, ControlKind, ControlSource, DeviceInfo, HwDevice, Profile } from './types';
import { tr } from './i18n';

export type Act = { action: string } & Pick<Binding, 'deck' | 'index' | 'slot' | 'band' | 'stem' | 'beats'>;
export type Need = 'button' | 'absolute' | 'relative' | 'any';
export interface Learned { source: ControlSource; kind: ControlKind }

export const same = (a: Act, b: Act) => (['action', 'deck', 'index', 'slot', 'band', 'stem', 'beats'] as const).every((k) => a[k] === b[k]);
export const strip = (a: Act): Act => Object.fromEntries((['action', 'deck', 'index', 'slot', 'band', 'stem', 'beats'] as const).filter((k) => a[k] !== undefined).map((k) => [k, a[k]])) as Act;
export const fits = (need: Need, kind: string) => need === 'any' || need === kind;

export function sameSource(a: ControlSource, b: ControlSource): boolean {
  if (a.type === 'hid' || b.type === 'hid') return a.type === b.type && 'bit' in a && 'bit' in b && a.report === b.report && a.bit === b.bit;
  if (a.channel !== b.channel) return false;
  if (a.type === 'pitchBend' || b.type === 'pitchBend') return a.type === b.type;
  // Un réglage fin occupe deux numéros : le sien et celui à 32 de distance.
  const cc = (s: { type: string; number: number }) => (s.type === 'cc14' ? [s.number, s.number + 32] : [s.number]);
  return (a.type === 'note') === (b.type === 'note') && cc(a).some((n) => cc(b).includes(n));
}

export function sourceName(s: ControlSource): string {
  if (s.type === 'hid') return tr(`USB, bit ${s.bit}${s.report ? ` du rapport ${s.report}` : ''}`, `USB, bit ${s.bit}${s.report ? ` of report ${s.report}` : ''}`);
  const ch = `${tr('canal', 'channel')} ${s.channel + 1}`;
  return s.type === 'pitchBend' ? `Pitch bend, ${ch}` : `${{ note: 'Note', cc: 'CC', cc14: tr('CC fin', 'Fine CC') }[s.type]} ${s.number}, ${ch}`;
}

/** Tant qu'un tour complet n'a pas été mesuré, un plateau est supposé donner 256 crans. */
export const JOG_STEP = 1 / 256;
const STEPS: Record<string, number> = { jog: JOG_STEP, scratch: JOG_STEP, search: JOG_STEP, tempo: 0.005, browseY: 1, browseX: 1 };
/** Fonctions dont l'état peut allumer le voyant du bouton. */
const LIT = new Set(['play', 'cue', 'sync', 'keylock', 'hotcue', 'quantize', 'slip', 'loopToggle', 'loopAuto', 'loopIn', 'loopOut', 'fxToggle', 'eqKill', 'pfl', 'record', 'scratchMode', 'leader', 'stemMute', 'padFx', 'sampler', 'automix', 'guideToggle']);

export const bindingOf = (p: Profile, a: Act) => p.bindings.find((b) => same(b, a));
/** Fonction déjà donnée à cette commande physique. */
export const owner = (p: Profile, s: ControlSource, but: Act) => p.bindings.find((b) => b.shift === undefined && sameSource(b.source, s) && !same(b, but));

/** Associe une commande physique à une fonction, voyant compris. L'une et l'autre perdent leur ancienne association. */
export function bind(p: Profile, a: Act, l: Learned): Profile {
  const act = strip(a);
  const step = STEPS[a.action];
  // Les decks d'un même contrôleur ont les mêmes commandes : sens et mesure du plateau se reprennent du premier.
  const twin = act.deck ? bindingOf(p, { ...act, deck: 0 }) : undefined;
  const kind = twin?.kind.type === l.kind.type ? twin.kind : l.kind.type === 'relative' && step !== undefined ? { ...l.kind, step } : l.kind;
  const freed = p.bindings.filter((b) => same(b, act) || (b.shift === undefined && sameSource(b.source, l.source)));
  const led = kind.type === 'button' && LIT.has(a.action) && (l.source.type === 'note' || l.source.type === 'cc');
  return {
    ...p,
    bindings: [...p.bindings.filter((b) => !freed.includes(b)), { source: l.source, kind, ...act }],
    leds: [...p.leds.filter((x) => !freed.some((b) => same(b, x as Act) && sameSource(b.source, x.target))), ...(led ? [{ ...act, target: l.source, on: 127, off: 0 }] : [])],
  };
}

export function unbind(p: Profile, b: Binding): Profile {
  return { ...p, bindings: p.bindings.filter((x) => x !== b), leds: p.leds.filter((x) => !(same(x as Act, b) && sameSource(x.target, b.source))) };
}

const channelOf = (s: ControlSource) => (s.type === 'hid' ? null : s.channel);
const move = (s: ControlSource, delta: number): ControlSource => (s.type === 'hid' ? s : { ...s, channel: s.channel + delta });

/**
 * Complète un deck d'après un autre. Beaucoup de contrôleurs répètent les mêmes messages sur un autre canal :
 * dès que deux commandes du deck le montrent, sans contre-exemple, les autres s'en déduisent.
 */
export function deduce(p: Profile, from: number, to: number): { profile: Profile; added: number } {
  const model = p.bindings.filter((b) => b.deck === from && b.shift === undefined);
  const deltas = new Map<number, number[]>();
  for (const m of model) {
    const c = channelOf(m.source);
    const o = bindingOf(p, { ...strip(m), deck: to });
    if (c === null || !o || m.kind.type !== o.kind.type) continue;
    const d = (channelOf(o.source) ?? c) - c;
    deltas.set(c, [...(deltas.get(c) ?? []), d !== 0 && sameSource(move(m.source, d), o.source) ? d : 0]);
  }
  let profile = p;
  let added = 0;
  for (const [c, all] of deltas) {
    const d = all[0] ?? 0;
    if (all.length < 2 || d === 0 || all.some((x) => x !== d)) continue;
    for (const m of model) {
      const source = move(m.source, d);
      const a = { ...strip(m), deck: to };
      if (channelOf(m.source) !== c || bindingOf(profile, a) || owner(profile, source, a)) continue;
      profile = bind(profile, a, { source, kind: m.kind });
      added++;
    }
  }
  return { profile, added };
}

/** Rangée de pads, du premier au dernier : 4 ou 8 numéros qui se suivent. `null` si ce n'est pas le cas. */
export function padRow(first: ControlSource, last: ControlSource): ControlSource[] | null {
  const at = (s: ControlSource) => (s.type === 'hid' ? s.bit : s.type === 'pitchBend' ? 0 : s.number);
  const span = at(last) - at(first);
  const line = first.type === last.type && first.type !== 'pitchBend' && (first.type === 'hid' ? last.type === 'hid' && last.report === first.report : channelOf(first) === channelOf(last));
  if (!line || (span !== 3 && span !== 7)) return null;
  return Array.from({ length: span + 1 }, (_, i): ControlSource => (first.type === 'hid' ? { ...first, bit: first.bit + i } : { ...first, number: at(first) + i } as ControlSource));
}

function hidField(bytes: number[], s: Extract<ControlSource, { type: 'hid' }>): number | null {
  if (s.report && bytes[0] !== s.report) return null;
  const from = s.bit + (s.report ? 8 : 0);
  if (from + s.size > bytes.length * 8) return null;
  let v = 0;
  for (let i = Math.ceil((from + s.size) / 8) - 1; i >= Math.floor(from / 8); i--) v = v * 256 + (bytes[i] ?? 0);
  return Math.floor(v / 2 ** (from % 8)) % 2 ** s.size;
}

/** Position d'une commande absolue, de 0 à 1, lue dans les octets reçus. `null` : ce message parle d'autre chose. */
export function position(s: ControlSource, bytes: number[]): number | null {
  if (s.type === 'hid') {
    const v = hidField(bytes, s);
    return v === null ? null : Math.min(1, v / (s.max || 2 ** s.size - 1));
  }
  const [status = 0, d1 = 0, d2 = 0] = bytes;
  if ((status & 15) !== s.channel) return null;
  if (s.type === 'pitchBend') return status >> 4 === 14 ? d2 / 127 : null;
  return status >> 4 === 11 && d1 === s.number ? d2 / 127 : null;
}

/** Compte les crans d'une commande sans fin. Même calcul que le cœur, voir `mapping.rs`. */
export function ticker(b: Binding): (bytes: number[]) => number {
  const s = b.source;
  let last: number | null = null;
  return (bytes) => {
    if (s.type === 'hid') {
      const v = hidField(bytes, s);
      if (v === null) return 0;
      const span = 2 ** s.size;
      const d = last === null ? 0 : (v - last + span) % span;
      last = v;
      return d >= span / 2 ? d - span : d;
    }
    const [status = 0, d1 = 0, v = 0] = bytes;
    if (s.type !== 'cc' || status !== (0xb0 | s.channel) || d1 !== s.number) return 0;
    if (b.kind.encoder === 'offset64') return v - 64;
    if (b.kind.encoder === 'signMagnitude') return v >= 64 ? v - 64 : -v;
    return v < 64 ? v : v - 128;
  };
}

/** Repère les gestes d'une commande dans les octets reçus : appui, ou mouvement. */
export function watcher(s: ControlSource): (bytes: number[]) => boolean {
  let last: number | null = null;
  return (bytes) => {
    if (s.type === 'hid') {
      const v = hidField(bytes, s);
      const moved = v !== null && last !== null && v !== last;
      last = v ?? last;
      return moved;
    }
    const [status = 0, n = 0, v = 0] = bytes;
    if ((status & 15) !== s.channel) return false;
    const kind = status >> 4;
    if (s.type === 'pitchBend') return kind === 14;
    if (s.type === 'note') return kind === 9 && n === s.number && v > 0;
    return kind === 11 && (n === s.number || (s.type === 'cc14' && n === s.number + 32));
  };
}

const words = (s: string) => s.toLowerCase().normalize('NFD').replace(/[^a-z0-9]+/g, ' ').trim().split(' ');
const COMMON = new Set(['midi', 'usb', 'audio', 'asio', 'dj', 'controller', 'control', 'in', 'out', 'port', 'device', 'pioneer', 'hercules', 'numark', 'denon', 'native', 'instruments', 'reloop', 'roland', '']);

/** Carte son intégrée d'un contrôleur, reconnue à son nom de modèle. L'ASIO passe devant, puis le nombre de sorties. */
export function soundCard(controller: string, devices: DeviceInfo[]): DeviceInfo | null {
  const model = words(controller).filter((w) => !COMMON.has(w));
  const match = (d: DeviceInfo) => {
    const w = words(d.name);
    return (d.outputs > 0 || !d.known) && model.length > 0 && model.every((m) => w.includes(m));
  };
  const rank = (d: DeviceInfo) => (d.host === 'ASIO' ? 1000 : 0) + d.outputs;
  return devices.filter(match).sort((a, b) => rank(b) - rank(a))[0] ?? null;
}

/** Profil neuf, rattaché à l'appareil lui-même. */
export const emptyProfile = (d: Pick<HwDevice, 'name' | 'usb'>): Profile => ({ name: d.name, ports: d.usb ? [] : [d.name], ...(d.usb ? { usb: d.usb } : {}), shift: null, bindings: [], leds: [], script: null });
export const profileOf = (d: Pick<HwDevice, 'name' | 'usb'>, all: Profile[]) => all.find((p) => (d.usb ? p.usb === d.usb : p.ports.some((x) => x && d.name.toLowerCase().includes(x.toLowerCase()))));
