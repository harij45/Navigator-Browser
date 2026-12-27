'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');

const {
  internalKindFromUrl,
  isWebTab,
  tabIconKind,
  getTabFaviconCandidates,
  formatDisplayUrl,
  formatTabTitle,
  mergeOmniboxItems,
  findUrlWordBoundaryLeft,
  findUrlWordBoundaryRight,
  computeUrlWindowDragZone,
  formatHomeClockLine,
  normalizeShortcutUrl,
  defaultShortcutTitle,
  reorderList,
  analyzeIconNeedsLightPlate,
} = require('../lib/wb-utils.js');

test('internalKindFromUrl recognizes internal pages only', () => {
  assert.equal(internalKindFromUrl('navigator://history'), 'history');
  assert.equal(internalKindFromUrl('  NAVIGATOR://Bookmarks/  '), 'bookmarks');
  assert.equal(internalKindFromUrl('navigator://extensions'), 'extensions');
  assert.equal(internalKindFromUrl('navigator://settings//'), 'settings');
  assert.equal(internalKindFromUrl('https://example.com'), '');
  assert.equal(internalKindFromUrl(''), '');
  assert.equal(internalKindFromUrl(null), '');
});

test('isWebTab and tabIconKind classify tabs', () => {
  assert.equal(isWebTab(null), false);
  assert.equal(isWebTab({ url: '' }), false);
  assert.equal(isWebTab({ url: 'navigator://settings' }), false);
  assert.equal(isWebTab({ url: 'https://example.com' }), true);

  assert.equal(tabIconKind(null), 'home');
  assert.equal(tabIconKind({ url: '' }), 'home');
  assert.equal(tabIconKind({ url: 'navigator://history' }), 'history');
  assert.equal(tabIconKind({ url: 'https://example.com' }), 'web');
});

test('private windows label the home tab as Private Tab with a private icon', () => {
  assert.equal(tabIconKind({ url: '' }, true), 'private');
  assert.equal(tabIconKind(null, true), 'private');
  assert.equal(formatTabTitle({ url: '' }, true), 'Private Tab');
  assert.equal(formatTabTitle({ url: '' }, false), 'New Tab');
  // Internal and web pages keep their normal icon/title in private windows.
  assert.equal(tabIconKind({ url: 'navigator://settings' }, true), 'settings');
  assert.equal(tabIconKind({ url: 'https://example.com' }, true), 'web');
  assert.equal(formatTabTitle({ url: 'https://x.dev', title: 'X' }, true), 'X');
});

test('getTabFaviconCandidates prefers reported favicon and adds origin fallback', () => {
  assert.deepEqual(
    getTabFaviconCandidates({ url: 'https://www.example.com/a', favicon: 'https://cdn.example/f.ico' }),
    ['https://cdn.example/f.ico', 'https://www.example.com/favicon.ico']
  );
  assert.deepEqual(
    getTabFaviconCandidates({ url: 'https://example.com', favicon: 'https://example.com/favicon.ico' }),
    ['https://example.com/favicon.ico']
  );
  assert.deepEqual(
    getTabFaviconCandidates({ url: 'https://example.com', favicon: 'data:image/png;base64,AA' }),
    ['data:image/png;base64,AA', 'https://example.com/favicon.ico']
  );
  assert.deepEqual(getTabFaviconCandidates({ url: 'not a url' }), []);
  assert.deepEqual(getTabFaviconCandidates(null), []);
});

test('formatDisplayUrl strips scheme, www and trailing slash', () => {
  assert.equal(formatDisplayUrl(''), '');
  assert.equal(formatDisplayUrl('navigator://settings'), 'navigator://settings');
  assert.equal(formatDisplayUrl('https://www.github.com/'), 'github.com');
  assert.equal(formatDisplayUrl('https://github.com/tauri-apps/tauri/'), 'github.com/tauri-apps/tauri');
  assert.equal(formatDisplayUrl('https://example.com/docs/?q=1#top'), 'example.com/docs/?q=1#top');
  assert.equal(formatDisplayUrl('http://www.example.com'), 'example.com');
  assert.equal(formatDisplayUrl('example.com/x'), 'example.com/x');
});

