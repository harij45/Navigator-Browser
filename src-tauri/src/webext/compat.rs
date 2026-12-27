use super::package::{is_safe_zip_entry_name, normalize_manifest_for_wkwebextension};
use std::path::Path;

pub const CHROME_EXT_COMPAT_FILENAME: &str = "__wb_chrome_compat.js";
pub const CONTENT_EXT_COMPAT_FILENAME: &str = "__wb_content_compat.js";
pub const MAIN_IDLE_COMPAT_FILENAME: &str = "__wb_main_idle_compat.js";
pub(super) const BG_FLAG_COMPAT_FILENAME: &str = "__wb_bg_flag.js";
pub(super) const SW_COMPAT_ENTRY_FILENAME: &str = "__wb_sw_entry.js";

const BG_FLAG_COMPAT_JS: &str = "globalThis.__wb_ext_background = true;\n";

/// Minimal MAIN-world prelude providing `requestIdleCallback` / `cancelIdleCallback`
/// and Explicit Resource Management symbols without touching `chrome` or `browser`.
pub const MAIN_IDLE_COMPAT_JS: &str = r#"(function () {
  'use strict';
  const GUARD = Symbol.for('__wb_main_idle_compat_v1');
  if (globalThis[GUARD]) return;
  try { globalThis[GUARD] = true; } catch (_) {}

  if (typeof Symbol === 'function') {
    if (!Symbol.dispose) {
      try { Object.defineProperty(Symbol, 'dispose', { value: Symbol.for('Symbol.dispose') }); } catch (_) {}
    }
    if (!Symbol.asyncDispose) {
      try { Object.defineProperty(Symbol, 'asyncDispose', { value: Symbol.for('Symbol.asyncDispose') }); } catch (_) {}
    }
  }

  if (typeof globalThis.requestIdleCallback !== 'function') {
    const ric = function requestIdleCallback(cb, opts) {
      if (typeof cb !== 'function') return 0;
      const start = Date.now();
      const timeout = opts && typeof opts.timeout === 'number' && opts.timeout > 0 ? Math.min(opts.timeout, 50) : 1;
      const sched = typeof setTimeout === 'function' ? setTimeout : fn => { Promise.resolve().then(fn); return 0; };
      return sched(() => {
        try {
          cb({
            didTimeout: false,
            timeRemaining() {
              return Math.max(0, 50 - (Date.now() - start));
            },
          });
        } catch (_) {}
      }, timeout);
    };
    const cic = function cancelIdleCallback(id) {
      if (typeof clearTimeout === 'function') clearTimeout(id);
    };
    try { globalThis.requestIdleCallback = ric; } catch (_) {}
    try { globalThis.cancelIdleCallback = cic; } catch (_) {}
    if (typeof window !== 'undefined' && window !== globalThis) {
      try { if (typeof window.requestIdleCallback !== 'function') window.requestIdleCallback = ric; } catch (_) {}
      try { if (typeof window.cancelIdleCallback !== 'function') window.cancelIdleCallback = cic; } catch (_) {}
    }
  }
})();
"#;

/// Lightweight isolated-world prelude injected into extension content scripts so
/// WebKit provides `requestIdleCallback`, Explicit Resource Management symbols,
/// `chrome`/`browser` mirroring, 2-arg `runtime.sendMessage(extId, msg)` support,
/// and protection against broken proxy clobbering of `chrome`/`browser`.
pub const CONTENT_EXT_COMPAT_JS: &str = r#"(function () {
  'use strict';
  const GUARD = Symbol.for('__wb_content_compat_v1');
  if (globalThis[GUARD]) return;
  try { globalThis[GUARD] = true; } catch (_) {}

  if (typeof Symbol === 'function') {
    if (!Symbol.dispose) {
      try { Object.defineProperty(Symbol, 'dispose', { value: Symbol.for('Symbol.dispose') }); } catch (_) {}
    }
    if (!Symbol.asyncDispose) {
      try { Object.defineProperty(Symbol, 'asyncDispose', { value: Symbol.for('Symbol.asyncDispose') }); } catch (_) {}
    }
  }

  if (typeof globalThis.requestIdleCallback !== 'function') {
    const ric = function requestIdleCallback(cb, opts) {
      if (typeof cb !== 'function') return 0;
      const start = Date.now();
      const timeout = opts && typeof opts.timeout === 'number' && opts.timeout > 0 ? Math.min(opts.timeout, 50) : 1;
      const sched = typeof setTimeout === 'function' ? setTimeout : fn => { Promise.resolve().then(fn); return 0; };
      return sched(() => {
        try {
          cb({
            didTimeout: false,
            timeRemaining() {
              return Math.max(0, 50 - (Date.now() - start));
            },
          });
        } catch (_) {}
      }, timeout);
    };
    const cic = function cancelIdleCallback(id) {
      if (typeof clearTimeout === 'function') clearTimeout(id);
    };
    try { globalThis.requestIdleCallback = ric; } catch (_) {}
    try { globalThis.cancelIdleCallback = cic; } catch (_) {}
    if (typeof window !== 'undefined' && window !== globalThis) {
      try { if (typeof window.requestIdleCallback !== 'function') window.requestIdleCallback = ric; } catch (_) {}
      try { if (typeof window.cancelIdleCallback !== 'function') window.cancelIdleCallback = cic; } catch (_) {}
    }
  }

  try {
    const keepRefs = [];
    try { globalThis[Symbol.for('__wb_content_compat_refs_v1')] = keepRefs; } catch (_) {}
    const root = globalThis.chrome || globalThis.browser;
    if (root && typeof root === 'object') {
      if (!globalThis.chrome) {
        try { globalThis.chrome = root; } catch (_) {}
      }
      if (!globalThis.browser) {
        try { globalThis.browser = root; } catch (_) {}
      }
      if (typeof window !== 'undefined' && window !== globalThis) {
        if (!window.chrome) {
          try { window.chrome = root; } catch (_) {}
        }
        if (!window.browser) {
          try { window.browser = root; } catch (_) {}
        }
      }
      const seenRuntimes = new Set();
      for (const candidate of [globalThis.chrome, globalThis.browser, root]) {
        if (!candidate || typeof candidate !== 'object') continue;
        keepRefs.push(candidate);
        const rt = candidate.runtime;
        if (!rt || typeof rt !== 'object') continue;
        if (typeof rt.getURL === 'function') {
          if (!candidate.extension || typeof candidate.extension !== 'object') {
            try { candidate.extension = { getURL: p => rt.getURL(p) }; } catch (_) {}
          } else if (typeof candidate.extension.getURL !== 'function') {
            try { candidate.extension.getURL = p => rt.getURL(p); } catch (_) {}
          }
        }
        if (!candidate.storage || typeof candidate.storage !== 'object') {
          const mkArea = ro => {
            const m = Object.create(null);
            const res = (v, cb) => {
              if (typeof cb === 'function') { try { cb(v); } catch (_) {} return undefined; }
              return Promise.resolve(v);
            };
            return {
              get(keys, cb) {
                const fn = typeof keys === 'function' ? keys : cb;
                const out = {};
                if (keys == null || typeof keys === 'function') Object.assign(out, m);
                else if (typeof keys === 'string') { if (keys in m) out[keys] = m[keys]; }
                else if (Array.isArray(keys)) { for (const k of keys) if (k in m) out[k] = m[k]; }
                else if (typeof keys === 'object') { for (const k of Object.keys(keys)) out[k] = k in m ? m[k] : keys[k]; }
                return res(out, fn);
              },
              set(items, cb) {
                if (!ro && items && typeof items === 'object') Object.assign(m, items);
                return res(undefined, cb);
              },
              remove(keys, cb) {
                if (!ro) for (const k of Array.isArray(keys) ? keys : [keys]) delete m[k];
                return res(undefined, cb);
              },
              clear(cb) {
                if (!ro) for (const k of Object.keys(m)) delete m[k];
                return res(undefined, cb);
              },
            };
          };
          const fbLocal = mkArea(false);
          try {
            candidate.storage = {
              local: fbLocal,
              sync: fbLocal,
              session: mkArea(false),
              managed: mkArea(true),
              onChanged: { addListener() {}, removeListener() {}, hasListener: () => false },
            };
          } catch (_) {}
        }
        if (seenRuntimes.has(rt)) continue;
        seenRuntimes.add(rt);
        keepRefs.push(rt);
        if (typeof rt.getURL === 'function') {
          const origGetURL = rt.getURL.bind(rt);
          const wrappedGetURL = function (path) {
            const raw = path == null ? '' : String(path);
            try {
              const out = origGetURL(raw);
              if (typeof out === 'string' && out.length > 0) return out;
            } catch (_) {}
            try {
              const base = origGetURL('/');
              if (typeof base === 'string' && base.length > 0) {
                return (base.endsWith('/') ? base : base + '/') + raw.replace(/^\/+/, '');
              }
            } catch (_) {}
            return raw;
          };
          keepRefs.push(origGetURL, wrappedGetURL);
          try { rt.getURL = wrappedGetURL; } catch (_) {}
        }
        if (typeof rt.connect === 'function') {
          const origConn = rt.connect.bind(rt);
          const wrappedConn = function (first) {
            if (typeof first === 'string' && rt.id && first === rt.id && arguments.length >= 2) {
              return origConn.apply(null, Array.prototype.slice.call(arguments, 1));
            }
            return origConn.apply(null, arguments);
          };
          keepRefs.push(origConn, wrappedConn);
          try { rt.connect = wrappedConn; } catch (_) {}
        }
        if (typeof rt.sendMessage !== 'function') continue;
        // Extensions such as Proton Pass call runtime.sendMessage(runtime.id, message).
        // WebKit's WKWebExtension only delivers the 1-argument form for same-extension messages.
        const origSend = rt.sendMessage.bind(rt);
        const wrappedSend = function (first) {
          if (typeof first === 'string' && rt.id && first === rt.id && arguments.length >= 2) {
            return origSend.apply(null, Array.prototype.slice.call(arguments, 1));
          }
          return origSend.apply(null, arguments);
        };
        keepRefs.push(origSend, wrappedSend);
        try {
          rt.sendMessage = wrappedSend;
        } catch (_) {
          try {
            Object.defineProperty(rt, 'sendMessage', {
              value: wrappedSend,
              configurable: true,
              writable: true,
              enumerable: true,
            });
          } catch (__) {}
        }
      }
      // Prevent content-script polyfills from overwriting chrome/browser with locked-down
      // proxies that cut off WebKit's native message delivery.
      for (const name of ['chrome', 'browser']) {
        const value = globalThis[name];
        if (!value || typeof value !== 'object') continue;
        try {
          const desc = Object.getOwnPropertyDescriptor(globalThis, name);
          if (!desc || desc.configurable !== false) {
            Object.defineProperty(globalThis, name, {
              get: () => value,
              set() {},
              configurable: false,
              enumerable: true,
            });
          }
        } catch (_) {}
      }
    }
  } catch (_) {}
})();
"#;

