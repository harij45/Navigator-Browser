(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const closeBtn = document.getElementById('pdfSideCloseBtn');
  const tabBtns = Array.from(document.querySelectorAll('[data-pdf-tab]'));
  const panePages = document.getElementById('pdfPanePages');
  const paneOutline = document.getElementById('pdfPaneOutline');
  const thumbGridEl = document.getElementById('pdfThumbGrid');
  const loadMoreThumbsBtn = document.getElementById('pdfLoadMoreThumbsBtn');
  const outlineListEl = document.getElementById('pdfOutlineList');

  let pageCount = 1;
  let currentPage = 1;
  let loadedThumbUpTo = 0;
  let loadingThumbs = false;
  let activeTab = 'pages';
  let outlineEntries = [];

  function highlightActiveThumb(p, scrollIntoView = false) {
    if (!thumbGridEl) return;
    let activeCard = null;
    for (const card of thumbGridEl.querySelectorAll('.pdf-thumb-card')) {
      const isAct = Number(card.dataset.page) === p;
      card.classList.toggle('is-active', isAct);
      if (isAct) activeCard = card;
    }
    if (scrollIntoView && activeCard) {
      activeCard.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
    }
  }

  function highlightActiveOutline(p) {
    if (!outlineEntries.length) return;
    let matchedBtn = null;
    for (const entry of outlineEntries) {
      if (entry.page <= p) {
        matchedBtn = entry.el;
      }
      entry.el.classList.remove('is-active');
    }
    if (matchedBtn) {
      matchedBtn.classList.add('is-active');
    }
  }

  function setActivePage(p, scrollThumb = true) {
    const clamped = Math.max(1, Math.min(pageCount || 1, Number(p) || 1));
    currentPage = clamped;
    highlightActiveThumb(clamped, scrollThumb);
    highlightActiveOutline(clamped);
    // If the user jumped past loaded thumbnails (e.g. page 40 in a 100+ page PDF), load up to it
    if (activeTab === 'pages' && clamped > loadedThumbUpTo && loadedThumbUpTo < pageCount) {
      void ensureThumbsLoadedUpTo(clamped);
    }
  }

  function goToPage(p) {
    const clamped = Math.max(1, Math.min(pageCount || 1, Number(p) || 1));
    setActivePage(clamped, false);
    void invoke('chrome_pdf_go_to_page', { page: clamped, totalPages: pageCount }).catch(() => {});
  }

  function renderOutlineNodes(nodes, container, depth = 0) {
    for (const node of nodes) {
      const pgNum = Math.max(1, Number(node.page || 1));
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'pdf-outline-item';
      btn.style.paddingLeft = `${8 + Math.min(depth, 4) * 14}px`;
      btn.title = `${node.title || `Page ${pgNum}`} (Page ${pgNum})`;

      const lbl = document.createElement('span');
      lbl.className = 'pdf-outline-label';
      lbl.textContent = node.title || `Page ${pgNum}`;

      const pg = document.createElement('span');
      pg.className = 'pdf-outline-page';
      pg.textContent = String(pgNum);

      btn.append(lbl, pg);
      btn.addEventListener('click', () => goToPage(pgNum));
      container.appendChild(btn);
      outlineEntries.push({ page: pgNum, el: btn });

      if (Array.isArray(node.children) && node.children.length > 0) {
        renderOutlineNodes(node.children, container, depth + 1);
      }
    }
  }

  async function loadMoreThumbnails(batchSize = 16) {
    if (!thumbGridEl || loadingThumbs) return;
    if (loadedThumbUpTo >= pageCount) {
      if (loadMoreThumbsBtn) loadMoreThumbsBtn.hidden = true;
      return;
    }
    loadingThumbs = true;
    const start = loadedThumbUpTo + 1;
    if (loadMoreThumbsBtn) {
      loadMoreThumbsBtn.hidden = false;
      loadMoreThumbsBtn.textContent = 'Loading…';
      loadMoreThumbsBtn.disabled = true;
    }
    try {
      const thumbs = await invoke('chrome_pdf_get_thumbnails', {
        startPage: start,
        maxPages: Math.min(batchSize, 24),
      });
      const list = Array.isArray(thumbs) ? thumbs : [];
      for (const item of list) {
        const page = Number(item.page || 1);
        if (page <= loadedThumbUpTo) continue;
        const card = document.createElement('button');
        card.type = 'button';
        card.className = `pdf-thumb-card${page === currentPage ? ' is-active' : ''}`;
        card.dataset.page = String(page);
        card.title = `Go to page ${page}`;
        const img = document.createElement('img');
        img.src = item.dataUrl;
        img.alt = `Page ${page}`;
        const cap = document.createElement('span');
        cap.className = 'pdf-thumb-cap';
        cap.textContent = String(page);
        card.append(img, cap);
        card.addEventListener('click', () => goToPage(page));
        thumbGridEl.appendChild(card);
        loadedThumbUpTo = Math.max(loadedThumbUpTo, page);
      }
    } catch {
      // Ignore transient errors while document reloads
    } finally {
      loadingThumbs = false;
      if (loadMoreThumbsBtn) {
        loadMoreThumbsBtn.disabled = false;
        loadMoreThumbsBtn.textContent = `Load more (${loadedThumbUpTo}/${pageCount})`;
        loadMoreThumbsBtn.hidden = loadedThumbUpTo >= pageCount;
      }
    }
  }

  async function ensureThumbsLoadedUpTo(targetPage) {
    const cap = Math.min(pageCount, Math.max(targetPage + 4, loadedThumbUpTo));
    let safety = 0;
    while (loadedThumbUpTo < cap && safety < 12) {
      safety += 1;
      const before = loadedThumbUpTo;
      await loadMoreThumbnails(24);
      if (loadedThumbUpTo === before) break;
    }
    highlightActiveThumb(currentPage, true);
  }

  async function refreshSummary() {
    try {
      const info = await invoke('chrome_pdf_get_info');
      pageCount = Math.max(1, Number(info?.pageCount || 1));

      if (outlineListEl) {
        outlineListEl.replaceChildren();
        outlineEntries = [];
        const outline = Array.isArray(info?.outline) ? info.outline : [];
        if (outline.length === 0) {
          const empty = document.createElement('div');
          empty.className = 'pdf-empty-note';
          empty.textContent = 'No table of contents in this document.';
          outlineListEl.appendChild(empty);
        } else {
          renderOutlineNodes(outline, outlineListEl, 0);
          highlightActiveOutline(currentPage);
        }
      }

      loadedThumbUpTo = 0;
      if (thumbGridEl) thumbGridEl.replaceChildren();
      if (activeTab === 'pages') {
        await ensureThumbsLoadedUpTo(Math.max(currentPage, 12));
      }
    } catch {}
  }

  function switchTab(next) {
    const normalized = next === 'outline' ? 'outline' : 'pages';
    activeTab = normalized;
    for (const btn of tabBtns) {
      const on = btn.dataset.pdfTab === normalized;
      btn.classList.toggle('is-active', on);
      btn.setAttribute('aria-selected', String(on));
    }
    if (panePages) panePages.hidden = normalized !== 'pages';
    if (paneOutline) paneOutline.hidden = normalized !== 'outline';
    if (normalized === 'pages' && loadedThumbUpTo === 0) {
      void ensureThumbsLoadedUpTo(Math.max(currentPage, 12));
    }
  }

  for (const btn of tabBtns) {
    btn.addEventListener('click', () => switchTab(btn.dataset.pdfTab));
  }

  closeBtn?.addEventListener('click', () => {
    void invoke('chrome_close_pdf_sidebar').catch(() => {});
  });

  loadMoreThumbsBtn?.addEventListener('click', () => void loadMoreThumbnails(24));

  // Auto-load additional thumbnails smoothly as the user scrolls near the bottom of the sidebar
  panePages?.addEventListener('scroll', () => {
    if (loadingThumbs || loadedThumbUpTo >= pageCount) return;
    const remaining = panePages.scrollHeight - (panePages.scrollTop + panePages.clientHeight);
    if (remaining < 180) {
      void loadMoreThumbnails(20);
    }
  }, { passive: true });

  window.addEventListener('keydown', e => {
    if (e.key === 'Escape') {
      e.preventDefault();
      void invoke('chrome_close_pdf_sidebar').catch(() => {});
    } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      void invoke('chrome_open_find_bar').catch(() => {});
    } else if (e.key === 'ArrowLeft' || e.key === 'PageUp') {
      e.preventDefault();
      goToPage(currentPage - 1);
    } else if (e.key === 'ArrowRight' || e.key === 'PageDown') {
      e.preventDefault();
      goToPage(currentPage + 1);
    }
  });

  void listen('pdf-viewer-state', event => {
    const p = event.payload || {};
    if (typeof p.pageCount === 'number' && p.pageCount >= 1) {
      pageCount = p.pageCount;
    }
    if (typeof p.page === 'number') {
      setActivePage(p.page, true);
    }
  });

  void listen('pdf-viewer-sync', event => {
    const p = event.payload || {};
    if (typeof p.isPrivate === 'boolean') {
      document.body.dataset.private = p.isPrivate ? 'true' : 'false';
    }
    if (p.section === 'pages' || p.section === 'outline') {
      switchTab(p.section);
    }
    if (typeof p.page === 'number') {
      setActivePage(p.page, true);
    }
    if (p.reloadInfo) {
      void refreshSummary();
    }
  });

  void listen('pdf-viewer-page', event => {
    if (typeof event.payload?.page === 'number') {
      setActivePage(event.payload.page, true);
    }
  });

  void refreshSummary();
})();
