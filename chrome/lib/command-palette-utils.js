// Pure, DOM-free scoring & filtering helpers for the Universal Command Palette.
// Loaded as a classic script before tab-search.js; also require()-able in Node.
(function (root) {
  'use strict';

  function fuzzyScore(query, text) {
    const q = String(query || '').toLowerCase();
    if (!q) return 1;
    const hay = String(text || '').toLowerCase();
    if (!hay) return -1;
    const idx = hay.indexOf(q);
    if (idx !== -1) {
      return 1000 - idx * 2 - (hay.length - q.length) * 0.1;
    }
    let qi = 0;
    let score = 0;
    let lastMatch = -1;
    for (let i = 0; i < hay.length && qi < q.length; i += 1) {
      if (hay[i] === q[qi]) {
        score += lastMatch === i - 1 ? 14 : 6;
        if (i === 0 || hay[i - 1] === ' ' || hay[i - 1] === '/' || hay[i - 1] === '.' || hay[i - 1] === '-') {
          score += 8;
        }
        lastMatch = i;
        qi += 1;
      }
    }
    return qi === q.length ? score : -1;
  }

  function scorePaletteItem(query, item) {
    const q = String(query || '').trim().toLowerCase();
    if (!item) return -1;
    if (!q) {
      if (item.kind === 'open') return item.isCurrentWindow ? 10 : 5;
      return 1;
    }
    const sTitle = fuzzyScore(q, item.title || item.label || '');
    const sSub = fuzzyScore(q, item.url || item.keywords || item.subtitle || '');
    const sKey = item.keywords ? fuzzyScore(q, item.keywords) : -1;
    const best = Math.max(
      sTitle >= 0 ? sTitle + 40 : -1,
      sSub,
      sKey >= 0 ? sKey + 20 : -1
    );
    if (best < 0) return -1;
    let bonus = 0;
    if (item.kind === 'open' && item.isCurrentWindow) bonus += 15;
    if (item.kind === 'open') bonus += 10;
    return best + bonus;
  }

  function filterCommandPalette(rawQuery, data, actions) {
    const raw = String(rawQuery || '').trim();
    const commandMode = raw.startsWith('>');
    const q = (commandMode ? raw.slice(1) : raw).trim().toLowerCase();
    const safeData = data && typeof data === 'object' ? data : {};
    const safeActions = Array.isArray(actions) ? actions : [];

    const openTabs = commandMode
      ? []
      : (Array.isArray(safeData.openTabs) ? safeData.openTabs : [])
          .map((t) => ({ ...t, kind: 'open', _score: scorePaletteItem(q, { ...t, kind: 'open' }) }))
          .filter((t) => t._score >= 0)
          .sort((a, b) => (q ? b._score - a._score : 0));

    const matchedActions = safeActions
      .map((a) => ({ ...a, kind: 'action', _score: scorePaletteItem(q, { ...a, kind: 'action' }) }))
      .filter((a) => (commandMode ? (q ? a._score >= 0 : true) : (q ? a._score >= 0 : false)))
      .sort((a, b) => (q ? b._score - a._score : 0))
      .slice(0, commandMode ? 24 : 6);

    const bookmarks = commandMode
      ? []
      : (Array.isArray(safeData.bookmarks) ? safeData.bookmarks : [])
          .map((b) => ({ ...b, kind: 'bookmark', _score: scorePaletteItem(q, { ...b, kind: 'bookmark' }) }))
          .filter((b) => (q ? b._score >= 0 : false))
          .sort((a, b) => b._score - a._score)
          .slice(0, 8);

    const history = commandMode
      ? []
      : (Array.isArray(safeData.history) ? safeData.history : [])
          .map((h) => ({ ...h, kind: 'history', _score: scorePaletteItem(q, { ...h, kind: 'history' }) }))
          .filter((h) => (q ? h._score >= 0 : false))
          .sort((a, b) => b._score - a._score)
          .slice(0, 8);

    const closedTabs = commandMode
      ? []
      : (Array.isArray(safeData.closedTabs) ? safeData.closedTabs : [])
          .map((c) => ({ ...c, kind: 'closed', _score: scorePaletteItem(q, { ...c, kind: 'closed' }) }))
          .filter((c) => c._score >= 0)
          .sort((a, b) => (q ? b._score - a._score : 0))
          .slice(0, q ? 6 : 8);

    return {
      commandMode,
      query: q,
      openTabs,
      actions: matchedActions,
      bookmarks,
      history,
      closedTabs,
      flat: [...openTabs, ...matchedActions, ...bookmarks, ...history, ...closedTabs],
    };
  }

  const api = {
    fuzzyScore,
    scorePaletteItem,
    filterCommandPalette,
  };

  if (typeof module === 'object' && module.exports) {
    module.exports = api;
  }
  if (root && typeof root === 'object') {
    root.WbCommandPalette = api;
  }
})(typeof window !== 'undefined' ? window : globalThis);
