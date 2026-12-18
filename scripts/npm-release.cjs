// No registry credentials or package dependencies. Only the release job can request OIDC.
const assert = require('node:assert/strict');
const {execFileSync} = require('node:child_process');
const {createHash} = require('node:crypto');
const {appendFileSync, readFileSync} = require('node:fs');
const {join} = require('node:path');
const {setTimeout: delay} = require('node:timers/promises');

const registry = 'https://registry.npmjs.org/';
const stable = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;

function checkRelease(pkg, env, event, mode) {
  assert.equal(env.GITHUB_REPOSITORY, 'anopows/cost-bubble');
  assert.equal(pkg.name, 'cost-bubble');
  assert.match(pkg.version, stable);
  assert.equal(pkg.repository.url, 'git+https://github.com/anopows/cost-bubble.git');
  assert.equal(pkg.publishConfig, undefined);
  assert.equal(env.GITHUB_EVENT_NAME, 'release');
  assert.equal(event.action, 'published');
  assert.equal(event.release.draft, false);
  if (mode !== 'record') assert.equal(event.release.prerelease, false);
  assert.equal(event.release.tag_name, 'v' + pkg.version);
  assert.equal(env.GITHUB_REF, 'refs/tags/' + event.release.tag_name);
}

function shouldPublish(metadata, version, integrity) {
  assert.equal(metadata.name, 'cost-bubble');
  const latest = metadata['dist-tags'].latest;
  assert.match(latest, stable);
  assert.ok(metadata.versions[latest], 'Incomplete npm metadata');
  const existing = metadata.versions[version];
  if (existing) {
    assert.equal(existing.dist.integrity, integrity, 'Published archive differs from the tested file');
    return false;
  }
  const previous = latest.split('.').map(Number);
  const current = version.split('.').map(Number);
  const first = current.findIndex((n, i) => n !== previous[i]);
  assert.ok(current[first] > previous[first], 'Refusing to move latest backwards');
  return true;
}

async function readRegistry() {
  const response = await fetch(registry + 'cost-bubble', {
    headers: {'Cache-Control': 'no-cache'}, signal: AbortSignal.timeout(30000)
  });
  if (!response.ok) throw new Error('npm registry returned ' + response.status);
  return response.json();
}

function digest(file) {
  return 'sha512-' + createHash('sha512').update(readFileSync(file)).digest('base64');
}

async function main(mode, env) {
  const pkg = require('../package.json');
  const archive = join(env.RUNNER_TEMP, 'cost-bubble-' + pkg.version + '.tgz');
  const integrity = digest(archive);
  if (mode === 'verify') {
    assert.equal(integrity, env.EXPECTED_INTEGRITY);
    return;
  }

  if (mode === 'publish') assert.equal(integrity, env.EXPECTED_INTEGRITY);
  const packed = JSON.parse(execFileSync('tar', ['-xOf', archive, 'package/package.json']));
  assert.equal(packed.version, pkg.version);
  if (mode === 'record' && env.GITHUB_EVENT_NAME === 'workflow_dispatch') {
    assert.equal(env.GITHUB_REF, 'refs/heads/main');
    assert.equal(packed.name, 'cost-bubble');
    assert.match(packed.version, stable);
  } else {
    checkRelease(packed, env, JSON.parse(readFileSync(env.GITHUB_EVENT_PATH)), mode);
  }
  if (mode === 'record') {
    appendFileSync(env.GITHUB_OUTPUT, 'filename=cost-bubble-' + pkg.version + '.tgz\n');
    appendFileSync(env.GITHUB_OUTPUT, 'integrity=' + integrity + '\n');
    return;
  }

  assert.equal(mode, 'publish');
  if (!shouldPublish(await readRegistry(), packed.version, integrity)) {
    console.log('Identical archive already published. Leaving dist-tags unchanged.');
    return;
  }
  assert.ok(env.ACTIONS_ID_TOKEN_REQUEST_URL, 'Missing GitHub OIDC permission');
  execFileSync('npm', ['publish', archive, '--access=public', '--ignore-scripts',
    '--registry=' + registry], {cwd: env.RUNNER_TEMP, stdio: 'inherit'});

  // npm may accept a release before processing finishes. Poll for up to
  // ten minutes of delays. Never retry the write here.
  for (let attempt = 0; attempt < 60; attempt++) {
    await delay(10000);
    const metadata = await readRegistry();
    if (!shouldPublish(metadata, packed.version, integrity)) {
      assert.equal(metadata['dist-tags'].latest, packed.version);
      console.log('Verified npm latest and SHA-512 integrity.');
      return;
    }
  }
  throw new Error('Publication not yet visible. Check npm before rerunning.');
}

module.exports = {checkRelease, shouldPublish};
if (require.main === module) {
  main(process.argv[2], process.env).catch(error => {
    console.error(error.message);
    process.exitCode = 1;
  });
}
