import assert from 'node:assert/strict';
import { spawn, type ChildProcess } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import type { ServerResponse } from 'node:http';
import { after, afterEach, before, describe, it } from 'node:test';
import { fileURLToPath } from 'node:url';
import { createServer, type ViteDevServer } from 'vite';

// Screens mounted alone in headless Chrome, driven by key presses as the remote sends them.
const CHROME = process.env.CHROME ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';
const root = fileURLToPath(new URL('..', import.meta.url));
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

// A library of 200 films in name order, and three in the one genre.
const films = Array.from({ length: 200 }, (_, i) => ({
  id: i,
  kind: 'movie',
  name: `Film ${String(i).padStart(3, '0')}`,
  year: 2000,
  file_count: 1,
  first_file_id: i,
}));
const dramas = films.slice(0, 3).map((f) => ({ ...f, id: 1000 + f.id, name: `Drama ${f.id}` }));

const asks: { limit: number; offset: number }[] = [];

let scanning: false | 'home' | 'series' | 'indexed' = false;
let indexed = Promise.withResolvers<void>();

async function library(url: URL, res: ServerResponse) {
  const offset = Number(url.searchParams.get('offset'));
  const limit = Number(url.searchParams.get('limit'));
  asks.push({ offset, limit });
  const all = url.searchParams.get('genre') ? dramas : scanning === 'home' || scanning === 'series' ? [] : films;
  // a later page answers slowly, so a filter can change while it is in flight
  if (offset > 0) await sleep(400);
  res.setHeader('content-type', 'application/json');
  res.end(
    JSON.stringify({
      kind: 'movie',
      scan_changes: scanning ? 0 : null,
      sort: 'name',
      offset,
      limit,
      total: scanning === 'series' && !all.length ? 1 : all.length,
      items: all.slice(offset, offset + limit),
      letters: all === films ? [{ letter: 'F', offset: 0 }, { letter: 'M', offset: 150 }] : [],
      facets: { genres: ['Drama'], min_year: 2000, max_year: 2000 },
    }),
  );
}

const nobody = { max_minutes: null, kind: null, unseen: false, rewatch: false, decade: null, people: [], mood: null, tonight: false, text: '' };
// two titles by name and one by its cast, whatever is typed
const hits = [
  { item: films[0], reason: { kind: 'name' } },
  { item: films[1], reason: { kind: 'name' } },
  { item: { ...films[3], name: 'A House of Small Hours' }, reason: { kind: 'name' } },
  { item: films[2], reason: { kind: 'cast', who: 'Ann Example' } },
];

// a film with a trailer, a tone and two others in its saga, one of them also its genre's
const detail = {
  item: films[1],
  detail: {
    overview: null, genres: ['Drama'], cast: [], has_poster: false, tmdb_id: 7, watched: false, plays: 0, in_watchlist: false,
    resume_file_id: null, resume_position_secs: 0, resume_duration_secs: 0, runtime_secs: 0, directors: [], writers: [],
    composers: [], critics: null, audience: null, media: null, verdict: null, tones: ['gripping', 'mind'], versions: [],
  },
  episodes: [], up_next: null, after_this: null, evidence: null, similar: [films[5]], taste: null,
  trailer: { state: 'ready', youtube_key: 'abc123' },
};
const more: Record<string, unknown[]> = { saga: [films[2], films[3]], genre: [films[3], films[4]], cast: [] };

const shownSources = [{ id: 'a', module: 'local', name: 'Films', detail: '/media/films', titles: 3, files: 4, last_scan: 1, last_error: null as string | null }];
const sources = {
  sources: shownSources,
  modules: [],
  scan_progress: null,
  pass_progress: { total: 0, described: 0, linked: 0, embedded: 0 },
  pass_run: { phase: 'done' },
  has_tmdb_key: false,
  encoder: 'small',
  queued_writes: 0,
};

const reads = { detail: 0, changes: 0 };
const posted: { path: string; body: unknown }[] = [];
let landed = false;
// requests per path in the whole app, and the host's changes count a stop moves
const served: Record<string, number> = {};
let hostChanges = 0;
// set while a test plays a real clip: the home then holds it part way through
let queued = false;
// what the next play answers: its stream and the host's resume point
let stream = '';
let resumeMs = 0;
// how long a title's page takes to read
let detailMs = 0;
// set while a test offers moods: one of three films and one of one
let moody = false;
// the evening the home deals, none unless a test sets one; a long name heading the first row while set
let tonight: unknown = null;
let longName = false;
// the taste the host answers: nothing once released, a log longer than a screen, else two tastes
let tasteCase: Promise<void> | 'long' | null = null;
// set while the hero names the taste it comes from
let door = false;
// the titles a pushed row reads, none by default
let rowFilms: unknown[] = [];
// Fail a request, delay it in milliseconds, or hold it until the test releases it.
const chunks: Record<string, true | number | Promise<void>> = {};
const started = { item: films[10], resume_file_id: 10, position_secs: 10, duration_secs: 120, season: null, episode: null };
const rows = [10, 30, 50].map((at) => ({ reason: { type: 'recently_added' }, items: films.slice(at, at + 12), more: false, places: [] }));
const moods = [{ key: 'light', title_ids: [10, 11, 12] }, { key: 'chills', title_ids: [13] }];
const json = (res: ServerResponse, body: unknown) => {
  res.setHeader('content-type', 'application/json');
  res.end(JSON.stringify(body));
};

let vite: ViteDevServer;
let chrome: ChildProcess;
let profile: string;
let devtools: string;

before(async () => {
  if (!existsSync(CHROME)) return;
  vite = await createServer({
    root,
    logLevel: 'silent',
    cacheDir: 'node_modules/.cache/browser-test-vite',
    optimizeDeps: { noDiscovery: true, include: [] },
    server: { host: '127.0.0.1', port: 0, strictPort: false, hmr: false },
    plugins: [
      {
        name: 'test-api',
        configureServer(server) {
          server.middlewares.use((req, res, next) => {
            const url = new URL(req.url ?? '/', 'http://test');
            served[url.pathname] = (served[url.pathname] ?? 0) + 1;
            const chunk = chunks[url.pathname];
            if (chunk instanceof Promise) return void chunk.then(() => next());
            // a negative wait fails after that long
            if (chunk === true || (typeof chunk === 'number' && chunk < 0)) {
              res.statusCode = 500;
              return void setTimeout(() => res.end(), chunk === true ? 0 : -chunk);
            }
            if (chunk) return void setTimeout(next, chunk);
            if (url.pathname === '/api/library') return void library(url, res);
            if (url.pathname === '/api/row-items') return void json(res, { items: rowFilms });
            if (scanning === 'home' && url.pathname === '/api/bootstrap')
              return void json(res, { language: 'en', sources: shownSources });
            if (url.pathname === '/api/home') {
              if (scanning === 'home') return void json(res, { changes: 0, scan_changes: 0,
                rows: [], queue: [], moods: [], review: [], evening: null, tonight: null });
              const first = longName ? [{ ...rows[0], items: [{ ...films[151], name: 'The Long and Winding Night of the Small Hours' }, ...rows[0].items] }] : [rows[0]];
              const home = { changes: hostChanges, rows: [...first, ...rows.slice(1)], tonight, evening: null, queue: queued ? [started] : [], moods: moody ? moods : [], review: [] };
              return void json(res, { ...home, library_changed: false, artwork_settled: 0 });
            }
            // a play is answered after a while, so a second press lands while the first is in flight
            if (url.pathname === '/api/play') {
              // a session of its own per play, its stream named by it, as the host does
              const id = `s${served[url.pathname]}`;
              const session = { url: `${stream || (queued ? '/tests/browser/chapters.webm' : '/media/none.mkv')}?session=${id}`, session_id: id, file_size: 0, is_stitch_source: false, title_id: 10, file_id: 10, title: 'Film 010' };
              const marks = { subtitle: null, intro: null, recap: null, credits: null, skip_marks: [], next_episode: null, media: null };
              let body = '';
              req.on('data', (c) => (body += c));
              return void req.on('end', () => {
                posted.push({ path: url.pathname, body: JSON.parse(body) });
                setTimeout(() => json(res, { ...session, ...marks, duration_ms: 120_000, resume_ms: resumeMs }), 200);
              });
            }
            if (url.pathname === '/api/stop') {
              let body = '';
              req.on('data', (c) => (body += c));
              return void req.on('end', () => {
                posted.push({ path: url.pathname, body: JSON.parse(body) });
                json(res, { stopped: true, ticket: ++hostChanges });
              });
            }
            if (url.pathname === '/api/taste/mute') return void json(res, { ok: true, ticket: ++hostChanges });
            // a window's launches are its days; a home row of the saga is in the longest window alone
            if (url.pathname === '/api/stats') {
              const d = Number(url.searchParams.get('days'));
              const surfaces = d === 90 ? [{ surface: 'row', detail: 'saga', launched: 3, finished: 2 }] : [];
              return void json(res, { launches: d, finished: d - 1, surfaces, trio_evenings: 2, trio_accepted: 1, median_decision_secs: d === 7 ? null : 75, deferrals_per_evening: 0.5 });
            }
            if (url.pathname === '/api/embeddings/download') {
              let body = '';
              req.on('data', (c) => (body += c));
              return void req.on('end', () => {
                posted.push({ path: url.pathname, body: JSON.parse(body) });
                json(res, { encoder: JSON.parse(body).model });
              });
            }
            const other = /^\/api\/detail\/(\d+)(\/more)?$/.exec(url.pathname);
            if (other && Number(other[1]) > 2 && Number(other[1]) < 200) {
              const rail = url.searchParams.get('rail') ?? '';
              // film 4 has a summary to read
              const id = Number(other[1]);
              const about = { ...detail.detail, overview: id === 4 ? 'A summary read whole.' : null };
              // films 150 and 151 have long names, the first one still on one line of the display face
              const name = new Map([[150, 'A House of Small Hours'], [151, 'The Long and Winding Night of the Small Hours']]).get(id);
              const item = name ? { ...films[id], name } : films[id];
              const body = other[2] ? { items: more[rail] ?? [] } : { ...detail, item, detail: about, taste: door ? { leader_id: 3, leader: 'Film 003', affinity: 1, rejected: '' } : null, changes: hostChanges };
              return void setTimeout(() => json(res, body), other[2] ? 0 : detailMs);
            }
            if (url.pathname === '/api/sources') {
              if (scanning === 'indexed') return void json(res, { ...sources, changes: 1, scan_progress: {} });
              res.setHeader('content-type', 'application/json');
              return void res.end(JSON.stringify(sources));
            }
            // title 2's trailer is still being asked about: it lands once a held wait for changes is answered
            if (url.pathname === '/api/changes') {
              reads.changes++;
              if (scanning) return void indexed.promise.then(() => json(res, { changes: 1 }));
              return void setTimeout(() => {
                landed = true;
                res.setHeader('content-type', 'application/json');
                res.end(JSON.stringify({ changes: Math.max(1, hostChanges) }));
              }, 300);
            }
            if (url.pathname.startsWith('/api/detail/2')) {
              const trailer = landed ? detail.trailer : { state: 'fetching' };
              const own = url.pathname.endsWith('/trailer');
              if (url.pathname === '/api/detail/2') reads.detail++;
              res.setHeader('content-type', 'application/json');
              const body = own ? { changes: 1, trailer } : { ...detail, item: films[2], changes: 0, trailer };
              return void res.end(JSON.stringify(url.pathname.endsWith('/more') ? { items: [] } : body));
            }
            if (['/api/verdict', '/api/tonight/queue', '/api/stats/launch', '/api/prefs', '/api/watch'].includes(url.pathname)) {
              let body = '';
              req.on('data', (c) => (body += c));
              return void req.on('end', () => {
                posted.push({ path: url.pathname, body: JSON.parse(body) });
                json(res, { ok: true });
              });
            }
            // film 1 proposes film 7 for after it once it has a verdict, as the core does
            if (url.pathname.startsWith('/api/detail/1')) {
              res.setHeader('content-type', 'application/json');
              const rail = url.searchParams.get('rail') ?? '';
              const judged = posted.some((p) => p.path === '/api/verdict');
              const body = { ...detail, after_this: judged ? films[7] : null };
              return void res.end(JSON.stringify(url.pathname.endsWith('/more') ? { items: more[rail] ?? [] } : body));
            }
            // a director of five who acted in one of them and wrote two others
            if (url.pathname === '/api/person/5') {
              const directed = films.slice(10, 15);
              return void json(res, { person_id: 5, name: 'Ann Example', acted_in: [films[10]], directed, wrote: films.slice(20, 22), scored: [] });
            }
            // two tastes, one with all a profile can say, and a log of a film finished half a minute ago
            if (url.pathname === '/api/taste') {
              if (tasteCase instanceof Promise) return void tasteCase.then(() => json(res, { profile: { facets: [], avoid: [] }, facets: [], ledger: [] }));
              const log = tasteCase === 'long' ? 40 : 1;
              const lead = { genres: ['Mystery', 'Drama'], keywords: ['harbours'], directors: ['Ann Example'], decade_from: 2010, decade_to: 2010, tones: ['mind'] };
              return void json(res, {
                profile: { facets: [{ leader_id: 3, leader: 'Film 003', share: 0.5, ...lead }], avoid: ['Horror'] },
                facets: [
                  { leader_id: 3, leader: 'Film 003', weight: 1, muted: false, shift: 0.12 },
                  { leader_id: 4, leader: 'Film 004', weight: 0.25, muted: true, shift: null },
                ],
                ledger: Array.from({ length: log }, () => ({ at: Math.floor(Date.now() / 1000) - 30, kind: 'finished', title: 'Film 003' })),
              });
            }
            if (url.pathname === '/api/person/6') return void json(res, { person_id: 6, name: 'Bo Example', acted_in: [], directed: [], wrote: [], scored: [] });
            if (url.pathname === '/api/search' || url.pathname === '/api/ask') {
              res.setHeader('content-type', 'application/json');
              const body = url.pathname === '/api/search' ? { hits, relaxed: false } : { filters: nobody, items: [] };
              return void res.end(JSON.stringify(body));
            }
            if (url.pathname.startsWith('/api/')) {
              res.statusCode = 404;
              return void res.end('{}');
            }
            if (url.pathname !== '/test.html') return next();
            res.setHeader('content-type', 'text/html');
            res.end('<!doctype html><html><body><script type="module" src="/tests/browser/page.ts"></script></body></html>');
          });
        },
      },
    ],
  });
  await vite.listen();
  profile = mkdtempSync(`${root}node_modules/.cache/chrome-`);
  chrome = spawn(CHROME, [
    '--headless=new',
    '--remote-debugging-port=0',
    `--user-data-dir=${profile}`,
    '--window-size=1920,1080',
    '--no-first-run',
    'about:blank',
  ]);
  devtools = await new Promise<string>((resolve, reject) => {
    let err = '';
    chrome.stderr?.on('data', (d: Buffer) => {
      err += d;
      const m = /DevTools listening on ws:\/\/([^/]+)\//.exec(err);
      if (m) resolve(m[1]);
    });
    chrome.on('exit', () => reject(new Error(err)));
  });
});

