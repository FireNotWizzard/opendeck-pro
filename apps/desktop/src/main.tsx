import { createRoot } from 'react-dom/client';
import '@fontsource/barlow/400.css';
import '@fontsource/barlow/500.css';
import '@fontsource/barlow/600.css';
import '@fontsource/barlow-condensed/500.css';
import '@fontsource/barlow-condensed/600.css';
import '@fontsource/barlow-condensed/700.css';
import { App } from './App';
import { Visuals } from './views/Visuals';
import { watchControllers } from './lib/plug';
import { boot } from './lib/store';
import './styles.css';
import './controllers.css';

const root = document.getElementById('root');
if (!root) throw new Error('#root absent');

// Clic droit : seuls nos menus, sauf dans les champs de texte où celui du système est utile.
window.addEventListener('contextmenu', (e) => {
  if (!(e.target as HTMLElement).closest('input, textarea')) e.preventDefault();
});

const visuals = new URLSearchParams(location.search).get('view') === 'visuals';
const start = () => boot().then(() => {
  createRoot(root).render(visuals ? <Visuals /> : <App />);
  if (!visuals) watchControllers();
});
start().catch((e: unknown) => {
  const box = document.createElement('div');
  box.className = 'fatal';
  const h = document.createElement('h1');
  h.textContent = 'OpenDeck Pro ne répond pas';
  const p = document.createElement('p');
  p.textContent = e instanceof Error ? e.message : String(e);
  const b = document.createElement('button');
  b.className = 'btn primary';
  b.textContent = 'Réessayer';
  b.onclick = () => location.reload();
  box.append(h, p, b);
  root.replaceChildren(box);
});
