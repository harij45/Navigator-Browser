// Pure, DOM-free helpers shared by the browser chrome and the Node test suite.
// Loaded as a classic script before browser-bar.js; also require()-able in Node.
(function (root) {
  'use strict';

  function internalKindFromUrl(rawUrl) {
    const clean = String(rawUrl || '').trim().replace(/\/+$/, '').toLowerCase();
    if (clean === 'navigator://history') return 'history';
    if (clean === 'navigator://bookmarks') return 'bookmarks';
    if (clean === 'navigator://passwords') return 'passwords';
    if (clean === 'navigator://extensions') return 'extensions';
    if (clean === 'navigator://settings') return 'settings';
    if (clean === 'navigator://about') return 'about';
    return '';
  }

  function isWebTab(tab) {
    if (!tab || !tab.url) return false;
    return !internalKindFromUrl(tab.url);
  }

  function tabIconKind(tab, isPrivate) {
    if (!tab || !tab.url) return isPrivate ? 'private' : 'home';
    return internalKindFromUrl(tab.url) || 'web';
  }

  function getTabFaviconCandidates(tab) {
    const primary = typeof tab?.favicon === 'string' ? tab.favicon.trim() : '';
    let fallback = '';
    if (tab?.url) {
      try {
        const u = new URL(tab.url);
        if (u.protocol === 'http:' || u.protocol === 'https:') {
          fallback = `${u.origin}/favicon.ico`;
        }
      } catch {}
    }
    const list = [];
    if (primary) list.push(primary);
    if (fallback && fallback !== primary) list.push(fallback);
    return list;
  }

  function extractLocalFileName(rawUrl) {
    const s = String(rawUrl || '').trim();
    if (!s) return '';
    const lower = s.toLowerCase();
    if (lower.startsWith('navigator://image?')) {
      try {
        const u = new URL(s);
        const p = u.searchParams.get('path') || '';
        const cleaned = p.replace(/[\\/]+$/, '');
        const idx = Math.max(cleaned.lastIndexOf('/'), cleaned.lastIndexOf('\\'));
        return idx >= 0 ? cleaned.slice(idx + 1) : cleaned;
      } catch {
        return '';
      }
    }
    if (lower.startsWith('file://')) {
      try {
        const u = new URL(s);
        const decoded = decodeURIComponent(u.pathname || '').replace(/\/+$/, '');
        const idx = decoded.lastIndexOf('/');
        return idx >= 0 ? decoded.slice(idx + 1) : decoded;
      } catch {
        return '';
      }
    }
    return '';
  }

  function formatDisplayUrl(rawUrl) {
    const s = String(rawUrl || '').trim();
    if (!s) return '';
    if (internalKindFromUrl(s)) return s;
    const localName = extractLocalFileName(s);
    if (localName) return localName;
    try {
      const u = new URL(s);
      const host = u.hostname.replace(/^www\./i, '');
      const path = u.pathname === '/' && !u.search && !u.hash ? '' : `${u.pathname}${u.search}${u.hash}`;
      const cleanedPath = path.length > 1 && path.endsWith('/') && !u.search && !u.hash
        ? path.slice(0, -1)
        : path;
      return `${host}${cleanedPath}`;
    } catch {
      return s.replace(/^https?:\/\/(?:www\.)?/i, '').replace(/\/$/, '');
    }
  }

  function formatTabTitle(tab, isPrivate) {
    if (!tab || !tab.url) return isPrivate ? 'Private Tab' : 'New Tab';
    const internal = internalKindFromUrl(tab.url);
    if (internal === 'history') return 'History';
    if (internal === 'bookmarks') return 'Bookmarks';
    if (internal === 'passwords') return 'Passwords';
    if (internal === 'settings') return 'Settings';
    const title = String(tab.title || '').trim().replace(/^\(\d+\+?\)\s*/, '').trim();
    if (title && title !== 'New Tab') return title;
    const localName = extractLocalFileName(tab.url);
    if (localName) return localName;
    try {
      return new URL(tab.url).hostname.replace(/^www\./i, '');
    } catch {
      return tab.url;
    }
  }

  function mergeOmniboxItems(localItems, remoteItems, query) {
    const MAX = 8;
    const local = Array.isArray(localItems) ? localItems : [];
    const remote = Array.isArray(remoteItems) ? remoteItems : [];
    if (!remote.length) {
      return local.slice(0, MAX);
    }
    const maxLocal = Math.min(local.length, Math.max(5, MAX - remote.length));
    const merged = local.slice(0, maxLocal);
    const seenSearch = new Set();
    const qNorm = String(query || '').trim().toLowerCase();

    for (const r of remote) {
      if (merged.length >= MAX) break;
      const phrase = String(r.text || '').trim();
      if (!phrase) continue;
      const key = phrase.toLowerCase();
      if (seenSearch.has(key)) continue;
      seenSearch.add(key);
      if (key === qNorm && merged.some(m => m.kind === 'search' && String(m.text || '').toLowerCase() === key)) {
        continue;
      }
      merged.push(r);
    }
    if (merged.length < MAX && local.length > maxLocal) {
      for (let i = maxLocal; i < local.length && merged.length < MAX; i++) {
        merged.push(local[i]);
      }
    }
    return merged.slice(0, MAX);
  }

  function findUrlWordBoundaryLeft(text, pos) {
    let i = Math.max(0, Math.min(pos, text.length));
    const isWord = ch => /[A-Za-z0-9_]/.test(ch);
    while (i > 0 && !isWord(text[i - 1])) i -= 1;
    while (i > 0 && isWord(text[i - 1])) i -= 1;
    return i;
  }

  function findUrlWordBoundaryRight(text, pos) {
    let i = Math.max(0, Math.min(pos, text.length));
    const isWord = ch => /[A-Za-z0-9_]/.test(ch);
    while (i < text.length && !isWord(text[i])) i += 1;
    while (i < text.length && isWord(text[i])) i += 1;
    return i;
  }

  const api = {
    internalKindFromUrl,
    isWebTab,
    tabIconKind,
    getTabFaviconCandidates,
    formatDisplayUrl,
    formatTabTitle,
    mergeOmniboxItems,
    findUrlWordBoundaryLeft,
    findUrlWordBoundaryRight,
  };

  if (typeof module === 'object' && module.exports) {
    module.exports = api;
  }
  root.WBUtils = api;
})(typeof globalThis !== 'undefined' ? globalThis : this);
