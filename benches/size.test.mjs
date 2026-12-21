import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { bytes, compare } from './size.mjs';

test('framework aliases do not count resources twice', t => {
  const root = mkdtempSync(join(tmpdir(), 'size-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  mkdirSync(join(root, 'Versions/A'), { recursive: true });
  writeFileSync(join(root, 'Versions/A/code'), 'abc');
  writeFileSync(join(root, 'data'), '12345');
  symlinkSync('A', join(root, 'Versions/Current'));
  symlinkSync('Versions/Current/code', join(root, 'code'));
  assert.equal(bytes(root), 8);
});

test('compare matching architectures only and require a strictly smaller app', () => {
  const app = { arch: 'arm64', bytes: 75 };
  assert.equal(compare(app, { arch: 'arm64', bytes: 100 }), 25);
  for (const arch of ['x86_64', 'x86_64 arm64'])
    assert.throws(() => compare(app, { arch, bytes: 100 }), /architecture/);
  const universal = { arch: 'x86_64 arm64', bytes: 75 };
  assert.throws(() => compare(universal, { ...universal, bytes: 100 }), /architecture/);
  for (const size of [74, 75])
    assert.throws(() => compare(app, { arch: 'arm64', bytes: size }), /smaller/);
});
