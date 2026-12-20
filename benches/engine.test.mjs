import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFileSync, realpathSync } from 'node:fs';
import { resolve, sep } from 'node:path';
import test from 'node:test';

test('the SDK and its patched crates resolve in the sibling Stitch checkout', () => {
  const cwd = resolve(import.meta.dirname, '..');
  const engine = realpathSync(resolve(cwd, '../stitch-engine-ref')) + sep;
  const { packages } = JSON.parse(execFileSync('cargo', [
    'metadata', '--format-version', '1', '--locked', '--offline',
    '--filter-platform', 'aarch64-apple-darwin',
  ], { cwd, maxBuffer: 16 << 20 }));
  const local = packages.filter(p => !p.source && !p.name.startsWith('lexis-'));
  const paths = new Set(local.map(p => p.manifest_path));
  const manifest = readFileSync(resolve(engine, 'Cargo.toml'), 'utf8');
  const patches = [...manifest.matchAll(/path = "(third_party\/[^"]+\/crate)"/g)];
  assert.ok(patches.length);
  for (const [, path] of patches) assert.ok(paths.has(resolve(engine, path, 'Cargo.toml')), path);
  for (const name of ['sdk', 'embed', 'helper', 'sys']) {
    assert.ok(paths.has(resolve(engine, 'crates/stitch-' + name, 'Cargo.toml')), name);
  }
  for (const p of local) assert.ok(p.manifest_path.startsWith(engine), p.manifest_path);
});
