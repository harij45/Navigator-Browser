(() => {
  const { invoke } = window.__TAURI__.core;
  const { internalKindFromUrl, tabIconKind, formatTabTitle } = window.WBUtils;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const listEl = document.getElementById('tabPopoverList');
  const countEl = document.getElementById('tabPopoverCount');
  const killAllBtn = document.getElementById('tabPopoverKillAll');

  const TAB_ICONS = {
    home: '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 10.5L12 3l9 7.5"></path><path d="M5 9.5V20a1 1 0 0 0 1 1h4v-6h4v6h4a1 1 0 0 0 1-1V9.5"></path></svg>',
    history: '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"></circle><polyline points="12 7 12 12 15.5 14"></polyline></svg>',
    bookmarks: '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z"></path></svg>',
    extensions: '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M19.439 7.85c-.049.322.059.648.289.878l1.568 1.568c.47.47.706 1.087.706 1.704s-.235 1.233-.706 1.704l-1.611 1.611a.98.98 0 0 1-.837.276c-.47-.07-.802-.48-.968-.925a2.501 2.501 0 1 0-3.214 3.214c.446.166.855.497.925.968a.979.979 0 0 1-.276.837l-1.61 1.61a2.404 2.404 0 0 1-1.705.707 2.402 2.402 0 0 1-1.704-.706l-1.568-1.568a1.026 1.026 0 0 0-.877-.29c-.493.074-.84.504-1.02.968a2.5 2.5 0 1 1-3.237-3.237c.464-.18.894-.527.967-1.02a1.026 1.026 0 0 0-.289-.877l-1.568-1.568A2.402 2.402 0 0 1 1.998 12c0-.617.236-1.234.706-1.704L4.23 8.77c.24-.24.581-.353.917-.303.515.077.877.528 1.073 1.01a2.5 2.5 0 1 0 3.259-3.259c-.482-.196-.933-.558-1.01-1.073-.05-.336.062-.676.303-.917l1.525-1.525A2.402 2.402 0 0 1 12 1.998c.617 0 1.234.236 1.704.706l1.568 1.568c.23.23.556.338.877.29.493-.074.84-.504 1.02-.968a2.5 2.5 0 1 1 3.237 3.237c-.464.18-.894.527-.967 1.02z"></path></svg>',
    settings: '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"></circle><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.01a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51h.01a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.01a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"></path></svg>',
    private: '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2 12h20"></path><path d="M5 12l2-7h10l2 7"></path><circle cx="8" cy="16.5" r="2.5"></circle><circle cx="16" cy="16.5" r="2.5"></circle><path d="M10.5 16.5h3"></path></svg>',
    web: '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9.5"></circle><line x1="2.5" y1="12" x2="21.5" y2="12"></line><path d="M12 2.5a14.5 14.5 0 0 1 0 19 14.5 14.5 0 0 1 0-19z"></path></svg>',
  };

  const CLOSE_SVG = '<svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" aria-hidden="true"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>';
  const AUDIO_ON_SVG = '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"></polygon><path d="M15.54 8.46a5 5 0 0 1 0 7.07"></path><path d="M19.07 4.93a10 10 0 0 1 0 14.14"></path></svg>';
  const AUDIO_MUTED_SVG = '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"></polygon><line x1="23" y1="9" x2="17" y2="15"></line><line x1="17" y1="9" x2="23" y2="15"></line></svg>';

  function renderPopoverIcon(container, tab, isPrivate) {
    const kind = tabIconKind(tab, isPrivate);
    if (tab.loading) {
      container.innerHTML = '<span class="tab-pill-dot"></span>';
      return;
    }
    if (kind !== 'web') {
      container.innerHTML = TAB_ICONS[kind] || TAB_ICONS.web;
      return;
    }
    const candidates = [];
    const primary = typeof tab.favicon === 'string' ? tab.favicon.trim() : '';
    if (primary) candidates.push(primary);
    try {
      const u = new URL(tab.url);
      if (u.protocol === 'http:' || u.protocol === 'https:') {
        const fb = `${u.origin}/favicon.ico`;
        if (fb !== primary) candidates.push(fb);
      }
    } catch {}
    container.innerHTML = TAB_ICONS.web;
    if (!candidates.length) return;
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
        container.replaceChildren(img);
      } else {
        tryNext();
      }
    });
    img.addEventListener('error', tryNext);
    tryNext();
  }

  function formatSubUrl(tab, isPrivate) {
    if (!tab || !tab.url) return isPrivate ? '' : 'Browser Home';
    if (internalKindFromUrl(tab.url)) return tab.url;
    try {
      const u = new URL(tab.url);
      const host = u.hostname.replace(/^www\./i, '');
      const path = u.pathname === '/' ? '' : u.pathname.replace(/\/$/, '');
      return `${host}${path}`;
    } catch {
      return tab.url;
    }
  }

  let lastPopoverSig = '';

  function render(snap) {
    if (!snap || !listEl) return;
    document.body.dataset.private = snap.isPrivate ? 'true' : 'false';
    const isPrivateWin = Boolean(snap.isPrivate);
    const tabs = Array.isArray(snap.tabs) ? snap.tabs : [];
    const activeId = snap.activeTabId || (tabs[0]?.id || '');
    const sig = `${isPrivateWin ? 'p' : 'n'}|${activeId}|${tabs.map(t => `${t.id}:${t.url}:${t.title}:${t.loading ? 1 : 0}:${t.audible ? 1 : 0}:${t.muted ? 1 : 0}:${t.favicon || ''}`).join(';')}`;
    if (sig === lastPopoverSig) return;
    lastPopoverSig = sig;
    const hasKillable = tabs.length > 1 || tabs.some(t => Boolean(t.url));

    if (countEl) countEl.textContent = String(tabs.length);
    if (killAllBtn) killAllBtn.hidden = !hasKillable;

    listEl.innerHTML = '';
    for (const tab of tabs) {
      const isActive = tab.id === activeId;
      const kind = tabIconKind(tab, isPrivateWin);
      const canClose = tabs.length > 1 || Boolean(tab.url);

      const row = document.createElement('div');
      row.className = `tab-popover-row${isActive ? ' is-active' : ''}`;
      row.setAttribute('role', 'menuitem');
      row.dataset.tabId = tab.id;

      const icon = document.createElement('span');
      icon.className = `tab-popover-icon kind-${kind}`;
      icon.setAttribute('aria-hidden', 'true');
      renderPopoverIcon(icon, tab, isPrivateWin);

      const copy = document.createElement('div');
      copy.className = 'tab-popover-copy';

      const title = document.createElement('div');
      title.className = 'tab-popover-name';
      title.textContent = formatTabTitle(tab, isPrivateWin);

      const subText = formatSubUrl(tab, isPrivateWin);
      copy.appendChild(title);
      if (subText) {
        const sub = document.createElement('div');
        sub.className = 'tab-popover-url';
        sub.textContent = subText;
        copy.appendChild(sub);
      }
      row.appendChild(icon);
      row.appendChild(copy);

      if (tab.url && (tab.audible || tab.muted)) {
        const muted = Boolean(tab.muted);
        const audioBtn = document.createElement('button');
        audioBtn.type = 'button';
        audioBtn.className = `tab-popover-audio${muted ? ' is-muted' : ''}`;
        audioBtn.title = muted ? 'Unmute tab' : 'Mute tab';
        audioBtn.setAttribute('aria-label', muted ? 'Unmute tab' : 'Mute tab');
        audioBtn.setAttribute('aria-pressed', String(muted));
        audioBtn.innerHTML = muted ? AUDIO_MUTED_SVG : AUDIO_ON_SVG;
        audioBtn.dataset.muteTabId = tab.id;
        row.appendChild(audioBtn);
      }

      if (canClose) {
        const closeBtn = document.createElement('button');
        closeBtn.type = 'button';
        closeBtn.className = 'tab-popover-close';
        closeBtn.title = tab.url ? 'Close & kill tab' : 'Close tab';
        closeBtn.setAttribute('aria-label', tab.url ? 'Close & kill tab' : 'Close tab');
        closeBtn.innerHTML = CLOSE_SVG;
        closeBtn.dataset.closeTabId = tab.id;
        row.appendChild(closeBtn);
      }

      listEl.appendChild(row);
    }
  }

  let popoverHovered = false;
  function notifyPopoverHovered(next, force = false) {
    if (!force && popoverHovered === next) return;
    popoverHovered = next;
    void invoke('chrome_tab_popover_hover', { source: 'popover', hovered: next }).catch(() => {});
  }

  listEl?.addEventListener('click', e => {
    const muteBtn = e.target?.closest?.('[data-mute-tab-id]');
    if (muteBtn) {
      e.preventDefault();
      e.stopPropagation();
      const tabId = muteBtn.dataset.muteTabId;
      if (tabId) {
        void invoke('chrome_toggle_tab_mute', { tabId }).catch(() => {});
      }
      return;
    }
    const closeBtn = e.target?.closest?.('[data-close-tab-id]');
    if (closeBtn) {
      e.preventDefault();
      e.stopPropagation();
      const tabId = closeBtn.dataset.closeTabId;
      if (tabId) {
        void invoke('chrome_close_tab', { tabId }).catch(() => {});
      }
      return;
    }
    const row = e.target?.closest?.('.tab-popover-row[data-tab-id]');
    if (row) {
      const tabId = row.dataset.tabId;
      if (tabId) {
        popoverHovered = false;
        void invoke('chrome_switch_tab', { tabId }).catch(() => {});
        void invoke('chrome_hide_tab_popover').catch(() => {});
      }
    }
  });

  killAllBtn?.addEventListener('click', () => {
    popoverHovered = false;
    void invoke('chrome_close_all_tabs').then(render).catch(() => {});
    void invoke('chrome_hide_tab_popover').catch(() => {});
  });

  // On macOS, an unfocused child WKWebView may drop initial mouseenter when the cursor
  // glides in from the toolbar; listen to pointer/mouse move + enter so hover never drops.
  const markEnteredForce = () => notifyPopoverHovered(true, true);
  const markEnteredSoft = () => notifyPopoverHovered(true, false);
  const markLeft = () => notifyPopoverHovered(false, true);

  document.documentElement.addEventListener('pointerenter', markEnteredForce);
  document.documentElement.addEventListener('mouseenter', markEnteredForce);
  document.documentElement.addEventListener('mouseover', markEnteredSoft, { passive: true });
  document.documentElement.addEventListener('pointermove', markEnteredSoft, { passive: true });
  document.documentElement.addEventListener('mousemove', markEnteredSoft, { passive: true });
  document.documentElement.addEventListener('pointerleave', markLeft);
  document.documentElement.addEventListener('mouseleave', markLeft);

  window.addEventListener('keydown', e => {
    if (e.key === 'Escape') {
      popoverHovered = false;
      void invoke('chrome_hide_tab_popover').catch(() => {});
    }
  });

  void listen('chrome-state', event => render(event.payload));
  void invoke('chrome_get_state').then(render).catch(() => {});
})();
