import { spawn, type ChildProcess } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { test as base, expect, type Locator, type Page } from '@playwright/test';
import type { AppState, EngineState, Track } from '../src/lib/types';
import { makeMusic } from './music.mjs';

const ROOT = resolve(import.meta.dirname, '../../..');
const EXE = process.platform === 'win32' ? 'opendeck-cli.exe' : 'opendeck-cli';
const CLI = process.env.OPENDECK_CLI ?? ['debug', 'release'].map((p) => join(ROOT, 'target', p, EXE)).find(existsSync) ?? '';

export type Song = ReturnType<typeof makeMusic>[number];

/** Le vrai moteur derrière l'interface, interrogé en direct pour vérifier que chaque geste agit. */
export class Server {
  private child: ChildProcess | null = null;
  url = '';
  songs: Song[] = [];
  readonly dir = mkdtempSync(join(tmpdir(), 'opendeck-e2e-'));

  async start(...more: string[]): Promise<void> {
    if (!CLI) throw new Error('opendeck-cli introuvable : cargo build -p opendeck-cli --no-default-features');
    const c = spawn(CLI, ['--data-dir', join(this.dir, 'app'), 'serve', '--port', '0', '--virtual', '--web', resolve(import.meta.dirname, '../dist'), ...more], { stdio: ['ignore', 'pipe', 'inherit'] });
    this.child = c;
    this.url = await new Promise<string>((ok, ko) => {
      let out = '';
      c.stdout?.on('data', (d: Buffer) => {
        out += d.toString();
        const m = /http:\/\/127\.0\.0\.1:\d+/.exec(out);
        if (m) ok(m[0]);
      });
      c.once('exit', (code) => ko(new Error(`opendeck-cli s'est arrêté (${code})`)));
    });
    // Le serveur répond avant l'application.
    await expect.poll(async () => ((await (await fetch(`${this.url}/api/boot`)).json()) as { ready: boolean }).ready).toBe(true);
  }

  async call<T = unknown>(op: string, args: Record<string, unknown> = {}): Promise<T> {
    const r = await fetch(`${this.url}/api/call`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ op, ...args }) });
    if (!r.ok) throw new Error(`${op} : ${await r.text()}`);
    return (await r.json()) as T;
  }
  state = () => this.call<{ app: AppState; engine: EngineState }>('state');
  deck = async (d: number) => {
    const s = (await this.state()).engine.decks[d];
    if (!s) throw new Error(`deck ${d}`);
    return s;
  };
  tracks = async (text = '') => (await this.call<{ tracks: Track[] }>('search', { query: { text, limit: 100 } })).tracks;

  async analysed(n: number): Promise<void> {
    await expect.poll(async () => (await this.call<{ stats: { analyzed: number } }>('facets')).stats.analyzed, { timeout: 60_000 }).toBeGreaterThanOrEqual(n);
  }

  async library(count: number, bars: number): Promise<void> {
    this.songs = makeMusic(join(this.dir, 'musique'), count, bars);
    await this.call('import', { paths: [join(this.dir, 'musique')] });
    await this.analysed(count);
  }

  async stop(): Promise<void> {
    const c = this.child;
    if (c && c.exitCode === null) {
      const end = new Promise((ok) => c.once('exit', ok));
      c.kill('SIGINT');
      await Promise.race([end, new Promise((ok) => setTimeout(ok, 8_000))]);
      c.kill('SIGKILL');
    }
    rmSync(this.dir, { recursive: true, force: true });
  }
}

export const test = base.extend<{ app: Page }, { server: Server }>({
  server: [async ({}, use) => {
    const s = new Server();
    await s.start();
    await s.library(6, 0.5);
    await s.call('settings', { patch: { lang: 'fr', ui: { welcomed: true } } });
    await use(s);
    await s.stop();
  }, { scope: 'worker', timeout: 120_000 }],

  /** Page ouverte sur une application remise à zéro ; toute erreur de console ou violation de CSP fait échouer le test. */
  app: async ({ page, server }, use) => {
    for (const d of [0, 1, 2, 3]) {
      const reset = [{ t: 'pause' }, { t: 'setSync', mode: 'off' }, { t: 'setTempo', value: 0 }, { t: 'fader', value: 1 }, { t: 'cue', on: false }];
      await server.call('engine', { cmds: reset.map((cmd) => ({ target: 'deck', deck: d, cmd })) });
      await expect.poll(async () => (await server.deck(d)).playing).toBe(false);
      await server.call('eject', { deck: d });
    }
    await server.call('settings', { patch: { lang: 'fr', ui: { layout: 'two', dock: 'library', day: false, keys: [], padMode: ['cue', 'cue', 'cue', 'cue'], cueBank: [0, 0, 0, 0], tall: false, loopBeats: 4, jumpBeats: 4 } } });
    const errors: string[] = [];
    page.on('console', (m) => m.type() === 'error' && errors.push(m.text()));
    page.on('pageerror', (e) => errors.push(e.message));
    page.on('dialog', (d) => {
      errors.push(`boîte de dialogue inattendue : ${d.message()}`);
      void d.dismiss();
    });
    await page.goto(server.url);
    await expect(page.getByTestId('track-count')).toContainText('titres');
    await use(page);
    expect(errors).toEqual([]);
  },
});
export { expect };

export const deck = (p: Page, n: number) => p.getByRole('region', { name: `Deck ${n}`, exact: true });
export const row = (p: Page, title: string) => p.getByRole('row').filter({ has: p.getByRole('cell', { name: title, exact: true }) });
/** Fenêtre de question : confirmation, nom, chemin de fichier. */
export const answer = async (p: Page, text: string) => {
  await p.getByRole('alertdialog').getByRole('textbox').fill(text);
  await p.getByRole('alertdialog').getByRole('button').last().click();
};
export const dock = (p: Page, name: string) => p.getByRole('tablist', { name: 'Panneaux' }).getByRole('tab', { name }).click();
export const layout = async (p: Page, name: string) => {
  await p.getByTestId('views').click();
  await p.getByRole('menuitem', { name }).first().click();
};

/** Glisse un morceau de la liste vers une cible, comme à la souris. */
export async function drag(p: Page, from: Locator, to: Locator): Promise<void> {
  const [a, b] = [await from.boundingBox(), await to.boundingBox()];
  if (!a || !b) throw new Error('élément invisible');
  await p.mouse.move(a.x + 90, a.y + a.height / 2);
  await p.mouse.down();
  await p.mouse.move(a.x + 110, a.y + a.height / 2 + 12, { steps: 3 });
  await p.mouse.move(b.x + b.width / 2, b.y + b.height / 2, { steps: 8 });
  await p.mouse.up();
}

/** Tourne un bouton ou déplace un fader, par pixels vers le haut. */
export async function pull(p: Page, c: Locator, up: number): Promise<void> {
  const b = await c.boundingBox();
  if (!b) throw new Error('commande invisible');
  const [x, y] = [b.x + b.width / 2, b.y + b.height / 2];
  await p.mouse.move(x, y);
  await p.mouse.down();
  await p.mouse.move(x, y - up, { steps: 6 });
  await p.mouse.up();
}
