#!/usr/bin/env node
// Écrit release/latest.json, le fichier que l'application lit pour savoir si une version plus récente existe.
// Refuse de l'écrire si un paquet manque ou si une signature ne correspond pas à la clé inscrite dans l'application :
// une version que personne ne pourrait installer ne doit pas être annoncée.
// Usage : node scripts/manifest.mjs 0.1.1 notes.md [release]
import { createHash, createPublicKey, verify } from 'node:crypto';
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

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
const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const conf = JSON.parse(readFileSync(join(root, 'apps/desktop/src-tauri/tauri.conf.json'), 'utf8')).plugins.updater;
const repo = /^https:\/\/github\.com\/[^/]+\/[^/]+/.exec(conf.endpoints[0])[0];

// Format minisign : deux octets d'algorithme, huit d'identifiant de clé, puis la clé ou la signature.
const lines = (b64) => Buffer.from(b64, 'base64').toString('utf8').split('\n');
const key = Buffer.from(lines(conf.pubkey)[1], 'base64');
const pub = createPublicKey({ key: Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), key.subarray(10)]), format: 'der', type: 'spki' });

function check(file, signature) {
  const [, sig64, comment, global64] = lines(signature);
  const sig = Buffer.from(sig64, 'base64');
  const trusted = comment.replace(/^trusted comment: /, '');
  const hash = createHash('blake2b512').update(readFileSync(file)).digest();
  const good =
    sig.subarray(0, 2).toString() === 'ED' &&
    sig.subarray(2, 10).equals(key.subarray(2, 10)) &&
    verify(null, hash, pub, sig.subarray(10)) &&
    verify(null, Buffer.concat([sig.subarray(10), Buffer.from(trusted)]), pub, Buffer.from(global64, 'base64'));
  if (!good) throw new Error(`${file} : signature refusée, l'application n'accepterait pas ce paquet`);
  if (!trusted.split('\t').includes(`version:${version}`)) throw new Error(`${file} : signé pour une autre version (${trusted})`);
}

const files = readdirSync(dir);
const platforms = Object.fromEntries(
  Object.entries(TARGETS).map(([target, end]) => {
    const name = files.find((f) => f.endsWith(end));
    if (!name || !files.includes(`${name}.sig`)) throw new Error(`paquet ou signature absent pour ${target}`);
    const signature = readFileSync(join(dir, `${name}.sig`), 'utf8').trim();
    check(join(dir, name), signature);
    return [target, { signature, url: `${repo}/releases/download/v${version}/${name}` }];
  }),
);
const latest = { version, notes: readFileSync(notes, 'utf8').trim(), pub_date: new Date().toISOString(), platforms };
writeFileSync(join(dir, 'latest.json'), `${JSON.stringify(latest, null, 2)}\n`);
console.log(`${dir}/latest.json : version ${version}, ${Object.keys(platforms).length} paquets signés et vérifiés`);
