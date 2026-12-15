// Validate the release metadata before packing or installing.
const fs = require('node:fs');
const path = require('node:path');
const {version} = require('../package.json');

function assetNames() {
  return [
    'Cost-Bubble-Linux-aarch64.AppImage',
    'Cost-Bubble-Linux-x86_64.AppImage',
    'Cost-Bubble-Windows-arm64-setup.exe',
    'Cost-Bubble-Windows-x64-setup.exe',
    'Cost-Bubble-macOS.zip',
    `cost-bubble_${version}_amd64.deb`,
    `cost-bubble_${version}_arm64.deb`,
  ];
}

function manifest(directory) {
  const file = path.join(directory, 'signed-release.json');
  if (!fs.existsSync(file)) throw new Error('This checkout has no signed release manifest.');
  const data = JSON.parse(fs.readFileSync(file, 'utf8'));
  if (!data || typeof data.teamID !== 'string' || typeof data.sha256 !== 'string' ||
      data.version !== version || !/^\d+\.\d+\.\d+$/.test(version) ||
      !/^[A-Z0-9]{10}$/.test(data.teamID) || !/^[a-f0-9]{64}$/.test(data.sha256)) {
    throw new Error('The signed release manifest is invalid or belongs to a different version.');
  }
  return data;
}

function release() {
  const data = manifest(__dirname);
  const sums = fs.readFileSync(path.join(__dirname, 'SHA256SUMS.txt'), 'utf8');
  const missing = new Set(assetNames());
  for (const line of sums.trimEnd().split(/\r?\n/)) {
    const match = /^([a-f0-9]{64})  (\S+)$/.exec(line);
    if (!match || !missing.delete(match[2]) ||
        (match[2] === 'Cost-Bubble-macOS.zip' && match[1] !== data.sha256)) {
      throw new Error('Invalid or mismatched release checksums.');
    }
  }
  if (missing.size) throw new Error('Missing checksums for ' + [...missing].join(', '));
  return data;
}

module.exports = Object.assign(release, {manifest, assetNames});
if (require.main === module) {
  try { release(); } catch (error) { console.error(error.message); process.exitCode = 1; }
}