after(async () => {
  if (chrome && chrome.exitCode === null) {
    const exited = new Promise((r) => chrome.once('exit', r));
    chrome.kill();
    await exited;
  }
  await vite?.close();
  if (profile) rmSync(profile, { recursive: true, force: true, maxRetries: 5 });
});

/** Opens a screen in a new tab; `press` sends a key as the remote does, `run` evaluates in the page. */
async function open(screen: string) {
  const address = vite.httpServer?.address();
  const port = typeof address === 'object' && address ? address.port : 0;
  const url = `http://127.0.0.1:${port}/test.html?screen=${screen}`;
  const tab = await (await fetch(`http://${devtools}/json/new?${encodeURIComponent(url)}`, { method: 'PUT' })).json();
  const ws = new WebSocket(tab.webSocketDebuggerUrl);
  await new Promise((r) => ws.addEventListener('open', r));
  let id = 0;
  const pending = new Map<number, (v: { result?: { result?: { value?: unknown } } }) => void>();
  ws.addEventListener('message', (e) => {
    const m = JSON.parse(String(e.data));
    pending.get(m.id)?.(m);
    pending.delete(m.id);
  });
  const send = (method: string, params = {}) =>
    new Promise<{ result?: { result?: { value?: unknown } } }>((r) => {
      pending.set(++id, r);
      ws.send(JSON.stringify({ id, method, params }));
    });
  await send('Emulation.setDeviceMetricsOverride', { width: 1920, height: 1080, deviceScaleFactor: 1, mobile: false });
  const run = async <T>(expression: string): Promise<T> =>
    (await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true })).result?.result?.value as T;
  const until = async (expression: string) => {
    for (let i = 0; !(await run<boolean>(expression)); i++) {
      if (i === 100) throw new Error(`never true: ${expression}`);
      await sleep(50);
    }
  };
  const codes: Record<string, number> = { ArrowUp: 38, ArrowDown: 40, ArrowLeft: 37, ArrowRight: 39, Enter: 13, Escape: 27, Backspace: 8, m: 77, ' ': 32, i: 73, Tab: 9 };
  const press = async (key: string) => {
    // Chrome activates a focused button on the character sent with Enter or Space.
    const k = { key, code: key === ' ' ? 'Space' : key, windowsVirtualKeyCode: codes[key] };
    const text = key === 'Enter' ? '\r' : key === ' ' ? ' ' : undefined;
    await send('Input.dispatchKeyEvent', { type: 'keyDown', ...k, text });
    await send('Input.dispatchKeyEvent', { type: 'keyUp', ...k });
  };
  const close = async () => {
    ws.close();
    await fetch(`http://${devtools}/json/close/${tab.id}`);
  };
  // The first import compiles the fixture and its dependencies. Start focus deadlines once it is mounted.
  await until(`location.pathname === '/test.html' && document.body && import('/tests/browser/page.ts').then(() => true)`);
  return { run, until, press, close };
}

const cards = `[...document.querySelectorAll('.library-grid [data-focus-key]')].map((e) => e.dataset.focusKey)`;

