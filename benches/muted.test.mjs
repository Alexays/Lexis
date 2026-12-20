import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import test from 'node:test';

test('audio benches refuse a normal UI before opening media or launching Lexis', t => {
  const ui = mkdtempSync(tmpdir() + '/normal-');
  t.after(() => rmSync(ui, { recursive: true, force: true }));
  writeFileSync(ui + '/index.html', '<div id="app"></div>');
  for (const [bench, ...args] of [['seek', 'steady', '1', 'clip'], ['seek', 'muted', '1', 'clip'], ['jellyfin', 'clip', 'model']]) {
    const run = spawnSync(process.execPath, [import.meta.dirname + '/' + bench + '.mjs',
      'missing-host', ui, ui + '/out', ...args], { encoding: 'utf8' });
    assert.equal(run.status, 1);
    assert.match(run.stderr, /requires a muted UI/);
  }
});
