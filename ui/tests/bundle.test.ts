import assert from 'node:assert/strict';
import { it } from 'node:test';
import { fileURLToPath } from 'node:url';
import { build, type Rollup } from 'vite';

// The script the first screen waits for stays within a few kB of its size; what it does not draw comes on demand.
it('keeps the first screen script under 158 kB, the player and Settings out of it', async () => {
  const root = fileURLToPath(new URL('..', import.meta.url));
  const out = (await build({ root, logLevel: 'silent', build: { write: false } })) as Rollup.RollupOutput;
  const chunks = out.output.filter((o): o is Rollup.OutputChunk => o.type === 'chunk');
  const entry = chunks.find((c) => c.isEntry);
  assert.ok(entry);
  const bytes = Buffer.byteLength(entry.code);
  assert.ok(bytes < 158_000, `entry is ${bytes} bytes`);
  for (const screen of ['PlayerScreen', 'SettingsScreen', 'StatsScreen']) {
    assert.ok(!Object.keys(entry.modules).some((m) => m.includes(screen)), `${screen} is in the entry`);
  }
});
