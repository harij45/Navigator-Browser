(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const shell = document.getElementById('menuPopoverShell');
  const reopenBtn = document.getElementById('menuReopenTab');
  const findBtn = document.getElementById('menuFind');
  const savePageBtn = document.getElementById('menuSavePage');
  const printBtn = document.getElementById('menuPrint');
  const shareBtn = document.getElementById('menuShare');
  const toggleBookmarkBtn = document.getElementById('menuToggleBookmark');
  const bookmarkLabel = document.getElementById('menuBookmarkLabel');
  const bookmarksBarLabel = document.getElementById('menuBookmarksBarLabel');
  const readerBtn = document.getElementById('menuReaderMode');
  const readerLabel = document.getElementById('menuReaderLabel');
  const devToolsBtn = document.getElementById('menuDevTools');
  const aboutBtn = document.getElementById('menuAboutItem');
  const aboutLabel = document.getElementById('menuAboutLabel');
  const updateBadge = document.getElementById('menuUpdateBadge');
  const extensionsSection = document.getElementById('menuExtensionsSection');
  const extensionsList = document.getElementById('menuExtensionsList');
  let resizeFrame = null;
  let lastRequestedHeight = null;

  function scheduleMenuResize(force = false) {
    if (force) lastRequestedHeight = null;
    if (resizeFrame !== null) return;
    resizeFrame = requestAnimationFrame(() => {
      resizeFrame = null;
      if (!shell) return;
      const top = shell.getBoundingClientRect().top;
      let bottom = 0;
      for (const child of shell.children) {
        if (child.hidden) continue;
        const rect = child.getBoundingClientRect();
        if (rect.height > 0) bottom = Math.max(bottom, rect.bottom - top + shell.scrollTop);
      }
      const padding = parseFloat(getComputedStyle(shell).paddingBottom) || 0;
      const height = Math.ceil(bottom + padding);
      if (height <= 0 || height === lastRequestedHeight) return;
      lastRequestedHeight = height;
      void invoke('chrome_resize_menu_popover', { height }).catch(() => {
        if (lastRequestedHeight === height) lastRequestedHeight = null;
      });
    });
  }

  const FALLBACK_EXT_SVG =
    '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M19.439 7.85c-.049.322.059.648.289.878l1.568 1.568c.47.47.706 1.087.706 1.704s-.235 1.233-.706 1.704l-1.611 1.611a.98.98 0 0 1-.837.276c-.47-.07-.802-.48-.968-.925a2.501 2.501 0 1 0-3.214 3.214c.446.166.855.497.925.968a.979.979 0 0 1-.276.837l-1.61 1.61a2.404 2.404 0 0 1-1.705.707 2.402 2.402 0 0 1-1.704-.706l-1.568-1.568a1.026 1.026 0 0 0-.877-.29c-.493.074-.84.504-1.02.968a2.5 2.5 0 1 1-3.237-3.237c.464-.18.894-.527.967-1.02a1.026 1.026 0 0 0-.289-.877l-1.568-1.568A2.402 2.402 0 0 1 1.998 12c0-.617.236-1.234.706-1.704L4.23 8.77c.24-.24.581-.353.917-.303.515.077.877.528 1.073 1.01a2.5 2.5 0 1 0 3.259-3.259c-.482-.196-.933-.558-1.01-1.073-.05-.336.062-.676.303-.917l1.525-1.525A2.402 2.402 0 0 1 12 1.998c.617 0 1.234.236 1.704.706l1.568 1.568c.23.23.556.338.877.29.493-.074.84-.504 1.02-.968a2.5 2.5 0 1 1 3.237 3.237c-.464.18-.894.527-.967 1.02z"></path></svg>';

  const OPTIONS_GEAR_SVG =
    '<svg width="12.5" height="12.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"></circle><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.09a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51h.09a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.09a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"></path></svg>';

  const PIN_ICON_SVG =
    '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="12" y1="17" x2="12" y2="22"></line><path d="M5 17h14v-1.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V6h1a2 2 0 0 0 0-4H8a2 2 0 0 0 0 4h1v4.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24Z"></path></svg>';

  let isPrivateWindow = false;
  let lastExtensionsPayload = null;

  function renderExtensions(payload) {
    if (!extensionsSection || !extensionsList) return;
    if (payload) lastExtensionsPayload = payload;
    const list = Array.isArray(lastExtensionsPayload?.extensions)
      ? lastExtensionsPayload.extensions.filter(
          ext => ext && (!isPrivateWindow || ext.allowedInPrivate === true)
        )
      : [];
    extensionsList.replaceChildren();
    extensionsSection.hidden = list.length === 0;
    for (const ext of list) {
      const row = document.createElement('div');
      row.className = 'menu-ext-row';

      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'menu-item menu-ext-item';
      btn.setAttribute('role', 'menuitem');
      btn.dataset.extPopupId = ext.id;
      btn.disabled = ext.enabled === false;
      btn.title = ext.name || 'Extension';

      const iconWrap = document.createElement('span');
      iconWrap.className = 'menu-item-icon menu-ext-icon';
      iconWrap.setAttribute('aria-hidden', 'true');
      if (typeof ext.iconDataUrl === 'string' && ext.iconDataUrl.startsWith('data:image/')) {
        const img = document.createElement('img');
        img.src = ext.iconDataUrl;
        img.alt = '';
        img.className = 'menu-ext-icon-img';
        iconWrap.appendChild(img);
      } else {
        iconWrap.innerHTML = FALLBACK_EXT_SVG;
      }

      const label = document.createElement('span');
      label.className = 'menu-item-label';
      label.textContent = ext.name || 'Extension';

      btn.append(iconWrap, label);
      if (typeof ext.badgeText === 'string' && ext.badgeText.trim()) {
        const badge = document.createElement('span');
        badge.className = 'menu-ext-badge';
        badge.textContent = ext.badgeText.trim().slice(0, 6);
        if (typeof ext.badgeBgColor === 'string' && ext.badgeBgColor.trim()) {
          badge.style.backgroundColor = ext.badgeBgColor.trim();
        }
        if (typeof ext.badgeTextColor === 'string' && ext.badgeTextColor.trim()) {
          badge.style.color = ext.badgeTextColor.trim();
        }
        btn.appendChild(badge);
      }
      row.appendChild(btn);

      const pinBtn = document.createElement('button');
      pinBtn.type = 'button';
      pinBtn.className = `menu-ext-opts-btn menu-ext-pin-btn${ext.pinned ? ' is-pinned' : ''}`;
      pinBtn.dataset.extPinId = ext.id;
      pinBtn.dataset.extPinned = ext.pinned ? 'true' : 'false';
      pinBtn.title = ext.pinned ? 'Unpin from toolbar' : 'Pin to toolbar';
      pinBtn.setAttribute('aria-label', ext.pinned ? 'Unpin from toolbar' : 'Pin to toolbar');
      pinBtn.innerHTML = PIN_ICON_SVG;
      row.appendChild(pinBtn);

      if (ext.hasOptionsPage) {
        const optsBtn = document.createElement('button');
        optsBtn.type = 'button';
        optsBtn.className = 'menu-ext-opts-btn';
        optsBtn.dataset.extOptionsId = ext.id;
        optsBtn.title = `${ext.name || 'Extension'} Options`;
        optsBtn.setAttribute('aria-label', `${ext.name || 'Extension'} Options`);
        optsBtn.innerHTML = OPTIONS_GEAR_SVG;
        row.appendChild(optsBtn);
      }

      extensionsList.appendChild(row);
    }
    scheduleMenuResize(true);
  }

  function isInternalUrl(raw) {
    const clean = String(raw || '').trim().toLowerCase();
    return clean.startsWith('navigator://');
  }

  function renderState(snap) {
    if (!snap) return;
    document.body.dataset.private = snap.isPrivate ? 'true' : 'false';
    const nextPrivate = Boolean(snap.isPrivate);
    if (nextPrivate !== isPrivateWindow) {
      isPrivateWindow = nextPrivate;
      renderExtensions(lastExtensionsPayload);
    }
    const historyBtn = document.querySelector('.menu-item[data-action="history"]');
    if (historyBtn) historyBtn.disabled = Boolean(snap.isPrivate);
    const active = snap.activeTab || {};
    const hasUrl = Boolean(active.url);
    const isWeb = hasUrl && !isInternalUrl(active.url);

    if (reopenBtn) reopenBtn.disabled = !snap.canReopenClosedTab;
    if (findBtn) findBtn.disabled = !hasUrl;
    if (savePageBtn) savePageBtn.disabled = !isWeb;
    if (printBtn) printBtn.disabled = !hasUrl;
    if (shareBtn) shareBtn.disabled = !isWeb;
    if (toggleBookmarkBtn) toggleBookmarkBtn.disabled = !isWeb;
    if (readerBtn) readerBtn.disabled = !isWeb;
    if (readerLabel) {
      readerLabel.textContent = active.readerMode ? 'Exit Reader Mode' : 'Reader Mode';
    }
    if (devToolsBtn) devToolsBtn.disabled = !isWeb;
    if (bookmarkLabel) {
      bookmarkLabel.textContent = snap.activeTabBookmarked
        ? 'Edit Bookmark…'
        : 'Bookmark This Page';
    }
    if (bookmarksBarLabel) {
      bookmarksBarLabel.textContent = snap.showBookmarksBar
        ? 'Hide Bookmarks Bar'
        : 'Show Bookmarks Bar';
    }
    scheduleMenuResize();
  }

  async function runAction(action) {
    try {
      await invoke('chrome_hide_menu_popover');
      switch (action) {
        case 'new-tab':
          await invoke('chrome_new_tab');
          break;
        case 'new-window':
          await invoke('chrome_new_window');
          break;
        case 'new-private-window':
          await invoke('chrome_new_private_window');
          break;
        case 'reopen-tab':
          await invoke('chrome_reopen_closed_tab');
          break;
        case 'search-tabs':
          await invoke('chrome_open_tab_search');
          break;
        case 'toggle-bookmarks-bar':
          await invoke('chrome_toggle_bookmarks_bar');
          break;
        case 'history':
          await invoke('chrome_open_internal_page', { page: 'history' });
          break;
        case 'bookmarks':
          await invoke('chrome_open_internal_page', { page: 'bookmarks' });
          break;
        case 'passwords':
          await invoke('chrome_open_internal_page', { page: 'passwords' });
          break;
        case 'save-page':
          await invoke('chrome_save_active_page');
          break;
        case 'print':
          await invoke('chrome_print_active_tab');
          break;
        case 'share-page':
          await invoke('chrome_share_active_page', { anchorX: null, anchorY: null });
          break;
        case 'downloads':
          await invoke('chrome_open_downloads_window');
          break;
        case 'performance':
          await invoke('chrome_open_performance_window');
          break;
        case 'extensions':
          await invoke('chrome_open_internal_page', { page: 'extensions' });
          break;
        case 'find':
          await invoke('chrome_open_find_bar');
          break;
        case 'toggle-bookmark':
          await invoke('chrome_open_bookmark_popover', { tabId: null, anchorX: null });
          break;
        case 'reader-mode':
          await invoke('chrome_toggle_reader_mode');
          break;
        case 'devtools':
          await invoke('chrome_open_devtools');
          break;
        case 'settings':
          await invoke('chrome_open_internal_page', { page: 'settings' });
          break;
        case 'about':
          await invoke('chrome_open_about_window');
          break;
      }
    } catch (err) {
      console.error(err);
    }
  }

  shell?.addEventListener('click', e => {
    const pinBtn = e.target?.closest?.('.menu-ext-pin-btn[data-ext-pin-id]');
    if (pinBtn) {
      const id = pinBtn.dataset.extPinId;
      const nextPinned = pinBtn.dataset.extPinned !== 'true';
      if (id) {
        void invoke('chrome_pin_web_extension', { id, pinned: nextPinned }).catch(err =>
          console.error(err)
        );
      }
      return;
    }
    const optsBtn = e.target?.closest?.('.menu-ext-opts-btn[data-ext-options-id]');
    if (optsBtn) {
      const id = optsBtn.dataset.extOptionsId;
      if (id) {
        void invoke('chrome_open_extension_options', { id }).catch(err => console.error(err));
      }
      return;
    }
    const extBtn = e.target?.closest?.('.menu-item[data-ext-popup-id]');
    if (extBtn && !extBtn.disabled) {
      const id = extBtn.dataset.extPopupId;
      if (id) {
        void invoke('chrome_open_extension_popup', { id }).catch(err => console.error(err));
      }
      return;
    }
    const btn = e.target?.closest?.('.menu-item[data-action]');
    if (!btn || btn.disabled) return;
    void runAction(btn.dataset.action);
  });

  window.addEventListener('keydown', e => {
    if (e.key === 'Escape') {
      e.preventDefault();
      void invoke('chrome_hide_menu_popover').catch(() => {});
      return;
    }
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      const items = [...shell.querySelectorAll('.menu-item:not(:disabled)')].filter(
        el => !el.closest('[hidden]')
      );
      if (!items.length) return;
      const cur = items.indexOf(document.activeElement);
      const next = e.key === 'ArrowDown'
        ? (cur + 1 + items.length) % items.length
        : (cur - 1 + items.length) % items.length;
      items[next]?.focus();
    }
  });

  window.addEventListener('focus', () => {
    void invoke('chrome_get_menu_extensions').then(renderExtensions).catch(() => {});
    void invoke('chrome_get_updater_state').then(renderUpdater).catch(() => {});
  });

  window.addEventListener('resize', () => scheduleMenuResize(true));

  window.addEventListener('blur', () => {
    void invoke('chrome_hide_menu_popover').catch(() => {});
  });

  function renderUpdater(snap) {
    if (!aboutBtn || !aboutLabel || !updateBadge) return;
    const isReady = snap?.status === 'ready';
    const hasUpdate = snap?.status === 'available';
    const downloading =
      snap?.status === 'downloading' ||
      snap?.status === 'verifying' ||
      snap?.status === 'installing';
    aboutBtn.classList.toggle('is-update-highlight', isReady || hasUpdate || downloading);
    if (isReady) {
      aboutLabel.textContent = 'Restart to Update';
      updateBadge.textContent = 'Ready';
      updateBadge.classList.add('is-hot');
    } else if (hasUpdate) {
      aboutLabel.textContent = snap.latestVersion
        ? `Update to v${snap.latestVersion}`
        : 'Update Available';
      updateBadge.textContent = 'New';
      updateBadge.classList.add('is-hot');
    } else if (downloading) {
      aboutLabel.textContent =
        snap?.status === 'installing'
          ? 'Restarting…'
          : snap?.status === 'verifying'
            ? 'Preparing Update…'
            : 'Downloading Update…';
      updateBadge.textContent = `${Math.round((Number(snap?.progress) || 0) * 100)}%`;
      updateBadge.classList.add('is-hot');
    } else {
      aboutLabel.textContent = 'About & Updates';
      updateBadge.textContent = snap?.currentVersion ? `v${snap.currentVersion}` : 'Update';
      updateBadge.classList.remove('is-hot');
    }
    scheduleMenuResize();
  }

  void listen('chrome-state', event => renderState(event.payload));
  void listen('menu-extensions', event => renderExtensions(event.payload));
  void listen('updater-state-changed', event => renderUpdater(event.payload));
  void invoke('chrome_get_state').then(renderState).catch(() => {});
  void invoke('chrome_get_menu_extensions').then(renderExtensions).catch(() => {});
  void invoke('chrome_get_updater_state').then(renderUpdater).catch(() => {});
})();
