use super::package::{is_safe_zip_entry_name, normalize_manifest_for_wkwebextension};
use std::path::Path;

pub const CHROME_EXT_COMPAT_FILENAME: &str = "__wb_chrome_compat.js";
pub(super) const SW_COMPAT_ENTRY_FILENAME: &str = "__wb_sw_entry.js";

/// Additive Chrome MV3/MV2 API compatibility shim injected into extension pages (via
/// `WKUserScript`) and MV3 service workers (via a non-destructive wrapper entry).
/// Never overwrites any API WebKit already implements, and deliberately leaves Chromium-only
/// architectural namespaces (`offscreen`, `sidePanel`, `debugger`) undefined so extensions
/// like Bitwarden cleanly take their native non-offscreen code paths.
pub const CHROME_EXT_COMPAT_JS: &str = r#"(function () {
  'use strict';
  const GUARD = Symbol.for('__wb_chrome_compat_v1');
  if (globalThis[GUARD]) return;
  const root = globalThis.chrome || globalThis.browser;
  if (!root || typeof root !== 'object') return;
  try {
    globalThis[GUARD] = true;
  } catch (_) {}

  // Retain strong references to every WKWebExtension API wrapper we mutate.
  // WebKit's JSWebExtensionAPINamespace returns weakly-referenced wrapper objects, so if
  // nothing holds a strong JS reference across GC (e.g. during heavy WASM initialization),
  // JSC collects the mutated wrapper and the next access creates a fresh unwrapped native
  // object (losing overrides like `chrome.permissions.contains`).
  const KEEP_REFS = [];
  const keepRef = obj => {
    if (obj && (typeof obj === 'object' || typeof obj === 'function')) {
      KEEP_REFS.push(obj);
    }
    return obj;
  };
  try {
    globalThis[Symbol.for('__wb_chrome_compat_refs_v1')] = KEEP_REFS;
  } catch (_) {}
  keepRef(globalThis.chrome);
  keepRef(globalThis.browser);
  keepRef(root);

  function defineSafe(obj, key, value) {
    if (!obj || (typeof obj !== 'object' && typeof obj !== 'function')) return;
    try {
      if (obj[key] !== undefined) return;
    } catch (_) {
      return;
    }
    try {
      obj[key] = value;
      if (obj[key] !== undefined) return;
    } catch (_) {}
    try {
      Object.defineProperty(obj, key, {
        value,
        configurable: true,
        writable: true,
        enumerable: true,
      });
    } catch (_) {}
  }

  defineSafe(globalThis, 'chrome', root);
  defineSafe(globalThis, 'browser', root);

  function resolveAsync(val, cb) {
    if (typeof cb === 'function') {
      try {
        cb(val);
      } catch (_) {}
      return undefined;
    }
    return Promise.resolve(val);
  }

  function makeEvent() {
    const listeners = new Set();
    return {
      addListener(fn) {
        if (typeof fn === 'function') listeners.add(fn);
      },
      removeListener(fn) {
        listeners.delete(fn);
      },
      hasListener(fn) {
        return listeners.has(fn);
      },
      hasListeners() {
        return listeners.size > 0;
      },
      addRules(_rules, cb) {
        return resolveAsync([], cb);
      },
      getRules(_ids, cb) {
        const fn = typeof _ids === 'function' ? _ids : cb;
        return resolveAsync([], fn);
      },
      removeRules(_ids, cb) {
        const fn = typeof _ids === 'function' ? _ids : cb;
        return resolveAsync(undefined, fn);
      },
    };
  }

  function makeMemoryStorageArea(readOnly) {
    const store = new Map();
    const onChanged = makeEvent();
    return {
      onChanged,
      get(keys, cb) {
        let query = keys;
        let callback = cb;
        if (typeof keys === 'function') {
          callback = keys;
          query = null;
        }
        const out = {};
        if (query == null) {
          for (const [k, v] of store.entries()) out[k] = v;
        } else if (typeof query === 'string') {
          if (store.has(query)) out[query] = store.get(query);
        } else if (Array.isArray(query)) {
          for (const k of query) {
            if (store.has(k)) out[k] = store.get(k);
          }
        } else if (typeof query === 'object') {
          for (const [k, defVal] of Object.entries(query)) {
            out[k] = store.has(k) ? store.get(k) : defVal;
          }
        }
        return resolveAsync(out, callback);
      },
      set(items, cb) {
        if (!readOnly && items && typeof items === 'object') {
          for (const [k, v] of Object.entries(items)) {
            store.set(k, v);
          }
        }
        return resolveAsync(undefined, cb);
      },
      remove(keys, cb) {
        if (!readOnly) {
          const list = Array.isArray(keys) ? keys : [keys];
          for (const k of list) store.delete(k);
        }
        return resolveAsync(undefined, cb);
      },
      clear(cb) {
        if (!readOnly) store.clear();
        return resolveAsync(undefined, cb);
      },
      getBytesInUse(keys, cb) {
        const callback = typeof keys === 'function' ? keys : cb;
        return resolveAsync(0, callback);
      },
      setAccessLevel(_opts, cb) {
        return resolveAsync(undefined, cb);
      },
    };
  }

  function makeChromeSetting(defaultValue) {
    let current = defaultValue;
    return {
      get(_details, cb) {
        const callback = typeof _details === 'function' ? _details : cb;
        return resolveAsync(
          { value: current, levelOfControl: 'controllable_by_this_extension' },
          callback
        );
      },
      set(details, cb) {
        if (details && Object.prototype.hasOwnProperty.call(details, 'value')) {
          current = details.value;
        }
        return resolveAsync(undefined, cb);
      },
      clear(_details, cb) {
        const callback = typeof _details === 'function' ? _details : cb;
        current = defaultValue;
        return resolveAsync(undefined, callback);
      },
      onChange: makeEvent(),
    };
  }

  // 1. chrome.storage gaps (Bitwarden uses storage.managed & storage.session.setAccessLevel)
  if (root.storage && typeof root.storage === 'object') {
    keepRef(root.storage);
    if (!root.storage.session) {
      defineSafe(root.storage, 'session', makeMemoryStorageArea(false));
    } else if (typeof root.storage.session.setAccessLevel !== 'function') {
      keepRef(root.storage.session);
      defineSafe(root.storage.session, 'setAccessLevel', (_opts, cb) =>
        resolveAsync(undefined, cb)
      );
    }
    if (!root.storage.managed) {
      defineSafe(root.storage, 'managed', makeMemoryStorageArea(true));
    }
    if (!root.storage.sync && root.storage.local) {
      defineSafe(root.storage, 'sync', root.storage.local);
    }
  }

  // 2. chrome.action / browserAction badge helpers (Bitwarden calls setBadgeTextColor)
  function normalizeBadgeColor(raw) {
    if (Array.isArray(raw) && raw.length >= 3) {
      const r = Math.max(0, Math.min(255, Math.round(Number(raw[0]) || 0)));
      const g = Math.max(0, Math.min(255, Math.round(Number(raw[1]) || 0)));
      const b = Math.max(0, Math.min(255, Math.round(Number(raw[2]) || 0)));
      const a = raw.length >= 4 ? Math.max(0, Math.min(1, Number(raw[3]) / 255)) : 1;
      return a < 0.995 ? `rgba(${r},${g},${b},${a.toFixed(2)})` : `rgb(${r},${g},${b})`;
    }
    if (typeof raw === 'string') {
      const s = raw.trim();
      if (s && s.length <= 40) return s;
    }
    return '';
  }

  function postBadgeColor(kind, details) {
    try {
      const handler = globalThis.webkit && globalThis.webkit.messageHandlers && globalThis.webkit.messageHandlers.__wbExtBadge;
      if (!handler || typeof handler.postMessage !== 'function') return;
      const color = normalizeBadgeColor(details && details.color);
      const extId = (root.runtime && root.runtime.id) || (globalThis.location && globalThis.location.hostname) || '';
      if (!extId || !color) return;
      handler.postMessage({ extId: String(extId), kind, color });
    } catch (_) {}
  }

  let lastBadgeBg = [0, 0, 0, 0];
  let lastBadgeFg = [255, 255, 255, 255];

  for (const actionKey of ['action', 'browserAction']) {
    const act = root[actionKey];
    if (act && typeof act === 'object') {
      keepRef(act);
      const origSetBg = typeof act.setBadgeBackgroundColor === 'function' ? act.setBadgeBackgroundColor.bind(act) : null;
      const origSetFg = typeof act.setBadgeTextColor === 'function' ? act.setBadgeTextColor.bind(act) : null;
      if (origSetBg) {
        try {
          act.setBadgeBackgroundColor = function (details, cb) {
            if (details && details.color !== undefined) {
              lastBadgeBg = details.color;
              postBadgeColor('bg', details);
            }
            return origSetBg(details, cb);
          };
        } catch (_) {}
      } else {
        defineSafe(act, 'setBadgeBackgroundColor', (details, cb) => {
          if (details && details.color !== undefined) {
            lastBadgeBg = details.color;
            postBadgeColor('bg', details);
          }
          return resolveAsync(undefined, cb);
        });
      }
      if (origSetFg) {
        try {
          act.setBadgeTextColor = function (details, cb) {
            if (details && details.color !== undefined) {
              lastBadgeFg = details.color;
              postBadgeColor('fg', details);
            }
            return origSetFg(details, cb);
          };
        } catch (_) {}
      } else {
        defineSafe(act, 'setBadgeTextColor', (details, cb) => {
          if (details && details.color !== undefined) {
            lastBadgeFg = details.color;
            postBadgeColor('fg', details);
          }
          return resolveAsync(undefined, cb);
        });
      }
      defineSafe(act, 'getBadgeTextColor', (_details, cb) => {
        const callback = typeof _details === 'function' ? _details : cb;
        return resolveAsync(lastBadgeFg, callback);
      });
      defineSafe(act, 'getBadgeBackgroundColor', (_details, cb) => {
        const callback = typeof _details === 'function' ? _details : cb;
        return resolveAsync(lastBadgeBg, callback);
      });
      defineSafe(act, 'getUserSettings', cb =>
        resolveAsync({ isOnToolbar: true }, cb)
      );
    }
  }

  // 3. chrome.tabs / chrome.windows constants
  if (root.tabs && typeof root.tabs === 'object') {
    keepRef(root.tabs);
    defineSafe(root.tabs, 'TAB_ID_NONE', -1);
  }
  if (root.windows && typeof root.windows === 'object') {
    keepRef(root.windows);
    defineSafe(root.windows, 'WINDOW_ID_NONE', -1);
    defineSafe(root.windows, 'WINDOW_ID_CURRENT', -2);
  }

  // 3b. chrome.webNavigation missing events (e.g. onHistoryStateUpdated / onTabReplaced)
  if (root.webNavigation && typeof root.webNavigation === 'object') {
    keepRef(root.webNavigation);
    for (const ev of [
      'onBeforeNavigate',
      'onCommitted',
      'onDOMContentLoaded',
      'onCompleted',
      'onErrorOccurred',
      'onCreatedNavigationTarget',
      'onReferenceFragmentUpdated',
      'onTabReplaced',
      'onHistoryStateUpdated',
    ]) {
      if (!root.webNavigation[ev]) {
        defineSafe(root.webNavigation, ev, makeEvent());
      }
    }
  }

  // 3c. chrome.webRequest missing events (e.g. onAuthRequired in password managers)
  if (root.webRequest && typeof root.webRequest === 'object') {
    keepRef(root.webRequest);
    if (!root.webRequest.onAuthRequired) {
      defineSafe(root.webRequest, 'onAuthRequired', makeEvent());
    }
  }

  // 3d. chrome.declarativeContent (used by Chrome extensions like iCloud Passwords)
  if (!root.declarativeContent) {
    class PageStateMatcher {
      constructor(opts) {
        Object.assign(this, opts || {});
      }
    }
    class ShowAction {}
    class ShowPageAction {}
    class SetIcon {
      constructor(opts) {
        Object.assign(this, opts || {});
      }
    }
    defineSafe(root, 'declarativeContent', {
      PageStateMatcher,
      ShowAction,
      ShowPageAction,
      SetIcon,
      onPageChanged: makeEvent(),
    });
  }

  // 4. chrome.runtime MV3 helpers (getContexts, getPlatformInfo, getBrowserInfo, lifecycle events)
  const runtimeTargets = [];
  if (globalThis.chrome && globalThis.chrome.runtime && typeof globalThis.chrome.runtime === 'object') {
    runtimeTargets.push(globalThis.chrome.runtime);
  }
  if (
    globalThis.browser &&
    globalThis.browser.runtime &&
    typeof globalThis.browser.runtime === 'object' &&
    !runtimeTargets.includes(globalThis.browser.runtime)
  ) {
    runtimeTargets.push(globalThis.browser.runtime);
  }
  for (const rt of runtimeTargets) {
    keepRef(rt);
    defineSafe(rt, 'getFrameId', () => 0);
    defineSafe(rt, 'getPlatformInfo', cb =>
      resolveAsync({ os: 'mac', arch: 'arm', nacl_arch: 'arm' }, cb)
    );
    defineSafe(rt, 'getBrowserInfo', cb =>
      resolveAsync(
        { name: 'Navigator', vendor: 'Navigator', version: '134.0.0.0', buildID: '1' },
        cb
      )
    );
    defineSafe(rt, 'setUninstallURL', (_url, cb) => resolveAsync(undefined, cb));
    defineSafe(rt, 'requestUpdateCheck', cb =>
      resolveAsync({ status: 'no_update' }, cb)
    );
    defineSafe(rt, 'getContexts', (filter, cb) => {
      const callback = typeof filter === 'function' ? filter : cb;
      const opts = filter && typeof filter === 'object' ? filter : {};
      const contexts = [];
      if (typeof window !== 'undefined' && typeof document !== 'undefined' && globalThis.location) {
        const href = String(globalThis.location.href || '');
        const origin = String(globalThis.location.origin || '');
        const ctxType = href.toLowerCase().includes('popup') ? 'POPUP' : 'TAB';
        const types = Array.isArray(opts.contextTypes) ? opts.contextTypes : null;
        if (!types || types.includes(ctxType)) {
          contexts.push({
            contextType: ctxType,
            contextId: 'wb-ctx-1',
            documentId: 'wb-doc-1',
            documentOrigin: origin,
            documentUrl: href,
            frameId: 0,
            incognito: false,
            tabId: -1,
            windowId: -1,
          });
        }
      }
      return resolveAsync(contexts, callback);
    });
    for (const ev of [
      'onStartup',
      'onInstalled',
      'onSuspend',
      'onSuspendCanceled',
      'onUpdateAvailable',
      'onRestartRequired',
      'onConnectExternal',
      'onMessageExternal',
      'onUserScriptMessage',
      'onUserScriptConnect',
    ]) {
      if (!rt[ev]) {
        defineSafe(rt, ev, makeEvent());
      }
    }
  }

  // 5. chrome.idle (vault auto-lock in password managers)
  if (!root.idle) {
    defineSafe(root, 'idle', {
      IdleState: { ACTIVE: 'active', IDLE: 'idle', LOCKED: 'locked' },
      queryState(_interval, cb) {
        const callback = typeof _interval === 'function' ? _interval : cb;
        return resolveAsync('active', callback);
      },
      setDetectionInterval() {},
      getAutoLockDelay(cb) {
        return resolveAsync(0, cb);
      },
      onStateChanged: makeEvent(),
    });
  }

  // 6. chrome.notifications
  if (!root.notifications) {
    const activeNotifs = new Map();
    let notifSeq = 1;
    defineSafe(root, 'notifications', {
      create(id, opts, cb) {
        let notifId = id;
        let options = opts;
        let callback = cb;
        if (typeof id === 'object' && id !== null) {
          callback = opts;
          options = id;
          notifId = '';
        }
        const finalId = notifId && String(notifId).trim() ? String(notifId) : `wb-notif-${notifSeq++}`;
        activeNotifs.set(finalId, options || {});
        return resolveAsync(finalId, callback);
      },
      update(id, opts, cb) {
        const existed = activeNotifs.has(id);
        if (existed) activeNotifs.set(id, opts || {});
        return resolveAsync(existed, cb);
      },
      clear(id, cb) {
        const existed = activeNotifs.delete(id);
        return resolveAsync(existed, cb);
      },
      getAll(cb) {
        const out = {};
        for (const k of activeNotifs.keys()) out[k] = true;
        return resolveAsync(out, cb);
      },
      getPermissionLevel(cb) {
        return resolveAsync('granted', cb);
      },
      onClicked: makeEvent(),
      onClosed: makeEvent(),
      onButtonClicked: makeEvent(),
      onPermissionLevelChanged: makeEvent(),
    });
  }

  // 7. chrome.privacy (Bitwarden checks privacy.services.passwordSavingEnabled / autofillEnabled)
  if (!root.privacy) {
    defineSafe(root, 'privacy', {
      services: {
        passwordSavingEnabled: makeChromeSetting(false),
        autofillEnabled: makeChromeSetting(false),
        autofillAddressEnabled: makeChromeSetting(false),
        autofillCreditCardEnabled: makeChromeSetting(false),
        alternateErrorPagesEnabled: makeChromeSetting(true),
        safeBrowsingEnabled: makeChromeSetting(true),
        searchSuggestEnabled: makeChromeSetting(true),
        spellingServiceEnabled: makeChromeSetting(false),
        translationServiceEnabled: makeChromeSetting(true),
      },
      network: {
        networkPredictionEnabled: makeChromeSetting(true),
        webRTCIPHandlingPolicy: makeChromeSetting('default'),
      },
      websites: {
        doNotTrackEnabled: makeChromeSetting(false),
        hyperlinkAuditingEnabled: makeChromeSetting(false),
        referrersEnabled: makeChromeSetting(true),
        thirdPartyCookiesAllowed: makeChromeSetting(true),
      },
    });
  }

  // 8. chrome.management.getSelf
  if (!root.management) {
    defineSafe(root, 'management', {
      getSelf(cb) {
        let manifest = {};
        try {
          if (root.runtime && typeof root.runtime.getManifest === 'function') {
            manifest = root.runtime.getManifest() || {};
          }
        } catch (_) {}
        return resolveAsync(
          {
            id: (root.runtime && root.runtime.id) || '',
            name: manifest.name || 'Extension',
            shortName: manifest.short_name || manifest.name || 'Extension',
            description: manifest.description || '',
            version: manifest.version || '1.0.0',
            enabled: true,
            mayDisable: true,
            installType: 'normal',
            type: 'extension',
            permissions: Array.isArray(manifest.permissions) ? manifest.permissions : [],
            hostPermissions: Array.isArray(manifest.host_permissions) ? manifest.host_permissions : [],
          },
          cb
        );
      },
    });
  }

  // 9. chrome.power
  if (!root.power) {
    defineSafe(root, 'power', {
      requestKeepAwake() {},
      releaseKeepAwake() {},
      reportActivity(cb) {
        return resolveAsync(undefined, cb);
      },
    });
  }

  // 9b. chrome.permissions guard for Chromium-only permissions stripped by normalize_manifest_for_wkwebextension.
  // Apple's WKWebExtension throws synchronously / rejects on permissions.contains/request/remove for any
  // permission outside WKWebExtensionPermission (e.g. Bitwarden checks `{ permissions: ['privacy'] }`
  // during popup bootstrap, which otherwise crashes Angular on the loading spinner).
  const SUPPORTED_WK_PERMISSIONS = new Set([
    'activeTab',
    'alarms',
    'clipboardWrite',
    'contextMenus',
    'cookies',
    'declarativeNetRequest',
    'declarativeNetRequestFeedback',
    'declarativeNetRequestWithHostAccess',
    'menus',
    'nativeMessaging',
    'scripting',
    'storage',
    'tabs',
    'unlimitedStorage',
    'webNavigation',
    'webRequest',
  ]);
  const permTargets = [];
  if (globalThis.chrome && globalThis.chrome.permissions && typeof globalThis.chrome.permissions === 'object') {
    permTargets.push(globalThis.chrome.permissions);
  }
  if (
    globalThis.browser &&
    globalThis.browser.permissions &&
    typeof globalThis.browser.permissions === 'object' &&
    !permTargets.includes(globalThis.browser.permissions)
  ) {
    permTargets.push(globalThis.browser.permissions);
  }
  const hasUnsupportedPerm = details => {
    if (!details || !Array.isArray(details.permissions)) return false;
    return details.permissions.some(p => typeof p === 'string' && !SUPPORTED_WK_PERMISSIONS.has(p));
  };
  const overrideMethod = (obj, key, fn) => {
    try {
      obj[key] = fn;
      if (obj[key] === fn) return;
    } catch (_) {}
    try {
      Object.defineProperty(obj, key, {
        value: fn,
        configurable: true,
        writable: true,
        enumerable: true,
      });
    } catch (_) {}
  };
  for (const perms of permTargets) {
    keepRef(perms);
    for (const methodName of ['contains', 'request']) {
      if (typeof perms[methodName] !== 'function') continue;
      const orig = perms[methodName].bind(perms);
      const wrapped = function (details, cb) {
        if (hasUnsupportedPerm(details)) {
          return resolveAsync(false, cb);
        }
        return orig(details, cb);
      };
      keepRef(orig);
      keepRef(wrapped);
      overrideMethod(perms, methodName, wrapped);
    }
    if (typeof perms.remove === 'function') {
      const origRemove = perms.remove.bind(perms);
      const wrappedRemove = function (details, cb) {
        if (hasUnsupportedPerm(details)) {
          const filteredPerms = details.permissions.filter(
            p => typeof p !== 'string' || SUPPORTED_WK_PERMISSIONS.has(p)
          );
          const hasOrigins = Array.isArray(details.origins) && details.origins.length > 0;
          if (filteredPerms.length === 0 && !hasOrigins) {
            return resolveAsync(false, cb);
          }
          const nextDetails = Object.assign({}, details, { permissions: filteredPerms });
          if (filteredPerms.length === 0) delete nextDetails.permissions;
          return origRemove(nextDetails, cb);
        }
        return origRemove(details, cb);
      };
      keepRef(origRemove);
      keepRef(wrappedRemove);
      overrideMethod(perms, 'remove', wrappedRemove);
    }
  }

  // 10. Non-intrusive runtime diagnostics capture for extension pages (popups, options, tabs)
  try {
    const diagHandler =
      globalThis.webkit &&
      globalThis.webkit.messageHandlers &&
      globalThis.webkit.messageHandlers.__wbExtDiag;
    const isExtDoc =
      typeof window !== 'undefined' &&
      globalThis.location &&
      String(globalThis.location.protocol || '').endsWith('-extension:');
    if (diagHandler && typeof diagHandler.postMessage === 'function' && isExtDoc) {
      const extId = String((root.runtime && root.runtime.id) || globalThis.location.hostname || '');
      const srcPath = String(globalThis.location.pathname || '/');
      const seenDiags = new Set();
      let diagSent = 0;
      const MAX_DIAGS = 30;
      const reportDiag = (level, msg) => {
        try {
          if (diagSent >= MAX_DIAGS) return;
          const text = String(msg || '').trim().slice(0, 500);
          if (!text || !extId) return;
          const key = `${level}:${srcPath}:${text}`;
          if (seenDiags.has(key)) return;
          seenDiags.add(key);
          diagSent++;
          diagHandler.postMessage({ extId, level, source: srcPath, message: text });
        } catch (_) {}
      };
      const fmtArg = a => {
        if (a instanceof Error) return `${a.name}: ${a.message}`;
        if (typeof a === 'string') return a;
        try { return JSON.stringify(a); } catch (_) { return String(a); }
      };
      window.addEventListener('error', ev => {
        const detail = ev.error ? fmtArg(ev.error) : (ev.message || 'Script error');
        const loc = ev.filename ? ` (${String(ev.filename).split('/').pop()}:${ev.lineno || 0})` : '';
        reportDiag('error', `${detail}${loc}`);
      });
      window.addEventListener('unhandledrejection', ev => {
        reportDiag('error', `Unhandled rejection: ${fmtArg(ev.reason)}`);
      });
      const origErr = console.error;
      if (typeof origErr === 'function') {
        console.error = function () {
          try {
            const joined = Array.from(arguments).map(fmtArg).join(' ');
            reportDiag('error', joined);
          } catch (_) {}
          return origErr.apply(console, arguments);
        };
      }
    }
  } catch (_) {}

  // 11. WebKit deadlocks when a WebSocket is constructed from an extension
  // service worker: WorkerThreadableWebSocketChannel waits on a document thread
  // that does not exist in a ServiceWorkerGlobalScope, hanging the whole MV3
  // background worker (e.g. Bitwarden's SignalR live-sync after login, which
  // then leaves the popup blank forever). Hide WebSocket in service workers so
  // libraries fail fast and fall back to polling instead of deadlocking. Page
  // contexts (popups, options, tabs) keep the real WebSocket.
  try {
    const isServiceWorker =
      typeof window === 'undefined' &&
      typeof ServiceWorkerGlobalScope !== 'undefined' &&
      globalThis instanceof ServiceWorkerGlobalScope;
    if (isServiceWorker && globalThis.WebSocket !== undefined) {
      Object.defineProperty(globalThis, 'WebSocket', {
        value: undefined,
        configurable: true,
        writable: true,
      });
    }
  } catch (_) {}
})();
"#;

