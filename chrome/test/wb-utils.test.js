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
