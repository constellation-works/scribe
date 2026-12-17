'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const http = require('node:http');
const { execFile } = require('node:child_process');
const { promisify } = require('node:util');

const crypto = require('node:crypto');
const { publicKey, privateKey } = crypto.generateKeyPairSync('rsa', { modulusLength: 2048 });
function signedAssets(target, contents, marker = '# scribe-release ' + BINARY_VERSION) {
  const manifest = Buffer.from(sha256(Buffer.from(contents)) + '  scribe-' + target + '\n' + marker + '\n');
  return [manifest, crypto.sign('sha256', manifest, privateKey)];
}

const pkg = require('../package.json');
const {
  BINARY_VERSION,
  TARGETS,
  install,
  installBinary,
  parseChecksum,
  releaseUrls,
  resolveTarget,
  sha256,
  verifyBinary,
} = require('../scripts/install-binary.js');

const REPO = 'constellation-works/scribe';
const INSTALLER = path.resolve(__dirname, '../scripts/install-binary.js');
const PLATFORMS = [
  ['darwin', 'arm64', 'aarch64-apple-darwin'],
  ['darwin', 'x64', 'x86_64-apple-darwin'],
  ['linux', 'arm64', 'aarch64-unknown-linux-gnu'],
  ['linux', 'x64', 'x86_64-unknown-linux-gnu'],
];
const UNSUPPORTED = [
  ['win32', 'x64'],
  ['linux', 'ia32'],
  ['linux', 'arm'],
  ['freebsd', 'x64'],
  ['darwin', 'ppc64'],
];

function scratch(context, prefix = 'scribe-npm-') {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  context.after(() => fs.rmSync(root, { recursive: true, force: true }));

  return root;
}

// Every file under `root`, so a test can prove nothing was left behind.
function filesUnder(root) {
  if (!fs.existsSync(root)) return [];

  return fs.readdirSync(root, { recursive: true }).sort();
}

// A fetch stand-in serving one release: the raw binary and its bare-digest sidecar.
function releaseAssets(target, contents = `binary for ${target}`) {
  const { binaryUrl, checksumUrl } = releaseUrls(REPO, BINARY_VERSION, target);
  const [manifest, signature] = signedAssets(target, contents);
  const url = new URL('scribe-checksums.txt', binaryUrl).href;
  const assets = new Map([
    [url, manifest],
    [url + '.sig', signature],
    [binaryUrl, Buffer.from(contents)],
    [checksumUrl, Buffer.from(`${sha256(Buffer.from(contents))}\n`)],
  ]);
  const requested = [];
  const fetch = async (url) => {
    requested.push(url);

    if (!assets.has(url)) {
      throw Object.assign(new Error(`HTTP 404 fetching ${url}`), { statusCode: 404 });
    }

    return assets.get(url);
  };

  return { assets, requested, fetch, binaryUrl, checksumUrl };
}

test('the installed release tag is v plus the package version', () => {
  assert.equal(BINARY_VERSION, `v${pkg.version}`);
});

test('all four supported platforms map to their release targets', () => {
  for (const [platform, arch, target] of PLATFORMS) {
    assert.equal(resolveTarget(platform, arch, true), target);
  }

  assert.deepEqual(Object.values(TARGETS).sort(), PLATFORMS.map((row) => row[2]).sort());
});

test('the targets are exactly the ones the release workflow builds', () => {
  const workflow = fs.readFileSync(
    path.resolve(__dirname, '../../.github/workflows/release.yml'),
    'utf8'
  );
  const built = [...workflow.matchAll(/^\s*- target: (\S+)$/gm)].map((match) => match[1]);

  assert.deepEqual(
    built.sort(),
    Object.values(TARGETS).sort(),
    'npm TARGETS must name exactly the binaries release.yml publishes'
  );
});

