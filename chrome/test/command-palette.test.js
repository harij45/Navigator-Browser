'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');

const {
  fuzzyScore,
  filterCommandPalette,
} = require('../lib/command-palette-utils.js');

const SAMPLE_ACTIONS = [
  { id: 'new_tab', title: 'New Tab', subtitle: 'Open a new tab', keywords: 'tab create' },
  { id: 'open_history', title: 'Open History', subtitle: 'View history', keywords: 'recent visited' },
  { id: 'toggle_theme', title: 'Toggle Light / Dark Theme', subtitle: 'Switch theme', keywords: 'dark light mode' },
];

const SAMPLE_DATA = {
  openTabs: [
    { id: 't1', title: 'GitHub', url: 'https://github.com', isCurrentWindow: true },
    { id: 't2', title: 'Rust Docs', url: 'https://doc.rust-lang.org', isCurrentWindow: false },
  ],
  closedTabs: [
    { windowId: 'main', closedIndex: 0, title: 'MDN Web Docs', url: 'https://developer.mozilla.org' },
  ],
  bookmarks: [
    { id: 'b1', title: 'Tauri Guide', url: 'https://v2.tauri.app', folder: 'Dev' },
  ],
  history: [
    { id: 'h1', title: 'Rust Playground', url: 'https://play.rust-lang.org' },
  ],
};

test('fuzzyScore prefers exact substring and word-boundary matches', () => {
  assert.ok(fuzzyScore('rust', 'Rust Docs') > fuzzyScore('rd', 'Rust Docs'));
  assert.equal(fuzzyScore('zzz', 'GitHub'), -1);
  assert.equal(fuzzyScore('', 'Anything'), 1);
});

test('filterCommandPalette shows only open and closed tabs on empty query', () => {
  const res = filterCommandPalette('', SAMPLE_DATA, SAMPLE_ACTIONS);
  assert.equal(res.commandMode, false);
  assert.equal(res.openTabs.length, 2);
  assert.equal(res.closedTabs.length, 1);
  assert.equal(res.actions.length, 0);
  assert.equal(res.bookmarks.length, 0);
  assert.equal(res.history.length, 0);
});

test('filterCommandPalette enters command-only mode with > prefix', () => {
  const allCmds = filterCommandPalette('>', SAMPLE_DATA, SAMPLE_ACTIONS);
  assert.equal(allCmds.commandMode, true);
  assert.equal(allCmds.openTabs.length, 0);
  assert.equal(allCmds.bookmarks.length, 0);
  assert.equal(allCmds.history.length, 0);
  assert.equal(allCmds.actions.length, 3);

  const filteredCmds = filterCommandPalette('>dark', SAMPLE_DATA, SAMPLE_ACTIONS);
  assert.deepEqual(filteredCmds.actions.map((a) => a.id), ['toggle_theme']);
});

test('filterCommandPalette searches across tabs, actions, bookmarks, history, and closed tabs', () => {
  const res = filterCommandPalette('rust', SAMPLE_DATA, SAMPLE_ACTIONS);
  assert.deepEqual(res.openTabs.map((t) => t.id), ['t2']);
  assert.deepEqual(res.history.map((h) => h.id), ['h1']);
  assert.equal(res.bookmarks.length, 0);

  const tauriRes = filterCommandPalette('tauri', SAMPLE_DATA, SAMPLE_ACTIONS);
  assert.deepEqual(tauriRes.bookmarks.map((b) => b.id), ['b1']);

  const histCmdRes = filterCommandPalette('history', SAMPLE_DATA, SAMPLE_ACTIONS);
  assert.deepEqual(histCmdRes.actions.map((a) => a.id), ['open_history']);
});
