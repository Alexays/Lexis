import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import {
  ApiError,
  buildArtworkUrl,
  buildSubtitleUrl,
  createApiClient,
  extractBootAuth,
  resolvePlayUrl,
} from '../src/lib/api.ts';
import {
  pickBestCandidate,
  type Box,
  type SpatialCandidate,
} from '../src/lib/focus.ts';
import {
  formatDuration,
  formatEpisodeCode,
  formatEpisodeHeading,
  formatEpisodeLabel,
  formatHomeReason,
  formatRelativeTime,
  formatTimecode,
  mediaBadges,
  trackNames,
} from '../src/lib/format.ts';
import { CATALOG, loadCatalog, translate } from '../src/lib/i18n.ts';
import { WORDS as liveWords } from '../src/lib/liveWords.ts';
import { WORDS as rowWords } from '../src/lib/rowWords.ts';
import { WORDS as settingsWords } from '../src/lib/settingsWords.ts';

await loadCatalog('fr');
const fr = CATALOG.fr ?? {};
import {
  applyCueTimingOffset,
  clampSubtitleOffset,
  computeBufferedAhead,
  forcedTrack,
  formatSubtitleOffset,
  matchPreferredTrack,
  normalizeLangCode,
  sanitizePlayerPrefs,
  trackKeys,
  type CueLike,
} from '../src/lib/prefs.ts';
import type { Lang } from '../src/lib/types.ts';

describe('i18n EN/FR catalog parity', () => {
  it('has identical key sets in English and French with non-empty values', () => {
    for (const words of [{ en: CATALOG.en, fr }, settingsWords, liveWords, rowWords] as Record<Lang, Record<string, string>>[]) {
      const enKeys = Object.keys(words.en).sort();
      const frKeys = Object.keys(words.fr).sort();
      assert.deepEqual(enKeys, frKeys);
      for (const key of enKeys) {
        assert.ok(words.en[key].trim().length > 0, `empty en value for ${key}`);
        assert.ok(words.fr[key].trim().length > 0, `empty fr value for ${key}`);
      }
    }
  });

  it('interpolates placeholders and plural forms cleanly in EN and FR', () => {
    assert.equal(translate('en', 'find.count.movie', { n: 1 }), '1 movie in your library');
    assert.equal(translate('en', 'find.count.movie', { n: 42 }), '42 movies in your library');
    assert.equal(translate('fr', 'find.count.show', { n: 1 }), '1 série dans votre bibliothèque');
    assert.equal(translate('fr', 'find.count.show', { n: 0 }), '0 série dans votre bibliothèque');
    assert.equal(translate('en', 'find.count.movie', { n: 0 }), '0 movies in your library');
    assert.equal(translate('fr', 'find.count.show', { n: 42 }), '42 séries dans votre bibliothèque');
    assert.equal(translate('fr', 'settings.titlesCount', { n: 1 }), '1 titre');
  });
});

describe('spatial focus navigation math', () => {
  const mkBox = (left: number, top: number, w = 180, h = 270): Box => ({
    left,
    top,
    right: left + w,
    bottom: top + h,
    width: w,
    height: h,
  });

  const grid: SpatialCandidate<string>[] = [
    { item: 'r0c0', rect: mkBox(0, 0) },
    { item: 'r0c1', rect: mkBox(200, 0) },
    { item: 'r0c2', rect: mkBox(400, 0) },
    { item: 'r1c0', rect: mkBox(0, 320) },
    { item: 'r1c1', rect: mkBox(200, 320) },
    { item: 'r1c2', rect: mkBox(400, 320) },
    { item: 'hidden', rect: mkBox(100, 0, 0, 0) },
  ];

  it('moves cleanly right, left, down, and up across a poster grid', () => {
    const candsFrom = (id: string) => grid.filter((c) => c.item !== id);
    const boxOf = (id: string) => grid.find((c) => c.item === id)!.rect;

    assert.equal(pickBestCandidate(boxOf('r0c0'), candsFrom('r0c0'), 'right'), 'r0c1');
    assert.equal(pickBestCandidate(boxOf('r0c1'), candsFrom('r0c1'), 'left'), 'r0c0');
    assert.equal(pickBestCandidate(boxOf('r0c1'), candsFrom('r0c1'), 'down'), 'r1c1');
    assert.equal(pickBestCandidate(boxOf('r1c2'), candsFrom('r1c2'), 'up'), 'r0c2');
    assert.equal(pickBestCandidate(boxOf('r0c0'), candsFrom('r0c0'), 'left'), null);
    assert.equal(pickBestCandidate(boxOf('r0c0'), candsFrom('r0c0'), 'up'), null);
    const right = grid.filter((c) => c.item === 'r1c1');
    assert.equal(pickBestCandidate(boxOf('r0c0'), right, 'right'), null, 'the end of a line is not left for another');
  });
});

