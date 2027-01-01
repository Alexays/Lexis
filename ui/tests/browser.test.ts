import assert from 'node:assert/strict';
import { spawn, type ChildProcess } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import type { ServerResponse } from 'node:http';
import { after, afterEach, before, describe, it } from 'node:test';
import { fileURLToPath } from 'node:url';
import { createServer, type ViteDevServer } from 'vite';
import type { Insets } from './browser/insets.ts';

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

const asks: { limit: number; offset: number; asked: string }[] = [];
// what was written of a title in the running test, over what its fixture says
const marks = new Map<number, { in_watchlist?: boolean; watched?: boolean; verdict?: string | null }>();

let scanning: false | 'home' | 'find' | 'indexed' = false;
let indexed = Promise.withResolvers<void>();

// held while a test scrolls a list whose first page is being read again
let listRead = Promise.resolve();

async function library(url: URL, res: ServerResponse) {
  const offset = Number(url.searchParams.get('offset'));
  const limit = Number(url.searchParams.get('limit'));
  const asked = [...url.searchParams].filter(([k]) => k !== 'offset' && k !== 'limit').join(' ');
  asks.push({ offset, limit, asked });
  const whole = url.searchParams.get('genre') ? dramas : scanning === 'home' || scanning === 'find' ? [] : films;
  const all = url.searchParams.get('unwatched') ? whole.filter((f) => !marks.get(f.id)?.watched) : whole;
  // a later page answers slowly, so a filter can change while it is in flight
  await (offset > 0 ? sleep(400) : listRead);
  res.setHeader('content-type', 'application/json');
  res.end(
    JSON.stringify({
      scan_changes: scanning ? 0 : null,
      total: scanning === 'find' && !all.length ? 1 : all.length,
      items: all.slice(offset, offset + limit),
      genres: ['Drama'],
      moods: ['light', 'chills'],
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
    composers: [], critics: null, audience: null, scores: [], media: null, verdict: null, tones: ['gripping', 'mind'], versions: [],
  },
  episodes: [], up_next: null, after_this: null, evidence: null, similar: [films[5]], taste: null,
  trailer: true,
};
// film 60 is a series left at its second season's third episode, a while ago
let leftDays = 35;
// its first episode not seen, set once the host heard its end
let seen = 4;
const episode = (n: number, season: number, episode: number) => ({
  file_id: 6000 + n, title_id: 60, name: 'Series', title: `Part ${n}`, summary: `What happens in part ${n}.`, season, episode, year: 2000,
  watched: n < seen, resume_position_secs: 0, resume_duration_secs: 0, runtime_secs: 3600,
});
const parts = () => [episode(0, 1, 1), episode(1, 1, 2), episode(2, 2, 1), episode(3, 2, 2), episode(4, 2, 3), episode(5, 2, 4)];
// or at the end of a season of 24, its fourth episode skipped
const wholeSeason = () => [
  ...Array.from({ length: 24 }, (_, i) => ({ ...episode(i, 1, i + 1), watched: i !== 3 && i < seen, summary: `Dr. Example opens door ${i + 1}. Then he tells how it ends.` })),
  episode(24, 2, 1), episode(25, 2, 2),
];
let aired: typeof parts = parts;
const series = () => ({ ...detail, changes: hostChanges, item: { ...films[60], kind: 'show' }, episodes: aired(), up_next: aired()[seen], left_at: Date.now() / 1000 - leftDays * 86_400 });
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

// a playlist of 30 made-up channels in four groups: some without a logo, some without a guide, one with a long name
const kept = { host: 'tv.example.com', channels: 30, read_at: 1, error: null as string | null, guide: 'ready' };
let playlist: typeof kept | null = null;
let lastChannel: string | null = null;
// how far a test sets the clock of the host and of its page, in milliseconds
let shift = 0;
const thisHour = () => Math.floor((Date.now() + shift) / 3_600_000) * 3600;
function channels() {
  const hour = thisHour();
  return Array.from({ length: 30 }, (_, i) => ({
    id: `c${i}`,
    number: i + 1,
    name: i === 4 ? 'The Very Long Channel Name That Goes On and On Past the End of Its Row' : `Channel ${i + 1}`,
    group: ['General', 'Films', 'Sport', 'Music'][Math.floor(i / 8)],
    favourite: i < 3,
    logo: i % 3 !== 1,
    now: i % 5 === 3 ? null : { title: `Programme ${i + 1}`, start: hour, stop: hour + 3600, genre: i % 5 === 1 ? 'film' : null, picture: i % 2 === 1 },
    next: i % 5 === 3 ? null : { title: `Programme ${i + 1}, the Next One`, start: hour + 3600, stop: hour + 7200, genre: null, picture: true },
  }));
}

// a programme an hour, for the channels that have one on now
function guideOf(id: string, from: number, to: number) {
  const { now, next } = (lineup ?? channels()).find((c) => c.id === id) ?? { now: null, next: null };
  if (!now || !next) return now ? [now] : [];
  const hours = Array.from({ length: Math.ceil((to - from) / 3600) + 1 }, (_, i) => Math.floor(from / 3600) * 3600 + i * 3600);
  return hours.map((start) => [now, next].find((p) => p?.start === start) ?? { title: `${now.title} at ${new Date(start * 1000).getHours()}`, start, stop: start + 3600, genre: null, picture: false }).filter((p) => p.stop > from && p.start < to);
}
const guideAsks: { ids: string[]; from: number; to: number }[] = [];

// what a test of the list has the host hold in their place, when it is to be read again, and its guide under way
let lineup: ReturnType<typeof channels> | null = null;
let liveUntil: number | null = null;
let logosAway = false;
let guideRead = Promise.resolve();
// the sessions the channels were opened in, and the stream of one that is no long clip
const sessions = new Set<string>();
let streams: Record<string, string> = {};

const reads = { detail: 0, changes: 0 };
const posted: { path: string; body: unknown }[] = [];
let landed = false;
// when the evening usually ends, in unix seconds; null in the daytime
let eveningEnd: number | null = null;
// requests per path in the whole app, and the host's changes count a stop moves
const served: Record<string, number> = {};
let hostChanges = 0;
// set while a test plays a real clip: the home then holds it part way through
let queued = false;
// the system's sound, on a host that sets it
let systemSound: number | null = null;
// set while the home holds an episode of film 60 part way through: whether it was seen before
let queuedEpisode: { watched: boolean; resume_file_id?: number; episode?: number; position_secs?: number; seen_file_id?: number } | null = null;
// what the next play says of what it plays, over a film's
let playing = {};
const CREDITS = { kind: 'credits', start_secs: 60, end_secs: 120 };
// what the host knows of a file, and the lines of text it reads in a picture, in turn
const MARKS = { 2: [CREDITS], 9: [{ kind: 'intro', start_secs: 0, end_secs: 2 }] };
let textLines = null;
// what the next play answers: its stream and the host's resume point
let stream = '';
// the stream a trailer is played from; null has the host refuse it
let trailer: string | null = null;
let resumeMs = 0;
// how long a title's page takes to read
let detailMs = 0;
// set while a test shows the review of last night
let reviewed = false;
// the Plex account whose code is on screen has been linked
let plexLinked = false;
// the evening the home deals, none unless a test sets one; a long name heading the first row while set
let tonight: unknown = null;
let longName = false;
// set while every title has a lettering of its own, drawn in black
let lettered = false;
/** Posters and backdrops are read too. */
let upright = false;
// what the host holds of the player's settings; none, no bootstrap is answered
let playerPrefs: unknown = null;
// the title just pressed on the Top Shelf, said once
let shelfAsks: { title_id: number; play: boolean } | null = null;
// held while a test looks at the app before its home is read
let homeRead = Promise.resolve();
// when the evening the home is read for is over, in unix seconds
const FAR = 1e11;
let homeUntil = FAR;
// the count the host says its library last moved at, and what holds that answer
let libraryAt = 0;
let caughtUp = Promise.resolve();
// the scan the bootstrap says is under way
let scanProgress: unknown = null;
// the titles a pushed row reads, none by default
let rowFilms: typeof films = [];
// Fail a request, delay it in milliseconds, or hold it until the test releases it.
const chunks: Record<string, true | number | Promise<void>> = {};
const started = { item: films[10], resume_file_id: 10, position_secs: 10, duration_secs: 120, season: null, episode: null, episode_name: '', seen_file_id: null };
const rows = [10, 30, 50].map((at) => ({ reason: { type: 'recently_added' }, items: films.slice(at, at + 12), more: true, places: [] }));
// a card of the evening the core deals
const card = (id: number, role = 'safe_bet') => ({
  item: { ...films[id], first_file_id: id }, role, seed: '', runtime_secs: 0, episode: false, closeness: 0,
  resume_file_id: id, resume_position_secs: 0, resume_season: null, resume_episode: null, plays: 0, last_watched_at: 0,
});
const eveningOf = (...cards: ReturnType<typeof card>[]) => ({ more: [], bedtime_minutes: 0, passes_left: 0, gaps: [], afternoon: false, cards });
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
    // parts of the suite run at once share no cache
    cacheDir: `node_modules/.cache/browser-test-vite${process.env.PART ?? ''}`,
    optimizeDeps: { noDiscovery: true, include: [] },
    server: { host: '127.0.0.1', port: 0, strictPort: false, hmr: false },
    plugins: [
      {
        name: 'test-api',
        configureServer(server) {
          server.middlewares.use(async (req, res, next) => {
            const url = new URL(req.url ?? '/', 'http://test');
            const nth = (served[url.pathname] ?? 0) + 1;
            served[url.pathname] = nth;
            const chunk = chunks[url.pathname];
            if (chunk instanceof Promise) await chunk;
            // a negative wait fails after that long
            if (chunk === true || (typeof chunk === 'number' && chunk < 0)) {
              res.statusCode = 500;
              return void setTimeout(() => res.end(), chunk === true ? 0 : -chunk);
            }
            if (typeof chunk === 'number') await sleep(chunk);
            // wide pictures read, title 1's backdrop too, posters missing
            if (/^\/api\/artwork\/((thumb|still|programme)\/|backdrop\/1$)/.test(url.pathname)) {
              res.setHeader('content-type', 'image/svg+xml');
              return void res.end('<svg xmlns="http://www.w3.org/2000/svg" width="16" height="9"/>');
            }
            if (upright && /^\/api\/artwork\/(poster|backdrop)\//.test(url.pathname)) {
              res.setHeader('content-type', 'image/svg+xml');
              const size = url.pathname.includes('poster') ? 'width="200" height="300"' : 'width="1600" height="900"';
              return void res.end(`<svg xmlns="http://www.w3.org/2000/svg" ${size}/>`);
            }
            if (lettered && url.pathname.startsWith('/api/artwork/logo/')) {
              res.setHeader('content-type', 'image/svg+xml');
              return void res.end('<svg xmlns="http://www.w3.org/2000/svg" width="800" height="200"><path d="M0 0h800v200H0z"/></svg>');
            }
            if (url.pathname === '/api/live/list' && req.method === 'POST') {
              let body = '';
              req.on('data', (c) => (body += c));
              return void req.on('end', () => {
                const { address } = JSON.parse(body);
                posted.push({ path: url.pathname, body: { address } });
                const refused = /empty|unreachable/.exec(address);
                if (refused) res.statusCode = 422;
                else playlist = kept;
                json(res, refused ? { error: `list_${refused[0]}`, message: 'tv.example.com' } : playlist);
              });
            }
            if (url.pathname === '/api/live/list' && req.method === 'DELETE') return void json(res, { ok: !(playlist = null) });
            if (playlist && url.pathname === '/api/live/list') return void json(res, playlist);
            if (playlist && url.pathname === '/api/live') {
              if (url.searchParams.has('wait')) await guideRead;
              return void json(res, { channels: lineup ?? channels(), last: lastChannel, until: liveUntil, guide: playlist.guide });
            }
            if (playlist && url.pathname === '/api/live/find') {
              const words = url.searchParams.get('q')!.toLowerCase();
              const all = lineup ?? channels();
              const programmes = all.flatMap((c) => [c.now, c.next].flatMap((programme) => (programme?.title.toLowerCase().includes(words) ? { channel: c, programme } : [])));
              programmes.sort((a, b) => a.programme.start - b.programme.start);
              return void json(res, { channels: all.filter((c) => c.name.toLowerCase().includes(words)).slice(0, 12), programmes: programmes.slice(0, 24) });
            }
            if (playlist && url.pathname === '/api/live/guide') {
              const ids = url.searchParams.get('channels')!.split(',');
              const [from, to] = ['from', 'to'].map((k) => Number(url.searchParams.get(k)));
              guideAsks.push({ ids, from, to });
              return void json(res, { channels: Object.fromEntries(ids.map((id) => [id, guideOf(id, from, to)])) });
            }
            const channel = /^\/api\/live\/(\w+)(\/\w+)?$/.exec(url.pathname);
            if (playlist && channel) {
              const { now, next } = (lineup ?? channels()).find((c) => c.id === channel[1]) ?? channels()[0];
              if (channel[2] === '/favourite') {
                let body = '';
                req.on('data', (c) => (body += c));
                return void req.on('end', () => {
                  const { on } = JSON.parse(body);
                  posted.push({ path: url.pathname, body: { on } });
                  lineup = (lineup ?? channels()).map((c) => (c.id === channel[1] ? { ...c, favourite: on } : c));
                  json(res, { ok: true });
                });
              }
              if (!channel[2]) return void json(res, { programmes: [now, next].filter((p) => p).map((p) => ({ summary: `What ${p!.title} is about.`, ...p })) });
              if (channel[2] === '/watched') {
                lastChannel = channel[1];
                posted.push({ path: url.pathname, body: null });
                return void json(res, { ok: true });
              }
              let sent = '';
              for await (const c of req) sent += c;
              const { preview } = JSON.parse(sent);
              if (!preview) lastChannel = channel[1];
              // a session of its own per play, its stream named by it
              const session = `${channel[1]}${sessions.has(channel[1]) ? `.${sessions.size}` : ''}`;
              sessions.add(session);
              posted.push({ path: url.pathname, body: { preview } });
              return void json(res, { url: `${streams[channel[1]] ?? '/tests/browser/long.webm'}?session=${session}`, session_id: session, is_stitch_source: false });
            }
            if (playlist && url.pathname.startsWith('/api/artwork/channel/')) {
              if (logosAway) return void res.writeHead(502).end();
              res.setHeader('content-type', 'image/svg+xml');
              // every other one square
              const tall = Number(url.pathname.replace(/\D/g, '')) % 2 === 0;
              return void res.end(`<svg xmlns="http://www.w3.org/2000/svg" width="160" height="${tall ? 160 : 90}"><rect x="10" y="25" width="140" height="${tall ? 110 : 40}" rx="8" fill="#5b8def"/></svg>`);
            }
            if (url.pathname === '/api/library') return void library(url, res);
            if (url.pathname === '/api/evening') return void json(res, { ends_at: eveningEnd });
            if (url.pathname === '/api/row-items') return void json(res, { items: rowFilms.filter((f) => marks.get(f.id)?.in_watchlist !== false) });
            if (playerPrefs && url.pathname === '/api/bootstrap') {
              const asked = shelfAsks;
              shelfAsks = null;
              return void json(res, { language: 'en', sources: sources.sources, live: !!playlist, library: libraryAt, scan_progress: scanProgress, prefs: { player: playerPrefs }, capabilities: { jitless: false }, asked });
            }
            if (scanning === 'home' && url.pathname === '/api/bootstrap')
              return void json(res, { language: 'en', sources: shownSources, library: libraryAt });
            if (url.pathname === '/api/home') {
              if (scanning === 'home') return void json(res, { changes: 0, scan_changes: 0,
                rows: [], queue: [], review: [], tonight: null });
              const first = longName ? [{ ...rows[0], items: [{ ...films[151], name: 'The Long and Winding Night of the Small Hours' }, ...rows[0].items] }] : [rows[0]];
              const listed = films.filter((f) => marks.get(f.id)?.in_watchlist);
              const list = listed.length ? [{ reason: { type: 'watchlist' }, items: listed, more: true, places: [] }] : [];
              const home = { changes: hostChanges, until: homeUntil, rows: [...list, ...first, ...rows.slice(1)], tonight, queue: queuedEpisode ? [{ ...started, item: { ...films[60], kind: 'show' }, resume_file_id: 6004, season: 2, episode: 3, episode_name: 'Part 4', ...queuedEpisode }] : queued ? [started] : [], queue_more: queued, review: reviewed ? [films[60]] : [] };
              return void homeRead.then(() => json(res, { ...home, artwork_settled: 0 }));
            }
            // a play is answered after a while, so a second press lands while the first is in flight
            if (url.pathname === '/api/play') {
              // a session of its own per play, its stream named by it, as the host does
              const id = `s${nth}`;
              const session = { url: `${stream || (queued ? '/tests/browser/clip.webm' : '/media/none.mkv')}?session=${id}`, session_id: id, file_size: 0, is_stitch_source: false, title_id: 10, file_id: 10, title: 'Film 010' };
              const marks = { subtitle: null, next_episode: null, media: null };
              let body = '';
              req.on('data', (c) => (body += c));
              return void req.on('end', () => {
                posted.push({ path: url.pathname, body: JSON.parse(body) });
                setTimeout(() => json(res, { ...session, ...marks, duration_ms: 120_000, resume_ms: resumeMs, ...playing }), 200);
              });
            }
            if (url.pathname.startsWith('/api/skip/')) {
              if (req.method === 'GET') return void json(res, playing.marks ?? MARKS[url.pathname.slice(10)] ?? []);
              let body = '';
              for await (const c of req) body += c;
              posted.push({ path: url.pathname, body: JSON.parse(body) });
              return void json(res, {});
            }
            if (textLines && url.pathname === '/api/text-lines') {
              const bytes = [];
              for await (const c of req) bytes.push(c);
              return void json(res, { lines: textLines(Buffer.concat(bytes)) });
            }
            if (url.pathname.startsWith('/api/trailer/')) {
              posted.push({ path: url.pathname, body: null });
              if (trailer === null) res.statusCode = 502;
              const marks = { subtitle: null, next_episode: null, media: null };
              return void json(res, { url: trailer, session_id: 'trailer', file_size: 0, is_stitch_source: false, title_id: 1, file_id: null, title: 'Film 001', ...marks, duration_ms: 0, resume_ms: 0 });
            }
            if (url.pathname === '/api/stop') {
              let body = '';
              req.on('data', (c) => (body += c));
              return void req.on('end', () => {
                posted.push({ path: url.pathname, body: JSON.parse(body) });
                json(res, { stopped: true, ticket: ++hostChanges });
              });
            }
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
              const about = { ...detail.detail, overview: id === 4 ? 'A summary read whole. '.repeat(40) : null };
              // films 150 and 151 have long names, the first one still on one line of the display face
              const name = new Map([[150, 'The Small Hours'], [151, 'The Long and Winding Night of the Small Hours']]).get(id);
              const item = name ? { ...films[id], name } : films[id];
              const body = other[2] ? { items: more[rail] ?? [] } : id === 60 ? series() : { ...detail, item, detail: { ...about, ...marks.get(id) }, changes: hostChanges };
              return void setTimeout(() => json(res, body), other[2] ? 0 : detailMs);
            }
            if (url.pathname === '/api/sources') {
              if (scanning === 'indexed') return void json(res, { ...sources, changes: 1, scan_progress: {} });
              res.setHeader('content-type', 'application/json');
              return void res.end(JSON.stringify(sources));
            }
            if (url.pathname === '/api/sources/plex/pin')
              return void json(res, { code: 'ABCD', page: 'https://plex.tv/link/?pin=ABCD', handle: 'h', qr: { size: 25, path: 'M0 0h7v1h-7zM18 0h7v1h-7z' } });
            if (url.pathname === '/api/sources/plex/poll' && plexLinked) {
              const choices = ['Attic', 'The server of the whole house, its films and its series'].map((name, i) => ({ id: `${i}`, name, detail: `https://192-0-2-${i}.${'0'.repeat(32)}.plex.direct:32400`, reachable: true, nearby: !i }));
              return void json(res, { state: 'linked', choices_ready: true, choices });
            }
            if (url.pathname === '/api/sources/catch-up') return void caughtUp.then(() => json(res, { library: libraryAt }));
            // title 2's scores are still being asked for: they land once a held wait for changes is answered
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
              const scores = landed ? [{ value: 7.5, source: 'imdb', kind: 'critic' }] : [];
              if (url.pathname === '/api/detail/2') reads.detail++;
              res.setHeader('content-type', 'application/json');
              const body = { ...detail, item: films[2], detail: { ...detail.detail, scores }, changes: 0, trailer: false, pending: !landed };
              return void res.end(JSON.stringify(url.pathname.endsWith('/more') ? { items: [] } : body));
            }
            if (url.pathname === '/api/volume' && systemSound !== null) {
              let body = '';
              req.on('data', (c) => (body += c));
              return void req.on('end', () => json(res, { level: (systemSound = Math.max(0, Math.min(1, systemSound! + JSON.parse(body).by))) }));
            }
            if (url.pathname === '/api/brightness') {
              let body = '';
              req.on('data', (c) => (body += c));
              return void req.on('end', () => {
                posted.push({ path: url.pathname, body: JSON.parse(body) });
                json(res, { level: 0.4 });
              });
            }
            // it sets a title aside while the evening has refusals left
            if (url.pathname === '/api/tonight/defer') {
              let body = '';
              req.on('data', (c) => (body += c));
              return void req.on('end', () => {
                const evening = tonight as ReturnType<typeof eveningOf> | null;
                if (evening?.passes_left) {
                  const cards = evening.cards.filter((c) => c.item.id !== JSON.parse(body).title_id);
                  tonight = { ...evening, passes_left: evening.passes_left - 1, cards };
                  hostChanges++;
                }
                json(res, { trio: tonight });
              });
            }
            if (['/api/verdict', '/api/tonight/queue', '/api/stats/launch', '/api/prefs', '/api/language', '/api/watch', '/api/sources/local', '/api/open'].includes(url.pathname)) {
              let body = '';
              req.on('data', (c) => (body += c));
              return void req.on('end', () => {
                const sent = JSON.parse(body);
                posted.push({ path: url.pathname, body: sent });
                const mark = { watchlist: { in_watchlist: sent.on }, mark_watched: { watched: sent.watched } }[sent.action as string] ?? (url.pathname === '/api/verdict' ? { verdict: sent.verdict } : null);
                if (mark) {
                  marks.set(sent.title_id, { ...marks.get(sent.title_id), ...mark });
                  hostChanges++;
                }
                json(res, { ok: true });
              });
            }
            // film 1 proposes film 7 for after it once it has a verdict, as the core does
            if (url.pathname.startsWith('/api/detail/1')) {
              res.setHeader('content-type', 'application/json');
              const rail = url.searchParams.get('rail') ?? '';
              const body = { ...detail, detail: { ...detail.detail, ...marks.get(1) }, after_this: marks.get(1)?.verdict ? films[7] : null };
              return void res.end(JSON.stringify(url.pathname.endsWith('/more') ? { items: more[rail] ?? [] } : body));
            }
            // a director of five who acted in one of them and wrote two others
            if (url.pathname === '/api/person') {
              const name = url.searchParams.get('name');
              if (name === 'Bo Example') return void json(res, { person_id: 6, name, acted_in: [], directed: [], wrote: [], scored: [] });
              const directed = films.slice(10, 15);
              return void json(res, { person_id: 5, name, acted_in: [films[10]], directed, wrote: films.slice(20, 22), scored: [] });
            }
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
            res.end('<!doctype html><html><head><meta name="viewport" content="width=device-width"></head><body><script type="module" src="/tests/browser/page.ts"></script></body></html>');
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
    // the film starts on its own, as in the app, not at the first key
    '--autoplay-policy=no-user-gesture-required',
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

/** A finger's screen: touches, nothing hovers. */
async function asIpad(page: Awaited<ReturnType<typeof open>>) {
  await page.send('Emulation.setDeviceMetricsOverride', { width: 1194, height: 834, deviceScaleFactor: 1, mobile: true });
  await page.send('Emulation.setTouchEmulationEnabled', { enabled: true });
  await page.until(`matchMedia('(any-pointer: coarse) and (hover: none)').matches`);
}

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
  const press = async (key: string, held = 0) => {
    // Chrome activates a focused button on the character sent with Enter or Space.
    const k = { key, code: key === ' ' ? 'Space' : key, windowsVirtualKeyCode: codes[key] };
    const text = key === 'Enter' ? '\r' : key === ' ' ? ' ' : undefined;
    await send('Input.dispatchKeyEvent', { type: 'keyDown', ...k, text });
    if (held) await sleep(held);
    await send('Input.dispatchKeyEvent', { type: 'keyUp', ...k });
  };
  // a finger that goes from one point to another and leaves the screen, or that the system takes
  const swipe = async ([x, y]: number[], [toX, toY]: number[], end: 'touchEnd' | 'touchCancel' = 'touchEnd') => {
    await send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }] });
    for (let i = 1; i <= 10; i++) {
      await send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: x + ((toX - x) * i) / 10, y: y + ((toY - y) * i) / 10 }] });
      await run(`new Promise(requestAnimationFrame)`);
    }
    await send('Input.dispatchTouchEvent', { type: end, touchPoints: [] });
  };
  const close = async () => {
    ws.close();
    await fetch(`http://${devtools}/json/close/${tab.id}`);
  };
  // The first import compiles the fixture and its dependencies. Start focus deadlines once it is mounted.
  await until(`location.pathname === '/test.html' && document.body && import('/tests/browser/page.ts').then(() => true)`);
  return { run, until, press, swipe, send, close };
}

const cards = `[...document.querySelectorAll('.title-grid [data-focus-key]')].map((e) => e.dataset.focusKey)`;

// The finger on the television's remote, as Stitch tells it: thumb(type, x, y) touches the item focused at the start, at
// its middle plus the way slid, after a rest in ms. The first move alone can be cancelled; answers whether the page left
// the event.
const thumb = `(() => {
  let at, x, y, first, rested = 0;
  window.thumb = (type, dx = 0, dy = 0, rest = 0) => {
    if (type === 'touchstart') {
      at = document.activeElement;
      const box = at.getBoundingClientRect();
      [x, y, first] = [box.x + box.width / 2, box.y + box.height / 2, true];
    }
    const touch = new Touch({ identifier: 1, target: at, clientX: x + dx, clientY: y + dy });
    const cancelable = type !== 'touchmove' || first;
    if (type === 'touchmove') first = false;
    const touches = type === 'touchend' || type === 'touchcancel' ? [] : [touch];
    const event = new TouchEvent(type, { touches, changedTouches: [touch], bubbles: true, cancelable });
    const when = event.timeStamp + (rested += rest);
    Object.defineProperty(event, 'timeStamp', { value: when });
    return at.dispatchEvent(event);
  };
})()`;

