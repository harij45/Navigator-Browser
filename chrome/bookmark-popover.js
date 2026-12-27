(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const form = document.getElementById('bmPopForm');
  const titleEl = document.getElementById('bmPopTitle');
  const faviconEl = document.getElementById('bmPopFavicon');
  const nameInput = document.getElementById('bmPopName');
  const chipsEl = document.getElementById('bmPopFolderChips');
  const newFolderRow = document.getElementById('bmPopNewFolderRow');
  const newFolderInput = document.getElementById('bmPopNewFolderInput');
  const addFolderBtn = document.getElementById('bmPopAddFolderBtn');
  const removeBtn = document.getElementById('bmPopRemoveBtn');

  const GLOBE_SVG =
    '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9.5"></circle><line x1="2.5" y1="12" x2="21.5" y2="12"></line><path d="M12 2.5a14.5 14.5 0 0 1 0 19 14.5 14.5 0 0 1 0-19z"></path></svg>';
  const CHECK_SVG =
    '<svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.7" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"></polyline></svg>';
  const PLUS_SVG =
    '<svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><line x1="12" y1="5" x2="12" y2="19"></line><line x1="5" y1="12" x2="19" y2="12"></line></svg>';

  let current = null;
  let allFolders = ['Bookmarks'];
  let selectedFolders = new Set(['Bookmarks']);
  let lastHeight = null;
  let openedAt = 0;

  function syncHeight() {
    requestAnimationFrame(() => {
      if (!form) return;
      const h = Math.ceil(form.getBoundingClientRect().height);
      if (h > 0 && h !== lastHeight) {
        lastHeight = h;
        void invoke('chrome_resize_bookmark_popover', { height: h }).catch(() => {});
      }
    });
  }

  function renderFavicon(url, favicon) {
    if (!faviconEl) return;
    faviconEl.innerHTML = GLOBE_SVG;
    const candidates = [];
    if (typeof favicon === 'string' && favicon.trim()) candidates.push(favicon.trim());
    try {
      const u = new URL(url);
      if (u.protocol === 'http:' || u.protocol === 'https:') {
        const fb = `${u.origin}/favicon.ico`;
        if (fb !== candidates[0]) candidates.push(fb);
      }
    } catch {}
    if (!candidates.length) return;

    const img = document.createElement('img');
    img.className = 'bm-pop-favicon-img';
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
        faviconEl.replaceChildren(img);
      } else {
        tryNext();
      }
    });
    img.addEventListener('error', tryNext);
    tryNext();
  }

  function renderFolderChips() {
    if (!chipsEl) return;
    chipsEl.replaceChildren();
    for (const f of allFolders) {
      const active = selectedFolders.has(f);
      const chip = document.createElement('button');
      chip.type = 'button';
      chip.className = `bm-pop-chip${active ? ' is-selected' : ''}`;
      chip.setAttribute('aria-pressed', String(active));
      chip.dataset.folder = f;
      if (active) {
        const ck = document.createElement('span');
        ck.className = 'bm-pop-chip-check';
        ck.setAttribute('aria-hidden', 'true');
        ck.innerHTML = CHECK_SVG;
        chip.appendChild(ck);
      }
      const lbl = document.createElement('span');
      lbl.textContent = f === 'Bookmarks' ? 'Bookmarks Bar' : f.replace(/\//g, ' / ');
      chip.appendChild(lbl);
      chip.addEventListener('click', () => {
        if (selectedFolders.has(f)) {
          selectedFolders.delete(f);
        } else {
          selectedFolders.add(f);
        }
        renderFolderChips();
      });
      chipsEl.appendChild(chip);
    }

    const addChip = document.createElement('button');
    addChip.type = 'button';
    addChip.className = 'bm-pop-chip bm-pop-chip-new';
    addChip.innerHTML = `${PLUS_SVG}<span>New</span>`;
    addChip.addEventListener('click', () => {
      if (newFolderRow) {
        newFolderRow.hidden = !newFolderRow.hidden;
        lastHeight = null;
        syncHeight();
        if (!newFolderRow.hidden) {
          setTimeout(() => newFolderInput?.focus(), 10);
        }
      }
    });
    chipsEl.appendChild(addChip);
    syncHeight();
  }

  function commitInlineNewFolder() {
    const raw = String(newFolderInput?.value || '')
      .trim()
      .split('/')
      .map(s => s.trim())
      .filter(Boolean)
      .join('/');
    if (!raw) {
      newFolderInput?.focus();
      return;
    }
    if (!allFolders.includes(raw)) {
      allFolders.push(raw);
    }
    selectedFolders.add(raw);
    if (newFolderInput) newFolderInput.value = '';
    if (newFolderRow) newFolderRow.hidden = true;
    lastHeight = null;
    renderFolderChips();
  }

  addFolderBtn?.addEventListener('click', commitInlineNewFolder);
  newFolderInput?.addEventListener('keydown', e => {
    if (e.key === 'Enter') {
      e.preventDefault();
      e.stopPropagation();
      commitInlineNewFolder();
    }
  });

  function renderData(payload) {
    if (!payload) return;
    current = payload;
    document.body.dataset.private = payload.isPrivate ? 'true' : 'false';
    if (titleEl) {
      titleEl.textContent = payload.justAdded ? 'Bookmark added' : 'Edit bookmark';
    }
    renderFavicon(payload.url || '', payload.favicon || '');

    if (nameInput) {
      nameInput.value = payload.title || '';
    }

    allFolders = Array.isArray(payload.folders) && payload.folders.length
      ? [...payload.folders]
      : ['Bookmarks'];
    const selList = Array.isArray(payload.selectedFolders) && payload.selectedFolders.length
      ? payload.selectedFolders
      : [payload.folder || 'Bookmarks'];
    selectedFolders = new Set(selList);
    for (const f of selList) {
      if (!allFolders.includes(f)) allFolders.push(f);
    }

    if (newFolderRow) newFolderRow.hidden = true;
    if (newFolderInput) newFolderInput.value = '';
    lastHeight = null;
    openedAt = Date.now();
    renderFolderChips();

    setTimeout(() => {
      nameInput?.focus();
      nameInput?.select();
    }, 10);
  }

  async function saveAndClose() {
    if (!current) {
      await invoke('chrome_hide_bookmark_popover').catch(() => {});
      return;
    }
    // If the user typed a new folder name and pressed Enter/Done directly, include it!
    if (newFolderRow && !newFolderRow.hidden && String(newFolderInput?.value || '').trim()) {
      commitInlineNewFolder();
    }
    const nextTitle = String(nameInput?.value || '').trim() || current.title || current.url;
    const foldersList = Array.from(selectedFolders);
    try {
      if (foldersList.length === 0) {
        await invoke('chrome_remove_bookmark', { idOrUrl: current.url });
      } else {
        await invoke('chrome_set_bookmark_folders', {
          url: current.url,
          title: nextTitle,
          favicon: current.favicon || null,
          folders: foldersList,
        });
      }
    } catch (err) {
      console.error(err);
    }
    await invoke('chrome_hide_bookmark_popover').catch(() => {});
  }

  form?.addEventListener('submit', e => {
    e.preventDefault();
    void saveAndClose();
  });

  removeBtn?.addEventListener('click', () => {
    const idOrUrl = current?.url || current?.id;
    if (!idOrUrl) {
      void invoke('chrome_hide_bookmark_popover').catch(() => {});
      return;
    }
    void invoke('chrome_remove_bookmark', { idOrUrl })
      .catch(err => console.error(err))
      .finally(() => {
        void invoke('chrome_hide_bookmark_popover').catch(() => {});
      });
  });

  window.addEventListener('keydown', e => {
    if (e.key === 'Escape') {
      e.preventDefault();
      void invoke('chrome_hide_bookmark_popover').catch(() => {});
    }
  });

  window.addEventListener('blur', () => {
    if (Date.now() - openedAt < 180) return;
    void invoke('chrome_hide_bookmark_popover').catch(() => {});
  });

  void listen('bookmark-popover-data', event => renderData(event.payload));
})();
