#!/usr/bin/env node
// Dit si la clé privée de TAURI_SIGNING_PRIVATE_KEY est bien celle dont l'application connaît la moitié publique.
// Signe un fichier jetable et vérifie la signature : la clé elle-même n'est ni lue ici, ni affichée.
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { check, publicKey, root, updater } from './minisign.mjs';

if (!process.env.TAURI_SIGNING_PRIVATE_KEY) {
  console.error('TAURI_SIGNING_PRIVATE_KEY est vide.');
  process.exit(2);
}
const dir = mkdtempSync(join(tmpdir(), 'opendeck-cle-'));
try {
  const probe = join(dir, 'essai.bin');
  writeFileSync(probe, 'essai de signature');
  const env = { ...process.env, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD ?? '' };
  const cli = join(root, 'apps/desktop/node_modules/@tauri-apps/cli/tauri.js');
  try {
    // Sortie gardée pour nous : le message d'erreur d'un outil tiers ne doit pas pouvoir recopier la clé.
    execFileSync(process.execPath, [cli, 'signer', 'sign', probe], { env, stdio: 'pipe', timeout: 60_000 });
  } catch {
    console.error('Cette clé ne signe pas : fichier incomplet, ou mot de passe à fournir dans TAURI_SIGNING_PRIVATE_KEY_PASSWORD.');
    process.exit(1);
  }
  const pub = publicKey(process.env.OPENDECK_PUBKEY || updater().pubkey);
  if (check(probe, readFileSync(`${probe}.sig`, 'utf8'), pub) === null) {
    console.error("Cette clé n'est pas celle de l'application : les versions installées refuseraient ce qu'elle signe.");
    process.exit(1);
  }
  console.log("Clé reconnue : elle correspond à celle de l'application.");
} finally {
  rmSync(dir, { recursive: true, force: true });
}
