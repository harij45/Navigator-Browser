(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const PAGE_SIZE = 100;
  const histUtils = window.WbHistoryUtils;

  const groupsEl = document.getElementById('historyGroups');
  const searchInput = document.getElementById('historySearchInput');
  const countPill = document.getElementById('historyCountPill');
  const toastEl = document.getElementById('historyToast');
  const emptyEl = document.getElementById('historyEmpty');
  const emptyTitle = document.getElementById('historyEmptyTitle');
  const emptySub = document.getElementById('historyEmptySub');
  const scrollContainer = document.getElementById('historyScroll');

  const filterRow = document.getElementById('historyFilterRow');
  const domainChipText = document.getElementById('historyDomainChipText');
  const domainChipClear = document.getElementById('historyDomainChipClear');

  const bulkBar = document.getElementById('historyBulkBar');
  const bulkCount = document.getElementById('historyBulkCount');
  const selectAllBtn = document.getElementById('historySelectAllBtn');
  const bulkOpenBtn = document.getElementById('historyBulkOpenBtn');
  const bulkDeleteBtn = document.getElementById('historyBulkDeleteBtn');
  const bulkCancelBtn = document.getElementById('historyBulkCancelBtn');

  const closedSection = document.getElementById('recentlyClosedSection');
  const closedToggle = document.getElementById('recentlyClosedToggle');
  const closedMeta = document.getElementById('recentlyClosedMeta');
  const closedList = document.getElementById('recentlyClosedList');

  const loadMoreWrap = document.getElementById('historyLoadMoreWrap');
  const loadStatus = document.getElementById('historyLoadStatus');
  const loadMoreBtn = document.getElementById('historyLoadMoreBtn');
  const sentinelEl = document.getElementById('historySentinel');

  const ctxMenu = document.getElementById('historyContextMenu');
  const undoBar = document.getElementById('historyUndoBar');
  const undoText = document.getElementById('historyUndoText');
  const undoBtn = document.getElementById('historyUndoBtn');
  const undoClose = document.getElementById('historyUndoClose');

  const exportBtn = document.getElementById('historyExportBtn');
  const exportMenu = document.getElementById('historyExportMenu');

  const openClearBtn = document.getElementById('openClearDialogBtn');
  const clearModal = document.getElementById('historyClearModal');
  const clearCloseBtn = document.getElementById('historyClearClose');
  const clearCancelBtn = document.getElementById('historyClearCancel');
  const clearSubmitBtn = document.getElementById('historyClearSubmit');
  const clearRangeSel = document.getElementById('clearDialogRange');
  const clearOptHistory = document.getElementById('clearOptHistory');
  const clearOptCookies = document.getElementById('clearOptCookies');
  const clearOptCache = document.getElementById('clearOptCache');
  const clearConfirmNote = document.getElementById('historyClearConfirmNote');

  const GLOBE_SVG = '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="9.5"></circle><line x1="2.5" y1="12" x2="21.5" y2="12"></line><path d="M12 2.5a14.5 14.5 0 0 1 0 19 14.5 14.5 0 0 1 0-19z"></path></svg>';
  const WINDOW_SVG = '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="4" width="18" height="16" rx="2.5"></rect><line x1="3" y1="9" x2="21" y2="9"></line></svg>';
  const NEW_TAB_SVG = '<svg width="12.5" height="12.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"></path><polyline points="15 3 21 3 21 9"></polyline><line x1="10" y1="14" x2="21" y2="3"></line></svg>';
  const MORE_SVG = '<svg width="13" height="13" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><circle cx="12" cy="5.5" r="1.9"></circle><circle cx="12" cy="12" r="1.9"></circle><circle cx="12" cy="18.5" r="1.9"></circle></svg>';
  const DELETE_SVG = '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>';

  let allLoaded = [];
  let totalMatching = 0;
  let hasMore = false;
  let loading = false;
  let activeDomain = '';
  let closedCollapsed = false;

  const selectedIds = new Set();
  let lastSelectedId = null;

  let undoEntries = [];
  let undoTimer = null;
  let toastTimer = null;
  let searchTimer = null;
  let clearConfirmStep = false;
  let ctxTargetEntry = null;

  function showToast(msg, isError = false) {
    if (!toastEl) return;
    clearTimeout(toastTimer);
    toastEl.textContent = msg;
    toastEl.className = `settings-toast-pill ${isError ? 'err' : 'ok'}`;
    toastEl.hidden = false;
    toastTimer = setTimeout(() => {
      toastEl.hidden = true;
    }, 2400);
  }

  function showUndo(entries, label) {
    if (!Array.isArray(entries) || entries.length === 0 || !undoBar) return;
    clearTimeout(undoTimer);
    undoEntries = entries;
    undoText.textContent = label || (entries.length === 1 ? 'Deleted 1 item' : `Deleted ${entries.length} items`);
    undoBar.hidden = false;
    undoTimer = setTimeout(() => hideUndo(), 8500);
  }

  function hideUndo() {
    clearTimeout(undoTimer);
    undoTimer = null;
    undoEntries = [];
    if (undoBar) undoBar.hidden = true;
  }

  async function performUndo() {
    if (!undoEntries.length) return;
    const toRestore = undoEntries.slice();
    hideUndo();
    try {
      await invoke('chrome_restore_history_entries', { entries: toRestore });
      showToast(toRestore.length === 1 ? 'Entry restored' : `Restored ${toRestore.length} entries`);
      await loadHistory({ reset: true });
    } catch (err) {
      showToast(String(err), true);
    }
  }

  function dayGroupLabel(date) {
    if (histUtils) return histUtils.dayGroupLabel(date);
    const now = new Date();
    const startOfToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
    const startOfDate = new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
    const diffDays = Math.round((startOfToday - startOfDate) / 86400000);
    if (diffDays === 0) return 'Today';
    if (diffDays === 1) return 'Yesterday';
    return date.toLocaleDateString(undefined, {
      weekday: 'long',
      month: 'long',
      day: 'numeric',
      year: 'numeric',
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

  function extractHost(rawUrl) {
    if (histUtils) return histUtils.extractHost(rawUrl);
    try {
      return new URL(rawUrl).hostname.replace(/^www\./i, '').toLowerCase();
    } catch {
      return '';
    }
  }

  function formatDisplayUrl(rawUrl) {
    if (histUtils) return histUtils.formatDisplayUrl(rawUrl);
    try {
      const u = new URL(rawUrl);
      const host = u.hostname.replace(/^www\./i, '');
      const path = u.pathname === '/' && !u.search ? '' : u.pathname;
      const search = u.search || '';
      const full = `${host}${path}${search}`;
      return full.length > 150 ? `${full.slice(0, 150)}…` : full;
    } catch {
      return rawUrl;
    }
  }

  function buildSearchTokens(query) {
    if (histUtils) return histUtils.buildSearchTokens(query);
    return String(query || '')
      .trim()
      .split(/\s+/)
      .filter(Boolean)
      .slice(0, 8);
  }

  function appendHighlightedText(container, text, query) {
    const str = String(text || '');
    const segments = histUtils
      ? histUtils.splitHighlightSegments(str, query)
      : [{ text: str, match: false }];
    if (!segments.length || (segments.length === 1 && !segments[0].match)) {
      container.textContent = str;
      return;
    }
    container.replaceChildren();
    for (const seg of segments) {
      if (seg.match) {
        const mark = document.createElement('mark');
        mark.className = 'history-match';
        mark.textContent = seg.text;
        container.appendChild(mark);
      } else {
        container.appendChild(document.createTextNode(seg.text));
      }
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
        wrap.classList.remove('has-favicon');
        img.remove();
        return;
      }
      img.src = candidates[idx++];
    };
    img.addEventListener('load', () => {
      if (img.naturalWidth > 1 && img.naturalHeight > 1) {
        wrap.classList.add('has-favicon');
        wrap.replaceChildren(img);
      } else {
        wrap.classList.remove('has-favicon');
        tryNext();
      }
    });
    img.addEventListener('error', tryNext);
    tryNext();
    return wrap;
  }

  function syncBulkBar() {
    const count = selectedIds.size;
    if (bulkBar) bulkBar.hidden = count === 0;
    if (groupsEl) groupsEl.classList.toggle('has-selection', count > 0);
    if (bulkCount) bulkCount.textContent = count === 1 ? '1 selected' : `${count} selected`;
    if (selectAllBtn) {
      const allLoadedSelected = allLoaded.length > 0 && allLoaded.every(e => selectedIds.has(e.id));
      selectAllBtn.textContent = allLoadedSelected ? 'Deselect all' : 'Select all loaded';
    }
    const rows = groupsEl?.querySelectorAll('.internal-list-row[data-id]') || [];
    for (const row of rows) {
      const isSel = selectedIds.has(row.dataset.id);
      row.classList.toggle('is-selected', isSel);
      const cb = row.querySelector('.history-row-check');
      if (cb) cb.checked = isSel;
    }
  }

  function syncFilterChip() {
    if (!filterRow || !domainChipText) return;
    if (activeDomain) {
      domainChipText.textContent = `Site: ${activeDomain}`;
      filterRow.hidden = false;
    } else {
      filterRow.hidden = true;
    }
  }

  function renderEntries() {
    if (!groupsEl) return;
    groupsEl.replaceChildren();
    const q = String(searchInput?.value || '').trim();
    syncFilterChip();

    if (countPill) {
      if (totalMatching > 0 && (q || activeDomain)) {
        countPill.textContent = `${totalMatching} match${totalMatching === 1 ? '' : 'es'}`;
        countPill.hidden = false;
      } else if (totalMatching > 0) {
        countPill.textContent = `${totalMatching}`;
        countPill.hidden = false;
      } else {
        countPill.hidden = true;
      }
    }

    if (!allLoaded.length) {
      if (emptyEl) emptyEl.hidden = false;
      if (loadMoreWrap) loadMoreWrap.hidden = true;
      if (emptyTitle) emptyTitle.textContent = q || activeDomain ? 'No matching history' : 'No browsing history yet';
      if (emptySub) {
        emptySub.textContent = q || activeDomain
          ? 'Try searching for a different title, URL, or site.'
          : 'Pages you visit will appear here grouped by day.';
      }
      syncBulkBar();
      return;
    }
    if (emptyEl) emptyEl.hidden = true;

    const buckets = new Map();
    for (const entry of allLoaded) {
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
        row.className = 'internal-list-row history-row';
        if (selectedIds.has(entry.id)) row.classList.add('is-selected');
        row.dataset.url = entry.url;
        row.dataset.id = entry.id;
        row.title = entry.url;
        row.tabIndex = 0;

        const cb = document.createElement('input');
        cb.type = 'checkbox';
        cb.className = 'bm-select-check history-row-check';
        cb.checked = selectedIds.has(entry.id);
        cb.setAttribute('aria-label', `Select ${entry.title || entry.url}`);
        cb.dataset.selectId = entry.id;

        const time = document.createElement('span');
        time.className = 'history-row-time';
        time.textContent = formatTime(entry.visitedAt);

        const icon = buildFavicon(entry);

        const copy = document.createElement('div');
        copy.className = 'internal-item-copy';

        const title = document.createElement('div');
        title.className = 'internal-item-title';
        appendHighlightedText(title, entry.title || formatDisplayUrl(entry.url), q);

        const urlSub = document.createElement('div');
        urlSub.className = 'internal-item-url';
        appendHighlightedText(urlSub, formatDisplayUrl(entry.url), q);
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

        const moreBtn = document.createElement('button');
        moreBtn.type = 'button';
        moreBtn.className = 'dl-win-btn icon-btn';
        moreBtn.title = 'More actions';
        moreBtn.setAttribute('aria-label', 'More actions');
        moreBtn.setAttribute('aria-haspopup', 'menu');
        moreBtn.innerHTML = MORE_SVG;
        moreBtn.dataset.moreId = entry.id;

        const delBtn = document.createElement('button');
        delBtn.type = 'button';
        delBtn.className = 'dl-win-btn icon-btn danger';
        delBtn.title = 'Remove from history';
        delBtn.setAttribute('aria-label', 'Remove from history');
        delBtn.innerHTML = DELETE_SVG;
        delBtn.dataset.deleteId = entry.id;

        actions.append(newTabBtn, moreBtn, delBtn);
        row.append(cb, time, icon, copy, actions);
        card.appendChild(row);
      }

      section.append(heading, card);
      groupsEl.appendChild(section);
    }

    if (loadMoreWrap && loadStatus && loadMoreBtn) {
      if (hasMore) {
        loadStatus.textContent = `Showing ${allLoaded.length} of ${totalMatching}`;
        loadMoreBtn.hidden = false;
        loadMoreBtn.disabled = loading;
        loadMoreWrap.hidden = false;
      } else if (totalMatching > PAGE_SIZE) {
        loadStatus.textContent = `Showing all ${totalMatching} entries`;
        loadMoreBtn.hidden = true;
        loadMoreWrap.hidden = false;
      } else {
        loadMoreWrap.hidden = true;
      }
    }

    syncBulkBar();
  }

  function renderRecentlyClosed(data) {
    if (!closedSection || !closedList || !closedMeta) return;
    const tabs = Array.isArray(data?.tabs) ? data.tabs : [];
    const windows = Array.isArray(data?.windows) ? data.windows : [];
    const total = tabs.length + windows.length;
    if (total === 0) {
      closedSection.hidden = true;
      return;
    }
    closedSection.hidden = false;
    closedMeta.textContent = `${total} item${total === 1 ? '' : 's'}`;
    closedList.hidden = closedCollapsed;
    closedToggle?.setAttribute('aria-expanded', closedCollapsed ? 'false' : 'true');
    closedSection.classList.toggle('is-collapsed', closedCollapsed);
    closedList.replaceChildren();

    for (const cw of windows) {
      const row = document.createElement('div');
      row.className = 'internal-list-row history-closed-row';
      row.dataset.reopenWindowId = cw.id;
      row.tabIndex = 0;

      const time = document.createElement('span');
      time.className = 'history-row-time';
      time.textContent = formatTime(cw.closedAt);

      const icon = document.createElement('span');
      icon.className = 'internal-item-icon';
      icon.innerHTML = WINDOW_SVG;

      const copy = document.createElement('div');
      copy.className = 'internal-item-copy';

      const t = document.createElement('div');
      t.className = 'internal-item-title';
      const n = Number(cw.tabCount || cw.tabs?.length || 0);
      t.textContent = `Window (${n} tab${n === 1 ? '' : 's'})`;

      const sub = document.createElement('div');
      sub.className = 'internal-item-url';
      const previewTitles = (cw.tabs || [])
        .slice(0, 3)
        .map(tab => tab.title || extractHost(tab.url))
        .filter(Boolean)
        .join(', ');
      sub.textContent = previewTitles || 'Reopen window';

      copy.append(t, sub);

      const restoreLbl = document.createElement('span');
      restoreLbl.className = 'history-restore-pill';
      restoreLbl.textContent = 'Restore';

      row.append(time, icon, copy, restoreLbl);
      closedList.appendChild(row);
    }

    for (const ct of tabs) {
      const row = document.createElement('div');
      row.className = 'internal-list-row history-closed-row';
      row.dataset.reopenTabIndex = String(ct.closedIndex);
      row.title = ct.url;
      row.tabIndex = 0;

      const time = document.createElement('span');
      time.className = 'history-row-time';
      time.textContent = 'Tab';

      const icon = buildFavicon(ct);

      const copy = document.createElement('div');
      copy.className = 'internal-item-copy';

      const t = document.createElement('div');
      t.className = 'internal-item-title';
      t.textContent = ct.title || formatDisplayUrl(ct.url);

      const sub = document.createElement('div');
      sub.className = 'internal-item-url';
      sub.textContent = formatDisplayUrl(ct.url);

      copy.append(t, sub);

      const restoreLbl = document.createElement('span');
      restoreLbl.className = 'history-restore-pill';
      restoreLbl.textContent = 'Reopen';

      row.append(time, icon, copy, restoreLbl);
      closedList.appendChild(row);
    }
  }

  async function loadRecentlyClosed() {
    try {
      const data = await invoke('chrome_get_recently_closed');
      renderRecentlyClosed(data);
    } catch {
      if (closedSection) closedSection.hidden = true;
    }
  }

  async function loadHistory({ reset = true } = {}) {
    if (loading && !reset) return;
    loading = true;
    const q = String(searchInput?.value || '').trim();
    const offset = reset ? 0 : allLoaded.length;
    try {
      const res = await invoke('chrome_get_history', {
        query: q || null,
        domain: activeDomain || null,
        offset,
        limit: PAGE_SIZE,
      });
      const batch = Array.isArray(res?.entries) ? res.entries : [];
      totalMatching = Number(res?.total ?? batch.length);
      hasMore = Boolean(res?.hasMore);
      if (reset) {
        allLoaded = batch;
        // Prune selected IDs no longer in the dataset only if empty? Keep cross-page selection safely.
        if (allLoaded.length === 0) selectedIds.clear();
      } else {
        const seen = new Set(allLoaded.map(e => e.id));
        for (const item of batch) {
          if (!seen.has(item.id)) allLoaded.push(item);
        }
      }
      renderEntries();
    } catch {
      if (reset) {
        allLoaded = [];
        totalMatching = 0;
        hasMore = false;
        renderEntries();
      }
    } finally {
      loading = false;
      if (loadMoreBtn) loadMoreBtn.disabled = false;
    }
  }

  function toggleSelection(id, { shift = false } = {}) {
    if (!id) return;
    if (shift && lastSelectedId && lastSelectedId !== id) {
      const a = allLoaded.findIndex(e => e.id === lastSelectedId);
      const b = allLoaded.findIndex(e => e.id === id);
      if (a !== -1 && b !== -1) {
        const [start, end] = a < b ? [a, b] : [b, a];
        for (let i = start; i <= end; i += 1) {
          selectedIds.add(allLoaded[i].id);
        }
        lastSelectedId = id;
        syncBulkBar();
        return;
      }
    }
    if (selectedIds.has(id)) {
      selectedIds.delete(id);
    } else {
      selectedIds.add(id);
    }
    lastSelectedId = id;
    syncBulkBar();
  }

  async function deleteEntriesByIds(ids, customLabel) {
    if (!ids.length) return;
    try {
      const res = await invoke('chrome_delete_history_entries', { ids });
      for (const id of ids) selectedIds.delete(id);
      const deleted = Array.isArray(res?.deletedEntries) ? res.deletedEntries : [];
      if (deleted.length > 0) {
        showUndo(
          deleted,
          customLabel || (deleted.length === 1 ? 'Deleted 1 entry' : `Deleted ${deleted.length} entries`)
        );
      }
      await loadHistory({ reset: true });
    } catch (err) {
      showToast(String(err), true);
    }
  }

  async function deleteDomain(domain) {
    if (!domain) return;
    try {
      const res = await invoke('chrome_delete_history_domain', { domain });
      const deleted = Array.isArray(res?.deletedEntries) ? res.deletedEntries : [];
      for (const e of deleted) selectedIds.delete(e.id);
      if (deleted.length > 0) {
        showUndo(
          deleted,
          `Deleted ${deleted.length} entr${deleted.length === 1 ? 'y' : 'ies'} from ${domain}`
        );
      } else {
        showToast(`No entries found for ${domain}`);
      }
      await loadHistory({ reset: true });
    } catch (err) {
      showToast(String(err), true);
    }
  }

  function closeContextMenu() {
    if (!ctxMenu) return;
    ctxMenu.hidden = true;
    ctxMenu.replaceChildren();
    ctxTargetEntry = null;
  }

  function addCtxItem(label, action, opts = {}) {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = `history-menu-item${opts.danger ? ' danger' : ''}`;
    btn.setAttribute('role', 'menuitem');
    btn.textContent = label;
    btn.addEventListener('click', () => {
      closeContextMenu();
      action();
    });
    ctxMenu.appendChild(btn);
  }

  function addCtxSep() {
    const sep = document.createElement('div');
    sep.className = 'history-menu-sep';
    sep.setAttribute('role', 'separator');
    ctxMenu.appendChild(sep);
  }

  function openContextMenu(entry, clientX, clientY) {
    if (!ctxMenu || !entry) return;
    closeExportMenu();
    ctxMenu.replaceChildren();
    ctxTargetEntry = entry;
    const host = extractHost(entry.url);

    addCtxItem('Open', () => {
      void invoke('chrome_open_url', { url: entry.url, newTab: false, background: false }).catch(err =>
        showToast(String(err), true)
      );
    });
    addCtxItem('Open in New Tab', () => {
      void invoke('chrome_open_url', { url: entry.url, newTab: true, background: false }).catch(err =>
        showToast(String(err), true)
      );
    });
    addCtxItem('Open in New Window', () => {
      void invoke('chrome_new_window', { url: entry.url }).catch(err => showToast(String(err), true));
    });
    addCtxItem('Open in Private Window', () => {
      void invoke('chrome_new_private_window', { url: entry.url }).catch(err =>
        showToast(String(err), true)
      );
    });
    addCtxSep();
    addCtxItem('Copy Link', () => {
      void invoke('chrome_copy_text', { text: entry.url })
        .then(() => showToast('Link copied'))
        .catch(() => showToast('Could not copy link', true));
    });
    addCtxItem('Add Bookmark', () => {
      void invoke('chrome_add_bookmark', {
        url: entry.url,
        title: entry.title || null,
        favicon: entry.favicon || null,
      })
        .then(() => showToast('Bookmarked'))
        .catch(err => showToast(String(err), true));
    });
    if (host) {
      addCtxItem(`More from ${host}`, () => {
        activeDomain = host;
        void loadHistory({ reset: true });
      });
    }
    addCtxSep();
    addCtxItem('Delete', () => {
      void deleteEntriesByIds([entry.id]);
    }, { danger: true });
    if (host) {
      addCtxItem(`Delete All from ${host}`, () => {
        void deleteDomain(host);
      }, { danger: true });
    }

    ctxMenu.hidden = false;
    const rect = ctxMenu.getBoundingClientRect();
    const x = Math.max(8, Math.min(clientX, window.innerWidth - rect.width - 8));
    const y = Math.max(8, Math.min(clientY, window.innerHeight - rect.height - 8));
    ctxMenu.style.left = `${x}px`;
    ctxMenu.style.top = `${y}px`;
  }

  function closeExportMenu() {
    if (!exportMenu) return;
    exportMenu.hidden = true;
    exportBtn?.setAttribute('aria-expanded', 'false');
  }

  function resetClearModalState() {
    clearConfirmStep = false;
    if (clearConfirmNote) {
      clearConfirmNote.hidden = true;
      clearConfirmNote.textContent = '';
    }
    if (clearSubmitBtn) {
      clearSubmitBtn.textContent = 'Clear Data';
      clearSubmitBtn.disabled = !(clearOptHistory?.checked || clearOptCookies?.checked || clearOptCache?.checked);
    }
  }

  function openClearModal() {
    if (!clearModal) return;
    closeContextMenu();
    closeExportMenu();
    resetClearModalState();
    clearModal.hidden = false;
    clearRangeSel?.focus();
  }

  function closeClearModal() {
    if (!clearModal) return;
    clearModal.hidden = true;
    resetClearModalState();
  }

  function updateClearConfirmLabel() {
    const any = Boolean(clearOptHistory?.checked || clearOptCookies?.checked || clearOptCache?.checked);
    if (clearConfirmStep) {
      clearConfirmStep = false;
      if (clearConfirmNote) clearConfirmNote.hidden = true;
    }
    if (clearSubmitBtn) {
      clearSubmitBtn.textContent = 'Clear Data';
      clearSubmitBtn.disabled = !any;
    }
  }

  function getRangeDisplayName(val) {
    switch (val) {
      case 'hour': return 'the last hour';
      case 'today': return 'today';
      case 'today_and_yesterday': return 'today and yesterday';
      default: return 'all time';
    }
  }

  function getAllRows() {
    return Array.from(groupsEl?.querySelectorAll('.internal-list-row[data-url]') || []);
  }

  // Event listeners
  groupsEl?.addEventListener('click', e => {
    const cb = e.target?.closest?.('[data-select-id]');
    if (cb) {
      e.stopPropagation();
      toggleSelection(cb.dataset.selectId, { shift: Boolean(e.shiftKey) });
      return;
    }
    const moreBtn = e.target?.closest?.('[data-more-id]');
    if (moreBtn) {
      e.preventDefault();
      e.stopPropagation();
      const id = moreBtn.dataset.moreId;
      if (ctxMenu && !ctxMenu.hidden && ctxTargetEntry?.id === id) {
        closeContextMenu();
        return;
      }
      const entry = allLoaded.find(item => item.id === id);
      if (entry) {
        const rect = moreBtn.getBoundingClientRect();
        openContextMenu(entry, rect.right, rect.bottom + 4);
      }
      return;
    }
    const delBtn = e.target?.closest?.('[data-delete-id]');
    if (delBtn) {
      e.preventDefault();
      e.stopPropagation();
      void deleteEntriesByIds([delBtn.dataset.deleteId]);
      return;
    }
    const newBtn = e.target?.closest?.('[data-open-new]');
    if (newBtn) {
      e.preventDefault();
      e.stopPropagation();
      void invoke('chrome_open_url', {
        url: newBtn.dataset.openNew,
        newTab: true,
        background: Boolean(e.metaKey || e.ctrlKey),
      }).catch(err => showToast(String(err), true));
      return;
    }
    const row = e.target?.closest?.('.internal-list-row[data-url]');
    if (row && e.shiftKey) {
      e.preventDefault();
      toggleSelection(row.dataset.id, { shift: true });
    }
  });

  groupsEl?.addEventListener('contextmenu', e => {
    const row = e.target?.closest?.('.internal-list-row[data-id]');
    if (!row) return;
    e.preventDefault();
    const entry = allLoaded.find(item => item.id === row.dataset.id);
    if (entry) openContextMenu(entry, e.clientX, e.clientY);
  });

  groupsEl?.addEventListener('auxclick', e => {
    if (e.button !== 1) return;
    const newBtn = e.target?.closest?.('[data-open-new]');
    if (!newBtn) return;
    e.preventDefault();
    void invoke('chrome_open_url', {
      url: newBtn.dataset.openNew,
      newTab: true,
      background: true,
    }).catch(() => {});
  });

  closedToggle?.addEventListener('click', () => {
    closedCollapsed = !closedCollapsed;
    if (closedList) closedList.hidden = closedCollapsed;
    closedToggle.setAttribute('aria-expanded', closedCollapsed ? 'false' : 'true');
    closedSection?.classList.toggle('is-collapsed', closedCollapsed);
  });

  closedList?.addEventListener('click', e => {
    const winRow = e.target?.closest?.('[data-reopen-window-id]');
    if (winRow) {
      void invoke('chrome_reopen_closed_window', { windowId: winRow.dataset.reopenWindowId })
        .then(() => loadRecentlyClosed())
        .catch(err => showToast(String(err), true));
      return;
    }
    const tabRow = e.target?.closest?.('[data-reopen-tab-index]');
    if (tabRow) {
      const idx = Number(tabRow.dataset.reopenTabIndex);
      void invoke('chrome_reopen_closed_tab', { closedIndex: idx })
        .then(() => loadRecentlyClosed())
        .catch(err => showToast(String(err), true));
    }
  });

  domainChipClear?.addEventListener('click', () => {
    activeDomain = '';
    void loadHistory({ reset: true });
  });

  selectAllBtn?.addEventListener('click', () => {
    const allSelected = allLoaded.length > 0 && allLoaded.every(e => selectedIds.has(e.id));
    if (allSelected) {
      selectedIds.clear();
    } else {
      for (const e of allLoaded) selectedIds.add(e.id);
    }
    syncBulkBar();
  });

  bulkOpenBtn?.addEventListener('click', () => {
    const items = allLoaded.filter(e => selectedIds.has(e.id)).slice(0, 20);
    if (!items.length) return;
    if (selectedIds.size > 20) {
      showToast('Opened first 20 selected items');
    }
    for (const item of items) {
      void invoke('chrome_open_url', { url: item.url, newTab: true, background: true }).catch(() => {});
    }
  });

  bulkDeleteBtn?.addEventListener('click', () => {
    const ids = Array.from(selectedIds);
    void deleteEntriesByIds(ids);
  });

  bulkCancelBtn?.addEventListener('click', () => {
    selectedIds.clear();
    lastSelectedId = null;
    syncBulkBar();
  });

  undoBtn?.addEventListener('click', () => void performUndo());
  undoClose?.addEventListener('click', hideUndo);

  searchInput?.addEventListener('input', () => {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => void loadHistory({ reset: true }), 90);
  });

  loadMoreBtn?.addEventListener('click', () => {
    if (hasMore && !loading) void loadHistory({ reset: false });
  });

  exportBtn?.addEventListener('click', e => {
    e.stopPropagation();
    closeContextMenu();
    if (!exportMenu) return;
    const willOpen = exportMenu.hidden;
    exportMenu.hidden = !willOpen;
    exportBtn.setAttribute('aria-expanded', willOpen ? 'true' : 'false');
  });

  exportMenu?.addEventListener('click', e => {
    const btn = e.target?.closest?.('[data-export-format]');
    if (!btn) return;
    const format = btn.dataset.exportFormat;
    closeExportMenu();
    const q = String(searchInput?.value || '').trim();
    void invoke('chrome_export_history', {
      format,
      query: q || null,
      domain: activeDomain || null,
    })
      .then(res => {
        if (res && !res.canceled) {
          showToast(`Exported ${res.count ?? 0} entries (${format.toUpperCase()})`);
        }
      })
      .catch(err => showToast(String(err), true));
  });

  openClearBtn?.addEventListener('click', openClearModal);
  clearCloseBtn?.addEventListener('click', closeClearModal);
  clearCancelBtn?.addEventListener('click', closeClearModal);
  clearModal?.addEventListener('click', e => {
    if (e.target === clearModal) closeClearModal();
  });
  for (const el of [clearRangeSel, clearOptHistory, clearOptCookies, clearOptCache]) {
    el?.addEventListener('change', updateClearConfirmLabel);
  }

  clearSubmitBtn?.addEventListener('click', () => {
    const doHistory = Boolean(clearOptHistory?.checked);
    const doCookies = Boolean(clearOptCookies?.checked);
    const doCache = Boolean(clearOptCache?.checked);
    if (!doHistory && !doCookies && !doCache) return;
    const range = clearRangeSel?.value || 'all';

    if (!clearConfirmStep) {
      clearConfirmStep = true;
      const parts = [];
      if (doHistory) parts.push('browsing history');
      if (doCookies) parts.push('cookies & site data');
      if (doCache) parts.push('cached files');
      if (clearConfirmNote) {
        clearConfirmNote.textContent = `This will permanently clear ${parts.join(', ')} from ${getRangeDisplayName(range)}. Click Confirm Clear to proceed.`;
        clearConfirmNote.hidden = false;
      }
      clearSubmitBtn.textContent = 'Confirm Clear';
      return;
    }

    clearSubmitBtn.disabled = true;
    void invoke('chrome_clear_browsing_data', {
      range,
      clearHistory: doHistory,
      clearCookies: doCookies,
      clearCache: doCache,
    })
      .then(() => {
        closeClearModal();
        selectedIds.clear();
        hideUndo();
        showToast('Browsing data cleared');
        return loadHistory({ reset: true });
      })
      .catch(err => showToast(String(err), true))
      .finally(() => {
        clearSubmitBtn.disabled = false;
      });
  });

  document.addEventListener('click', e => {
    if (ctxMenu && !ctxMenu.hidden && !ctxMenu.contains(e.target)) closeContextMenu();
    if (exportMenu && !exportMenu.hidden && !exportMenu.contains(e.target) && e.target !== exportBtn) {
      closeExportMenu();
    }
  });
  scrollContainer?.addEventListener('scroll', () => closeContextMenu(), { passive: true });
  window.addEventListener('resize', () => {
    closeContextMenu();
    closeExportMenu();
  });

  // Infinite scroll sentinel for large histories
  if (sentinelEl && typeof IntersectionObserver === 'function') {
    const observer = new IntersectionObserver(
      entries => {
        if (entries.some(en => en.isIntersecting) && hasMore && !loading) {
          void loadHistory({ reset: false });
        }
      },
      { root: scrollContainer || null, rootMargin: '220px' }
    );
    observer.observe(sentinelEl);
  }

  window.addEventListener('keydown', e => {
    const active = document.activeElement;
    const inInput = active === searchInput;

    if (e.ctrlKey && !e.metaKey && !e.altKey && e.key === 'Tab') {
      e.preventDefault();
      void invoke('chrome_cycle_tab', { delta: e.shiftKey ? -1 : 1 }).catch(() => {});
      return;
    }
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      searchInput?.focus();
      searchInput?.select();
      return;
    }
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'z' && !inInput && undoEntries.length > 0) {
      e.preventDefault();
      void performUndo();
      return;
    }
    if (e.key === 'Escape') {
      if (ctxMenu && !ctxMenu.hidden) {
        e.preventDefault();
        closeContextMenu();
      } else if (exportMenu && !exportMenu.hidden) {
        e.preventDefault();
        closeExportMenu();
      } else if (clearModal && !clearModal.hidden) {
        e.preventDefault();
        closeClearModal();
      } else if (selectedIds.size > 0) {
        e.preventDefault();
        selectedIds.clear();
        lastSelectedId = null;
        syncBulkBar();
      } else if (activeDomain) {
        e.preventDefault();
        activeDomain = '';
        void loadHistory({ reset: true });
      } else if (searchInput?.value) {
        e.preventDefault();
        searchInput.value = '';
        void loadHistory({ reset: true });
      }
      return;
    }

    if (clearModal && !clearModal.hidden) return;

    if (e.key === 'ArrowDown') {
      const rows = getAllRows();
      if (!rows.length) return;
      if (inInput) {
        e.preventDefault();
        rows[0].focus();
      } else {
        const idx = rows.indexOf(active?.closest?.('.internal-list-row[data-url]'));
        if (idx >= 0 && idx < rows.length - 1) {
          e.preventDefault();
          rows[idx + 1].focus();
        }
      }
      return;
    }
    if (e.key === 'ArrowUp') {
      const rows = getAllRows();
      const idx = rows.indexOf(active?.closest?.('.internal-list-row[data-url]'));
      if (idx === 0) {
        e.preventDefault();
        searchInput?.focus();
      } else if (idx > 0) {
        e.preventDefault();
        rows[idx - 1].focus();
      }
      return;
    }
    if (e.key === 'Enter' && !inInput) {
      const row = active?.closest?.('.internal-list-row[data-url]');
      if (row) {
        e.preventDefault();
        const openNew = Boolean(e.metaKey || e.ctrlKey);
        void invoke('chrome_open_url', {
          url: row.dataset.url,
          newTab: openNew,
          background: openNew,
        }).catch(() => {});
        return;
      }
      const winRow = active?.closest?.('[data-reopen-window-id]');
      if (winRow) {
        e.preventDefault();
        void invoke('chrome_reopen_closed_window', { windowId: winRow.dataset.reopenWindowId })
          .then(() => loadRecentlyClosed())
          .catch(() => {});
        return;
      }
      const tabRow = active?.closest?.('[data-reopen-tab-index]');
      if (tabRow) {
        e.preventDefault();
        void invoke('chrome_reopen_closed_tab', { closedIndex: Number(tabRow.dataset.reopenTabIndex) })
          .then(() => loadRecentlyClosed())
          .catch(() => {});
        return;
      }
    }
    if ((e.key === 'Delete' || e.key === 'Backspace') && !inInput) {
      if (selectedIds.size > 0) {
        e.preventDefault();
        void deleteEntriesByIds(Array.from(selectedIds));
        return;
      }
      const row = active?.closest?.('.internal-list-row[data-id]');
      if (row) {
        e.preventDefault();
        void deleteEntriesByIds([row.dataset.id]);
      }
    }
  });

  void listen('history-updated', () => {
    void loadHistory({ reset: true });
    void loadRecentlyClosed();
  });
  void listen('focus-internal-search', () => {
    searchInput?.focus();
    searchInput?.select();
  });

  void loadRecentlyClosed();
  void loadHistory({ reset: true });
})();
