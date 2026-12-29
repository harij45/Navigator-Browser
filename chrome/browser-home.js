(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const bodyEl = document.body;
  const launcherShell = document.getElementById('launcherShell');
  const launcherGroup = document.getElementById('launcherGroup');
  const clockEl = document.getElementById('launcherClock');
  const shortcutsEl = document.getElementById('launcherShortcuts');
  const privateHomeShell = document.getElementById('privateHomeShell');
  const privateSearchForm = document.getElementById('privateSearchForm');
  const privateSearchInput = document.getElementById('privateSearchInput');
  const greetingEl = document.getElementById('launcherGreeting');
  const bgImg = document.getElementById('launcherBgImg');
  const bgScrim = document.getElementById('launcherBgScrim');
  const newTabWash = document.getElementById('launcherNewTabWash');
  const lightSchemeMq = window.matchMedia('(prefers-color-scheme: light)');
  const reducedMotionMq = window.matchMedia('(prefers-reduced-motion: reduce)');

  const modalBackdrop = document.getElementById('shortcutModalBackdrop');
  const modalForm = document.getElementById('shortcutModalForm');
  const modalTitle = document.getElementById('shortcutModalTitle');
  const modalCloseBtn = document.getElementById('shortcutModalClose');
  const nameInput = document.getElementById('shortcutNameInput');
  const urlInput = document.getElementById('shortcutUrlInput');
  const fieldErrorEl = document.getElementById('shortcutFieldError');
  const removeBtn = document.getElementById('shortcutRemoveBtn');
  const cancelBtn = document.getElementById('shortcutCancelBtn');
  const saveBtn = document.getElementById('shortcutSaveBtn');

  const {
    formatHomeClockLine,
    normalizeShortcutUrl,
    defaultShortcutTitle,
    reorderList,
    analyzeIconNeedsLightPlate,
  } = window.WBUtils || {};

  const MAX_SHORTCUTS = 6;
  let widgetState = {
    showShortcuts: false,
    showTime: false,
    showDate: false,
    shortcuts: [],
  };
  let clockTimer = null;
  let editingShortcutId = null;
  let dragState = null;
  let iconAnalyzeCanvas = null;
  // origin -> { found: boolean, dataUrl: string|null, needsLightPlate: boolean }
  const shortcutIconCache = new Map();
  const shortcutIconInflight = new Map();

  // Subtle 4-color full-page layered mesh gradient washes triggered briefly when opening a new tab.
  function buildFourColorWash([c1, c2, c3, c4]) {
    return {
      mesh: [
        `radial-gradient(ellipse 84% 82% at 8% 10%, ${c1}, transparent 76%)`,
        `radial-gradient(ellipse 84% 82% at 92% 12%, ${c2}, transparent 76%)`,
        `radial-gradient(ellipse 84% 82% at 10% 90%, ${c3}, transparent 76%)`,
        `radial-gradient(ellipse 84% 82% at 90% 88%, ${c4}, transparent 76%)`,
        `radial-gradient(ellipse 68% 64% at 4% 50%, ${c1}, transparent 74%)`,
        `radial-gradient(ellipse 68% 64% at 96% 50%, ${c2}, transparent 74%)`,
      ].join(', '),
      detail: [
        `radial-gradient(ellipse 56% 52% at 16% 48%, ${c3}, transparent 72%)`,
        `radial-gradient(ellipse 56% 52% at 84% 44%, ${c4}, transparent 72%)`,
        `radial-gradient(ellipse 58% 46% at 46% 22%, ${c2}, transparent 72%)`,
        `radial-gradient(ellipse 58% 46% at 54% 78%, ${c1}, transparent 72%)`,
      ].join(', '),
    };
  }

  const WASH_PRESETS_DARK = [
    buildFourColorWash([
      'rgba(99, 102, 241, 0.17)',
      'rgba(244, 114, 182, 0.14)',
      'rgba(45, 212, 191, 0.13)',
      'rgba(251, 191, 36, 0.11)',
    ]),
    buildFourColorWash([
      'rgba(56, 189, 248, 0.16)',
      'rgba(167, 139, 250, 0.16)',
      'rgba(251, 113, 133, 0.13)',
      'rgba(52, 211, 153, 0.12)',
    ]),
    buildFourColorWash([
      'rgba(251, 146, 60, 0.13)',
      'rgba(232, 121, 249, 0.14)',
      'rgba(96, 165, 250, 0.16)',
      'rgba(34, 211, 238, 0.13)',
    ]),
    buildFourColorWash([
      'rgba(192, 132, 252, 0.16)',
      'rgba(16, 185, 129, 0.13)',
      'rgba(245, 158, 11, 0.11)',
      'rgba(129, 140, 248, 0.16)',
    ]),
  ];

  const WASH_PRESETS_LIGHT = [
    buildFourColorWash([
      'rgba(99, 102, 241, 0.13)',
      'rgba(244, 114, 182, 0.11)',
      'rgba(20, 184, 166, 0.11)',
      'rgba(245, 158, 11, 0.10)',
    ]),
    buildFourColorWash([
      'rgba(14, 165, 233, 0.12)',
      'rgba(139, 92, 246, 0.12)',
      'rgba(244, 63, 94, 0.10)',
      'rgba(16, 185, 129, 0.11)',
    ]),
    buildFourColorWash([
      'rgba(249, 115, 22, 0.10)',
      'rgba(217, 70, 239, 0.11)',
      'rgba(59, 130, 246, 0.12)',
      'rgba(6, 182, 212, 0.11)',
    ]),
    buildFourColorWash([
      'rgba(168, 85, 247, 0.12)',
      'rgba(16, 185, 129, 0.10)',
      'rgba(234, 179, 8, 0.09)',
      'rgba(99, 102, 241, 0.12)',
    ]),
  ];

  const WASH_PRESETS_PRIVATE = [
    buildFourColorWash([
      'rgba(139, 92, 246, 0.19)',
      'rgba(217, 70, 239, 0.14)',
      'rgba(99, 102, 241, 0.17)',
      'rgba(56, 189, 248, 0.13)',
    ]),
    buildFourColorWash([
      'rgba(168, 85, 247, 0.18)',
      'rgba(99, 102, 241, 0.16)',
      'rgba(236, 72, 153, 0.13)',
      'rgba(129, 140, 248, 0.16)',
    ]),
    buildFourColorWash([
      'rgba(99, 102, 241, 0.17)',
      'rgba(192, 132, 252, 0.17)',
      'rgba(56, 189, 248, 0.13)',
      'rgba(217, 70, 239, 0.14)',
    ]),
  ];

  let isPrivateMode = false;
  let hasResolvedPrivateMode = false;
  let hasActiveBg = false;
  let hasResolvedBg = false;
  let bgLoadSeq = 0;
  let analyzeRaf = 0;
  let regionCanvas = null;
  let overallCanvas = null;

  const seenHomeTabIds = new Set();
  let washCursor = 0;
  let lastHomeTabId = null;
  let hasInitializedHomeTab = false;

  function isLightThemeActive() {
    return document.documentElement.dataset.theme === 'light' && !isPrivateMode;
  }

  function washPresets() {
    if (isPrivateMode) return WASH_PRESETS_PRIVATE;
    return isLightThemeActive() ? WASH_PRESETS_LIGHT : WASH_PRESETS_DARK;
  }

  function clearNewTabWash() {
    if (!newTabWash) return;
    newTabWash.classList.remove('is-washing');
    newTabWash.hidden = true;
  }

  function triggerNewTabWash() {
    if (!newTabWash || reducedMotionMq.matches) return;
    if (!isPrivateMode && (!hasResolvedBg || hasActiveBg)) return;
    const presets = washPresets();
    const preset = presets[washCursor % presets.length];
    washCursor += 1;
    newTabWash.hidden = false;
    newTabWash.style.setProperty('--launcher-wash-bg', preset.mesh);
    newTabWash.style.setProperty('--launcher-wash-detail', preset.detail);
    newTabWash.classList.remove('is-washing');
    void newTabWash.offsetWidth;
    newTabWash.classList.add('is-washing');
  }

  function handleChromeState(snap) {
    if (!snap) return;
    if (typeof snap.isPrivate === 'boolean') {
      applyPrivateMode(snap.isPrivate);
    }
    if (Array.isArray(snap.tabs)) {
      const liveIds = new Set(snap.tabs.map(t => t.id));
      for (const id of seenHomeTabIds) {
        if (!liveIds.has(id)) seenHomeTabIds.delete(id);
      }
    }
    const activeTab = snap.activeTab || null;
    const activeId = snap.activeTabId || activeTab?.id || null;
    const isHomeTab = Boolean(activeId && activeTab && !activeTab.url);

    if (isHomeTab) {
      const isNewHomeTab = !seenHomeTabIds.has(activeId);
      seenHomeTabIds.add(activeId);
      if (hasInitializedHomeTab && isNewHomeTab && activeId !== lastHomeTabId) {
        triggerNewTabWash();
      }
      hasInitializedHomeTab = true;
      lastHomeTabId = activeId;
    }
  }

  function greetingFor(hour) {
    if (hour >= 5 && hour < 12) return 'Good morning';
    if (hour >= 12 && hour < 17) return 'Good afternoon';
    if (hour >= 17) return 'Good evening';
    return 'Hello, night owl';
  }

  function updateGreeting() {
    if (!greetingEl) return;
    const text = greetingFor(new Date().getHours());
    if (greetingEl.textContent !== text) {
      greetingEl.textContent = text;
      scheduleContrastAnalysis();
    }
  }

  function clearClockTimer() {
    if (clockTimer !== null) {
      clearTimeout(clockTimer);
      clockTimer = null;
    }
  }

  function updateClockWidget() {
    if (!clockEl) return;
    clearClockTimer();
    const show = !isPrivateMode && (widgetState.showTime || widgetState.showDate);
    if (!show) {
      clockEl.hidden = true;
      clockEl.textContent = '';
      return;
    }
    const now = new Date();
    const line = typeof formatHomeClockLine === 'function'
      ? formatHomeClockLine(now, {
          showTime: widgetState.showTime,
          showDate: widgetState.showDate,
        })
      : '';
    if (!line) {
      clockEl.hidden = true;
      clockEl.textContent = '';
      return;
    }
    const changed = clockEl.hidden || clockEl.textContent !== line;
    clockEl.textContent = line;
    clockEl.hidden = false;
    if (changed) scheduleContrastAnalysis();

    // Align next tick to the start of the next minute (or next midnight for date-only)
    const msUntilNextMinute = Math.max(
      1000,
      (60 - now.getSeconds()) * 1000 - now.getMilliseconds() + 45
    );
    clockTimer = setTimeout(() => {
      clockTimer = null;
      if (!isPrivateMode) {
        updateGreeting();
        updateClockWidget();
      }
    }, msUntilNextMinute);
  }

  function shortcutOriginKey(rawUrl) {
    try {
      const u = new URL(rawUrl);
      if (u.protocol === 'http:' || u.protocol === 'https:') {
        return u.origin.toLowerCase();
      }
    } catch {}
    return '';
  }

  function detectDarkTransparentIcon(img) {
    if (typeof analyzeIconNeedsLightPlate !== 'function') return false;
    try {
      if (!iconAnalyzeCanvas) {
        iconAnalyzeCanvas = document.createElement('canvas');
        iconAnalyzeCanvas.width = 28;
        iconAnalyzeCanvas.height = 28;
      }
      const ctx = iconAnalyzeCanvas.getContext('2d', { willReadFrequently: true });
      if (!ctx) return false;
      ctx.clearRect(0, 0, 28, 28);
      ctx.drawImage(img, 0, 0, 28, 28);
      const { data } = ctx.getImageData(0, 0, 28, 28);
      return analyzeIconNeedsLightPlate(data);
    } catch {
      return false;
    }
  }

  function loadHighResShortcutIcon(rawUrl) {
    const key = shortcutOriginKey(rawUrl);
    if (!key) return Promise.resolve({ found: false, dataUrl: null, needsLightPlate: false });
    if (shortcutIconCache.has(key)) {
      return Promise.resolve(shortcutIconCache.get(key));
    }
    if (shortcutIconInflight.has(key)) {
      return shortcutIconInflight.get(key);
    }
    const promise = invoke('chrome_fetch_shortcut_icon', { url: rawUrl })
      .then(res => {
        if (!res?.found || !res.dataUrl) {
          const miss = { found: false, dataUrl: null, needsLightPlate: false };
          shortcutIconCache.set(key, miss);
          return miss;
        }
        return new Promise(resolve => {
          const probe = new Image();
          probe.decoding = 'async';
          probe.onload = () => {
            if (!probe.naturalWidth || !probe.naturalHeight) {
              const miss = { found: false, dataUrl: null, needsLightPlate: false };
              shortcutIconCache.set(key, miss);
              resolve(miss);
              return;
            }
            const needsLightPlate = detectDarkTransparentIcon(probe);
            const hit = { found: true, dataUrl: res.dataUrl, needsLightPlate };
            shortcutIconCache.set(key, hit);
            resolve(hit);
          };
          probe.onerror = () => {
            const miss = { found: false, dataUrl: null, needsLightPlate: false };
            shortcutIconCache.set(key, miss);
            resolve(miss);
          };
          probe.src = res.dataUrl;
        });
      })
      .catch(() => {
        const miss = { found: false, dataUrl: null, needsLightPlate: false };
        shortcutIconCache.set(key, miss);
        return miss;
      })
      .finally(() => {
        shortcutIconInflight.delete(key);
      });
    shortcutIconInflight.set(key, promise);
    return promise;
  }

  function shortcutMonogram(title, rawUrl) {
    const cleanTitle = String(title || '').trim();
    if (cleanTitle) return cleanTitle.charAt(0).toUpperCase();
    try {
      const host = new URL(rawUrl).hostname.replace(/^www\./i, '');
      if (host) return host.charAt(0).toUpperCase();
    } catch {}
    return '•';
  }

  function persistShortcuts(nextShortcuts) {
    const clean = Array.isArray(nextShortcuts) ? nextShortcuts.slice(0, MAX_SHORTCUTS) : [];
    widgetState = { ...widgetState, shortcuts: clean };
    renderShortcuts();
    void invoke('chrome_update_settings', {
      patch: { homeWidgets: { shortcuts: clean } },
    })
      .then(payload => applyWidgetSettingsPayload(payload))
      .catch(() => {});
  }

  function openShortcutModal(existing = null) {
    if (!modalBackdrop || !modalForm) return;
    editingShortcutId = existing ? existing.id : null;
    if (modalTitle) modalTitle.textContent = existing ? 'Edit shortcut' : 'Add shortcut';
    if (saveBtn) saveBtn.textContent = existing ? 'Save' : 'Add';
    if (removeBtn) removeBtn.hidden = !existing;
    if (nameInput) nameInput.value = existing ? existing.title : '';
    if (urlInput) urlInput.value = existing ? existing.url : '';
    if (fieldErrorEl) {
      fieldErrorEl.textContent = '';
      fieldErrorEl.hidden = true;
    }
    modalBackdrop.hidden = false;
    requestAnimationFrame(() => {
      if (existing) {
        nameInput?.focus();
        nameInput?.select();
      } else {
        urlInput?.focus();
      }
    });
  }

  function closeShortcutModal() {
    if (!modalBackdrop) return;
    modalBackdrop.hidden = true;
    editingShortcutId = null;
  }

  function renderShortcuts() {
    if (!shortcutsEl) return;
    const show = !isPrivateMode && widgetState.showShortcuts;
    shortcutsEl.hidden = !show;
    if (!show) {
      shortcutsEl.replaceChildren();
      return;
    }

    const items = Array.isArray(widgetState.shortcuts)
      ? widgetState.shortcuts.slice(0, MAX_SHORTCUTS)
      : [];
    shortcutsEl.replaceChildren();
    shortcutsEl.classList.toggle('is-empty', items.length === 0);

    items.forEach((sc, index) => {
      const item = document.createElement('div');
      item.className = 'launcher-shortcut';
      item.dataset.shortcutId = sc.id;
      item.dataset.shortcutIndex = String(index);

      const linkBtn = document.createElement('button');
      linkBtn.type = 'button';
      linkBtn.className = 'launcher-shortcut-btn';
      linkBtn.title = `${sc.title} — ${sc.url}`;
      linkBtn.setAttribute('aria-label', sc.title);

      const tile = document.createElement('span');
      tile.className = 'launcher-shortcut-tile';
      tile.setAttribute('aria-hidden', 'true');

      const renderMono = () => {
        tile.replaceChildren();
        const mono = document.createElement('span');
        mono.className = 'launcher-shortcut-mono';
        mono.textContent = shortcutMonogram(sc.title, sc.url);
        tile.appendChild(mono);
      };

      const renderIconResult = result => {
        if (!result?.found || !result.dataUrl) {
          renderMono();
          return;
        }
        tile.replaceChildren();
        const wrap = document.createElement('span');
        wrap.className = `launcher-shortcut-icon-wrap${result.needsLightPlate ? ' needs-light-plate' : ''}`;
        const img = document.createElement('img');
        img.className = 'launcher-shortcut-favicon';
        img.alt = '';
        img.decoding = 'async';
        img.draggable = false;
        img.addEventListener('error', renderMono);
        img.src = result.dataUrl;
        wrap.appendChild(img);
        tile.appendChild(wrap);
      };

      const originKey = shortcutOriginKey(sc.url);
      if (originKey && shortcutIconCache.has(originKey)) {
        renderIconResult(shortcutIconCache.get(originKey));
      } else {
        renderMono();
        void loadHighResShortcutIcon(sc.url).then(result => {
          if (!tile.isConnected) return;
          renderIconResult(result);
        });
      }

      const label = document.createElement('span');
      label.className = 'launcher-shortcut-label';
      label.textContent = sc.title;

      linkBtn.append(tile, label);

      const editBtn = document.createElement('button');
      editBtn.type = 'button';
      editBtn.className = 'launcher-shortcut-edit';
      editBtn.title = `Edit ${sc.title}`;
      editBtn.setAttribute('aria-label', `Edit ${sc.title}`);
      editBtn.innerHTML =
        '<svg width="11" height="11" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">' +
        '<circle cx="5.5" cy="12" r="2"></circle>' +
        '<circle cx="12" cy="12" r="2"></circle>' +
        '<circle cx="18.5" cy="12" r="2"></circle>' +
        '</svg>';
      editBtn.addEventListener('pointerdown', e => e.stopPropagation());
      editBtn.addEventListener('click', e => {
        e.stopPropagation();
        openShortcutModal(sc);
      });

      item.addEventListener('contextmenu', e => {
        e.preventDefault();
        openShortcutModal(sc);
      });

      // Pointer-based click & smooth horizontal drag-to-reorder
      linkBtn.addEventListener('pointerdown', e => {
        if (e.button !== 0 || items.length < 1) return;
        dragState = {
          pointerId: e.pointerId,
          shortcut: sc,
          fromIndex: index,
          targetIndex: index,
          itemEl: item,
          startX: e.clientX,
          startY: e.clientY,
          started: false,
          suppressClick: false,
        };
      });

      linkBtn.addEventListener('click', e => {
        if (item.dataset.suppressClick === '1') {
          delete item.dataset.suppressClick;
          e.preventDefault();
          return;
        }
        void invoke('chrome_navigate', { input: sc.url }).catch(() => {});
      });

      item.append(linkBtn, editBtn);
      shortcutsEl.appendChild(item);
    });

    if (items.length < MAX_SHORTCUTS) {
      const addWrap = document.createElement('div');
      addWrap.className = 'launcher-shortcut launcher-shortcut-add-wrap';

      const addBtn = document.createElement('button');
      addBtn.type = 'button';
      addBtn.className = 'launcher-shortcut-btn launcher-shortcut-add';
      addBtn.title = 'Add shortcut';
      addBtn.setAttribute('aria-label', 'Add shortcut');

      const tile = document.createElement('span');
      tile.className = 'launcher-shortcut-tile launcher-shortcut-add-tile';
      tile.setAttribute('aria-hidden', 'true');
      tile.innerHTML =
        '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round">' +
        '<line x1="12" y1="5" x2="12" y2="19"></line>' +
        '<line x1="5" y1="12" x2="19" y2="12"></line>' +
        '</svg>';

      addBtn.appendChild(tile);
      if (items.length > 0) {
        const lbl = document.createElement('span');
        lbl.className = 'launcher-shortcut-label';
        lbl.textContent = 'Add';
        addBtn.appendChild(lbl);
      }
      addBtn.addEventListener('click', () => openShortcutModal(null));
      addWrap.appendChild(addBtn);
      shortcutsEl.appendChild(addWrap);
    }

    scheduleContrastAnalysis();
  }

  function applyWidgetSettingsPayload(payload) {
    const hw = payload?.settings?.homeWidgets;
    if (!hw || typeof hw !== 'object') return;
    widgetState = {
      showShortcuts: Boolean(hw.showShortcuts),
      showTime: Boolean(hw.showTime),
      showDate: Boolean(hw.showDate),
      shortcuts: Array.isArray(hw.shortcuts) ? hw.shortcuts.slice(0, MAX_SHORTCUTS) : [],
    };
    updateClockWidget();
    renderShortcuts();
  }

  async function loadWidgetSettings() {
    if (isPrivateMode) return;
    try {
      const payload = await invoke('chrome_get_settings');
      applyWidgetSettingsPayload(payload);
    } catch {}
  }

  window.addEventListener('pointermove', e => {
    if (!dragState || e.pointerId !== dragState.pointerId) return;
    const dx = e.clientX - dragState.startX;
    const dy = e.clientY - dragState.startY;
    if (!dragState.started) {
      if (Math.hypot(dx, dy) < 6) return;
      if ((widgetState.shortcuts?.length || 0) < 2) {
        dragState = null;
        return;
      }
      dragState.started = true;
      dragState.itemEl.classList.add('is-dragging');
      shortcutsEl?.classList.add('is-reordering');
    }
    dragState.itemEl.style.transform = `translate3d(${dx}px, ${Math.max(-14, Math.min(14, dy))}px, 0) scale(1.04)`;

    const siblings = [...(shortcutsEl?.querySelectorAll('.launcher-shortcut[data-shortcut-index]') || [])];
    let nextTarget = dragState.fromIndex;
    for (const sib of siblings) {
      const idx = Number(sib.dataset.shortcutIndex);
      const r = sib.getBoundingClientRect();
      const mid = r.left + r.width / 2;
      if (e.clientX >= mid) {
        nextTarget = idx;
      }
    }
    // Check if pointer is to the left of the first item's midpoint
    if (siblings.length > 0) {
      const firstRect = siblings[0].getBoundingClientRect();
      if (e.clientX < firstRect.left + firstRect.width / 2) {
        nextTarget = 0;
      }
    }
    dragState.targetIndex = nextTarget;
    for (const sib of siblings) {
      const idx = Number(sib.dataset.shortcutIndex);
      sib.classList.toggle('is-drop-before', idx === nextTarget && nextTarget < dragState.fromIndex);
      sib.classList.toggle('is-drop-after', idx === nextTarget && nextTarget > dragState.fromIndex);
    }
  });

  function finishShortcutDrag(cancelled = false) {
    if (!dragState) return;
    const st = dragState;
    dragState = null;
    st.itemEl.classList.remove('is-dragging');
    st.itemEl.style.transform = '';
    shortcutsEl?.classList.remove('is-reordering');
    shortcutsEl?.querySelectorAll('.launcher-shortcut').forEach(el => {
      el.classList.remove('is-drop-before', 'is-drop-after');
    });
    if (st.started) {
      st.itemEl.dataset.suppressClick = '1';
      setTimeout(() => { delete st.itemEl.dataset.suppressClick; }, 60);
      if (!cancelled && st.targetIndex !== st.fromIndex && typeof reorderList === 'function') {
        const next = reorderList(widgetState.shortcuts, st.fromIndex, st.targetIndex);
        persistShortcuts(next);
      }
    }
  }

  window.addEventListener('pointerup', e => {
    if (dragState && e.pointerId === dragState.pointerId) finishShortcutDrag(false);
  });
  window.addEventListener('pointercancel', e => {
    if (dragState && e.pointerId === dragState.pointerId) finishShortcutDrag(true);
  });

  modalCloseBtn?.addEventListener('click', closeShortcutModal);
  cancelBtn?.addEventListener('click', closeShortcutModal);
  modalBackdrop?.addEventListener('mousedown', e => {
    if (e.target === modalBackdrop) closeShortcutModal();
  });
  removeBtn?.addEventListener('click', () => {
    if (!editingShortcutId) return;
    const next = (widgetState.shortcuts || []).filter(s => s.id !== editingShortcutId);
    closeShortcutModal();
    persistShortcuts(next);
  });
  modalForm?.addEventListener('submit', e => {
    e.preventDefault();
    const rawUrl = String(urlInput?.value || '').trim();
    const normalized = typeof normalizeShortcutUrl === 'function' ? normalizeShortcutUrl(rawUrl) : '';
    if (!normalized) {
      if (fieldErrorEl) {
        fieldErrorEl.textContent = 'Enter a valid website address';
        fieldErrorEl.hidden = false;
      }
      urlInput?.focus();
      return;
    }
    const rawName = String(nameInput?.value || '').trim();
    const title = rawName || (typeof defaultShortcutTitle === 'function' ? defaultShortcutTitle(normalized) : normalized);
    const list = Array.isArray(widgetState.shortcuts) ? widgetState.shortcuts.slice() : [];
    if (editingShortcutId) {
      const idx = list.findIndex(s => s.id === editingShortcutId);
      if (idx >= 0) {
        list[idx] = { ...list[idx], title, url: normalized };
      }
    } else if (list.length < MAX_SHORTCUTS) {
      const id = `sc-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
      list.push({ id, title, url: normalized });
    }
    closeShortcutModal();
    persistShortcuts(list);
  });

  function srgbToLinear(c) {
    const v = c / 255;
    return v <= 0.04045 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
  }

  function sampleLuminances(canvas, img, sx, sy, sw, sh, fallbackHex) {
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    if (!ctx) return null;
    ctx.fillStyle = fallbackHex;
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    try {
      ctx.drawImage(img, sx, sy, sw, sh, 0, 0, canvas.width, canvas.height);
      const { data } = ctx.getImageData(0, 0, canvas.width, canvas.height);
      const count = data.length / 4;
      const lums = new Float32Array(count);
      let sum = 0;
      for (let i = 0; i < count; i++) {
        const idx = i * 4;
        const l =
          0.2126 * srgbToLinear(data[idx]) +
          0.7152 * srgbToLinear(data[idx + 1]) +
          0.0722 * srgbToLinear(data[idx + 2]);
        lums[i] = l;
        sum += l;
      }
      return { lums, mean: count > 0 ? sum / count : 0 };
    } catch {
      return null;
    }
  }

  function analyzeBackgroundContrast() {
    if (!hasActiveBg || !bgImg || !greetingEl || !bgImg.naturalWidth || !bgImg.naturalHeight) {
      return;
    }
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    if (vw <= 0 || vh <= 0) return;

    const natW = bgImg.naturalWidth;
    const natH = bgImg.naturalHeight;
    const imgRatio = natW / natH;
    const viewRatio = vw / vh;

    // Mirror object-fit: cover; object-position: 50% 50%
    let srcX = 0;
    let srcY = 0;
    let srcW = natW;
    let srcH = natH;
    if (imgRatio > viewRatio) {
      srcW = natH * viewRatio;
      srcX = (natW - srcW) / 2;
    } else {
      srcH = natW / viewRatio;
      srcY = (natH - srcH) / 2;
    }

    const targetEl = launcherGroup || greetingEl;
    const r = targetEl.getBoundingClientRect();
    const padX = Math.max(18, r.width * 0.08);
    const padY = Math.max(14, r.height * 0.22);
    const vx0 = Math.max(0, r.left - padX);
    const vy0 = Math.max(0, r.top - padY);
    const vx1 = Math.min(vw, r.right + padX);
    const vy1 = Math.min(vh, r.bottom + padY);

    const sx = srcX + (vx0 / vw) * srcW;
    const sy = srcY + (vy0 / vh) * srcH;
    const sw = Math.max(1, ((vx1 - vx0) / vw) * srcW);
    const sh = Math.max(1, ((vy1 - vy0) / vh) * srcH);

    if (!regionCanvas) {
      regionCanvas = document.createElement('canvas');
      regionCanvas.width = 64;
      regionCanvas.height = 24;
    }
    if (!overallCanvas) {
      overallCanvas = document.createElement('canvas');
      overallCanvas.width = 48;
      overallCanvas.height = 32;
    }

    const fallbackHex = isLightThemeActive() ? '#fffdfc' : '#090a0f';
    const region = sampleLuminances(regionCanvas, bgImg, sx, sy, sw, sh, fallbackHex);
    const overall = sampleLuminances(overallCanvas, bgImg, srcX, srcY, srcW, srcH, fallbackHex);
    if (!region || !overall) return;

    const blendedMean = region.mean * 0.85 + overall.mean * 0.15;
    const useDarkText = blendedMean >= 0.28;

    const sorted = region.lums.sort();
    const darkInkLum = 0.0052;
    const lightInkLum = 0.955;
    const worstContrast = useDarkText
      ? (sorted[Math.floor(sorted.length * 0.1)] + 0.05) / (darkInkLum + 0.05)
      : (lightInkLum + 0.05) / (sorted[Math.floor(sorted.length * 0.9)] + 0.05);

    const deficit = worstContrast >= 4.5 ? 0 : Math.min(1, (4.5 - worstContrast) / 3.5);
    const scrimAlpha = Number((deficit * 0.48).toFixed(3));
    const shadowAlpha = Number((deficit * 0.55).toFixed(3));

    const scrimX = `${(((r.left + r.right) / 2 / vw) * 100).toFixed(1)}%`;
    const scrimY = `${(((r.top + r.bottom) / 2 / vh) * 100).toFixed(1)}%`;

    bodyEl.dataset.hasBg = 'true';
    bodyEl.dataset.bgTone = useDarkText ? 'light' : 'dark';
    bodyEl.style.setProperty('--launcher-scrim-x', scrimX);
    bodyEl.style.setProperty('--launcher-scrim-y', scrimY);
    bodyEl.style.setProperty(
      '--launcher-scrim-color',
      useDarkText ? `rgba(255, 255, 255, ${scrimAlpha})` : `rgba(8, 10, 15, ${scrimAlpha})`,
    );
    bodyEl.style.setProperty(
      '--launcher-text-shadow',
      shadowAlpha > 0.01
        ? useDarkText
          ? `0 1px 16px rgba(255, 255, 255, ${shadowAlpha}), 0 0 3px rgba(255, 255, 255, ${(shadowAlpha * 0.65).toFixed(3)})`
          : `0 2px 18px rgba(0, 0, 0, ${shadowAlpha}), 0 1px 3px rgba(0, 0, 0, ${(shadowAlpha * 0.65).toFixed(3)})`
        : 'none',
    );
    if (bgScrim) bgScrim.hidden = scrimAlpha <= 0.005;
  }

  function scheduleContrastAnalysis() {
    if (!hasActiveBg) return;
    cancelAnimationFrame(analyzeRaf);
    analyzeRaf = requestAnimationFrame(analyzeBackgroundContrast);
  }

  function clearBackgroundUi() {
    hasActiveBg = false;
    delete bodyEl.dataset.hasBg;
    delete bodyEl.dataset.bgTone;
    bodyEl.style.removeProperty('--launcher-scrim-x');
    bodyEl.style.removeProperty('--launcher-scrim-y');
    bodyEl.style.removeProperty('--launcher-scrim-color');
    bodyEl.style.removeProperty('--launcher-text-shadow');
    if (bgImg) {
      bgImg.classList.remove('is-ready');
      bgImg.hidden = true;
      bgImg.removeAttribute('src');
    }
    if (bgScrim) bgScrim.hidden = true;
  }

  async function loadBackground() {
    if (isPrivateMode) {
      hasResolvedBg = true;
      clearBackgroundUi();
      return;
    }
    const seq = ++bgLoadSeq;
    try {
      const res = await invoke('chrome_get_home_background');
      if (seq !== bgLoadSeq) return;
      if (!res?.hasImage || !res.dataUrl || !bgImg) {
        hasResolvedBg = true;
        clearBackgroundUi();
        return;
      }
      hasActiveBg = true;
      hasResolvedBg = true;
      clearNewTabWash();
      bgImg.classList.remove('is-ready');
      bgImg.hidden = false;
      bgImg.onload = () => {
        if (seq !== bgLoadSeq) return;
        hasActiveBg = true;
        clearNewTabWash();
        analyzeBackgroundContrast();
        requestAnimationFrame(() => {
          if (seq === bgLoadSeq) bgImg.classList.add('is-ready');
        });
      };
      bgImg.onerror = () => {
        if (seq !== bgLoadSeq) return;
        clearBackgroundUi();
      };
      bgImg.src = res.dataUrl;
    } catch {
      if (seq === bgLoadSeq) {
        hasResolvedBg = true;
        clearBackgroundUi();
      }
    }
  }

  function applyPrivateMode(isPrivate) {
    const next = Boolean(isPrivate);
    const changed = !hasResolvedPrivateMode || next !== isPrivateMode;
    hasResolvedPrivateMode = true;
    isPrivateMode = next;
    bodyEl.dataset.private = next ? 'true' : 'false';
    if (launcherShell) launcherShell.hidden = next;
    if (privateHomeShell) privateHomeShell.hidden = !next;
    if (next) {
      clearClockTimer();
      closeShortcutModal();
      clearBackgroundUi();
      document.title = 'Private Browsing';
    } else {
      document.title = 'Navigator Home';
      if (changed) {
        updateGreeting();
        void loadBackground();
        void loadWidgetSettings();
      }
    }
  }

  privateSearchForm?.addEventListener('submit', e => {
    e.preventDefault();
    const raw = String(privateSearchInput?.value || '').trim();
    if (!raw) return;
    void invoke('chrome_navigate', { input: raw }).catch(() => {});
  });

  applyPrivateMode(Boolean(window.__WB_PRIVATE__));
  void invoke('chrome_get_state')
    .then(snap => handleChromeState(snap))
    .catch(() => {});

  const crashBanner = document.getElementById('crashRecoveryBanner');
  const crashText = document.getElementById('crashRecoveryText');
  const crashRestoreBtn = document.getElementById('crashRestoreBtn');
  const crashDismissBtn = document.getElementById('crashDismissBtn');
  if (crashBanner && !isPrivateMode) {
    void invoke('chrome_get_crash_recovery_state')
      .then(st => {
        if (st?.pending) {
          const n = Number(st.webTabCount || st.tabCount || 0);
          if (crashText) {
            crashText.textContent = n > 0
              ? `Navigator closed unexpectedly. Restore your previous session (${n} tab${n === 1 ? '' : 's'})?`
              : 'Navigator closed unexpectedly. Restore your previous session?';
          }
          crashBanner.hidden = false;
        } else {
          crashBanner.hidden = true;
        }
      })
      .catch(() => {});
    crashRestoreBtn?.addEventListener('click', () => {
      crashRestoreBtn.disabled = true;
      crashBanner.hidden = true;
      void invoke('chrome_resolve_crash_recovery', { restore: true }).catch(() => {});
    });
    crashDismissBtn?.addEventListener('click', () => {
      crashBanner.hidden = true;
      void invoke('chrome_resolve_crash_recovery', { restore: false }).catch(() => {});
    });
  }
  setInterval(() => {
    if (!isPrivateMode) updateGreeting();
  }, 60 * 1000);
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden && !isPrivateMode) {
      updateGreeting();
      updateClockWidget();
    }
  });
  newTabWash?.addEventListener('animationend', e => {
    if (e.target === newTabWash) clearNewTabWash();
  });
  window.addEventListener('resize', scheduleContrastAnalysis);
  lightSchemeMq.addEventListener?.('change', scheduleContrastAnalysis);
  void listen('chrome-state', event => {
    if (event?.payload) {
      handleChromeState(event.payload);
    }
  });
  void listen('home-background-updated', () => {
    if (!isPrivateMode) void loadBackground();
  });
  void listen('settings-updated', event => {
    if (!isPrivateMode && event?.payload) {
      applyWidgetSettingsPayload(event.payload);
    }
  });

  window.addEventListener('keydown', e => {
    if (e.key === 'Escape' && modalBackdrop && !modalBackdrop.hidden) {
      e.preventDefault();
      closeShortcutModal();
      return;
    }
    if (e.ctrlKey && !e.metaKey && !e.altKey && e.key === 'Tab') {
      e.preventDefault();
      void invoke('chrome_cycle_tab', { delta: e.shiftKey ? -1 : 1 }).catch(() => {});
    }
  });
})();
