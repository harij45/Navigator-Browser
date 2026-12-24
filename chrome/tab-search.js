(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const input = document.getElementById('tabSearchInput');
  const listEl = document.getElementById('tabSearchList');

  const FALLBACK_GLOBE_SVG =
    '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"></circle><line x1="3.6" y1="9" x2="20.4" y2="9"></line><line x1="3.6" y1="15" x2="20.4" y2="15"></line><path d="M11.5 3a17 17 0 0 0 0 18"></path><path d="M12.5 3a17 17 0 0 1 0 18"></path></svg>';
  const CLOSE_SVG =
    '<svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>';

  let rawData = { currentWindowId: 'main', windowCount: 1, openTabs: [], closedTabs: [] };
  let flatItems = [];
  let selectedIndex = 0;

  function formatHost(url) {
    const raw = String(url || '').trim();
    if (!raw) return 'New Tab';
    if (raw.startsWith('navigator://')) return raw;
    try {
      const parsed = new URL(raw);
      const host = parsed.hostname.replace(/^www\./, '');
      const path = parsed.pathname && parsed.pathname !== '/' ? parsed.pathname : '';
      return (host + path).slice(0, 72);
    } catch {
      return raw.slice(0, 72);
    }
  }

  function fuzzyScore(query, text) {
    if (!query) return 1;
    const hay = String(text || '').toLowerCase();
    if (!hay) return -1;
    const idx = hay.indexOf(query);
    if (idx !== -1) {
      return 1000 - idx * 2 - (hay.length - query.length) * 0.1;
    }
    let qi = 0;
    let score = 0;
    let lastMatch = -1;
    for (let i = 0; i < hay.length && qi < query.length; i += 1) {
      if (hay[i] === query[qi]) {
        score += lastMatch === i - 1 ? 14 : 6;
        if (i === 0 || hay[i - 1] === ' ' || hay[i - 1] === '/' || hay[i - 1] === '.' || hay[i - 1] === '-') {
          score += 8;
        }
        lastMatch = i;
        qi += 1;
      }
    }
    return qi === query.length ? score : -1;
  }

  function scoreEntry(q, item) {
    if (!q) return item.isCurrentWindow ? 10 : 5;
    const sTitle = fuzzyScore(q, item.title || '');
    const sUrl = fuzzyScore(q, item.url || '');
    const best = Math.max(sTitle >= 0 ? sTitle + 40 : -1, sUrl);
    if (best < 0) return -1;
    return best + (item.isCurrentWindow ? 15 : 0);
  }

  function renderList() {
    if (!listEl) return;
    const q = String(input?.value || '').trim().toLowerCase();
    const open = (Array.isArray(rawData.openTabs) ? rawData.openTabs : [])
      .map(t => ({ ...t, kind: 'open', _score: scoreEntry(q, t) }))
      .filter(t => t._score >= 0)
      .sort((a, b) => (q ? b._score - a._score : 0));

    const closed = (Array.isArray(rawData.closedTabs) ? rawData.closedTabs : [])
      .map(t => ({ ...t, kind: 'closed', _score: scoreEntry(q, t) }))
      .filter(t => t._score >= 0)
      .sort((a, b) => (q ? b._score - a._score : 0))
      .slice(0, 8);

    flatItems = [...open, ...closed];
    if (selectedIndex >= flatItems.length) {
      selectedIndex = Math.max(0, flatItems.length - 1);
    }

    listEl.replaceChildren();

    if (flatItems.length === 0) {
      const empty = document.createElement('div');
      empty.className = 'tab-search-empty';
      empty.textContent = q ? 'No matching tabs found' : 'No open tabs';
      listEl.appendChild(empty);
      return;
    }

    let globalIdx = 0;

    function appendSection(heading, entries) {
      if (entries.length === 0) return;
      const hdr = document.createElement('div');
      hdr.className = 'tab-search-section';
      hdr.textContent = heading;
      listEl.appendChild(hdr);

      for (const item of entries) {
        const idx = globalIdx++;
        const row = document.createElement('div');
        row.className = `tab-search-row${idx === selectedIndex ? ' is-selected' : ''}${item.sleeping ? ' is-sleeping' : ''}`;
        row.setAttribute('role', 'option');
        row.setAttribute('aria-selected', String(idx === selectedIndex));
        row.dataset.itemIndex = String(idx);

        const iconWrap = document.createElement('span');
        iconWrap.className = 'tab-search-row-icon';
        if (typeof item.favicon === 'string' && (item.favicon.startsWith('http') || item.favicon.startsWith('data:image/'))) {
          const img = document.createElement('img');
          img.src = item.favicon;
          img.alt = '';
          img.addEventListener('error', () => {
            iconWrap.innerHTML = FALLBACK_GLOBE_SVG;
          }, { once: true });
          iconWrap.appendChild(img);
        } else {
          iconWrap.innerHTML = FALLBACK_GLOBE_SVG;
        }

        const copy = document.createElement('div');
        copy.className = 'tab-search-row-copy';

        const title = document.createElement('div');
        title.className = 'tab-search-row-title';
        title.textContent = item.title || formatHost(item.url);

        const sub = document.createElement('div');
        sub.className = 'tab-search-row-url';
        sub.textContent = formatHost(item.url);

        copy.append(title, sub);

        const badges = document.createElement('div');
        badges.className = 'tab-search-badges';

        if (item.kind === 'open') {
          if (item.isActive && item.isCurrentWindow) {
            const b = document.createElement('span');
            b.className = 'tab-search-badge is-active';
            b.textContent = 'Current';
            badges.appendChild(b);
          }
          if (item.pinned) {
            const b = document.createElement('span');
            b.className = 'tab-search-badge';
            b.textContent = 'Pinned';
            badges.appendChild(b);
          }
          if (item.audible) {
            const b = document.createElement('span');
            b.className = 'tab-search-badge is-audio';
            b.textContent = item.muted ? 'Muted' : 'Audio';
            badges.appendChild(b);
          }
          if (item.sleeping) {
            const b = document.createElement('span');
            b.className = 'tab-search-badge is-sleeping';
            b.textContent = 'Sleeping';
            badges.appendChild(b);
          }
          if ((rawData.windowCount || 1) > 1 && !item.isCurrentWindow) {
            const b = document.createElement('span');
            b.className = 'tab-search-badge';
            b.textContent = item.isPrivate ? `Private ${item.windowIndex}` : `Win ${item.windowIndex}`;
            badges.appendChild(b);
          }
          const closeBtn = document.createElement('button');
          closeBtn.type = 'button';
          closeBtn.className = 'tab-search-close-btn';
          closeBtn.title = 'Close Tab (⌘⌫)';
          closeBtn.setAttribute('aria-label', 'Close Tab');
          closeBtn.innerHTML = CLOSE_SVG;
          closeBtn.addEventListener('click', ev => {
            ev.stopPropagation();
            void closeOpenTab(item.id);
          });
          badges.appendChild(closeBtn);
        } else {
          const b = document.createElement('span');
          b.className = 'tab-search-badge';
          b.textContent = 'Reopen';
          badges.appendChild(b);
        }

        row.append(iconWrap, copy, badges);
        row.addEventListener('mouseenter', () => {
          if (selectedIndex !== idx) {
            selectedIndex = idx;
            updateSelectionDom();
          }
        });
        row.addEventListener('click', () => {
          void pickItem(item);
        });
        listEl.appendChild(row);
      }
    }

    appendSection(`Open Tabs (${open.length})`, open);
    appendSection(`Recently Closed (${closed.length})`, closed);
  }

  function updateSelectionDom() {
    if (!listEl) return;
    const rows = listEl.querySelectorAll('.tab-search-row');
    rows.forEach(r => {
      const idx = Number(r.dataset.itemIndex);
      const sel = idx === selectedIndex;
      r.classList.toggle('is-selected', sel);
      r.setAttribute('aria-selected', String(sel));
      if (sel) {
        r.scrollIntoView({ block: 'nearest' });
      }
    });
  }

  async function pickItem(item) {
    if (!item) return;
    try {
      if (item.kind === 'closed') {
        await invoke('chrome_tab_search_pick', {
          kind: 'closed',
          windowId: item.windowId,
          closedIndex: item.closedIndex,
        });
      } else {
        await invoke('chrome_tab_search_pick', {
          kind: 'open',
          tabId: item.id,
        });
      }
    } catch (err) {
      console.error(err);
    }
  }

  async function closeOpenTab(tabId) {
    if (!tabId) return;
    try {
      await invoke('chrome_close_tab', { tabId });
      await refreshItems();
    } catch (err) {
      console.error(err);
    }
  }

  async function refreshItems() {
    try {
      const data = await invoke('chrome_get_tab_search_items');
      if (data) {
        rawData = data;
        renderList();
      }
    } catch (err) {
      console.error(err);
    }
  }

  function dismiss() {
    void invoke('chrome_hide_tab_search').catch(() => {});
  }

  function openWithPayload(payload) {
    if (payload) rawData = payload;
    if (input) {
      input.value = '';
      selectedIndex = 0;
      renderList();
      requestAnimationFrame(() => {
        input.focus();
        input.select();
      });
    } else {
      renderList();
    }
  }

  input?.addEventListener('input', () => {
    selectedIndex = 0;
    renderList();
  });

  window.addEventListener('keydown', ev => {
    if (ev.key === 'Escape') {
      ev.preventDefault();
      dismiss();
      return;
    }
    if (ev.key === 'ArrowDown') {
      ev.preventDefault();
      if (flatItems.length > 0) {
        selectedIndex = (selectedIndex + 1) % flatItems.length;
        updateSelectionDom();
      }
      return;
    }
    if (ev.key === 'ArrowUp') {
      ev.preventDefault();
      if (flatItems.length > 0) {
        selectedIndex = (selectedIndex - 1 + flatItems.length) % flatItems.length;
        updateSelectionDom();
      }
      return;
    }
    if (ev.key === 'Enter') {
      ev.preventDefault();
      const item = flatItems[selectedIndex];
      if (item) void pickItem(item);
      return;
    }
    if (ev.key === 'Backspace' && (ev.metaKey || ev.ctrlKey)) {
      const item = flatItems[selectedIndex];
      if (item && item.kind === 'open') {
        ev.preventDefault();
        void closeOpenTab(item.id);
      }
    }
  });

  window.addEventListener('blur', () => {
    dismiss();
  });

  void listen('tab-search-open', event => {
    openWithPayload(event.payload);
  });

  void refreshItems().then(() => {
    input?.focus();
  });
})();
