#!/usr/bin/env node
'use strict';

// The `scribe` command of the npm package: runs the verified native binary with the caller's
// arguments and standard streams, and ends with its exit status or terminating signal.

const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawn, spawnSync } = require('node:child_process');

const PKG_ROOT = path.resolve(__dirname, '..');
const DEFAULT_BIN = path.join(PKG_ROOT, 'binaries', 'scribe');
const INSTALLER = path.join(PKG_ROOT, 'scripts', 'install-binary.js');
// Signals passed on to the binary when only this process receives them.
const FORWARDED_SIGNALS = ['SIGINT', 'SIGTERM', 'SIGHUP'];

function main() {
  const binary = resolveBinary();
  let child;

  // The binary stays in the caller's process group, so it keeps the terminal and job control
  // (docs/design/scribe/4_decisions.md, "The npm package is a download proxy").
  try {
    child = spawn(binary, process.argv.slice(2), { stdio: 'inherit' });
  } catch (err) {
    fail(`failed to launch ${binary}: ${err.message}`);
  }

  for (const signal of FORWARDED_SIGNALS) {
    process.on(signal, () => child.kill(signal));
  }

  child.on('error', (err) => fail(`failed to launch ${binary}: ${err.message}`));
  child.on('exit', (code, signal) => {
    if (signal === null) process.exit(code);

    // Raise the same signal here so the caller sees it. Node ignores some signals (SIGPIPE),
    // which leaves the shell's status for them, 128 plus the signal number.
    process.exitCode = 128 + os.constants.signals[signal];
    process.removeAllListeners(signal);
    process.kill(process.pid, signal);
  });
}

function resolveBinary() {
  if (process.env.SCRIBE_BINARY) return process.env.SCRIBE_BINARY;
  if (fs.existsSync(DEFAULT_BIN)) return DEFAULT_BIN;

  // npm skips postinstall under `--ignore-scripts` and, from npm 12, until it is approved. The
  // installer writes to stderr only here, so the command's standard output stays the binary's.
  process.stderr.write('scribe (npm): binary not found, attempting download...\n');
  const result = spawnSync(process.execPath, [INSTALLER], { stdio: ['ignore', 2, 2] });

  if (result.status !== 0 || !fs.existsSync(DEFAULT_BIN)) {
    fail(
      'binary install failed. Set SCRIBE_BINARY to a local scribe binary, or reinstall the package.',
      result.status || 1
    );
  }

  return DEFAULT_BIN;
}

function fail(message, status = 1) {
  process.stderr.write(`scribe (npm): ${message}\n`);
  process.exit(status);
}

main();
