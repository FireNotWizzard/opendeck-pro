// Signatures des mises à jour, au format minisign que Tauri emploie : contrôle sans dépendance.
import { createHash, createPublicKey, verify } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

export const root = join(dirname(fileURLToPath(import.meta.url)), '..');
export const updater = () => JSON.parse(readFileSync(join(root, 'apps/desktop/src-tauri/tauri.conf.json'), 'utf8')).plugins.updater;

const lines = (b64) => Buffer.from(b64, 'base64').toString('utf8').split('\n');

/** Clé publique : deux octets d'algorithme, huit d'identifiant, puis la clé. */
export function publicKey(b64) {
  const raw = Buffer.from(lines(b64)[1] ?? '', 'base64');
  const der = Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), raw.subarray(10)]);
  return { id: raw.subarray(2, 10), key: createPublicKey({ key: der, format: 'der', type: 'spki' }) };
}

/** Commentaire signé (nom de fichier, version) si la signature du fichier est bonne, sinon `null`. */
export function check(file, signature, pub) {
  const [, sig64 = '', comment = '', global64 = ''] = lines(signature);
  const sig = Buffer.from(sig64, 'base64');
  const trusted = comment.replace(/^trusted comment: /, '').trimEnd();
  const hash = createHash('blake2b512').update(readFileSync(file)).digest();
  const good =
    sig.subarray(0, 2).toString() === 'ED' &&
    sig.subarray(2, 10).equals(pub.id) &&
    verify(null, hash, pub.key, sig.subarray(10)) &&
    verify(null, Buffer.concat([sig.subarray(10), Buffer.from(trusted)]), pub.key, Buffer.from(global64, 'base64'));
  return good ? trusted : null;
}