test('unsupported platforms and architectures are refused by name', () => {
  for (const [platform, arch] of UNSUPPORTED) {
    assert.throws(
      () => resolveTarget(platform, arch, true),
      new RegExp(`unsupported platform/arch: ${platform}-${arch}`)
    );
  }
});

test('Linux without glibc is refused, and macOS needs none', () => {
  assert.throws(() => resolveTarget('linux', 'x64', false), /linux-x64 without glibc/);
  assert.equal(resolveTarget('darwin', 'x64', false), 'x86_64-apple-darwin');
});

test('release URLs name the exact tag, raw binary and sidecar', () => {
  const base = 'https://github.com/constellation-works/scribe/releases/download/v0.3.0';

  assert.deepEqual(releaseUrls(REPO, 'v0.3.0', 'x86_64-unknown-linux-gnu'), {
    asset: 'scribe-x86_64-unknown-linux-gnu',
    binaryUrl: `${base}/scribe-x86_64-unknown-linux-gnu`,
    checksumUrl: `${base}/scribe-x86_64-unknown-linux-gnu.sha256`,
  });
  assert.equal(pkg.config.scribe.binaryRepo, REPO);
});

test('the sidecar must be one bare lowercase SHA-256', () => {
  const digest = sha256(Buffer.from('x'));
  const invalid = [
    '',
    'abc',
    digest.slice(1),
    digest.toUpperCase(),
    `${digest}  scribe-a`,
    `${digest}x`,
    ` ${digest}`,
    `${digest}\r\n`,
    `${digest}\n\nx`,
  ];

  assert.equal(parseChecksum(`${digest}\n`, 'a'), digest);
  assert.equal(parseChecksum(digest, 'a'), digest);

  for (const text of invalid) {
    assert.throws(() => parseChecksum(text, 'a'), /invalid SHA-256 sidecar for a/);
  }
});

test('damaged bytes fail the digest check', () => {
  const good = Buffer.from('complete');
  const sidecar = `${sha256(good)}\n`;

  verifyBinary('a', good, sidecar);
  assert.throws(
    () => verifyBinary('a', Buffer.from('complete!'), sidecar),
    /SHA-256 mismatch for a/
  );
});

for (const [platform, arch, target] of PLATFORMS) {
  test(`install fetches the exact ${target} assets and installs an executable`, async (context) => {
    const binDir = path.join(scratch(context), 'binaries');
    const { requested, fetch, binaryUrl, checksumUrl } = releaseAssets(target);
    const dest = await install({ publicKey, platform, arch, glibc: true, binDir, fetch });

    const url = new URL('scribe-checksums.txt', binaryUrl).href;
    assert.deepEqual(requested, [checksumUrl, url, url + '.sig', binaryUrl]);
    assert.ok(binaryUrl.includes(`/releases/download/v${pkg.version}/`));
    assert.equal(dest, path.join(binDir, 'scribe'));
    assert.equal(fs.readFileSync(dest, 'utf8'), `binary for ${target}`);
    assert.equal(fs.statSync(dest).mode & 0o777, 0o755);
    assert.deepEqual(filesUnder(binDir), ['scribe']);
  });
}

test('install refuses damaged bytes and installs nothing', async (context) => {
  const binDir = path.join(scratch(context), 'binaries');
  const { assets, fetch, binaryUrl } = releaseAssets('x86_64-unknown-linux-gnu');
  assets.set(binaryUrl, Buffer.from('damaged bytes'));

  await assert.rejects(
    install({ publicKey, platform: 'linux', arch: 'x64', glibc: true, binDir, fetch }),
    /SHA-256 mismatch for scribe-x86_64-unknown-linux-gnu/
  );
  assert.deepEqual(filesUnder(binDir), []);
});

