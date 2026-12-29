// Pure, DOM-free helpers shared by History page and Node unit tests.
// Loaded as a classic script before history.js; also require()-able in Node.
(function (root) {
  'use strict';

  function dayGroupLabel(date, nowDate) {
    const d = date instanceof Date ? date : new Date(date);
    const now = nowDate instanceof Date ? nowDate : new Date();
    const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
    const startOfDate = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
    const diffDays = Math.round((startOfToday - startOfDate) / 86400000);
    if (diffDays === 0) return 'Today';
    if (diffDays === 1) return 'Yesterday';
    return d.toLocaleDateString(undefined, {
      weekday: 'long',
      month: 'long',
      day: 'numeric',
      year: 'numeric',
    });
  }

  function extractHost(rawUrl) {
    try {
      return new URL(rawUrl).hostname.replace(/^www\./i, '').toLowerCase();
    } catch {
      return '';
    }
  }

  function formatDisplayUrl(rawUrl) {
    const s = String(rawUrl || '');
    try {
      const u = new URL(s);
      const host = u.hostname.replace(/^www\./i, '');
      const path = u.pathname === '/' && !u.search ? '' : u.pathname;
      const search = u.search || '';
      const full = `${host}${path}${search}`;
      return full.length > 150 ? `${full.slice(0, 150)}…` : full;
    } catch {
      return s;
    }
  }

  function buildSearchTokens(query) {
    return String(query || '')
      .trim()
      .split(/\s+/)
      .filter(Boolean)
      .slice(0, 8);
  }

  function escapeRegExp(s) {
    return s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  }

  function splitHighlightSegments(text, query) {
    const str = String(text || '');
    const tokens = buildSearchTokens(query);
    if (!tokens.length || !str) {
      return str ? [{ text: str, match: false }] : [];
    }
    const pattern = new RegExp(`(${tokens.map(escapeRegExp).join('|')})`, 'gi');
    const parts = str.split(pattern);
    const out = [];
    for (let i = 0; i < parts.length; i += 1) {
      const part = parts[i];
      if (!part) continue;
      out.push({ text: part, match: i % 2 === 1 });
    }
    return out;
  }

  function computeRangeSelection(orderedIds, anchorId, targetId) {
    const ids = Array.isArray(orderedIds) ? orderedIds : [];
    const a = ids.indexOf(anchorId);
    const b = ids.indexOf(targetId);
    if (a < 0 || b < 0) {
      return targetId != null && ids.includes(targetId) ? [targetId] : [];
    }
    const [lo, hi] = a < b ? [a, b] : [b, a];
    return ids.slice(lo, hi + 1);
  }

  const api = {
    dayGroupLabel,
    extractHost,
    formatDisplayUrl,
    buildSearchTokens,
    splitHighlightSegments,
    computeRangeSelection,
  };

  if (typeof module === 'object' && module.exports) {
    module.exports = api;
  }
  if (root && typeof root === 'object') {
    root.WbHistoryUtils = api;
  }
})(typeof window !== 'undefined' ? window : globalThis);
