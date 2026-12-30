#!/usr/bin/env node
// Écrit release/latest.json, le fichier que l'application lit pour savoir si une version plus récente existe.
// Refuse de l'écrire si un paquet manque ou si une signature ne correspond pas à la clé inscrite dans l'application :
// une version que personne ne pourrait installer ne doit pas être annoncée.
// Usage : node scripts/manifest.mjs 0.1.1 notes.md [release]
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { check, publicKey, updater } from './minisign.mjs';

const TARGETS = {
  'windows-x86_64-nsis': '_x64-setup.exe',
  'windows-x86_64-msi': '_x64_fr-FR.msi',
  'linux-x86_64-appimage': '_amd64.AppImage',
  'linux-x86_64-deb': '_amd64.deb',
  'darwin-aarch64-app': '_aarch64.app.tar.gz',
  'darwin-x86_64-app': '_x64.app.tar.gz',
};

const [version, notes, dir = 'release'] = process.argv.slice(2);
if (!/^\d+\.\d+\.\d+$/.test(version ?? '') || !notes) {
  console.error('Usage : manifest.mjs x.y.z notes.md [dossier]');
  process.exit(2);
}
const conf = updater();
const repo = /^https:\/\/github\.com\/[^/]+\/[^/]+/.exec(conf.endpoints[0])[0];
const pub = publicKey(conf.pubkey);

const files = readdirSync(dir);
const platforms = Object.fromEntries(
  Object.entries(TARGETS).map(([target, end]) => {
    const name = files.find((f) => f.endsWith(end));
    if (!name || !files.includes(`${name}.sig`)) throw new Error(`paquet ou signature absent pour ${target}`);
    const signature = readFileSync(join(dir, `${name}.sig`), 'utf8').trim();
    const trusted = check(join(dir, name), signature, pub);
    if (trusted === null) throw new Error(`${name} : signature refusée, l'application n'accepterait pas ce paquet`);
    if (!trusted.split('\t').includes(`version:${version}`)) throw new Error(`${name} : signé pour une autre version (${trusted})`);
    return [target, { signature, url: `${repo}/releases/download/v${version}/${name}` }];
  }),
);
const latest = { version, notes: readFileSync(notes, 'utf8').trim(), pub_date: new Date().toISOString(), platforms };
writeFileSync(join(dir, 'latest.json'), `${JSON.stringify(latest, null, 2)}\n`);
console.log(`${dir}/latest.json : version ${version}, ${Object.keys(platforms).length} paquets signés et vérifiés`);
