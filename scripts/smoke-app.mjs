// Launches a built Lexis.app on made-up media, waits for the home screen's first card, counts the
// viewports the page was laid out at, checks the menu's Settings route and the session, samples the
// idle cost of the app and its helpers, then quits it. A work dir with an existing library index is a
// warm launch; --fullscreen opens it full screen, as a first run does.
// Usage: node scripts/smoke-app.mjs [--fullscreen] <Lexis.app> <work dir> [idle seconds]
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const args = process.argv.slice(2);
const fullscreen = args[0] === '--fullscreen';
const [app, work, idleArg] = args.slice(fullscreen ? 1 : 0);
if (!app || !work) throw new Error('usage: node scripts/smoke-app.mjs [--fullscreen] <Lexis.app> <work dir> [idle seconds]');
const idleSeconds = Number(idleArg ?? 10);
const data = resolve(work, 'data');
const media = resolve(work, 'media');
const warm = existsSync(join(data, 'cache', 'index.sqlite'));
if (!warm) {
  for (const [dir, files] of [
    ['Movies', ['Harbor Lights (2019).mkv', 'Glass Orchard (2021).mkv', 'The Ninth Wave (2011).mkv']],
    ['Shows/Signal Line/Season 01', ['Signal Line S01E01.mkv', 'Signal Line S01E02.mkv']],
  ]) {
    mkdirSync(join(media, dir), { recursive: true });
    for (const file of files) {
      const path = join(media, dir, file);
      if (!existsSync(path)) writeFileSync(path, Buffer.alloc(4096), { flag: 'wx' });
    }
  }
  mkdirSync(data, { recursive: true });
}
const store = join(data, 'store.json');
const stored = existsSync(store) ? JSON.parse(readFileSync(store, 'utf8')) : {};
// windowed unless asked, so a run never takes the screen full screen
if (fullscreen) delete stored['lexis.windowed'];
else stored['lexis.windowed'] = '01';
writeFileSync(store, JSON.stringify(stored));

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
const send = (method, params) =>
  new Promise((r) => {
    const i = ++id;
    pending.set(i, r);
    ws.send(JSON.stringify({ id: i, method, params }));
  });
const evaluate = (expression) =>
  send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true }).then((m) => m.result?.result?.value);
// every viewport the launch's document is laid out at: one when the window's size is final at once
await send('Page.addScriptToEvaluateOnNewDocument', {
  source:
    "window.__viewports = [innerWidth + 'x' + innerHeight];" +
    "addEventListener('resize', () => __viewports.push(innerWidth + 'x' + innerHeight));",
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

// null when the launch's document came before DevTools did (a fast warm launch)
const viewports = await evaluate('globalThis.__viewports ?? null');
if (new Set(viewports ?? []).size > 1) fail(`the launch laid the page out at ${viewports.join(', ')}`);
const privatePage = await evaluate(String.raw`
  /^https:\/\/[0-9a-f]{32}\.stitch\.invalid$/.test(location.origin) &&
  location.href === location.origin + '/' &&
  [performance.getEntriesByType('navigation')[0]?.name ?? '', ...performance.getEntriesByType('resource').map(e => e.name)]
    .every(url => !url.includes('token'))`);
if (!privatePage) fail('the launch did not use a private, token-free Stitch origin');
const status = (path) => evaluate(`fetch(${JSON.stringify(path)}, { credentials: 'omit' }).then(r => r.status)`);
if ((await status('/api/bootstrap')) !== 200) fail('the app API required a cookie');
if ((await status('/?api=https://example.invalid')) !== 403) fail('the document accepted an external API override');

const settingsOpen = async () => {
  for (let i = 0; i < 500; i++) {
    const tab = await evaluate(
      "location.hash === '' && (document.querySelector('nav [aria-current=\"page\"]')?.getAttribute('aria-label') ?? '')",
    );
    if (typeof tab === 'string' && /settings|r.glages/i.test(tab)) return true;
    await sleep(10);
  }
  return false;
};
const home = () => evaluate("document.querySelectorAll('nav button.tab')[1]?.click()");
// the menu's Settings: a move to #settings, then a load on it (asked during the launch, a reload)
await evaluate("location.hash = 'settings'");
if (!(await settingsOpen())) fail('a move to #settings did not open Settings');
await home();
await evaluate("history.replaceState(null, '', '/#settings'); setTimeout(() => location.reload())");
await sleep(100);
if (!(await settingsOpen())) fail('a load on #settings did not open Settings');
await home();

// A scan can still be building the search index after the first card appears.
const idleStart = performance.now();
const deadline = setTimeout(() => fail('indexing did not finish in 120 s'), 120_000);
while (!(await evaluate(
  "fetch('/api/bootstrap').then(r => r.json()).then(b => b.scan_progress === null && b.pass_run.phase === 'done')",
))) {
  await sleep(500);
}
clearTimeout(deadline);
const index_wait_ms = Math.round(performance.now() - idleStart);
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
console.log(JSON.stringify({ launch: warm ? 'warm' : 'cold', fullscreen, first_card_ms: Math.round(firstCard), viewports, index_wait_ms, ...idle, left_running: left.length }));
process.exit(left.length === 0 ? 0 : 1);
