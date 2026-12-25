#!/usr/bin/env node
// Stamps one release version into every version file of the project.
// Usage: node scripts/release/set-version.mjs <X.Y.Z>
import { readFileSync, writeFileSync, existsSync } from 'node:fs';
import { resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const version = (process.argv[2] || '').replace(/^v/, '');
const m = /^(\d+)\.(\d+)\.(\d+)$/.exec(version);
if (!m) {
  console.error('Usage: set-version.mjs <X.Y.Z>');
  process.exit(1);
}
const versionCode = Number(m[1]) * 1_000_000 + Number(m[2]) * 1_000 + Number(m[3]);
const root = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');

function edit(rel, fn) {
  const file = resolve(root, rel);
  if (!existsSync(file)) return;
  const before = readFileSync(file, 'utf8');
  const after = fn(before);
  if (after === before) {
    console.log(`  unchanged ${rel}`);
    return;
  }
  writeFileSync(file, after);
  console.log(`  stamped   ${rel}`);
}

function replaceOnce(text, re, replacement, label) {
  if (!re.test(text)) throw new Error(`Pattern for ${label} not found`);
  return text.replace(re, replacement);
}

console.log(`Stamping ${version} (versionCode ${versionCode})`);

edit('package.json', (t) => replaceOnce(t, /("version"\s*:\s*")[^"]+(")/, `$1${version}$2`, 'package.json'));

edit('package-lock.json', (t) => {
  const json = JSON.parse(t);
  json.version = version;
  if (json.packages && json.packages['']) json.packages[''].version = version;
  const eol = t.includes('\r\n') ? '\r\n' : '\n';
  return JSON.stringify(json, null, 2).replace(/\n/g, eol) + (t.endsWith('\n') ? eol : '');
});

edit('src-tauri/tauri.conf.json', (t) =>
  replaceOnce(t, /("version"\s*:\s*")[^"]+(")/, `$1${version}$2`, 'tauri.conf.json'));

edit('src-tauri/Cargo.toml', (t) =>
  replaceOnce(t, /(\[package\][^\[]*?\nversion\s*=\s*")[^"]+(")/, `$1${version}$2`, 'Cargo.toml'));

edit('src-tauri/Cargo.lock', (t) =>
  t.replace(/(name = "controlon-desktop"\r?\nversion = ")[^"]+(")/, `$1${version}$2`));

edit('android/app/build.gradle.kts', (t) => {
  let out = replaceOnce(t, /(versionName\s*=\s*")[^"]+(")/, `$1${version}$2`, 'versionName');
  out = replaceOnce(out, /(versionCode\s*=\s*)\d+/, `$1${versionCode}`, 'versionCode');
  return out;
});

// Website download links carry the version in the asset file name.
edit('site/index.html', (t) =>
  t
    .replace(/ControlON-\d+\.\d+\.\d+-windows-x64-setup\.exe/g, `ControlON-${version}-windows-x64-setup.exe`)
    .replace(/ControlON-\d+\.\d+\.\d+-android-universal\.apk/g, `ControlON-${version}-android-universal.apk`));

edit('site/llms-full.txt', (t) =>
  t
    .replace(/ControlON-\d+\.\d+\.\d+-windows-x64-setup\.exe/g, `ControlON-${version}-windows-x64-setup.exe`)
    .replace(/ControlON-\d+\.\d+\.\d+-android-universal\.apk/g, `ControlON-${version}-android-universal.apk`));
