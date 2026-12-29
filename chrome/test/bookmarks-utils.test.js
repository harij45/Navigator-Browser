'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');

const {
  normalizeBookmarkKey,
  formatBookmarkDisplayUrl,
  formatFolderLabel,
  filterAndSortBookmarks,
  findDuplicateBookmarkGroups,
} = require('../lib/bookmarks-utils.js');

test('normalizeBookmarkKey strips hash, default port, trailing slash, and lowercases host', () => {
  assert.equal(
    normalizeBookmarkKey('https://WWW.Example.COM:443/docs/#intro'),
    'https://www.example.com/docs'
  );
  assert.equal(
    normalizeBookmarkKey('http://example.com:80/'),
    'http://example.com/'
  );
  assert.equal(normalizeBookmarkKey('https://example.com/a?x=1#top'), 'https://example.com/a?x=1');
});

test('formatBookmarkDisplayUrl and formatFolderLabel format cleanly', () => {
  assert.equal(formatBookmarkDisplayUrl('https://www.mozilla.org/en-US/'), 'mozilla.org/en-US/');
  assert.equal(formatBookmarkDisplayUrl('https://www.example.com/'), 'example.com');
  assert.equal(formatFolderLabel('Bookmarks'), 'Bookmarks Bar');
  assert.equal(formatFolderLabel('Work/Design/UI'), 'Work / Design / UI');
});

test('filterAndSortBookmarks handles folder prefix, search query, and sort direction', () => {
  const entries = [
    { id: '1', title: 'Zulu', url: 'https://z.example/', folder: 'Work' },
    { id: '2', title: 'Alpha', url: 'https://a.example/', folder: 'Work/Design' },
    { id: '3', title: 'Beta', url: 'https://b.example/', folder: 'Personal' },
  ];
  const workOnly = filterAndSortBookmarks(entries, { folder: 'Work', sortCol: 'title', sortDir: 'asc' });
  assert.deepEqual(workOnly.map((e) => e.id), ['2', '1']);

  const workDesc = filterAndSortBookmarks(entries, { folder: 'Work', sortCol: 'title', sortDir: 'desc' });
  assert.deepEqual(workDesc.map((e) => e.id), ['1', '2']);

  const queryMatch = filterAndSortBookmarks(entries, { folder: 'ALL', query: 'personal' });
  assert.deepEqual(queryMatch.map((e) => e.id), ['3']);
});

test('findDuplicateBookmarkGroups keeps oldest copy and lists extras', () => {
  const entries = [
    { id: 'old', title: 'Docs', url: 'https://example.com/docs/', folder: 'Bookmarks', createdAt: '2026-01-01T00:00:00Z' },
    { id: 'dup1', title: 'Docs Copy', url: 'https://example.com/docs#section', folder: 'Work', createdAt: '2026-02-01T00:00:00Z' },
    { id: 'dup2', title: 'Docs Port', url: 'https://example.com:443/docs', folder: 'Reading', createdAt: '2026-03-01T00:00:00Z' },
    { id: 'uniq', title: 'Unique', url: 'https://other.example/', folder: 'Bookmarks', createdAt: '2026-01-02T00:00:00Z' },
  ];
  const groups = findDuplicateBookmarkGroups(entries);
  assert.equal(groups.length, 1);
  assert.equal(groups[0].keep.id, 'old');
  assert.deepEqual(groups[0].duplicates.map((d) => d.id), ['dup1', 'dup2']);
});