test('formatTabTitle handles internal pages, counters and fallbacks', () => {
  assert.equal(formatTabTitle(null), 'New Tab');
  assert.equal(formatTabTitle({ url: '' }), 'New Tab');
  assert.equal(formatTabTitle({ url: 'navigator://history', title: 'ignored' }), 'History');
  assert.equal(formatTabTitle({ url: 'navigator://bookmarks' }), 'Bookmarks');
  assert.equal(formatTabTitle({ url: 'navigator://settings' }), 'Settings');
  assert.equal(formatTabTitle({ url: 'https://x.dev', title: '(3) Inbox' }), 'Inbox');
  assert.equal(formatTabTitle({ url: 'https://x.dev', title: 'New Tab' }), 'x.dev');
  assert.equal(formatTabTitle({ url: 'https://www.x.dev/p', title: '  ' }), 'x.dev');
  assert.equal(formatTabTitle({ url: 'not a url', title: '' }), 'not a url');
});

test('mergeOmniboxItems caps, dedupes and interleaves local with remote', () => {
  const local = Array.from({ length: 10 }, (_, i) => ({ kind: 'history', text: `local-${i}` }));
  const short = mergeOmniboxItems(local, [], 'q');
  assert.equal(short.length, 8);
  assert.deepEqual(short.map(i => i.text), ['local-0', 'local-1', 'local-2', 'local-3', 'local-4', 'local-5', 'local-6', 'local-7']);

  const remote = [
    { kind: 'search', text: 'alpha' },
    { kind: 'search', text: 'alpha' },
    { kind: 'search', text: ' ' },
    { kind: 'search', text: 'beta' },
  ];
  const merged = mergeOmniboxItems(local, remote, 'q');
  const texts = merged.map(i => i.text);
  assert.equal(merged.length, 8);
  assert.equal(texts.filter(t => t === 'alpha').length, 1);
  assert.ok(texts.includes('beta'));
  // With 4 valid remote entries capped at MAX, at least 5 local entries stay in front.
  assert.ok(merged.slice(0, 5).every(i => i.kind === 'history'));

  // A remote entry identical to the current query is skipped if a matching search exists locally.
  const dupQuery = mergeOmniboxItems(
    [{ kind: 'search', text: 'github' }],
    [{ kind: 'search', text: 'github' }, { kind: 'search', text: 'github.com' }],
    'github'
  );
  assert.deepEqual(dupQuery.map(i => i.text), ['github', 'github.com']);
});

test('findUrlWordBoundary respects words, punctuation and bounds', () => {
  const text = 'foo_bar-baz qux';
  assert.equal(findUrlWordBoundaryLeft(text, 16), 12);
  assert.equal(findUrlWordBoundaryLeft(text, 3), 0);
  assert.equal(findUrlWordBoundaryLeft(text, 0), 0);
  assert.equal(findUrlWordBoundaryLeft(text, 999), 12);
  assert.equal(findUrlWordBoundaryRight(text, 0), 7);
  assert.equal(findUrlWordBoundaryRight(text, 9), 11);
  assert.equal(findUrlWordBoundaryRight(text, 999), text.length);
});

test('computeUrlWindowDragZone adapts to wide, narrow, and overflowing active URL pills', () => {
  // Wide pill with short URL: starts after URL text + gap, fills remaining space
  const wide = computeUrlWindowDragZone({
    formWidth: 520,
    textWidth: 80,
    leadingPad: 26,
    rightActionsWidth: 68,
  });
  assert.ok(wide);
  assert.equal(wide.left, 130);
  assert.equal(wide.right, 72);
  assert.equal(wide.width, 318);

  // Narrow pill with long truncated URL (e.g. many tabs open): still exposes a right-hand window drag handle
  const narrow = computeUrlWindowDragZone({
    formWidth: 230,
    textWidth: 205,
    leadingPad: 26,
    rightActionsWidth: 68,
  });
  assert.ok(narrow);
  assert.ok(narrow.width >= 48, `expected usable window drag width on narrow pill, got ${narrow.width}`);
  assert.ok(narrow.left >= 70, `expected left tab-drag zone preserved, got left=${narrow.left}`);

  // Very compact active pill (icons density): still scales down cleanly instead of hiding
  const tiny = computeUrlWindowDragZone({
    formWidth: 132,
    textWidth: 180,
    leadingPad: 26,
    rightActionsWidth: 68,
  });
  assert.ok(tiny);
  assert.ok(tiny.width >= 16, `expected scaled drag handle on tiny pill, got ${tiny.width}`);
  assert.ok(tiny.left > 26, 'favicon and leading text stay draggable as a tab');

  // Degenerate zero or impossibly small form hides cleanly
  assert.equal(computeUrlWindowDragZone({ formWidth: 0, textWidth: 50, leadingPad: 26, rightActionsWidth: 68 }), null);
  assert.equal(computeUrlWindowDragZone({ formWidth: 80, textWidth: 50, leadingPad: 26, rightActionsWidth: 68 }), null);
});

