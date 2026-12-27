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
            performance.setResourceTimingBufferSize(120);
          }
          let resBufferedCount = 0;
          const resObs = new PerformanceObserver((list) => {
            try {
              const entries = list.getEntries();
              for (let i = 0; i < entries.length; i++) {
                const e = entries[i];
                netState.resReqs += 1;
                const b = Number(e.transferSize || e.encodedBodySize || 0);
                if (b > 0) netState.resBytes += b;
              }
              resBufferedCount += entries.length;
              if (resBufferedCount >= 80 && typeof performance !== 'undefined' && typeof performance.clearResourceTimings === 'function') {
                resBufferedCount = 0;
                performance.clearResourceTimings();
              }
            } catch {}
          });
          resObs.observe({ type: 'resource', buffered: true });
          netState.observerActive = true;
          if (typeof performance !== 'undefined' && typeof performance.addEventListener === 'function') {
            performance.addEventListener('resourcetimingbufferfull', () => {
              resBufferedCount = 0;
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

  // ── Lightweight Tab Sleep-Guard Activity Tracker (calls, uploads, unsaved forms) ──
  // Used by Performance Monitor & tab sleeping to avoid unloading active calls,
  // in-flight uploads, or unsaved user form edits.
  const ACT_SYM = Symbol.for('__wb_tab_activity_v1');
  try {
    if (!globalThis[ACT_SYM]) {
      const liveTracks = new Set();
      const activePcs = new Set();
      const actState = {
        activeUploads: 0,
        unsavedForm: false,
        get liveTracks() {
          for (const t of Array.from(liveTracks)) {
            if (!t || t.readyState === 'ended') liveTracks.delete(t);
          }
          return liveTracks.size;
        },
        isOnCall() {
          for (const t of Array.from(liveTracks)) {
            if (!t || t.readyState === 'ended') liveTracks.delete(t);
          }
          if (liveTracks.size > 0) return true;
          for (const pc of Array.from(activePcs)) {
            const st = pc && (pc.connectionState || pc.iceConnectionState);
            if (!pc || st === 'closed' || st === 'failed') {
              activePcs.delete(pc);
            } else if (st === 'connected' || st === 'connecting' || st === 'completed') {
              return true;
            }
          }
          return false;
        },
      };
      globalThis[ACT_SYM] = actState;

      const trackStream = (stream) => {
        try {
          if (!stream || typeof stream.getTracks !== 'function') return;
          for (const tr of stream.getTracks()) {
            if (!tr || tr.readyState === 'ended') continue;
            liveTracks.add(tr);
            tr.addEventListener('ended', () => liveTracks.delete(tr), { once: true });
          }
        } catch {}
      };
      if (navigator.mediaDevices) {
        for (const fnName of ['getUserMedia', 'getDisplayMedia']) {
          if (typeof navigator.mediaDevices[fnName] === 'function') {
            const origFn = navigator.mediaDevices[fnName].bind(navigator.mediaDevices);
            try {
              Object.defineProperty(navigator.mediaDevices, fnName, {
                value(...args) {
                  return Promise.resolve(origFn(...args)).then((stream) => {
                    trackStream(stream);
                    return stream;
                  });
                },
                configurable: true,
                writable: true,
              });
            } catch {}
          }
        }
      }
      if (typeof window.RTCPeerConnection === 'function') {
        const OrigRTC = window.RTCPeerConnection;
        try {
          const WrappedRTC = function (...args) {
            const pc = new OrigRTC(...args);
            activePcs.add(pc);
            try {
              pc.addEventListener('connectionstatechange', () => {
                if (pc.connectionState === 'closed' || pc.connectionState === 'failed') {
                  activePcs.delete(pc);
                }
              });
            } catch {}
            return pc;
          };
          WrappedRTC.prototype = OrigRTC.prototype;
          Object.setPrototypeOf(WrappedRTC, OrigRTC);
          window.RTCPeerConnection = WrappedRTC;
        } catch {}
      }

      const hasUploadBody = (body) => {
        if (body == null) return false;
        if (typeof body === 'string') return body.length > 0;
        if (typeof FormData !== 'undefined' && body instanceof FormData) return true;
        if (typeof Blob !== 'undefined' && body instanceof Blob) return body.size > 0;
        if (typeof ArrayBuffer !== 'undefined' && (body instanceof ArrayBuffer || ArrayBuffer.isView(body))) {
          return body.byteLength > 0;
        }
        return true;
      };
      if (typeof XMLHttpRequest === 'function' && XMLHttpRequest.prototype) {
        const origSend = XMLHttpRequest.prototype.send;
        XMLHttpRequest.prototype.send = function (body) {
          if (hasUploadBody(body)) {
            actState.activeUploads += 1;
            let done = false;
            const finish = () => {
              if (done) return;
              done = true;
              actState.activeUploads = Math.max(0, actState.activeUploads - 1);
            };
            try {
              this.addEventListener('loadend', finish, { once: true });
              this.addEventListener('abort', finish, { once: true });
              this.addEventListener('error', finish, { once: true });
            } catch {
              finish();
            }
          }
          return origSend.apply(this, arguments);
        };
      }
      if (typeof window.fetch === 'function') {
        const origFetch = window.fetch.bind(window);
        window.fetch = function (input, init) {
          const method = String(
            (init && init.method) || (input && typeof input === 'object' && input.method) || 'GET'
          ).toUpperCase();
          const isUpload =
            (method === 'POST' || method === 'PUT' || method === 'PATCH') &&
            hasUploadBody(init && init.body);
          if (!isUpload) return origFetch(input, init);
          actState.activeUploads += 1;
          let done = false;
          const finish = () => {
            if (done) return;
            done = true;
            actState.activeUploads = Math.max(0, actState.activeUploads - 1);
          };
          try {
            return Promise.resolve(origFetch(input, init)).finally(finish);
          } catch (err) {
            finish();
            throw err;
          }
        };
      }

      const isTrackableField = (el) => {
        if (!el || el.nodeType !== 1) return false;
        if (el.isContentEditable) return true;
        const tag = String(el.tagName || '').toUpperCase();
        if (tag === 'TEXTAREA' || tag === 'SELECT') return true;
        if (tag === 'INPUT') {
          const type = String(el.type || 'text').toLowerCase();
          return !['search', 'button', 'submit', 'reset', 'image', 'hidden'].includes(type);
        }
        return false;
      };
      document.addEventListener(
        'input',
        (e) => {
          if (e && e.isTrusted && isTrackableField(e.target)) {
            actState.unsavedForm = true;
          }
        },
        true
      );
      document.addEventListener(
        'change',
        (e) => {
          if (e && e.isTrusted && isTrackableField(e.target)) {
            actState.unsavedForm = true;
          }
        },
        true
      );
      document.addEventListener(
        'submit',
        () => {
          actState.unsavedForm = false;
        },
        true
      );
      document.addEventListener(
        'reset',
        () => {
          actState.unsavedForm = false;
        },
        true
      );
    }
  } catch {}

  // ── Site Permissions (live per-origin + global policy; OS TCC handled in native layer) ──
  const deniedGeoErr = () => ({
    code: 1,
    PERMISSION_DENIED: 1,
    POSITION_UNAVAILABLE: 2,
    TIMEOUT: 3,
    message: 'User denied Geolocation',
  });

  const permStatusListeners = new Map();
  let liveNotifPerm = DENY_NOTIFICATIONS ? 'denied' : 'default';

  const notifyPermissionStatusWatchers = (permName, nextState) => {
    const key = String(permName || '').toLowerCase();
    if (key === 'notifications') {
      liveNotifPerm = nextState === 'granted' ? 'granted' : (nextState === 'denied' ? 'denied' : 'default');
    }
    const set = permStatusListeners.get(key);
    if (!set) return;
    for (const st of set) {
      if (st.state !== nextState) {
        st.state = nextState;
        const ev = typeof Event === 'function' ? new Event('change') : { type: 'change' };
        try { if (typeof st.onchange === 'function') st.onchange(ev); } catch {}
        for (const fn of Array.from(st.__listeners)) {
          try { fn.call(st, ev); } catch {}
        }
      }
    }
  };
  try {
    globalThis[Symbol.for('__wb_sync_site_perm')] = notifyPermissionStatusWatchers;
  } catch {}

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
      if (origGetPos && origWatchPos) {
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
      const OrigNotification = window.Notification;
      const origReqNotif = typeof OrigNotification.requestPermission === 'function'
        ? OrigNotification.requestPermission.bind(OrigNotification)
        : null;

      // Sync initial Notification.permission live from Rust so per-site Allow overrides global Deny.
      void sendToRust({ type: 'QUERY_SITE_PERMISSION', permission: 'notifications' })
        .then(r => {
          const st = r?.state;
          if (st === 'granted' || st === 'denied' || st === 'prompt') {
            notifyPermissionStatusWatchers('notifications', st);
          }
        })
        .catch(() => {});

      const WrappedNotification = function (title, options) {
        const opts = options && typeof options === 'object' ? options : {};
        if (liveNotifPerm === 'granted') {
          void sendToRust({
            type: 'SHOW_SITE_NOTIFICATION',
            title: String(title ?? ''),
            body: String(opts.body ?? ''),
            tag: opts.tag != null ? String(opts.tag) : undefined,
          }).catch(() => {});
        }
        try {
          return new OrigNotification(title, options);
        } catch {
          const fallback = {
            title: String(title ?? ''),
            body: String(opts.body ?? ''),
            tag: opts.tag != null ? String(opts.tag) : '',
            onclick: null,
            onclose: null,
            onerror: null,
            onshow: null,
            close() {},
            addEventListener() {},
            removeEventListener() {},
          };
          if (liveNotifPerm === 'granted') {
            queueMicrotask(() => {
              try { if (typeof fallback.onshow === 'function') fallback.onshow({ type: 'show' }); } catch {}
            });
          } else {
            queueMicrotask(() => {
              try { if (typeof fallback.onerror === 'function') fallback.onerror({ type: 'error' }); } catch {}
            });
          }
          return fallback;
        }
      };
      WrappedNotification.prototype = OrigNotification.prototype;
      try { Object.setPrototypeOf(WrappedNotification, OrigNotification); } catch {}
      Object.defineProperty(WrappedNotification, 'permission', {
        get() { return liveNotifPerm; },
        configurable: true,
      });
      Object.defineProperty(WrappedNotification, 'requestPermission', {
        value(cb) {
          const p = sendToRust({ type: 'REQUEST_SITE_PERMISSION', permission: 'notifications', origin: location.origin })
            .then(r => {
              const allowed = Boolean(r?.allowed);
              const res = allowed ? 'granted' : 'denied';
              notifyPermissionStatusWatchers('notifications', res);
              if (allowed && origReqNotif) {
                try { void Promise.resolve(origReqNotif()).catch(() => {}); } catch {}
              }
              return res;
            })
            .catch(() => 'denied');
          if (typeof cb === 'function') {
            void p.then(res => cb(res));
          }
          return p;
        },
        configurable: true,
      });
      try {
        Object.defineProperty(window, 'Notification', {
          value: WrappedNotification,
          configurable: true,
          writable: true,
        });
      } catch {
        window.Notification = WrappedNotification;
      }
    }
  } catch {}

  // Camera & microphone capture go directly to WebKit's WKUIDelegate
  // (webView:requestMediaCapturePermissionForOrigin:...) so per-site Allow/Block
  // rules, global Ask/Deny settings, iframes, and macOS AVCaptureDevice TCC are
  // always enforced live without stale JS pre-blocking.

  try {
    if (navigator.permissions && typeof navigator.permissions.query === 'function') {
      const origQuery = navigator.permissions.query.bind(navigator.permissions);
      const MANAGED_PERMS = new Set(['camera', 'microphone', 'geolocation', 'notifications']);
      Object.defineProperty(navigator.permissions, 'query', {
        value(desc) {
          const name = String(desc?.name || '').toLowerCase();
          if (MANAGED_PERMS.has(name)) {
            return sendToRust({ type: 'QUERY_SITE_PERMISSION', permission: name })
              .then(r => {
                const rawState = r?.state;
                const state = (rawState === 'granted' || rawState === 'prompt' || rawState === 'denied')
                  ? rawState
                  : 'denied';
                if (name === 'notifications') {
                  notifyPermissionStatusWatchers('notifications', state);
                }
                const listeners = new Set();
                const statusObj = {
                  name,
                  state,
                  onchange: null,
                  __listeners: listeners,
                  addEventListener(type, fn) {
                    if (type === 'change' && typeof fn === 'function') listeners.add(fn);
                  },
                  removeEventListener(type, fn) {
                    if (type === 'change') listeners.delete(fn);
                  },
                  dispatchEvent() { return false; },
                };
                let bucket = permStatusListeners.get(name);
                if (!bucket) {
                  bucket = new Set();
                  permStatusListeners.set(name, bucket);
                }
                bucket.add(statusObj);
                return statusObj;
              })
              .catch(() => ({
                name,
                state: 'denied',
                onchange: null,
                addEventListener() {},
                removeEventListener() {},
                dispatchEvent() { return false; },
              }));
          }
          return origQuery(desc);
        },
        configurable: true,
      });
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

  // Report pane click/focus so clicking an inactive Split View pane immediately
  // moves active toolbar controls and border highlight to that pane.
  window.addEventListener('pointerdown', () => {
    void sendToRust({ type: 'PANE_FOCUS' });
  }, { capture: true, passive: true });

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

  // ── Ad-Overlay Click-Hijack Protection over Video Players ──
  function registrableHost(hostname) {
    const clean = String(hostname || '').trim().replace(/\.+$/, '').toLowerCase();
    const parts = clean.split('.').filter(Boolean);
    if (parts.length <= 2) return clean;
    const last = parts[parts.length - 1];
    const secondLast = parts[parts.length - 2];
    const compound = last.length === 2 && /^(co|com|org|net|gov|edu|ac)$/.test(secondLast);
    return parts.slice(-(compound && parts.length >= 3 ? 3 : 2)).join('.');
  }
  function isCrossSiteHref(href) {
    try {
      const targetHost = new URL(href, location.href).hostname;
      if (!targetHost || !location.hostname) return false;
      return registrableHost(targetHost) !== registrableHost(location.hostname);
    } catch {
      return false;
    }
  }
  function findUnderlyingVideoControl(anchor, clientX, clientY) {
    if (!anchor || !anchor.href || !isCrossSiteHref(anchor.href)) return null;
    const text = (anchor.textContent || '').trim();
    const hasMediaChild = Boolean(anchor.querySelector('img, svg, video, canvas, picture'));
    let isTransparent = false;
    try {
      const cs = window.getComputedStyle(anchor);
      isTransparent =
        parseFloat(cs.opacity || '1') < 0.05 ||
        (!text &&
          !hasMediaChild &&
          (cs.backgroundColor === 'rgba(0, 0, 0, 0)' || cs.backgroundColor === 'transparent'));
    } catch {}
    if (!isTransparent && (text || hasMediaChild)) return null;
    if (typeof document.elementsFromPoint !== 'function') return null;
    const stack = document.elementsFromPoint(clientX, clientY);
    let sawAnchor = false;
    for (const node of stack) {
      if (node === anchor || anchor.contains(node)) {
        sawAnchor = true;
        continue;
      }
      if (!sawAnchor) continue;
      if (
        node.tagName === 'VIDEO' ||
        node.tagName === 'IFRAME' ||
        (typeof node.closest === 'function' &&
          node.closest('video, .video-js, .jwplayer, .plyr, [class*="player"]'))
      ) {
        return node;
      }
    }
    return null;
  }

  // ── Cmd-Click / Middle-Click Background Tab & Ctrl+Tab Cycling ──
  function findAnchorHref(target) {
    const a = target && typeof target.closest === 'function' ? target.closest('a[href]') : null;
    if (!a) return '';
    const href = String(a.href || '').trim();
    return /^https?:\/\//i.test(href) ? href : '';
  }
  document.addEventListener('click', (e) => {
    if (!e.isTrusted || e.button !== 0) return;
    if (!e.metaKey && !e.ctrlKey) {
      const a = e.target && typeof e.target.closest === 'function' ? e.target.closest('a[href]') : null;
      const underlying = a ? findUnderlyingVideoControl(a, e.clientX, e.clientY) : null;
      if (underlying) {
        e.preventDefault();
        e.stopImmediatePropagation();
        a.style.pointerEvents = 'none';
        try {
          underlying.click();
        } catch {}
        return;
      }
    }
    if (e.defaultPrevented || !(e.metaKey || e.ctrlKey)) return;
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
      const cw = el.clientWidth || el.offsetWidth || 0;
      const ch = el.clientHeight || el.offsetHeight || 0;
      if (cw >= 140 && ch >= 80) return true;
      if (cw > 0 && ch > 0) return false;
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
  let audioVolumeThrottleTimer = null;
  function scheduleAudioReport(scanDom, isVolumeChange) {
    if (isVolumeChange) {
      if (audioVolumeThrottleTimer !== null) return;
      audioVolumeThrottleTimer = setTimeout(() => {
        audioVolumeThrottleTimer = null;
        reportAudioState(false, false);
      }, 200);
      return;
    }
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
      if (evt === 'webkitpresentationmodechanged') {
        reportElementFullscreen();
      }
      const target = (e.target instanceof HTMLMediaElement)
        ? e.target
        : ((typeof e.composedPath === 'function' ? e.composedPath()[0] : null) || e.target);
      if (target instanceof HTMLMediaElement) {
        rememberMedia(target);
        scheduleAudioReport(false, evt === 'volumechange');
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
    let targetVideo = null;
    let visible = false;
    let hoveringBtn = false;
    let pointerDragging = false;
    let hideTimer = null;
    let rafPos = null;
    let lastBtnLeft = -1;
    let lastBtnTop = -1;
    const shownFirstPlaySrc = new WeakMap();

    function isElementFullscreenNow() {
      return isElementFullscreenNowDeep();
    }

    function getEligibleVideoRect(v, skipStyleCheck) {
      try {
        if (!v || !v.isConnected) return null;
        if (isElementFullscreenNow() || isVideoInPip(v)) return null;
        if ((v.readyState || 0) < 2 && (v.videoWidth || 0) <= 0) return null;
        const r = v.getBoundingClientRect();
        if (r.width < 240 || r.height < 140) return null;
        if (r.bottom <= 20 || r.top >= window.innerHeight - 20) return null;
        if (r.right <= 20 || r.left >= window.innerWidth - 20) return null;
        if (!skipStyleCheck) {
          const cs = window.getComputedStyle(v);
          if (cs.visibility === 'hidden' || cs.display === 'none' || Number(cs.opacity) <= 0.05) {
            return null;
          }
        }
        return r;
      } catch {
        return null;
      }
    }

    function ensureUi() {
      if (host && host.isConnected && btn) return true;
      const rootEl = document.documentElement;
      if (!rootEl) return false;
      host = document.createElement('div');
      host.setAttribute('data-wb-pip-overlay', '1');
      host.style.cssText =
        'position:fixed !important;left:0 !important;top:0 !important;width:0 !important;height:0 !important;overflow:visible !important;pointer-events:none !important;z-index:2147483647 !important;margin:0 !important;padding:0 !important;border:0 !important;background:transparent !important;';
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
          background: rgba(18, 20, 28, 0.90);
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

      shadow.appendChild(style);
      shadow.appendChild(btn);
      rootEl.appendChild(host);
      return true;
    }

    function updatePosition(precomputedRect) {
      if (!btn || !targetVideo) {
        hideNow();
        return false;
      }
      const r = precomputedRect || getEligibleVideoRect(targetVideo);
      if (!r) {
        hideNow();
        return false;
      }
      const btnW = 34;
      const rightEdge = Math.min(r.right, window.innerWidth) - btnW - 14;
      const left = Math.round(Math.max(Math.max(r.left, 0) + 8, rightEdge));
      const visTop = Math.max(r.top, 0);
      const visBottom = Math.min(r.bottom, window.innerHeight);
      const centerY = Math.round(visTop + (visBottom - visTop) / 2);
      if (left !== lastBtnLeft) {
        lastBtnLeft = left;
        btn.style.left = `${left}px`;
      }
      if (centerY !== lastBtnTop) {
        lastBtnTop = centerY;
        btn.style.top = `${centerY}px`;
      }
      return true;
    }

    function schedulePosition() {
      if (!visible || rafPos !== null) return;
      rafPos = requestAnimationFrame(() => {
        rafPos = null;
        if (visible) updatePosition(null);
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

    function showForVideo(v, autoHideMs, precomputedRect) {
      const r = precomputedRect || getEligibleVideoRect(v);
      if (!r) {
        if (targetVideo === v) hideNow();
        return;
      }
      if (!ensureUi()) return;
      targetVideo = v;
      if (!updatePosition(r)) return;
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
      let bestRect = null;
      let bestScore = -1;
      for (const v of videos) {
        const r = getEligibleVideoRect(v, true);
        if (!r) continue;
        if (x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) {
          // Do not pop in the PiP overlay while interacting with bottom player controls
          // (volume slider, scrub bar, settings, fullscreen).
          const controlBarH = Math.min(72, r.height * 0.22);
          if (y > r.bottom - controlBarH) continue;
          try {
            const cs = window.getComputedStyle(v);
            if (cs.visibility === 'hidden' || cs.display === 'none' || Number(cs.opacity) <= 0.05) {
              continue;
            }
          } catch {}
          let score = 0;
          if (!v.paused && !v.ended) score += 100;
          score += Math.min(r.width * r.height, 2000000) / 100000;
          if (score > bestScore) {
            bestScore = score;
            best = v;
            bestRect = r;
          }
        }
      }
      return best ? { video: best, rect: bestRect } : null;
    }

    window.addEventListener('pointerdown', () => {
      if (!hoveringBtn) {
        pointerDragging = true;
        if (visible) hideNow();
      }
    }, { passive: true, capture: true });
    const endPointerDrag = () => { pointerDragging = false; };
    window.addEventListener('pointerup', endPointerDrag, { passive: true, capture: true });
    window.addEventListener('pointercancel', endPointerDrag, { passive: true, capture: true });
    window.addEventListener('blur', endPointerDrag);

    let lastMoveCheck = 0;
    const handlePointerMove = (e) => {
      if (hoveringBtn || isActivelyScrolling()) return;
      if (pointerDragging || (typeof e.buttons === 'number' && e.buttons !== 0)) {
        if (visible) hideNow();
        return;
      }
      const now = performance.now();
      if (now - lastMoveCheck < 140) return;
      lastMoveCheck = now;
      if (isElementFullscreenNow()) {
        if (visible) hideNow();
        return;
      }
      const hit = findVideoAtPoint(e, e.clientX, e.clientY);
      if (hit) {
        showForVideo(hit.video, 2200, hit.rect);
      } else if (visible) {
        scheduleHide(140);
      }
    };
    window.addEventListener('pointermove', handlePointerMove, { passive: true, capture: true });

    document.addEventListener('mouseleave', () => {
      if (!hoveringBtn && visible) scheduleHide(120);
    });
    scrollListeners.push(() => {
      if (visible && !hoveringBtn) hideNow();
    });
    window.addEventListener('resize', schedulePosition, { passive: true });

    return {
      onPlay(v) {
        const r = v ? getEligibleVideoRect(v) : null;
        if (!r) return;
        const srcKey = `${location.href}|${v.currentSrc || v.src || ''}`;
        if (shownFirstPlaySrc.get(v) !== srcKey) {
          shownFirstPlaySrc.set(v, srcKey);
          showForVideo(v, 2600, r);
        }
      },
      refresh() {
        if (isElementFullscreenNow()) {
          hideNow();
          return;
        }
        if (visible && targetVideo) {
          updatePosition(null);
        }
      },
    };
  })();

  function onVideoPlaybackStarted(v) {
    try { pipOverlay.onPlay(v); } catch {}
  }
  function refreshFloatingPipButton() {
    try { pipOverlay.refresh(); } catch {}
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

  // ── Back-Navigation Trap Detector (same-document hash/popstate bounce loops) ──
  // Catches sites (e.g. Speedometer 3.1 `#summary` -> `#running` -> `#summary`,
  // or SPAs that immediately re-push the current URL inside hashchange/popstate)
  // that trap both Back clicks and two-finger swipe-back gestures.
  let lastPageInteractionAt = 0;
  const markPageInteraction = () => { lastPageInteractionAt = performance.now(); };
  for (const evt of ['pointerdown', 'mousedown', 'keydown', 'touchstart']) {
    window.addEventListener(evt, markPageInteraction, { capture: true, passive: true });
  }
  let lastObservedHref = location.href;
  let pendingBackBounce = null;
  let backTrapReportedAt = 0;

  function checkPendingBackBounce() {
    if (!pendingBackBounce) return;
    const now = performance.now();
    if (now - pendingBackBounce.at > 650) {
      pendingBackBounce = null;
      return;
    }
    if (lastPageInteractionAt >= pendingBackBounce.at - 40) {
      pendingBackBounce = null;
      return;
    }
    if (location.href === pendingBackBounce.fromHref) {
      const trappedUrl = pendingBackBounce.fromHref;
      const viaUrl = pendingBackBounce.viaHref;
      pendingBackBounce = null;
      if (now - backTrapReportedAt < 700) return;
      backTrapReportedAt = now;
      void sendToRust({ type: 'BACK_TRAP_DETECTED', trappedUrl, viaUrl });
    }
  }

  function noteHistoryTraversal(prevHref, nextHref) {
    const now = performance.now();
    if (pendingBackBounce && nextHref === pendingBackBounce.fromHref) {
      checkPendingBackBounce();
      return;
    }
    if (
      pendingBackBounce &&
      pendingBackBounce.fromHref === prevHref &&
      pendingBackBounce.viaHref === nextHref &&
      now - pendingBackBounce.at < 200
    ) {
      return;
    }
    if (prevHref && nextHref && prevHref !== nextHref && (now - lastPageInteractionAt) > 450) {
      pendingBackBounce = { fromHref: prevHref, viaHref: nextHref, at: now };
      setTimeout(checkPendingBackBounce, 80);
      setTimeout(checkPendingBackBounce, 260);
    }
  }

  for (const fnName of ['pushState', 'replaceState']) {
    const orig = history[fnName];
    if (typeof orig === 'function') {
      history[fnName] = function() {
        const res = orig.apply(this, arguments);
        lastObservedHref = location.href;
        checkPendingBackBounce();
        scheduleNavReport(false, false);
        return res;
      };
    }
  }
  window.addEventListener('popstate', () => {
    const prev = lastObservedHref;
    const cur = location.href;
    lastObservedHref = cur;
    noteHistoryTraversal(prev, cur);
    scheduleNavReport(false, false);
  });
  window.addEventListener('hashchange', (e) => {
    const prev = (e && e.oldURL) || lastObservedHref;
    const cur = (e && e.newURL) || location.href;
    lastObservedHref = cur;
    noteHistoryTraversal(prev, cur);
    scheduleNavReport(false, false);
  });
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
    if (document.hidden) {
      if (trackedMedia.size > 0) reportAudioState(false, false);
      return;
    }
    reportNavigation(false, false);
    if (trackedMedia.size > 0) reportAudioState(false, false);
    if (
      trackedMedia.size > 0 ||
      lastElementFullscreen ||
      document.fullscreenElement ||
      document.webkitFullscreenElement
    ) {
      reportElementFullscreen();
    }
  }, 5000);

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

    function isExplicitLoginUsername(el) {
      if (!isUsernameCandidate(el)) return false;
      const t = (el.type || 'text').toLowerCase();
      const ac = (el.autocomplete || '').toLowerCase();
      if (ac.includes('username') || ac.includes('email')) return true;
      if (t === 'email') return true;
      const hint = `${el.name || ''} ${el.id || ''} ${el.placeholder || ''}`.toLowerCase();
      return /\b(user|username|userid|login|email|e-mail|account|identifier|signin)\b/.test(hint);
    }

    const PENDING_USER_KEY = '__wb_pw_last_user_v1';
    const PENDING_SAVE_KEY = '__wb_pw_pending_save_v1';

    function rememberTypedUsername(val) {
      const clean = String(val || '').trim();
      if (!clean || clean.length > 256) return;
      try {
        sessionStorage.setItem(PENDING_USER_KEY, JSON.stringify({ u: clean, ts: Date.now() }));
      } catch {}
    }

    function recallTypedUsername() {
      try {
        const raw = sessionStorage.getItem(PENDING_USER_KEY);
        if (!raw) return '';
        const parsed = JSON.parse(raw);
        if (parsed && typeof parsed.u === 'string' && Date.now() - Number(parsed.ts || 0) < 300000) {
          return parsed.u;
        }
      } catch {}
      return '';
    }

    function stashPendingSave(username, password) {
      if (!password) return;
      try {
        sessionStorage.setItem(
          PENDING_SAVE_KEY,
          JSON.stringify({ h: host, u: username || '', p: password, ts: Date.now() })
        );
      } catch {}
    }

    function clearPendingSave() {
      try { sessionStorage.removeItem(PENDING_SAVE_KEY); } catch {}
    }

    function findPasswordForUsername(userInput) {
      const scope = userInput.form || userInput.closest('section, main, article, div') || document;
      const pw = scope.querySelector('input[type="password"]') || document.querySelector('input[type="password"]');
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

    scrollListeners.push(() => {
      if (dropdownHost) hideAutofillDropdown();
    });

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
        '@media (prefers-color-scheme: light){',
        '.box{background:rgba(255,251,250,0.97);color:#2b2121;border-color:rgba(224,108,117,0.3);box-shadow:0 12px 28px rgba(58,43,43,0.14);}',
        '.hdr{color:rgba(58,43,43,0.55);}',
        '.item{color:#2b2121;}',
        '.item:hover{background:rgba(224,108,117,0.12);}',
        '.sub{color:rgba(58,43,43,0.62);}',
        '}',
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

    function tryShowAutofillForInput(target) {
      if (!(target instanceof HTMLInputElement)) return;
      const isPw = target.type === 'password';
      const pwInput = isPw ? target : (isUsernameCandidate(target) ? findPasswordForUsername(target) : null);
      const isStandaloneUser = !isPw && !pwInput && isExplicitLoginUsername(target);
      if (!pwInput && !isStandaloneUser) return;
      const userInput = isPw ? findUsernameForPassword(pwInput) : target;
      void fetchSavedCredentials(false).then((creds) => {
        if (!creds || creds.length === 0) return;
        if (document.activeElement !== target) return;
        showAutofillDropdown(target, userInput, pwInput, creds);
      });
    }

    document.addEventListener('focusin', (e) => {
      tryShowAutofillForInput(e.target);
    }, true);

    document.addEventListener('click', (e) => {
      if (e.target instanceof HTMLInputElement && document.activeElement === e.target && !dropdownHost) {
        tryShowAutofillForInput(e.target);
      }
    }, true);

    document.addEventListener('input', (e) => {
      const target = e.target;
      if (target instanceof HTMLInputElement && isUsernameCandidate(target) && target.value) {
        rememberTypedUsername(target.value);
      }
    }, true);

    document.addEventListener('mousedown', (e) => {
      if (!dropdownHost) return;
      if (e.target === dropdownAnchor || dropdownHost.contains(e.target)) return;
      hideAutofillDropdown();
    }, true);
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
        '@media (prefers-color-scheme: light){',
        '.card{background:rgba(255,251,250,0.97);color:#2b2121;border-color:rgba(224,108,117,0.32);box-shadow:0 14px 34px rgba(58,43,43,0.16);}',
        '.title{color:#2b2121;}',
        '.meta{color:rgba(58,43,43,0.64);}',
        '.input{background:#ffffff;color:#2b2121;border-color:rgba(210,134,128,0.32);}',
        '.input:focus{border-color:#e06c75;}',
        '.btn{background:rgba(224,108,117,0.08);border-color:rgba(224,108,117,0.22);color:#3a2b2b;}',
        '.btn:hover{background:rgba(224,108,117,0.15);}',
        '.btn.primary{background:#e06c75;border-color:#e06c75;color:#ffffff;}',
        '.btn.primary:hover{background:#cc5a63;}',
        '}',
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

      cancelBtn.addEventListener('click', () => {
        clearPendingSave();
        dismissSaveBanner();
      });
      saveBtn.addEventListener('click', () => {
        const finalUser = userField.value.trim();
        if (!finalUser) {
          userField.focus();
          return;
        }
        saveBtn.disabled = true;
        saveBtn.textContent = 'Saving…';
        clearPendingSave();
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
      saveBannerTimer = setTimeout(() => {
        clearPendingSave();
        dismissSaveBanner();
      }, 25000);
    }

    function maybePromptSaveFromPasswordInput(pwInput) {
      if (!pwInput || !pwInput.value) return;
      const password = pwInput.value;
      const userInput = findUsernameForPassword(pwInput);
      const username = (userInput?.value || '').trim() || recallTypedUsername();
      if (!password) return;
      if (username) rememberTypedUsername(username);
      stashPendingSave(username, password);
      void fetchSavedCredentials(false).then((creds) => {
        const alreadySaved = Boolean(username) && (creds || []).some(
          (c) => c.username === username && c.password === password
        );
        if (alreadySaved) {
          clearPendingSave();
          return;
        }
        showSavePasswordBanner(username, password);
      });
    }

    // Resume a save prompt if the login form navigated immediately after submit
    try {
      const rawPending = sessionStorage.getItem(PENDING_SAVE_KEY);
      if (rawPending) {
        const p = JSON.parse(rawPending);
        if (p && p.p && Date.now() - Number(p.ts || 0) < 15000) {
          clearPendingSave();
          void fetchSavedCredentials(true).then((creds) => {
            const alreadySaved = Boolean(p.u) && (creds || []).some(
              (c) => c.username === p.u && c.password === p.p
            );
            if (!alreadySaved) {
              showSavePasswordBanner(p.u || '', p.p);
            }
          });
        } else {
          clearPendingSave();
        }
      }
    } catch {}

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

    document.addEventListener('click', (e) => {
      const btn = e.target && typeof e.target.closest === 'function'
        ? e.target.closest('button, input[type="submit"], [role="button"]')
        : null;
      if (!btn) return;
      const label = `${btn.textContent || ''} ${btn.value || ''} ${btn.getAttribute?.('aria-label') || ''}`.toLowerCase();
      const isSubmitBtn = btn.type === 'submit'
        || /\b(sign\s?in|log\s?in|login|continue|next|submit|sign\s?up|create\s?account)\b/.test(label);
      if (!isSubmitBtn) return;
      const scope = btn.form || btn.closest('form, section, main, article, div') || document;
      const pw = scope.querySelector('input[type="password"]') || document.querySelector('input[type="password"]');
      if (pw && pw.value && isVisibleInput(pw)) {
        maybePromptSaveFromPasswordInput(pw);
      }
    }, true);
  }

  globalThis[Symbol.for('__wb_reader_notify')] = (active) => {
    void sendToRust({ type: 'READER_MODE_STATE', active: Boolean(active) }).catch(() => {});
  };
  try {
    const h = String(location.hostname || '').toLowerCase();
    if (
      h === 'chromewebstore.google.com' ||
      h === 'chrome.google.com' ||
      h === 'addons.mozilla.org'
    ) {
      globalThis[Symbol.for('__wb_store_bridge')] = (msg) => sendToRust(msg);
    }
  } catch {}

  function installLinkHoverPreview() {
    if (window !== window.top) return;
    let host = null;
    let pill = null;
    let showTimer = null;
    let hideTimer = null;
    let visible = false;
    let isRight = false;
    let activeHref = '';
    let lastX = 0;
    let lastY = 0;
    let lastHoverTarget = null;
    let lastHoverLink = null;
    let lastFormattedHref = '';

    function ensureEl() {
      if (pill && host && host.isConnected) return pill;
      const rootEl = document.documentElement || document.body;
      if (!rootEl) return null;
      host = document.createElement('div');
      host.setAttribute('aria-hidden', 'true');
      host.style.cssText = 'position:fixed;left:0;top:0;width:0;height:0;overflow:visible;pointer-events:none;z-index:2147483646;display:block;border:0;margin:0;padding:0;background:transparent;';
      const shadow = host.attachShadow({ mode: 'closed' });
      const style = document.createElement('style');
      style.textContent = `
        :host { all: initial; }
        .wb-link-preview {
          position: fixed;
          left: 4px;
          bottom: 4px;
          max-width: min(440px, 56vw);
          padding: 2.5px 7px;
          border-radius: 5px;
          font: 500 10.5px/1.3 -apple-system, BlinkMacSystemFont, "SF Pro Text", sans-serif;
          white-space: nowrap;
          overflow: hidden;
          text-overflow: ellipsis;
          pointer-events: none;
          contain: layout style paint;
          opacity: 0;
          transform: translate3d(0, 2px, 0);
          transition: opacity 90ms ease, transform 90ms ease;
          background: rgba(24, 24, 28, 0.96);
          color: rgba(240, 240, 245, 0.94);
          border: 1px solid rgba(255, 255, 255, 0.13);
          box-shadow: 0 3px 10px rgba(0, 0, 0, 0.34);
        }
        @media (prefers-color-scheme: light) {
          .wb-link-preview {
            background: rgba(255, 251, 250, 0.97);
            color: #3a2b2b;
            border: 1px solid rgba(224, 108, 117, 0.28);
            box-shadow: 0 3px 10px rgba(58, 43, 43, 0.12);
          }
        }
        .wb-link-preview.is-visible { opacity: 1; transform: translate3d(0, 0, 0); }
        .wb-link-preview.is-right { left: auto; right: 4px; }
      `;
      pill = document.createElement('div');
      pill.className = 'wb-link-preview';
      shadow.appendChild(style);
      shadow.appendChild(pill);
      rootEl.appendChild(host);
      return pill;
    }

    function formatPreviewUrl(raw) {
      if (!raw) return '';
      try {
        const u = new URL(raw, location.href);
        if (u.protocol === 'javascript:' || u.protocol === 'vbscript:') return '';
        let str = u.href;
        if (u.pathname === '/' && !u.search && !u.hash && str.endsWith('/')) {
          str = str.slice(0, -1);
        }
        try { return decodeURI(str); } catch { return str; }
      } catch {
        return '';
      }
    }

    function updateCorner(x, y) {
      if (!pill) return;
      const dodgeRight = y > window.innerHeight - 54 && x < 580;
      if (dodgeRight !== isRight) {
        isRight = dodgeRight;
        pill.classList.toggle('is-right', dodgeRight);
      }
    }

    function show(url) {
      if (!url) return;
      if (hideTimer) { clearTimeout(hideTimer); hideTimer = null; }
      const applyShow = () => {
        showTimer = null;
        if (isActivelyScrolling()) return;
        const el = ensureEl();
        if (!el) return;
        if (el.textContent !== url) el.textContent = url;
        updateCorner(lastX, lastY);
        if (!visible) {
          el.classList.add('is-visible');
          visible = true;
        }
      };
      if (visible) {
        if (showTimer) { clearTimeout(showTimer); showTimer = null; }
        applyShow();
      } else {
        if (showTimer) clearTimeout(showTimer);
        showTimer = setTimeout(applyShow, 90);
      }
    }

    function hideImmediate() {
      if (showTimer) { clearTimeout(showTimer); showTimer = null; }
      if (hideTimer) { clearTimeout(hideTimer); hideTimer = null; }
      activeHref = '';
      lastHoverTarget = null;
      lastHoverLink = null;
      lastFormattedHref = '';
      if (!visible) return;
      visible = false;
      if (pill) pill.classList.remove('is-visible');
    }

    function hide() {
      if (showTimer) { clearTimeout(showTimer); showTimer = null; }
      activeHref = '';
      lastHoverTarget = null;
      if (!visible) return;
      if (hideTimer) clearTimeout(hideTimer);
      hideTimer = setTimeout(() => {
        hideTimer = null;
        visible = false;
        if (pill) pill.classList.remove('is-visible');
      }, 80);
    }

    function findLink(target) {
      if (!target || typeof target.closest !== 'function') return null;
      return target.closest('a[href], area[href]');
    }

    document.addEventListener('mouseover', (e) => {
      if (isActivelyScrolling()) return;
      const target = e.target;
      if (target === lastHoverTarget) return;
      lastHoverTarget = target;
      lastX = e.clientX;
      lastY = e.clientY;
      const link = findLink(target);
      if (!link) {
        lastHoverLink = null;
        lastFormattedHref = '';
        if (visible || showTimer) hide();
        return;
      }
      if (link === lastHoverLink && lastFormattedHref) {
        activeHref = lastFormattedHref;
        show(lastFormattedHref);
        return;
      }
      const raw = link.getAttribute('href');
      if (!raw || raw.startsWith('javascript:')) {
        lastHoverLink = null;
        lastFormattedHref = '';
        if (visible || showTimer) hide();
        return;
      }
      const formatted = formatPreviewUrl(link.href || raw);
      if (!formatted) {
        lastHoverLink = null;
        lastFormattedHref = '';
        if (visible || showTimer) hide();
        return;
      }
      lastHoverLink = link;
      lastFormattedHref = formatted;
      activeHref = formatted;
      show(formatted);
    }, { capture: true, passive: true });

    document.addEventListener('mousemove', (e) => {
      if (!visible) return;
      lastX = e.clientX;
      lastY = e.clientY;
      updateCorner(lastX, lastY);
    }, { capture: true, passive: true });

    document.addEventListener('mouseout', (e) => {
      if (!activeHref) return;
      const link = findLink(e.target);
      if (!link) return;
      const next = findLink(e.relatedTarget);
      if (next !== link) hide();
    }, { capture: true, passive: true });

    document.addEventListener('focusin', (e) => {
      const link = findLink(e.target);
      if (!link) return;
      const formatted = formatPreviewUrl(link.href || link.getAttribute('href'));
      if (formatted) {
        activeHref = formatted;
        show(formatted);
      }
    }, { capture: true, passive: true });

    document.addEventListener('focusout', hide, { capture: true, passive: true });
    document.addEventListener('mousedown', hideImmediate, { capture: true, passive: true });
    scrollListeners.push(hideImmediate);
    window.addEventListener('blur', hideImmediate, { passive: true });
  }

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