describe('in a browser', { skip: !existsSync(CHROME) && 'no Chrome' }, () => {
  // a test that fails half way leaves no fixture set for the next one
  afterEach(() => {
    indexed.resolve();
    indexed = Promise.withResolvers<void>();
    scanning = queued = reviewed = plexLinked = longName = lettered = false;
    rowFilms = [];
    marks.clear();
    queuedEpisode = tonight = playerPrefs = scanProgress = systemSound = shelfAsks = null;
    listRead = Promise.resolve();
    rows[0].items = films.slice(10, 22);
    playing = {};
    seen = 4;
    aired = parts;
    leftDays = 35;
    stream = '';
    trailer = null;
    resumeMs = detailMs = libraryAt = 0;
    caughtUp = Promise.resolve();
    homeUntil = FAR;
    eveningEnd = null;
    sources.sources = shownSources;
    playlist = lastChannel = lineup = liveUntil = null;
    logosAway = false;
    shift = 0;
    sessions.clear();
    streams = {};
    guideRead = Promise.resolve();
    for (const k of Object.keys(chunks)) delete chunks[k];
  });

  it('drops a page read for the filter the viewer just left', async () => {
    const page = await open('find');
    await page.until(`document.querySelectorAll('.title-grid [data-focus-key]').length === 24`);
    // the next page is asked for, and the genre changes while it is read
    await page.run(`window.scrollTo(0, document.body.scrollHeight)`);
    await sleep(100);
    await page.run(`document.querySelectorAll('.word')[1].click()`);
    await page.run(`[...document.querySelectorAll('dialog[open] .option')].find((o) => o.textContent.includes('drama')).click()`);
    await sleep(700);
    assert.deepEqual(await page.run(cards), ['library:movie-1000', 'library:movie-1001', 'library:movie-1002']);
    await page.close();
  });

  it('heads a person with their face and name, one rail per full job and the rest shared', async () => {
    const page = await open('person');
    await page.until(`!!document.querySelector('.row-band')`);
    const head = await page.run<{ name: number; face: number; lines: string[] }>(`({
      name: parseFloat(getComputedStyle(document.querySelector('.person-head h1')).fontSize),
      face: document.querySelector('.person-head .disc').getBoundingClientRect().width,
      lines: [...document.querySelectorAll('.person-head p')].map((p) => p.textContent.trim()),
    })`);
    assert.deepEqual(head, { name: 80, face: 160, lines: ['7 in your library'] });
    const rails = await page.run(`[...document.querySelectorAll('.row-band')].map((r) => r.querySelector('h2').textContent + ' ' + r.querySelectorAll('.card').length)`);
    assert.deepEqual(rails, ['Directing  ·  5 5', 'Writing 2']);
    // the remote lands on the first poster, as tvOS's default focus
    assert.equal(await page.run(`document.activeElement === document.querySelector('.row-band .card')`), true);
    assert.ok(await page.run(`document.querySelectorAll('.row-band .card .fallback')[1].textContent.includes('Film 011')`), 'its name on the placeholder');
    await page.close();
  });

  it('sets a long title smaller only when one line of the display face cannot hold it', async () => {
    const sizes: number[] = [];
    for (const id of [150, 151]) {
      const page = await open(`detail&title=${id}`);
      await page.until(`document.querySelector('.logo .title')?.textContent.includes('Hours')`);
      sizes.push(await page.run<number>(`parseFloat(getComputedStyle(document.querySelector('.logo .title')).fontSize)`));
      await page.close();
    }
    assert.deepEqual(sizes, [80, 60]);
  });

  it('reads a summary whole until back, with no button of its own', async () => {
    const page = await open('detail&title=4');
    await page.until(`!!document.querySelector('.overview:enabled')`);
    const moves = `[...new Set(document.querySelector('.reader').getAnimations({ subtree: true }).map((a) => a.transitionProperty ?? a.animationName))].sort().join()`;
    assert.equal(await page.run(`document.querySelector('.overview').click(); ${moves}`), 'opacity,rise', 'its ground fades in, its words rise');
    assert.ok(await page.run(`document.querySelector('.reader').open`));
    assert.equal(await page.run(`document.querySelector('.reader button')`), null, 'select has nothing to press');
    await page.until(`${moves} === ''`);
    await page.run(`document.querySelector('.reader').addEventListener('close', (e) => (window.shut = [getComputedStyle(e.target).display, ${moves}].join(' ')))`);
    await page.press('Escape');
    assert.equal(await page.run(`document.querySelector('.reader').open`), false, 'back closes it');
    await page.until(`window.shut === 'block display,opacity' && getComputedStyle(document.querySelector('.reader')).display === 'none'`);
    await page.close();
  });

  it('opens the summary reader from the remote clear of the overscan inset, with no ring round it', async () => {
    const page = await open('detail&title=4');
    await page.until(`!!document.querySelector('.overview:enabled')`);
    await page.run(`document.querySelector('.overview').focus()`);
    await page.press(' ');
    await page.until(`document.querySelector('.reader').open && document.querySelector('.reader').getAnimations({ subtree: true }).length === 0`);
    const got = await page.run<{ focused: boolean; outline: string; top: number }>(`(() => {
      const r = document.querySelector('.reader');
      return { focused: r.matches(':focus-visible'), outline: getComputedStyle(r).outlineStyle, top: r.querySelector('h2').getBoundingClientRect().top };
    })()`);
    assert.ok(got.focused, 'the remote is on the reader');
    assert.equal(got.outline, 'none', 'no ring: tvOS draws none round a focused scroll view');
    assert.equal(got.top, 60 + 64, 'the safe area, then the reader s64');
    await page.close();
  });

  it('opens a menu on the choice in use, ticked, and closes it on its button', async () => {
    const page = await open('find');
    await page.until(`!!document.querySelector('.title-grid')`);
    const word = (n: number) => `document.querySelectorAll('.word')[${n}]`;
    await page.run(`${word(2)}.click()`);
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'watched or not');
    assert.equal(await page.run(`${word(2)}.getAttribute('aria-expanded')`), 'true');
    await page.press('ArrowDown');
    await page.press('Enter');
    await page.until(`document.activeElement === ${word(2)}`);
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'not watched yet');
    await page.run(`${word(2)}.click()`);
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'not watched yet');
    await page.close();
  });

  it('agrees the sentence with its kind in French', async () => {
    const page = await open('find&lang=fr');
    const words = `[...document.querySelectorAll('.word')].map((w) => w.textContent.trim()).join(' ')`;
    await page.until(`${words} === 'Un film pour toutes les envies vu ou non de toute durée'`);
    await page.run(`document.querySelector('.word').click()`);
    await page.run(`[...document.querySelectorAll('dialog[open] .option')].find((o) => o.textContent.trim() === 'Une série').click()`);
    await page.until(`${words} === 'Une série pour toutes les envies vue ou non de toute durée'`);
    await page.close();
  });

  it('asks the host what the sentence says, and starts over a genre and a length with another kind', async () => {
    const page = await open('find');
    await page.until(`!!document.querySelector('.title-grid')`);
    const say = async (word: number, option: string) => {
      await page.run(`document.querySelectorAll('.word')[${word}].click()`);
      await page.run(`[...document.querySelectorAll('dialog[open] .option')].find((o) => o.textContent.trim() === '${option}').click()`);
    };
    await say(1, 'that is light');
    await say(2, 'not watched yet');
    await say(3, 'under 1h 30m');
    assert.equal(await page.run(`document.querySelector('.count').textContent.trim()`), '200 movies in your library');
    for (let i = 0; i < 60 && !asks.at(-1)?.asked.includes('minutes'); i++) await sleep(20);
    assert.equal(asks.at(-1)?.asked, 'kind,movie mood,light unwatched,true max_minutes,90');
    await say(1, 'drama');
    await page.until(`document.querySelectorAll('.title-grid [data-focus-key]').length === 3`);
    const before = asks.length;
    await say(0, 'A series');
    await page.until(`document.querySelector('.count').textContent.trim() === '200 series in your library'`);
    const shows = asks.slice(before).filter((a) => a.asked.startsWith('kind,show'));
    assert.deepEqual([...new Set(shows.map((a) => a.asked))], ['kind,show unwatched,true']);
    const words = await page.run(`[...document.querySelectorAll('.word')].map((w) => w.textContent.trim())`);
    assert.deepEqual(words, ['A series', 'for any mood', 'not watched yet', 'of any length']);
    await page.close();
  });

  it('searches over the sentence, lists a letter by name, and gives the sentence back on back', async () => {
    const page = await open('find&remote');
    await page.until(`document.querySelectorAll('.find-screen .card').length === 24`);
    assert.ok(await page.run(`document.activeElement === document.body`), 'nothing is typed into unasked');
    await page.run(`document.querySelector('.word').focus()`);
    await page.press('ArrowUp');
    assert.ok(await page.run(`document.activeElement.matches('.key, .mod')`), 'up from a word');
    await page.run(`window.sentence = document.querySelector('.find-screen .title-grid'); true`);
    await page.press('f');
    await page.until(`document.querySelectorAll('.search-screen > .found .title-grid [data-focus-key]').length === 24`);
    assert.equal(await page.run(`sentence.getClientRects().length`), 0);
    assert.equal(asks.at(-1)?.asked, 'initial,f');
    const read = () => asks.filter((a) => a.asked === 'kind,movie').length;
    const before = read();
    await page.press('Escape');
    await page.until(`document.activeElement?.matches('.key') && document.querySelector('.query').value === ''`);
    assert.ok(await page.run(`sentence.isConnected && sentence.getClientRects().length > 0 && sentence.querySelectorAll('.card').length === 24`), 'the titles of the sentence are there at once');
    await sleep(300);
    assert.equal(read(), before, 'and are not read again');
    await page.close();
  });

  it('reads only the pages near the place scrolled to, each once', async () => {
    const page = await open('find');
    await page.until(`document.querySelectorAll('.title-grid [data-focus-key]').length === 24`);
    await page.run(`scrollTo(0, 5600); setTimeout(() => scrollTo(0, 0), 50); setTimeout(() => scrollTo(0, 5600), 100)`);
    await page.until(`!!document.querySelector('[data-focus-key="library:movie-150"]')`);
    await sleep(500);
    const shown = await page.run<string[]>(cards);
    assert.equal(new Set(shown).size, shown.length, 'no title twice');
    const top = await page.run<number>(`document.querySelector('[data-focus-key="library:movie-150"]').getBoundingClientRect().top`);
    assert.ok(top >= 0 && top < 1080, `what was scrolled to did not move as it was read (top ${top})`);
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
      assert.equal(await page.run(`document.activeElement.textContent.trim() + '/' + !!document.querySelector('dialog[open]')`), 'Try Again/false', `${key} stays in the panel`);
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
    chunks['/tests/browser/clip.webm'] = retry.promise;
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
    const page = await open('player&clip');
    await page.until(`document.activeElement?.classList.contains('scrubber')`);
    await page.run(`import('/src/lib/api.ts').then(({ api }) => {
      window.saved = [];
      api.setLanguage = async (_, choice) => window.saved.push(choice);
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
      { audio: 'fr' },
      { subtitle: 'und' },
      { subtitle: 'off' },
    ]);
    await page.close();
  });

  it('raises the subtitles over the controls while these show, and only those at the foot', async () => {
    const page = await open('player&clip');
    await page.until(`document.querySelector('video')?.readyState >= 2`);
    await page.run(`(() => {
      const track = document.querySelector('video').addTextTrack('subtitles', 'English', 'en');
      track.addCue(new VTTCue(0, 60, 'At the foot'));
      const top = new VTTCue(0, 60, 'At the top');
      top.line = 0;
      track.addCue(top);
      track.mode = 'showing';
    })()`);
    const cueLines = `JSON.stringify([...document.querySelector('video').textTracks[0].cues].map((c) => typeof c.line === 'number' ? Math.sign(c.line) : c.line).sort())`;
    await page.press('ArrowDown');
    await page.until(`${cueLines} === '[-1,0]'`);
    const [line, controls] = await page.run<number[]>(`[
      [...document.querySelector('video').textTracks[0].cues].find((c) => c.line < 0).line,
      innerHeight - document.querySelector('.panel').getBoundingClientRect().top,
    ]`);
    assert.ok(-(line + 1) * 45.36 * 1.35 >= controls, `${line} lines clear ${controls} px`);
    await page.until(`document.querySelector('.hud').classList.contains('hidden')`);
    await page.until(`${cueLines} === '[0,"auto"]'`);
    for (const [width, height, size] of [[402, 874, 17], [874, 402, 17], [1180, 820, 27.9], [1920, 1080, 45.4]]) {
      await page.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
      await page.until(`innerWidth === ${width}`);
      assert.equal(await page.run(`Math.round(parseFloat(getComputedStyle(document.querySelector('video')).fontSize) * 10) / 10`), size, `on ${width} by ${height}`);
    }
    await page.close();
  });

  it('reaches the buttons over the bar and comes back to it', async () => {
    const page = await open('player&clip');
    await page.until(`document.activeElement?.classList.contains('scrubber')`);
    const focused = `document.activeElement.textContent.trim()`;
    await page.press('ArrowUp');
    assert.equal(await page.run(focused), 'Audio and Subtitles');
    for (const name of ['Speed', 'Stop After']) {
      await page.press('ArrowLeft');
      assert.equal(await page.run(focused), name);
    }
    assert.equal(await page.run(`document.querySelector('dialog[open]')`), null, 'they wait for a press');
    await page.press('ArrowDown');
    assert.ok(await page.run(`document.activeElement.classList.contains('scrubber')`));
    await page.close();
  });

  const lines = `[...document.querySelectorAll('dialog[open] > *')].map((l) => (l.getAttribute('aria-checked') === 'true' ? '*' : '') + l.innerText.trim())`;

  it('sets the speed and the stop from a bubble over their button', async () => {
    const page = await open('player&clip');
    await page.until(`document.activeElement?.classList.contains('scrubber') && document.querySelector('video').readyState >= 2`);
    await page.press('ArrowUp');
    await page.press('ArrowLeft');
    await page.press('Enter');
    await page.until(`!!document.querySelector('dialog[open]')`);
    assert.deepEqual(await page.run(lines), ['0.75x', '*1x', '1.25x', '1.5x', '2x']);
    await page.press('ArrowDown');
    await page.press('Enter');
    await page.until(`!document.querySelector('dialog[open]')`);
    assert.equal(await page.run(`document.querySelector('video').playbackRate`), 1.25);
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), '1.25x Speed', 'the remote is back on what opened it, which says what was set');
    await page.press('ArrowLeft');
    await page.press('Enter');
    await page.until(`!!document.querySelector('dialog[open]')`);
    assert.deepEqual(await page.run(lines), ['*Never', '30 min', '60 min', '90 min', 'At the End']);
    await page.until(`getComputedStyle(document.querySelector('dialog[open]')).opacity === '1'`);
    const place = await page.run(`JSON.stringify(document.querySelector('dialog').getBoundingClientRect())`);
    const fading = await page.run<unknown[]>(`(async () => {
      const bubble = document.querySelector('dialog');
      bubble.close();
      for (let i = 0; i < 100 && getComputedStyle(bubble).opacity === '1'; i++) await new Promise(requestAnimationFrame);
      return [JSON.stringify(bubble.getBoundingClientRect()), Number(getComputedStyle(bubble).opacity) < 1, bubble.matches('[inert]'), document.activeElement.dataset.opens];
    })()`);
    assert.deepEqual(fading, [place, true, true, 'sleep'], 'it fades where it stands, out of the way of the remote');
    await page.until(`getComputedStyle(document.querySelector('dialog')).display === 'none'`);
    await page.press('Enter');
    await page.until(`!!document.querySelector('dialog[open]')`);
    await page.press('Escape');
    await page.until(`!document.querySelector('dialog[open]')`);
    assert.ok(await page.run(`!!document.querySelector('video')`), 'back closes the bubble, not the film');
    await page.close();
  });

  it('says the hour a planned stop comes before the end, and why the film is paused then', async () => {
    const page = await open('player&episode');
    const video = `document.querySelector('video')`;
    await page.until(`${video}?.currentTime > 0`);
    // two hours left, and a clock of the test's own for the stop
    await page.run(`Object.defineProperty(${video}, 'duration', { value: 7200 }); ${video}.dispatchEvent(new Event('timeupdate'));
      const real = window.setTimeout; window.setTimeout = (f, ms, ...rest) => ms === 1_800_000 ? ((window.stop = f), 0) : real(f, ms, ...rest)`);
    const end = `document.querySelector('.end').textContent`;
    assert.match(await page.run(end), /^Ends at/);
    await page.run(`document.querySelector('[data-opens="sleep"]').click()`);
    await page.until(`!!document.querySelector('dialog[open]')`);
    await page.run(`[...document.querySelectorAll('dialog[open] .option')].find((o) => o.innerText.trim() === '30 min').click()`);
    const [says, hour] = await page.run<string[]>(`[${end}, new Date(Date.now() + 1_800_000).toLocaleTimeString('en', { hour: '2-digit', minute: '2-digit' })]`);
    assert.equal(says, `Stops at ${hour}`);
    await page.run(`stop()`);
    await page.until(`${video}.paused`);
    await sleep(2000);
    assert.equal(await page.run(`document.querySelector('.status-pill')?.textContent.trim()`), 'Stopped by your timer', 'said for as long as it lasts');
    assert.match(await page.run(end), /^Ends at/);
    const fades = await page.run(`(async () => {
      const said = document.querySelector('.status-pill');
      dispatchEvent(new KeyboardEvent('keydown', { key: ' ', cancelable: true }));
      for (let i = 0; i < 100 && !(said.isConnected && Number(getComputedStyle(said).opacity) < 1); i++) await new Promise(requestAnimationFrame);
      return said.isConnected;
    })()`);
    assert.ok(fades);
    await page.until(`!${video}.paused && !document.querySelector('.status-pill')`);
    await page.close();
  });

  it('goes on from where a key seeks under a drag of the bar, and stops there when its hour comes under one', async () => {
    const page = await open('player&episode');
    const video = `document.querySelector('video')`;
    await page.until(`${video}?.currentTime > 0`);
    const { left, width, y } = await page.run<Record<string, number>>(`(({ left, width, top, height }) => ({ left, width, y: top + height / 2 }))(document.querySelector('.scrubber').getBoundingClientRect())`);
    const mouse = (type: string, at: number) => page.send('Input.dispatchMouseEvent', { type, x: left + width * at, y, button: 'left', buttons: 1, clickCount: 1 });
    const grab = async () => {
      await mouse('mousePressed', 0.25);
      await mouse('mouseMoved', 0.4);
      await page.until(`${video}.paused && !!document.querySelector('.preview')`);
    };
    await grab();
    await page.press('l');
    await page.until(`!${video}.paused && !document.querySelector('.preview')`);
    await mouse('mouseReleased', 0.4);
    await sleep(200);
    assert.equal(await page.run(`${video}.paused`), false);

    await page.run(`const real = window.setTimeout; window.setTimeout = (f, ms, ...rest) => ms === 1_800_000 ? ((window.stop = f), 0) : real(f, ms, ...rest)`);
    await page.run(`document.querySelector('[data-opens="sleep"]').click()`);
    await page.until(`!!document.querySelector('dialog[open]')`);
    await page.run(`[...document.querySelectorAll('dialog[open] .option')].find((o) => o.innerText.trim() === '30 min').click()`);
    await page.until(`!document.querySelector('dialog[open]')`);
    await grab();
    await page.run(`stop()`);
    await mouse('mouseReleased', 0.4);
    await page.until(`!document.querySelector('.preview')`);
    await sleep(200);
    assert.deepEqual(await page.run(`[${video}.paused, document.querySelector('.status-pill')?.textContent.trim()]`), [true, 'Stopped by your timer']);
    await page.close();
  });

  it('chooses what is heard and read, keeps the choice for the title, and subtitles the foreign passages of a film without', async () => {
    const page = await open('player&episode');
    await page.until(`document.activeElement?.classList.contains('scrubber') && document.querySelector('video').readyState >= 2`);
    await page.run(`subtitled()`);
    const modes = `[...document.querySelector('video').textTracks].map((t) => t.mode)`;
    await page.until(`document.querySelector('video').textTracks[1]?.mode === 'showing'`);
    assert.deepEqual(await page.run(modes), ['disabled', 'showing'], 'the full subtitles, not the forced ones');
    assert.deepEqual(await page.run(`document.querySelector('video').audioTracks.map((t) => t.enabled)`), [false, true, false], 'the language remembered plays');
    const choose = async (...names: string[]) => {
      await page.run(`document.querySelector('[data-opens=language]').click()`);
      await page.until(`!!document.querySelector('dialog[open]')`);
      for (const name of names) await page.run(`[...document.querySelectorAll('dialog[open] .option')].findLast((o) => o.innerText.trim() === ${JSON.stringify(name)}).click()`);
    };
    await choose();
    assert.deepEqual(await page.run(lines), ['Spoken Language', '*English, original version', 'English, commentary', 'French', 'Subtitles', 'None', '*French', 'Display']);
    await page.press('Escape');
    const told = served['/api/language'] ?? 0;
    await choose('None');
    await reached('/api/language', told + 1);
    assert.deepEqual(posted.findLast((p) => p.path === '/api/language')?.body, { title_id: 1, subtitle: 'off' });
    assert.deepEqual(await page.run(modes), ['disabled', 'disabled'], 'no foreign passages in the language heard');
    await page.run(`document.querySelector('[data-opens=language]').click()`);
    await page.until(`!!document.querySelector('dialog[open]')`);
    await page.run(`[...document.querySelectorAll('dialog[open] .option')].find((o) => o.innerText.trim() === 'French').click()`);
    assert.deepEqual(await page.run(modes), ['showing', 'disabled'], 'the foreign passages of a dub');
    await choose('Display');
    await page.until(`document.querySelector('dialog[open]')?.innerText.includes('Subtitle Size')`);
    assert.deepEqual(await page.run(`${lines}.filter((l) => l.startsWith('*'))`), ['*Medium', '*Outline', '*0.0 s', '*Fit']);
    await page.press('Escape');
    await page.until(`!document.querySelector('dialog[open]')`);
    assert.ok(await page.run(`document.activeElement.matches('[data-opens=language]')`), 'the remote is back on what opened it');
    await page.close();
  });

  const add = (label: string, language: string) => `document.querySelector('video').addTextTrack('subtitles', '${label}', '${language}').mode = 'disabled'`;
  const showing = `[...document.querySelector('video').textTracks].filter((t) => t.mode === 'showing').map((t) => t.label).join()`;
  const loaded = `document.activeElement?.classList.contains('scrubber') && document.querySelector('video').readyState >= 2`;

  for (const [label, language] of [['Full', 'fr'], ['Full SDH', 'fr'], ['Canadian', 'fr'], ['Styled', 'fr'], ['Unlabelled', '']]) {
    it(`brings the ${label} subtitles chosen back on the next episode`, async () => {
      const tracks = [['Full', 'fr'], ['Full SDH', 'fr'], ['Canadian', 'fr'], ['Styled', 'fr'], ['Unlabelled', '']];
      const before = posted.length;
      const kept = () => posted.slice(before).filter((p) => p.path === '/api/language').map((p) => (p.body as { subtitle: string }).subtitle);
      const page = await open('player&episode&read=off');
      await page.until(loaded);
      for (const track of tracks) await page.run(add(track[0], track[1]));
      let presses = 0;
      for (; presses < tracks.length && (await page.run(showing)) !== label; presses++) await page.press('c');
      assert.equal(await page.run(showing), label);
      for (let i = 0; i < 40 && kept().length < presses; i++) await sleep(50);
      assert.equal(kept().length, presses);
      await page.close();
      const next = await open(`player&episode&read=${encodeURIComponent(kept().at(-1)!)}`);
      await next.until(loaded);
      for (const track of tracks) await next.run(add(track[0], track[1]));
      await sleep(200);
      assert.equal(await next.run(showing), label, JSON.stringify(kept()));
      await next.close();
    });
  }

  it('leaves the foreign passages for the full subtitles when these come later', async () => {
    const page = await open('player&episode');
    await page.until(loaded);
    await page.run(add('Forced', 'fr'));
    await page.until(`${showing} === 'Forced'`);
    await page.run(add('Full', 'fr'));
    await page.until(`${showing} === 'Full'`);
    await page.close();
  });

  it('sends a language the host did not take again with the next report', async () => {
    const page = await open('player&episode');
    await page.until(loaded);
    await page.run(add('English', 'en'));
    const before = posted.length;
    chunks['/api/language'] = true;
    const asked = served['/api/language'] ?? 0;
    await page.press('c');
    for (let i = 0; i < 40 && (served['/api/language'] ?? 0) === asked; i++) await sleep(50);
    delete chunks['/api/language'];
    const saved = () => posted.slice(before).filter((p) => p.path === '/api/language').map((p) => p.body);
    assert.deepEqual(saved(), []);
    await page.run(`document.querySelector('video').pause()`);
    for (let i = 0; i < 40 && saved().length === 0; i++) await sleep(50);
    assert.deepEqual(saved(), [{ title_id: 1, subtitle: 'en' }]);
    await page.run(`document.querySelector('video').dispatchEvent(new Event('pause'))`);
    await sleep(200);
    assert.equal(saved().length, 1, 'once taken, no more');
    await page.close();
  });

  it('keeps how the subtitles look in the host, where a page has no storage of its own', async () => {
    queued = true;
    playerPrefs = { subtitleSize: 'large', subtitleStyle: 'glass' };
    const page = await open('app');
    // what a page of the application's own process answers
    await page.run(`Object.defineProperty(window, 'localStorage', { get() { throw new DOMException('Access is denied for this document.', 'SecurityError'); } })`);
    const play = `document.querySelector('main > div:not([hidden]) .detail-screen .actions button')`;
    const look = `[...document.querySelector('video').classList].filter((c) => c.startsWith('sub-')).join(' ')`;
    await page.until(`!!document.querySelector('.row-band .card')`);
    await page.run(`document.querySelector('.row-band .card').click()`);
    await page.until(`!!${play}`);
    await page.run(`${play}.click()`);
    await page.until(`document.querySelector('video')?.readyState >= 1`);
    assert.equal(await page.run(look), 'sub-size-large sub-style-glass');
    await page.run(add('English', 'en'));
    await page.run(`document.querySelector('[data-opens=language]').click()`);
    const option = (name: string) => `[...document.querySelectorAll('dialog[open] .option')].find((o) => o.innerText.trim() === '${name}')`;
    await page.until(`!!${option('Display')}`);
    await page.run(`${option('Display')}.click()`);
    await page.until(`!!${option('Small')}`);
    await page.run(`${option('Small')}.click()`);
    assert.equal(await page.run(look), 'sub-size-small sub-style-glass');
    for (let i = 0; i < 40 && posted.at(-1)?.path !== '/api/prefs'; i++) await sleep(50);
    const kept = { subtitleSize: 'small', subtitleStyle: 'glass', zoomMode: 'fit', playbackSpeed: 1, figures: false };
    assert.deepEqual(posted.findLast((p) => p.path === '/api/prefs')?.body, { player: kept });
    for (let i = 0; i < 5 && (await page.run<boolean>(`!!document.querySelector('.scrubber')`)); i++) {
      await page.press('Escape');
      await sleep(200);
    }
    await page.run(`${play}.click()`);
    await page.until(`document.querySelector('video')?.readyState >= 1`);
    assert.equal(await page.run(look), 'sub-size-small sub-style-glass', 'the next film looks the same');
    await page.close();
  });

  // the credits of an episode, the film held still so the test says when it ends
  const atCredits = async (options = '') => {
    const page = await open(`player&episode${options}`);
    await page.until(`document.querySelector('video')?.readyState >= 2`);
    await page.run(`(() => { const v = document.querySelector('video'); v.pause(); v.currentTime = 70; })()`);
    await page.until(`document.activeElement?.matches('.next .yes')`);
    return page;
  };
  const end = `document.querySelector('video').dispatchEvent(new Event('ended'))`;

  it('starts the next episode on its own before the usual hour, from the end of its credits or past them', async () => {
    eveningEnd = Math.floor(Date.now() / 1000) + 3 * 3600;
    let page = await atCredits();
    assert.match(await page.run(`document.querySelector('.next').innerText`), /One More\?[^]*Season 1, episode 3[^]*before your usual bedtime[^]*starts by itself/);
    await page.press('ArrowRight');
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), "That's It for Tonight");
    const at = (secs: number) => page.run(`new Promise((done) => { const v = document.querySelector('video'); v.addEventListener('timeupdate', () => done(played), { once: true }); v.currentTime = ${secs}; })`);
    assert.deepEqual(await at(79), []);
    assert.deepEqual(await at(80), [3], 'ten seconds after the question');
    assert.deepEqual(await at(81), [3], 'asked for once');
    await page.close();

    page = await atCredits();
    const grows = await page.run<number[]>(`(async () => {
      dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', cancelable: true }));
      for (let i = 0; i < 5; i++) await new Promise(requestAnimationFrame);
      const [words, still, film] = ['.next .words', '.next .still', 'video'].map((c) => getComputedStyle(document.querySelector(c)));
      return [Number(words.opacity), Number(still.opacity), new DOMMatrix(film.transform).a];
    })()`);
    assert.ok(grows[0] < grows[1] && grows[1] < 1 && grows[2] > 0.25, `the film grows over what fades: ${grows}`);
    await page.until(`!document.querySelector('.next')`);
    assert.ok(await page.run(`document.activeElement.classList.contains('scrubber')`), 'the credits have the screen, the remote its bar');
    await page.run(`Object.assign(document.querySelector('video'), { muted: true }).play()`);
    await page.run(`document.querySelector('.skip-pill').click()`);
    await page.until(`played.length > 0`);
    assert.deepEqual(await page.run(`[played, !!document.querySelector('.next')]`), [[3], false], 'credits skipped go on');
    await page.close();
  });

  it('offers the next episode over the picture of its series, or its own where nothing is to be hidden', async () => {
    for (const [shown, picture] of [['', /\/backdrop\/1$/], ['&spoilers', /\/still\/3$/]] as const) {
      const page = await atCredits(shown);
      await page.until(`document.querySelector('.next .still img').naturalWidth > 0`);
      assert.match(await page.run(`document.querySelector('.next .still img').src`), picture);
      await page.close();
    }
  });

  it('waits for a yes past the usual hour, and stops on a no', async () => {
    eveningEnd = Math.floor(Date.now() / 1000) - 600;
    const page = await atCredits();
    assert.match(await page.run(`document.querySelector('.next').innerText`), /past your usual bedtime[^]*waits for your yes/);
    await page.press('ArrowUp');
    await page.until(`!document.querySelector('.next')`);
    await page.run(end);
    await page.until(`document.activeElement?.matches('.next .yes')`);
    await page.run(end);
    await sleep(200);
    assert.deepEqual(await page.run(`[played.length, !!document.querySelector('.next')]`), [0, true]);
    await page.press('ArrowRight');
    await page.press('Enter');
    assert.deepEqual(await page.run(`[played.length, exits]`), [0, 1]);
    await page.close();
  });

  it('gives the remote to the skip button once the controls are hidden, then back to the bar', async () => {
    const page = await open('player&clip&intro');
    await page.until(`document.activeElement?.classList.contains('scrubber')`);
    await page.run(`Object.assign(document.querySelector('video'), { muted: true }).play()`);
    await page.until(`document.querySelector('video').currentTime > 0`);
    await page.run(`document.querySelector('video').playbackRate = 0.1`);
    const foot = `innerHeight - document.querySelector('.skip-pill').getBoundingClientRect().bottom`;
    assert.ok((await page.run<number>(foot)) > 200, 'over the controls');
    await page.until(`!!document.querySelector('.hud.hidden') && document.activeElement.matches('.skip-pill')`);
    await page.until(`Math.abs(${foot} - 64) < 2`);
    await page.press('Enter');
    await page.until(`document.querySelector('video').currentTime >= 2 && !document.querySelector('.skip-pill')`);
    await page.until(`document.activeElement.matches('input[type="range"]')`);
    await page.close();
  });

  const pickKind = (name: string) => `[...document.querySelectorAll('.kinds .chip')].find((c) => c.textContent.trim() === '${name}').click()`;
  const submitField = (value: string) => `(() => {
    const f = document.querySelector('.field');
    f.value = '${value}';
    f.dispatchEvent(new Event('input', { bubbles: true }));
    return new Promise(requestAnimationFrame).then(() => document.querySelector('.setting-card [type="submit"]').click());
  })()`;

  it('opens Settings on the add form while there is no source, and leaves once the first is in', async () => {
    sources.sources = [];
    const page = await open('settings&empty');
    await page.until(`document.activeElement?.textContent.trim() === 'Connect a Plex Account'`);
    await page.run(answered);
    await page.run(pickKind('Local Files'));
    await page.run(submitField('/films'));
    await page.until(`window.landed === 'home'`);
    assert.deepEqual(posted.at(-1), { path: '/api/sources/local', body: { root: '/films', scan: true } });
    await page.close();
  });

  const tabs = `[...document.querySelectorAll('.bar .tab')].map((t) => t.textContent.trim())`;
  const liveAsked = () => Object.entries(served).filter(([path]) => /^\/api\/live|\/(Live\w+|ChannelLogo)\.svelte|liveWords/.test(path)).reduce((sum, [, n]) => sum + n, 0);

  const typed = (words: string) => `(() => { const q = document.querySelector('.query'); q.value = '${words}'; q.dispatchEvent(new Event('input', { bubbles: true })); })()`;

  it('knows nothing of live television without a playlist', async () => {
    playerPrefs = {};
    const before = liveAsked();
    const page = await open('app');
    await page.until(`!!document.querySelector('.row-band .card')`);
    await page.until(`performance.getEntriesByType('resource').some((r) => r.name.includes('/PlayerScreen.svelte'))`);
    await page.run(`document.querySelector('.bar .tab:last-child').click()`);
    await page.until(`!!document.querySelector('.source .state')`);
    assert.equal(await page.run(`document.querySelectorAll('.source:not(.door)').length`), 1);
    await page.run(`document.querySelectorAll('.bar .tab')[1].click()`);
    await page.until(`!!document.querySelector('.query')`);
    await page.run(typed('channel'));
    await page.until(`document.querySelectorAll('.found .card').length === 4`);
    await sleep(300);
    assert.deepEqual(await page.run(tabs), ['Home', 'Explore', 'Settings']);
    assert.equal(liveAsked(), before, 'nothing of it is asked for');
    await page.close();
  });

  it('adds a playlist once its address holds one, opens its tab, and takes it away with it', async () => {
    playerPrefs = {};
    const page = await open('app');
    await page.until(`!!document.querySelector('.row-band .card')`);
    await page.run(`document.querySelector('.bar .tab:last-child').click()`);
    await page.until(`!!document.querySelector('[data-opens="add"]')`);
    await page.run(`document.querySelector('[data-opens="add"]').click()`);
    await page.run(pickKind('Live TV'));
    for (const [address, words] of [
      ['unreachable', 'This address does not answer. Check it, then try again.'],
      ['empty', 'This address holds no channels. Enter that of an M3U playlist.'],
    ]) {
      await page.run(submitField(`https://tv.example.com/${address}.m3u`));
      await page.until(`document.querySelector('.setting-card [role="alert"]')?.textContent === '${words}'`);
    }
    assert.deepEqual(await page.run(tabs), ['Home', 'Explore', 'Settings'], 'nothing is kept');
    await page.run(submitField('https://tv.example.com/list.m3u'));
    await page.until(`document.querySelector('.bar [aria-current="page"]')?.textContent.trim() === 'Live'`);
    assert.deepEqual(posted.at(-1), { path: '/api/live/list', body: { address: 'https://tv.example.com/list.m3u' } });
    assert.deepEqual(await page.run(tabs), ['Home', 'Live', 'Explore', 'Settings']);

    await page.run(`document.querySelector('.bar .tab:last-child').click()`);
    await page.until(`!!document.querySelector('[data-opens="live"]')`);
    const row = `[...document.querySelectorAll('[data-opens="live"] .words > *')].map((w) => w.textContent.trim())`;
    assert.deepEqual(await page.run(row), ['tv.example.com', 'Live TV', 'Program guide up to date', '30 channels']);
    await page.run(`document.querySelector('[data-opens="live"]').click()`);
    const remove = `[...document.querySelectorAll('.actions .btn')].at(-1)`;
    await page.until(`document.activeElement === ${remove}`);
    await page.press('Enter');
    assert.equal(await page.run(`${remove}.textContent.trim()`), 'Press again to remove');
    assert.ok(playlist, 'one press removes nothing');
    await page.press('Enter');
    await page.until(`!document.querySelector('[data-opens="live"]') && !!document.querySelector('[data-opens="add"]')`);
    assert.equal(playlist, null);
    assert.deepEqual(await page.run(tabs), ['Home', 'Explore', 'Settings']);
    await page.close();
  });

  it('says how the guide goes, and that the playlist did not answer', async () => {
    playerPrefs = {};
    playlist = { ...kept, guide: 'loading', error: 'tv.example.com' };
    const guide = Promise.withResolvers<void>();
    chunks['/api/live'] = guide.promise;
    const page = await open('app');
    await page.until(`document.querySelectorAll('.bar .tab').length === 4`);
    await page.run(`document.querySelector('.bar .tab:last-child').click()`);
    const state = `document.querySelector('[data-opens="live"] .end')?.firstElementChild.textContent`;
    await page.until(`${state} === 'The program guide is on its way'`);
    assert.equal(await page.run(`document.querySelector('[data-opens="live"] .err-inline').textContent`), 'The playlist could not be read the last time.');
    playlist = { ...kept, guide: 'failed' };
    guide.resolve();
    await page.until(`${state} === 'The program guide does not answer'`);
    await page.close();
  });

  it('opens on the channels when there is no source, and on the home as soon as there is one', async () => {
    playerPrefs = {};
    playlist = kept;
    const shown = `document.querySelector('.bar [aria-current="page"]')?.textContent.trim()`;
    sources.sources = [];
    const alone = await open('app');
    await alone.until(`${shown} === 'Live'`);
    await alone.close();
    sources.sources = shownSources;
    const both = await open('app');
    await both.until(`document.querySelectorAll('.bar .tab').length === 4`);
    await both.until(`performance.getEntriesByType('resource').some((r) => r.name.includes('/LivePlayer.svelte'))`);
    assert.equal(await both.run(shown), 'Home');
    await both.close();
  });

  // a television's app on a channel opened from its card
  const channelOn = `document.querySelector('main').hidden && document.querySelector('video')?.currentTime > 0`;
  async function openChannel(read?: Promise<void>) {
    playerPrefs = {};
    playlist = kept;
    const page = await open('app&remote');
    await page.until(`document.querySelectorAll('.bar .tab').length === 4`);
    await page.run(`document.querySelectorAll('.bar .tab')[1].click()`);
    await page.until(`!!document.querySelector('.card')`);
    await page.run(`document.querySelector('[data-channel="c1"]').focus()`);
    if (read) chunks['/api/live'] = read;
    await page.press('Enter');
    await page.until(channelOn);
    return page;
  }

  const onCard = `document.activeElement.matches('.card') && document.activeElement.dataset.channel`;
  const hero = `document.querySelector('.hero h1')?.textContent`;
  const leaveChannel = async (page: Awaited<ReturnType<typeof open>>) => {
    for (let i = 0; i < 4 && (await page.run(`document.querySelector('main').hidden`)); i++) await page.press('Escape');
  };
  // a press read in the frame after it, before what it starts is over
  const pressed = (key: string) => `(document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: '${key}', bubbles: true, cancelable: true })), new Promise(requestAnimationFrame))`;
  const bands = `[...document.querySelectorAll('.rows h2')].map((h) => h.textContent.trim())`;
  const band = (n: number) => `[...document.querySelectorAll('.rows section')[${n}].querySelectorAll('.card')].map((c) => c.dataset.channel)`;
  const putAside = (page: Awaited<ReturnType<typeof open>>, on: boolean) => page.run(`Object.defineProperty(document, 'hidden', { value: ${on}, configurable: true }), document.dispatchEvent(new Event('visibilitychange'))`);

  /** The live screen alone, its page and its host at that hour of the day when one is given. */
  async function openChannels(query = '', hour?: string) {
    playlist ??= kept;
    const page = await (hour ? openAt(`live${query}`, hour) : open(`live${query}`));
    await page.until(`!!document.querySelector('.live-screen nav')`);
    return page;
  }

  /** A screen, its page and its host at that hour of the day. */
  async function openAt(screen: string, hour: string) {
    const [h, m] = hour.split(':').map(Number);
    shift = new Date().setHours(h, m, 0, 0) - Date.now();
    const page = await open(screen);
    await page.send('Page.enable');
    await page.send('Page.addScriptToEvaluateOnNewDocument', { source: `{ const Real = Date; const now = () => Real.now() + ${shift}; window.Date = class extends Real { constructor(...a) { a.length ? super(...a) : super(now()); } static now() { return now(); } }; }` });
    await page.run(`void (window.old = true, location.reload())`);
    await page.until(`!window.old && !!document.querySelector('.bar')`);
    return page;
  }

  /** The guide of the live screen, the remote on the channel watched last. */
  async function openGuide(query = '&remote', hour?: string) {
    const page = await openChannels(query, hour);
    await page.run(`document.querySelectorAll('.live-screen nav button')[1].click()`);
    await page.until(`!!document.querySelector('.line')`);
    if (query.includes('remote')) await page.run(`document.querySelector('.list [aria-current]').focus()`);
    return page;
  }
  const onRow = `document.activeElement.closest('.line')?.querySelector('.number').textContent`;
  const cell = `document.activeElement.querySelector('strong')?.textContent`;
  const hours = `[...document.querySelectorAll('.hours > *')].map((h) => h.textContent).filter(Boolean)`;

  // a playlist as long as they come, a favourite and a guide on one channel in two
  const long = (count: number) =>
    Array.from({ length: count }, (_, i) => ({ ...channels()[i % 2 ? 3 : 0], id: `c${i}`, number: i + 1, name: `Channel ${i + 1}`, group: `Group ${Math.floor(i / 100)}`, favourite: i === 0, logo: false }));

  it('tells of the channel under the remote over the cards of those kept, its logo clear of its bar', async () => {
    const page = await openChannels('&remote', '20:32');
    await page.until(`${onCard} === 'c0' && document.querySelector('.summary')?.textContent === 'What Programme 1 is about.'`);
    await page.until(`${bands}.join() === 'My Channels,Tonight'`);
    assert.deepEqual(await page.run(band(0)), ['c0', 'c1', 'c2']);
    assert.deepEqual(await page.run(`[...document.querySelectorAll('.hero .who span:not(:has(img))')].map((e) => e.textContent.trim())`), ['1', 'Channel 1']);
    assert.match(await page.run(`document.querySelector('.hero .time').textContent.replace(/\\s+/g, ' ').trim()`), /^8:00 PM 9:00 PM$/);
    const box = (at: string) => page.run<{ top: number; bottom: number }>(`(({ top, bottom }) => ({ top, bottom }))(document.querySelector('${at}').getBoundingClientRect())`);
    assert.ok((await box('.hero .disc')).bottom + 8 < (await box('.hero h1')).top, 'over the title');
    assert.ok((await box('[data-channel="c1"] .disc')).bottom + 8 < (await box('[data-channel="c1"] .bar')).top, 'over the bar of its card');
    assert.ok((await box('.rows section:last-child .card')).bottom <= 1020, 'both rows on the screen');
    // a logo as tall as it is wide stays in its disc
    await page.until(`document.querySelector('.hero .disc img')?.naturalHeight === 160`);
    assert.ok(await page.run(`document.querySelector('.hero .disc img').offsetHeight < document.querySelector('.hero .disc').offsetHeight`));
    // without a picture the channel stands in its own colour, its name for a programme it tells none of
    assert.equal(await page.run(`!!document.querySelector('[data-channel="c0"] .face')`), true);
    await page.until(`getComputedStyle(document.querySelector('[data-channel="c0"] .picture')).backgroundColor !== 'rgb(46, 49, 58)'`);
    await page.press('ArrowRight');
    assert.equal(await page.run(hero), 'Programme 2');
    await page.press('ArrowUp');
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'Featured', 'the tabs are over them');
    await page.press('ArrowDown');
    const under = await page.run(onCard);
    await page.press('Enter');
    assert.deepEqual(await page.run(`watched`), [under]);
    await page.close();
  });

  it('leaves the picture and the glow behind the words to the channel rested on, and fades out a picture none replaces', async () => {
    const page = await openChannels('&remote');
    await page.until(`${onCard} === 'c0'`);
    const glow = `document.querySelector('.behind').style.getPropertyValue('--own')`;
    await page.until(`${glow} !== ''`);
    const own = await page.run(glow);
    // the next channel has no logo, so no colour of its own
    await page.press('ArrowRight');
    assert.deepEqual(await page.run(`[${hero}, ${glow}]`), ['Programme 2', own], 'as it was while the remote moves');
    await page.until(`${glow} === '' && getComputedStyle(document.querySelector('.behind img')).opacity === '1'`);
    await page.press('ArrowRight');
    await page.until(`!!document.querySelector('.behind img:not(.in)')`);
    await page.press('ArrowLeft');
    await page.until(`document.querySelectorAll('.behind img').length === 1 && getComputedStyle(document.querySelector('.behind img.in')).opacity === '1'`);
    await page.run(`void addEventListener('transitionend', (e) => (window.faded ||= e.target.matches('.behind img:not(.in)')), true)`);
    await page.press('ArrowRight');
    await page.until(`!document.querySelector('.behind img')`);
    assert.equal(await page.run(`window.faded`), true, 'it leaves in its fade');
    await page.close();
  });

  // six channels of one name, the second with a film on, and what is on them next
  const harbour = () => channels().slice(0, 6).map((c, i) => ({ ...c, name: `Harbour ${i + 1}`, now: i === 1 ? { ...c.now!, title: 'Harbour Lights' } : c.now, next: i === 0 ? { ...c.next!, title: 'Harbour Tales' } : c.next }));
  const hits = (n: number) => `[...document.querySelectorAll('.hits section')[${n}].querySelectorAll('.card')].map((c) => [...c.querySelectorAll('small, strong, .name')].map((w) => w.textContent).join(', '))`;

  it('searches the programmes and the channels with the titles, over them, and plays what is pressed', async () => {
    playlist = kept;
    const page = await openAt('search&live&remote', '20:32');
    assert.equal(await page.run(`document.querySelector('.query').placeholder`), 'A program, a movie or a channel');
    lineup = harbour();
    await page.run(typed('harbour'));
    await page.until(`document.querySelectorAll('.hits .card').length === 6`);
    assert.deepEqual(await page.run(`[...document.querySelectorAll('.found h2')].map((h) => h.textContent)`), ['On Now and Tonight', 'Channels', 'Titles', 'With Ann Example']);
    assert.deepEqual(await page.run(hits(0)), ['Harbour 2 · Movie, Harbour Lights, Live', 'Harbour 1, Harbour Tales, Tonight at 9:00 PM']);
    assert.deepEqual(await page.run(hits(1)), ['Harbour 1', 'Harbour 2', 'Harbour 3', 'Harbour 4']);
    assert.equal(await page.run(`document.querySelectorAll('.hits .bar').length`), 1, 'how far what is on is');
    // down from the keys, then across to the channels
    await page.run(`document.querySelector('.key').focus()`);
    await page.press('ArrowDown');
    await page.press('Enter');
    await page.press('ArrowRight');
    await page.press('Enter');
    assert.deepEqual(await page.run(`watched`), ['c1', 'c0']);
    await page.run(`document.querySelector('.hits .chip').focus()`);
    await page.press('Enter');
    assert.equal(await page.run<string[]>(hits(1)).then((all) => all.length), 6);
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'Harbour 4', 'the remote stays by those it asked for');
    await page.run(typed('h'));
    await page.until(`!document.querySelector('.hits')`);
    await page.run(`localStorage.clear()`);
    await page.close();
  });

  it('leaves the title under the remote where it is as live television answers late, and drops what is no longer asked', async () => {
    playlist = kept;
    lineup = harbour();
    const page = await open('search&live&remote');
    const answer = Promise.withResolvers<void>();
    chunks['/api/live/find'] = answer.promise;
    await page.run(typed('harbour'));
    await page.until(`document.querySelectorAll('.found .card').length === 4`);
    await page.run(`document.querySelector('.found .card').focus({ preventScroll: true })`);
    const top = `document.activeElement.getBoundingClientRect().top`;
    const before = await page.run<number>(top);
    answer.resolve();
    await page.until(`!!document.querySelector('.hits')`);
    await page.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
    assert.ok(Math.abs((await page.run<number>(top)) - before) <= 1, 'the title has not moved');
    await page.press('ArrowUp');
    assert.ok(await page.run(`document.activeElement.matches('.hits .card')`), 'they are over it');

    const left = Promise.withResolvers<void>();
    chunks['/api/live/find'] = left.promise;
    const asked = served['/api/live/find'];
    await page.run(typed('harbour 1'));
    for (let i = 0; i < 40 && served['/api/live/find'] === asked; i++) await sleep(50);
    delete chunks['/api/live/find'];
    await page.run(typed('nowhere'));
    await page.until(`!document.querySelector('.hits')`);
    left.resolve();
    await sleep(200);
    assert.equal(await page.run(`!!document.querySelector('.hits')`), false);
    await page.close();
  });

  it('comes back to the channel found once it is left, which does not go on behind the search', async () => {
    playerPrefs = {};
    playlist = kept;
    lineup = harbour();
    const page = await open('app&remote');
    await page.until(`document.querySelectorAll('.bar .tab').length === 4`);
    await page.run(`document.querySelectorAll('.bar .tab')[2].click()`);
    await page.until(`!!document.querySelector('.key')`);
    await page.run(typed('harbour'));
    await page.until(`!!document.querySelector('.hits')`);
    await page.run(`document.querySelectorAll('.hits section')[1].querySelectorAll('.card')[2].focus()`);
    await page.press('Enter');
    await page.until(channelOn);
    for (let i = 0; i < 4 && (await page.run(`document.querySelector('main').hidden`)); i++) {
      await page.press('Escape');
      await sleep(300);
    }
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'Harbour 3');
    await page.until(`!document.querySelector('video')`);
    await page.run(`localStorage.clear()`);
    await page.close();
  });

  it('opens the guide on a programme to come found by its name, and goes back to the search', async () => {
    playerPrefs = {};
    playlist = kept;
    const page = await open('app&remote');
    await page.until(`document.querySelectorAll('.bar .tab').length === 4`);
    await page.run(`document.querySelectorAll('.bar .tab')[2].click()`);
    await page.until(`!!document.querySelector('.key')`);
    await page.run(typed('programme 2, the'));
    await page.until(`!!document.querySelector('.hits .card')`);
    const from = posted.length;
    await page.run(`document.querySelector('.hits .card').focus()`);
    await page.press('Enter');
    await page.until(`document.activeElement.matches('.cell') && document.activeElement.textContent.includes('Programme 2, the Next One')`);
    assert.ok(!posted.slice(from).some(({ path, body }) => path.endsWith('/play') && !(body as { preview: boolean }).preview), 'nothing takes the screen');
    await page.press('Escape');
    await page.until(`document.activeElement.matches('.hits .card')`);
    await page.run(`localStorage.clear()`);
    await page.close();
  });

  it('asks again for the picture of a programme that did not come', async () => {
    lineup = channels().map((c) => ({ ...c, now: c.now && { ...c.now, picture: true } }));
    const picture = `/api/artwork/programme/c0/${lineup[0].now!.start}`;
    chunks[picture] = true;
    const page = await openChannels('&remote');
    const card = `document.querySelector('.rows .card')`;
    await page.until(`!!${card}?.querySelector('.face')`);
    delete chunks[picture];
    await page.until(`${card}.querySelector('img')?.src.endsWith('${picture}')`);
    await page.close();
  });

  it('asks again for a logo that did not come, once a while has gone and its row is drawn again', async () => {
    logosAway = true;
    const page = await openGuide();
    const disc = `[...document.querySelectorAll('.line')].find((l) => l.querySelector('.number').textContent === '6')?.querySelector('.disc')`;
    await page.until(`${disc}?.textContent.trim() === 'C6'`);
    logosAway = false;
    await page.run(`(() => { const now = Date.now; Date.now = () => now() + 61_000; })()`);
    await page.run(`document.querySelector('.scroller').scrollTo(0, 9e5)`);
    await page.until(`!${disc}`);
    await page.run(`document.querySelector('.scroller').scrollTo(0, 0)`);
    await page.until(`${disc}?.querySelector('img')?.naturalHeight > 0`);
    await page.close();
  });

  it('proposes what is on with a picture when no channel is kept, and the evening while it is to come', async () => {
    shift = new Date().setHours(20, 32, 0, 0) - Date.now();
    lineup = channels().map((c) => ({ ...c, favourite: false }));
    const page = await openChannels('&remote', '20:32');
    await page.until(`document.querySelectorAll('.rows section').length === 2`);
    assert.deepEqual(await page.run(bands), ['On Now', 'Tonight']);
    const first = await page.run<string[]>(band(0));
    assert.deepEqual([first.length, first.slice(0, 3)], [12, ['c1', 'c5', 'c7']], 'those with a picture first');
    assert.deepEqual((await page.run<string[]>(band(1))).slice(0, 3), ['c1', 'c5', 'c7'], 'the same channels tonight');
    // the next programme of the one under the remote has no picture
    lineup = lineup!.map((c) => ({ ...c, now: c.id === 'c1' ? { ...c.now!, title: 'No Picture', picture: false } : c.now }));
    await page.run(`watching(true)`);
    await page.run(`watching(false)`);
    await page.until(`${hero} === 'No Picture'`);
    assert.deepEqual([await page.run(band(0)), await page.run(onCard)], [first, 'c1'], 'nothing moves under the remote');
    assert.equal(await page.run(`document.querySelectorAll('.rows section')[1].querySelectorAll('.card').length`), 12);
    assert.match(await page.run(`document.querySelectorAll('.rows section')[1].querySelector('.hour').textContent`), /^9:00 PM$/);
    // one to come opens the guide on it
    await page.press('ArrowDown');
    await page.until(`${hero} === 'Programme 2, the Next One'`);
    await page.press('Enter');
    await page.until(`document.activeElement.matches('.cell') && ${cell} === 'Programme 2, the Next One'`);
    assert.deepEqual(await page.run(`watched`), []);
    await page.close();
    lineup = null;
    const late = await openChannels('&remote', '23:40');
    await late.until(`${onCard} === 'c0'`);
    await sleep(300);
    assert.deepEqual(await late.run(bands), ['My Channels'], 'nothing is left of it');
    await late.close();
  });

  it('keeps a channel, or keeps it no more, while Select is held on its card, and says so', async () => {
    const page = await openChannels('&remote');
    await page.until(`${onCard} === 'c0'`);
    await page.press('ArrowRight');
    await page.press('Enter', 700);
    await page.until(`document.querySelector('.status-pill')?.textContent.trim() === 'Channel 2: removed from My Channels'`);
    await page.until(`${band(0)}.join() === 'c0,c2'`);
    assert.deepEqual(posted.at(-1), { path: '/api/live/c1/favourite', body: { on: false } });
    assert.equal(await page.run(`document.activeElement.matches('.card')`), true, 'the remote goes to the card beside');
    assert.deepEqual(await page.run(`watched`), [], 'a press held opens nothing');
    await page.close();
  });

  it('walks the programmes of the guide by the hour, and moves its hours on past its edge', async () => {
    const from = guideAsks.length;
    const page = await openGuide('&remote', '20:32');
    assert.deepEqual(await page.run(hours), ['9:00 PM', '9:30 PM', '10:00 PM', '8:32 PM'], 'the time over the hour it is close to');
    await page.until(`document.querySelectorAll('.line')[0].querySelectorAll('.cell').length === 3`);
    assert.equal(await page.run(cell), 'Programme 1');
    assert.deepEqual(await page.run(`[...document.querySelectorAll('.line .number:has(svg)')].map((n) => n.textContent)`), ['1', '2', '3'], 'the channels kept are marked');
    // an hour is half of the two drawn, and the one begun before them is cut
    const wide = await page.run<number[]>(`(() => { const all = document.querySelector('.cells').offsetWidth; return [...document.querySelectorAll('.line')[0].querySelectorAll('.cell')].map((c) => Math.round((100 * c.offsetWidth) / all)); })()`);
    assert.deepEqual(wide.map((w) => Math.round(w / 5) * 5), [25, 50, 25]);
    await page.press('ArrowLeft');
    assert.equal(await page.run(cell), 'Programme 1', 'nothing is behind the time');
    await page.press('ArrowRight');
    assert.equal(await page.run(cell), 'Programme 1, the Next One');
    await page.press('ArrowDown');
    assert.deepEqual(await page.run(`[${onRow}, ${cell}]`), ['2', 'Programme 2, the Next One'], 'at the same hour');
    await page.press('ArrowDown');
    await page.press('ArrowDown');
    assert.deepEqual(await page.run(`[${onRow}, document.activeElement.textContent.includes('No program guide for this channel')]`), ['4', true]);
    await page.press('ArrowUp');
    await page.until(`document.querySelectorAll('.line')[2].querySelectorAll('.cell').length === 3`);
    assert.deepEqual(await page.run(`[${onRow}, ${cell}]`), ['3', 'Programme 3, the Next One']);
    await page.run(`(() => {
      window.glides = [];
      const { animate } = Element.prototype;
      Element.prototype.animate = function (frames, how) { glides.push([this, frames[0].transform]); return animate.call(this, frames, how); };
    })()`);
    await page.press('ArrowRight');
    assert.equal(await page.run(`glides.length`), 0, 'nothing moves within the hours drawn');
    await page.press('ArrowRight');
    assert.equal(await page.run(cell), 'Programme 3 at 23');
    const glided = `(() => { const all = glides.splice(0); const { top, bottom } = document.querySelector('.scroller').getBoundingClientRect(); const seen = [...document.querySelectorAll('.cells')].filter((c) => c.getBoundingClientRect().bottom >= top && c.getBoundingClientRect().top <= bottom); return [all[0]?.[0].matches('.hours'), all.length === seen.length + 1, [...new Set(all.map(([, by]) => by))].join()]; })()`;
    assert.deepEqual(await page.run(glided), [true, true, 'translateX(1.75rem)'], 'the hours and the rows seen come from the side of the time');
    await page.until(`(({ left, right }) => left > 0 && right <= innerWidth)(document.activeElement.getBoundingClientRect())`);
    assert.equal(await page.run(`${hours}[0]`), '10:00 PM');
    await page.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] });
    for (let i = 0; i < 5; i++) await page.press('ArrowLeft');
    assert.deepEqual(await page.run(`[${cell}, ${hours}.length]`), ['Programme 3', 4], 'and back to the time');
    assert.equal(await page.run(`glides.length`), 0, 'still where motion is reduced');
    await page.press('Enter');
    assert.deepEqual(await page.run(`watched`), ['c2']);
    // each channel is asked for once while its hours are held
    const asked = guideAsks.slice(from).filter((a) => a.to - a.from > 7200).flatMap((a) => a.ids);
    assert.equal(new Set(asked).size, asked.length);
    await page.close();
  });

  it('filters the guide by genre in the order of the numbers, and proposes none that is empty', async () => {
    const page = await openGuide();
    const chips = `[...document.querySelectorAll('.chips .chip')].map((c) => c.textContent.trim())`;
    assert.deepEqual(await page.run(chips), ['All', 'Movies', 'Sports']);
    for (let i = 0; i < 6 && !(await page.run(`document.activeElement.matches('.chip')`)); i++) await page.press('ArrowUp');
    await page.press('ArrowRight');
    await page.press('Enter');
    const numbers = `[...document.querySelectorAll('.line .number')].map((n) => Number(n.textContent))`;
    // the group of Films, and what is a film now in the others
    await page.until(`${numbers}.join() === '2,7,9,10,11,12,13,14,15,16,17,22,27'`);
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'Movies');
    await page.press('ArrowDown');
    assert.equal(await page.run(onRow), '2');
    await page.close();
  });

  it('opens the guide on the channel watched last, and follows the player to where it was left', async () => {
    lastChannel = 'c20';
    const page = await openGuide();
    assert.equal(await page.run(onRow), '21');
    await page.press('ArrowDown');
    await page.until(`document.querySelector('.hero h1').textContent === 'Programme 22' && document.querySelector('.summary').textContent === 'What Programme 22 is about.'`);
    await page.press('Enter');
    assert.deepEqual(await page.run(`watched`), ['c21']);
    await page.run(`watching(true)`);
    lastChannel = 'c6';
    await page.run(`watching(false)`);
    await page.until(`${onRow} === '7'`);
    const box = await page.run<{ top: number; bottom: number }>(`(({ top, bottom }) => ({ top, bottom }))(document.activeElement.getBoundingClientRect())`);
    assert.ok(box.top >= 400 && box.bottom <= 1080, `under the hours: ${box.top} to ${box.bottom}`);
    // to one the genre chosen leaves out
    await page.run(`document.querySelectorAll('.chips .chip')[1].click()`);
    await page.run(`watching(true)`);
    lastChannel = 'c3';
    await page.run(`watching(false)`);
    await page.until(`${onRow} === '4'`);
    await page.close();
  });

  it('stands on a row of the guide whose only programme has ended', async () => {
    shift = new Date().setHours(20, 15, 0, 0) - Date.now();
    lineup = channels().map((c) => (c.id === 'c5' ? { ...c, now: { ...c.now!, stop: c.now!.start + 600 }, next: null as never } : c));
    lastChannel = 'c4';
    const page = await openGuide('&remote', '20:15');
    await page.press('ArrowDown');
    assert.deepEqual(await page.run(`[${onRow}, ${cell}, getComputedStyle(document.activeElement).opacity]`), ['6', 'Programme 6', '1']);
    await page.press('ArrowDown');
    assert.equal(await page.run(onRow), '7');
    await page.close();
  });

  it('has the hours of the guide on the half hours of where it is', async () => {
    const page = await openChannels('&remote');
    await page.send('Emulation.setTimezoneOverride', { timezoneId: 'Asia/Kathmandu' });
    await page.run(`void (window.old = true, location.reload())`);
    await page.until(`!window.old && !!document.querySelector('.live-screen nav')`);
    await page.run(`document.querySelectorAll('.live-screen nav button')[1].click()`);
    await page.until(`!!document.querySelector('.guide .hours')`);
    for (const hour of await page.run<string[]>(`[...document.querySelectorAll('.guide > .hours > span')].map((h) => h.textContent)`)) assert.match(hour, /:[03]0 /);
    await page.close();
  });

  it('draws no hours and tells of no programme on a playlist without a guide', async () => {
    playlist = { ...kept, guide: 'none' };
    lineup = channels().map((c) => ({ ...c, favourite: false, now: null, next: null }));
    const page = await openChannels('&remote');
    await page.until(`${onCard} === 'c0'`);
    assert.deepEqual(await page.run(bands), ['Channels']);
    await page.run(`document.querySelectorAll('.live-screen nav button')[1].click()`);
    await page.until(`!!document.querySelector('.cell')`);
    assert.deepEqual(await page.run(`[!!document.querySelector('.guide .hours'), document.querySelector('.cell').textContent.trim()]`), [false, 'Channel 1']);
    await page.close();
  });

  const box = (at: string) => `document.querySelector('${at}').getBoundingClientRect()`;
  const sized = (page: Awaited<ReturnType<typeof open>>, width: number, height: number) => page.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });

  it('keeps the words of the live screen clear of its bar and its tabs, whatever their length and the screen', async () => {
    lineup = channels().map((c) => ({ ...c, favourite: c.id === 'c4', now: c.now && { ...c.now, title: 'A Title Long Enough for Two Whole Lines of Its Card' } }));
    const page = await openChannels('&lang=fr');
    await page.until(`!!document.querySelector('.hero .name') && document.querySelectorAll('.live-screen nav button').length === 2`);
    for (const [width, height] of [[1920, 1080], [1194, 834], [844, 390]]) {
      await sized(page, width, height);
      for (const tab of [0, 1]) {
        if (tab && height === 390) continue;
        await page.run(`document.querySelectorAll('.live-screen nav button')[${tab}].click()`);
        await page.until(`innerWidth === ${width} && !!document.querySelector('${tab ? '.guide' : '.rows'}')`);
        if (tab) await page.run(`document.querySelectorAll('.cell')[12]?.focus()`);
        await sleep(100);
        const at = `${width}x${height}, tab ${tab}`;
        assert.ok(await page.run(`${box('.hero .name')}.right <= Math.min(${box('.live-screen nav .tab')}.left, ${box('.bar .tab')}.left)`), `the name: ${at}`);
        assert.ok(await page.run(`${box('.hero .disc')}.top >= 0`), `the logo: ${at}`);
        assert.ok(await page.run(`${box('.hero h1')}.top >= ${box('.live-screen nav .tab')}.bottom || ${box('.hero h1')}.right <= ${box('.live-screen nav .tab')}.left`), `the title: ${at}`);
      }
      if (height === 390) continue;
      await page.run(`document.querySelectorAll('.live-screen nav button')[0].click()`);
      await page.until(`!!document.querySelector('.card .face')`);
      assert.ok(await page.run(`${box('.card .face')}.bottom <= ${box('.card .title')}.top`), 'a logo stands over the title of its card');
    }
    await page.close();
  });

  it('lists the channels plainly on a phone, a star at the end of each', async () => {
    playlist = kept;
    const page = await open('live');
    await page.send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: false });
    await page.until(`!!document.querySelector('.live-screen nav')`);
    await page.run(`document.querySelectorAll('.live-screen nav button')[1].click()`);
    await page.until(`document.querySelectorAll('.list .keep').length > 5`);
    assert.equal(await page.run(`!!document.querySelector('.hero, .hours, .cell')`), false);
    assert.deepEqual(await page.run(`[...document.querySelector('.row .words').children].map((e) => e.textContent.trim())`), ['Channel 1', 'Programme 1', '', 'Next: Programme 1, the Next One']);
    // the long name is cut in its row, which is no wider for it
    assert.ok(await page.run(`document.documentElement.scrollWidth === innerWidth`));
    const place = `document.querySelectorAll('.list .line')[6].getBoundingClientRect().top`;
    const top = await page.run<number>(place);
    await page.run(`document.querySelectorAll('.list .keep')[6].click()`);
    await page.until(`document.querySelectorAll('.list .keep')[6].getAttribute('aria-label') === 'Remove from My Channels'`);
    assert.equal(await page.run(place), top, 'nothing moved under the finger');
    await page.run(`document.querySelectorAll('.list .row')[6].click()`);
    assert.deepEqual(await page.run(`watched`), ['c6']);
    await page.close();
  });

  it('fills the guide in place when it comes late, and says until then that it is on its way', async () => {
    playlist = { ...kept, guide: 'loading' };
    const guide = Promise.withResolvers<void>();
    guideRead = guide.promise;
    lineup = channels().map((c) => ({ ...c, now: null, next: null }));
    lastChannel = 'c5';
    const page = await openGuide();
    assert.equal(await page.run(onRow), '6');
    const places = `JSON.stringify([...document.querySelectorAll('.list .line')].map((r) => r.getBoundingClientRect().top))`;
    const before = await page.run<string>(places);
    assert.equal(await page.run(`document.querySelector('.hero .time').textContent`), 'The program guide is on its way');
    playlist = { ...kept };
    lineup = null;
    guide.resolve();
    await page.until(`${cell} === 'Programme 6' && document.querySelector('.summary')?.textContent === 'What Programme 6 is about.'`);
    assert.equal(await page.run(places), before, 'nothing moved');
    await page.close();
  });

  it('asks again for the hours it was still waiting for as the guide came', async () => {
    playlist = { ...kept, guide: 'loading' };
    const [guide, hoursRead] = [Promise.withResolvers<void>(), Promise.withResolvers<void>()];
    guideRead = guide.promise;
    lineup = channels().map((c) => ({ ...c, now: null, next: null }));
    chunks['/api/live/guide'] = hoursRead.promise;
    const from = guideAsks.length;
    const page = await openGuide();
    playlist = { ...kept };
    lineup = null;
    guide.resolve();
    await page.until(`${cell} === 'Programme 1'`);
    hoursRead.resolve();
    const asked = () => guideAsks.slice(from).filter((a) => a.to - a.from > 7200 && a.ids.includes('c0')).length;
    for (let i = 0; i < 40 && asked() < 2; i++) await sleep(50);
    assert.equal(asked(), 2);
    await page.close();
  });

  it('reads the list again once a programme ends, and on no other minute', async () => {
    playlist = kept;
    const page = await open('live&remote');
    // a minute lasts a tenth of a second, or a second as it ends
    await page.send('Page.enable');
    await page.send('Page.addScriptToEvaluateOnNewDocument', { source: `{ const real = window.setTimeout; window.minutes = 0; window.setTimeout = (f, ms, ...a) => (ms > 1000 && window.minutes++, real(f, ms > 1000 ? ms / 600 : ms, ...a)); }` });
    await page.run(`void location.reload()`);
    await page.until(`window.minutes > 0 && document.querySelectorAll('.card').length > 0`);
    let read = served['/api/live'];
    await page.until(`window.minutes > 20`);
    assert.equal(served['/api/live'], read, 'the minutes only move the bars');
    await putAside(page, true);
    await putAside(page, false);
    await sleep(200);
    assert.equal(served['/api/live'], read, 'nor does a glance away');
    // ten minutes away: nothing goes by, and it is all as it should be once shown again
    const bars = `[...document.querySelectorAll('.card .bar span')].map((b) => b.style.width).join()`;
    const drawn = await page.run(bars);
    await putAside(page, true);
    await page.run(`(() => { const now = Date.now; Date.now = () => now() + 600_000; })()`);
    await sleep(300);
    assert.equal(await page.run(bars), drawn);
    assert.equal(served['/api/live'], read);
    await putAside(page, false);
    for (let i = 0; i < 40 && served['/api/live'] === read; i++) await sleep(50);
    assert.equal(served['/api/live'], read + 1);
    assert.notEqual(await page.run(bars), drawn);
    liveUntil = 1;
    await page.run(`window.watching(true)`);
    await page.run(`window.watching(false)`);
    read = served['/api/live'];
    for (let i = 0; i < 100 && served['/api/live'] < read + 3; i++) await sleep(50);
    assert.ok(served['/api/live'] >= read + 3, 'past its end it is asked for at each minute');
    await page.close();
  });

  it('holds 20,000 channels in a few rows of the guide, and an arrow or a page of them in no time', async (t) => {
    lineup = long(20_000);
    lastChannel = 'c12345';
    const from = guideAsks.length;
    const page = await openGuide();
    assert.equal(await page.run(onRow), '12346');
    const box = await page.run<number>(`document.activeElement.getBoundingClientRect().top`);
    assert.ok(box > 400 && box < 1080, 'gone to at once');
    assert.ok((await page.run<number>(`document.querySelectorAll('.list .line').length`)) < 50);
    // the work of an arrow, its rows drawn: from the key to the next task
    const arrows = await page.run<number[]>(`(async () => {
      const took = [];
      for (let i = 0; i < 40; i++) {
        const from = performance.now();
        document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true, cancelable: true }));
        await null;
        document.body.offsetHeight;
        took.push(performance.now() - from);
        await new Promise(requestAnimationFrame);
      }
      return took.sort((a, b) => a - b);
    })()`);
    assert.equal(await page.run(onRow), '12386', 'no arrow is lost');
    t.diagnostic(`an arrow: ${arrows[20].toFixed(2)} ms, ${arrows[39].toFixed(2)} ms at most; ${await page.run(`document.querySelectorAll('.list .line').length`)} rows`);
    assert.ok(arrows[20] < 8, `${arrows[20]} ms`);
    await page.press('PageDown');
    const down = Number(await page.run<string>(onRow));
    assert.ok(down > 12_388 && down < 12_400, `a page further: ${down}`);
    await page.press('PageUp');
    assert.equal(await page.run(onRow), '12386');
    await page.until(`!!document.activeElement.closest('.line').querySelector('.cell')`);
    await sleep(300);
    for (const { ids } of guideAsks.slice(from)) assert.ok(ids.length <= 60);
    await page.close();
  });

  const plays = (from: number) => posted.slice(from).filter((p) => p.path.endsWith('/play')).map((p) => [p.path.split('/')[3], (p.body as { preview?: boolean }).preview ?? false]);
  // the channel going on behind the live screen, muted and seen
  const previews = (session: string) => `(() => { const [v, more] = document.querySelectorAll('.player-root:not(.full).seen video'); return !more && v?.src.endsWith('session=${session}') && v.muted && !v.paused && v.currentTime > 0; })()`;

  it('has the channel rested on go on behind the screen, and lifts it over it without starting it again', async () => {
    playerPrefs = {};
    playlist = kept;
    sources.sources = [];
    const from = posted.length;
    const page = await open('app&remote');
    await page.until(`${onCard} === 'c0'`);
    await page.press('ArrowRight');
    await page.until(previews('c1'));
    assert.deepEqual(plays(from), [['c1', true]], 'none for a card passed by');
    assert.equal(await page.run(`document.querySelector('main').hidden`), false);
    // the next one: one session at a time
    await page.until(`getComputedStyle(document.querySelector('.behind img')).opacity === '1'`);
    const left = `${pressed('ArrowRight')}.then(() => [document.querySelectorAll('.behind img').length, document.querySelector('.player-root')?.inert])`;
    assert.deepEqual(await page.run(left), [0, true], 'the channel left fades, not over its old picture');
    await page.until(`!document.querySelector('video')`);
    await page.until(previews('c2'));
    assert.deepEqual(stopped(from), ['c1']);
    assert.equal(lastChannel, null, 'a preview is not watched');
    await page.run(`(() => { window.first = document.querySelector('video'); first.addEventListener('emptied', () => (window.emptied = true)); })()`);
    await page.press('Enter');
    await page.until(`document.querySelector('main').hidden`);
    assert.deepEqual(await page.run(`[document.querySelector('video') === first, first.muted, first.paused, !!window.emptied]`), [true, false, false, false]);
    for (let i = 0; i < 40 && lastChannel !== 'c2'; i++) await sleep(50);
    assert.equal(lastChannel, 'c2');
    // left again, it goes on behind the same card, over what stands behind the words
    await page.run(`new MutationObserver(() => {
      const fades = (at) => document.querySelector(at).getAnimations().some((a) => a.animationName === 'appear');
      window.back = ['.level', '.live-screen', '.behind', '.hero', '.rows'].filter(fades).join();
    }).observe(document.querySelector('main'), { attributeFilter: ['hidden'] })`);
    await page.until(`getComputedStyle(document.querySelector('main')).display === 'none'`);
    for (let i = 0; i < 3 && (await page.run(`document.querySelector('main').hidden`)); i++) await page.press('Escape');
    await page.until(`${onCard} === 'c2' && ${previews('c2')}`);
    assert.equal(await page.run(`back`), '.hero,.rows', 'the words alone fade in');
    assert.deepEqual(await page.run(`[document.querySelector('video') === first, !!window.emptied]`), [true, false]);
    // zapped away: the one left goes on, and is the one told of
    await page.press(' ');
    await page.until(`document.querySelector('main').hidden`);
    assert.equal(await page.run(`first.paused`), false, 'the press that opened it is no pause');
    await page.press('ArrowDown');
    await page.until(`document.querySelectorAll('video').length === 1 && document.querySelector('video').src.endsWith('session=c3')`);
    for (let i = 0; i < 3 && (await page.run(`document.querySelector('main').hidden`)); i++) await page.press('Escape');
    await page.until(previews('c3'));
    await sleep(1300);
    assert.ok(await page.run(previews('c3')));
    assert.deepEqual(await page.run(`[${hero}, ${onRow}]`), ['Channel 4', '4'], 'without a card, it is in the guide');
    // the tab left, it is stopped as every one before it, once
    await page.run(`document.querySelectorAll('.bar .tab')[3].click()`);
    await page.until(`!document.querySelector('video')`);
    for (let i = 0; i < 40 && stopped(from).length < sessions.size; i++) await sleep(50);
    assert.deepEqual(stopped(from).sort(), [...sessions].sort());
    await page.close();
  });

  /** Closes a page with a preview on, its session stopped first. */
  const closePreview = async (page: Awaited<ReturnType<typeof open>>, from: number) => {
    await putAside(page, true);
    for (let i = 0; i < 40 && stopped(from).length < sessions.size; i++) await sleep(50);
    assert.deepEqual(stopped(from).sort(), [...sessions].sort());
    await page.close();
  };

  it('takes the remote to the channel the player was left on, the one watched before it too', async () => {
    playerPrefs = {};
    playlist = kept;
    sources.sources = [];
    lastChannel = 'c2';
    const from = posted.length;
    const page = await openAt('app&remote', '20:32');
    await page.until(`${onCard} === 'c2'`);
    await page.press('ArrowLeft');
    await page.press('Enter');
    await page.until(channelOn);
    await page.press('ArrowDown');
    await page.until(`document.querySelectorAll('video').length === 1 && document.querySelector('video').src.endsWith('session=c2')`);
    await leaveChannel(page);
    await page.until(`${onCard} === 'c2' && ${previews('c2')}`);
    // one whose only card is that of its evening
    await page.until(`${band(1)}.includes('c5')`);
    await page.press('Enter');
    await page.until(channelOn);
    for (let i = 0; i < 3; i++) await page.press('ArrowDown');
    await page.until(`document.querySelectorAll('video').length === 1 && document.querySelector('video').src.endsWith('session=c5')`);
    await leaveChannel(page);
    await page.until(`${onRow} === '6' && ${cell} === 'Programme 6' && ${hero} === 'Programme 6' && ${previews('c5')}`);
    await closePreview(page, from);
  });

  it('leaves the preview on when the channel rested on before it is refused late', async () => {
    playerPrefs = {};
    playlist = kept;
    sources.sources = [];
    const from = posted.length;
    const page = await open('app&remote');
    await page.until(`${onCard} === 'c0'`);
    chunks['/api/live/c1/play'] = -4000;
    const before = served['/api/live/c1/play'] ?? 0;
    await page.press('ArrowRight');
    for (let i = 0; i < 60 && (served['/api/live/c1/play'] ?? 0) === before; i++) await sleep(50);
    await page.press('ArrowRight');
    await page.until(previews('c2'));
    await page.until(`performance.getEntriesByType('resource').some((r) => r.name.endsWith('/c1/play') && r.responseEnd)`);
    await sleep(200);
    assert.ok(await page.run(previews('c2')));
    await closePreview(page, from);
  });

  it('ends a preview while the page is put aside, and after five minutes without a press, and says nothing of one that fails', async () => {
    playerPrefs = {};
    playlist = kept;
    sources.sources = [];
    chunks['/api/live/c1/play'] = true;
    const from = posted.length;
    const page = await open('app&remote');
    await page.until(previews('c0'));
    await putAside(page, true);
    await page.until(`!document.querySelector('video')`);
    await putAside(page, false);
    await page.until(previews('c0.1'));
    // one that fails leaves the picture of its programme
    const before = served['/api/live/c1/play'] ?? 0;
    await page.press('ArrowRight');
    for (let i = 0; i < 60 && (served['/api/live/c1/play'] ?? 0) === before; i++) await sleep(50);
    await page.until(`!document.querySelector('.player-root')`);
    assert.deepEqual(await page.run(`[!!document.querySelector('.toast'), ${hero}]`), [false, 'Programme 2']);
    // five minutes last three seconds
    await page.run(`(() => { const real = setTimeout; window.setTimeout = (f, ms, ...rest) => real(f, ms === 300000 ? 3000 : ms, ...rest); })()`);
    await page.press('ArrowRight');
    await page.until(previews('c2'));
    await page.until(`!document.querySelector('video')`);
    await sleep(1500);
    assert.equal(await page.run(`!!document.querySelector('video')`), false, 'it is not opened again by itself');
    // the remote moved by what is drawn, as a programme ends
    await page.run(`document.querySelector('[data-channel="c0"]').focus()`);
    await sleep(1500);
    assert.equal(await page.run(`!!document.querySelector('video')`), false, 'nor for a card it was put on without a press');
    await page.press('ArrowRight');
    await page.press('ArrowRight');
    await page.until(previews('c2.3'));
    await page.until(`!document.querySelector('video')`);
    for (let i = 0; i < 40 && stopped(from).length < sessions.size; i++) await sleep(50);
    assert.deepEqual(stopped(from).sort(), [...sessions].sort());
    await page.close();
  });

  it('gives a finger or a mouse the picture alone', async () => {
    const page = await openChannels();
    await page.until(`!!document.querySelector('.card')`);
    await page.run(`document.querySelector('.card').focus()`);
    await sleep(1300);
    assert.deepEqual(await page.run(`behind.filter(Boolean)`), []);
    await page.close();
  });

  it('lands back on the card a channel was opened from, and keeps its page when Settings are asked for from the menu', async () => {
    const page = await openChannel();
    await page.run(`location.hash = '#settings'`);
    await page.until(`location.hash === ''`);
    await sleep(300);
    assert.ok(await page.run(channelOn), 'the channel keeps the screen');
    for (let i = 0; i < 4 && (await page.run(`document.querySelector('main').hidden`)); i++) {
      await page.press('Escape');
      await sleep(300);
    }
    await page.until(`!document.querySelector('main').hidden && ${onCard} === 'c1'`);
    assert.equal(await page.run(`document.querySelector('.bar [aria-current="page"]').textContent.trim()`), 'Live');
    await page.close();
  });

  it('leaves a channel for a film pressed on the Top Shelf, its session ended', async () => {
    stream = '/tests/browser/clip.webm';
    const page = await openChannel();
    const before = posted.length;
    shelfAsks = { title_id: 30, play: true };
    await page.run(`void lexisAsked()`);
    await page.until(`!!document.querySelector('.scrubber')`);
    assert.deepEqual(stopped(before), ['c1']);
    assert.deepEqual(posted.slice(before).map((p) => p.path).filter((p) => /stop|play$/.test(p)), ['/api/stop', '/api/play'], 'before the film asks for its own');
    await page.close();
  });

  it('shows a Plex code to scan and to type, and opens its page where the host has a browser', async () => {
    sources.sources = [];
    const link = `[...document.querySelectorAll('.setting-card .btn')].find((b) => b.textContent.trim() === 'Connect a Plex Account')`;
    const opener = `[...document.querySelectorAll('.setting-card .btn')].find((b) => b.textContent.trim() === 'Open plex.tv')`;
    const tv = await open('settings&empty');
    await tv.until(`!!${link}`);
    await tv.run(`${link}.click()`);
    await tv.until(`document.querySelector('.plex-code')?.textContent === 'ABCD'`);
    assert.equal(await tv.run(`document.querySelector('.qr').getAttribute('viewBox')`), '-4 -4 33 33');
    const [side, height] = await tv.run<number[]>(`(({ width, height }) => [width, height])(document.querySelector('.qr').getBoundingClientRect())`);
    assert.ok(side > 300 && side === height, `${side} by ${height}`);
    assert.equal(await tv.run(`!!${opener}`), false);
    await tv.close();

    const mac = await open('settings&empty&browser');
    await mac.until(`!!${link}`);
    await mac.run(`${link}.click()`);
    await mac.until(`!!${opener}`);
    await mac.run(`${opener}.click()`);
    for (let i = 0; i < 100 && posted.at(-1)?.path !== '/api/open'; i++) await sleep(20);
    assert.deepEqual(posted.at(-1), { path: '/api/open', body: { page: 'https://plex.tv/link/?pin=ABCD' } });
    await mac.close();
  });

  it('closes a level of Settings on back, the remote on what opened it', async () => {
    const page = await open('settings');
    await page.until(`!!document.querySelector('.source .state')`);
    const title = `document.querySelector('h1').textContent`;
    const sources = `document.activeElement.dataset.opens`;
    await page.run(`document.querySelector('.source').click()`);
    assert.equal(await page.run(title), 'Films');
    await page.press('Escape');
    assert.equal(await page.run(title), 'Settings');
    assert.equal(await page.run(sources), 'a');
    await page.run(`document.querySelector('.door').click()`);
    assert.equal(await page.run(title), 'Advanced');
    await page.run(`document.querySelector('input').focus()`);
    await page.press('Escape');
    assert.equal(await page.run(sources), 'advanced', 'back from a field too');
    assert.equal(await page.run(`window.backs`), 0, 'back closed the level, not the screen');
    await page.close();
  });

  it('has the sources in Settings from the first, and comes back to a row clear of the overscan inset', async () => {
    playerPrefs = {};
    const read = Promise.withResolvers<void>();
    chunks['/api/sources'] = read.promise;
    const page = await open('app&remote');
    await page.until(`!!document.querySelector('[data-lane="0"] .card')`);
    await page.run(`[...document.querySelectorAll('.bar .tab')].at(-1).click()`);
    await page.until(`!!document.querySelector('.settings-screen .setting')`);
    const stands = `document.querySelector('.setting-card').getBoundingClientRect().top`;
    const top = await page.run(stands);
    assert.ok(await page.run(`!!document.querySelector('.source:not(.door)')`));
    read.resolve();
    await sleep(200);
    assert.equal(await page.run(stands), top, 'nothing moves once they are read again');
    await page.send('Emulation.setDeviceMetricsOverride', { width: 1920, height: 900, deviceScaleFactor: 1, mobile: false });
    await page.run(`document.querySelector('.door').focus()`);
    await page.press('Enter');
    await page.until(`document.querySelector('h1').textContent === 'Advanced'`);
    assert.equal(await page.run(`scrollY`), 0, 'a level opens on its head');
    await page.press('Escape');
    await page.until(`document.activeElement.matches('.door')`);
    assert.ok(await page.run(`document.activeElement.getBoundingClientRect().bottom <= innerHeight - 60`));
    await page.close();
  });

  it('keeps a focused source row on its own surface with a white ring', async () => {
    const page = await open('settings');
    await page.until(`!!document.querySelector('.source:not(.door)')`);
    await page.run(`window.rest = getComputedStyle(document.querySelector('.source:not(.door)')).backgroundColor; document.querySelector('.source:not(.door)').focus()`);
    await sleep(200);
    const got = await page.run(`(() => {
      const s = getComputedStyle(document.querySelector('.source:not(.door)'));
      return [s.backgroundColor === window.rest, s.borderTopColor, s.boxShadow, s.transform];
    })()`);
    assert.deepEqual(got, [true, 'rgb(255, 255, 255)', 'rgb(255, 255, 255) 0px 0px 0px 3px inset', 'matrix(1.012, 0, 0, 1.012, 0, 0)']);
    await page.run(`document.querySelector('.segmented .chip').focus()`);
    await sleep(200);
    assert.equal(await page.run(`getComputedStyle(document.querySelector('.segmented .chip')).transform`), 'none', 'a segment fills and does not grow');
    await page.close();
  });

  it('keeps a failed source red under the remote, as under the pointer', async () => {
    sources.sources = [{ ...shownSources[0], last_error: 'the folder is gone' }];
    const page = await open('settings');
    await page.until(`!!document.querySelector('.source.failed')`);
    const colors = `(() => { const s = document.querySelector('.source'); return [s.querySelector('.state'), s.querySelector('.name'), s.querySelector('.muted')].map((e) => e && getComputedStyle(e).color); })()`;
    const rest = await page.run<string[]>(colors);
    await page.run(`document.querySelector('.source').focus()`);
    await sleep(200);
    sources.sources = shownSources;
    assert.deepEqual(await page.run<string[]>(colors), rest);
    assert.equal(rest[0], await page.run(`getComputedStyle(document.querySelector('.source .well')).color`), 'the state says it in the error red');
    await page.close();
  });

  it('offers to follow the system language, first, and shows it chosen', async () => {
    const page = await open('settings&system');
    await page.until(`!!document.querySelector('.segmented')`);
    const chips = `[...document.querySelector('.segmented').querySelectorAll('.chip')]`;
    assert.deepEqual(await page.run(`${chips}.map((c) => c.textContent.trim())`), ['System', 'Français', 'English']);
    assert.equal(await page.run(`document.querySelector('.segmented [aria-current]').textContent.trim()`), 'System');
    await page.run(`${chips}[1].click()`);
    assert.deepEqual(await page.run(`window.picked`), ['fr']);
    await page.close();
  });

  it('offers HDR10 in place of Dolby Vision', async () => {
    const page = await open('settings&system');
    await page.until(`!!document.querySelector('[aria-label="Dolby Vision"] [aria-current]')`);
    await page.run(`document.querySelector('[aria-label="Dolby Vision"] [aria-current]').focus()`);
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'Dolby Vision', 'on by default');
    await page.press('ArrowRight');
    await page.press('Enter');
    for (let i = 0; i < 40 && posted.at(-1)?.path !== '/api/prefs'; i++) await sleep(50);
    assert.deepEqual(posted.at(-1), { path: '/api/prefs', body: { dolby_vision: false } });
    await page.close();
  });

  it('offers to reveal unwatched episodes in Settings', async () => {
    const page = await open('settings&system');
    await page.until(`!!document.querySelector('[aria-label="Avoid Spoilers"] [aria-current]')`);
    await page.run(`document.querySelector('[aria-label="Avoid Spoilers"] [aria-current]').focus()`);
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'Yes', 'on by default');
    await page.press('ArrowRight');
    await page.press('Enter');
    const spoilers = () => posted.findLast((p) => p.path === '/api/prefs' && 'hide_spoilers' in (p.body as object));
    for (let i = 0; i < 40 && !spoilers(); i++) await sleep(50);
    assert.deepEqual(spoilers()?.body, { hide_spoilers: false });
    await page.run(`document.querySelector('.door').click()`);
    await page.until(`document.querySelector('h1').textContent === 'Advanced' && document.activeElement.matches('.segmented [aria-current]')`);
    const engine = `[...document.querySelectorAll('[aria-label="Suggestion engine"] .chip')]`;
    await page.until(`${engine}.length === 2`);
    await page.run(`${engine}[0].click(); ${engine}[1].click()`);
    const asked = () => posted.filter((p) => p.path === '/api/embeddings/download').map((p) => p.body);
    for (let i = 0; i < 40 && !asked().length; i++) await sleep(50);
    assert.deepEqual(asked(), [{ model: 'base' }], 'the engine in use is not started again');
    await page.close();
  });

  it('types from the inline keyboard and groups the hits by why they are hits', async () => {
    const page = await open('search&remote');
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

  it('says whether a title was watched in one word, on a button that keeps its width', async () => {
    const page = await open('detail');
    const button = `document.querySelector('[data-focus-key="detail:watched"]')`;
    const said = `[${button}.innerText.trim(), ${button}.getAttribute('aria-label')]`;
    await page.until(`!!${button}`);
    assert.deepEqual(await page.run(said), ['Unwatched', 'Mark as Watched']);
    const wide = await page.run(`${button}.offsetWidth`);
    await page.run(`${button}.focus()`);
    await page.press('Enter');
    await page.until(`${button}.innerText.trim() === 'Watched'`);
    assert.equal(await page.run(`${button}.offsetWidth`), wide);
    await page.close();
  });

  it('lists the copies of a film in a menu wide enough to tell them apart, its button still lit', async () => {
    const own = detail.detail;
    const media = { video_resolution: '4k', video_codec: 'hevc', dynamic_range: 'dolby_vision', audio_codec: 'truehd', audio_channels: 8, atmos: true, audio_languages: [], subtitle_languages: [] };
    detail.detail = { ...own, versions: [1, 2].map((file_id) => ({ file_id, edition: '', size_bytes: 6e10 / file_id, runtime_secs: 7980, media })) } as never;
    try {
      const page = await open('detail&remote');
      const more = `document.querySelector('[data-focus-key="detail:more"]')`;
      await page.until(`!!${more}`);
      const rest = await page.run(`getComputedStyle(${more}).backgroundColor`);
      await page.run(`${more}.focus()`);
      await page.press('Enter');
      await page.until(`!!document.querySelector('dialog[open]')`);
      const copies = await page.run<string[]>(`[...document.querySelectorAll('dialog[open] .option')].slice(0, 2).map((o) => o.textContent.trim())`);
      assert.equal(copies[0], '4K\u00a0· Dolby Vision\u00a0· Atmos\u00a0· HEVC\u00a0· 60\u00a0GB\u00a0· 2h\u00a013m');
      assert.equal(await page.run(`document.querySelector('dialog[open]').offsetWidth`), 640);
      // the menu hangs from it
      await page.until(`getComputedStyle(${more}).backgroundColor !== ${JSON.stringify(rest)}`);
      await page.close();
    } finally {
      detail.detail = own;
    }
  });

  it('keeps the titles of a letter until the words that follow it are answered', async () => {
    const answer = Promise.withResolvers<void>();
    chunks['/api/search'] = answer.promise;
    const page = await open('search&remote');
    await page.until(`!!document.querySelector('.find-screen .card')`);
    await page.run(`document.querySelector('.key').focus()`);
    await page.press('f');
    await page.until(`document.querySelectorAll('.found .title-grid .card').length === 24`);
    await page.run(`window.grid = document.querySelector('.found .title-grid'); true`);
    await page.press('i');
    await sleep(400);
    assert.ok(await page.run(`grid.isConnected && !document.querySelector('.find-screen').getClientRects().length`));
    answer.resolve();
    await page.until(`!grid.isConnected && document.querySelector('.group-head')?.textContent === 'Titles'`);
    await page.press('Backspace');
    await page.until(`document.querySelectorAll('.found .title-grid .card').length === 24`);
    await page.press('Backspace');
    await page.until(`!document.querySelector('.found .title-grid') && !!document.querySelector('.find-screen').getClientRects().length`);
    await page.close();
  });

  it('draws the trailer, the tone and the saga a title has', async () => {
    const page = await open('detail');
    const rails = `Object.fromEntries([...document.querySelectorAll('.below .row-band')].map((r) => [r.querySelector('h2').textContent, [...r.querySelectorAll('.card')].map((c) => c.getAttribute('aria-label'))]))`;
    await page.until(`document.querySelectorAll('.below .row-band').length === 2`);
    assert.deepEqual(await page.run(rails), {
      'In the Same Saga': ['Film 002', 'Film 003'],
      'More Like This': ['Film 005', 'Film 004'],
    }, 'related leaves out the saga, each title once');
    const tone = `[...document.querySelectorAll('.facts div')].find((f) => f.querySelector('dt').textContent === 'Mood')?.querySelector('dd').textContent`;
    assert.equal(await page.run(tone), 'Gripping, Mind-bending');
    assert.ok(await page.run(`!!document.querySelector('.actions [aria-label="Trailer"]')`), 'a trailer its server lists has its button');
    await page.close();
  });

  // a film opened from the home, the remote on its trailer's button
  const openTrailer = async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.row-band .card')`);
    await page.run(`document.querySelector('.row-band .card').click()`);
    await page.until(`!!document.querySelector('[data-focus-key="detail:trailer"]')`);
    await page.run(`document.querySelector('[data-focus-key="detail:trailer"]').focus()`);
    return page;
  };
  const trailerLeft = `!document.querySelector('.player-root') && document.activeElement.dataset.focusKey === 'detail:trailer'`;
  const trailerVideo = `document.querySelector('.player-root video')`;

  it('plays a trailer as a film, writes nothing of it, and comes back to its button', async () => {
    trailer = '/tests/browser/long.webm';
    const before = posted.length;
    const asked = served['/api/sources/catch-up'] ?? 0;
    const page = await openTrailer();
    await page.press('Enter');
    await page.until(`${trailerVideo}?.currentTime > 0`);
    assert.ok(await page.run(`document.activeElement.matches('.scrubber')`));
    assert.equal(await page.run(`document.querySelector('.player-root .heading > span').textContent`), 'Trailer');
    await page.send('Emulation.setDeviceMetricsOverride', { width: 402, height: 874, deviceScaleFactor: 1, mobile: false });
    await page.until(`document.querySelector('.player-root .heading').textContent.trim() === 'Trailer'`);
    await page.send('Emulation.clearDeviceMetricsOverride');
    await page.until(`document.querySelector('.player-root .heading').textContent.trim() !== 'Trailer'`);
    await page.press('Enter');
    await page.until(`${trailerVideo}.paused`);
    await page.press('ArrowRight');
    await page.until(`${trailerVideo}.currentTime >= 10`);
    await page.press('Enter');
    await page.until(`!${trailerVideo}.paused`);
    // the controls go first
    await page.press('Escape');
    await page.press('Escape');
    await page.until(trailerLeft);
    const sent = () => posted.slice(before).filter((p) => p.path !== '/api/stats/launch');
    await reached('/api/sources/catch-up', asked + 1);
    assert.deepEqual(sent().map((p) => p.path.replace(/\d+$/, '')), ['/api/trailer/', '/api/stop']);
    assert.equal('file_id' in (sent()[1].body as object), false);

    // at its end it leaves by itself
    trailer = '/tests/browser/clip.webm';
    await page.press('Enter');
    await page.until(`${trailerVideo}?.src.includes('clip.webm')`);
    await page.until(trailerLeft);
    assert.equal(await page.run(`!!document.querySelector('[role="alert"]')`), false);
    await page.close();
  });

  it('plays a film left midway from its beginning when asked', async () => {
    const own = detail.detail;
    detail.detail = { ...own, resume_file_id: 10, resume_position_secs: 60, resume_duration_secs: 120 } as never;
    stream = '/tests/browser/long.webm';
    resumeMs = 60_000;
    try {
      const page = await open('app');
      await page.until(`!!document.querySelector('.row-band .card')`);
      await page.run(`document.querySelector('.row-band .card').click()`);
      const more = `document.querySelector('[data-focus-key="detail:more"]')`;
      await page.until(`!!${more}`);
      await page.run(`${more}.click()`);
      const first = `[...document.querySelectorAll('dialog[open] .option')].find((o) => o.textContent.trim() === 'Play from the Beginning')`;
      await page.until(`!!${first}`);
      await page.run(`${first}.click()`);
      await page.until(`${trailerVideo}?.currentTime > 0`);
      assert.ok((await page.run<number>(`${trailerVideo}.currentTime`)) < 30);
      await page.close();
    } finally {
      detail.detail = own;
    }
  });

  it('leaves the screen to a film being opened', async () => {
    trailer = '/tests/browser/long.webm';
    const before = posted.length;
    const page = await openTrailer();
    await page.run(`document.querySelector('.detail-screen .actions button').click(); document.activeElement.click()`);
    await page.until(`!!document.querySelector('.scrubber')`);
    assert.ok(!posted.slice(before).some((p) => p.path.startsWith('/api/trailer/')), 'its session is not replaced');
    await page.close();
  });

  it('says a trailer cannot be played as it says it of a film, and asks for it again', async () => {
    const refused = await openTrailer();
    await refused.press('Enter');
    await refused.until(`document.querySelector('[role="alert"] span')?.textContent === 'This title could not be played. Check that your server or folder is reachable.'`);
    assert.ok(await refused.run(trailerLeft));
    await refused.close();

    trailer = '/media/none.mkv';
    const page = await openTrailer();
    await page.press('Enter');
    await page.until(`document.activeElement.closest('.failure')`);
    trailer = '/tests/browser/long.webm';
    await page.press('Enter');
    await page.until(`${trailerVideo}?.currentTime > 0`);
    await page.close();
  });

  it('waits for the scores being fetched and reads the title again then, never on a timer', async () => {
    landed = false;
    Object.assign(reads, { detail: 0, changes: 0 });
    const page = await open('detail&title=2');
    const score = `document.querySelector('.detail-screen')?.textContent.includes('7.5')`;
    await page.until(score);
    await sleep(2500);
    assert.deepEqual(reads, { detail: 2, changes: 1 }, 'read once more after one held wait, nothing at idle after');
    assert.ok(await page.run(score), 'the score that landed is drawn');
    assert.ok(await page.run(`!document.querySelector('.actions [aria-label="Trailer"]')`), 'a title with no trailer has no button for one');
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

  // An answer the page has had, whatever was sent before it included.
  const answered = `fetch('/api/queue').then((r) => r.text())`;
  const comeBack = `window.dispatchEvent(new Event('focus'))`;
  const reached = async (path: string, n: number) => {
    for (let i = 0; i < 100 && (served[path] ?? 0) < n; i++) await sleep(50);
    assert.equal(served[path], n, path);
  };

  it('asks the host what is new once at a time, and once more for the returns meanwhile', async () => {
    const held = Promise.withResolvers<void>();
    caughtUp = held.promise;
    const page = await open('app');
    await page.until(`!!document.querySelector('.row-band .card')`);
    // read once the page closed before has no request left on its way
    const before = served['/api/sources/catch-up'] ?? 0;
    await page.run(comeBack);
    await reached('/api/sources/catch-up', before + 1);
    for (let i = 0; i < 3; i++) await page.run(comeBack);
    await page.run(answered);
    await reached('/api/sources/catch-up', before + 1);
    held.resolve();
    await reached('/api/sources/catch-up', before + 2);
    await page.run(answered);
    await reached('/api/sources/catch-up', before + 2);
    await page.close();
  });

  it('asks nothing of its own at launch, and waits there for the scan under way alone', async () => {
    playerPrefs = {};
    let asked = served['/api/sources/catch-up'] ?? 0;
    const quiet = await open('app');
    await quiet.until(`!!document.querySelector('.row-band .card')`);
    await quiet.run(`lexisAsked().then(() => ${answered})`);
    assert.equal(served['/api/sources/catch-up'] ?? 0, asked, 'the host has scanned already');
    await quiet.close();

    scanProgress = { sources_total: 1, sources_done: 0, current_source: 'a' };
    const held = Promise.withResolvers<void>();
    caughtUp = held.promise;
    const page = await open('app');
    await page.until(`!!document.querySelector('.row-band .card')`);
    await reached('/api/sources/catch-up', ++asked);
    const upNext = `[...document.querySelectorAll('.lane h2')].some((h) => h.textContent.trim() === 'Up Next')`;
    assert.equal(await page.run(upNext), false);
    queued = true;
    libraryAt = ++hostChanges;
    held.resolve();
    await page.until(upNext);
    await page.close();
  });

  it('asks the host what is new after a film, once its stop is answered', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.row-band .card')`);
    await page.run(`document.querySelector('.row-band .card').click()`);
    const play = `document.querySelector('main > div:not([hidden]) .detail-screen .actions button')`;
    await page.until(`!!${play}`);
    await page.run(`${play}.click()`);
    // a film that cannot be read is left on the first back
    await page.until(`!!document.querySelector('.failure')`);
    const held = Promise.withResolvers<void>();
    chunks['/api/stop'] = held.promise;
    const stops = served['/api/stop'] ?? 0;
    const asked = served['/api/sources/catch-up'] ?? 0;
    await page.press('Escape');
    await page.until(`!document.querySelector('.scrubber')`);
    await reached('/api/stop', stops + 1);
    await page.run(answered);
    assert.equal(served['/api/sources/catch-up'] ?? 0, asked, 'the film still holds the sources');
    held.resolve();
    await reached('/api/sources/catch-up', asked + 1);
    await page.close();
  });

  it('draws the home again on a return only if the library moved, with no blank and the remote on its card', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.row-band .card')`);
    await page.run(`document.querySelector('.row-band .card').focus(); window.card = document.activeElement`);
    await page.until(`document.querySelectorAll('.hero .facts > span').length === 2 && [...document.querySelectorAll('.choice .line')].every((l) => l.textContent)`);
    const home = served['/api/home'];
    let asked = served['/api/sources/catch-up'] ?? 0;
    await page.run(comeBack);
    await reached('/api/sources/catch-up', ++asked);
    await page.run(answered);
    assert.equal(served['/api/home'], home, 'the same library is not read again');

    detailMs = 200;
    const title = served['/api/detail/10'];
    const poster = served['/api/artwork/poster/10'];
    await page.run(`window.blanks = 0; new MutationObserver(() => {
      const whole = document.querySelectorAll('.hero .facts > span').length === 2 && [...document.querySelectorAll('.choice .line')].every((l) => l.textContent);
      if (!whole) window.blanks++;
    }).observe(document.body, { subtree: true, childList: true, characterData: true })`);
    libraryAt = ++hostChanges;
    await page.run(comeBack);
    await reached('/api/home', home + 1);
    await reached('/api/detail/10', title + 1);
    await page.run(`fetch('/api/detail/10').then((r) => r.text())`);
    assert.equal(served['/api/home'], home + 1, 'read once');
    for (let i = 0; i < 100 && served['/api/artwork/poster/10'] === poster; i++) await sleep(50);
    assert.ok(served['/api/artwork/poster/10'] > poster, 'a poster not there yet is asked for again');
    assert.equal(await page.run(`window.blanks`), 0);
    assert.ok(await page.run(`document.activeElement === card`));
    await page.close();
  });

  it('keeps the letterings of the choices as they are when the home is read again', async () => {
    lettered = true;
    const page = await open('app');
    await page.until(`document.querySelectorAll('.choice .logo img.dark').length === 3`);
    const drawn = `[...document.querySelectorAll('.choice .logo')].map((l) => {
      const img = l.querySelector('img');
      return [l.style.getPropertyValue('--ratio'), l.offsetHeight, img.className, getComputedStyle(img).filter].join(' ');
    })`;
    const before = await page.run<string[]>(drawn);
    assert.ok(before.every((l) => l.startsWith('4 ') && l.endsWith('invert(1)')), before.join());
    const [home, title] = [served['/api/home'], served['/api/detail/10']];
    libraryAt = ++hostChanges;
    await page.run(comeBack);
    await reached('/api/home', home + 1);
    await reached('/api/detail/10', title + 1);
    await page.run(answered);
    assert.deepEqual(await page.run(drawn), before);
    await page.close();
  });

  it('counts the ends from the return or the last read, and asks for the choices of another evening', async () => {
    // a series whose next episode lasts an hour
    tonight = eveningOf(card(60));
    playerPrefs = {};
    const page = await open('app');
    const ends = `document.querySelector('.choice .when strong')?.textContent`;
    await page.until(`!!${ends}`);
    const at = await page.run<string>(ends);
    const home = served['/api/home'];
    await page.run(`window.real = Date.now; window.later = (h) => (Date.now = () => real() + h * 3_600_000)`);
    await page.run(`later(3); ${comeBack}`);
    await page.until(`${ends} !== ${JSON.stringify(at)}`);
    await page.run(answered);
    assert.equal(served['/api/home'], home, 'the same evening keeps its choices');

    const back = await page.run<string>(ends);
    homeUntil = Date.now() / 1000 + 12 * 3600;
    libraryAt = ++hostChanges;
    await page.run(`later(6); void lexisAsked()`);
    await reached('/api/home', home + 1);
    await page.until(`${ends} !== ${JSON.stringify(back)}`);

    homeUntil = FAR;
    await page.run(`later(13); ${comeBack}`);
    await reached('/api/home', home + 2);
    await page.run(answered);
    await page.run(comeBack);
    await page.run(answered);
    assert.equal(served['/api/home'], home + 2, 'once for the new evening');

    // left on another tab over the end of the evening
    homeUntil = Date.now() / 1000 + 24 * 3600;
    libraryAt = ++hostChanges;
    await page.run(`void lexisAsked()`);
    await reached('/api/home', home + 3);
    await page.run(answered);
    await page.run(`document.querySelector('nav button:nth-child(2)').click()`);
    await page.until(`!!document.querySelector('.find-screen')`);
    homeUntil = FAR;
    await page.run(`later(25); document.querySelector('nav button').click()`);
    await reached('/api/home', home + 4);
    await page.close();
  });

  it('fills Find after a scan without opening the tab again or reading at idle', async () => {
    scanning = 'find';
    const before = reads.changes;
    const page = await open('app');
    await page.run(`document.querySelector('nav button:nth-child(2)').click()`);
    await page.until(`!!document.querySelector('.find-screen .empty')`);
    const empty = asks.length;
    scanning = 'indexed';
    indexed.resolve();
    await page.until(`!!document.querySelector('.title-grid button.card')`);
    await sleep(350);
    assert.equal(asks.length, empty + 2, 'the first page, then the one under it');
    assert.equal(reads.changes, before + 1);
    await page.close();
  });

  it('drops the scan wakeup after a change of filter', async () => {
    scanning = 'find';
    const page = await open('find');
    await page.until(`!!document.querySelector('.find-screen .empty')`);
    await page.run(`document.querySelectorAll('.word')[1].click()`);
    await page.run(`[...document.querySelectorAll('dialog[open] .option')].find((o) => o.textContent.includes('drama')).click()`);
    await page.until(`document.querySelectorAll('.title-grid [data-focus-key]').length === 3`);
    const count = asks.length;
    scanning = false;
    indexed.resolve();
    await sleep(400);
    assert.equal(asks.length, count);
    assert.deepEqual(await page.run(cards), ['library:movie-1000', 'library:movie-1001', 'library:movie-1002']);
    await page.close();
  });

  it('opens the figures of the proposals from the advanced settings', async () => {
    const page = await open('settings');
    await page.until(`!!document.querySelector('.door')`);
    await page.run(`document.querySelector('.door').click()`);
    assert.equal(await page.run(`document.querySelectorAll('.setting-card').length`), 3);
    await page.run(`document.querySelector('.door').click()`);
    assert.equal(await page.run(`window.stats`), 1);
    await page.close();
  });

  it('leaves the system its search bar where it has one: a field of its size, left down and up', async () => {
    const page = await open('search&remote&bar');
    const field = `document.querySelector('.search-screen input')`;
    await page.until(`!!document.querySelector('.find-screen .card')`);
    await page.run(`${field}.focus()`);
    assert.deepEqual(await page.run(`[${field}.type, ${field}.offsetWidth, ${field}.offsetHeight, !!document.querySelector('.key')]`), ['search', 1920, 320, false]);
    assert.ok(await page.run(`${field}.getBoundingClientRect().top + 60 >= document.querySelector('.bar').getBoundingClientRect().bottom`), 'its words under the bar');
    await page.press('ArrowDown');
    assert.ok(await page.run(`document.activeElement === document.querySelector('.word')`), 'on the sentence');
    await page.press('ArrowUp');
    assert.ok(await page.run(`document.activeElement === ${field}`));
    const drawn = `getComputedStyle(${field}).display`;
    await page.run(`document.body.append(Object.assign(document.createElement('dialog'), { id: 'over' })); over.showModal()`);
    assert.equal(await page.run(drawn), 'none', 'the system draws nothing over a menu');
    await page.run(`over.remove(); ${field}.focus()`);
    assert.notEqual(await page.run(drawn), 'none');
    await page.run(`${field}.value = 'fi'; ${field}.dispatchEvent(new Event('input'))`);
    await page.until(`document.querySelectorAll('.group-head').length === 2`);
    await page.press('ArrowDown');
    assert.ok(await page.run(`document.activeElement === document.querySelector('.found .card')`), 'on the first title found');
    await page.close();
  });

  it('goes back from an empty search field', async () => {
    const page = await open('search&remote');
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
    await page.run(`[...document.querySelectorAll('.bar .tab')].find((t) => t.textContent.includes('Explore')).click()`);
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
    assert.ok(await page.run(`document.activeElement.textContent.includes('Explore')`));
    await page.close();
  });

  // the level shown, over those kept under it
  const level = `document.querySelector('main > div.level:not([hidden])')`;
  const named = (name: string) => `[...${level}.querySelectorAll('.card')].find((c) => c.getAttribute('aria-label') === '${name}')`;
  // the remote on a title's card, then on its page
  const openFrom = async (page: Awaited<ReturnType<typeof open>>, name: string) => {
    await page.until(`!!${named(name)}`);
    await page.run(`${named(name)}.focus()`);
    await page.press('Enter');
    await page.until(`document.activeElement?.dataset.focusKey === 'detail:play'`);
  };
  const act = (key: string) => `${level}.querySelector('[data-focus-key="detail:${key}"]')`;

  it('shows on the home a title put in the list on its page, left at once, the remote back on its card', async () => {
    const page = await open('app');
    chunks['/api/watch'] = 300;
    await openFrom(page, 'Film 051');
    await page.run(`${act('list')}.focus()`);
    await page.press('Enter');
    assert.ok(await page.run(`${act('list')}.matches('.on')`), 'said at once');
    await page.press('Escape');
    await page.until(`document.activeElement === ${named('Film 051')}`);
    // the rows go down one place under it
    const lane = (n: number) => `${level}.querySelector('[data-lane="${n}"]')`;
    await page.until(`${lane(0)}.querySelector('.t-row-title').textContent === 'My List'`);
    await page.until(`document.activeElement?.getAttribute('aria-label') === 'Film 051' && ${lane(3)}.contains(document.activeElement)`);
    await page.until(`(() => { const r = document.activeElement.getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight; })()`);
    await page.close();
  });

  it('takes out of a list the title taken off it, on its page or in its menu, and moves nothing else', async () => {
    rowFilms = films.slice(10, 14);
    for (const f of rowFilms) marks.set(f.id, { in_watchlist: true });
    const page = await open('app');
    await page.until(`!!${level}.querySelector('[data-lane="0"] .see-all')`);
    await page.run(`${level}.querySelector('[data-lane="0"] .see-all').focus()`);
    await page.press('Enter');
    const list = `[...${level}.querySelectorAll('.row-screen .card')]`;
    await page.until(`${list}.length === 4`);
    await page.run(`window.kept = ${list}; window.fewest = 4;
      new MutationObserver(() => (fewest = Math.min(fewest, document.querySelectorAll('.row-screen .card').length))).observe(document.querySelector('.row-screen'), { subtree: true, childList: true }); true`);
    await openFrom(page, 'Film 011');
    await page.run(`${act('list')}.focus()`);
    await page.press('Enter');
    await page.press('Escape');
    await page.until(`${list}.length === 3`);
    assert.equal(await page.run(`document.activeElement.getAttribute('aria-label')`), 'Film 012', 'on the one that took its place');
    assert.ok(await page.run(`${list}.every((c, i) => c === [kept[0], kept[2], kept[3]][i]) && fewest === 3`), 'the others stay, with no blank');

    await page.press('Enter', 700);
    await page.until(`!!document.querySelector('dialog[open]')`);
    await page.run(`[...document.querySelectorAll('dialog[open] .option')].find((o) => o.textContent.trim() === 'In My List').focus()`);
    await page.press('Enter');
    await page.until(`${list}.length === 2 && document.activeElement?.getAttribute('aria-label') === 'Film 013'`);
    await page.press('Escape');
    await page.until(`document.activeElement?.classList.contains('see-all')`);
    await page.until(`${level}.querySelectorAll('[data-lane="0"] .card').length === 2`);
    await page.close();
  });

  it('reads again the pages scrolled to while the list is read again', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.bar .tab')`);
    await page.run(`[...document.querySelectorAll('.bar .tab')].find((t) => t.textContent.includes('Explore')).click()`);
    await page.until(`document.querySelectorAll('.title-grid [data-focus-key]').length >= 24`);
    const held = Promise.withResolvers<void>();
    listRead = held.promise;
    asks.length = 0;
    libraryAt = ++hostChanges;
    await page.run(comeBack);
    for (let i = 0; i < 100 && !asks.length; i++) await sleep(50);
    await page.run(`window.scrollTo(0, 3000)`);
    const inView = `[...document.querySelectorAll('.title-grid .card')].filter((c) => { const r = c.getBoundingClientRect(); return r.bottom > 0 && r.top < innerHeight; }).length`;
    await page.until(`${inView} > 8`);
    held.resolve();
    listRead = Promise.resolve();
    await page.run(answered);
    await sleep(600);
    assert.ok((await page.run<number>(inView)) > 8);
    await page.close();
  });

  it('takes a title just seen out of those not watched yet, and leaves the others where they are', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.bar .tab')`);
    await page.run(`[...document.querySelectorAll('.bar .tab')].find((t) => t.textContent.includes('Explore')).click()`);
    await page.until(`document.querySelectorAll('.word').length > 2`);
    await page.run(`document.querySelectorAll('.word')[2].click()`);
    await page.run(`[...document.querySelectorAll('dialog[open] .option')].find((o) => o.textContent.trim() === 'not watched yet').click()`);
    await page.until(`document.querySelectorAll('.title-grid [data-focus-key]').length >= 24`);
    await page.run(`window.scrollTo(0, 3000)`);
    await page.until(`!!${named('Film 100')} && !!${named('Film 101')}`);
    await page.run(`window.next = ${named('Film 101')}; window.fewest = 1e9; new MutationObserver(() => (fewest = Math.min(fewest, document.querySelectorAll('.title-grid .card').length))).observe(document.querySelector('.title-grid'), { childList: true }); true`);
    await openFrom(page, 'Film 100');
    asks.length = 0;
    await page.run(`${act('watched')}.focus()`);
    await page.press('Enter');
    await page.until(`${act('watched')}.matches('.on')`);
    await page.press('Escape');
    await page.until(`!${named('Film 100')}`);
    await page.until(`document.activeElement === next`);
    assert.ok(await page.run(`next.isConnected && next === ${named('Film 101')} && fewest > 24`), 'the same cards, with no blank');
    assert.equal(await page.run(`document.querySelector('.count').textContent.trim()`), '199 movies in your library');
    assert.equal(asks.filter((a) => a.offset === 0).length, 1, 'read once');
    await page.close();
  });

  it('says of a title what the host holds, whether a write is kept, though its server failed, or refused', async () => {
    const page = await open('app');
    await openFrom(page, 'Film 010');
    // refused once it was said
    chunks['/api/watch'] = -500;
    const read = served['/api/detail/10'];
    await page.run(`${act('list')}.click()`);
    assert.ok(await page.run(`${act('list')}.matches('.on')`), 'said at once');
    await reached('/api/detail/10', read + 1);
    await page.until(`!${act('list')}.matches('.on')`);
    marks.set(10, { watched: true });
    hostChanges++;
    const home = served['/api/home'];
    await page.run(`${act('watched')}.click()`);
    await reached('/api/home', home + 1);
    await page.run(answered);
    assert.ok(await page.run(`${act('watched')}.matches('.on')`));
    await page.close();
  });

  it('ticks Not Tonight only for a title the evening sets aside, which the home no longer proposes', async () => {
    tonight = { ...eveningOf(card(30), card(31, 'gamble'), card(32, 'familiar')), more: films.slice(40, 43), passes_left: 1 };
    const page = await open('app');
    const choice = (id: number) => `document.querySelector('[data-focus-key="home:choice:${id}"]')`;
    const line = `[...document.querySelectorAll('dialog[open] .option')].at(-1)`;
    const refuse = async (id: number) => {
      await page.until(`!!${choice(id)}`);
      await page.run(`${choice(id)}.focus()`);
      await page.press('Enter');
      await page.until(`document.activeElement?.dataset.focusKey === 'detail:play'`);
      await page.run(`${act('more')}.click()`);
      assert.equal(await page.run(`${line}.textContent.trim() + ${line}.ariaChecked`), 'Not Tonightfalse');
      const asked = served['/api/tonight/defer'] ?? 0;
      await page.run(`${line}.click()`);
      await reached('/api/tonight/defer', asked + 1);
      await page.until(`!document.querySelector('dialog[open]')`);
      await page.run(answered);
      await page.run(`${act('more')}.click()`);
      const ticked = await page.run(`${line}.ariaChecked`);
      await page.press('Escape');
      await page.press('Escape');
      return ticked;
    };
    assert.equal(await refuse(31), 'true');
    await page.until(`!${choice(31)}`);
    assert.equal(await refuse(30), 'false', 'no refusal is left');
    assert.ok(await page.run(`!!${choice(30)}`));
    await page.close();
  });

  it('fades in what a page says once it is read, again on the way back to it, and not when it is read again', async () => {
    const page = await open('app');
    await page.until(`!!${named('Film 010')}`);
    await page.run(`${named('Film 010')}.focus()`);
    detailMs = 400;
    // what is seen of an element, through all that holds it
    await page.run(`window.seen = (el) => { let o = 1; for (; el; el = el.parentElement) o *= getComputedStyle(el).opacity; return o; };
      window.watch = (find) => { window.path = []; (function look() { const el = find(); if (el?.getClientRects().length) path.push(seen(el)); if (path.length < 40) requestAnimationFrame(look); })(); }`);
    await page.run(`watch(() => document.querySelector('.detail-screen .play'))`);
    await page.press('Enter');
    await page.until(`path.length === 40`);
    const opened = await page.run<number[]>(`path`);
    assert.ok(opened[0] < 0.3, `it comes in from nothing: ${opened[0]}`);
    assert.ok(opened.every((o, i) => !i || o >= opened[i - 1]) && opened.at(-1) === 1, 'once');
    assert.equal(await page.run(`getComputedStyle(${level}).animationName`), 'none', 'a level faded whole would hold what stands behind a video over it');
    detailMs = 0;
    await page.run(`watch(() => document.querySelector('.detail-screen .play'))`);
    await page.run(`${act('list')}.click()`);
    await page.until(`path.length === 40`);
    assert.deepEqual(await page.run(`[...new Set(path)]`), [1], 'a page read again stays');
    await page.run(`watch(() => document.querySelector('.hero h1'))`);
    await page.press('Escape');
    await page.until(`path.length === 40`);
    const back = await page.run<number[]>(`path`);
    assert.ok(back[0] < 0.3 && back.every((o, i) => !i || o >= back[i - 1]) && back.at(-1) === 1, 'the words of the home come back once too');
    // over the title held there, whose entrance ends without playing it again
    await page.press('ArrowUp');
    await page.until(`!document.querySelector('.hero')`);
    await page.press('ArrowDown');
    await page.until(`!!document.querySelector('.hero.enters')`);
    await page.run(`watch(() => document.querySelector('.hero h1'))`);
    await page.until(`path.length === 40 && !document.querySelector('.hero.enters')`);
    await page.run(`watch(() => document.querySelector('.hero h1'))`);
    await page.until(`path.length === 40`);
    assert.deepEqual(await page.run(`[...new Set(path)]`), [1]);
    await page.close();
  });

  it('goes back up to the bar by a scroll, at once with reduced motion', async () => {
    const page = await open('app');
    const deep = `document.querySelector('[data-lane="2"] .card')`;
    await page.until(`!!${deep}`);
    for (const still of [false, true]) {
      if (still) await page.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] });
      await page.run(`${deep}.focus(); ${deep}.scrollIntoView({ block: 'center', behavior: 'instant' })`);
      assert.ok(await page.run(`scrollY > innerHeight`));
      await page.run(`window.path = new Set(); addEventListener('scroll', () => path.add(Math.round(scrollY)))`);
      await page.press('Escape');
      assert.equal(await page.run(`document.activeElement.getAttribute('aria-current')`), 'page');
      await page.until(`scrollY === 0`);
      await sleep(100);
      const path = await page.run<number[]>(`[...path]`);
      if (still) assert.deepEqual(path, [0]);
      else assert.ok(path.length > 5 && path.every((y) => y <= 1080), `${path}`);
    }
    await page.close();
  });

  it('fades the picture behind the screens out as it is let go, and never shows an old one again', async () => {
    rows[0].items = films.slice(0, 12);
    const page = await open('app');
    await page.until(`!!${named('Film 001')}`);
    const drop = `document.querySelector('.backdrop')`;
    const pictures = `[...${drop}.querySelectorAll('img')].map((i) => i.src.split('/').at(-1)).join()`;
    const whole = `${drop}.getClientRects().length > 0 && getComputedStyle(${drop}).opacity === '1' && ${pictures} === '1'`;
    // frames of the picture of title 1 as it goes
    const goes = async (leave: () => Promise<unknown>) => {
      await page.until(whole);
      await page.run(`window.path = []; (function look() { path.push(${drop}.hidden ? 0 : Number(getComputedStyle(${drop}).opacity)); if (path.at(-1)) requestAnimationFrame(look); })()`);
      await leave();
      await page.until(`path.at(-1) === 0`);
      const path = await page.run<number[]>(`path`);
      assert.ok(path.filter((o) => o > 0 && o < 1).length > 5 && path.every((o, i) => !i || o <= path[i - 1]), `${path}`);
      await page.until(`${drop}.hidden && ${pictures} === ''`);
    };
    await page.run(`${named('Film 001')}.focus()`);
    // to a title with none, and back
    await goes(() => page.press('ArrowRight'));
    await page.press('ArrowLeft');
    await goes(() => page.run(`[...document.querySelectorAll('.bar .tab')].find((t) => t.textContent.includes('Explore')).click()`));
    await page.close();
  });

  it('fades in a picture that was waited for, draws one that was not at once, and lets the deal of its card end', async () => {
    leftDays = 1;
    const page = await open('detail&title=60&spoilers');
    await page.until(`document.querySelectorAll('.episode').length === 4`);
    for (const [season, late] of [[0, false], [1, true]] as const) {
      // the clock the wait is told by, stopped or a second further each time it is read
      await page.run(`(() => { let now = 0; performance.now = () => (now += ${late ? 1000 : 0}); })()`);
      await page.run(`window.faded = []; window.look ??= document.addEventListener('load', ({ target }) => { if (target.matches?.('.episode img')) setTimeout(() => faded.push(target.classList.contains('enters'))); }, true) ?? true`);
      await page.run(`document.querySelectorAll('.season')[${season}].focus()`);
      await page.until(`faded.length >= 2`);
      assert.deepEqual(await page.run(`[...new Set(faded)]`), [late]);
      await page.until(`!document.querySelector('.enters')`);
    }
    await page.close();

    const home = Promise.withResolvers<void>();
    homeRead = home.promise;
    const app = await open('app');
    await app.run(`new MutationObserver((_, o) => {
      const choice = document.querySelector('.choice.enters');
      if (!choice) return;
      o.disconnect();
      choice.querySelector('img').dispatchEvent(new AnimationEvent('animationend', { bubbles: true }));
      window.dealt = [choice.classList.contains('enters')];
      choice.addEventListener('animationend', () => dealt.push(choice.classList.contains('enters')));
    }).observe(document.body, { childList: true, subtree: true })`);
    home.resolve();
    await app.until(`window.dealt?.length === 2`);
    assert.deepEqual(await app.run(`dealt`), [true, false]);
    await app.close();
  });

  it('opens a title over another, and comes back to the card left', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.row-band .card')`);
    await page.run(`document.querySelector('.row-band .card').click()`);
    const visible = `document.querySelector('main > div:not([hidden]) .detail-screen')`;
    const film5 = `[...${visible}.querySelectorAll('.below .card')].find((c) => c.getAttribute('aria-label') === 'Film 005')`;
    await page.until(`!!${film5}`);
    await page.run(`${film5}.focus()`);
    await page.run(`document.activeElement.click()`);
    await page.until(`!!document.querySelector('main > div:not([hidden]) .detail-screen .actions button')`);
    assert.ok(await page.run(`${visible}.textContent.includes('Film 005')`), 'the title opened, not the one under it');
    await page.press('Escape');
    await page.until(`document.activeElement === ${film5}`);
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
    assert.deepEqual(reads(), { detail: before.detail + 2, home: before.home + 1, play: before.play + 1 }, 'the title and the home, which proposes it, read again');
    assert.ok(await page.run(`document.activeElement.closest('.actions') !== null`), 'back on the button the film started from');
    await page.close();
  });

  const waits = `document.querySelector('dialog[open]:has(> .back)')`;
  const stopped = (from: number) => posted.slice(from).filter((p) => p.path === '/api/stop').map((p) => (p.body as { session_id: string }).session_id);

  it('says a film is awaited once that lasts, and gives it up on back: its session is stopped, and opens nothing', async () => {
    const page = await open('app');
    await openFrom(page, 'Film 010');
    const hold = async () => {
      const play = Promise.withResolvers<void>();
      chunks['/api/play'] = play.promise;
      const before = posted.length;
      const plays = (served['/api/play'] ?? 0) + 1;
      await page.press('Enter');
      await reached('/api/play', plays);
      return async () => {
        play.resolve();
        for (let i = 0; i < 40 && !stopped(before).length; i++) await sleep(50);
        assert.deepEqual(stopped(before), [`s${plays}`], 'the session that comes late is stopped');
        await page.run(answered);
        assert.equal(await page.run(`!!document.querySelector('.player-root')`), false);
      };
    };

    // left before anything is drawn, the page stays
    let late = await hold();
    await page.press('Escape');
    await late();
    assert.equal(await page.run(focusKey), 'detail:play');

    await page.run(`window.waited = 0; window.asked = performance.now();
      new MutationObserver(() => ${waits} && (waited ||= performance.now() - asked)).observe(document.body, { subtree: true, childList: true, attributes: true }); true`);
    late = await hold();
    await page.until(`!!${waits}`);
    assert.ok(await page.run(`waited >= 290`), 'not of a film that comes at once');
    await page.until(`${waits}.getAnimations().length === 0`);
    const got = await page.run(`(() => {
      const r = ${waits}.getBoundingClientRect();
      return [r.width === innerWidth && r.height === innerHeight, getComputedStyle(${waits}).backgroundColor, !!${waits}.querySelector('.wait'), ${waits}.textContent.trim(), document.activeElement === ${waits}];
    })()`);
    assert.deepEqual(got, [true, 'rgb(0, 0, 0)', true, '', true], 'black, the ring, no word, and the remote on nothing');
    // nothing but Back does anything
    await page.press('ArrowDown');
    await page.press('Enter');
    await page.press('Escape');
    await page.until(`!${waits} && ${focusKey} === 'detail:play'`);
    await late();

    // a finger's Back
    await page.send('Emulation.setTouchEmulationEnabled', { enabled: true });
    late = await hold();
    await page.until(`!!${waits}`);
    const [x, y] = await page.run<number[]>(`(() => { const r = ${waits}.querySelector('.back').getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
    await page.swipe([x, y], [x, y]);
    await page.until(`!${waits}`);
    await late();
    assert.ok(await page.run(act('play')), 'the page is still there');

    // the page left at once takes its film with it
    late = await hold();
    await page.run(`document.querySelector('.stage > .back').click()`);
    await page.until(`!${act('play')}`);
    await late();
    await page.close();
  });

  it('plays a film pressed on the Top Shelf while another is awaited', async () => {
    playerPrefs = {};
    stream = '/tests/browser/clip.webm';
    const page = await open('app');
    await openFrom(page, 'Film 010');
    const play = Promise.withResolvers<void>();
    chunks['/api/play'] = play.promise;
    const [before, plays] = [posted.length, served['/api/play'] ?? 0];
    await page.press('Enter');
    await page.until(`!!${waits}`);
    shelfAsks = { title_id: 30, play: true };
    await page.run(`void lexisAsked()`);
    await reached('/api/play', plays + 2);
    play.resolve();
    await page.until(`document.querySelector('video')?.currentTime > 0`);
    assert.deepEqual(stopped(before), [`s${plays + 1}`]);
    await page.close();
  });

  it('goes from the wait to the player with its ring turning on, and shows none for a film that comes at once', async () => {
    stream = '/tests/browser/clip.webm';
    const page = await open('app');
    await openFrom(page, 'Film 010');
    const media = Promise.withResolvers<void>();
    chunks['/tests/browser/clip.webm'] = media.promise;
    chunks['/api/play'] = 500;
    // the turn of the ring as each frame draws it
    await page.run(`window.rings = []; window.waited = false; (function look() {
      const ring = document.querySelector('.wait');
      waited ||= !!${waits};
      let seen = ring ? 1 : 0;
      for (let el = ring; el; el = el.parentElement) seen *= getComputedStyle(el).opacity;
      if (waited) rings.push(seen > 0.99 ? ring.getAnimations().at(-1).effect.getComputedTiming().progress : null);
      if (rings.length < 400) requestAnimationFrame(look);
    })()`);
    await page.press('Enter');
    await page.until(`!!document.querySelector('.player-root') && !${waits}`);
    await sleep(300);
    const rings = await page.run<(number | null)[]>(`rings.splice(0, 400)`);
    const seen = rings.slice(rings.findIndex((r) => r !== null)) as number[];
    assert.ok(seen.length > 10 && !seen.includes(null as never), 'never gone');
    const steps = seen.slice(1).map((r, i) => (r - seen[i] + 1) % 1);
    assert.ok(Math.max(...steps) < 0.4, `it goes on from where it was: ${Math.max(...steps)}`);
    media.resolve();
    await page.until(`document.querySelector('video')?.currentTime > 0`);
    await page.press('Escape');
    if (await page.run(`!!document.querySelector('.player-root')`)) await page.press('Escape');
    await page.until(`${focusKey} === 'detail:play'`);

    delete chunks['/api/play'];
    await page.run(`waited = false; rings.length = 0; true`);
    await page.press('Enter');
    await page.until(`document.querySelector('video')?.currentTime > 0`);
    assert.equal(await page.run(`waited`), false);
    assert.equal(await page.run(`getComputedStyle(document.querySelector('.player-root')).animationName.endsWith('appear')`), true, 'a film that comes at once fades in over its page');
    await page.close();
  });

  it('keeps the ring of a wait turning, and nothing else, with reduced motion', async () => {
    const page = await open('app');
    await page.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] });
    await openFrom(page, 'Film 010');
    const play = Promise.withResolvers<void>();
    chunks['/api/play'] = play.promise;
    await page.press('Enter');
    await page.until(`!!${waits}`);
    const turn = `getComputedStyle(${waits}.querySelector('.wait')).transform`;
    const from = await page.run(turn);
    await sleep(700);
    assert.notEqual(await page.run(turn), from);
    await page.press('Escape');
    play.resolve();
    await page.until(`!${waits}`);
    assert.equal(await page.run(`[...document.querySelectorAll('.tonight, .lane')].every((el) => getComputedStyle(el).transitionDelay === '0s')`), true, 'and nothing waits for a motion that is not made');
    await page.close();
  });

  it('waits over the player for one more episode and for a new try, back leaving the wait alone', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.row-band .card')`);
    stream = '/tests/browser/long.webm';
    playing = { subtitle: 'S02E03 - Part 4', next_episode: episode(5, 2, 4), marks: [CREDITS] };
    await openFrom(page, 'Film 010');
    await page.press('Enter');
    await page.until(`document.querySelector('video')?.readyState >= 2`);
    const giveUp = async () => {
      const play = Promise.withResolvers<void>();
      chunks['/api/play'] = play.promise;
      const before = posted.length;
      await page.press('Enter');
      await page.until(`!!${waits}`);
      assert.ok(await page.run(`document.querySelector('video').paused`), 'nothing is heard under the wait');
      await page.press('Escape');
      await page.until(`!${waits}`);
      play.resolve();
      for (let i = 0; i < 40 && !stopped(before).length; i++) await sleep(50);
      assert.deepEqual(stopped(before), [`s${served['/api/play']}`], 'the one that comes late, not the one on the screen');
      assert.ok(await page.run(`!!document.querySelector('.player-root')`), 'the player stays');
    };
    const own = `s${served['/api/play']}`;
    await page.run(`document.querySelector('video').currentTime = 70`);
    await page.until(`document.activeElement?.matches('.next .yes')`);
    await giveUp();
    assert.ok(await page.run(`document.activeElement.matches('.next .yes')`), 'back on the answer');

    await page.run(`document.querySelector('video').dispatchEvent(new Event('error'))`);
    await page.until(`document.activeElement?.textContent.trim() === 'Try Again'`);
    await giveUp();
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'Try Again');

    // refused, it says so over the player, and the words go by themselves
    chunks['/api/play'] = -500;
    await page.press('Enter');
    await page.until(`!!${waits}`);
    const toast = `document.querySelector('.toast')`;
    await page.until(`!!${toast}`);
    assert.equal(await page.run(waits), null);
    assert.equal(await page.run(`${toast}.querySelector('span').textContent`), 'This title could not be played. Check that your server or folder is reachable.');
    assert.ok(await page.run(`(() => { const r = ${toast}.getBoundingClientRect(); return ${toast}.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)); })()`), 'over the player');
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'Try Again');
    const [top, right] = await page.run<number[]>(`(() => { const r = ${toast}.getBoundingClientRect(); return [r.top, innerWidth - r.right]; })()`);
    assert.deepEqual([top, right], [60, 88], 'clear of the overscan inset, off the buttons of a page');
    const gone = await page.run<number[]>(`(() => { const [a, entry] = ${toast}.getAnimations(); entry.finish(); const { delay } = a.effect.getTiming(); a.currentTime = delay - 200; return [delay, Number(getComputedStyle(${toast}).opacity)]; })()`);
    assert.deepEqual(gone, [8000, 1]);
    await page.until(`!${toast}`);

    // answered, it takes the place of the one on the screen, which says where it was
    delete chunks['/api/play'];
    const before = posted.length;
    await page.press('Enter');
    for (let i = 0; i < 40 && !stopped(before).length; i++) await sleep(50);
    const said = posted.slice(before).filter((p) => p.path === '/api/stop').map((p) => p.body as { session_id: string; position_secs: number });
    assert.deepEqual(said.map((p) => [p.session_id, Math.floor(p.position_secs / 10)]), [[own, 7]]);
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
    chunks['/tests/browser/clip.webm'] = media.promise;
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
    await page.until(`document.querySelector('main').getClientRects().length === 0`);
    assert.ok(await page.run(`!!document.querySelector('.wait')`), 'a film that has not come says so');
    const line = await page.run<{ said: string; before: string; after: string; moved: boolean }>(`(() => {
      const el = document.querySelector('.goes-on');
      const [show] = el.getAnimations();
      const seen = (ms) => ((show.currentTime = ms), getComputedStyle(el).opacity);
      const ring = () => { const { offsetLeft, offsetTop } = document.querySelector('.wait'); return offsetLeft + ' ' + offsetTop; };
      const [at, before, after] = [ring(), seen(9_990), seen(10_500)];
      return { said: el.textContent, before, after, moved: ring() !== at };
    })()`);
    assert.deepEqual(line, { said: 'Playback will resume when it can.', before: '0', after: '1', moved: false });
    await page.press('Escape');
    await page.until(`!!document.querySelector('.hud.hidden')`);
    media.resolve();
    await page.until(`document.querySelector('video')?.currentTime > 0`);
    assert.ok(await page.run(`!!document.querySelector('.hud.hidden .scrubber')`), 'playback starting keeps the controls hidden');
    assert.ok(await page.run(`!document.querySelector('.wait')`));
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
    await page.until(`/left$/.test(${lane}.querySelector('.left')?.textContent ?? '')`);
    assert.ok(await page.run(`!!${lane}.querySelector('.see-all')`), 'with its See All tile');
    rowFilms = [films[10], films[11]];
    await page.run(`${lane}.querySelector('.see-all').click()`);
    await page.until(`document.querySelectorAll('.row-screen .card').length === 2`);
    assert.deepEqual(await page.run(`[...document.querySelectorAll('.row-screen .card')].map((c) => !!c.querySelector('.bar'))`), [true, false], 'a title part way through says so wherever it is shown');
    await page.close();
  });

  const scale = (el: string) => `getComputedStyle(${el}).scale`;
  // Presses an element at its middle and answers what lets it go; Chrome's own touches press nothing until they lift.
  const hold = async (page: Awaited<ReturnType<typeof open>>, el: string) => {
    const [x, y] = await page.run<number[]>(`(() => { const r = ${el}.getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()`);
    const at = { x, y, button: 'left', clickCount: 1 };
    await page.send('Input.dispatchMouseEvent', { type: 'mousePressed', ...at });
    return () => page.send('Input.dispatchMouseEvent', { type: 'mouseReleased', ...at });
  };

  it('sinks a card under Select until it is let go or its menu opens, and what a finger holds', async () => {
    const page = await open('app');
    const card = named('Film 010');
    await page.until(`!!${card}`);
    await page.run(`${card}.focus()`);
    let press = page.press('Enter', 300);
    await page.until(`${scale(card)} === '0.96'`);
    await press;
    await page.until(`!!document.querySelector('.detail-screen')`);
    await page.press('Escape');
    await page.until(`document.activeElement === ${card} && ${scale(card)} === 'none'`);
    press = page.press('Enter', 1000);
    await page.until(`!!document.querySelector('dialog[open]')`);
    await page.until(`${scale(card)} === 'none'`);
    await press;
    await page.press('Escape');

    await asIpad(page);
    await page.run(`${card}.scrollIntoView({ block: 'center' })`);
    const lift = await hold(page, card);
    await page.until(`${scale(card)} === '0.96'`);
    assert.match(await page.run(`getComputedStyle(${card}).transitionDelay`), /^0\.06s(, 0\.06s)*$/, 'a finger starting a scroll moves nothing');
    await lift();
    await page.until(`!!document.querySelector('.detail-screen')`);
    await page.close();
  });

  it('sinks any button under Select until it is let go, in the player too, and no field or bar', async () => {
    stream = '/tests/browser/long.webm';
    const page = await open('app');
    await openFrom(page, 'Film 010');
    const at = scale('document.activeElement');
    await page.run(`${act('list')}.focus()`);
    let press = page.press('Enter', 300);
    await page.until(`${at} === '0.96'`);
    await press;
    await page.until(`${at} === 'none' && !document.querySelector('[data-pressed]')`);
    await page.run(`${act('play')}.focus()`);
    await page.press('Enter');
    await page.until(`document.activeElement?.matches('.scrubber') && document.querySelector('video').readyState >= 2`);
    press = page.press('Enter', 200);
    await sleep(100);
    assert.equal(await page.run(`!!document.querySelector('[data-pressed]')`), false, 'the bar is no button');
    await press;
    // the key alone, without the click that opens its bubble
    const key = (type: string) => page.run(`document.activeElement.dispatchEvent(new KeyboardEvent('${type}', { key: 'Enter', bubbles: true }))`);
    await page.press('ArrowUp');
    await page.until(`document.activeElement?.matches('.player-root .round')`);
    await key('keydown');
    await page.until(`${at} === '0.9'`);
    await key('keyup');
    await page.until(`${at} === 'none'`);
    await page.close();
  });

  it('lights a round button of the player under a finger, at once', async () => {
    const page = await open('player&clip');
    await page.until(`document.querySelector('video')?.currentTime > 0`);
    await asIpad(page);
    const button = `document.querySelector('.transport .round:not(.toggle)')`;
    const look = `[${scale(button)}, getComputedStyle(${button}).backgroundColor]`;
    assert.deepEqual(await page.run(look), ['none', 'rgba(0, 0, 0, 0)']);
    const lift = await hold(page, button);
    assert.deepEqual(await page.run(look), ['0.9', 'rgba(255, 255, 255, 0.3)']);
    await lift();
    await page.until(`${look}.join() === 'none,rgba(0, 0, 0, 0)'`);
    await page.close();
  });

  it('opens a title pressed, its menu when held, and plays it on play', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.row-band .card')`);
    await page.run(`document.querySelector('.row-band .card').focus(); window.card = document.activeElement`);
    await page.press('Enter', 700);
    const lines = `[...document.querySelectorAll('dialog[open] .option')].map((o) => o.textContent.trim())`;
    await page.until(`document.querySelector('dialog[open]')`);
    assert.deepEqual(await page.run(lines), ['Play', 'Go to Details', 'Add to My List', 'Mark as Watched', 'I Liked It', 'Not for Me']);
    assert.equal(await page.run(`document.querySelectorAll('main > .level').length`), 1, 'let go, it opened nothing under it');
    await page.press('Escape');
    await page.until(`!document.querySelector('dialog[open]') && document.activeElement === card`);
    await page.press('Enter');
    await page.until(`!!document.querySelector('main > div:not([hidden]) .detail-screen')`);
    await page.press('Escape');
    await page.until(`document.activeElement === card`);
    await page.press(' ');
    await page.until(`!!document.querySelector('.player-root')`);
    await page.close();
  });

  it('keeps the remote on a card that its menu had move in its row', async () => {
    const page = await open('app');
    const card = named('Film 011');
    await page.until(`!!${card}`);
    for (const to of [5, 11, 0]) {
      await page.run(`${card}.focus()`);
      await page.press('Enter', 700);
      await page.until(`!!document.querySelector('dialog[open]')`);
      const others = films.slice(10, 22).filter((f) => f.id !== 11);
      rows[0].items = [...others.slice(0, to), films[11], ...others.slice(to)];
      const home = served['/api/home'];
      await page.run(`[...document.querySelectorAll('dialog[open] .option')].find((o) => o.textContent.trim() === 'I Liked It').click()`);
      await reached('/api/home', home + 1);
      await page.until(`!document.querySelector('dialog[open]') && [...${card}.closest('[data-lane]').querySelectorAll('.card')].indexOf(${card}) === ${to}`);
      await page.run(answered);
      assert.equal(await page.run(`document.activeElement.getAttribute('aria-label')`), 'Film 011', `at place ${to}`);
    }
    await page.close();
  });

  it('shows what a menu changed though the next one could not open', async () => {
    const page = await open('app');
    await page.until(`!!${named('Film 010')}`);
    const write = Promise.withResolvers<void>();
    chunks['/api/watch'] = write.promise;
    await page.run(`${named('Film 010')}.focus()`);
    await page.press('Enter', 700);
    await page.until(`!!document.querySelector('dialog[open]')`);
    await page.run(`[...document.querySelectorAll('dialog[open] .option')].find((o) => o.textContent.trim() === 'Add to My List').click()`);
    await page.until(`!document.querySelector('dialog[open]')`);
    chunks['/api/detail/11'] = true;
    await page.run(`${named('Film 011')}.focus()`);
    await page.press('Enter', 700);
    await page.run(answered);
    write.resolve();
    await page.until(`document.querySelector('[data-lane="0"] .t-row-title')?.textContent === 'My List'`);
    await page.close();
  });

  it('shows the new tick of a line that toggles before its menu closes, and opens on Play whatever is ticked', async () => {
    marks.set(10, { in_watchlist: true, verdict: 'up' });
    const page = await open('app');
    const card = named('Film 010');
    await page.until(`!!${card}`);
    const option = (label: string) => `[...document.querySelectorAll('dialog[open] .option')].find((o) => o.textContent.trim() === '${label}')`;
    await page.run(`window.card = ${card}; card.focus(); true`);
    await page.press('Enter', 700);
    await page.until(`!!${option('In My List')}`);
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'Play');
    // its lines keep the menu for the time of a look, and one press is one change
    await page.run(`(() => {
      const line = ${option('Not for Me')};
      const at = performance.now();
      document.querySelector('dialog[open]').addEventListener('close', () => (window.looked = performance.now() - at), { once: true });
      line.focus(); line.click(); line.click();
    })()`);
    await page.until(`${option('Not for Me')}?.ariaChecked === 'true' && ${option('I Liked It')}.ariaChecked === 'false' && !!${option('Not for Me')}.querySelector('svg')`);
    await page.until(`!document.querySelector('dialog[open]') && document.activeElement === card`);
    assert.ok(await page.run(`looked >= 490 && looked < 1000`), 'about half a second');
    assert.equal(marks.get(10)?.verdict, 'down');

    // a choice closes it at once
    await page.press('Enter', 700);
    await page.until(`!!${option('Go to Details')}`);
    assert.equal(await page.run(`(${option('Go to Details')}.click(), !!document.querySelector('dialog[open]'))`), false);
    await page.until(`document.activeElement?.dataset.focusKey === 'detail:play'`);

    // the same in the page's own menu
    await page.run(`${act('more')}.focus()`);
    await page.press('Enter');
    await page.until(`!!${option('Not for Me')}`);
    assert.equal(await page.run(`document.activeElement === document.querySelector('dialog[open] .option')`), true, 'on its first line, not on the tick');
    await page.run(`${option('Not for Me')}.focus()`);
    await page.press('Enter');
    await page.until(`${option('Not for Me')}?.ariaChecked === 'false'`);
    await page.until(`!document.querySelector('dialog[open]') && ${focusKey} === 'detail:more'`);
    await page.close();
  });

  it('goes back under a finger slid in from the left edge, which takes the page with it', async () => {
    const page = await open('app');
    await asIpad(page);
    const card = named('Film 010');
    await page.until(`!!${card}`);
    await page.run(`${card}.click()`);
    await page.until(`!!document.querySelector('.detail-screen .actions button')`);
    const pages = `document.querySelectorAll('.level').length`;
    const still = `(() => { const s = getComputedStyle(${level}); return s.transform === 'none' && s.willChange === 'auto' && ${level}.style.length === 0; })()`;
    // how far the page went and came, frame by frame
    const drawn = async (act: () => Promise<unknown>) => {
      await page.run(`window.drawn = []; window.looking = true; (function look() { drawn.push(new DOMMatrix(getComputedStyle(${level}).transform).e); if (looking) requestAnimationFrame(look); })()`);
      await act();
      await sleep(400);
      return page.run<number[]>(`(looking = false, drawn)`);
    };
    // too short, across a row, or taken by the system: it comes back
    for (const [to, end] of [[[50, 400], 'touchEnd'], [[200, 700], 'touchEnd'], [[300, 400], 'touchCancel']] as const) {
      const way = await drawn(() => page.swipe([4, 400], [...to], end));
      const far = to[0] - 4;
      assert.ok(Math.abs(Math.max(...way) - far) < 1, `with the finger: ${Math.max(...way)} for ${far}`);
      const back = way.slice(way.lastIndexOf(Math.max(...way)) + 1);
      assert.ok(back.some((x) => x > 0 && x < far) && back.at(-1) === 0, `eased back: ${back}`);
      assert.ok(await page.run(still));
      assert.equal(await page.run(pages), 2);
    }
    await page.swipe([20, 400], [400, 400]);
    assert.deepEqual(await page.run(`[${pages}, ${still}]`), [2, true], 'not from the page itself');
    for (const [type, x] of [['mousePressed', 4], ['mouseMoved', 300], ['mouseReleased', 300]] as const) await page.send('Input.dispatchMouseEvent', { type, x, y: 400, button: 'left', buttons: 1, clickCount: 1 });
    assert.deepEqual(await page.run(`[${pages}, ${still}]`), [2, true], 'nor under a mouse');
    await page.swipe([4, 400], [200, 420]);
    await page.until(`${pages} === 1`);
    assert.ok(await page.run(`${still} && !!document.querySelector('.home-screen') && !document.querySelector('.slide')`), 'and there is none on a tab');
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
    assert.equal(after - before, 1, 'a sweep of five reads the card it ends on alone');
    assert.equal(await page.run(`document.querySelector('.hero h1').textContent.trim()`), 'Film 015');
    assert.deepEqual(await page.run(`[...document.querySelectorAll('.hero .facts > span')].map((e) => e.textContent)`), ['2000', 'Drama']);
    await page.press('ArrowDown');
    await sleep(900);
    const [hero, row] = await page.run<number[]>(
      `[document.querySelector('.hero').getBoundingClientRect().bottom, document.activeElement.closest('[data-lane]').getBoundingClientRect().top]`,
    );
    assert.ok(hero <= row, `above the reason under the remote (${hero}, ${row})`);
    assert.ok(await page.run(`document.activeElement.getBoundingClientRect().bottom <= 1020`), 'its cards clear of the overscan inset');
    await page.run(`window.scrollBy({ top: 300, behavior: 'instant' })`);
    await page.until(`!document.querySelector('.hero')`);
    assert.equal(await page.run(`document.querySelectorAll('.lane.past').length`), 0, 'a page scrolled away shows every reason, and no title over them');
    await page.close();
  });

  it('lands the first press with nothing focused on the open tab', async () => {
    const page = await open('bar');
    await page.until(`!!document.querySelector('.tab')`);
    await page.press('ArrowRight');
    assert.equal(await page.run(`document.activeElement.getAttribute('aria-current')`), 'page');
    await page.close();
  });

  it('goes down from the open tab into the search, then the sentence', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.bar .tab')`);
    await page.run(`document.querySelectorAll('.bar .tab')[1].focus(); document.activeElement.click()`);
    await page.until(`!!document.querySelector('[data-focus-key="library:movie-0"]')`);
    await page.press('ArrowDown');
    assert.ok(await page.run(`document.activeElement.matches('.query')`));
    await page.press('ArrowDown');
    assert.ok(await page.run(`document.activeElement.matches('.word')`));
    await page.close();
  });

  it('keeps the remote on the tab it selects', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.bar .tab')`);
    await page.run(`[...document.querySelectorAll('.bar .tab')].find((t) => t.textContent.includes('Explore')).focus()`);
    await page.run(`document.activeElement.click()`);
    await page.until(`!!document.querySelector('[data-focus-key="library:show-0"], [data-focus-key="library:movie-0"]')`);
    assert.equal(await page.run(`document.activeElement.closest('.bar') && document.activeElement.textContent.trim()`), 'Explore');
    await page.close();
  });

  it('scrolls a card that leaves the overscan inset to the middle of the screen, and no other', async () => {
    const page = await open('find');
    await page.until(`document.querySelectorAll('.title-grid [data-focus-key]').length === 24`);
    await page.run(`document.querySelector('[data-focus-key="library:movie-0"]').focus()`);
    const at = `(() => { const r = document.activeElement.getBoundingClientRect(); return { top: r.top, bottom: r.bottom, y: scrollY }; })()`;
    const settled = `(async () => { for (let y = -1; y !== scrollY; ) { y = scrollY; await new Promise((r) => setTimeout(r, 60)); } })()`;
    for (let i = 0; i < 4; i++) {
      const before = await page.run<{ y: number }>(`scrollY`);
      await page.press('ArrowDown');
      await page.run(settled);
      const card = await page.run<{ top: number; bottom: number; y: number }>(at);
      assert.ok(card.top >= 60 && card.bottom <= 1020, `down ${i + 1}: clear of the overscan inset (${card.top}-${card.bottom})`);
      if (card.y !== before) assert.ok(Math.abs((card.top + card.bottom) / 2 - 540) <= 1, `down ${i + 1}: a scroll centres the card (${card.top}-${card.bottom})`);
    }
    const y = await page.run<number>(`scrollY`);
    await page.press('ArrowUp');
    await page.run(settled);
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

  it('opens on the left choice, and goes down from it to the first lane, however early the first press', async () => {
    const ready = Promise.withResolvers<void>();
    homeRead = ready.promise;
    try {
      const page = await open('app&remote');
      await page.until(`!!document.querySelector('.bar .tab')`);
      await page.press('ArrowDown');
      assert.equal(await page.run(`document.activeElement === document.body`), true, 'nothing under the bar yet, and down never climbs to it');
      ready.resolve();
      await page.until(`document.activeElement === document.querySelector('.choice')`);
      await page.press('ArrowDown');
      assert.equal(await page.run(`document.activeElement === document.querySelector('[data-lane="0"] .card')`), true);
      await page.close();
    } finally {
      homeRead = Promise.resolve();
    }
  });

  it('goes to the first card a recent search finds', async () => {
    const page = await open('search&remote');
    await page.run(`localStorage.setItem('search.recent.v1', 'film'); window.old = true; location.reload()`);
    await page.until(`!window.old && !!document.querySelector('.recent .chip')`);
    await page.run(`document.querySelector('.recent .chip').focus()`);
    await page.press('Enter');
    await page.until(`document.activeElement === document.querySelector('.found .card')`);
    await page.close();
  });

  it('keeps the remote in the search when what it picked finds nothing, and back empties the field', async () => {
    chunks['/api/search'] = true;
    chunks['/api/ask'] = true;
    const page = await open('search&remote');
    await page.run(`localStorage.setItem('search.recent.v1', 'gone'); window.old = true; location.reload()`);
    await page.until(`!window.old && !!document.querySelector('.recent .chip')`);
    await page.run(`document.querySelector('.recent .chip').focus()`);
    await page.press('Enter');
    await page.until(`document.activeElement.matches('.found .btn')`);
    await page.press('Escape');
    await page.until(`document.querySelector('.query').value === '' && document.activeElement.matches('.key')`);
    assert.equal(await page.run(`window.backs ?? 0`), 0);
    delete chunks['/api/search'];
    delete chunks['/api/ask'];

    // what was picked and left takes the remote from no letter typed since, and what was found is kept
    const letter = (k: string) => page.run(`[...document.querySelectorAll('.key')].find((e) => e.textContent === '${k}').click()`);
    await letter('f');
    await letter('i');
    await page.until(`!!document.querySelector('.found > .grid .card')`);
    await sleep(100);
    assert.ok(await page.run(`document.activeElement.matches('.key')`));
    await page.press('Escape');
    await page.until(`document.querySelector('.recent .chip')?.textContent === 'fi'`);
    await page.close();
  });

  it('stays beside an item removed under the remote', async () => {
    const page = await open('search&remote');
    await page.run(`localStorage.setItem('search.recent.v1', encodeURIComponent('one\\ntwo')); location.reload()`);
    const clear = `[...document.querySelectorAll('.chip')].find((c) => c.textContent === 'Clear All')`;
    await page.until(`!!${clear}`);
    await page.run(`${clear}.focus()`);
    await page.press('Enter');
    await page.until(`!${clear}`);
    assert.ok(await page.run(`document.activeElement.matches('.word, .key')`));
    await page.close();
  });

  it('reads a text longer than the screen with the arrows', async () => {
    const page = await open('detail&title=4');
    await page.until(`!!document.querySelector('.overview:enabled')`);
    await page.run(`document.querySelector('.reader p').style.height = '3000px'; document.querySelector('.overview').click()`);
    await page.press('ArrowDown');
    await page.until(`document.querySelector('.reader').scrollTop > 500`);
    await page.close();
  });

  for (const screen of ['app', 'find', 'detail', 'detail&title=4', 'detail&title=60', 'person', 'row', 'search&remote', 'settings'])
    it(`walks ${screen} with the arrows alone: all reached, in sight, never the other way`, async () => {
      reviewed = queued = true;
      tonight = eveningOf(card(30), card(31, 'gamble'));
      rowFilms = films.slice(0, 30);
      try {
        const page = await open(screen);
        await page.until(`!!document.querySelector('button:enabled')`);
        await page.run(`new Promise((r) => setTimeout(r, 500)).then(() => document.activeElement === document.body && document.querySelector('button:enabled').focus())`);
        assert.deepEqual(await page.run(`import('/tests/browser/walk.ts').then((m) => m.walk())`), []);
        await page.close();
      } finally {
        reviewed = queued = false;
        tonight = null;
        rowFilms = [];
      }
    });

  it('grows a title out of its card and closes it back into it, the screen left fading, and moves nothing for who asked for less', async () => {
    const page = await open('app&remote');
    const lane = `document.querySelector('[data-lane="0"] .card')`;
    await page.until(`!!${lane}?.querySelector('.scene img')?.naturalWidth`);
    await page.run(`${lane}.focus()`);
    await page.until(`${lane}.matches('.open') && document.querySelector('.hero .logo')`);
    const box = (of: string) => `(({ left, top, width, height }) => [left, top, width, height].map(Math.round))(${of}.getBoundingClientRect())`;
    // where the picture is at one moment of its way, held there
    const at = (ms: number) => page.run<number[]>(`(() => { for (const a of document.querySelector('.shot').getAnimations({ subtree: true })) { a.pause(); a.currentTime = ${ms}; } return ${box(`document.querySelector('.shot')`)}; })()`);
    // a card is not quite of the screen's shape: its frame cuts the rest
    const near = (a: number[], b: number[]) => assert.ok(a.every((v, i) => Math.abs(v - b[i]) <= 8), `${a} is not ${b}`);
    const goesOn = `for (const a of document.querySelector('.shot').getAnimations({ subtree: true })) a.play()`;
    const card = await page.run<number[]>(box(`${lane}.querySelector('.view')`));

    await page.run(`window.said = document.querySelector('.hero'); ${lane}.click()`);
    await page.until(`!!document.querySelector('.shot')`);
    near(await at(0), card);
    near(await at(599), [0, 0, 1920, 1080]);
    assert.equal(await page.run(`document.querySelector('.level[hidden]').inert`), true, 'the remote stays out of the screen that fades');
    await page.run(goesOn);
    await page.until(`!document.querySelector('.shot') && getComputedStyle(document.querySelector('.level')).display === 'none'`);
    await page.until(`document.activeElement?.dataset.focusKey === 'detail:play'`);

    await page.press('Escape');
    await page.until(`!!document.querySelector('.shot')`);
    near(await at(0), [0, 0, 1920, 1080]);
    near(await at(429), card);
    await page.run(goesOn);
    await page.until(`!document.querySelector('.shot') && document.querySelectorAll('.level').length === 1`);
    assert.equal(await page.run(`document.activeElement === ${lane} && ${lane}.matches('.open') && !document.querySelector('.level').style.isolation`), true);
    assert.equal(await page.run(`said.isConnected && getComputedStyle(said.querySelector('.logo')).visibility`), 'visible', 'what the lane says of it stayed there');

    await page.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] });
    await page.run(`window.shots = 0; new MutationObserver(() => document.querySelector('.shot') && shots++).observe(document.querySelector('main'), { childList: true }); ${lane}.click()`);
    await page.until(`document.activeElement?.dataset.focusKey === 'detail:play'`);
    await page.press('Escape');
    await page.until(`document.querySelectorAll('.level').length === 1 && document.activeElement === ${lane}`);
    assert.equal(await page.run(`shots`), 0);
    await page.close();
  });

  for (const [where, width, height] of [['a phone', 402, 874], ['a television', 1920, 1080]] as const)
    it(`lifts a poster off a grid as its card shows it, and lays it back there, on ${where}`, async () => {
      upright = true;
      try {
        const page = await open('app');
        await page.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
        await page.until(`document.querySelectorAll('.pill .tab').length >= 3`);
        await page.run(`[...document.querySelectorAll('.pill .tab')].at(-2).click()`);
        const card = `document.querySelectorAll('.title-grid .card')[1]`;
        await page.until(`innerWidth === ${width} && !!${card}?.querySelector('.frame img')?.naturalWidth`);
        await page.run(`${card}.focus({ preventScroll: true })`);
        const box = (of: string) => `(({ left, top, width, height }) => [left, top, width, height])(${of}.getBoundingClientRect())`;
        const near = (a: number[], b: number[]) => assert.ok(a.every((v, i) => Math.abs(v - b[i]) <= 1), `${a} is not ${b}`);
        // the poster on its way, held at one moment of it
        const own = `[...document.querySelectorAll('.shot img')].at(-1)`;
        const at = (ms: number) => page.run<number[]>(`(() => { for (const a of document.querySelector('.shot').getAnimations({ subtree: true })) { a.pause(); a.currentTime = ${ms}; } return ${box(own)}; })()`);
        const goesOn = `for (const a of document.querySelector('.shot').getAnimations({ subtree: true })) a.play()`;
        // as it stands when pressed: the focus may still be growing it
        const there = await page.run<number[]>(`(() => { const there = ${box(`${card}.querySelector('.frame')`)}; ${card}.click(); return there; })()`);
        await page.until(`!!document.querySelector('.shot')`);
        near(await at(0), there);
        const over = await at(599);
        assert.ok(over[0] <= 1 && over[0] + over[2] >= width - 1, `${over} leaves the sides of the screen`);
        await page.run(goesOn);
        await page.until(`!document.querySelector('.shot') && !!document.querySelector('.detail-screen .words')`);

        await page.press('Escape');
        await page.until(`!!document.querySelector('.shot')`);
        assert.equal(await page.run(`(() => { const shot = document.querySelector('.shot'); for (const a of shot.getAnimations()) { a.pause(); a.currentTime = 0; } return getComputedStyle(shot).opacity; })()`), '0', 'out of the page as it was');
        near(await at(429), await page.run<number[]>(box(`${card}.querySelector('.frame')`)));
        await page.run(goesOn);
        await page.until(`!document.querySelector('.shot') && document.querySelectorAll('.level').length === 1`);
        await page.close();
      } finally {
        upright = false;
      }
    });

  it('goes from the bar to the left choice, then to the head of the first lane, and comes back to the card left', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('[data-lane="1"] [data-focus-key]')`);
    await page.run(`document.querySelector('.bar [aria-current="page"]').focus()`);
    await page.press('ArrowDown');
    assert.ok(await page.run(`document.activeElement === document.querySelector('.choice')`));
    const stood = `[...document.querySelectorAll('[data-lane="0"] .card')].map((c) => c.offsetLeft).join()`;
    const before = await page.run(stood);
    await page.press('ArrowDown');
    const column = (n: number) => `[...document.querySelectorAll('[data-lane="${n}"] [data-focus-key]')].indexOf(document.activeElement)`;
    assert.equal(await page.run(column(0)), 0, 'on the head of the first lane');
    assert.equal(await page.run(stood), before, 'a card opens without laying its rail out again');
    await page.until(`document.querySelectorAll('[data-lane="0"] .card')[1].getBoundingClientRect().left === 88 + 516 + 22`);
    // the lane comes to its place, and the choices are gone from under the hero
    await page.until(`Math.round(document.querySelector('[data-lane="0"]').getBoundingClientRect().top) === 626`);
    await page.until(`getComputedStyle(document.querySelector('.tonight')).opacity === '0'`);
    // the wide place passes to the next card: those after it follow the rail one way, never pushed back
    await page.run(`(() => {
      const after = document.querySelectorAll('[data-lane="0"] .card')[3];
      window.path = [];
      const look = () => { path.push(after.getBoundingClientRect().left); path.length < 60 && requestAnimationFrame(look); };
      look();
    })()`);
    await page.press('ArrowRight');
    await page.until(`document.activeElement.matches('.open') && path.length === 60`);
    assert.equal(await page.run(`path[0] - path.at(-1)`), 64, 'the card before it whole');
    assert.ok(await page.run(`path.every((left, i) => !i || left <= path[i - 1])`), 'and one way only');
    for (let i = 0; i < 2; i++) await page.press('ArrowRight');
    await page.until(`Math.round(document.activeElement.getBoundingClientRect().left) === 242`);
    assert.equal(await page.run(`document.activeElement.previousElementSibling.getBoundingClientRect().left`), 24, 'the one before it whole, its ring too');
    await page.press('ArrowLeft');
    assert.ok(await page.run(`document.activeElement.getBoundingClientRect().left >= 24`), 'a step back is never off the screen');
    await page.press('ArrowRight');
    await page.until(`Math.round(document.activeElement.getBoundingClientRect().left) === 242`);
    await page.press('ArrowDown');
    assert.equal(await page.run(column(1)), 0, 'down lands under it');
    await page.until(`document.querySelector('.bar').getBoundingClientRect().bottom <= 0`);
    await page.press('ArrowUp');
    assert.equal(await page.run(column(0)), 3, 'and up on the card left');
    await page.press('ArrowUp');
    assert.ok(await page.run(`document.activeElement === document.querySelector('.choice')`), 'and up again on the left choice');
    await page.until(`window.scrollY === 0`);
    await page.close();
  });

  it('has one card of each lane wide before the remote comes to it, the one left last, and comes to that one without a move', async () => {
    const page = await open('app&remote');
    const wide = `[0, 1].map((n) => [...document.querySelectorAll('[data-lane="' + n + '"] .card')].flatMap((c, i) => c.matches('.open') ? [i] : []).join()).join('|')`;
    await page.until(`${wide} === '0|0'`);
    const ring = (n: number) => `getComputedStyle(document.querySelector('[data-lane="${n}"] .card .door')).borderRightColor`;
    assert.notEqual(await page.run(ring(0)), 'rgb(255, 255, 255)', 'wide, and not under the remote');
    await page.run(`document.querySelector('.choice').focus()`);
    await page.press('ArrowDown');
    await page.until(`${ring(0)} === 'rgb(255, 255, 255)'`);
    const here = (n: number) => `document.activeElement.matches('[data-lane="${n}"] .card.open') && !document.activeElement.parentElement.getAnimations({ subtree: true }).some((a) => a.transitionProperty === 'transform')`;
    assert.ok(await page.run(here(0)), 'it stands open already');
    await page.press('ArrowRight');
    await page.press('ArrowRight');
    await page.until(`${wide} === '2|0'`);
    await page.press('ArrowDown');
    assert.ok(await page.run(here(1)));
    assert.equal(await page.run(wide), '2|0', 'the lane left keeps its own');
    await page.press('ArrowUp');
    assert.ok(await page.run(here(0)), 'and gives it back');
    assert.equal(await page.run(wide), '2|0');
    // from what ends the lane, the last card comes back wide behind the remote
    await page.run(`document.querySelector('[data-lane="0"] .see-all').focus()`);
    assert.equal(await page.run(wide), '|0');
    await page.press('ArrowDown');
    await page.until(`${wide} === '2|0'`);
    await page.close();
  });

  it('passes over closed cards under a held arrow, and opens the one it stops on', async () => {
    const page = await open('app&remote');
    await page.until(`!!document.querySelector('[data-lane="0"] .see-all')`);
    await page.run(`document.querySelector('.choice').focus()`);
    await page.press('ArrowDown');
    await page.until(`document.activeElement.matches('[data-lane="0"] .card.open')`);
    await sleep(400);
    const opened = await page.run(`(async () => {
      const cards = [...document.querySelectorAll('[data-lane="0"] .card')];
      const opened = [];
      new MutationObserver((all) => all.forEach(({ target }) => target.matches('.card.open') && opened.push(cards.indexOf(target)))).observe(cards[0].parentElement, { subtree: true, attributeFilter: ['class'] });
      for (let i = 0; i < 6; i++) {
        document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true, repeat: i > 0 }));
        await new Promise((r) => setTimeout(r, 110));
      }
      await new Promise((r) => setTimeout(r, 600));
      return [...new Set(opened)];
    })()`);
    assert.deepEqual(opened, [1, 6], 'the first step, and the last');
    await page.close();
  });

  it('opens a card on its wide picture once that is read, and keeps its poster until then', async () => {
    const page = await open('app&remote');
    await page.until(`!!document.querySelector('[data-lane="0"] .see-all')`);
    const picture = Promise.withResolvers<void>();
    chunks[`/api/artwork/thumb/${await page.run(`document.querySelectorAll('[data-lane="0"] .card')[3].dataset.title`)}`] = picture.promise;
    await page.run(`document.querySelector('.choice').focus()`);
    await page.press('ArrowDown');
    for (let i = 0; i < 3; i++) await page.press('ArrowRight');
    await page.until(`!!document.activeElement.querySelector('.scene')`);
    await sleep(400);
    const shows = `[document.activeElement.matches('.open'), getComputedStyle(document.activeElement.querySelector('.view')).opacity, getComputedStyle(document.activeElement.querySelector('.frame')).outlineStyle].join()`;
    assert.equal(await page.run(shows), 'false,0,solid');
    picture.resolve();
    await page.until(`${shows} === 'true,1,none'`);
    await page.close();
  });

  it('finds a card open on the way back from its page, and leaves it open under its menu', async () => {
    const page = await open('app&remote');
    await page.until(`!!document.querySelector('[data-lane="0"] .see-all')`);
    await page.run(`document.querySelector('.choice').focus()`);
    await page.press('ArrowDown');
    await page.press('ArrowRight');
    const card = `document.querySelectorAll('main > div:not([hidden]) [data-lane="0"] .card')`;
    const stands = `(() => {
      const [, at, next] = ${card};
      return [at.matches('.open'), next.getBoundingClientRect().left - at.getBoundingClientRect().left, getComputedStyle(at.querySelector('.door')).transform, getComputedStyle(at.querySelector('.view')).opacity].join();
    })()`;
    const open_ = 'true,538,none,1';
    await page.until(`${stands} === '${open_}'`);
    await page.press('Enter');
    await page.until(`document.activeElement?.dataset.focusKey === 'detail:play'`);
    // every picture drawn of the home from its first
    await page.run(`(() => {
      window.drawn = [];
      const look = () => { ${card}.length && drawn.push(${stands}); drawn.length < 20 && requestAnimationFrame(look); };
      look();
    })()`);
    await page.press('Escape');
    await page.until(`drawn.length === 20`);
    assert.deepEqual(await page.run(`[...new Set(drawn)]`), [open_]);
    await page.press('Enter', 700);
    await page.until(`!!document.querySelector('dialog[open]')`);
    assert.equal(await page.run(stands), open_, 'under its menu');
    await page.press('Escape');
    await page.until(`!document.querySelector('dialog[open]')`);
    assert.equal(await page.run(stands), open_);
    await page.press('ArrowRight');
    await page.until(`!${card}[1].matches('.open') && ${card}[2].matches('.open')`);
    await page.close();
  });

  it('ends a lane on See All only where opening it shows more', async () => {
    rows[1].more = false;
    try {
      const page = await open('app');
      await page.until(`document.querySelectorAll('[data-lane]').length === 3`);
      assert.deepEqual(await page.run(`[...document.querySelectorAll('[data-lane]')].map((l) => !!l.querySelector('.see-all'))`), [true, false, true]);
      await page.close();
    } finally {
      rows[1].more = true;
    }
  });

  it('says nothing of the last title of a lane on its See All, and says it again back on it', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('[data-lane="0"] .see-all')`);
    const away = `document.querySelector('.hero')?.classList.contains('away')`;
    await page.run(`document.querySelector('[data-lane="0"] .see-all').previousElementSibling.focus()`);
    await page.until(`document.querySelector('.hero h1')?.textContent.trim() === 'Film 021' && ${away} === false`);
    await page.press('ArrowRight');
    assert.deepEqual(await page.run(`[document.activeElement.matches('.see-all'), ${away}]`), [true, true]);
    await page.press('ArrowLeft');
    assert.equal(await page.run(away), false);
    await page.close();
  });

  it('climbs through the lanes without moving one sideways, however soon after a step along one or from its end', async () => {
    const page = await open('app&remote');
    await page.until(`document.querySelectorAll('[data-lane] .see-all').length === 3`);
    await page.run(`(() => {
      window.moved = new Set();
      for (const l of document.querySelectorAll('[data-lane]')) l.querySelector('.rail').addEventListener('scroll', () => moved.add(l.dataset.lane));
      document.querySelector('[data-lane="2"] .card').focus();
    })()`);
    const on = `(() => { const l = document.activeElement.closest('[data-lane]'); return l.dataset.lane + ':' + [...l.querySelectorAll('.rail > *')].indexOf(document.activeElement); })()`;
    const down = async () => {
      for (let i = 0; i < 2; i++) await page.press('ArrowDown');
    };
    await page.press('ArrowRight');
    for (const lane of [1, 0]) {
      await page.press('ArrowUp');
      assert.equal(await page.run(on), `${lane}:0`);
    }
    const settled = `(async () => { const r = document.querySelector('[data-lane="2"] .rail'); for (let x = -1; x !== r.scrollLeft; ) { x = r.scrollLeft; await new Promise((f) => setTimeout(f, 60)); } return r.scrollLeft; })()`;
    assert.equal(await page.run(settled), 64);
    await down();
    assert.equal(await page.run(on), '2:1', 'a lane is found where it was left');
    for (let i = 0; i < 11; i++) await page.press('ArrowRight');
    assert.equal(await page.run(on), '2:12');
    assert.equal(await page.run(settled), await page.run(`(({ scrollWidth, clientWidth }) => scrollWidth - clientWidth)(document.querySelector('[data-lane="2"] .rail'))`), 'at its end');
    for (const lane of [1, 0]) {
      await page.press('ArrowUp');
      assert.equal(await page.run(on), `${lane}:0`);
    }
    await sleep(300);
    assert.deepEqual(await page.run(`[...moved]`), ['2']);
    await page.close();
  });

  it('samples playback only for visible stats and stops polling on pause', async () => {
    const page = await open('player&clip');
    await page.until(`document.querySelector('video')?.readyState >= 2`);
    await page.run(`import('/src/lib/api.ts').then(async ({ api }) => {
      const v = document.querySelector('video');
      const held = v.paused || new Promise((r) => v.addEventListener('pause', r, { once: true }));
      v.pause();
      await held;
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
    const page = await open('player&clip');
    await page.until(`document.querySelector('video')?.currentTime > 0`);
    assert.equal(await page.run(`!!document.querySelector('.time-now .mark')`), false, 'no mark while playing');
    await page.run(`document.querySelector('video').pause()`);
    await page.until(`!!document.querySelector('.time-now .mark')`);
    assert.ok(await page.run(`!!document.querySelector('.time-now .mark')`));
    await page.close();
  });

  it('skips with the bar alone and a mark, scans on a hold, and lands each run as one seek', async () => {
    // a clip that loads, held paused: a film that fails to load would take the first back as its own
    const page = await open('player&clip');
    await page.until(`document.querySelector('video')?.currentTime > 0`);
    await page.run(`(async () => { const v = document.querySelector('video'); v.pause(); await new Promise((r) => v.addEventListener('pause', r, { once: true })); Object.defineProperty(v, 'duration', { value: 120 });
      window.seeks = []; Object.defineProperty(v, 'currentTime', { get: () => 0, set: (t) => window.seeks.push(t) });
      for (const type of ['timeupdate', 'play']) v.dispatchEvent(new Event(type)); })()`);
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
    await page.press('Escape');
    await sleep(500);
    await page.run(`window.seeks = []`);
    await page.press('ArrowRight');
    await page.until(`window.seeks.length > 0`);
    const seen = `['.heading', '.icons', '.panel'].map((c) => getComputedStyle(document.querySelector(c)).visibility).join()`;
    assert.equal(await page.run(seen), 'hidden,hidden,visible');
    assert.deepEqual(await page.run(`(async () => {
      dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', cancelable: true }));
      await new Promise(requestAnimationFrame);
      return [!!document.querySelector('.hud.hidden:not(.bar-only)'), ${seen}];
    })()`), [true, 'hidden,hidden,visible'], 'the bar fades as alone as it came');
    await page.press('ArrowDown');
    assert.equal(await page.run(seen), 'visible,visible,visible');
    await page.close();
  });

  it('finds the credits nothing has timed in the pictures, tells the host, and offers the next episode there', async () => {
    stream = '/tests/browser/long.webm';
    playing = { subtitle: 'S02E03 - Part 4', next_episode: episode(5, 2, 4), marks: [] };
    // 24 pictures over the last fifth, a second apart: a sign in a scene, then a roll from the fifteenth
    let pictures = 0;
    textLines = (picture) => {
      assert.equal(picture.subarray(0, 2).toString('hex'), 'ffd8', 'a JPEG');
      return ++pictures === 5 || (pictures >= 15 && pictures <= 24) ? 4 : 0;
    };
    try {
      const page = await open('app');
      await page.until(`!!document.querySelector('.row-band .card')`);
      await openFrom(page, 'Film 010');
      await page.press('Enter');
      await page.until(`document.querySelector('video')?.currentTime > 0`);
      await sleep(300);
      assert.equal(pictures, 0, 'nothing is read before half of it has played');
      const before = posted.length;
      await page.run(`document.querySelector('video').currentTime = 62`);
      const seen = () => posted.slice(before).find((p) => p.path.startsWith('/api/skip/'));
      for (let i = 0; i < 200 && !seen(); i++) await sleep(50);
      assert.deepEqual(seen(), { path: '/api/skip/10', body: { start_secs: 110, end_secs: 120 } });
      assert.equal(await page.run(`!!document.querySelector('.next')`), false);
      await page.run(`document.querySelector('video').currentTime = 111`);
      await page.until(`document.activeElement?.matches('.next .yes')`);
      await page.close();
    } finally {
      textLines = null;
    }
  });

  it('says from its first picture where a film goes on from and when it ends, over a wait that is no pause', async () => {
    stream = '/tests/browser/long.webm';
    resumeMs = 42_000;
    playing = { subtitle: 'S02E03 - Part 4', next_episode: episode(5, 2, 4), marks: [CREDITS] };
    const page = await open('app');
    await page.until(`!!document.querySelector('.row-band .card')`);
    await openFrom(page, 'Film 010');
    let media = Promise.withResolvers<void>();
    chunks[stream] = media.promise;
    await page.press('Enter');
    await page.until(`!!document.querySelector('.player-root')`);
    const says = `[document.querySelector('.time-now').textContent.trim(), document.querySelector('.time-end').textContent, /^Ends at/.test(document.querySelector('.clock .end')?.textContent), !!document.querySelector('.player-root > .wait')]`;
    assert.deepEqual(await page.run(says), ['0:42', '-1:18', true, true]);
    await page.press('ArrowRight');
    assert.deepEqual(await page.run(says), ['0:42', '-1:18', true, true], 'nothing is sought before it opens');
    media.resolve();
    await page.until(`document.querySelector('video').currentTime > 42`);

    // the next one, asked for over the credits
    await page.run(`document.querySelector('video').currentTime = 70`);
    await page.until(`document.activeElement?.matches('.next .yes')`);
    await sleep(600);
    media = Promise.withResolvers<void>();
    chunks[stream] = media.promise;
    resumeMs = 0;
    playing = { subtitle: 'S02E04 - Part 5', next_episode: null };
    const plays = (served['/api/play'] ?? 0) + 1;
    await page.press('Enter');
    await page.until(`document.querySelector('video').src.endsWith('session=s${plays}')`);
    await page.run(`new Promise(requestAnimationFrame)`);
    assert.deepEqual(await page.run(`[getComputedStyle(document.querySelector('video')).transform, !!document.querySelector('.next')]`), ['none', false], 'born whole');
    assert.deepEqual(await page.run(says), ['0:00', '-2:00', true, true]);
    media.resolve();
    await page.until(`document.querySelector('video').currentTime > 0 && !document.querySelector('.player-root > .wait')`);
    await page.close();
  });

  for (const by of ['a trackpad', 'the remote']) it(`follows a slide of ${by} with the picture where it is, and lands it on a press alone`, async () => {
    const page = await open('player&clip');
    const video = `document.querySelector('video')`;
    await page.until(`${video}?.currentTime > 0 && document.activeElement?.classList.contains('scrubber')`);
    await page.run(`Object.defineProperty(${video}, 'duration', { value: 120 }); ${video}.dispatchEvent(new Event('timeupdate'));
      window.sought = 0; ${video}.addEventListener('seeking', () => sought++);
      const wheel = (dx, dy) => document.activeElement.dispatchEvent(new WheelEvent('wheel', { deltaX: dx, deltaY: dy, bubbles: true, cancelable: true }));
      window.slide = async (dx, dy = 0) => { let left = true;
        if (window.thumb) thumb('touchstart');
        for (let i = 1; i <= 10; i++) { left = (window.thumb ? thumb('touchmove', -dx * i, -dy * i) : wheel(dx, dy)) && left; await new Promise(requestAnimationFrame); }
        if (window.thumb) thumb('touchend');
        await new Promise((r) => setTimeout(r, 250)); return left; }`);
    if (by === 'the remote') await page.run(`${thumb}; document.documentElement.classList.add('remote')`);
    const hidden = `!!document.querySelector('.hud.hidden')`;
    const preview = `document.querySelector('.preview')?.innerText.trim() ?? null`;
    await page.press('Escape');
    await page.until(hidden);
    await page.run(`slide(-10)`);
    assert.deepEqual([await page.run(hidden), await page.run(preview), await page.run(`${video}.paused`)], [false, null, false], 'a first brush only shows the bar');
    assert.equal(await page.run(`slide(0, 30)`), true, 'a slide down is left to the focus');
    assert.equal(await page.run(`slide(-10)`), false);
    assert.ok(await page.run(`${video}.paused`), 'the film holds');
    assert.match(await page.run<string>(preview), /^0:\d\d\s+[+-]0:\d\d$/);
    await page.until(`!!document.querySelector('.preview canvas.drawn')`);
    assert.equal(await page.run(`sought`), 0, 'the film itself did not move');
    await page.press('Escape');
    await page.until(`!${video}.paused && !document.querySelector('.preview')`);
    assert.equal(await page.run(`sought`), 0, 'back leaves it where it was');
    await page.run(`slide(-1)`);
    await page.press('Enter');
    await page.until(`sought === 1 && !${video}.paused && !document.querySelector('.preview')`);
    await page.close();
  });

  // a two minute film under the remote, its bar shown. key() is a press of the right arrow; needle() says whether the film
  // holds and whether the needle is out.
  async function filmUnderThumb() {
    const page = await open('player&episode');
    const video = `document.querySelector('video')`;
    await page.until(`${video}?.currentTime > 0 && document.activeElement?.matches('.scrubber') && document.activeElement.max > 100`);
    await page.run(`${thumb}; document.documentElement.classList.add('remote');
      window.sought = []; ${video}.addEventListener('seeking', () => sought.push(${video}.currentTime));
      window.key = (type, repeat = false) => dispatchEvent(new KeyboardEvent(type, { key: 'ArrowRight', repeat, cancelable: true }));
      window.needle = async () => { await new Promise(requestAnimationFrame); return [${video}.paused, !!document.querySelector('.preview')]; }`);
    return page;
  }

  it('leaves the needle to a held arrow until it lands, under a thumb that drifts', async () => {
    const page = await filmUnderThumb();
    const drifted = await page.run(`key('keydown'); key('keydown', true); thumb('touchstart'); window.left = thumb('touchmove', 12, 3);
      thumb('touchmove', 40, 3); needle()`);
    assert.deepEqual(drifted, [false, true], 'the film goes on under the scan');
    assert.equal(await page.run(`left`), false, 'the drift gives no arrow, whose release would land the scan');
    await page.run(`key('keyup')`);
    await page.until(`sought.length === 1`);
    assert.ok(await page.run(`sought[0] >= 25`), 'landed where the scan was');
    assert.deepEqual(await page.run(`thumb('touchmove', 80, 3); needle()`), [false, false], 'the slide ends with it');
    assert.deepEqual(await page.run(`key('keydown'); thumb('touchstart'); thumb('touchmove', 12); needle()`), [false, false], 'a skip that settles');
    await page.until(`sought.length === 2`);
    assert.deepEqual(await page.run(`thumb('touchstart'); thumb('touchmove', 12); needle()`), [false, false], 'its arrow still down');
    assert.deepEqual(await page.run(`key('keyup'); thumb('touchstart'); thumb('touchmove', 12); needle()`), [true, true]);
    await page.close();
  });

  it('gives the needle to a slide begun while a skip settles, its key up, once the skip has landed', async () => {
    const page = await filmUnderThumb();
    const skip = `key('keydown'); key('keyup'); thumb('touchstart')`;
    const slide = `thumb('touchmove', 12); thumb('touchmove', 24); needle()`;
    const lands = async () => {
      await page.press('Enter');
      await page.until(`sought.length === 2 && !document.querySelector('video').paused`);
      const [skipped, slid] = await page.run<number[]>(`sought.splice(0)`);
      assert.ok(slid > skipped, `the slide goes on from the skip: ${skipped}, ${slid}`);
      return skipped;
    };
    assert.deepEqual(await page.run(`${skip}; ${slide}`), [true, true]);
    assert.ok((await lands()) >= 10);
    await page.run(`${skip}; thumb('touchend'); ${skip}`);
    await page.until(`sought.length > 0`);
    assert.deepEqual(await page.run(slide), [true, true], 'the thumb rested until the skip had landed');
    assert.ok((await lands()) >= 30, 'a thumb that comes down for the next press leaves the run one seek');
    await page.close();
  });

  it('ends a slide with the press that lands or drops it, until the thumb comes down again', async () => {
    const page = await filmUnderThumb();
    const slide = `thumb('touchstart'); thumb('touchmove', 20); needle()`;
    for (const press of ['Enter', 'Escape']) {
      assert.deepEqual(await page.run(slide), [true, true]);
      await page.press(press);
      await page.until(`sought.length === 1 && !document.querySelector('video').paused`);
      assert.deepEqual(await page.run(`thumb('touchmove', 23); needle()`), [false, false], press);
    }
    for (const press of ['Enter', 'Escape']) {
      const settling = `key('keydown'); key('keyup'); thumb('touchstart');
        for (const type of ['keydown', 'keyup']) dispatchEvent(new KeyboardEvent(type, { key: '${press}', cancelable: true }))`;
      assert.deepEqual(await page.run(`${settling}; thumb('touchmove', 3); needle()`), [false, false], `${press} while a skip settles`);
    }
    await page.close();
  });

  it('shows where a drag of the bar would land while the skip before it is still being sought', async () => {
    const page = await filmUnderThumb();
    await page.run(`addEventListener('seeked', (e) => e.stopImmediatePropagation(), true); key('keydown'); key('keyup')`);
    await page.until(`sought.length === 1`);
    const drag = `const bar = document.activeElement; bar.value = 60; bar.dispatchEvent(new Event('input', { bubbles: true }))`;
    assert.deepEqual(await page.run(`${drag}; needle()`), [true, true]);
    await page.close();
  });

  it('only shows the bar for a brush of the remote begun without it, however long the thumb rests, and seeks for a swipe', async () => {
    const page = await filmUnderThumb();
    const hidden = `!!document.querySelector('.hud.hidden')`;
    await page.press('Escape');
    await page.until(hidden);
    assert.deepEqual(await page.run(`thumb('touchstart'); thumb('touchmove', 12, 3); thumb('touchmove', 14, 3, 260); needle()`), [false, false]);
    assert.equal(await page.run(hidden), false);
    assert.deepEqual(await page.run(`thumb('touchend'); thumb('touchstart'); thumb('touchmove', 12, 3); needle()`), [true, true], 'the next one moves the needle');
    await page.press('Enter');
    await page.until(`sought.length === 1 && !document.querySelector('video').paused`);
    await page.press('Escape');
    await page.until(hidden);
    assert.deepEqual(await page.run(`thumb('touchstart'); thumb('touchmove', 12, 3); thumb('touchmove', 200, 3, 50); needle()`), [true, true], 'a swipe has not to be made twice');
    await page.press('Escape');
    await page.run(`thumb('touchend'); thumb('touchstart')`);
    await page.until(`!document.querySelector('video').paused && !document.querySelector('.preview')`);
    await page.close();
  });

  it('goes as far for a swipe in a film of any length, further for a quick one, coasts as it lifts and stops on what has a name', async () => {
    const page = await filmUnderThumb();
    const video = `document.querySelector('video')`;
    // ten moves over a third of the screen, one every `each` ms
    const swipe = (each: number, way = 64) => `thumb('touchstart'); for (let i = 1; i <= 10; i++) thumb('touchmove', ${way} * i, 0, ${each}); const at = Number(document.activeElement.value)`;
    const lasts = (secs: number) => page.run(`Object.defineProperty(${video}, 'duration', { configurable: true, value: ${secs} }); ${video}.dispatchEvent(new Event('timeupdate'))`);
    const way = async (each: number) => {
      const from = await page.run<number>(`${video}.currentTime`);
      const to = await page.run<number>(`(async () => { ${swipe(each)}; await needle(); return Number(document.activeElement.value); })()`);
      await page.press('Escape');
      await page.until(`!document.querySelector('.preview')`);
      return to - from;
    };
    await lasts(3000);
    const [slow, quick] = [await way(100), await way(20)];
    await lasts(9000);
    const long = await way(20);
    assert.ok(Math.abs(long - quick) < 3, `${quick} s, then ${long} s in a film three times as long`);
    assert.ok(slow > 5 && quick > 3 * slow, `slow ${slow} s, quick ${quick} s`);

    // as the thumb lifts: where the needle is, then where it stops
    const lifted = async (rest: number, each = 20, way = 64) => {
      const at = await page.run<number>(`(async () => { ${swipe(each, way)}; await needle(); thumb('touchend', ${way} * 10, 0, ${rest}); return Number(document.activeElement.value); })()`);
      await sleep(1300);
      return [at, await page.run<number>(`Number(document.activeElement.value)`)];
    };
    const [left, stops] = await lifted(10);
    assert.ok(stops > left + 20, `coasts from ${left} to ${stops}`);
    await page.press('Escape');
    await page.until(`!document.querySelector('.preview')`);
    const [rested, there] = await lifted(200);
    assert.equal(there, rested, 'a thumb that rested leaves the needle where it is');
    const [short, back] = await lifted(10, 40, -64);
    const from = await page.run<number>(`${video}.currentTime`);
    assert.ok(short > from + 1 && Math.abs(back - from) < 0.5, `from ${short} back to ${back}, where the film is at ${from}`);
    assert.match(await page.run<string>(`document.querySelector('.preview').innerText`), /Where you were/);
    await page.press('Enter');
    await page.until(`sought.length === 1 && !document.querySelector('.preview')`);
    await page.close();
  });

  it('says that a film goes on by itself in a place that is free, on an upright phone', async () => {
    const media = Promise.withResolvers<void>();
    chunks['/tests/browser/clip.webm'] = media.promise;
    const page = await open('player&clip&intro');
    await page.send('Emulation.setDeviceMetricsOverride', { width: 375, height: 812, deviceScaleFactor: 1, mobile: false });
    await page.until(`innerWidth === 375 && !!document.querySelector('.goes-on') && !!document.querySelector('.skip-pill') && !!document.querySelector('.expand')`);
    const place = await page.run(`(() => {
      const words = document.createRange();
      document.querySelector('.goes-on').textContent = 'Playback will go on by itself as soon as it can.';
      words.selectNodeContents(document.querySelector('.goes-on'));
      const line = words.getBoundingClientRect();
      const meets = (box) => box.left < line.right && line.left < box.right && box.top < line.bottom && line.top < box.bottom;
      const film = document.querySelector('video').getBoundingClientRect();
      return { over: ['.wait', '.exit', '.expand', '.skip-pill'].filter((c) => meets(document.querySelector(c).getBoundingClientRect())),
        within: line.top >= film.top && line.bottom <= film.bottom && line.left >= film.left && line.right <= film.right };
    })()`);
    assert.deepEqual(place, { over: [], within: true });
    media.resolve();
    await page.close();
  });

  it('sets the light on the left, the sound on the right and the place across, under a finger', async () => {
    const page = await open('player&clip');
    const video = `document.querySelector('video')`;
    await page.until(`${video}?.currentTime > 0`);
    await page.run(`Object.defineProperty(${video}, 'duration', { value: 120 }); ${video}.dispatchEvent(new Event('timeupdate'));
      window.sought = 0; ${video}.addEventListener('seeking', () => sought++)`);
    const before = posted.length;
    const sound = `Math.round(${video}.volume * 100) / 100`;
    await page.swipe([1500, 300], [1500, 624]);
    await page.until(`${sound} === 0.5`);
    await page.swipe([1500, 624], [1500, 300]);
    await page.until(`${sound} === 1`);
    assert.equal(posted.length, before, 'the light stays');
    await page.swipe([400, 300], [400, 624]);
    await page.until(`document.querySelector('.status-pill')?.ariaLabel === 'Brightness 40%'`);
    const light = posted.slice(before).map((p) => (p.body as { by: number }).by);
    assert.ok(Math.abs(light.reduce((a, b) => a + b, 0) + 0.5) < 0.001, `all of the way is asked for: ${light}`);
    assert.equal(await page.run(sound), 1, 'the sound stays');
    assert.ok(await page.run(`!${video}.paused && sought === 0`), 'the film goes on');
    await page.swipe([900, 400], [600, 400], 'touchCancel');
    await page.until(`!${video}.paused && !document.querySelector('.preview')`);
    assert.equal(await page.run(`sought`), 0, 'a slide the system takes leaves the film where it was');
    await page.swipe([900, 400], [600, 400]);
    await page.until(`sought === 1 && !${video}.paused && !document.querySelector('.preview')`);
    await page.run(`window.ended = 0; ${video}.addEventListener('ended', () => ended++)`);
    await page.swipe([400, 400], [1400, 400]);
    await page.until(`ended === 1 && ${video}.ended`);
    await page.close();
  });

  it('holds the film under a finger on the bar, and leaves it where it was once the finger is taken or comes back', async () => {
    const page = await open('player&episode');
    const video = `document.querySelector('video')`;
    await page.until(`${video}?.currentTime > 0`);
    await page.run(`window.sought = []; ${video}.addEventListener('seeking', () => sought.push(Math.round(${video}.currentTime)))`);
    const { left, width, y } = await page.run<Record<string, number>>(`(({ left, width, top, height }) => ({ left, width, y: top + height / 2 }))(document.querySelector('.scrubber').getBoundingClientRect())`);
    const touch = (type: string, x?: number, down = y) => page.send('Input.dispatchTouchEvent', { type, touchPoints: x === undefined ? [] : [{ x, y: down }] });
    const holds = `${video}.paused && !!document.querySelector('.preview')`;
    const goesOn = `!${video}.paused && !document.querySelector('.preview')`;
    const was = `parseFloat(document.querySelector('.was').style.left)`;
    await touch('touchStart', left + width * 0.25);
    await touch('touchMove', left + width * 0.4);
    await page.until(holds);
    assert.ok((await page.run<number>(was)) < 5, 'the place left is marked on the bar');
    assert.deepEqual(await page.run(`sought`), []);
    await touch('touchCancel');
    await page.until(goesOn);
    assert.deepEqual(await page.run(`sought`), [], 'a finger the system takes leaves the film where it was');
    await touch('touchStart', left + width * 0.25);
    await touch('touchMove', left + width * 0.4);
    await touch('touchEnd');
    await page.until(`sought.length > 0 && ${goesOn}`);
    assert.deepEqual(await page.run(`sought`), [48], 'and one that lifts lands it once');
    await page.run(`${video}.pause()`);
    await page.until(`${video}.paused`);
    await touch('touchStart', left + width * 0.4);
    await touch('touchMove', left + width * 0.25);
    await touch('touchEnd');
    await page.until(`sought.length === 2 && !document.querySelector('.preview')`);
    assert.ok(await page.run(`${video}.paused`), 'a paused film stays paused');
    await page.run(`${video}.play()`);
    await page.until(goesOn);
    // on the picture, away and back
    await touch('touchStart', 600, 400);
    for (const x of [640, 700, 760]) await touch('touchMove', x, 400);
    await page.until(`${holds} && ${was} < 30`);
    for (const x of [700, 640, 604]) await touch('touchMove', x, 400);
    await page.until(`!document.querySelector('.preview')`);
    await touch('touchEnd');
    await page.until(goesOn);
    assert.equal(await page.run(`sought.length`), 2, 'back where it came down, the finger moves nothing');
    // another finger lands under the slide
    const both = (type: string, ...touchPoints: { x: number; y: number; id: number }[]) => page.send('Input.dispatchTouchEvent', { type, touchPoints });
    await both('touchStart', { x: 600, y: 400, id: 0 });
    for (const x of [640, 700, 760]) await both('touchMove', { x, y: 400, id: 0 });
    await page.until(holds);
    await both('touchStart', { x: 760, y: 400, id: 0 }, { x: 900, y: 500, id: 1 });
    await both('touchEnd');
    // the first one lands its slide
    await page.until(`sought.length === 3 && ${goesOn}`);
    await page.close();
  });

  it('draws the strip over the bar from key frames, then the second under a needle at rest', async () => {
    const page = await open('player&episode');
    await page.until(`document.querySelector('video')?.currentTime > 0`);
    await page.run(`(() => {
      window.reads = [];
      const { get, set } = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, 'currentTime');
      const read = (video, at, how) => (reads.push(how + Math.round(at)), set.call(video, at));
      HTMLMediaElement.prototype.fastSeek = function (at) { read(this, at, 'near '); };
      Object.defineProperty(HTMLMediaElement.prototype, 'currentTime', { get, set(at) { read(this, at, 'at '); } });
    })()`);
    const { left, width, y } = await page.run<Record<string, number>>(`(({ left, width, top, height }) => ({ left, width, y: top + height / 2 }))(document.querySelector('.scrubber').getBoundingClientRect())`);
    const touch = (type: string, x: number) => page.send('Input.dispatchTouchEvent', { type, touchPoints: [{ x, y }] });
    await touch('touchStart', left + width * 0.25);
    await touch('touchMove', left + width * 0.4);
    await page.until(`reads.at(-1) === 'at 48'`);
    const reads = await page.run<string[]>(`reads`);
    for (const at of [0, 60, 90, 120]) assert.ok(reads.includes(`near ${at}`) && !reads.includes(`at ${at}`), reads.join());
    await page.close();
  });

  it('opens with the way out and the ten-second buttons under a finger, on a tablet as wide as it is', async () => {
    const page = await open('player&episode');
    const shown = `['.exit', '.transport'].map((c) => { const { opacity, visibility } = getComputedStyle(document.querySelector(c)); return opacity === '1' && visibility === 'visible'; })`;
    await page.until(`!!document.querySelector('.transport')`);
    assert.deepEqual(await page.run(shown), [false, false], 'nothing has pointed at a television');
    await page.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
    await page.send('Emulation.setDeviceMetricsOverride', { width: 1366, height: 1024, deviceScaleFactor: 1, mobile: true });
    await page.send('Page.reload');
    await page.until(`innerWidth === 1366 && !!document.querySelector('.transport')`);
    await page.until(`${shown}.every(Boolean)`);
    assert.deepEqual(await page.run(`[...document.querySelectorAll('.transport .ten')].map((b) => b.textContent.trim())`), ['10', '10']);
    await page.close();
  });

  it('draws over the side tapped how far a run of taps goes, until it rests', async () => {
    const video = `document.querySelector('video')`;
    const at = async (width: number, height: number, down: number) => {
      const page = await open('player&episode');
      await page.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
      await page.until(`innerWidth === ${width} && ${video}?.currentTime > 0`);
      // the seconds, then where their middle is: across in sixths of the screen, and down the film
      const y = await page.run<number>(`window.drawn = () => {
        const at = document.querySelector('.leap svg');
        if (!at) return '';
        const [box, film] = [at, ${video}].map((e) => e.getBoundingClientRect());
        return [at.textContent.trim(), ((box.left + box.width / 2) / innerWidth) * 6, (box.top + box.height / 2 - film.top) / film.height]
          .map((n) => Math.round(n * 10) / 10).join(' ');
      }; (({ top, height }) => top + height * ${down})(${video}.getBoundingClientRect())`);
      const tap = (side: 'left' | 'right', times: number) =>
        Promise.all(
          Array.from({ length: times }).flatMap(() => [
            page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: width * (side === 'left' ? 0.1 : 0.9), y }] }),
            page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] }),
          ]),
        );
      return { ...page, tap };
    };
    for (const [width, height, down] of [[375, 812, 0.5], [844, 390, 0.3]]) {
      const phone = await at(width, height, down);
      await phone.tap('right', 3);
      await phone.until(`drawn() === '20 5 ${down}'`);
      await phone.close();
    }
    const page = await at(1194, 834, 0.5);
    const { tap } = page;
    await tap('right', 1);
    await sleep(350);
    assert.equal(await page.run(`drawn()`), '', 'one tap is for the controls');
    await tap('right', 2);
    await page.until(`drawn() === '10 5 0.5'`);
    await page.until(`!drawn()`);
    await tap('right', 3);
    await page.until(`drawn() === '20 5 0.5'`);
    await tap('left', 2);
    await page.until(`drawn() === '10 1 0.5'`);
    await page.until(`!drawn()`);
    await page.run(`${video}.pause(); ${video}.currentTime = 4`);
    await page.until(`!${video}.seeking && document.querySelector('.scrubber').value === '4'`);
    await tap('left', 3);
    await page.until(`drawn() === '4 1 0.5'`);
    await page.until(`!drawn()`);
    await tap('left', 2);
    await sleep(100);
    assert.equal(await page.run(`drawn()`), '', 'nothing is left to go back');
    await page.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] });
    await page.run(`window.stood = new Promise((resolve) => {
      let from = 0;
      const look = (now) => {
        if (drawn()) from ||= now;
        else if (from) return resolve(now - from);
        requestAnimationFrame(look);
      };
      requestAnimationFrame(look);
    }); 0`);
    await sleep(350);
    await tap('right', 2);
    assert.ok((await page.run<number>(`stood`)) > 400, 'without motion it stays long enough to read');
    await page.run(`${video}.currentTime = 55; ${video}.play()`);
    await page.until(`!${video}.seeking && ${video}.currentTime > 55`);
    await tap('right', 2);
    await page.until(`!!drawn()`);
    await page.until(`!!document.querySelector('.offering')`);
    assert.equal(await page.run(`drawn()`), '', 'it leaves the picture to the question');
    await page.close();
  });

  it("turns the system's sound where the host sets it, and leaves the film's own whole", async () => {
    systemSound = 0.8;
    const page = await open('player&clip');
    const video = `document.querySelector('video')`;
    await page.until(`${video}?.currentTime > 0`);
    const says = (pct: number) => page.until(`document.querySelector('.status-pill')?.ariaLabel === 'Volume ${pct}%' && document.querySelector('.gauge > span').style.width === '${pct}%'`);
    await page.swipe([1500, 300], [1500, 624]);
    await says(30);
    assert.ok(Math.abs(systemSound - 0.3) < 0.001, `all of the way is asked for: ${systemSound}`);
    await page.press('+');
    await says(40);
    await page.press('m');
    await page.until(`${video}.muted`);
    await page.press('m');
    await says(40);
    await page.press('m');
    await page.until(`${video}.muted`);
    await page.swipe([1500, 624], [1500, 300]);
    await says(90);
    assert.deepEqual(await page.run(`[${video}.volume, ${video}.muted]`), [1, false], 'a turn gives the film its sound back');
    await page.close();
  });

  it('moves in the film once under a finger on the screen, which is no slide of the remote', async () => {
    queued = true;
    const page = await open('app&remote');
    const video = `document.querySelector('video')`;
    await page.until(`document.activeElement?.matches('.choice')`);
    await page.press(' ');
    await page.until(`${video}?.currentTime > 0 && document.activeElement?.classList.contains('scrubber')`);
    await page.run(`${thumb}; window.sought = window.taken = 0; ${video}.addEventListener('seeking', () => sought++);
      addEventListener('touchmove', (e) => (taken += e.defaultPrevented))`);
    await page.run(`thumb('touchstart'); thumb('touchmove', 40)`);
    assert.equal(await page.run(`taken`), 1, 'the remote has the slide');
    await page.press('Escape');
    await page.until(`!${video}.paused && !document.querySelector('.preview')`);
    await page.swipe([900, 400], [600, 400]);
    await page.until(`sought === 1 && !${video}.paused && !document.querySelector('.preview')`);
    assert.equal(await page.run(`taken`), 1, 'the finger moves it as a pointer alone');
    await page.close();
  });

  it('leaves the lane and the picture behind the home alone under a slide of the remote', async () => {
    const page = await open('app&remote');
    await page.until(`document.activeElement?.matches('.choice')`);
    await page.press('ArrowDown');
    await page.until(`!!document.querySelector('.hero') && !document.querySelector('.backdrop.soft')`);
    await page.run(`${thumb}; thumb('touchstart'); thumb('touchmove', 40); thumb('touchmove', 90); thumb('touchend')`);
    await page.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
    assert.ok(await page.run(`!!document.querySelector('.hero') && !document.querySelector('.backdrop.soft')`));
    await page.run(`document.activeElement.dispatchEvent(new WheelEvent('wheel', { deltaY: 40, bubbles: true }))`);
    await page.until(`!document.querySelector('.hero') && !!document.querySelector('.backdrop.soft')`);
    await page.close();
  });

  it('leans the picture under the remote after the finger, and lets it back at the lift', async () => {
    const page = await open('app&remote');
    await page.until(`document.activeElement?.matches('.choice')`);
    await page.run(`${thumb}; window.lean = (el) => { const m = new DOMMatrix(getComputedStyle(el.querySelector('.leans')).transform); return [m.e, m.f].map((v) => Math.round(v * 1000) / 1000 + 0); }`);
    const lean = () => page.run<number[]>(`lean(document.activeElement)`);
    const back = `Promise.all(document.activeElement.querySelector('.leans').getAnimations().filter((a) => a.transitionProperty === 'transform').map((a) => a.finished)).then((all) => all.length)`;
    const lift = scale(`document.activeElement.querySelector('.leans')`);
    await page.until(`${lift} === '1.03'`);
    await page.press('ArrowRight');
    await page.run(`thumb('touchstart'); thumb('touchmove', 10); thumb('touchend')`);
    assert.ok(await page.run(`Number(${lift}) < 1.015`), 'a finger already moving takes nothing off the way it comes up');
    await page.until(`${lift} === '1.015'`);
    await page.press('ArrowLeft');
    await page.until(`${lift} === '1.03' && ${scale(`document.querySelector('.wide .leans')`)} === 'none'`);
    await page.run(`thumb('touchstart'); thumb('touchmove', 80, -130)`);
    assert.deepEqual(await lean(), [3, -6], 'a choice of the evening');
    assert.deepEqual(await page.run(`[...document.querySelectorAll('.choice')].map((c) => getComputedStyle(c).zIndex)`), ['0', '1', '1'], 'its glow under the others');
    // on past the end of the row, whose arrows move nothing, then back
    for (const [x, leans] of [[-320, -12], [-640, -12], [-480, -6], [-320, 0], [-240, 3]]) {
      await page.run(`thumb('touchmove', ${x})`);
      if (x === -320 || x === -640) await page.press('ArrowLeft');
      assert.deepEqual(await lean(), [leans, 0], `the finger at ${x}`);
    }
    await page.run(`thumb('touchcancel')`);
    assert.equal(await page.run(back), 1, 'it comes back by a transition of its own');
    assert.deepEqual(await lean(), [0, 0]);
    await page.press('ArrowDown');
    await page.until(`document.activeElement.matches('[data-lane="0"] .card.open')`);
    await page.run(`window.left = document.activeElement; thumb('touchstart'); thumb('touchmove', 160); thumb('touchmove', 900)`);
    assert.deepEqual(await lean(), [12, 0], 'no further than 12 points');
    assert.equal(await page.run(`getComputedStyle(left).zIndex`), '1', 'over the shadow of the card beside it');
    await page.press('ArrowRight');
    assert.ok(await page.run(`document.activeElement !== left`));
    assert.deepEqual(await lean(), [0, 0], 'the next card starts from where the finger is');
    await page.run(`thumb('touchmove', 980, 65)`);
    assert.deepEqual(await lean(), [3, 3]);
    await page.until(`lean(left).join() === '0,0'`);
    await page.run(`thumb('touchend')`);
    assert.equal(await page.run(back), 1);
    assert.deepEqual(await lean(), [0, 0]);
    await page.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] });
    await page.run(`thumb('touchstart'); thumb('touchmove', 160)`);
    assert.deepEqual(await lean(), [0, 0], 'nothing leans under reduced motion');
    await page.run(`thumb('touchend')`);
    await page.send('Emulation.setEmulatedMedia', { features: [] });
    await page.run(`dispatchEvent(new PointerEvent('pointerdown')); thumb('touchstart'); thumb('touchmove', 160)`);
    assert.deepEqual(await lean(), [0, 0], 'nor for a finger on the screen');
    await page.close();
  });

  it('keeps the ring of a leaning picture whole in its rail, over the one beside it', async () => {
    leftDays = 1;
    for (const [screen, item, picture] of [['detail&title=60', '.episode', '.still'], ['person', '.row-band .card', '.frame']]) {
      const page = await open(screen);
      await page.until(`document.querySelectorAll('${item}').length > 1`);
      await page.run(`${thumb}; document.documentElement.classList.add('remote')`);
      // between the ring and the edges of the rail, leaning all the way up, then all the way down
      const [above, below] = await page.run<number[]>(`(async () => {
        const item = document.querySelector('${item}');
        item.focus();
        const [picture, rail] = [item.querySelector('${picture}'), item.closest('.rail')];
        await Promise.all(picture.getAnimations().map((a) => a.finished));
        const ring = 9 * new DOMMatrix(getComputedStyle(picture).transform).a;
        thumb('touchstart');
        thumb('touchmove', 0, -320);
        const above = picture.getBoundingClientRect().top - ring - rail.getBoundingClientRect().top;
        thumb('touchmove', 0, 320);
        return [above, rail.getBoundingClientRect().bottom - picture.getBoundingClientRect().bottom - ring];
      })()`);
      assert.ok(above >= 0 && below >= 0, `${item} (${above}, ${below})`);
      const stacked = `[...document.querySelectorAll('${item} .leans')].slice(0, 2).map((l) => getComputedStyle(l).zIndex)`;
      assert.deepEqual(await page.run(stacked), ['1', '0']);
      await page.close();
    }
  });

  it('rings the focused card, and only that card', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('.bar .tab')`);
    await page.run(`[...document.querySelectorAll('.bar .tab')].find((t) => t.textContent.includes('Explore')).click()`);
    await page.until(`!!document.querySelector('[data-focus-key="library:movie-1"]')`);
    await page.run(`document.querySelector('[data-focus-key="library:movie-0"]').focus()`);
    await page.press('ArrowRight');
    const ring = (key: string) => page.run(`getComputedStyle(document.querySelector('[data-focus-key="${key}"] .frame')).outlineStyle`);
    assert.equal(await page.run(`document.activeElement.dataset.focusKey`), 'library:movie-1');
    assert.equal(await ring('library:movie-1'), 'solid');
    assert.equal(await ring('library:movie-0'), 'none');
    await page.until(`getComputedStyle(document.activeElement.querySelector('.leans')).scale === '1.08'`);
    assert.equal(await page.run(`getComputedStyle(document.querySelector('.fallback-title')).fontSize`), '23px', 'the name of a title without a poster reads from the sofa');
    await page.close();
  });

  it('asks at the end what the viewer made of the film, then proposes what to watch after it', async () => {
    const page = await open('player&clip');
    await page.until(`document.querySelector('video')?.currentTime > 0`);
    await page.run(`(() => { const v = document.querySelector('video'); v.pause(); v.dispatchEvent(new Event('ended')); })()`);
    await page.until(`!!document.querySelector('.ask button')`);
    const focused = `document.activeElement.getAttribute('aria-label') ?? document.activeElement.textContent.trim()`;
    assert.equal(await page.run(`document.querySelector('.ask span').textContent`), 'Did you like it?');
    assert.equal(await page.run(`document.querySelector('.ask strong').textContent`), 'Film 001');
    assert.equal(await page.run(focused), 'I Liked It', 'the first answer takes the remote');
    await page.press('ArrowRight');
    assert.equal(await page.run(focused), 'Not for Me');
    await page.press('ArrowLeft');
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
    await page.until(`document.querySelector('.ask span')?.textContent === 'Keep for tomorrow night?'`);
    assert.deepEqual(posted.at(-1), { path: '/api/verdict', body: { title_id: 1, verdict: 'up' } });
    assert.equal(await page.run(`document.querySelector('.ask strong').textContent`), 'Film 007');
    assert.equal(await page.run(focused), 'Yes');
    await page.run(`document.activeElement.click()`);
    await page.until(`!document.querySelector('.ask')`);
    assert.deepEqual(posted.at(-1), { path: '/api/tonight/queue', body: { title_id: 7 } });
    assert.ok(await page.run(`document.activeElement.classList.contains('scrubber')`), 'the remote goes back to the bar');
    await page.close();
  });

  it('leaves a film at its end once nothing is left to ask of it', async () => {
    const video = `document.querySelector('video')`;
    const asked = `(document.querySelector('.ask span')?.textContent ?? null)`;
    let page = await open('player&clip&long');
    await page.until(`${video}?.currentTime > 0`);
    await page.run(`${video}.currentTime = 119`);
    await page.until(`${video}.ended && ${asked} === 'Did you like it?'`);
    await sleep(300);
    assert.equal(await page.run(`exits`), 0, 'a question keeps it');
    await page.press('Enter');
    await page.until(`${asked} === 'Keep for tomorrow night?'`);
    await page.press('ArrowRight');
    await page.press('Enter');
    await page.until(`exits === 1`);
    await page.close();
    // judged before: its credits ask nothing, and its end proposes what to watch after it
    page = await open('player&clip&long');
    await page.until(`${video}?.currentTime > 0`);
    await page.run(`${video}.currentTime = 118`);
    await page.until(`${video}.currentTime > 118.5`);
    assert.equal(await page.run(asked), null);
    await page.until(`${asked} === 'Keep for tomorrow night?' && ${video}.ended`);
    // gone back in, the film takes the question away and stays
    await page.run(`${video}.currentTime = 0; ${video}.play()`);
    await page.until(`!${video}.ended && ${asked} === null`);
    assert.equal(await page.run(`exits`), 0);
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

  it('takes a series left for a while up again on what was seen last, one left lately on its episodes', async () => {
    const page = await open('detail&title=60');
    await page.until(`document.activeElement?.dataset.focusKey === 'recap:play'`);
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'Play Episode 3');
    assert.equal(await page.run(`document.querySelector('.recap .left').textContent`), 'You left off in season 2, 5 weeks ago.');
    const scenes = await page.run<string[]>(`[...document.querySelectorAll('.recap li')].map((l) => l.innerText.replace(/\\s+/g, ' ').trim())`);
    assert.deepEqual(scenes.slice(0, 3), ['2. Part 1 What happens in part 1.', '1. Part 2 What happens in part 2.', '2. Part 3 What happens in part 3.']);
    assert.match(scenes[3], /^Next Episode 1h, done at /, 'nothing told of the one to come');
    await page.press('ArrowRight');
    await page.press('Enter');
    await page.until(`document.activeElement?.matches('.episode[aria-current="true"]')`);
    assert.ok(await page.run(`document.activeElement.textContent.includes('Episode 3')`), 'on the episode to carry on with, title anonymized');
    assert.ok(await page.run(`!document.activeElement.textContent.includes('Part 4')`), 'unwatched title hidden by default');
    await page.until(`document.activeElement.querySelector('.still img').src.startsWith('data:')`);
    const watched = await page.run<string[]>(`[...document.querySelectorAll('.episode.watched .heading')].map((h) => h.textContent)`);
    assert.deepEqual(watched, ['1. Part 2', '2. Part 3'], 'watched episodes keep their titles');
    assert.match(await page.run(`document.querySelector('.episode.watched .still img').src`), /\/still\/\d+$/, 'watched still stays sharp');
    await page.close();
    leftDays = 2;
    try {
      const lately = await open('detail&title=60');
      await lately.until(`document.activeElement?.dataset.focusKey === 'detail:play'`);
      assert.ok(await lately.run(`!document.querySelector('[data-focus-key="detail:recap"]')`), 'nothing to recall within a season');
      await lately.close();
      const revealed = await open('detail&title=60&spoilers');
      await revealed.until(`!!document.querySelector('.episode[aria-current="true"]')`);
      assert.ok(await revealed.run(`document.querySelector('.episode[aria-current="true"]').textContent.includes('3. Part 4')`), 'unwatched title shown when disabled');
      assert.match(await revealed.run(`document.querySelector('.episode[aria-current="true"] .still img').src`), /\/still\/\d+$/, 'unwatched still sharp when disabled');
      await revealed.close();
    } finally {
      leftDays = 35;
    }
  });

  it('tells the whole season before a new one, asked for when it was left lately, and reads it to its end from the remote', async () => {
    aired = wholeSeason;
    seen = 24;
    leftDays = 1;
    const page = await open('detail&title=60&remote');
    const at = `document.activeElement?.dataset.focusKey`;
    await page.until(`${at} === 'detail:play'`);
    await page.press('ArrowRight');
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'Previously');
    await page.press('Enter');
    await page.until(`${at} === 'recap:play'`);
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'Start Season 2');
    assert.equal(await page.run(`document.querySelector('.recap .left').textContent`), 'You left off in season 1, yesterday.');
    const gap = `document.querySelector('.recap .left').getBoundingClientRect().top - document.querySelector('.recap h1').getBoundingClientRect().bottom`;
    assert.equal(await page.run(gap), 30, 'the title stands on its sentence');
    const scenes = await page.run<string[]>(`[...document.querySelectorAll('.recap li')].map((l) => l.innerText.replace(/\\s+/g, ' ').trim())`);
    assert.equal(scenes.length, 24, 'the 23 seen and the one to come');
    assert.deepEqual(scenes.slice(2, 4), ['3. Part 2 Dr. Example opens door 3.', '5. Part 4 Dr. Example opens door 5.'], 'a sentence each, none of an episode skipped');
    assert.match(scenes[23], /^Next Episode 1h, done at /);
    assert.ok(await page.run(`[...document.querySelectorAll('.recap li img')].every((i) => i.loading === 'lazy')`));
    await page.run(`matchMedia = ((real) => (q) => real(/reduced-motion/.test(q) ? 'all' : q))(matchMedia)`);
    const last = `document.querySelector('.recap li:last-child').getBoundingClientRect().bottom <= innerHeight`;
    assert.equal(await page.run(last), false);
    for (let i = 0; i < 8 && !(await page.run<boolean>(last)); i++) await page.press('ArrowDown');
    assert.ok(await page.run(last), 'down reaches the last one');
    for (let i = 0; i < 8 && (await page.run(at)) !== 'recap:play'; i++) await page.press('ArrowUp');
    assert.deepEqual(await page.run(`[${at}, scrollY]`), ['recap:play', 0], 'up comes back to the head');
    await page.press('Escape');
    await page.until(`${at} === 'detail:recap'`);
    assert.equal(await page.run(`backs`), 0, 'back is the title page');
    await page.press('Escape');
    assert.equal(await page.run(`backs`), 1);
    await page.close();
    leftDays = 20;
    const later = await open('detail&title=60&remote');
    await later.until(`${at} === 'recap:play'`);
    assert.equal(await later.run(`document.querySelectorAll('.recap li').length`), 24, 'by itself after two weeks');
    await later.press('Escape');
    assert.equal(await later.run(`backs`), 1, 'back leaves one that came by itself');
    await later.close();
  });

  it('goes back from a recap to its title with the button on the screen too', async () => {
    aired = wholeSeason;
    seen = 24;
    const button = `document.querySelector('[data-focus-key="detail:recap"]')`;
    const page = await onSeries(button);
    await page.run(`${button}.click()`);
    await page.until(`!!document.querySelector('.recap')`);
    await page.run(`document.querySelector('.back').click()`);
    await page.until(`!document.querySelector('.recap') && !!${button}`);
    await page.run(`document.querySelector('.back').click()`);
    await page.until(`!document.querySelector('.detail-screen')`);
    await page.close();
  });

  it('opens a season on the episode up next, or on its first not seen, under the remote too', async () => {
    aired = wholeSeason;
    leftDays = 2;
    for (const [seenOnes, start] of [[12, 13], [24, 4]]) {
      seen = seenOnes;
      const page = await open('detail&title=60&remote');
      await page.until(`document.querySelectorAll('.season').length === 2 && !!document.querySelector('.episode')`);
      const seasons = `document.querySelectorAll('.season')`;
      await page.run(`${seasons}[1].focus()`);
      await page.until(`document.querySelectorAll('.episode').length === 2`);
      await page.run(`${seasons}[0].focus()`);
      await page.until(`document.querySelectorAll('.episode').length === 24`);
      const card = `document.querySelectorAll('.episode')[${start - 1}]`;
      const before = `Math.round(${card}.previousElementSibling.getBoundingClientRect().left)`;
      await page.until(`${before} === 24`);
      await page.press('ArrowDown');
      assert.equal(await page.run(`document.activeElement === ${card}`), true, `episode ${start}`);
      await sleep(300);
      assert.equal(await page.run(before), 24, 'its rail stood where the remote finds it');
      await page.close();
    }
  });

  // the page of series 60, from its card on the home, with its second season's third episode about to be seen
  const third = `document.querySelectorAll('.episode')[2]`;
  const clear = (img: string) => `(() => {
    const i = ${img};
    return !!i && i.getClientRects().length > 0 && i.complete && i.naturalWidth > 0 && /\\/still\\/\\d+$/.test(i.src);
  })()`;
  const onSeries = async (ready = third) => {
    leftDays = 2;
    queuedEpisode = { watched: false, position_secs: 0, seen_file_id: 6003 };
    stream = '/tests/browser/long.webm';
    playing = { title_id: 60, file_id: 6004, subtitle: 'S02E03 - Part 4', next_episode: episode(5, 2, 4), marks: [CREDITS] };
    const page = await open('app');
    await page.until(`!!document.querySelector('[data-lane="0"] .card')`);
    await page.run(`document.querySelector('[data-lane="0"] .card').focus()`);
    await page.press('ArrowRight');
    await page.press('ArrowLeft');
    await page.run(`document.activeElement.click()`);
    await page.until(`!!${ready}`);
    return page;
  };

  it('shows an episode just seen in clear, though its still could not be read before, and on the home over the next one', async () => {
    chunks['/api/artwork/still/6004'] = true;
    const page = await onSeries();
    await page.until(`${third}.querySelector('img').getClientRects().length === 0`);
    assert.match(await page.run(`${third}.textContent`), /Episode 3/);
    await page.run(`document.querySelector('.detail-screen .play').click()`);
    await page.until(`document.querySelector('video')?.currentTime > 0`);
    delete chunks['/api/artwork/still/6004'];
    seen = 5;
    queuedEpisode = { watched: false, resume_file_id: 6005, episode: 4, position_secs: 0, seen_file_id: 6004 };
    for (let i = 0; i < 3 && (await page.run<boolean>(`!!document.querySelector('.scrubber')`)); i++) await page.press('Escape');
    await page.until(`${third}?.classList.contains('watched')`);
    await page.until(clear(`${third}.querySelector('.still img')`));
    assert.match(await page.run(`${third}.textContent`), /3\. Part 4/);
    await page.press('Escape');
    await page.until(`document.querySelector('[data-lane="0"] .scene .words')?.textContent.includes('S02E04')`);
    await page.until(clear(`document.querySelector('[data-lane="0"] .scene img')`));
    assert.match(await page.run(`document.querySelector('[data-lane="0"] .scene img').src`), /\/still\/6004$/);
    await page.close();
  });

  it('reads the page again after an episode seen whose next one did not start, or whose stop failed', async () => {
    for (const failing of ['/api/play', '/api/stop']) {
      seen = 4;
      resumeMs = 70_000;
      const page = await onSeries();
      await page.run(`document.querySelector('.detail-screen .play').click()`);
      await page.until(`document.activeElement?.matches('.next .yes')`);
      seen = 5;
      hostChanges++;
      chunks[failing] = true;
      if (failing === '/api/play') {
        await page.press('Enter');
        await page.until(`!!document.querySelector('.toast')`);
      }
      for (let i = 0; i < 4 && (await page.run<boolean>(`!!document.querySelector('.scrubber')`)); i++) await page.press('Escape');
      await page.until(`!document.querySelector('.scrubber')`);
      await page.until(`${third}?.classList.contains('watched')`);
      await page.close();
      delete chunks[failing];
    }
  });

  it('never blurs a card of the home: an episode seen or started is itself, the next one is the one seen last, else the series', async () => {
    for (const [episode, picture] of [
      [{ watched: true, position_secs: 0 }, 'still/6004'],
      [{ watched: false }, 'still/6004'],
      [{ watched: false, position_secs: 0, seen_file_id: 6003 }, 'still/6003'],
      [{ watched: false, position_secs: 0 }, 'thumb/60'],
    ] as const) {
      queuedEpisode = episode;
      const page = await open('app');
      const card = `document.querySelector('[data-lane="0"] .card')`;
      await page.until(`!!${card}`);
      await page.run(`${card}.focus()`);
      await page.until(`${card}.querySelector('.scene img')?.naturalWidth > 0`);
      assert.equal(await page.run(`${card}.querySelector('.scene img').src.split('/artwork/')[1]`), picture);
      assert.equal(await page.run(`${card}.querySelector('.scene .words').textContent.includes('Part 4')`), episode.watched, 'its name is told once seen');
      await page.close();
    }
  });

  it('lands a title on Play, its default focus, over the summary above it', async () => {
    const page = await open('detail&title=4');
    await page.until(`!!document.querySelector('.overview')`);
    await page.until(`document.activeElement !== document.body`);
    assert.equal(await page.run(`document.activeElement.dataset.focusKey`), 'detail:play');
    await page.close();
  });

  it('keeps the remote on the bar when a tab screen reads nothing, with no Back', async () => {
    const page = await open('app&remote');
    await page.until(`!!document.querySelector('.bar .tab')`);
    const tab = `[...document.querySelectorAll('.bar .tab')].find((t) => t.textContent.includes('Explore'))`;
    await page.run(`${tab}.focus(); ${tab}.click()`);
    await page.until(`!!document.querySelector('.word')`);
    await sleep(300);
    assert.equal(await page.run(`document.activeElement === ${tab}`), true);
    assert.equal(await page.run(`!!document.querySelector('.level-back')`), false);
    await page.close();
  });

  it('offers Back on a person with nothing in the library, the remote on it', async () => {
    const page = await open('person&person=Bo%20Example');
    await page.until(`document.activeElement?.classList.contains('level-back')`);
    assert.equal(await page.run(`document.activeElement.textContent.trim()`), 'Back');
    await page.run(`document.activeElement.click()`);
    assert.equal(await page.run(`window.backs`), 1);
    await page.close();
  });

  it('offers Back on a screen left with nothing to focus once read, and only then', async () => {
    const empty = Promise.withResolvers<void>();
    chunks['/api/row-items'] = empty.promise;
    const page = await open('row');
    await page.until(`!!document.querySelector('.row-screen')`);
    assert.equal(await page.run(`!!document.querySelector('.level-back')`), false, 'nothing while it is read');
    empty.resolve();
    await page.until(`document.activeElement?.classList.contains('level-back')`);
    const box = await page.run<[number, string]>(`[document.activeElement.getBoundingClientRect().top, getComputedStyle(document.activeElement).bottom]`);
    assert.ok(box[0] >= 60 && box[1] === '60px', `on the screen, clear of the overscan inset (${box})`);
    await page.close();
    delete chunks['/api/row-items'];
    rowFilms = films.slice(0, 2);
    const full = await open('row');
    await full.until(`document.activeElement?.tagName === 'BUTTON'`);
    assert.equal(await full.run(`!!document.querySelector('.level-back')`), false, 'a screen with somewhere to land has no Back');
    await full.close();
  });

  it('keeps under the last grid row its gap and the grid run-out', async () => {
    const under = (screen: string) =>
      `(() => { const f = [...document.querySelectorAll('${screen} .frame')].at(-1); return Math.round(document.querySelector('${screen}').getBoundingClientRect().bottom - f.getBoundingClientRect().bottom); })()`;
    const library = await open('find');
    await library.until(`document.querySelectorAll('.title-grid [data-focus-key]').length === 24`);
    await library.run(`document.querySelectorAll('.word')[1].click()`);
    await library.run(`[...document.querySelectorAll('dialog[open] .option')].find((o) => o.textContent.includes('drama')).click()`);
    await library.until(`document.querySelectorAll('.title-grid [data-focus-key]').length === 3`);
    assert.equal(await library.run(under('.find-screen')), 40 + 82, 'a row and its 40, then the run-out');
    await library.close();
    rowFilms = films.slice(0, 10);
    const row = await open('row');
    await row.until(`document.querySelectorAll('.row-screen .frame').length === 10`);
    assert.equal(await row.run(under('.row-screen')), 40 + 82, 'a row of a list as well');
    // the second column: the remote lands on the first card, which lifts
    const pitch = `(() => { const f = document.querySelectorAll('.row-screen .frame'); return Math.round(f[9].getBoundingClientRect().top - f[1].getBoundingClientRect().top); })()`;
    assert.equal(await row.run(pitch), 296 + 40, 'and the rows as far apart');
    await row.close();
  });

  it('reads the proposals as one table of the three windows, the remote on it whole', async () => {
    const page = await open('stats');
    await page.until(`document.querySelectorAll('.stats-screen .line').length === 8`);
    const text = await page.run<string[][]>(`[...document.querySelectorAll('.stats-screen .line')].map((l) => [...l.children].map((c) => c.textContent.trim()))`);
    assert.deepEqual(text, [
      ['', '7 days', '30 days', '90 days'],
      ['Titles played', '7', '30', '90'],
      ['Finished within three days', '6 / 7', '29 / 30', '89 / 90'],
      ['Evenings you took a suggestion', '1 / 2', '1 / 2', '1 / 2'],
      ['Usual time to choose', '-', '1:15', '1:15'],
      ['Suggestions turned down per evening', '0.5', '0.5', '0.5'],
      ['By screen: finished / played', '', '', ''],
      ['Home row, saga', '0 / 0', '0 / 0', '2 / 3'],
    ]);
    // tvOS's table: under the head's rule, a 56 point head line then 67 point lines, 260 point cells to the gutter
    const box = await page.run<number[]>(`(() => { const l = document.querySelectorAll('.stats-screen .line'); const c = l[1].lastElementChild.getBoundingClientRect(); return [l[0].getBoundingClientRect().top, l[1].getBoundingClientRect().top, l[1].getBoundingClientRect().height, c.right, c.width].map(Math.round); })()`);
    assert.deepEqual(box, [197, 253, 67, 1816, 260]);
    assert.equal(await page.run(`document.activeElement.getAttribute('role')`), 'table');
    await page.close();
  });

  it('draws the screens from the theme tokens, and cuts a long row title with an ellipsis', async () => {
    const player = await open('player');
    await player.until(`!!document.querySelector('.failure')`);
    const failure = await player.run(`(() => { const s = getComputedStyle(document.querySelector('.failure')); return s.borderRadius + ' ' + s.paddingTop; })()`);
    assert.equal(failure, '30px 40px', 'the panel radius and the rhythm');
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
    const settings = `[...document.querySelectorAll('.bar .tab')].find((t) => t.textContent.includes('Settings'))`;
    await page.run(`${settings}.focus(); ${settings}.click()`);
    await page.until(`!!document.querySelector('.toast')`);
    assert.equal(await page.run(`document.querySelector('.toast span').textContent`), 'This screen could not be loaded.');
    delete chunks['/src/screens/SettingsScreen.svelte'];
    await page.run(`${settings}.click()`);
    await page.until(`!!document.querySelector('.settings-screen')`);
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
    const film5 = `[...${shown}.querySelectorAll('.below .card')].find((c) => c.getAttribute('aria-label') === 'Film 005')`;
    const size = () => page.run<number>(`parseFloat(getComputedStyle(${shown}.querySelector('.logo .title')).fontSize)`);
    await page.until(`${shown}?.querySelector('.logo .title')?.textContent.includes('Winding') && !!${film5}`);
    assert.equal(await size(), 60);
    // another title over it, played and left: the first one is read again while hidden
    await page.run(`${film5}.click()`);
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
    for (let i = 0; i < 60 && served['/api/detail/151'] < reads + 2; i++) await sleep(50);
    assert.equal(served['/api/detail/151'], reads + 2, 'read again under the other, by its page and by the home');
    await page.press('Escape');
    await page.until(`${shown}?.querySelector('.logo .title')?.textContent.includes('Winding')`);
    await sleep(100);
    assert.equal(await size(), 60, 'fitted again once shown');
    await page.close();
  });

  it('proposes three titles side by side, then three others, and opens the one pressed on Play', async () => {
    queued = true;
    tonight = { ...eveningOf(card(31, 'gamble'), card(30), card(32, 'familiar')), more: films.slice(40, 43), passes_left: 3 };
    chunks['/api/tonight/defer'] = true;
    const page = await open('app');
    const names = () => page.run(`[...document.querySelectorAll('.choice')].map((c) => c.getAttribute('aria-label').split(', ').filter((w) => !/^Ends/.test(w)).join(', '))`);
    await page.until(`document.querySelectorAll('.choice').length === 3`);
    assert.deepEqual(await names(), ['Film 010, 2 min left', 'Film 030, Safe bet', 'Film 031, For a change'], 'what is started, the safe bet in the middle, the gamble');
    const deferred = served['/api/tonight/defer'] ?? 0;
    await page.run(`document.querySelector('[data-focus-key="home:others"]').focus()`);
    await page.press('Enter');
    await page.until(`document.querySelector('.choice').getAttribute('aria-label').startsWith('Film 032')`);
    assert.deepEqual(await names(), ['Film 032, Watch again', 'Film 040', 'Film 041']);
    assert.equal(await page.run(`document.activeElement.dataset.focusKey`), 'home:others', 'the remote stays for another turn');
    await page.press('Enter');
    await reached('/api/tonight/defer', deferred + 1);
    await sleep(100);
    assert.equal(served['/api/tonight/defer'], deferred + 1, 'only the safe bet is passed on, once');
    // around the deck, back to the first three
    for (let i = 0; i < 9 && !(await page.run(`!!document.querySelector('[data-focus-key="home:choice:30"]')`)); i++) await page.press('Enter');
    await page.run(`document.querySelector('[data-focus-key="home:choice:30"]').click()`);
    await page.until(`document.activeElement?.dataset.focusKey === 'detail:play'`);
    await page.press('Enter');
    await page.until(`!!document.querySelector('main[hidden]')`);
    assert.deepEqual(posted.filter((p) => p.path === '/api/stats/launch').at(-1)?.body, { title_id: 30, surface: { surface: 'tonight_safe' } });
    await page.close();
  });

  it('shows the menu of a tall card whole, over the card', async () => {
    tonight = eveningOf(card(30), card(31, 'gamble'));
    const page = await open('app');
    await page.until(`document.querySelector('.choices')?.getAnimations({ subtree: true }).length === 0`);
    await page.run(`document.querySelector('[data-focus-key="home:choice:30"]').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }))`);
    await page.until(`!!document.querySelector('dialog[open]')`);
    const [hidden, top, bottom] = await page.run<number[]>(`(() => {
      const d = document.querySelector('dialog[open]');
      const r = { top: d.offsetTop, bottom: d.offsetTop + d.offsetHeight };
      return [d.scrollHeight - d.clientHeight, r.top, r.bottom];
    })()`);
    assert.equal(hidden, 0, 'every line shows');
    assert.ok(top >= 60 && bottom <= 1020, `clear of the overscan inset (${top}, ${bottom})`);
    await page.close();
  });

  it('opens on three whole choices and the head of the first lane, clear of the overscan inset', async () => {
    const page = await open('app');
    await page.until(`!!document.querySelector('[data-lane="0"] [data-focus-key]')`);
    await page.until(`document.querySelector('.choices').getAnimations({ subtree: true }).length === 0`);
    const [left, top, right, bottom, lane] = await page.run<number[]>(`(() => {
      const at = (s) => document.querySelector(s).getBoundingClientRect();
      const [first, , last] = [...document.querySelectorAll('.choice')].map((c) => c.getBoundingClientRect());
      return [first.left, at('.tonight h1').top - at('.bar').bottom, last.right, last.bottom, at('[data-lane="0"] h2').bottom];
    })()`);
    assert.deepEqual([left, right], [88, 1832]);
    assert.ok(top >= 0, `the question stands under the bar (${top})`);
    assert.ok(bottom < lane && lane <= 1020, `the choices, then the first lane's name (${bottom}, ${lane})`);
    await page.close();
  });

  it('lands a select with nothing focused on the open tab, as the remote does', async () => {
    const page = await open('bar');
    await page.until(`!!document.querySelector('.tab')`);
    await page.press('Enter');
    assert.equal(await page.run(`document.activeElement.getAttribute('aria-current')`), 'page');
    await page.close();
  });

  it('keeps white words readable on glass over a white picture, and every ink over the canvas', async () => {
    const page = await open('bar');
    await page.until(`!!document.querySelector('.glass-panel')`);
    const [tint, ...inks] = await page.run<string[]>(`(() => {
      const s = getComputedStyle(document.querySelector('.glass-panel'));
      const root = getComputedStyle(document.documentElement);
      return [s.backgroundColor, ...['text', 'text-secondary', 'text-muted'].map((v) => root.getPropertyValue('--' + v).trim())];
    })()`);
    const [r, g, b, a] = /\(([^)]+)\)/.exec(tint)![1].split(/[ ,/]+/).map(Number);
    // the brightest of the sheen, at its top edge
    const glass = [r, g, b].map((v) => v * a + 255 * (1 - a)).map((v) => v + (255 - v) * 0.13);
    const lum = (c: number[]) => {
      const [x, y, z] = c.map((v) => (v / 255 <= 0.03928 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
      return 0.2126 * x + 0.7152 * y + 0.0722 * z;
    };
    const contrast = (ink: string, on: number[]) => (lum(ink.slice(1).match(/../g)!.map((h) => parseInt(h, 16))) + 0.05) / (lum(on) + 0.05);
    assert.ok(contrast(inks[0], glass) >= 4.5, `text on glass: ${contrast(inks[0], glass).toFixed(2)}`);
    assert.ok(contrast(inks[1], glass) >= 3, `secondary on glass: ${contrast(inks[1], glass).toFixed(2)}`);
    for (const ink of inks) assert.ok(contrast(ink, [r, g, b]) >= 4.5, `${ink} on the canvas`);
    await page.close();
  });

  // The channel's session the picture on is from, once it has gone on alone and with its sound; and what tells of it:
  // the zapper at a zap, the banner otherwise.
  const airs = (session: string) => `(() => { const [v, more] = document.querySelectorAll('video'); return !more && v?.src.endsWith('session=${session}') && !document.querySelector('.wait') && !v.paused && !v.muted; })()`;
  const bannered = `document.querySelector('.hud:not(.hidden) .heading strong')?.textContent`;
  const chosen = `document.querySelector('.zapper .chosen .words small')?.textContent`;
  const zapped = (from: number) => posted.slice(from).flatMap(({ path }) => /^\/api\/live\/(\w+)\/play$/.exec(path)?.[1] ?? []);

  /** The live player alone, on channel c5; `leave` goes back out of it, each session it opened stopped once. */
  async function openLive(query = '&remote') {
    playlist = kept;
    const from = posted.length;
    const page = await open(`channel${query}`);
    // the fixture reads the list too, before the player
    const reads = `performance.getEntriesByName(new URL('/api/live', location).href).filter((r) => r.responseEnd).length`;
    await page.until(`${reads} >= 2`);
    await page.until(airs('c5'));
    assert.equal(await page.run(reads), 2, 'the player reads the list once');
    const leave = async () => {
      for (let i = 0; i < 3 && !(await page.run(`exits`)); i++) await page.press('Escape');
      assert.equal(await page.run(`exits`), 1);
      for (let i = 0; i < 40 && stopped(from).length < sessions.size; i++) await sleep(50);
      assert.deepEqual(stopped(from).sort(), [...sessions].sort(), 'each session opened is stopped once');
      await page.close();
    };
    return { page, from, leave };
  }

  it('slides the channels by at each press up or down, and opens the last one alone', async () => {
    const { page, from, leave } = await openLive();
    assert.equal(await page.run(bannered), '6Channel 6');
    // down reads the list, and CH+ is the next number
    const names = await page.run(`(async () => {
      const names = [];
      for (const key of ['ArrowDown', 'PageUp', 'ArrowDown', 'PageDown', 'ArrowUp', 'ArrowDown']) {
        dispatchEvent(new KeyboardEvent('keydown', { key }));
        await new Promise(requestAnimationFrame);
        names.push(${chosen});
      }
      return names;
    })()`);
    assert.deepEqual(names, ['7Channel 7', '8Channel 8', '9', '8Channel 8', '7Channel 7', '8Channel 8']);
    await page.until(airs('c7'));
    assert.deepEqual(zapped(from), ['c5', 'c7']);
    assert.equal(await page.run(`document.querySelector('.hud').matches('.hidden')`), true, 'in place of the banner');
    const around = `[...document.querySelectorAll('.zapper button:not(.gone) .number')].map((n) => n.textContent).join()`;
    assert.equal(await page.run(around), '6,7,8,9,10');
    assert.equal(await page.run(`document.querySelector('.zapper .chosen .words').textContent.includes('Next: Programme 8, the Next One')`), true);
    for (let i = 0; i < 9; i++) await page.press('ArrowUp');
    assert.equal(await page.run(around), '27,28,29,30,1', 'round the list');
    await page.until(airs('c28'));
    await page.until(`!document.querySelector('.zapper')`);
    await leave();
  });

  it('stops a channel that answers once another was asked for', async () => {
    const { page, from, leave } = await openLive();
    const late = Promise.withResolvers<void>();
    chunks['/api/live/c6/play'] = late.promise;
    const before = served['/api/live/c6/play'] ?? 0;
    await page.press('ArrowDown');
    for (let i = 0; i < 100 && (served['/api/live/c6/play'] ?? 0) === before; i++) await sleep(50);
    await page.press('ArrowDown');
    await page.until(airs('c7'));
    late.resolve();
    for (let i = 0; i < 100 && !stopped(from).includes('c6'); i++) await sleep(50);
    assert.ok(await page.run(airs('c7')), 'and shows nothing of it');
    await leave();
  });

  it('opens the channel on again when it is gone back to before the next one opens', async () => {
    const { page, from, leave } = await openLive();
    const late = Promise.withResolvers<void>();
    chunks['/api/live/c6/play'] = late.promise;
    const before = served['/api/live/c6/play'] ?? 0;
    await page.press('ArrowDown');
    for (let i = 0; i < 100 && (served['/api/live/c6/play'] ?? 0) === before; i++) await sleep(50);
    await page.press('ArrowUp');
    await page.until(airs('c5.1'));
    late.resolve();
    for (let i = 0; i < 100 && !stopped(from).includes('c6'); i++) await sleep(50);
    assert.ok(await page.run(airs('c5.1')));
    await leave();
  });

  it('keeps the channel on until the next one has a picture, which then takes the sound', async () => {
    const { page, from, leave } = await openLive();
    const media = Promise.withResolvers<void>();
    streams = { c6: '/tests/browser/clip.webm' };
    chunks['/tests/browser/clip.webm'] = media.promise;
    await page.press('ArrowDown');
    await page.until(`document.querySelectorAll('video').length === 2`);
    const pair = `[...document.querySelectorAll('video')].map((v) => [v.paused || !v.currentTime, v.muted])`;
    await sleep(500);
    assert.deepEqual(await page.run(pair), [[false, false], [true, true]]);
    assert.equal(await page.run(`getComputedStyle(document.querySelectorAll('video')[1]).backgroundColor`), 'rgba(0, 0, 0, 0)', 'the one on is seen through it');
    assert.deepEqual(stopped(from), []);
    media.resolve();
    await page.until(airs('c6'));
    assert.deepEqual(stopped(from), ['c5']);
    await leave();
  });

  const SILENT = 'This channel is not answering.';
  const told = `document.querySelector('.hud:not(.hidden) .heading > :last-child')?.textContent`;

  it('says over black that a channel does not answer, which is tried again on a press and zapped past', async () => {
    const { page, from, leave } = await openLive();
    chunks['/api/live/c6/play'] = true;
    await page.press('ArrowDown');
    await page.until(`${told} === '${SILENT}' && !document.querySelector('video')`);
    assert.equal(await page.run(bannered), '7Channel 7');
    assert.deepEqual(stopped(from), ['c5']);
    // one that opens and never shows a picture
    const media = Promise.withResolvers<void>();
    delete chunks['/api/live/c6/play'];
    streams = { c6: '/tests/browser/clip.webm' };
    chunks['/tests/browser/clip.webm'] = media.promise;
    await page.run(`(() => { const real = setTimeout; window.setTimeout = (f, ms, ...rest) => real(f, ms === 12000 ? 600 : ms, ...rest); })()`);
    await page.press('Enter');
    await page.until(`document.querySelectorAll('video').length === 1`);
    await page.until(`${told} === '${SILENT}' && !document.querySelector('video')`);
    await page.press('ArrowDown');
    assert.equal(await page.run(`document.querySelector('.zapper .chosen strong').textContent`), 'Programme 8');
    await page.until(airs('c7'));
    media.resolve();
    // the remote leaves the star, and nothing of the channel before is left over it
    chunks['/api/live/c8/play'] = true;
    await page.press('Escape');
    await page.press('Enter');
    await page.until(`document.activeElement.matches('.icons .round')`);
    await page.run(`document.querySelector('video').dispatchEvent(new Event('waiting'))`);
    await page.until(`!!document.querySelector('.wait')`);
    await page.press('ArrowDown');
    await page.until(`${told} === '${SILENT}'`);
    assert.equal(await page.run(`!!document.querySelector('.wait')`), false);
    delete chunks['/api/live/c8/play'];
    await page.press('Enter');
    await page.until(airs('c8'));
    await leave();
  });

  it('opens the zapper on left, keeps the channel on while Select is held there, and closes it on a press', async () => {
    const { page, from, leave } = await openLive();
    await page.press('ArrowLeft');
    await page.until(`${chosen} === '6Channel 6'`);
    assert.ok(await page.run(airs('c5')), 'the channel goes on');
    assert.deepEqual(await page.run(`[...document.querySelectorAll('.zapper .bar')].filter((b) => b.checkVisibility({ visibilityProperty: true }) && b.closest('.chosen')).map((b) => !!b.closest('.time'))`), [true], 'one bar, beside its hours');
    // the row chosen sinks under Select until the press has kept the channel
    await page.run(`(() => {
      window.sunk = [];
      const row = document.querySelector('.zapper .chosen');
      new MutationObserver(() => sunk.push(row.matches('[data-pressed]'))).observe(row, { attributeFilter: ['data-pressed'] });
      addEventListener('keyup', () => sunk.push('up'), { once: true });
    })()`);
    await page.press('Enter', 700);
    assert.deepEqual(await page.run(`sunk`), [true, false, 'up']);
    await page.until(`document.querySelector('.status-pill')?.textContent.trim() === 'Channel 6: added to My Channels'`);
    assert.deepEqual(posted.findLast((p) => p.path.endsWith('/favourite')), { path: '/api/live/c5/favourite', body: { on: true } });
    assert.ok(await page.run(`!!document.querySelector('.zapper')`), 'a press held leaves it');
    await page.until(`!!document.querySelector('.zapper .chosen .words svg')`);
    await page.press('ArrowDown');
    await page.press('ArrowDown');
    await page.press('Enter');
    await page.until(`!document.querySelector('.zapper')`);
    await page.until(airs('c7'));
    assert.deepEqual(zapped(from), ['c5', 'c7'], 'opened once, at the press');
    for (const key of ['ArrowLeft', 'Escape']) {
      await page.press('ArrowLeft');
      await page.run(`void dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', repeat: true }))`);
      // whole: one still coming in goes in no time
      await page.until(`getComputedStyle(document.querySelector('.zapper') ?? document.body).opacity === '1' && !!document.querySelector('.zapper')`);
      assert.equal(await page.run(`${pressed(key)}.then(() => document.querySelector('.zapper')?.inert)`), true, 'it fades out');
      await page.until(`!document.querySelector('.zapper')`);
    }
    assert.deepEqual([await page.run(`exits`), zapped(from).length], [0, 2]);
    await page.send('Emulation.setEmulatedMedia', { features: [{ name: 'prefers-reduced-motion', value: 'reduce' }] });
    for (const shown of [true, false]) {
      await page.press('ArrowLeft');
      assert.equal(await page.run(`!!document.querySelector('.zapper')`), shown, 'at once where motion is reduced');
    }
    await leave();
  });

  it('has the five rows of the zapper on any screen, and the words of the star clear of the title', async () => {
    lineup = channels().map((c) => ({ ...c, now: c.now && { ...c.now, title: 'A Title That Goes On and On '.repeat(8) } }));
    const { page, leave } = await openLive('&remote&lang=fr');
    for (const [width, height] of [[1920, 1080], [844, 390]]) {
      await sized(page, width, height);
      await page.press('ArrowLeft');
      await page.until(`innerHeight === ${height} && document.querySelectorAll('.zapper button').length === 7`);
      await sleep(500);
      const cut = `[...document.querySelectorAll('.zapper button:not(.gone) .shot, .zapper button:not(.gone) .words')].map((e) => e.getBoundingClientRect()).filter(({ top, bottom }) => top < 0 || bottom > innerHeight).length`;
      assert.equal(await page.run(cut), 0, `at ${width}x${height}`);
      await page.press('ArrowLeft');
      await page.press('Enter');
      await page.until(`document.activeElement.matches('.icons .round')`);
      await sleep(600);
      assert.ok(await page.run(`${box('.icons .round:last-child .name')}.bottom <= ${box('.heading')}.top`), `at ${width}x${height}`);
      await page.press('Escape');
    }
    await leave();
  });

  it('shows the channel on in a zapper asked for before the list was read', async () => {
    const list = Promise.withResolvers<void>();
    const page = await openChannel(list.promise);
    await page.press('ArrowLeft');
    await page.until(`document.querySelectorAll('.zapper button').length === 1 && ${chosen} === '2Channel 2'`);
    list.resolve();
    await page.until(`document.querySelectorAll('.zapper button').length > 4 && ${chosen} === '2Channel 2'`);
    await page.close();
  });

  it('moves the details for a summary alone, the star with them', async () => {
    const { page, leave } = await openLive();
    await page.run(`(() => {
      const top = (at) => document.querySelector(at).getBoundingClientRect().top;
      window.tops = [];
      const look = () => { tops.push([top('.panel'), top('.panel') - top('.icons')].map(Math.round).join()); requestAnimationFrame(look); };
      look();
    })()`);
    const seen = async () => (await page.run<string[]>(`[...new Set(tops.splice(0))]`)).map((t) => t.split(',').map(Number));
    await page.press('Enter');
    await page.until(`!!document.querySelector('.panel .summary')`);
    await sleep(500);
    const up = await seen();
    assert.ok(up.length > 2, 'it glides');
    assert.equal(new Set(up.map(([, apart]) => apart)).size, 1, 'the star goes with it');
    await leave();
  });

  it('goes to the channel watched before on right, or on Play in the zapper, and again to come back', async () => {
    const { page, from, leave } = await openLive();
    await page.press('ArrowRight');
    for (const key of ['ArrowDown', 'ArrowDown']) await page.press(key);
    await page.until(airs('c7'));
    await page.press(' ');
    await page.until(airs('c5.2'));
    await page.press('ArrowRight');
    await page.until(airs('c7.3'));
    assert.deepEqual(zapped(from), ['c5', 'c7', 'c5', 'c7'], 'none before the first one, nor those passed by');
    await leave();
  });

  it('freezes the picture on a pause, and comes back live from one or from the background', async () => {
    const { page, leave } = await openLive();
    const frozen = `document.querySelectorAll('video').length === 1 && document.querySelector('video').paused && !!document.querySelector('.hud:not(.hidden) .mark')`;
    const back = `document.dispatchEvent(new Event('visibilitychange'))`;
    await page.press(' ');
    await page.until(frozen);
    await page.run(back);
    await sleep(300);
    assert.ok(await page.run(frozen), 'a pause outlives the background');
    await page.press(' ');
    await page.until(airs('c5.1'));
    // the engine pauses a page put aside
    await page.run(`document.querySelector('video').pause()`);
    await page.run(back);
    await page.until(airs('c5.2'));
    await leave();
  });

  it('opens a stream that ended once again, and says the channel is dead when that one ends as soon', async () => {
    const { page, leave } = await openLive();
    const end = `document.querySelector('video').dispatchEvent(new Event('ended'))`;
    await page.run(end);
    await page.until(airs('c5.1'));
    await page.run(end);
    await page.until(`${told} === '${SILENT}' && !document.querySelector('video')`);
    await leave();
  });

  it('tells of the program on select, the star under the remote, and leaves the channel on the second back', async () => {
    const { page, from } = await openLive();
    await page.press('Enter');
    await page.until(`document.querySelector('.panel .summary')?.textContent === 'What Programme 6 is about.' && document.activeElement.textContent.trim() === 'Add to My Channels'`);
    await page.press('Enter');
    await page.until(`document.activeElement.textContent.trim() === 'Remove from My Channels'`);
    assert.deepEqual(posted.findLast((p) => p.path.endsWith('/favourite')), { path: '/api/live/c5/favourite', body: { on: true } });
    await page.press('Escape');
    assert.deepEqual(await page.run(`[document.querySelector('.hud').matches('.hidden'), exits]`), [true, 0]);
    await page.press('Escape');
    assert.equal(await page.run(`exits`), 1);
    for (let i = 0; i < 40 && stopped(from).length < sessions.size; i++) await sleep(50);
    assert.deepEqual(stopped(from).sort(), [...sessions].sort());
    await page.close();
  });

  it('hides what tells of the channel by itself, and wakes for nothing while nothing is shown', async () => {
    const { page, leave } = await openLive();
    const hidden = `document.querySelector('.hud').matches('.hidden') && !document.querySelector('.zapper')`;
    await page.until(hidden);
    await page.run(`(() => {
      window.ticks = new Set();
      const [set, clear] = [setInterval, clearInterval];
      window.setInterval = (...rest) => { const id = set(...rest); ticks.add(id); return id; };
      window.clearInterval = (id) => { ticks.delete(id); clear(id); };
    })()`);
    await page.press('ArrowDown');
    assert.deepEqual(await page.run(`[${hidden}, ticks.size]`), [false, 1]);
    await page.until(airs('c6'));
    await page.until(hidden);
    assert.equal(await page.run(`ticks.size`), 0);
    // a pause keeps it, but not while the page is put aside
    await page.press(' ');
    for (const [on, ticks] of [[false, 1], [true, 0], [false, 1]] as const) {
      await putAside(page, on);
      assert.equal(await page.run(`ticks.size`), ticks);
    }
    await leave();
  });

  it('changes nothing for a brush of the remote over the picture of a channel, and leaves it to the zapper', async () => {
    const { page, leave } = await openLive();
    await page.run(`${thumb}; document.documentElement.classList.add('remote')`);
    assert.equal(await page.run(`thumb('touchstart'), thumb('touchmove', 0, 60)`), false, 'the arrow it would make is taken');
    await page.press('ArrowLeft');
    await page.until(`!!document.querySelector('.zapper')`);
    assert.equal(await page.run(`thumb('touchstart'), thumb('touchmove', 0, 60)`), true);
    await leave();
  });

  it('changes channel under a finger slid across, and gives it buttons for a tap', async () => {
    const { page, leave } = await openLive('');
    await asIpad(page);
    const video = `document.querySelector('video')`;
    await page.swipe([800, 400], [500, 410]);
    await page.until(airs('c6'));
    await page.swipe([500, 400], [800, 410]);
    await page.until(airs('c5.2'));
    await page.swipe([1000, 300], [1000, 550]);
    await page.until(`document.querySelector('.status-pill')?.ariaLabel === 'Volume 50%' && Math.round(${video}.volume * 100) === 50`);
    await page.swipe([900, 100], [600, 110]);
    await page.until(airs('c6.3'));
    assert.equal(await page.run(`${video}.volume.toFixed(1)`), '0.5', 'the sound set is the next channel\'s too');
    const tap = (at: string, across = 0.5) => page.run<{ x: number; y: number }>(`(({ left, top, width, height }) => ({ x: left + width * ${across}, y: top + height / 2 }))(document.querySelector('${at}').getBoundingClientRect())`).then((point) =>
      page.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [point] }).then(() => page.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] })));
    // the picture beside the rows closes them
    await page.until(`!!document.querySelector('.zapper')`);
    await tap('.zapper', 0.95);
    await page.until(`!document.querySelector('.zapper')`);
    await page.swipe([200, 300], [200, 550]);
    await page.until(`document.querySelector('.status-pill')?.ariaLabel === 'Brightness 40%'`);
    // the buttons, once they have risen over the summary
    const risen = `document.querySelector('.raised .icons')?.getAnimations().length === 0`;
    await tap('video');
    await page.until(`${risen} && ['.exit', '.icons'].every((c) => getComputedStyle(document.querySelector(c)).opacity === '1')`);
    await tap('.channels');
    await page.until(`document.querySelectorAll('.zapper button').length > 4`);
    await tap('.zapper .chosen + button');
    await page.until(airs('c7'));
    await tap('.zapper', 0.95);
    await page.until(`!document.querySelector('.zapper')`);
    await tap('video');
    await page.until(`getComputedStyle(document.querySelector('.exit')).pointerEvents === 'auto'`);
    await tap('.exit');
    await page.until(`exits === 1`);
    await page.close();
  });

  // a phone upright, two on their side, a tablet both ways
  const HELD: [number, number, Insets][] = [
    [402, 874, { top: 62, right: 0, bottom: 34, left: 0 }],
    [874, 402, { top: 0, right: 62, bottom: 21, left: 62 }],
    [956, 440, { top: 0, right: 62, bottom: 21, left: 62 }],
    [834, 1194, { top: 24, right: 0, bottom: 20, left: 0 }],
    [1194, 834, { top: 24, right: 0, bottom: 20, left: 0 }],
  ];

  /** Opens every screen of the app with `start`, and what stands over it; `look` is given each one, nothing moving. */
  async function visit(start: (screen: string) => ReturnType<typeof open>, look: (page: Awaited<ReturnType<typeof open>>, name: string) => Promise<void>) {
    let page!: Awaited<ReturnType<typeof open>>;
    const click = (at: string, n = 0) => page.run(`document.querySelectorAll('${at}')[${n}].click()`);
    const has = (at: string) => `!!document.querySelector('${at}')`;
    const show = async (name: string, until: string) => {
      await page.until(until);
      await look(page, name);
    };
    const go = async (screen: string, name: string, until: string) => {
      await page?.close();
      page = await start(screen);
      await page.run(`document.head.insertAdjacentHTML('beforeend', '<style>*, *::before, *::after { transition: none !important; animation: none !important }</style>')`);
      await show(name, until);
    };
    playerPrefs = {};
    playlist = kept;
    lineup = channels().map((c) => ({ ...c, now: c.now && { ...c.now, summary: 'What it is about, told at length. '.repeat(12) } }));
    queued = reviewed = true;
    tonight = { ...eveningOf(card(31, 'gamble'), card(30), card(32, 'familiar')), more: films.slice(40, 43), passes_left: 3 };
    rowFilms = films.slice(0, 40);
    trailer = '/tests/browser/long.webm';

    const video = `document.querySelector('.player-root video')`;
    const paused = `(${video}?.readyState >= 2 && (${video}.pause(), true))`;
    const menu = has('dialog[open] .option');
    await go('app', 'the home', `document.querySelectorAll('.choice').length === 3`);
    await page.run(`document.querySelector('.choice').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }))`);
    await show('the menu of a card', menu);
    await page.press('Escape');
    await click('.pill .tab', 1);
    await show('live television', has('.rows .card'));
    await click('.live-screen nav button', 1);
    await show('the guide', has('.guide .line'));
    // said for good
    await page.run(`(() => {
      const { setTimeout } = window;
      window.setTimeout = () => 0;
      document.querySelector('.guide [data-channel]').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
      window.setTimeout = setTimeout;
    })()`);
    await show('a channel kept', has('.status-pill'));
    await click('.pill .tab', 2);
    await show('the films', has('.title-grid .card'));
    await click('.word');
    await show('a menu of the sentence', menu);
    await page.press('Escape');
    await click('.pill .tab', 3);
    await show('the settings', has('.settings-screen .source'));
    await click('.settings-screen .source');
    await show('a source', has('.settings-screen .back'));
    await click('.settings-screen .back');
    await click('.settings-screen .door');
    await show('the advanced settings', has('.settings-screen .back'));
    await click('.settings-screen .back');
    await click('[data-opens="add"]');
    for (const [n, kind] of ['Plex', 'Jellyfin', 'a folder', 'a playlist'].entries()) {
      await click('.kinds .chip', n);
      await show(`what adds ${kind}`, has('.settings-screen .setting-card'));
    }
    await click('.kinds .chip');
    await click('.setting-card .btn');
    await show('a code to type', has('.plex-code'));
    plexLinked = true;
    await show('the servers of an account', `document.querySelectorAll('.setting-card .door').length === 2`);
    await click('.pill .tab');
    await click('.see-all');
    await show('a row', has('.row-screen .card'));
    await click('.row-screen .card', 4);
    await page.until(has('[data-focus-key="detail:trailer"]'));
    await click('[data-focus-key="detail:trailer"]');
    await page.until(paused);
    await show('a trailer', has('.hud:not(.hidden)'));
    await click('.exit');
    await page.until(`!${video}`);
    const play = Promise.withResolvers<void>();
    chunks['/api/play'] = play.promise;
    await click('.detail-screen .play');
    await show('a film awaited', has('dialog[open] .back'));
    chunks['/api/play'] = true;
    await page.press('Escape');
    await click('.detail-screen .play');
    await show('a film refused', has('.toast'));
    play.resolve();

    await go('search', 'the search', has('.search-screen .query'));
    await page.run(`(() => { const q = document.querySelector('.query'); q.value = 'film'; q.dispatchEvent(new Event('input', { bubbles: true })); })()`);
    await show('what is found', has('.search-screen .card'));
    await go('stats', 'the figures of the proposals', has('.stats-screen .line'));
    await go('person', 'a person', has('.row-band .card'));
    await go('detail&title=4', 'a film', has('.overview:enabled'));
    await click('.overview');
    await show('its summary', has('.reader[open]'));
    aired = wholeSeason;
    leftDays = 1;
    await go('detail&title=60', 'the episodes', has('.episode'));
    seen = 24;
    leftDays = 35;
    await go('detail&title=60', 'a recap', has('.recap'));

    await go('player&episode', 'an episode', `${paused} && ${has('.hud:not(.hidden)')}`);
    await page.press('i');
    await show('its figures', has('.stats'));
    await page.press('i');
    await page.press('m');
    await show('its sound', has('.status-pill'));
    await click('.player-root [data-opens]');
    await show('a menu of the player', menu);
    await page.press('Escape');
    await page.run(`${video}.currentTime = 70`);
    await show('the next episode', has('.next .yes'));
    await go('player&clip&intro', 'a film with an intro', `${paused} && ${has('.skip-pill')}`);
    await page.run(`${video}.dispatchEvent(new Event('ended'))`);
    await show('a question', has('.ask button'));
    await go('player', 'a film that failed', has('.failure button'));

    await go('channel', 'a channel', paused);
    await click('.player-root');
    await show('what a channel is on', has('.raised .summary'));
    await click('.icons .channels');
    await show('its zapper', `document.querySelectorAll('.zapper button').length > 4`);
    await page.close();
  }

  it('keeps each control and each word at rest clear of what a phone and a tablet keep for themselves', async () => {
    const faults: string[] = [];
    const start = async (screen: string) => {
      const page = await open(screen);
      await page.send('Emulation.setTouchEmulationEnabled', { enabled: true, maxTouchPoints: 5 });
      await page.send('Emulation.setDeviceMetricsOverride', { width: HELD[0][0], height: HELD[0][1], deviceScaleFactor: 1, mobile: true });
      await page.run(`void (window.old = true, location.reload())`);
      await page.until(`!window.old && document.body?.childElementCount > 0 && matchMedia('(any-pointer: coarse)').matches`);
      return page;
    };
    await visit(start, async (page, name) => {
      for (const [width, height, insets] of HELD) {
        await page.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: true });
        await page.send('Emulation.setSafeAreaInsetsOverride', { insets });
        await page.until(`innerWidth === ${width} && innerHeight === ${height}`);
        for (const end of [false, true]) {
          const under = await page.run<string[]>(`import('/tests/browser/insets.ts').then(async ({ under, scrollAll }) => { scrollAll(${end}); await new Promise(requestAnimationFrame); return under(${JSON.stringify(insets)}); })`);
          faults.push(...under.map((fault) => `${name}, ${width}x${height}: ${fault}`));
        }
      }
    });
    assert.deepEqual(faults, []);
  });

  it('is laid out on a television as if the system kept nothing of the screen', async () => {
    const placed = async (page: Awaited<ReturnType<typeof open>>, side: number, end: number) => {
      await page.send('Emulation.setSafeAreaInsetsOverride', { insets: { top: end, right: side, bottom: end, left: side } });
      return page.run<string[]>(`new Promise(requestAnimationFrame).then(() => [...document.body.querySelectorAll('*')].map((e) => {
        const { x, y, width, height } = e.getBoundingClientRect();
        return e.tagName + '.' + e.className + ' ' + [x, y, width, height].join();
      }))`);
    };
    let count = 0;
    await visit((screen) => open(`${screen}&remote`), async (page, name) => {
      let moved: string[] = [];
      // what is still being read may land between the two
      for (let i = 0; i < 10 && (i === 0 || moved.length); i++) {
        const before = await placed(page, 0, 0);
        moved = (await placed(page, 80, 60)).filter((box, at) => box !== before[at]);
      }
      assert.deepEqual(moved.slice(0, 5), [], name);
      count++;
    });
    assert.ok(count > 20);
  });
});
