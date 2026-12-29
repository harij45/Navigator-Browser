(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const currentWindow = window.__TAURI__?.window?.getCurrentWindow?.();

  const SVG_NS = 'http://www.w3.org/2000/svg';

  const toolbarEl = document.getElementById('dlToolbar');
  const statusTextEl = document.getElementById('dlStatusText');
  const filterGroupEl = document.getElementById('dlFilterGroup');
  const openFolderBtn = document.getElementById('dlOpenFolderBtn');
  const overflowBtn = document.getElementById('dlOverflowBtn');
  const overflowMenu = document.getElementById('dlOverflowMenu');
  const clearItem = document.getElementById('dlClearItem');
  const menuOpenFolder = document.getElementById('dlMenuOpenFolder');

  const searchInput = document.getElementById('dlSearchInput');
  const tableMetaEl = document.getElementById('dlTableMeta');
  const tableHeadEl = document.getElementById('dlTableHead');
  const listEl = document.getElementById('dlList');
  const emptyEl = document.getElementById('dlEmptyState');

  const inspEmptyEl = document.getElementById('dlInspEmpty');
  const inspContentEl = document.getElementById('dlInspContent');
  const inspPreviewEl = document.getElementById('dlInspPreview');
  const inspPreviewImg = document.getElementById('dlInspPreviewImg');
  const inspIconEl = document.getElementById('dlInspIcon');
  const inspNameEl = document.getElementById('dlInspName');
  const inspHostEl = document.getElementById('dlInspHost');
  const inspProgressEl = document.getElementById('dlInspProgress');
  const inspProgressFill = document.getElementById('dlInspProgressFill');
  const inspProgressMeta = document.getElementById('dlInspProgressMeta');
  const inspErrorEl = document.getElementById('dlInspError');
  const inspActionsEl = document.getElementById('dlInspActions');
  const inspStatusEl = document.getElementById('dlInspStatus');
  const inspSizeEl = document.getElementById('dlInspSize');
  const inspSpeedRowEl = document.getElementById('dlInspSpeedRow');
  const inspSpeedEl = document.getElementById('dlInspSpeed');
  const inspDateEl = document.getElementById('dlInspDate');
  const inspUrlEl = document.getElementById('dlInspUrl');
  const inspPathRowEl = document.getElementById('dlInspPathRow');
  const inspPathEl = document.getElementById('dlInspPath');

  const footerFolderBtn = document.getElementById('dlFooterFolderBtn');
  const footerFolderText = document.getElementById('dlFooterFolderText');
  const footerSummaryEl = document.getElementById('dlFooterSummary');

  const confirmBackdrop = document.getElementById('dlConfirmBackdrop');
  const confirmTitleEl = document.getElementById('dlConfirmTitle');
  const confirmBodyEl = document.getElementById('dlConfirmBody');
  const confirmCancelBtn = document.getElementById('dlConfirmCancel');
  const confirmOkBtn = document.getElementById('dlConfirmOk');
  const toastEl = document.getElementById('dlToast');

  let lastSnap = null;
  let activeFilter = 'all'; // 'all' | 'active' | 'completed' | 'failed'
  let sortCol = 'date'; // 'name' | 'size' | 'status' | 'date'
  let sortDir = 'desc'; // 'asc' | 'desc'
  let selectedId = null;
  let visibleIds = [];
  let pendingConfirmFn = null;
  let toastTimer = null;

  // Cached thumbnails: key `${id}:${size}` -> { dataUrl, isPreview } | null
  const thumbCache = new Map();
  const thumbPending = new Set();

  function formatBytes(bytes) {
    const n = Number(bytes || 0);
    if (!Number.isFinite(n) || n <= 0) return '0 B';
    const units = ['B', 'KB', 'MB', 'GB', 'TB'];
    const idx = Math.min(units.length - 1, Math.floor(Math.log(n) / Math.log(1024)));
    const val = n / (1024 ** idx);
    return `${val >= 100 || idx === 0 ? Math.round(val) : val.toFixed(1)} ${units[idx]}`;
  }

  function formatRate(bps) {
    const n = Number(bps || 0);
    if (!Number.isFinite(n) || n < 1) return '0 B/s';
    return `${formatBytes(n)}/s`;
  }

  function formatEta(secs) {
    if (typeof secs !== 'number' || !Number.isFinite(secs) || secs < 0) return '';
    if (secs < 60) return `${Math.max(1, Math.round(secs))}s left`;
    const mins = Math.floor(secs / 60);
    const rem = Math.round(secs % 60);
    if (mins < 60) return rem ? `${mins}m ${rem}s left` : `${mins}m left`;
    const hrs = Math.floor(mins / 60);
    const remM = mins % 60;
    return remM ? `${hrs}h ${remM}m left` : `${hrs}h left`;
  }

  function formatWhen(iso) {
    if (!iso) return '—';
    const ms = Date.parse(iso);
    if (!Number.isFinite(ms)) return '—';
    const diff = Math.max(0, Math.floor((Date.now() - ms) / 1000));
    if (diff < 60) return 'Just now';
    if (diff < 3600) return `${Math.floor(diff / 60)}m ago`;
    if (diff < 86400) return `${Math.floor(diff / 3600)}h ago`;
    return new Date(ms).toLocaleDateString();
  }

  function formatFullDate(iso) {
    if (!iso) return '—';
    const ms = Date.parse(iso);
    if (!Number.isFinite(ms)) return '—';
    return new Date(ms).toLocaleString(undefined, {
      dateStyle: 'medium',
      timeStyle: 'short',
    });
  }

  function itemTimestamp(item) {
    const ms = Date.parse(item.finishedAt || item.startedAt || '');
    return Number.isFinite(ms) ? ms : 0;
  }

  function itemSizeBytes(item) {
    return Number(item.totalBytes || item.downloadedBytes || 0);
  }

  function stateLabel(item) {
    if (item.state === 'downloading') {
      if (item.speedBps > 0) return formatRate(item.speedBps);
      return 'Downloading';
    }
    if (item.state === 'paused') return 'Paused';
    if (item.state === 'completed') return 'Completed';
    if (item.state === 'canceled') return 'Canceled';
    return 'Failed';
  }

  function stateTone(state) {
    if (state === 'downloading') return 'active';
    if (state === 'paused') return 'warn';
    if (state === 'failed') return 'danger';
    if (state === 'canceled') return 'muted';
    return 'normal';
  }

  function makeFallbackFileIcon(filename) {
    const ext = String(filename || '').split('.').pop()?.toLowerCase() || '';
    const svg = document.createElementNS(SVG_NS, 'svg');
    svg.setAttribute('width', '16');
    svg.setAttribute('height', '16');
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('fill', 'none');
    svg.setAttribute('stroke', 'currentColor');
    svg.setAttribute('stroke-width', '1.8');
    svg.setAttribute('stroke-linecap', 'round');
    svg.setAttribute('stroke-linejoin', 'round');

    if (['png', 'jpg', 'jpeg', 'gif', 'webp', 'svg', 'heic', 'avif'].includes(ext)) {
      svg.innerHTML = '<rect x="3" y="4" width="18" height="16" rx="2"></rect><circle cx="8.5" cy="9.5" r="1.5"></circle><polyline points="21 15 16 10 5 20"></polyline>';
    } else if (['mp4', 'mkv', 'mov', 'webm', 'avi', 'm4v'].includes(ext)) {
      svg.innerHTML = '<rect x="2" y="5" width="20" height="14" rx="2"></rect><polygon points="10 9 16 12 10 15 10 9"></polygon>';
    } else if (['zip', 'tar', 'gz', 'bz2', 'xz', '7z', 'rar', 'dmg', 'pkg'].includes(ext)) {
      svg.innerHTML = '<path d="M21 8v11a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8"></path><rect x="1" y="3" width="22" height="5" rx="1"></rect><line x1="10" y1="12" x2="14" y2="12"></line>';
    } else if (['mp3', 'wav', 'flac', 'm4a', 'ogg', 'aac'].includes(ext)) {
      svg.innerHTML = '<path d="M9 18V5l12-2v13"></path><circle cx="6" cy="18" r="3"></circle><circle cx="18" cy="16" r="3"></circle>';
    } else {
      svg.innerHTML = '<path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"></path><polyline points="14 2 14 8 20 8"></polyline>';
    }
    return svg;
  }

  function applyThumbToElement(container, item, thumb) {
    container.classList.remove('is-preview', 'is-os-icon');
    if (thumb && thumb.dataUrl) {
      container.classList.add(thumb.isPreview ? 'is-preview' : 'is-os-icon');
      const img = document.createElement('img');
      img.src = thumb.dataUrl;
      img.alt = '';
      img.decoding = 'async';
      container.replaceChildren(img);
    } else {
      container.replaceChildren(makeFallbackFileIcon(item.filename));
    }
  }

  function requestThumbnail(item, size) {
    if (!item || item.state !== 'completed' || !item.path) return;
    const key = `${item.id}:${size}`;
    if (thumbCache.has(key) || thumbPending.has(key)) return;
    thumbPending.add(key);
    void invoke('chrome_get_download_thumbnail', { id: item.id, size })
      .then((res) => {
        thumbPending.delete(key);
        if (res && res.ok && res.dataUrl) {
          const val = { dataUrl: res.dataUrl, isPreview: Boolean(res.isPreview) };
          thumbCache.set(key, val);
          // Patch matching DOM nodes directly without disrupting scroll or focus
          if (size <= 96) {
            const rowIcon = listEl?.querySelector(`.dl-row[data-dl-id="${CSS.escape(item.id)}"] .dl-row-icon`);
            if (rowIcon) applyThumbToElement(rowIcon, item, val);
            if (selectedId === item.id && inspIconEl) {
              applyThumbToElement(inspIconEl, item, val);
            }
          } else if (selectedId === item.id && val.isPreview && inspPreviewEl && inspPreviewImg) {
            inspPreviewImg.src = val.dataUrl;
            inspPreviewEl.hidden = false;
          }
        } else {
          thumbCache.set(key, null);
        }
      })
      .catch(() => {
        thumbPending.delete(key);
        thumbCache.set(key, null);
      });
  }

  function showToast(msg, isErr = false) {
    if (!toastEl) return;
    toastEl.textContent = msg;
    toastEl.classList.toggle('is-err', Boolean(isErr));
    toastEl.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      toastEl.hidden = true;
    }, 2400);
  }

  function closeOverflowMenu() {
    overflowMenu.hidden = true;
    overflowBtn.setAttribute('aria-expanded', 'false');
  }

  function openConfirm(title, body, okLabel, onConfirm) {
    confirmTitleEl.textContent = title;
    confirmBodyEl.textContent = body;
    confirmOkBtn.textContent = okLabel;
    pendingConfirmFn = onConfirm;
    confirmBackdrop.hidden = false;
    confirmOkBtn.focus();
  }

  function closeConfirm() {
    confirmBackdrop.hidden = true;
    pendingConfirmFn = null;
  }

  function getFilteredAndSorted(items) {
    const q = String(searchInput?.value || '').trim().toLowerCase();
    const filtered = items.filter((item) => {
      if (activeFilter === 'active' && item.state !== 'downloading' && item.state !== 'paused') return false;
      if (activeFilter === 'completed' && item.state !== 'completed') return false;
      if (activeFilter === 'failed' && item.state !== 'failed' && item.state !== 'canceled') return false;
      if (q) {
        const hay = `${item.filename || ''} ${item.host || ''} ${item.url || ''} ${item.state || ''}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });

    const mult = sortDir === 'asc' ? 1 : -1;
    const stateRank = { downloading: 0, paused: 1, failed: 2, canceled: 3, completed: 4 };
    return [...filtered].sort((a, b) => {
      let cmp = 0;
      if (sortCol === 'name') {
        cmp = String(a.filename || '').localeCompare(String(b.filename || ''));
      } else if (sortCol === 'size') {
        cmp = itemSizeBytes(a) - itemSizeBytes(b);
      } else if (sortCol === 'status') {
        cmp = (stateRank[a.state] ?? 9) - (stateRank[b.state] ?? 9);
      } else {
        cmp = itemTimestamp(a) - itemTimestamp(b);
      }
      if (cmp !== 0) return cmp * mult;
      return itemTimestamp(b) - itemTimestamp(a);
    });
  }

  function updateColumnHeaders() {
    for (const btn of tableHeadEl.querySelectorAll('.dl-col-btn[data-sort]')) {
      const col = btn.dataset.sort;
      const isSorted = col === sortCol;
      btn.classList.toggle('is-sorted', isSorted);
      const label = col.charAt(0).toUpperCase() + col.slice(1);
      btn.textContent = isSorted ? `${label} ${sortDir === 'asc' ? '↑' : '↓'}` : label;
    }
  }

  function renderHeaderAndFooter(snap, items) {
    let activeCount = 0;
    let pausedCount = 0;
    let totalSpeed = 0;
    let totalBytes = 0;

    for (const item of items) {
      totalBytes += Number(item.downloadedBytes || 0);
      if (item.state === 'downloading') {
        activeCount++;
        totalSpeed += Number(item.speedBps || 0);
      } else if (item.state === 'paused') {
        pausedCount++;
      }
    }

    if (activeCount > 0) {
      statusTextEl.textContent = `${activeCount} active · ${formatRate(totalSpeed)}`;
      statusTextEl.classList.add('is-active');
    } else if (pausedCount > 0) {
      statusTextEl.textContent = `${pausedCount} paused`;
      statusTextEl.classList.remove('is-active');
    } else {
      statusTextEl.textContent = `${items.length} ${items.length === 1 ? 'item' : 'items'}`;
      statusTextEl.classList.remove('is-active');
    }

    if (snap.downloadDir && footerFolderText && footerFolderBtn) {
      const displayDir = snap.downloadDir.replace(/^\/Users\/[^/]+/, '~');
      footerFolderText.textContent = `Saving to ${displayDir}`;
      footerFolderBtn.title = `Show ${snap.downloadDir} in Finder`;
    }

    if (footerSummaryEl) {
      const parts = [`${items.length} ${items.length === 1 ? 'item' : 'items'}`];
      if (totalBytes > 0) parts.push(formatBytes(totalBytes));
      if (activeCount > 0) parts.push(formatRate(totalSpeed));
      footerSummaryEl.textContent = parts.join(' · ');
    }

    if (clearItem) {
      clearItem.disabled = !items.some((i) => i.state !== 'downloading' && i.state !== 'paused');
    }
  }

  function renderInspector(items) {
    const item = selectedId ? items.find((i) => i.id === selectedId) : null;
    if (!item) {
      inspEmptyEl.hidden = false;
      inspContentEl.hidden = true;
      return;
    }

    inspEmptyEl.hidden = true;
    inspContentEl.hidden = false;

    const hasTotal = typeof item.totalBytes === 'number' && item.totalBytes > 0;
    const pct = hasTotal ? Math.min(100, Math.max(0, (item.downloadedBytes / item.totalBytes) * 100)) : 0;

    // Small icon next to title
    const smallThumb = thumbCache.get(`${item.id}:64`);
    applyThumbToElement(inspIconEl, item, smallThumb);
    if (smallThumb === undefined) requestThumbnail(item, 64);

    // Larger image/PDF preview at top of inspector
    const largeThumb = thumbCache.get(`${item.id}:360`);
    if (largeThumb && largeThumb.isPreview && largeThumb.dataUrl) {
      inspPreviewImg.src = largeThumb.dataUrl;
      inspPreviewEl.hidden = false;
    } else {
      inspPreviewEl.hidden = true;
      inspPreviewImg.removeAttribute('src');
      if (largeThumb === undefined && item.state === 'completed') {
        requestThumbnail(item, 360);
      }
    }

    inspNameEl.textContent = item.filename || 'download';
    inspHostEl.textContent = item.host || 'Local download';

    if (item.state === 'downloading' || item.state === 'paused') {
      inspProgressEl.hidden = false;
      const indet = item.state === 'downloading' && !hasTotal;
      inspProgressFill.className = `dl-progress-fill${item.state === 'paused' ? ' is-paused' : ''}${indet ? ' is-indeterminate' : ''}`;
      if (!indet) inspProgressFill.style.width = `${pct.toFixed(1)}%`;
      const sizeStr = hasTotal
        ? `${formatBytes(item.downloadedBytes)} of ${formatBytes(item.totalBytes)} (${Math.round(pct)}%)`
        : formatBytes(item.downloadedBytes);
      const eta = item.state === 'downloading' ? formatEta(item.etaSeconds) : 'Paused';
      inspProgressMeta.textContent = [sizeStr, eta].filter(Boolean).join(' · ');
    } else {
      inspProgressEl.hidden = true;
    }

    if (item.state === 'failed' && item.error) {
      inspErrorEl.hidden = false;
      inspErrorEl.textContent = item.error;
    } else {
      inspErrorEl.hidden = true;
    }

    // Actions
    inspActionsEl.replaceChildren();
    const addBtn = (label, cls, onClick) => {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = `dl-action-btn${cls ? ` ${cls}` : ''}`;
      btn.textContent = label;
      btn.addEventListener('click', onClick);
      inspActionsEl.appendChild(btn);
    };

    if (item.state === 'downloading') {
      addBtn('Pause', '', () => void invoke('chrome_pause_download', { id: item.id }).catch(() => {}));
      addBtn('Cancel', 'is-danger', () => void invoke('chrome_cancel_download', { id: item.id }).catch(() => {}));
    } else if (item.state === 'paused') {
      addBtn('Resume', 'is-primary', () => void invoke('chrome_resume_download', { id: item.id }).catch(() => {}));
      addBtn('Cancel', 'is-danger', () => void invoke('chrome_cancel_download', { id: item.id }).catch(() => {}));
    } else if (item.state === 'completed') {
      addBtn('Open', 'is-primary', () => void invoke('chrome_open_downloaded_file', { id: item.id }).catch((e) => showToast(String(e), true)));
      addBtn('Show in Finder', '', () => void invoke('chrome_reveal_downloaded_file', { id: item.id }).catch((e) => showToast(String(e), true)));
      addBtn('Remove from list', '', () => void invoke('chrome_remove_download', { id: item.id }).catch(() => {}));
      addBtn('Move to Trash', 'is-danger', () => {
        openConfirm(
          `Move “${item.filename || 'file'}” to Trash?`,
          'The downloaded file will be moved to Trash and removed from your downloads list.',
          'Move to Trash',
          async () => {
            await invoke('chrome_delete_downloaded_file', { id: item.id });
            showToast('Moved file to Trash');
          }
        );
      });
    } else if (item.state === 'failed' && item.acceptsRanges && item.partPath && item.downloadedBytes > 0) {
      addBtn('Resume', 'is-primary', () => void invoke('chrome_resume_download', { id: item.id }).catch((e) => showToast(String(e), true)));
      addBtn('Restart', '', () => void invoke('chrome_retry_download', { id: item.id }).catch((e) => showToast(String(e), true)));
      addBtn('Remove from list', '', () => void invoke('chrome_remove_download', { id: item.id }).catch(() => {}));
    } else {
      addBtn('Retry', 'is-primary', () => void invoke('chrome_retry_download', { id: item.id }).catch((e) => showToast(String(e), true)));
      addBtn('Remove from list', '', () => void invoke('chrome_remove_download', { id: item.id }).catch(() => {}));
    }

    if (item.url) {
      addBtn('Copy link', '', () => {
        void navigator.clipboard?.writeText?.(item.url)
          .then(() => showToast('Download link copied'))
          .catch(() => showToast('Could not copy link', true));
      });
    }

    const isResumableFailed = item.state === 'failed' && item.acceptsRanges && item.partPath && item.downloadedBytes > 0;
    inspStatusEl.textContent = item.state === 'downloading'
      ? 'Downloading'
      : item.state === 'paused'
        ? 'Paused'
        : item.state === 'completed'
          ? 'Completed'
          : item.state === 'canceled'
            ? 'Canceled'
            : (isResumableFailed ? 'Failed · Resumable' : 'Failed');

    inspSizeEl.textContent = hasTotal && (item.state === 'downloading' || item.state === 'paused')
      ? `${formatBytes(item.downloadedBytes)} / ${formatBytes(item.totalBytes)}`
      : formatBytes(item.totalBytes || item.downloadedBytes);

    if (item.state === 'downloading') {
      inspSpeedRowEl.hidden = false;
      const eta = formatEta(item.etaSeconds);
      inspSpeedEl.textContent = eta ? `${formatRate(item.speedBps)} · ${eta}` : formatRate(item.speedBps);
    } else {
      inspSpeedRowEl.hidden = true;
    }

    inspDateEl.textContent = formatFullDate(item.finishedAt || item.startedAt);
    inspUrlEl.textContent = item.url || '—';
    inspPathRowEl.hidden = !item.path;
    inspPathEl.textContent = item.path || '';
  }

  function render(snap) {
    if (!snap || !listEl) return;
    lastSnap = snap;
    const allItems = Array.isArray(snap.items) ? snap.items : [];
    renderHeaderAndFooter(snap, allItems);
    updateColumnHeaders();

    const list = getFilteredAndSorted(allItems);
    visibleIds = list.map((i) => i.id);

    if (!selectedId && list.length > 0) {
      selectedId = list[0].id;
    } else if (selectedId && !allItems.some((i) => i.id === selectedId)) {
      selectedId = list[0]?.id || null;
    }

    tableMetaEl.textContent = list.length === allItems.length
      ? `${allItems.length} ${allItems.length === 1 ? 'item' : 'items'}`
      : `${list.length} of ${allItems.length}`;

    listEl.replaceChildren();
    if (!list.length) {
      emptyEl.hidden = false;
      const titleEl = emptyEl.querySelector('.dl-empty-title');
      const subEl = emptyEl.querySelector('.dl-empty-sub');
      const q = String(searchInput?.value || '').trim();
      if (q) {
        if (titleEl) titleEl.textContent = `No matches for “${q}”`;
        if (subEl) subEl.textContent = 'Clear the filter to see all downloads.';
      } else if (activeFilter !== 'all') {
        if (titleEl) titleEl.textContent = `No ${activeFilter} downloads`;
        if (subEl) subEl.textContent = 'Switch back to All to see your download history.';
      } else {
        if (titleEl) titleEl.textContent = 'No downloads yet';
        if (subEl) subEl.textContent = 'Files you download in Navigator appear here.';
      }
      listEl.appendChild(emptyEl);
      renderInspector(allItems);
      return;
    }

    const frag = document.createDocumentFragment();
    for (const item of list) {
      const isSelected = item.id === selectedId;
      const hasTotal = typeof item.totalBytes === 'number' && item.totalBytes > 0;
      const pct = hasTotal ? Math.min(100, Math.max(0, (item.downloadedBytes / item.totalBytes) * 100)) : 0;

      const row = document.createElement('div');
      row.className = `dl-row${isSelected ? ' is-selected' : ''}${item.state === 'completed' ? ' is-draggable' : ''}`;
      row.setAttribute('role', 'row');
      row.dataset.dlId = item.id;
      if (item.state === 'completed') {
        row.title = 'Drag out to Finder or another app';
      }

      // 1. Name + Thumbnail/Icon
      const nameCell = document.createElement('div');
      nameCell.className = 'dl-name-cell';
      const iconWrap = document.createElement('span');
      iconWrap.className = 'dl-row-icon';
      const cached = thumbCache.get(`${item.id}:64`);
      applyThumbToElement(iconWrap, item, cached);
      if (cached === undefined && item.state === 'completed') {
        requestThumbnail(item, 64);
      }

      const textWrap = document.createElement('div');
      textWrap.className = 'dl-name-text';
      const titleEl = document.createElement('span');
      titleEl.className = 'dl-name-title';
      titleEl.textContent = item.filename || 'download';
      textWrap.appendChild(titleEl);

      if (item.state === 'downloading' || item.state === 'paused') {
        const track = document.createElement('div');
        track.className = 'dl-progress-track';
        const fill = document.createElement('div');
        const indet = item.state === 'downloading' && !hasTotal;
        fill.className = `dl-progress-fill${item.state === 'paused' ? ' is-paused' : ''}${indet ? ' is-indeterminate' : ''}`;
        if (!indet) fill.style.width = `${pct.toFixed(1)}%`;
        track.appendChild(fill);
        textWrap.appendChild(track);
      } else {
        const subEl = document.createElement('span');
        subEl.className = 'dl-name-sub';
        subEl.textContent = item.host || 'Local file';
        textWrap.appendChild(subEl);
      }
      nameCell.append(iconWrap, textWrap);

      // 2. Size
      const sizeCell = document.createElement('div');
      sizeCell.className = 'dl-num-cell';
      if ((item.state === 'downloading' || item.state === 'paused') && hasTotal) {
        sizeCell.textContent = `${Math.round(pct)}% · ${formatBytes(item.totalBytes)}`;
      } else {
        sizeCell.textContent = formatBytes(item.totalBytes || item.downloadedBytes);
      }

      // 3. Status
      const statusCell = document.createElement('div');
      statusCell.className = `dl-state-cell is-${stateTone(item.state)}`;
      const eta = item.state === 'downloading' ? formatEta(item.etaSeconds) : '';
      statusCell.textContent = eta ? `${stateLabel(item)} · ${eta}` : stateLabel(item);
      if (item.state === 'failed' && item.error) statusCell.title = item.error;

      // 4. Date
      const dateCell = document.createElement('div');
      dateCell.className = 'dl-num-cell is-muted';
      dateCell.textContent = formatWhen(item.finishedAt || item.startedAt);

      row.append(nameCell, sizeCell, statusCell, dateCell);
      row.addEventListener('click', () => {
        selectedId = item.id;
        render(lastSnap);
      });
      if (item.state === 'completed') {
        row.addEventListener('mousedown', (downEv) => {
          if (downEv.button !== 0) return;
          if (downEv.target.closest('button, a, input')) return;
          const startX = downEv.clientX;
          const startY = downEv.clientY;
          let triggered = false;
          const onMove = (moveEv) => {
            if (triggered) return;
            if (Math.hypot(moveEv.clientX - startX, moveEv.clientY - startY) >= 6) {
              triggered = true;
              cleanup();
              void invoke('chrome_start_download_drag', { id: item.id }).catch(() => {});
            }
          };
          const cleanup = () => {
            window.removeEventListener('mousemove', onMove);
            window.removeEventListener('mouseup', cleanup);
          };
          window.addEventListener('mousemove', onMove);
          window.addEventListener('mouseup', cleanup);
        });
      }
      row.addEventListener('dblclick', () => {
        const resumableFail = item.state === 'failed' && item.acceptsRanges && item.partPath && item.downloadedBytes > 0;
        if (item.state === 'completed') {
          void invoke('chrome_open_downloaded_file', { id: item.id }).catch((e) => showToast(String(e), true));
        } else if (item.state === 'paused' || resumableFail) {
          void invoke('chrome_resume_download', { id: item.id }).catch(() => {});
        } else if (item.state === 'failed' || item.state === 'canceled') {
          void invoke('chrome_retry_download', { id: item.id }).catch(() => {});
        }
      });
      frag.appendChild(row);
    }

    listEl.appendChild(frag);
    renderInspector(allItems);
  }

  // Events
  toolbarEl?.addEventListener('mousedown', (e) => {
    if (e.button !== 0 || !currentWindow) return;
    if (e.target.closest('button, input, a, .dl-menu')) return;
    currentWindow.startDragging().catch(() => {});
  });

  toolbarEl?.addEventListener('dblclick', (e) => {
    if (e.target.closest('button, input, a, .dl-menu')) return;
    void currentWindow?.toggleMaximize?.().catch(() => {});
  });

  filterGroupEl?.addEventListener('click', (e) => {
    const btn = e.target.closest('.dl-seg-btn[data-filter]');
    if (!btn) return;
    activeFilter = btn.dataset.filter || 'all';
    for (const b of filterGroupEl.querySelectorAll('.dl-seg-btn')) {
      b.classList.toggle('is-active', b === btn);
    }
    if (lastSnap) render(lastSnap);
  });

  tableHeadEl?.addEventListener('click', (e) => {
    const btn = e.target.closest('.dl-col-btn[data-sort]');
    if (!btn) return;
    const col = btn.dataset.sort;
    if (sortCol === col) {
      sortDir = sortDir === 'desc' ? 'asc' : 'desc';
    } else {
      sortCol = col;
      sortDir = col === 'name' || col === 'status' ? 'asc' : 'desc';
    }
    if (lastSnap) render(lastSnap);
  });

  searchInput?.addEventListener('input', () => {
    if (lastSnap) render(lastSnap);
  });

  const revealDownloadsDir = () => {
    void invoke('chrome_reveal_downloads_folder').catch(() => {});
  };
  openFolderBtn?.addEventListener('click', revealDownloadsDir);
  footerFolderBtn?.addEventListener('click', revealDownloadsDir);
  menuOpenFolder?.addEventListener('click', () => {
    closeOverflowMenu();
    revealDownloadsDir();
  });

  inspPreviewEl?.addEventListener('dblclick', () => {
    if (!selectedId) return;
    void invoke('chrome_open_downloaded_file', { id: selectedId }).catch((e) => showToast(String(e), true));
  });

  overflowBtn?.addEventListener('click', (e) => {
    e.stopPropagation();
    const next = overflowMenu.hidden;
    overflowMenu.hidden = !next;
    overflowBtn.setAttribute('aria-expanded', String(next));
  });

  document.addEventListener('click', (e) => {
    if (!overflowMenu.hidden && !e.target.closest('.dl-overflow-wrap')) {
      closeOverflowMenu();
    }
  });

  clearItem?.addEventListener('click', () => {
    closeOverflowMenu();
    void invoke('chrome_clear_completed_downloads')
      .then(() => showToast('Cleared finished downloads'))
      .catch((e) => showToast(String(e), true));
  });

  confirmCancelBtn?.addEventListener('click', closeConfirm);
  confirmBackdrop?.addEventListener('click', (e) => {
    if (e.target === confirmBackdrop) closeConfirm();
  });
  confirmOkBtn?.addEventListener('click', () => {
    const fn = pendingConfirmFn;
    closeConfirm();
    if (fn) void fn().catch((e) => showToast(String(e), true));
  });

  window.addEventListener('keydown', (e) => {
    if (!confirmBackdrop.hidden) {
      if (e.key === 'Escape') {
        e.preventDefault();
        closeConfirm();
      } else if (e.key === 'Enter') {
        e.preventDefault();
        confirmOkBtn.click();
      }
      return;
    }

    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      searchInput?.focus();
      searchInput?.select();
      return;
    }

    if (e.key === 'Escape') {
      if (!overflowMenu.hidden) {
        closeOverflowMenu();
      } else if (searchInput?.value) {
        searchInput.value = '';
        if (lastSnap) render(lastSnap);
      }
      return;
    }

    if (document.activeElement === searchInput) return;

    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      if (!visibleIds.length) return;
      e.preventDefault();
      const idx = visibleIds.indexOf(selectedId);
      const nextIdx = e.key === 'ArrowDown'
        ? (idx < 0 ? 0 : Math.min(visibleIds.length - 1, idx + 1))
        : (idx <= 0 ? 0 : idx - 1);
      selectedId = visibleIds[nextIdx];
      if (lastSnap) render(lastSnap);
      const rowEl = listEl.querySelector(`.dl-row[data-dl-id="${CSS.escape(selectedId)}"]`);
      rowEl?.scrollIntoView({ block: 'nearest' });
      return;
    }

    const item = selectedId && lastSnap?.items?.find((i) => i.id === selectedId);
    if (!item) return;

    if (e.key === 'Enter') {
      e.preventDefault();
      const resumableFail = item.state === 'failed' && item.acceptsRanges && item.partPath && item.downloadedBytes > 0;
      if (item.state === 'completed') {
        void invoke('chrome_open_downloaded_file', { id: item.id }).catch((err) => showToast(String(err), true));
      } else if (item.state === 'paused' || resumableFail) {
        void invoke('chrome_resume_download', { id: item.id }).catch(() => {});
      } else if (item.state === 'failed' || item.state === 'canceled') {
        void invoke('chrome_retry_download', { id: item.id }).catch(() => {});
      }
    } else if (e.key === 'Delete' || e.key === 'Backspace') {
      e.preventDefault();
      if (item.state === 'completed' && e.metaKey) {
        openConfirm(
          `Move “${item.filename || 'file'}” to Trash?`,
          'The downloaded file will be moved to Trash and removed from your downloads list.',
          'Move to Trash',
          async () => {
            await invoke('chrome_delete_downloaded_file', { id: item.id });
            showToast('Moved file to Trash');
          }
        );
      } else if (item.state === 'downloading' || item.state === 'paused') {
        void invoke('chrome_cancel_download', { id: item.id }).catch(() => {});
      } else {
        void invoke('chrome_remove_download', { id: item.id }).catch(() => {});
      }
    }
  });

  void listen('downloads-state', (event) => render(event.payload));
  void invoke('chrome_get_downloads').then(render).catch(() => {});
})();
