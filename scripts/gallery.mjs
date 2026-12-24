// The app gallery, from source to a signed list the website can serve.
//
//   pnpm gallery key               once: make the signing key
//   pnpm gallery review <slug>     what to look at before publishing an app
//   pnpm gallery build             packages and the unsigned list
//   pnpm gallery sign              sign it and put it with the packages
//   pnpm gallery verify            check what is ready to deploy
//
//   --source <dir>   default gallery/
//   --out <dir>      default ../conduit-website/public/gallery
//   --key <file>     default ~/.conduit-gallery/gallery.key
//   --pub <file>     default apps/desktop/src-tauri/gallery.pub
//
// The private key never belongs in this repository, on a server or in CI: a
// leaked one is enough to publish a bad app to everybody. `key` and `sign` ask
// for its password in the terminal, so run them yourself. See
// docs/gallery.md.

import { execFileSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync } from 'node:fs';
import { homedir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const TAURI = path.join(ROOT, 'apps/desktop/node_modules/@tauri-apps/cli/tauri.js');

const options = {
  source: path.join(ROOT, 'gallery'),
  out: path.resolve(ROOT, '../conduit-website/public/gallery'),
  work: path.join(ROOT, 'target/gallery'),
  key: path.join(homedir(), '.conduit-gallery', 'gallery.key'),
  pub: path.join(ROOT, 'apps/desktop/src-tauri/gallery.pub'),
};
const words = [];
for (let args = process.argv.slice(2); args.length; ) {
  const word = args.shift();
  if (!word.startsWith('--')) words.push(word);
  else if (word.slice(2) in options && args.length) options[word.slice(2)] = path.resolve(args.shift());
  else fail(`unknown option ${word}`);
}

function fail(message) {
  console.error(`gallery: ${message}`);
  process.exit(1);
}

function run(program, args) {
  try {
    execFileSync(program, args, { cwd: ROOT, stdio: 'inherit' });
  } catch (error) {
    process.exit(error.status || 1);
  }
}

const tool = (...args) =>
  run('cargo', ['run', '--quiet', '-p', 'conduit-desktop', '--example', 'gallery', '--', ...args]);

function inside(dir, file) {
  const rel = path.relative(dir, file);
  return !rel.startsWith('..') && !path.isAbsolute(rel);
}

const [command, slug] = words;
switch (command) {
  case 'key': {
    if (inside(ROOT, options.key)) fail('keep the private key outside the repository');
    if (existsSync(options.key)) fail(`${options.key} is already there; a new key would lock out every installed copy`);
    mkdirSync(path.dirname(options.key), { recursive: true });
    run(process.execPath, [TAURI, 'signer', 'generate', '-w', options.key]);
    copyFileSync(`${options.key}.pub`, options.pub);
    console.log(`\nPrivate key: ${options.key}\nBack it up, with its password, somewhere only you can reach.`);
    console.log(`Public key:  ${options.pub} (commit this one)`);
    break;
  }
  case 'review':
    if (!slug) fail('which app? pnpm gallery review <slug>');
    tool('review', options.source, options.out, slug);
    break;
  case 'build':
    tool('build', options.source, options.out, options.work, new Date().toISOString().slice(0, 10));
    break;
  case 'sign':
    if (!existsSync(options.key)) fail(`no key at ${options.key}`);
    if (!existsSync(path.join(options.work, 'index.json'))) fail('nothing to sign: run `pnpm gallery build` first');
    run(process.execPath, [TAURI, 'signer', 'sign', '-f', options.key, path.join(options.work, 'index.json')]);
    tool('pack', options.out, options.work, options.pub);
    break;
  case 'verify':
    tool('verify', options.out, options.pub);
    break;
  default:
    fail('say what to do: key, review, build, sign or verify');
}
