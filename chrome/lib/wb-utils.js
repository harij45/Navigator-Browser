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

  function computeUrlWindowDragZone({ formWidth, textWidth, leadingPad, rightActionsWidth }) {
    const fw = Number(formWidth) || 0;
    if (fw <= 0) return null;
    const pad = Math.max(0, Number(leadingPad) || 0);
    const zoneRight = Math.max(0, Number(rightActionsWidth) || 0) + 4;
    const contentRight = fw - zoneRight;
    const innerWidth = contentRight - pad;
    if (innerWidth < 16) return null;

    const tw = Math.max(0, Number(textWidth) || 0);
    const gap = Math.round(Math.min(24, Math.max(6, innerWidth * 0.08)));
    const idealLeft = Math.ceil(pad + tw + gap);

    // Adapt the right-hand window-drag zone to the active pill's available width
    // so narrow pills or long URLs keep a usable window-drag handle while the
    // left side (favicon + start of URL) remains a tab-drag target.
    const minDragWidth = Math.min(64, Math.max(20, Math.round(innerWidth * 0.48)));
    const minTabTextWidth = Math.min(44, Math.max(8, Math.round(innerWidth * 0.34)));
    const fallbackLeft = Math.max(pad + minTabTextWidth, contentRight - minDragWidth);
    const zoneLeft = Math.min(idealLeft, fallbackLeft);
    const availWidth = contentRight - zoneLeft;
    if (availWidth < 14) return null;

    return {
      left: zoneLeft,
      right: zoneRight,
      width: availWidth,
    };
  }

  function formatHomeClockLine(date, options = {}) {
    const { showTime = false, showDate = false, locale = undefined } = options;
    if (!showTime && !showDate) return '';
    const d = date instanceof Date ? date : new Date(date);
    if (Number.isNaN(d.getTime())) return '';

    const parts = [];
    if (showTime) {
      try {
        parts.push(
          new Intl.DateTimeFormat(locale, {
            hour: 'numeric',
            minute: '2-digit',
          }).format(d)
        );
      } catch {
        const hh = String(d.getHours()).padStart(2, '0');
        const mm = String(d.getMinutes()).padStart(2, '0');
        parts.push(`${hh}:${mm}`);
      }
    }
    if (showDate) {
      try {
        parts.push(
          new Intl.DateTimeFormat(locale, {
            weekday: 'long',
            day: 'numeric',
            month: 'long',
          }).format(d)
        );
      } catch {
        parts.push(d.toDateString());
      }
    }
    return parts.join(' · ');
  }

  function normalizeShortcutUrl(raw) {
    const trimmed = String(raw || '').trim();
    if (!trimmed) return '';
    const candidate = /^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//.test(trimmed)
      ? trimmed
      : `https://${trimmed}`;
    try {
      const parsed = new URL(candidate);
      if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return '';
      if (!parsed.hostname || !parsed.hostname.includes('.') && parsed.hostname !== 'localhost') {
        return '';
      }
      return parsed.toString();
    } catch {
      return '';
    }
  }

  function defaultShortcutTitle(rawUrl) {
    try {
      const u = new URL(rawUrl);
      const host = u.hostname.replace(/^www\./i, '');
      const seg = host.split('.')[0] || host;
      return seg ? seg.charAt(0).toUpperCase() + seg.slice(1) : host;
    } catch {
      return String(rawUrl || '').trim();
    }
  }

  function reorderList(items, fromIndex, toIndex) {
    if (!Array.isArray(items)) return [];
    const from = Number(fromIndex);
    const to = Number(toIndex);
    if (
      !Number.isInteger(from) ||
      !Number.isInteger(to) ||
      from < 0 ||
      to < 0 ||
      from >= items.length ||
      to >= items.length ||
      from === to
    ) {
      return items.slice();
    }
    const next = items.slice();
    const [moved] = next.splice(from, 1);
    next.splice(to, 0, moved);
    return next;
  }

  /**
   * Analyzes RGBA pixel data of an icon and returns true only when the icon is
   * both transparent (cutout silhouette) and predominantly dark (e.g. GitHub's
   * dark Octocat on a transparent background), so it needs a small light plate
   * to stay visible on dark shortcut tiles. Colorful, bright, or opaque icons
   * return false and are left untouched.
   */
  function analyzeIconNeedsLightPlate(rgbaData) {
    if (!rgbaData || rgbaData.length < 4) return false;
    const totalPixels = Math.floor(rgbaData.length / 4);
    if (totalPixels === 0) return false;

    let transparentCount = 0;
    let visibleCount = 0;
    let brightOrVividCount = 0;
    let lumSum = 0;

    for (let i = 0; i < totalPixels; i++) {
      const idx = i * 4;
      const a = rgbaData[idx + 3];
      if (a < 128) transparentCount += 1;
      if (a < 40) continue;

      const r = rgbaData[idx] / 255;
      const g = rgbaData[idx + 1] / 255;
      const b = rgbaData[idx + 2] / 255;
      const lum = 0.299 * r + 0.587 * g + 0.114 * b;
      const maxC = Math.max(r, g, b);
      const minC = Math.min(r, g, b);
      const chroma = maxC - minC;

      visibleCount += 1;
      lumSum += lum;
      if (lum >= 0.34 || (maxC >= 0.45 && chroma >= 0.22)) {
        brightOrVividCount += 1;
      }
    }

    if (visibleCount === 0) return false;
    const transparentRatio = transparentCount / totalPixels;
    if (transparentRatio < 0.08) return false;

    const meanLum = lumSum / visibleCount;
    const brightOrVividRatio = brightOrVividCount / visibleCount;
    return meanLum < 0.22 && brightOrVividRatio < 0.18;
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
    computeUrlWindowDragZone,
    formatHomeClockLine,
    normalizeShortcutUrl,
    defaultShortcutTitle,
    reorderList,
    analyzeIconNeedsLightPlate,
  };

  if (typeof module === 'object' && module.exports) {
    module.exports = api;
  }
  root.WBUtils = api;
})(typeof globalThis !== 'undefined' ? globalThis : this);