test('a refused reinstall keeps the previous binary', async (context) => {
  const binDir = path.join(scratch(context), 'binaries');
  fs.mkdirSync(binDir);
  fs.writeFileSync(path.join(binDir, 'scribe'), 'previous binary');
  const { assets, fetch, binaryUrl } = releaseAssets('x86_64-apple-darwin');
  assets.set(binaryUrl, Buffer.from('damaged bytes'));

  await assert.rejects(install({ publicKey, platform: 'darwin', arch: 'x64', binDir, fetch }), /mismatch/);
  assert.equal(fs.readFileSync(path.join(binDir, 'scribe'), 'utf8'), 'previous binary');
  assert.deepEqual(filesUnder(binDir), ['scribe']);
});

test('install refuses a malformed sidecar before downloading the binary', async (context) => {
  const binDir = path.join(scratch(context), 'binaries');
  const { assets, requested, fetch, checksumUrl } = releaseAssets('aarch64-apple-darwin');
  assets.set(checksumUrl, Buffer.from('not a digest\n'));

  await assert.rejects(
    install({ publicKey, platform: 'darwin', arch: 'arm64', binDir, fetch }),
    /invalid SHA-256 sidecar for scribe-aarch64-apple-darwin/
  );
  assert.deepEqual(requested, [checksumUrl]);
  assert.deepEqual(filesUnder(binDir), []);
});

test('install names a missing sidecar or binary with its URL', async (context) => {
  const binDir = path.join(scratch(context), 'binaries');
  const options = { platform: 'darwin', arch: 'x64', binDir };
  const noBinary = releaseAssets('x86_64-apple-darwin');
  noBinary.assets.delete(noBinary.binaryUrl);

  await assert.rejects(
    install({ publicKey, ...options, fetch: noBinary.fetch }),
    new RegExp(`release asset scribe-x86_64-apple-darwin was not found at ${noBinary.binaryUrl}`)
  );

  const noSidecar = releaseAssets('x86_64-apple-darwin');
  noSidecar.assets.delete(noSidecar.checksumUrl);

  await assert.rejects(
    install({ publicKey, ...options, fetch: noSidecar.fetch }),
    /release asset scribe-x86_64-apple-darwin\.sha256 was not found/
  );
  assert.deepEqual(noSidecar.requested, [noSidecar.checksumUrl]);
  assert.deepEqual(filesUnder(binDir), []);
});

test('install refuses a version that is not a plain release tag', async (context) => {
  const binDir = path.join(scratch(context), 'binaries');
  const fetch = async () => assert.fail('no request expected');

  for (const version of ['0.3.0', 'v0.3', 'v0.3.0-rc.1', 'latest', 'v00.3.0']) {
    await assert.rejects(
      install({ publicKey, platform: 'linux', arch: 'x64', glibc: true, version, binDir, fetch }),
      /invalid release version/
    );
  }
});

test('install refuses an unsupported platform before any request', async (context) => {
  const binDir = path.join(scratch(context), 'binaries');
  const fetch = async () => assert.fail('no request expected');

  for (const [platform, arch] of UNSUPPORTED) {
    await assert.rejects(
      install({ publicKey, platform, arch, glibc: true, binDir, fetch }),
      /unsupported platform\/arch/
    );
  }

  assert.deepEqual(filesUnder(binDir), []);
});

// Real filesystem calls, except that the named one fails part way.
function failingFs(operation, failure) {
  const faults = {
    writeFileSync(descriptor, contents) {
      fs.writeFileSync(descriptor, contents.subarray(0, 4));
      throw failure;
    },
    renameSync() {
      throw failure;
    },
  };

  return { ...fs, [operation]: faults[operation] };
}

for (const operation of ['writeFileSync', 'renameSync']) {
  test(`a failed ${operation} leaves no partial binary and keeps the previous one`, (context) => {
    const binDir = scratch(context);
    const dest = path.join(binDir, 'scribe');
    const failure = Object.assign(new Error('no space left on device'), { code: 'ENOSPC' });
    const attempt = () =>
      installBinary(Buffer.from('complete binary'), dest, failingFs(operation, failure));

    assert.throws(attempt, failure);
    assert.deepEqual(filesUnder(binDir), []);

    fs.writeFileSync(dest, 'previous binary');
    assert.throws(attempt, failure);
    assert.equal(fs.readFileSync(dest, 'utf8'), 'previous binary');
    assert.deepEqual(filesUnder(binDir), ['scribe']);
  });
}

