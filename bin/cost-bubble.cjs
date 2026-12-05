#!/usr/bin/env node
const { spawnSync } = require('node:child_process');
const path = require('node:path');
const signedRelease = require('../scripts/signed-release.cjs');

const args = process.argv.slice(2);
if (args.length === 1 && args[0] === 'install') {
  const installer = path.join(__dirname, '..', 'install.sh');
  try {
    const {version, teamID, sha256} = signedRelease();
    const result = spawnSync('/bin/bash', [installer, '--signed', version, teamID, sha256], { stdio: 'inherit' });
    if (result.error) throw result.error;
    process.exitCode = result.status ?? 1;
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
} else {
  console.log('Usage: cost-bubble install');
  console.log('Installs the macOS app, its pricing reader and its login agent for your account.');
  if (args.length && !(args.length === 1 && ['--help', '-h'].includes(args[0]))) process.exitCode = 1;
}
