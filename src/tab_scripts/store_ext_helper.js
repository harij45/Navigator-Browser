(() => {
  if (window.self !== window.top) return;
  if (globalThis.__NAVIGATOR_STORE_EXT_HELPER__) return;
  globalThis.__NAVIGATOR_STORE_EXT_HELPER__ = true;
  function sendToRust(msg) {
    try {
      const fn = globalThis[Symbol.for('__wb_store_bridge')];
      if (typeof fn === 'function') return fn(msg);
    } catch {}
    return Promise.resolve(null);
  }
  function installStoreExtensionHelper() {
    const host = String(location.hostname || '').toLowerCase();
    const isSupportedStore =
      host === 'chromewebstore.google.com' ||
      host === 'chrome.google.com' ||
      host === 'addons.mozilla.org';
    if (!isSupportedStore) return;

    let dismissedForKey = '';
    let activeKey = '';
    let hostEl = null;
    let pillBtn = null;
    let subEl = null;
    let busy = false;

    function detectStoreTarget() {
      const h = String(location.hostname || '').toLowerCase();
      const parts = String(location.pathname || '').split('/').filter(Boolean);
      if (h === 'chromewebstore.google.com' || h === 'chrome.google.com') {
        for (let i = parts.length - 1; i >= 0; i--) {
          const seg = parts[i].toLowerCase();
          if (/^[a-p]{32}$/.test(seg)) {
            return {
              storeSource: 'chrome',
              storeId: seg,
              installUrl: location.href,
              storeLabel: 'Chrome Web Store',
            };
          }
        }
        return null;
      }
      if (h === 'addons.mozilla.org') {
        for (let i = 0; i < parts.length; i++) {
          if (parts[i].toLowerCase() === 'addon' && parts[i + 1]) {
            const slug = parts[i + 1].toLowerCase();
            if (/^[a-z0-9._-]{1,128}$/.test(slug) && !slug.includes('..')) {
              return {
                storeSource: 'firefox',
                storeId: slug,
                installUrl: location.href,
                storeLabel: 'Firefox Add-ons',
              };
            }
          }
        }
        return null;
      }
      return null;
    }

    function removeBanner() {
      if (hostEl && hostEl.parentNode) {
        hostEl.parentNode.removeChild(hostEl);
      }
      hostEl = null;
      pillBtn = null;
      subEl = null;
    }

    function setBtnAppearance(variant, disabled) {
      if (!pillBtn) return;
      pillBtn.disabled = Boolean(disabled);
      const bg = variant === 'done' ? '#28a745' : variant === 'err' ? '#d9534f' : '#0a84ff';
      pillBtn.style.background = bg;
      pillBtn.style.opacity = disabled ? '0.65' : '1';
      pillBtn.style.cursor = disabled ? 'default' : 'pointer';
      pillBtn.style.transform = 'none';
    }

    function ensureBanner(target) {
      if (hostEl && document.documentElement.contains(hostEl)) return;
      removeBanner();
      hostEl = document.createElement('div');
      hostEl.id = '__wb_store_ext_bar';
      // Apply styles via CSSOM rather than a <style> tag so strict page CSP
      // (such as addons.mozilla.org's style-src) cannot strip the overlay styling.
      Object.assign(hostEl.style, {
        all: 'initial',
        position: 'fixed',
        top: '14px',
        right: '16px',
        zIndex: '2147483647',
        fontFamily: '-apple-system, BlinkMacSystemFont, "SF Pro Text", system-ui, sans-serif',
      });
      const shadow = hostEl.attachShadow({ mode: 'closed' });

      const wrap = document.createElement('div');
      Object.assign(wrap.style, {
        display: 'flex',
        alignItems: 'center',
        gap: '10px',
        background: 'rgba(24, 24, 28, 0.92)',
        color: '#f5f5f7',
        border: '1px solid rgba(255, 255, 255, 0.16)',
        borderRadius: '12px',
        padding: '8px 10px 8px 12px',
        boxShadow: '0 10px 28px rgba(0, 0, 0, 0.34)',
        backdropFilter: 'blur(16px)',
        webkitBackdropFilter: 'blur(16px)',
        fontFamily: '-apple-system, BlinkMacSystemFont, "SF Pro Text", system-ui, sans-serif',
        fontSize: '12.5px',
        lineHeight: '1.25',
        maxWidth: '360px',
        boxSizing: 'border-box',
      });

      const meta = document.createElement('div');
      Object.assign(meta.style, {
        display: 'flex',
        flexDirection: 'column',
        gap: '2px',
        minWidth: '0',
      });

      const title = document.createElement('div');
      Object.assign(title.style, {
        fontWeight: '600',
        fontSize: '12.5px',
        lineHeight: '1.25',
        color: '#f5f5f7',
        whiteSpace: 'nowrap',
        overflow: 'hidden',
        textOverflow: 'ellipsis',
      });
      title.textContent = 'Navigator Extensions';

      subEl = document.createElement('div');
      Object.assign(subEl.style, {
        fontSize: '11px',
        lineHeight: '1.25',
        color: 'rgba(245, 245, 247, 0.72)',
        whiteSpace: 'nowrap',
        overflow: 'hidden',
        textOverflow: 'ellipsis',
      });
      subEl.textContent = target.storeLabel;
      meta.append(title, subEl);

      pillBtn = document.createElement('button');
      pillBtn.type = 'button';
      Object.assign(pillBtn.style, {
        appearance: 'none',
        webkitAppearance: 'none',
        border: '0',
        borderRadius: '8px',
        padding: '6px 12px',
        margin: '0',
        cursor: 'pointer',
        fontFamily: 'inherit',
        fontWeight: '600',
        fontSize: '12px',
        lineHeight: '1.2',
        whiteSpace: 'nowrap',
        flexShrink: '0',
        background: '#0a84ff',
        color: '#fff',
        transition: 'opacity 0.14s ease, transform 0.12s ease',
      });
      pillBtn.textContent = 'Add to Navigator';
      pillBtn.addEventListener('mouseenter', () => {
        if (!pillBtn.disabled) pillBtn.style.opacity = '0.9';
      });
      pillBtn.addEventListener('mouseleave', () => {
        pillBtn.style.opacity = pillBtn.disabled ? '0.65' : '1';
        pillBtn.style.transform = 'none';
      });
      pillBtn.addEventListener('mousedown', () => {
        if (!pillBtn.disabled) pillBtn.style.transform = 'scale(0.97)';
      });
      pillBtn.addEventListener('mouseup', () => {
        pillBtn.style.transform = 'none';
      });

      const closeBtn = document.createElement('button');
      closeBtn.type = 'button';
      Object.assign(closeBtn.style, {
        appearance: 'none',
        webkitAppearance: 'none',
        border: '0',
        background: 'transparent',
        color: 'rgba(245, 245, 247, 0.65)',
        cursor: 'pointer',
        fontFamily: 'inherit',
        fontSize: '16px',
        lineHeight: '1',
        padding: '2px 5px',
        margin: '0',
        borderRadius: '6px',
        flexShrink: '0',
      });
      closeBtn.setAttribute('aria-label', 'Dismiss');
      closeBtn.textContent = '×';
      closeBtn.addEventListener('mouseenter', () => {
        closeBtn.style.color = '#fff';
        closeBtn.style.background = 'rgba(255, 255, 255, 0.12)';
      });
      closeBtn.addEventListener('mouseleave', () => {
        closeBtn.style.color = 'rgba(245, 245, 247, 0.65)';
        closeBtn.style.background = 'transparent';
      });
      closeBtn.addEventListener('click', () => {
        dismissedForKey = activeKey;
        removeBanner();
      });

      pillBtn.addEventListener('click', () => {
        if (busy) return;
        const cur = detectStoreTarget();
        if (!cur) return;
        runStoreInstall(cur.installUrl);
      });

      wrap.append(meta, pillBtn, closeBtn);
      shadow.append(wrap);
      (document.body || document.documentElement).appendChild(hostEl);
    }

    function runStoreInstall(url) {
      if (busy) return;
      busy = true;
      if (pillBtn) {
        setBtnAppearance('default', true);
        pillBtn.textContent = 'Installing…';
      }
      if (subEl) subEl.textContent = 'Downloading & normalizing…';
      void sendToRust({ type: 'WEBEXT_STORE_INSTALL', url })
        .then((res) => {
          busy = false;
          if (res && res.ok) {
            const nm = res.extension?.name || 'Extension';
            if (pillBtn) {
              setBtnAppearance('done', false);
              pillBtn.textContent = 'Installed ✓';
            }
            if (subEl) {
              subEl.textContent = res.extension?.warning
                ? `${nm} added (check compatibility note)`
                : `${nm} active`;
            }
          } else {
            throw new Error('Install failed');
          }
        })
        .catch((err) => {
          busy = false;
          if (pillBtn) {
            setBtnAppearance('err', false);
            pillBtn.textContent = 'Retry';
          }
          if (subEl) {
            subEl.textContent = String(err?.message || err || 'Install failed').slice(0, 72);
          }
        });
    }

    function syncStoreUi() {
      const target = detectStoreTarget();
      if (!target) {
        activeKey = '';
        removeBanner();
        return;
      }
      const key = `${target.storeSource}:${target.storeId}`;
      if (key === dismissedForKey) {
        removeBanner();
        return;
      }
      const changed = key !== activeKey;
      activeKey = key;
      ensureBanner(target);
      if (changed && !busy) {
        if (pillBtn) {
          setBtnAppearance('default', false);
          pillBtn.textContent = 'Add to Navigator';
        }
        if (subEl) subEl.textContent = target.storeLabel;
        void sendToRust({
          type: 'WEBEXT_STORE_STATUS',
          storeSource: target.storeSource,
          storeId: target.storeId,
        })
          .then((res) => {
            if (activeKey !== key || !res) return;
            if (!res.supported) {
              if (pillBtn) {
                setBtnAppearance('default', true);
                pillBtn.textContent = 'macOS 15.4+';
              }
              return;
            }
            if (res.installed && pillBtn && !busy) {
              setBtnAppearance('done', false);
              pillBtn.textContent = 'Reinstall ✓';
              if (subEl) subEl.textContent = 'Installed in Navigator';
            }
          })
          .catch(() => {});
      }
    }

    syncStoreUi();
    window.addEventListener('popstate', () => setTimeout(syncStoreUi, 120));
    window.addEventListener('hashchange', () => setTimeout(syncStoreUi, 120));
    const origPush = history.pushState;
    if (typeof origPush === 'function') {
      history.pushState = function() {
        const r = origPush.apply(this, arguments);
        setTimeout(syncStoreUi, 140);
        return r;
      };
    }
    const origReplace = history.replaceState;
    if (typeof origReplace === 'function') {
      history.replaceState = function() {
        const r = origReplace.apply(this, arguments);
        setTimeout(syncStoreUi, 140);
        return r;
      };
    }
  }

  try { installStoreExtensionHelper(); } catch {}
})();
