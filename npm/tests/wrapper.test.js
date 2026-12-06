'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawn } = require('node:child_process');

const WRAPPER = path.resolve(__dirname, '../bin/scribe.js');
const DEADLINE_MS = 15000;

function scratch(context) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'scribe-npm-wrapper-'));
  context.after(() => fs.rmSync(root, { recursive: true, force: true }));

  return root;
}

function shellBinary(context, body) {
  const root = scratch(context);
  const binary = path.join(root, 'scribe');
  fs.writeFileSync(binary, `#!/bin/sh\n${body}\n`, { mode: 0o755 });

  return { root, binary };
}

// A copy of the shim with its own `binaries/` and installer, as npm lays the package out.
function packageCopy(context, installer) {
  const root = scratch(context);
  fs.mkdirSync(path.join(root, 'bin'));
  fs.mkdirSync(path.join(root, 'scripts'));
  fs.copyFileSync(WRAPPER, path.join(root, 'bin/scribe.js'));
  fs.writeFileSync(path.join(root, 'scripts/install-binary.js'), installer);

  return { root, wrapper: path.join(root, 'bin/scribe.js') };
}

// Starts the shim. The test owns the process: it is killed when the test ends, and a deadline
// bounds the wait.
function start(context, args, { wrapper = WRAPPER, env = {} } = {}) {
  const childEnv = { ...process.env, ...env };

  for (const name of ['SCRIBE_BINARY', 'SCRIBE_SKIP_DOWNLOAD', 'SCRIBE_ROOT']) {
    if (!(name in env)) delete childEnv[name];
  }

  const child = spawn(process.execPath, [wrapper, ...args], {
    env: childEnv,
    timeout: DEADLINE_MS,
    killSignal: 'SIGKILL',
  });
  context.after(() => child.kill('SIGKILL'));

  const stdout = [];
  const stderr = [];
  child.stdout.on('data', (chunk) => stdout.push(chunk));
  child.stderr.on('data', (chunk) => stderr.push(chunk));

  const done = new Promise((resolve, reject) => {
    child.on('error', reject);
    child.on('close', (code, signal) => {
      resolve({
        code,
        signal,
        stdout: Buffer.concat(stdout),
        stderr: Buffer.concat(stderr).toString('utf8'),
      });
    });
  });

  return { child, done };
}

function run(context, args, options) {
  const { child, done } = start(context, args, options);
  child.stdin.end();

  return done;
}

test('arguments reach the binary unchanged and in order', async (context) => {
  const { binary } = shellBinary(context, 'for arg in "$@"; do printf "[%s]\\n" "$arg"; done');
  const args = ['entry', 'list', '--json', '', 'two words', '--root=x y', '--', '-v', '$HOME', 'é'];
  const out = await run(context, args, { env: { SCRIBE_BINARY: binary } });

  assert.equal(out.code, 0, out.stderr);
  assert.equal(out.stdout.toString('utf8'), args.map((arg) => `[${arg}]\n`).join(''));
  assert.equal(out.stderr, '');
});

test('standard input and output pass through byte for byte', async (context) => {
  const { binary } = shellBinary(context, 'exec cat');
  const { child, done } = start(context, [], { env: { SCRIBE_BINARY: binary } });
  const input = Buffer.from([0, 1, 2, 10, 13, 255, 254, 0]);
  child.stdin.end(input);
  const out = await done;

  assert.equal(out.code, 0, out.stderr);
  assert.deepEqual(out.stdout, input);
});

test('the binary exit status and streams are the command exit status and streams', async (context) => {
  const { binary } = shellBinary(context, 'echo out; echo err >&2; exit "$1"');

  for (const code of [0, 1, 2, 64, 127, 255]) {
    const out = await run(context, [String(code)], { env: { SCRIBE_BINARY: binary } });

    assert.equal(out.code, code);
    assert.equal(out.stdout.toString('utf8'), 'out\n');
    assert.equal(out.stderr, 'err\n');
  }
});

test('the environment reaches the binary', async (context) => {
  const { binary } = shellBinary(context, 'printf "%s" "$SCRIBE_ROOT"');
  const env = { SCRIBE_BINARY: binary, SCRIBE_ROOT: '/a root' };
  const out = await run(context, [], { env });

  assert.equal(out.stdout.toString('utf8'), '/a root');
});

for (const signal of ['SIGTERM', 'SIGINT', 'SIGHUP', 'SIGKILL']) {
  test(`a binary ended by ${signal} ends the command with ${signal}`, async (context) => {
    const { binary } = shellBinary(context, `kill -${signal.slice(3)} $$`);
    const out = await run(context, [], { env: { SCRIBE_BINARY: binary } });

    assert.equal(out.signal, signal);
  });
}

test('a signal Node ignores still ends the command with 128 plus its number', async (context) => {
  const { binary } = shellBinary(context, 'kill -PIPE $$');
  const out = await run(context, [], { env: { SCRIBE_BINARY: binary } });

  assert.equal(out.signal, null);
  assert.equal(out.code, 128 + os.constants.signals.SIGPIPE);
});

