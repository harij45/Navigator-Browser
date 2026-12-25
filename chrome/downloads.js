(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const currentWindow = window.__TAURI__?.window?.getCurrentWindow?.();

  const headerEl = document.getElementById('dlWinHeader');
  const listEl = document.getElementById('dlList');

  const TRASH_SVG = '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polyline points="3 6 5 6 21 6"></polyline><path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"></path><path d="M10 11v6"></path><path d="M14 11v6"></path><path d="M9 6V4a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2"></path></svg>';
  const emptyEl = document.getElementById('dlEmptyState');
  const countEl = document.getElementById('dlCountBadge');
  const folderLabelEl = document.getElementById('dlFolderLabel');
  const searchInput = document.getElementById('dlSearchInput');
  const openFolderBtn = document.getElementById('dlOpenFolderBtn');
  const clearBtn = document.getElementById('dlClearBtn');

  let lastSnap = null;

  function formatBytes(bytes) {
    const n = Number(bytes || 0);
    if (!Number.isFinite(n) || n <= 0) return '0 B';
    const units = ['B', 'KB', 'MB', 'GB', 'TB'];
    const idx = Math.min(units.length - 1, Math.floor(Math.log(n) / Math.log(1024)));
    const val = n / (1024 ** idx);
    return `${val >= 100 || idx === 0 ? Math.round(val) : val.toFixed(1)} ${units[idx]}`;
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
    if (!iso) return '';
    const ms = Date.parse(iso);
    if (!Number.isFinite(ms)) return '';
    const diff = Math.max(0, Math.floor((Date.now() - ms) / 1000));
    if (diff < 60) return 'Just now';
    if (diff < 3600) return `${Math.floor(diff / 60)}m ago`;
    if (diff < 86400) return `${Math.floor(diff / 3600)}h ago`;
    return new Date(ms).toLocaleDateString();
  }

  function render(snap) {
    if (!snap || !listEl) return;
    lastSnap = snap;
    const allItems = Array.isArray(snap.items) ? snap.items : [];
    const q = String(searchInput?.value || '').trim().toLowerCase();
    const filtered = q
      ? allItems.filter(i =>
        String(i.filename || '').toLowerCase().includes(q)
        || String(i.host || '').toLowerCase().includes(q)
        || String(i.url || '').toLowerCase().includes(q))
      : allItems;

    if (countEl) countEl.textContent = String(allItems.length);
    if (folderLabelEl && snap.downloadDir) {
      folderLabelEl.textContent = `Saving to: ${snap.downloadDir}`;
      folderLabelEl.title = snap.downloadDir;
    }
    if (clearBtn) {
      clearBtn.disabled = !allItems.some(i => i.state !== 'downloading' && i.state !== 'paused');
    }

    const existingCards = new Map();
    for (const node of listEl.querySelectorAll('.dl-win-card[data-dl-id]')) {
      existingCards.set(node.dataset.dlId, node);
    }

    if (!filtered.length) {
      for (const node of existingCards.values()) node.remove();
      if (emptyEl) {
        emptyEl.hidden = false;
        const titleEl = emptyEl.querySelector('.dl-win-empty-title');
        const subEl = emptyEl.querySelector('.dl-win-empty-sub');
        if (q) {
          if (titleEl) titleEl.textContent = `No matches for “${searchInput.value.trim()}”`;
          if (subEl) subEl.textContent = 'Clear the filter to see all downloads.';
        } else {
          if (titleEl) titleEl.textContent = 'No downloads yet';
          if (subEl) subEl.textContent = 'Files you download in Navigator appear here.';
        }
      }
      return;
    }

    if (emptyEl) emptyEl.hidden = true;

    const keptIds = new Set();
    let prevNode = null;
    for (const item of filtered) {
      keptIds.add(item.id);
      const hasTotal = typeof item.totalBytes === 'number' && item.totalBytes > 0;
      const pct = hasTotal
        ? Math.min(100, Math.max(0, (item.downloadedBytes / item.totalBytes) * 100))
        : 0;
      let subText = '';
      if (item.state === 'downloading') {
        const downloadedNum = Number(item.downloadedBytes || 0);
        if (!hasTotal && downloadedNum === 0) {
          subText = ['Starting…', item.host].filter(Boolean).join(' · ');
        } else {
          const sizeStr = hasTotal
            ? `${formatBytes(downloadedNum)} / ${formatBytes(item.totalBytes)} (${Math.round(pct)}%)`
            : formatBytes(downloadedNum);
          const speedStr = item.speedBps > 0 ? `${formatBytes(item.speedBps)}/s` : '';
          const etaStr = formatEta(item.etaSeconds);
          subText = [sizeStr, speedStr, etaStr, item.host].filter(Boolean).join(' · ');
        }
      } else if (item.state === 'paused') {
        const downloadedNum = Number(item.downloadedBytes || 0);
        const sizeStr = hasTotal
          ? `${formatBytes(downloadedNum)} / ${formatBytes(item.totalBytes)} (${Math.round(pct)}%)`
          : formatBytes(downloadedNum);
        subText = ['Paused', sizeStr, item.host].filter(Boolean).join(' · ');
      } else if (item.state === 'completed') {
        const sizeStr = formatBytes(item.totalBytes || item.downloadedBytes);
        subText = [sizeStr, item.host, formatWhen(item.finishedAt || item.startedAt)].filter(Boolean).join(' · ');
      } else if (item.state === 'canceled') {
        subText = ['Canceled', item.host, formatWhen(item.finishedAt || item.startedAt)].filter(Boolean).join(' · ');
      } else {
        subText = [item.error || 'Failed', item.host, formatWhen(item.finishedAt || item.startedAt)].filter(Boolean).join(' · ');
      }

      let card = existingCards.get(item.id);
      if (card && card.dataset.dlState === item.state) {
        const nameEl = card.querySelector('.dl-win-card-name');
        const nextName = item.filename || 'download';
        if (nameEl && nameEl.textContent !== nextName) {
          nameEl.textContent = nextName;
          nameEl.title = item.path || nextName;
        }
        const subEl = card.querySelector('.dl-win-card-sub');
        if (subEl && subEl.textContent !== subText) subEl.textContent = subText;
        if (item.state === 'downloading') {
          const fill = card.querySelector('.dl-progress-fill');
          if (fill) {
            const indeterminate = !hasTotal;
            fill.classList.toggle('is-indeterminate', indeterminate);
            if (!indeterminate) fill.style.width = `${pct.toFixed(1)}%`;
          }
        }
      } else {
        const nextCard = document.createElement('div');
        nextCard.className = `dl-win-card state-${item.state}`;
        nextCard.dataset.dlId = item.id;
        nextCard.dataset.dlState = item.state;

        const main = document.createElement('div');
        main.className = 'dl-win-card-main';

        const head = document.createElement('div');
        head.className = 'dl-win-card-head';

        const name = document.createElement('div');
        name.className = 'dl-win-card-name';
        name.textContent = item.filename || 'download';
        name.title = item.path || item.filename || '';

        head.appendChild(name);
        if (item.state !== 'completed') {
          const badge = document.createElement('span');
          badge.className = `dl-win-state-badge state-${item.state}`;
          badge.textContent = item.state === 'downloading'
            ? 'Downloading'
            : item.state === 'paused'
              ? 'Paused'
              : item.state === 'canceled'
                ? 'Canceled'
                : 'Failed';
          head.appendChild(badge);
        }
        main.appendChild(head);

        if (item.state === 'downloading' || item.state === 'paused') {
          const track = document.createElement('div');
          track.className = 'dl-progress-track';
          const fill = document.createElement('div');
          const indeterminate = item.state === 'downloading' && !hasTotal;
          fill.className = `dl-progress-fill${indeterminate ? ' is-indeterminate' : ''}`;
          if (!indeterminate) fill.style.width = `${pct.toFixed(1)}%`;
          track.appendChild(fill);
          main.appendChild(track);
        }

        const sub = document.createElement('div');
        sub.className = 'dl-win-card-sub';
        sub.textContent = subText;
        main.appendChild(sub);

        const actions = document.createElement('div');
        actions.className = 'dl-win-card-actions';

        if (item.state === 'downloading') {
          const pauseBtn = document.createElement('button');
          pauseBtn.type = 'button';
          pauseBtn.className = 'dl-win-btn';
          pauseBtn.textContent = 'Pause';
          pauseBtn.dataset.dlAction = 'pause';
          pauseBtn.dataset.dlId = item.id;
          actions.appendChild(pauseBtn);

          const cancelBtn = document.createElement('button');
          cancelBtn.type = 'button';
          cancelBtn.className = 'dl-win-btn danger';
          cancelBtn.textContent = 'Cancel';
          cancelBtn.dataset.dlAction = 'cancel';
          cancelBtn.dataset.dlId = item.id;
          actions.appendChild(cancelBtn);
        } else if (item.state === 'paused') {
          const resumeBtn = document.createElement('button');
          resumeBtn.type = 'button';
          resumeBtn.className = 'dl-win-btn primary';
          resumeBtn.textContent = 'Resume';
          resumeBtn.dataset.dlAction = 'resume';
          resumeBtn.dataset.dlId = item.id;
          actions.appendChild(resumeBtn);

          const cancelBtn = document.createElement('button');
          cancelBtn.type = 'button';
          cancelBtn.className = 'dl-win-btn danger';
          cancelBtn.textContent = 'Cancel';
          cancelBtn.dataset.dlAction = 'cancel';
          cancelBtn.dataset.dlId = item.id;
          actions.appendChild(cancelBtn);
        } else {
          if (item.state === 'completed') {
            const openBtn = document.createElement('button');
            openBtn.type = 'button';
            openBtn.className = 'dl-win-btn primary';
            openBtn.textContent = 'Open';
            openBtn.dataset.dlAction = 'open';
            openBtn.dataset.dlId = item.id;

            const revealBtn = document.createElement('button');
            revealBtn.type = 'button';
            revealBtn.className = 'dl-win-btn';
            revealBtn.textContent = 'Finder';
            revealBtn.dataset.dlAction = 'reveal';
            revealBtn.dataset.dlId = item.id;

            const deleteBtn = document.createElement('button');
            deleteBtn.type = 'button';
            deleteBtn.className = 'dl-win-btn icon-btn danger';
            deleteBtn.innerHTML = TRASH_SVG;
            deleteBtn.title = 'Move file to Trash';
            deleteBtn.setAttribute('aria-label', 'Move file to Trash');
            deleteBtn.dataset.dlAction = 'delete';
            deleteBtn.dataset.dlId = item.id;

            actions.appendChild(openBtn);
            actions.appendChild(revealBtn);
            actions.appendChild(deleteBtn);
          } else {
            const retryBtn = document.createElement('button');
            retryBtn.type = 'button';
            retryBtn.className = 'dl-win-btn';
            retryBtn.textContent = 'Retry';
            retryBtn.dataset.dlAction = 'retry';
            retryBtn.dataset.dlId = item.id;
            actions.appendChild(retryBtn);
          }

          const rmBtn = document.createElement('button');
          rmBtn.type = 'button';
          rmBtn.className = 'dl-win-btn ghost';
          rmBtn.textContent = '×';
          rmBtn.title = 'Remove from history';
          rmBtn.setAttribute('aria-label', 'Remove from history');
          rmBtn.dataset.dlAction = 'remove';
          rmBtn.dataset.dlId = item.id;
          actions.appendChild(rmBtn);
        }

        nextCard.appendChild(main);
        nextCard.appendChild(actions);
        if (card) {
          card.replaceWith(nextCard);
        } else if (prevNode) {
          prevNode.after(nextCard);
        } else {
          listEl.appendChild(nextCard);
        }
        card = nextCard;
      }

      if (prevNode) {
        if (prevNode.nextElementSibling !== card) prevNode.after(card);
      } else if (listEl.querySelector('.dl-win-card') !== card) {
        listEl.prepend(card);
      }
      prevNode = card;
    }

    for (const [id, node] of existingCards.entries()) {
      if (!keptIds.has(id)) node.remove();
    }
  }

  listEl?.addEventListener('click', e => {
    const btn = e.target?.closest?.('[data-dl-action]');
    if (!btn) return;
    const action = btn.dataset.dlAction;
    const id = btn.dataset.dlId;
    if (!id) return;
    if (action === 'pause') {
      void invoke('chrome_pause_download', { id }).catch(() => {});
    } else if (action === 'resume') {
      void invoke('chrome_resume_download', { id }).catch(() => {});
    } else if (action === 'cancel') {
      void invoke('chrome_cancel_download', { id }).catch(() => {});
    } else if (action === 'open') {
      void invoke('chrome_open_downloaded_file', { id }).catch(() => {});
    } else if (action === 'reveal') {
      void invoke('chrome_reveal_downloaded_file', { id }).catch(() => {});
    } else if (action === 'retry') {
      void invoke('chrome_retry_download', { id }).catch(() => {});
    } else if (action === 'delete') {
      void invoke('chrome_delete_downloaded_file', { id }).catch(() => {});
    } else if (action === 'remove') {
      void invoke('chrome_remove_download', { id }).catch(() => {});
    }
  });

  searchInput?.addEventListener('input', () => {
    if (lastSnap) render(lastSnap);
  });

  openFolderBtn?.addEventListener('click', () => {
    void invoke('chrome_reveal_downloads_folder').catch(() => {});
  });

  clearBtn?.addEventListener('click', () => {
    void invoke('chrome_clear_completed_downloads').catch(() => {});
  });

  headerEl?.addEventListener('dblclick', e => {
    if (e.target?.closest?.('button, input, a')) return;
    void currentWindow?.toggleMaximize?.().catch(() => {});
  });

  window.addEventListener('keydown', e => {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      searchInput?.focus();
      searchInput?.select();
    } else if (e.key === 'Escape' && searchInput?.value) {
      e.preventDefault();
      searchInput.value = '';
      if (lastSnap) render(lastSnap);
    }
  });

  void listen('downloads-state', event => render(event.payload));
  void invoke('chrome_get_downloads').then(render).catch(() => {});
})();