describe('API client token handling & URL builders', () => {
  it('extracts and strips ?token= and ?api= cleanly on boot', () => {
    const auth = extractBootAuth('http://127.0.0.1:48120/?token=deadbeef1234&keep=1#top');
    assert.equal(auth.token, 'deadbeef1234');
    assert.equal(auth.apiBase, '');
    assert.equal(auth.cleanUrl, '/?keep=1#top');

    const dev = extractBootAuth('http://localhost:5173/?token=abc&api=http://127.0.0.1:48120/');
    assert.equal(dev.token, 'abc');
    assert.equal(dev.apiBase, 'http://127.0.0.1:48120');
    assert.equal(dev.cleanUrl, '/');
  });

  it('builds artwork URLs with token and preserves opaque stitch-source URLs', () => {
    assert.equal(
      buildArtworkUrl('poster', 42, 'tok123', ''),
      '/api/artwork/poster/42?token=tok123',
    );
    assert.equal(
      buildSubtitleUrl('/api/subtitles/sess1/0', 'tok123', ''),
      '/api/subtitles/sess1/0?token=tok123',
    );
    assert.equal(
      buildSubtitleUrl('/api/subtitles/sess1/1', 'tok123', 'http://127.0.0.1:48120'),
      'http://127.0.0.1:48120/api/subtitles/sess1/1?token=tok123',
    );
    assert.equal(
      resolvePlayUrl(
        { url: 'stitch-source:0123456789abcdef/sess1', is_stitch_source: true },
        'tok123',
      ),
      'stitch-source:0123456789abcdef/sess1',
    );
    assert.equal(
      resolvePlayUrl(
        { url: '/api/media/sess1', is_stitch_source: false },
        'tok123',
        'http://127.0.0.1:48120',
      ),
      'http://127.0.0.1:48120/api/media/sess1?token=tok123',
    );
  });

  it('attaches Authorization Bearer header and throws structured ApiError', async () => {
    let seenAuth = '';
    const mockFetch = (async (_input: string | URL | Request, init?: RequestInit) => {
      seenAuth = (init?.headers as Record<string, string>)['Authorization'] ?? '';
      return new Response(
        JSON.stringify({ error: 'not_found', message: 'title missing' }),
        { status: 404, headers: { 'Content-Type': 'application/json' } },
      );
    }) as typeof fetch;

    const client = createApiClient({ token: 'secret_tok', fetchImpl: mockFetch });
    await assert.rejects(
      () => client.detail(999),
      (err: unknown) => {
        assert.ok(err instanceof ApiError);
        assert.equal(err.status, 404);
        assert.equal(err.code, 'not_found');
        return true;
      },
    );
    assert.equal(seenAuth, 'Bearer secret_tok');
  });

  it('posts Jellyfin credentials to /api/sources/jellyfin with auth header', async () => {
    let seenUrl = '';
    let seenBody = '';
    const mockFetch = (async (input: string | URL | Request, init?: RequestInit) => {
      seenUrl = String(input);
      seenBody = String(init?.body ?? '');
      return new Response(
        JSON.stringify({ id: 'jellyfin', sources: [] }),
        { status: 200, headers: { 'Content-Type': 'application/json' } },
      );
    }) as typeof fetch;

    const client = createApiClient({ token: 'tok123', fetchImpl: mockFetch });
    const res = await client.addJellyfinSource({
      serverUrl: 'https://media.example.com:8920',
      username: 'viewer',
      password: 'pw',
    });
    assert.equal(res.id, 'jellyfin');
    assert.equal(seenUrl, '/api/sources/jellyfin');
    assert.deepEqual(JSON.parse(seenBody), {
      server_url: 'https://media.example.com:8920',
      username: 'viewer',
      password: 'pw',
      scan: true,
    });

    await client.addJellyfinSource({
      serverUrl: 'https://media.example.com',
      username: 'viewer',
      password: '',
      apiKey: 'key-1',
    });
    assert.equal(JSON.parse(seenBody).api_key, 'key-1');
  });
});

