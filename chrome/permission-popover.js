(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;
  const { getTabFaviconCandidates } = window.WBUtils || {};

  if (window.__WB_IS_PRIVATE__) {
    document.body.dataset.private = 'true';
  }

  const shell = document.getElementById('permPopShell');
  const iconEl = document.getElementById('permPopIcon');
  const titleEl = document.getElementById('permPopTitle');
  const subIconEl = document.getElementById('permPopSubIcon');
  const subTextEl = document.getElementById('permPopSubText');
  const noteEl = document.getElementById('permPopNote');
  const closeBtn = document.getElementById('permPopClose');
  const denyBtn = document.getElementById('permDenyBtn');
  const onceBtn = document.getElementById('permOnceBtn');
  const alwaysBtn = document.getElementById('permAlwaysBtn');

  const ICONS = {
    camera: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M23 7l-7 5 7 5V7z"></path><rect x="1" y="5" width="15" height="14" rx="2.5"></rect></svg>`,
    microphone: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 1a3 3 0 0 0-3 3v8a3 3 0 0 0 6 0V4a3 3 0 0 0-3-3z"></path><path d="M19 10v2a7 7 0 0 1-14 0v-2"></path><line x1="12" y1="19" x2="12" y2="23"></line><line x1="8" y1="23" x2="16" y2="23"></line></svg>`,
    'camera+microphone': `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M23 7l-7 5 7 5V7z"></path><rect x="1" y="5" width="15" height="14" rx="2.5"></rect><circle cx="8.5" cy="12" r="2.2"></circle></svg>`,
    location: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 10c0 7-9 13-9 13s-9-6-9-13a9 9 0 0 1 18 0z"></path><circle cx="12" cy="10" r="3"></circle></svg>`,
    notifications: `<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9"></path><path d="M13.73 21a2 2 0 0 1-3.46 0"></path></svg>`,
    globe: `<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9.5"></circle><line x1="2.5" y1="12" x2="21.5" y2="12"></line><path d="M12 2.5a14.5 14.5 0 0 1 0 19a14.5 14.5 0 0 1 0-19z"></path></svg>`,
  };

  let activeRequestId = '';
  let responding = false;
  let lastMeasuredH = 0;

  function scheduleResize() {
    requestAnimationFrame(() => {
      if (!shell) return;
      const h = Math.ceil(shell.getBoundingClientRect().height);
      if (h > 60 && h !== lastMeasuredH) {
        lastMeasuredH = h;
        void invoke('chrome_resize_permission_popover', { height: h }).catch(() => {});
      }
    });
  }

  function subtitleForPermission(key, label) {
    switch (key) {
      case 'camera':
        return 'Wants to use your camera';
      case 'microphone':
        return 'Wants to use your microphone';
      case 'camera+microphone':
        return 'Wants to use your camera and microphone';
      case 'location':
        return 'Wants to know your location';
      case 'notifications':
        return 'Wants to send you notifications';
      default:
        return `Wants to access your ${label || 'device'}`;
    }
  }

  function renderSiteFavicon(prompt, fallbackKey) {
    if (!iconEl) return;
    iconEl.replaceChildren();
    const urlForFav = prompt.url || prompt.origin || '';
    const candidates = typeof getTabFaviconCandidates === 'function'
      ? getTabFaviconCandidates({ url: urlForFav, favicon: prompt.favicon })
      : (prompt.favicon ? [prompt.favicon] : []);

    const showFallback = () => {
      iconEl.innerHTML = ICONS[fallbackKey] || ICONS.globe;
    };

    if (!candidates.length) {
      showFallback();
      return;
    }

    let idx = 0;
    const img = document.createElement('img');
    img.className = 'perm-pop-favicon';
    img.alt = '';
    img.decoding = 'async';
    img.referrerPolicy = 'no-referrer';
    img.addEventListener('error', () => {
      idx += 1;
      if (idx < candidates.length) {
        img.src = candidates[idx];
      } else {
        showFallback();
      }
    });
    img.src = candidates[0];
    iconEl.appendChild(img);
  }

  function formatDisplayHost(prompt) {
    const rawHost = String(prompt.host || '').trim();
    if (rawHost && rawHost.toLowerCase() !== 'this website') {
      return rawHost.replace(/^www\./i, '');
    }
    const rawUrl = String(prompt.origin || prompt.url || '').trim();
    if (rawUrl) {
      try {
        return new URL(rawUrl).hostname.replace(/^www\./i, '') || rawUrl;
      } catch {
        return rawUrl.replace(/^https?:\/\/(?:www\.)?/i, '').split('/')[0];
      }
    }
    return 'This website';
  }

  function renderPrompt(prompt) {
    if (!prompt || !prompt.requestId) return;
    activeRequestId = String(prompt.requestId);
    responding = false;
    lastMeasuredH = 0;

    if (denyBtn) denyBtn.disabled = false;
    if (onceBtn) onceBtn.disabled = false;
    if (alwaysBtn) alwaysBtn.disabled = false;

    const host = formatDisplayHost(prompt);
    const key = String(prompt.permissionKey || 'camera').toLowerCase();
    const label = String(prompt.permissionLabel || key);
    const isPrivate = Boolean(prompt.isPrivate);

    if (titleEl) {
      titleEl.textContent = host;
      titleEl.title = String(prompt.origin || host);
    }
    if (subIconEl) subIconEl.innerHTML = ICONS[key] || ICONS.camera;
    if (subTextEl) subTextEl.textContent = subtitleForPermission(key, label);
    renderSiteFavicon(prompt, key);

    if (alwaysBtn) {
      alwaysBtn.textContent = isPrivate ? 'Allow Session' : 'Always Allow';
    }
    if (noteEl) {
      noteEl.textContent = isPrivate
        ? 'Private window — permissions clear when this window closes.'
        : 'Manage anytime from the lock icon or Settings.';
    }

    scheduleResize();
    if (document.activeElement && typeof document.activeElement.blur === 'function') {
      try { document.activeElement.blur(); } catch {}
    }
  }

  function respond(allowed, remember) {
    if (responding || !activeRequestId) return;
    responding = true;
    const reqId = activeRequestId;
    activeRequestId = '';
    if (denyBtn) denyBtn.disabled = true;
    if (onceBtn) onceBtn.disabled = true;
    if (alwaysBtn) alwaysBtn.disabled = true;
    void invoke('chrome_resolve_permission_prompt', {
      requestId: reqId,
      allowed: Boolean(allowed),
      remember: Boolean(remember),
    }).catch(() => {});
  }

  denyBtn?.addEventListener('click', () => respond(false, false));
  closeBtn?.addEventListener('click', () => respond(false, false));
  onceBtn?.addEventListener('click', () => respond(true, false));
  alwaysBtn?.addEventListener('click', () => respond(true, true));

  window.addEventListener('keydown', e => {
    if (e.key === 'Escape') {
      e.preventDefault();
      respond(false, false);
    } else if (e.key === 'Enter' && document.activeElement === document.body) {
      e.preventDefault();
      respond(true, false);
    }
  });

  void listen('permission-prompt-open', event => {
    renderPrompt(event?.payload);
  });

  // Fetch any pending prompt that arrived before this lazy webview finished loading.
  void invoke('chrome_get_pending_permission_prompt')
    .then(res => {
      if (res?.pending && res?.prompt) {
        renderPrompt(res.prompt);
      }
    })
    .catch(() => {});
})();
