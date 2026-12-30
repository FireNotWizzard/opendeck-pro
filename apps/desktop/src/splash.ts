// Écran de chargement : il montre ce que le cœur fait vraiment, et ne retient personne plus que nécessaire.
import { bootView, type BootStep } from './lib/transport';

const LABELS: Record<string, [string, string]> = {
  audio: ['Moteur et sortie audio', 'Audio engine and output'],
  controllers: ['Contrôleurs et voyants', 'Controllers and lights'],
  library: ['Bibliothèque et recherche', 'Library and search'],
  samples: ['Sons du sampler en mémoire', 'Sampler sounds in memory'],
  models: ['Calcul et modèles de stems', 'Computing and stem models'],
  session: ['Formes d’onde et session', 'Waveforms and session'],
};
/** Le bouton pour entrer sans attendre, puis l'entrée d'office. */
const OFFER = 5_000;
const LIMIT = 15_000;

const box = document.getElementById('splash');
const pause = (ms: number) => new Promise((ok) => setTimeout(ok, ms));
let fr = !navigator.language || navigator.language.toLowerCase().startsWith('fr');
let skip = false;

function row(s: BootStep): HTMLLIElement {
  const li = document.createElement('li');
  li.dataset.state = s.state;
  li.dataset.step = s.id;
  const label = document.createElement('span');
  label.textContent = LABELS[s.id]?.[fr ? 0 : 1] ?? s.id;
  const detail = document.createElement('small');
  detail.textContent = s.detail;
  li.append(label, detail);
  return li;
}

let last = '';
function draw(steps: BootStep[]): void {
  const key = JSON.stringify(steps.map((s) => [s.state, s.detail, fr]));
  if (!box || key === last) return;
  last = key;
  box.querySelector('ol')?.replaceChildren(...steps.map(row));
  const done = steps.filter((s) => s.state === 'done' || s.state === 'warn').length;
  box.querySelector<HTMLElement>('.splash-bar i')?.style.setProperty('transform', `scaleX(${done / Math.max(1, steps.length)})`);
}

function offer(ready: boolean): void {
  const b = box?.querySelector('button');
  if (!b) return;
  b.hidden = false;
  b.disabled = skip;
  b.textContent = skip && !ready ? (fr ? 'Ouverture dès que la bibliothèque répond' : 'Opening as soon as the library answers') : fr ? 'Démarrer sans attendre' : 'Start without waiting';
  b.onclick = () => {
    skip = true;
    offer(ready);
  };
}

/**
 * Suit le démarrage. `open` prépare l'interface derrière l'écran dès que l'application répond ;
 * l'écran s'efface quand tout est prêt, ou quand on choisit de ne pas attendre.
 */
export async function follow(open: () => Promise<void>): Promise<void> {
  let opening: Promise<void> | null = null;
  let drawn = false;
  const start = performance.now();
  for (;;) {
    const v = await bootView();
    if (v.error) throw new Error(v.error);
    if (v.lang) fr = v.lang === 'fr';
    if (v.ready && !opening) {
      opening = open().then(async () => {
        // Deux images : la première compile les ondes, la seconde prouve qu'elles s'affichent.
        await new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok)));
        drawn = true;
      });
      opening.catch(() => undefined);
    }
    draw(v.steps.map((s) => (s.id === 'session' && !drawn && s.state === 'done' ? { ...s, state: 'run' } : s)));
    const waited = performance.now() - start;
    if (waited > OFFER) offer(v.ready);
    const over = v.steps.every((s) => s.state === 'done' || s.state === 'warn');
    if (opening && ((over && drawn) || skip || waited > LIMIT)) {
      await opening;
      return;
    }
    await pause(60);
  }
}

export function leave(): void {
  if (!box) return;
  box.classList.add('gone');
  box.addEventListener('transitionend', () => box.remove(), { once: true });
  // Sans animation (réglage du système), la transition ne se termine jamais.
  setTimeout(() => box.remove(), 600);
}