/// Writes `__wb_chrome_compat.js` into an unpacked extension directory, re-runs manifest
/// normalization (preserving `manifest.orig.json`), and wraps any MV3 `background.service_worker`
/// with a non-destructive `__wb_sw_entry.js` loader so Chrome MV3 service workers also receive
/// the compatibility shim without altering any of the extension's own scripts.
pub fn ensure_extension_compat_files(manifest_root: &Path) -> Vec<String> {
    let manifest_path = manifest_root.join("manifest.json");
    let Ok(manifest_raw) = std::fs::read_to_string(&manifest_path) else {
        return Vec::new();
    };
    let Ok(mut manifest) = serde_json::from_str::<serde_json::Value>(&manifest_raw) else {
        return Vec::new();
    };

    // Always write/refresh the compat helper at the extension root.
    let compat_path = manifest_root.join(CHROME_EXT_COMPAT_FILENAME);
    let _ = std::fs::write(&compat_path, CHROME_EXT_COMPAT_JS);

    let mut notes = normalize_manifest_for_wkwebextension(&mut manifest);
    let mut changed = !notes.is_empty();

    let mv = manifest
        .get("manifest_version")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    if mv == 3 {
        let sw_info = manifest
            .get("background")
            .and_then(|v| v.as_object())
            .and_then(|bg| {
                let sw = bg.get("service_worker")?.as_str()?.trim().to_string();
                let is_module = bg
                    .get("type")
                    .and_then(|t| t.as_str())
                    .is_some_and(|t| t.eq_ignore_ascii_case("module"));
                Some((sw, is_module))
            });

        if let Some((sw_rel, is_module)) = sw_info {
            let norm_rel = sw_rel.trim_start_matches("./").trim_start_matches('/');
            if !norm_rel.is_empty()
                && !norm_rel.ends_with(SW_COMPAT_ENTRY_FILENAME)
                && is_safe_zip_entry_name(norm_rel)
            {
                let orig_sw_path = manifest_root.join(norm_rel);
                if orig_sw_path.is_file() {
                    if let Some(orig_name) = orig_sw_path.file_name().and_then(|n| n.to_str()) {
                        let parent_rel = Path::new(norm_rel).parent();
                        let entry_rel = match parent_rel {
                            Some(p) if !p.as_os_str().is_empty() => {
                                format!("{}/{}", p.to_string_lossy().replace('\\', "/"), SW_COMPAT_ENTRY_FILENAME)
                            }
                            _ => SW_COMPAT_ENTRY_FILENAME.to_string(),
                        };
                        let entry_path = manifest_root.join(&entry_rel);
                        let orig_name_json =
                            serde_json::to_string(&format!("./{orig_name}")).unwrap_or_default();
                        let entry_src = if is_module {
                            format!(
                                "import \"/{CHROME_EXT_COMPAT_FILENAME}\";\nimport {orig_name_json};\n"
                            )
                        } else {
                            format!(
                                "try {{ importScripts(\"/{CHROME_EXT_COMPAT_FILENAME}\"); }} catch (_wbErr) {{}}\nimportScripts({orig_name_json});\n"
                            )
                        };
                        if std::fs::write(&entry_path, entry_src).is_ok() {
                            if let Some(bg) = manifest
                                .get_mut("background")
                                .and_then(|v| v.as_object_mut())
                            {
                                bg.insert(
                                    "service_worker".to_string(),
                                    serde_json::Value::String(entry_rel),
                                );
                                changed = true;
                                notes.push(
                                    "Added Chrome MV3 compatibility shim for background service worker"
                                        .to_string(),
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    if changed {
        let orig_backup = manifest_root.join("manifest.orig.json");
        if !orig_backup.exists() {
            let _ = std::fs::write(&orig_backup, &manifest_raw);
        }
        if let Ok(pretty) = serde_json::to_string_pretty(&manifest) {
            let _ = std::fs::write(&manifest_path, pretty);
        }
    }

    notes
}

