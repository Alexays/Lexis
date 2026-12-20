// Launches a built Lexis.app on made-up media, waits for the home screen's first card, checks the
// menu's Settings route and that the session token stays out of the page, samples the idle cost of
// the app and its helpers, then quits it. A work dir with data from a run before is a warm launch.
// Usage: node scripts/smoke-app.mjs <Lexis.app> <work dir> [idle seconds]
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const [app, work, idleArg] = process.argv.slice(2);
if (!app || !work) throw new Error('usage: node scripts/smoke-app.mjs <Lexis.app> <work dir> [idle seconds]');
const idleSeconds = Number(idleArg ?? 10);
const data = resolve(work, 'data');
const media = resolve(work, 'media');
const warm = existsSync(data);
if (!warm) {
  for (const [dir, files] of [
    ['Movies', ['Harbor Lights (2019).mkv', 'Glass Orchard (2021).mkv', 'The Ninth Wave (2011).mkv']],
    ['Shows/Signal Line/Season 01', ['Signal Line S01E01.mkv', 'Signal Line S01E02.mkv']],
  ]) {
    mkdirSync(join(media, dir), { recursive: true });
    for (const file of files) writeFileSync(join(media, dir, file), Buffer.alloc(4096));
  }
  mkdirSync(data, { recursive: true });
  // windowed, so a run never takes the screen full screen
  writeFileSync(join(data, 'store.json'), JSON.stringify({ 'lexis.windowed': '01' }));
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const started = performance.now();
const child = spawn(
  join(app, 'Contents/MacOS/Lexis'),
  ['--data-dir', data, '--media-dir', media, '--devtools'],
  { stdio: ['ignore', 'pipe', 'inherit'] },
);
const fail = (why) => {
  quit();
  console.error(`smoke-app: ${why}`);
  process.exit(1);
};
const exited = new Promise((r) => child.on('exit', r));
const tree = () => {
  const rows = execFileSync('/bin/ps', ['-axo', 'pid=,ppid=']).toString().trim().split('\n');
  const pairs = rows.map((row) => row.trim().split(/\s+/).map(Number));
  const pids = [child.pid];
  for (let i = 0; i < pids.length; i++) for (const [pid, ppid] of pairs) if (ppid === pids[i]) pids.push(pid);
  return pids;
};
let helpers = [];
function quit() {
  helpers = tree();
  child.kill('SIGTERM');
}

const devtools = await new Promise((resolveUrl, reject) => {
  let out = '';
  child.stdout.on('data', (chunk) => {
    out += chunk;
    const line = out.split('\n').find((l) => l.includes('"devtools"'));
    if (line) resolveUrl(JSON.parse(line).devtools);
  });
  child.on('exit', (code) => reject(new Error(`exited ${code} before serving DevTools`)));
  setTimeout(() => reject(new Error('no DevTools URL in 30 s')), 30_000);
}).catch((e) => fail(e.message));
const ws = new WebSocket(`ws://${new URL(devtools).searchParams.get('ws')}`);
await new Promise((r, j) => {
  ws.addEventListener('open', r);
  ws.addEventListener('error', j);
}).catch(() => fail('DevTools socket refused'));
let id = 0;
const pending = new Map();
ws.addEventListener('message', (e) => {
  const m = JSON.parse(e.data);
  pending.get(m.id)?.(m);
  pending.delete(m.id);
});
const evaluate = (expression) =>
  new Promise((r) => {
    const i = ++id;
    pending.set(i, (m) => r(m.result?.result?.value));
    ws.send(JSON.stringify({ id: i, method: 'Runtime.evaluate', params: { expression, returnByValue: true } }));
  });

let firstCard = null;
while (performance.now() - started < 30_000) {
  if (await evaluate("document.querySelector('main button.card') !== null")) {
    firstCard = performance.now() - started;
    break;
  }
  await sleep(5);
}
if (firstCard === null) fail('no card on the home screen in 30 s');

const page = await evaluate(
  "JSON.stringify({ search: location.search, cookie: document.cookie, url: location.href })",
).then(JSON.parse);
if (page.search.includes('token') || page.cookie.includes('lexis')) fail(`the token shows in the page: ${JSON.stringify(page)}`);

await evaluate("location.hash = 'settings'");
let settings = false;
for (let i = 0; i < 200 && !settings; i++) {
  await sleep(10);
  settings = await evaluate(
    "location.hash === '' && (document.querySelector('nav [aria-current=\"page\"]')?.getAttribute('aria-label') ?? '')",
  ).then((tab) => typeof tab === 'string' && /settings|r.glages/i.test(tab));
}
if (!settings) fail('#settings did not open Settings');
// back to the home screen, the second tab
await evaluate("document.querySelectorAll('nav button.tab')[1]?.click()");
ws.close();

// idle: the app and every helper it started, over the last idleSeconds
await sleep(3000);
const sample = () => {
  const pids = tree();
  // the second sample counts the interval only (-c d)
  const out = execFileSync('/usr/bin/top', ['-l', '2', '-s', String(idleSeconds), '-c', 'd', '-stats', 'pid,cpu,idlew', ...pids.flatMap((p) => ['-pid', String(p)])]).toString();
  const last = out.slice(out.lastIndexOf('PID'));
  const rows = last.split('\n').slice(1).map((l) => l.trim().split(/\s+/)).filter((r) => r.length === 3);
  // each process's phys_footprint (its dirty memory, shared pages not counted again per process)
  const footprint = execFileSync('/usr/bin/footprint', ['-f', 'bytes', ...pids.map(String)]).toString();
  const footprints = [...footprint.matchAll(/^(.*) \[\d+\]: \S+\s+Footprint: (\d+) B/gm)].map((m) => [m[1], Math.round(Number(m[2]) / 1048576)]);
  return {
    processes: rows.length,
    cpu_percent: rows.reduce((a, r) => a + parseFloat(r[1]), 0),
    wakeups_per_s: rows.reduce((a, r) => a + parseFloat(r[2]), 0) / idleSeconds,
    footprint_mb: footprints.reduce((a, [, mb]) => a + mb, 0),
    footprints_mb: footprints.map(([name, mb]) => `${name} ${mb}`),
  };
};
const idle = sample();

quit();
await Promise.race([exited, sleep(10_000)]);
await sleep(500);
const left = helpers.filter((pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch {
    return false;
  }
});
for (const pid of left) process.kill(pid, 'SIGKILL');
console.log(JSON.stringify({ launch: warm ? 'warm' : 'cold', first_card_ms: Math.round(firstCard), ...idle, left_running: left.length }));
process.exit(left.length === 0 ? 0 : 1);
