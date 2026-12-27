// Rassemble les licences de tout ce qui est distribué, comme MIT, BSD et Apache le demandent.
// Usage : node scripts/licences.mjs <triplet> <fichier>
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, readdirSync, realpathSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';

const [triple, out] = process.argv.slice(2);
if (!triple || !out) {
  console.error('Usage : node scripts/licences.mjs <triplet> <fichier>');
  process.exit(2);
}
const root = resolve(import.meta.dirname, '..');
const run = (cmd, args) => execFileSync(cmd, args, { cwd: root, encoding: 'utf8', maxBuffer: 1 << 28 });

const isLicence = (n) => /^(licen[cs]e|copying|copyright|notice|unlicense)/i.test(n) && !/\.(rs|js|ts|toml|json)$/i.test(n);
const textsIn = (dir) =>
  readdirSync(dir, { withFileTypes: true })
    .filter((e) => e.isFile() && isLicence(e.name))
    .map((e) => readFileSync(join(dir, e.name), 'utf8').replace(/\r\n/g, '\n').trim())
    .filter(Boolean);

const found = [];

// Rust : seulement ce qui finit dans les deux exécutables, sans les outils de compilation ni les tests.
const meta = JSON.parse(run('cargo', ['metadata', '--format-version', '1', '--locked', '--filter-platform', triple]));
const packages = new Map(meta.packages.map((p) => [p.id, p]));
const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
const seen = new Set();
const todo = meta.packages.filter((p) => ['opendeck-desktop', 'opendeck-cli'].includes(p.name)).map((p) => p.id);
while (todo.length) {
  const id = todo.pop();
  if (seen.has(id)) continue;
  seen.add(id);
  for (const d of nodes.get(id).deps) if (d.dep_kinds.some((k) => k.kind === null)) todo.push(d.pkg);
}
for (const id of seen) {
  const p = packages.get(id);
  if (p.source) found.push({ name: p.name, version: p.version, licence: p.license ?? 'voir le texte', url: p.repository ?? '', texts: textsIn(dirname(p.manifest_path)) });
}

// Interface : dépendances de production, elles-mêmes comprises.
const visit = (dir, names, done) => {
  for (const name of names) {
    let at = dir;
    while (!existsSync(join(at, 'node_modules', name, 'package.json'))) {
      if (dirname(at) === at) throw new Error(`${name} introuvable depuis ${dir}`);
      at = dirname(at);
    }
    const real = realpathSync(join(at, 'node_modules', name));
    if (done.has(real)) continue;
    done.add(real);
    const p = JSON.parse(readFileSync(join(real, 'package.json'), 'utf8'));
    const url = typeof p.repository === 'string' ? p.repository : (p.repository?.url ?? '');
    found.push({ name: p.name, version: p.version, licence: p.license ?? 'voir le texte', url, texts: textsIn(real) });
    visit(real, Object.keys(p.dependencies ?? {}), done);
  }
};
const ui = join(root, 'apps/desktop');
visit(ui, Object.keys(JSON.parse(readFileSync(join(ui, 'package.json'), 'utf8')).dependencies), new Set());

// Code C et C++ recopié dans le dépôt.
const vendored = join(root, 'crates/stretch/vendor');
for (const e of readdirSync(vendored, { withFileTypes: true })) {
  if (e.isDirectory()) found.push({ name: e.name, version: '', licence: 'MIT', url: '', texts: textsIn(join(vendored, e.name)) });
}

found.sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
// Beaucoup de paquets partagent mot pour mot le même texte : chacun n'est écrit qu'une fois.
const texts = new Map();
for (const f of found) for (const t of f.texts) texts.set(t, [...(texts.get(t) ?? []), `${f.name} ${f.version}`.trim()]);

const rule = '='.repeat(80);
const body = [
  'OpenDeck Pro est distribué sous licence MIT. Il contient les composants libres suivants.',
  'Les composants sous MPL-2.0 sont utilisés sans modification ; leur code source est à l’adresse indiquée.',
  '',
  ...found.map((f) => `- ${f.name} ${f.version} : ${f.licence}${f.url ? ` (${f.url})` : ''}`),
  ...[...texts].flatMap(([t, who]) => ['', rule, ...who, rule, '', t]),
  '',
].join('\n');
writeFileSync(out, body);
const bare = found.filter((f) => !f.texts.length);
console.log(`${found.length} composants, ${texts.size} textes, ${bare.length} sans fichier de licence dans leur paquet`);