// End to end: run the real postinstall entry point against a loopback server. The preload
// replaces only the transport, the reported platform and the retry backoff, so the production
// code carries no download or trust bypass.
async function postinstall(context, { platform, arch, glibc = true, handler, env = {}, timeout = 15000 }) {
  const root = scratch(context, 'scribe-npm-postinstall-');
  fs.mkdirSync(path.join(root, 'scripts'));
  fs.writeFileSync(path.join(root, 'scripts/release-signing.pub'),
    publicKey.export({ type: 'spki', format: 'pem' }));
  fs.copyFileSync(INSTALLER, path.join(root, 'scripts/install-binary.js'));
  fs.writeFileSync(path.join(root, 'package.json'), JSON.stringify(pkg));

  const requests = [];
  const server = http.createServer((request, response) => {
    requests.push(request.url);
    handler(request, response, requests.length - 1);
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  context.after(() => new Promise((resolve) => server.close(resolve)));

  const header = glibc ? { glibcVersionRuntime: '2.35' } : {};
  fs.writeFileSync(
    path.join(root, 'transport.cjs'),
    `
const https = require('node:https');
const http = require('node:http');
Object.defineProperty(process, 'platform', { value: ${JSON.stringify(platform)} });
Object.defineProperty(process, 'arch', { value: ${JSON.stringify(arch)} });
process.report.getReport = () => ({ header: ${JSON.stringify(header)} });
https.get = (url, options, callback) => {
  const parsed = new URL(url);
  if (parsed.protocol !== 'https:') throw new Error('not an HTTPS request: ' + url);
  const local = 'http://127.0.0.1:${server.address().port}/' + parsed.hostname + parsed.pathname;
  return http.get(local, options, callback);
};
const originalTimeout = global.setTimeout;
global.setTimeout = (fn, delay, ...args) =>
  originalTimeout(fn, [4000, 8000, 16000].includes(delay) ? 0 : delay, ...args);
`
  );

  const childEnv = {
    ...process.env,
    HOME: root,
    TMPDIR: root,
    NODE_OPTIONS: '',
    SCRIBE_BINARY: '',
    SCRIBE_SKIP_DOWNLOAD: '',
    ...env,
  };
  let outcome;

  try {
    outcome = await promisify(execFile)(
      process.execPath,
      ['--require', path.join(root, 'transport.cjs'), path.join(root, 'scripts/install-binary.js')],
      { env: childEnv, timeout }
    );
  } catch (err) {
    outcome = err;
  }

  return {
    requests,
    outcome,
    binDir: path.join(root, 'binaries'),
    installed: path.join(root, 'binaries/scribe'),
  };
}

function serveRelease(target, contents, { sidecar, tamper, redirect } = {}) {
  const asset = `scribe-${target}`;
  const prefix = `/github.com/${REPO}/releases/download/v${pkg.version}/`;
  const digest = sha256(Buffer.from(contents));

  const [manifest, signature] = signedAssets(target, contents);
  return (request, response) => {
    if (request.url === prefix + 'scribe-checksums.txt') return response.end(manifest);
    if (request.url === prefix + 'scribe-checksums.txt.sig') return response.end(signature);
    if (request.url === `${prefix}${asset}.sha256`) {
      return response.end(sidecar ?? `${digest}\n`);
    }

    if (request.url === `${prefix}${asset}` && redirect) {
      response.writeHead(302, { location: redirect });
      return response.end();
    }

    const blob = '/release-assets.githubusercontent.com/blob/1';

    if (request.url === `${prefix}${asset}` || request.url === blob) {
      return response.end(tamper ?? contents);
    }

    response.writeHead(404);
    return response.end('missing');
  };
}

for (const [platform, arch, target] of PLATFORMS) {
  test(`postinstall for ${platform}-${arch} follows the redirect to ${target}`, async (context) => {
    const redirect = 'https://release-assets.githubusercontent.com/blob/1';
    const { requests, outcome, installed } = await postinstall(context, {
      platform,
      arch,
      handler: serveRelease(target, `binary for ${target}`, { redirect }),
    });
    const prefix = `/github.com/${REPO}/releases/download/v${pkg.version}/scribe-${target}`;

    assert.equal(outcome.code, undefined, outcome.stderr);
    assert.equal(outcome.stdout, '');
    assert.equal(fs.readFileSync(installed, 'utf8'), `binary for ${target}`);
    assert.equal(fs.statSync(installed).mode & 0o777, 0o755);
    assert.deepEqual(requests, [
      `${prefix}.sha256`,
      prefix.slice(0, -target.length) + 'checksums.txt',
      prefix.slice(0, -target.length) + 'checksums.txt.sig',
      prefix,
      '/release-assets.githubusercontent.com/blob/1',
    ]);
  });
}

test('postinstall follows a redirect with an unfinished response body', async (context) => {
  const target = 'x86_64-unknown-linux-gnu';
  const asset = `scribe-${target}`;
  const prefix = `/github.com/${REPO}/releases/download/v${pkg.version}/`;
  const redirect = 'https://release-assets.githubusercontent.com/blob/1';
  const serve = serveRelease(target, 'binary');
  const { requests, outcome, installed } = await postinstall(context, {
    platform: 'linux',
    arch: 'x64',
    timeout: 3000,
    handler: (request, response) => {
      if (request.url === `${prefix}${asset}`) {
        response.writeHead(302, { location: redirect });
        response.write('unfinished redirect body');
        return;
      }

      serve(request, response);
    },
  });

  assert.equal(outcome.code, undefined, outcome.stderr || outcome.message);
  assert.equal(fs.readFileSync(installed, 'utf8'), 'binary');
  assert.deepEqual(requests, [`${prefix}${asset}.sha256`, prefix + 'scribe-checksums.txt', prefix + 'scribe-checksums.txt.sig', `${prefix}${asset}`, '/release-assets.githubusercontent.com/blob/1']);
});

test('postinstall handles an unfinished permanent error body without retrying', async (context) => {
  const target = 'x86_64-unknown-linux-gnu';
  const asset = `scribe-${target}`;
  const prefix = `/github.com/${REPO}/releases/download/v${pkg.version}/`;
  const serve = serveRelease(target, 'binary');
  const { requests, outcome, binDir } = await postinstall(context, {
    platform: 'linux',
    arch: 'x64',
    timeout: 3000,
    handler: (request, response) => {
      if (request.url === `${prefix}${asset}`) {
        response.writeHead(404);
        response.write('unfinished error body');
        return;
      }

      serve(request, response);
    },
  });

  assert.equal(outcome.code, 1, outcome.stderr || outcome.message);
  assert.equal(outcome.killed, false, 'permanent errors settle before the process timeout');
  assert.match(outcome.stderr, /release asset scribe-x86_64-unknown-linux-gnu was not found/);
  assert.equal(requests.length, 4, 'a permanent 404 is not retried');
  assert.deepEqual(filesUnder(binDir), []);
});

test('postinstall retries an unfinished transient error body', async (context) => {
  const target = 'x86_64-unknown-linux-gnu';
  const asset = `scribe-${target}`;
  const prefix = `/github.com/${REPO}/releases/download/v${pkg.version}/`;
  const serve = serveRelease(target, 'binary');
  let failedOnce = false;
  const { requests, outcome, installed } = await postinstall(context, {
    platform: 'linux',
    arch: 'x64',
    timeout: 3000,
    handler: (request, response) => {
      if (request.url === `${prefix}${asset}` && !failedOnce) {
        failedOnce = true;
        response.writeHead(503);
        response.write('unfinished transient error body');
        return;
      }

      serve(request, response);
    },
  });

  assert.equal(outcome.code, undefined, outcome.stderr || outcome.message);
  assert.equal(fs.readFileSync(installed, 'utf8'), 'binary');
  assert.equal(requests.length, 5, 'the 503 is retried before installation');
});

const REFUSED = [
  {
    name: 'damaged bytes',
    release: { tamper: 'binary-damaged' },
    message: /SHA-256 mismatch for scribe-x86_64-unknown-linux-gnu/,
    requests: 4,
  },
  {
    name: 'an invalid sidecar',
    release: { sidecar: '<html>not found</html>' },
    message: /invalid SHA-256 sidecar/,
    requests: 1,
  },
  {
    name: 'an oversized sidecar',
    release: { sidecar: 'a'.repeat(4096) },
    message: /is larger than 1024 bytes/,
    requests: 1,
  },
  {
    name: 'a redirect away from HTTPS',
    release: { redirect: 'http://release-assets.githubusercontent.com/blob/1' },
    message: /redirected to a non-HTTPS URL/,
    requests: 4,
  },
  {
    name: 'a redirect loop',
    release: {
      redirect:
        `https://github.com/${REPO}/releases/download/v${pkg.version}/` +
        'scribe-x86_64-unknown-linux-gnu',
    },
    message: /too many redirects/,
    requests: 9,
  },
];

for (const refused of REFUSED) {
  test(`postinstall refuses ${refused.name} and installs nothing`, async (context) => {
    const { requests, outcome, binDir } = await postinstall(context, {
      platform: 'linux',
      arch: 'x64',
      handler: serveRelease('x86_64-unknown-linux-gnu', 'binary', refused.release),
    });

    assert.equal(outcome.code, 1);
    assert.match(outcome.stderr, refused.message);
    assert.equal(requests.length, refused.requests);
    assert.deepEqual(filesUnder(binDir), []);
  });
}

for (const missing of ['.sha256', '']) {
  const name = `scribe-aarch64-apple-darwin${missing}`;

  test(`postinstall fails on a missing ${name} without retrying`, async (context) => {
    const serve = serveRelease('aarch64-apple-darwin', 'binary');
    const { outcome, requests, binDir } = await postinstall(context, {
      platform: 'darwin',
      arch: 'arm64',
      handler: (request, response) => {
        if (request.url.endsWith(`/${name}`)) return response.writeHead(404).end('missing');

        return serve(request, response);
      },
    });

    assert.equal(outcome.code, 1);
    assert.ok(outcome.stderr.includes(`release asset ${name} was not found`), outcome.stderr);
    assert.equal(requests.length, missing ? 1 : 4, 'a permanent 404 is not retried');
    assert.deepEqual(filesUnder(binDir), []);
  });
}

for (const [platform, arch, glibc] of [
  ['win32', 'x64', true],
  ['linux', 'ia32', true],
  ['linux', 'x64', false],
]) {
  const name = `${platform}-${arch}${glibc ? '' : ' without glibc'}`;

  test(`postinstall refuses ${name} without a request`, async (context) => {
    const { requests, outcome, binDir } = await postinstall(context, {
      platform,
      arch,
      glibc,
      handler: (request, response) => response.end(),
    });

    assert.equal(outcome.code, 1);
    assert.match(outcome.stderr, /unsupported platform/);
    assert.equal(requests.length, 0);
    assert.deepEqual(filesUnder(binDir), []);
  });
}

test('postinstall retries transient failures and a cut-off body, then installs', async (context) => {
  const serve = serveRelease('aarch64-unknown-linux-gnu', 'binary');
  const { outcome, requests, installed } = await postinstall(context, {
    platform: 'linux',
    arch: 'arm64',
    handler: (request, response, index) => {
      if (index === 0) return response.writeHead(503).end('busy');
      if (index === 1) return request.socket.destroy();

      if (index === 5) {
        response.writeHead(200, { 'content-length': '6' });
        return response.write('bin', () => request.socket.destroy());
      }

      return serve(request, response);
    },
  });

  assert.equal(outcome.code, undefined, outcome.stderr);
  assert.equal(fs.readFileSync(installed, 'utf8'), 'binary');
  assert.equal(requests.length, 7);
});

test('postinstall gives up after four attempts and installs nothing', async (context) => {
  const { outcome, requests, binDir } = await postinstall(context, {
    platform: 'darwin',
    arch: 'x64',
    handler: (request, response) => response.writeHead(500).end('broken'),
  });

  assert.equal(outcome.code, 1);
  assert.match(outcome.stderr, /HTTP 500/);
  assert.equal(requests.length, 4);
  assert.deepEqual(filesUnder(binDir), []);
});

for (const env of [{ SCRIBE_SKIP_DOWNLOAD: '1' }, { SCRIBE_BINARY: '/local/scribe' }]) {
  test(`postinstall skips the download under ${Object.keys(env)[0]}`, async (context) => {
    const { outcome, requests, binDir } = await postinstall(context, {
      platform: 'linux',
      arch: 'x64',
      env,
      handler: (request, response) => response.end(),
    });

    assert.equal(outcome.code, undefined, outcome.stderr);
    assert.match(outcome.stderr, /skipping binary download/);
    assert.equal(requests.length, 0);
    assert.deepEqual(filesUnder(binDir), []);
  });
}

for (const mode of ['missing', 'invalid', 'different digest', 'older tag', 'no tag', 'duplicate tag', 'duplicate row', 'qualified row']) {
  test('refuses ' + mode + ' release authentication before binary download', async context => {
    const binDir = scratch(context, 'scribe-existing-');
    const dest = path.join(binDir, 'scribe');
    fs.writeFileSync(dest, 'existing');
    const { assets, requested, fetch, binaryUrl, checksumUrl } = releaseAssets('x86_64-apple-darwin');
    const sig = new URL('scribe-checksums.txt.sig', binaryUrl).href;
    if (mode.endsWith('tag')) {
      const tag = '# scribe-release ' + BINARY_VERSION;
      const marker = mode === 'no tag' ? '' : mode === 'older tag' ? '# scribe-release v0.0.1' : tag + '\n' + tag;
      const [list, signature] = signedAssets('x86_64-apple-darwin', assets.get(binaryUrl), marker);
      assets.set(new URL('scribe-checksums.txt', binaryUrl).href, list);
      assets.set(sig, signature);
    }
    if (mode.endsWith('row')) {
      const url = new URL('scribe-checksums.txt', binaryUrl).href;
      const row = assets.get(url).toString().split('\n')[0];
      const extra = mode === 'qualified row' ? row.replace('  scribe-', '  dist/scribe-') : row;
      const list = Buffer.concat([assets.get(url), Buffer.from(extra + '\n')]);
      assets.set(url, list);
      assets.set(sig, crypto.sign('sha256', list, privateKey));
    }
    if (mode === 'missing') assets.delete(sig);
    if (mode === 'invalid') assets.set(sig, Buffer.from('invalid'));
    if (mode === 'different digest') assets.set(checksumUrl, Buffer.from('0'.repeat(64)));
    await assert.rejects(install({ publicKey, platform: 'darwin', arch: 'x64', binDir, fetch }),
      mode.endsWith('tag') ? /signed release tag/ : /not found|signature verification failed|signed checksum mismatch|ambiguous signed checksum/);
    assert.equal(requested.includes(binaryUrl), false);
    assert.deepEqual(fs.readdirSync(binDir), ['scribe']);
    assert.equal(fs.readFileSync(dest, 'utf8'), 'existing');
  });
}
