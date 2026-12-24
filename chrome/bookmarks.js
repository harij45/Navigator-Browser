(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const listEl = document.getElementById('bookmarksList');
  const cardEl = document.getElementById('bookmarksCard');
  const foldersEl = document.getElementById('bookmarkFolders');
  const searchInput = document.getElementById('bookmarksSearchInput');
  const importBtn = document.getElementById('importBookmarksBtn');
  const exportBtn = document.getElementById('exportBookmarksBtn');
  const toggleAddBtn = document.getElementById('toggleAddBookmarkBtn');
  const formEl = document.getElementById('bookmarkForm');
  const formTitle = document.getElementById('bookmarkFormTitle');
  const titleInput = document.getElementById('bmTitleInput');
  const urlInput = document.getElementById('bmUrlInput');
  const folderInput = document.getElementById('bmFolderInput');
  const cancelBtn = document.getElementById('bmCancelBtn');
  const emptyEl = document.getElementById('bookmarksEmpty');
  const emptyTitle = document.getElementById('bookmarksEmptyTitle');
  const emptySub = document.getElementById('bookmarksEmptySub');
  const toastEl = document.getElementById('bookmarksToast');

  const GLOBE_SVG = '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="9.5"></circle><line x1="2.5" y1="12" x2="21.5" y2="12"></line><path d="M12 2.5a14.5 14.5 0 0 1 0 19 14.5 14.5 0 0 1 0-19z"></path></svg>';
  const NEW_TAB_SVG = '<svg width="12.5" height="12.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"></path><polyline points="15 3 21 3 21 9"></polyline><line x1="10" y1="14" x2="21" y2="3"></line></svg>';
  const EDIT_SVG = '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M11 4H4a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7"></path><path d="M18.5 2.5a2.121 2.121 0 0 1 3 3L12 15l-4 1 1-4 9.5-9.5z"></path></svg>';
  const DELETE_SVG = '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>';

  let allBookmarks = [];
  let activeFolder = 'ALL';
  let editingId = null;
  let toastTimer = null;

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

  function openEditor(entry = null) {
    editingId = entry ? entry.id : null;
    if (formTitle) formTitle.textContent = entry ? 'Edit bookmark' : 'Add bookmark';
    if (titleInput) titleInput.value = entry ? entry.title : '';
    if (urlInput) urlInput.value = entry ? entry.url : '';
    if (folderInput) folderInput.value = entry ? entry.folder : 'Bookmarks';
    if (formEl) formEl.hidden = false;
    (entry ? titleInput : urlInput)?.focus();
  }

  function closeEditor() {
    editingId = null;
    if (formEl) formEl.hidden = true;
  }

  function renderFolders() {
    if (!foldersEl) return;
    const folders = [...new Set(allBookmarks.map(b => b.folder || 'Bookmarks'))].sort();
    if (folders.length <= 1) {
      foldersEl.hidden = true;
      activeFolder = 'ALL';
      return;
    }
    if (activeFolder !== 'ALL' && !folders.includes(activeFolder)) {
      activeFolder = 'ALL';
    }
    foldersEl.hidden = false;
    foldersEl.innerHTML = '';

    const makeChip = (label, value) => {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = `bookmark-folder-chip${activeFolder === value ? ' is-active' : ''}`;
      btn.textContent = label;
      btn.addEventListener('click', () => {
        activeFolder = value;
        renderFolders();
        renderList();
      });
      return btn;
    };

    foldersEl.appendChild(makeChip('All', 'ALL'));
    for (const f of folders) {
      foldersEl.appendChild(makeChip(f, f));
    }
  }

  function renderList() {
    if (!listEl || !cardEl) return;
    const q = String(searchInput?.value || '').trim().toLowerCase();
    const filtered = allBookmarks.filter(b => {
      if (activeFolder !== 'ALL' && (b.folder || 'Bookmarks') !== activeFolder) return false;
      if (!q) return true;
      return (
        String(b.title || '').toLowerCase().includes(q) ||
        String(b.url || '').toLowerCase().includes(q) ||
        String(b.folder || '').toLowerCase().includes(q)
      );
    });

    listEl.innerHTML = '';
    if (filtered.length === 0) {
      cardEl.hidden = true;
      if (emptyEl) emptyEl.hidden = false;
      if (emptyTitle) emptyTitle.textContent = q ? 'No matching bookmarks' : 'No bookmarks saved yet';
      if (emptySub) {
        emptySub.textContent = q
          ? 'Try searching for a different title, URL, or folder.'
          : 'Click the bookmark icon in the address bar or press ⌘D on any page to bookmark it.';
      }
      return;
    }

    cardEl.hidden = false;
    if (emptyEl) emptyEl.hidden = true;

    for (const entry of filtered) {
      const row = document.createElement('div');
      row.className = 'internal-list-row';
      row.dataset.url = entry.url;
      row.dataset.id = entry.id;
      row.tabIndex = 0;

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

      const badge = document.createElement('span');
      badge.className = 'bookmark-folder-badge';
      badge.textContent = entry.folder || 'Bookmarks';

      const actions = document.createElement('div');
      actions.className = 'internal-item-actions';

      const newTabBtn = document.createElement('button');
      newTabBtn.type = 'button';
      newTabBtn.className = 'dl-win-btn icon-btn';
      newTabBtn.title = 'Open in new tab';
      newTabBtn.setAttribute('aria-label', 'Open in new tab');
      newTabBtn.innerHTML = NEW_TAB_SVG;
      newTabBtn.dataset.openNew = entry.url;

      const editBtn = document.createElement('button');
      editBtn.type = 'button';
      editBtn.className = 'dl-win-btn icon-btn';
      editBtn.title = 'Edit bookmark';
      editBtn.setAttribute('aria-label', 'Edit bookmark');
      editBtn.innerHTML = EDIT_SVG;
      editBtn.dataset.editId = entry.id;

      const delBtn = document.createElement('button');
      delBtn.type = 'button';
      delBtn.className = 'dl-win-btn icon-btn danger';
      delBtn.title = 'Remove bookmark';
      delBtn.setAttribute('aria-label', 'Remove bookmark');
      delBtn.innerHTML = DELETE_SVG;
      delBtn.dataset.deleteId = entry.id;

      actions.append(newTabBtn, editBtn, delBtn);
      row.append(icon, copy, badge, actions);
      listEl.appendChild(row);
    }
  }

  async function loadBookmarks() {
    try {
      const res = await invoke('chrome_get_bookmarks', { query: null });
      allBookmarks = Array.isArray(res?.entries) ? res.entries : [];
    } catch {
      allBookmarks = [];
    }
    renderFolders();
    renderList();
  }

  importBtn?.addEventListener('click', () => {
    void invoke('chrome_import_bookmarks_html')
      .then(res => {
        if (!res || res.canceled) return;
        const added = Number(res.added || 0);
        const skipped = Number(res.skipped || 0);
        if (added > 0) {
          showToast(
            skipped > 0
              ? `Imported ${added} bookmarks (${skipped} duplicates skipped)`
              : `Imported ${added} bookmark${added === 1 ? '' : 's'}`
          );
          return loadBookmarks();
        }
        showToast(skipped > 0 ? 'All bookmarks already exist' : 'No bookmarks found in file');
      })
      .catch(err => showToast(String(err), true));
  });

  exportBtn?.addEventListener('click', () => {
    if (!allBookmarks.length) {
      showToast('No bookmarks to export', true);
      return;
    }
    void invoke('chrome_export_bookmarks_html')
      .then(res => {
        if (!res || res.canceled) return;
        showToast('Bookmarks exported to HTML');
      })
      .catch(err => showToast(String(err), true));
  });

  toggleAddBtn?.addEventListener('click', () => {
    if (formEl && !formEl.hidden && !editingId) {
      closeEditor();
    } else {
      openEditor(null);
    }
  });

  cancelBtn?.addEventListener('click', closeEditor);

  formEl?.addEventListener('submit', e => {
    e.preventDefault();
    let rawUrl = String(urlInput?.value || '').trim();
    if (!rawUrl) return;
    if (!/^https?:\/\//i.test(rawUrl)) {
      rawUrl = `https://${rawUrl}`;
    }
    const title = String(titleInput?.value || '').trim();
    const folder = String(folderInput?.value || '').trim() || 'Bookmarks';

    const req = editingId
      ? invoke('chrome_update_bookmark', { id: editingId, title, url: rawUrl, folder })
      : invoke('chrome_add_bookmark', { url: rawUrl, title: title || null, favicon: null, folder });

    void req
      .then(() => {
        showToast(editingId ? 'Bookmark updated' : 'Bookmark saved');
        closeEditor();
        return loadBookmarks();
      })
      .catch(err => showToast(String(err), true));
  });

  listEl?.addEventListener('click', e => {
    const delBtn = e.target?.closest?.('[data-delete-id]');
    if (delBtn) {
      e.preventDefault();
      e.stopPropagation();
      const id = delBtn.dataset.deleteId;
      void invoke('chrome_remove_bookmark', { idOrUrl: id })
        .then(() => {
          showToast('Bookmark removed');
          return loadBookmarks();
        })
        .catch(err => showToast(String(err), true));
      return;
    }
    const editBtn = e.target?.closest?.('[data-edit-id]');
    if (editBtn) {
      e.preventDefault();
      e.stopPropagation();
      const entry = allBookmarks.find(b => b.id === editBtn.dataset.editId);
      if (entry) openEditor(entry);
      return;
    }
    const newBtn = e.target?.closest?.('[data-open-new]');
    if (newBtn) {
      e.preventDefault();
      e.stopPropagation();
      void invoke('chrome_open_url', {
        url: newBtn.dataset.openNew,
        newTab: true,
        background: false,
      }).catch(err => showToast(String(err), true));
      return;
    }
    const row = e.target?.closest?.('.internal-list-row[data-url]');
    if (row) {
      const openInBg = Boolean(e.metaKey || e.ctrlKey);
      void invoke('chrome_open_url', {
        url: row.dataset.url,
        newTab: openInBg,
        background: openInBg,
      }).catch(err => showToast(String(err), true));
    }
  });

  listEl?.addEventListener('auxclick', e => {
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

  listEl?.addEventListener('keydown', e => {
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

  searchInput?.addEventListener('input', renderList);

  window.addEventListener('keydown', e => {
    if (e.ctrlKey && !e.metaKey && !e.altKey && e.key === 'Tab') {
      e.preventDefault();
      void invoke('chrome_cycle_tab', { delta: e.shiftKey ? -1 : 1 }).catch(() => {});
    } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      searchInput?.focus();
      searchInput?.select();
    } else if (e.key === 'Escape') {
      if (formEl && !formEl.hidden) {
        e.preventDefault();
        closeEditor();
      } else if (searchInput?.value) {
        e.preventDefault();
        searchInput.value = '';
        renderList();
      }
    }
  });

  void listen('bookmarks-updated', () => void loadBookmarks());
  void listen('focus-internal-search', () => {
    searchInput?.focus();
    searchInput?.select();
  });

  void loadBookmarks();
})();
