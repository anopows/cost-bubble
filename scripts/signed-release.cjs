// Validate release metadata before packing or installing. Only the publisher creates this file.
const fs = require('node:fs');
const path = require('node:path');
const {version} = require('../package.json');

function release() {
  const file = path.join(__dirname, '..', 'signed-release.json');
  if (!fs.existsSync(file)) throw new Error('This checkout has no signed release manifest.');
  const data = JSON.parse(fs.readFileSync(file, 'utf8'));
  if (!data || typeof data.teamID !== 'string' || typeof data.sha256 !== 'string' ||
      data.version !== version || !/^\d+\.\d+\.\d+$/.test(version) ||
      !/^[A-Z0-9]{10}$/.test(data.teamID) || !/^[a-f0-9]{64}$/.test(data.sha256)) {
    throw new Error('The signed release manifest is invalid or belongs to a different version.');
  }
  return data;
}
module.exports = release;
if (require.main === module) {
  try { release(); } catch (error) { console.error(error.message); process.exitCode = 1; }
}
