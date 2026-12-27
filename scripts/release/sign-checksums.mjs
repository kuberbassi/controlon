#!/usr/bin/env node
// Optional Ed25519 detached signing for release checksums (zero external deps; uses Node crypto).
//
// Usage:
//   Generate a new keypair (run locally, never commit the private key):
//     node scripts/release/sign-checksums.mjs --generate
//
//   Sign a checksums file in CI (reads UPDATE_SIGNING_PRIVATE_KEY base64 PKCS8 DER from env):
//     node scripts/release/sign-checksums.mjs path/to/checksums-sha256.txt
//     -> skips cleanly with exit 0 if UPDATE_SIGNING_PRIVATE_KEY is unset.
//
//   Verify a detached signature:
//     node scripts/release/sign-checksums.mjs --verify checksums-sha256.txt checksums-sha256.txt.sig <pubKeyBase64>

import { generateKeyPairSync, createPrivateKey, createPublicKey, sign, verify } from 'node:crypto';
import { readFileSync, writeFileSync, existsSync } from 'node:fs';

const args = process.argv.slice(2);

if (args[0] === '--generate') {
  const { privateKey, publicKey } = generateKeyPairSync('ed25519');
  const privB64 = privateKey.export({ format: 'der', type: 'pkcs8' }).toString('base64');
  const pubB64 = publicKey.export({ format: 'der', type: 'spki' }).toString('base64');
  console.log('=== Ed25519 Update Signing Keypair Generated ===');
  console.log('Store PRIVATE key in Bitwarden + GitHub Actions secret UPDATE_SIGNING_PRIVATE_KEY:');
  console.log(`UPDATE_SIGNING_PRIVATE_KEY=${privB64}`);
  console.log('');
  console.log('Safe to publish/commit PUBLIC key in your app/updater/docs:');
  console.log(`UPDATE_SIGNING_PUBLIC_KEY=${pubB64}`);
  process.exit(0);
}

if (args[0] === '--verify') {
  const [, dataPath, sigPath, pubB64] = args;
  if (!dataPath || !sigPath || !pubB64) {
    console.error('Usage: node scripts/release/sign-checksums.mjs --verify <file> <file.sig> <pubKeyBase64>');
    process.exit(1);
  }
  const data = readFileSync(dataPath);
  const sig = Buffer.from(readFileSync(sigPath, 'utf8').trim(), 'base64');
  const pubKey = createPublicKey({ key: Buffer.from(pubB64.trim(), 'base64'), format: 'der', type: 'spki' });
  const ok = verify(null, data, pubKey, sig);
  if (!ok) {
    console.error('ERROR: Ed25519 signature verification FAILED.');
    process.exit(1);
  }
  console.log(`OK: Ed25519 signature verified for ${dataPath}`);
  process.exit(0);
}

const targetPath = args[0];
if (!targetPath) {
  console.error('Usage: node scripts/release/sign-checksums.mjs <checksums-file>');
  process.exit(1);
}
if (!existsSync(targetPath)) {
  console.error(`ERROR: File not found: ${targetPath}`);
  process.exit(1);
}

const privB64 = (process.env.UPDATE_SIGNING_PRIVATE_KEY || '').trim();
if (!privB64) {
  console.log('::notice::UPDATE_SIGNING_PRIVATE_KEY secret not set; skipping optional Ed25519 signature.');
  process.exit(0);
}

const privKey = createPrivateKey({ key: Buffer.from(privB64, 'base64'), format: 'der', type: 'pkcs8' });
const pubKey = createPublicKey(privKey);
const data = readFileSync(targetPath);
const sig = sign(null, data, privKey);
if (!verify(null, data, pubKey, sig)) {
  console.error('ERROR: Generated Ed25519 signature failed self-verification.');
  process.exit(1);
}

const sigPath = `${targetPath}.sig`;
writeFileSync(sigPath, `${sig.toString('base64')}\n`, 'utf8');
console.log(`Signed ${targetPath} -> ${sigPath}`);
