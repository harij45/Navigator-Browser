(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const groupsEl = document.getElementById('historyGroups');
  const searchInput = document.getElementById('historySearchInput');
  const clearRangeSel = document.getElementById('historyClearRange');
  const clearBtn = document.getElementById('clearHistoryBtn');
  const emptyEl = document.getElementById('historyEmpty');
  const emptyTitle = document.getElementById('historyEmptyTitle');
  const emptySub = document.getElementById('historyEmptySub');
  const toastEl = document.getElementById('historyToast');

  const GLOBE_SVG = '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="9.5"></circle><line x1="2.5" y1="12" x2="21.5" y2="12"></line><path d="M12 2.5a14.5 14.5 0 0 1 0 19 14.5 14.5 0 0 1 0-19z"></path></svg>';
  const NEW_TAB_SVG = '<svg width="12.5" height="12.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"></path><polyline points="15 3 21 3 21 9"></polyline><line x1="10" y1="14" x2="21" y2="3"></line></svg>';
  const DELETE_SVG = '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>';

  let toastTimer = null;
  let searchTimer = null;

  function showToast(msg, isError = false) {
    if (!toastEl) return;
    clearTimeout(toastTimer);
    toastEl.textContent = msg;
    toastEl.className = `settings-toast-pill ${isError ? 'err' : 'ok'}`;
    toastEl.hidden = false;
    toastTimer = setTimeout(() => {
      toastEl.hidden = true;
    }, 2200);
  }

  function dayGroupLabel(date) {
    const now = new Date();
    const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
    const startOfDate = new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
    const diffDays = Math.round((startOfToday - startOfDate) / 86400000);
    if (diffDays === 0) return 'Today';
    if (diffDays === 1) return 'Yesterday';
    return date.toLocaleDateString(undefined, {
      weekday: 'long',
      month: 'short',
      day: 'numeric',
      year: date.getFullYear() !== now.getFullYear() ? 'numeric' : undefined,
    });
  }

  function formatTime(iso) {
    try {
      const d = new Date(iso);
      return d.toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' });
    } catch {
      return '';
    }
  }

  function formatDisplayHost(rawUrl) {
    try {
      const u = new URL(rawUrl);
      const host = u.hostname.replace(/^www\./i, '');
      const path = u.pathname === '/' ? '' : u.pathname;
      return `${host}${path}`;
    } catch {
      return rawUrl;
    }
  }

  function buildFavicon(entry) {
    const wrap = document.createElement('span');
    wrap.className = 'internal-item-icon';
    wrap.innerHTML = GLOBE_SVG;
    const candidates = [];
    if (entry.favicon) candidates.push(entry.favicon);
    try {
      const u = new URL(entry.url);
      if (u.protocol === 'http:' || u.protocol === 'https:') {
        const fb = `${u.origin}/favicon.ico`;
        if (fb !== entry.favicon) candidates.push(fb);
      }
    } catch {}
    if (!candidates.length) return wrap;

    const img = document.createElement('img');
    img.className = 'tab-favicon-img';
    img.alt = '';
    img.decoding = 'async';
    img.referrerPolicy = 'no-referrer';
    let idx = 0;
    const tryNext = () => {
      if (idx >= candidates.length) {
        img.remove();
        return;
      }
      img.src = candidates[idx++];
    };
    img.addEventListener('load', () => {
      if (img.naturalWidth > 0 && img.naturalHeight > 0) {
        wrap.replaceChildren(img);
      } else {
        tryNext();
      }
    });
    img.addEventListener('error', tryNext);
    tryNext();
    return wrap;
  }

  function renderEntries(entries) {
    if (!groupsEl) return;
    groupsEl.innerHTML = '';
    const q = String(searchInput?.value || '').trim();
    if (!Array.isArray(entries) || entries.length === 0) {
      if (emptyEl) emptyEl.hidden = false;
      if (emptyTitle) emptyTitle.textContent = q ? 'No matching history' : 'No browsing history yet';
      if (emptySub) {
        emptySub.textContent = q
          ? 'Try searching for a different title or domain.'
          : 'Pages you visit will appear here grouped by day.';
      }
      return;
    }
    if (emptyEl) emptyEl.hidden = true;

    const buckets = new Map();
    for (const entry of entries) {
      const dt = new Date(entry.visitedAt || Date.now());
      const key = `${dt.getFullYear()}-${dt.getMonth()}-${dt.getDate()}`;
      if (!buckets.has(key)) {
        buckets.set(key, { label: dayGroupLabel(dt), items: [] });
      }
      buckets.get(key).items.push(entry);
    }

    for (const group of buckets.values()) {
      const section = document.createElement('section');
      section.className = 'settings-group';

      const heading = document.createElement('div');
      heading.className = 'settings-group-label';
      heading.textContent = group.label;

      const card = document.createElement('div');
      card.className = 'settings-card';

      for (const entry of group.items) {
        const row = document.createElement('div');
        row.className = 'internal-list-row';
        row.dataset.url = entry.url;
        row.dataset.id = entry.id;
        row.tabIndex = 0;

        const time = document.createElement('span');
        time.className = 'history-row-time';
        time.textContent = formatTime(entry.visitedAt);

        const icon = buildFavicon(entry);

        const copy = document.createElement('div');
        copy.className = 'internal-item-copy';

        const title = document.createElement('div');
        title.className = 'internal-item-title';
        title.textContent = entry.title || formatDisplayHost(entry.url);

        const urlSub = document.createElement('div');
        urlSub.className = 'internal-item-url';
        urlSub.textContent = formatDisplayHost(entry.url);
        urlSub.title = entry.url;

        copy.append(title, urlSub);

        const actions = document.createElement('div');
        actions.className = 'internal-item-actions';

        const newTabBtn = document.createElement('button');
        newTabBtn.type = 'button';
        newTabBtn.className = 'dl-win-btn icon-btn';
        newTabBtn.title = 'Open in new tab';
        newTabBtn.setAttribute('aria-label', 'Open in new tab');
        newTabBtn.innerHTML = NEW_TAB_SVG;
        newTabBtn.dataset.openNew = entry.url;

        const delBtn = document.createElement('button');
        delBtn.type = 'button';
        delBtn.className = 'dl-win-btn icon-btn danger';
        delBtn.title = 'Remove from history';
        delBtn.setAttribute('aria-label', 'Remove from history');
        delBtn.innerHTML = DELETE_SVG;
        delBtn.dataset.deleteId = entry.id;

        actions.append(newTabBtn, delBtn);
        row.append(time, icon, copy, actions);
        card.appendChild(row);
      }

      section.append(heading, card);
      groupsEl.appendChild(section);
    }
  }

  async function loadHistory() {
    const q = String(searchInput?.value || '').trim();
    try {
      const res = await invoke('chrome_get_history', {
        query: q || null,
        limit: 500,
      });
      renderEntries(res?.entries || []);
    } catch {
      renderEntries([]);
    }
  }

  groupsEl?.addEventListener('click', e => {
    const delBtn = e.target?.closest?.('[data-delete-id]');
    if (delBtn) {
      e.preventDefault();
      e.stopPropagation();
      const id = delBtn.dataset.deleteId;
      void invoke('chrome_delete_history_entry', { id })
        .then(() => loadHistory())
        .catch(err => showToast(String(err), true));
      return;
    }
    const newBtn = e.target?.closest?.('[data-open-new]');
    if (newBtn) {
      e.preventDefault();
      e.stopPropagation();
      const url = newBtn.dataset.openNew;
      void invoke('chrome_open_url', { url, newTab: true, background: false }).catch(err =>
        showToast(String(err), true)
      );
      return;
    }
    const row = e.target?.closest?.('.internal-list-row[data-url]');
    if (row) {
      const url = row.dataset.url;
      const openInBg = Boolean(e.metaKey || e.ctrlKey);
      void invoke('chrome_open_url', {
        url,
        newTab: openInBg,
        background: openInBg,
      }).catch(err => showToast(String(err), true));
    }
  });

  groupsEl?.addEventListener('auxclick', e => {
    if (e.button !== 1) return;
    const row = e.target?.closest?.('.internal-list-row[data-url]');
    if (!row) return;
    e.preventDefault();
    void invoke('chrome_open_url', {
      url: row.dataset.url,
      newTab: true,
      background: true,
    }).catch(() => {});
  });

  groupsEl?.addEventListener('keydown', e => {
    if (e.key !== 'Enter') return;
    const row = e.target?.closest?.('.internal-list-row[data-url]');
    if (!row) return;
    e.preventDefault();
    void invoke('chrome_open_url', {
      url: row.dataset.url,
      newTab: Boolean(e.metaKey || e.ctrlKey),
      background: false,
    }).catch(() => {});
  });

  searchInput?.addEventListener('input', () => {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => void loadHistory(), 90);
  });

  clearBtn?.addEventListener('click', () => {
    const range = clearRangeSel?.value || 'all';
    clearBtn.disabled = true;
    void invoke('chrome_clear_history', { range })
      .then(() => {
        showToast('History cleared');
        return loadHistory();
      })
      .catch(err => showToast(String(err), true))
      .finally(() => {
        clearBtn.disabled = false;
      });
  });

  window.addEventListener('keydown', e => {
    if (e.ctrlKey && !e.metaKey && !e.altKey && e.key === 'Tab') {
      e.preventDefault();
      void invoke('chrome_cycle_tab', { delta: e.shiftKey ? -1 : 1 }).catch(() => {});
    } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      searchInput?.focus();
      searchInput?.select();
    } else if (e.key === 'Escape' && searchInput?.value) {
      e.preventDefault();
      searchInput.value = '';
      void loadHistory();
    }
  });

  void listen('history-updated', () => void loadHistory());
  void listen('focus-internal-search', () => {
    searchInput?.focus();
    searchInput?.select();
  });

  void loadHistory();
})();
