(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;

  const itemsEl = document.getElementById('dlToastItems');
  const openAllBtn = document.getElementById('dlToastOpenAll');

  const CLOSE_SVG = '<svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" aria-hidden="true"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>';
  const FILE_SVG = '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"></path><polyline points="14 2 14 8 20 8"></polyline></svg>';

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

  function pickToastItems(items) {
    if (!Array.isArray(items) || !items.length) return [];
    const active = items.filter(i => i.state === 'downloading' || i.state === 'paused');
    if (active.length > 1) return active.slice(0, 2);
    if (active.length === 1) return [active[0]];
    return [items[0]];
  }

  function render(snap) {
    if (!itemsEl) return;
    const picked = pickToastItems(snap?.items);
    if (!picked.length) {
      itemsEl.innerHTML = '';
      return;
    }

    const existingCards = new Map();
    for (const node of itemsEl.querySelectorAll('.dl-toast-item[data-dl-id]')) {
      existingCards.set(node.dataset.dlId, node);
    }
    const keptIds = new Set();
    let prevNode = null;

    for (const item of picked) {
      keptIds.add(item.id);
      const hasTotal = typeof item.totalBytes === 'number' && item.totalBytes > 0;
      const pct = hasTotal
        ? Math.min(100, Math.max(0, (item.downloadedBytes / item.totalBytes) * 100))
        : 0;
      const indeterminate = item.state === 'downloading' && !hasTotal;
      let metaText = '';
      if (item.state === 'downloading') {
        const downloadedNum = Number(item.downloadedBytes || 0);
        if (!hasTotal && downloadedNum === 0) {
          metaText = 'Starting…';
        } else {
          const sizeStr = hasTotal
            ? `${formatBytes(downloadedNum)} / ${formatBytes(item.totalBytes)}`
            : formatBytes(downloadedNum);
          const speedStr = item.speedBps > 0 ? `${formatBytes(item.speedBps)}/s` : '';
          const etaStr = formatEta(item.etaSeconds);
          metaText = [sizeStr, speedStr, etaStr].filter(Boolean).join(' · ');
        }
      } else if (item.state === 'paused') {
        const sizeStr = hasTotal
          ? `${formatBytes(Number(item.downloadedBytes || 0))} / ${formatBytes(item.totalBytes)}`
          : formatBytes(Number(item.downloadedBytes || 0));
        metaText = `Paused · ${sizeStr}`;
      } else if (item.state === 'completed') {
        const sizeStr = formatBytes(item.totalBytes || item.downloadedBytes);
        metaText = `Completed · ${sizeStr}`;
      } else if (item.state === 'canceled') {
        metaText = 'Canceled';
      } else {
        metaText = item.error || 'Download failed';
      }

      let card = existingCards.get(item.id);
      if (card && card.dataset.dlState === item.state) {
        const nameEl = card.querySelector('.dl-toast-name');
        const nextName = item.filename || 'download';
        if (nameEl && nameEl.textContent !== nextName) {
          nameEl.textContent = nextName;
          nameEl.title = nextName;
        }
        const fill = card.querySelector('.dl-progress-fill');
        if (fill) {
          fill.classList.toggle('is-indeterminate', indeterminate);
          if (!indeterminate) {
            fill.style.width = item.state === 'completed' ? '100%' : `${pct.toFixed(1)}%`;
          }
        }
        const metaEl = card.querySelector('.dl-toast-meta');
        if (metaEl && metaEl.textContent !== metaText) {
          metaEl.textContent = metaText;
          if (item.state === 'failed') metaEl.title = metaText;
        }
      } else {
        const nextCard = document.createElement('div');
        nextCard.className = `dl-toast-item state-${item.state}`;
        nextCard.dataset.dlId = item.id;
        nextCard.dataset.dlState = item.state;

        const top = document.createElement('div');
        top.className = 'dl-toast-top';

        const icon = document.createElement('span');
        icon.className = 'dl-toast-icon';
        icon.innerHTML = FILE_SVG;

        const name = document.createElement('span');
        name.className = 'dl-toast-name';
        name.textContent = item.filename || 'download';
        name.title = item.filename || '';

        const dismiss = document.createElement('button');
        dismiss.type = 'button';
        dismiss.className = 'dl-toast-dismiss';
        dismiss.title = 'Dismiss';
        dismiss.setAttribute('aria-label', 'Dismiss download notification');
        dismiss.innerHTML = CLOSE_SVG;
        dismiss.dataset.dismissToast = '1';

        top.appendChild(icon);
        top.appendChild(name);
        top.appendChild(dismiss);
        nextCard.appendChild(top);

        const bar = document.createElement('div');
        bar.className = 'dl-progress-track';
        const fill = document.createElement('div');
        fill.className = `dl-progress-fill${indeterminate ? ' is-indeterminate' : ''}`;
        if (!indeterminate) {
          fill.style.width = item.state === 'completed' ? '100%' : `${pct.toFixed(1)}%`;
        }
        bar.appendChild(fill);
        nextCard.appendChild(bar);

        const metaRow = document.createElement('div');
        metaRow.className = 'dl-toast-meta-row';

        const meta = document.createElement('span');
        meta.className = 'dl-toast-meta';
        meta.textContent = metaText;
        if (item.state === 'failed') meta.title = metaText;

        const actions = document.createElement('div');
        actions.className = 'dl-toast-actions';
        if (item.state === 'downloading') {
          const pauseBtn = document.createElement('button');
          pauseBtn.type = 'button';
          pauseBtn.className = 'dl-mini-btn';
          pauseBtn.textContent = 'Pause';
          pauseBtn.dataset.dlAction = 'pause';
          pauseBtn.dataset.dlId = item.id;
          actions.appendChild(pauseBtn);

          const cancelBtn = document.createElement('button');
          cancelBtn.type = 'button';
          cancelBtn.className = 'dl-mini-btn danger';
          cancelBtn.textContent = 'Cancel';
          cancelBtn.dataset.dlAction = 'cancel';
          cancelBtn.dataset.dlId = item.id;
          actions.appendChild(cancelBtn);
        } else if (item.state === 'paused') {
          const resumeBtn = document.createElement('button');
          resumeBtn.type = 'button';
          resumeBtn.className = 'dl-mini-btn';
          resumeBtn.textContent = 'Resume';
          resumeBtn.dataset.dlAction = 'resume';
          resumeBtn.dataset.dlId = item.id;
          actions.appendChild(resumeBtn);

          const cancelBtn = document.createElement('button');
          cancelBtn.type = 'button';
          cancelBtn.className = 'dl-mini-btn danger';
          cancelBtn.textContent = 'Cancel';
          cancelBtn.dataset.dlAction = 'cancel';
          cancelBtn.dataset.dlId = item.id;
          actions.appendChild(cancelBtn);
        } else if (item.state === 'completed') {
          const openBtn = document.createElement('button');
          openBtn.type = 'button';
          openBtn.className = 'dl-mini-btn';
          openBtn.textContent = 'Open';
          openBtn.dataset.dlAction = 'open';
          openBtn.dataset.dlId = item.id;

          const revealBtn = document.createElement('button');
          revealBtn.type = 'button';
          revealBtn.className = 'dl-mini-btn';
          revealBtn.textContent = 'Finder';
          revealBtn.dataset.dlAction = 'reveal';
          revealBtn.dataset.dlId = item.id;

          actions.appendChild(openBtn);
          actions.appendChild(revealBtn);
        } else {
          const retryBtn = document.createElement('button');
          retryBtn.type = 'button';
          retryBtn.className = 'dl-mini-btn';
          retryBtn.textContent = 'Retry';
          retryBtn.dataset.dlAction = 'retry';
          retryBtn.dataset.dlId = item.id;
          actions.appendChild(retryBtn);
        }

        metaRow.appendChild(meta);
        metaRow.appendChild(actions);
        nextCard.appendChild(metaRow);
        if (card) {
          card.replaceWith(nextCard);
        } else if (prevNode) {
          prevNode.after(nextCard);
        } else {
          itemsEl.appendChild(nextCard);
        }
        card = nextCard;
      }

      if (prevNode) {
        if (prevNode.nextElementSibling !== card) prevNode.after(card);
      } else if (itemsEl.firstElementChild !== card) {
        itemsEl.prepend(card);
      }
      prevNode = card;
    }

    for (const [id, node] of existingCards.entries()) {
      if (!keptIds.has(id)) node.remove();
    }
  }

  itemsEl?.addEventListener('click', e => {
    if (e.target?.closest?.('[data-dismiss-toast]')) {
      void invoke('chrome_hide_download_toast').catch(() => {});
      return;
    }
    const actBtn = e.target?.closest?.('[data-dl-action]');
    if (!actBtn) return;
    const action = actBtn.dataset.dlAction;
    const id = actBtn.dataset.dlId;
    if (!id) return;
    if (action === 'pause') {
      void invoke('chrome_pause_download', { id }).catch(() => {});
    } else if (action === 'resume') {
      void invoke('chrome_resume_download', { id }).catch(() => {});
    } else if (action === 'cancel') {
      void invoke('chrome_cancel_download', { id }).catch(() => {});
    } else if (action === 'open') {
      void invoke('chrome_open_downloaded_file', { id }).catch(() => {});
      void invoke('chrome_hide_download_toast').catch(() => {});
    } else if (action === 'reveal') {
      void invoke('chrome_reveal_downloaded_file', { id }).catch(() => {});
      void invoke('chrome_hide_download_toast').catch(() => {});
    } else if (action === 'retry') {
      void invoke('chrome_retry_download', { id }).catch(() => {});
    }
  });

  openAllBtn?.addEventListener('click', () => {
    void invoke('chrome_open_downloads_window').catch(() => {});
  });

  document.documentElement.addEventListener('mouseenter', () => {
    void invoke('chrome_download_toast_hover', { hovered: true }).catch(() => {});
  });
  document.documentElement.addEventListener('mouseleave', () => {
    void invoke('chrome_download_toast_hover', { hovered: false }).catch(() => {});
  });

  void listen('downloads-state', event => render(event.payload));
  void invoke('chrome_get_downloads').then(render).catch(() => {});
})();