for (const signal of ['SIGTERM', 'SIGINT', 'SIGHUP']) {
  test(`${signal} sent to the command alone reaches the binary`, async (context) => {
    const root = scratch(context);
    const binary = path.join(root, 'scribe');
    // The binary exits 42 on the signal, and 1 if the signal never arrives.
    fs.writeFileSync(
      binary,
      `#!${process.execPath}
process.on('${signal}', () => process.exit(42));
setTimeout(() => process.exit(1), 10000);
process.stdout.write('ready');
`,
      { mode: 0o755 }
    );
    const { child, done } = start(context, [], { env: { SCRIBE_BINARY: binary } });
    child.stdout.once('data', () => child.kill(signal));
    const out = await done;

    assert.equal(out.code, 42, out.stderr);
  });
}

test('a binary that cannot be launched is reported with its path', async (context) => {
  const { root } = shellBinary(context, 'exit 0');
  const notExecutable = path.join(root, 'plain');
  fs.writeFileSync(notExecutable, 'not a program', { mode: 0o644 });

  for (const binary of [path.join(root, 'absent'), notExecutable]) {
    const out = await run(context, ['--version'], { env: { SCRIBE_BINARY: binary } });

    assert.equal(out.code, 1);
    assert.ok(out.stderr.includes(`failed to launch ${binary}`), out.stderr);
  }
});

test('an installed binary runs without calling the installer', async (context) => {
  const { root, wrapper } = packageCopy(context, 'process.exit(3);\n');
  fs.mkdirSync(path.join(root, 'binaries'));
  fs.writeFileSync(path.join(root, 'binaries/scribe'), '#!/bin/sh\necho installed\n', {
    mode: 0o755,
  });
  const out = await run(context, [], { wrapper });

  assert.equal(out.code, 0, out.stderr);
  assert.equal(out.stdout.toString('utf8'), 'installed\n');
  assert.equal(out.stderr, '');
});

test('a first run installs the binary and keeps standard output the binary\'s', async (context) => {
  const installer = `
const fs = require('node:fs');
const path = require('node:path');
console.log('installer stdout');
console.error('installer stderr');
const dir = path.join(__dirname, '..', 'binaries');
fs.mkdirSync(dir);
fs.writeFileSync(path.join(dir, 'scribe'), '#!/bin/sh\\ncat\\n', { mode: 0o755 });
`;
  const { wrapper } = packageCopy(context, installer);
  const { child, done } = start(context, [], { wrapper });
  child.stdin.end('hook payload\n');
  const out = await done;

  assert.equal(out.code, 0, out.stderr);
  // The installer neither consumed the input nor wrote to the output.
  assert.equal(out.stdout.toString('utf8'), 'hook payload\n');
  assert.match(out.stderr, /binary not found, attempting download/);
  assert.match(out.stderr, /installer stdout\ninstaller stderr/);
});

// The command `scribe update` prints when npm upgraded the package but ran no postinstall
// (crates/scribe-core/src/apps/update/flow.rs, `NPM_RECOVERY_ENV`). `env -u` clears the wrapper's
// two download overrides for that one command.
const RECOVERY_ENV = ['env', '-u', 'SCRIBE_BINARY', '-u', 'SCRIBE_SKIP_DOWNLOAD'];

// Stands in for the package's installer: like the real one (scripts/install-binary.js, `main`) it
// installs nothing when either override is set, and otherwise writes a binary offline.
const OVERRIDE_AWARE_INSTALLER = `
const fs = require('node:fs');
const path = require('node:path');
if (process.env.SCRIBE_SKIP_DOWNLOAD === '1' || process.env.SCRIBE_BINARY) process.exit(0);
const dir = path.join(__dirname, '..', 'binaries');
fs.mkdirSync(dir);
fs.writeFileSync(path.join(dir, 'scribe'), '#!/bin/sh\\necho "package binary: $*"\\n', { mode: 0o755 });
`;

