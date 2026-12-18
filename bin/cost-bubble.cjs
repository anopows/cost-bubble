#!/usr/bin/env node
const { spawnSync } = require('node:child_process');
const path = require('node:path');
const signedRelease = require('../scripts/signed-release.cjs');

function usage(platform) {
  const options = {darwin: ' [--follow-npm]', linux: ' [--appimage]'};
  return 'Usage: cost-bubble install' + (options[platform] || '');
}

// An npx cache, local dependency or linked checkout won't track registry updates.
function globalPackage(root) {
  const result = spawnSync('npm', ['root', '--global'], {encoding: 'utf8', timeout: 15000});
  const modules = result.stdout?.trim();
  if (result.status !== 0 || !modules || !path.isAbsolute(modules) ||
      path.join(modules, 'cost-bubble') !== root) {
    throw new Error('Run npm install -g cost-bubble@latest first, then cost-bubble install --follow-npm.');
  }
  return root;
}

function installCommand(platform, args, release = signedRelease, resolveGlobal = globalPackage) {
  const root = path.join(__dirname, '..');
  const follow = platform === 'darwin' && args[1] === '--follow-npm';
  const appImage = platform === 'linux' && args[1] === '--appimage';
  if (args[0] !== 'install' || args.length !== (follow || appImage ? 2 : 1)) {
    throw new Error(usage(platform));
  }
  const {version, teamID, sha256} = release();
  switch (platform) {
    case 'darwin':
      return ['/bin/bash', [path.join(root, 'install.sh'), '--signed', version, teamID, sha256,
        ...(follow ? [resolveGlobal(root)] : [])]];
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
    console.log(usage(process.platform));
    console.log('Installs Cost Bubble on macOS, Windows or Linux.');
    if (process.platform === 'darwin') {
      console.log('--follow-npm automatically updates and restarts the Mac app after npm update -g.');
    }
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
