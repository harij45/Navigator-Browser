(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const bodyEl = document.body;
  const launcherShell = document.getElementById('launcherShell');
  const privateHomeShell = document.getElementById('privateHomeShell');
  const privateSearchForm = document.getElementById('privateSearchForm');
  const privateSearchInput = document.getElementById('privateSearchInput');
  const greetingEl = document.getElementById('launcherGreeting');
  const bgImg = document.getElementById('launcherBgImg');
  const bgScrim = document.getElementById('launcherBgScrim');
  const newTabWash = document.getElementById('launcherNewTabWash');
  const lightSchemeMq = window.matchMedia('(prefers-color-scheme: light)');
  const reducedMotionMq = window.matchMedia('(prefers-reduced-motion: reduce)');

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

    const r = greetingEl.getBoundingClientRect();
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
      clearBackgroundUi();
      document.title = 'Private Browsing';
    } else {
      document.title = 'Navigator Home';
      if (changed) {
        updateGreeting();
        void loadBackground();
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
  setInterval(() => {
    if (!isPrivateMode) updateGreeting();
  }, 60 * 1000);
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden && !isPrivateMode) updateGreeting();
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

  window.addEventListener('keydown', e => {
    if (e.ctrlKey && !e.metaKey && !e.altKey && e.key === 'Tab') {
      e.preventDefault();
      void invoke('chrome_cycle_tab', { delta: e.shiftKey ? -1 : 1 }).catch(() => {});
    }
  });
})();
