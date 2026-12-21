import { execFileSync } from 'node:child_process';
import { readdirSync, statSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

// Logical file sizes, independent of APFS clones and allocation units.
export function bytes(dir) {
  let total = 0;
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) total += bytes(path);
    if (entry.isFile()) total += statSync(path).size;
  }
  return total;
}

export function compare(app, framework) {
  if (app.arch !== framework.arch || app.arch.includes(' '))
    throw new Error('need the same single architecture');
  if (app.bytes >= framework.bytes)
    throw new Error('Lexis must be smaller than the Electron framework');
  return 100 * (framework.bytes - app.bytes) / framework.bytes;
}

function arch(path) {
  return execFileSync('lipo', ['-archs', path], { encoding: 'utf8' }).trim();
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [bundle, ...references] = process.argv.slice(2);
  if (!references.length) throw new Error('usage: node benches/size.mjs Lexis.app Electron.app [...]');
  execFileSync('codesign', ['--verify', '--deep', '--strict', resolve(bundle)]);
  const bin = resolve(bundle, 'Contents/MacOS');
  const app = { arch: arch(join(bin, 'Lexis')), bytes: bytes(bundle) };
  for (const name of readdirSync(bin))
    if (arch(join(bin, name)) !== app.arch) throw new Error('mixed Lexis architectures');
  for (const reference of references) {
    const dir = resolve(reference, 'Contents/Frameworks/Electron Framework.framework');
    const framework = { arch: arch(join(dir, 'Electron Framework')), bytes: bytes(dir) };
    const version = execFileSync('plutil', ['-extract', 'CFBundleVersion', 'raw', '-o', '-',
      join(dir, 'Resources/Info.plist')], { encoding: 'utf8' }).trim();
    const smallerPercent = compare(app, framework);
    console.log(JSON.stringify({ app, framework, version, smallerPercent }));
  }
}
