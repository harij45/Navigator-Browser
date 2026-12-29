(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const statusTextEl = document.getElementById('bmStatusText');
  const toggleSelectBtn = document.getElementById('toggleSelectBookmarksBtn');
  const toggleNewFolderBtn = document.getElementById('toggleNewFolderBtn');
  const toggleAddBtn = document.getElementById('toggleAddBookmarkBtn');
  const overflowBtn = document.getElementById('bmOverflowBtn');
  const overflowMenu = document.getElementById('bmOverflowMenu');
  const importBtn = document.getElementById('importBookmarksBtn');
  const exportBtn = document.getElementById('exportBookmarksBtn');
  const findDupBtn = document.getElementById('findDuplicatesBtn');
  const bmUtils = window.WbBookmarksUtils;

  const foldersEl = document.getElementById('bookmarkFolders');
  const folderControlsEl = document.getElementById('bookmarkFolderControls');
  const renameFolderBtn = document.getElementById('renameFolderBtn');
  const deleteFolderBtn = document.getElementById('deleteFolderBtn');

  const searchInput = document.getElementById('bookmarksSearchInput');
  const tableMetaEl = document.getElementById('bmTableMeta');
  const bulkBarEl = document.getElementById('bookmarksBulkBar');
  const bulkCountEl = document.getElementById('bmBulkCount');
  const bulkSelectAllBtn = document.getElementById('bmBulkSelectAllBtn');
  const bulkFolderSelect = document.getElementById('bmBulkFolderSelect');
  const bulkMoveBtn = document.getElementById('bmBulkMoveBtn');
  const bulkCopyBtn = document.getElementById('bmBulkCopyBtn');
  const bulkOpenBtn = document.getElementById('bmBulkOpenBtn');
  const bulkDeleteBtn = document.getElementById('bmBulkDeleteBtn');
  const bulkDoneBtn = document.getElementById('bmBulkDoneBtn');
  const tableHeadEl = document.getElementById('bmTableHead');
  const listEl = document.getElementById('bookmarksList');
  const emptyEl = document.getElementById('bookmarksEmpty');
  const emptyTitle = document.getElementById('bookmarksEmptyTitle');
  const emptySub = document.getElementById('bookmarksEmptySub');

  const inspEmptyEl = document.getElementById('bmInspEmpty');
  const inspContentEl = document.getElementById('bmInspContent');
  const inspIconEl = document.getElementById('bmInspIcon');
  const inspNameEl = document.getElementById('bmInspName');
  const inspHostEl = document.getElementById('bmInspHost');
  const inspOpenBtn = document.getElementById('bmInspOpenBtn');
  const inspNewTabBtn = document.getElementById('bmInspNewTabBtn');
  const inspCopyBtn = document.getElementById('bmInspCopyBtn');
  const inspDeleteBtn = document.getElementById('bmInspDeleteBtn');
  const inspFormEl = document.getElementById('bmInspForm');
  const inspTitleInput = document.getElementById('bmInspTitleInput');
  const inspUrlInput = document.getElementById('bmInspUrlInput');
  const inspFolderSelect = document.getElementById('bmInspFolderSelect');
  const inspNewFolderInput = document.getElementById('bmInspNewFolderInput');
  const inspSaveBtn = document.getElementById('bmInspSaveBtn');
  const inspRevertBtn = document.getElementById('bmInspRevertBtn');

  const addModalBackdrop = document.getElementById('bmAddModalBackdrop');
  const formEl = document.getElementById('bookmarkForm');
  const titleInput = document.getElementById('bmTitleInput');
  const urlInput = document.getElementById('bmUrlInput');
  const folderSelect = document.getElementById('bmFolderSelect');
  const newFolderInput = document.getElementById('bmNewFolderInput');
  const cancelBtn = document.getElementById('bmCancelBtn');

  const folderModalBackdrop = document.getElementById('bmFolderModalBackdrop');
  const folderFormEl = document.getElementById('folderForm');
  const folderFormTitle = document.getElementById('folderFormTitle');
  const folderNameInput = document.getElementById('folderNameInput');
  const folderCancelBtn = document.getElementById('folderCancelBtn');
  const folderSaveBtn = document.getElementById('folderSaveBtn');

  const confirmBackdrop = document.getElementById('bmConfirmBackdrop');
  const confirmTitleEl = document.getElementById('bmConfirmTitle');
  const confirmBodyEl = document.getElementById('bmConfirmBody');
  const confirmCancelBtn = document.getElementById('bmConfirmCancel');
  const confirmOkBtn = document.getElementById('bmConfirmOk');
  const dupModalBackdrop = document.getElementById('bmDupModalBackdrop');
  const dupSummaryEl = document.getElementById('bmDupSummary');
  const dupListEl = document.getElementById('bmDupList');
  const dupCloseBtn = document.getElementById('bmDupCloseBtn');
  const dupRemoveBtn = document.getElementById('bmDupRemoveBtn');
  const contextMenuEl = document.getElementById('bmContextMenu');
  const undoBarEl = document.getElementById('bmUndoBar');
  const undoTextEl = document.getElementById('bmUndoText');
  const undoBtn = document.getElementById('bmUndoBtn');
  const undoDismissBtn = document.getElementById('bmUndoDismissBtn');
  const toastEl = document.getElementById('bookmarksToast');

  const GLOBE_SVG = '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="9.5"></circle><line x1="2.5" y1="12" x2="21.5" y2="12"></line><path d="M12 2.5a14.5 14.5 0 0 1 0 19 14.5 14.5 0 0 1 0-19z"></path></svg>';
  const FOLDER_SVG = '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"></path></svg>';
  const ALL_SVG = '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z"></path></svg>';
  const MORE_SVG = '<svg width="13" height="13" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><circle cx="8" cy="3.2" r="1.3"></circle><circle cx="8" cy="8" r="1.3"></circle><circle cx="8" cy="12.8" r="1.3"></circle></svg>';

  let allBookmarks = [];
  let allFolders = ['Bookmarks'];
  let activeFolder = 'ALL';
  let sortCol = 'title'; // 'title' | 'url' | 'folder'
  let sortDir = 'asc';
  let selectedBookmarkId = null;
  let renamingFolder = null;
  let toastTimer = null;
  let selectMode = false;
  let selectedIds = new Set();
  let lastVisibleIds = [];
  let lastClickedId = null;
  let pendingConfirmFn = null;
  let inspDirty = false;
  let inspLoadedId = null;
  let undoStack = [];
  let undoTimer = null;
  let currentDupIds = [];
  let openMenuRowId = null;

  function showToast(msg, isError = false) {
    if (!toastEl) return;
    clearTimeout(toastTimer);
    toastEl.textContent = msg;
    toastEl.classList.toggle('is-err', Boolean(isError));
    toastEl.hidden = false;
    toastTimer = setTimeout(() => {
      toastEl.hidden = true;
    }, 2400);
  }

  function showUndoBar(entries, label) {
    if (!Array.isArray(entries) || !entries.length) return;
    undoStack = entries;
    clearTimeout(undoTimer);
    if (undoTextEl) {
      undoTextEl.textContent = label || `Deleted ${entries.length} bookmark${entries.length === 1 ? '' : 's'}`;
    }
    if (undoBarEl) undoBarEl.hidden = false;
    undoTimer = setTimeout(() => {
      if (undoBarEl) undoBarEl.hidden = true;
      undoStack = [];
    }, 9000);
  }

  function hideUndoBar() {
    clearTimeout(undoTimer);
    undoStack = [];
    if (undoBarEl) undoBarEl.hidden = true;
  }

  async function performUndo() {
    if (!undoStack.length) return;
    const toRestore = undoStack;
    hideUndoBar();
    try {
      const res = await invoke('chrome_restore_bookmarks', { entries: toRestore });
      const n = Number(res?.restored || 0);
      showToast(n > 0 ? `Restored ${n} bookmark${n === 1 ? '' : 's'}` : 'Nothing to restore');
      await loadBookmarks();
    } catch (err) {
      showToast(String(err), true);
    }
  }

  async function deleteSingleBookmarkWithUndo(entry) {
    if (!entry) return;
    try {
      const res = await invoke('chrome_remove_bookmark', { idOrUrl: entry.id });
      const deleted = Array.isArray(res?.deletedEntries) && res.deletedEntries.length
        ? res.deletedEntries
        : [entry];
      showUndoBar(deleted, `Deleted “${entry.title || formatDisplayHost(entry.url)}”`);
      await loadBookmarks();
    } catch (err) {
      showToast(String(err), true);
    }
  }

  function closeContextMenu() {
    if (!contextMenuEl) return;
    contextMenuEl.hidden = true;
    contextMenuEl.replaceChildren();
    openMenuRowId = null;
    for (const btn of listEl?.querySelectorAll('.bm-row-more.is-open') || []) {
      btn.classList.remove('is-open');
    }
  }

  function copyLink(url) {
    void invoke('chrome_copy_text', { text: url })
      .then(() => showToast('Bookmark link copied'))
      .catch(() => {
        void navigator.clipboard?.writeText?.(url)
          .then(() => showToast('Bookmark link copied'))
          .catch(() => showToast('Could not copy link', true));
      });
  }

  function openContextMenu(entry, x, y, triggerBtn = null) {
    if (!contextMenuEl || !entry) return;
    closeOverflowMenu();
    closeContextMenu();
    openMenuRowId = entry.id;
    if (triggerBtn) triggerBtn.classList.add('is-open');

    const items = [
      { label: 'Open', run: () => void invoke('chrome_open_url', { url: entry.url, newTab: false, background: false }).catch((err) => showToast(String(err), true)) },
      { label: 'Open in New Tab', run: () => void invoke('chrome_open_url', { url: entry.url, newTab: true, background: true }).catch((err) => showToast(String(err), true)) },
      { label: 'Open in New Window', run: () => void invoke('chrome_new_window', { url: entry.url }).catch((err) => showToast(String(err), true)) },
      { label: 'Open in Private Window', run: () => void invoke('chrome_new_private_window', { url: entry.url }).catch((err) => showToast(String(err), true)) },
      { sep: true },
      { label: 'Copy Link', run: () => copyLink(entry.url) },
      {
        label: 'Edit',
        run: () => {
          selectedBookmarkId = entry.id;
          renderList();
          renderInspector(true);
          inspTitleInput?.focus();
          inspTitleInput?.select();
        },
      },
      { sep: true },
      { label: 'Delete', danger: true, run: () => void deleteSingleBookmarkWithUndo(entry) },
    ];

    contextMenuEl.replaceChildren();
    for (const def of items) {
      if (def.sep) {
        const sep = document.createElement('div');
        sep.className = 'bm-context-sep';
        contextMenuEl.appendChild(sep);
        continue;
      }
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = `bm-menu-item${def.danger ? ' is-danger' : ''}`;
      btn.setAttribute('role', 'menuitem');
      btn.textContent = def.label;
      btn.addEventListener('click', (ev) => {
        ev.stopPropagation();
        closeContextMenu();
        def.run();
      });
      contextMenuEl.appendChild(btn);
    }

    contextMenuEl.hidden = false;
    const rect = contextMenuEl.getBoundingClientRect();
    const maxX = Math.max(8, window.innerWidth - rect.width - 8);
    const maxY = Math.max(8, window.innerHeight - rect.height - 8);
    contextMenuEl.style.left = `${Math.min(maxX, Math.max(8, x))}px`;
    contextMenuEl.style.top = `${Math.min(maxY, Math.max(8, y))}px`;
  }

  function closeDupModal() {
    if (dupModalBackdrop) dupModalBackdrop.hidden = true;
    currentDupIds = [];
  }

  function openDupModal() {
    closeAddModal();
    closeFolderModal();
    closeConfirmModal();
    closeContextMenu();
    const groups = bmUtils ? bmUtils.findDuplicateBookmarkGroups(allBookmarks) : [];
    const dupIds = groups.flatMap((g) => g.duplicates.map((d) => d.id));
    currentDupIds = dupIds;
    if (dupListEl) dupListEl.replaceChildren();

    if (!groups.length) {
      if (dupSummaryEl) dupSummaryEl.textContent = 'No duplicate bookmarks found. Your library is clean.';
      if (dupRemoveBtn) dupRemoveBtn.hidden = true;
    } else {
      if (dupSummaryEl) {
        dupSummaryEl.textContent = `Found ${dupIds.length} duplicate bookmark${dupIds.length === 1 ? '' : 's'} across ${groups.length} URL${groups.length === 1 ? '' : 's'}. The oldest copy in each group will be kept.`;
      }
      if (dupRemoveBtn) {
        dupRemoveBtn.hidden = false;
        dupRemoveBtn.textContent = `Remove ${dupIds.length} Duplicate${dupIds.length === 1 ? '' : 's'}`;
      }
      for (const g of groups) {
        const groupEl = document.createElement('div');
        groupEl.className = 'bm-dup-group';

        const hdr = document.createElement('div');
        hdr.className = 'bm-dup-group-head';
        hdr.textContent = g.keep.title || g.displayUrl;
        const urlEl = document.createElement('div');
        urlEl.className = 'bm-dup-group-url';
        urlEl.textContent = g.displayUrl;
        hdr.appendChild(urlEl);
        groupEl.appendChild(hdr);

        for (const item of g.items) {
          const isKeep = item.id === g.keep.id;
          const row = document.createElement('div');
          row.className = `bm-dup-item${isKeep ? ' is-keep' : ' is-remove'}`;
          const name = document.createElement('span');
          name.className = 'bm-dup-item-folder';
          name.textContent = `${formatFolderLabel(item.folder)} · ${item.title || g.displayUrl}`;
          const tag = document.createElement('span');
          tag.className = `bm-dup-tag${isKeep ? ' is-keep' : ' is-remove'}`;
          tag.textContent = isKeep ? 'Keep' : 'Remove';
          row.append(name, tag);
          groupEl.appendChild(row);
        }
        dupListEl?.appendChild(groupEl);
      }
    }
    if (dupModalBackdrop) dupModalBackdrop.hidden = false;
  }

  function formatDisplayHost(rawUrl) {
    if (bmUtils) return bmUtils.formatBookmarkDisplayUrl(rawUrl);
    try {
      const u = new URL(rawUrl);
      const host = u.hostname.replace(/^www\./i, '');
      const path = u.pathname === '/' ? '' : u.pathname;
      return `${host}${path}`;
    } catch {
      return rawUrl || '';
    }
  }

  function formatFolderLabel(f) {
    if (bmUtils) return bmUtils.formatFolderLabel(f);
    if (!f || f === 'Bookmarks') return 'Bookmarks Bar';
    return f.replace(/\//g, ' / ');
  }

  function buildFavicon(entry) {
    const wrap = document.createElement('span');
    wrap.className = 'bm-row-icon';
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
      if (img.naturalWidth > 0 && img.naturalHeight > 0) {
        wrap.classList.add('has-favicon');
        wrap.replaceChildren(img);
      } else {
        tryNext();
      }
    });
    img.addEventListener('error', tryNext);
    tryNext();
    return wrap;
  }

  function populateFolderSelect(selectEl, newInputEl, selectedVal = null) {
    if (!selectEl) return;
    const target = selectedVal ?? (selectEl.value || 'Bookmarks');
    selectEl.replaceChildren();
    const folders = Array.isArray(allFolders) && allFolders.length ? allFolders : ['Bookmarks'];
    for (const f of folders) {
      const opt = document.createElement('option');
      opt.value = f;
      opt.textContent = formatFolderLabel(f);
      selectEl.appendChild(opt);
    }
    if (newInputEl) {
      const sep = document.createElement('option');
      sep.disabled = true;
      sep.textContent = '──────────';
      selectEl.appendChild(sep);
      const newOpt = document.createElement('option');
      newOpt.value = '__new__';
      newOpt.textContent = 'New folder…';
      selectEl.appendChild(newOpt);
    }
    selectEl.value = folders.includes(target) ? target : 'Bookmarks';
    if (newInputEl) {
      newInputEl.hidden = selectEl.value !== '__new__';
      if (newInputEl.hidden) newInputEl.value = '';
    }
  }

  function countBookmarksInFolder(folder) {
    const prefix = `${folder}/`;
    return allBookmarks.filter((b) => {
      const bf = b.folder || 'Bookmarks';
      return bf === folder || bf.startsWith(prefix);
    }).length;
  }

  function closeOverflowMenu() {
    overflowMenu.hidden = true;
    overflowBtn.setAttribute('aria-expanded', 'false');
  }

  function openAddModal() {
    closeFolderModal();
    closeConfirmModal();
    if (titleInput) titleInput.value = '';
    if (urlInput) urlInput.value = '';
    const defaultFolder = activeFolder !== 'ALL' ? activeFolder : 'Bookmarks';
    populateFolderSelect(folderSelect, newFolderInput, defaultFolder);
    addModalBackdrop.hidden = false;
    urlInput?.focus();
  }

  function closeAddModal() {
    addModalBackdrop.hidden = true;
  }

  function openFolderModal(renameTarget = null) {
    closeAddModal();
    closeConfirmModal();
    renamingFolder = renameTarget;
    folderFormTitle.textContent = renameTarget ? `Rename “${formatFolderLabel(renameTarget)}”` : 'New folder';
    folderSaveBtn.textContent = renameTarget ? 'Rename' : 'Create folder';
    folderNameInput.value = renameTarget
      ? renameTarget
      : (activeFolder !== 'ALL' && activeFolder !== 'Bookmarks' ? `${activeFolder}/` : '');
    folderModalBackdrop.hidden = false;
    folderNameInput?.focus();
    folderNameInput?.select();
  }

  function closeFolderModal() {
    renamingFolder = null;
    folderModalBackdrop.hidden = true;
  }

  function openConfirmModal(title, body, okLabel, onConfirm) {
    closeAddModal();
    closeFolderModal();
    confirmTitleEl.textContent = title;
    confirmBodyEl.textContent = body;
    confirmOkBtn.textContent = okLabel;
    pendingConfirmFn = onConfirm;
    confirmBackdrop.hidden = false;
    confirmOkBtn.focus();
  }

  function closeConfirmModal() {
    confirmBackdrop.hidden = true;
    pendingConfirmFn = null;
  }

  function syncBulkBar() {
    toggleSelectBtn.classList.toggle('is-active', selectMode);
    toggleSelectBtn.textContent = selectMode ? 'Done' : 'Select';
    bulkBarEl.hidden = !selectMode;
    tableHeadEl.classList.toggle('is-selectable', selectMode);

    // Maintain a leading spacer cell in header when select mode is active
    const existingSpacer = tableHeadEl.querySelector('.bm-head-check-spacer');
    if (selectMode && !existingSpacer) {
      const sp = document.createElement('span');
      sp.className = 'bm-head-check-spacer';
      tableHeadEl.prepend(sp);
    } else if (!selectMode && existingSpacer) {
      existingSpacer.remove();
    }

    if (!selectMode) return;
    populateFolderSelect(bulkFolderSelect, null, bulkFolderSelect.value || 'Bookmarks');

    const validSelected = [...selectedIds].filter((id) => allBookmarks.some((b) => b.id === id));
    selectedIds = new Set(validSelected);
    const n = selectedIds.size;
    bulkCountEl.textContent = `${n} selected`;

    const allVisSel = lastVisibleIds.length > 0 && lastVisibleIds.every((id) => selectedIds.has(id));
    bulkSelectAllBtn.textContent = allVisSel ? 'Clear' : 'Select all';
    bulkSelectAllBtn.disabled = lastVisibleIds.length === 0;
    bulkMoveBtn.disabled = n === 0;
    bulkCopyBtn.disabled = n === 0;
    bulkOpenBtn.disabled = n === 0;
    bulkDeleteBtn.disabled = n === 0;
  }

  function setSelectMode(next) {
    selectMode = Boolean(next);
    if (!selectMode) {
      selectedIds.clear();
      lastClickedId = null;
    }
    syncBulkBar();
    renderList();
  }

  function renderFolders() {
    const folders = Array.isArray(allFolders) && allFolders.length
      ? allFolders
      : [...new Set(['Bookmarks', ...allBookmarks.map((b) => b.folder || 'Bookmarks')])];
    if (activeFolder !== 'ALL' && !folders.includes(activeFolder)) {
      activeFolder = 'ALL';
    }

    statusTextEl.textContent = `${allBookmarks.length} ${allBookmarks.length === 1 ? 'bookmark' : 'bookmarks'} · ${folders.length} ${folders.length === 1 ? 'folder' : 'folders'}`;

    foldersEl.replaceChildren();
    const makeItem = (label, value, count, depth, isAll = false) => {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = `bm-folder-item${activeFolder === value ? ' is-active' : ''}`;
      btn.setAttribute('role', 'option');
      btn.setAttribute('aria-selected', String(activeFolder === value));
      if (depth > 0) btn.style.paddingLeft = `${8 + depth * 14}px`;

      const ic = document.createElement('span');
      ic.className = 'bm-folder-icon';
      ic.innerHTML = isAll ? ALL_SVG : FOLDER_SVG;

      const txt = document.createElement('span');
      txt.className = 'bm-folder-label';
      txt.textContent = label;
      txt.title = label;

      const cnt = document.createElement('span');
      cnt.className = 'bm-folder-count';
      cnt.textContent = String(count);

      btn.append(ic, txt, cnt);
      btn.addEventListener('click', () => {
        activeFolder = value;
        renderFolders();
        renderList();
      });
      return btn;
    };

    foldersEl.appendChild(makeItem('All bookmarks', 'ALL', allBookmarks.length, 0, true));
    for (const f of folders) {
      const parts = f.split('/').filter(Boolean);
      const depth = Math.max(0, parts.length - 1);
      const leaf = f === 'Bookmarks' ? 'Bookmarks Bar' : (parts[parts.length - 1] || f);
      foldersEl.appendChild(makeItem(leaf, f, countBookmarksInFolder(f), depth, false));
    }

    const canManageFolder = activeFolder !== 'ALL' && activeFolder !== 'Bookmarks';
    folderControlsEl.hidden = !canManageFolder;
  }

  function updateColumnHeaders() {
    for (const btn of tableHeadEl.querySelectorAll('.bm-col-btn[data-sort]')) {
      const col = btn.dataset.sort;
      const isSorted = col === sortCol;
      btn.classList.toggle('is-sorted', isSorted);
      const base = col === 'title' ? 'Name' : (col === 'url' ? 'Address' : 'Folder');
      btn.textContent = isSorted ? `${base} ${sortDir === 'asc' ? '↑' : '↓'}` : base;
    }
  }

  function getFilteredAndSorted() {
    if (bmUtils) {
      return bmUtils.filterAndSortBookmarks(allBookmarks, {
        folder: activeFolder,
        query: searchInput?.value || '',
        sortCol,
        sortDir,
      });
    }
    const q = String(searchInput?.value || '').trim().toLowerCase();
    const folderPrefix = activeFolder !== 'ALL' ? `${activeFolder}/` : '';
    const filtered = allBookmarks.filter((b) => {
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
        cmp = formatDisplayHost(a.url).localeCompare(formatDisplayHost(b.url));
      } else if (sortCol === 'folder') {
        cmp = formatFolderLabel(a.folder).localeCompare(formatFolderLabel(b.folder));
      } else {
        cmp = String(a.title || formatDisplayHost(a.url)).localeCompare(String(b.title || formatDisplayHost(b.url)));
      }
      if (cmp !== 0) return cmp * mult;
      return String(a.title || '').localeCompare(String(b.title || ''));
    });
  }

  function syncInspectorButtons() {
    const entry = selectedBookmarkId ? allBookmarks.find((b) => b.id === selectedBookmarkId) : null;
    if (!entry) {
      inspSaveBtn.disabled = true;
      inspRevertBtn.disabled = true;
      return;
    }
    const curTitle = String(inspTitleInput.value || '').trim();
    const curUrl = String(inspUrlInput.value || '').trim();
    const curFolder = inspFolderSelect.value === '__new__'
      ? String(inspNewFolderInput.value || '').trim()
      : String(inspFolderSelect.value || 'Bookmarks').trim();
    const origFolder = entry.folder || 'Bookmarks';
    inspDirty =
      curTitle !== String(entry.title || '')
      || curUrl !== String(entry.url || '')
      || curFolder !== origFolder;
    inspSaveBtn.disabled = !inspDirty || !curUrl;
    inspRevertBtn.disabled = !inspDirty;
  }

  function renderInspector(forceReload = false) {
    const entry = selectedBookmarkId ? allBookmarks.find((b) => b.id === selectedBookmarkId) : null;
    if (!entry) {
      inspEmptyEl.hidden = false;
      inspContentEl.hidden = true;
      inspLoadedId = null;
      inspDirty = false;
      return;
    }

    inspEmptyEl.hidden = true;
    inspContentEl.hidden = false;

    inspIconEl.replaceChildren(buildFavicon(entry));
    inspNameEl.textContent = entry.title || formatDisplayHost(entry.url);
    inspHostEl.textContent = formatDisplayHost(entry.url);

    if (forceReload || inspLoadedId !== entry.id || !inspDirty) {
      inspLoadedId = entry.id;
      inspTitleInput.value = entry.title || '';
      inspUrlInput.value = entry.url || '';
      populateFolderSelect(inspFolderSelect, inspNewFolderInput, entry.folder || 'Bookmarks');
      inspDirty = false;
    }
    syncInspectorButtons();
  }

  function renderList() {
    updateColumnHeaders();
    const list = getFilteredAndSorted();
    lastVisibleIds = list.map((b) => b.id);

    if (!selectedBookmarkId && list.length > 0) {
      selectedBookmarkId = list[0].id;
    } else if (selectedBookmarkId && !allBookmarks.some((b) => b.id === selectedBookmarkId)) {
      selectedBookmarkId = list[0]?.id || null;
    }

    tableMetaEl.textContent = list.length === allBookmarks.length
      ? `${allBookmarks.length} ${allBookmarks.length === 1 ? 'bookmark' : 'bookmarks'}`
      : `${list.length} of ${allBookmarks.length}`;

    listEl.replaceChildren();
    if (!list.length) {
      const q = String(searchInput?.value || '').trim();
      emptyEl.hidden = false;
      emptyTitle.textContent = q
        ? 'No matching bookmarks'
        : (activeFolder !== 'ALL' ? `“${formatFolderLabel(activeFolder)}” is empty` : 'No bookmarks saved yet');
      emptySub.textContent = q
        ? 'Try searching for a different title, address, or folder.'
        : (activeFolder !== 'ALL'
          ? 'Click Add bookmark above or move existing bookmarks into this folder.'
          : 'Click the bookmark icon in the address bar or press ⌘D on any page to bookmark it.');
      listEl.appendChild(emptyEl);
      syncBulkBar();
      renderInspector();
      return;
    }

    const frag = document.createDocumentFragment();
    for (const entry of list) {
      const isRowSelected = selectMode ? selectedIds.has(entry.id) : selectedBookmarkId === entry.id;
      const row = document.createElement('div');
      row.className = `bm-row${selectMode ? ' is-selectable' : ''}${isRowSelected ? ' is-selected' : ''}`;
      row.setAttribute('role', 'row');
      row.dataset.id = entry.id;
      row.dataset.url = entry.url;

      if (selectMode) {
        const chk = document.createElement('input');
        chk.type = 'checkbox';
        chk.className = 'bm-check';
        chk.checked = selectedIds.has(entry.id);
        chk.tabIndex = -1;
        chk.setAttribute('aria-label', `Select ${entry.title || entry.url}`);
        row.appendChild(chk);
      }

      const nameCell = document.createElement('div');
      nameCell.className = 'bm-name-cell';
      nameCell.appendChild(buildFavicon(entry));
      const titleEl = document.createElement('span');
      titleEl.className = 'bm-row-title';
      titleEl.textContent = entry.title || formatDisplayHost(entry.url);
      titleEl.title = entry.title || entry.url;
      nameCell.appendChild(titleEl);

      const urlCell = document.createElement('div');
      urlCell.className = 'bm-row-url';
      urlCell.textContent = formatDisplayHost(entry.url);
      urlCell.title = entry.url;

      const folderCell = document.createElement('div');
      folderCell.className = 'bm-row-folder';
      folderCell.textContent = formatFolderLabel(entry.folder);

      const moreCell = document.createElement('div');
      moreCell.className = 'bm-row-actions';
      const moreBtn = document.createElement('button');
      moreBtn.type = 'button';
      moreBtn.className = `bm-row-more${openMenuRowId === entry.id ? ' is-open' : ''}`;
      moreBtn.title = 'More actions';
      moreBtn.setAttribute('aria-label', `Actions for ${entry.title || entry.url}`);
      moreBtn.setAttribute('aria-haspopup', 'menu');
      moreBtn.innerHTML = MORE_SVG;
      moreBtn.addEventListener('click', (e) => {
        e.stopPropagation();
        if (openMenuRowId === entry.id) {
          closeContextMenu();
          return;
        }
        const rect = moreBtn.getBoundingClientRect();
        openContextMenu(entry, rect.left - 140, rect.bottom + 4, moreBtn);
      });
      moreCell.appendChild(moreBtn);

      row.append(nameCell, urlCell, folderCell, moreCell);
      row.addEventListener('contextmenu', (e) => {
        e.preventDefault();
        e.stopPropagation();
        selectedBookmarkId = entry.id;
        renderList();
        renderInspector(true);
        openContextMenu(entry, e.clientX, e.clientY);
      });
      row.addEventListener('click', (e) => {
        if (selectMode) {
          if (e.shiftKey && lastClickedId && lastVisibleIds.includes(lastClickedId)) {
            const a = lastVisibleIds.indexOf(lastClickedId);
            const b = lastVisibleIds.indexOf(entry.id);
            const [lo, hi] = a < b ? [a, b] : [b, a];
            for (let i = lo; i <= hi; i++) selectedIds.add(lastVisibleIds[i]);
          } else if (selectedIds.has(entry.id)) {
            selectedIds.delete(entry.id);
          } else {
            selectedIds.add(entry.id);
          }
          lastClickedId = entry.id;
          selectedBookmarkId = entry.id;
          renderList();
          return;
        }
        if (e.metaKey || e.ctrlKey) {
          void invoke('chrome_open_url', { url: entry.url, newTab: true, background: true })
            .catch((err) => showToast(String(err), true));
          return;
        }
        selectedBookmarkId = entry.id;
        renderList();
        renderInspector(true);
      });

      row.addEventListener('dblclick', () => {
        if (selectMode) return;
        void invoke('chrome_open_url', { url: entry.url, newTab: false, background: false })
          .catch((err) => showToast(String(err), true));
      });

      row.addEventListener('auxclick', (e) => {
        if (e.button !== 1) return;
        e.preventDefault();
        void invoke('chrome_open_url', { url: entry.url, newTab: true, background: true }).catch(() => {});
      });

      frag.appendChild(row);
    }

    listEl.appendChild(frag);
    syncBulkBar();
    renderInspector();
  }

  async function loadBookmarks() {
    try {
      const res = await invoke('chrome_get_bookmarks', { query: null });
      allBookmarks = Array.isArray(res?.entries) ? res.entries : [];
      allFolders = Array.isArray(res?.folders) && res.folders.length
        ? res.folders
        : [...new Set(['Bookmarks', ...allBookmarks.map((b) => b.folder || 'Bookmarks')])];
    } catch {
      allBookmarks = [];
      allFolders = ['Bookmarks'];
    }
    renderFolders();
    renderList();
  }

  // ── Events ──
  overflowBtn?.addEventListener('click', (e) => {
    e.stopPropagation();
    const next = overflowMenu.hidden;
    overflowMenu.hidden = !next;
    overflowBtn.setAttribute('aria-expanded', String(next));
  });

  document.addEventListener('click', (e) => {
    if (!overflowMenu.hidden && !e.target.closest('.bm-overflow-wrap')) {
      closeOverflowMenu();
    }
    if (contextMenuEl && !contextMenuEl.hidden && !e.target.closest('.bm-context-menu') && !e.target.closest('.bm-row-more')) {
      closeContextMenu();
    }
  });

  findDupBtn?.addEventListener('click', () => {
    closeOverflowMenu();
    openDupModal();
  });

  dupCloseBtn?.addEventListener('click', closeDupModal);
  dupModalBackdrop?.addEventListener('click', (e) => {
    if (e.target === dupModalBackdrop) closeDupModal();
  });
  dupRemoveBtn?.addEventListener('click', () => {
    const ids = [...currentDupIds];
    if (!ids.length) return;
    closeDupModal();
    void invoke('chrome_bulk_bookmarks_action', { action: 'delete', ids, folder: null })
      .then((res) => {
        const deleted = Array.isArray(res?.deletedEntries) ? res.deletedEntries : [];
        const n = Number(res?.affected || deleted.length);
        if (deleted.length) {
          showUndoBar(deleted, `Removed ${n} duplicate bookmark${n === 1 ? '' : 's'}`);
        } else {
          showToast(`Removed ${n} duplicate bookmark${n === 1 ? '' : 's'}`);
        }
        return loadBookmarks();
      })
      .catch((err) => showToast(String(err), true));
  });

  undoBtn?.addEventListener('click', () => void performUndo());
  undoDismissBtn?.addEventListener('click', hideUndoBar);

  importBtn?.addEventListener('click', () => {
    closeOverflowMenu();
    void invoke('chrome_import_bookmarks_html')
      .then((res) => {
        if (!res || res.canceled) return;
        const added = Number(res.added || 0);
        const skipped = Number(res.skipped || 0);
        if (added > 0) {
          showToast(skipped > 0 ? `Imported ${added} bookmarks (${skipped} skipped)` : `Imported ${added} bookmark${added === 1 ? '' : 's'}`);
          return loadBookmarks();
        }
        showToast(skipped > 0 ? 'All bookmarks already exist' : 'No bookmarks found in file');
      })
      .catch((err) => showToast(String(err), true));
  });

  exportBtn?.addEventListener('click', () => {
    closeOverflowMenu();
    if (!allBookmarks.length) {
      showToast('No bookmarks to export', true);
      return;
    }
    void invoke('chrome_export_bookmarks_html')
      .then((res) => {
        if (!res || res.canceled) return;
        showToast('Bookmarks exported to HTML');
      })
      .catch((err) => showToast(String(err), true));
  });

  toggleSelectBtn?.addEventListener('click', () => setSelectMode(!selectMode));
  bulkDoneBtn?.addEventListener('click', () => setSelectMode(false));

  bulkSelectAllBtn?.addEventListener('click', () => {
    const allSel = lastVisibleIds.length > 0 && lastVisibleIds.every((id) => selectedIds.has(id));
    if (allSel) {
      for (const id of lastVisibleIds) selectedIds.delete(id);
    } else {
      for (const id of lastVisibleIds) selectedIds.add(id);
    }
    renderList();
  });

  function runBulkAction(action, label) {
    const ids = Array.from(selectedIds);
    if (!ids.length) return;
    const targetFolder = bulkFolderSelect?.value || 'Bookmarks';
    void invoke('chrome_bulk_bookmarks_action', {
      action,
      ids,
      folder: action === 'move' || action === 'copy' ? targetFolder : null,
    })
      .then((res) => {
        const n = Number(res?.affected || 0);
        if (action === 'delete') {
          selectedIds.clear();
          const deleted = Array.isArray(res?.deletedEntries) ? res.deletedEntries : [];
          if (deleted.length) {
            showUndoBar(deleted, `Deleted ${n} bookmark${n === 1 ? '' : 's'}`);
          } else {
            showToast(label(n, formatFolderLabel(targetFolder)));
          }
        } else {
          showToast(label(n, formatFolderLabel(targetFolder)));
        }
        return loadBookmarks();
      })
      .catch((err) => showToast(String(err), true));
  }

  bulkMoveBtn?.addEventListener('click', () => runBulkAction('move', (n, f) => `Moved ${n} bookmark${n === 1 ? '' : 's'} to “${f}”`));
  bulkCopyBtn?.addEventListener('click', () => runBulkAction('copy', (n, f) => `Added ${n} bookmark${n === 1 ? '' : 's'} to “${f}”`));
  bulkOpenBtn?.addEventListener('click', () => runBulkAction('open', (n) => `Opened ${n} tab${n === 1 ? '' : 's'}`));
  bulkDeleteBtn?.addEventListener('click', () => {
    const n = selectedIds.size;
    if (!n) return;
    openConfirmModal(
      `Delete ${n} bookmark${n === 1 ? '' : 's'}?`,
      'Selected bookmarks will be permanently removed.',
      'Delete',
      async () => runBulkAction('delete', (cnt) => `Deleted ${cnt} bookmark${cnt === 1 ? '' : 's'}`)
    );
  });

  toggleNewFolderBtn?.addEventListener('click', () => openFolderModal(null));
  toggleAddBtn?.addEventListener('click', () => openAddModal());

  renameFolderBtn?.addEventListener('click', () => {
    if (activeFolder !== 'ALL' && activeFolder !== 'Bookmarks') {
      openFolderModal(activeFolder);
    }
  });

  deleteFolderBtn?.addEventListener('click', () => {
    if (activeFolder === 'ALL' || activeFolder === 'Bookmarks') return;
    const target = activeFolder;
    openConfirmModal(
      `Delete folder “${formatFolderLabel(target)}”?`,
      'The folder will be removed and its bookmarks will be moved to Bookmarks Bar.',
      'Delete folder',
      async () => {
        await invoke('chrome_delete_bookmark_folder', { name: target, deleteBookmarks: false });
        activeFolder = 'ALL';
        showToast(`Deleted folder “${formatFolderLabel(target)}”`);
        await loadBookmarks();
      }
    );
  });

  // Table sort & search
  tableHeadEl?.addEventListener('click', (e) => {
    const btn = e.target.closest('.bm-col-btn[data-sort]');
    if (!btn) return;
    const col = btn.dataset.sort;
    if (sortCol === col) {
      sortDir = sortDir === 'asc' ? 'desc' : 'asc';
    } else {
      sortCol = col;
      sortDir = 'asc';
    }
    renderList();
  });

  searchInput?.addEventListener('input', renderList);

  // Inspector actions & inline editor
  inspOpenBtn?.addEventListener('click', () => {
    const entry = allBookmarks.find((b) => b.id === selectedBookmarkId);
    if (!entry) return;
    void invoke('chrome_open_url', { url: entry.url, newTab: false, background: false })
      .catch((err) => showToast(String(err), true));
  });

  inspNewTabBtn?.addEventListener('click', () => {
    const entry = allBookmarks.find((b) => b.id === selectedBookmarkId);
    if (!entry) return;
    void invoke('chrome_open_url', { url: entry.url, newTab: true, background: false })
      .catch((err) => showToast(String(err), true));
  });

  inspCopyBtn?.addEventListener('click', () => {
    const entry = allBookmarks.find((b) => b.id === selectedBookmarkId);
    if (!entry) return;
    copyLink(entry.url);
  });

  inspDeleteBtn?.addEventListener('click', () => {
    const entry = allBookmarks.find((b) => b.id === selectedBookmarkId);
    if (!entry) return;
    void deleteSingleBookmarkWithUndo(entry);
  });

  inspTitleInput?.addEventListener('input', syncInspectorButtons);
  inspUrlInput?.addEventListener('input', syncInspectorButtons);
  inspNewFolderInput?.addEventListener('input', syncInspectorButtons);
  inspFolderSelect?.addEventListener('change', () => {
    const isNew = inspFolderSelect.value === '__new__';
    inspNewFolderInput.hidden = !isNew;
    if (isNew) {
      inspNewFolderInput.value = '';
      inspNewFolderInput.focus();
    }
    syncInspectorButtons();
  });

  inspRevertBtn?.addEventListener('click', () => {
    inspDirty = false;
    renderInspector(true);
  });

  inspFormEl?.addEventListener('submit', (e) => {
    e.preventDefault();
    const entry = allBookmarks.find((b) => b.id === selectedBookmarkId);
    if (!entry) return;
    let rawUrl = String(inspUrlInput.value || '').trim();
    if (!rawUrl) return;
    if (!/^https?:\/\//i.test(rawUrl)) rawUrl = `https://${rawUrl}`;
    const title = String(inspTitleInput.value || '').trim();
    let folder = 'Bookmarks';
    if (inspFolderSelect.value === '__new__') {
      const typed = String(inspNewFolderInput.value || '').trim();
      if (!typed) {
        showToast('Enter a folder name', true);
        inspNewFolderInput.focus();
        return;
      }
      folder = typed;
    } else {
      folder = String(inspFolderSelect.value || '').trim() || 'Bookmarks';
    }
    void invoke('chrome_update_bookmark', { id: entry.id, title, url: rawUrl, folder })
      .then(() => {
        inspDirty = false;
        showToast('Bookmark updated');
        return loadBookmarks();
      })
      .catch((err) => showToast(String(err), true));
  });

  // Add bookmark modal
  cancelBtn?.addEventListener('click', closeAddModal);
  addModalBackdrop?.addEventListener('click', (e) => {
    if (e.target === addModalBackdrop) closeAddModal();
  });
  folderSelect?.addEventListener('change', () => {
    const isNew = folderSelect.value === '__new__';
    newFolderInput.hidden = !isNew;
    if (isNew) {
      newFolderInput.value = activeFolder !== 'ALL' && activeFolder !== 'Bookmarks' ? `${activeFolder}/` : '';
      newFolderInput.focus();
    }
  });
  formEl?.addEventListener('submit', (e) => {
    e.preventDefault();
    let rawUrl = String(urlInput.value || '').trim();
    if (!rawUrl) return;
    if (!/^https?:\/\//i.test(rawUrl)) rawUrl = `https://${rawUrl}`;
    const title = String(titleInput.value || '').trim();
    let folder = 'Bookmarks';
    if (folderSelect.value === '__new__') {
      const typed = String(newFolderInput.value || '').trim();
      if (!typed) {
        showToast('Enter a folder name', true);
        newFolderInput.focus();
        return;
      }
      folder = typed;
    } else {
      folder = String(folderSelect.value || '').trim() || 'Bookmarks';
    }
    void invoke('chrome_add_bookmark', { url: rawUrl, title: title || null, favicon: null, folder })
      .then(() => {
        showToast('Bookmark saved');
        closeAddModal();
        return loadBookmarks();
      })
      .catch((err) => showToast(String(err), true));
  });

  // Folder modal
  folderCancelBtn?.addEventListener('click', closeFolderModal);
  folderModalBackdrop?.addEventListener('click', (e) => {
    if (e.target === folderModalBackdrop) closeFolderModal();
  });
  folderFormEl?.addEventListener('submit', (e) => {
    e.preventDefault();
    const rawName = String(folderNameInput.value || '').trim();
    if (!rawName) return;
    const req = renamingFolder
      ? invoke('chrome_rename_bookmark_folder', { oldName: renamingFolder, newName: rawName })
      : invoke('chrome_create_bookmark_folder', { name: rawName });
    void req
      .then((res) => {
        const nextName = res?.folder || rawName;
        activeFolder = nextName;
        showToast(renamingFolder ? `Renamed folder to “${formatFolderLabel(nextName)}”` : `Created folder “${formatFolderLabel(nextName)}”`);
        closeFolderModal();
        return loadBookmarks();
      })
      .catch((err) => showToast(String(err), true));
  });

  // Confirm modal
  confirmCancelBtn?.addEventListener('click', closeConfirmModal);
  confirmBackdrop?.addEventListener('click', (e) => {
    if (e.target === confirmBackdrop) closeConfirmModal();
  });
  confirmOkBtn?.addEventListener('click', () => {
    const fn = pendingConfirmFn;
    closeConfirmModal();
    if (fn) void fn().catch((err) => showToast(String(err), true));
  });

  // Keyboard shortcuts
  window.addEventListener('keydown', (e) => {
    if (e.ctrlKey && !e.metaKey && !e.altKey && e.key === 'Tab') {
      e.preventDefault();
      void invoke('chrome_cycle_tab', { delta: e.shiftKey ? -1 : 1 }).catch(() => {});
      return;
    }

    if (!confirmBackdrop.hidden) {
      if (e.key === 'Escape') {
        e.preventDefault();
        closeConfirmModal();
      } else if (e.key === 'Enter') {
        e.preventDefault();
        confirmOkBtn.click();
      }
      return;
    }

    if (!addModalBackdrop.hidden) {
      if (e.key === 'Escape') {
        e.preventDefault();
        closeAddModal();
      }
      return;
    }

    if (!folderModalBackdrop.hidden) {
      if (e.key === 'Escape') {
        e.preventDefault();
        closeFolderModal();
      }
      return;
    }

    if (dupModalBackdrop && !dupModalBackdrop.hidden) {
      if (e.key === 'Escape') {
        e.preventDefault();
        closeDupModal();
      }
      return;
    }

    if ((e.metaKey || e.ctrlKey) && !e.shiftKey && e.key.toLowerCase() === 'z') {
      const tag = document.activeElement?.tagName;
      if (tag !== 'INPUT' && tag !== 'TEXTAREA' && undoStack.length > 0) {
        e.preventDefault();
        void performUndo();
        return;
      }
    }

    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      searchInput?.focus();
      searchInput?.select();
      return;
    }

    if (e.key === 'Escape') {
      if (contextMenuEl && !contextMenuEl.hidden) {
        closeContextMenu();
      } else if (!overflowMenu.hidden) {
        closeOverflowMenu();
      } else if (selectMode) {
        e.preventDefault();
        setSelectMode(false);
      } else if (searchInput?.value) {
        e.preventDefault();
        searchInput.value = '';
        renderList();
      }
      return;
    }

    const activeTag = document.activeElement?.tagName;
    if (activeTag === 'INPUT' || activeTag === 'SELECT' || activeTag === 'TEXTAREA') return;

    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      if (!lastVisibleIds.length) return;
      e.preventDefault();
      const idx = lastVisibleIds.indexOf(selectedBookmarkId);
      const nextIdx = e.key === 'ArrowDown'
        ? (idx < 0 ? 0 : Math.min(lastVisibleIds.length - 1, idx + 1))
        : (idx <= 0 ? 0 : idx - 1);
      selectedBookmarkId = lastVisibleIds[nextIdx];
      renderList();
      renderInspector(true);
      const rowEl = listEl.querySelector(`.bm-row[data-id="${CSS.escape(selectedBookmarkId)}"]`);
      rowEl?.scrollIntoView({ block: 'nearest' });
      return;
    }

    const entry = selectedBookmarkId && allBookmarks.find((b) => b.id === selectedBookmarkId);
    if (!entry) return;

    if (e.key === 'Enter') {
      e.preventDefault();
      void invoke('chrome_open_url', {
        url: entry.url,
        newTab: Boolean(e.metaKey || e.ctrlKey),
        background: false,
      }).catch((err) => showToast(String(err), true));
    } else if (e.key === 'Delete' || e.key === 'Backspace') {
      e.preventDefault();
      void deleteSingleBookmarkWithUndo(entry);
    }
  });

  void listen('bookmarks-updated', () => void loadBookmarks());
  void listen('focus-internal-search', () => {
    searchInput?.focus();
    searchInput?.select();
  });

  void loadBookmarks();
})();