describe('format helpers', () => {
  it('formats durations, timecodes, episode codes, badges, and row reasons', () => {
    assert.equal(formatDuration(5400, 'en'), '1h 30m');
    assert.equal(formatDuration(5400, 'fr'), '1\u00a0h\u00a030');
    assert.equal(formatDuration(7200, 'fr'), '2\u00a0h');
    assert.equal(formatTimecode(3725), '1:02:05');
    assert.equal(formatEpisodeCode(2, 5, 'en'), 'S02E05');
    assert.equal(formatEpisodeCode(2, 5, 'fr'), 'S02É05');
    assert.deepEqual(
      mediaBadges({
        video_resolution: '4k',
        video_codec: 'hevc',
        dynamic_range: 'dolby_vision',
        audio_codec: 'eac3',
        audio_channels: 6,
        atmos: true,
        audio_languages: ['en'],
        subtitle_languages: ['fr'],
      }),
      ['4K', 'Dolby Vision', 'Atmos', 'HEVC'],
    );
    assert.equal(
      formatHomeReason({ type: 'because_you_watched', seed: 'Solaris', seed_id: 7 }, 'en').title,
      'Because You Watched Solaris',
    );
  });

  it('names a track in everyday words, its codec left out, two alike told apart', () => {
    const track = (language: string, label: string) => ({ language, label });
    assert.deepEqual(
      trackNames([track('fre', 'FR VFi : EAC3 5.1'), track('fre', 'FR VFQ : AC3 5.1'), track('eng', 'EN VO : TrueHD 7.1 Atmos'), track('eng', 'Commentary')], 'fr'),
      ['Français', 'Français, Québec', 'Anglais, version originale', 'Anglais, commentaires'],
    );
    assert.deepEqual(
      trackNames([track('fr', 'FR Forced : SRT'), track('fr', 'FR Full : SRT'), track('fr', 'FR SDH'), track('en', '')], 'fr'),
      ['Français, passages en langue étrangère', 'Français', 'Français, sourds et malentendants', 'Anglais'],
    );
    assert.deepEqual(trackNames([track('en', 'DTS 5.1'), track('en', 'Stereo'), track('en', 'Stereo')], 'en'), ['English, 5.1', 'English, Stereo', 'English, Stereo 2']);
    assert.deepEqual(trackNames([track('und', 'Main mix'), track('', ''), track('zz', '')], 'en'), ['Main mix', 'Track 2', 'Track 3']);
  });

  it('finds the subtitles of the foreign passages in the language heard', () => {
    const tracks = [['fr', 'FR Full'], ['en', 'EN Forced'], ['fre', 'FR Forced : SRT']].map(([language, label]) => ({ language, label }));
    assert.deepEqual(['fr', 'eng', 'ja', ''].map((heard) => forcedTrack(tracks, heard)), [2, 1, -1, -1]);
  });

  it('anonymizes unwatched episode headings and labels unless spoilers are shown', () => {
    const unwatched = {
      file_id: 1, title_id: 1, name: 'Show.S02E05.mkv', title: 'The Big Twist', summary: '',
      season: 2, episode: 5, year: null, watched: false, resume_position_secs: 0, resume_duration_secs: 0, runtime_secs: 2400,
    };
    const watched = { ...unwatched, watched: true };
    const unnumbered = { ...unwatched, season: null, episode: null };

    assert.equal(formatEpisodeHeading(unwatched, 'en', true), 'Episode 5');
    assert.equal(formatEpisodeHeading(unwatched, 'fr', true), 'Épisode 5');
    assert.equal(formatEpisodeHeading(unnumbered, 'en', true), 'Episode');
    assert.equal(formatEpisodeHeading(unnumbered, 'fr', true), 'Épisode');
    assert.equal(formatEpisodeHeading(watched, 'en', true), '5. The Big Twist');
    assert.equal(formatEpisodeHeading(unwatched, 'en', false), '5. The Big Twist');
    assert.equal(formatEpisodeLabel(unwatched, 'fr', true), 'S02É05');
    assert.equal(formatEpisodeLabel(unnumbered, 'fr', true), 'Épisode');
    assert.equal(formatEpisodeLabel(watched, 'fr', true), 'S02É05 · The Big Twist');
    assert.equal(formatEpisodeLabel(unwatched, 'en', false), 'S02E05 · The Big Twist');
  });

  it('counts a moment ago as a minute, as tvOS does', () => {
    assert.equal(formatRelativeTime(1000, 'en', 1010), '1 minute ago');
    assert.equal(formatRelativeTime(1000, 'fr', 1000 + 3 * 60), 'il y a 3 minutes');
  });
});

