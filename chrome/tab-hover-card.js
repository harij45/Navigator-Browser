(() => {
  const { invoke } = window.__TAURI__.core;
  const { internalKindFromUrl, tabIconKind, formatTabTitle } = window.WBUtils;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const iconEl = document.getElementById('thcIcon');
  const titleEl = document.getElementById('thcTitle');
  const domainEl = document.getElementById('thcDomain');
  const badgeEl = document.getElementById('thcBadge');
  const bookmarkBtn = document.getElementById('thcBookmarkBtn');
  const bookmarkLabel = document.getElementById('thcBookmarkLabel');
  const splitBtn = document.getElementById('thcSplitBtn');
  const splitIcon = document.getElementById('thcSplitIcon');
  const splitLabel = document.getElementById('thcSplitLabel');
  const muteBtn = document.getElementById('thcMuteBtn');
  const muteIcon = document.getElementById('thcMuteIcon');
  const closeBtn = document.getElementById('thcCloseBtn');

  const FALLBACK_ICONS = {
    home: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 10.5L12 3l9 7.5"></path><path d="M5 9.5V20a1 1 0 0 0 1 1h4v-6h4v6h4a1 1 0 0 0 1-1V9.5"></path></svg>',
    history: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"></circle><polyline points="12 7 12 12 15.5 14"></polyline></svg>',
    bookmarks: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z"></path></svg>',
    passwords: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="11" width="18" height="11" rx="2"></rect><path d="M7 11V7a5 5 0 0 1 10 0v4"></path></svg>',
    extensions: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M19.439 7.85c-.049.322.059.648.289.878l1.568 1.568c.47.47.706 1.087.706 1.704s-.235 1.233-.706 1.704l-1.611 1.611a.98.98 0 0 1-.837.276c-.47-.07-.802-.48-.968-.925a2.501 2.501 0 1 0-3.214 3.214c.446.166.855.497.925.968a.979.979 0 0 1-.276.837l-1.61 1.61a2.404 2.404 0 0 1-1.705.707 2.402 2.402 0 0 1-1.704-.706l-1.568-1.568a1.026 1.026 0 0 0-.877-.29c-.493.074-.84.504-1.02.968a2.5 2.5 0 1 1-3.237-3.237c.464-.18.894-.527.967-1.02a1.026 1.026 0 0 0-.289-.877l-1.568-1.568A2.402 2.402 0 0 1 1.998 12c0-.617.236-1.234.706-1.704L4.23 8.77c.24-.24.581-.353.917-.303.515.077.877.528 1.073 1.01a2.5 2.5 0 1 0 3.259-3.259c-.482-.196-.933-.558-1.01-1.073-.05-.336.062-.676.303-.917l1.525-1.525A2.402 2.402 0 0 1 12 1.998c.617 0 1.234.236 1.704.706l1.568 1.568c.23.23.556.338.877.29.493-.074.84-.504 1.02-.968a2.5 2.5 0 1 1 3.237 3.237c-.464.18-.894.527-.967 1.02z"></path></svg>',
    settings: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"></circle><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.01a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51h.01a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.01a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"></path></svg>',
    private: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2 12h20"></path><path d="M5 12l2-7h10l2 7"></path><circle cx="8" cy="16.5" r="2.5"></circle><circle cx="16" cy="16.5" r="2.5"></circle><path d="M10.5 16.5h3"></path></svg>',
    web: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9.5"></circle><line x1="2.5" y1="12" x2="21.5" y2="12"></line><path d="M12 2.5a14.5 14.5 0 0 1 0 19 14.5 14.5 0 0 1 0-19z"></path></svg>',
  };

  const SPLIT_ADD_SVG =
    '<svg width="13.5" height="13.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4.5" width="18" height="15" rx="2.5"></rect><line x1="12" y1="4.5" x2="12" y2="19.5"></line><rect x="12" y="4.5" width="9" height="15" rx="2" fill="currentColor" opacity="0.65" stroke="none"></rect></svg>';
  const SPLIT_REMOVE_SVG =
    '<svg width="13.5" height="13.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="4.5" width="18" height="15" rx="2.5"></rect><line x1="12" y1="4.5" x2="12" y2="19.5" stroke-dasharray="2.5 2.5"></line></svg>';
  const AUDIO_ON_SVG =
    '<svg width="13.5" height="13.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"></polygon><path d="M15.54 8.46a5 5 0 0 1 0 7.07"></path></svg>';
  const AUDIO_MUTED_SVG =
    '<svg width="13.5" height="13.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"></polygon><line x1="23" y1="9" x2="17" y2="15"></line><line x1="17" y1="9" x2="23" y2="15"></line></svg>';

  let currentPayload = null;
  let cardHovered = false;

  function formatDomain(tab, isPrivate) {
    if (!tab || !tab.url) return isPrivate ? 'Private Tab' : 'Browser Home';
    if (internalKindFromUrl(tab.url)) return `navigator://${tab.url.replace(/^navigator:\/\//i, '')}`;
    try {
      const u = new URL(tab.url);
      if (u.protocol === 'file:') return 'Local file';
      return u.hostname.replace(/^www\./i, '') || tab.url;
    } catch {
      return tab.url;
    }
  }

  function renderIcon(tab, isPrivate) {
    if (!iconEl) return;
    const kind = tabIconKind(tab, isPrivate);
    iconEl.className = `thc-icon kind-${kind}`;
    if (kind !== 'web') {
      iconEl.innerHTML = FALLBACK_ICONS[kind] || FALLBACK_ICONS.web;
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
    iconEl.innerHTML = FALLBACK_ICONS.web;
    if (!candidates.length) return;
    const img = document.createElement('img');
    img.className = 'thc-favicon-img';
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
        iconEl.replaceChildren(img);
      } else {
        tryNext();
      }
    });
    img.addEventListener('error', tryNext);
    tryNext();
  }

  function renderCard(payload) {
    if (!payload || !payload.tab) return;
    currentPayload = payload;
    const {
      tab,
      isPrivate,
      isBookmarked,
      canBookmark,
      inActiveSplit,
      canAddToSplit,
      maxSplitPanes,
      canClose,
    } = payload;
    document.body.dataset.private = isPrivate ? 'true' : 'false';

    renderIcon(tab, Boolean(isPrivate));
    if (titleEl) titleEl.textContent = formatTabTitle(tab, Boolean(isPrivate));
    if (domainEl) domainEl.textContent = formatDomain(tab, Boolean(isPrivate));

    if (badgeEl) {
      let badgeText = '';
      if (tab.sleeping) badgeText = 'Sleeping';
      else if (inActiveSplit) badgeText = 'Split';
      else if (tab.muted) badgeText = 'Muted';
      else if (tab.audible) badgeText = 'Audio';
      badgeEl.textContent = badgeText;
      badgeEl.hidden = !badgeText;
    }

    if (bookmarkBtn) {
      bookmarkBtn.disabled = !canBookmark;
      bookmarkBtn.classList.toggle('is-active', Boolean(isBookmarked));
      bookmarkBtn.setAttribute('aria-pressed', String(Boolean(isBookmarked)));
      bookmarkBtn.title = isBookmarked ? 'Edit bookmark' : 'Bookmark tab';
      if (bookmarkLabel) bookmarkLabel.textContent = isBookmarked ? 'Saved' : 'Save';
    }

    if (splitBtn) {
      splitBtn.classList.toggle('is-active', Boolean(inActiveSplit));
      if (inActiveSplit) {
        splitBtn.disabled = false;
        if (splitIcon) splitIcon.innerHTML = SPLIT_REMOVE_SVG;
        if (splitLabel) splitLabel.textContent = 'Unsplit';
        splitBtn.title = 'Remove from Split View';
      } else if (canAddToSplit) {
        splitBtn.disabled = false;
        if (splitIcon) splitIcon.innerHTML = SPLIT_ADD_SVG;
        if (splitLabel) splitLabel.textContent = 'Split';
        splitBtn.title = 'Add to Split View';
      } else {
        splitBtn.disabled = true;
        if (splitIcon) splitIcon.innerHTML = SPLIT_ADD_SVG;
        if (splitLabel) splitLabel.textContent = 'Split';
        splitBtn.title = tab.pinned
          ? 'Unpin tab to use Split View'
          : `Split View supports up to ${maxSplitPanes || 3} panes`;
      }
      splitBtn.setAttribute('aria-label', splitBtn.title);
    }

    if (muteBtn) {
      const showAudio = Boolean(tab.url && (tab.audible || tab.muted));
      muteBtn.hidden = !showAudio;
      if (showAudio) {
        const muted = Boolean(tab.muted);
        muteBtn.classList.toggle('is-active', muted);
        if (muteIcon) muteIcon.innerHTML = muted ? AUDIO_MUTED_SVG : AUDIO_ON_SVG;
        muteBtn.title = muted ? 'Unmute tab' : 'Mute tab';
        muteBtn.setAttribute('aria-label', muteBtn.title);
      }
    }

    if (closeBtn) {
      closeBtn.hidden = !canClose;
    }
  }

  bookmarkBtn?.addEventListener('click', () => {
    const tid = currentPayload?.tab?.id;
    if (!tid || bookmarkBtn.disabled) return;
    cardHovered = false;
    void invoke('chrome_open_bookmark_popover', {
      tabId: tid,
      anchorX: null,
    }).catch(() => {});
  });

  splitBtn?.addEventListener('click', () => {
    const tid = currentPayload?.tab?.id;
    if (!tid || splitBtn.disabled) return;
    const cmd = currentPayload?.inActiveSplit ? 'chrome_unsplit_tab' : 'chrome_split_tabs';
    void invoke(cmd, { tabId: tid }).catch(() => {});
    cardHovered = false;
    void invoke('chrome_hide_tab_hover_card').catch(() => {});
  });

  muteBtn?.addEventListener('click', () => {
    const tid = currentPayload?.tab?.id;
    if (!tid) return;
    void invoke('chrome_toggle_tab_mute', { tabId: tid })
      .then(() => {
        if (currentPayload?.tab) {
          currentPayload.tab.muted = !currentPayload.tab.muted;
          renderCard(currentPayload);
        }
      })
      .catch(() => {});
  });

  closeBtn?.addEventListener('click', () => {
    const tid = currentPayload?.tab?.id;
    if (!tid) return;
    cardHovered = false;
    void invoke('chrome_close_tab', { tabId: tid }).catch(() => {});
    void invoke('chrome_hide_tab_hover_card').catch(() => {});
  });

  function notifyCardHovered(next, force = false) {
    if (!force && cardHovered === next) return;
    cardHovered = next;
    void invoke('chrome_tab_hover_card_hover', { source: 'card', hovered: next }).catch(() => {});
  }

  const markInForce = () => notifyCardHovered(true, true);
  const markInSoft = () => notifyCardHovered(true, false);
  const markOut = () => notifyCardHovered(false, true);

  document.documentElement.addEventListener('pointerenter', markInForce);
  document.documentElement.addEventListener('mouseenter', markInForce);
  document.documentElement.addEventListener('pointermove', markInSoft, { passive: true });
  document.documentElement.addEventListener('mousemove', markInSoft, { passive: true });
  document.documentElement.addEventListener('pointerleave', markOut);
  document.documentElement.addEventListener('mouseleave', markOut);

  window.addEventListener('keydown', e => {
    if (e.key === 'Escape') {
      cardHovered = false;
      void invoke('chrome_hide_tab_hover_card').catch(() => {});
    }
  });

  void listen('tab-hover-card-data', event => renderCard(event.payload));
})();
