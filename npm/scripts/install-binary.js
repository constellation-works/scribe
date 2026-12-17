#!/usr/bin/env node
'use strict';

// Postinstall: downloads the Scribe binary for this platform from the GitHub Release whose tag
// is `v` plus the package version, checks it against the signed release manifest and only then
// installs it at `binaries/scribe`. Any failure exits non-zero and installs nothing.

const fs = require('node:fs');
const path = require('node:path');
const https = require('node:https');
const crypto = require('node:crypto');

const PKG = require('../package.json');

const BINARY_REPO = PKG.config.scribe.binaryRepo;
// The npm version equals the Scribe release tag without its `v`: `0.3.0` installs the binaries
// of `v0.3.0`. A tag is never resolved any other way.
const BINARY_VERSION = `v${PKG.version}`;
const BIN_DIR = path.resolve(__dirname, '..', 'binaries');

// Release assets are raw `scribe-<target>` executables, each with a `scribe-<target>.sha256`
// sidecar holding the bare lowercase digest (.github/workflows/release.yml).
const TARGETS = Object.freeze({
  'darwin-arm64': 'aarch64-apple-darwin',
  'darwin-x64': 'x86_64-apple-darwin',
  'linux-arm64': 'aarch64-unknown-linux-gnu',
  'linux-x64': 'x86_64-unknown-linux-gnu',
});
const MAX_BINARY_BYTES = 256 * 1024 * 1024;
const MAX_CHECKSUM_BYTES = 1024;
const RETRY_DELAYS_MS = [4000, 8000, 16000];
const MAX_REDIRECTS = 5;
// An idle limit: it restarts while bytes arrive, so a slow live download finishes.
const SOCKET_TIMEOUT_MS = 30000;

async function main() {
  if (process.env.SCRIBE_SKIP_DOWNLOAD === '1') {
    log('SCRIBE_SKIP_DOWNLOAD=1 set; skipping binary download.');
    return;
  }

  if (process.env.SCRIBE_BINARY) {
    log(`SCRIBE_BINARY=${process.env.SCRIBE_BINARY} set; skipping binary download.`);
    return;
  }

  await install();
}

// Downloads, verifies and installs one platform binary. Every input is a parameter so tests can
// drive all four platforms without a network.
async function install({
  platform = process.platform,
  arch = process.arch,
  glibc = platform !== 'linux' || hasGlibc(),
  version = BINARY_VERSION,
  repo = BINARY_REPO,
  binDir = BIN_DIR,
  fetch = fetchBuffer,
  publicKey = fs.readFileSync(path.join(__dirname, 'release-signing.pub')),
} = {}) {
  if (!/^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(version)) {
    throw new Error(`invalid release version: ${version}`);
  }

  const target = resolveTarget(platform, arch, glibc);
  const { asset, binaryUrl, checksumUrl } = releaseUrls(repo, version, target);
  log(`installing scribe ${version} for ${target}...`);

  const checksumText = (await fetchAsset(fetch, checksumUrl, MAX_CHECKSUM_BYTES)).toString('utf8');
  // Refuse a bad sidecar before spending the binary download on it.
  const digest = parseChecksum(checksumText, asset);
  const manifestUrl = new URL('scribe-checksums.txt', binaryUrl).href;
  const manifest = await fetchAsset(fetch, manifestUrl, 64 * 1024);
  const signature = await fetchAsset(fetch, manifestUrl + '.sig', 1024);
  if (!crypto.verify('sha256', manifest, publicKey, signature)) {
    throw new Error('release checksum signature verification failed');
  }
  const lines = manifest.toString('utf8').split('\n');
  const tags = lines.filter(row => row.startsWith('# scribe-release '));
  if (tags.length !== 1 || tags[0] !== '# scribe-release ' + version) {
    throw new Error('missing or mismatched signed release tag; nothing was installed');
  }
  const entries = new Map();
  for (const line of lines) {
    if (line === tags[0] || line === '') continue;
    const match = /^([a-f0-9]{64})  ([A-Za-z0-9._-]+)$/.exec(line);
    if (!match || entries.has(match[2])) throw new Error('invalid or ambiguous signed checksum');
    entries.set(match[2], match[1]);
  }
  if (entries.get(asset) !== digest) {
    throw new Error('signed checksum mismatch for ' + asset);
  }

  const binary = await fetchAsset(fetch, binaryUrl, MAX_BINARY_BYTES);
  verifyBinary(asset, binary, checksumText);

  fs.mkdirSync(binDir, { recursive: true });
  const destPath = path.join(binDir, 'scribe');
  installBinary(binary, destPath);
  log(`installed scribe binary at ${destPath}`);

  return destPath;
}

// The Linux release binaries link against glibc, so a musl system cannot run them.
function hasGlibc() {
  process.report.excludeNetwork = true;

  return Boolean(process.report.getReport().header.glibcVersionRuntime);
}

function resolveTarget(platform, arch, glibc) {
  const key = `${platform}-${arch}`;

  if (!Object.hasOwn(TARGETS, key)) {
    throw new Error(
      `unsupported platform/arch: ${key}. Supported: ${Object.keys(TARGETS).join(', ')}`
    );
  }

  if (platform === 'linux' && !glibc) {
    throw new Error(`unsupported platform: ${key} without glibc. The Linux binaries need glibc.`);
  }

  return TARGETS[key];
}

function releaseUrls(repo, version, target) {
  const asset = `scribe-${target}`;
  const base = `https://github.com/${repo}/releases/download/${version}`;

  return { asset, binaryUrl: `${base}/${asset}`, checksumUrl: `${base}/${asset}.sha256` };
}

