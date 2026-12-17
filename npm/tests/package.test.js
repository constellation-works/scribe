'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { execFileSync } = require('node:child_process');

const pkg = require('../package.json');

const REPO_ROOT = path.resolve(__dirname, '../..');
const NPM_ROOT = path.resolve(__dirname, '..');
const PACKED_FILES = [
  'LICENSE',
  'README.md',
  'bin/scribe.js',
  'package.json',
  'scripts/install-binary.js',
  'scripts/release-signing.pub',
];
// The first bytes of ELF and Mach-O (thin and universal) executables.
const NATIVE_MAGIC = ['7f454c46', 'cffaedfe', 'cefaedfe', 'feedfacf', 'feedface', 'cafebabe'];

function workspaceField(field) {
  const manifest = fs.readFileSync(path.join(REPO_ROOT, 'Cargo.toml'), 'utf8');
  const section = manifest.split('[workspace.package]')[1].split(/\n\[/)[0];
  const match = section.match(new RegExp(`^${field}\\s*=\\s*"([^"]+)"`, 'm'));
  assert.ok(match, `Cargo.toml [workspace.package] has no ${field}`);

  return match[1];
}

test('the package version equals the Scribe workspace version', () => {
  assert.equal(pkg.version, workspaceField('version'));
  assert.match(pkg.version, /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/);
});

test('the package takes its binaries from the workspace repository', () => {
  const repository = workspaceField('repository');

  assert.equal(`https://github.com/${pkg.config.scribe.binaryRepo}`, repository);
  assert.equal(pkg.repository.url, `git+${repository}.git`);
  assert.equal(pkg.license, workspaceField('license'));
});

test('the package has the published name, command and install hook', () => {
  assert.equal(pkg.name, '@orbit-tools/scribe');
  assert.deepEqual(pkg.bin, { scribe: 'bin/scribe.js' });
  assert.equal(pkg.scripts.postinstall, 'node scripts/install-binary.js');
  assert.deepEqual(pkg.os, ['darwin', 'linux']);
  assert.deepEqual(pkg.cpu, ['x64', 'arm64']);
  assert.equal(pkg.publishConfig.access, 'public');
});

test('the package has no dependencies', () => {
  for (const field of Object.keys(pkg)) {
    assert.doesNotMatch(field, /dependencies$/i);
  }
});

test('the license file matches the repository license', () => {
  assert.equal(
    fs.readFileSync(path.join(NPM_ROOT, 'LICENSE'), 'utf8'),
    fs.readFileSync(path.join(REPO_ROOT, 'LICENSE'), 'utf8')
  );
});

test('the packed archive holds no native binary and exposes the command', (context) => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'scribe-npm-pack-'));
  context.after(() => fs.rmSync(root, { recursive: true, force: true }));

  // Pack a copy that holds what a local install or build could leave behind.
  const source = path.join(root, 'source');
  fs.cpSync(NPM_ROOT, source, { recursive: true });
  for (const stray of ['binaries/scribe', 'scribe-x86_64-unknown-linux-gnu']) {
    fs.mkdirSync(path.dirname(path.join(source, stray)), { recursive: true });
    fs.writeFileSync(path.join(source, stray), Buffer.from(NATIVE_MAGIC[0], 'hex'));
  }

  fs.writeFileSync(path.join(root, 'npmrc'), '');
  const stdout = execFileSync(
    'npm',
    ['pack', source, '--ignore-scripts', '--json', '--offline', '--pack-destination', root],
    {
      cwd: root,
      encoding: 'utf8',
      timeout: 60000,
      env: {
        ...process.env,
        HOME: root,
        npm_config_cache: path.join(root, 'cache'),
        npm_config_userconfig: path.join(root, 'npmrc'),
        npm_config_update_notifier: 'false',
      },
    }
  );
  const parsed = JSON.parse(stdout);
  // npm 11 prints an array of rows; npm 12 an object keyed by package name.
  const row = Array.isArray(parsed) ? parsed[0] : Object.values(parsed)[0];

  assert.equal(row.name, pkg.name);
  assert.equal(row.version, pkg.version);
  assert.deepEqual(row.files.map((file) => file.path).sort(), PACKED_FILES);

  const unpacked = path.join(root, 'unpacked');
  fs.mkdirSync(unpacked);
  // npm versions disagree on the reported filename of a scoped package, so find the file.
  const archives = fs.readdirSync(root).filter((name) => name.endsWith('.tgz'));
  assert.equal(archives.length, 1);
  execFileSync('tar', ['-xzf', path.join(root, archives[0]), '-C', unpacked], { timeout: 60000 });

  for (const file of PACKED_FILES) {
    const magic = fs.readFileSync(path.join(unpacked, 'package', file)).subarray(0, 4);
    assert.ok(!NATIVE_MAGIC.includes(magic.toString('hex')), `${file} is a native binary`);
  }

  const command = path.join(unpacked, 'package', pkg.bin.scribe);
  assert.ok(fs.statSync(command).mode & 0o100, 'the packed command must be executable');
  assert.ok(fs.readFileSync(command, 'utf8').startsWith('#!/usr/bin/env node\n'));
});

test('the packaged verification key matches the release key', () => {
  assert.deepEqual(fs.readFileSync(path.join(NPM_ROOT, 'scripts/release-signing.pub')),
    fs.readFileSync(path.join(REPO_ROOT, 'release-signing.pub')));
});
