const fs = require('node:fs');
const path = require('node:path');
const test = require('node:test');
const assert = require('node:assert/strict');

function buildSplitMetaMap(splitGroups, activeId) {
  const map = new Map();
  for (const g of Array.isArray(splitGroups) ? splitGroups : []) {
    const ids = Array.isArray(g?.tabIds) ? g.tabIds : [];
    if (ids.length < 2) continue;
    const isActiveGroup = ids.includes(activeId);
    ids.forEach((tid, i) => {
      map.set(tid, {
        groupId: g.id,
        index: i,
        count: ids.length,
        isActiveGroup,
      });
    });
  }
  return map;
}

function splitClassesFor(meta) {
  return {
    split: Boolean(meta),
    activeGroup: Boolean(meta?.isActiveGroup),
    first: Boolean(meta && meta.index === 0),
    mid: Boolean(meta && meta.index > 0 && meta.index < meta.count - 1),
    last: Boolean(meta && meta.index === meta.count - 1),
  };
}

test('2-pane split group assigns first and last classes and active group state', () => {
  const map = buildSplitMetaMap(
    [{ id: 's1', tabIds: ['t1', 't2'], ratios: [0.5, 0.5] }],
    't2'
  );
  assert.deepEqual(splitClassesFor(map.get('t1')), {
    split: true,
    activeGroup: true,
    first: true,
    mid: false,
    last: false,
  });
  assert.deepEqual(splitClassesFor(map.get('t2')), {
    split: true,
    activeGroup: true,
    first: false,
    mid: false,
    last: true,
  });
  assert.deepEqual(splitClassesFor(map.get('t3')), {
    split: false,
    activeGroup: false,
    first: false,
    mid: false,
    last: false,
  });
});

test('3-pane split group distinguishes first, mid, last and inactive groups', () => {
  const map = buildSplitMetaMap(
    [{ id: 's3', tabIds: ['a', 'b', 'c'], ratios: [1 / 3, 1 / 3, 1 / 3] }],
    'other'
  );
  assert.deepEqual(splitClassesFor(map.get('a')), {
    split: true,
    activeGroup: false,
    first: true,
    mid: false,
    last: false,
  });
  assert.deepEqual(splitClassesFor(map.get('b')), {
    split: true,
    activeGroup: false,
    first: false,
    mid: true,
    last: false,
  });
  assert.deepEqual(splitClassesFor(map.get('c')), {
    split: true,
    activeGroup: false,
    first: false,
    mid: false,
    last: true,
  });
});

test('split tab pills stay compact by default and expand only while editing URL', () => {
  const css = fs.readFileSync(
    path.join(__dirname, '..', 'styles', 'chrome-bar.css'),
    'utf8'
  );
  // Active split panes stretch edge-to-edge equally without max-width cap
  assert.match(
    css,
    /\.tab-pill\.is-split-tab\.is-split-active-group,\s*\.tab-active-wrap\.is-split-tab:not\(\.is-editing\)/
  );
  // Active split tab expands explicitly when .is-editing is applied
  assert.match(
    css,
    /\.tab-strip\[data-density="full"\]\s*\.tab-active-wrap\.is-split-tab\.is-editing\s*\{[^}]*flex:\s*2\.35/
  );
  // Base tab transitions must not animate margin-left separately from JS FLIP
  const activeWrapBlock = css.match(/\.tab-active-wrap\s*\{[^}]*\}/)?.[0] || '';
  assert.doesNotMatch(activeWrapBlock, /margin-left/);
  const tabPillBlock = css.match(/\.tab-pill\s*\{[^}]*\}/)?.[0] || '';
  assert.doesNotMatch(tabPillBlock, /margin-left/);
});

test('browser-bar FLIP morph tracks split layout signature and welded split margins', () => {
  const js = fs.readFileSync(
    path.join(__dirname, '..', 'browser-bar.js'),
    'utf8'
  );
  assert.match(js, /function getTargetSplitMarginLeft\(/);
  assert.match(js, /const splitSig = splitGroups/);
  assert.match(js, /const sameSplitGroupSwitch = Boolean\(/);
  assert.match(js, /el\.style\.marginLeft = `\$\{targetMl\}px`/);
  assert.match(js, /function buildDragUnits\(/);
  assert.match(js, /isEnteringNewEmptyTab/);
  assert.match(js, /urlInput\.focus\(\{\s*preventScroll:\s*true\s*\}\)/);
});