test('formatHomeClockLine handles none, time-only, date-only, and combined on one line', () => {
  const sample = new Date(2026, 11, 27, 20, 42, 0); // Sunday, 27 December 2026, 8:42 PM local
  assert.equal(formatHomeClockLine(sample, { showTime: false, showDate: false, locale: 'en-GB' }), '');
  const timeOnly = formatHomeClockLine(sample, { showTime: true, showDate: false, locale: 'en-US' });
  assert.ok(timeOnly.includes('42'), `expected minutes in timeOnly, got "${timeOnly}"`);
  assert.ok(!timeOnly.includes(' · '), 'timeOnly should not include middot separator');

  const dateOnly = formatHomeClockLine(sample, { showTime: false, showDate: true, locale: 'en-GB' });
  assert.ok(dateOnly.includes('27') && dateOnly.includes('December'), `expected date text, got "${dateOnly}"`);
  assert.ok(!dateOnly.includes(' · '), 'dateOnly should not include middot separator');

  const both = formatHomeClockLine(sample, { showTime: true, showDate: true, locale: 'en-GB' });
  assert.ok(both.includes(' · '), `expected combined middot line, got "${both}"`);
  assert.equal(both.split(' · ').length, 2);
});

test('normalizeShortcutUrl, defaultShortcutTitle, and reorderList work cleanly', () => {
  assert.equal(normalizeShortcutUrl('github.com'), 'https://github.com/');
  assert.equal(normalizeShortcutUrl('https://news.ycombinator.com/newest'), 'https://news.ycombinator.com/newest');
  assert.equal(normalizeShortcutUrl('http://localhost:3000'), 'http://localhost:3000/');
  assert.equal(normalizeShortcutUrl('javascript:alert(1)'), '');
  assert.equal(normalizeShortcutUrl('not a url'), '');
  assert.equal(normalizeShortcutUrl(''), '');

  assert.equal(defaultShortcutTitle('https://www.github.com/org'), 'Github');
  assert.equal(defaultShortcutTitle('https://wikipedia.org/'), 'Wikipedia');

  assert.deepEqual(reorderList(['a', 'b', 'c', 'd'], 0, 2), ['b', 'c', 'a', 'd']);
  assert.deepEqual(reorderList(['a', 'b', 'c'], 2, 0), ['c', 'a', 'b']);
  assert.deepEqual(reorderList(['a', 'b'], 1, 1), ['a', 'b']);
  assert.deepEqual(reorderList(['a', 'b'], -1, 1), ['a', 'b']);
});

test('analyzeIconNeedsLightPlate flags dark transparent icons and ignores bright, colorful, or opaque ones', () => {
  const makeIcon = (n, fn) => {
    const buf = new Uint8ClampedArray(n * 4);
    for (let i = 0; i < n; i++) {
      const [r, g, b, a] = fn(i, n);
      buf[i * 4] = r;
      buf[i * 4 + 1] = g;
      buf[i * 4 + 2] = b;
      buf[i * 4 + 3] = a;
    }
    return buf;
  };

  // Dark silhouette on transparent background (like GitHub Octocat) -> needs light plate
  const darkCutout = makeIcon(100, i => (i < 40 ? [0, 0, 0, 0] : [24, 23, 23, 255]));
  assert.equal(analyzeIconNeedsLightPlate(darkCutout), true);

  // Vivid red icon on transparent background (like YouTube) -> leave untouched
  const redCutout = makeIcon(100, i => (i < 30 ? [0, 0, 0, 0] : [255, 0, 0, 255]));
  assert.equal(analyzeIconNeedsLightPlate(redCutout), false);

  // White icon on transparent background -> leave untouched
  const whiteCutout = makeIcon(100, i => (i < 40 ? [0, 0, 0, 0] : [245, 245, 245, 255]));
  assert.equal(analyzeIconNeedsLightPlate(whiteCutout), false);

  // Opaque dark badge (no transparency) -> leave untouched
  const opaqueDark = makeIcon(100, () => [18, 18, 22, 255]);
  assert.equal(analyzeIconNeedsLightPlate(opaqueDark), false);

  // Opaque white square with black letter (like Wikipedia) -> leave untouched
  const wikiStyle = makeIcon(100, i => (i < 25 ? [15, 15, 15, 255] : [255, 255, 255, 255]));
  assert.equal(analyzeIconNeedsLightPlate(wikiStyle), false);
});
