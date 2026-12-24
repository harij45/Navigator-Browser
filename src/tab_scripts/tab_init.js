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

  // ── Lightweight Per-Tab Network Telemetry (ResourceTiming Observer + MSE + Native Media) ──
  // Tracks uncapped ResourceTiming entries and MSE SourceBuffer.appendBuffer byte lengths
  // without touching fetch(), XMLHttpRequest, or ReadableStream bodies.
  const NET_SYM = Symbol.for('__wb_net_metrics_v1');
  try {
    if (!globalThis[NET_SYM]) {
      const originTs = (typeof performance !== 'undefined' && performance.timeOrigin)
        ? Math.round(performance.timeOrigin)
        : Date.now();
      const netState = {
        docId: `${originTs}-${Math.random().toString(36).slice(2, 8)}`,
        resBytes: 0,
        resReqs: 0,
        mseBytes: 0,
        mseOps: 0,
        nativeMediaBytes: 0,
        mediaSeen: new WeakMap(),
        observerActive: false,
      };
      globalThis[NET_SYM] = netState;

      if (typeof PerformanceObserver === 'function') {
        try {
          if (typeof performance !== 'undefined' && typeof performance.setResourceTimingBufferSize === 'function') {
            performance.setResourceTimingBufferSize(1000);
          }
          const resObs = new PerformanceObserver((list) => {
            try {
              const entries = list.getEntries();
              for (let i = 0; i < entries.length; i++) {
                const e = entries[i];
                netState.resReqs += 1;
                const b = Number(e.transferSize || e.encodedBodySize || 0);
                if (b > 0) netState.resBytes += b;
              }
            } catch {}
          });
          resObs.observe({ type: 'resource', buffered: true });
          netState.observerActive = true;
          if (typeof performance !== 'undefined' && typeof performance.addEventListener === 'function') {
            performance.addEventListener('resourcetimingbufferfull', () => {
              try { performance.clearResourceTimings(); } catch {}
            });
          }
        } catch {}
      }

      const wrapAppendBuffer = (proto) => {
        if (!proto || typeof proto.appendBuffer !== 'function' || proto.appendBuffer.__wbNetHooked) return;
        const origAppend = proto.appendBuffer;
        const wrappedAppend = function(data) {
          try {
            const len = data && typeof data.byteLength === 'number' ? data.byteLength : 0;
            if (len > 0) {
              netState.mseBytes += len;
              netState.mseOps += 1;
            }
          } catch {}
          return origAppend.apply(this, arguments);
        };
        wrappedAppend.__wbNetHooked = true;
        try {
          Object.defineProperty(proto, 'appendBuffer', {
            value: wrappedAppend,
            configurable: true,
            writable: true,
          });
        } catch {
          try { proto.appendBuffer = wrappedAppend; } catch {}
        }
      };
      if (typeof SourceBuffer !== 'undefined' && SourceBuffer.prototype) {
        wrapAppendBuffer(SourceBuffer.prototype);
      }
      if (typeof ManagedSourceBuffer !== 'undefined' && ManagedSourceBuffer.prototype) {
        wrapAppendBuffer(ManagedSourceBuffer.prototype);
      }
    }
  } catch {}

  // ── Site Permissions (default: deny; configurable in Settings with per-origin prompts) ──
  const deniedGeoErr = () => ({
    code: 1,
    PERMISSION_DENIED: 1,
    POSITION_UNAVAILABLE: 2,
    TIMEOUT: 3,
    message: 'User denied Geolocation',
  });
  try {
    if (navigator.geolocation) {
      const origGetPos = typeof navigator.geolocation.getCurrentPosition === 'function'
        ? navigator.geolocation.getCurrentPosition.bind(navigator.geolocation)
        : null;
      const origWatchPos = typeof navigator.geolocation.watchPosition === 'function'
        ? navigator.geolocation.watchPosition.bind(navigator.geolocation)
        : null;
      const origClearWatch = typeof navigator.geolocation.clearWatch === 'function'
        ? navigator.geolocation.clearWatch.bind(navigator.geolocation)
        : null;
      if (DENY_LOCATION) {
        Object.defineProperty(navigator.geolocation, 'getCurrentPosition', {
          value(_success, error) {
            if (typeof error === 'function') queueMicrotask(() => error(deniedGeoErr()));
          },
          configurable: true,
        });
        Object.defineProperty(navigator.geolocation, 'watchPosition', {
          value(_success, error) {
            if (typeof error === 'function') queueMicrotask(() => error(deniedGeoErr()));
            return 0;
          },
          configurable: true,
        });
      } else if (origGetPos && origWatchPos) {
        let nextWatchToken = 10000;
        const activeWatches = new Map();
        const requestGeoPermission = () =>
          sendToRust({ type: 'REQUEST_SITE_PERMISSION', permission: 'location', origin: location.origin })
            .then(r => Boolean(r?.allowed))
            .catch(() => false);
        Object.defineProperty(navigator.geolocation, 'getCurrentPosition', {
          value(success, error, options) {
            void requestGeoPermission().then(allowed => {
              if (allowed) origGetPos(success, error, options);
              else if (typeof error === 'function') error(deniedGeoErr());
            });
          },
          configurable: true,
        });
        Object.defineProperty(navigator.geolocation, 'watchPosition', {
          value(success, error, options) {
            const token = nextWatchToken++;
            activeWatches.set(token, { canceled: false, realId: null });
            void requestGeoPermission().then(allowed => {
              const rec = activeWatches.get(token);
              if (!rec || rec.canceled) return;
              if (allowed) {
                rec.realId = origWatchPos(success, error, options);
              } else if (typeof error === 'function') {
                error(deniedGeoErr());
              }
            });
            return token;
          },
          configurable: true,
        });
        if (origClearWatch) {
          Object.defineProperty(navigator.geolocation, 'clearWatch', {
            value(id) {
              const rec = activeWatches.get(id);
              if (rec) {
                rec.canceled = true;
                if (rec.realId != null) origClearWatch(rec.realId);
                activeWatches.delete(id);
                return;
              }
              origClearWatch(id);
            },
            configurable: true,
          });
        }
      }
    }
  } catch {}

  try {
    if (typeof window.Notification === 'function') {
      if (DENY_NOTIFICATIONS) {
        Object.defineProperty(window.Notification, 'permission', {
          get() { return 'denied'; },
          configurable: true,
        });
        Object.defineProperty(window.Notification, 'requestPermission', {
          value(cb) {
            if (typeof cb === 'function') queueMicrotask(() => cb('denied'));
            return Promise.resolve('denied');
          },
          configurable: true,
        });
      } else if (typeof window.Notification.requestPermission === 'function') {
        const origReqNotif = window.Notification.requestPermission.bind(window.Notification);
        Object.defineProperty(window.Notification, 'requestPermission', {
          value(cb) {
            const p = sendToRust({ type: 'REQUEST_SITE_PERMISSION', permission: 'notifications', origin: location.origin })
              .then(r => (r?.allowed ? origReqNotif() : 'denied'))
              .catch(() => 'denied');
            if (typeof cb === 'function') {
              void p.then(res => cb(res));
            }
            return p;
          },
          configurable: true,
        });
      }
    }
  } catch {}

  if (DENY_CAMERA || DENY_MIC) {
    try {
      if (navigator.mediaDevices && typeof navigator.mediaDevices.getUserMedia === 'function') {
        const origGum = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices);
        Object.defineProperty(navigator.mediaDevices, 'getUserMedia', {
          value(constraints) {
            const wantsVideo = Boolean(constraints?.video);
            const wantsAudio = Boolean(constraints?.audio);
            if ((wantsVideo && DENY_CAMERA) || (wantsAudio && DENY_MIC) || (!wantsVideo && !wantsAudio && DENY_CAMERA && DENY_MIC)) {
              return Promise.reject(new DOMException('Permission denied', 'NotAllowedError'));
            }
            return origGum(constraints);
          },
          configurable: true,
        });
      }
    } catch {}
  }

  try {
    if (navigator.permissions && typeof navigator.permissions.query === 'function') {
      const origQuery = navigator.permissions.query.bind(navigator.permissions);
      const DENIED_PERMS = new Set([
        ...(DENY_CAMERA ? ['camera'] : []),
        ...(DENY_MIC ? ['microphone'] : []),
        ...(DENY_LOCATION ? ['geolocation'] : []),
        ...(DENY_NOTIFICATIONS ? ['notifications'] : []),
      ]);
      if (DENIED_PERMS.size > 0) {
        Object.defineProperty(navigator.permissions, 'query', {
          value(desc) {
            const name = String(desc?.name || '').toLowerCase();
            if (DENIED_PERMS.has(name)) {
              return Promise.resolve({
                state: 'denied',
                onchange: null,
                addEventListener() {},
                removeEventListener() {},
                dispatchEvent() { return false; },
              });
            }
            return origQuery(desc);
          },
          configurable: true,
        });
      }
    }
  } catch {}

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

  __CONTEXT_MENU_HELPERS__
  __MEDIA_REMUX_HELPERS__

  // ── Non-destructive Find-in-Page Controller ──
  const wbFindState = { query: '', ranges: [], activeIndex: -1 };
  const FIND_SKIP_TAGS = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'TEXTAREA', 'INPUT', 'SELECT', 'OPTION']);
  const supportsCssHighlights = typeof CSS !== 'undefined' && Boolean(CSS.highlights) && typeof Highlight === 'function';

  function ensureFindHighlightStyle() {
    if (!supportsCssHighlights) return;
    if (document.getElementById('__wb_find_style')) return;
    const style = document.createElement('style');
    style.id = '__wb_find_style';
    style.textContent = '::highlight(wb-find){background:rgba(250,204,21,0.38);color:inherit;}::highlight(wb-find-active){background:rgba(249,115,22,0.88);color:#090a0f;}';
    (document.head || document.documentElement).appendChild(style);
  }

  function clearFindHighlights() {
    wbFindState.query = '';
    wbFindState.ranges = [];
    wbFindState.activeIndex = -1;
    if (supportsCssHighlights) {
      try {
        CSS.highlights.delete('wb-find');
        CSS.highlights.delete('wb-find-active');
      } catch {}
    }
    try { window.getSelection()?.removeAllRanges?.(); } catch {}
  }

  function paintFindHighlights(scrollToActive) {
    const total = wbFindState.ranges.length;
    if (supportsCssHighlights) {
      ensureFindHighlightStyle();
      try {
        CSS.highlights.delete('wb-find');
        CSS.highlights.delete('wb-find-active');
        if (total > 0) {
          CSS.highlights.set('wb-find', new Highlight(...wbFindState.ranges));
          const activeRange = wbFindState.ranges[wbFindState.activeIndex];
          if (activeRange) {
            CSS.highlights.set('wb-find-active', new Highlight(activeRange));
            if (scrollToActive) {
              const el = activeRange.startContainer?.nodeType === 1
                ? activeRange.startContainer
                : activeRange.startContainer?.parentElement;
              el?.scrollIntoView?.({ block: 'center', inline: 'nearest', behavior: 'instant' });
            }
          }
        }
      } catch {}
    }
    return {
      ok: true,
      total,
      activeIndex: total > 0 && wbFindState.activeIndex >= 0 ? wbFindState.activeIndex + 1 : 0,
    };
  }

  function collectFindRanges(query) {
    const needle = String(query || '').toLowerCase();
    if (!needle || !document.body) return [];
    const ranges = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    let node;
    while ((node = walker.nextNode())) {
      const parent = node.parentElement;
      if (!parent || FIND_SKIP_TAGS.has(parent.tagName)) continue;
      if (parent.closest?.('[hidden], [aria-hidden="true"]')) continue;
      const text = node.nodeValue;
      if (!text || text.length < needle.length) continue;
      const lower = text.toLowerCase();
      let idx = lower.indexOf(needle);
      if (idx === -1) continue;
      try {
        const cs = getComputedStyle(parent);
        if (cs.display === 'none' || cs.visibility === 'hidden' || cs.opacity === '0') continue;
      } catch {}
      while (idx !== -1) {
        try {
          const r = document.createRange();
          r.setStart(node, idx);
          r.setEnd(node, idx + needle.length);
          const rect = r.getBoundingClientRect();
          if (rect.width > 0 || rect.height > 0) {
            ranges.push(r);
            if (ranges.length >= 2000) return ranges;
          }
        } catch {}
        idx = lower.indexOf(needle, idx + needle.length);
      }
    }
    return ranges;
  }

  function runFindInPage(query) {
    const q = String(query || '');
    if (!q) {
      clearFindHighlights();
      return { ok: true, total: 0, activeIndex: 0 };
    }
    if (!supportsCssHighlights) {
      const found = typeof window.find === 'function'
        ? Boolean(window.find(q, false, false, true, false, false, false))
        : false;
      wbFindState.query = q;
      return { ok: true, total: found ? 1 : 0, activeIndex: found ? 1 : 0 };
    }
    wbFindState.query = q;
    wbFindState.ranges = collectFindRanges(q);
    wbFindState.activeIndex = wbFindState.ranges.length > 0 ? 0 : -1;
    return paintFindHighlights(true);
  }

  function stepFindInPage(delta) {
    if (!wbFindState.query) return { ok: true, total: 0, activeIndex: 0 };
    if (!supportsCssHighlights) {
      const backwards = Number(delta) < 0;
      const found = typeof window.find === 'function'
        ? Boolean(window.find(wbFindState.query, false, backwards, true, false, false, false))
        : false;
      return { ok: true, total: found ? 1 : 0, activeIndex: found ? 1 : 0 };
    }
    if (wbFindState.ranges.length === 0) {
      wbFindState.ranges = collectFindRanges(wbFindState.query);
    }
    const total = wbFindState.ranges.length;
    if (total === 0) {
      wbFindState.activeIndex = -1;
      return paintFindHighlights(false);
    }
    const step = Number(delta) < 0 ? -1 : 1;
    wbFindState.activeIndex = (wbFindState.activeIndex + step + total) % total;
    return paintFindHighlights(true);
  }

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
    if (payload.type === 'TOGGLE_READER_MODE') {
      const result = toggleReaderMode();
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

  // ── Cmd-Click / Middle-Click Background Tab & Ctrl+Tab Cycling ──
  function findAnchorHref(target) {
    const a = target && typeof target.closest === 'function' ? target.closest('a[href]') : null;
    if (!a) return '';
    const href = String(a.href || '').trim();
    return /^https?:\/\//i.test(href) ? href : '';
  }
  document.addEventListener('click', (e) => {
    if (!e.isTrusted || e.defaultPrevented || e.button !== 0 || !(e.metaKey || e.ctrlKey)) return;
    const href = findAnchorHref(e.target);
    if (!href) return;
    e.preventDefault();
    e.stopPropagation();
    void sendToRust({ type: 'OPEN_LINK_IN_TAB', url: href, background: true });
  }, true);
  document.addEventListener('auxclick', (e) => {
    if (!e.isTrusted || e.defaultPrevented || e.button !== 1) return;
    const href = findAnchorHref(e.target);
    if (!href) return;
    e.preventDefault();
    e.stopPropagation();
    void sendToRust({ type: 'OPEN_LINK_IN_TAB', url: href, background: true });
  }, true);
  window.addEventListener('keydown', (e) => {
    if (!e.isTrusted) return;
    if (e.ctrlKey && !e.metaKey && !e.altKey && e.key === 'Tab') {
      e.preventDefault();
      e.stopPropagation();
      void sendToRust({ type: 'CYCLE_TAB', delta: e.shiftKey ? -1 : 1 });
    }
  }, true);

  // ── Tab Audio Detection & Click-to-Mute Controller ──
  const nativeMutedDesc = (() => {
    try {
      return Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, 'muted') || null;
    } catch {
      return null;
    }
  })();
  const nativeMediaPlay = (() => {
    try {
      return typeof HTMLMediaElement !== 'undefined' ? HTMLMediaElement.prototype.play : null;
    } catch {
      return null;
    }
  })();
  let tabMuted = false;
  let lastReportedAudible = false;
  let lastReportedPlayingVideo = false;
  let lastReportedPipActive = false;
  let audioReportTimer = null;
  let audioWatchTimer = null;
  const pageMutedState = new WeakMap();
  const trackedMedia = new Set();

  function getNativeMuted(el) {
    try {
      return nativeMutedDesc?.get ? Boolean(nativeMutedDesc.get.call(el)) : Boolean(el.muted);
    } catch {
      return false;
    }
  }
  function setNativeMuted(el, val) {
    try {
      if (nativeMutedDesc?.set) nativeMutedDesc.set.call(el, Boolean(val));
      else el.muted = Boolean(val);
    } catch {}
  }
  const nativeFullscreenHooked = new WeakSet();
  function rememberMedia(el) {
    if (!el || !(el instanceof HTMLMediaElement)) return;
    trackedMedia.add(el);
    if (!nativeFullscreenHooked.has(el)) {
      nativeFullscreenHooked.add(el);
      // Native video fullscreen (webkitEnterFullscreen) does not set
      // document.fullscreenElement and does not bubble these events.
      try {
        el.addEventListener('webkitbeginfullscreen', reportElementFullscreen, true);
        el.addEventListener('webkitendfullscreen', reportElementFullscreen, true);
      } catch {}
    }
    if (!pageMutedState.has(el)) {
      pageMutedState.set(el, getNativeMuted(el));
    }
    if (tabMuted && !getNativeMuted(el)) {
      setNativeMuted(el, true);
    }
  }
  function collectMediaElements(scanDom) {
    const out = new Set();
    for (const el of trackedMedia) {
      if (!el) continue;
      if (!el.isConnected && (el.paused || el.ended)) {
        trackedMedia.delete(el);
        continue;
      }
      out.add(el);
    }
    if (scanDom) {
      try {
        for (const el of document.querySelectorAll('video, audio')) {
          rememberMedia(el);
          out.add(el);
        }
      } catch {}
      try {
        for (const frame of document.querySelectorAll('iframe')) {
          try {
            const doc = frame.contentDocument;
            if (!doc) continue;
            for (const el of doc.querySelectorAll('video, audio')) {
              rememberMedia(el);
              out.add(el);
            }
          } catch {}
        }
      } catch {}
    }
    return out;
  }
  function mediaHasSound(el) {
    if (!el || el.paused || el.ended) return false;
    if ((el.readyState || 0) < 2) return false;
    if (Number(el.volume ?? 1) <= 0) return false;
    const pageWantsMuted = tabMuted
      ? (pageMutedState.has(el) ? Boolean(pageMutedState.get(el)) : false)
      : getNativeMuted(el);
    if (pageWantsMuted) return false;
    if (el.tagName === 'AUDIO') return true;
    try {
      const tracks = el.audioTracks;
      const decoded = el.webkitAudioDecodedByteCount;
      if (tracks && tracks.length > 0) return true;
      if (typeof decoded === 'number' && decoded > 0) return true;
      if (tracks && tracks.length === 0 && typeof decoded === 'number') return false;
    } catch {}
    return true;
  }
  function syncAudioWatcher(needsPoll) {
    if (needsPoll && !audioWatchTimer) {
      audioWatchTimer = setInterval(() => reportAudioState(false, false), 450);
    } else if (!needsPoll && audioWatchTimer) {
      clearInterval(audioWatchTimer);
      audioWatchTimer = null;
    }
  }
  function isVideoInPip(el) {
    try {
      if (!el) return false;
      if (document.pictureInPictureElement === el) return true;
      if (el.webkitPresentationMode === 'picture-in-picture') return true;
    } catch {}
    return false;
  }
  function isEligiblePlayingVideo(el) {
    try {
      if (!el || el.tagName !== 'VIDEO') return false;
      if (el.paused || el.ended) return false;
      if ((el.readyState || 0) < 2) return false;
      if ((el.videoWidth || 0) <= 0 || (el.videoHeight || 0) <= 0) return false;
      if (isVideoInPip(el)) return true;
      const r = el.getBoundingClientRect();
      return r.width >= 140 && r.height >= 80;
    } catch {
      return false;
    }
  }
  function reportAudioState(force, scanDom) {
    const media = collectMediaElements(Boolean(scanDom));
    let audible = false;
    let playingVideo = false;
    let pipActive = Boolean(document.pictureInPictureElement);
    let needsPoll = false;
    for (const el of media) {
      if (isVideoInPip(el)) {
        pipActive = true;
      }
      if (!el.paused && !el.ended) {
        if (mediaHasSound(el)) {
          audible = true;
        } else if (el.tagName === 'VIDEO' && !getNativeMuted(el) && Number(el.volume ?? 1) > 0) {
          needsPoll = true;
        }
        if (isEligiblePlayingVideo(el)) {
          playingVideo = true;
        }
      }
    }
    syncAudioWatcher(needsPoll && !audible);
    if (
      !force &&
      audible === lastReportedAudible &&
      playingVideo === lastReportedPlayingVideo &&
      pipActive === lastReportedPipActive
    ) {
      return;
    }
    lastReportedAudible = audible;
    lastReportedPlayingVideo = playingVideo;
    lastReportedPipActive = pipActive;
    void sendToRust({ type: 'TAB_AUDIO_STATE', audible, playingVideo, pipActive }).then((res) => {
      if (res && typeof res.muted === 'boolean' && res.muted !== tabMuted) {
        setTabMuted(res.muted);
      }
    });
  }
  function scheduleAudioReport(scanDom) {
    clearTimeout(audioReportTimer);
    audioReportTimer = setTimeout(() => reportAudioState(false, Boolean(scanDom)), 60);
  }
  function setTabMuted(nextMuted) {
    const muted = Boolean(nextMuted);
    tabMuted = muted;
    for (const el of collectMediaElements(true)) {
      if (muted) {
        if (!pageMutedState.has(el)) {
          pageMutedState.set(el, getNativeMuted(el));
        }
        setNativeMuted(el, true);
      } else {
        const restore = pageMutedState.has(el) ? Boolean(pageMutedState.get(el)) : false;
        setNativeMuted(el, restore);
      }
    }
    scheduleAudioReport(false);
  }
  try {
    if (nativeMutedDesc?.get && nativeMutedDesc?.set && nativeMutedDesc.configurable) {
      Object.defineProperty(HTMLMediaElement.prototype, 'muted', {
        configurable: true,
        enumerable: nativeMutedDesc.enumerable,
        get() {
          if (tabMuted) {
            return pageMutedState.has(this) ? Boolean(pageMutedState.get(this)) : false;
          }
          return Boolean(nativeMutedDesc.get.call(this));
        },
        set(val) {
          const next = Boolean(val);
          trackedMedia.add(this);
          pageMutedState.set(this, next);
          nativeMutedDesc.set.call(this, tabMuted ? true : next);
          scheduleAudioReport();
        },
      });
    }
    if (nativeMediaPlay) {
      HTMLMediaElement.prototype.play = function() {
        rememberMedia(this);
        scheduleAudioReport();
        const deferred = maybeDeferPlayForRemux(this);
        if (deferred) return deferred;
        return nativeMediaPlay.apply(this, arguments);
      };
    }
  } catch {}
  for (const evt of [
    'play',
    'playing',
    'pause',
    'ended',
    'volumechange',
    'emptied',
    'loadedmetadata',
    'loadeddata',
    'enterpictureinpicture',
    'leavepictureinpicture',
    'webkitpresentationmodechanged',
  ]) {
    document.addEventListener(evt, (e) => {
      if (evt === 'enterpictureinpicture' || evt === 'leavepictureinpicture' || evt === 'webkitpresentationmodechanged') {
        refreshPipExitButton();
        if (evt === 'webkitpresentationmodechanged') reportElementFullscreen();
      }
      const target = (typeof e.composedPath === 'function' ? e.composedPath()[0] : null) || e.target;
      if (target instanceof HTMLMediaElement) {
        rememberMedia(target);
        scheduleAudioReport();
        if (target.tagName === 'VIDEO') {
          if (evt === 'play' || evt === 'playing') {
            onVideoPlaybackStarted(target);
          } else if (
            evt === 'enterpictureinpicture' ||
            evt === 'leavepictureinpicture' ||
            evt === 'webkitpresentationmodechanged' ||
            evt === 'emptied' ||
            evt === 'ended'
          ) {
            refreshFloatingPipButton();
          }
        }
      }
    }, true);
  }
  globalThis[Symbol.for('__wb_set_tab_muted')] = setTabMuted;
  installMediaRemuxSupport();

  // ── Native Picture-in-Picture, Firefox-style Video PiP Button & Element Fullscreen Bridge ──
  function collectVideosDeep(root, out, seen) {
    if (!root) return;
    try {
      const vids = root.querySelectorAll ? root.querySelectorAll('video') : [];
      for (const v of vids) {
        if (!v || seen.has(v)) continue;
        seen.add(v);
        out.push(v);
      }
      const all = root.querySelectorAll ? root.querySelectorAll('*') : [];
      for (const el of all) {
        if (el && el.shadowRoot) collectVideosDeep(el.shadowRoot, out, seen);
      }
      const frames = root.querySelectorAll ? root.querySelectorAll('iframe') : [];
      for (const frame of frames) {
        try {
          if (frame.contentDocument) collectVideosDeep(frame.contentDocument, out, seen);
        } catch {}
      }
    } catch {}
  }

  function pickBestVideoForPip() {
    const videos = [];
    collectVideosDeep(document, videos, new Set());
    let best = null;
    let bestScore = -1;
    for (const v of videos) {
      try {
        if ((v.readyState || 0) < 1 && !v.currentSrc && !v.srcObject) continue;
        const rect = v.getBoundingClientRect();
        const area = Math.max(0, rect.width) * Math.max(0, rect.height);
        let score = Math.min(area, 2000000) / 10000;
        if (!v.paused && !v.ended) score += 1000;
        if ((v.readyState || 0) >= 2) score += 200;
        if (v.videoWidth > 0 && v.videoHeight > 0) score += 150;
        if (score > bestScore) {
          bestScore = score;
          best = v;
        }
      } catch {}
    }
    return best;
  }

  function enterPipOnVideo(videoOpt) {
    try {
      const target = videoOpt || pickBestVideoForPip();
      if (!target) return false;
      if (isVideoInPip(target)) return true;
      void sendToRust({ type: 'TAB_PIP_INTENT' }).catch(() => {});
      try {
        target.disablePictureInPicture = false;
        target.removeAttribute('disablepictureinpicture');
      } catch {}
      if (
        typeof target.webkitSupportsPresentationMode === 'function' &&
        target.webkitSupportsPresentationMode('picture-in-picture')
      ) {
        target.webkitSetPresentationMode('picture-in-picture');
        scheduleAudioReport();
        return true;
      }
      if (typeof target.requestPictureInPicture === 'function') {
        void target.requestPictureInPicture().then(() => scheduleAudioReport()).catch(() => {
          void sendToRust({ type: 'TOGGLE_TAB_PIP' }).catch(() => {});
        });
        return true;
      }
      void sendToRust({ type: 'TOGGLE_TAB_PIP' }).catch(() => {});
      return true;
    } catch {}
    return false;
  }

  let lastPipVideo = null;
  let resumePipTimerA = null;
  let resumePipTimerB = null;

  function resumeVideoAfterPip(v) {
    if (!v) return;
    const tryPlay = () => {
      try {
        if (v.isConnected && v.paused && !v.ended) {
          void v.play().catch(() => {});
        }
      } catch {}
    };
    tryPlay();
    clearTimeout(resumePipTimerA);
    clearTimeout(resumePipTimerB);
    resumePipTimerA = setTimeout(tryPlay, 90);
    resumePipTimerB = setTimeout(tryPlay, 260);
  }

  function exitPipIfActive(keepPlaying) {
    try {
      const shouldKeep = Boolean(keepPlaying);
      let pipTarget = null;
      if (document.pictureInPictureElement && document.pictureInPictureElement.tagName === 'VIDEO') {
        pipTarget = document.pictureInPictureElement;
      }
      const videos = [];
      collectVideosDeep(document, videos, new Set());
      if (!pipTarget) {
        for (const v of videos) {
          try {
            if (v.webkitPresentationMode === 'picture-in-picture') {
              pipTarget = v;
              break;
            }
          } catch {}
        }
      }
      if (!pipTarget) return false;

      lastPipVideo = pipTarget;
      const wasPlaying = !pipTarget.paused && !pipTarget.ended;
      if (shouldKeep && wasPlaying) {
        const onExited = () => {
          if (!isVideoInPip(pipTarget)) {
            resumeVideoAfterPip(pipTarget);
          }
        };
        pipTarget.addEventListener('leavepictureinpicture', onExited, { once: true });
        pipTarget.addEventListener('webkitpresentationmodechanged', onExited, { once: true });
      }

      let exited = false;
      try {
        if (
          pipTarget.webkitPresentationMode === 'picture-in-picture' &&
          typeof pipTarget.webkitSetPresentationMode === 'function'
        ) {
          pipTarget.webkitSetPresentationMode('inline');
          exited = true;
        }
      } catch {}
      try {
        if (document.pictureInPictureElement) {
          void document.exitPictureInPicture().then(() => {
            if (shouldKeep && wasPlaying) resumeVideoAfterPip(pipTarget);
            scheduleAudioReport();
          }).catch(() => {});
          exited = true;
        }
      } catch {}

      if (exited && shouldKeep && wasPlaying) {
        resumeVideoAfterPip(pipTarget);
      }
      scheduleAudioReport();
      return exited;
    } catch {}
    return false;
  }

  function resumeLastPipVideo() {
    const v = lastPipVideo || pickBestVideoForPip();
    if (v) {
      resumeVideoAfterPip(v);
      scheduleAudioReport();
    }
  }

  function togglePictureInPicture() {
    if (exitPipIfActive(true)) return true;
    return enterPipOnVideo(null);
  }
  globalThis[Symbol.for('__wb_enter_pip')] = () => enterPipOnVideo(null);
  globalThis[Symbol.for('__wb_exit_pip')] = (keepPlaying) => exitPipIfActive(keepPlaying !== false);
  globalThis[Symbol.for('__wb_resume_after_pip')] = resumeLastPipVideo;
  globalThis[Symbol.for('__wb_toggle_pip')] = togglePictureInPicture;

  window.addEventListener('keydown', (e) => {
    if (!e.isTrusted) return;
    if (e.key === 'Escape' && e.shiftKey && !e.metaKey && !e.ctrlKey && !e.altKey) {
      void sendToRust({ type: 'CLOSE_PIP_KEEP_PLAYING' }).then((res) => {
        if (res && res.closed) {
          scheduleAudioReport();
        }
      }).catch(() => {});
    }
  }, true);

  // Firefox-style floating PiP toggle icon on the right-center edge inside the viewing video.
  const pipOverlay = (() => {
    let host = null;
    let btn = null;
    let exitBtn = null;
    let targetVideo = null;
    let exitVideo = null;
    let visible = false;
    let exitVisible = false;
    let hoveringBtn = false;
    let hideTimer = null;
    let rafPos = null;
    const shownFirstPlaySrc = new WeakMap();

    function isElementFullscreenNow() {
      return isElementFullscreenNowDeep();
    }

    function isVideoEligibleForOverlay(v) {
      try {
        if (!v || !v.isConnected) return false;
        if (isElementFullscreenNow() || isVideoInPip(v)) return false;
        if ((v.readyState || 0) < 2 && (v.videoWidth || 0) <= 0) return false;
        const r = v.getBoundingClientRect();
        if (r.width < 240 || r.height < 140) return false;
        if (r.bottom <= 20 || r.top >= window.innerHeight - 20) return false;
        if (r.right <= 20 || r.left >= window.innerWidth - 20) return false;
        const cs = window.getComputedStyle(v);
        if (cs.visibility === 'hidden' || cs.display === 'none' || Number(cs.opacity) <= 0.05) {
          return false;
        }
        return true;
      } catch {
        return false;
      }
    }

    function ensureUi() {
      if (host && host.isConnected && btn) return true;
      const rootEl = document.documentElement;
      if (!rootEl) return false;
      host = document.createElement('div');
      host.setAttribute('data-wb-pip-overlay', '1');
      host.style.cssText =
        'position:fixed !important;inset:0 !important;pointer-events:none !important;z-index:2147483647 !important;margin:0 !important;padding:0 !important;border:0 !important;background:transparent !important;';
      const shadow = host.attachShadow({ mode: 'closed' });
      const style = document.createElement('style');
      style.textContent = `
        .wb-pip-btn {
          position: fixed;
          top: 0;
          left: 0;
          width: 34px;
          height: 30px;
          padding: 0;
          margin: 0;
          border-radius: 9px;
          border: 1px solid rgba(255, 255, 255, 0.22);
          background: rgba(16, 18, 26, 0.78);
          -webkit-backdrop-filter: blur(12px);
          backdrop-filter: blur(12px);
          color: rgba(246, 248, 252, 0.94);
          box-shadow: 0 4px 16px rgba(0, 0, 0, 0.42), inset 0 1px 0 rgba(255, 255, 255, 0.12);
          display: flex;
          align-items: center;
          justify-content: center;
          cursor: pointer;
          pointer-events: none;
          opacity: 0;
          transform: translate3d(6px, -50%, 0) scale(0.92);
          transition: opacity 180ms cubic-bezier(0.22, 1, 0.36, 1), transform 180ms cubic-bezier(0.22, 1, 0.36, 1), background 140ms ease, border-color 140ms ease;
          outline: none;
          -webkit-user-select: none;
          user-select: none;
        }
        .wb-pip-btn.is-visible {
          opacity: 1;
          pointer-events: auto;
          transform: translate3d(0, -50%, 0) scale(1);
        }
        .wb-pip-btn.is-visible:hover {
          background: rgba(28, 32, 46, 0.94);
          border-color: rgba(255, 255, 255, 0.36);
          color: #ffffff;
          transform: translate3d(0, -50%, 0) scale(1.06);
        }
        .wb-pip-btn.is-visible:active {
          transform: translate3d(0, -50%, 0) scale(0.95);
        }
        .wb-pip-btn svg {
          display: block;
          pointer-events: none;
        }
        .wb-pip-exit {
          position: fixed;
          left: 50%;
          top: 14px;
          display: inline-flex;
          align-items: center;
          gap: 7px;
          height: 30px;
          padding: 0 12px;
          margin: 0;
          border-radius: 9px;
          border: 1px solid rgba(255, 255, 255, 0.24);
          background: rgba(16, 18, 26, 0.82);
          -webkit-backdrop-filter: blur(12px);
          backdrop-filter: blur(12px);
          color: rgba(246, 248, 252, 0.96);
          font: 600 11.5px -apple-system, BlinkMacSystemFont, 'SF Pro Text', system-ui, sans-serif;
          letter-spacing: 0.01em;
          box-shadow: 0 4px 16px rgba(0, 0, 0, 0.42), inset 0 1px 0 rgba(255, 255, 255, 0.12);
          cursor: pointer;
          pointer-events: none;
          opacity: 0;
          transform: translateY(-5px) scale(0.97);
          transition: opacity 170ms cubic-bezier(0.22, 1, 0.36, 1), transform 170ms cubic-bezier(0.22, 1, 0.36, 1), background 140ms ease, border-color 140ms ease;
          outline: none;
          white-space: nowrap;
          -webkit-user-select: none;
          user-select: none;
        }
        .wb-pip-exit.is-visible {
          opacity: 1;
          pointer-events: auto;
          transform: translateY(0) scale(1);
        }
        .wb-pip-exit.is-visible:hover {
          background: rgba(28, 32, 46, 0.94);
          border-color: rgba(255, 255, 255, 0.38);
          color: #ffffff;
        }
        .wb-pip-exit.is-visible:active {
          transform: scale(0.97);
        }
        .wb-pip-exit svg {
          display: block;
          pointer-events: none;
        }
      `;
      btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'wb-pip-btn';
      btn.title = 'Picture-in-Picture';
      btn.setAttribute('aria-label', 'Watch in Picture-in-Picture');
      // Build SVG via createElementNS so strict Trusted Types CSP (e.g. YouTube) never blocks it.
      const SVG_NS = 'http://www.w3.org/2000/svg';
      const svg = document.createElementNS(SVG_NS, 'svg');
      svg.setAttribute('width', '16');
      svg.setAttribute('height', '16');
      svg.setAttribute('viewBox', '0 0 24 24');
      svg.setAttribute('fill', 'none');
      svg.setAttribute('stroke', 'currentColor');
      svg.setAttribute('stroke-width', '1.95');
      svg.setAttribute('stroke-linecap', 'round');
      svg.setAttribute('stroke-linejoin', 'round');
      svg.setAttribute('aria-hidden', 'true');
      const outerRect = document.createElementNS(SVG_NS, 'rect');
      outerRect.setAttribute('x', '2.5');
      outerRect.setAttribute('y', '4.5');
      outerRect.setAttribute('width', '19');
      outerRect.setAttribute('height', '15');
      outerRect.setAttribute('rx', '2.5');
      const innerRect = document.createElementNS(SVG_NS, 'rect');
      innerRect.setAttribute('x', '11.5');
      innerRect.setAttribute('y', '11');
      innerRect.setAttribute('width', '7.5');
      innerRect.setAttribute('height', '6');
      innerRect.setAttribute('rx', '1.25');
      innerRect.setAttribute('fill', 'currentColor');
      innerRect.setAttribute('stroke', 'none');
      svg.appendChild(outerRect);
      svg.appendChild(innerRect);
      btn.appendChild(svg);

      btn.addEventListener('pointerenter', () => {
        hoveringBtn = true;
        clearTimeout(hideTimer);
        hideTimer = null;
      });
      btn.addEventListener('pointerleave', () => {
        hoveringBtn = false;
        scheduleHide(900);
      });
      const swallow = (e) => {
        e.preventDefault();
        e.stopPropagation();
        if (typeof e.stopImmediatePropagation === 'function') e.stopImmediatePropagation();
      };
      btn.addEventListener('pointerdown', swallow, true);
      btn.addEventListener('mousedown', swallow, true);
      btn.addEventListener('mouseup', swallow, true);
      btn.addEventListener('click', (e) => {
        swallow(e);
        const v = targetVideo;
        hideNow();
        if (v) {
          enterPipOnVideo(v);
        } else {
          togglePictureInPicture();
        }
      }, true);

      exitBtn = document.createElement('button');
      exitBtn.type = 'button';
      exitBtn.className = 'wb-pip-exit';
      exitBtn.title = 'Exit Picture-in-Picture';
      exitBtn.setAttribute('aria-label', 'Exit Picture-in-Picture');
      const exitSvg = document.createElementNS(SVG_NS, 'svg');
      exitSvg.setAttribute('width', '13');
      exitSvg.setAttribute('height', '13');
      exitSvg.setAttribute('viewBox', '0 0 24 24');
      exitSvg.setAttribute('fill', 'none');
      exitSvg.setAttribute('stroke', 'currentColor');
      exitSvg.setAttribute('stroke-width', '2.2');
      exitSvg.setAttribute('stroke-linecap', 'round');
      exitSvg.setAttribute('stroke-linejoin', 'round');
      exitSvg.setAttribute('aria-hidden', 'true');
      const exitLine1 = document.createElementNS(SVG_NS, 'line');
      exitLine1.setAttribute('x1', '18');
      exitLine1.setAttribute('y1', '6');
      exitLine1.setAttribute('x2', '6');
      exitLine1.setAttribute('y2', '18');
      const exitLine2 = document.createElementNS(SVG_NS, 'line');
      exitLine2.setAttribute('x1', '6');
      exitLine2.setAttribute('y1', '6');
      exitLine2.setAttribute('x2', '18');
      exitLine2.setAttribute('y2', '18');
      exitSvg.appendChild(exitLine1);
      exitSvg.appendChild(exitLine2);
      const exitTxt = document.createElement('span');
      exitTxt.textContent = 'Exit Picture-in-Picture';
      exitBtn.append(exitSvg, exitTxt);
      const exitSwallow = (e) => {
        e.preventDefault();
        e.stopPropagation();
        if (typeof e.stopImmediatePropagation === 'function') e.stopImmediatePropagation();
      };
      exitBtn.addEventListener('pointerdown', exitSwallow, true);
      exitBtn.addEventListener('mousedown', exitSwallow, true);
      exitBtn.addEventListener('mouseup', exitSwallow, true);
      exitBtn.addEventListener('click', (e) => {
        exitSwallow(e);
        hideExitNow();
        exitPipIfActive(true);
      }, true);

      shadow.appendChild(style);
      shadow.appendChild(btn);
      shadow.appendChild(exitBtn);
      rootEl.appendChild(host);
      return true;
    }

    function findPipVideo() {
      try {
        const el = document.pictureInPictureElement;
        if (el) return el;
      } catch {}
      for (const v of collectVideosFast(null)) {
        try {
          if (v.webkitPresentationMode === 'picture-in-picture') return v;
        } catch {}
      }
      return null;
    }

    function positionExit() {
      if (!exitBtn || !exitVideo) return false;
      let r = null;
      try {
        r = exitVideo.getBoundingClientRect();
      } catch {}
      const bw = exitBtn.offsetWidth || 190;
      const bh = exitBtn.offsetHeight || 30;
      let left = (window.innerWidth - bw) / 2;
      let top = 14;
      if (r && r.width >= 80 && r.height >= 40) {
        left = r.left + (r.width - bw) / 2;
        top = r.top + (r.height - bh) / 2;
      }
      left = Math.max(8, Math.min(left, window.innerWidth - bw - 8));
      top = Math.max(8, Math.min(top, window.innerHeight - bh - 8));
      exitBtn.style.left = `${Math.round(left)}px`;
      exitBtn.style.top = `${Math.round(top)}px`;
      return true;
    }

    function hideExitNow() {
      exitVisible = false;
      exitVideo = null;
      if (exitBtn) exitBtn.classList.remove('is-visible');
    }

    function syncExit() {
      if (isElementFullscreenNow()) {
        hideExitNow();
        return;
      }
      const v = findPipVideo();
      if (!v) {
        hideExitNow();
        return;
      }
      if (!ensureUi()) return;
      exitVideo = v;
      exitVisible = true;
      exitBtn.classList.add('is-visible');
      positionExit();
    }

    function updatePosition() {
      if (!btn || !targetVideo || !isVideoEligibleForOverlay(targetVideo)) {
        hideNow();
        return false;
      }
      const r = targetVideo.getBoundingClientRect();
      const btnW = 34;
      const rightEdge = Math.min(r.right, window.innerWidth) - btnW - 14;
      const left = Math.max(Math.max(r.left, 0) + 8, rightEdge);
      const visTop = Math.max(r.top, 0);
      const visBottom = Math.min(r.bottom, window.innerHeight);
      const centerY = Math.round(visTop + (visBottom - visTop) / 2);
      btn.style.left = `${Math.round(left)}px`;
      btn.style.top = `${centerY}px`;
      return true;
    }

    function schedulePosition() {
      if (!visible || rafPos !== null) return;
      rafPos = requestAnimationFrame(() => {
        rafPos = null;
        if (visible) updatePosition();
        if (exitVisible) positionExit();
      });
    }

    function scheduleHide(delayMs) {
      clearTimeout(hideTimer);
      hideTimer = setTimeout(() => {
        hideTimer = null;
        if (!hoveringBtn) hideNow();
      }, delayMs);
    }

    function hideNow() {
      clearTimeout(hideTimer);
      hideTimer = null;
      visible = false;
      if (btn) btn.classList.remove('is-visible');
    }

    function showForVideo(v, autoHideMs) {
      if (!isVideoEligibleForOverlay(v)) {
        if (targetVideo === v) hideNow();
        return;
      }
      if (!ensureUi()) return;
      targetVideo = v;
      if (!updatePosition()) return;
      visible = true;
      btn.classList.add('is-visible');
      if (!hoveringBtn) {
        scheduleHide(autoHideMs);
      }
    }

    function collectVideosFast(event) {
      const videos = [];
      const seen = new Set();
      // 1. O(depth) check via composedPath() — pierces open ShadowRoots without scanning the DOM.
      if (event && typeof event.composedPath === 'function') {
        try {
          for (const node of event.composedPath()) {
            if (node && node.tagName === 'VIDEO' && node.isConnected && !seen.has(node)) {
              seen.add(node);
              videos.push(node);
            }
          }
        } catch {}
      }
      // 2. Previously observed/playing media elements (O(1) when page has no media).
      for (const el of trackedMedia) {
        if (el && el.tagName === 'VIDEO' && el.isConnected && !seen.has(el)) {
          seen.add(el);
          videos.push(el);
        }
      }
      // 3. Live O(1) tag collection — avoids full DOM/shadow traversal on non-video pages.
      try {
        const liveVids = document.getElementsByTagName('video');
        for (let i = 0; i < liveVids.length; i += 1) {
          const v = liveVids[i];
          if (v && !seen.has(v)) {
            seen.add(v);
            videos.push(v);
          }
        }
      } catch {}
      return videos;
    }

    function findVideoAtPoint(event, x, y) {
      const videos = collectVideosFast(event);
      if (videos.length === 0) return null;
      let best = null;
      let bestScore = -1;
      for (const v of videos) {
        if (!isVideoEligibleForOverlay(v)) continue;
        const r = v.getBoundingClientRect();
        if (x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) {
          let score = 0;
          if (!v.paused && !v.ended) score += 100;
          score += Math.min(r.width * r.height, 2000000) / 100000;
          if (score > bestScore) {
            bestScore = score;
            best = v;
          }
        }
      }
      return best;
    }

    let lastMoveCheck = 0;
    const handlePointerMove = (e) => {
      if (hoveringBtn) return;
      const now = performance.now();
      if (now - lastMoveCheck < 120) return;
      lastMoveCheck = now;
      if (isElementFullscreenNow()) {
        if (visible) hideNow();
        return;
      }
      const hovered = findVideoAtPoint(e, e.clientX, e.clientY);
      if (hovered) {
        showForVideo(hovered, 2200);
      } else if (visible) {
        scheduleHide(140);
      }
    };
    window.addEventListener('pointermove', handlePointerMove, { passive: true, capture: true });

    document.addEventListener('mouseleave', () => {
      if (!hoveringBtn && visible) scheduleHide(120);
    });
    window.addEventListener('scroll', schedulePosition, { passive: true, capture: true });
    window.addEventListener('resize', schedulePosition, { passive: true });

    return {
      onPlay(v) {
        if (!v || !isVideoEligibleForOverlay(v)) return;
        const srcKey = `${location.href}|${v.currentSrc || v.src || ''}`;
        if (shownFirstPlaySrc.get(v) !== srcKey) {
          shownFirstPlaySrc.set(v, srcKey);
          showForVideo(v, 2600);
        }
      },
      refresh() {
        if (isElementFullscreenNow()) {
          hideNow();
          hideExitNow();
          return;
        }
        if (visible && targetVideo) {
          updatePosition();
        }
        syncExit();
      },
      syncExit,
    };
  })();

  function onVideoPlaybackStarted(v) {
    try { pipOverlay.onPlay(v); } catch {}
  }
  function refreshFloatingPipButton() {
    try { pipOverlay.refresh(); } catch {}
  }
  function refreshPipExitButton() {
    try { pipOverlay.syncExit(); } catch {}
  }

  let lastElementFullscreen = false;
  function isElementFullscreenNowDeep() {
    try {
      if (document.fullscreenElement || document.webkitFullscreenElement) return true;
      const vids = document.getElementsByTagName('video');
      for (let i = 0; i < vids.length; i += 1) {
        const v = vids[i];
        if (!v) continue;
        if (v.webkitDisplayingFullscreen || v.webkitPresentationMode === 'fullscreen') return true;
      }
    } catch {}
    return false;
  }
  function reportElementFullscreen() {
    const active = isElementFullscreenNowDeep();
    refreshFloatingPipButton();
    if (active === lastElementFullscreen) return;
    lastElementFullscreen = active;
    void sendToRust({ type: 'TAB_ELEMENT_FULLSCREEN', active }).catch(() => {});
  }
  document.addEventListener('fullscreenchange', reportElementFullscreen, true);
  document.addEventListener('webkitfullscreenchange', reportElementFullscreen, true);
  document.addEventListener('webkitbeginfullscreen', reportElementFullscreen, true);
  document.addEventListener('webkitendfullscreen', reportElementFullscreen, true);

  // ── Live SPA Navigation, Favicon & Title Reporter ──
  function extractPageFavicon() {
    try {
      let bestUrl = '';
      let bestScore = -1;
      const links = document.querySelectorAll('link[rel]');
      for (const link of links) {
        const rel = String(link.getAttribute('rel') || '').toLowerCase().trim();
        if (!rel) continue;
        const tokens = rel.split(/\s+/);
        const isIcon = tokens.includes('icon');
        const isApple = tokens.includes('apple-touch-icon') || tokens.includes('apple-touch-icon-precomposed');
        if (!isIcon && !isApple) continue;
        const rawHref = String(link.getAttribute('href') || '').trim();
        if (!rawHref) continue;
        let resolved = '';
        try {
          resolved = new URL(rawHref, document.baseURI).href;
        } catch {
          continue;
        }
        if (
          resolved.length > 32768 ||
          (!resolved.startsWith('https://') && !resolved.startsWith('http://') && !resolved.startsWith('data:image/'))
        ) {
          continue;
        }
        let score = isIcon ? 100 : 40;
        const typeAttr = String(link.getAttribute('type') || '').toLowerCase();
        if (typeAttr.includes('svg') || /\.svg(?:\?|$)/i.test(resolved)) {
          score += 25;
        }
        const sizes = String(link.getAttribute('sizes') || '').toLowerCase();
        if (sizes === 'any') {
          score += 22;
        } else {
          const m = sizes.match(/(\d+)\s*x\s*(\d+)/);
          if (m) {
            const px = Number(m[1]) || 0;
            if (px >= 24 && px <= 96) score += 20;
            else if (px >= 16 && px < 24) score += 14;
            else if (px > 96) score += 10;
          }
        }
        if (score > bestScore) {
          bestScore = score;
          bestUrl = resolved;
        }
      }
      if (bestUrl) return bestUrl;
      if (location.protocol === 'https:' || location.protocol === 'http:') {
        return location.origin + '/favicon.ico';
      }
    } catch {}
    return '';
  }

  let lastReportedSig = '';
  let lastFaviconHref = '';
  let cachedFavicon = '';
  let navTimer = null;
  function reportNavigation(forceHidden, refreshFavicon) {
    if (document.hidden && !forceHidden) return;
    const url = location.href;
    const title = String(document.title || '').trim();
    if (refreshFavicon || url !== lastFaviconHref || !cachedFavicon) {
      lastFaviconHref = url;
      cachedFavicon = extractPageFavicon();
    }
    const favicon = cachedFavicon;
    const sig = url + '|' + title + '|' + favicon;
    if (sig === lastReportedSig) return;
    lastReportedSig = sig;
    void sendToRust({ type: 'PAGE_NAVIGATED', url, title, favicon }).then((res) => {
      if (res && typeof res.muted === 'boolean' && res.muted !== tabMuted) {
        setTabMuted(res.muted);
      }
    });
  }
  function scheduleNavReport(forceHidden, refreshFavicon) {
    clearTimeout(navTimer);
    navTimer = setTimeout(() => reportNavigation(Boolean(forceHidden), Boolean(refreshFavicon)), 140);
  }

  for (const fnName of ['pushState', 'replaceState']) {
    const orig = history[fnName];
    if (typeof orig === 'function') {
      history[fnName] = function() {
        const res = orig.apply(this, arguments);
        scheduleNavReport(false, false);
        return res;
      };
    }
  }
  window.addEventListener('popstate', () => scheduleNavReport(false, false));
  window.addEventListener('hashchange', () => scheduleNavReport(false, false));
  window.addEventListener('DOMContentLoaded', () => {
    scheduleNavReport(true, true);
    scheduleAudioReport(true);
    try {
      const titleEl = document.querySelector('title');
      if (titleEl) {
        new MutationObserver(() => scheduleNavReport(false, false))
          .observe(titleEl, { childList: true, characterData: true, subtree: true });
      }
    } catch {}
  });
  window.addEventListener('load', () => { scheduleNavReport(true, true); reportAudioState(false, true); });
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden) scheduleNavReport(false, false);
  });
  setInterval(() => {
    if (!document.hidden) reportNavigation(false, false);
    if (trackedMedia.size > 0) reportAudioState(false, false);
    reportElementFullscreen();
    refreshPipExitButton();
  }, 3000);

  // ── macOS Keychain Password Manager & Autofill (Shadow DOM, Trusted Types Safe) ──
  function installPasswordManager() {
    if (location.protocol !== 'https:' && location.protocol !== 'http:') return;
    const host = String(location.hostname || '').trim().toLowerCase();
    if (!host) return;

    const nativeInputValueSetter = (() => {
      try {
        return Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set || null;
      } catch {
        return null;
      }
    })();

    function setInputValueCompat(input, val) {
      if (!input) return;
      try {
        if (nativeInputValueSetter) {
          nativeInputValueSetter.call(input, val);
        } else {
          input.value = val;
        }
        input.dispatchEvent(new Event('input', { bubbles: true, composed: true }));
        input.dispatchEvent(new Event('change', { bubbles: true, composed: true }));
      } catch {}
    }

    function isVisibleInput(el) {
      if (!el || el.disabled || el.readOnly || el.type === 'hidden') return false;
      try {
        const rect = el.getBoundingClientRect();
        if (rect.width < 12 || rect.height < 12) return false;
        const cs = getComputedStyle(el);
        return cs.display !== 'none' && cs.visibility !== 'hidden' && cs.opacity !== '0';
      } catch {
        return false;
      }
    }

    function isUsernameCandidate(el) {
      if (!(el instanceof HTMLInputElement)) return false;
      const t = (el.type || 'text').toLowerCase();
      if (!['text', 'email', 'tel'].includes(t)) return false;
      if (!isVisibleInput(el)) return false;
      const hint = `${el.autocomplete || ''} ${el.name || ''} ${el.id || ''} ${el.placeholder || ''}`.toLowerCase();
      if (/search|otp|code|captcha|phone|zip|postal|city|country|first|last|coupon|promo/.test(hint)) {
        return false;
      }
      return true;
    }

    function findUsernameForPassword(pwInput) {
      const scope = pwInput.form || pwInput.closest('section, main, article, div') || document;
      const inputs = [...scope.querySelectorAll('input')];
      const pwIdx = inputs.indexOf(pwInput);
      const searchList = pwIdx > 0 ? inputs.slice(0, pwIdx).reverse() : inputs;
      for (const inp of searchList) {
        if (isUsernameCandidate(inp)) return inp;
      }
      if (scope !== document) {
        const allInputs = [...document.querySelectorAll('input')];
        const idx = allInputs.indexOf(pwInput);
        if (idx > 0) {
          for (let i = idx - 1; i >= Math.max(0, idx - 8); i--) {
            if (isUsernameCandidate(allInputs[i])) return allInputs[i];
          }
        }
      }
      return null;
    }

    function findPasswordForUsername(userInput) {
      const scope = userInput.form || userInput.closest('section, main, article, div') || document;
      const pw = scope.querySelector('input[type="password"]');
      return pw && isVisibleInput(pw) ? pw : null;
    }

    let cachedCreds = null;
    let queryInFlight = null;
    async function fetchSavedCredentials(force = false) {
      if (!force && Array.isArray(cachedCreds)) return cachedCreds;
      if (queryInFlight) return queryInFlight;
      queryInFlight = sendToRust({ type: 'PASSWORD_QUERY' })
        .then((res) => {
          queryInFlight = null;
          if (res && res.ok && Array.isArray(res.credentials)) {
            cachedCreds = res.credentials;
            return cachedCreds;
          }
          cachedCreds = [];
          return [];
        })
        .catch(() => {
          queryInFlight = null;
          return [];
        });
      return queryInFlight;
    }

    // Floating Autofill Dropdown (Shadow DOM)
    let dropdownHost = null;
    let dropdownAnchor = null;

    function hideAutofillDropdown() {
      if (dropdownHost) {
        dropdownHost.remove();
        dropdownHost = null;
      }
      dropdownAnchor = null;
    }

    function showAutofillDropdown(anchorInput, userInput, pwInput, creds) {
      hideAutofillDropdown();
      if (!anchorInput || !creds || creds.length === 0) return;
      const rect = anchorInput.getBoundingClientRect();
      if (rect.width < 20 || rect.height < 10) return;

      dropdownAnchor = anchorInput;
      const hostEl = document.createElement('div');
      hostEl.setAttribute('data-wb-pw-dropdown', '1');
      hostEl.style.cssText = 'position:fixed;z-index:2147483646;pointer-events:auto;';
      const top = Math.min(window.innerHeight - 160, Math.round(rect.bottom + 4));
      const left = Math.max(8, Math.min(window.innerWidth - 268, Math.round(rect.left)));
      hostEl.style.top = `${Math.max(8, top)}px`;
      hostEl.style.left = `${left}px`;
      hostEl.style.minWidth = `${Math.max(220, Math.min(320, Math.round(rect.width)))}px`;

      const shadow = hostEl.attachShadow({ mode: 'closed' });
      const style = document.createElement('style');
      style.textContent = [
        ':host{font-family:-apple-system,BlinkMacSystemFont,"SF Pro Text",system-ui,sans-serif;}',
        '.box{background:rgba(19,22,31,0.96);color:#f3f5f9;border:1px solid rgba(255,255,255,0.16);border-radius:9px;padding:5px;box-shadow:0 12px 30px rgba(0,0,0,0.48);backdrop-filter:blur(14px);-webkit-backdrop-filter:blur(14px);}',
        '.hdr{font-size:10px;font-weight:700;letter-spacing:0.06em;text-transform:uppercase;color:rgba(255,255,255,0.48);padding:4px 8px 5px;}',
        '.item{appearance:none;width:100%;border:none;background:transparent;color:#f3f5f9;border-radius:6px;padding:7px 8px;text-align:left;cursor:pointer;display:flex;flex-direction:column;gap:1px;}',
        '.item:hover{background:rgba(96,165,250,0.2);}',
        '.user{font-size:12.5px;font-weight:600;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;}',
        '.sub{font-size:10.5px;color:rgba(255,255,255,0.55);}',
      ].join('');

      const box = document.createElement('div');
      box.className = 'box';
      const hdr = document.createElement('div');
      hdr.className = 'hdr';
      hdr.textContent = `Keychain Passwords · ${host}`;
      box.appendChild(hdr);

      for (const cred of creds.slice(0, 5)) {
        const item = document.createElement('button');
        item.type = 'button';
        item.className = 'item';
        const uEl = document.createElement('span');
        uEl.className = 'user';
        uEl.textContent = cred.username || '(No username)';
        const sEl = document.createElement('span');
        sEl.className = 'sub';
        sEl.textContent = 'Autofill from macOS Keychain';
        item.append(uEl, sEl);
        item.addEventListener('mousedown', (ev) => {
          ev.preventDefault();
          ev.stopPropagation();
          if (userInput && cred.username) setInputValueCompat(userInput, cred.username);
          if (pwInput && cred.password) setInputValueCompat(pwInput, cred.password);
          hideAutofillDropdown();
        });
        box.appendChild(item);
      }

      shadow.append(style, box);
      (document.body || document.documentElement).appendChild(hostEl);
      dropdownHost = hostEl;
    }

    document.addEventListener('focusin', (e) => {
      const target = e.target;
      if (!(target instanceof HTMLInputElement)) return;
      const isPw = target.type === 'password';
      const pwInput = isPw ? target : (isUsernameCandidate(target) ? findPasswordForUsername(target) : null);
      if (!pwInput) return;
      const userInput = isPw ? findUsernameForPassword(pwInput) : target;
      void fetchSavedCredentials(false).then((creds) => {
        if (!creds || creds.length === 0) return;
        if (document.activeElement !== target) return;
        showAutofillDropdown(target, userInput, pwInput, creds);
      });
    }, true);

    document.addEventListener('mousedown', (e) => {
      if (!dropdownHost) return;
      if (e.target === dropdownAnchor || dropdownHost.contains(e.target)) return;
      hideAutofillDropdown();
    }, true);
    window.addEventListener('scroll', hideAutofillDropdown, { passive: true, capture: true });
    window.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && dropdownHost) hideAutofillDropdown();
    }, true);

    // Save Password Prompt Banner (Shadow DOM)
    let saveBannerHost = null;
    let saveBannerTimer = null;

    function dismissSaveBanner() {
      clearTimeout(saveBannerTimer);
      saveBannerTimer = null;
      if (saveBannerHost) {
        saveBannerHost.remove();
        saveBannerHost = null;
      }
    }

    function showSavePasswordBanner(username, password) {
      dismissSaveBanner();
      if (!password) return;
      const hostEl = document.createElement('div');
      hostEl.setAttribute('data-wb-pw-save', '1');
      hostEl.style.cssText = 'position:fixed;top:14px;right:14px;z-index:2147483647;pointer-events:auto;';
      const shadow = hostEl.attachShadow({ mode: 'closed' });
      const style = document.createElement('style');
      style.textContent = [
        ':host{font-family:-apple-system,BlinkMacSystemFont,"SF Pro Text",system-ui,sans-serif;}',
        '.card{width:300px;background:rgba(19,22,31,0.96);color:#f3f5f9;border:1px solid rgba(255,255,255,0.16);border-radius:11px;padding:12px 14px;box-shadow:0 14px 34px rgba(0,0,0,0.52);backdrop-filter:blur(16px);-webkit-backdrop-filter:blur(16px);display:flex;flex-direction:column;gap:8px;}',
        '.title{font-size:13px;font-weight:650;color:#ffffff;}',
        '.meta{font-size:11.5px;color:rgba(255,255,255,0.68);overflow:hidden;text-overflow:ellipsis;white-space:nowrap;}',
        '.input{width:100%;box-sizing:border-box;height:28px;padding:0 8px;border-radius:6px;border:1px solid rgba(255,255,255,0.16);background:rgba(255,255,255,0.06);color:#ffffff;font:inherit;font-size:12px;outline:none;}',
        '.input:focus{border-color:rgba(96,165,250,0.65);}',
        '.actions{display:flex;justify-content:flex-end;gap:6px;margin-top:2px;}',
        '.btn{appearance:none;border-radius:6px;padding:5px 11px;font:inherit;font-size:12px;font-weight:550;cursor:pointer;border:1px solid rgba(255,255,255,0.15);background:rgba(255,255,255,0.07);color:#e5e7eb;}',
        '.btn:hover{background:rgba(255,255,255,0.14);}',
        '.btn.primary{background:#2563eb;border-color:#3b82f6;color:#ffffff;}',
        '.btn.primary:hover{background:#1d4ed8;}',
      ].join('');

      const card = document.createElement('div');
      card.className = 'card';
      const title = document.createElement('div');
      title.className = 'title';
      title.textContent = `Save password for ${host}?`;
      const meta = document.createElement('div');
      meta.className = 'meta';
      meta.textContent = 'Stored securely in macOS Keychain';

      const userField = document.createElement('input');
      userField.type = 'text';
      userField.className = 'input';
      userField.value = username || '';
      userField.placeholder = 'Username or email';

      const actions = document.createElement('div');
      actions.className = 'actions';
      const cancelBtn = document.createElement('button');
      cancelBtn.type = 'button';
      cancelBtn.className = 'btn';
      cancelBtn.textContent = 'Not Now';
      const saveBtn = document.createElement('button');
      saveBtn.type = 'button';
      saveBtn.className = 'btn primary';
      saveBtn.textContent = 'Save';

      cancelBtn.addEventListener('click', dismissSaveBanner);
      saveBtn.addEventListener('click', () => {
        const finalUser = userField.value.trim();
        if (!finalUser) {
          userField.focus();
          return;
        }
        saveBtn.disabled = true;
        saveBtn.textContent = 'Saving…';
        void sendToRust({
          type: 'PASSWORD_SAVE',
          username: finalUser,
          password,
        }).then((res) => {
          if (res && res.ok) {
            cachedCreds = null;
          }
          dismissSaveBanner();
        });
      });

      actions.append(cancelBtn, saveBtn);
      card.append(title, meta, userField, actions);
      shadow.append(style, card);
      (document.body || document.documentElement).appendChild(hostEl);
      saveBannerHost = hostEl;
      saveBannerTimer = setTimeout(dismissSaveBanner, 25000);
    }

    function maybePromptSaveFromPasswordInput(pwInput) {
      if (!pwInput || !pwInput.value) return;
      const password = pwInput.value;
      const userInput = findUsernameForPassword(pwInput);
      const username = (userInput?.value || '').trim();
      if (!username || !password) return;
      void fetchSavedCredentials(false).then((creds) => {
        const alreadySaved = (creds || []).some(
          (c) => c.username === username && c.password === password
        );
        if (!alreadySaved) {
          showSavePasswordBanner(username, password);
        }
      });
    }

    document.addEventListener('submit', (e) => {
      const form = e.target;
      if (!(form instanceof HTMLFormElement)) return;
      const pw = form.querySelector('input[type="password"]');
      if (pw && pw.value) {
        maybePromptSaveFromPasswordInput(pw);
      }
    }, true);

    document.addEventListener('keydown', (e) => {
      if (e.key !== 'Enter') return;
      const target = e.target;
      if (target instanceof HTMLInputElement && target.type === 'password' && target.value) {
        maybePromptSaveFromPasswordInput(target);
      }
    }, true);
  }

  function onDomReady() {
    reportNavigation(true, true);
    try { installStoreExtensionHelper(); } catch {}
    try { installPasswordManager(); } catch {}
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', onDomReady, { once: true });
  } else {
    onDomReady();
  }
})();