#!/usr/bin/env node
// Prints the next release version (no "v" prefix) from the highest existing `v*` git tag.
// Usage: node scripts/release/next-version.mjs [patch|minor|major]   (default: patch)
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';

const bump = (process.argv[2] || 'patch').toLowerCase();
if (!['patch', 'minor', 'major'].includes(bump)) {
  console.error(`Unknown bump "${bump}". Use patch, minor or major.`);
  process.exit(1);
}

let tags = [];
try {
  tags = execFileSync('git', ['tag', '--list', 'v*'], { encoding: 'utf8' }).split(/\r?\n/);
} catch {
  // not a git checkout: fall through to package.json
}

const versions = tags
  .map((tag) => /^v(\d+)\.(\d+)\.(\d+)$/.exec(tag.trim()))
  .filter(Boolean)
  .map((m) => [Number(m[1]), Number(m[2]), Number(m[3])]);

let base;
if (versions.length) {
  versions.sort((a, b) => a[0] - b[0] || a[1] - b[1] || a[2] - b[2]);
  base = versions[versions.length - 1];
} else {
  const pkg = JSON.parse(readFileSync(new URL('../../package.json', import.meta.url), 'utf8'));
  const m = /^(\d+)\.(\d+)\.(\d+)/.exec(pkg.version);
  if (!m) {
    console.error('No v* tags and package.json has no semver version.');
    process.exit(1);
  }
  base = [Number(m[1]), Number(m[2]), Number(m[3])];
}

let [major, minor, patch] = base;
if (bump === 'major') { major += 1; minor = 0; patch = 0; }
else if (bump === 'minor') { minor += 1; patch = 0; }
else { patch += 1; }

console.log(`${major}.${minor}.${patch}`);
