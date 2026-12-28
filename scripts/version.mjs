#!/usr/bin/env node
// Numéro et nouveautés de la prochaine version.
//   node scripts/version.mjs next          celui de Cargo.toml s'il n'est pas publié, sinon le correctif suivant
//   node scripts/version.mjs set 0.1.1     l'écrit partout, sur la machine qui fabrique : rien n'est ajouté à Git
//   node scripts/version.mjs notes 0.1.1   section du CHANGELOG, sinon les commits depuis la dernière version
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const read = (f) => readFileSync(join(root, f), 'utf8');
const git = (...a) => execFileSync('git', a, { cwd: root, encoding: 'utf8' }).trim();
const IN_CARGO = /^(\[workspace\.package\]\r?\nversion = ")(\d+\.\d+\.\d+)(")/m;

const base = () => {
  const v = IN_CARGO.exec(read('Cargo.toml'))?.[2];
  if (!v) throw new Error('version absente de Cargo.toml');
  return v;
};
const tags = () => git('tag', '-l', 'v*').split('\n').filter((t) => /^v\d+\.\d+\.\d+$/.test(t));

function next() {
  const v = base();
  if (!tags().includes(`v${v}`)) return v;
  const [major, minor] = v.split('.');
  const patches = tags().filter((t) => t.startsWith(`v${major}.${minor}.`)).map((t) => Number(t.split('.')[2]));
  return `${major}.${minor}.${Math.max(...patches) + 1}`;
}

function replace(file, pattern, by) {
  const s = read(file);
  if (!pattern.test(s)) throw new Error(`version introuvable dans ${file}`);
  pattern.lastIndex = 0;
  writeFileSync(join(root, file), s.replace(pattern, by));
}

function set(v) {
  if (!/^\d+\.\d+\.\d+$/.test(v ?? '')) throw new Error('version attendue : x.y.z');
  replace('Cargo.toml', IN_CARGO, `$1${v}$3`);
  replace('Cargo.lock', /(name = "opendeck-[a-z]+"\r?\nversion = ")[^"]+/g, `$1${v}`);
  for (const f of ['package.json', 'apps/desktop/package.json']) replace(f, /("version": ")[^"]+/, `$1${v}`);
}

function notes(v) {
  const log = read('CHANGELOG.md');
  const from = log.indexOf(`## [${v}]`);
  if (from >= 0) {
    const body = log.slice(log.indexOf('\n', from) + 1);
    const end = body.search(/^## \[/m);
    return (end < 0 ? body : body.slice(0, end)).trim();
  }
  let last = '';
  try {
    last = git('describe', '--tags', '--abbrev=0', '--match', 'v*');
  } catch {
    // Première version : tout l'historique.
  }
  const lines = git('log', '--no-merges', '--reverse', '--format=%s', last ? `${last}..HEAD` : 'HEAD').split('\n');
  const pick = (types) =>
    lines
      .map((l) => new RegExp(`^(?:${types})(?:\\([^)]*\\))?!?: (.+?)(?: \\(#\\d+\\))?(?: \\[skip ci\\])?$`).exec(l)?.[1])
      .filter(Boolean)
      .map((t) => `- ${t[0].toUpperCase()}${t.slice(1)}`);
  const parts = [['Nouveautés', pick('feat')], ['Corrections', pick('fix|perf|sec')]].filter(([, l]) => l.length);
  return parts.length ? parts.map(([t, l]) => `### ${t}\n${l.join('\n')}`).join('\n\n') : '- Améliorations internes';
}

const [cmd, v] = process.argv.slice(2);
if (cmd === 'next') console.log(next());
else if (cmd === 'set') set(v);
else if (cmd === 'notes') console.log(notes(v));
else {
  console.error('Usage : version.mjs next | set x.y.z | notes x.y.z');
  process.exit(2);
}
