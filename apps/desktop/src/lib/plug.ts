// Écoute des contrôleurs : apprentissage, mesure, et proposition de configurer ceux qui sont inconnus.
import { openSettings } from './actions';
import type { Need } from './controllers';
import { tr } from './i18n';
import { toast } from './overlay';
import { prefs, setPrefs } from './prefs';
import { run, useStore } from './store';

// Deux demandes lancées ensemble peuvent arriver dans le désordre : un « arrête » ne doit pas couper l'écoute suivante.
let queue: Promise<unknown> = Promise.resolve();
const send = (op: { op: string; [k: string]: unknown }) => {
  queue = queue.then(() => run(op));
};
/** Attend une commande de cette nature ; `null` : arrête d'attendre. */
export const learn = (need: Need | null) => send(need ? { op: 'hwLearn', on: true, need } : { op: 'hwLearn', on: false });
/** Transmet les octets reçus sans que les gestes agissent sur les decks. */
export const listen = (on: boolean) => send({ op: 'hwMonitor', on, quiet: on });

/** Une seule fois par modèle. */
export function watchControllers(): void {
  const look = () => {
    const known = prefs().controllers;
    const fresh = (useStore.getState().app?.hardware.devices ?? []).filter((d) => d.connected && d.support === 'none' && !known.includes(d.name));
    if (!fresh.length) return;
    setPrefs({ controllers: [...known, ...fresh.map((d) => d.name)].slice(-100) });
    for (const d of fresh) toast('info', tr(`${d.name} est branché. L’assistant le configure avec vous.`, `${d.name} is plugged in. The assistant can set it up with you.`), { label: tr('Configurer', 'Set up'), run: () => openSettings('midi') });
  };
  look();
  useStore.subscribe((s, old) => s.app?.hardware !== old.app?.hardware && look());
}
