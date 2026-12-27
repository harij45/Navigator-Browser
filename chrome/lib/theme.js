(() => {
  const STORAGE_KEY = 'wb_theme';
  let activeSetting = 'dark';
  const mqLight = typeof window.matchMedia === 'function'
    ? window.matchMedia('(prefers-color-scheme: light)')
    : null;

  function resolveEffectiveTheme(val) {
    if (window.__WB_PRIVATE__ === true) return 'dark';
    if (val === 'system') {
      return mqLight?.matches ? 'light' : 'dark';
    }
    return val === 'light' ? 'light' : 'dark';
  }

  function applyResolvedDom(effective) {
    if (effective === 'light') {
      document.documentElement.dataset.theme = 'light';
    } else {
      delete document.documentElement.dataset.theme;
    }
  }

  function applyTheme(val, effectiveOverride) {
    if (window.__WB_PRIVATE__ === true) {
      activeSetting = 'dark';
      applyResolvedDom('dark');
      window.dispatchEvent(new CustomEvent('wb-theme-changed', { detail: { theme: 'dark', setting: 'dark' } }));
      return;
    }
    const normalizedSetting = (val === 'system' || val === 'light' || val === 'dark') ? val : 'dark';
    activeSetting = normalizedSetting;
    const effective = (effectiveOverride === 'light' || effectiveOverride === 'dark')
      ? effectiveOverride
      : resolveEffectiveTheme(normalizedSetting);
    applyResolvedDom(effective);
    try {
      localStorage.setItem(STORAGE_KEY, normalizedSetting);
    } catch (_) {}
    window.dispatchEvent(new CustomEvent('wb-theme-changed', { detail: { theme: effective, setting: normalizedSetting } }));
  }

  // Apply theme synchronously before first paint: prefer Rust-injected __WB_THEME__,
  // falling back to localStorage, and keep private windows strictly dark.
  if (window.__WB_PRIVATE__ === true) {
    activeSetting = 'dark';
    applyResolvedDom('dark');
  } else if (typeof window.__WB_THEME__ === 'string') {
    const resolved = window.__WB_THEME__ === 'light' ? 'light' : 'dark';
    applyResolvedDom(resolved);
    if (typeof window.__WB_THEME_SETTING__ === 'string') {
      activeSetting = window.__WB_THEME_SETTING__;
      try {
        localStorage.setItem(STORAGE_KEY, activeSetting);
      } catch (_) {}
    } else {
      try {
        const cached = localStorage.getItem(STORAGE_KEY);
        if (cached === 'system') activeSetting = 'system';
        else activeSetting = resolved;
        localStorage.setItem(STORAGE_KEY, activeSetting);
      } catch (_) {}
    }
  } else {
    try {
      const cached = localStorage.getItem(STORAGE_KEY) || 'dark';
      activeSetting = (cached === 'system' || cached === 'light') ? cached : 'dark';
      applyResolvedDom(resolveEffectiveTheme(activeSetting));
    } catch (_) {}
  }

  if (mqLight && typeof mqLight.addEventListener === 'function') {
    mqLight.addEventListener('change', () => {
      if (window.__WB_PRIVATE__ !== true && activeSetting === 'system') {
        const eff = mqLight.matches ? 'light' : 'dark';
        applyResolvedDom(eff);
        window.dispatchEvent(new CustomEvent('wb-theme-changed', { detail: { theme: eff, setting: 'system' } }));
      }
    });
  }

  const tauri = window.__TAURI__;
  if (!tauri?.core?.invoke) return;

  // Clicking inside an internal page or home tab pane in Split View immediately focuses it.
  const wvLbl = tauri.webview?.getCurrentWebview?.()?.label || '';
  if (/^browser-(home|history|bookmarks|passwords|extensions|settings)/.test(wvLbl)) {
    window.addEventListener('pointerdown', () => {
      tauri.core.invoke('chrome_focus_pane').catch(() => {});
    }, { capture: true, passive: true });
  }

  tauri.core.invoke('chrome_get_settings')
    .then(payload => {
      if (payload?.settings?.theme) {
        applyTheme(payload.settings.theme);
      }
    })
    .catch(() => {});

  const listen = tauri.event?.listen;
  if (typeof listen === 'function') {
    listen('theme-updated', event => {
      const p = event?.payload;
      if (p && typeof p === 'object') {
        const setting = typeof p.setting === 'string' ? p.setting : p.theme;
        const effective = typeof p.theme === 'string' ? p.theme : undefined;
        if (typeof setting === 'string') {
          applyTheme(setting, effective);
        }
      } else if (typeof p === 'string') {
        applyTheme(p);
      }
    }).catch(() => {});
  }
})();