/// Additive Chrome MV3/MV2 API compatibility shim injected into extension pages (via
/// `WKUserScript`) and MV3 service workers (via a non-destructive wrapper entry).
/// Never overwrites any API WebKit already implements, and deliberately leaves Chromium-only
/// architectural namespaces (`offscreen`, `sidePanel`, `debugger`) undefined so extensions
/// like Bitwarden cleanly take their native non-offscreen code paths.
pub const CHROME_EXT_COMPAT_JS: &str = r#"(function () {
  'use strict';
  const GUARD = Symbol.for('__wb_chrome_compat_v1');
  if (globalThis[GUARD]) return;

  // Polyfill Explicit Resource Management symbols used by TypeScript/MV3 bundles in JSC.
  if (typeof Symbol === 'function') {
    if (!Symbol.dispose) {
      try {
        Object.defineProperty(Symbol, 'dispose', { value: Symbol.for('Symbol.dispose') });
      } catch (_) {}
    }
    if (!Symbol.asyncDispose) {
      try {
        Object.defineProperty(Symbol, 'asyncDispose', { value: Symbol.for('Symbol.asyncDispose') });
      } catch (_) {}
    }
  }

  // Polyfill requestIdleCallback / cancelIdleCallback (missing in WebKit; used by uBlock Origin MV2).
  if (typeof globalThis.requestIdleCallback !== 'function') {
    const ric = function requestIdleCallback(cb, opts) {
      if (typeof cb !== 'function') return 0;
      const start = Date.now();
      const timeout = opts && typeof opts.timeout === 'number' && opts.timeout > 0 ? Math.min(opts.timeout, 50) : 1;
      const sched = typeof setTimeout === 'function' ? setTimeout : fn => { Promise.resolve().then(fn); return 0; };
      return sched(() => {
        try {
          cb({
            didTimeout: false,
            timeRemaining() {
              return Math.max(0, 50 - (Date.now() - start));
            },
          });
        } catch (_) {}
      }, timeout);
    };
    const cic = function cancelIdleCallback(id) {
      if (typeof clearTimeout === 'function') clearTimeout(id);
    };
    try { globalThis.requestIdleCallback = ric; } catch (_) {}
    try { globalThis.cancelIdleCallback = cic; } catch (_) {}
    if (typeof window !== 'undefined' && window !== globalThis) {
      try { if (typeof window.requestIdleCallback !== 'function') window.requestIdleCallback = ric; } catch (_) {}
      try { if (typeof window.cancelIdleCallback !== 'function') window.cancelIdleCallback = cic; } catch (_) {}
    }
  }

  const isExtDoc =
    typeof window !== 'undefined' &&
    globalThis.location &&
    String(globalThis.location.protocol || '').endsWith('-extension:');
  const isServiceWorker =
    typeof window === 'undefined' &&
    typeof ServiceWorkerGlobalScope !== 'undefined' &&
    globalThis instanceof ServiceWorkerGlobalScope;

  // Embedded extension iframes inside regular web tabs (e.g. Bitwarden's
  // `webkit-extension://<id>/overlay/button.html` & `menu.html`) inherit the host
  // web tab's Safari User-Agent, whereas the extension background worker advertises
  // `Chrome/134.0.0.0 Safari/605.1.15`. Keep them consistent inside extension docs.
  if (isExtDoc && typeof navigator !== 'undefined') {
    try {
      const ua = String(navigator.userAgent || '');
      if (ua && !/Chrome\//.test(ua) && /Safari\//.test(ua)) {
        const patchedUa = ua.replace(/Safari\//, 'Chrome/134.0.0.0 Safari/');
        Object.defineProperty(navigator, 'userAgent', {
          get: () => patchedUa,
          configurable: true,
        });
      }
    } catch (_) {}
  }

  let root = globalThis.chrome || globalThis.browser;
  if (!root || typeof root !== 'object') {
    if (!isExtDoc && !isServiceWorker) return;
    // Ensure bare `chrome` / `browser` never throw ReferenceError in extension sub-frames
    // or during extension unload/disable transitions.
    root = {
      runtime: {
        id: (globalThis.location && globalThis.location.hostname) || '',
        lastError: undefined,
        getManifest: () => ({}),
        getURL: path => String(path || ''),
      },
    };
  }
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
  if (typeof window !== 'undefined' && window !== globalThis) {
    defineSafe(window, 'chrome', root);
    defineSafe(window, 'browser', root);
  }

  // WKWebExtension can expose `chrome` and `browser` as distinct wrapper objects.
  // Mirror every shimmed namespace onto both so webextension-polyfill (`browser.*`)
  // and direct `chrome.*` callers both see the shimmed APIs.
  const apiRoots = [];
  for (const candidate of [globalThis.chrome, globalThis.browser, root]) {
    if (candidate && typeof candidate === 'object' && !apiRoots.includes(candidate)) {
      keepRef(candidate);
      apiRoots.push(candidate);
    }
  }
  function defineOnRoots(key, value) {
    keepRef(value);
    for (const r of apiRoots) {
      defineSafe(r, key, value);
    }
  }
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

  // 1. chrome.storage gaps (Bitwarden uses storage.managed & storage.session.setAccessLevel;
  //    some contexts/content scripts also expose `chrome` before `chrome.storage` exists)
  if (!root.storage || typeof root.storage !== 'object') {
    const fallbackLocal = makeMemoryStorageArea(false);
    defineSafe(root, 'storage', {
      local: fallbackLocal,
      sync: fallbackLocal,
      session: makeMemoryStorageArea(false),
      managed: makeMemoryStorageArea(true),
      onChanged: makeEvent(),
    });
  }
  if (root.storage && typeof root.storage === 'object') {
    keepRef(root.storage);
    if (!root.storage.local) {
      defineSafe(root.storage, 'local', makeMemoryStorageArea(false));
    }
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
    if (!root.storage.onChanged) {
      defineSafe(root.storage, 'onChanged', makeEvent());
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
      defineSafe(act, 'openPopup', (_opts, cb) => {
        const callback = typeof _opts === 'function' ? _opts : cb;
        return resolveAsync(undefined, callback);
      });
    }
  }

  // 3. chrome.tabs / chrome.windows constants + MV2 tabs.executeScript / insertCSS guard
  const tabTargets = [];
  for (const r of apiRoots) {
    if (r.tabs && typeof r.tabs === 'object' && !tabTargets.includes(r.tabs)) {
      tabTargets.push(r.tabs);
    }
  }
  for (const tabsObj of tabTargets) {
    keepRef(tabsObj);
    defineSafe(tabsObj, 'TAB_ID_NONE', -1);
    const wrappedTabMethods = Object.create(null);
    let needsTabsProxy = false;
    for (const [mName, fallbackVal] of [
      ['executeScript', []],
      ['insertCSS', undefined],
      ['removeCSS', undefined],
    ]) {
      if (typeof tabsObj[mName] !== 'function') continue;
      const origTabFn = tabsObj[mName].bind(tabsObj);
      const wrappedTabFn = function () {
        const args = Array.from(arguments);
        const lastArg = args.length > 0 ? args[args.length - 1] : null;
        const hasCb = typeof lastArg === 'function';
        let cbCalled = false;
        if (hasCb) {
          args[args.length - 1] = function () {
            cbCalled = true;
            return lastArg.apply(this, arguments);
          };
        }
        try {
          const ret = origTabFn(...args);
          if (ret && typeof ret.then === 'function') {
            return ret.catch(() => {
              if (hasCb && !cbCalled) {
                cbCalled = true;
                try {
                  lastArg(fallbackVal);
                } catch (_) {}
              }
              return fallbackVal;
            });
          }
          return ret;
        } catch (_) {
          return resolveAsync(fallbackVal, hasCb ? lastArg : undefined);
        }
      };
      keepRef(origTabFn);
      keepRef(wrappedTabFn);
      wrappedTabMethods[mName] = wrappedTabFn;
      overrideMethod(tabsObj, mName, wrappedTabFn);
      try {
        if (tabsObj[mName] !== wrappedTabFn) needsTabsProxy = true;
      } catch (_) {
        needsTabsProxy = true;
      }
    }
    if (typeof tabsObj.sendMessage === 'function') {
      const origTabSend = tabsObj.sendMessage.bind(tabsObj);
      const wrappedTabSend = function (tabId, message, options, cb) {
        if (options && typeof options === 'object' && typeof options !== 'function') {
          const clean = Object.assign({}, options);
          if (clean.frameId == null) delete clean.frameId;
          if (clean.documentId == null) delete clean.documentId;
          if (Object.keys(clean).length === 0) {
            return typeof cb === 'function'
              ? origTabSend(tabId, message, cb)
              : origTabSend(tabId, message);
          }
          return typeof cb === 'function'
            ? origTabSend(tabId, message, clean, cb)
            : origTabSend(tabId, message, clean);
        }
        return origTabSend.apply(null, arguments);
      };
      keepRef(origTabSend);
      keepRef(wrappedTabSend);
      wrappedTabMethods.sendMessage = wrappedTabSend;
      overrideMethod(tabsObj, 'sendMessage', wrappedTabSend);
      try {
        if (tabsObj.sendMessage !== wrappedTabSend) needsTabsProxy = true;
      } catch (_) {
        needsTabsProxy = true;
      }
    }
    if (needsTabsProxy && typeof Proxy === 'function') {
      const tabsProxy = new Proxy(Object.create(null), {
        get(_t, prop) {
          if (typeof prop === 'string' && prop in wrappedTabMethods) {
            return wrappedTabMethods[prop];
          }
          if (prop === 'TAB_ID_NONE') {
            const v = tabsObj.TAB_ID_NONE;
            return v === undefined ? -1 : v;
          }
          const val = tabsObj[prop];
          return typeof val === 'function' ? val.bind(tabsObj) : val;
        },
        has(_t, prop) {
          return (
            (typeof prop === 'string' && prop in wrappedTabMethods) ||
            prop === 'TAB_ID_NONE' ||
            prop in tabsObj
          );
        },
      });
      keepRef(tabsProxy);
      for (const r of apiRoots) {
        try {
          if (r.tabs === tabsObj) overrideMethod(r, 'tabs', tabsProxy);
        } catch (_) {}
      }
    }
  }
  if (root.windows && typeof root.windows === 'object') {
    keepRef(root.windows);
    defineSafe(root.windows, 'WINDOW_ID_NONE', -1);
    defineSafe(root.windows, 'WINDOW_ID_CURRENT', -2);
  }

  // 3a. chrome.menus / contextMenus pattern sanitizer (WebKit rejects custom schemes like `abp:*`)
  const isValidWkMenuPattern = pat => {
    if (typeof pat !== 'string') return false;
    const p = pat.trim().toLowerCase();
    return (
      p === '<all_urls>' ||
      p.startsWith('http://') ||
      p.startsWith('https://') ||
      p.startsWith('*://') ||
      p.startsWith('file://') ||
      p.startsWith('ftp://')
    );
  };
  let noopMenuSeq = 1;
  const menuTargets = [];
  for (const r of apiRoots) {
    for (const mk of ['menus', 'contextMenus']) {
      if (r[mk] && typeof r[mk] === 'object' && !menuTargets.includes(r[mk])) {
        menuTargets.push(r[mk]);
      }
    }
  }
  for (const menuObj of menuTargets) {
    keepRef(menuObj);
    if (typeof menuObj.create === 'function') {
      const origCreate = menuObj.create.bind(menuObj);
      const wrappedCreate = function (createProps, cb) {
        if (!createProps || typeof createProps !== 'object') {
          return origCreate(createProps, cb);
        }
        const nextProps = Object.assign({}, createProps);
        for (const field of ['targetUrlPatterns', 'documentUrlPatterns']) {
          if (Array.isArray(nextProps[field]) && nextProps[field].length > 0) {
            const valid = nextProps[field].filter(isValidWkMenuPattern);
            if (valid.length === 0) {
              const fakeId = nextProps.id != null ? nextProps.id : `wb-menu-noop-${noopMenuSeq++}`;
              if (typeof cb === 'function') {
                try { cb(); } catch (_) {}
              }
              return fakeId;
            }
            nextProps[field] = valid;
          }
        }
        try {
          const ret = typeof cb === 'function' ? origCreate(nextProps, cb) : origCreate(nextProps);
          if (ret && typeof ret.catch === 'function') {
            return ret.catch(() => (nextProps.id != null ? nextProps.id : `wb-menu-noop-${noopMenuSeq++}`));
          }
          return ret;
        } catch (_) {
          const fakeId = nextProps.id != null ? nextProps.id : `wb-menu-noop-${noopMenuSeq++}`;
          if (typeof cb === 'function') {
            try { cb(); } catch (__) {}
          }
          return fakeId;
        }
      };
      keepRef(origCreate);
      keepRef(wrappedCreate);
      overrideMethod(menuObj, 'create', wrappedCreate);
    }
    if (typeof menuObj.update === 'function') {
      const origUpdate = menuObj.update.bind(menuObj);
      const wrappedUpdate = function (id, updateProps, cb) {
        if (!updateProps || typeof updateProps !== 'object') {
          return origUpdate(id, updateProps, cb);
        }
        const nextProps = Object.assign({}, updateProps);
        for (const field of ['targetUrlPatterns', 'documentUrlPatterns']) {
          if (Array.isArray(nextProps[field]) && nextProps[field].length > 0) {
            const valid = nextProps[field].filter(isValidWkMenuPattern);
            if (valid.length === 0) {
              return resolveAsync(undefined, cb);
            }
            nextProps[field] = valid;
          }
        }
        try {
          const ret = typeof cb === 'function' ? origUpdate(id, nextProps, cb) : origUpdate(id, nextProps);
          if (ret && typeof ret.catch === 'function') {
            return ret.catch(() => undefined);
          }
          return ret;
        } catch (_) {
          return resolveAsync(undefined, cb);
        }
      };
      keepRef(origUpdate);
      keepRef(wrappedUpdate);
      overrideMethod(menuObj, 'update', wrappedUpdate);
    }
  }

  // 3a2. Firefox MV2 browser.contentScripts.register() shim (used by uBlock Origin vapi-scripting.js)
  const normalizeExtRelFile = f => String(f || '').trim().replace(/^(?:\.\/|\/)+/, '');
  const ensureContentCompatFirst = files => {
    const cleaned = files.map(normalizeExtRelFile).filter(Boolean);
    if (cleaned.length > 0 && !cleaned.includes('__wb_content_compat.js')) {
      cleaned.unshift('__wb_content_compat.js');
    }
    return cleaned;
  };
  const ensureMainIdleCompatFirst = files => {
    const cleaned = files.map(normalizeExtRelFile).filter(Boolean);
    if (cleaned.length > 0 && !cleaned.includes('__wb_main_idle_compat.js')) {
      cleaned.unshift('__wb_main_idle_compat.js');
    }
    return cleaned;
  };
  if (!root.contentScripts) {
    let csSeq = 1;
    const inlineRegistrations = new Map();
    const recentInlineInjections = new Map();
    let inlineHookInstalled = false;
    const escapeRe = s => String(s).replace(/[.+?^${}()|[\]\\]/g, '\\$&');
    const matchPatternToRegex = pat => {
      const raw = String(pat || '').trim();
      if (!raw) return null;
      if (raw === '<all_urls>') return /^(?:https?|wss?|file|ftp):\/\//i;
      const m = raw.match(/^(\*|https?|wss?|file|ftp):\/\/(\*|\*\.[^/*]+|[^/*]*)(\/.*)$/i);
      if (!m) {
        const escaped = escapeRe(raw).replace(/\*/g, '.*');
        try {
          return new RegExp('^' + escaped + '$', 'i');
        } catch (_) {
          return null;
        }
      }
      const scheme = m[1].toLowerCase();
      const host = m[2];
      const path = m[3];
      const schemeRe = scheme === '*' ? 'https?' : escapeRe(scheme);
      let hostRe;
      if (host === '*') {
        hostRe = '[^/?#]+';
      } else if (host.startsWith('*.')) {
        const base = host.slice(2);
        const hasPort = base.includes(':');
        hostRe = '(?:[^/?#.]+\\.)*' + escapeRe(base) + (hasPort ? '' : '(?::\\d+)?');
      } else {
        const hasPort = host.includes(':');
        hostRe = escapeRe(host) + (hasPort ? '' : '(?::\\d+)?');
      }
      const pathRe = escapeRe(path).replace(/\*/g, '.*');
      try {
        return new RegExp('^' + schemeRe + '://' + hostRe + pathRe + '$', 'i');
      } catch (_) {
        return null;
      }
    };
    const urlMatchesReg = (url, reg) => {
      if (!url || (!url.startsWith('http://') && !url.startsWith('https://'))) return false;
      const matched = reg.matchRegexes.some(rx => rx && rx.test(url));
      if (!matched) return false;
      if (reg.excludeRegexes.some(rx => rx && rx.test(url))) return false;
      return true;
    };
    const injectInlineForTab = (tabId, url) => {
      if (typeof tabId !== 'number' || tabId < 0 || !url || inlineRegistrations.size === 0) return;
      const now = Date.now();
      const dedupKey = `${tabId}|${url}`;
      const prevAt = recentInlineInjections.get(dedupKey) || 0;
      if (now - prevAt < 350) return;
      if (recentInlineInjections.size > 256) {
        for (const [k, ts] of recentInlineInjections.entries()) {
          if (now - ts >= 1000) recentInlineInjections.delete(k);
        }
      }
      recentInlineInjections.set(dedupKey, now);
      const tabsApi = (root && root.tabs) || (globalThis.browser && globalThis.browser.tabs);
      if (!tabsApi) return;
      for (const reg of inlineRegistrations.values()) {
        if (!urlMatchesReg(url, reg)) continue;
        for (const cssCode of reg.cssCodes) {
          if (typeof tabsApi.insertCSS === 'function') {
            try {
              const r = tabsApi.insertCSS(tabId, { code: cssCode, allFrames: reg.allFrames, runAt: reg.runAt });
              if (r && typeof r.catch === 'function') r.catch(() => {});
            } catch (_) {}
          }
        }
        for (const jsCode of reg.jsCodes) {
          if (typeof tabsApi.executeScript === 'function') {
            try {
              const r = tabsApi.executeScript(tabId, { code: jsCode, allFrames: reg.allFrames, runAt: reg.runAt });
              if (r && typeof r.catch === 'function') r.catch(() => {});
            } catch (_) {}
          }
        }
      }
    };
    const ensureInlineHooks = () => {
      if (inlineHookInstalled) return;
      inlineHookInstalled = true;
      const navApi = (root && root.webNavigation) || (globalThis.browser && globalThis.browser.webNavigation);
      if (navApi && navApi.onCommitted && typeof navApi.onCommitted.addListener === 'function') {
        try {
          navApi.onCommitted.addListener(d => {
            if (d && d.frameId === 0) injectInlineForTab(d.tabId, d.url);
          });
        } catch (_) {}
      }
      const tabsApi = (root && root.tabs) || (globalThis.browser && globalThis.browser.tabs);
      if (tabsApi && tabsApi.onUpdated && typeof tabsApi.onUpdated.addListener === 'function') {
        try {
          tabsApi.onUpdated.addListener((tabId, info, tab) => {
            if (info && info.status === 'loading' && (info.url || (tab && tab.url))) {
              injectInlineForTab(tabId, info.url || (tab && tab.url));
            }
          });
        } catch (_) {}
      }
    };
    defineOnRoots('contentScripts', {
      register(options) {
        const opts = options && typeof options === 'object' ? options : {};
        const csId = `wb-cs-${csSeq++}`;
        const scripting =
          (root && root.scripting) || (globalThis.browser && globalThis.browser.scripting);
        const isMainWorld = String(opts.world || '').toUpperCase() === 'MAIN';
        const rawJsFiles = Array.isArray(opts.js)
          ? opts.js.filter(x => x && typeof x.file === 'string').map(x => normalizeExtRelFile(x.file)).filter(Boolean)
          : [];
        const jsFiles = isMainWorld
          ? ensureMainIdleCompatFirst(rawJsFiles)
          : ensureContentCompatFirst(rawJsFiles);
        const cssFiles = Array.isArray(opts.css)
          ? opts.css.filter(x => x && typeof x.file === 'string').map(x => normalizeExtRelFile(x.file)).filter(Boolean)
          : [];
        const jsCodes = Array.isArray(opts.js)
          ? opts.js.filter(x => x && typeof x.code === 'string').map(x => x.code)
          : [];
        const cssCodes = Array.isArray(opts.css)
          ? opts.css.filter(x => x && typeof x.code === 'string').map(x => x.code)
          : [];
        const hasInlineCode = jsCodes.length > 0 || cssCodes.length > 0;
        const hasFiles = jsFiles.length > 0 || cssFiles.length > 0;
        let registeredInline = false;
        let registeredFilePromise = null;

        if (hasInlineCode && Array.isArray(opts.matches) && opts.matches.length > 0) {
          ensureInlineHooks();
          inlineRegistrations.set(csId, {
            matchRegexes: opts.matches.map(matchPatternToRegex).filter(Boolean),
            excludeRegexes: (Array.isArray(opts.excludeMatches) ? opts.excludeMatches : [])
              .map(matchPatternToRegex)
              .filter(Boolean),
            jsCodes,
            cssCodes,
            allFrames: Boolean(opts.allFrames),
            runAt: typeof opts.runAt === 'string' ? opts.runAt : 'document_start',
          });
          registeredInline = true;
        }
        if (
          scripting &&
          typeof scripting.registerContentScripts === 'function' &&
          hasFiles &&
          Array.isArray(opts.matches) &&
          opts.matches.length > 0
        ) {
          const reg = { id: csId, matches: opts.matches };
          if (jsFiles.length > 0) reg.js = jsFiles;
          if (cssFiles.length > 0) reg.css = cssFiles;
          if (Array.isArray(opts.excludeMatches) && opts.excludeMatches.length > 0) {
            reg.excludeMatches = opts.excludeMatches;
          }
          if (typeof opts.allFrames === 'boolean') reg.allFrames = opts.allFrames;
          if (typeof opts.runAt === 'string') reg.runAt = opts.runAt;
          if (typeof opts.matchAboutBlank === 'boolean') reg.matchAboutBlank = opts.matchAboutBlank;
          if (typeof opts.world === 'string') reg.world = opts.world;
          try {
            registeredFilePromise = Promise.resolve(scripting.registerContentScripts([reg]))
              .then(() => true)
              .catch(() => false);
          } catch (_) {
            registeredFilePromise = Promise.resolve(false);
          }
        }
        const makeHandle = fileRegistered => ({
          unregister() {
            if (registeredInline) {
              inlineRegistrations.delete(csId);
            }
            if (fileRegistered && scripting && typeof scripting.unregisterContentScripts === 'function') {
              try {
                return Promise.resolve(
                  scripting.unregisterContentScripts({ ids: [csId] })
                ).catch(() => undefined);
              } catch (_) {}
            }
            return Promise.resolve();
          },
        });
        if (registeredFilePromise) {
          return registeredFilePromise.then(makeHandle);
        }
        return Promise.resolve(makeHandle(false));
      },
    });
  }

  // Normalize leading slashes on chrome.scripting file paths and inject content prelude for ISOLATED scripts.
  const scriptingTargets = [];
  for (const r of apiRoots) {
    if (r.scripting && typeof r.scripting === 'object' && !scriptingTargets.includes(r.scripting)) {
      scriptingTargets.push(r.scripting);
    }
  }
  for (const sc of scriptingTargets) {
    keepRef(sc);
    const normalizeScriptingItems = (scripts, stripFallback) =>
      Array.isArray(scripts)
        ? scripts.map(s => {
            if (!s || typeof s !== 'object') return s;
            const copy = Object.assign({}, s);
            if (stripFallback && 'matchOriginAsFallback' in copy) {
              delete copy.matchOriginAsFallback;
            }
            const isMainWorld = String(copy.world || '').toUpperCase() === 'MAIN';
            if (Array.isArray(copy.js)) {
              const normJs = copy.js.map(normalizeExtRelFile).filter(Boolean);
              copy.js = isMainWorld
                ? ensureMainIdleCompatFirst(normJs)
                : ensureContentCompatFirst(normJs);
            }
            if (Array.isArray(copy.css)) {
              copy.css = copy.css.map(normalizeExtRelFile).filter(Boolean);
            }
            return copy;
          })
        : scripts;

    for (const regMethod of ['registerContentScripts', 'updateContentScripts']) {
      if (typeof sc[regMethod] !== 'function') continue;
      const origReg = sc[regMethod].bind(sc);
      const wrappedReg = function (scripts, cb) {
        const nextScripts = normalizeScriptingItems(scripts, false);
        const invokeWithRetry = () => {
          const res = typeof cb === 'function' ? origReg(nextScripts, cb) : origReg(nextScripts);
          if (res && typeof res.then === 'function' && typeof cb !== 'function') {
            return res.catch(err => {
              const stripped = normalizeScriptingItems(scripts, true);
              return origReg(stripped).catch(() => Promise.reject(err));
            });
          }
          return res;
        };
        try {
          return invokeWithRetry();
        } catch (err) {
          const stripped = normalizeScriptingItems(scripts, true);
          return typeof cb === 'function' ? origReg(stripped, cb) : origReg(stripped);
        }
      };
      keepRef(origReg);
      keepRef(wrappedReg);
      overrideMethod(sc, regMethod, wrappedReg);
    }
    if (typeof sc.executeScript === 'function') {
      const origExec = sc.executeScript.bind(sc);
      const wrappedExec = function (details, cb) {
        let nextDetails = details;
        if (details && typeof details === 'object' && Array.isArray(details.files)) {
          const normFiles = details.files.map(normalizeExtRelFile).filter(Boolean);
          const isMainWorld = String(details.world || '').toUpperCase() === 'MAIN';
          const filesWithCompat = isMainWorld
            ? ensureMainIdleCompatFirst(normFiles)
            : ensureContentCompatFirst(normFiles);
          nextDetails = Object.assign({}, details, { files: filesWithCompat });
        }
        return typeof cb === 'function' ? origExec(nextDetails, cb) : origExec(nextDetails);
      };
      keepRef(origExec);
      keepRef(wrappedExec);
      overrideMethod(sc, 'executeScript', wrappedExec);
    }
    if (typeof sc.insertCSS === 'function') {
      const origCss = sc.insertCSS.bind(sc);
      const wrappedCss = function (details, cb) {
        const nextDetails =
          details && typeof details === 'object' && Array.isArray(details.files)
            ? Object.assign({}, details, {
                files: details.files.map(normalizeExtRelFile).filter(Boolean),
              })
            : details;
        return typeof cb === 'function' ? origCss(nextDetails, cb) : origCss(nextDetails);
      };
      keepRef(origCss);
      keepRef(wrappedCss);
      overrideMethod(sc, 'insertCSS', wrappedCss);
    }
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

  // 3c. chrome.webRequest missing events + MV2 webRequestBlocking -> DNR bridge
  const wrTargets = [];
  for (const r of apiRoots) {
    if (r.webRequest && typeof r.webRequest === 'object' && !wrTargets.includes(r.webRequest)) {
      wrTargets.push(r.webRequest);
    }
  }
  const WR_STRIPPED_SPECS = new Set(['blocking', 'asyncBlocking', 'extraHeaders', 'requestBody']);
  const WR_DNR_BASE_ID = 900000;
  const WR_DNR_MAX_RULES = 500;
  let wrDnrNextSlot = 0;
  const wrDnrRuleCache = new Map();
  const wrPathSeenAllowed = new Set();
  const wrPathBlockCounts = new Map();
  const wrPendingRules = new Map();
  const wrPendingRemovals = new Set();
  let wrFlushTimer = null;
  let wrLastFlushAt = 0;
  const WR_RESOURCE_TYPES = new Set([
    'main_frame',
    'sub_frame',
    'stylesheet',
    'script',
    'image',
    'font',
    'object',
    'xmlhttprequest',
    'ping',
    'media',
    'websocket',
    'other',
  ]);
  const toSafeDnrUrlFilter = (rawStr, maxLen) => {
    const s = String(rawStr || '');
    if (!s) return '';
    const limit = Math.min(s.length, maxLen || 180);
    let cut = limit;
    for (let i = 0; i < limit; i++) {
      const code = s.charCodeAt(i);
      // DNR urlFilter treats '*', '|', '^' as metacharacters with no backslash escape.
      if (
        code === 42 /* * */ ||
        code === 124 /* | */ ||
        code === 94 /* ^ */ ||
        code <= 32 ||
        code === 127
      ) {
        cut = i;
        break;
      }
    }
    const prefix = s.slice(0, cut);
    if (prefix.length < 12 || !prefix.includes('://')) return '';
    return '|' + prefix;
  };
  const extractExtensionPathFromUrl = raw => {
    const s = String(raw || '').trim();
    if (!s) return '';
    if (s.startsWith('/')) {
      return /^\/[^\s\x00-\x1f]*$/.test(s) ? s : '';
    }
    const lower = s.toLowerCase();
    if (
      lower.startsWith('webkit-extension://') ||
      lower.startsWith('safari-web-extension://') ||
      lower.startsWith('chrome-extension://') ||
      lower.startsWith('moz-extension://')
    ) {
      try {
        const u = new URL(s);
        const path = (u.pathname || '/') + (u.search || '');
        return path.startsWith('/') && !/[\s\x00-\x1f]/.test(path) ? path : '';
      } catch (_) {
        const afterScheme = s.indexOf('://');
        if (afterScheme < 0) return '';
        const slash = s.indexOf('/', afterScheme + 3);
        if (slash < 0) return '';
        const path = s.slice(slash);
        return path.startsWith('/') && !/[\s\x00-\x1f]/.test(path) ? path : '';
      }
    }
    return '';
  };
  const buildSafeDnrAction = decision => {
    if (!decision || typeof decision !== 'object') return null;
    if (decision.cancel === true) {
      return { action: { type: 'block' }, actionKey: 'block' };
    }
    if (typeof decision.redirectUrl === 'string' && decision.redirectUrl.trim()) {
      const redir = decision.redirectUrl.trim();
      const extPath = extractExtensionPathFromUrl(redir);
      if (extPath) {
        return {
          action: { type: 'redirect', redirect: { extensionPath: extPath } },
          actionKey: `ext:${extPath}`,
        };
      }
      if (
        (redir.startsWith('https://') ||
          redir.startsWith('http://') ||
          redir.startsWith('data:')) &&
        !/[\s\x00-\x1f]/.test(redir)
      ) {
        return {
          action: { type: 'redirect', redirect: { url: redir } },
          actionKey: `url:${redir}`,
        };
      }
      return { action: { type: 'block' }, actionKey: 'block' };
    }
    return null;
  };
  const getOriginPath = url => {
    try {
      const u = new URL(url);
      if (u.protocol !== 'http:' && u.protocol !== 'https:') return null;
      return { originPath: `${u.protocol}//${u.host}${u.pathname}`, hasSearch: Boolean(u.search) };
    } catch (_) {
      return null;
    }
  };
  const markPathAllowed = url => {
    if (!url || (!url.startsWith('http://') && !url.startsWith('https://'))) return;
    const parsed = getOriginPath(url);
    if (!parsed) return;
    if (wrPathSeenAllowed.size > 2048) wrPathSeenAllowed.clear();
    wrPathSeenAllowed.add(parsed.originPath);
  };
  const flushWrDnrBatch = () => {
    wrFlushTimer = null;
    if (wrPendingRules.size === 0 && wrPendingRemovals.size === 0) return;
    const dnr =
      (root && root.declarativeNetRequest) ||
      (globalThis.browser && globalThis.browser.declarativeNetRequest);
    if (!dnr || typeof dnr.updateSessionRules !== 'function') {
      wrPendingRules.clear();
      wrPendingRemovals.clear();
      return;
    }
    const removeRuleIds = Array.from(wrPendingRemovals);
    const addRules = Array.from(wrPendingRules.values());
    wrPendingRemovals.clear();
    wrPendingRules.clear();
    wrLastFlushAt = Date.now();
    try {
      const res = dnr.updateSessionRules({ removeRuleIds, addRules });
      if (res && typeof res.catch === 'function') res.catch(() => {});
    } catch (_) {}
  };
  const scheduleWrDnrFlush = () => {
    if (wrFlushTimer !== null) return;
    const waitMs = Math.max(350, 1000 - (Date.now() - wrLastFlushAt));
    wrFlushTimer = setTimeout(flushWrDnrBatch, waitMs);
  };
  function pushDnrRuleFromBlockingResponse(details, decision) {
    if (!decision || typeof decision !== 'object') return;
    const url = details && typeof details.url === 'string' ? details.url : '';
    if (!url || (!url.startsWith('http://') && !url.startsWith('https://'))) return;
    const dnr = (root && root.declarativeNetRequest) || (globalThis.browser && globalThis.browser.declarativeNetRequest);
    if (!dnr || typeof dnr.updateSessionRules !== 'function') return;
    const built = buildSafeDnrAction(decision);
    if (!built) return;
    const parsed = getOriginPath(url);
    if (!parsed) return;
    let patternKey;
    let urlFilter;
    if (!parsed.hasSearch) {
      patternKey = parsed.originPath;
      urlFilter = toSafeDnrUrlFilter(parsed.originPath, 180);
    } else {
      if (wrPathBlockCounts.size > 2048) wrPathBlockCounts.clear();
      const count = (wrPathBlockCounts.get(parsed.originPath) || 0) + 1;
      wrPathBlockCounts.set(parsed.originPath, count);
      if (!wrPathSeenAllowed.has(parsed.originPath) && count >= 2) {
        patternKey = parsed.originPath;
        urlFilter = toSafeDnrUrlFilter(parsed.originPath, 180);
      } else if (count <= 2) {
        patternKey = url;
        urlFilter = toSafeDnrUrlFilter(url, 180);
      } else {
        return;
      }
    }
    if (!urlFilter) return;
    const resType =
      details && typeof details.type === 'string' && WR_RESOURCE_TYPES.has(details.type)
        ? details.type
        : '';
    const cacheKey = `${built.actionKey}|${resType}|${patternKey}`;
    if (wrDnrRuleCache.has(cacheKey)) return;
    const ruleId = WR_DNR_BASE_ID + (wrDnrNextSlot % WR_DNR_MAX_RULES);
    wrDnrNextSlot++;
    for (const [k, existingId] of wrDnrRuleCache.entries()) {
      if (existingId === ruleId) {
        wrDnrRuleCache.delete(k);
        break;
      }
    }
    wrDnrRuleCache.set(cacheKey, ruleId);
    const condition = { urlFilter };
    if (resType) {
      condition.resourceTypes = [resType];
    }
    wrPendingRemovals.add(ruleId);
    wrPendingRules.set(ruleId, { id: ruleId, priority: 1, action: built.action, condition });
    scheduleWrDnrFlush();
  }
  for (const wr of wrTargets) {
    keepRef(wr);
    if (!wr.onAuthRequired) {
      defineSafe(wr, 'onAuthRequired', makeEvent());
    }
    defineSafe(wr, 'MAX_HANDLER_BEHAVIOR_CHANGED_CALLS_PER_10_MINUTES', 20);
    defineSafe(wr, 'handlerBehaviorChanged', cb => resolveAsync(undefined, cb));
    for (const evName of [
      'onBeforeRequest',
      'onBeforeSendHeaders',
      'onHeadersReceived',
      'onResponseStarted',
      'onCompleted',
      'onErrorOccurred',
    ]) {
      const evObj = wr[evName];
      if (!evObj || typeof evObj !== 'object' || typeof evObj.addListener !== 'function') continue;
      keepRef(evObj);
      const origAdd = evObj.addListener.bind(evObj);
      const origRemove = typeof evObj.removeListener === 'function' ? evObj.removeListener.bind(evObj) : null;
      const origHas = typeof evObj.hasListener === 'function' ? evObj.hasListener.bind(evObj) : null;
      const listenerMap = new WeakMap();
      const isBlockableEvent =
        evName === 'onBeforeRequest' ||
        evName === 'onBeforeSendHeaders' ||
        evName === 'onHeadersReceived';
      const wrappedAdd = function (callback, filter, extraInfoSpec) {
        if (typeof callback !== 'function') return;
        const specs = Array.isArray(extraInfoSpec) ? extraInfoSpec : [];
        const wantsBlocking = specs.includes('blocking') || specs.includes('asyncBlocking');
        const cleanedSpecs = specs.filter(s => typeof s === 'string' && !WR_STRIPPED_SPECS.has(s));
        let targetCb = callback;
        if (wantsBlocking && isBlockableEvent) {
          targetCb = function (details) {
            try {
              const ret = callback(details);
              const handleResult = val => {
                if (val && typeof val === 'object' && (val.cancel === true || (typeof val.redirectUrl === 'string' && val.redirectUrl.trim()))) {
                  pushDnrRuleFromBlockingResponse(details, val);
                } else if (evName === 'onBeforeRequest' && details && typeof details.url === 'string') {
                  markPathAllowed(details.url);
                }
              };
              if (ret && typeof ret.then === 'function') {
                ret.then(handleResult, () => {});
              } else {
                handleResult(ret);
              }
            } catch (_) {}
          };
          listenerMap.set(callback, targetCb);
        }
        const safeFilter = filter && typeof filter === 'object' ? filter : { urls: ['<all_urls>'] };
        try {
          if (cleanedSpecs.length > 0) {
            return origAdd(targetCb, safeFilter, cleanedSpecs);
          }
          return origAdd(targetCb, safeFilter);
        } catch (_) {
          try {
            return origAdd(targetCb, safeFilter);
          } catch (__) {
            try {
              return origAdd(targetCb, { urls: ['<all_urls>'] });
            } catch (___) {}
          }
        }
      };
      keepRef(origAdd);
      keepRef(wrappedAdd);
      overrideMethod(evObj, 'addListener', wrappedAdd);
      if (origRemove) {
        const wrappedRemove = function (callback) {
          const mapped = listenerMap.get(callback) || callback;
          listenerMap.delete(callback);
          try {
            return origRemove(mapped);
          } catch (_) {}
        };
        keepRef(origRemove);
        keepRef(wrappedRemove);
        overrideMethod(evObj, 'removeListener', wrappedRemove);
      }
      if (origHas) {
        const wrappedHas = function (callback) {
          const mapped = listenerMap.get(callback) || callback;
          try {
            return origHas(mapped);
          } catch (_) {
            return false;
          }
        };
        keepRef(origHas);
        keepRef(wrappedHas);
        overrideMethod(evObj, 'hasListener', wrappedHas);
      }
    }
  }

  // 3e. chrome.declarativeNetRequest.updateSessionRules / updateDynamicRules sanitizer
  //     Apple's WKWebExtension rejects modifyHeaders rules containing Fetch Metadata or
  //     Client Hints headers (e.g. `sec-fetch-site` used by Video Download Helper), which
  //     causes the entire updateSessionRules() call to fail and aborts video downloads.
  const DNR_UNSUPPORTED_HEADERS = new Set([
    'priority',
    'upgrade-insecure-requests',
    'dnt',
    'pragma',
    'te',
    'connection',
    'keep-alive',
    'host',
    'content-length',
    'transfer-encoding',
    'accept-encoding',
    'proxy-connection',
    'expect',
  ]);
  const isDnrHeaderUnsupported = (name, extraBlocked) => {
    if (typeof name !== 'string') return false;
    const h = name.trim().toLowerCase();
    if (!h) return true;
    if (h.startsWith('sec-fetch-') || h.startsWith('sec-ch-')) return true;
    if (DNR_UNSUPPORTED_HEADERS.has(h)) return true;
    return !!(extraBlocked && extraBlocked.has(h));
  };
  const sanitizeDnrAddRules = (rules, extraBlocked) => {
    if (!Array.isArray(rules)) return rules;
    const out = [];
    for (const rule of rules) {
      if (!rule || typeof rule !== 'object') continue;
      if (rule.action && rule.action.type === 'modifyHeaders') {
        const nextAction = Object.assign({}, rule.action);
        if (Array.isArray(nextAction.requestHeaders)) {
          nextAction.requestHeaders = nextAction.requestHeaders.filter(
            h => h && !isDnrHeaderUnsupported(h.header, extraBlocked)
          );
          if (nextAction.requestHeaders.length === 0) delete nextAction.requestHeaders;
        }
        if (Array.isArray(nextAction.responseHeaders)) {
          nextAction.responseHeaders = nextAction.responseHeaders.filter(
            h => h && !isDnrHeaderUnsupported(h.header, extraBlocked)
          );
          if (nextAction.responseHeaders.length === 0) delete nextAction.responseHeaders;
        }
        const hasReq = Array.isArray(nextAction.requestHeaders) && nextAction.requestHeaders.length > 0;
        const hasResp = Array.isArray(nextAction.responseHeaders) && nextAction.responseHeaders.length > 0;
        if (!hasReq && !hasResp) continue;
        out.push(Object.assign({}, rule, { action: nextAction }));
      } else if (rule.action && rule.action.type === 'redirect') {
        const redirObj = rule.action.redirect;
        if (!redirObj || typeof redirObj !== 'object') continue;
        if (typeof redirObj.url === 'string') {
          const extPath = extractExtensionPathFromUrl(redirObj.url);
          if (extPath) {
            out.push(
              Object.assign({}, rule, {
                action: Object.assign({}, rule.action, {
                  redirect: { extensionPath: extPath },
                }),
              })
            );
            continue;
          }
          if (!redirObj.url.trim()) continue;
        }
        out.push(rule);
      } else {
        out.push(rule);
      }
    }
    return out;
  };
  const extractRejectedDnrHeader = err => {
    const msg = err && err.message ? String(err.message) : String(err || '');
    const m = msg.match(/header\s+[`'"]([^`'"]+)[`'"]/i);
    return m && m[1] ? m[1].trim().toLowerCase() : '';
  };
  const dnrTargets = [];
  for (const r of apiRoots) {
    if (
      r.declarativeNetRequest &&
      typeof r.declarativeNetRequest === 'object' &&
      !dnrTargets.includes(r.declarativeNetRequest)
    ) {
      dnrTargets.push(r.declarativeNetRequest);
    }
  }
  const isDnrLoadFailure = err => {
    const msg = err && err.message ? String(err.message) : String(err || '');
    return /unable to load declarativeNetRequest rules/i.test(msg);
  };
  for (const dnr of dnrTargets) {
    keepRef(dnr);
    for (const methodName of ['updateSessionRules', 'updateDynamicRules']) {
      if (typeof dnr[methodName] !== 'function') continue;
      const origFn = dnr[methodName].bind(dnr);
      let dnrQueue = Promise.resolve();
      const activeRuleIds = new Set();
      const wrappedDnrUpdate = function (options, cb) {
        const baseOpts = options && typeof options === 'object' ? options : {};
        const runSerialized = () => {
          const extraBlocked = new Set();
          const attempt = (triesLeft, loadRetriesLeft) => {
            const nextOpts = Object.assign({}, baseOpts);
            if (Array.isArray(baseOpts.addRules)) {
              nextOpts.addRules = sanitizeDnrAddRules(baseOpts.addRules, extraBlocked);
              if (nextOpts.addRules.length === 0) delete nextOpts.addRules;
            }
            if (Array.isArray(baseOpts.removeRuleIds) && (methodName === 'updateSessionRules' || activeRuleIds.size > 0)) {
              const filteredRem = baseOpts.removeRuleIds.filter(id => activeRuleIds.has(id));
              if (filteredRem.length > 0) {
                nextOpts.removeRuleIds = filteredRem;
              } else {
                delete nextOpts.removeRuleIds;
              }
            }
            const hasAdd = Array.isArray(nextOpts.addRules) && nextOpts.addRules.length > 0;
            const hasRem = Array.isArray(nextOpts.removeRuleIds) && nextOpts.removeRuleIds.length > 0;
            if (!hasAdd && !hasRem) {
              return Promise.resolve(undefined);
            }
            const trackSuccess = () => {
              if (Array.isArray(nextOpts.removeRuleIds)) {
                for (const id of nextOpts.removeRuleIds) activeRuleIds.delete(id);
              }
              if (Array.isArray(nextOpts.addRules)) {
                for (const r of nextOpts.addRules) {
                  if (r && typeof r.id === 'number') activeRuleIds.add(r.id);
                }
              }
            };
            const handleError = err => {
              const badHdr = extractRejectedDnrHeader(err);
              if (badHdr && triesLeft > 0 && !extraBlocked.has(badHdr)) {
                extraBlocked.add(badHdr);
                return attempt(triesLeft - 1, loadRetriesLeft);
              }
              if (isDnrLoadFailure(err)) {
                if (loadRetriesLeft > 0) {
                  return new Promise(r => setTimeout(r, 120)).then(() =>
                    attempt(triesLeft, loadRetriesLeft - 1)
                  );
                }
                // WebKit's WKContentRuleListStore can reject remove-only or modifyHeaders
                // session updates; clear tracked IDs and resolve so downloads aren't aborted.
                if (Array.isArray(nextOpts.removeRuleIds)) {
                  for (const id of nextOpts.removeRuleIds) activeRuleIds.delete(id);
                }
                const onlyModifyHeaders =
                  !hasAdd ||
                  nextOpts.addRules.every(r => r && r.action && r.action.type === 'modifyHeaders');
                if (!hasAdd || onlyModifyHeaders) {
                  return undefined;
                }
              }
              throw err;
            };
            let ret;
            try {
              ret = origFn(nextOpts);
            } catch (err) {
              try {
                return Promise.resolve(handleError(err));
              } catch (rethrow) {
                return Promise.reject(rethrow);
              }
            }
            if (ret && typeof ret.then === 'function') {
              return ret.then(
                val => {
                  trackSuccess();
                  return val;
                },
                err => handleError(err)
              );
            }
            trackSuccess();
            return Promise.resolve(ret);
          };
          return attempt(8, 1);
        };
        const p = dnrQueue.then(runSerialized, runSerialized);
        dnrQueue = p.catch(() => {});
        if (typeof cb === 'function') {
          p.then(
            val => {
              try { cb(val); } catch (_) {}
            },
            () => {
              try { cb(undefined); } catch (_) {}
            }
          );
          return;
        }
        return p;
      };
      keepRef(origFn);
      keepRef(wrappedDnrUpdate);
      overrideMethod(dnr, methodName, wrappedDnrUpdate);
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
    defineOnRoots('declarativeContent', {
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
    if (typeof rt.getURL === 'function') {
      const origGetURL = rt.getURL.bind(rt);
      const getExtBaseUrl = () => {
        try {
          const u = origGetURL('/');
          if (typeof u === 'string' && u) return u.endsWith('/') ? u : u + '/';
        } catch (_) {}
        try {
          const o = globalThis.location && globalThis.location.origin;
          if (o && o !== 'null') return o.endsWith('/') ? o : o + '/';
        } catch (_) {}
        return '';
      };
      const wrappedGetURL = function (path) {
        const raw = path == null ? '' : String(path);
        if (raw === '' || raw === '/') {
          const base = getExtBaseUrl();
          if (base) return base;
        }
        try {
          const res = origGetURL(raw);
          if (typeof res === 'string' && res.length > 0) return res;
        } catch (_) {}
        const base = getExtBaseUrl();
        if (!base) return raw;
        return base + raw.replace(/^\/+/, '');
      };
      keepRef(origGetURL);
      keepRef(wrappedGetURL);
      overrideMethod(rt, 'getURL', wrappedGetURL);
    }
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

    // Normalize 2-argument runtime.sendMessage(extensionId, message) for self-messages.
    if (typeof rt.sendMessage === 'function') {
      const origSend = rt.sendMessage.bind(rt);
      const wrappedSend = function (first) {
        if (typeof first === 'string' && rt.id && first === rt.id && arguments.length >= 2) {
          return origSend.apply(null, Array.prototype.slice.call(arguments, 1));
        }
        return origSend.apply(null, arguments);
      };
      keepRef(origSend);
      keepRef(wrappedSend);
      overrideMethod(rt, 'sendMessage', wrappedSend);
    }
  }

  // 4a. Patch runtime.onMessage so missing sender.frameId defaults to 0 (WebKit omits
  // sender.frameId on many messages, causing extensions like Proton Pass to ignore frames).
  const seenOnMessage = new Set();
  for (const rt of runtimeTargets) {
    const onMsg = rt.onMessage;
    if (!onMsg || typeof onMsg !== 'object' || seenOnMessage.has(onMsg)) continue;
    if (typeof onMsg.addListener !== 'function') continue;
    seenOnMessage.add(onMsg);
    keepRef(onMsg);
    const origAdd = onMsg.addListener.bind(onMsg);
    const origRemove = typeof onMsg.removeListener === 'function' ? onMsg.removeListener.bind(onMsg) : null;
    const origHas = typeof onMsg.hasListener === 'function' ? onMsg.hasListener.bind(onMsg) : null;
    const listenerMap = new WeakMap();
    const wrappedAdd = function (listener) {
      if (typeof listener !== 'function') return;
      let wrapped = listenerMap.get(listener);
      if (!wrapped) {
        wrapped = function (message, sender, sendResponse) {
          let nextSender = sender;
          if (sender && typeof sender === 'object' && sender.frameId == null) {
            nextSender = Object.assign({}, sender, { frameId: 0 });
          } else if (sender == null) {
            nextSender = { frameId: 0 };
          }
          return listener.call(this, message, nextSender, sendResponse);
        };
        listenerMap.set(listener, wrapped);
      }
      return origAdd(wrapped);
    };
    keepRef(origAdd);
    keepRef(wrappedAdd);
    overrideMethod(onMsg, 'addListener', wrappedAdd);
    if (origRemove) {
      const wrappedRemove = function (listener) {
        const mapped = listenerMap.get(listener) || listener;
        listenerMap.delete(listener);
        return origRemove(mapped);
      };
      keepRef(origRemove);
      keepRef(wrappedRemove);
      overrideMethod(onMsg, 'removeListener', wrappedRemove);
    }
    if (origHas) {
      const wrappedHas = function (listener) {
        const mapped = listenerMap.get(listener) || listener;
        return origHas(mapped);
      };
      keepRef(origHas);
      keepRef(wrappedHas);
      overrideMethod(onMsg, 'hasListener', wrappedHas);
    }
  }

  // 4a1. Patch runtime.onConnect so missing port.sender.frameId defaults to 0.
  // Bitwarden's inline autofill overlay (`overlay.background.ts`) relies on
  // `chrome.runtime.onConnect` ports and matches them by `port.sender.frameId`.
  const seenOnConnect = new Set();
  for (const rt of runtimeTargets) {
    const onConn = rt.onConnect;
    if (!onConn || typeof onConn !== 'object' || seenOnConnect.has(onConn)) continue;
    if (typeof onConn.addListener !== 'function') continue;
    seenOnConnect.add(onConn);
    keepRef(onConn);
    const origAdd = onConn.addListener.bind(onConn);
    const origRemove = typeof onConn.removeListener === 'function' ? onConn.removeListener.bind(onConn) : null;
    const origHas = typeof onConn.hasListener === 'function' ? onConn.hasListener.bind(onConn) : null;
    const listenerMap = new WeakMap();
    const wrappedAdd = function (listener) {
      if (typeof listener !== 'function') return;
      let wrapped = listenerMap.get(listener);
      if (!wrapped) {
        wrapped = function (port) {
          if (port && typeof port === 'object') {
            try {
              const s = port.sender;
              if (s && typeof s === 'object' && s.frameId == null) {
                try {
                  s.frameId = 0;
                } catch (_) {
                  const patchedSender = Object.assign({}, s, { frameId: 0 });
                  try {
                    Object.defineProperty(port, 'sender', {
                      get: () => patchedSender,
                      configurable: true,
                    });
                  } catch (__) {}
                }
              }
            } catch (_) {}
          }
          return listener.call(this, port);
        };
        listenerMap.set(listener, wrapped);
      }
      return origAdd(wrapped);
    };
    keepRef(origAdd);
    keepRef(wrappedAdd);
    overrideMethod(onConn, 'addListener', wrappedAdd);
    if (origRemove) {
      const wrappedRemove = function (listener) {
        const mapped = listenerMap.get(listener) || listener;
        listenerMap.delete(listener);
        return origRemove(mapped);
      };
      keepRef(origRemove);
      keepRef(wrappedRemove);
      overrideMethod(onConn, 'removeListener', wrappedRemove);
    }
    if (origHas) {
      const wrappedHas = function (listener) {
        const mapped = listenerMap.get(listener) || listener;
        return origHas(mapped);
      };
      keepRef(origHas);
      keepRef(wrappedHas);
      overrideMethod(onConn, 'hasListener', wrappedHas);
    }
  }

  // 4a2. Synthesize runtime.onInstalled in background scripts / service workers when WebKit
  // fails to fire it on initial install or version update.
  const isBackgroundContext = isServiceWorker || Boolean(globalThis.__wb_ext_background);
  if (isBackgroundContext && typeof indexedDB !== 'undefined') {
    const installedListeners = new Set();
    let nativeInstalledFired = false;
    const seenInstalled = new Set();
    for (const rt of runtimeTargets) {
      const installed = rt.onInstalled;
      if (!installed || typeof installed !== 'object' || seenInstalled.has(installed)) continue;
      if (typeof installed.addListener !== 'function') continue;
      seenInstalled.add(installed);
      keepRef(installed);
      const origAdd = installed.addListener.bind(installed);
      const origRemove = typeof installed.removeListener === 'function' ? installed.removeListener.bind(installed) : null;
      try {
        origAdd(() => {
          nativeInstalledFired = true;
        });
      } catch (_) {}
      const wrappedAdd = function (fn) {
        if (typeof fn === 'function') installedListeners.add(fn);
        return origAdd(fn);
      };
      keepRef(origAdd);
      keepRef(wrappedAdd);
      overrideMethod(installed, 'addListener', wrappedAdd);
      if (origRemove) {
        const wrappedRemove = function (fn) {
          installedListeners.delete(fn);
          return origRemove(fn);
        };
        keepRef(origRemove);
        keepRef(wrappedRemove);
        overrideMethod(installed, 'removeListener', wrappedRemove);
      }
    }
    if (seenInstalled.size > 0) {
      try {
        const manifest =
          root.runtime && typeof root.runtime.getManifest === 'function'
            ? root.runtime.getManifest()
            : null;
        const version = manifest && typeof manifest.version === 'string' ? manifest.version : '';
        if (version) {
          const req = indexedDB.open('__wb_compat_state', 1);
          req.onupgradeneeded = () => {
            try {
              if (!req.result.objectStoreNames.contains('state')) {
                req.result.createObjectStore('state');
              }
            } catch (_) {}
          };
          req.onsuccess = () => {
            try {
              const db = req.result;
              const readReq = db.transaction('state', 'readonly').objectStore('state').get('version');
              readReq.onsuccess = () => {
                const previous = readReq.result;
                if (previous === version) return;
                const delayMs =
                  typeof globalThis.__wb_onInstalled_delay_ms === 'number'
                    ? globalThis.__wb_onInstalled_delay_ms
                    : 1500;
                const sched = typeof setTimeout === 'function' ? setTimeout : fn => Promise.resolve().then(fn);
                sched(() => {
                  try {
                    db.transaction('state', 'readwrite').objectStore('state').put(version, 'version');
                  } catch (_) {}
                  if (nativeInstalledFired) return;
                  const details = previous
                    ? { reason: 'update', previousVersion: String(previous) }
                    : { reason: 'install' };
                  for (const fn of Array.from(installedListeners)) {
                    try {
                      fn(details);
                    } catch (_) {}
                  }
                }, delayMs);
              };
            } catch (_) {}
          };
        }
      } catch (_) {}
    }
  }

  // 4b. chrome.i18n guards (getMessage throws on empty name; getUILanguage must always return a string)
  const i18nTargets = [];
  for (const r of apiRoots) {
    if (r.i18n && typeof r.i18n === 'object' && !i18nTargets.includes(r.i18n)) {
      i18nTargets.push(r.i18n);
    }
  }
  for (const i18nObj of i18nTargets) {
    keepRef(i18nObj);
    if (typeof i18nObj.getMessage === 'function') {
      const origGetMsg = i18nObj.getMessage.bind(i18nObj);
      const wrappedGetMsg = function (name, substitutions) {
        if (typeof name !== 'string' || !name.trim()) {
          return '';
        }
        try {
          const res = arguments.length > 1 ? origGetMsg(name, substitutions) : origGetMsg(name);
          return typeof res === 'string' ? res : '';
        } catch (_) {
          return '';
        }
      };
      keepRef(origGetMsg);
      keepRef(wrappedGetMsg);
      overrideMethod(i18nObj, 'getMessage', wrappedGetMsg);
    }
    if (typeof i18nObj.getUILanguage === 'function') {
      const origGetLang = i18nObj.getUILanguage.bind(i18nObj);
      const wrappedGetLang = function () {
        try {
          const lang = origGetLang();
          if (typeof lang === 'string' && lang.trim()) return lang;
        } catch (_) {}
        return (typeof navigator !== 'undefined' && navigator.language) || 'en-US';
      };
      keepRef(origGetLang);
      keepRef(wrappedGetLang);
      overrideMethod(i18nObj, 'getUILanguage', wrappedGetLang);
    } else {
      defineSafe(
        i18nObj,
        'getUILanguage',
        () => (typeof navigator !== 'undefined' && navigator.language) || 'en-US'
      );
    }
  }

  // 4c. chrome.commands.getAll normalizer (WebKit may omit `shortcut` / `description` on
  // unbound commands, whereas Chrome always returns strings; Bitwarden's Angular popup
  // splits `command.shortcut` and throws `undefined is not an object (evaluating 'e.split')`).
  const cmdTargets = [];
  for (const r of apiRoots) {
    if (r.commands && typeof r.commands === 'object' && !cmdTargets.includes(r.commands)) {
      cmdTargets.push(r.commands);
    }
  }
  const normalizeCommandsList = list =>
    Array.isArray(list)
      ? list.map(c =>
          c && typeof c === 'object'
            ? Object.assign({}, c, {
                name: typeof c.name === 'string' ? c.name : '',
                description: typeof c.description === 'string' ? c.description : '',
                shortcut: typeof c.shortcut === 'string' ? c.shortcut : '',
              })
            : { name: '', description: '', shortcut: '' }
        )
      : [];
  for (const cmdsObj of cmdTargets) {
    keepRef(cmdsObj);
    if (typeof cmdsObj.getAll === 'function') {
      const origGetAll = cmdsObj.getAll.bind(cmdsObj);
      const wrappedGetAll = function (cb) {
        if (typeof cb === 'function') {
          try {
            return origGetAll(list => cb(normalizeCommandsList(list)));
          } catch (_) {
            return resolveAsync([], cb);
          }
        }
        try {
          const ret = origGetAll();
          if (ret && typeof ret.then === 'function') {
            return ret.then(normalizeCommandsList, () => []);
          }
          return Promise.resolve(normalizeCommandsList(ret));
        } catch (_) {
          return Promise.resolve([]);
        }
      };
      keepRef(origGetAll);
      keepRef(wrappedGetAll);
      overrideMethod(cmdsObj, 'getAll', wrappedGetAll);
    }
  }

  // 5. chrome.idle (vault auto-lock in password managers)
  if (!root.idle) {
    defineOnRoots('idle', {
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
    defineOnRoots('notifications', {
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
    defineOnRoots('privacy', {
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
    defineOnRoots('management', {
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
    defineOnRoots('power', {
      requestKeepAwake() {},
      releaseKeepAwake() {},
      reportActivity(cb) {
        return resolveAsync(undefined, cb);
      },
    });
  }

  // 9a0. chrome.tabGroups & chrome.fontSettings (harmless stubs so MV3 extensions don't throw)
  if (!root.tabGroups) {
    defineOnRoots('tabGroups', {
      TAB_GROUP_ID_NONE: -1,
      Color: {
        GREY: 'grey',
        BLUE: 'blue',
        RED: 'red',
        YELLOW: 'yellow',
        GREEN: 'green',
        PINK: 'pink',
        PURPLE: 'purple',
        CYAN: 'cyan',
        ORANGE: 'orange',
      },
      get(_groupId, cb) {
        return resolveAsync(undefined, cb);
      },
      query(_info, cb) {
        const callback = typeof _info === 'function' ? _info : cb;
        return resolveAsync([], callback);
      },
      update(_groupId, _props, cb) {
        return resolveAsync(undefined, cb);
      },
      move(_groupId, _props, cb) {
        return resolveAsync(undefined, cb);
      },
      onCreated: makeEvent(),
      onUpdated: makeEvent(),
      onMoved: makeEvent(),
      onRemoved: makeEvent(),
    });
  }
  if (!root.fontSettings) {
    defineOnRoots('fontSettings', {
      getFontList(cb) {
        return resolveAsync([], cb);
      },
      getFont(_details, cb) {
        return resolveAsync({ fontId: '', levelOfControl: 'not_controllable' }, cb);
      },
      setFont(_details, cb) {
        return resolveAsync(undefined, cb);
      },
      clearFont(_details, cb) {
        return resolveAsync(undefined, cb);
      },
      getDefaultFontSize(_details, cb) {
        const callback = typeof _details === 'function' ? _details : cb;
        return resolveAsync({ pixelSize: 16, levelOfControl: 'not_controllable' }, callback);
      },
      onFontChanged: makeEvent(),
      onDefaultFontSizeChanged: makeEvent(),
    });
  }

  // 9a. chrome.downloads (not implemented by Apple's WKWebExtension; used by Video Download Helper, etc.)
  if (!root.downloads) {
    const makeDispatchableEvent = () => {
      const listeners = new Set();
      const ev = {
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
      const dispatch = (...args) => {
        for (const fn of Array.from(listeners)) {
          try {
            fn(...args);
          } catch (_) {}
        }
      };
      return { ev, dispatch };
    };
    const dlCreated = makeDispatchableEvent();
    const dlErased = makeDispatchableEvent();
    const dlChanged = makeDispatchableEvent();
    const dlDeterminingFilename = makeDispatchableEvent();
    const dlStore = new Map();
    let dlSeq = 1;
    const matchDownloadQuery = (item, q) => {
      if (!q || typeof q !== 'object') return true;
      if (q.id !== undefined && item.id !== q.id) return false;
      if (typeof q.url === 'string' && item.url !== q.url) return false;
      if (typeof q.state === 'string' && item.state !== q.state) return false;
      return true;
    };
    defineOnRoots('downloads', {
      FilenameConflictAction: {
        UNIQUIFY: 'uniquify',
        OVERWRITE: 'overwrite',
        PROMPT: 'prompt',
      },
      InterruptReason: {
        FILE_FAILED: 'FILE_FAILED',
        FILE_ACCESS_DENIED: 'FILE_ACCESS_DENIED',
        FILE_NO_SPACE: 'FILE_NO_SPACE',
        FILE_NAME_TOO_LONG: 'FILE_NAME_TOO_LONG',
        FILE_TOO_LARGE: 'FILE_TOO_LARGE',
        FILE_VIRUS_INFECTED: 'FILE_VIRUS_INFECTED',
        FILE_TRANSIENT_ERROR: 'FILE_TRANSIENT_ERROR',
        FILE_BLOCKED: 'FILE_BLOCKED',
        FILE_SECURITY_CHECK_FAILED: 'FILE_SECURITY_CHECK_FAILED',
        FILE_TOO_SHORT: 'FILE_TOO_SHORT',
        NETWORK_FAILED: 'NETWORK_FAILED',
        NETWORK_TIMEOUT: 'NETWORK_TIMEOUT',
        NETWORK_DISCONNECTED: 'NETWORK_DISCONNECTED',
        NETWORK_SERVER_DOWN: 'NETWORK_SERVER_DOWN',
        NETWORK_INVALID_REQUEST: 'NETWORK_INVALID_REQUEST',
        SERVER_FAILED: 'SERVER_FAILED',
        SERVER_NO_RANGE: 'SERVER_NO_RANGE',
        SERVER_BAD_CONTENT: 'SERVER_BAD_CONTENT',
        SERVER_UNAUTHORIZED: 'SERVER_UNAUTHORIZED',
        SERVER_CERT_PROBLEM: 'SERVER_CERT_PROBLEM',
        SERVER_FORBIDDEN: 'SERVER_FORBIDDEN',
        USER_CANCELED: 'USER_CANCELED',
        USER_SHUTDOWN: 'USER_SHUTDOWN',
        CRASH: 'CRASH',
      },
      DangerType: {
        FILE: 'file',
        URL: 'url',
        CONTENT: 'content',
        UNCOMMON: 'uncommon',
        HOST: 'host',
        UNWANTED: 'unwanted',
        SAFE: 'safe',
        ACCEPTED: 'accepted',
      },
      State: {
        IN_PROGRESS: 'in_progress',
        INTERRUPTED: 'interrupted',
        COMPLETE: 'complete',
      },
      download(options, cb) {
        const opts = options && typeof options === 'object' ? options : {};
        const id = dlSeq++;
        const url = typeof opts.url === 'string' ? opts.url : '';
        let filename = typeof opts.filename === 'string' ? opts.filename.trim() : '';
        if (!filename && url && !url.startsWith('data:') && !url.startsWith('blob:')) {
          try {
            const u = new URL(url);
            const seg = (u.pathname || '').split('/').filter(Boolean).pop() || '';
            if (seg) filename = decodeURIComponent(seg).slice(0, 180);
          } catch (_) {}
        }
        if (!filename) filename = `download-${id}`;
        let referer = '';
        if (Array.isArray(opts.headers)) {
          for (const h of opts.headers) {
            if (
              h &&
              typeof h.name === 'string' &&
              h.name.toLowerCase() === 'referer' &&
              typeof h.value === 'string'
            ) {
              referer = h.value;
              break;
            }
          }
        }
        const item = {
          id,
          url,
          finalUrl: url,
          referrer: referer,
          filename,
          incognito: false,
          danger: 'safe',
          mime: '',
          startTime: new Date().toISOString(),
          state: 'in_progress',
          paused: false,
          canResume: false,
          bytesReceived: 0,
          totalBytes: -1,
          fileSize: -1,
          exists: true,
        };
        dlStore.set(id, item);
        const finishDownload = byteCount => {
          const cur = dlStore.get(id);
          if (!cur || cur.state !== 'in_progress') return;
          const size = typeof byteCount === 'number' && byteCount > 0 ? byteCount : 1;
          cur.bytesReceived = size;
          cur.totalBytes = size;
          cur.fileSize = size;
          cur.state = 'complete';
          cur.endTime = new Date().toISOString();
          dlChanged.dispatch({
            id,
            filename: { previous: '', current: cur.filename },
            state: { previous: 'in_progress', current: 'complete' },
          });
        };
        const failDownload = reason => {
          const cur = dlStore.get(id);
          if (!cur || cur.state !== 'in_progress') return;
          cur.state = 'interrupted';
          cur.error = reason || 'FILE_FAILED';
          dlChanged.dispatch({
            id,
            state: { previous: 'in_progress', current: 'interrupted' },
            error: { current: cur.error },
          });
        };
        const reportDlError = msg => {
          try {
            const diag =
              globalThis.webkit &&
              globalThis.webkit.messageHandlers &&
              globalThis.webkit.messageHandlers.__wbExtDiag;
            if (diag && typeof diag.postMessage === 'function') {
              diag.postMessage({
                extId: String(
                  (root.runtime && root.runtime.id) ||
                    (globalThis.location && globalThis.location.hostname) ||
                    'extension'
                ),
                level: 'error',
                source: 'downloads.download',
                message: String(msg || 'Download failed'),
              });
            }
          } catch (_) {}
        };
        const bytesToBase64 = u8 => {
          let bin = '';
          const step = 0x8000;
          for (let i = 0; i < u8.length; i += step) {
            bin += String.fromCharCode.apply(null, u8.subarray(i, i + step));
          }
          return btoa(bin);
        };
        let started = false;
        let blobCapturePromise = null;
        try {
          const dlHandler =
            globalThis.webkit &&
            globalThis.webkit.messageHandlers &&
            globalThis.webkit.messageHandlers.__wbExtDownload;
          if (dlHandler && typeof dlHandler.postMessage === 'function' && url) {
            started = true;
            const extId = String(
              (root.runtime && root.runtime.id) ||
                (globalThis.location && globalThis.location.hostname) ||
                'extension'
            );
            if (url.startsWith('blob:') && typeof fetch === 'function') {
              // Capture the Blob immediately before resolving download() so an extension
              // calling URL.revokeObjectURL(url) right after download() cannot break the read.
              blobCapturePromise = fetch(url)
                .then(resp => {
                  if (!resp.ok) throw new Error('Blob fetch HTTP ' + resp.status);
                  return resp.blob();
                })
                .then(blob => {
                  const blobBytes = blob && typeof blob.size === 'number' ? blob.size : 0;
                  const mime = (blob && typeof blob.type === 'string' ? blob.type : '') || '';
                  item.totalBytes = blobBytes;
                  item.fileSize = blobBytes;
                  item.mime = mime;
                  const transferId = `dl-${id}-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
                  const streamChunks = async () => {
                    try {
                      dlHandler.postMessage({
                        extId,
                        action: 'blob_start',
                        transferId,
                        filename,
                        mime,
                      });
                      const CHUNK_SIZE = 1024 * 1024; // 1 MiB per IPC chunk
                      let offset = 0;
                      while (offset < blobBytes) {
                        const cur = dlStore.get(id);
                        if (!cur || cur.state !== 'in_progress') {
                          dlHandler.postMessage({ extId, action: 'blob_abort', transferId });
                          return;
                        }
                        const slice = blob.slice(offset, Math.min(offset + CHUNK_SIZE, blobBytes));
                        const buf = await slice.arrayBuffer();
                        const b64 = bytesToBase64(new Uint8Array(buf));
                        dlHandler.postMessage({
                          extId,
                          action: 'blob_chunk',
                          transferId,
                          data: b64,
                        });
                        offset += buf.byteLength || CHUNK_SIZE;
                        cur.bytesReceived = Math.min(offset, blobBytes);
                        if (typeof setTimeout === 'function') {
                          await new Promise(r => setTimeout(r, 0));
                        }
                      }
                      dlHandler.postMessage({ extId, action: 'blob_end', transferId });
                      finishDownload(blobBytes);
                    } catch (err) {
                      try {
                        dlHandler.postMessage({ extId, action: 'blob_abort', transferId });
                      } catch (_) {}
                      reportDlError(err && err.message ? err.message : String(err));
                      failDownload('FILE_FAILED');
                    }
                  };
                  streamChunks();
                })
                .catch(err => {
                  reportDlError(err && err.message ? err.message : String(err));
                  failDownload('FILE_FAILED');
                });
            } else {
              dlHandler.postMessage({ extId, url, filename, referer });
              if (typeof setTimeout === 'function') {
                setTimeout(() => finishDownload(1), 300);
              } else {
                Promise.resolve().then(() => finishDownload(1));
              }
            }
          }
        } catch (err) {
          reportDlError(err && err.message ? err.message : String(err));
        }
        if (!started) {
          reportDlError('Download bridge unavailable for URL: ' + String(url).slice(0, 80));
          Promise.resolve().then(() => failDownload('FILE_FAILED'));
        }
        Promise.resolve().then(() => dlCreated.dispatch(Object.assign({}, item)));
        if (blobCapturePromise) {
          if (typeof cb === 'function') {
            blobCapturePromise.finally(() => {
              try { cb(id); } catch (_) {}
            });
            return;
          }
          return blobCapturePromise.then(() => id);
        }
        return resolveAsync(id, cb);
      },
      search(query, cb) {
        const callback = typeof query === 'function' ? query : cb;
        const q = typeof query === 'function' ? {} : query || {};
        let res = Array.from(dlStore.values()).filter(item => matchDownloadQuery(item, q));
        if (typeof q.limit === 'number' && q.limit >= 0) {
          res = res.slice(0, q.limit);
        }
        return resolveAsync(res.map(item => Object.assign({}, item)), callback);
      },
      pause(id, cb) {
        const item = dlStore.get(id);
        if (item && !item.paused) {
          item.paused = true;
          Promise.resolve().then(() =>
            dlChanged.dispatch({ id, paused: { previous: false, current: true } })
          );
        }
        return resolveAsync(undefined, cb);
      },
      resume(id, cb) {
        const item = dlStore.get(id);
        if (item && item.paused) {
          item.paused = false;
          Promise.resolve().then(() =>
            dlChanged.dispatch({ id, paused: { previous: true, current: false } })
          );
        }
        return resolveAsync(undefined, cb);
      },
      cancel(id, cb) {
        const item = dlStore.get(id);
        if (item && item.state !== 'interrupted') {
          const prev = item.state;
          item.state = 'interrupted';
          item.error = 'USER_CANCELED';
          Promise.resolve().then(() =>
            dlChanged.dispatch({
              id,
              state: { previous: prev, current: 'interrupted' },
              error: { current: 'USER_CANCELED' },
            })
          );
        }
        return resolveAsync(undefined, cb);
      },
      getFileIcon(id, opts, cb) {
        const callback = typeof opts === 'function' ? opts : cb;
        return resolveAsync('', callback);
      },
      open() {},
      show() {},
      showDefaultFolder() {},
      drag() {},
      erase(query, cb) {
        const callback = typeof query === 'function' ? query : cb;
        const q = typeof query === 'function' ? {} : query || {};
        const erasedIds = [];
        for (const [id, item] of Array.from(dlStore.entries())) {
          if (matchDownloadQuery(item, q)) {
            dlStore.delete(id);
            erasedIds.push(id);
          }
        }
        for (const id of erasedIds) {
          Promise.resolve().then(() => dlErased.dispatch(id));
        }
        return resolveAsync(erasedIds, callback);
      },
      removeFile(_id, cb) {
        return resolveAsync(undefined, cb);
      },
      acceptDanger(_id, cb) {
        return resolveAsync(undefined, cb);
      },
      setShelfEnabled() {},
      setUiOptions(_opts, cb) {
        return resolveAsync(undefined, cb);
      },
      onCreated: dlCreated.ev,
      onErased: dlErased.ev,
      onChanged: dlChanged.ev,
      onDeterminingFilename: dlDeterminingFilename.ev,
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
  const SHIMMED_PERMISSIONS = new Set([
    'downloads',
    'downloads.open',
    'downloads.shelf',
    'notifications',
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

  for (const perms of permTargets) {
    keepRef(perms);
    for (const methodName of ['contains', 'request']) {
      if (typeof perms[methodName] !== 'function') continue;
      const orig = perms[methodName].bind(perms);
      const wrapped = function (details, cb) {
        if (details && Array.isArray(details.permissions)) {
          const hasHardUnsupported = details.permissions.some(
            p =>
              typeof p === 'string' &&
              !SUPPORTED_WK_PERMISSIONS.has(p) &&
              !SHIMMED_PERMISSIONS.has(p)
          );
          if (hasHardUnsupported) {
            return resolveAsync(false, cb);
          }
          const hasShimmed = details.permissions.some(
            p => typeof p === 'string' && SHIMMED_PERMISSIONS.has(p)
          );
          if (hasShimmed) {
            const nativePerms = details.permissions.filter(
              p => typeof p === 'string' && SUPPORTED_WK_PERMISSIONS.has(p)
            );
            const hasOrigins = Array.isArray(details.origins) && details.origins.length > 0;
            if (nativePerms.length === 0 && !hasOrigins) {
              return resolveAsync(true, cb);
            }
            const nextDetails = Object.assign({}, details);
            if (nativePerms.length > 0) {
              nextDetails.permissions = nativePerms;
            } else {
              delete nextDetails.permissions;
            }
            return orig(nextDetails, cb);
          }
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
        if (a instanceof Error) {
          const head = `${a.name}: ${a.message}`;
          const firstFrame =
            typeof a.stack === 'string'
              ? a.stack
                  .split('\n')
                  .map(s => s.trim())
                  .find(s => s && !s.startsWith(a.name))
              : '';
          return firstFrame ? `${head} @ ${firstFrame}` : head;
        }
        if (typeof a === 'string') return a;
        try { return JSON.stringify(a); } catch (_) { return String(a); }
      };
      window.addEventListener('error', ev => {
        const detail = ev.error ? fmtArg(ev.error) : (ev.message || 'Script error');
        const loc = ev.filename ? ` (${String(ev.filename).split('/').pop()}:${ev.lineno || 0})` : '';
        reportDiag('error', `${detail}${loc}`);
      });
      window.addEventListener('unhandledrejection', ev => {
        const reasonText = fmtArg(ev.reason);
        if (/Invalid call to tabs\.(executeScript|insertCSS|removeCSS)\(\).*Could not (execute|insert|remove)/i.test(reasonText)) {
          if (typeof ev.preventDefault === 'function') ev.preventDefault();
          return;
        }
        reportDiag('error', `Unhandled rejection: ${reasonText}`);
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

  // 11. Hold declared popup viewport size while WebKit finishes growing the popover.
  // Extension popups often read clientWidth/innerWidth during boot; if WebKit's initial
  // popup view is still small, SPA layouts lock themselves shut at that tiny width.
  try {
    if (isExtDoc && typeof document !== 'undefined') {
      const holdPopupViewport = () => {
        const docEl = document.documentElement;
        if (!docEl || typeof getComputedStyle !== 'function') return;
        const px = v => {
          const n = parseFloat(v);
          return Number.isFinite(n) && n > 0 ? n : 0;
        };
        let sheetW = 0;
        let sheetH = 0;
        try {
          for (const sheet of Array.from(document.styleSheets || [])) {
            let rules;
            try { rules = sheet.cssRules; } catch (_) { continue; }
            for (const rule of Array.from(rules || [])) {
              if (!rule || !rule.style) continue;
              sheetW = Math.max(sheetW, px(rule.style.getPropertyValue('--popup-width')));
              sheetH = Math.max(sheetH, px(rule.style.getPropertyValue('--popup-height')));
            }
          }
        } catch (_) {}
        const rootStyle = getComputedStyle(docEl);
        const bodyStyle = document.body ? getComputedStyle(document.body) : null;
        const wantW = Math.max(
          sheetW,
          px(rootStyle.width),
          px(rootStyle.getPropertyValue('--popup-width')),
          bodyStyle ? px(bodyStyle.width) : 0
        );
        const wantH = Math.max(
          sheetH,
          px(rootStyle.height),
          px(rootStyle.getPropertyValue('--popup-height')),
          bodyStyle ? px(bodyStyle.height) : 0
        );
        if (wantW < 80 && wantH < 80) return;
        const elWDesc = typeof Element !== 'undefined' && Object.getOwnPropertyDescriptor(Element.prototype, 'clientWidth');
        const elHDesc = typeof Element !== 'undefined' && Object.getOwnPropertyDescriptor(Element.prototype, 'clientHeight');
        const winWDesc = typeof Window !== 'undefined' && Object.getOwnPropertyDescriptor(Window.prototype, 'innerWidth');
        const winHDesc = typeof Window !== 'undefined' && Object.getOwnPropertyDescriptor(Window.prototype, 'innerHeight');
        if (!elWDesc || !elHDesc || !winWDesc || !winHDesc || !elWDesc.get || !elHDesc.get || !winWDesc.get || !winHDesc.get) return;
        let released = false;
        const release = () => {
          if (released) return;
          released = true;
          try {
            delete docEl.clientWidth;
            delete docEl.clientHeight;
            delete window.innerWidth;
            delete window.innerHeight;
          } catch (_) {}
        };
        const realW = () => elWDesc.get.call(docEl);
        const realH = () => elHDesc.get.call(docEl);
        const caughtUp = () =>
          (wantW < 80 || realW() + 1 >= wantW) &&
          (wantH < 80 || realH() + 1 >= wantH);
        if (caughtUp()) return;
        const overrideProp = (obj, propName, want, realFn) => {
          try {
            Object.defineProperty(obj, propName, {
              configurable: true,
              get() {
                const cur = realFn();
                if (caughtUp()) {
                  if (typeof queueMicrotask === 'function') queueMicrotask(release);
                  else Promise.resolve().then(release);
                }
                return Math.max(cur, want);
              },
            });
          } catch (_) {}
        };
        if (wantW >= 80) {
          overrideProp(docEl, 'clientWidth', wantW, realW);
          overrideProp(window, 'innerWidth', wantW, () => winWDesc.get.call(window));
        }
        if (wantH >= 80) {
          overrideProp(docEl, 'clientHeight', wantH, realH);
          overrideProp(window, 'innerHeight', wantH, () => winHDesc.get.call(window));
        }
        if (typeof setTimeout === 'function') {
          setTimeout(release, 4000);
        }
      };
      if (document.readyState === 'loading') {
        document.addEventListener(
          'readystatechange',
          () => {
            if (document.readyState === 'interactive') holdPopupViewport();
          },
          { once: true }
        );
      } else {
        holdPopupViewport();
      }
    }
  } catch (_) {}

  // 12. Prevent extension scripts from replacing globalThis.chrome / globalThis.browser
  // with locked-down proxies that cut off WebKit's native messaging hooks.
  if (isExtDoc || isServiceWorker || Boolean(globalThis.__wb_ext_background)) {
    for (const name of ['chrome', 'browser']) {
      const value = globalThis[name];
      if (!value || typeof value !== 'object') continue;
      try {
        const desc = Object.getOwnPropertyDescriptor(globalThis, name);
        if (!desc || desc.configurable !== false) {
          Object.defineProperty(globalThis, name, {
            get: () => value,
            set() {},
            configurable: false,
            enumerable: true,
          });
        }
      } catch (_) {}
    }
  }

  // 13. WebKit deadlocks when a WebSocket is constructed from an extension
  // service worker: WorkerThreadableWebSocketChannel waits on a document thread
  // that does not exist in a ServiceWorkerGlobalScope, hanging the whole MV3
  // background worker (e.g. Bitwarden's SignalR live-sync after login, which
  // then leaves the popup blank forever). Hide WebSocket in service workers so
  // libraries fail fast and fall back to polling instead of deadlocking. Page
  // contexts (popups, options, tabs) keep the real WebSocket.
  try {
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

/// Writes `__wb_chrome_compat.js` and `__wb_content_compat.js` into an unpacked extension
/// directory, re-derives manifest normalization from `manifest.orig.json` when present (so
/// already-installed extensions self-heal automatically while staying idempotent), wraps MV3
/// `background.service_worker` via `__wb_sw_entry.js`, wires MV2/MV3 `background.scripts` and
/// `background.page`, and prepends the lightweight prelude to non-MAIN `content_scripts`.
pub fn ensure_extension_compat_files(manifest_root: &Path) -> Vec<String> {
    let manifest_path = manifest_root.join("manifest.json");
    let Ok(manifest_raw) = std::fs::read_to_string(&manifest_path) else {
        return Vec::new();
    };
    let Ok(current_manifest) = serde_json::from_str::<serde_json::Value>(&manifest_raw) else {
        return Vec::new();
    };

    // Always write/refresh all compat helpers at the extension root.
    let _ = std::fs::write(
        manifest_root.join(CHROME_EXT_COMPAT_FILENAME),
        CHROME_EXT_COMPAT_JS,
    );
    let _ = std::fs::write(
        manifest_root.join(CONTENT_EXT_COMPAT_FILENAME),
        CONTENT_EXT_COMPAT_JS,
    );
    let _ = std::fs::write(
        manifest_root.join(MAIN_IDLE_COMPAT_FILENAME),
        MAIN_IDLE_COMPAT_JS,
    );
    let _ = std::fs::write(
        manifest_root.join(BG_FLAG_COMPAT_FILENAME),
        BG_FLAG_COMPAT_JS,
    );

    let orig_backup = manifest_root.join("manifest.orig.json");
    let mut manifest = if let Ok(orig_raw) = std::fs::read_to_string(&orig_backup) {
        serde_json::from_str::<serde_json::Value>(&orig_raw)
            .unwrap_or_else(|_| current_manifest.clone())
    } else {
        current_manifest.clone()
    };

    let mut notes = normalize_manifest_for_wkwebextension(&mut manifest);
    let mut bg_page_updated = false;

    let mv = manifest
        .get("manifest_version")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);

    // 1. MV3 background.service_worker wrapper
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
                                format!(
                                    "{}/{}",
                                    p.to_string_lossy().replace('\\', "/"),
                                    SW_COMPAT_ENTRY_FILENAME
                                )
                            }
                            _ => SW_COMPAT_ENTRY_FILENAME.to_string(),
                        };
                        let entry_path = manifest_root.join(&entry_rel);
                        let orig_name_json =
                            serde_json::to_string(&format!("./{orig_name}")).unwrap_or_default();
                        let entry_src = if is_module {
                            format!(
                                "import \"/{BG_FLAG_COMPAT_FILENAME}\";\nimport \"/{CHROME_EXT_COMPAT_FILENAME}\";\nimport {orig_name_json};\n"
                            )
                        } else {
                            format!(
                                "try {{ importScripts(\"/{BG_FLAG_COMPAT_FILENAME}\", \"/{CHROME_EXT_COMPAT_FILENAME}\"); }} catch (_wbErr) {{}}\nimportScripts({orig_name_json});\n"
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

    // 2. MV2 & Firefox MV3 background.scripts injection
    if let Some(scripts) = manifest
        .get_mut("background")
        .and_then(|v| v.as_object_mut())
        .and_then(|bg| bg.get_mut("scripts"))
        .and_then(|v| v.as_array_mut())
    {
        let has_compat = scripts.iter().any(|item| {
            item.as_str().is_some_and(|s| {
                let norm = s.trim().trim_start_matches("./").trim_start_matches('/');
                norm == CHROME_EXT_COMPAT_FILENAME
            })
        });
        let has_flag = scripts.iter().any(|item| {
            item.as_str().is_some_and(|s| {
                let norm = s.trim().trim_start_matches("./").trim_start_matches('/');
                norm == BG_FLAG_COMPAT_FILENAME
            })
        });
        if !has_compat {
            scripts.insert(
                0,
                serde_json::Value::String(CHROME_EXT_COMPAT_FILENAME.to_string()),
            );
            notes.push("Added compatibility shim to background.scripts".to_string());
        }
        if !has_flag {
            scripts.insert(
                0,
                serde_json::Value::String(BG_FLAG_COMPAT_FILENAME.to_string()),
            );
        }
    }

    // 3. MV2 & Firefox MV3 background.page injection (non-destructive via .__wb_orig backup)
    if let Some(page_rel) = manifest
        .get("background")
        .and_then(|v| v.as_object())
        .and_then(|bg| bg.get("page"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
    {
        let norm_page_rel = page_rel.trim_start_matches("./").trim_start_matches('/');
        if !norm_page_rel.is_empty() && is_safe_zip_entry_name(norm_page_rel) {
            let page_path = manifest_root.join(norm_page_rel);
            if page_path.is_file() {
                let orig_page_name = page_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| format!("{n}.__wb_orig"))
                    .unwrap_or_default();
                let orig_page_path = page_path.with_file_name(orig_page_name);
                let base_html = if let Ok(orig_html) = std::fs::read_to_string(&orig_page_path) {
                    Some(orig_html)
                } else {
                    std::fs::read_to_string(&page_path).ok()
                };
                let cur_html = std::fs::read_to_string(&page_path).unwrap_or_default();
                if let Some(html) = base_html {
                    let tag = format!(
                        "<script src=\"/{BG_FLAG_COMPAT_FILENAME}\"></script><script src=\"/{CHROME_EXT_COMPAT_FILENAME}\"></script>"
                    );
                    let next_html = if html.contains(CHROME_EXT_COMPAT_FILENAME) {
                        html
                    } else {
                        inject_script_after_head(&html, &tag)
                    };
                    if next_html != cur_html {
                        if !orig_page_path.exists() {
                            let _ = std::fs::write(&orig_page_path, &cur_html);
                        }
                        if std::fs::write(&page_path, &next_html).is_ok() {
                            bg_page_updated = true;
                            notes.push(
                                "Added compatibility shim to background.page".to_string(),
                            );
                        }
                    }
                }
            }
        }
    }

    // 4. Lightweight content-script prelude (requestIdleCallback, chrome/browser mirroring)
    if let Some(cs_list) = manifest
        .get_mut("content_scripts")
        .and_then(|v| v.as_array_mut())
    {
        let mut injected_cs = false;
        for entry in cs_list.iter_mut() {
            let Some(obj) = entry.as_object_mut() else {
                continue;
            };
            let is_main_world = obj
                .get("world")
                .and_then(|v| v.as_str())
                .is_some_and(|w| w.eq_ignore_ascii_case("MAIN"));
            if is_main_world {
                continue;
            }
            if let Some(js_arr) = obj.get_mut("js").and_then(|v| v.as_array_mut()) {
                if !js_arr.is_empty() {
                    let already_present = js_arr.iter().any(|item| {
                        item.as_str().is_some_and(|s| {
                            let norm = s.trim().trim_start_matches("./").trim_start_matches('/');
                            norm == CONTENT_EXT_COMPAT_FILENAME
                        })
                    });
                    if !already_present {
                        js_arr.insert(
                            0,
                            serde_json::Value::String(CONTENT_EXT_COMPAT_FILENAME.to_string()),
                        );
                        injected_cs = true;
                    }
                }
            }
        }
        if injected_cs {
            notes.push("Added WebKit compatibility prelude to content_scripts".to_string());
        }
    }

    let manifest_changed = manifest != current_manifest;
    if !manifest_changed && !bg_page_updated {
        return Vec::new();
    }

    if !orig_backup.exists() {
        let _ = std::fs::write(&orig_backup, &manifest_raw);
    }
    if manifest_changed {
        if let Ok(pretty) = serde_json::to_string_pretty(&manifest) {
            let _ = std::fs::write(&manifest_path, pretty);
        }
    }

    notes
}

fn inject_script_after_head(html: &str, script_tag: &str) -> String {
    let lower = html.to_ascii_lowercase();
    if let Some(pos) = lower.find("<head") {
        let after = pos + 5;
        let valid_boundary = html
            .as_bytes()
            .get(after)
            .is_some_and(|b| *b == b'>' || b.is_ascii_whitespace() || *b == b'/');
        if valid_boundary {
            if let Some(close_rel) = html[after..].find('>') {
                let insert_at = after + close_rel + 1;
                let mut out = String::with_capacity(html.len() + script_tag.len() + 1);
                out.push_str(&html[..insert_at]);
                out.push_str(script_tag);
                out.push('\n');
                out.push_str(&html[insert_at..]);
                return out;
            }
        }
    }
    format!("{script_tag}\n{html}")
}

