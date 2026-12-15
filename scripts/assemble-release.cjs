// Run after the native matrix and the local signed build finish. No publishing.
const {execFileSync} = require('node:child_process');
const {createHash} = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const release = require('./signed-release.cjs');
const {version} = require('../package.json');

function assemble(out) {
  const manifest = release.manifest(out);
  const assets = path.join(out, 'assets');
  const files = new Map([['Cost-Bubble-macOS.zip', path.join(out, 'Cost-Bubble-macOS.zip')]]);
  for (const [arch, deb, image] of [['x64', 'amd64', 'x86_64'], ['arm64', 'arm64', 'aarch64']]) {
    const linux = path.join(out, 'artifacts', 'cost-bubble-linux-' + arch.toUpperCase());
    const windows = path.join(out, 'artifacts', 'cost-bubble-windows-' + arch.toUpperCase());
    const base = 'Cost Bubble_' + version + '_';
    files.set(`Cost-Bubble-Windows-${arch}-setup.exe`, path.join(windows, base + arch + '-setup.exe'));
    files.set(`cost-bubble_${version}_${deb}.deb`, path.join(linux, 'deb', base + deb + '.deb'));
    files.set(`Cost-Bubble-Linux-${image}.AppImage`, path.join(linux, 'appimage', base + (arch === 'x64' ? 'amd64' : 'aarch64') + '.AppImage'));
  }
  const sums = release.assetNames().map(name => {
    const digest = createHash('sha256').update(fs.readFileSync(files.get(name))).digest('hex');
    if (name === 'Cost-Bubble-macOS.zip' && digest !== manifest.sha256) {
      throw new Error('The macOS ZIP does not match the signed manifest.');
    }
    return digest + '  ' + name + '\n';
  }).join('');
  fs.mkdirSync(assets);
  for (const [name, source] of files) fs.copyFileSync(source, path.join(assets, name));
  fs.writeFileSync(path.join(assets, 'SHA256SUMS.txt'), sums);
  return assets;
}

function prepare(out, run) {
  const repo = 'anopows/cost-bubble';
  const read = (cmd, ...args) => execFileSync(cmd, args, {encoding: 'utf8'}).trim();
  if (!run || !/^\d+$/.test(run) || !out) {
    throw new Error('Usage: node scripts/assemble-release.cjs SIGNED_DIRECTORY RUN_ID');
  }
  out = path.resolve(out);
  process.chdir(path.join(__dirname, '..'));
  const head = read('git', 'rev-parse', 'HEAD');
  if (read('git', 'status', '--porcelain') || read('git', 'branch', '--show-current') !== 'main') {
    throw new Error('Run from the clean main checkout used for the signed build.');
  }
  const ci = JSON.parse(read('gh', 'run', 'view', run, '-R', repo, '--json',
    'headSha,headBranch,event,workflowName,conclusion'));
  if (ci.workflowName !== 'Cost Bubble Cross-Platform CI' || ci.conclusion !== 'success' ||
      ci.event !== 'push' || ci.headBranch !== 'main' || ci.headSha !== head ||
      fs.readFileSync(path.join(out, 'source-commit'), 'utf8').trim() !== head) {
    throw new Error('Expected a successful main matrix and local signed build for ' + head);
  }
  const artifacts = path.join(out, 'artifacts');
  fs.mkdirSync(artifacts);
  execFileSync('gh', ['run', 'download', run, '-R', repo, '--pattern', 'cost-bubble-*',
    '--dir', artifacts], {stdio: 'inherit'});
  const assets = assemble(out);
  if (read('git', 'rev-parse', 'HEAD') !== head || read('git', 'status', '--porcelain')) {
    throw new Error('Checkout changed during download. Manifests left untouched.');
  }
  fs.copyFileSync(path.join(out, 'signed-release.json'), path.join(__dirname, 'signed-release.json'));
  fs.copyFileSync(path.join(assets, 'SHA256SUMS.txt'), path.join(__dirname, 'SHA256SUMS.txt'));
  release();
  execFileSync('npm', ['pack', '--pack-destination', out], {stdio: 'inherit'});
  console.log('Review the two manifests, the npm tarball and ' + assets);
}

module.exports = assemble;
if (require.main === module) prepare(...process.argv.slice(2));
