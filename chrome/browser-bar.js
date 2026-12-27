(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  // Pure helpers live in lib/wb-utils.js so they can be unit tested in Node.
  const {
    internalKindFromUrl,
    isWebTab,
    tabIconKind,
    getTabFaviconCandidates,
    formatDisplayUrl,
    formatTabTitle,
    mergeOmniboxItems,
    findUrlWordBoundaryLeft,
    findUrlWordBoundaryRight,
    computeUrlWindowDragZone,
  } = window.WBUtils;

  const browserBar = document.getElementById('browserBar');
  const bookmarksBar = document.getElementById('bookmarksBar');
  const navButtons = document.getElementById('navButtons');
  const siteNavGroup = document.getElementById('siteNavGroup');
  const homeBtn = document.getElementById('homeBtn');
  const backBtn = document.getElementById('backBtn');
  const forwardBtn = document.getElementById('forwardBtn');
  const reloadBtn = document.getElementById('reloadBtn');
  const tabStrip = document.getElementById('tabStrip');
  const activeTabWrap = document.getElementById('activeTabWrap');
  const activeTabIcon = document.getElementById('activeTabIcon');
  const activeTabActions = document.getElementById('activeTabActions');
  const activeTabSecurity = document.getElementById('activeTabSecurity');
  const activeTabZoom = document.getElementById('activeTabZoom');
  const activeTabBookmark = document.getElementById('activeTabBookmark');
  const activeTabAudio = document.getElementById('activeTabAudio');
  const activeTabClose = document.getElementById('activeTabClose');
  let selectedTabIds = new Set();
  let selectionAnchorId = null;

  function syncTabSelectionClasses() {
    if (activeTabWrap) {
      activeTabWrap.classList.toggle(
        'is-multi-selected',
        selectedTabIds.size > 1 && selectedTabIds.has(activeTabWrap.dataset.tabId || '')
      );
    }
    if (tabStrip) {
      for (const pill of tabStrip.querySelectorAll('.tab-pill[data-tab-id]')) {
        pill.classList.toggle(
          'is-multi-selected',
          selectedTabIds.size > 1 && selectedTabIds.has(pill.dataset.tabId || '')
        );
      }
    }
  }
  const newTabBtn = document.getElementById('newTabBtn');
  const downloadsBtn = document.getElementById('downloadsBtn');
  const downloadsActiveDot = document.getElementById('downloadsActiveDot');
  const privateBadge = document.getElementById('privateBadge');
  const menuBtn = document.getElementById('menuBtn');
  if (window.__WB_PRIVATE__ === true) {
    document.body.dataset.private = 'true';
    browserBar?.classList.add('is-private');
    if (privateBadge) privateBadge.hidden = false;
  }
  const urlForm = document.getElementById('urlForm');
  const urlInput = document.getElementById('urlInput');
  const urlWindowDragZone = document.getElementById('urlWindowDragZone');
  const loadingDot = document.getElementById('loadingDot');
  const urlLoadProgress = document.getElementById('urlLoadProgress');
  const tabDetachHint = document.getElementById('tabDetachHint');
  const tabDetachHintText = document.getElementById('tabDetachHintText');
  const tabMergeHint = document.getElementById('tabMergeHint');

  const reducedMotionQuery = window.matchMedia?.('(prefers-reduced-motion: reduce)');
  const prefersReducedMotion = () => Boolean(reducedMotionQuery?.matches);

  const TAB_MORPH_MS = 220;
  const TAB_MORPH_EASE = 'cubic-bezier(0.22, 1, 0.36, 1)';
  const TAB_MORPH_TRANSITION = [
    `flex-basis ${TAB_MORPH_MS}ms ${TAB_MORPH_EASE}`,
    `width ${TAB_MORPH_MS}ms ${TAB_MORPH_EASE}`,
    `padding-left ${TAB_MORPH_MS}ms ${TAB_MORPH_EASE}`,
    `padding-right ${TAB_MORPH_MS}ms ${TAB_MORPH_EASE}`,
    `margin-left ${TAB_MORPH_MS}ms ${TAB_MORPH_EASE}`,
    `margin-right ${TAB_MORPH_MS}ms ${TAB_MORPH_EASE}`,
    `border-left-width ${TAB_MORPH_MS}ms ${TAB_MORPH_EASE}`,
    `border-right-width ${TAB_MORPH_MS}ms ${TAB_MORPH_EASE}`,
    `opacity 160ms ease-out`,
    `transform ${TAB_MORPH_MS}ms ${TAB_MORPH_EASE}`,
  ].join(', ');

  let currentState = null;
  let editingUrl = false;
  let justFocusedUrl = false;
  let lastShowSiteControls = null;
  let lastActiveTabId = '';
  let lastActiveSplitGroupId = '';
  let lastLayoutSig = '';
  let lastStateSeq = 0;
  let lastRenderedTabs = [];
  let hasRenderedTabsOnce = false;
  let hasReadyClass = false;
  let knownTabIds = new Set();
  let activateTimer = null;
  let morphGen = 0;
  let morphTimer = null;
  let morphActive = false;
  let editingTargetAnchor = null;
  let homeHoverTimer = null;
  let progressFadeTimer = null;
  let activeIsLoading = false;
  const resolvedFaviconCache = new Map();
  const siblingSlideTimers = new WeakMap();
  let dragSettleTimer = null;
  let dragSettlingEls = [];
  let bookmarksBarVisible = false;
  let bookmarksBarLoaded = false;

  // Omnibox suggestion state
  let omniboxOpen = false;
  let omniboxSeq = 0;
  let omniboxDebounceTimer = null;
  let omniboxLocalItems = [];
  let omniboxRemoteItems = [];
  let omniboxMergedItems = [];
  let omniboxSelectedIndex = -1;
  let omniboxUserTyped = '';
  let omniboxHeader = '';
  let omniboxEngineLabel = 'DuckDuckGo';
  let omniboxIsComposing = false;
  let omniboxLastInputWasDelete = false;
  let suppressUrlFocusUntil = 0;
  let urlFocusOpenRaf = null;
  let urlFocusExplicit = false;
  let urlFocusSkipEmptySuggestions = false;

  // Tab drag-to-reorder, tear-off-to-new-window & single-tab window-drag state
  let tabDrag = null;
  let windowDragPending = null;
  let suppressTabClickUntil = 0;
  let skipNextFlipOrderSig = '';
  let pendingStateAfterDrag = null;
  let textMeasureCtx = null;
  let fullscreenTransitioning = false;
  let dragZoneRaf = null;

  function scheduleUrlWindowDragZone() {
    if (dragZoneRaf !== null) return;
    dragZoneRaf = requestAnimationFrame(() => {
      dragZoneRaf = null;
      updateUrlWindowDragZone();
    });
  }

  function measureUrlTextWidth(text) {
    if (!text) return 0;
    if (!textMeasureCtx) {
      const canvas = document.createElement('canvas');
      textMeasureCtx = canvas.getContext('2d');
    }
    if (!textMeasureCtx) return text.length * 7;
    const cs = urlInput ? window.getComputedStyle(urlInput) : null;
    const weight = cs?.fontWeight || '500';
    const size = cs?.fontSize || '12px';
    const family = cs?.fontFamily || '-apple-system, BlinkMacSystemFont, sans-serif';
    textMeasureCtx.font = `${weight} ${size} ${family}`;
    return textMeasureCtx.measureText(text).width;
  }

  function updateUrlWindowDragZone() {
    if (!urlWindowDragZone || !urlForm || !urlInput) return;
    if (editingUrl || tabDrag?.started) {
      urlWindowDragZone.hidden = true;
      return;
    }
    const formW = urlForm.clientWidth;
    if (!formW) {
      urlWindowDragZone.hidden = true;
      return;
    }
    const displayedText = urlInput.value || urlInput.placeholder || '';
    const textW = measureUrlTextWidth(displayedText);
    const leadingPad = urlInput.classList.contains('has-leading') ? 26 : 10;
    const rightActionsW = activeTabActions && !activeTabActions.hidden
      ? activeTabActions.offsetWidth
      : 0;
    const zone = computeUrlWindowDragZone({
      formWidth: formW,
      textWidth: textW,
      leadingPad,
      rightActionsWidth: rightActionsW,
    });
    if (!zone) {
      urlWindowDragZone.hidden = true;
      return;
    }
    urlWindowDragZone.style.left = `${zone.left}px`;
    urlWindowDragZone.style.right = `${zone.right}px`;
    urlWindowDragZone.hidden = false;
  }

  function clearLocalMergeHighlight() {
    tabStrip?.classList.remove('is-merge-target');
    if (tabMergeHint) tabMergeHint.hidden = true;
  }

  function startNativeWindowDrag() {
    suppressUrlFocusUntil = performance.now() + 300;
    clearLocalMergeHighlight();
    dismissUrlEditing(true);
    void invoke('chrome_hide_tab_popover').catch(() => {});
    void invoke('chrome_hide_menu_popover').catch(() => {});
    hideHoverCardNow();
    try {
      const winApi = window.__TAURI__?.window;
      if (winApi?.getCurrentWindow) {
        void winApi.getCurrentWindow().startDragging().catch(() => {});
        return;
      }
    } catch {}
    if (window.__TAURI_INTERNALS__?.invoke) {
      void window.__TAURI_INTERNALS__.invoke('plugin:window|start_dragging').catch(() => {});
    }
  }

  function cancelPendingUrlFocusOpen() {
    if (urlFocusOpenRaf !== null) {
      cancelAnimationFrame(urlFocusOpenRaf);
      urlFocusOpenRaf = null;
    }
  }

  function dismissUrlEditing(notifyBackend = true, animate = true) {
    cancelPendingUrlFocusOpen();
    closeOmnibox(notifyBackend);
    editingUrl = false;
    justFocusedUrl = false;
    setActiveTabEditingClass(false, animate);
    if (currentState?.activeTab?.url) {
      urlInput.value = formatDisplayUrl(currentState.activeTab.url);
    } else {
      urlInput.value = '';
    }
    updateUrlWindowDragZone();
    if (document.activeElement === urlInput) {
      urlInput.blur();
    }
    updateUrlWindowDragZone();
  }

  function focusUrlInputExplicit(options = {}) {
    const { skipEmptySuggestions = false } = options;
    if (!urlInput) return;
    suppressUrlFocusUntil = 0;
    cancelPendingUrlFocusOpen();
    const alreadyFocused = document.activeElement === urlInput;
    urlFocusExplicit = true;
    urlFocusSkipEmptySuggestions = Boolean(skipEmptySuggestions);
    editingUrl = true;
    setActiveTabEditingClass(true, true);
    const fullUrl = currentState?.activeTab?.url || '';
    urlInput.value = fullUrl;
    urlInput.focus({ preventScroll: true });
    urlInput.select();
    if (alreadyFocused) {
      urlFocusExplicit = false;
      const skip = urlFocusSkipEmptySuggestions;
      urlFocusSkipEmptySuggestions = false;
      omniboxUserTyped = urlInput.value;
      if (!skip) {
        requestOmniboxSuggestions('', { allowInline: false, caretAtEnd: false, isFocusEmpty: true });
      }
    }
  }

  // Prevent stuck WKWebView :hover, sticky button focus, and spurious urlInput re-focus across sibling webviews
  function markPointerInside() {
    document.body.classList.add('pointer-inside');
  }
  function clearPointerInside() {
    document.body.classList.remove('pointer-inside');
    document.documentElement.addEventListener('pointermove', markPointerInside, { once: true, passive: true });
  }
  document.documentElement.addEventListener('pointerenter', markPointerInside);
  document.documentElement.addEventListener('pointermove', markPointerInside, { once: true, passive: true });
  document.documentElement.addEventListener('mouseleave', clearPointerInside);
  window.addEventListener('blur', () => {
    clearPointerInside();
    cancelPendingUrlFocusOpen();
    cancelHoverCardTimer();
    windowDragPending = null;
    if (tabDrag) {
      finishTabDrag(null, true);
    }
    if (document.activeElement && typeof document.activeElement.blur === 'function') {
      document.activeElement.blur();
    }
  });
  // Capture-phase guard: pressing any toolbar button or non-input control must never trigger or flash urlInput suggestions
  browserBar?.addEventListener('mousedown', e => {
    const btn = e.target?.closest?.('button');
    if (btn) {
      suppressUrlFocusUntil = performance.now() + 280;
      // Avoid running a shrink morph on newTabBtn mousedown right before click opens a new tab
      dismissUrlEditing(true, btn !== newTabBtn);
      e.preventDefault();
      return;
    }
    const inActiveActions = Boolean(e.target?.closest?.('#activeTabActions'));
    const inActiveTabArea = !inActiveActions && Boolean(e.target?.closest?.('#activeTabWrap'));
    if (!inActiveTabArea) {
      suppressUrlFocusUntil = performance.now() + 280;
      if (editingUrl || omniboxOpen || document.activeElement === urlInput) {
        dismissUrlEditing(true);
      }
      return;
    }
    // Inside #activeTabWrap (not on an action button):
    // When not currently editing the URL, defer focus until pointerup so dragging moves
    // the window (right drag zone / single tab) or reorders/detaches the tab (multi-tab),
    // while clicking anywhere on the active tab starts typing immediately.
    if (e.button === 0 && !editingUrl) {
      e.preventDefault();
    } else if (e.button === 0 && editingUrl && e.target !== urlInput) {
      e.preventDefault();
      urlInput.focus({ preventScroll: true });
    }
  }, true);

  const TAB_ICONS = {
    home: '<svg width="11.5" height="11.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 10.5L12 3l9 7.5"></path><path d="M5 9.5V20a1 1 0 0 0 1 1h4v-6h4v6h4a1 1 0 0 0 1-1V9.5"></path></svg>',
    private: '<svg width="11.5" height="11.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2 12h20"></path><path d="M5 12l2-7h10l2 7"></path><circle cx="8" cy="16.5" r="2.5"></circle><circle cx="16" cy="16.5" r="2.5"></circle><path d="M10.5 16.5h3"></path></svg>',
    history: '<svg width="11.5" height="11.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"></circle><polyline points="12 7 12 12 15.5 14"></polyline></svg>',
    bookmarks: '<svg width="11.5" height="11.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z"></path></svg>',
    passwords: '<svg width="11.5" height="11.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="11" width="18" height="11" rx="2"></rect><path d="M7 11V7a5 5 0 0 1 10 0v4"></path></svg>',
    extensions: '<svg width="11.5" height="11.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M19.439 7.85c-.049.322.059.648.289.878l1.568 1.568c.47.47.706 1.087.706 1.704s-.235 1.233-.706 1.704l-1.611 1.611a.98.98 0 0 1-.837.276c-.47-.07-.802-.48-.968-.925a2.501 2.501 0 1 0-3.214 3.214c.446.166.855.497.925.968a.979.979 0 0 1-.276.837l-1.61 1.61a2.404 2.404 0 0 1-1.705.707 2.402 2.402 0 0 1-1.704-.706l-1.568-1.568a1.026 1.026 0 0 0-.877-.29c-.493.074-.84.504-1.02.968a2.5 2.5 0 1 1-3.237-3.237c.464-.18.894-.527.967-1.02a1.026 1.026 0 0 0-.289-.877l-1.568-1.568A2.402 2.402 0 0 1 1.998 12c0-.617.236-1.234.706-1.704L4.23 8.77c.24-.24.581-.353.917-.303.515.077.877.528 1.073 1.01a2.5 2.5 0 1 0 3.259-3.259c-.482-.196-.933-.558-1.01-1.073-.05-.336.062-.676.303-.917l1.525-1.525A2.402 2.402 0 0 1 12 1.998c.617 0 1.234.236 1.704.706l1.568 1.568c.23.23.556.338.877.29.493-.074.84-.504 1.02-.968a2.5 2.5 0 1 1 3.237 3.237c-.464.18-.894.527-.967 1.02z"></path></svg>',
    settings: '<svg width="11.5" height="11.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"></circle><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.01a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51h.01a1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.01a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"></path></svg>',
    about: '<svg width="11.5" height="11.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9.5"></circle><line x1="12" y1="16" x2="12" y2="12"></line><circle cx="12" cy="8.2" r="0.6" fill="currentColor"></circle></svg>',
    web: '<svg width="11.5" height="11.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9.5"></circle><line x1="2.5" y1="12" x2="21.5" y2="12"></line><path d="M12 2.5a14.5 14.5 0 0 1 0 19 14.5 14.5 0 0 1 0-19z"></path></svg>',
  };

  const RELOAD_SVG = '<svg width="13.5" height="13.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="23 4 23 10 17 10"></polyline><path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"></path></svg>';
  const STOP_SVG = '<svg width="13.5" height="13.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" aria-hidden="true"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>';
  const CLOSE_SVG = '<svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" aria-hidden="true"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>';
  const AUDIO_ON_SVG = '<svg width="11.5" height="11.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"></polygon><path class="audio-wave-inner" d="M15.54 8.46a5 5 0 0 1 0 7.07"></path><path class="audio-wave-outer" d="M19.07 4.93a10 10 0 0 1 0 14.14"></path></svg>';
  const AUDIO_MUTED_SVG = '<svg width="11.5" height="11.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"></polygon><line x1="23" y1="9" x2="17" y2="15"></line><line x1="17" y1="9" x2="23" y2="15"></line></svg>';

  function renderTabIconContent(container, tab, loading, isPrivate) {
    if (!container) return;
    const kind = tabIconKind(tab, isPrivate);
    if (loading) {
      if (container.dataset.iconKey !== 'loading') {
        container.innerHTML = '<span class="tab-pill-dot"></span>';
        container.dataset.iconKey = 'loading';
      }
      return;
    }
    if (kind !== 'web') {
      const key = `static:${kind}`;
      if (container.dataset.iconKey !== key) {
        container.innerHTML = TAB_ICONS[kind] || TAB_ICONS.web;
        container.dataset.iconKey = key;
      }
      return;
    }
    const candidates = getTabFaviconCandidates(tab);
    if (!candidates.length) {
      if (container.dataset.iconKey !== 'static:web') {
        container.innerHTML = TAB_ICONS.web;
        container.dataset.iconKey = 'static:web';
      }
      return;
    }
    const key = `web:${candidates.join('|')}`;
    if (container.dataset.iconKey === key) return;
    container.dataset.iconKey = key;

    const cachedSrc = resolvedFaviconCache.get(key);
    const orderedCandidates = cachedSrc && candidates.includes(cachedSrc)
      ? [cachedSrc, ...candidates.filter(c => c !== cachedSrc)]
      : candidates;

    const img = document.createElement('img');
    img.className = 'tab-favicon-img';
    img.alt = '';
    img.decoding = 'async';
    img.referrerPolicy = 'no-referrer';
    let idx = 0;
    let mounted = false;
    const recordCache = src => {
      if (resolvedFaviconCache.size >= 200) {
        const oldest = resolvedFaviconCache.keys().next().value;
        if (oldest !== undefined) resolvedFaviconCache.delete(oldest);
      }
      resolvedFaviconCache.set(key, src);
    };
    const mountImg = () => {
      if (mounted || container.dataset.iconKey !== key) return;
      mounted = true;
      recordCache(img.src);
      container.replaceChildren(img);
    };
    const tryNext = () => {
      if (container.dataset.iconKey !== key) return;
      if (idx >= orderedCandidates.length) {
        img.remove();
        if (!mounted) {
          container.innerHTML = TAB_ICONS.web;
        }
        return;
      }
      img.src = orderedCandidates[idx++];
      if (img.complete && img.naturalWidth > 0 && img.naturalHeight > 0) {
        mountImg();
      }
    };
    img.addEventListener('load', () => {
      if (container.dataset.iconKey !== key) return;
      if (img.naturalWidth > 0 && img.naturalHeight > 0) {
        mountImg();
      } else {
        tryNext();
      }
    });
    img.addEventListener('error', () => {
      tryNext();
    });
    tryNext();
    if (!mounted && container.dataset.iconKey === key) {
      container.innerHTML = TAB_ICONS.web;
    }
  }

  function syncAudioButton(btn, tab) {
    if (!btn) return false;
    const show = Boolean(tab?.url) && Boolean(tab?.audible || tab?.muted);
    btn.hidden = !show;
    if (!show) return false;
    const muted = Boolean(tab?.muted);
    const playing = Boolean(tab?.audible) && !muted;
    const stateKey = muted ? 'muted' : 'on';
    btn.classList.toggle('is-muted', muted);
    btn.classList.toggle('is-playing', playing);
    const label = muted ? 'Muted — Click to unmute' : 'Playing audio — Click to mute';
    if (btn.title !== label) btn.title = label;
    btn.setAttribute('aria-label', muted ? 'Unmute tab' : 'Mute tab');
    btn.setAttribute('aria-pressed', String(muted));
    if (btn.dataset.audioState !== stateKey) {
      btn.innerHTML = muted ? AUDIO_MUTED_SVG : AUDIO_ON_SVG;
      btn.dataset.audioState = stateKey;
    }
    return true;
  }

  function updateLoadProgressBar(progress, loading) {
    if (!urlLoadProgress) return;
    clearTimeout(progressFadeTimer);
    if (loading) {
      const p = Math.max(0.08, Math.min(0.95, Number(progress) || 0.12));
      urlLoadProgress.classList.remove('is-fading');
      urlLoadProgress.classList.add('is-active');
      urlLoadProgress.style.transform = `scaleX(${p})`;
      return;
    }
    if (Number(progress) >= 0.99 && urlLoadProgress.classList.contains('is-active')) {
      urlLoadProgress.style.transform = 'scaleX(1)';
      urlLoadProgress.classList.add('is-fading');
      progressFadeTimer = setTimeout(() => {
        urlLoadProgress.classList.remove('is-active', 'is-fading');
        urlLoadProgress.style.transform = 'scaleX(0)';
      }, 220);
    } else {
      urlLoadProgress.classList.remove('is-active', 'is-fading');
      urlLoadProgress.style.transform = 'scaleX(0)';
    }
  }

  function syncReloadStopButton(loading) {
    activeIsLoading = Boolean(loading);
    if (!reloadBtn) return;
    const key = activeIsLoading ? 'stop' : 'reload';
    if (reloadBtn.dataset.mode !== key) {
      reloadBtn.dataset.mode = key;
      reloadBtn.innerHTML = activeIsLoading ? STOP_SVG : RELOAD_SVG;
    }
    reloadBtn.classList.toggle('is-loading', activeIsLoading);
    const label = activeIsLoading ? 'Stop loading (Esc)' : 'Reload (⌘R)';
    reloadBtn.title = label;
    reloadBtn.setAttribute('aria-label', activeIsLoading ? 'Stop loading' : 'Reload');
  }

  function updateTabOverflow() {
    if (!tabStrip || tabStrip.hidden) return;
    const maxScroll = tabStrip.scrollWidth - tabStrip.clientWidth;
    if (maxScroll <= 2) {
      tabStrip.classList.remove('has-overflow-left', 'has-overflow-right');
      return;
    }
    tabStrip.classList.toggle('has-overflow-left', tabStrip.scrollLeft > 2);
    tabStrip.classList.toggle('has-overflow-right', tabStrip.scrollLeft < maxScroll - 2);
  }

  function updateTabDensity(tabCountOverride, stripWidthOverride) {
    if (!tabStrip || tabStrip.hidden) return;
    const count = typeof tabCountOverride === 'number'
      ? tabCountOverride
      : (Array.isArray(currentState?.tabs) ? currentState.tabs.length : 1);
    if (count <= 1) {
      tabStrip.dataset.density = 'single';
      updateTabOverflow();
      return;
    }
    const stripW = typeof stripWidthOverride === 'number' && stripWidthOverride > 0
      ? stripWidthOverride
      : tabStrip.clientWidth;
    if (!stripW) return;
    const inactiveCount = count - 1;
    const minActiveW = stripW >= 540 ? 210 : (stripW >= 340 ? 148 : 110);
    const availForInactive = stripW - minActiveW - inactiveCount * 4;
    const perInactive = availForInactive / inactiveCount;

    let nextDensity = 'icons';
    if (perInactive >= 86) nextDensity = 'full';
    else if (perInactive >= 56) nextDensity = 'compact';

    const densityChanged = tabStrip.dataset.density !== nextDensity;
    if (densityChanged) {
      tabStrip.dataset.density = nextDensity;
      requestAnimationFrame(updateTabOverflow);
    } else {
      updateTabOverflow();
    }
  }

  function clearTabMorphStyles(el) {
    if (!el) return;
    el.style.transition = '';
    el.style.flex = '';
    el.style.width = '';
    el.style.minWidth = '';
    el.style.maxWidth = '';
    el.style.paddingLeft = '';
    el.style.paddingRight = '';
    el.style.marginLeft = '';
    el.style.marginRight = '';
    el.style.borderLeftWidth = '';
    el.style.borderRightWidth = '';
    el.style.opacity = '';
    el.style.transform = '';
    el.classList.remove('is-entering-morph');
  }

  function clearSiteNavMorphStyles() {
    if (!siteNavGroup) return;
    siteNavGroup.style.transition = '';
    siteNavGroup.style.width = '';
    siteNavGroup.style.marginLeft = '';
    siteNavGroup.style.opacity = '';
    siteNavGroup.style.transform = '';
    siteNavGroup.style.visibility = '';
  }

  function getTargetSplitMarginLeft(el) {
    if (!el) return 0;
    return (el.classList.contains('is-split-mid') || el.classList.contains('is-split-last')) ? -4 : 0;
  }

  function syncUrlInputPlaceholder() {
    if (!urlInput) return;
    const isPrivate = Boolean(currentState?.isPrivate);
    const isCompactSplit = Boolean(activeTabWrap?.classList.contains('is-split-tab')) && !editingUrl;
    if (isCompactSplit) {
      urlInput.placeholder = isPrivate ? 'Private' : 'New Tab';
    } else {
      urlInput.placeholder = isPrivate ? 'Search privately or enter URL' : 'Search or enter URL';
    }
  }

  function finishTabMorphImmediately() {
    morphGen += 1;
    clearTimeout(morphTimer);
    morphTimer = null;
    morphActive = false;
    editingTargetAnchor = null;
    if (tabStrip) {
      tabStrip.classList.remove('is-morphing', 'is-scrolling-morph');
      for (const ghost of tabStrip.querySelectorAll('.tab-pill.is-closing-ghost, .tab-pill.is-closing')) {
        ghost.remove();
      }
      for (const pill of tabStrip.querySelectorAll('.tab-pill[data-tab-id]')) {
        clearTabMorphStyles(pill);
      }
    }
    clearTabMorphStyles(activeTabWrap);
    clearSiteNavMorphStyles();
  }

  function finishDragSettleImmediately() {
    clearTimeout(dragSettleTimer);
    dragSettleTimer = null;
    if (dragSettlingEls.length > 0) {
      for (const el of dragSettlingEls) {
        el.classList.remove('is-settling');
        el.style.transition = '';
        el.style.transform = '';
      }
      dragSettlingEls = [];
    }
  }

  function captureMorphBeforeSnapshot() {
    if (!tabStrip || tabStrip.hidden) return null;
    const stripRect = tabStrip.getBoundingClientRect();
    const rects = new Map();
    const orderMap = new Map();
    const orderedEls = getOrderedTabElements();
    orderedEls.forEach((el, idx) => {
      const id = el.dataset.tabId;
      if (!id) return;
      const r = el.getBoundingClientRect();
      const cs = window.getComputedStyle(el);
      const splitClasses = [];
      for (const cls of ['is-split-tab', 'is-split-active-group', 'is-split-first', 'is-split-mid', 'is-split-last']) {
        if (el.classList.contains(cls)) splitClasses.push(cls);
      }
      rects.set(id, {
        width: r.width,
        left: r.left - stripRect.left,
        marginLeft: parseFloat(cs.marginLeft) || 0,
        wasActive: el === activeTabWrap,
        splitClasses,
      });
      orderMap.set(id, idx);
    });

    const existingGhosts = [];
    for (const ghost of tabStrip.querySelectorAll('.tab-pill.is-closing-ghost')) {
      const r = ghost.getBoundingClientRect();
      const cs = window.getComputedStyle(ghost);
      const opacity = parseFloat(cs.opacity) || 0;
      if (r.width > 1 && opacity > 0.04) {
        existingGhosts.push({
          el: ghost,
          width: r.width,
          opacity,
          marginLeft: parseFloat(cs.marginLeft) || 0,
          marginRight: parseFloat(cs.marginRight) || 0,
          paddingLeft: parseFloat(cs.paddingLeft) || 0,
          paddingRight: parseFloat(cs.paddingRight) || 0,
          borderLeft: parseFloat(cs.borderLeftWidth) || 0,
          borderRight: parseFloat(cs.borderRightWidth) || 0,
          isFirst: Number(ghost.style.order || 0) === 0,
        });
      }
    }

    let navSnap = null;
    if (siteNavGroup) {
      const nr = siteNavGroup.getBoundingClientRect();
      const ncs = window.getComputedStyle(siteNavGroup);
      navSnap = {
        width: nr.width,
        marginLeft: parseFloat(ncs.marginLeft) || 0,
        opacity: parseFloat(ncs.opacity) || 0,
        transform: ncs.transform === 'none' ? 'translateX(0px)' : ncs.transform,
        visibility: nr.width > 0.5 ? 'visible' : ncs.visibility,
      };
    }

    return {
      rects,
      orderMap,
      orderedIds: orderedEls.map(el => el.dataset.tabId).filter(Boolean),
      existingGhosts,
      navSnap,
    };
  }

  function createClosingGhostForActiveTab(prevTab, oldIndex, splitClasses = []) {
    const ghost = document.createElement('div');
    ghost.className = 'tab-pill is-closing-ghost was-active';
    for (const cls of splitClasses) {
      ghost.classList.add(cls);
    }
    ghost.setAttribute('aria-hidden', 'true');
    ghost.style.order = String(oldIndex * 2);

    const iconWrap = document.createElement('span');
    iconWrap.className = `tab-pill-icon kind-${tabIconKind(prevTab, Boolean(currentState?.isPrivate))}`;
    renderTabIconContent(iconWrap, prevTab, false, Boolean(currentState?.isPrivate));

    const titleSpan = document.createElement('span');
    titleSpan.className = 'tab-pill-title';
    titleSpan.textContent = prevTab?.url ? formatDisplayUrl(prevTab.url) : 'New Tab';

    ghost.appendChild(iconWrap);
    ghost.appendChild(titleSpan);
    tabStrip.appendChild(ghost);
    return ghost;
  }

  function setActiveTabEditingClass(nextEditing, animate = true) {
    if (!activeTabWrap) return;
    const target = Boolean(nextEditing);
    const current = activeTabWrap.classList.contains('is-editing');
    if (current === target) {
      syncUrlInputPlaceholder();
      return;
    }

    if (
      !animate ||
      prefersReducedMotion() ||
      fullscreenTransitioning ||
      !hasRenderedTabsOnce ||
      tabDrag?.started ||
      !tabStrip ||
      !currentState?.tabs ||
      currentState.tabs.length <= 1
    ) {
      editingTargetAnchor = null;
      activeTabWrap.classList.toggle('is-editing', target);
      syncUrlInputPlaceholder();
      return;
    }

    const els = getOrderedTabElements();
    const beforeWidths = new Map();
    const beforeMargins = new Map();
    for (const el of els) {
      beforeWidths.set(el, el.getBoundingClientRect().width);
      beforeMargins.set(el, parseFloat(window.getComputedStyle(el).marginLeft) || 0);
    }
    const activeBeforeOpacity = parseFloat(window.getComputedStyle(activeTabWrap).opacity);
    const activeWasFadingIn = Number.isFinite(activeBeforeOpacity) && activeBeforeOpacity < 0.98;

    // Cleanly interrupt any in-flight morph so fast click/Escape blends smoothly from the
    // current visual frame without snapping siteNavGroup.
    if (morphActive) {
      morphGen += 1;
      clearTimeout(morphTimer);
      morphTimer = null;
      morphActive = false;
      tabStrip.classList.remove('is-morphing', 'is-scrolling-morph');
      for (const ghost of tabStrip.querySelectorAll('.tab-pill.is-closing-ghost, .tab-pill.is-closing')) {
        ghost.remove();
      }
      for (const el of els) {
        clearTabMorphStyles(el);
      }
    }

    activeTabWrap.classList.toggle('is-editing', target);
    syncUrlInputPlaceholder();

    const afterWidths = new Map();
    const afterMargins = new Map();
    let changed = activeWasFadingIn;
    for (const el of els) {
      const w1 = el.getBoundingClientRect().width;
      const ml1 = getTargetSplitMarginLeft(el);
      afterWidths.set(el, w1);
      afterMargins.set(el, ml1);
      if (Math.abs((beforeWidths.get(el) || 0) - w1) > 0.75) {
        changed = true;
      }
      if (Math.abs((beforeMargins.get(el) || 0) - ml1) > 0.25) {
        changed = true;
      }
    }

    let targetScrollLeft = null;
    if (target) {
      const targetRect = (urlForm || activeTabWrap).getBoundingClientRect();
      let anchorLeft = targetRect.left;
      if (tabStrip.scrollWidth > tabStrip.clientWidth + 2) {
        const stripRect = tabStrip.getBoundingClientRect();
        const absLeft = targetRect.left - stripRect.left + tabStrip.scrollLeft;
        const absRight = absLeft + targetRect.width;
        if (absLeft < tabStrip.scrollLeft + 4) {
          targetScrollLeft = Math.max(0, absLeft - 8);
        } else if (absRight > tabStrip.scrollLeft + tabStrip.clientWidth - 4) {
          targetScrollLeft = Math.max(0, absRight - tabStrip.clientWidth + 8);
        }
        if (targetScrollLeft !== null) {
          anchorLeft += tabStrip.scrollLeft - targetScrollLeft;
        }
      }
      editingTargetAnchor = targetRect.width > 0
        ? { x: anchorLeft, width: targetRect.width }
        : null;
    } else {
      editingTargetAnchor = null;
    }

    if (!changed) {
      editingTargetAnchor = null;
      return;
    }

    const gen = ++morphGen;
    clearTimeout(morphTimer);
    morphActive = true;
    tabStrip.classList.add('is-morphing');
    tabStrip.classList.toggle('is-scrolling-morph', targetScrollLeft !== null);

    const marginAnimEls = new Set();
    for (const el of els) {
      const w0 = beforeWidths.get(el) || 0;
      const ml0 = beforeMargins.get(el) || 0;
      const ml1 = afterMargins.get(el) || 0;
      el.style.transition = 'none';
      el.style.flex = `0 0 ${w0.toFixed(2)}px`;
      el.style.width = `${w0.toFixed(2)}px`;
      el.style.minWidth = '0px';
      el.style.maxWidth = 'none';
      if (Math.abs(ml0 - ml1) > 0.25) {
        el.style.marginLeft = `${ml0.toFixed(2)}px`;
        marginAnimEls.add(el);
      }
    }
    if (activeWasFadingIn) {
      activeTabWrap.classList.add('is-entering-morph');
      activeTabWrap.style.opacity = String(activeBeforeOpacity);
    }
    void browserBar.offsetWidth;

    for (const el of els) {
      const w1 = afterWidths.get(el) || 0;
      el.style.transition = TAB_MORPH_TRANSITION;
      el.style.flex = `0 0 ${w1.toFixed(2)}px`;
      el.style.width = `${w1.toFixed(2)}px`;
      if (marginAnimEls.has(el)) {
        el.style.marginLeft = `${afterMargins.get(el) || 0}px`;
      }
    }
    if (activeWasFadingIn) {
      activeTabWrap.style.opacity = '1';
    }
    if (targetScrollLeft !== null) {
      try {
        tabStrip.scrollTo({ left: targetScrollLeft, behavior: 'smooth' });
      } catch {}
    }

    morphTimer = setTimeout(() => {
      if (gen !== morphGen) return;
      finishTabMorphImmediately();
      updateTabOverflow();
      updateUrlWindowDragZone();
      if (omniboxOpen && editingUrl) pushOmniboxOverlay();
    }, TAB_MORPH_MS + 25);
  }

  function renderTabs(snap, showBrowserControls, morphCtx) {
    if (!tabStrip || !activeTabWrap) return;
    tabStrip.hidden = !showBrowserControls;
    if (newTabBtn) newTabBtn.hidden = !showBrowserControls;
    if (!showBrowserControls) return;

    const tabs = Array.isArray(snap.tabs) ? snap.tabs : [];
    const activeId = snap.activeTabId || (tabs[0]?.id || '');
    const multiTab = tabs.length > 1;
    const activeSwitched = hasRenderedTabsOnce && Boolean(lastActiveTabId) && lastActiveTabId !== activeId;
    const before = morphCtx?.before || null;
    const navStateChanged = Boolean(morphCtx?.navStateChanged);

    const activeIndex = Math.max(0, tabs.findIndex(t => t.id === activeId));
    const activeTab = tabs[activeIndex] || snap.activeTab || {};
    const isEnteringNewEmptyTab = Boolean(
      activeSwitched &&
      before &&
      !before.rects.has(activeId) &&
      !(before.rects.size === 1 && tabs.length === 1) &&
      !activeTab.url
    );

    // If switching active tab, leave URL editing mode before measuring target widths —
    // EXCEPT when a brand-new empty tab just opened (+, ⌘T, ⌥⌘S), which enters URL editing
    // directly so the entire transition runs as ONE smooth morph with zero double-jump.
    if (activeSwitched) {
      closeOmnibox(true);
      if (isEnteringNewEmptyTab) {
        editingUrl = true;
        activeTabWrap.classList.add('is-editing');
        syncUrlInputPlaceholder();
      } else if (editingUrl) {
        editingUrl = false;
        setActiveTabEditingClass(false, false);
        if (document.activeElement === urlInput) urlInput.blur();
      }
    }

    tabStrip.classList.toggle('multi-tab', multiTab);

    activeTabWrap.style.order = String(activeIndex * 2 + 1);
    activeTabWrap.dataset.tabId = activeId;

    const activeHasUrl = Boolean(activeTab.url);
    const activeIsWeb = isWebTab(activeTab);
    const activeKind = tabIconKind(activeTab, Boolean(snap.isPrivate));
    const showActiveIcon = activeHasUrl && !activeTab.loading;
    if (activeTabIcon) {
      activeTabIcon.hidden = !showActiveIcon;
      activeTabIcon.className = `tab-active-icon kind-${activeKind}`;
      if (showActiveIcon) {
        renderTabIconContent(activeTabIcon, activeTab, false, Boolean(snap.isPrivate));
      }
    }
    const activeBookmarked = Boolean(snap.activeTabBookmarked);
    const activePinned = Boolean(activeTab.pinned);
    const activeZoom = Number(activeTab.zoom || 1);
    if (activeTabSecurity) {
      if (activeIsWeb) {
        let isHttps = false;
        let isHttp = false;
        let isLocal = false;
        try {
          const parsed = new URL(activeTab.url);
          isHttps = parsed.protocol === 'https:';
          isHttp = parsed.protocol === 'http:';
          isLocal =
            parsed.protocol === 'file:' ||
            parsed.protocol === 'navigator:' ||
            parsed.hostname === 'localhost' ||
            parsed.hostname === '127.0.0.1';
        } catch {}
        if (isHttps) {
          activeTabSecurity.hidden = false;
          activeTabSecurity.className = 'tab-security-badge is-secure';
          activeTabSecurity.title = 'Connection is secure (HTTPS)';
          activeTabSecurity.innerHTML =
            '<svg width="10.5" height="10.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="11" width="18" height="11" rx="2"></rect><path d="M7 11V7a5 5 0 0 1 10 0v4"></path></svg>';
        } else if (isHttp && !isLocal) {
          activeTabSecurity.hidden = false;
          activeTabSecurity.className = 'tab-security-badge is-insecure';
          activeTabSecurity.title = 'Not Secure — this site uses unencrypted HTTP';
          activeTabSecurity.innerHTML =
            '<svg width="10.5" height="10.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z"></path><line x1="12" y1="9" x2="12" y2="13"></line><line x1="12" y1="17" x2="12.01" y2="17"></line></svg><span>Not Secure</span>';
        } else {
          activeTabSecurity.hidden = true;
        }
      } else {
        activeTabSecurity.hidden = true;
      }
    }
    const showZoomBadge = activeIsWeb && Math.abs(activeZoom - 1) >= 0.01;
    if (activeTabZoom) {
      activeTabZoom.hidden = !showZoomBadge;
      if (showZoomBadge) {
        const pct = Math.round(activeZoom * 100);
        activeTabZoom.textContent = `${pct}%`;
        activeTabZoom.title = `Zoom ${pct}% — click to reset (⌘0)`;
      }
    }
    if (activeTabBookmark) {
      activeTabBookmark.hidden = !activeIsWeb;
      activeTabBookmark.classList.toggle('is-bookmarked', activeBookmarked);
      activeTabBookmark.setAttribute('aria-pressed', String(activeBookmarked));
      activeTabBookmark.title = activeBookmarked
        ? 'Edit bookmark (⌘D)'
        : 'Bookmark this page (⌘D)';
      activeTabBookmark.setAttribute(
        'aria-label',
        activeBookmarked ? 'Edit bookmark' : 'Bookmark this page'
      );
    }
    const activeHasAudio = syncAudioButton(activeTabAudio, activeTab);
    const showActiveClose = (multiTab || activeHasUrl) && !activePinned;
    const hasAnyActiveAction = activeIsWeb || activeHasAudio || showActiveClose;
    activeTabWrap.classList.toggle('is-pinned', activePinned);
    activeTabWrap.classList.toggle('has-audio', activeHasAudio);
    activeTabWrap.classList.toggle('has-bookmark', activeIsWeb);
    if (activeTabClose) {
      activeTabClose.hidden = !showActiveClose;
    }
    if (activeTabActions) {
      activeTabActions.hidden = !hasAnyActiveAction;
    }
    urlInput.classList.toggle('has-leading', Boolean(activeTab.loading || showActiveIcon));

    const existingPills = new Map();
    for (const el of tabStrip.querySelectorAll('.tab-pill[data-tab-id]')) {
      existingPills.set(el.dataset.tabId, el);
    }

    // Build split-group lookup for joined tab pill styling
    const splitGroups = Array.isArray(snap.splitGroups) ? snap.splitGroups : [];
    const splitMetaByTabId = new Map();
    for (const g of splitGroups) {
      const ids = Array.isArray(g?.tabIds) ? g.tabIds : [];
      if (ids.length < 2) continue;
      const isActiveGroup = ids.includes(activeId);
      ids.forEach((tid, i) => {
        splitMetaByTabId.set(tid, {
          groupId: g.id,
          index: i,
          count: ids.length,
          isActiveGroup,
        });
      });
    }
    const applySplitClasses = (el, tabId) => {
      if (!el) return;
      const meta = splitMetaByTabId.get(tabId);
      el.classList.toggle('is-split-tab', Boolean(meta));
      el.classList.toggle('is-split-active-group', Boolean(meta?.isActiveGroup));
      el.classList.toggle('is-split-first', Boolean(meta && meta.index === 0));
      el.classList.toggle('is-split-mid', Boolean(meta && meta.index > 0 && meta.index < meta.count - 1));
      el.classList.toggle('is-split-last', Boolean(meta && meta.index === meta.count - 1));
    };
    applySplitClasses(activeTabWrap, activeId);
    const activeSplitGroupId = splitMetaByTabId.get(activeId)?.groupId || '';
    const sameSplitGroupSwitch = Boolean(
      activeSwitched &&
      activeSplitGroupId &&
      lastActiveSplitGroupId &&
      activeSplitGroupId === lastActiveSplitGroupId
    );

    const allTabIds = new Set(tabs.map(t => t.id));
    const inactiveIds = new Set();

    tabs.forEach((tab, idx) => {
      if (tab.id === activeId) return;
      inactiveIds.add(tab.id);
      let pill = existingPills.get(tab.id);
      if (!pill) {
        pill = document.createElement('div');
        pill.className = 'tab-pill';
        pill.setAttribute('role', 'tab');
        pill.setAttribute('aria-selected', 'false');
        pill.tabIndex = 0;
        pill.dataset.tabId = tab.id;

        const iconWrap = document.createElement('span');
        iconWrap.className = 'tab-pill-icon';
        iconWrap.setAttribute('aria-hidden', 'true');

        const titleSpan = document.createElement('span');
        titleSpan.className = 'tab-pill-title';

        const audioBtn = document.createElement('button');
        audioBtn.type = 'button';
        audioBtn.className = 'tab-audio-btn';
        audioBtn.hidden = true;

        const closeBtn = document.createElement('button');
        closeBtn.type = 'button';
        closeBtn.className = 'tab-close-btn';
        closeBtn.title = 'Close Tab';
        closeBtn.setAttribute('aria-label', 'Close Tab');
        closeBtn.innerHTML = CLOSE_SVG;

        pill.appendChild(iconWrap);
        pill.appendChild(titleSpan);
        pill.appendChild(audioBtn);
        pill.appendChild(closeBtn);
        tabStrip.appendChild(pill);
      }

      pill.style.order = String(idx * 2 + 1);
      const isPrivateWin = Boolean(snap.isPrivate);
      const kind = tabIconKind(tab, isPrivateWin);
      const titleText = formatTabTitle(tab, isPrivateWin);
      // Remove native OS tooltip so it never collides with the Dia-style Tab Hover Card
      if (pill.hasAttribute('title')) pill.removeAttribute('title');
      pill.classList.toggle('is-loading', Boolean(tab.loading));
      pill.classList.toggle('is-pinned', Boolean(tab.pinned));
      pill.classList.toggle('is-sleeping', Boolean(tab.sleeping));
      applySplitClasses(pill, tab.id);
      const closeBtnEl = pill.querySelector('.tab-close-btn');
      if (closeBtnEl) closeBtnEl.hidden = Boolean(tab.pinned);

      const iconWrap = pill.querySelector('.tab-pill-icon');
      if (iconWrap) {
        iconWrap.className = `tab-pill-icon kind-${kind}`;
        renderTabIconContent(iconWrap, tab, Boolean(tab.loading), isPrivateWin);
      }

      const audioBtn = pill.querySelector('.tab-audio-btn');
      const pillHasAudio = syncAudioButton(audioBtn, tab);
      pill.classList.toggle('has-audio', pillHasAudio);

      const titleSpan = pill.querySelector('.tab-pill-title');
      if (titleSpan && titleSpan.textContent !== titleText) {
        titleSpan.textContent = titleText;
      }
    });

    // Prune closed tabs from multi-selection and sync highlight classes
    for (const id of Array.from(selectedTabIds)) {
      if (!allTabIds.has(id)) selectedTabIds.delete(id);
    }
    if (selectedTabIds.size <= 1) selectedTabIds.clear();
    syncTabSelectionClasses();

    // Detect whether this is a 1-tab reset (closing the sole tab replaces it with a fresh home tab)
    const isSingleTabReset = Boolean(
      before &&
      before.rects.size === 1 &&
      tabs.length === 1 &&
      !before.rects.has(activeId)
    );

    const closingGhosts = [];
    if (before && before.existingGhosts.length > 0) {
      for (const g of before.existingGhosts) {
        closingGhosts.push(g);
      }
    }

    for (const [id, el] of existingPills.entries()) {
      if (!inactiveIds.has(id)) {
        if (allTabIds.has(id) || !before || isSingleTabReset) {
          el.remove();
        } else {
          const prevRect = before.rects.get(id);
          const oldIdx = before.orderMap.get(id) ?? 0;
          if (prevRect && prevRect.width > 1) {
            el.classList.add('is-closing-ghost');
            el.removeAttribute('data-tab-id');
            el.setAttribute('aria-hidden', 'true');
            el.style.order = String(oldIdx * 2);
            closingGhosts.push({
              el,
              width: prevRect.width,
              opacity: 1,
              marginLeft: prevRect.marginLeft ?? 0,
              marginRight: 0,
              paddingLeft: null,
              paddingRight: null,
              borderLeft: null,
              borderRight: null,
              isFirst: oldIdx === 0,
            });
          } else {
            el.remove();
          }
        }
      }
    }

    // If the previously active tab was closed (and not a 1→1 reset), create a smooth closing ghost in its former slot
    if (before && !isSingleTabReset && lastActiveTabId && !allTabIds.has(lastActiveTabId)) {
      const prevRect = before.rects.get(lastActiveTabId);
      const oldIdx = before.orderMap.get(lastActiveTabId) ?? 0;
      const prevTab = lastRenderedTabs.find(t => t.id === lastActiveTabId);
      if (prevRect && prevRect.width > 1) {
        const ghost = createClosingGhostForActiveTab(prevTab || {}, oldIdx, prevRect.splitClasses || []);
        closingGhosts.push({
          el: ghost,
          width: prevRect.width,
          opacity: 1,
          marginLeft: prevRect.marginLeft ?? 0,
          marginRight: 0,
          paddingLeft: null,
          paddingRight: null,
          borderLeft: null,
          borderRight: null,
          isFirst: oldIdx === 0,
        });
      }
    }

    if (before) {
      // Hide closing ghosts during natural target width measurement
      for (const g of closingGhosts) {
        g.el.style.display = 'none';
      }

      // Compute final density using the true target tabStrip width (siteNavGroup is already snapped to target)
      updateTabDensity(tabs.length);

      const liveEls = getOrderedTabElements();
      const afterStripRect = tabStrip.getBoundingClientRect();
      const afterStripW = tabStrip.clientWidth;
      const afterWidths = new Map();
      const afterRelLefts = new Map();
      const afterOrders = new Map();

      liveEls.forEach((el, idx) => {
        const id = el.dataset.tabId;
        if (!id) return;
        const r = el.getBoundingClientRect();
        afterWidths.set(id, r.width);
        afterRelLefts.set(id, r.left - afterStripRect.left);
        afterOrders.set(id, idx);
      });

      // Compute smooth target scrollLeft if the newly active tab overflows out of view
      let targetScrollLeft = null;
      if (activeSwitched && tabStrip.scrollWidth > afterStripW + 2) {
        const aLeft = afterRelLefts.get(activeId);
        const aWidth = afterWidths.get(activeId) || 0;
        if (typeof aLeft === 'number') {
          const absLeft = aLeft + tabStrip.scrollLeft;
          const absRight = absLeft + aWidth;
          if (absLeft < tabStrip.scrollLeft + 4) {
            targetScrollLeft = Math.max(0, absLeft - 8);
          } else if (absRight > tabStrip.scrollLeft + afterStripW - 4) {
            targetScrollLeft = Math.max(0, absRight - afterStripW + 8);
          }
        }
      }

      // Detect if surviving tabs actually permuted order (e.g., pinning/unpinning)
      const survivingBefore = before.orderedIds.filter(id => allTabIds.has(id));
      const survivingAfter = liveEls.map(el => el.dataset.tabId).filter(id => before.rects.has(id));
      let orderPermuted = false;
      if (survivingBefore.length === survivingAfter.length) {
        for (let i = 0; i < survivingBefore.length; i++) {
          if (survivingBefore[i] !== survivingAfter[i]) {
            orderPermuted = true;
            break;
          }
        }
      }

      // Determine whether any tab or nav geometry actually needs animating
      let needsMorph = navStateChanged || closingGhosts.length > 0 || orderPermuted;
      if (!needsMorph) {
        for (const el of liveEls) {
          const id = el.dataset.tabId;
          const prev = before.rects.get(id);
          const w1 = afterWidths.get(id) || 0;
          if (!prev && !isSingleTabReset) {
            needsMorph = true;
            break;
          }
          const w0 = prev ? prev.width : (isSingleTabReset ? (before.rects.values().next().value?.width || w1) : 0);
          if (Math.abs(w0 - w1) > 0.75) {
            needsMorph = true;
            break;
          }
          const ml0 = prev ? (prev.marginLeft ?? 0) : 0;
          const ml1 = getTargetSplitMarginLeft(el);
          if (Math.abs(ml0 - ml1) > 0.25) {
            needsMorph = true;
            break;
          }
        }
      }

      if (needsMorph) {
        const gen = ++morphGen;
        clearTimeout(morphTimer);
        morphActive = true;
        tabStrip.classList.add('is-morphing');
        tabStrip.classList.toggle('is-scrolling-morph', targetScrollLeft !== null);

        // Pass 1: restore visual t=0 geometry (siteNavGroup + live tabs + closing ghosts)
        if (navStateChanged && siteNavGroup && before.navSnap) {
          siteNavGroup.style.transition = 'none';
          siteNavGroup.style.width = `${before.navSnap.width.toFixed(2)}px`;
          siteNavGroup.style.marginLeft = `${before.navSnap.marginLeft.toFixed(2)}px`;
          siteNavGroup.style.opacity = String(before.navSnap.opacity);
          siteNavGroup.style.transform = before.navSnap.transform;
          siteNavGroup.style.visibility = before.navSnap.visibility;
        } else {
          clearSiteNavMorphStyles();
        }
        if (activeSwitched && activeTabWrap) {
          clearTimeout(activateTimer);
          activeTabWrap.classList.remove('is-activating');
        }

        const enteringEls = new Set();
        const permutedEls = new Set();
        const marginAnimEls = new Map();
        const resetStartW = isSingleTabReset ? (before.rects.values().next().value?.width || 0) : 0;

        for (const el of liveEls) {
          const id = el.dataset.tabId;
          const prev = before.rects.get(id);
          const w1 = afterWidths.get(id) || 0;
          const isEntering = !prev && !isSingleTabReset;
          const w0 = prev ? prev.width : (isSingleTabReset ? resetStartW : 0);
          const targetMl = getTargetSplitMarginLeft(el);

          el.style.transition = 'none';
          el.style.flex = `0 0 ${w0.toFixed(2)}px`;
          el.style.width = `${w0.toFixed(2)}px`;
          el.style.minWidth = '0px';
          el.style.maxWidth = 'none';

          if (isEntering) {
            enteringEls.add(el);
            if (el === activeTabWrap) {
              el.classList.add('is-entering-morph');
            } else {
              el.style.paddingLeft = '0px';
              el.style.paddingRight = '0px';
              el.style.borderLeftWidth = '0px';
              el.style.borderRightWidth = '0px';
            }
            el.style.opacity = '0';
            if (tabs.length > 1) {
              if ((afterOrders.get(id) ?? 1) === 0) {
                el.style.marginRight = '-4px';
              } else {
                el.style.marginLeft = '-4px';
              }
            }
          } else if (prev) {
            const prevMl = prev.marginLeft ?? 0;
            if (Math.abs(prevMl - targetMl) > 0.25) {
              el.style.marginLeft = `${prevMl.toFixed(2)}px`;
              marginAnimEls.set(el, targetMl);
            }
          }
        }

        for (const g of closingGhosts) {
          g.el.style.display = '';
          g.el.style.transition = 'none';
          g.el.style.flex = `0 0 ${g.width.toFixed(2)}px`;
          g.el.style.width = `${g.width.toFixed(2)}px`;
          g.el.style.minWidth = '0px';
          g.el.style.maxWidth = 'none';
          g.el.style.opacity = String(g.opacity);
          g.el.style.marginLeft = `${g.marginLeft.toFixed(2)}px`;
          g.el.style.marginRight = `${g.marginRight.toFixed(2)}px`;
          if (g.paddingLeft !== null) g.el.style.paddingLeft = `${g.paddingLeft.toFixed(2)}px`;
          if (g.paddingRight !== null) g.el.style.paddingRight = `${g.paddingRight.toFixed(2)}px`;
          if (g.borderLeft !== null) g.el.style.borderLeftWidth = `${g.borderLeft.toFixed(2)}px`;
          if (g.borderRight !== null) g.el.style.borderRightWidth = `${g.borderRight.toFixed(2)}px`;
        }

        // If tab order permuted (pin/unpin or split-group reorder), measure t=0 positions to add smooth cross-over translateX
        if (orderPermuted) {
          const stripLeft0 = tabStrip.getBoundingClientRect().left;
          for (const el of liveEls) {
            const id = el.dataset.tabId;
            const prev = before.rects.get(id);
            if (!prev) continue;
            const curLeft0 = el.getBoundingClientRect().left - stripLeft0;
            const dx = prev.left - curLeft0;
            if (Math.abs(dx) > 1.5) {
              el.style.transform = `translateX(${dx.toFixed(2)}px)`;
              permutedEls.add(el);
            }
          }
        }

        // Force one synchronous reflow so WebKit commits t=0 before starting transitions
        void browserBar.offsetWidth;

        // Pass 2: start synchronized transitions to t=1
        if (navStateChanged) {
          clearSiteNavMorphStyles();
        }

        for (const el of liveEls) {
          const id = el.dataset.tabId;
          const w1 = afterWidths.get(id) || 0;
          const targetMl = getTargetSplitMarginLeft(el);
          el.style.transition = TAB_MORPH_TRANSITION;
          el.style.flex = `0 0 ${w1.toFixed(2)}px`;
          el.style.width = `${w1.toFixed(2)}px`;
          if (enteringEls.has(el)) {
            el.style.paddingLeft = '';
            el.style.paddingRight = '';
            el.style.borderLeftWidth = '';
            el.style.borderRightWidth = '';
            el.style.marginLeft = `${targetMl}px`;
            el.style.marginRight = '0px';
            el.style.opacity = '1';
          } else if (marginAnimEls.has(el)) {
            el.style.marginLeft = `${marginAnimEls.get(el)}px`;
          }
          if (permutedEls.has(el)) {
            el.style.transform = 'translateX(0)';
          }
        }

        for (const g of closingGhosts) {
          g.el.style.transition = TAB_MORPH_TRANSITION;
          g.el.style.flex = '0 0 0px';
          g.el.style.width = '0px';
          g.el.style.paddingLeft = '0px';
          g.el.style.paddingRight = '0px';
          g.el.style.borderLeftWidth = '0px';
          g.el.style.borderRightWidth = '0px';
          g.el.style.opacity = '0';
          if (g.isFirst) {
            g.el.style.marginRight = '-4px';
          } else {
            g.el.style.marginLeft = '-4px';
          }
        }

        if (
          activeSwitched &&
          !sameSplitGroupSwitch &&
          !editingUrl &&
          !enteringEls.has(activeTabWrap) &&
          activeTabWrap &&
          !prefersReducedMotion()
        ) {
          activeTabWrap.classList.add('is-activating');
          activateTimer = setTimeout(() => {
            activeTabWrap.classList.remove('is-activating');
          }, TAB_MORPH_MS + 15);
        }

        if (targetScrollLeft !== null) {
          try {
            tabStrip.scrollTo({ left: targetScrollLeft, behavior: 'smooth' });
          } catch {}
        }

        morphTimer = setTimeout(() => {
          if (gen !== morphGen) return;
          finishTabMorphImmediately();
          updateTabOverflow();
          updateUrlWindowDragZone();
        }, TAB_MORPH_MS + 25);
      } else {
        for (const g of closingGhosts) g.el.remove();
        clearSiteNavMorphStyles();
        if (targetScrollLeft !== null) {
          try {
            tabStrip.scrollTo({ left: targetScrollLeft, behavior: 'smooth' });
          } catch {}
        }
        if (activeSwitched && !sameSplitGroupSwitch && !editingUrl && activeTabWrap && !prefersReducedMotion()) {
          clearTimeout(activateTimer);
          activeTabWrap.classList.remove('is-activating');
          void activeTabWrap.offsetWidth;
          activeTabWrap.classList.add('is-activating');
          activateTimer = setTimeout(() => {
            activeTabWrap.classList.remove('is-activating');
          }, TAB_MORPH_MS + 15);
        }
      }
    } else {
      if (!morphActive) {
        updateTabDensity(tabs.length);
      }
      if (activeSwitched) {
        requestAnimationFrame(() => {
          try {
            activeTabWrap.scrollIntoView({ block: 'nearest', inline: 'nearest' });
            updateTabOverflow();
          } catch {}
        });
      }
    }

    lastActiveTabId = activeId;
    lastActiveSplitGroupId = activeSplitGroupId;
    lastRenderedTabs = tabs.map(t => ({
      id: t.id,
      url: t.url || '',
      title: t.title || '',
      favicon: t.favicon || '',
      pinned: Boolean(t.pinned),
    }));
    knownTabIds = allTabIds;
    hasRenderedTabsOnce = true;
  }

  function renderDownloadsBadge(snap) {
    if (!downloadsBtn || !downloadsActiveDot) return;
    const active = Number(snap?.activeCount || 0);
    const showBtn = Boolean(snap?.hasSessionDownloads) || active > 0;
    downloadsBtn.hidden = !showBtn;
    downloadsActiveDot.hidden = active <= 0;
    downloadsBtn.classList.toggle('is-downloading', active > 0);
    downloadsBtn.title = active > 0
      ? `Downloads (${active} active) — ⌘J`
      : 'Downloads (⌘J)';
  }

  function getOmniboxAnchor() {
    if (morphActive && editingTargetAnchor && editingTargetAnchor.width > 0) {
      return editingTargetAnchor;
    }
    const rect = (urlForm || activeTabWrap)?.getBoundingClientRect();
    if (!rect || rect.width <= 0) {
      return { x: 120, width: 480 };
    }
    return { x: rect.left, width: rect.width };
  }

  function pushOmniboxOverlay() {
    if (!editingUrl) {
      closeOmnibox(true);
      return;
    }
    const items = omniboxMergedItems;
    if (!items.length) {
      if (omniboxOpen) {
        omniboxOpen = false;
        void invoke('chrome_hide_omnibox_popover').catch(() => {});
      }
      return;
    }
    omniboxOpen = true;
    const { x, width } = getOmniboxAnchor();
    void invoke('chrome_show_omnibox_popover', {
      x,
      width,
      payload: {
        query: omniboxUserTyped,
        header: omniboxHeader,
        searchEngineLabel: omniboxEngineLabel,
        selectedIndex: omniboxSelectedIndex,
        items,
      },
    }).catch(() => {});
  }

  function closeOmnibox(notifyBackend = true) {
    clearTimeout(omniboxDebounceTimer);
    omniboxDebounceTimer = null;
    omniboxSeq += 1;
    const wasOpen = omniboxOpen;
    omniboxOpen = false;
    omniboxSelectedIndex = -1;
    omniboxLocalItems = [];
    omniboxRemoteItems = [];
    omniboxMergedItems = [];
    omniboxHeader = '';
    if (notifyBackend) {
      if (wasOpen) {
        void invoke('chrome_hide_omnibox_popover').catch(() => {});
      } else {
        void invoke('chrome_omnibox_cancel_remote').catch(() => {});
      }
    }
  }

  function requestOmniboxSuggestions(rawQuery, options = {}) {
    const { allowInline = false, caretAtEnd = false, isFocusEmpty = false } = options;
    clearTimeout(omniboxDebounceTimer);
    omniboxDebounceTimer = null;

    const seq = ++omniboxSeq;
    const queryForLookup = isFocusEmpty ? '' : String(rawQuery ?? '');
    omniboxSelectedIndex = -1;
    omniboxRemoteItems = [];

    void invoke('chrome_omnibox_local_suggestions', { query: queryForLookup, seq })
      .then(res => {
        if (!res || seq !== omniboxSeq || !editingUrl) return;
        omniboxLocalItems = Array.isArray(res.items) ? res.items : [];
        omniboxHeader = res.isEmptyQuery ? 'Recent' : '';
        omniboxEngineLabel = res.searchEngineLabel || 'DuckDuckGo';

        if (
          allowInline &&
          caretAtEnd &&
          !isFocusEmpty &&
          document.activeElement === urlInput &&
          urlInput.value === queryForLookup &&
          res.inline &&
          typeof res.inline.completion === 'string' &&
          res.inline.completion.length > queryForLookup.length &&
          res.inline.completion.toLowerCase().startsWith(queryForLookup.toLowerCase())
        ) {
          urlInput.value = res.inline.completion;
          urlInput.setSelectionRange(queryForLookup.length, res.inline.completion.length);
        }

        omniboxMergedItems = mergeOmniboxItems(omniboxLocalItems, [], queryForLookup);
        pushOmniboxOverlay();

        if (res.allowRemote && !isFocusEmpty) {
          omniboxDebounceTimer = setTimeout(() => {
            if (seq !== omniboxSeq || !editingUrl) return;
            void invoke('chrome_omnibox_remote_suggestions', { query: queryForLookup, seq })
              .then(remoteRes => {
                if (!remoteRes || remoteRes.stale || seq !== omniboxSeq || !editingUrl) return;
                const remoteItems = Array.isArray(remoteRes.items) ? remoteRes.items : [];
                if (!remoteItems.length) return;
                const prevSelected = omniboxSelectedIndex >= 0
                  ? omniboxMergedItems[omniboxSelectedIndex]
                  : null;
                omniboxRemoteItems = remoteItems;
                omniboxMergedItems = mergeOmniboxItems(omniboxLocalItems, omniboxRemoteItems, queryForLookup);
                if (prevSelected) {
                  omniboxSelectedIndex = omniboxMergedItems.findIndex(it =>
                    it.kind === prevSelected.kind &&
                    it.url === prevSelected.url &&
                    it.text === prevSelected.text &&
                    it.tabId === prevSelected.tabId
                  );
                }
                pushOmniboxOverlay();
              })
              .catch(() => {});
          }, 120);
        }
      })
      .catch(() => {});
  }

  function applyOmniboxPreview(index) {
    omniboxSelectedIndex = index;
    if (index < 0 || index >= omniboxMergedItems.length) {
      urlInput.value = omniboxUserTyped;
      const len = omniboxUserTyped.length;
      urlInput.setSelectionRange(len, len);
    } else {
      const item = omniboxMergedItems[index];
      const preview = item.kind === 'search'
        ? String(item.text || '')
        : String(item.displayUrl || item.url || item.text || '');
      urlInput.value = preview;
      urlInput.setSelectionRange(preview.length, preview.length);
    }
    void invoke('chrome_omnibox_highlight', { index: omniboxSelectedIndex }).catch(() => {});
  }

  function renderState(snap) {
    if (!snap) return;
    if (snap.windowId && window.__WB_WINDOW_ID__ && snap.windowId !== window.__WB_WINDOW_ID__) {
      return;
    }
    if (tabDrag?.started) {
      pendingStateAfterDrag = snap;
      return;
    }
    if (typeof snap.stateSeq === 'number' && snap.stateSeq > 0) {
      if (snap.stateSeq <= lastStateSeq) return;
      lastStateSeq = snap.stateSeq;
    }
    currentState = snap;

    const tab = snap.activeTab || {};
    const isPrivate = Boolean(snap.isPrivate);
    const hasActivePage = Boolean(tab.url);
    const showSiteControls = isWebTab(tab);

    document.body.dataset.private = isPrivate ? 'true' : 'false';
    browserBar.classList.toggle('is-private', isPrivate);
    browserBar.classList.toggle('window-inactive', snap.windowFocused === false);
    if (privateBadge) privateBadge.hidden = !isPrivate;
    syncBookmarksBarVisibility(Boolean(snap.showBookmarksBar));

    const tabs = Array.isArray(snap.tabs) ? snap.tabs : [];
    const activeId = snap.activeTabId || (tabs[0]?.id || '');
    const splitGroups = Array.isArray(snap.splitGroups) ? snap.splitGroups : [];
    const splitSig = splitGroups
      .filter(g => Array.isArray(g?.tabIds) && g.tabIds.length >= 2)
      .map(g => g.tabIds.join('+'))
      .join(';');
    const orderSig = `${activeId}|${tabs.map(t => t.id).join(',')}`;
    const layoutSig = `${activeId}|${showSiteControls ? 1 : 0}|${tabs.map(t => `${t.id}${t.pinned ? ':p' : ''}`).join(',')}|${splitSig}`;

    const navStateChanged =
      hasRenderedTabsOnce &&
      lastShowSiteControls !== null &&
      lastShowSiteControls !== showSiteControls;
    const layoutChanged = hasRenderedTabsOnce && layoutSig !== lastLayoutSig;
    const skipMorph = Boolean(skipNextFlipOrderSig && orderSig === skipNextFlipOrderSig);
    const shouldMorph =
      (layoutChanged || navStateChanged) &&
      !skipMorph &&
      !prefersReducedMotion() &&
      !fullscreenTransitioning;

    let morphCtx = null;
    if (shouldMorph) {
      finishDragSettleImmediately();
      const before = captureMorphBeforeSnapshot();
      // Reset prior morph inline styles while preserving still-visible closing ghosts captured in `before`
      morphGen += 1;
      clearTimeout(morphTimer);
      morphTimer = null;
      morphActive = false;
      const keepGhostSet = new Set((before?.existingGhosts || []).map(g => g.el));
      if (tabStrip) {
        tabStrip.classList.remove('is-morphing');
        for (const ghost of tabStrip.querySelectorAll('.tab-pill.is-closing-ghost, .tab-pill.is-closing')) {
          if (!keepGhostSet.has(ghost)) ghost.remove();
        }
        for (const pill of tabStrip.querySelectorAll('.tab-pill[data-tab-id]')) {
          clearTabMorphStyles(pill);
        }
      }
      clearTabMorphStyles(activeTabWrap);
      clearSiteNavMorphStyles();
      morphCtx = { before, navStateChanged };
    } else if (skipMorph) {
      skipNextFlipOrderSig = '';
    }

    homeBtn.classList.toggle('active', !hasActivePage);
    if (siteNavGroup) {
      if (morphCtx) {
        // Snap siteNavGroup synchronously to target width so tabStrip measures exact target width
        siteNavGroup.style.transition = 'none';
      }
      siteNavGroup.classList.toggle('is-visible', showSiteControls);
      siteNavGroup.inert = !showSiteControls;
      siteNavGroup.setAttribute('aria-hidden', String(!showSiteControls));
    }
    const canBack = showSiteControls && Boolean(tab?.canGoBack);
    const canForward = showSiteControls && Boolean(tab?.canGoForward);
    if (backBtn) {
      backBtn.classList.toggle('is-disabled', !canBack);
      backBtn.setAttribute('aria-disabled', String(!canBack));
    }
    if (forwardBtn) {
      forwardBtn.classList.toggle('is-disabled', !canForward);
      forwardBtn.setAttribute('aria-disabled', String(!canForward));
    }
    syncReloadStopButton(showSiteControls && tab.loading);
    updateLoadProgressBar(tab.progress || 0, showSiteControls && tab.loading);
    lastShowSiteControls = showSiteControls;

    renderTabs(snap, true, morphCtx);
    lastLayoutSig = layoutSig;

    if (hasActivePage) {
      if (!editingUrl) {
        urlInput.value = formatDisplayUrl(tab.url || '');
      }
      syncUrlInputPlaceholder();
      loadingDot.hidden = !(showSiteControls && tab.loading);
    } else {
      if (!editingUrl) {
        urlInput.value = '';
      }
      syncUrlInputPlaceholder();
      loadingDot.hidden = true;
    }
    requestAnimationFrame(() => {
      updateUrlWindowDragZone();
      scheduleReportTabAnchors();
    });

    if (!hasReadyClass) {
      hasReadyClass = true;
      requestAnimationFrame(() => {
        browserBar.classList.add('is-ready');
      });
    }
  }

  homeBtn.addEventListener('mouseenter', () => {
    clearTimeout(homeHoverTimer);
    void invoke('chrome_tab_popover_hover', { source: 'home', hovered: true }).catch(() => {});
    homeHoverTimer = setTimeout(() => {
      const rect = homeBtn.getBoundingClientRect();
      void invoke('chrome_show_tab_popover', { x: rect.left }).catch(() => {});
    }, 170);
  });
  homeBtn.addEventListener('mouseleave', () => {
    clearTimeout(homeHoverTimer);
    homeHoverTimer = null;
    void invoke('chrome_tab_popover_hover', { source: 'home', hovered: false }).catch(() => {});
  });
  homeBtn.addEventListener('click', () => {
    clearTimeout(homeHoverTimer);
    homeHoverTimer = null;
    void invoke('chrome_hide_tab_popover').catch(() => {});
    void invoke('chrome_show_browser_home').then(renderState).catch(err => console.error(err));
  });
  function attachNavHistoryMenu(btn, direction, onClickCmd) {
    if (!btn) return;
    let holdTimer = null;
    let suppressNextClick = false;
    const clearHold = () => {
      if (holdTimer !== null) {
        clearTimeout(holdTimer);
        holdTimer = null;
      }
    };
    btn.addEventListener('mousedown', e => {
      if (e.button !== 0 || btn.classList.contains('is-disabled')) return;
      suppressNextClick = false;
      clearHold();
      holdTimer = setTimeout(() => {
        holdTimer = null;
        suppressNextClick = true;
        void invoke('chrome_show_nav_history_menu', { direction }).catch(err =>
          console.error(err)
        );
      }, 380);
    });
    btn.addEventListener('mouseup', clearHold);
    btn.addEventListener('mouseleave', clearHold);
    btn.addEventListener('contextmenu', e => {
      e.preventDefault();
      e.stopPropagation();
      clearHold();
      if (btn.classList.contains('is-disabled')) return;
      void invoke('chrome_show_nav_history_menu', { direction }).catch(err =>
        console.error(err)
      );
    });
    btn.addEventListener('click', () => {
      clearHold();
      if (suppressNextClick) {
        suppressNextClick = false;
        return;
      }
      if (btn.classList.contains('is-disabled')) return;
      void invoke(onClickCmd).catch(err => console.error(err));
    });
  }
  attachNavHistoryMenu(backBtn, 'back', 'chrome_go_back');
  attachNavHistoryMenu(forwardBtn, 'forward', 'chrome_go_forward');
  reloadBtn.addEventListener('click', () => {
    if (activeIsLoading) {
      void invoke('chrome_stop_loading').then(renderState).catch(err => console.error(err));
    } else {
      void invoke('chrome_reload').catch(err => console.error(err));
    }
  });
  downloadsBtn?.addEventListener('click', () => {
    void invoke('chrome_hide_menu_popover').catch(() => {});
    void invoke('chrome_open_downloads_window').catch(err => console.error(err));
  });
  menuBtn?.addEventListener('click', () => {
    void invoke('chrome_toggle_menu_popover').catch(err => console.error(err));
  });
  activeTabActions?.addEventListener('mousedown', e => {
    e.preventDefault();
    e.stopPropagation();
  });
  activeTabActions?.addEventListener('click', e => {
    e.stopPropagation();
  });
  activeTabSecurity?.addEventListener('mousedown', e => {
    e.preventDefault();
    e.stopPropagation();
  });
  activeTabSecurity?.addEventListener('click', e => {
    e.preventDefault();
    e.stopPropagation();
    const rect = activeTabSecurity.getBoundingClientRect();
    const anchorX = rect.left + rect.width / 2;
    void invoke('chrome_toggle_site_info_popover', { x: anchorX }).catch(err =>
      console.error(err)
    );
  });
  activeTabZoom?.addEventListener('mousedown', e => {
    e.preventDefault();
    e.stopPropagation();
  });
  activeTabZoom?.addEventListener('click', e => {
    e.preventDefault();
    e.stopPropagation();
    void invoke('chrome_reset_tab_zoom').then(renderState).catch(err => console.error(err));
  });

  tabStrip?.addEventListener('contextmenu', e => {
    const tabEl = e.target?.closest?.('.tab-pill[data-tab-id], .tab-active-wrap[data-tab-id]');
    if (!tabEl) {
      e.preventDefault();
      e.stopPropagation();
      void invoke('chrome_show_closed_tabs_menu')
        .then(renderState)
        .catch(err => console.error(err));
      return;
    }
    // Allow normal text editing context menu when right-clicking inside the focused URL input
    if (e.target === urlInput && editingUrl) return;
    const tabId = tabEl.dataset.tabId;
    if (!tabId) return;
    e.preventDefault();
    e.stopPropagation();
    const multiIds = selectedTabIds.size > 1 && selectedTabIds.has(tabId)
      ? Array.from(selectedTabIds)
      : null;
    void invoke('chrome_show_tab_context_menu', { tabId, selectedTabIds: multiIds })
      .then(snap => {
        if (multiIds) {
          selectedTabIds.clear();
          syncTabSelectionClasses();
        }
        renderState(snap);
      })
      .catch(err => console.error(err));
  });

  activeTabBookmark?.addEventListener('mousedown', e => {
    e.preventDefault();
    e.stopPropagation();
  });
  activeTabBookmark?.addEventListener('click', e => {
    e.preventDefault();
    e.stopPropagation();
    const rect = activeTabBookmark.getBoundingClientRect();
    void invoke('chrome_open_bookmark_popover', {
      tabId: null,
      anchorX: rect.left + rect.width / 2,
    }).catch(err => console.error(err));
  });
  activeTabBookmark?.addEventListener('contextmenu', e => {
    e.preventDefault();
    e.stopPropagation();
    const rect = activeTabBookmark.getBoundingClientRect();
    void invoke('chrome_open_bookmark_popover', {
      tabId: null,
      anchorX: rect.left + rect.width / 2,
    }).catch(err => console.error(err));
  });

  if (newTabBtn) {
    let newTabHoldTimer = null;
    let suppressNewTabClick = false;
    const clearNewTabHold = () => {
      if (newTabHoldTimer !== null) {
        clearTimeout(newTabHoldTimer);
        newTabHoldTimer = null;
      }
    };
    newTabBtn.addEventListener('mousedown', e => {
      if (e.button !== 0) return;
      suppressNewTabClick = false;
      clearNewTabHold();
      newTabHoldTimer = setTimeout(() => {
        newTabHoldTimer = null;
        suppressNewTabClick = true;
        void invoke('chrome_show_closed_tabs_menu')
          .then(renderState)
          .catch(err => console.error(err));
      }, 380);
    });
    newTabBtn.addEventListener('mouseup', clearNewTabHold);
    newTabBtn.addEventListener('mouseleave', clearNewTabHold);
    newTabBtn.addEventListener('contextmenu', e => {
      e.preventDefault();
      e.stopPropagation();
      clearNewTabHold();
      void invoke('chrome_show_closed_tabs_menu')
        .then(renderState)
        .catch(err => console.error(err));
    });
    newTabBtn.addEventListener('click', () => {
      clearNewTabHold();
      if (suppressNewTabClick) {
        suppressNewTabClick = false;
        return;
      }
      void invoke('chrome_new_tab')
        .then(snap => {
          renderState(snap);
          focusUrlInputExplicit({ skipEmptySuggestions: true });
        })
        .catch(err => console.error(err));
    });
  }

  activeTabAudio?.addEventListener('mousedown', e => {
    e.preventDefault();
    e.stopPropagation();
  });
  activeTabAudio?.addEventListener('click', e => {
    e.preventDefault();
    e.stopPropagation();
    const tabId = activeTabWrap?.dataset.tabId || null;
    void invoke('chrome_toggle_tab_mute', { tabId }).then(renderState).catch(err => console.error(err));
  });

  activeTabClose?.addEventListener('mousedown', e => {
    e.preventDefault();
    e.stopPropagation();
  });
  activeTabClose?.addEventListener('click', e => {
    e.preventDefault();
    e.stopPropagation();
    const tabId = activeTabWrap?.dataset.tabId || null;
    void invoke('chrome_close_tab', { tabId }).then(renderState).catch(err => console.error(err));
  });

  activeTabWrap?.addEventListener('auxclick', e => {
    if (e.button !== 1) return;
    if (!currentState?.tabs || currentState.tabs.length <= 1) return;
    e.preventDefault();
    const tabId = activeTabWrap.dataset.tabId || null;
    void invoke('chrome_close_tab', { tabId }).then(renderState).catch(err => console.error(err));
  });

  tabStrip?.addEventListener('click', e => {
    if (performance.now() < suppressTabClickUntil) {
      e.preventDefault();
      e.stopPropagation();
      return;
    }
    const audioBtn = e.target?.closest?.('.tab-pill[data-tab-id] .tab-audio-btn');
    if (audioBtn) {
      e.preventDefault();
      e.stopPropagation();
      const pill = audioBtn.closest('.tab-pill[data-tab-id]');
      const tabId = pill?.dataset.tabId;
      if (tabId) {
        void invoke('chrome_toggle_tab_mute', { tabId }).then(renderState).catch(err => console.error(err));
      }
      return;
    }
    const closeBtn = e.target?.closest?.('.tab-pill[data-tab-id] .tab-close-btn');
    if (closeBtn) {
      e.preventDefault();
      e.stopPropagation();
      const pill = closeBtn.closest('.tab-pill[data-tab-id]');
      const tabId = pill?.dataset.tabId;
      if (tabId) {
        void invoke('chrome_close_tab', { tabId }).then(renderState).catch(err => console.error(err));
      }
      return;
    }
    const pill = e.target?.closest?.('.tab-pill[data-tab-id]');
    if (pill) {
      const tabId = pill.dataset.tabId;
      if (!tabId) return;
      const tabs = Array.isArray(currentState?.tabs) ? currentState.tabs : [];
      if (e.metaKey && !e.ctrlKey && !e.altKey) {
        e.preventDefault();
        if (selectedTabIds.size === 0 && currentState?.activeTabId) {
          selectedTabIds.add(currentState.activeTabId);
        }
        if (selectedTabIds.has(tabId)) {
          selectedTabIds.delete(tabId);
        } else {
          selectedTabIds.add(tabId);
        }
        if (selectedTabIds.size <= 1) selectedTabIds.clear();
        selectionAnchorId = tabId;
        syncTabSelectionClasses();
        return;
      }
      if (e.shiftKey && !e.metaKey && !e.ctrlKey && !e.altKey) {
        e.preventDefault();
        const anchor = selectionAnchorId || currentState?.activeTabId || tabId;
        const aIdx = tabs.findIndex(t => t.id === anchor);
        const bIdx = tabs.findIndex(t => t.id === tabId);
        if (aIdx !== -1 && bIdx !== -1) {
          selectedTabIds.clear();
          const [lo, hi] = aIdx <= bIdx ? [aIdx, bIdx] : [bIdx, aIdx];
          for (let i = lo; i <= hi; i++) selectedTabIds.add(tabs[i].id);
          if (selectedTabIds.size <= 1) selectedTabIds.clear();
          syncTabSelectionClasses();
          return;
        }
      }
      selectedTabIds.clear();
      selectionAnchorId = tabId;
      syncTabSelectionClasses();
      void invoke('chrome_switch_tab', { tabId }).then(renderState).catch(err => console.error(err));
    }
  });

  tabStrip?.addEventListener('auxclick', e => {
    if (e.button !== 1) return;
    const pill = e.target?.closest?.('.tab-pill[data-tab-id]');
    if (!pill) return;
    e.preventDefault();
    const tabId = pill.dataset.tabId;
    if (tabId) {
      void invoke('chrome_close_tab', { tabId }).then(renderState).catch(err => console.error(err));
    }
  });

  tabStrip?.addEventListener('keydown', e => {
    const pill = e.target?.closest?.('.tab-pill[data-tab-id]');
    if (!pill) return;
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      const tabId = pill.dataset.tabId;
      if (tabId) {
        void invoke('chrome_switch_tab', { tabId }).then(renderState).catch(err => console.error(err));
      }
    }
  });

  tabStrip?.addEventListener('wheel', e => {
    if (Math.abs(e.deltaY) > Math.abs(e.deltaX) && tabStrip.scrollWidth > tabStrip.clientWidth) {
      tabStrip.scrollLeft += e.deltaY;
      updateTabOverflow();
      e.preventDefault();
    }
  }, { passive: false });
  let tabAnchorReportRaf = null;
  let lastReportedAnchorsKey = '';
  function scheduleReportTabAnchors() {
    if (tabAnchorReportRaf !== null) return;
    tabAnchorReportRaf = requestAnimationFrame(() => {
      tabAnchorReportRaf = null;
      const anchors = [];
      if (activeTabWrap?.dataset?.tabId) {
        const r = activeTabWrap.getBoundingClientRect();
        if (r.width > 4) {
          anchors.push({
            tabId: activeTabWrap.dataset.tabId,
            x: Math.round(r.left),
            width: Math.round(r.width),
          });
        }
      }
      if (tabStrip) {
        const splitPills = tabStrip.querySelectorAll('.tab-pill.is-split-active-group[data-tab-id]');
        for (const pill of splitPills) {
          const r = pill.getBoundingClientRect();
          if (r.width > 4 && pill.dataset.tabId) {
            anchors.push({
              tabId: pill.dataset.tabId,
              x: Math.round(r.left),
              width: Math.round(r.width),
            });
          }
        }
      }
      if (!anchors.length) return;
      const key = anchors.map(a => `${a.tabId}:${a.x}:${a.width}`).join('|');
      if (key === lastReportedAnchorsKey) return;
      lastReportedAnchorsKey = key;
      void invoke('chrome_report_tab_anchors', { anchors }).catch(() => {});
    });
  }

  tabStrip?.addEventListener('scroll', () => {
    updateTabOverflow();
    scheduleReportTabAnchors();
    if (omniboxOpen && editingUrl) pushOmniboxOverlay();
  }, { passive: true });

  if (tabStrip && typeof ResizeObserver === 'function') {
    const stripObserver = new ResizeObserver(entries => {
      if (fullscreenTransitioning || morphActive) {
        updateTabOverflow();
        return;
      }
      const w = entries?.[0]?.contentRect?.width;
      updateTabDensity(undefined, w);
      scheduleReportTabAnchors();
      if (omniboxOpen && editingUrl) pushOmniboxOverlay();
    });
    stripObserver.observe(tabStrip);
  }
  window.addEventListener('resize', () => {
    if (morphActive) {
      finishTabMorphImmediately();
      updateTabDensity();
      updateTabOverflow();
      scheduleUrlWindowDragZone();
    }
    scheduleReportTabAnchors();
  });
  if (urlForm && typeof ResizeObserver === 'function') {
    const urlFormObserver = new ResizeObserver(() => {
      if (fullscreenTransitioning || morphActive) return;
      scheduleUrlWindowDragZone();
      scheduleReportTabAnchors();
      if (omniboxOpen && editingUrl) pushOmniboxOverlay();
    });
    urlFormObserver.observe(urlForm);
  }

  // ── Tab drag-to-reorder & tear-off to new window ──
  // Partition tab IDs into cohesive drag units so split groups always drag together
  // as one unified block and normal tabs hop cleanly over split groups.
  function buildDragUnits(orderedIds, splitGroups) {
    const groupByTab = new Map();
    for (const g of Array.isArray(splitGroups) ? splitGroups : []) {
      const ids = Array.isArray(g?.tabIds) ? g.tabIds : [];
      if (ids.length < 2) continue;
      for (const tid of ids) groupByTab.set(tid, g);
    }
    const units = [];
    const seenGroups = new Set();
    for (const tid of orderedIds) {
      const g = groupByTab.get(tid);
      if (g) {
        if (seenGroups.has(g.id)) continue;
        seenGroups.add(g.id);
        const members = g.tabIds.filter(id => orderedIds.includes(id));
        if (members.length >= 2) {
          units.push({ key: g.id, tabIds: members, isSplit: true });
          continue;
        }
      }
      units.push({ key: tid, tabIds: [tid], isSplit: false });
    }
    return units;
  }

  function getOrderedTabElements() {
    if (!tabStrip) return [];
    const items = [];
    if (activeTabWrap && activeTabWrap.dataset.tabId) {
      items.push(activeTabWrap);
    }
    for (const pill of tabStrip.querySelectorAll('.tab-pill[data-tab-id]')) {
      items.push(pill);
    }
    items.sort((a, b) => Number(a.style.order || 0) - Number(b.style.order || 0));
    return items;
  }

  function applyDomTabOrder(orderedIds) {
    const byId = new Map();
    if (activeTabWrap?.dataset.tabId) byId.set(activeTabWrap.dataset.tabId, activeTabWrap);
    for (const pill of tabStrip.querySelectorAll('.tab-pill[data-tab-id]')) {
      if (pill.dataset.tabId) byId.set(pill.dataset.tabId, pill);
    }
    orderedIds.forEach((id, idx) => {
      const el = byId.get(id);
      if (el) el.style.order = String(idx * 2 + 1);
    });
  }

  function animateSiblingSlide(beforeLefts, draggedElsSet) {
    if (prefersReducedMotion()) return;
    const moves = [];
    for (const [el, prevLeft] of beforeLefts.entries()) {
      if (draggedElsSet && draggedElsSet.has(el)) continue;
      // Compute true settled layout left (without any in-flight transform)
      const prevTransform = el.style.transform;
      const prevTransition = el.style.transition;
      el.style.transition = 'none';
      el.style.transform = '';
      const nextLeft = el.getBoundingClientRect().left;
      const dx = prevLeft - nextLeft;
      if (Math.abs(dx) > 1) {
        moves.push([el, dx]);
      } else {
        el.style.transition = prevTransition;
        el.style.transform = prevTransform;
      }
    }
    if (!moves.length) return;
    for (const [el, dx] of moves) {
      clearTimeout(siblingSlideTimers.get(el));
      el.style.transition = 'none';
      el.style.transform = `translateX(${dx.toFixed(2)}px)`;
    }
    void tabStrip.offsetWidth;
    for (const [el] of moves) {
      el.style.transition = `transform 180ms ${TAB_MORPH_EASE}`;
      el.style.transform = 'translateX(0)';
      const tid = setTimeout(() => {
        if (!tabDrag || !tabDrag.elsSet?.has(el)) {
          el.style.transition = '';
          el.style.transform = '';
        }
        siblingSlideTimers.delete(el);
      }, 200);
      siblingSlideTimers.set(el, tid);
    }
  }

  function updateDetachHintVisual(willDetach) {
    if (!tabDrag) return;
    for (const node of tabDrag.els) {
      node.classList.toggle('is-detaching', willDetach && (tabDrag.els.length === 1 || node === tabDrag.el));
    }
    tabStrip?.classList.toggle('is-detaching-tab', willDetach);
    document.body.classList.toggle('is-detaching-tab', willDetach);
    if (tabDetachHint) {
      tabDetachHint.hidden = !willDetach;
      const merging = Boolean(willDetach && tabDrag.mergeTarget);
      tabDetachHint.classList.toggle('is-merge-ready', merging);
      if (tabDetachHintText) {
        if (merging) {
          tabDetachHintText.textContent = 'Release to merge into window';
        } else {
          tabDetachHintText.textContent = currentState?.isPrivate
            ? 'Release to open in Private Window'
            : 'Release to open in New Window';
        }
      }
    }
  }

  function probeCrossWindowMergeTarget(drag, screenX, screenY) {
    const now = performance.now();
    if (drag.mergeProbeInFlight || now - (drag.lastMergeProbeAt || 0) < 45) {
      return;
    }
    drag.mergeProbeInFlight = true;
    drag.lastMergeProbeAt = now;
    const probeDrag = drag;
    void invoke('chrome_find_tab_drop_target', { screenX, screenY })
      .then(target => {
        probeDrag.mergeProbeInFlight = false;
        if (tabDrag !== probeDrag || !probeDrag.willDetach) return;
        probeDrag.mergeTarget = target && target.targetWindowId ? target : null;
        updateDetachHintVisual(true);
      })
      .catch(() => {
        probeDrag.mergeProbeInFlight = false;
      });
  }

  function computeUnitWidth(unit, widthsById) {
    let total = 0;
    for (const id of unit.tabIds) {
      total += widthsById.get(id) || 80;
    }
    if (unit.tabIds.length > 1) {
      // Welded split segments overlap the 4px flex gap via margin-left: -4px
      total -= 4 * (unit.tabIds.length - 1);
    }
    return Math.max(40, total);
  }

  function startTabDragSession(drag) {
    if (morphActive) {
      finishTabMorphImmediately();
    }
    finishDragSettleImmediately();
    drag.started = true;
    suppressUrlFocusUntil = performance.now() + 400;
    clearLocalMergeHighlight();
    dismissUrlEditing(true, false);
    void invoke('chrome_hide_tab_popover').catch(() => {});
    void invoke('chrome_hide_menu_popover').catch(() => {});
    hideHoverCardNow();

    // Snapshot settled layout widths for stable, oscillation-free reorder hit-testing
    drag.widthsById = new Map();
    for (const node of getOrderedTabElements()) {
      const id = node.dataset.tabId;
      if (id) drag.widthsById.set(id, node.getBoundingClientRect().width);
    }
    const leadEl = drag.els[0] || drag.el;
    const freshRect = leadEl.getBoundingClientRect();
    drag.elStartLeft = freshRect.left;
    drag.layoutLeft = freshRect.left;
    drag.unitWidth = computeUnitWidth(drag.unit, drag.widthsById);

    tabStrip?.classList.add('is-dragging-tabs');
    for (const node of drag.els) {
      node.classList.add('is-dragging');
    }
    try {
      drag.el.setPointerCapture(drag.pointerId);
    } catch {}
  }

  function settleDraggedElements(els, fromVisualLeft) {
    if (!els || !els.length || prefersReducedMotion()) return;
    const targetLeft = els[0].getBoundingClientRect().left;
    const dx = fromVisualLeft - targetLeft;
    if (Math.abs(dx) <= 1) return;
    finishDragSettleImmediately();
    dragSettlingEls = els.slice();
    for (const el of dragSettlingEls) {
      el.classList.add('is-settling');
      el.style.transition = 'none';
      el.style.transform = `translateX(${dx.toFixed(2)}px)`;
    }
    void dragSettlingEls[0].offsetWidth;
    for (const el of dragSettlingEls) {
      el.style.transition = `transform 170ms ${TAB_MORPH_EASE}`;
      el.style.transform = 'translateX(0)';
    }
    dragSettleTimer = setTimeout(() => {
      finishDragSettleImmediately();
    }, 190);
  }

  function finishTabDrag(e, cancelled) {
    const drag = tabDrag;
    if (!drag) return;
    tabDrag = null;

    try {
      if (drag.el.hasPointerCapture?.(drag.pointerId)) {
        drag.el.releasePointerCapture(drag.pointerId);
      }
    } catch {}

    const leadEl = drag.els[0] || drag.el;
    const visualLeftBeforeRelease = drag.started ? leadEl.getBoundingClientRect().left : null;

    tabStrip?.classList.remove('is-dragging-tabs', 'is-detaching-tab');
    document.body.classList.remove('is-detaching-tab');
    if (tabDetachHint) {
      tabDetachHint.hidden = true;
      tabDetachHint.classList.remove('is-merge-ready');
    }
    void invoke('chrome_clear_tab_drop_highlight').catch(() => {});

    for (const el of getOrderedTabElements()) {
      clearTimeout(siblingSlideTimers.get(el));
      siblingSlideTimers.delete(el);
      el.classList.remove('is-dragging', 'is-detaching');
      el.style.transition = '';
      el.style.transform = '';
    }
    requestAnimationFrame(() => {
      updateUrlWindowDragZone();
      scheduleReportTabAnchors();
    });

    const deferredSnap = pendingStateAfterDrag;
    pendingStateAfterDrag = null;

    if (!drag.started) {
      if (deferredSnap) renderState(deferredSnap);
      if (!cancelled && drag.deferredUrlFocus) {
        focusUrlInputExplicit({ skipEmptySuggestions: false });
      }
      return;
    }

    suppressTabClickUntil = performance.now() + 280;

    if (cancelled) {
      if (currentState?.tabs) {
        applyDomTabOrder(currentState.tabs.map(t => t.id));
        if (typeof visualLeftBeforeRelease === 'number') {
          settleDraggedElements(drag.els, visualLeftBeforeRelease);
        }
      }
      if (deferredSnap) renderState(deferredSnap);
      return;
    }

    const totalTabs = currentState?.tabs?.length || drag.orderedIds.length;
    if (drag.willDetach && drag.mergeTarget?.targetWindowId) {
      const targetWindowId = drag.mergeTarget.targetWindowId;
      const insertIndex = typeof drag.mergeTarget.insertIndex === 'number'
        ? drag.mergeTarget.insertIndex
        : null;
      void invoke('chrome_merge_tab_into_window', {
        tabId: drag.tabId,
        targetWindowId,
        insertIndex,
      })
        .then(snap => {
          if (snap && snap.windowId === currentState?.windowId) {
            renderState(snap);
          }
        })
        .catch(err => {
          console.error(err);
          if (currentState?.tabs) applyDomTabOrder(currentState.tabs.map(t => t.id));
        });
      return;
    }

    if (drag.willDetach && totalTabs > 1) {
      const screenX = typeof e?.screenX === 'number' ? e.screenX : drag.lastScreenX;
      const screenY = typeof e?.screenY === 'number' ? e.screenY : drag.lastScreenY;
      void invoke('chrome_detach_tab_to_new_window', {
        tabId: drag.tabId,
        screenX,
        screenY,
      })
        .then(snap => {
          renderState(snap);
        })
        .catch(err => {
          console.error(err);
          if (currentState?.tabs) applyDomTabOrder(currentState.tabs.map(t => t.id));
        });
      return;
    }

    if (drag.currentUnitIndex !== drag.initialUnitIndex) {
      if (typeof visualLeftBeforeRelease === 'number') {
        settleDraggedElements(drag.els, visualLeftBeforeRelease);
      }
      let flatToIndex = 0;
      for (let i = 0; i < drag.currentUnitIndex; i++) {
        flatToIndex += drag.units[i].tabIds.length;
      }
      const activeId = currentState?.activeTabId || activeTabWrap?.dataset.tabId || '';
      skipNextFlipOrderSig = `${activeId}|${drag.orderedIds.join(',')}`;
      void invoke('chrome_move_tab', {
        tabId: drag.tabId,
        toIndex: flatToIndex,
      })
        .then(snap => {
          renderState(snap);
        })
        .catch(err => {
          console.error(err);
          skipNextFlipOrderSig = '';
          if (currentState?.tabs) applyDomTabOrder(currentState.tabs.map(t => t.id));
        });
      return;
    }

    if (currentState?.tabs) {
      applyDomTabOrder(currentState.tabs.map(t => t.id));
    }
    if (typeof visualLeftBeforeRelease === 'number') {
      settleDraggedElements(drag.els, visualLeftBeforeRelease);
    }
    if (deferredSnap) renderState(deferredSnap);
  }

  tabStrip?.addEventListener('pointerdown', e => {
    if (e.button !== 0 || tabDrag || windowDragPending) return;
    if (e.target?.closest?.('button') || e.target?.closest?.('#activeTabActions')) return;
    const totalTabs = currentState?.tabs?.length || 0;

    // Right-hand empty drag zone inside active tab: dragging moves the whole window;
    // releasing without dragging focuses the URL bar for typing.
    if (e.target?.closest?.('#urlWindowDragZone')) {
      if (editingUrl) return;
      windowDragPending = {
        pointerId: e.pointerId,
        startX: e.clientX,
        startY: e.clientY,
        deferredUrlFocus: true,
      };
      return;
    }

    // Single-tab window: dragging anywhere on the active tab (when not editing URL) moves
    // the whole window; releasing without dragging focuses the URL input for typing.
    if (totalTabs <= 1) {
      const inActive = Boolean(e.target?.closest?.('#activeTabWrap'));
      if (!inActive || editingUrl) return;
      windowDragPending = {
        pointerId: e.pointerId,
        startX: e.clientX,
        startY: e.clientY,
        deferredUrlFocus: true,
      };
      return;
    }

    const pill = e.target?.closest?.('.tab-pill[data-tab-id]');
    const inActive = !pill && Boolean(e.target?.closest?.('#activeTabWrap'));
    if (!pill && !inActive) return;
    if (inActive && editingUrl) return;

    const el = pill || activeTabWrap;
    const tabId = el?.dataset?.tabId;
    if (!tabId) return;

    const orderedEls = getOrderedTabElements();
    const elById = new Map();
    for (const node of orderedEls) {
      if (node.dataset.tabId) elById.set(node.dataset.tabId, node);
    }
    const orderedIds = orderedEls.map(node => node.dataset.tabId).filter(Boolean);
    const units = buildDragUnits(orderedIds, currentState?.splitGroups);
    const initialUnitIndex = units.findIndex(u => u.tabIds.includes(tabId));
    if (initialUnitIndex < 0) return;

    const unit = units[initialUnitIndex];
    const els = unit.tabIds.map(id => elById.get(id)).filter(Boolean);
    if (!els.length) return;

    const tabsArr = Array.isArray(currentState?.tabs) ? currentState.tabs : [];
    const pinnedCount = tabsArr.filter(t => t.pinned).length;
    const draggedTabObj = tabsArr.find(t => t.id === tabId);
    const isPinned = Boolean(draggedTabObj?.pinned);
    const minUnitIndex = isPinned ? 0 : pinnedCount;
    const maxUnitIndex = isPinned ? Math.max(0, pinnedCount - 1) : Math.max(0, units.length - 1);

    const leadRect = els[0].getBoundingClientRect();
    tabDrag = {
      pointerId: e.pointerId,
      tabId,
      el,
      els,
      elsSet: new Set(els),
      unit,
      units,
      isActive: inActive,
      deferredUrlFocus: inActive,
      startX: e.clientX,
      startY: e.clientY,
      lastScreenX: e.screenX,
      lastScreenY: e.screenY,
      startScrollLeft: tabStrip.scrollLeft,
      elStartLeft: leadRect.left,
      layoutLeft: leadRect.left,
      unitWidth: leadRect.width,
      widthsById: new Map(),
      minUnitIndex,
      maxUnitIndex,
      translateX: 0,
      orderedIds,
      initialUnitIndex,
      currentUnitIndex: initialUnitIndex,
      started: false,
      willDetach: false,
      mergeTarget: null,
      mergeProbeInFlight: false,
      lastMergeProbeAt: 0,
    };
  });

  window.addEventListener('pointermove', e => {
    if (windowDragPending && e.pointerId === windowDragPending.pointerId) {
      const dx = e.clientX - windowDragPending.startX;
      const dy = e.clientY - windowDragPending.startY;
      if (Math.hypot(dx, dy) >= 5) {
        windowDragPending = null;
        startNativeWindowDrag();
      }
      return;
    }
    if (!tabDrag || e.pointerId !== tabDrag.pointerId) return;
    const drag = tabDrag;
    drag.lastScreenX = e.screenX;
    drag.lastScreenY = e.screenY;

    const dx = e.clientX - drag.startX;
    const dy = e.clientY - drag.startY;

    if (!drag.started) {
      if (Math.hypot(dx, dy) < 6) return;
      startTabDragSession(drag);
    }

    const stripRect = tabStrip.getBoundingClientRect();
    const vertDist = Math.max(0, stripRect.top - e.clientY, e.clientY - stripRect.bottom);
    const totalTabs = currentState?.tabs?.length || drag.orderedIds.length;
    const nextDetach = totalTabs > 1 && (
      drag.willDetach
        ? !(vertDist <= 22 && Math.abs(dy) <= 32)
        : (vertDist >= 34 || Math.abs(dy) >= 44)
    );
    if (nextDetach !== drag.willDetach) {
      drag.willDetach = nextDetach;
      if (!nextDetach) {
        drag.mergeTarget = null;
        void invoke('chrome_clear_tab_drop_highlight').catch(() => {});
      }
      updateDetachHintVisual(nextDetach);
    }
    if (drag.willDetach) {
      probeCrossWindowMergeTarget(drag, e.screenX, e.screenY);
    }

    // Auto-scroll overflowed tab strip near edges while dragging horizontally
    if (!drag.willDetach && tabStrip.scrollWidth > tabStrip.clientWidth) {
      if (e.clientX < stripRect.left + 28 && tabStrip.scrollLeft > 0) {
        tabStrip.scrollLeft = Math.max(0, tabStrip.scrollLeft - 8);
        updateTabOverflow();
      } else if (e.clientX > stripRect.right - 28) {
        tabStrip.scrollLeft += 8;
        updateTabOverflow();
      }
    }

    const scrollDelta = tabStrip.scrollLeft - drag.startScrollLeft;
    const desiredLeft = drag.elStartLeft + dx - scrollDelta;
    const minLeft = stripRect.left - 24;
    const maxLeft = stripRect.right - Math.min(drag.unitWidth || 100, 140) + 24;
    const clampedLeft = drag.willDetach
      ? desiredLeft
      : Math.max(minLeft, Math.min(maxLeft, desiredLeft));

    if (!drag.willDetach && drag.units.length > 1) {
      const GAP = 4;
      const HYSTERESIS = 4;
      const wD = drag.unitWidth || 100;
      const otherUnits = drag.units.filter(u => u !== drag.unit);
      const dragVisualLeft = (clampedLeft - stripRect.left) + tabStrip.scrollLeft;

      const leftSumBefore = pos => {
        let x = 0;
        for (let i = 0; i < pos; i++) {
          x += computeUnitWidth(otherUnits[i], drag.widthsById) + GAP;
        }
        return x;
      };

      let nextUnitIndex = drag.currentUnitIndex;
      while (nextUnitIndex < drag.maxUnitIndex && nextUnitIndex < otherUnits.length) {
        const curLeft = leftSumBefore(nextUnitIndex);
        const wR = computeUnitWidth(otherUnits[nextUnitIndex], drag.widthsById);
        const rightMid = curLeft + wD + GAP + wR / 2;
        if (dragVisualLeft + wD > rightMid + HYSTERESIS) {
          nextUnitIndex += 1;
        } else {
          break;
        }
      }
      if (nextUnitIndex === drag.currentUnitIndex) {
        while (nextUnitIndex > drag.minUnitIndex && nextUnitIndex > 0) {
          const leftStart = leftSumBefore(nextUnitIndex - 1);
          const wL = computeUnitWidth(otherUnits[nextUnitIndex - 1], drag.widthsById);
          const leftMid = leftStart + wL / 2;
          if (dragVisualLeft < leftMid - HYSTERESIS) {
            nextUnitIndex -= 1;
          } else {
            break;
          }
        }
      }

      if (nextUnitIndex !== drag.currentUnitIndex) {
        const others = getOrderedTabElements().filter(node => !drag.elsSet.has(node));
        const beforeLefts = new Map();
        for (const other of others) {
          beforeLefts.set(other, other.getBoundingClientRect().left);
        }
        const remainingUnits = drag.units.filter(u => u !== drag.unit);
        remainingUnits.splice(nextUnitIndex, 0, drag.unit);
        drag.units = remainingUnits;
        drag.orderedIds = drag.units.flatMap(u => u.tabIds);
        applyDomTabOrder(drag.orderedIds);
        drag.currentUnitIndex = nextUnitIndex;
        animateSiblingSlide(beforeLefts, drag.elsSet);

        // Refresh dragged unit's base layout left after order change so it stays glued under cursor
        for (const node of drag.els) node.style.transform = '';
        drag.layoutLeft = (drag.els[0] || drag.el).getBoundingClientRect().left;
      }
    }

    drag.translateX = clampedLeft - drag.layoutLeft;

    if (drag.willDetach) {
      const pullY = Math.max(-5, Math.min(7, dy * 0.14));
      for (const node of drag.els) {
        if (drag.els.length === 1 || node === drag.el) {
          node.style.transform = `translate(${drag.translateX.toFixed(2)}px, ${pullY.toFixed(2)}px) scale(0.95)`;
        } else {
          node.style.transform = '';
        }
      }
    } else {
      const tx = `translateX(${drag.translateX.toFixed(2)}px)`;
      for (const node of drag.els) {
        node.style.transform = tx;
      }
    }
  });

  window.addEventListener('pointerup', e => {
    if (windowDragPending && e.pointerId === windowDragPending.pointerId) {
      const pending = windowDragPending;
      windowDragPending = null;
      if (pending.deferredUrlFocus) {
        focusUrlInputExplicit({ skipEmptySuggestions: false });
      }
      return;
    }
    if (!tabDrag || e.pointerId !== tabDrag.pointerId) return;
    finishTabDrag(e, false);
  });
  window.addEventListener('pointercancel', e => {
    if (windowDragPending && e.pointerId === windowDragPending.pointerId) {
      windowDragPending = null;
      return;
    }
    if (!tabDrag || e.pointerId !== tabDrag.pointerId) return;
    finishTabDrag(e, true);
  });

  window.addEventListener('keydown', e => {
    if (e.key === 'Escape' && e.shiftKey && !e.metaKey && !e.ctrlKey && !e.altKey) {
      void invoke('chrome_close_pip_keep_playing').catch(() => {});
      return;
    }
    if (e.key === 'Escape' && tabDrag?.started) {
      e.preventDefault();
      finishTabDrag(null, true);
      return;
    }
    if (e.key === 'Escape' && selectedTabIds.size > 0 && !editingUrl) {
      e.preventDefault();
      selectedTabIds.clear();
      syncTabSelectionClasses();
      return;
    }
    if (e.ctrlKey && !e.metaKey && !e.altKey && e.key === 'Tab') {
      e.preventDefault();
      void invoke('chrome_cycle_tab', { delta: e.shiftKey ? -1 : 1 })
        .then(renderState)
        .catch(err => console.error(err));
    } else if (e.key === 'Escape' && activeIsLoading && !editingUrl) {
      e.preventDefault();
      void invoke('chrome_stop_loading').then(renderState).catch(() => {});
    }
  });

  urlInput.addEventListener('focus', () => {
    if (!urlFocusExplicit && performance.now() < suppressUrlFocusUntil) {
      urlInput.blur();
      return;
    }
    const wasExplicit = urlFocusExplicit;
    const skipEmpty = urlFocusSkipEmptySuggestions;
    urlFocusExplicit = false;
    urlFocusSkipEmptySuggestions = false;

    void invoke('chrome_hide_menu_popover').catch(() => {});
    editingUrl = true;
    justFocusedUrl = true;
    setActiveTabEditingClass(true, true);
    updateUrlWindowDragZone();
    const fullUrl = currentState?.activeTab?.url || '';
    if (fullUrl) {
      urlInput.value = fullUrl;
    }
    urlInput.select();
    omniboxUserTyped = urlInput.value;

    if (skipEmpty) {
      return;
    }
    if (wasExplicit) {
      requestOmniboxSuggestions('', { allowInline: false, caretAtEnd: false, isFocusEmpty: true });
      requestAnimationFrame(() => {
        if (omniboxOpen && editingUrl) pushOmniboxOverlay();
      });
      return;
    }
    // Defer non-explicit focus suggestions by 1 frame so clicking any toolbar button
    // (if WebKit ever restores firstResponder before mousedown) cancels before the popup opens.
    cancelPendingUrlFocusOpen();
    urlFocusOpenRaf = requestAnimationFrame(() => {
      urlFocusOpenRaf = null;
      if (!editingUrl || document.activeElement !== urlInput) return;
      if (performance.now() < suppressUrlFocusUntil) {
        dismissUrlEditing(true);
        return;
      }
      requestOmniboxSuggestions('', { allowInline: false, caretAtEnd: false, isFocusEmpty: true });
    });
  });
  urlInput.addEventListener('mouseup', e => {
    if (justFocusedUrl) {
      justFocusedUrl = false;
      e.preventDefault();
    }
  });
  urlInput.addEventListener('compositionstart', () => {
    omniboxIsComposing = true;
  });
  urlInput.addEventListener('compositionend', () => {
    omniboxIsComposing = false;
    const raw = urlInput.value;
    omniboxUserTyped = raw;
    const caretAtEnd = urlInput.selectionStart === raw.length && urlInput.selectionEnd === raw.length;
    requestOmniboxSuggestions(raw, {
      allowInline: !omniboxLastInputWasDelete,
      caretAtEnd,
      isFocusEmpty: raw.trim() === '',
    });
    omniboxLastInputWasDelete = false;
  });
  const STRAY_CONTROL_OR_PUA_RE = /[\u0000-\u001F\u007F\uF700-\uF747]/g;

  function ensureUrlCaretVisible(caretPos) {
    if (!urlInput) return;
    const textBefore = urlInput.value.slice(0, Math.max(0, caretPos));
    const caretX = measureUrlTextWidth(textBefore);
    const pad = 20;
    const viewW = Math.max(40, urlInput.clientWidth - pad);
    if (caretX < urlInput.scrollLeft + 8) {
      urlInput.scrollLeft = Math.max(0, caretX - 16);
    } else if (caretX > urlInput.scrollLeft + viewW) {
      urlInput.scrollLeft = Math.max(0, caretX - viewW + 16);
    }
  }

  function moveUrlCaretHorizontal(dir, mods) {
    const val = urlInput.value;
    const len = val.length;
    const start = urlInput.selectionStart ?? len;
    const end = urlInput.selectionEnd ?? len;
    const selDir = urlInput.selectionDirection || 'none';
    const hasSel = start !== end;
    const shiftKey = Boolean(mods.shiftKey);
    const altKey = Boolean(mods.altKey);
    const metaKey = Boolean(mods.metaKey);
    const ctrlKey = Boolean(mods.ctrlKey);

    if (!shiftKey) {
      let nextPos;
      if (metaKey || ctrlKey) {
        nextPos = dir < 0 ? 0 : len;
      } else if (altKey) {
        nextPos = dir < 0
          ? findUrlWordBoundaryLeft(val, start)
          : findUrlWordBoundaryRight(val, end);
      } else if (hasSel) {
        nextPos = dir < 0 ? start : end;
      } else {
        nextPos = Math.max(0, Math.min(len, start + dir));
      }
      urlInput.setSelectionRange(nextPos, nextPos);
      ensureUrlCaretVisible(nextPos);
      if (hasSel && dir > 0 && nextPos === len) {
        omniboxUserTyped = val;
      }
      return;
    }

    const anchor = selDir === 'backward' ? end : start;
    const focus = selDir === 'backward' ? start : end;
    let nextFocus;
    if (metaKey || ctrlKey) {
      nextFocus = dir < 0 ? 0 : len;
    } else if (altKey) {
      nextFocus = dir < 0
        ? findUrlWordBoundaryLeft(val, focus)
        : findUrlWordBoundaryRight(val, focus);
    } else {
      nextFocus = Math.max(0, Math.min(len, focus + dir));
    }
    if (nextFocus <= anchor) {
      urlInput.setSelectionRange(nextFocus, anchor, 'backward');
    } else {
      urlInput.setSelectionRange(anchor, nextFocus, 'forward');
    }
    ensureUrlCaretVisible(nextFocus);
  }

  urlInput.addEventListener('beforeinput', e => {
    if (typeof e.data === 'string' && STRAY_CONTROL_OR_PUA_RE.test(e.data)) {
      STRAY_CONTROL_OR_PUA_RE.lastIndex = 0;
      e.preventDefault();
      return;
    }
    STRAY_CONTROL_OR_PUA_RE.lastIndex = 0;
    const t = String(e.inputType || '');
    omniboxLastInputWasDelete =
      t.startsWith('delete') || t === 'historyUndo' || t === 'historyRedo';
  });
  urlInput.addEventListener('input', () => {
    justFocusedUrl = false;
    if (omniboxIsComposing) return;
    let raw = urlInput.value;
    if (STRAY_CONTROL_OR_PUA_RE.test(raw)) {
      STRAY_CONTROL_OR_PUA_RE.lastIndex = 0;
      const selStart = urlInput.selectionStart ?? raw.length;
      const prefixClean = raw.slice(0, selStart).replace(STRAY_CONTROL_OR_PUA_RE, '');
      raw = raw.replace(STRAY_CONTROL_OR_PUA_RE, '');
      urlInput.value = raw;
      urlInput.setSelectionRange(prefixClean.length, prefixClean.length);
    }
    STRAY_CONTROL_OR_PUA_RE.lastIndex = 0;
    const wasDelete = omniboxLastInputWasDelete;
    omniboxLastInputWasDelete = false;
    omniboxUserTyped = raw;
    const caretAtEnd = urlInput.selectionStart === raw.length && urlInput.selectionEnd === raw.length;
    requestOmniboxSuggestions(raw, {
      allowInline: !wasDelete,
      caretAtEnd,
      isFocusEmpty: raw.trim() === '',
    });
  });
  urlInput.addEventListener('blur', () => {
    cancelPendingUrlFocusOpen();
    clearTimeout(omniboxDebounceTimer);
    omniboxDebounceTimer = null;
    omniboxSeq += 1;
    editingUrl = false;
    justFocusedUrl = false;
    omniboxSelectedIndex = -1;
    setActiveTabEditingClass(false, true);
    if (currentState?.activeTab?.url) {
      urlInput.value = formatDisplayUrl(currentState.activeTab.url);
    } else {
      urlInput.value = '';
    }
    updateUrlWindowDragZone();
    if (omniboxOpen) {
      void invoke('chrome_omnibox_blur_hide').catch(() => {});
    } else {
      void invoke('chrome_omnibox_cancel_remote').catch(() => {});
    }
  });
  urlInput.addEventListener('keydown', e => {
    justFocusedUrl = false;
    if (e.isComposing || omniboxIsComposing) return;
    if (
      e.key === 'Tab' &&
      !e.shiftKey &&
      !e.metaKey &&
      !e.ctrlKey &&
      !e.altKey &&
      urlInput.selectionStart !== null &&
      urlInput.selectionEnd !== null &&
      urlInput.selectionStart < urlInput.selectionEnd &&
      urlInput.selectionEnd === urlInput.value.length
    ) {
      e.preventDefault();
      const end = urlInput.value.length;
      urlInput.setSelectionRange(end, end);
      omniboxUserTyped = urlInput.value;
      return;
    }
    if (
      e.key === 'ArrowLeft' ||
      e.code === 'ArrowLeft' ||
      e.key === '\uF702' ||
      e.keyCode === 37
    ) {
      e.preventDefault();
      moveUrlCaretHorizontal(-1, e);
      return;
    }
    if (
      e.key === 'ArrowRight' ||
      e.code === 'ArrowRight' ||
      e.key === '\uF703' ||
      e.keyCode === 39
    ) {
      e.preventDefault();
      moveUrlCaretHorizontal(1, e);
      return;
    }
    if (e.key === 'Home' || e.key === '\uF729') {
      e.preventDefault();
      moveUrlCaretHorizontal(-1, { shiftKey: e.shiftKey, metaKey: true, altKey: false, ctrlKey: false });
      return;
    }
    if (e.key === 'End' || e.key === '\uF72B') {
      e.preventDefault();
      moveUrlCaretHorizontal(1, { shiftKey: e.shiftKey, metaKey: true, altKey: false, ctrlKey: false });
      return;
    }
    if (e.key === 'ArrowDown' || e.code === 'ArrowDown' || e.key === '\uF701') {
      e.preventDefault();
      if (omniboxOpen && omniboxMergedItems.length > 0) {
        const nextIdx = omniboxSelectedIndex >= omniboxMergedItems.length - 1
          ? -1
          : omniboxSelectedIndex + 1;
        applyOmniboxPreview(nextIdx);
      } else {
        moveUrlCaretHorizontal(1, { shiftKey: e.shiftKey, metaKey: true, altKey: false, ctrlKey: false });
      }
      return;
    }
    if (e.key === 'ArrowUp' || e.code === 'ArrowUp' || e.key === '\uF700') {
      e.preventDefault();
      if (omniboxOpen && omniboxMergedItems.length > 0) {
        const nextIdx = omniboxSelectedIndex <= -1
          ? omniboxMergedItems.length - 1
          : omniboxSelectedIndex - 1;
        applyOmniboxPreview(nextIdx);
      } else {
        moveUrlCaretHorizontal(-1, { shiftKey: e.shiftKey, metaKey: true, altKey: false, ctrlKey: false });
      }
      return;
    }
    if (e.key && e.key.length === 1 && STRAY_CONTROL_OR_PUA_RE.test(e.key)) {
      STRAY_CONTROL_OR_PUA_RE.lastIndex = 0;
      e.preventDefault();
      return;
    }
    STRAY_CONTROL_OR_PUA_RE.lastIndex = 0;
    if (e.key === 'Escape') {
      e.preventDefault();
      if (omniboxOpen) {
        closeOmnibox(true);
        urlInput.value = omniboxUserTyped;
        const len = omniboxUserTyped.length;
        urlInput.setSelectionRange(len, len);
      } else {
        editingUrl = false;
        urlInput.blur();
      }
    }
  });
  urlForm.addEventListener('submit', e => {
    e.preventDefault();
    const picked = omniboxOpen && omniboxSelectedIndex >= 0
      ? omniboxMergedItems[omniboxSelectedIndex]
      : null;
    const rawInput = urlInput.value;
    closeOmnibox(true);
    editingUrl = false;
    urlInput.blur();
    if (picked) {
      if (!picked.url && typeof picked.displayUrl === 'string' && picked.displayUrl.startsWith('@')) {
        editingUrl = true;
        urlInput.value = picked.displayUrl;
        omniboxUserTyped = picked.displayUrl;
        urlInput.focus({ preventScroll: true });
        const end = picked.displayUrl.length;
        urlInput.setSelectionRange(end, end);
        requestOmniboxSuggestions(picked.displayUrl, { allowInline: false, caretAtEnd: true });
        return;
      }
      if (picked.kind === 'tab' && picked.tabId) {
        void invoke('chrome_switch_tab', { tabId: picked.tabId }).then(renderState).catch(err => console.error(err));
      } else if (picked.kind === 'search') {
        if (picked.url) {
          void invoke('chrome_navigate', { input: picked.url }).then(renderState).catch(err => console.error(err));
        } else {
          void invoke('chrome_navigate_search', { query: picked.text || rawInput }).then(renderState).catch(err => console.error(err));
        }
      } else {
        void invoke('chrome_navigate', { input: picked.url || picked.text || rawInput }).then(renderState).catch(err => console.error(err));
      }
      return;
    }
    void invoke('chrome_navigate', { input: rawInput }).then(renderState).catch(err => console.error(err));
  });

  void listen('chrome-state', event => {
    renderState(event.payload);
  });
  void listen('downloads-state', event => {
    renderDownloadsBadge(event.payload);
  });
  void listen('tab-popover-visibility', event => {
    homeBtn.classList.toggle('popover-open', Boolean(event.payload));
  });
  void listen('menu-popover-visibility', event => {
    const open = Boolean(event.payload);
    menuBtn?.classList.toggle('popover-open', open);
    menuBtn?.setAttribute('aria-expanded', String(open));
  });
  void listen('site-info-popover-visibility', event => {
    const open = Boolean(event.payload);
    activeTabSecurity?.classList.toggle('popover-open', open);
    activeTabSecurity?.setAttribute('aria-expanded', String(open));
  });
  void listen('bookmark-popover-visibility', event => {
    const open = Boolean(event.payload);
    activeTabBookmark?.classList.toggle('popover-open', open);
    activeTabBookmark?.setAttribute('aria-expanded', String(open));
  });
  void listen('omnibox-visibility', event => {
    const open = Boolean(event.payload);
    if (!open) {
      omniboxOpen = false;
      omniboxSelectedIndex = -1;
    }
  });
  void listen('omnibox-fill', event => {
    const text = event?.payload?.text;
    if (typeof text !== 'string' || !text) return;
    editingUrl = true;
    urlInput.value = text;
    omniboxUserTyped = text;
    urlInput.focus({ preventScroll: true });
    const end = text.length;
    urlInput.setSelectionRange(end, end);
    requestOmniboxSuggestions(text, { allowInline: false, caretAtEnd: true });
  });
  void listen('omnibox-picked', () => {
    closeOmnibox(false);
    editingUrl = false;
    justFocusedUrl = false;
    setActiveTabEditingClass(false, false);
    if (document.activeElement === urlInput) {
      urlInput.blur();
    }
    updateUrlWindowDragZone();
  });
  void listen('tab-load-progress', event => {
    const p = event.payload || {};
    if (p.tabId && currentState?.activeTabId && p.tabId !== currentState.activeTabId) return;
    updateLoadProgressBar(p.progress, Boolean(p.loading));
    syncReloadStopButton(Boolean(p.loading));
  });
  void listen('tab-merge-highlight', event => {
    const p = event.payload || {};
    if (p.windowId && window.__WB_WINDOW_ID__ && p.windowId !== window.__WB_WINDOW_ID__) return;
    const isDraggingSelf = Boolean(tabDrag?.started || windowDragPending);
    const active = Boolean(p.active) && !isDraggingSelf;
    tabStrip?.classList.toggle('is-merge-target', active);
    if (tabMergeHint) tabMergeHint.hidden = !active;
  });
  void listen('window-fullscreen', event => {
    const p = event.payload || {};
    if (p.windowId && window.__WB_WINDOW_ID__ && p.windowId !== window.__WB_WINDOW_ID__) return;
    const isFs = Boolean(p.fullscreen);
    const transitioning = Boolean(p.transitioning);
    fullscreenTransitioning = transitioning;
    browserBar.classList.toggle('is-fullscreen', isFs);
    browserBar.classList.toggle('is-fullscreen-transition', transitioning);
    if (!transitioning) {
      requestAnimationFrame(() => {
        updateTabDensity();
        updateUrlWindowDragZone();
      });
    }
  });
  let pendingInitialUrlFocus = Boolean(window.__WB_AUTO_FOCUS_URL__);
  if (pendingInitialUrlFocus) {
    window.__WB_AUTO_FOCUS_URL__ = false;
    window.addEventListener(
      'pointerdown',
      () => {
        pendingInitialUrlFocus = false;
      },
      { once: true, capture: true, passive: true }
    );
    setTimeout(() => {
      pendingInitialUrlFocus = false;
    }, 1500);
  }

  void listen('window-focus', event => {
    const focused = event.payload !== false;
    if (currentState) currentState.windowFocused = focused;
    browserBar.classList.toggle('window-inactive', !focused);
    if (!focused) {
      document.body.classList.remove('pointer-inside');
      cancelPendingUrlFocusOpen();
      if (document.activeElement && typeof document.activeElement.blur === 'function') {
        document.activeElement.blur();
      }
    } else if (pendingInitialUrlFocus) {
      pendingInitialUrlFocus = false;
      focusUrlInputExplicit({ skipEmptySuggestions: true });
    }
  });
  void listen('focus-url', () => {
    focusUrlInputExplicit({ skipEmptySuggestions: false });
  });

  const barExtensionsStrip = document.getElementById('barExtensionsStrip');
  const FALLBACK_BAR_EXT_SVG =
    '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M19.439 7.85c-.049.322.059.648.289.878l1.568 1.568c.47.47.706 1.087.706 1.704s-.235 1.233-.706 1.704l-1.611 1.611a.98.98 0 0 1-.837.276c-.47-.07-.802-.48-.968-.925a2.501 2.501 0 1 0-3.214 3.214c.446.166.855.497.925.968a.979.979 0 0 1-.276.837l-1.61 1.61a2.404 2.404 0 0 1-1.705.707 2.402 2.402 0 0 1-1.704-.706l-1.568-1.568a1.026 1.026 0 0 0-.877-.29c-.493.074-.84.504-1.02.968a2.5 2.5 0 1 1-3.237-3.237c.464-.18.894-.527.967-1.02a1.026 1.026 0 0 0-.289-.877l-1.568-1.568A2.402 2.402 0 0 1 1.998 12c0-.617.236-1.234.706-1.704L4.23 8.77c.24-.24.581-.353.917-.303.515.077.877.528 1.073 1.01a2.5 2.5 0 1 0 3.259-3.259c-.482-.196-.933-.558-1.01-1.073-.05-.336.062-.676.303-.917l1.525-1.525A2.402 2.402 0 0 1 12 1.998c.617 0 1.234.236 1.704.706l1.568 1.568c.23.23.556.338.877.29.493-.074.84-.504 1.02-.968a2.5 2.5 0 1 1 3.237 3.237c-.464.18-.894.527-.967 1.02z"></path></svg>';

  function renderToolbarExtensions(payload) {
    if (!barExtensionsStrip) return;
    // Only show extensions the user has explicitly pinned to the toolbar.
    const list = Array.isArray(payload?.extensions)
      ? payload.extensions.filter(ext => ext && ext.pinned === true).slice(0, 6)
      : [];
    barExtensionsStrip.replaceChildren();
    barExtensionsStrip.hidden = list.length === 0;
    for (const ext of list) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'icon-btn ghost-btn bar-ext-btn';
      btn.disabled = ext.enabled === false;
      btn.title = ext.name || 'Extension';
      btn.setAttribute('aria-label', ext.name || 'Extension');
      if (typeof ext.iconDataUrl === 'string' && ext.iconDataUrl.startsWith('data:image/')) {
        const img = document.createElement('img');
        img.src = ext.iconDataUrl;
        img.alt = '';
        img.className = 'bar-ext-icon-img';
        btn.appendChild(img);
      } else {
        btn.innerHTML = FALLBACK_BAR_EXT_SVG;
      }
      if (typeof ext.badgeText === 'string' && ext.badgeText.trim()) {
        const badge = document.createElement('span');
        badge.className = 'bar-ext-badge';
        badge.textContent = ext.badgeText.trim().slice(0, 4);
        if (typeof ext.badgeBgColor === 'string' && ext.badgeBgColor.trim()) {
          badge.style.backgroundColor = ext.badgeBgColor.trim();
        }
        if (typeof ext.badgeTextColor === 'string' && ext.badgeTextColor.trim()) {
          badge.style.color = ext.badgeTextColor.trim();
        }
        btn.appendChild(badge);
      }
      btn.addEventListener('click', () => {
        const rect = btn.getBoundingClientRect();
        const anchorX = rect.left + rect.width / 2;
        void invoke('chrome_open_extension_popup', { id: ext.id, anchorX }).catch(err =>
          console.error(err)
        );
      });
      barExtensionsStrip.appendChild(btn);
    }
  }

  const BM_GLOBE_SVG =
    '<svg width="11.5" height="11.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"></circle><line x1="3.6" y1="9" x2="20.4" y2="9"></line><line x1="3.6" y1="15" x2="20.4" y2="15"></line><path d="M11.5 3a17 17 0 0 0 0 18"></path><path d="M12.5 3a17 17 0 0 1 0 18"></path></svg>';
  const BM_FOLDER_SVG =
    '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"></path></svg>';
  const BM_CHEVRON_SVG =
    '<svg class="bm-bar-folder-chevron" width="9" height="9" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><polyline points="6 9 12 15 18 9"></polyline></svg>';

  function renderBookmarksBarEntries(entries, folders = []) {
    if (!bookmarksBar) return;
    bookmarksBar.replaceChildren();
    const list = Array.isArray(entries) ? entries : [];
    const folderSet = new Set();
    for (const f of Array.isArray(folders) ? folders : []) {
      const top = String(f || '').split('/')[0]?.trim();
      if (top && top !== 'Bookmarks') folderSet.add(top);
    }
    for (const bm of list) {
      const top = String(bm?.folder || 'Bookmarks').split('/')[0]?.trim();
      if (top && top !== 'Bookmarks') folderSet.add(top);
    }
    const topFolders = Array.from(folderSet).sort((a, b) => a.localeCompare(b));
    const rootBookmarks = list.filter(bm => !bm?.folder || bm.folder === 'Bookmarks').slice(0, 24);

    if (topFolders.length === 0 && rootBookmarks.length === 0) {
      const empty = document.createElement('span');
      empty.className = 'bm-bar-empty';
      empty.textContent = 'No bookmarks yet — press ⌘D to bookmark a page';
      bookmarksBar.appendChild(empty);
      return;
    }

    for (const folderName of topFolders) {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'bm-bar-item is-folder';
      btn.title = `${folderName} folder`;
      const icon = document.createElement('span');
      icon.className = 'bm-bar-icon';
      icon.setAttribute('aria-hidden', 'true');
      icon.innerHTML = BM_FOLDER_SVG;
      const lbl = document.createElement('span');
      lbl.className = 'bm-bar-label';
      lbl.textContent = folderName;
      btn.append(icon, lbl);
      btn.insertAdjacentHTML('beforeend', BM_CHEVRON_SVG);
      btn.addEventListener('click', () => {
        const rect = btn.getBoundingClientRect();
        void invoke('chrome_show_bookmark_folder_menu', {
          folder: folderName,
          anchorX: rect.left,
        })
          .then(snap => {
            if (snap) renderState(snap);
          })
          .catch(err => console.error(err));
      });
      bookmarksBar.appendChild(btn);
    }

    if (topFolders.length > 0 && rootBookmarks.length > 0) {
      const sep = document.createElement('span');
      sep.className = 'bm-bar-sep';
      sep.setAttribute('aria-hidden', 'true');
      bookmarksBar.appendChild(sep);
    }

    for (const bm of rootBookmarks) {
      if (!bm || !bm.url) continue;
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'bm-bar-item';
      btn.title = bm.title ? `${bm.title}\n${bm.url}` : bm.url;

      const icon = document.createElement('span');
      icon.className = 'bm-bar-icon';
      icon.setAttribute('aria-hidden', 'true');
      const fav = typeof bm.favicon === 'string' ? bm.favicon : '';
      if (fav && (fav.startsWith('http') || fav.startsWith('data:image/'))) {
        const img = document.createElement('img');
        img.src = fav;
        img.alt = '';
        img.addEventListener('error', () => { icon.innerHTML = BM_GLOBE_SVG; }, { once: true });
        icon.appendChild(img);
      } else {
        icon.innerHTML = BM_GLOBE_SVG;
      }

      const lbl = document.createElement('span');
      lbl.className = 'bm-bar-label';
      lbl.textContent = bm.title || bm.url;

      btn.append(icon, lbl);
      btn.addEventListener('click', ev => {
        if (ev.metaKey || ev.ctrlKey) {
          void invoke('chrome_open_url', { url: bm.url, newTab: true }).catch(err => console.error(err));
        } else {
          void invoke('chrome_navigate', { input: bm.url }).then(renderState).catch(err => console.error(err));
        }
      });
      btn.addEventListener('auxclick', ev => {
        if (ev.button === 1) {
          ev.preventDefault();
          void invoke('chrome_open_url', { url: bm.url, newTab: true }).catch(err => console.error(err));
        }
      });
      bookmarksBar.appendChild(btn);
    }
  }

  function refreshBookmarksBar() {
    if (!bookmarksBar || !bookmarksBarVisible) return;
    bookmarksBarLoaded = true;
    void invoke('chrome_get_bookmarks')
      .then(res => renderBookmarksBarEntries(res?.entries || res || [], res?.folders || []))
      .catch(() => {});
  }

  function syncBookmarksBarVisibility(show) {
    const next = Boolean(show);
    const changed = next !== bookmarksBarVisible;
    bookmarksBarVisible = next;
    if (bookmarksBar) bookmarksBar.hidden = !next;
    if (next && (changed || !bookmarksBarLoaded)) {
      refreshBookmarksBar();
    }
  }

  // ── Drag-and-drop text/URLs onto the URL bar or tab bar ──
  function hasTextDragPayload(dt) {
    if (!dt) return false;
    const types = Array.from(dt.types || []);
    return types.includes('text/plain') || types.includes('text/uri-list');
  }

  function extractDroppedText(dt) {
    if (!dt) return '';
    const uriList = String(dt.getData('text/uri-list') || '').trim();
    if (uriList) {
      const firstLine = uriList
        .split(/\r?\n/)
        .map(line => line.trim())
        .find(line => line && !line.startsWith('#'));
      if (firstLine) return firstLine;
    }
    return String(dt.getData('text/plain') || '').trim();
  }

  function clearTextDropTargets() {
    urlForm?.classList.remove('is-text-drop-target');
    tabStrip?.classList.remove('is-text-drop-target');
    newTabBtn?.classList.remove('is-text-drop-target');
  }

  function insertDroppedTextIntoUrlBar(text) {
    if (!urlInput || !text) return;
    const cleanText = text.replace(/[\r\n]+/g, ' ').trim();
    if (!cleanText) return;
    suppressUrlFocusUntil = 0;
    cancelPendingUrlFocusOpen();
    if (editingUrl && document.activeElement === urlInput) {
      const cur = urlInput.value;
      const start = urlInput.selectionStart ?? cur.length;
      const end = urlInput.selectionEnd ?? cur.length;
      const next = cur.slice(0, start) + cleanText + cur.slice(end);
      urlInput.value = next;
      const caret = start + cleanText.length;
      urlInput.setSelectionRange(caret, caret);
      ensureUrlCaretVisible(caret);
    } else {
      urlFocusExplicit = true;
      urlFocusSkipEmptySuggestions = true;
      editingUrl = true;
      justFocusedUrl = false;
      setActiveTabEditingClass(true, true);
      updateUrlWindowDragZone();
      urlInput.focus({ preventScroll: true });
      urlInput.value = cleanText;
      urlInput.setSelectionRange(cleanText.length, cleanText.length);
      ensureUrlCaretVisible(cleanText.length);
    }
    omniboxUserTyped = urlInput.value;
    requestOmniboxSuggestions(urlInput.value, {
      allowInline: false,
      caretAtEnd: urlInput.selectionStart === urlInput.value.length && urlInput.selectionEnd === urlInput.value.length,
      isFocusEmpty: false,
    });
  }

  urlForm?.addEventListener('dragover', e => {
    if (!hasTextDragPayload(e.dataTransfer)) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
    tabStrip?.classList.remove('is-text-drop-target');
    newTabBtn?.classList.remove('is-text-drop-target');
    urlForm.classList.add('is-text-drop-target');
  });
  urlForm?.addEventListener('dragleave', e => {
    if (!urlForm.contains(e.relatedTarget)) {
      urlForm.classList.remove('is-text-drop-target');
    }
  });
  urlForm?.addEventListener('drop', e => {
    const text = extractDroppedText(e.dataTransfer);
    clearTextDropTargets();
    if (!text) return;
    e.preventDefault();
    e.stopPropagation();
    insertDroppedTextIntoUrlBar(text);
  });

  function wireNewTabTextDropZone(el) {
    if (!el) return;
    el.addEventListener('dragover', e => {
      if (e.target?.closest?.('#urlForm')) return;
      if (!hasTextDragPayload(e.dataTransfer)) return;
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
      urlForm?.classList.remove('is-text-drop-target');
      el.classList.add('is-text-drop-target');
    });
    el.addEventListener('dragleave', e => {
      if (!el.contains(e.relatedTarget)) {
        el.classList.remove('is-text-drop-target');
      }
    });
    el.addEventListener('drop', e => {
      if (e.target?.closest?.('#urlForm')) return;
      const text = extractDroppedText(e.dataTransfer);
      clearTextDropTargets();
      if (!text) return;
      e.preventDefault();
      e.stopPropagation();
      void invoke('chrome_open_dropped_text_in_new_tab', { text })
        .then(renderState)
        .catch(err => console.error(err));
    });
  }
  wireNewTabTextDropZone(tabStrip);
  wireNewTabTextDropZone(newTabBtn);
  window.addEventListener('dragend', clearTextDropTargets);
  window.addEventListener('blur', clearTextDropTargets);

  let hoverCardVisible = false;
  let hoverCardTabId = null;
  let hoverCardTimer = null;

  function cancelHoverCardTimer() {
    if (hoverCardTimer !== null) {
      clearTimeout(hoverCardTimer);
      hoverCardTimer = null;
    }
  }

  function hideHoverCardNow() {
    cancelHoverCardTimer();
    hoverCardTabId = null;
    if (hoverCardVisible) {
      hoverCardVisible = false;
      void invoke('chrome_hide_tab_hover_card').catch(() => {});
    }
  }

  void listen('tab-hover-card-visibility', event => {
    hoverCardVisible = Boolean(event?.payload);
    if (!hoverCardVisible) hoverCardTabId = null;
  });

  tabStrip?.addEventListener('pointerover', e => {
    const pill = e.target?.closest?.('.tab-pill[data-tab-id]');
    if (!pill || tabDrag || editingUrl) return;
    const tid = pill.dataset.tabId;
    if (!tid) return;
    if (tid === hoverCardTabId && hoverCardVisible) {
      cancelHoverCardTimer();
      void invoke('chrome_tab_hover_card_hover', { source: 'pill', hovered: true }).catch(() => {});
      return;
    }
    cancelHoverCardTimer();
    const delay = hoverCardVisible ? 0 : 220;
    hoverCardTimer = setTimeout(() => {
      hoverCardTimer = null;
      if (tabDrag || editingUrl || !pill.isConnected) return;
      const rect = pill.getBoundingClientRect();
      hoverCardTabId = tid;
      void invoke('chrome_show_tab_hover_card', {
        tabId: tid,
        anchorX: rect.left,
        anchorW: rect.width,
      }).catch(() => {});
    }, delay);
  });

  tabStrip?.addEventListener('pointerout', e => {
    const fromPill = e.target?.closest?.('.tab-pill[data-tab-id]');
    if (!fromPill) return;
    const toPill = e.relatedTarget?.closest?.('.tab-pill[data-tab-id]');
    if (toPill === fromPill) return;
    if (!toPill) {
      cancelHoverCardTimer();
      void invoke('chrome_tab_hover_card_hover', { source: 'pill', hovered: false }).catch(() => {});
    }
  });

  tabStrip?.addEventListener('mouseleave', () => {
    cancelHoverCardTimer();
    void invoke('chrome_tab_hover_card_hover', { source: 'pill', hovered: false }).catch(() => {});
  });

  tabStrip?.addEventListener('pointerdown', () => {
    hideHoverCardNow();
  }, { capture: true });

  tabStrip?.addEventListener('contextmenu', () => {
    hideHoverCardNow();
  }, { capture: true });

  const menuUpdateDot = document.getElementById('menuUpdateDot');
  function syncMenuUpdateDot(snap) {
    if (!menuUpdateDot) return;
    const isReady = snap?.status === 'ready';
    const hasUpdate = snap?.status === 'available' || isReady;
    menuUpdateDot.hidden = !hasUpdate;
    if (menuBtn) {
      menuBtn.title = isReady
        ? `Menu — Restart to update to v${snap.latestVersion || ''}`
        : hasUpdate
          ? `Menu — Update v${snap.latestVersion || ''} available`
          : 'Menu';
    }
  }
  void listen('updater-state-changed', event => syncMenuUpdateDot(event.payload));
  void invoke('chrome_get_updater_state').then(syncMenuUpdateDot).catch(() => {});

  void document.fonts?.ready?.then(() => updateUrlWindowDragZone()).catch(() => {});
  void listen('menu-extensions', event => renderToolbarExtensions(event.payload));
  void listen('bookmarks-updated', () => refreshBookmarksBar());
  void invoke('chrome_get_state')
    .then(snap => {
      renderState(snap);
      if (pendingInitialUrlFocus) {
        focusUrlInputExplicit({ skipEmptySuggestions: true });
        if (document.hasFocus()) {
          pendingInitialUrlFocus = false;
        }
      }
    })
    .catch(err => console.error(err));
  void invoke('chrome_get_downloads').then(renderDownloadsBadge).catch(() => {});
  void invoke('chrome_get_menu_extensions').then(renderToolbarExtensions).catch(() => {});
})();
