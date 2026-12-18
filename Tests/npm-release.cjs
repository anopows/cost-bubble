const {test} = require('node:test');
const assert = require('node:assert/strict');
const {checkRelease, shouldPublish} = require('../scripts/npm-release.cjs');

const pkg = {name: 'cost-bubble', version: '4.10.0',
  repository: {url: 'git+https://github.com/anopows/cost-bubble.git'}};
const env = {GITHUB_REPOSITORY: 'anopows/cost-bubble', GITHUB_EVENT_NAME: 'release',
  GITHUB_REF: 'refs/tags/v4.10.0'};
const release = {tag_name: 'v4.10.0', draft: false, prerelease: false};
const event = {action: 'published', release};

test('only a published stable release from the official repo with matching ref and package qualifies', () => {
  checkRelease(pkg, env, event);
  for (const extra of [{GITHUB_REPOSITORY: 'fork/cost-bubble'}, {GITHUB_EVENT_NAME: 'workflow_dispatch'},
    {GITHUB_REF: 'refs/heads/main'}, {GITHUB_REF: 'refs/tags/v4.9.0'}]) {
    assert.throws(() => checkRelease(pkg, {...env, ...extra}, event));
  }
  assert.throws(() => checkRelease(pkg, env, {...event, action: 'edited'}));
  for (const extra of [{draft: true}, {prerelease: true}, {tag_name: 'v4.9.0'}]) {
    assert.throws(() => checkRelease(pkg, env, {...event, release: {...release, ...extra}}));
  }
  for (const extra of [{name: 'other'}, {repository: {url: 'other'}}, {publishConfig: {tag: 'next'}}]) {
    assert.throws(() => checkRelease({...pkg, ...extra}, env, event));
  }
  for (const version of ['4.10.0-beta.1', '4.10.0+build', '04.10.0', '4.10']) {
    assert.throws(() => checkRelease({...pkg, version}, {...env, GITHUB_REF: 'refs/tags/v' + version},
      {...event, release: {...release, tag_name: 'v' + version}}));
  }
});

test('only publish newer versions, skip identical reruns and fail closed on conflicts', () => {
  const metadata = {name: pkg.name, 'dist-tags': {latest: '4.9.0'},
    versions: {'4.9.0': {dist: {integrity: 'same'}}, '4.8.0': {dist: {integrity: 'old'}}}};
  assert.equal(shouldPublish(metadata, '4.10.0', 'new'), true);
  assert.equal(shouldPublish(metadata, '4.9.0', 'same'), false);
  assert.equal(shouldPublish(metadata, '4.8.0', 'old'), false);
  assert.throws(() => shouldPublish(metadata, '4.9.0', 'different'), /differs/);
  assert.throws(() => shouldPublish(metadata, '4.8.1', 'new'), /backwards/);
  assert.throws(() => shouldPublish({...metadata, versions: {}}, '4.10.0', 'new'));
});
