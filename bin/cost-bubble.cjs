#!/usr/bin/env node
const { spawnSync } = require('node:child_process');
const path = require('node:path');

const args = process.argv.slice(2);
if (args.length === 1 && args[0] === 'install') {
  const installer = path.join(__dirname, '..', 'install.sh');
  const result = spawnSync('/bin/bash', [installer, '--with-codeburn'], { stdio: 'inherit' });
  if (result.error) console.error(result.error.message);
  process.exitCode = result.status ?? 1;
} else {
  console.log('Usage: cost-bubble install');
  console.log('Installs the macOS app, its pricing reader and its login agent for your account.');
  if (args.length && !(args.length === 1 && ['--help', '-h'].includes(args[0]))) process.exitCode = 1;
}
