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

  try {
    if (navigator.clipboard) {
      for (const method of ['readText', 'read']) {
        if (typeof navigator.clipboard[method] === 'function') {
          const origFn = navigator.clipboard[method].bind(navigator.clipboard);
          Object.defineProperty(navigator.clipboard, method, {
            value() {
              const args = arguments;
              return sendToRust({ type: 'REQUEST_SITE_PERMISSION', permission: 'clipboard', origin: location.origin })
                .then(r => {
                  if (r && r.allowed) return origFn.apply(navigator.clipboard, args);
                  return Promise.reject(new DOMException('Clipboard read permission denied.', 'NotAllowedError'));
                });
            },
            configurable: true,
          });
        }
      }
    }
  } catch {}

  try {
    if (navigator.mediaDevices && typeof navigator.mediaDevices.getDisplayMedia === 'function') {
      const origDisplay = navigator.mediaDevices.getDisplayMedia.bind(navigator.mediaDevices);
      let activeScreenTracks = 0;
      Object.defineProperty(navigator.mediaDevices, 'getDisplayMedia', {
        value(constraints) {
          return sendToRust({ type: 'REQUEST_SITE_PERMISSION', permission: 'screen_capture', origin: location.origin })
            .then(r => {
              if (!r || !r.allowed) {
                return Promise.reject(new DOMException('Screen capture permission denied.', 'NotAllowedError'));
              }
              return origDisplay(constraints).then(stream => {
                try {
                  const tracks = stream && typeof stream.getVideoTracks === 'function' ? stream.getVideoTracks() : [];
                  if (tracks.length > 0) {
                    activeScreenTracks += tracks.length;
                    void sendToRust({ type: 'SCREEN_SHARING_STATE', active: true }).catch(() => {});
                    for (const tr of tracks) {
                      tr.addEventListener('ended', () => {
                        activeScreenTracks = Math.max(0, activeScreenTracks - 1);
                        if (activeScreenTracks === 0) {
                          void sendToRust({ type: 'SCREEN_SHARING_STATE', active: false }).catch(() => {});
                        }
                      }, { once: true });
                    }
                  }
                } catch {}
                return stream;
              });
            });
        },
        configurable: true,
      });
    }
  } catch {}

