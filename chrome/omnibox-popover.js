(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const headerEl = document.getElementById('omniboxHeader');
  const listEl = document.getElementById('omniboxList');

  const TYPE_ICONS = {
    search: '<svg width="13.5" height="13.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="7.5"></circle><line x1="20" y1="20" x2="16.4" y2="16.4"></line></svg>',
    history: '<svg width="13.5" height="13.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="9"></circle><polyline points="12 7 12 12 15.5 14"></polyline></svg>',
    bookmark: '<svg width="13.5" height="13.5" viewBox="0 0 24 24" fill="currentColor" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z"></path></svg>',
    tab: '<svg width="13.5" height="13.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="4" width="18" height="16" rx="2.5"></rect><path d="M3 9h18"></path><path d="M9 4v5"></path></svg>',
  };

  const INTERNAL_ICONS = {
    history: TYPE_ICONS.history,
    bookmarks: TYPE_ICONS.bookmark,
    extensions: '<svg width="13.5" height="13.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M19.439 7.85c-.049.322.059.648.289.878l1.568 1.568c.47.47.706 1.087.706 1.704s-.235 1.233-.706 1.704l-1.611 1.611a.98.98 0 0 1-.837.276c-.47-.07-.802-.48-.968-.925a2.501 2.501 0 1 0-3.214 3.214c.446.166.855.497.925.968a.979.979 0 0 1-.276.837l-1.61 1.61a2.404 2.404 0 0 1-1.705.707 2.402 2.402 0 0 1-1.704-.706l-1.568-1.568a1.026 1.026 0 0 0-.877-.29c-.493.074-.84.504-1.02.968a2.5 2.5 0 1 1-3.237-3.237c.464-.18.894-.527.967-1.02a1.026 1.026 0 0 0-.289-.877l-1.568-1.568A2.402 2.402 0 0 1 1.998 12c0-.617.236-1.234.706-1.704L4.23 8.77c.24-.24.581-.353.917-.303.515.077.877.528 1.073 1.01a2.5 2.5 0 1 0 3.259-3.259c-.482-.196-.933-.558-1.01-1.073-.05-.336.062-.676.303-.917l1.525-1.525A2.402 2.402 0 0 1 12 1.998c.617 0 1.234.236 1.704.706l1.568 1.568c.23.23.556.338.877.29.493-.074.84-.504 1.02-.968a2.5 2.5 0 1 1 3.237 3.237c-.464.18-.894.527-.967 1.02z"></path></svg>',
    settings: '<svg width="13.5" height="13.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.95" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="3"></circle><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.01a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51h.01a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.01a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"></path></svg>',
  };

  function getFaviconCandidates(item) {
    const out = [];
    const primary = typeof item?.favicon === 'string' ? item.favicon.trim() : '';
    if (
      primary &&
      (primary.startsWith('https://') ||
        primary.startsWith('http://') ||
        primary.startsWith('data:image/'))
    ) {
      out.push(primary);
    }
    const rawUrl = String(item?.url || '').trim();
    if (rawUrl) {
      try {
        const parsed = new URL(rawUrl);
        if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
          const fallback = `${parsed.origin}/favicon.ico`;
          if (!out.includes(fallback)) out.push(fallback);
        }
      } catch {}
    }
    return out;
  }

  function renderRowIcon(iconEl, item, kind) {
    const fallbackSvg = TYPE_ICONS[kind] || TYPE_ICONS.search;
    if (kind === 'search') {
      iconEl.innerHTML = fallbackSvg;
      return;
    }
    const cleanUrl = String(item?.url || '').trim().replace(/\/+$/, '').toLowerCase();
    if (cleanUrl === 'navigator://history') {
      iconEl.innerHTML = INTERNAL_ICONS.history;
      return;
    }
    if (cleanUrl === 'navigator://bookmarks') {
      iconEl.innerHTML = INTERNAL_ICONS.bookmarks;
      return;
    }
    if (cleanUrl === 'navigator://extensions') {
      iconEl.innerHTML = INTERNAL_ICONS.extensions;
      return;
    }
    if (cleanUrl === 'navigator://settings') {
      iconEl.innerHTML = INTERNAL_ICONS.settings;
      return;
    }

    const candidates = getFaviconCandidates(item);
    if (!candidates.length) {
      iconEl.innerHTML = fallbackSvg;
      return;
    }

    let candIdx = 0;
    const img = document.createElement('img');
    img.className = 'omnibox-favicon-img';
    img.alt = '';
    img.decoding = 'async';
    img.referrerPolicy = 'no-referrer';
    img.addEventListener('error', () => {
      candIdx += 1;
      if (candIdx < candidates.length) {
        img.src = candidates[candIdx];
      } else {
        iconEl.innerHTML = fallbackSvg;
      }
    });
    img.src = candidates[0];
    iconEl.appendChild(img);
  }

  let currentItems = [];
  let selectedIndex = -1;

  function appendHighlightedText(parent, rawText, query) {
    const text = String(rawText || '');
    const cleanQ = String(query || '').trim();
    if (!cleanQ || !text) {
      parent.textContent = text;
      return;
    }
    const lowerText = text.toLowerCase();
    const terms = cleanQ
      .toLowerCase()
      .split(/\s+/)
      .filter(Boolean)
      .sort((a, b) => b.length - a.length);

    if (!terms.length) {
      parent.textContent = text;
      return;
    }

    // Find first matching range for clean non-noisy highlight
    let bestStart = -1;
    let bestLen = 0;
    for (const term of terms) {
      const idx = lowerText.indexOf(term);
      if (idx !== -1 && (bestStart === -1 || idx < bestStart || (idx === bestStart && term.length > bestLen))) {
        bestStart = idx;
        bestLen = term.length;
      }
    }

    if (bestStart === -1 || bestLen <= 0) {
      parent.textContent = text;
      return;
    }

    if (bestStart > 0) {
      parent.appendChild(document.createTextNode(text.slice(0, bestStart)));
    }
    const mark = document.createElement('mark');
    mark.className = 'omnibox-match';
    mark.textContent = text.slice(bestStart, bestStart + bestLen);
    parent.appendChild(mark);
    if (bestStart + bestLen < text.length) {
      parent.appendChild(document.createTextNode(text.slice(bestStart + bestLen)));
    }
  }

  function applySelectedHighlight(nextIndex) {
    selectedIndex = typeof nextIndex === 'number' ? nextIndex : -1;
    if (!listEl) return;
    const rows = listEl.querySelectorAll('.omnibox-row');
    rows.forEach((row, idx) => {
      const active = idx === selectedIndex;
      row.classList.toggle('is-selected', active);
      row.setAttribute('aria-selected', String(active));
      if (active) {
        try {
          row.scrollIntoView({ block: 'nearest' });
        } catch {}
      }
    });
  }

  function render(payload) {
    if (!listEl) return;
    const data = payload || {};
    const items = Array.isArray(data.items) ? data.items.slice(0, 8) : [];
    const query = String(data.query || '');
    const header = String(data.header || '').trim();
    const engineLabel = String(data.searchEngineLabel || 'DuckDuckGo');

    currentItems = items;
    selectedIndex = typeof data.selectedIndex === 'number' ? data.selectedIndex : -1;

    if (headerEl) {
      headerEl.hidden = !header;
      headerEl.textContent = header;
    }

    listEl.replaceChildren();
    items.forEach((item, idx) => {
      const kind = item.kind || 'search';
      const row = document.createElement('div');
      row.className = `omnibox-row kind-${kind}${idx === selectedIndex ? ' is-selected' : ''}`;
      row.setAttribute('role', 'option');
      row.setAttribute('aria-selected', String(idx === selectedIndex));
      row.dataset.idx = String(idx);

      const iconEl = document.createElement('span');
      iconEl.className = `omnibox-row-icon kind-${kind}`;
      iconEl.setAttribute('aria-hidden', 'true');
      renderRowIcon(iconEl, item, kind);

      const mainEl = document.createElement('div');
      mainEl.className = 'omnibox-row-main';

      const textEl = document.createElement('span');
      textEl.className = 'omnibox-row-text';
      appendHighlightedText(textEl, item.text || item.displayUrl || item.url || '', query);
      mainEl.appendChild(textEl);

      const displayUrl = String(item.displayUrl || '').trim();
      if (displayUrl && displayUrl.toLowerCase() !== String(item.text || '').trim().toLowerCase()) {
        const sep = document.createElement('span');
        sep.className = 'omnibox-row-sep';
        sep.textContent = '—';
        sep.setAttribute('aria-hidden', 'true');

        const urlEl = document.createElement('span');
        urlEl.className = 'omnibox-row-url';
        appendHighlightedText(urlEl, displayUrl, query);

        mainEl.append(sep, urlEl);
      }

      row.append(iconEl, mainEl);

      if (kind === 'tab') {
        const badge = document.createElement('span');
        badge.className = 'omnibox-row-badge is-tab';
        badge.textContent = 'Switch to tab';
        row.appendChild(badge);
      } else if (kind === 'search') {
        const hint = document.createElement('span');
        hint.className = 'omnibox-row-hint';
        hint.textContent = `Search ${engineLabel}`;
        row.appendChild(hint);
      }

      listEl.appendChild(row);
    });
  }

  listEl?.addEventListener('mousedown', e => {
    if (e.button !== 0) return;
    const row = e.target?.closest?.('.omnibox-row[data-idx]');
    if (!row) return;
    e.preventDefault();
    e.stopPropagation();
    const idx = Number(row.dataset.idx);
    const item = Number.isInteger(idx) ? currentItems[idx] : null;
    if (!item) return;
    if (!item.url && typeof item.displayUrl === 'string' && item.displayUrl.startsWith('@')) {
      const emit = window.__TAURI__?.event?.emit;
      if (typeof emit === 'function') {
        void emit('omnibox-fill', { text: item.displayUrl }).catch(() => {});
      }
      return;
    }
    void invoke('chrome_omnibox_pick', {
      kind: item.kind || 'search',
      url: item.url || null,
      text: item.text || null,
      tabId: item.tabId || null,
    }).catch(err => console.error(err));
  });

  document.documentElement.addEventListener('mouseenter', () => {
    void invoke('chrome_omnibox_hover', { hovered: true }).catch(() => {});
  });
  document.documentElement.addEventListener('mouseleave', () => {
    void invoke('chrome_omnibox_hover', { hovered: false }).catch(() => {});
  });

  void listen('omnibox-update', event => render(event.payload));
  void listen('omnibox-highlight', event => applySelectedHighlight(event.payload));
  if (window.__WB_INITIAL_OMNIBOX__) {
    render(window.__WB_INITIAL_OMNIBOX__);
    delete window.__WB_INITIAL_OMNIBOX__;
  }
})();
