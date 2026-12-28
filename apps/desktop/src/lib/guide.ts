// Étapes de l'assistant : une question par commande, dans l'ordre où la main les trouve.
import { tr } from './i18n';
import { bindingOf, type Act, type Need } from './controllers';
import type { Profile } from './types';

export interface Step {
  id: string;
  part: string;
  a: Act;
  need: Need;
  /** `turn` mesure un tour de plateau, `plus` le sens du tempo, `pads` le dernier pad de la rangée. */
  type: 'learn' | 'turn' | 'plus' | 'pads';
  ask: string;
  hint?: string;
}

export const PADS = 8;

export function steps(decks: number): Step[] {
  const deck = (d: number): Step[] => {
    const part = `Deck ${d + 1}`;
    const of = tr(` du deck ${d + 1}`, `, deck ${d + 1}`);
    const s = (action: string, ask: string, need: Need = 'button', x: Partial<Step> & { act?: Partial<Act> } = {}): Step => {
      const { act, ...rest } = x;
      const a = { action, deck: d, ...act };
      return { id: `${d}.${[action, act?.band ?? act?.index].filter((v) => v !== undefined).join('')}`, part, a, need, type: 'learn', ask, ...rest };
    };
    const press = (fr: string, en: string) => tr(`Appuyez sur ${fr}${of}`, `Press ${en}${of}`);
    const slide = (fr: string, en: string) => tr(`Bougez ${fr}${of}, d’un bout à l’autre`, `Move ${en}${of}, from one end to the other`);
    const knob = (fr: string, en: string) => tr(`Tournez ${fr}${of}, d’un bout à l’autre`, `Turn ${en}${of}, from one end to the other`);
    return [
      s('play', press('Lecture', 'Play')),
      s('fader', slide('le curseur de volume', 'the volume fader'), 'absolute'),
      s('cue', press('CUE', 'CUE')),
      s('sync', press('SYNC', 'SYNC')),
      s('jog', tr(`Tournez lentement le bord du plateau${of}`, `Slowly turn the edge of the platter${of}`), 'relative', { hint: tr('Sans appuyer dessus, dans un sens puis dans l’autre.', 'Without pressing it, one way and then the other.') }),
      s('jog', tr(`Faites un tour complet du plateau${of}, vers la droite`, `Turn the platter${of} clockwise by one full turn`), 'relative', { id: `${d}.turn`, type: 'turn', hint: tr('Repérez un point du plateau et ramenez-le au même endroit, puis validez.', 'Pick a spot on the platter, bring it back to the same place, then confirm.') }),
      s('scratchTouch', tr(`Posez le doigt sur le dessus du plateau${of}, puis retirez-le`, `Touch the top of the platter${of}, then let go`), 'button', { hint: tr('Le plateau scratchera quand vous le touchez. Passez si le vôtre ne sent pas la main.', 'The platter will scratch while touched. Skip if yours has no touch sensor.') }),
      s('scratch', tr(`Gardez la main sur le dessus du plateau${of} et tournez`, `Keep your hand on top of the platter${of} and turn it`), 'relative', { hint: tr('Certains contrôleurs envoient alors un autre signal.', 'Some controllers then send a different signal.') }),
      s('tempo', slide('le curseur de tempo', 'the tempo slider'), 'any'),
      s('tempo', tr(`Amenez le curseur de tempo${of} tout du côté « + », plus rapide`, `Move the tempo slider${of} all the way to the “+” side, faster`), 'any', { id: `${d}.plus`, type: 'plus', hint: tr('Puis validez. L’application retient le bon sens.', 'Then confirm. The app remembers the right direction.') }),
      s('trim', knob('le gain', 'the gain knob'), 'absolute'),
      s('eq', knob('l’aigu', 'the high EQ knob'), 'absolute', { act: { band: 2 } }),
      s('eq', knob('le médium', 'the mid EQ knob'), 'absolute', { act: { band: 1 } }),
      s('eq', knob('le grave', 'the low EQ knob'), 'absolute', { act: { band: 0 } }),
      s('filter', knob('le filtre', 'the filter knob'), 'absolute'),
      s('pfl', press('le bouton casque', 'the headphone cue button')),
      s('load', press('le bouton qui charge un morceau', 'the load button')),
      s('hotcue', press('le premier pad', 'the first pad'), 'button', { act: { index: 0 }, hint: tr('Mettez d’abord les pads en mode Hot Cue si votre contrôleur a plusieurs modes.', 'Set the pads to Hot Cue mode first if your controller has several modes.') }),
      s('hotcue', press('le dernier pad', 'the last pad'), 'button', { id: `${d}.pads`, type: 'pads', act: { index: PADS - 1 }, hint: tr('Ceux du milieu seront déduits.', 'The ones in between will be worked out.') }),
      ...Array.from({ length: PADS - 1 }, (_, i) => s('hotcue', press(`le pad ${i + 2}`, `pad ${i + 2}`), 'button', { act: { index: i + 1 } })),
      s('loopAuto', press('le bouton de boucle automatique', 'the auto loop button'), 'button', { act: { beats: 4 }, hint: tr('Il lancera une boucle de 4 temps.', 'It will start a 4-beat loop.') }),
      s('loopIn', press('Début de boucle (IN)', 'Loop in')),
      s('loopOut', press('Fin de boucle (OUT)', 'Loop out')),
      s('loopHalve', press('Boucle / 2', 'Loop / 2')),
      s('loopDouble', press('Boucle x 2', 'Loop x 2')),
    ];
  };
  const part = tr('Mixage', 'Mixer');
  const g = (action: string, ask: string, need: Need, hint?: string): Step => ({ id: action, part, a: { action }, need, type: 'learn', ask, hint });
  return [
    ...Array.from({ length: decks }, (_, d) => deck(d)).flat(),
    g('crossfader', tr('Bougez le crossfader, d’un bout à l’autre', 'Move the crossfader, from one end to the other'), 'absolute'),
    g('masterGain', tr('Tournez le volume général (Master), d’un bout à l’autre', 'Turn the master volume, from one end to the other'), 'absolute', tr('Passez si ce bouton agit directement sur le son du contrôleur.', 'Skip if this knob acts directly on the controller’s sound.')),
    g('phonesGain', tr('Tournez le volume du casque, d’un bout à l’autre', 'Turn the headphone volume, from one end to the other'), 'absolute'),
    g('phonesMix', tr('Tournez le mélange casque (Cue/Mix), d’un bout à l’autre', 'Turn the headphone mix (Cue/Mix), from one end to the other'), 'absolute'),
    g('browseY', tr('Tournez le bouton qui parcourt les morceaux', 'Turn the browse knob'), 'relative'),
    g('browseEnter', tr('Appuyez sur ce bouton', 'Press that knob'), 'button', tr('Il ouvrira un dossier ou chargera le morceau.', 'It will open a folder or load the track.')),
  ];
}

/** Rien à demander : déjà associé, écarté, ou dépendant d'une commande absente. */
export function settled(s: Step, p: Profile, done: ReadonlySet<string>): boolean {
  // Ce que le deck 1 n'a pas, ou ce qui y est déjà mesuré, vaut pour les autres.
  if (done.has(s.id) || done.has(s.id.replace(/^\d+\./, '0.'))) return true;
  const b = bindingOf(p, s.a);
  if (s.type === 'turn') return !b;
  if (s.type === 'plus') return b?.kind.type !== 'absolute';
  // Sans premier pad, il n'y a pas de rangée ; sans plateau tactile, pas de second signal.
  if (s.a.action === 'hotcue' && s.a.index) return !!b || !bindingOf(p, { ...s.a, index: 0 });
  if (s.a.action === 'scratch') return !!b || !bindingOf(p, { action: 'scratchTouch', deck: s.a.deck });
  return !!b;
}

/** Fonctions sans lesquelles on ne peut pas mixer au contrôleur. */
export const essentials = (decks: number): Act[] => [...Array.from({ length: decks }, (_, deck) => ['play', 'cue', 'fader', 'tempo'].map((action) => ({ action, deck }))).flat(), { action: 'crossfader' }];
