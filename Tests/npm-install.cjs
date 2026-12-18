const {test} = require('node:test');
const assert = require('node:assert/strict');
const {spawnSync} = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const {createHash} = require('node:crypto');
const command = require('../bin/cost-bubble.cjs');
const release = require('../scripts/signed-release.cjs');
const pkg = require('../package.json');
const version = pkg.version;
const payload = 'test installer\n';
const digest = createHash('sha256').update(payload).digest('hex');
const manifest = {version, teamID: 'TESTTEAM01', sha256: digest};
const sums = release.assetNames().map(name => digest + '  ' + name + '\n').join('');

function fixture(t) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'cost bubble '));
  t.after(() => fs.rmSync(dir, {recursive: true, force: true}));
  fs.writeFileSync(path.join(dir, 'package.json'), JSON.stringify(pkg));
  fs.mkdirSync(path.join(dir, 'scripts'));
  for (const file of ['signed-release.cjs', 'install.sh', 'install.ps1']) {
    fs.copyFileSync(path.join(__dirname, '../scripts', file), path.join(dir, 'scripts', file));
  }
  fs.writeFileSync(path.join(dir, 'scripts/signed-release.json'), JSON.stringify(manifest));
  fs.writeFileSync(path.join(dir, 'scripts/SHA256SUMS.txt'), sums);
  return dir;
}

test('npm targets all three platforms and preserves the Mac signature arguments', () => {
  assert.deepEqual(pkg.os.slice().sort(), ['darwin', 'linux', 'win32']);
  const route = (os, ...args) => command(os, ['install', ...args], () => manifest);
  assert.deepEqual(route('darwin')[1].slice(1), ['--signed', version, manifest.teamID, digest]);
  assert.deepEqual(route('linux', '--appimage')[1].slice(1), ['--release', version, '--appimage']);
  const [exe, args] = route('win32');
  assert.equal(exe, 'powershell.exe');
  assert.equal(path.basename(args.at(-3)), 'install.ps1');
  assert.deepEqual(args.slice(-2), ['-ReleaseVersion', version]);
  assert.throws(() => route('win32', '--appimage'), /Usage/);
  assert.throws(() => route('linux', '--release', '1.0.0'), /Usage/);
  assert.throws(() => route('freebsd'), /Unsupported/);
});

test('only explicit Mac opt-in passes the global package path to the login agent', () => {
  const root = '/a directory/lib/node_modules/cost-bubble';
  const route = (os, ...args) => command(os, ['install', ...args], () => manifest, () => root);
  assert.deepEqual(route('darwin', '--follow-npm')[1].slice(1),
    ['--signed', version, manifest.teamID, digest, root]);
  for (const os of ['win32', 'linux']) assert.throws(() => route(os, '--follow-npm'), /Usage/);
  assert.throws(() => route('darwin', '--follow-npm', root), /Usage/);
  assert.throws(() => route('darwin', '--appimage'), /Usage/);
  assert.throws(() => command('darwin', ['install', '--follow-npm'], () => manifest,
    () => { throw new Error('Not global'); }), /Not global/);
});

test('all seven checksums must be unique and match the Mac manifest and Debian version', t => {
  const dir = fixture(t);
  const check = require(path.join(dir, 'scripts/signed-release.cjs'));
  assert.deepEqual(check(), manifest);
  for (const invalid of [sums.slice(sums.indexOf('\n') + 1), sums + sums,
    sums.replace(version, '9.9.9.9'), sums.replace(digest + '  Cost-Bubble-macOS', '0'.repeat(64) + '  Cost-Bubble-macOS')]) {
    fs.writeFileSync(path.join(dir, 'scripts/SHA256SUMS.txt'), invalid);
    assert.throws(check, /checksum/);
  }
});

test('Linux selects the pinned asset and rejects tampering before install', {skip: process.platform === 'win32'}, t => {
  const dir = fixture(t);
  function mock(name, body) {
    fs.writeFileSync(path.join(dir, name), '#!/bin/bash\nset -eu\n' + body + '\n', {mode: 0o755});
  }
  mock('uname', 'if [[ $1 == -s ]]; then echo Linux; else echo "$MACHINE"; fi');
  mock('curl', 'while [[ $2 != -o ]]; do shift; done; echo "$1" >> "$HOME/urls"; printf "%s" "$DATA" > "$3"');
  mock('sudo', 'exit 78');
  mock('apt-get', 'exit 78');
  for (const [machine, name, appimage] of [
    ['x86_64', 'Cost-Bubble-Linux-x86_64.AppImage', true],
    ['aarch64', 'Cost-Bubble-Linux-aarch64.AppImage', true],
    ['amd64', 'cost-bubble_' + version + '_amd64.deb', false],
    ['arm64', 'cost-bubble_' + version + '_arm64.deb', false],
  ]) {
    const dest = path.join(dir, '.local/bin/cost-bubble');
    const args = [path.join(dir, 'scripts/install.sh'), '--release', version];
    if (appimage) args.push('--appimage');
    const run = DATA => spawnSync('/bin/bash', args, {encoding: 'utf8', env: {
      HOME: dir, PATH: dir + ':/usr/bin:/bin', MACHINE: machine, DATA,
    }});
    const bad = run('tampered');
    assert.notEqual(bad.status, 0);
    assert.match(bad.stderr, /Checksum mismatch/);
    const good = run(payload);
    assert.equal(good.status, appimage ? 0 : 78, good.stderr);
    if (appimage) assert.equal(fs.readFileSync(dest, 'utf8'), payload);
    const url = 'https://github.com/anopows/cost-bubble/releases/download/v' + version + '/' + name;
    assert.deepEqual(fs.readFileSync(path.join(dir, 'urls'), 'utf8').trim().split('\n').slice(-2), [url, url]);
  }
});

test('PowerShell pins the setup file and rejects tampering', {
  skip: process.platform !== 'win32' && !process.env.TEST_PWSH,
}, t => {
  const result = spawnSync(process.env.TEST_PWSH || 'powershell.exe', [
    '-NoProfile', '-File', path.join(__dirname, 'npm-windows.ps1'), fixture(t), version,
  ], {encoding: 'utf8'});
  assert.equal(result.status, 0, result.error?.message || result.stderr + result.stdout);
});
