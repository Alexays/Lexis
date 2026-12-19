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
import { pickBestCandidate, type Box, type SpatialCandidate } from '../src/lib/focus.ts';
import {
  formatDuration,
  formatEpisodeCode,
  formatHomeReason,
  formatTimecode,
  mediaBadges,
} from '../src/lib/format.ts';
import { CATALOG, translate } from '../src/lib/i18n.ts';

describe('i18n EN/FR catalog parity', () => {
  it('has identical key sets in English and French with non-empty values', () => {
    const enKeys = Object.keys(CATALOG.en).sort();
    const frKeys = Object.keys(CATALOG.fr).sort();
    assert.deepEqual(enKeys, frKeys);
    for (const key of enKeys) {
      assert.ok(CATALOG.en[key].trim().length > 0, `empty en value for ${key}`);
      assert.ok(CATALOG.fr[key].trim().length > 0, `empty fr value for ${key}`);
    }
  });

  it('interpolates placeholders and plural forms cleanly in EN and FR', () => {
    assert.equal(translate('en', 'library.count', { n: 1 }), '1 title');
    assert.equal(translate('en', 'library.count', { n: 42 }), '42 titles');
    assert.equal(translate('fr', 'library.count', { n: 1 }), '1 titre');
    assert.equal(translate('fr', 'library.count', { n: 42 }), '42 titres');
    assert.equal(
      translate('fr', 'tonight.notTonightLeft', { count: 2 }),
      'Pas ce soir (2 restants)',
    );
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
    assert.equal(formatDuration(5400, 'fr'), '1h30');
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
});
