#!/usr/bin/env node
const { spawnSync } = require('node:child_process');
const path = require('node:path');
const signedRelease = require('../scripts/signed-release.cjs');

function installCommand(platform, args, release = signedRelease) {
  const root = path.join(__dirname, '..');
  if (args[0] !== 'install' || (args.length > 1 &&
      !(platform === 'linux' && args.length === 2 && args[1] === '--appimage'))) {
    throw new Error('Usage: cost-bubble install' + (platform === 'linux' ? ' [--appimage]' : ''));
  }
  const {version, teamID, sha256} = release();
  switch (platform) {
    case 'darwin':
      return ['/bin/bash', [path.join(root, 'install.sh'), '--signed', version, teamID, sha256]];
    case 'linux':
      return ['/bin/bash', [path.join(root, 'scripts/install.sh'), '--release', version, ...args.slice(1)]];
    case 'win32':
      return ['powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'RemoteSigned', '-File',
        path.join(root, 'scripts/install.ps1'), '-ReleaseVersion', version]];
    default:
      throw new Error('Unsupported platform: ' + platform);
  }
}

module.exports = installCommand;
if (require.main === module) {
  const args = process.argv.slice(2);
  if (!args.length || (args.length === 1 && ['--help', '-h'].includes(args[0]))) {
    console.log('Usage: cost-bubble install' + (process.platform === 'linux' ? ' [--appimage]' : ''));
    console.log('Installs Cost Bubble on macOS, Windows or Linux.');
  } else {
    try {
      const [command, parameters] = installCommand(process.platform, args);
      const result = spawnSync(command, parameters, { stdio: 'inherit' });
      if (result.error) throw result.error;
      process.exitCode = result.status ?? 1;
    } catch (error) {
      console.error(error.message);
      process.exitCode = 1;
    }
  }
}