async function fetchAsset(fetch, url, maxBytes) {
  try {
    return await fetch(url, maxBytes);
  } catch (err) {
    const asset = url.slice(url.lastIndexOf('/') + 1);

    if (err.statusCode === 404) {
      throw new Error(
        `release asset ${asset} was not found at ${url}; ` +
          'check that the release is published with its assets'
      );
    }

    throw new Error(`failed to download ${url}: ${err.message}`);
  }
}

// Four attempts per URL. Only network errors, HTTP 429 and 5xx are retried.
async function fetchBuffer(url, maxBytes) {
  for (let attempt = 0; ; attempt += 1) {
    try {
      return await fetchAttempt(url, maxBytes, MAX_REDIRECTS);
    } catch (err) {
      if (!err.retryable || attempt >= RETRY_DELAYS_MS.length) throw err;

      const delay = RETRY_DELAYS_MS[attempt];
      log(`download failed (${err.message}); retrying in ${delay / 1000}s...`);
      await new Promise((resolve) => setTimeout(resolve, delay));
    }
  }
}

// One request, following redirects. Every hop must be HTTPS: `https.get` refuses any other
// scheme for the first URL, and a redirect elsewhere is refused here.
function fetchAttempt(url, maxBytes, redirectsLeft) {
  return new Promise((resolve, reject) => {
    const failure = (err, retryable) => reject(Object.assign(err, { retryable }));
    const options = { headers: { 'user-agent': 'scribe npm installer' } };

    const onResponse = (response) => {
      const { statusCode, headers } = response;

      if (statusCode >= 300 && statusCode < 400 && headers.location) {
        response.destroy();

        if (redirectsLeft <= 0) {
          return failure(new Error(`too many redirects fetching ${url}`), false);
        }

        let next;
        try {
          next = new URL(headers.location, url);
        } catch (err) {
          return failure(err, false);
        }

        if (next.protocol !== 'https:') {
          return failure(new Error('release download redirected to a non-HTTPS URL'), false);
        }

        return resolve(fetchAttempt(next.href, maxBytes, redirectsLeft - 1));
      }

      if (statusCode !== 200) {
        response.destroy();
        const retryable = statusCode === 429 || (statusCode >= 500 && statusCode <= 599);
        const err = new Error(`HTTP ${statusCode} fetching ${url}`);

        return failure(Object.assign(err, { statusCode }), retryable);
      }

      const chunks = [];
      let size = 0;

      response.on('data', (chunk) => {
        size += chunk.length;

        if (size > maxBytes) {
          failure(new Error(`${url} is larger than ${maxBytes} bytes`), false);
          response.destroy();
          return;
        }

        chunks.push(chunk);
      });
      response.on('end', () => resolve(Buffer.concat(chunks)));
      response.on('error', (err) => failure(err, true));
      // A connection that drops mid-body must settle the promise; after `end` this is a no-op.
      response.on('close', () => failure(new Error(`download was cut off fetching ${url}`), true));
    };

    const request = https.get(url, options, onResponse);
    request.on('error', (err) => failure(err, true));
    request.setTimeout(SOCKET_TIMEOUT_MS, () => {
      request.destroy(new Error(`download timed out fetching ${url}`));
    });
  });
}

// The sidecar is the bare lowercase digest, and nothing else.
function parseChecksum(text, asset) {
  const digest = text.replace(/\n+$/, '');

  if (!/^[0-9a-f]{64}$/.test(digest)) {
    throw new Error(`invalid SHA-256 sidecar for ${asset}`);
  }

  return digest;
}

function verifyBinary(asset, binary, checksumText) {
  const expected = parseChecksum(checksumText, asset);
  const actual = sha256(binary);

  if (actual !== expected) {
    throw new Error(`SHA-256 mismatch for ${asset}: expected ${expected}, got ${actual}`);
  }
}

function sha256(buffer) {
  return crypto.createHash('sha256').update(buffer).digest('hex');
}

// Stages the binary beside `destPath`, flushes it and renames it into place, so `destPath` only
// ever holds a complete executable. The command shim treats an existing file as installed, so a
// partial write (a full disk, a kill) must never land there.
function installBinary(contents, destPath, fsImpl = fs) {
  const suffix = `${process.pid}.${crypto.randomBytes(4).toString('hex')}.tmp`;
  const tempPath = path.join(path.dirname(destPath), `.${path.basename(destPath)}.${suffix}`);

  try {
    const descriptor = fsImpl.openSync(tempPath, 'wx', 0o755);

    try {
      fsImpl.writeFileSync(descriptor, contents);
      fsImpl.fchmodSync(descriptor, 0o755);
      fsImpl.fsyncSync(descriptor);
    } finally {
      fsImpl.closeSync(descriptor);
    }

    fsImpl.renameSync(tempPath, destPath);
  } catch (err) {
    fsImpl.rmSync(tempPath, { force: true });
    throw err;
  }
}

function log(message) {
  process.stderr.write(`scribe (npm): ${message}\n`);
}

if (require.main === module) {
  // Fail closed: the exit status is 0 only when the install reports success, even if Node
  // drains its event loop while a download is still unsettled.
  process.exitCode = 1;
  main().then(
    () => {
      process.exitCode = 0;
    },
    (err) => log(err.message)
  );
}

module.exports = {
  BINARY_VERSION,
  TARGETS,
  install,
  installBinary,
  parseChecksum,
  releaseUrls,
  resolveTarget,
  sha256,
  verifyBinary,
};
