(() => {
  // Guard against macOS WKWebView Service Worker navigation responses arriving
  // with a nil NSURLResponse on YouTube (sw.js), which breaks repeat visits.
  // Keep Service Workers fully enabled on all other sites (e.g. Gemini, Google
  // Workspace, PWAs) and extension pages.
  try {
    const host = String(location.hostname || '').toLowerCase();
    const isYouTubeHost = host === 'youtube.com' || host.endsWith('.youtube.com');
    if (
      isYouTubeHost &&
      typeof navigator !== 'undefined' &&
      navigator.serviceWorker
    ) {
      const rejectSw = () => Promise.reject(
        new DOMException('Service workers are disabled in this browser context.', 'SecurityError')
      );
      if (typeof navigator.serviceWorker.register === 'function') {
        Object.defineProperty(navigator.serviceWorker, 'register', {
          value: rejectSw,
          configurable: true,
        });
      }
      if (typeof ServiceWorkerContainer !== 'undefined' && ServiceWorkerContainer.prototype) {
        Object.defineProperty(ServiceWorkerContainer.prototype, 'register', {
          value: rejectSw,
          configurable: true,
        });
      }
    }

    // Fix macOS WKWebView visual freeze on YouTube's Delhi horizontal volume slider:
    // `.ytp-delhi-horizontal-volume-controls .ytp-volume-slider-handle` applies
    // `filter: drop-shadow(...)` to an element with wide ::before/::after track bars
    // clipped by `.ytp-volume-slider { overflow: hidden }` inside `.ytp-volume-area`
    // (`backdrop-filter`). In WebKit, mutating inline `style.left` during pointer drag
    // fails to invalidate/repaint the filtered layer until cursor movement afterwards.
    const isYouTubeEmbedHost =
      isYouTubeHost ||
      host === 'youtube-nocookie.com' ||
      host.endsWith('.youtube-nocookie.com');
    if (isYouTubeEmbedHost) {
      const YT_VOL_STYLE_ID = '__wb_yt_vol_slider_fix';
      const ensureYtVolStyle = () => {
        if (document.getElementById(YT_VOL_STYLE_ID)) return;
        const parent = document.head || document.documentElement;
        if (!parent) return;
        const st = document.createElement('style');
        st.id = YT_VOL_STYLE_ID;
        st.textContent =
          '.html5-video-player .ytp-volume-slider{' +
          '-webkit-user-drag:none;' +
          'isolation:isolate;' +
          'will-change:transform;' +
          '}' +
          '.html5-video-player .ytp-volume-slider-handle{' +
          '-webkit-user-drag:none;' +
          '-webkit-filter:none !important;' +
          'filter:none !important;' +
          'box-shadow:0 0 2px rgba(0,0,0,0.8);' +
          '-webkit-backface-visibility:hidden;' +
          'backface-visibility:hidden;' +
          'will-change:left,transform;' +
          '}';
        parent.appendChild(st);
      };
      if (document.readyState === 'loading') {
        document.addEventListener('DOMContentLoaded', ensureYtVolStyle, { once: true });
      } else {
        ensureYtVolStyle();
      }

      let ytVolDragging = false;
      let ytVolRaf = 0;
      let ytVolFlip = false;
      const lastHandleLeft = new WeakMap();
      const flushYtVolumeSliderPaint = () => {
        ytVolRaf = 0;
        ensureYtVolStyle();
        try {
          const handles = document.getElementsByClassName('ytp-volume-slider-handle');
          for (let i = 0; i < handles.length; i += 1) {
            const h = handles[i];
            if (!h || !h.style) continue;
            const curLeft = h.style.left || '';
            if (curLeft === lastHandleLeft.get(h) && !ytVolDragging) continue;
            lastHandleLeft.set(h, curLeft);
            const curTransform = h.style.transform || '';
            if (!curTransform || h.getAttribute('data-wb-yt-vol-nudge') === '1') {
              ytVolFlip = !ytVolFlip;
              h.setAttribute('data-wb-yt-vol-nudge', '1');
              h.style.transform = ytVolFlip ? 'translate3d(0,0,0)' : 'translate3d(0,0.001px,0)';
            }
            void h.offsetLeft;
          }
        } catch {}
      };
      const scheduleYtVolPaint = () => {
        if (ytVolRaf) return;
        ytVolRaf = requestAnimationFrame(flushYtVolumeSliderPaint);
      };

      document.addEventListener('pointerdown', (e) => {
        const t = e.target;
        if (t && typeof t.closest === 'function' && t.closest('.ytp-volume-panel, .ytp-volume-slider')) {
          ytVolDragging = true;
          scheduleYtVolPaint();
        }
      }, { capture: true, passive: true });
      window.addEventListener('pointermove', () => {
        if (ytVolDragging) scheduleYtVolPaint();
      }, { passive: true });
      const endYtVolDrag = () => {
        if (!ytVolDragging) return;
        ytVolDragging = false;
        scheduleYtVolPaint();
      };
      window.addEventListener('pointerup', endYtVolDrag, { capture: true, passive: true });
      window.addEventListener('pointercancel', endYtVolDrag, { capture: true, passive: true });
      window.addEventListener('blur', endYtVolDrag, { passive: true });
      document.addEventListener('volumechange', scheduleYtVolPaint, true);
    }
  } catch {}

  if (window.self !== window.top) return;
  if (globalThis.__NAVIGATOR_TAB_INIT__) return;
  globalThis.__NAVIGATOR_TAB_INIT__ = true;

  const TOKEN = __TOKEN_JSON__;
  const DENY_CAMERA = __DENY_CAMERA__;
  const DENY_MIC = __DENY_MICROPHONE__;
  const DENY_LOCATION = __DENY_LOCATION__;
  const DENY_NOTIFICATIONS = __DENY_NOTIFICATIONS__;
  const DISPATCH_SYM = Symbol.for('__wb_tab_dispatch');

  // Single shared passive scroll tracker so hover/PiP overlays stay completely idle
  // during scrolling and we avoid registering multiple per-frame window scroll listeners.
  let lastScrollAt = 0;
  const scrollListeners = [];
  const isActivelyScrolling = () => lastScrollAt > 0 && (performance.now() - lastScrollAt) < 180;
  window.addEventListener('scroll', () => {
    lastScrollAt = performance.now();
    for (let i = 0; i < scrollListeners.length; i += 1) {
      try { scrollListeners[i](); } catch {}
    }
  }, { passive: true, capture: true });

  __TELEMETRY_HELPERS__
  __PERMISSION_HELPERS__
  let tauriReadyPromise = null;
  function waitForTauri(timeoutMs = 5000) {
    if (window.__TAURI_INTERNALS__?.invoke) return Promise.resolve(window.__TAURI_INTERNALS__);
    if (tauriReadyPromise) return tauriReadyPromise;
    tauriReadyPromise = new Promise((resolve, reject) => {
      const started = Date.now();
      const timer = setInterval(() => {
        if (window.__TAURI_INTERNALS__?.invoke) {
          clearInterval(timer);
          resolve(window.__TAURI_INTERNALS__);
        } else if (Date.now() - started > timeoutMs) {
          clearInterval(timer);
          tauriReadyPromise = null;
          reject(new Error('Tauri IPC bridge unavailable'));
        }
      }, 15);
    });
    return tauriReadyPromise;
  }

  async function sendToRust(message) {
    try {
      const tauri = await waitForTauri();
      return await tauri.invoke('tab_bridge_request', {
        token: TOKEN,
        message: message || {},
      });
    } catch (err) {
      return { ok: false, error: err?.message || 'Tab bridge error.' };
    }
  }

  // Report pane click/focus so clicking an inactive Split View pane immediately
  // moves active toolbar controls and border highlight to that pane.
  window.addEventListener('pointerdown', () => {
    void sendToRust({ type: 'PANE_FOCUS' });
  }, { capture: true, passive: true });

  __CONTEXT_MENU_HELPERS__
  __MEDIA_REMUX_HELPERS__

  __FIND_IN_PAGE_HELPERS__
  function dispatchFromRust(token, payload) {
    if (token !== TOKEN || !payload || typeof payload !== 'object') return;
    const callbackId = payload.callbackId || '';
    if (payload.type === 'FETCH_BLOB_FOR_DOWNLOAD') {
      fetchBlobForDownload(payload);
      return;
    }
    if (payload.type === 'SET_TAB_MUTED') {
      setTabMuted(Boolean(payload.muted));
      if (callbackId) {
        void sendToRust({ type: 'BRIDGE_CALLBACK', callbackId, result: { ok: true, muted: tabMuted } });
      }
      return;
    }
    if (payload.type === 'GET_PAGE_SOURCE') {
      let html = '';
      try {
        const dt = document.doctype;
        const prefix = dt ? `<!DOCTYPE ${dt.name}>\n` : '';
        html = prefix + (document.documentElement ? document.documentElement.outerHTML : '');
      } catch {}
      if (callbackId) {
        void sendToRust({
          type: 'BRIDGE_CALLBACK',
          callbackId,
          result: { ok: true, url: location.href, title: document.title || '', html },
        });
      }
      return;
    }
    if (payload.type === 'TOGGLE_READER_MODE') {
      const fn = globalThis[Symbol.for('__wb_toggle_reader_mode')];
      const result = typeof fn === 'function' ? fn() : { ok: false, active: false };
      if (callbackId) {
        void sendToRust({ type: 'BRIDGE_CALLBACK', callbackId, result });
      }
      return;
    }
    if (payload.type === 'FIND_IN_PAGE') {
      const result = runFindInPage(payload.query || '');
      if (callbackId) {
        void sendToRust({ type: 'BRIDGE_CALLBACK', callbackId, result });
      }
      return;
    }
    if (payload.type === 'FIND_STEP') {
      const result = stepFindInPage(payload.delta ?? 1);
      if (callbackId) {
        void sendToRust({ type: 'BRIDGE_CALLBACK', callbackId, result });
      }
      return;
    }
    if (payload.type === 'FIND_CLEAR') {
      clearFindHighlights();
      if (callbackId) {
        void sendToRust({ type: 'BRIDGE_CALLBACK', callbackId, result: { ok: true, total: 0, activeIndex: 0 } });
      }
      return;
    }
    if (payload.type === 'GET_FULL_PAGE_DIMENSIONS') {
      const docEl = document.documentElement;
      const body = document.body;
      const width = Math.max(
        docEl?.scrollWidth || 0,
        body?.scrollWidth || 0,
        window.innerWidth || 0
      );
      const height = Math.max(
        docEl?.scrollHeight || 0,
        body?.scrollHeight || 0,
        window.innerHeight || 0
      );
      if (callbackId) {
        void sendToRust({
          type: 'BRIDGE_CALLBACK',
          callbackId,
          result: { ok: true, x: 0, y: 0, width, height },
        });
      }
      return;
    }
    if (payload.type === 'PREPARE_FULL_PAGE_CAPTURE') {
      const finishWait = (res) => {
        if (callbackId) {
          void sendToRust({ type: 'BRIDGE_CALLBACK', callbackId, result: res });
        }
      };
      try {
        if (!window.__wbFullPageCap) {
          window.__wbFullPageCap = {
            origX: window.scrollX || 0,
            origY: window.scrollY || 0,
            styleEl: null,
            fixedEls: [],
            fixedHidden: false,
          };
        }
        const st = window.__wbFullPageCap;
        st.origX = window.scrollX || 0;
        st.origY = window.scrollY || 0;
        if (!st.styleEl) {
          const styleEl = document.createElement('style');
          styleEl.setAttribute('data-wb-capture-style', '1');
          styleEl.textContent = 'html, body { scroll-behavior: auto !important; }';
          (document.head || document.documentElement)?.appendChild(styleEl);
          st.styleEl = styleEl;
        }
        st.fixedEls = [];
        st.fixedHidden = false;
        try {
          const all = document.querySelectorAll('*');
          const limit = Math.min(all.length, 4000);
          for (let i = 0; i < limit; i++) {
            const el = all[i];
            const cs = getComputedStyle(el);
            if (cs.position === 'fixed' || cs.position === 'sticky') {
              if (cs.display !== 'none' && cs.visibility !== 'hidden') {
                st.fixedEls.push({
                  el,
                  prevVis: el.style.getPropertyValue('visibility'),
                  prevPrio: el.style.getPropertyPriority('visibility'),
                });
              }
            }
          }
        } catch {}
        window.scrollTo({ left: 0, top: 0, behavior: 'instant' });
        requestAnimationFrame(() => requestAnimationFrame(() => {
          setTimeout(() => {
            const docEl = document.documentElement;
            const body = document.body;
            const viewportWidth = Math.max(1, window.innerWidth || docEl?.clientWidth || 1);
            const viewportHeight = Math.max(1, window.innerHeight || docEl?.clientHeight || 1);
            const totalHeight = Math.min(
              16384,
              Math.max(
                docEl?.scrollHeight || 0,
                body?.scrollHeight || 0,
                viewportHeight
              )
            );
            finishWait({
              ok: true,
              viewportWidth,
              viewportHeight,
              totalHeight,
              actualY: window.scrollY || 0,
            });
          }, 70);
        }));
      } catch (err) {
        finishWait({ ok: false, error: String(err || 'Failed to prepare capture.') });
      }
      return;
    }
    if (payload.type === 'SCROLL_FULL_PAGE_CAPTURE') {
      const finishWait = (res) => {
        if (callbackId) {
          void sendToRust({ type: 'BRIDGE_CALLBACK', callbackId, result: res });
        }
      };
      try {
        const st = window.__wbFullPageCap;
        const hideFixed = Boolean(payload.hideFixed);
        if (st && st.fixedEls && st.fixedHidden !== hideFixed) {
          for (const item of st.fixedEls) {
            try {
              if (hideFixed) {
                item.el.style.setProperty('visibility', 'hidden', 'important');
              } else if (item.prevVis) {
                item.el.style.setProperty('visibility', item.prevVis, item.prevPrio);
              } else {
                item.el.style.removeProperty('visibility');
              }
            } catch {}
          }
          st.fixedHidden = hideFixed;
        }
        const targetY = Math.max(0, Number(payload.y) || 0);
        window.scrollTo({ left: 0, top: targetY, behavior: 'instant' });
        requestAnimationFrame(() => requestAnimationFrame(() => {
          setTimeout(() => {
            const docEl = document.documentElement;
            const body = document.body;
            const viewportHeight = Math.max(1, window.innerHeight || docEl?.clientHeight || 1);
            const totalHeight = Math.min(
              16384,
              Math.max(
                docEl?.scrollHeight || 0,
                body?.scrollHeight || 0,
                viewportHeight
              )
            );
            finishWait({
              ok: true,
              actualY: window.scrollY || 0,
              viewportHeight,
              totalHeight,
            });
          }, 75);
        }));
      } catch (err) {
        finishWait({ ok: false, error: String(err || 'Failed to scroll for capture.') });
      }
      return;
    }
    if (payload.type === 'FINISH_FULL_PAGE_CAPTURE') {
      try {
        const st = window.__wbFullPageCap;
        if (st) {
          if (st.fixedEls) {
            for (const item of st.fixedEls) {
              try {
                if (item.prevVis) {
                  item.el.style.setProperty('visibility', item.prevVis, item.prevPrio);
                } else {
                  item.el.style.removeProperty('visibility');
                }
              } catch {}
            }
          }
          if (st.styleEl && st.styleEl.parentNode) {
            st.styleEl.parentNode.removeChild(st.styleEl);
          }
          window.scrollTo({ left: st.origX || 0, top: st.origY || 0, behavior: 'instant' });
          delete window.__wbFullPageCap;
        }
      } catch {}
      if (callbackId) {
        void sendToRust({ type: 'BRIDGE_CALLBACK', callbackId, result: { ok: true } });
      }
      return;
    }
    if (payload.type === 'GET_SELECTION_RECT') {
      let result = { ok: false, error: 'No selection to capture.' };
      try {
        const sel = window.getSelection();
        if (sel && sel.rangeCount > 0 && !sel.isCollapsed) {
          const range = sel.getRangeAt(0);
          const rect = range.getBoundingClientRect();
          if (rect && rect.width >= 4 && rect.height >= 4) {
            const pad = 6;
            const x = Math.max(0, rect.left - pad);
            const y = Math.max(0, rect.top - pad);
            const width = Math.min(window.innerWidth - x, rect.width + pad * 2);
            const height = Math.min(window.innerHeight - y, rect.height + pad * 2);
            result = { ok: true, x, y, width, height };
          }
        }
      } catch {}
      if (callbackId) {
        void sendToRust({ type: 'BRIDGE_CALLBACK', callbackId, result });
      }
      return;
    }
    if (callbackId) {
      void sendToRust({ type: 'BRIDGE_CALLBACK', callbackId, result: { ok: true } });
    }
  }

  Object.defineProperty(window, DISPATCH_SYM, {
    value: dispatchFromRust,
    configurable: false,
    enumerable: false,
    writable: false,
  });

  // ── Right-click target capture (document_start) ──
  installContextMenuCapture();

  __NAVIGATION_HELPERS__
  __MEDIA_PIP_HELPERS__
  __PASSWORD_MANAGER_HELPERS__
  __LINK_PREVIEW_HELPERS__
  function onDomReady() {
    reportNavigation(true, true);
    try { installPasswordManager(); } catch {}
    try { installLinkHoverPreview(); } catch {}
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', onDomReady, { once: true });
  } else {
    onDomReady();
  }
})();