describe('player preferences, subtitle sync, and buffer helpers', () => {
  it('shifts subtitle cues cleanly without cumulative drift and resets exactly', () => {
    const cues: CueLike[] = [
      { startTime: 1.0, endTime: 3.5 },
      { startTime: 10.2, endTime: 14.0 },
    ];
    const originals = new WeakMap<CueLike, CueLike>();

    applyCueTimingOffset(cues, 0.3, originals);
    assert.deepEqual(cues, [
      { startTime: 1.3, endTime: 3.8 },
      { startTime: 10.5, endTime: 14.3 },
    ]);

    // Repeated negative shift clamps start at 0 while preserving minimum cue duration
    applyCueTimingOffset(cues, -2.0, originals);
    assert.deepEqual(cues, [
      { startTime: 0, endTime: 1.5 },
      { startTime: 8.2, endTime: 12.0 },
    ]);

    // Reset back to 0.0 restores exact original timestamps
    applyCueTimingOffset(cues, 0, originals);
    assert.deepEqual(cues, [
      { startTime: 1.0, endTime: 3.5 },
      { startTime: 10.2, endTime: 14.0 },
    ]);

    assert.equal(clampSubtitleOffset(15.4), 10);
    assert.equal(clampSubtitleOffset(-12.9), -10);
    assert.equal(formatSubtitleOffset(0.3, 'en'), '+0.3 s');
    assert.equal(formatSubtitleOffset(-1.2, 'fr'), '-1,2 s');
    assert.equal(formatSubtitleOffset(clampSubtitleOffset(-0.01), 'en'), '0.0 s');
  });

  it('matches preferred audio and subtitle languages across BCP-47 and ISO 639-2 codes', () => {
    assert.equal(normalizeLangCode('fre'), 'fr');
    assert.equal(normalizeLangCode('eng-US'), 'en');
    assert.equal(normalizeLangCode('und'), '');

    const tracks = [
      { language: 'en', label: 'English' },
      { language: 'fr-CA', label: 'Français (CA)' },
      { language: 'jpn', label: '日本語' },
    ];
    assert.equal(matchPreferredTrack(tracks, 'fr-CA'), 1);
    assert.equal(matchPreferredTrack(tracks, 'fr'), 1);
    assert.equal(matchPreferredTrack(tracks, 'ja'), 2);
    assert.equal(matchPreferredTrack(tracks, 'off'), -1);
    assert.equal(matchPreferredTrack(tracks, 'de'), -1);
    const french = ['FR Forced', 'FR SDH', 'FR Full'].map((label) => ({ language: 'fre', label }));
    assert.equal(matchPreferredTrack(french, 'fr'), 2, 'the plain one first');
    assert.equal(matchPreferredTrack(french.slice(0, 2), 'fr'), 0);
  });

  it('names each track by its language, what sets it apart and its place among those alike', () => {
    const tracks = [['fre', 'Full'], ['fr', 'SDH'], ['fr', 'VO'], ['und', ''], ['', 'SDH'], ['fr', 'Forced']].map(([language, label]) => ({ language, label }));
    assert.deepEqual(trackKeys(tracks), ['fr', 'fr sdh', 'fr 2', 'und', 'und sdh', 'fr forced']);
    trackKeys(tracks).forEach((key, i) => assert.equal(matchPreferredTrack(tracks, key), i, key));
    assert.equal(matchPreferredTrack(tracks.slice(0, 1), 'fr sdh'), 0, 'the plain one for want of it');
    assert.equal(matchPreferredTrack(tracks.slice(0, 3), 'und'), -1);
    assert.equal(matchPreferredTrack(tracks, ''), -1, 'nothing remembered');
  });

  it('sanitizes the player prefs the host holds and computes buffered ahead', () => {
    const prefs = { subtitleSize: 'large', subtitleStyle: 'glass', zoomMode: 'fill', playbackSpeed: 1.5, figures: true };
    assert.deepEqual(sanitizePlayerPrefs(prefs), prefs);
    assert.equal(sanitizePlayerPrefs({ zoomMode: 'huge' }).zoomMode, 'fit');
    assert.equal(sanitizePlayerPrefs({ playbackSpeed: 3 }).playbackSpeed, 1);

    const ranges = {
      length: 2,
      start: (i: number) => (i === 0 ? 0 : 40),
      end: (i: number) => (i === 0 ? 25.5 : 88.25),
    };
    assert.equal(computeBufferedAhead(ranges, 10), 15.5);
    assert.equal(computeBufferedAhead(ranges, 50), 38.25);
    assert.equal(computeBufferedAhead(ranges, 30), 0);
  });
});


it('shares a pending change wait per cursor and releases it after settlement', async () => {
  let reads = 0;
  const api = createApiClient({
    token: '',
    fetchImpl: async () => {
      reads++;
      return Response.json({ changes: 8 });
    },
  });
  const waits = Array.from({ length: 8 }, () => api.changes(6));
  await Promise.all(waits);
  assert.equal(reads, 1);
  await Promise.all([api.changes(6), api.changes(7)]);
  assert.equal(reads, 3);
});