describe('in a browser', { skip: !existsSync(CHROME) && 'no Chrome' }, () => {
  // a test that fails half way leaves no fixture set for the next one
  afterEach(() => {
    indexed.resolve();
    indexed = Promise.withResolvers<void>();
    scanning = queued = moody = longName = door = false;
    rowFilms = [];
    tonight = tasteCase = null;
    stream = '';
    resumeMs = detailMs = 0;
    sources.sources = shownSources;
    for (const k of Object.keys(chunks)) delete chunks[k];
  });

  it('drops a page read for the filter the viewer just left', async () => {
    const page = await open('library');
    await page.until(`document.querySelectorAll('.library-grid [data-focus-key]').length === 64`);
    // the next page is asked for, and the genre changes while it is read
    await page.run(`window.scrollTo(0, document.body.scrollHeight)`);
    await sleep(100);
    await page.run(`document.querySelectorAll('.pills .pill')[3].click()`);
    await page.run(`[...document.querySelectorAll('dialog[open] .option')].find((o) => o.textContent.includes('Drama')).click()`);
    await sleep(700);
    assert.deepEqual(await page.run(cards), ['library:movie-1000', 'library:movie-1001', 'library:movie-1002']);
    await page.close();
  });

  it('heads a person with their face, name and jobs, one rail per full job and the rest shared', async () => {
    const page = await open('person');
    await page.until(`!!document.querySelector('.row-band')`);
    const head = await page.run<{ name: number; face: number; lines: string[] }>(`({
      name: parseFloat(getComputedStyle(document.querySelector('.person-head h1')).fontSize),
      face: document.querySelector('.person-head .disc').getBoundingClientRect().width,
      lines: [...document.querySelectorAll('.person-head p')].map((p) => p.textContent.trim()),
    })`);
    assert.deepEqual(head, { name: 108, face: 160, lines: ['Acting  ·  Directing  ·  Writing', '7 in your library'] });
    const rails = await page.run(`[...document.querySelectorAll('.row-band')].map((r) => r.querySelector('h2').textContent + ' ' + r.querySelectorAll('.card').length)`);
    assert.deepEqual(rails, ['Directing  ·  5 5', 'Writing 2']);
    // the library's poster, its name on the placeholder, its caption shown under the remote alone; the remote
    // lands on the first one, as tvOS's default focus
    const card = `document.querySelector('.row-band .card')`;
    assert.equal(await page.run(`document.activeElement === ${card}`), true, 'the remote on the first card');
    const rest = `document.querySelectorAll('.row-band .card')[1]`;
    const look = `[...(({ width, height }) => [width, height])(${rest}.querySelector('.frame').getBoundingClientRect()), getComputedStyle(${rest}.querySelector('.caption')).opacity, ${rest}.querySelector('.fallback').textContent.includes('Film 011')]`;
    assert.deepEqual(await page.run(look), [300, 450, '0', true]);
    await sleep(400);
    assert.equal(await page.run(`getComputedStyle(${card}.querySelector('.caption')).opacity`), '1');
    await page.close();
  });

  it('sets a long title smaller only when one line of the display face cannot hold it', async () => {
    const sizes: number[] = [];
    for (const id of [150, 151]) {
      const page = await open(`detail&title=${id}`);
      await page.until(`document.querySelector('.title')?.textContent.includes('Hours')`);
      sizes.push(await page.run<number>(`parseFloat(getComputedStyle(document.querySelector('.title')).fontSize)`));
      await page.close();
    }
    assert.deepEqual(sizes, [108, 72]);
  });

  it('reads a summary whole until back, with no button of its own', async () => {
    const page = await open('detail&title=4');
    await page.until(`!!document.querySelector('.overview')`);
    await page.run(`document.querySelector('.overview').click()`);
    assert.ok(await page.run(`document.querySelector('.reader').open`));
    assert.equal(await page.run(`document.querySelector('.reader button')`), null, 'select has nothing to press');
    await page.press('Escape');
    assert.equal(await page.run(`document.querySelector('.reader').open`), false, 'back closes it');
    await page.close();
  });

  it('opens the summary reader from the remote clear of the overscan inset, with no ring round it', async () => {
    const page = await open('detail&title=4');
    await page.until(`!!document.querySelector('.overview')`);
    await page.run(`document.querySelector('.overview').focus()`);
    await page.press(' ');
    await page.until(`document.querySelector('.reader').open`);
    const got = await page.run<{ focused: boolean; outline: string; top: number }>(`(() => {
      const r = document.querySelector('.reader');
      return { focused: r.matches(':focus-visible'), outline: getComputedStyle(r).outlineStyle, top: r.querySelector('h2').getBoundingClientRect().top };
    })()`);
    assert.ok(got.focused, 'the remote is on the reader');
    assert.equal(got.outline, 'none', 'no ring: tvOS draws none round a focused scroll view');
    assert.equal(got.top, 60 + 64, 'the safe area, then the reader s64');
    await page.close();
  });

  it('opens a menu on its first line, the choice in use ticked', async () => {
    const page = await open('library');
    await page.until(`document.querySelectorAll('.pills .pill').length > 4`);
    await page.run(`document.querySelectorAll('.pills .pill')[4].click()`);
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'Recently Added');
    assert.equal(await page.run(`document.querySelector('dialog[open] [aria-checked="true"]').textContent.trim()`), 'Title');
    await page.run(`document.querySelector('dialog[open]').close()`);
    await page.close();
  });

  it('lands a letter on its titles, reading only the pages near it, each once', async () => {
    const page = await open('library');
    await page.until(`document.querySelectorAll('.library-grid [data-focus-key]').length === 64`);
    asks.length = 0;
    // the remote passes letters faster than their pages are read
    const letter = (l: string) => `[...document.querySelectorAll('.letter')].find((e) => e.textContent.trim() === '${l}').focus()`;
    await page.run(`${letter('M')}; ${letter('F')}; ${letter('M')}`);
    await page.until(`!!document.querySelector('[data-focus-key="library:movie-150"]')`);
    await sleep(500);
    const shown = await page.run<string[]>(cards);
    assert.equal(new Set(shown).size, shown.length, 'no title twice');
    assert.ok(shown.includes('library:movie-0'), 'the titles before stay');
    assert.ok(asks.every((a) => a.limit <= 64), `pages only, never the library up to a letter: ${JSON.stringify(asks)}`);
    assert.equal(new Set(asks.map((a) => a.offset)).size, asks.length, 'each page read once');
    const top = await page.run<number>(`document.querySelector('[data-focus-key="library:movie-150"]').getBoundingClientRect().top`);
    assert.ok(top >= 0 && top < 1080, `the title jumped to is on screen (top ${top})`);
    await page.close();
  });

  it('enters the bar on the open tab, not the one last focused', async () => {
    const page = await open('bar');
    await page.until(`!!document.querySelector('.tab')`);
    await page.run(`document.querySelectorAll('.tab')[1].focus(); document.getElementById('below').focus()`);
    await page.press('ArrowUp');
    assert.equal(await page.run(`document.activeElement.getAttribute('aria-current')`), 'page');
    await page.close();
  });

  it('says why a film failed in a panel that owns the remote, and tries again or goes back', async () => {
    const page = await open('player');
    await page.until(`!!document.querySelector('.failure') && document.activeElement?.textContent.trim() === 'Try Again'`);
    const shown = `[...document.querySelectorAll('.failure p, .failure button')].map((e) => e.textContent.trim()).filter(Boolean).length + '/' + document.querySelector('.hud').classList.contains('hidden')`;
    assert.equal(await page.run(shown), '4/true', 'the message, why, Try Again and Back, the controls hidden');
    await page.press('ArrowRight');
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'Back');
    await page.press('ArrowLeft');
    // the panel is modal: the player's keys, Tab and a click on the picture go nowhere
    for (const key of ['i', 'm']) {
      await page.press(key);
      assert.equal(await page.run(`document.activeElement.textContent.trim() + '/' + !!document.querySelector('.band')`), 'Try Again/false', `${key} stays in the panel`);
    }
    await page.press('Tab');
    await page.press('Tab');
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'Back', 'Tab moves between the buttons, and no further');
    await page.press('ArrowLeft');
    await page.run(`document.querySelector('video').click()`);
    assert.ok(await page.run(`!!document.querySelector('.failure')`), 'a click on the picture keeps the panel');
    await page.press(' ');
    await sleep(100);
    assert.deepEqual(await page.run(`window.retries.map(String)`), ['undefined'], 'space presses Try Again, where the session starts: the film never opened');
    await page.close();
  });

  it('tries a failed film again in a new session, from where it failed, the remote on the bar', async () => {
    queued = true;
    const page = await open('app');
    await page.until(`!!document.querySelector('.row-band .card')`);
    await page.run(`document.querySelector('.row-band .card').click()`);
    const play = `document.querySelector('main > div:not([hidden]) .detail-screen .actions button')`;
    await page.until(`!!${play}`);
    const plays = served['/api/play'] ?? 0;
    await page.run(`${play}.focus()`);
    await page.press('Enter');
    await page.until(`document.querySelector('video')?.currentTime > 0`);
    // the stream drops two seconds in
    await page.run(`(() => { const v = document.querySelector('video'); v.currentTime = 2; v.dispatchEvent(new Event('error')); })()`);
    await page.until(`document.activeElement?.textContent.trim() === 'Try Again'`);
    const retry = Promise.withResolvers<void>();
    chunks['/tests/browser/chapters.webm'] = retry.promise;
    await page.press(' ');
    await page.press(' ');
    await page.until(`document.querySelector('video')?.src.includes('session=s${plays + 2}') && document.querySelector('video').readyState === 0`);
    // The failed session's auto-hide deadline passes while the new stream loads.
    await sleep(3400);
    assert.ok(await page.run(`document.activeElement.matches('.hud:not(.hidden) .scrubber')`));
    await page.run(`document.querySelector('video').addEventListener('play', e => { window.resumedAt = e.target.currentTime }, { once: true })`);
    retry.resolve();
    await page.until(`window.resumedAt !== undefined`);
    assert.equal(served['/api/play'], plays + 2, 'one new session for the retry');
    assert.ok(Math.abs((await page.run<number>(`window.resumedAt`)) - 2) < 0.5, 'from where it failed');
    assert.equal(await page.run(`!!document.querySelector('.failure')`), false);
    assert.ok(await page.run(`document.activeElement.matches('.hud:not(.hidden) .scrubber')`), 'the remote is on the visible bar');
    await page.close();
  });

  it('tries a film that never opened again from the resume point, and writes no position it never reached', async () => {
    queued = true;
    stream = '/media/none.mkv';
    resumeMs = 60_000;
    const page = await open('app');
    await page.until(`!!document.querySelector('.row-band .card')`);
    await page.run(`document.querySelector('.row-band .card').click()`);
    const play = `document.querySelector('main > div:not([hidden]) .detail-screen .actions button')`;
    await page.until(`!!${play}`);
    const before = posted.length;
    await page.run(`${play}.focus(); ${play}.click()`);
    await page.until(`document.activeElement?.textContent.trim() === 'Try Again'`);
    assert.equal(await page.run(`document.querySelector('video').readyState`), 0, 'it failed before it opened');
    stream = '/tests/browser/long.webm';
    await page.press(' ');
    await page.until(`document.querySelector('video')?.src.includes('long.webm') && document.querySelector('video').readyState >= 1`);
    await sleep(300);
    assert.ok((await page.run<number>(`document.querySelector('video').currentTime`)) >= 59, 'from the resume point');
    const sessionId = new URL(await page.run<string>(`document.querySelector('video').src`)).searchParams.get('session');
    await page.run(`window.finishedVideo = document.querySelector('video'); true`);
    // the film closes on a stop that writes where it was: every position written is past the resume point
    // the controls go first, the film on the next press
    for (let i = 0; i < 3 && (await page.run<boolean>(`!!document.querySelector('.scrubber')`)); i++) {
      await page.press('Escape');
      await sleep(200);
    }
    await page.until(`!document.querySelector('.scrubber')`);
    await sleep(300);
    const written = posted.slice(before).filter((p) => (p.path === '/api/stop' || p.path === '/api/watch') && (p.body as { position_secs?: number }).position_secs !== undefined);
    assert.ok(written.some((p) => p.path === '/api/watch'));
    assert.ok(written.every((p) => (p.body as { session_id?: string }).session_id === sessionId), 'all progress belongs to the retry');
    assert.ok(written.some((p) => p.path === '/api/stop'), JSON.stringify(written));
    assert.ok(written.every((p) => (p.body as { position_secs: number }).position_secs >= 59), JSON.stringify(written));
    assert.deepEqual(
      await page.run(`[window.finishedVideo.hasAttribute('src'), window.finishedVideo.networkState, window.finishedVideo.readyState]`),
      [false, 0, 0],
      'closing releases the media even while the element is retained',
    );
    await page.close();
  });

  it('does not save track labels as preferred languages', async () => {
    const page = await open('player&chapters');
    await page.until(`document.activeElement?.classList.contains('scrubber')`);
    await page.run(`import('/src/lib/api.ts').then(({ api }) => {
      window.saved = [];
      api.patchPrefs = async patch => window.saved.push(patch);
      Object.defineProperty(document.querySelector('video'), 'audioTracks', { value: [
        { language: 'eng', label: 'Main', enabled: true },
        { language: '', label: 'Director commentary', enabled: false },
        { language: 'fra', label: 'Stereo', enabled: false },
      ] });
    })`);
    await page.press('a');
    assert.equal(await page.run(`document.querySelector('video').audioTracks[1].enabled`), true);
    await page.press('a');
    await page.run(`document.querySelector('video').addTextTrack('subtitles', 'Off screen').mode = 'disabled'`);
    await page.press('c');
    assert.equal(await page.run(`document.querySelector('video').textTracks[0].mode`), 'showing');
    await page.press('c');
    assert.deepEqual(await page.run('window.saved'), [
      { preferred_audio_lang: 'fr' },
      { subtitles_enabled: true, preferred_subtitle_lang: '' },
      { subtitles_enabled: false, preferred_subtitle_lang: 'off' },
    ]);
    await page.close();
  });

  it('opens the player tab under the focus and closes it on the way back to the bar', async () => {
    const page = await open('player&chapters');
    await page.until(`document.activeElement?.classList.contains('scrubber')`);
    const focused = `document.activeElement.textContent.trim()`;
    await page.press('ArrowDown');
    assert.equal(await page.run(focused), 'Info');
    assert.ok(await page.run(`!!document.querySelector('.band .actions')`), 'the Info tab is open');
    await page.press('ArrowRight');
    assert.equal(await page.run(focused), 'Chapters');
    await page.press('ArrowRight');
    assert.equal(await page.run(focused), 'Picture');
    await page.press('ArrowDown');
    assert.equal(await page.run(focused), '1.0x', 'down lands on the speed in use');
    await page.press('ArrowUp');
    assert.equal(await page.run(focused), 'Picture', 'up from the band is the open tab');
    await page.press('ArrowUp');
    assert.ok(await page.run(`document.activeElement.classList.contains('scrubber')`), 'up from the pill is the bar');
    assert.equal(await page.run(`document.querySelector('.band')`), null, 'and the tab is closed');
    await page.close();
  });

  it('draws the chapter cards in view their first frame, keeps a bounded few and frees them on close', async () => {
    const page = await open('player&chapters');
    await page.until(`document.activeElement?.classList.contains('scrubber')`);
    const frames = `document.querySelectorAll('.chapter img').length`;
    assert.equal(await page.run(frames), 0, 'nothing is decoded before the list opens');
    await page.press('ArrowDown');
    await page.press('ArrowRight');
    await page.until(`[0, 1, 2, 3].every((i) => document.querySelector('[data-chapter="' + i + '"] img')?.complete)`);
    const colors = await page.run<number[][]>(`(() => {
      const c = document.createElement('canvas').getContext('2d');
      return [0, 1, 2, 3].map((i) => {
        const img = document.querySelector('[data-chapter="' + i + '"] img');
        c.drawImage(img, 0, 0, 1, 1, 0, 0, 1, 1);
        return [...c.getImageData(0, 0, 1, 1).data.slice(0, 3)].map((v) => Math.round(v / 255));
      });
    })()`);
    assert.deepEqual(colors, [[1, 0, 0], [0, 1, 0], [0, 0, 1], [1, 1, 1]], 'each card shows its own start');
    assert.equal(await page.run(`document.querySelector('[data-chapter="40"] img')`), null, 'a card out of view is not decoded');
    await page.press('ArrowDown');
    // each card waits for its frame on the way, so far more than the kept few are decoded
    for (let i = 0; i < 60; i++) {
      await page.press('ArrowRight');
      await page.until(`!!document.activeElement.querySelector('img')`);
    }
    assert.ok(await page.run(`!!document.querySelector('[data-chapter="59"] img')`), 'the last card gets its frame');
    const kept = await page.run<number>(frames);
    assert.ok(kept > 4 && kept <= 24, `frames out of view are dropped past a few (${kept})`);
    const freed = await page.run<string>(`document.querySelector('[data-chapter="59"] img').src`);
    await page.press('ArrowUp');
    await page.press('ArrowUp');
    await page.until(`!document.querySelector('.chapters')`);
    assert.equal(await page.run(`fetch('${freed}').then(() => 'kept', () => 'freed')`), 'freed', 'closing the list frees the frames');
    await page.close();
  });

  it('shows the settings pane under the focus and closes a depth on back', async () => {
    const page = await open('settings');
    await page.until(`!!document.querySelector('.source')`);
    await page.run(`document.querySelector('.cat').focus()`);
    await page.press('ArrowDown');
    assert.equal(await page.run(`document.querySelector('.pane-title').textContent`), 'Video & Audio');
    await page.press('ArrowUp');
    await page.run(`document.querySelector('.source').click()`);
    assert.equal(await page.run(`document.querySelector('.pane-title').textContent`), 'Films');
    await page.press('Escape');
    assert.equal(await page.run(`document.querySelector('.pane-title').textContent`), 'Sources');
    assert.equal(await page.run(`window.backs`), 0, 'back closed the source, not the screen');
    await page.close();
  });

  it('keeps a focused source row on its panel glass with a white ring, as tvOS does', async () => {
    const page = await open('settings');
    await page.until(`!!document.querySelector('.source')`);
    await page.run(`document.querySelector('.source').focus()`);
    await sleep(200);
    const got = await page.run(`(() => {
      const s = getComputedStyle(document.querySelector('.source'));
      const t = getComputedStyle(document.body);
      const flat = (v) => v.replace(/ /g, '');
      return [flat(s.backgroundColor) === flat(t.getPropertyValue('--glass-panel').trim()), s.borderTopColor, s.boxShadow, s.transform];
    })()`);
    assert.deepEqual(got, [true, 'rgb(244, 241, 250)', 'rgb(244, 241, 250) 0px 0px 0px 2px inset', 'matrix(1.04, 0, 0, 1.04, 0, 0)']);
    await page.close();
  });

  it('keeps a failed source red under the remote, as under the pointer', async () => {
    sources.sources = [{ ...shownSources[0], last_error: 'the folder is gone' }];
    const page = await open('settings');
    await page.until(`!!document.querySelector('.source.failed')`);
    const colors = `(() => { const s = document.querySelector('.source'); return [s.querySelector('.state'), s.querySelector('.source-name'), s.querySelector('.muted')].map((e) => e && getComputedStyle(e).color); })()`;
    const rest = await page.run<string[]>(colors);
    await page.run(`document.querySelector('.source').focus()`);
    await sleep(200);
    sources.sources = shownSources;
    assert.deepEqual(await page.run<string[]>(colors), rest);
    assert.equal(rest[0], await page.run(`getComputedStyle(document.querySelector('.source .well')).color`), 'the state says it in the error red');
    await page.close();
  });

  it('shows in Video & Audio only what the player honors: the sound the output takes', async () => {
    const page = await open('settings&system');
    await page.until(`!!document.querySelector('.cat')`);
    const cats = await page.run<string[][]>(`[...document.querySelectorAll('.sidebar > .cat')].map((c) => [c.querySelector('.cat-label').textContent, c.querySelector('.cat-sub').textContent])`);
    assert.deepEqual(cats.slice(0, 3).map(([label]) => label), ['Sources', 'Video & Audio', 'Language']);
    assert.equal(cats[1][1], 'Converted', 'a page decodes every track');
    await page.run(`document.querySelectorAll('.sidebar > .cat')[1].focus()`);
    await page.until(`document.querySelector('.pane-title')?.textContent === 'Video & Audio'`);
    assert.equal(await page.run(`document.querySelectorAll('.pane-content .setting').length`), 0, 'no switch the player cannot honor');
    await page.until(`/channel/.test(document.querySelector('.pane-content .setting-card')?.innerText ?? '')`);
    assert.match(await page.run(`document.querySelector('.pane-content .setting-card').innerText`), /^Sound\n+The sound does not leave through HDMI: Lexis decodes every track, lossless ones included, for up to \d+ channels?\.$/);
    await page.close();
  });

  it('asks the audio output for its channels once, however often Settings opens', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.bar .tab')`);
    await page.run(`(() => { window.made = 0; const A = AudioContext; window.AudioContext = class extends A { constructor(...a) { super(...a); window.made++; } }; })()`);
    const tab = (name: string) => `[...document.querySelectorAll('.bar .tab')].find((t) => t.getAttribute('aria-label') === '${name}' || t.textContent.includes('${name}')).click()`;
    for (let i = 0; i < 2; i++) {
      await page.run(tab('Settings'));
      await page.until(`document.querySelectorAll('.sidebar > .cat').length > 1`);
      await page.run(`document.querySelectorAll('.sidebar > .cat')[1].focus()`);
      await page.until(`/channel/.test(document.querySelector('.pane-content .setting-card')?.innerText ?? '')`);
      await page.run(tab('Home'));
      await page.until(`!document.querySelector('.sidebar')`);
    }
    assert.equal(await page.run(`window.made`), 1);
    await page.close();
  });

  it('offers to follow the system language, first, and shows it chosen', async () => {
    const page = await open('settings&system');
    await page.until(`!!document.querySelector('.cat')`);
    const cat = `[...document.querySelectorAll('.cat')].find((c) => c.textContent.includes('Language'))`;
    assert.ok(await page.run(`${cat}.textContent.includes('System')`), 'the category says the system is followed');
    await page.run(`${cat}.focus()`);
    await page.until(`document.querySelector('.pane-title')?.textContent === 'Language'`);
    const chips = `[...document.querySelectorAll('.segmented .chip')]`;
    assert.deepEqual(await page.run(`${chips}.map((c) => c.textContent.trim())`), ['System', 'Français', 'English']);
    assert.equal(await page.run(`document.querySelector('.segmented [aria-current]').textContent.trim()`), 'System');
    await page.run(`${chips}[1].click()`);
    assert.deepEqual(await page.run(`window.picked`), ['fr']);
    await page.close();
  });

  it('types from the inline keyboard and groups the hits by why they are hits', async () => {
    const page = await open('search');
    await page.until(`!!document.querySelector('.key')`);
    await page.run(`document.querySelector('.tab[aria-current]').focus()`);
    await page.press('ArrowDown');
    assert.ok(await page.run(`document.activeElement.classList.contains('key')`), 'down from the bar lands on the key under it');
    const key = (k: string) => `[...document.querySelectorAll('.key')].find((e) => e.textContent.trim() === '${k}')`;
    await page.run(`${key('f')}.click(); ${key('i')}.click()`);
    assert.equal(await page.run(`document.querySelector('.query').value`), 'fi');
    await page.until(`document.querySelectorAll('.group-head').length === 2`);
    assert.deepEqual(await page.run(`[...document.querySelectorAll('.group-head')].map((h) => h.textContent)`), ['Titles', 'With Ann Example']);
    const cut = `[...document.querySelectorAll('.found .title')].filter((t) => t.scrollWidth > t.clientWidth).map((t) => t.textContent)`;
    assert.deepEqual(await page.run(cut), [], 'a name steps down to fit its line rather than lose its end');
    await page.run(`${key('a')}.focus()`);
    await page.press('Backspace');
    await page.press('m');
    assert.equal(await page.run(`document.querySelector('.query').value`), 'fm', 'a key typed on a focused key edits the query');
    assert.equal(await page.run(`window.backs`), 0, 'backspace on the keyboard deletes, it does not leave');
    await page.close();
  });

  it('draws the trailer, the tone and the saga a title has', async () => {
    const page = await open('detail');
    await page.until(`document.querySelectorAll('.tabs .tab').length === 3`);
    const tabs = `[...document.querySelectorAll('.tabs .tab')]`;
    assert.deepEqual(await page.run(`${tabs}.map((t) => t.textContent.trim())`), ['In the Same Collection', 'Related', 'Details']);
    const names = `[...document.querySelectorAll('.section .card .title')].map((c) => c.textContent)`;
    assert.deepEqual(await page.run(names), ['Film 002', 'Film 003']);
    await page.run(`${tabs}[1].click()`);
    assert.deepEqual(await page.run(names), ['Film 005', 'Film 004'], 'related leaves out the saga, each title once');
    await page.run(`${tabs}[2].click()`);
    const tone = `[...document.querySelectorAll('.facts div')].find((f) => f.querySelector('dt').textContent === 'Tone')?.querySelector('dd').textContent`;
    assert.equal(await page.run(tone), 'Gripping, Mind-bending');
    assert.ok(await page.run(`!!document.querySelector('.actions [aria-label="Trailer"]')`), 'a trailer the core found has its button');
    // a tab has no glass under it: its focus fill is white at 82 %, the page showing through
    await page.press('ArrowUp'); // the remote's modality, so a script focus is :focus-visible
    await page.run(`document.querySelector('.tabs .tab').focus()`);
    await page.until(`getComputedStyle(document.activeElement).backgroundColor === 'rgba(244, 241, 250, 0.82)'`);
    assert.equal(await page.run(`getComputedStyle(document.activeElement).backgroundColor`), 'rgba(244, 241, 250, 0.82)');
    await page.close();
  });

  it('waits for a trailer being fetched instead of reading the title again on a timer', async () => {
    const page = await open('detail&title=2');
    await page.until(`!!document.querySelector('.actions [aria-label="Trailer"]')`);
    await sleep(2500);
    assert.deepEqual(reads, { detail: 1, changes: 1 }, 'one read of the title and one held wait, nothing at idle after');
    assert.ok(await page.run(`!!document.querySelector('.actions [aria-label="Trailer"]')`), 'the trailer that landed has its button');
    await page.close();
  });

  it('reloads an empty Home if indexing finished before the first wait', async () => {
    const opens = served['/api/home/open'] ?? 0;
    scanning = 'home';
    const page = await open('app');
    await page.until(`!!document.querySelector('.empty-state button.btn:not(.btn-primary)')`);
    const empty = served['/api/home'];
    scanning = false;
    indexed.resolve();
    await page.until(`!!document.querySelector('main button.card')`);
    const requests = served['/api/home/open'] - opens;
    await page.close();
    assert.equal(served['/api/home'], empty + 1);
    assert.equal(requests, 1, 'a scan refresh is not another Home visit');
  });

  it('fills Series after a scan without opening the tab again or reading at idle', async () => {
    scanning = 'series';
    const before = reads.changes;
    const page = await open('app');
    await page.run(`document.querySelector('nav button:nth-child(4)').click()`);
    await page.until(`!!document.querySelector('.library-screen .empty-box')`);
    const empty = asks.length;
    scanning = 'indexed';
    indexed.resolve();
    await page.until(`!!document.querySelector('.library-grid button.card')`);
    await sleep(350);
    assert.equal(asks.length, empty + 1);
    assert.equal(reads.changes, before + 1);
    await page.close();
  });

  it('drops the scan wakeup after a change of filter', async () => {
    scanning = 'series';
    const page = await open('library');
    await page.until(`!!document.querySelector('.library-screen .empty-box')`);
    await page.run(`document.querySelectorAll('.pills .pill')[3].click()`);
    await page.run(`[...document.querySelectorAll('dialog[open] .option')].find((o) => o.textContent.includes('Drama')).click()`);
    await page.until(`document.querySelectorAll('.library-grid [data-focus-key]').length === 3`);
    const count = asks.length;
    scanning = false;
    indexed.resolve();
    await sleep(400);
    assert.equal(asks.length, count);
    assert.deepEqual(await page.run(cards), ['library:movie-1000', 'library:movie-1001', 'library:movie-1002']);
    await page.close();
  });

  it('focuses Proposals without opening it, and backs out of a pane to its category', async () => {
    const page = await open('settings');
    await page.until(`!!document.querySelector('.source')`);
    await page.run(`document.querySelector('.proposals .cat').focus()`);
    assert.equal(await page.run(`window.stats`), 0, 'focus alone opens nothing');
    await page.run(`document.querySelector('.proposals .cat').click()`);
    assert.equal(await page.run(`window.stats`), 1);
    await page.run(`document.querySelector('.cat').focus()`);
    await page.press('ArrowDown');
    await page.press('ArrowDown');
    await page.press('ArrowRight');
    assert.ok(await page.run(`!!document.activeElement.closest('.pane-content')`), 'in the Language pane');
    await page.press('Backspace');
    assert.equal(await page.run(`document.activeElement.querySelector('.cat-label')?.textContent`), 'Language');
    assert.equal(await page.run(`window.backs`), 0, 'back left the pane, not the screen');
    await page.close();
  });

  it('enters Diagnostics beside its category, backs out of the key field to it, and shows two cards', async () => {
    const page = await open('settings');
    await page.until(`!!document.querySelector('.source')`);
    const label = `document.activeElement.querySelector('.cat-label')?.textContent ?? document.activeElement.textContent.trim()`;
    await page.run(`[...document.querySelectorAll('.cat')].find((c) => c.textContent.includes('Diagnostics')).focus()`);
    await page.press('ArrowRight');
    assert.equal(await page.run(label), 'Save Key', 'the button level with the category, as tvOS lands it');
    await page.run(`document.querySelector('.pane-content input').focus()`);
    await page.press('Escape');
    assert.equal(await page.run(label), 'Diagnostics', 'back from the field lands its category');
    assert.equal(await page.run(`window.backs`), 0);
    assert.equal(await page.run(`document.querySelectorAll('.pane-content .setting-card').length`), 2);
    await page.close();
  });

  it('goes back from an empty search field', async () => {
    const page = await open('search');
    await page.until(`!!document.querySelector('.key')`);
    await page.run(`document.querySelector('.key').focus()`);
    await page.press('Backspace');
    assert.equal(await page.run(`window.backs`), 1);
    await page.close();
  });

  const shown = `[...document.querySelectorAll('main > div:not([hidden])')].length`;
  const focusKey = `document.activeElement?.dataset.focusKey`;

  it('comes back to the card it left, where it left it, without reading again', async () => {
    asks.length = 0;
    const page = await open('app');
    await page.until(`!!document.querySelector('.bar .tab')`);
    await page.run(`[...document.querySelectorAll('.bar .tab')].find((t) => t.textContent.includes('Movies')).click()`);
    await page.until(`!!document.querySelector('[data-focus-key="library:movie-0"]')`);
    await page.run(`window.scrollTo(0, 3000)`);
    await page.until(`!!document.querySelector('[data-focus-key="library:movie-100"]')`);
    await page.run(`document.querySelector('[data-focus-key="library:movie-100"]').focus()`);
    const y = await page.run<number>(`window.scrollY`);
    await page.run(`document.activeElement.click()`);
    await page.until(`!!document.querySelector('main > div:not([hidden]) .detail-screen .actions button')`);
    await page.press('Escape');
    // the bar and the tab level are what is left shown
    await page.until(`${shown} === 2 && !!document.activeElement?.dataset.focusKey`);
    assert.equal(await page.run(focusKey), 'library:movie-100');
    assert.equal(await page.run(`window.scrollY`), y);
    assert.equal(new Set(asks.map((a) => a.offset)).size, asks.length, 'the grid was kept, no page read again');
    // on the tab's own screen, back goes up to the bar on the same tab
    await page.press('Escape');
    assert.equal(await page.run(`document.activeElement.getAttribute('aria-current')`), 'page');
    assert.ok(await page.run(`document.activeElement.textContent.includes('Movies')`));
    await page.close();
  });

  it('opens a title over another, and comes back to the tab and card left', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.row-band .card')`);
    await page.run(`document.querySelector('.row-band .card').click()`);
    const visible = `document.querySelector('main > div:not([hidden]) .detail-screen')`;
    await page.until(`document.querySelectorAll('main > div:not([hidden]) .tabs .tab').length === 3`);
    await page.run(`${visible}.querySelectorAll('.tabs .tab')[1].click()`);
    await page.run(`[...${visible}.querySelectorAll('.section .card')].find((c) => c.textContent.includes('Film 005')).focus()`);
    await page.run(`document.activeElement.click()`);
    await page.until(`!!document.querySelector('main > div:not([hidden]) .detail-screen .actions button')`);
    assert.ok(await page.run(`${visible}.textContent.includes('Film 005')`), 'the title opened, not the one under it');
    await page.press('Escape');
    await page.until(`document.activeElement?.textContent.includes('Film 005')`);
    assert.equal(await page.run(`${visible}.querySelector('.tab[aria-selected="true"]').textContent.trim()`), 'Related');
    await page.close();
  });

  it('lands the remote on a title read while another stood over it, once it shows', async () => {
    const page = await open('app');
    await page.until(`document.querySelectorAll('.row-band .card').length > 1`);
    detailMs = 300;
    await page.run(`const c = document.querySelectorAll('.row-band .card'); c[0].click(); c[1].click()`);
    await page.until(`!!document.querySelector('main > div:not([hidden]) .detail-screen .actions button')`);
    await sleep(100);
    await page.press('Escape');
    await page.until(`!!document.activeElement?.closest('main > div:not([hidden]) .detail-screen')`);
    await page.close();
  });

  it('starts one film for two quick presses, and reads the page again once it is left', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.row-band .card')`);
    await page.run(`document.querySelector('.row-band .card').click()`);
    await page.until(`!!document.querySelector('main > div:not([hidden]) .detail-screen .actions button')`);
    const reads = () => ({ detail: served['/api/detail/10'], home: served['/api/home'], play: served['/api/play'] ?? 0 });
    const before = reads();
    await page.run(`const b = document.querySelector('main > div:not([hidden]) .actions button'); b.focus(); b.click(); b.click()`);
    await page.until(`!!document.querySelector('.scrubber')`);
    await sleep(300);
    assert.equal(reads().play - before.play, 1, 'one film for two presses');
    await page.press('Escape');
    await page.until(`!document.querySelector('.scrubber')`);
    // the stop's ticket comes back on the long poll, then both read again
    for (let i = 0; i < 20 && reads().home === before.home; i++) await sleep(50);
    await sleep(100);
    assert.deepEqual(reads(), { detail: before.detail + 1, home: before.home + 1, play: before.play + 1 }, 'the title and the home read again');
    assert.ok(await page.run(`document.activeElement.closest('.actions') !== null`), 'back on the button the film started from');
    await page.close();
  });

  it('leads the home with the film just left, as a poster, with the remote kept on its card', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.row-band .card')`);
    await page.run(`document.querySelector('.row-band .card').focus(); document.activeElement.click()`);
    const play = `document.querySelector('main > div:not([hidden]) .detail-screen .actions button')`;
    await page.until(`!!${play}`);
    queued = true;
    const media = Promise.withResolvers<void>();
    chunks['/tests/browser/chapters.webm'] = media.promise;
    const y = await page.run<number>(`${play}.focus(); window.scrollTo(0, 120); window.scrollY`);
    assert.ok(y > 0);
    await page.press('Enter');
    await page.until(`document.activeElement?.classList.contains('scrubber')`);
    assert.ok(await page.run(`(() => {
      const player = document.querySelector('.player-root');
      const r = player.getBoundingClientRect();
      return r.left === 0 && r.top === 0 && r.right === innerWidth && r.bottom === innerHeight &&
        getComputedStyle(player).backgroundColor === 'rgb(0, 0, 0)';
    })()`), 'the player covers the viewport');
    assert.equal(await page.run(`document.querySelector('main').getClientRects().length`), 0, 'no layout under the film');
    await page.press('Escape');
    await page.until(`!!document.querySelector('.hud.hidden')`);
    media.resolve();
    await page.until(`document.querySelector('video')?.currentTime > 0`);
    assert.ok(await page.run(`!!document.querySelector('.hud.hidden .scrubber')`), 'playback starting keeps the controls hidden');
    await page.press('Escape');
    await page.until(`!document.querySelector('.scrubber') && document.activeElement === ${play}`);
    assert.equal(await page.run(`window.scrollY`), y, 'back at the same position');
    await page.press('Escape');
    await page.until(`document.querySelector('main > div:not([hidden]) .t-row-title')?.textContent === 'Up Next'`);
    await sleep(100);
    const lane = `document.querySelector('main > div:not([hidden]) [data-lane="0"]')`;
    assert.equal(await page.run(`${lane}.querySelector('.t-row-title').textContent`), 'Up Next');
    assert.ok(await page.run(`${lane}.contains(document.activeElement) && document.activeElement.textContent.includes('Film 010')`), 'on the card it left, now in the first lane');
    assert.equal(await page.run(`${lane}.querySelectorAll('.landscape').length`), 0, 'a poster, not a landscape card');
    assert.match(await page.run<string>(`${lane}.querySelector('.left')?.textContent ?? ''`), /left$/);
    assert.ok(await page.run(`!!${lane}.querySelector('.see-all')`), 'with its See All tile');
    await page.close();
  });

  it('lands a sweep once, and opens the hero over the reason under the remote', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.row-band .card')`);
    await page.run(`document.querySelector('.row-band .card').focus()`);
    await sleep(400);
    const before = Object.entries(served).filter(([k]) => k.startsWith('/api/detail/')).reduce((n, [, v]) => n + v, 0);
    for (let i = 0; i < 5; i++) await page.press('ArrowRight');
    await sleep(500);
    const after = Object.entries(served).filter(([k]) => k.startsWith('/api/detail/')).reduce((n, [, v]) => n + v, 0);
    assert.equal(after - before, 2, 'a sweep of five reads its first step and the card it ends on');
    assert.equal(await page.run(`document.querySelector('.hero-title').textContent`), 'Film 015');
    assert.equal(await page.run(`document.querySelector('.hero-meta').textContent`), 'Drama  ·  Gripping, mind-bending  ·  2000', 'the tones are said in the line');
    await page.press('ArrowDown');
    await sleep(100);
    const lane = await page.run<{ hero: number; heroBottom: number; row: number }>(
      `(() => { const h = document.querySelector('.hero').getBoundingClientRect(); const r = document.activeElement.closest('[data-lane]').getBoundingClientRect(); return { hero: h.top, heroBottom: h.bottom, row: r.top }; })()`,
    );
    assert.ok(Math.abs(lane.hero - 24) < 2, `the room opens at the top of the screen (${lane.hero})`);
    assert.ok(lane.heroBottom <= lane.row, 'above the reason under the remote');
    await page.close();
  });

  it('lands the first press with nothing focused on the open tab', async () => {
    const page = await open('bar');
    await page.until(`!!document.querySelector('.tab')`);
    await page.press('ArrowRight');
    assert.equal(await page.run(`document.activeElement.getAttribute('aria-current')`), 'page');
    await page.close();
  });

  it('enters a row of pills across its whole width, from any tab above it', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.bar .tab')`);
    await page.run(`[...document.querySelectorAll('.bar .tab')].find((t) => t.textContent.includes('Series')).click()`);
    await page.until(`!!document.querySelector('[data-focus-key="library:show-0"], [data-focus-key="library:movie-0"]')`);
    await page.run(`[...document.querySelectorAll('.bar .tab')].find((t) => t.textContent.includes('Series')).focus()`);
    await page.press('ArrowDown');
    assert.ok(await page.run(`document.activeElement.closest('.pills') !== null`), 'down from the tab lands in the pills');
    await page.close();
  });

  it('keeps the remote on the tab it selects', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.bar .tab')`);
    await page.run(`[...document.querySelectorAll('.bar .tab')].find((t) => t.textContent.includes('Series')).focus()`);
    await page.run(`document.activeElement.click()`);
    await page.until(`!!document.querySelector('[data-focus-key="library:show-0"], [data-focus-key="library:movie-0"]')`);
    assert.equal(await page.run(`document.activeElement.closest('.bar') && document.activeElement.textContent.trim()`), 'Series');
    await page.close();
  });

  it('scrolls a card that leaves the overscan inset to the middle of the screen, and no other', async () => {
    const page = await open('library');
    await page.until(`document.querySelectorAll('.library-grid [data-focus-key]').length === 64`);
    await page.run(`document.querySelector('[data-focus-key="library:movie-0"]').focus()`);
    const at = `(() => { const r = document.activeElement.getBoundingClientRect(); return { top: r.top, bottom: r.bottom, y: scrollY }; })()`;
    for (let i = 0; i < 4; i++) {
      const before = await page.run<{ y: number }>(`scrollY`);
      await page.press('ArrowDown');
      await sleep(50);
      const card = await page.run<{ top: number; bottom: number; y: number }>(at);
      assert.ok(card.top >= 60 && card.bottom <= 1020, `down ${i + 1}: clear of the overscan inset (${card.top}-${card.bottom})`);
      if (card.y !== before) assert.ok(Math.abs((card.top + card.bottom) / 2 - 540) <= 1, `down ${i + 1}: a scroll centres the card (${card.top}-${card.bottom})`);
    }
    const y = await page.run<number>(`scrollY`);
    await page.press('ArrowUp');
    await sleep(50);
    assert.equal(await page.run(`scrollY`), y, 'a card already clear of the inset does not scroll');
    await page.close();
  });

  it('never scrolls the page on an arrow that has nowhere to go', async () => {
    const page = await open('bar');
    await page.until(`!!document.querySelector('.tab')`);
    await page.run(`document.body.style.minHeight = '5000px'; window.scrollTo(0, 400); document.querySelector('.tab').focus({ preventScroll: true })`);
    await page.press('ArrowUp');
    await sleep(100);
    assert.equal(await page.run(`window.scrollY`), 400);
    await page.close();
  });

  it('opens Settings with the remote on the category shown', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.bar .tab')`);
    await page.run(`document.querySelector('.bar [aria-label="Settings"]').focus(); document.activeElement.click()`);
    await page.until(`!!document.querySelector('.cat')`);
    assert.equal(await page.run(`document.activeElement.querySelector('.cat-label')?.textContent`), 'Sources');
    await page.close();
  });

  it('starts the first lane at its head from the bar, the bar scrolled off, and keeps the column between lanes', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('[data-lane="1"] [data-focus-key]')`);
    await page.run(`document.querySelector('.bar [aria-current="page"]').focus()`);
    await page.press('ArrowDown');
    await sleep(100);
    const column = (n: number) => `[...document.querySelectorAll('[data-lane="${n}"] [data-focus-key]')].indexOf(document.activeElement)`;
    assert.equal(await page.run(column(0)), 0, 'on the head of the first lane');
    assert.ok(await page.run(`document.querySelector('.bar').getBoundingClientRect().bottom <= 0`), 'the bar scrolled off');
    assert.ok(Math.abs((await page.run<number>(`document.querySelector('.hero').getBoundingClientRect().top`)) - 24) < 2, 'the room 24 under the top');
    for (let i = 0; i < 3; i++) await page.press('ArrowRight');
    await page.press('ArrowDown');
    assert.equal(await page.run(column(1)), 3, 'down keeps the column');
    await page.press('ArrowUp');
    assert.equal(await page.run(column(0)), 3, 'and so does up, the first lane entered from below');
    await page.close();
  });

  it('enters the pills on All whichever pill was left', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.bar .tab')`);
    await page.run(`[...document.querySelectorAll('.bar .tab')].find((t) => t.textContent.includes('Movies')).click()`);
    await page.until(`!!document.querySelector('.pills .pill')`);
    await page.run(`document.querySelectorAll('.pills .pill')[1].focus()`);
    await page.press('ArrowUp');
    await page.press('ArrowDown');
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'All');
    await page.close();
  });

  it('samples playback only for visible stats and stops polling on pause', async () => {
    const page = await open('player&chapters');
    await page.until(`document.querySelector('video')?.readyState >= 2`);
    await page.run(`import('/src/lib/api.ts').then(({ api }) => {
      const v = document.querySelector('video');
      v.pause();
      v.play = async () => {};
      window.quality = window.reads = 0;
      v.getVideoPlaybackQuality = () => ({totalVideoFrames: ++quality, droppedVideoFrames: 0});
      api.playStats = async () => ({bytes_read: ++reads});
      v.dispatchEvent(new Event('loadedmetadata'));
      window.hiddenReads = quality;
      const timers = new Map();
      let id = 0;
      window.setInterval = fn => { timers.set(++id, fn); return id; };
      window.clearInterval = key => timers.delete(key);
      window.tickStats = () => [...timers.values()].forEach(fn => fn());
    })`);
    await page.press('i');
    await page.until(`!!document.querySelector('.stats') && reads > 0`);
    const before = await page.run<number>('reads');
    assert.deepEqual(await page.run(`tickStats(); [hiddenReads, reads - ${before}]`), [0, 0]);
    await page.run(`document.querySelector('video').dispatchEvent(new Event('play'))`);
    assert.equal(await page.run(`const n = reads; tickStats(); reads - n`), 1);
    await page.run(`document.querySelector('video').dispatchEvent(new Event('pause'))`);
    assert.equal(await page.run(`const m = reads; tickStats(); reads - m`), 0);
    await page.close();
  });

  it('marks a pause beside the time played', async () => {
    const page = await open('player&chapters');
    await page.until(`!!document.querySelector('video')`);
    await page.run(`document.querySelector('video').dispatchEvent(new Event('play'))`);
    assert.equal(await page.run(`!!document.querySelector('.time-now .mark')`), false, 'no mark while playing');
    await page.run(`document.querySelector('video').dispatchEvent(new Event('pause'))`);
    await page.until(`!!document.querySelector('.time-now .mark')`);
    assert.ok(await page.run(`!!document.querySelector('.time-now .mark')`));
    await page.close();
  });

  it('skips with the bar alone and a mark, scans on a hold, and lands each run as one seek', async () => {
    // a clip that loads, held paused: a film that fails to load would take the first back as its own
    const page = await open('player&chapters');
    await page.until(`document.activeElement?.classList.contains('scrubber')`);
    await page.run(`(() => { const v = document.querySelector('video'); v.pause(); Object.defineProperty(v, 'duration', { value: 120 });
      window.seeks = []; Object.defineProperty(v, 'currentTime', { get: () => 0, set: (t) => window.seeks.push(t) });
      v.dispatchEvent(new Event('play')); })()`);
    await page.press('Escape');
    const mark = `document.querySelector('.time-now .mark')?.dataset.mark ?? null`;
    const now = `[...document.querySelector('.time-now').childNodes].filter((c) => c.nodeType === 3).map((c) => c.textContent).join('').trim()`;
    await page.press('ArrowRight');
    await page.press('ArrowRight');
    assert.ok(await page.run(`!!document.querySelector('.hud.bar-only')`), 'a skip from a hidden overlay draws the bar alone');
    assert.equal(await page.run(mark), 'skip-forward');
    assert.equal(await page.run(now), '0:20');
    await page.until(`window.seeks.length > 0`);
    assert.deepEqual(await page.run(`window.seeks`), [20], 'two presses, one seek');
    await page.press('ArrowLeft');
    const order = `(() => { const n = [...document.querySelector('.time-now').childNodes];
      return n.findIndex((c) => c.nodeName === 'svg') < n.findIndex((c) => c.nodeType === 3 && c.textContent.includes(':')); })()`;
    assert.ok(await page.run(order), 'a mark back leads the time');
    await page.press('Escape');
    assert.equal(await page.run(mark), null, 'back drops a skip not yet landed');
    await page.run(`dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', repeat: true }))`);
    assert.equal(await page.run(mark), 'scan-back');
    assert.equal(await page.run(`document.querySelector('.time-now .speed').textContent`), '2×');
    await page.run(`dispatchEvent(new KeyboardEvent('keyup', { key: 'ArrowLeft' }))`);
    assert.equal(await page.run(mark), null, 'the release ends the scan');
    assert.equal(await page.run(`window.seeks.length`), 2, 'and lands it');
    await page.run(`dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', repeat: true }))`);
    await page.press('Escape');
    await sleep(300);
    await page.run(`dispatchEvent(new KeyboardEvent('keyup', { key: 'ArrowRight' }))`);
    await page.press('ArrowRight');
    await page.press('l');
    await sleep(350);
    assert.deepEqual(await page.run(`window.seeks.slice(2)`), [30], 'back cancels a held scan and a direct seek replaces a pending skip');
    await page.press('ArrowDown');
    assert.equal(await page.run(`!!document.querySelector('.hud.bar-only')`), false, 'any other press brings the whole overlay');
    await page.close();
  });

  it('lights the focused card from above with a rim, and only that card', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.bar .tab')`);
    await page.run(`[...document.querySelectorAll('.bar .tab')].find((t) => t.textContent.includes('Movies')).click()`);
    await page.until(`!!document.querySelector('[data-focus-key="library:movie-1"]')`);
    await page.run(`document.querySelector('[data-focus-key="library:movie-0"]').focus()`);
    await page.press('ArrowRight');
    const light = (key: string) =>
      `(() => { const s = getComputedStyle(document.querySelector('[data-focus-key="${key}"] .frame'), '::after');
        return s.content !== 'none' && s.boxShadow.includes('inset') && s.backgroundImage.includes('gradient'); })()`;
    assert.equal(await page.run(`document.activeElement.dataset.focusKey`), 'library:movie-1');
    assert.ok(await page.run(light('library:movie-1')), 'the focused card is lit');
    assert.equal(await page.run(light('library:movie-0')), false, 'the one left is not');
    await page.close();
  });

  it('asks at the end what the viewer made of the film, then proposes what to watch after it', async () => {
    const page = await open('player&chapters');
    await page.until(`document.activeElement?.classList.contains('scrubber')`);
    await page.run(`(() => { const v = document.querySelector('video'); v.pause(); v.dispatchEvent(new Event('ended')); })()`);
    await page.until(`!!document.querySelector('.ask button')`);
    const focused = `document.activeElement.getAttribute('aria-label') ?? document.activeElement.textContent.trim()`;
    assert.equal(await page.run(`document.querySelector('.ask span').textContent`), 'What did you think of');
    assert.equal(await page.run(`document.querySelector('.ask strong').textContent`), 'Film 001');
    assert.equal(await page.run(focused), 'Love', 'the heart takes the remote');
    await page.press('ArrowRight');
    assert.equal(await page.run(focused), 'Like');
    await page.press('Escape');
    assert.ok(await page.run(`!!document.querySelector('.hud.hidden') && !!document.querySelector('.ask')`), 'back hides the controls, the question stays');
    await sleep(600);
    const scrim = `(() => {
      const a = document.querySelector('.ask').getBoundingClientRect();
      return [...document.querySelectorAll('.player-root *')].some((e) => {
        let o = 1;
        for (let n = e; n; n = n.parentElement) o *= Number(getComputedStyle(n).opacity);
        const r = e.getBoundingClientRect();
        return getComputedStyle(e).backgroundImage.includes('gradient') && o > 0.9 && r.top <= a.top && r.bottom >= a.bottom;
      });
    })()`;
    assert.ok(await page.run(scrim), 'the foot stays darkened under the question, whatever the picture');
    await page.run(`document.activeElement.click()`);
    await page.until(`document.querySelector('.ask span')?.textContent === 'For tomorrow night'`);
    assert.deepEqual(posted.at(-1), { path: '/api/verdict', body: { title_id: 1, verdict: 'up' } });
    assert.equal(await page.run(`document.querySelector('.ask strong').textContent`), 'Film 007');
    assert.equal(await page.run(focused), 'Yes');
    await page.run(`document.activeElement.click()`);
    await page.until(`!document.querySelector('.ask')`);
    assert.deepEqual(posted.at(-1), { path: '/api/tonight/queue', body: { title_id: 7 } });
    assert.ok(await page.run(`document.activeElement.classList.contains('scrubber')`), 'the remote goes back to the bar');
    await page.close();
  });

  it('offers the moods under the head of the home, a tile each that opens its row', async () => {
    moody = true;
    const page = await open('app');
    await page.until(`!!document.querySelector('.mood')`);
    const heads = await page.run<string[]>(`[...document.querySelectorAll('.bands h2')].map((h) => h.textContent.trim())`);
    assert.deepEqual(heads.slice(0, 3), ['New Arrivals', 'Something Else in Mind?', 'New Arrivals']);
    const tiles = await page.run(`[...document.querySelectorAll('.mood')].map((t) => [t.innerText.replace(/\\s+/g, ' ').trim(), t.offsetWidth, t.offsetHeight, t.querySelectorAll('img').length])`);
    assert.deepEqual(tiles, [
      ['Light Laughs without the effort', 340, 290, 3],
      ['Chills Lights off', 340, 290, 1],
    ]);
    await page.run(`document.querySelector('.mood').click()`);
    await page.until(`!!document.querySelector('main > div:not([hidden]) .row-screen')`);
    assert.equal(await page.run(`document.querySelector('main > div:not([hidden]) .row-screen h1').textContent`), 'Light');
    await page.close();
  });

  it('lands the remote on a pushed screen once it is read, whatever it read', async () => {
    chunks['/api/detail/9'] = true;
    const failed = await open('detail&title=9');
    await failed.until(`!!document.querySelector('.detail-screen .error')`);
    await failed.until(`document.activeElement?.textContent.trim() === 'Try Again'`);
    await failed.close();
    delete chunks['/api/detail/9'];
    const empty = await open('row');
    await empty.until(`!!document.querySelector('.row-screen .empty')`);
    await empty.until(`document.activeElement?.classList.contains('level-back')`);
    await empty.close();
  });

  it('lands a title on Play, its default focus, over the summary above it', async () => {
    const page = await open('detail&title=4');
    await page.until(`!!document.querySelector('.overview')`);
    await page.until(`document.activeElement !== document.body`);
    assert.equal(await page.run(`document.activeElement.dataset.focusKey`), 'detail:play');
    await page.close();
  });

  it('keeps the remote on the bar when a tab screen reads nothing, with no Back', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.bar .tab')`);
    const tab = `[...document.querySelectorAll('.bar .tab')].find((t) => t.getAttribute('aria-label') === 'Search' || t.textContent.includes('Search'))`;
    await page.run(`${tab}.focus(); ${tab}.click()`);
    await page.until(`!!document.querySelector('.key')`);
    await sleep(300);
    assert.equal(await page.run(`document.activeElement === ${tab}`), true);
    assert.equal(await page.run(`!!document.querySelector('.level-back')`), false);
    await page.close();
  });

  it('offers Back on a person with nothing in the library, the remote on it', async () => {
    const page = await open('person&person=6');
    await page.until(`document.activeElement?.classList.contains('level-back')`);
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'Back');
    await page.run(`document.activeElement.click()`);
    assert.equal(await page.run(`window.backs`), 1);
    await page.close();
  });

  it('offers Back on a screen left with nothing to focus once read, and only then', async () => {
    const empty = Promise.withResolvers<void>();
    tasteCase = empty.promise;
    const page = await open('taste');
    await page.until(`!!document.querySelector('.taste-screen')`);
    assert.equal(await page.run(`!!document.querySelector('.level-back')`), false, 'nothing while it is read');
    empty.resolve();
    await page.until(`document.activeElement?.classList.contains('level-back')`);
    const box = await page.run<[number, string]>(`[document.activeElement.getBoundingClientRect().top, getComputedStyle(document.activeElement).bottom]`);
    assert.ok(box[0] >= 60 && box[1] === '60px', `on the screen, clear of the overscan inset (${box})`);
    await page.close();
    tasteCase = null;
    const full = await open('taste');
    await full.until(`document.querySelectorAll('.facet').length === 2 && document.activeElement.tagName === 'BUTTON'`);
    assert.equal(await full.run(`!!document.querySelector('.level-back')`), false, 'a screen with somewhere to land has no Back');
    await full.close();
  });

  it('keeps under the last grid row the band its cards own and the grid run-out', async () => {
    const under = (screen: string) =>
      `(() => { const f = [...document.querySelectorAll('${screen} .frame')].at(-1); return Math.round(document.querySelector('${screen}').getBoundingClientRect().bottom - f.getBoundingClientRect().bottom); })()`;
    const library = await open('library');
    await library.until(`document.querySelectorAll('.library-grid [data-focus-key]').length === 64`);
    await library.run(`document.querySelectorAll('.pills .pill')[3].click()`);
    await library.run(`[...document.querySelectorAll('dialog[open] .option')].find((o) => o.textContent.includes('Drama')).click()`);
    await library.until(`document.querySelectorAll('.library-grid [data-focus-key]').length === 3`);
    assert.equal(await library.run(under('.library-screen')), 40 + 82, 'a library row and its 40, then the run-out');
    await library.close();
    rowFilms = films.slice(0, 10);
    const row = await open('row');
    await row.until(`document.querySelectorAll('.row-screen .frame').length === 10`);
    assert.equal(await row.run(under('.row-screen')), 108 + 82, 'a reason card and its caption band, then the run-out');
    // the second column: the remote lands on the first card, which lifts
    const pitch = `(() => { const f = document.querySelectorAll('.row-screen .frame'); return Math.round(f[9].getBoundingClientRect().top - f[1].getBoundingClientRect().top); })()`;
    assert.equal(await row.run(pitch), 294 + 108 + 15 + 16, 'rows a band, the lift inset and s16 apart');
    await row.close();
  });

  it('keeps the note and the run-out under a log longer than the screen', async () => {
    tasteCase = 'long';
    const page = await open('taste');
    await page.until(`document.querySelectorAll('.entry').length === 40`);
    const [ledger, note, screen] = await page.run<number[]>(`['.ledger', '.note', '.taste-screen'].map((s, i) => { const r = document.querySelector(s).getBoundingClientRect(); return i === 1 ? r.top : r.bottom; })`);
    assert.ok(note >= ledger, `note ${note} under the log ${ledger}`);
    assert.ok(screen >= ledger + 40, `the screen holds the log and its run-out (${screen}, log ${ledger})`);
    await page.close();
  });

  it('reads the proposals as one table of the three windows, the remote down its lines, the encoder switched under it', async () => {
    const page = await open('stats');
    await page.until(`document.querySelectorAll('.stats-screen .line').length === 8`);
    const text = await page.run<string[][]>(`[...document.querySelectorAll('.stats-screen .line')].map((l) => [...l.children].map((c) => c.textContent.trim()))`);
    assert.deepEqual(text, [
      ['', '7 days', '30 days', '90 days'],
      ['Launches', '7', '30', '90'],
      ['Finished within three days', '6 / 7', '29 / 30', '89 / 90'],
      ['Evenings the trio was taken up', '1 / 2', '1 / 2', '1 / 2'],
      ['Median time to choose', '-', '1:15', '1:15'],
      ['Passes per evening', '0.5', '0.5', '0.5'],
      ['BY SURFACE, FINISHED / LAUNCHED', '', '', ''],
      ['Home row, saga', '0 / 0', '0 / 0', '2 / 3'],
    ]);
    // tvOS's table: under the head's rule, a 56 point head line then 67 point lines, 260 point cells to the gutter
    const box = await page.run<number[]>(`(() => { const l = document.querySelectorAll('.stats-screen .line'); const c = l[1].lastElementChild.getBoundingClientRect(); return [l[0].getBoundingClientRect().top, l[1].getBoundingClientRect().top, l[1].getBoundingClientRect().height, c.right, c.width].map(Math.round); })()`);
    assert.deepEqual(box, [250, 306, 67, 1824, 260]);
    assert.equal(await page.run(`document.activeElement.firstElementChild?.textContent`), 'Launches', 'the remote on the first line');
    await page.press('ArrowDown');
    assert.equal(await page.run(`document.activeElement.firstElementChild?.textContent`), 'Finished within three days');
    for (let i = 0; i < 6; i++) await page.press('ArrowDown');
    assert.equal(await page.run(`document.activeElement.textContent.replace(/\\s+/g, ' ').trim()`), 'Encoder Small (default)');
    await page.press('Enter');
    await page.until(`document.activeElement.textContent.includes('Base, 1.1 GB')`);
    assert.deepEqual(posted.filter((p) => p.path === '/api/embeddings/download').at(-1)?.body, { model: 'base' });
    await page.close();
  });

  it('draws the screens from the theme tokens, and cuts a long row title with an ellipsis', async () => {
    const page = await open('taste');
    await page.until(`document.querySelectorAll('.facet').length === 2`);
    const taste = await page.run<string[]>(`[getComputedStyle(document.querySelector('.facet .bar')).backgroundColor, getComputedStyle(document.body).getPropertyValue('--glass-control').trim()]`);
    assert.equal(taste[0].replace(/ /g, ''), taste[1].replace(/ /g, ''), 'the bar track is the control glass');
    await page.close();
    const player = await open('player');
    await player.until(`!!document.querySelector('.failure')`);
    const failure = await player.run(`(() => { const s = getComputedStyle(document.querySelector('.failure')); return s.borderRadius + ' ' + s.paddingTop; })()`);
    assert.equal(failure, '16px 40px', 'the panel radius and the rhythm');
    await player.close();
    const person = await open('person');
    await person.until(`!!document.querySelector('.row-band h2')`);
    const title = await person.run(`(() => { const s = getComputedStyle(document.querySelector('.row-band h2')); return s.overflow + ' ' + s.textOverflow; })()`);
    assert.equal(title, 'hidden ellipsis');
    await person.close();
  });

  it('says nothing of a Settings that failed after another tab was pressed', async () => {
    chunks['/src/screens/SettingsScreen.svelte'] = -400;
    const page = await open('app');
    await page.until(`!!document.querySelector('.bar .tab')`);
    await page.run(`document.querySelector('.bar [aria-label="Settings"]').click()`);
    await sleep(50);
    await page.run(`document.querySelector('.bar .tab:not([aria-label])').click()`);
    await sleep(700);
    assert.equal(await page.run(`!!document.querySelector('.toast')`), false);
    await page.close();
  });

  it('starts no film the player cannot show, says so in words, and plays on a retry', async () => {
    chunks['/src/screens/PlayerScreen.svelte'] = true;
    const page = await open('app');
    await page.until(`!!document.querySelector('.row-band .card')`);
    await page.run(`document.querySelector('.row-band .card').click()`);
    const play = `document.querySelector('main > div:not([hidden]) .detail-screen .actions button')`;
    await page.until(`!!${play}`);
    const plays = served['/api/play'] ?? 0;
    await page.run(`${play}.focus(); ${play}.click()`);
    await page.until(`!!document.querySelector('.toast')`);
    await sleep(300);
    assert.equal(served['/api/play'] ?? 0, plays, 'no session started');
    assert.equal(await page.run(`document.querySelector('.toast span').textContent`), 'This screen could not be loaded.');
    delete chunks['/src/screens/PlayerScreen.svelte'];
    await page.run(`${play}.click()`);
    await page.until(`!!document.querySelector('.scrubber')`);
    assert.equal(served['/api/play'], plays + 1);
    await page.close();
  });

  it('says when Settings cannot load and opens it on a retry', async () => {
    chunks['/src/screens/SettingsScreen.svelte'] = true;
    const page = await open('app');
    await page.until(`!!document.querySelector('.bar .tab')`);
    const settings = `document.querySelector('.bar [aria-label="Settings"]')`;
    await page.run(`${settings}.focus(); ${settings}.click()`);
    await page.until(`!!document.querySelector('.toast')`);
    assert.equal(await page.run(`document.querySelector('.toast span').textContent`), 'This screen could not be loaded.');
    delete chunks['/src/screens/SettingsScreen.svelte'];
    await page.run(`${settings}.click()`);
    await page.until(`!!document.querySelector('.cat')`);
    assert.equal(await page.run(`document.querySelector('.toast')`), null, 'the word goes once it loads');
    await page.close();
  });

  it('stays on the tab pressed last while Settings is still loading', async () => {
    chunks['/src/screens/SettingsScreen.svelte'] = 400;
    const page = await open('app');
    await page.until(`!!document.querySelector('.bar .tab')`);
    await page.run(`document.querySelector('.bar [aria-label="Settings"]').click(); document.querySelector('.bar .tab:not(.round)').click()`);
    await sleep(900);
    assert.equal(await page.run(`document.querySelector('.bar [aria-current="page"]').textContent.trim()`), 'Home');
    assert.equal(await page.run(`document.querySelector('.cat')`), null);
    await page.close();
  });

  it('keeps a long title smaller once its screen, read again under another, is shown', async () => {
    longName = true;
    const page = await open('app');
    await page.until(`!!document.querySelector('.row-band .card')`);
    await page.run(`document.querySelector('.row-band .card').click()`);
    const shown = `document.querySelector('main > div:not([hidden]) .detail-screen')`;
    const size = () => page.run<number>(`parseFloat(getComputedStyle(${shown}.querySelector('.title')).fontSize)`);
    await page.until(`${shown}?.querySelector('.title').textContent.includes('Winding') && ${shown}.querySelectorAll('.tabs .tab').length === 3`);
    assert.equal(await size(), 72);
    // another title over it, played and left: the first one is read again while hidden
    await page.run(`${shown}.querySelectorAll('.tabs .tab')[1].click()`);
    await page.run(`[...${shown}.querySelectorAll('.section .card')].find((c) => c.textContent.includes('Film 005')).click()`);
    const play = `${shown}.querySelector('.actions button')`;
    await page.until(`${shown}?.textContent.includes('Film 005') && !!${play}`);
    const reads = served['/api/detail/151'];
    await page.run(`${play}.focus(); ${play}.click()`);
    await page.until(`!!document.querySelector('.scrubber')`);
    // the first back hides the controls of a film still loading, and leaves one that failed
    for (let i = 0; i < 3 && (await page.run<boolean>(`!!document.querySelector('.scrubber')`)); i++) {
      await page.press('Escape');
      await sleep(300);
    }
    for (let i = 0; i < 60 && served['/api/detail/151'] === reads; i++) await sleep(50);
    assert.equal(served['/api/detail/151'], reads + 1, 'read again under the other');
    await page.press('Escape');
    await page.until(`${shown}?.querySelector('.title').textContent.includes('Winding')`);
    await sleep(100);
    assert.equal(await size(), 72, 'fitted again once shown');
    await page.close();
  });

  it('deals the shuffle from the evening films it can play, and plays one of them', async () => {
    moody = true;
    const card = (id: number, file: number | null) => ({
      item: { ...films[id], first_file_id: file }, role: 'safe_bet', seed: '', runtime_secs: 0, episode: false, closeness: 0,
      resume_file_id: null, resume_position_secs: 0, resume_season: null, resume_episode: null, plays: 0, last_watched_at: 0,
    });
    const evening = { more: [], bedtime_minutes: 0, passes_left: 0, gaps: [], afternoon: false };
    tonight = { ...evening, cards: [card(30, null), card(31, null)] };
    let page = await open('app');
    await page.until(`!!document.querySelector('.mood')`);
    assert.equal(await page.run(`document.querySelectorAll('.mood.shuffle').length`), 0, 'no tile that would play nothing');
    await page.close();
    tonight = { ...evening, cards: [card(30, null), card(31, 31)] };
    page = await open('app');
    await page.until(`!!document.querySelector('.mood.shuffle')`);
    assert.equal(await page.run(`document.querySelectorAll('.mood.shuffle img').length`), 1, 'its posters are the films it plays');
    await page.run(`document.querySelector('.mood.shuffle').click()`);
    await page.until(`!!document.querySelector('.scrubber')`);
    const sent = (path: string) => posted.filter((p) => p.path === path).at(-1)?.body;
    assert.deepEqual(sent('/api/stats/launch'), { title_id: 31, surface: { surface: 'surprise' } });
    assert.deepEqual(sent('/api/play'), { item_id: 31, file_id: 31 });
    await page.close();
  });

  it('anchors the hero to its reason, with no band when it has nothing to say', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.hero-overview')`);
    await sleep(300);
    const hero = await page.run(`(() => {
      const h = document.querySelector('.hero');
      const box = h.getBoundingClientRect();
      const overview = h.querySelector('.hero-overview').getBoundingClientRect();
      return [!!h.querySelector('.hero-band'), box.height, box.bottom - overview.bottom, getComputedStyle(h.querySelector('.hero-meta')).whiteSpace];
    })()`);
    assert.deepEqual(hero, [false, 364, 0, 'pre']);
    await page.close();
  });

  it('lands a select with nothing focused on the open tab, as the remote does', async () => {
    const page = await open('bar');
    await page.until(`!!document.querySelector('.tab')`);
    await page.press('Enter');
    assert.equal(await page.run(`document.activeElement.getAttribute('aria-current')`), 'page');
    await page.close();
  });

  it('reads the home again under a taste the viewer mutes', async () => {
    door = true;
    const page = await open('app');
    await page.until(`!!document.querySelector('.taste-door')`);
    await page.run(`document.querySelector('.taste-door').click()`);
    await page.until(`document.querySelectorAll('.facet').length === 2`);
    const before = served['/api/home'];
    const waits = reads.changes;
    await page.run(`document.querySelector('.facet button').click()`);
    await sleep(150);
    assert.equal(served['/api/home'], before, 'the home waits for the ticket');
    await sleep(400);
    assert.ok(reads.changes > waits, 'the ticket is waited for on the long poll');
    assert.equal(served['/api/home'], before + 1, 'the home under the taste read again');
    await page.close();
  });

  it('lists the tastes with the log in a column to their right, the remote on the first one', async () => {
    const page = await open('taste');
    await page.until(`document.querySelectorAll('.facet').length === 2 && document.activeElement.tagName === 'BUTTON'`);
    const got = await page.run(`(() => {
      const box = (e) => { const r = e.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.top), Math.round(r.width)]; };
      const text = (e) => e?.textContent.trim() ?? '';
      return {
        head: getComputedStyle(document.querySelector('.section-head h1')).textTransform,
        rule: Math.round(document.querySelector('.section-head').getBoundingClientRect().bottom),
        first: box(document.querySelector('.facet')),
        facets: [...document.querySelectorAll('.facet')].map((f) => [
          text(f.querySelector('h2')), text(f.querySelector('.shift')), Math.round(f.querySelector('.fill').getBoundingClientRect().width),
          [...f.querySelectorAll('.line')].map(text), text(f.querySelector('button')),
        ]),
        spaced: getComputedStyle(document.querySelector('.line')).whiteSpace,
        avoid: text(document.querySelector('.avoid')),
        ledger: box(document.querySelector('.ledger')),
        entry: [document.querySelector('.when').innerText, text(document.querySelector('.what'))],
        note: Math.round(document.querySelector('.note').getBoundingClientRect().bottom),
        focused: text(document.activeElement),
      };
    })()`);
    assert.deepEqual(got, {
      head: 'uppercase',
      rule: 210,
      first: [48, 274, 1080],
      facets: [
        ['led by Film 003', '+12 this month', 1080, ['Mystery, Drama  ·  the 2010s  ·  mind-bending', 'by Ann Example  ·  about harbours'], 'Less of This'],
        ['led by Film 004', 'muted for now', 270, [], 'Unmute'],
      ],
      spaced: 'pre',
      avoid: 'You tend to pass on Horror',
      ledger: [1232, 274, 640],
      entry: ['1 MINUTE AGO', 'Film 003, finished'],
      note: 1040,
      focused: 'Less of This',
    });
    await page.close();
  });

  it('draws the glass and the lit fills as light as tvOS does over the canvas, every ink on them readable', async () => {
    const page = await open('taste');
    await page.until(`document.querySelectorAll('.facet .btn').length === 2 && document.activeElement.tagName === 'BUTTON'`);
    await sleep(300);
    const colours = await page.run<Record<string, string>>(`(() => {
      const root = getComputedStyle(document.documentElement);
      const vars = Object.fromEntries(['bg-0', 'glass-panel', 'glass-raised', 'lit-accent', 'text', 'text-secondary', 'text-muted', 'on-white', 'on-accent'].map((v) => [v, root.getPropertyValue('--' + v).trim()]));
      const [lit, rest] = document.querySelectorAll('.facet .btn');
      return { ...vars, rest: getComputedStyle(rest).backgroundColor, lit: getComputedStyle(lit).backgroundColor };
    })()`);
    const rgba = (c: string) => {
      const hex = /^#(..)(..)(..)$/.exec(c);
      if (hex) return [...hex.slice(1).map((h) => parseInt(h, 16)), 1];
      return [...(/rgba?\(([^)]+)\)/.exec(c)?.[1].split(',').map(Number) ?? []), 1].slice(0, 4);
    };
    const canvas = rgba(colours['bg-0']);
    const over = (c: string) => {
      const [r, g, b, a] = rgba(c);
      return [r, g, b].map((v, i) => Math.round(v * a + canvas[i] * (1 - a)));
    };
    // the simulator's pixels over the canvas: a pill at rest, a settings panel, the bar, a focused and a selected pill
    const tvos = { rest: '#303034', 'glass-panel': '#2b2b2f', 'glass-raised': '#403f45', lit: '#d9d6de', 'lit-accent': '#a38de3' };
    for (const [k, want] of Object.entries(tvos)) {
      const got = over(colours[k]);
      assert.ok(got.every((v, i) => Math.abs(v - rgba(want)[i]) <= 3), `${k}: ${got} vs ${want}`);
    }
    const lum = (c: number[]) => {
      const [r, g, b] = c.map((v) => (v / 255 <= 0.03928 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    const contrast = (ink: string, on: string) => {
      const [x, y] = [lum(over(colours[ink])), lum(over(colours[on]))];
      return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
    };
    for (const [ink, on] of [
      ['text', 'rest'], ['text-secondary', 'rest'], ['text', 'glass-raised'], ['text-secondary', 'glass-raised'],
      ['text-muted', 'glass-panel'], ['on-white', 'lit'], ['on-accent', 'lit-accent'],
    ]) assert.ok(contrast(ink, on) >= 4.5, `${ink} on ${on}: ${contrast(ink, on).toFixed(2)}`);
    await page.close();
  });
});
