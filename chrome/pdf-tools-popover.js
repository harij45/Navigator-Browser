(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const docTitleEl = document.getElementById('pdfDocTitle');
  const docMetaEl = document.getElementById('pdfDocMeta');
  const pageInput = document.getElementById('pdfPageInput');
  const pageTotalEl = document.getElementById('pdfPageTotal');
  const prevPageBtn = document.getElementById('pdfPrevPageBtn');
  const nextPageBtn = document.getElementById('pdfNextPageBtn');
  const zoomOutBtn = document.getElementById('pdfZoomOutBtn');
  const zoomResetBtn = document.getElementById('pdfZoomResetBtn');
  const zoomInBtn = document.getElementById('pdfZoomInBtn');
  const rotateBtn = document.getElementById('pdfRotateBtn');
  const printBtn = document.getElementById('pdfPrintBtn');
  const saveBtn = document.getElementById('pdfSaveBtn');
  const toastEl = document.getElementById('pdfStatusToast');

  const tabBtns = Array.from(document.querySelectorAll('[data-pdf-tab]'));
  const paneOutline = document.getElementById('pdfPaneOutline');
  const panePages = document.getElementById('pdfPanePages');
  const paneMarkup = document.getElementById('pdfPaneMarkup');

  const outlineListEl = document.getElementById('pdfOutlineList');
  const thumbGridEl = document.getElementById('pdfThumbGrid');
  const loadMoreThumbsBtn = document.getElementById('pdfLoadMoreThumbsBtn');

  const searchInput = document.getElementById('pdfSearchInput');
  const searchBtn = document.getElementById('pdfSearchBtn');
  const searchResultsEl = document.getElementById('pdfSearchResults');
  const highlightInput = document.getElementById('pdfHighlightInput');
  const highlightBtn = document.getElementById('pdfHighlightBtn');
  const swatchesEl = document.getElementById('pdfColorSwatches');
  const noteInput = document.getElementById('pdfNoteInput');
  const addNoteBtn = document.getElementById('pdfAddNoteBtn');

  let pageCount = 1;
  let currentPage = 1;
  let selectedColor = 'yellow';
  let loadedThumbUpTo = 0;
  let activeTab = 'outline';
  let toastTimer = null;

  function showToast(msg, isErr = false) {
    if (!toastEl) return;
    clearTimeout(toastTimer);
    toastEl.textContent = msg;
    toastEl.className = `pdf-status-toast ${isErr ? 'is-err' : 'is-ok'}`;
    toastEl.hidden = false;
    toastTimer = setTimeout(() => {
      toastEl.hidden = true;
    }, 2400);
  }

  function setPage(p, navigate = true) {
    const clamped = Math.max(1, Math.min(pageCount || 1, Number(p) || 1));
    currentPage = clamped;
    if (pageInput) pageInput.value = String(clamped);
    if (navigate) {
      void invoke('chrome_pdf_go_to_page', { page: clamped }).catch(() => {});
    }
  }

  function renderOutlineNodes(nodes, container, depth = 0) {
    for (const node of nodes) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'pdf-outline-item';
      btn.style.paddingLeft = `${10 + Math.min(depth, 4) * 14}px`;

      const lbl = document.createElement('span');
      lbl.className = 'pdf-outline-label';
      lbl.textContent = node.title || `Page ${node.page}`;

      const pg = document.createElement('span');
      pg.className = 'pdf-outline-page';
      pg.textContent = String(node.page || 1);

      btn.append(lbl, pg);
      btn.addEventListener('click', () => setPage(node.page || 1, true));
      container.appendChild(btn);

      if (Array.isArray(node.children) && node.children.length > 0) {
        renderOutlineNodes(node.children, container, depth + 1);
      }
    }
  }

  async function loadSummary() {
    if (docMetaEl) docMetaEl.textContent = 'Inspecting PDF…';
    try {
      const info = await invoke('chrome_pdf_get_info');
      pageCount = Math.max(1, Number(info?.pageCount || 1));
      if (docTitleEl) docTitleEl.textContent = info?.title || 'PDF Document';
      const authorPart = info?.author ? ` · ${info.author}` : '';
      if (docMetaEl) {
        docMetaEl.textContent = `${pageCount} page${pageCount === 1 ? '' : 's'}${authorPart}`;
      }
      if (pageInput) {
        pageInput.max = String(pageCount);
        pageInput.value = String(Math.min(currentPage, pageCount));
      }
      if (pageTotalEl) pageTotalEl.textContent = `/ ${pageCount}`;

      if (outlineListEl) {
        outlineListEl.replaceChildren();
        const outline = Array.isArray(info?.outline) ? info.outline : [];
        if (outline.length === 0) {
          const empty = document.createElement('div');
          empty.className = 'pdf-empty-note';
          empty.textContent = 'This PDF has no table of contents. Use Pages or Search & Markup above.';
          outlineListEl.appendChild(empty);
        } else {
          renderOutlineNodes(outline, outlineListEl, 0);
        }
      }

      loadedThumbUpTo = 0;
      if (thumbGridEl) thumbGridEl.replaceChildren();
      if (activeTab === 'pages') {
        void loadMoreThumbnails();
      }
    } catch (err) {
      if (docMetaEl) docMetaEl.textContent = String(err || 'Could not inspect PDF');
    }
  }

  async function loadMoreThumbnails() {
    if (!thumbGridEl) return;
    if (loadedThumbUpTo >= pageCount) {
      if (loadMoreThumbsBtn) loadMoreThumbsBtn.hidden = true;
      return;
    }
    const start = loadedThumbUpTo + 1;
    if (loadMoreThumbsBtn) {
      loadMoreThumbsBtn.hidden = false;
      loadMoreThumbsBtn.textContent = 'Loading thumbnails…';
      loadMoreThumbsBtn.disabled = true;
    }
    try {
      const thumbs = await invoke('chrome_pdf_get_thumbnails', {
        startPage: start,
        maxPages: 12,
      });
      const list = Array.isArray(thumbs) ? thumbs : [];
      for (const item of list) {
        const page = Number(item.page || 1);
        const card = document.createElement('button');
        card.type = 'button';
        card.className = 'pdf-thumb-card';
        const img = document.createElement('img');
        img.src = item.dataUrl;
        img.alt = `Page ${page}`;
        const cap = document.createElement('span');
        cap.className = 'pdf-thumb-cap';
        cap.textContent = String(page);
        card.append(img, cap);
        card.addEventListener('click', () => setPage(page, true));
        thumbGridEl.appendChild(card);
        loadedThumbUpTo = Math.max(loadedThumbUpTo, page);
      }
    } catch (err) {
      showToast(String(err), true);
    } finally {
      if (loadMoreThumbsBtn) {
        loadMoreThumbsBtn.disabled = false;
        loadMoreThumbsBtn.textContent = `Load more (${loadedThumbUpTo}/${pageCount})`;
        loadMoreThumbsBtn.hidden = loadedThumbUpTo >= pageCount;
      }
    }
  }

  function switchTab(next) {
    activeTab = next;
    for (const btn of tabBtns) {
      const on = btn.dataset.pdfTab === next;
      btn.classList.toggle('is-active', on);
      btn.setAttribute('aria-selected', String(on));
    }
    if (paneOutline) paneOutline.hidden = next !== 'outline';
    if (panePages) panePages.hidden = next !== 'pages';
    if (paneMarkup) paneMarkup.hidden = next !== 'markup';
    if (next === 'pages' && loadedThumbUpTo === 0) {
      void loadMoreThumbnails();
    }
    if (next === 'markup') {
      searchInput?.focus();
    }
  }

  for (const btn of tabBtns) {
    btn.addEventListener('click', () => switchTab(btn.dataset.pdfTab));
  }

  prevPageBtn?.addEventListener('click', () => setPage(currentPage - 1, true));
  nextPageBtn?.addEventListener('click', () => setPage(currentPage + 1, true));
  pageInput?.addEventListener('change', () => setPage(pageInput.value, true));
  pageInput?.addEventListener('keydown', e => {
    if (e.key === 'Enter') {
      e.preventDefault();
      setPage(pageInput.value, true);
    }
  });

  zoomOutBtn?.addEventListener('click', () => {
    void invoke('chrome_zoom_step', { delta: -1 }).catch(() => {});
  });
  zoomInBtn?.addEventListener('click', () => {
    void invoke('chrome_zoom_step', { delta: 1 }).catch(() => {});
  });
  zoomResetBtn?.addEventListener('click', () => {
    void invoke('chrome_reset_tab_zoom').catch(() => {});
  });

  rotateBtn?.addEventListener('click', () => {
    void invoke('chrome_pdf_rotate', { page: null, deltaDeg: 90 })
      .then(() => {
        showToast('Rotated PDF 90° clockwise');
        loadedThumbUpTo = 0;
        if (thumbGridEl) thumbGridEl.replaceChildren();
        if (activeTab === 'pages') void loadMoreThumbnails();
      })
      .catch(err => showToast(String(err), true));
  });

  printBtn?.addEventListener('click', () => {
    void invoke('chrome_print_active_tab').catch(err => showToast(String(err), true));
  });

  saveBtn?.addEventListener('click', () => {
    void invoke('chrome_pdf_save_copy')
      .then(res => {
        if (res && !res.canceled) showToast('Saved PDF copy');
      })
      .catch(err => showToast(String(err), true));
  });

  loadMoreThumbsBtn?.addEventListener('click', () => void loadMoreThumbnails());

  async function runSearch() {
    const q = String(searchInput?.value || '').trim();
    if (!searchResultsEl) return;
    searchResultsEl.replaceChildren();
    if (!q) return;
    if (highlightInput && !highlightInput.value.trim()) {
      highlightInput.value = q;
    }
    try {
      const matches = await invoke('chrome_pdf_search', { query: q });
      const list = Array.isArray(matches) ? matches : [];
      if (list.length === 0) {
        const empty = document.createElement('div');
        empty.className = 'pdf-empty-note';
        empty.textContent = 'No matches found.';
        searchResultsEl.appendChild(empty);
        return;
      }
      for (const m of list) {
        const row = document.createElement('button');
        row.type = 'button';
        row.className = 'pdf-search-row';
        const badge = document.createElement('span');
        badge.className = 'pdf-search-page';
        badge.textContent = `p.${m.page}`;
        const txt = document.createElement('span');
        txt.className = 'pdf-search-snippet';
        txt.textContent = m.snippet || q;
        row.append(badge, txt);
        row.addEventListener('click', () => setPage(m.page, true));
        searchResultsEl.appendChild(row);
      }
    } catch (err) {
      showToast(String(err), true);
    }
  }

  searchBtn?.addEventListener('click', () => void runSearch());
  searchInput?.addEventListener('keydown', e => {
    if (e.key === 'Enter') {
      e.preventDefault();
      void runSearch();
    }
  });

  swatchesEl?.addEventListener('click', e => {
    const sw = e.target?.closest?.('[data-color]');
    if (!sw) return;
    selectedColor = sw.dataset.color || 'yellow';
    for (const s of swatchesEl.querySelectorAll('[data-color]')) {
      s.classList.toggle('is-active', s === sw);
    }
  });

  highlightBtn?.addEventListener('click', () => {
    const phrase = String(highlightInput?.value || searchInput?.value || '').trim();
    if (!phrase) {
      showToast('Enter text to highlight', true);
      return;
    }
    void invoke('chrome_pdf_highlight_text', {
      phrase,
      color: selectedColor,
      page: null,
    })
      .then(res => {
        const n = Number(res?.count || 0);
        if (n > 0) {
          showToast(`Highlighted ${n} match${n === 1 ? '' : 'es'}`);
        } else {
          showToast('No matching text found to highlight', true);
        }
      })
      .catch(err => showToast(String(err), true));
  });

  addNoteBtn?.addEventListener('click', () => {
    const text = String(noteInput?.value || '').trim();
    if (!text) {
      showToast('Enter note text', true);
      return;
    }
    void invoke('chrome_pdf_add_note', {
      page: currentPage,
      text,
    })
      .then(() => {
        if (noteInput) noteInput.value = '';
        showToast(`Added note to page ${currentPage}`);
      })
      .catch(err => showToast(String(err), true));
  });

  window.addEventListener('keydown', e => {
    if (e.key === 'Escape') {
      e.preventDefault();
      void invoke('chrome_hide_pdf_tools_popover').catch(() => {});
    }
  });

  void listen('pdf-tools-refresh', () => {
    currentPage = 1;
    void loadSummary();
  });

  void loadSummary();
})();
