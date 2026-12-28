// Raccourcis clavier : touches physiques, donc mêmes emplacements en AZERTY et en QWERTY.
import { actions, type Action } from './actions';
import { lang } from './i18n';
import { prefs } from './prefs';

export function combo(e: KeyboardEvent): string | null {
  if (/^(Control|Shift|Alt|Meta|AltGraph)/.test(e.key)) return null;
  return `${e.ctrlKey || e.metaKey ? 'Ctrl+' : ''}${e.altKey ? 'Alt+' : ''}${e.shiftKey ? 'Shift+' : ''}${e.code}`;
}

export function bindings(custom: [string, string][], list: Pick<Action, 'id' | 'key'>[]): Map<string, string> {
  const mine = new Map(custom);
  const byKey = new Map<string, string>();
  // Les choix de l'utilisateur passent en premier : une touche par défaut réattribuée quitte son ancienne action.
  for (const [id, key] of mine) if (key) byKey.set(key, id);
  for (const a of list) if (!mine.has(a.id) && a.key && !byKey.has(a.key)) byKey.set(a.key, a.id);
  return byKey;
}
export function keyOf(id: string): string | null {
  for (const [k, a] of bindings(prefs().keys, actions())) if (a === id) return k;
  return null;
}

let layout: Map<string, string> | null = null;
type WithLayout = Navigator & { keyboard?: { getLayoutMap?: () => Promise<Map<string, string>> } };
void (navigator as WithLayout).keyboard?.getLayoutMap?.().then((m) => {
  layout = m;
}).catch(() => undefined);

const AZERTY: Record<string, string> = { KeyQ: 'A', KeyA: 'Q', KeyW: 'Z', KeyZ: 'W', Backquote: '²', Semicolon: 'M', KeyM: ',', Comma: ';' };
const SIGNS: Record<string, string> = {
  ArrowUp: '↑', ArrowDown: '↓', ArrowLeft: '←', ArrowRight: '→', Escape: 'Échap', Space: 'Espace', Enter: 'Entrée', Equal: '=', Minus: '-',
  Backquote: '`', Semicolon: ';', Comma: ',', Period: '.', Slash: '/', Backspace: '⌫', Delete: 'Suppr',
};
const mac = navigator.userAgent.includes('Mac');

export function keyLabel(k: string | null): string {
  if (!k) return '';
  const parts = k.split('+');
  const code = parts.pop() ?? '';
  const printed = layout?.get(code)?.toUpperCase() ?? (lang() === 'fr' ? AZERTY[code] : undefined);
  const base = /^Digit/.test(code) ? code.slice(5) : (printed ?? SIGNS[code] ?? code.replace(/^Key|^Numpad/, ''));
  const mods = parts.map((p) => (p === 'Ctrl' ? (mac ? '⌘' : 'Ctrl') : p === 'Shift' ? 'Maj' : p));
  const out = [...mods, base].join(' ');
  return lang() === 'fr' ? out : out.replace('Maj', 'Shift').replace('Échap', 'Esc').replace('Espace', 'Space').replace('Entrée', 'Enter').replace('Suppr', 'Del');
}

let paused = false;
/** Pendant la saisie d'un nouveau raccourci, rien d'autre ne doit réagir. */
export const pauseKeys = (v: boolean) => {
  paused = v;
};

export function installKeys(): () => void {
  const held = new Map<string, Action>();
  const typing = (e: KeyboardEvent) => {
    const t = e.target as HTMLElement | null;
    return !!t?.closest('input:not([type=checkbox]):not([type=range]), textarea, select, [contenteditable]');
  };
  const down = (e: KeyboardEvent) => {
    if (paused || e.isComposing) return;
    const k = combo(e);
    if (!k) return;
    const id = bindings(prefs().keys, actions()).get(k);
    const a = id ? actions().find((x) => x.id === id) : undefined;
    if (!a) return;
    if (typing(e) && !k.startsWith('Ctrl+') && !/F\d+$/.test(k) && a.id !== 'close') return;
    // Un bouton ou un curseur sélectionné garde ses propres touches.
    const el = e.target as HTMLElement | null;
    if ((k === 'Space' || k === 'Enter') && el?.closest('button, [role=button], a')) return;
    if (k.startsWith('Arrow') && el?.closest('[role=slider], [role=tablist], [role=menu], [role=listbox]')) return;
    if (document.querySelector('.modal, .palette') && a.id !== 'close' && a.id !== 'palette') return;
    e.preventDefault();
    if (e.repeat && !a.repeat) return;
    a.run();
    if (a.release) held.set(e.code, a);
  };
  const up = (e: KeyboardEvent) => {
    held.get(e.code)?.release?.();
    held.delete(e.code);
  };
  // Fenêtre quittée touche enfoncée : on relâche, sinon le CUE resterait tenu.
  const blur = () => {
    held.forEach((a) => a.release?.());
    held.clear();
  };
  window.addEventListener('keydown', down);
  window.addEventListener('keyup', up);
  window.addEventListener('blur', blur);
  return () => {
    window.removeEventListener('keydown', down);
    window.removeEventListener('keyup', up);
    window.removeEventListener('blur', blur);
  };
}
