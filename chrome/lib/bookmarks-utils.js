// Pure, DOM-free helpers shared by the Bookmarks manager and Node tests.
// Loaded as a classic script before bookmarks.js; also require()-able in Node.
(function (root) {
  'use strict';

  function normalizeBookmarkKey(rawUrl) {
    const s = String(rawUrl || '').trim();
    if (!s) return '';
    try {
      const u = new URL(s);
      u.hash = '';
      if ((u.protocol === 'http:' && u.port === '80') || (u.protocol === 'https:' && u.port === '443')) {
        u.port = '';
      }
      u.hostname = u.hostname.toLowerCase();
      let pathname = u.pathname || '/';
      if (pathname.length > 1 && pathname.endsWith('/')) {
        pathname = pathname.slice(0, -1);
      }
      u.pathname = pathname;
      return u.toString();
    } catch {
      return s.toLowerCase().replace(/#.*$/, '').replace(/\/+$/, '');
    }
  }

  function formatBookmarkDisplayUrl(rawUrl) {
    const s = String(rawUrl || '').trim();
    if (!s) return '';
    try {
      const u = new URL(s);
      const host = u.hostname.replace(/^www\./i, '');
      const path = u.pathname === '/' && !u.search ? '' : `${u.pathname}${u.search}`;
      return `${host}${path}`;
    } catch {
      return s;
    }
  }

  function formatFolderLabel(f) {
    if (!f || f === 'Bookmarks') return 'Bookmarks Bar';
    return String(f).replace(/\//g, ' / ');
  }

  function filterAndSortBookmarks(entries, opts = {}) {
    const list = Array.isArray(entries) ? entries : [];
    const activeFolder = opts.folder || 'ALL';
    const q = String(opts.query || '').trim().toLowerCase();
    const sortCol = opts.sortCol || 'title';
    const sortDir = opts.sortDir === 'desc' ? 'desc' : 'asc';
    const folderPrefix = activeFolder !== 'ALL' ? `${activeFolder}/` : '';

    const filtered = list.filter((b) => {
      if (!b) return false;
      const bf = b.folder || 'Bookmarks';
      if (activeFolder !== 'ALL' && bf !== activeFolder && !bf.startsWith(folderPrefix)) return false;
      if (!q) return true;
      return (
        String(b.title || '').toLowerCase().includes(q)
        || String(b.url || '').toLowerCase().includes(q)
        || String(bf).toLowerCase().includes(q)
      );
    });

    const mult = sortDir === 'asc' ? 1 : -1;
    return [...filtered].sort((a, b) => {
      let cmp = 0;
      if (sortCol === 'url') {
        cmp = formatBookmarkDisplayUrl(a.url).localeCompare(formatBookmarkDisplayUrl(b.url));
      } else if (sortCol === 'folder') {
        cmp = formatFolderLabel(a.folder).localeCompare(formatFolderLabel(b.folder));
      } else {
        cmp = String(a.title || formatBookmarkDisplayUrl(a.url)).localeCompare(
          String(b.title || formatBookmarkDisplayUrl(b.url))
        );
      }
      if (cmp !== 0) return cmp * mult;
      return String(a.title || '').localeCompare(String(b.title || ''));
    });
  }

  function findDuplicateBookmarkGroups(entries) {
    const list = Array.isArray(entries) ? entries : [];
    const byKey = new Map();
    for (const entry of list) {
      if (!entry || !entry.url) continue;
      const key = normalizeBookmarkKey(entry.url);
      if (!key) continue;
      let bucket = byKey.get(key);
      if (!bucket) {
        bucket = [];
        byKey.set(key, bucket);
      }
      bucket.push(entry);
    }

    const groups = [];
    for (const [key, items] of byKey.entries()) {
      if (items.length < 2) continue;
      const sorted = [...items].sort((a, b) => {
        const ta = Date.parse(a.createdAt || '') || 0;
        const tb = Date.parse(b.createdAt || '') || 0;
        return ta - tb;
      });
      groups.push({
        key,
        displayUrl: formatBookmarkDisplayUrl(sorted[0].url),
        keep: sorted[0],
        duplicates: sorted.slice(1),
        items: sorted,
      });
    }
    groups.sort((a, b) => b.duplicates.length - a.duplicates.length || a.displayUrl.localeCompare(b.displayUrl));
    return groups;
  }

  const api = {
    normalizeBookmarkKey,
    formatBookmarkDisplayUrl,
    formatFolderLabel,
    filterAndSortBookmarks,
    findDuplicateBookmarkGroups,
  };

  if (typeof module === 'object' && module.exports) {
    module.exports = api;
  }
  if (root && typeof root === 'object') {
    root.WbBookmarksUtils = api;
  }
})(typeof window !== 'undefined' ? window : globalThis);
