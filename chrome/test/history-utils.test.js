'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');

const {
  dayGroupLabel,
  extractHost,
  formatDisplayUrl,
  buildSearchTokens,
  splitHighlightSegments,
  computeRangeSelection,
} = require('../lib/history-utils.js');

test('formatDisplayUrl preserves query params and strips www prefix', () => {
  assert.equal(
    formatDisplayUrl('https://www.youtube.com/watch?v=ApXoWvfEYVU&list=RDApXoWvfEYVU'),
    'youtube.com/watch?v=ApXoWvfEYVU&list=RDApXoWvfEYVU'
  );
  assert.equal(formatDisplayUrl('https://www.example.com/'), 'example.com');
  assert.equal(formatDisplayUrl('not-a-url'), 'not-a-url');
});

test('formatDisplayUrl truncates very long URLs with ellipsis', () => {
  const longUrl = `https://example.com/path?q=${'a'.repeat(200)}`;
  const formatted = formatDisplayUrl(longUrl);
  assert.ok(formatted.endsWith('…'));
  assert.equal(formatted.length, 151);
});

test('extractHost normalizes hostname cleanly', () => {
  assert.equal(extractHost('https://www.GitHub.com/openai'), 'github.com');
  assert.equal(extractHost('https://accounts.spotify.com/login'), 'accounts.spotify.com');
  assert.equal(extractHost('invalid'), '');
});

test('dayGroupLabel returns Today, Yesterday, and full date for older days', () => {
  const now = new Date(2026, 11, 29, 15, 30);
  assert.equal(dayGroupLabel(new Date(2026, 11, 29, 0, 5), now), 'Today');
  assert.equal(dayGroupLabel(new Date(2026, 11, 28, 23, 59), now), 'Yesterday');
  const older = dayGroupLabel(new Date(2026, 10, 12, 12, 0), now);
  assert.ok(older.includes('2026'));
  assert.ok(older !== 'Today' && older !== 'Yesterday');
});

test('buildSearchTokens trims, splits, and caps at 8 tokens', () => {
  assert.deepEqual(buildSearchTokens('  hello   world  '), ['hello', 'world']);
  assert.equal(buildSearchTokens('1 2 3 4 5 6 7 8 9 10').length, 8);
  assert.deepEqual(buildSearchTokens(''), []);
});

test('splitHighlightSegments escapes regex metacharacters and marks matches', () => {
  const segs = splitHighlightSegments('Price is $5.00 (USD)', '$5.00 (usd)');
  assert.deepEqual(segs, [
    { text: 'Price is ', match: false },
    { text: '$5.00', match: true },
    { text: ' ', match: false },
    { text: '(USD)', match: true },
  ]);
  assert.deepEqual(splitHighlightSegments('Plain text', ''), [{ text: 'Plain text', match: false }]);
});

test('computeRangeSelection works forward, backward, and with missing anchor', () => {
  const ids = ['a', 'b', 'c', 'd', 'e'];
  assert.deepEqual(computeRangeSelection(ids, 'b', 'd'), ['b', 'c', 'd']);
  assert.deepEqual(computeRangeSelection(ids, 'd', 'b'), ['b', 'c', 'd']);
  assert.deepEqual(computeRangeSelection(ids, 'missing', 'c'), ['c']);
  assert.deepEqual(computeRangeSelection(ids, 'missing', 'also-missing'), []);
});