for (const override of [
  { SCRIBE_BINARY: '/bin/echo' },
  { SCRIBE_SKIP_DOWNLOAD: '1' },
]) {
  const [name] = Object.keys(override);

  test(`the recovery command downloads the package binary despite ${name}`, async (context) => {
    const args = ['update', '--version', '9.9.9', '--target', 'a project'];
    const env = { ...process.env, ...override };
    const recover = (wrapper) =>
      new Promise((resolve, reject) => {
        const [command, ...flags] = RECOVERY_ENV;
        const child = spawn(command, [...flags, process.execPath, wrapper, ...args], {
          env,
          timeout: DEADLINE_MS,
          killSignal: 'SIGKILL',
          stdio: ['ignore', 'pipe', 'pipe'],
        });
        context.after(() => child.kill('SIGKILL'));
        const stdout = [];
        const stderr = [];
        child.stdout.on('data', (chunk) => stdout.push(chunk));
        child.stderr.on('data', (chunk) => stderr.push(chunk));
        child.on('error', reject);
        child.on('close', (code) =>
          resolve({
            code,
            stdout: Buffer.concat(stdout).toString('utf8'),
            stderr: Buffer.concat(stderr).toString('utf8'),
          })
        );
      });

    // Without the prefix the setting wins, which is the shim's documented behavior.
    const plain = packageCopy(context, OVERRIDE_AWARE_INSTALLER);
    const without = await run(context, args, { wrapper: plain.wrapper, env: override });

    assert.equal(fs.existsSync(path.join(plain.root, 'binaries/scribe')), false);
    assert.ok(without.code !== 0 || without.stdout.length > 0, 'the setting changes the run');
    assert.doesNotMatch(without.stdout.toString('utf8'), /package binary/);

    // With it, the package's own binary is downloaded, installed and run with the arguments.
    const copy = packageCopy(context, OVERRIDE_AWARE_INSTALLER);
    const out = await recover(copy.wrapper);

    assert.equal(out.code, 0, out.stderr);
    assert.equal(out.stdout, `package binary: ${args.join(' ')}\n`);
    assert.equal(fs.existsSync(path.join(copy.root, 'binaries/scribe')), true);
  });
}

test('a first run whose install fails exits with the installer status', async (context) => {
  const { wrapper } = packageCopy(context, 'console.error("installer ran"); process.exit(3);\n');
  const out = await run(context, ['--version'], { wrapper });

  assert.equal(out.code, 3);
  assert.equal(out.stdout.length, 0);
  assert.match(out.stderr, /installer ran/);
  assert.match(out.stderr, /binary install failed\. Set SCRIBE_BINARY/);
});

test('an installer that installs nothing fails the command', async (context) => {
  const { wrapper } = packageCopy(context, '');
  const out = await run(context, ['--version'], { wrapper });

  assert.equal(out.code, 1);
  assert.match(out.stderr, /binary install failed/);
});

// An installer that reports readiness on stderr, then holds until `release` exists before it
// installs the binary. It records its pid in `pid`.
function heldInstaller({ ignoreTerm = false } = {}) {
  return `
const fs = require('node:fs');
const path = require('node:path');
const hold = path.join(__dirname, '..', 'hold');
${ignoreTerm ? "process.on('SIGTERM', () => {});" : ''}
fs.writeFileSync(path.join(hold, 'pid'), String(process.pid));
console.error('installer ready');
const timer = setInterval(() => {
  if (!fs.existsSync(path.join(hold, 'release'))) return;
  clearInterval(timer);
  const dir = path.join(__dirname, '..', 'binaries');
  fs.mkdirSync(dir);
  fs.writeFileSync(path.join(dir, 'scribe'), '#!/bin/sh\\necho installed\\n', { mode: 0o755 });
}, 10);
`;
}

function waitForStderr(child, pattern) {
  return new Promise((resolve) => {
    let seen = '';
    child.stderr.on('data', (chunk) => {
      seen += chunk;
      if (pattern.test(seen)) resolve();
    });
  });
}

function alive(pid) {
  try {
    process.kill(pid, 0);

    return true;
  } catch {
    return false;
  }
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

for (const [signal, ignoreTerm] of [
  ['SIGTERM', false],
  ['SIGINT', false],
  ['SIGHUP', false],
  ['SIGTERM', true],
]) {
  const title = ignoreTerm ? 'an installer that ignores SIGTERM' : 'a held installer';
  test(`${signal} sent to the command alone stops and reaps ${title}`, async (context) => {
    const { root, wrapper } = packageCopy(context, heldInstaller({ ignoreTerm }));
    fs.mkdirSync(path.join(root, 'hold'));
    const { child, done } = start(context, [], { wrapper });
    child.stdin.end();
    await waitForStderr(child, /installer ready/);
    const installerPid = Number(fs.readFileSync(path.join(root, 'hold/pid'), 'utf8'));
    child.kill(signal);
    const out = await done;

    assert.equal(out.signal, signal, out.stderr);
    // The installer was reaped before the command returned, and cannot install now.
    assert.equal(alive(installerPid), false);
    fs.writeFileSync(path.join(root, 'hold/release'), '');
    await sleep(200);
    assert.equal(fs.existsSync(path.join(root, 'binaries/scribe')), false);
  });
}

test('a first run held at the installer finishes once the installer does', async (context) => {
  const { root, wrapper } = packageCopy(context, heldInstaller());
  fs.mkdirSync(path.join(root, 'hold'));
  const { child, done } = start(context, [], { wrapper });
  child.stdin.end();
  await waitForStderr(child, /installer ready/);
  fs.writeFileSync(path.join(root, 'hold/release'), '');
  const out = await done;

  assert.equal(out.code, 0, out.stderr);
  assert.equal(out.stdout.toString('utf8'), 'installed\n');
});
