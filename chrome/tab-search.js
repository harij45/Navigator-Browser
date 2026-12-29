(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;
  const paletteUtils = window.WbCommandPalette;

  const input = document.getElementById('tabSearchInput');
  const listEl = document.getElementById('tabSearchList');

  const FALLBACK_GLOBE_SVG =
    '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"></circle><line x1="3.6" y1="9" x2="20.4" y2="9"></line><line x1="3.6" y1="15" x2="20.4" y2="15"></line><path d="M11.5 3a17 17 0 0 0 0 18"></path><path d="M12.5 3a17 17 0 0 1 0 18"></path></svg>';
  const ACTION_SVG =
    '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="4 17 10 11 4 5"></polyline><line x1="12" y1="19" x2="20" y2="19"></line></svg>';
  const BOOKMARK_SVG =
    '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z"></path></svg>';
  const HISTORY_SVG =
    '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"></circle><polyline points="12 7 12 12 15.5 14"></polyline></svg>';
  const CLOSE_SVG =
    '<svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>';

  const PALETTE_ACTIONS = [
    { id: 'new_tab', title: 'New Tab', subtitle: 'Open a new tab in this window', shortcut: '⌘T', keywords: 'tab create open' },
    { id: 'new_window', title: 'New Window', subtitle: 'Open a new browser window', shortcut: '⌘N', keywords: 'window create' },
    { id: 'new_private_window', title: 'New Private Window', subtitle: 'Browse without saving history', shortcut: '⇧⌘N', keywords: 'incognito private' },
    { id: 'split_tab', title: 'New Split Tab', subtitle: 'Open a second page side by side', shortcut: '⌥⌘S', keywords: 'split view pane side' },
    { id: 'unsplit_tab', title: 'Unsplit Current Tab', subtitle: 'Leave split view for the active tab', shortcut: '⌥⇧⌘S', keywords: 'split exit close pane' },
    { id: 'toggle_reader', title: 'Toggle Reader Mode', subtitle: 'Clean article view for current page', shortcut: '⇧⌘R', keywords: 'reader article focus' },
    { id: 'toggle_pip', title: 'Picture in Picture', subtitle: 'Pop active video into a floating player', shortcut: '⌥⌘P', keywords: 'pip video floating' },
    { id: 'toggle_bookmarks_bar', title: 'Toggle Bookmarks Bar', subtitle: 'Show or hide the bookmarks bar', shortcut: '⇧⌘B', keywords: 'bookmarks bar toolbar' },
    { id: 'open_history', title: 'Open History', subtitle: 'View and search browsing history', shortcut: '⌘Y', keywords: 'history visited recent' },
    { id: 'open_bookmarks', title: 'Open Bookmarks', subtitle: 'Manage bookmarks and folders', shortcut: '⌥⌘B', keywords: 'bookmarks favorites manager' },
    { id: 'open_downloads', title: 'Open Downloads', subtitle: 'View downloaded and active files', shortcut: '⌘J', keywords: 'downloads files manager' },
    { id: 'open_passwords', title: 'Open Passwords', subtitle: 'Manage saved passwords and logins', shortcut: '', keywords: 'passwords keychain vault logins' },
    { id: 'open_extensions', title: 'Open Extensions', subtitle: 'Manage installed browser extensions', shortcut: '', keywords: 'extensions addons plugins' },
    { id: 'open_settings', title: 'Open Settings', subtitle: 'Configure Navigator preferences', shortcut: '⌘,', keywords: 'settings preferences options' },
    { id: 'open_performance', title: 'Open Performance Monitor', subtitle: 'Inspect memory, CPU, and tab activity', shortcut: '⇧⌘P', keywords: 'performance cpu ram memory tasks' },
    { id: 'toggle_theme', title: 'Toggle Light / Dark Theme', subtitle: 'Switch browser appearance', shortcut: '', keywords: 'theme dark light appearance mode' },
    { id: 'clear_cache', title: 'Clear Cache', subtitle: 'Clear cached web assets and images', shortcut: '', keywords: 'cache clear browsing data' },
    { id: 'hard_reload', title: 'Hard Reload (Bypass Cache)', subtitle: 'Reload current page without cache', shortcut: '⌥⌘R', keywords: 'reload refresh hard bypass cache' },
    { id: 'open_devtools', title: 'Open Developer Tools', subtitle: 'Inspect current tab with Web Inspector', shortcut: '⌥⌘I', keywords: 'devtools inspector console debug' },
  ];

  let rawData = {
    currentWindowId: 'main',
    windowCount: 1,
    isPrivate: false,
    openTabs: [],
    closedTabs: [],
    bookmarks: [],
    history: [],
  };
  let flatItems = [];
  let selectedIndex = 0;
  let searchTimer = null;
  let querySeq = 0;

  function formatHost(url) {
    const raw = String(url || '').trim();
    if (!raw) return 'New Tab';
    if (raw.startsWith('navigator://')) return raw;
    try {
      const parsed = new URL(raw);
      const host = parsed.hostname.replace(/^www\./, '');
      const path = parsed.pathname && parsed.pathname !== '/' ? parsed.pathname : '';
      const search = parsed.search || '';
      return `${host}${path}${search}`.slice(0, 80);
    } catch {
      return raw.slice(0, 80);
    }
  }

  function renderIcon(item) {
    const iconWrap = document.createElement('span');
    iconWrap.className = 'tab-search-row-icon';
    if (item.kind === 'action') {
      iconWrap.classList.add('is-action');
      iconWrap.innerHTML = ACTION_SVG;
      return iconWrap;
    }
    const fallback = item.kind === 'bookmark'
      ? BOOKMARK_SVG
      : item.kind === 'history'
        ? HISTORY_SVG
        : FALLBACK_GLOBE_SVG;
    if (typeof item.favicon === 'string' && (item.favicon.startsWith('http') || item.favicon.startsWith('data:image/'))) {
      iconWrap.classList.add('has-favicon');
      const img = document.createElement('img');
      img.src = item.favicon;
      img.alt = '';
      img.addEventListener('error', () => {
        iconWrap.classList.remove('has-favicon');
        iconWrap.innerHTML = fallback;
      }, { once: true });
      iconWrap.appendChild(img);
    } else {
      iconWrap.innerHTML = fallback;
    }
    return iconWrap;
  }

  function renderList() {
    if (!listEl) return;
    const rawQuery = String(input?.value || '');
    const result = paletteUtils.filterCommandPalette(rawQuery, rawData, PALETTE_ACTIONS);
    flatItems = result.flat;
    if (selectedIndex >= flatItems.length) {
      selectedIndex = Math.max(0, flatItems.length - 1);
    }

    listEl.replaceChildren();

    if (flatItems.length === 0) {
      const empty = document.createElement('div');
      empty.className = 'tab-search-empty';
      empty.textContent = result.commandMode
        ? 'No matching commands found'
        : result.query
          ? 'No matching tabs, bookmarks, history, or commands'
          : 'No open tabs';
      listEl.appendChild(empty);
      return;
    }

    let globalIdx = 0;

    function appendSection(heading, entries) {
      if (!entries || entries.length === 0) return;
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

        const iconWrap = renderIcon(item);

        const copy = document.createElement('div');
        copy.className = 'tab-search-row-copy';

        const title = document.createElement('div');
        title.className = 'tab-search-row-title';
        title.textContent = item.title || formatHost(item.url);

        const sub = document.createElement('div');
        sub.className = 'tab-search-row-url';
        sub.textContent = item.kind === 'action' ? item.subtitle : formatHost(item.url);
        if (item.url) sub.title = item.url;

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
          closeBtn.addEventListener('click', (ev) => {
            ev.stopPropagation();
            void closeOpenTab(item.id);
          });
          badges.appendChild(closeBtn);
        } else if (item.kind === 'action') {
          if (item.shortcut) {
            const k = document.createElement('kbd');
            k.className = 'tab-search-kbd';
            k.textContent = item.shortcut;
            badges.appendChild(k);
          } else {
            const b = document.createElement('span');
            b.className = 'tab-search-badge is-action';
            b.textContent = 'Run';
            badges.appendChild(b);
          }
        } else if (item.kind === 'bookmark') {
          const b = document.createElement('span');
          b.className = 'tab-search-badge is-bookmark';
          b.textContent = item.folder && item.folder !== 'Bookmarks' ? item.folder : 'Bookmark';
          badges.appendChild(b);
        } else if (item.kind === 'history') {
          const b = document.createElement('span');
          b.className = 'tab-search-badge is-history';
          b.textContent = 'History';
          badges.appendChild(b);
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

    appendSection(`Open Tabs (${result.openTabs.length})`, result.openTabs);
    appendSection(`Commands (${result.actions.length})`, result.actions);
    appendSection(`Bookmarks (${result.bookmarks.length})`, result.bookmarks);
    appendSection(`History (${result.history.length})`, result.history);
    appendSection(`Recently Closed (${result.closedTabs.length})`, result.closedTabs);
  }

  function updateSelectionDom() {
    if (!listEl) return;
    const rows = listEl.querySelectorAll('.tab-search-row');
    rows.forEach((r) => {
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
      } else if (item.kind === 'action') {
        await invoke('chrome_tab_search_pick', {
          kind: 'action',
          action: item.id,
        });
      } else if (item.kind === 'bookmark' || item.kind === 'history') {
        await invoke('chrome_tab_search_pick', {
          kind: item.kind,
          url: item.url,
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
      await refreshItems(input?.value || '');
    } catch (err) {
      console.error(err);
    }
  }

  async function refreshItems(queryText = '') {
    const mySeq = ++querySeq;
    const q = String(queryText || '').trim();
    try {
      const data = await invoke('chrome_get_tab_search_items', {
        query: q && !q.startsWith('>') ? q : null,
      });
      if (mySeq !== querySeq) return;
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
    clearTimeout(searchTimer);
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
    clearTimeout(searchTimer);
    const val = String(input.value || '').trim();
    if (val && !val.startsWith('>')) {
      searchTimer = setTimeout(() => {
        void refreshItems(val);
      }, 110);
    }
  });

  window.addEventListener('keydown', (ev) => {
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

  void listen('tab-search-open', (event) => {
    openWithPayload(event.payload);
  });

  void refreshItems().then(() => {
    input?.focus();
  });
})();
