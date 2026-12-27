(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const sidebarBtn = document.getElementById('pdfBarSidebarBtn');
  const titleEl = document.getElementById('pdfBarTitle');
  const toastEl = document.getElementById('pdfBarToast');
  const prevBtn = document.getElementById('pdfBarPrevBtn');
  const nextBtn = document.getElementById('pdfBarNextBtn');
  const pageInput = document.getElementById('pdfBarPageInput');
  const pageTotalEl = document.getElementById('pdfBarPageTotal');
  const zoomOutBtn = document.getElementById('pdfBarZoomOutBtn');
  const zoomMenuBtn = document.getElementById('pdfBarZoomMenuBtn');
  const zoomLabelEl = document.getElementById('pdfBarZoomLabel');
  const zoomInBtn = document.getElementById('pdfBarZoomInBtn');
  const rotateBtn = document.getElementById('pdfBarRotateBtn');

  const searchBox = document.getElementById('pdfSearchBox');
  const searchInput = document.getElementById('pdfSearchInput');
  const searchCountEl = document.getElementById('pdfSearchCount');
  const searchPrevBtn = document.getElementById('pdfSearchPrevBtn');
  const searchNextBtn = document.getElementById('pdfSearchNextBtn');
  const searchCloseBtn = document.getElementById('pdfSearchCloseBtn');
  const searchBtn = document.getElementById('pdfBarSearchBtn');

  const editBtn = document.getElementById('pdfBarEditBtn');
  const editBar = document.getElementById('pdfEditBar');
  const editToolBtns = Array.from(document.querySelectorAll('[data-edit-tool]'));
  const optHighlight = document.getElementById('pdfEditOptHighlight');
  const optDraw = document.getElementById('pdfEditOptDraw');
  const optNote = document.getElementById('pdfEditOptNote');

  const hlSwatches = document.getElementById('pdfHighlightSwatches');
  const hlPhraseInput = document.getElementById('pdfHighlightPhrase');
  const applyHlBtn = document.getElementById('pdfApplyHighlightBtn');
  const clearHlBtn = document.getElementById('pdfClearHighlightBtn');

  const drawSwatches = document.getElementById('pdfDrawSwatches');
  const drawWidths = document.getElementById('pdfDrawWidths');

  const noteInput = document.getElementById('pdfNoteInput');
  const addNoteBtn = document.getElementById('pdfAddNoteBtn');

  const undoBtn = document.getElementById('pdfBarUndoBtn');
  const redoBtn = document.getElementById('pdfBarRedoBtn');
  const printBtn = document.getElementById('pdfBarPrintBtn');
  const saveBtn = document.getElementById('pdfBarSaveBtn');

  let pageCount = 1;
  let currentPage = 1;
  let currentZoom = 1.0;
  let zoomMode = 'fit-width';
  let isEditing = false;
  let activeEditTool = 'highlight';
  let hlColor = 'yellow';
  let drawColor = 'red';
  let drawWidth = 3.0;
  let isTypingPage = false;
  let searchOpen = false;
  let searchDebounce = null;
  let toastTimer = null;

  function showToast(msg, isErr = false) {
    if (!toastEl) return;
    clearTimeout(toastTimer);
    toastEl.textContent = msg;
    toastEl.className = `pdf-bar-toast ${isErr ? 'is-err' : ''}`;
    toastEl.hidden = false;
    toastTimer = setTimeout(() => {
      toastEl.hidden = true;
    }, 2200);
  }

  function updateUndoRedo(canUndo, canRedo) {
    if (undoBtn && typeof canUndo === 'boolean') undoBtn.disabled = !canUndo;
    if (redoBtn && typeof canRedo === 'boolean') redoBtn.disabled = !canRedo;
  }

  function updatePageUi(p, total) {
    if (typeof total === 'number' && total >= 1) {
      pageCount = total;
      if (pageTotalEl) pageTotalEl.textContent = `/ ${pageCount}`;
    }
    const clamped = Math.max(1, Math.min(pageCount || 1, Number(p) || 1));
    currentPage = clamped;
    // Never overwrite the page input while the user is typing in it
    if (pageInput && !isTypingPage && document.activeElement !== pageInput) {
      pageInput.value = String(clamped);
    }
    if (prevBtn) prevBtn.disabled = clamped <= 1;
    if (nextBtn) nextBtn.disabled = clamped >= pageCount;
  }

  function goToPage(p) {
    const parsed = parseInt(String(p).trim(), 10);
    if (!Number.isFinite(parsed)) {
      if (pageInput) pageInput.value = String(currentPage);
      return;
    }
    const clamped = Math.max(1, Math.min(pageCount || 1, parsed));
    currentPage = clamped;
    if (pageInput) pageInput.value = String(clamped);
    if (prevBtn) prevBtn.disabled = clamped <= 1;
    if (nextBtn) nextBtn.disabled = clamped >= pageCount;
    void invoke('chrome_pdf_go_to_page', { page: clamped, totalPages: pageCount }).catch(() => {});
  }

  function updateZoomUi(zoom, mode) {
    if (typeof zoom === 'number' && Number.isFinite(zoom) && zoom > 0.1) {
      currentZoom = zoom;
    }
    if (typeof mode === 'string' && mode) {
      zoomMode = mode;
    }
    if (zoomLabelEl) {
      const pct = Math.round(currentZoom * 100);
      zoomLabelEl.textContent = `${pct}%`;
    }
  }

  function syncDrawMode() {
    const enabled = isEditing && activeEditTool === 'draw';
    void invoke('chrome_pdf_set_draw_mode', {
      enabled,
      color: drawColor,
      width: drawWidth,
    }).catch(() => {});
  }

  function applyEditToolUi(tool) {
    activeEditTool = tool;
    for (const btn of editToolBtns) {
      btn.classList.toggle('is-active', btn.dataset.editTool === tool);
    }
    if (optHighlight) optHighlight.hidden = tool !== 'highlight';
    if (optDraw) optDraw.hidden = tool !== 'draw';
    if (optNote) optNote.hidden = tool !== 'note';
    syncDrawMode();
  }

  function applyEditingUi(next) {
    isEditing = Boolean(next);
    if (editBtn) {
      editBtn.classList.toggle('is-active', isEditing);
      editBtn.setAttribute('aria-pressed', String(isEditing));
    }
    if (editBar) editBar.hidden = !isEditing;
    syncDrawMode();
  }

  function setSearchOpen(open) {
    searchOpen = Boolean(open);
    if (searchBox) searchBox.hidden = !searchOpen;
    if (searchBtn) {
      searchBtn.classList.toggle('is-active', searchOpen);
      searchBtn.setAttribute('aria-pressed', String(searchOpen));
    }
    if (searchOpen) {
      setTimeout(() => {
        searchInput?.focus();
        searchInput?.select();
      }, 10);
    } else {
      if (searchInput) searchInput.value = '';
      updateSearchCount(0, 0, '');
      void invoke('chrome_pdf_find', { query: '' }).catch(() => {});
    }
  }

  function updateSearchCount(activeIndex, total, query) {
    if (searchCountEl) {
      if (!query) {
        searchCountEl.textContent = '';
        searchCountEl.classList.remove('is-empty');
      } else {
        searchCountEl.textContent = `${activeIndex} / ${total}`;
        searchCountEl.classList.toggle('is-empty', total === 0);
      }
    }
    if (searchPrevBtn) searchPrevBtn.disabled = total === 0;
    if (searchNextBtn) searchNextBtn.disabled = total === 0;
  }

  async function runSearch(query) {
    const q = String(query || '').trim();
    if (!q) {
      updateSearchCount(0, 0, '');
      void invoke('chrome_pdf_find', { query: '' }).catch(() => {});
      return;
    }
    try {
      const res = await invoke('chrome_pdf_find', { query: q });
      const total = Number(res?.total || 0);
      const activeIndex = Number(res?.activeIndex || 0);
      updateSearchCount(activeIndex, total, q);
      if (typeof res?.page === 'number') {
        updatePageUi(res.page);
      }
    } catch {
      updateSearchCount(0, 0, q);
    }
  }

  async function stepSearch(delta) {
    const q = String(searchInput?.value || '').trim();
    if (!q) return;
    try {
      const res = await invoke('chrome_pdf_find_step', { delta });
      const total = Number(res?.total || 0);
      const activeIndex = Number(res?.activeIndex || 0);
      updateSearchCount(activeIndex, total, q);
      if (typeof res?.page === 'number') {
        updatePageUi(res.page);
      }
    } catch {}
  }

  async function refreshSummary() {
    try {
      const info = await invoke('chrome_pdf_get_info');
      pageCount = Math.max(1, Number(info?.pageCount || 1));
      const cleanTitle = String(info?.title || '').trim();
      if (titleEl) {
        if (cleanTitle && cleanTitle !== 'PDF Document' && !/_v\d+\.pdf$/i.test(cleanTitle)) {
          titleEl.textContent = cleanTitle;
          titleEl.title = info?.author ? `${cleanTitle} — ${info.author}` : cleanTitle;
          titleEl.hidden = false;
        } else {
          titleEl.hidden = true;
        }
      }
      if (pageTotalEl) pageTotalEl.textContent = `/ ${pageCount}`;
      updateUndoRedo(Boolean(info?.canUndo), Boolean(info?.canRedo));
      updatePageUi(Math.min(currentPage, pageCount), pageCount);
    } catch {
      if (titleEl) titleEl.hidden = true;
    }
  }

  // Toolbar controls
  sidebarBtn?.addEventListener('click', () => {
    void invoke('chrome_toggle_pdf_sidebar', { section: null }).catch(() => {});
  });

  prevBtn?.addEventListener('click', () => goToPage(currentPage - 1));
  nextBtn?.addEventListener('click', () => goToPage(currentPage + 1));

  pageInput?.addEventListener('focus', () => {
    isTypingPage = true;
    pageInput.select();
  });
  pageInput?.addEventListener('blur', () => {
    const wasTyping = isTypingPage;
    isTypingPage = false;
    if (wasTyping) {
      const val = parseInt(String(pageInput.value || '').trim(), 10);
      if (Number.isFinite(val) && val !== currentPage) {
        goToPage(val);
      } else {
        pageInput.value = String(currentPage);
      }
    }
  });
  pageInput?.addEventListener('keydown', e => {
    if (e.key === 'Enter') {
      e.preventDefault();
      isTypingPage = false;
      goToPage(pageInput.value);
      pageInput.blur();
    } else if (e.key === 'Escape') {
      e.preventDefault();
      isTypingPage = false;
      pageInput.value = String(currentPage);
      pageInput.blur();
    }
  });

  zoomOutBtn?.addEventListener('click', () => {
    void invoke('chrome_zoom_step', { delta: -1 }).catch(() => {});
  });
  zoomInBtn?.addEventListener('click', () => {
    void invoke('chrome_zoom_step', { delta: 1 }).catch(() => {});
  });
  zoomMenuBtn?.addEventListener('click', () => {
    void invoke('chrome_pdf_show_zoom_menu', {
      currentMode: zoomMode,
      currentZoom,
    }).catch(() => {});
  });

  rotateBtn?.addEventListener('click', () => {
    void invoke('chrome_pdf_rotate', { page: null, deltaDeg: 90 })
      .then(res => {
        updateUndoRedo(res?.canUndo, res?.canRedo);
        showToast('Rotated 90°');
      })
      .catch(err => showToast(String(err), true));
  });

  searchBtn?.addEventListener('click', () => setSearchOpen(!searchOpen));
  searchCloseBtn?.addEventListener('click', () => setSearchOpen(false));
  searchPrevBtn?.addEventListener('click', () => void stepSearch(-1));
  searchNextBtn?.addEventListener('click', () => void stepSearch(1));
  searchInput?.addEventListener('input', () => {
    clearTimeout(searchDebounce);
    searchDebounce = setTimeout(() => void runSearch(searchInput.value), 120);
  });
  searchInput?.addEventListener('keydown', e => {
    if (e.key === 'Enter') {
      e.preventDefault();
      void stepSearch(e.shiftKey ? -1 : 1);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      setSearchOpen(false);
    }
  });

  editBtn?.addEventListener('click', () => {
    const next = !isEditing;
    applyEditingUi(next);
    void invoke('chrome_pdf_set_editing', { editing: next }).catch(() => {});
  });

  for (const btn of editToolBtns) {
    btn.addEventListener('click', () => applyEditToolUi(btn.dataset.editTool));
  }

  hlSwatches?.addEventListener('click', e => {
    const sw = e.target?.closest?.('[data-hl-color]');
    if (!sw) return;
    hlColor = sw.dataset.hlColor || 'yellow';
    for (const s of hlSwatches.querySelectorAll('[data-hl-color]')) {
      s.classList.toggle('is-active', s === sw);
    }
  });

  applyHlBtn?.addEventListener('click', async () => {
    const phrase = String(hlPhraseInput?.value || '').trim();
    try {
      // First try highlighting directly selected text in PDFView if no phrase was typed
      if (!phrase) {
        const selRes = await invoke('chrome_pdf_highlight_selection', { color: hlColor });
        const selCount = Number(selRes?.count || 0);
        if (selCount > 0) {
          updateUndoRedo(selRes?.canUndo, selRes?.canRedo);
          showToast('Highlighted selection');
          return;
        }
        showToast('Select text in PDF or enter a phrase', true);
        return;
      }
      const res = await invoke('chrome_pdf_highlight_text', {
        phrase,
        color: hlColor,
        page: null,
      });
      updateUndoRedo(res?.canUndo, res?.canRedo);
      const n = Number(res?.count || 0);
      if (n > 0) {
        showToast(`Highlighted ${n} match${n === 1 ? '' : 'es'}`);
      } else {
        showToast('No matching text found', true);
      }
    } catch (err) {
      showToast(String(err), true);
    }
  });

  hlPhraseInput?.addEventListener('keydown', e => {
    if (e.key === 'Enter') {
      e.preventDefault();
      applyHlBtn?.click();
    }
  });

  clearHlBtn?.addEventListener('click', () => {
    const phrase = String(hlPhraseInput?.value || '').trim();
    void invoke('chrome_pdf_remove_highlight', {
      phrase: phrase || null,
      page: phrase ? null : currentPage,
    })
      .then(res => {
        updateUndoRedo(res?.canUndo, res?.canRedo);
        const n = Number(res?.removed || 0);
        if (n > 0) {
          showToast(`Removed ${n} highlight${n === 1 ? '' : 's'}`);
        } else {
          showToast(
            phrase ? 'No matching highlight to clear' : `No highlights on page ${currentPage}`,
            true
          );
        }
      })
      .catch(err => showToast(String(err), true));
  });

  drawSwatches?.addEventListener('click', e => {
    const sw = e.target?.closest?.('[data-draw-color]');
    if (!sw) return;
    drawColor = sw.dataset.drawColor || 'red';
    for (const s of drawSwatches.querySelectorAll('[data-draw-color]')) {
      s.classList.toggle('is-active', s === sw);
    }
    syncDrawMode();
  });

  drawWidths?.addEventListener('click', e => {
    const btn = e.target?.closest?.('[data-stroke-w]');
    if (!btn) return;
    drawWidth = Number(btn.dataset.strokeW || 3.0);
    for (const b of drawWidths.querySelectorAll('[data-stroke-w]')) {
      b.classList.toggle('is-active', b === btn);
    }
    syncDrawMode();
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
      .then(res => {
        updateUndoRedo(res?.canUndo, res?.canRedo);
        if (noteInput) noteInput.value = '';
        showToast(`Added note to page ${currentPage}`);
      })
      .catch(err => showToast(String(err), true));
  });

  noteInput?.addEventListener('keydown', e => {
    if (e.key === 'Enter') {
      e.preventDefault();
      addNoteBtn?.click();
    }
  });

  undoBtn?.addEventListener('click', () => {
    void invoke('chrome_pdf_undo')
      .then(res => {
        updateUndoRedo(res?.canUndo, res?.canRedo);
        if (res?.ok) showToast('Undid last edit');
      })
      .catch(err => showToast(String(err), true));
  });

  redoBtn?.addEventListener('click', () => {
    void invoke('chrome_pdf_redo')
      .then(res => {
        updateUndoRedo(res?.canUndo, res?.canRedo);
        if (res?.ok) showToast('Redid edit');
      })
      .catch(err => showToast(String(err), true));
  });

  printBtn?.addEventListener('click', () => {
    void invoke('chrome_pdf_print').catch(err => showToast(String(err), true));
  });

  saveBtn?.addEventListener('click', () => {
    void invoke('chrome_pdf_save_copy')
      .then(res => {
        if (res && !res.canceled) showToast('Saved copy');
      })
      .catch(err => showToast(String(err), true));
  });

  // Keyboard shortcuts when focus is inside the toolbar
  window.addEventListener('keydown', e => {
    const inInput = document.activeElement?.tagName === 'INPUT';
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      setSearchOpen(true);
    } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'p') {
      e.preventDefault();
      void invoke('chrome_pdf_print').catch(() => {});
    } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 's') {
      e.preventDefault();
      saveBtn?.click();
    } else if ((e.metaKey || e.ctrlKey) && (e.key === '=' || e.key === '+')) {
      e.preventDefault();
      void invoke('chrome_zoom_step', { delta: 1 }).catch(() => {});
    } else if ((e.metaKey || e.ctrlKey) && e.key === '-') {
      e.preventDefault();
      void invoke('chrome_zoom_step', { delta: -1 }).catch(() => {});
    } else if ((e.metaKey || e.ctrlKey) && e.key === '0') {
      e.preventDefault();
      void invoke('chrome_pdf_set_zoom', { mode: 'actual', scale: 1.0 }).catch(() => {});
    } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'z' && isEditing && !inInput) {
      e.preventDefault();
      if (e.shiftKey) {
        if (redoBtn && !redoBtn.disabled) redoBtn.click();
      } else {
        if (undoBtn && !undoBtn.disabled) undoBtn.click();
      }
    } else if (!inInput && (e.key === 'ArrowLeft' || e.key === 'PageUp')) {
      e.preventDefault();
      goToPage(currentPage - 1);
    } else if (!inInput && (e.key === 'ArrowRight' || e.key === 'PageDown')) {
      e.preventDefault();
      goToPage(currentPage + 1);
    } else if (e.key === 'Escape' && !inInput) {
      if (searchOpen) {
        setSearchOpen(false);
      } else if (isEditing) {
        applyEditingUi(false);
        void invoke('chrome_pdf_set_editing', { editing: false }).catch(() => {});
      }
    }
  });

  // Live state events pushed directly from PDFKit observers (PDFViewPageChanged, ScaleChanged,
  // scroll clip-view bounds, frame resize, rotate, and jumps)
  void listen('pdf-viewer-state', event => {
    const p = event.payload || {};
    if (typeof p.page === 'number') {
      updatePageUi(p.page, p.pageCount);
    }
    if (typeof p.zoom === 'number' || typeof p.zoomMode === 'string') {
      updateZoomUi(p.zoom, p.zoomMode);
    }
  });

  void listen('pdf-viewer-sync', event => {
    const p = event.payload || {};
    if (typeof p.isPrivate === 'boolean') {
      document.body.dataset.private = p.isPrivate ? 'true' : 'false';
    }
    if (typeof p.sidebarOpen === 'boolean' && sidebarBtn) {
      sidebarBtn.classList.toggle('is-active', p.sidebarOpen);
      sidebarBtn.setAttribute('aria-pressed', String(p.sidebarOpen));
    }
    if (typeof p.editing === 'boolean') {
      applyEditingUi(p.editing);
    }
    if (typeof p.zoom === 'number' || typeof p.zoomMode === 'string') {
      updateZoomUi(p.zoom, p.zoomMode);
    }
    if (typeof p.canUndo === 'boolean' || typeof p.canRedo === 'boolean') {
      updateUndoRedo(p.canUndo, p.canRedo);
    }
    if (typeof p.page === 'number') {
      updatePageUi(p.page);
    }
    if (p.reloadInfo) {
      void refreshSummary();
    }
  });

  void listen('pdf-viewer-page', event => {
    if (typeof event.payload?.page === 'number') {
      updatePageUi(event.payload.page);
    }
  });

  void listen('pdf-viewer-open-search', () => setSearchOpen(true));

  void listen('pdf-viewer-toast', event => {
    if (event.payload?.msg) {
      showToast(String(event.payload.msg), Boolean(event.payload?.isErr));
    }
  });

  void listen('pdf-viewer-shortcut', event => {
    const action = event.payload?.action;
    if (action === 'undo' && isEditing && undoBtn && !undoBtn.disabled) {
      undoBtn.click();
    } else if (action === 'redo' && isEditing && redoBtn && !redoBtn.disabled) {
      redoBtn.click();
    }
  });

  applyEditToolUi('highlight');
  void refreshSummary();
})();
