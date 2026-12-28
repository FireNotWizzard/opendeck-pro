#!/usr/bin/env node
// Vraie mise à jour sous Windows, comme la ferait un utilisateur : installe une version déjà publiée, clique sur
// « Mettre à jour » dans sa fenêtre et attend que la nouvelle s'ouvre. Modifie la machine : pour l'intégration continue.
// Usage : node scripts/try-update.mjs <ancienne-setup.exe> <nouvelle version>
import { execFileSync, spawn } from 'node:child_process';
import { mkdtempSync, readdirSync, readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

const [setup, wanted] = process.argv.slice(2);
if (process.platform !== 'win32' || !wanted) {
  console.error('Usage, sous Windows : try-update.mjs <ancienne-setup.exe> <nouvelle version>');
  process.exit(2);
}
// Playwright est une dépendance de l'interface, pas de la racine.
const { chromium } = createRequire(resolve('apps/desktop/package.json'))('@playwright/test');
const dir = join(process.env.LOCALAPPDATA, 'OpenDeck Pro');
const data = mkdtempSync(join(tmpdir(), 'opendeck-maj-'));
const installed = () => execFileSync(join(dir, 'opendeck-cli.exe'), ['--version'], { encoding: 'utf8' }).trim();
const logs = () => {
  const at = join(data, 'logs');
  return readdirSync(at).map((f) => readFileSync(join(at, f), 'utf8')).join('');
};
async function until(what, seconds, f) {
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(1000)) {
    try {
      const r = await f();
      if (r) return r;
    } catch {
      // Pas encore prêt : fichier remplacé, fenêtre en cours d'ouverture…
    }
  }
  throw new Error(`${what} : rien après ${seconds} s\n${logs()}`);
}

execFileSync(setup, ['/S']);
const before = await until('installation', 60, installed);
if (before.includes(wanted)) throw new Error(`${setup} est déjà la version ${wanted}`);
spawn(join(dir, 'opendeck-pro.exe'), ['--virtual', '--data-dir', data], {
  detached: true,
  stdio: 'ignore',
  env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: '--remote-debugging-port=9333' },
}).unref();
const page = await until('fenêtre', 60, async () => {
  const browser = await chromium.connectOverCDP('http://127.0.0.1:9333');
  return browser.contexts()[0]?.pages()[0];
});
await page.getByRole('button', { name: 'Commencer' }).click();
await page.getByRole('button', { name: 'Oui, me prévenir' }).click();
await page.getByText(`Version ${wanted} disponible`).waitFor();
await page.getByRole('button', { name: 'Mettre à jour' }).click();
await until('remplacement', 180, () => installed().includes(wanted));
await until('redémarrage', 90, () => logs().split('\n').some((l) => l.includes('OpenDeck Pro démarré') && l.includes(`"${wanted}"`)));
console.log(`${before} mis à jour en ${wanted} depuis l'application, puis relancé`);
execFileSync('taskkill', ['/F', '/IM', 'opendeck-pro.exe']);
process.exit(0);
