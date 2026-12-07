#!/usr/bin/env node
'use strict';

// The `scribe` command of the npm package: runs the verified native binary with the caller's
// arguments and standard streams, and ends with its exit status or terminating signal.

const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawn } = require('node:child_process');

const PKG_ROOT = path.resolve(__dirname, '..');
const DEFAULT_BIN = path.join(PKG_ROOT, 'binaries', 'scribe');
const INSTALLER = path.join(PKG_ROOT, 'scripts', 'install-binary.js');
// Signals passed on to the binary when only this process receives them.
const FORWARDED_SIGNALS = ['SIGINT', 'SIGTERM', 'SIGHUP'];
// How long a cancelled installer has to end before its group is killed.
const INSTALLER_GRACE_MS = 3000;

// What the shim is waiting on, so a signal sent to the shim alone reaches it.
const state = { signal: null, installer: null, child: null };

function main() {
  for (const signal of FORWARDED_SIGNALS) process.on(signal, () => onSignal(signal));

  resolveBinary().then(launch, (err) => fail(err.message));
}

function onSignal(signal) {
  state.signal ??= signal;

  if (state.child) state.child.kill(signal);
  else if (state.installer) stopInstaller(state.installer);
}

function launch(binary) {
  // A signal that arrived before the binary could start ends the command instead.
  if (state.signal) exitWithSignal(state.signal);

  // The binary stays in the caller's process group, so it keeps the terminal and job control
  // (docs/design/0-scribe/4_decisions.md, "The npm package is a download proxy").
  try {
    state.child = spawn(binary, process.argv.slice(2), { stdio: 'inherit' });
  } catch (err) {
    fail(`failed to launch ${binary}: ${err.message}`);
  }

  state.child.on('error', (err) => fail(`failed to launch ${binary}: ${err.message}`));
  state.child.on('exit', (code, signal) => {
    if (signal === null) process.exit(code);

    exitWithSignal(signal);
  });
}

// Raises the same signal here so the caller sees it. Node ignores some signals (SIGPIPE), which
// leaves the shell's status for them, 128 plus the signal number.
function exitWithSignal(signal) {
  process.exitCode = 128 + os.constants.signals[signal];
  process.removeAllListeners(signal);
  process.kill(process.pid, signal);
}

async function resolveBinary() {
  if (process.env.SCRIBE_BINARY) return process.env.SCRIBE_BINARY;
  if (fs.existsSync(DEFAULT_BIN)) return DEFAULT_BIN;

  // npm skips postinstall under `--ignore-scripts` and, from npm 12, until it is approved. The
  // installer writes to stderr only here, so the command's standard output stays the binary's.
  process.stderr.write('scribe (npm): binary not found, attempting download...\n');
  const status = await runInstaller();

  // A cancelled install never counts, even when it finished while it was being stopped.
  if (state.signal) exitWithSignal(state.signal);

  if (status !== 0 || !fs.existsSync(DEFAULT_BIN)) {
    fail(
      'binary install failed. Set SCRIBE_BINARY to a local scribe binary, or reinstall the package.',
      status || 1
    );
  }

  return DEFAULT_BIN;
}

// Runs the installer in a process group of its own. It has no stdin and needs no terminal, so
// the group lets a cancellation reach everything it started.
function runInstaller() {
  return new Promise((resolve) => {
    const installer = spawn(process.execPath, [INSTALLER], {
      stdio: ['ignore', 2, 2],
      detached: true,
    });
    state.installer = installer;
    installer.on('error', (err) => {
      process.stderr.write(`scribe (npm): failed to start the installer: ${err.message}\n`);
      resolve(null);
    });
    // `exit` follows the reaping of the installer. Sweep what it left in its group.
    installer.on('exit', (code) => {
      state.installer = null;
      clearTimeout(installer.killTimer);
      signalGroup(installer.pid, 'SIGKILL');
      resolve(code);
    });
    // A signal that arrived before the installer started.
    if (state.signal) stopInstaller(installer);
  });
}

// Asks the installer's group to end, then forces it once the grace period is over. The shim
// ends only after the installer is reaped, so nothing installs after the shim returns
// (STD-03@2 §R12, §R13).
function stopInstaller(installer) {
  if (installer.killTimer) return;

  signalGroup(installer.pid, 'SIGTERM');
  installer.killTimer = setTimeout(() => signalGroup(installer.pid, 'SIGKILL'), INSTALLER_GRACE_MS);
}

function signalGroup(pid, signal) {
  try {
    process.kill(-pid, signal);
  } catch {
    // The group is already gone.
  }
}

function fail(message, status = 1) {
  process.stderr.write(`scribe (npm): ${message}\n`);
  process.exit(status);
}

main();
