// Écoute des contrôleurs : apprentissage, mesure, et proposition de configurer ceux qui sont inconnus.
import { openSettings } from './actions';
import type { Need } from './controllers';
import { tr } from './i18n';
import { toast } from './overlay';
import { prefs, setPrefs, type PadMode, type Prefs } from './prefs';
import { onEvent, patchSettings, appState, run, useStore } from './store';
import type { MonitorFrame, Profile } from './types';

// Deux demandes lancées ensemble peuvent arriver dans le désordre : un « arrête » ne doit pas couper l'écoute suivante.
let queue: Promise<unknown> = Promise.resolve();
const send = (op: { op: string; [k: string]: unknown }) => {
  queue = queue.then(() => run(op));
};
/** Attend une commande de cette nature ; `null` : arrête d'attendre. */
export const learn = (need: Need | null) => send(need ? { op: 'hwLearn', on: true, need } : { op: 'hwLearn', on: false });
/** Transmet les octets reçus sans que les gestes agissent sur les decks. */
export const listen = (on: boolean) => send({ op: 'hwMonitor', on, quiet: on });

/** Chaque message reçu d'un contrôleur, dans l'ordre. */
export const onBytes = (f: (l: MonitorFrame['lines'][number]) => void) => onEvent('monitor', (e) => e.frame.lines.forEach(f));

/** Enregistre un profil à la place de celui du même nom. */
export const storeProfile = (p: Profile) => {
  const all = appState().settings.profiles;
  return patchSettings({ profiles: all.some((x) => x.name === p.name) ? all.map((x) => (x.name === p.name ? p : x)) : [...all, p] });
};

/** Mode choisi par les boutons HOT CUE, STEMS, PAD FX et SAMPLER d'un contrôleur. */
const PAD_MODE: PadMode[] = ['cue', 'stems', 'padfx', 'sampler'];

/** Gestes d'un contrôleur qui changent ce que montre l'écran. Le défilement appartient à la bibliothèque. */
export function watchGestures(): void {
  onEvent('ui', (e) => {
    if (e.action === 'padMode' && e.deck !== null) {
      const mode = PAD_MODE[e.value];
      if (mode) setPrefs({ padMode: prefs().padMode.map((m, d) => (d === e.deck ? mode : m)) as Prefs['padMode'] });
    } else if (e.action === 'suggest') {
      setPrefs({ dock: prefs().dock === 'assistant' ? 'library' : 'assistant' });
    } else if (e.action === 'prepare') {
      const ids = useStore.getState().selected.map((t) => t.id);
      if (ids.length) void run({ op: 'automixAdd', ids, at: null }).then(() => toast('success', tr('Ajouté à la file d’attente', 'Added to the queue')));
    }
  });
}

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
