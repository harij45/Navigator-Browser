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
    const isChromeStore =
      host === 'chromewebstore.google.com' ||
      (host === 'chrome.google.com' && String(location.pathname || '').startsWith('/webstore'));
    const isFirefoxStore = host === 'addons.mozilla.org';
    if (!isChromeStore && !isFirefoxStore) return;

    let dismissedForKey = '';
    let activeKey = '';
    let hostEl = null;
    let pillBtn = null;
    let subEl = null;
    let busy = false;
    let busyMode = '';
    let installed = false;
    let supported = true;
    let nativeCwsDecorated = false;

    const CWS_BTN_RE = /(Add to|Remove from) (Chrome|Navigator)|Adding…|Removing…/;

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

    function cwsLabel() {
      if (!supported) return 'macOS 15.4+';
      if (busy) return busyMode === 'remove' ? 'Removing…' : 'Adding…';
      return installed ? 'Remove from Navigator' : 'Add to Navigator';
    }

    function decorateNativeChromeStoreButtons() {
      if (!isChromeStore) return false;
      let matched = 0;
      const buttons = document.querySelectorAll('button');
      for (const button of buttons) {
        if (!button.dataset.wbCws && !CWS_BTN_RE.test(button.textContent || '')) continue;
        button.dataset.wbCws = '1';
        matched++;
        const shouldDisable = busy || !supported;
        if (button.disabled !== shouldDisable) button.disabled = shouldDisable;
        button.removeAttribute('aria-disabled');
        const spans = Array.from(button.querySelectorAll('span')).filter(
          (s) => CWS_BTN_RE.test(s.textContent || '') && s.children.length === 0
        );
        const labelText = cwsLabel();
        if (spans.length > 0) {
          if (spans[0].textContent !== labelText) spans[0].textContent = labelText;
        } else if (button.children.length === 0 && button.textContent !== labelText) {
          button.textContent = labelText;
        }
      }
      if (matched > 0) {
        // Hide the "Switch to Chrome to install" nag banner once the native button is active.
        for (const el of document.querySelectorAll('div, span, p')) {
          if (
            el.children.length !== 0 ||
            !/^Switch to Chrome to install/i.test((el.textContent || '').trim())
          ) {
            continue;
          }
          let box = el;
          while (
            box.parentElement &&
            box.parentElement !== document.body &&
            !box.parentElement.querySelector('button[data-wb-cws]') &&
            (box.parentElement.textContent || '').length < 300
          ) {
            box = box.parentElement;
          }
          if (box.style.display !== 'none') box.style.display = 'none';
        }
      }
      return matched > 0;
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

    function syncPillUi(target) {
      if (!pillBtn) return;
      if (!supported) {
        setBtnAppearance('default', true);
        pillBtn.textContent = 'macOS 15.4+';
        return;
      }
      if (busy) {
        setBtnAppearance('default', true);
        pillBtn.textContent = busyMode === 'remove' ? 'Removing…' : 'Installing…';
        if (subEl) {
          subEl.textContent =
            busyMode === 'remove' ? 'Removing from Navigator…' : 'Downloading & normalizing…';
        }
        return;
      }
      if (installed) {
        setBtnAppearance('done', false);
        pillBtn.textContent = 'Remove from Navigator';
        if (subEl) subEl.textContent = 'Installed in Navigator';
      } else {
        setBtnAppearance('default', false);
        pillBtn.textContent = 'Add to Navigator';
        if (subEl && target) subEl.textContent = target.storeLabel;
      }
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
        if (busy || !supported) return;
        const cur = detectStoreTarget();
        if (!cur) return;
        if (installed) {
          runStoreRemove(cur);
        } else {
          runStoreInstall(cur);
        }
      });

      wrap.append(meta, pillBtn, closeBtn);
      shadow.append(wrap);
      (document.body || document.documentElement).appendChild(hostEl);
      syncPillUi(target);
    }

    function runStoreInstall(target) {
      if (busy || !target) return;
      busy = true;
      busyMode = 'install';
      decorateNativeChromeStoreButtons();
      syncPillUi(target);
      void sendToRust({ type: 'WEBEXT_STORE_INSTALL', url: target.installUrl })
        .then((res) => {
          busy = false;
          busyMode = '';
          if (res && res.ok) {
            installed = true;
            const nm = res.extension?.name || 'Extension';
            decorateNativeChromeStoreButtons();
            if (pillBtn) {
              setBtnAppearance('done', false);
              pillBtn.textContent = 'Remove from Navigator';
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
          busyMode = '';
          decorateNativeChromeStoreButtons();
          if (pillBtn) {
            setBtnAppearance('err', false);
            pillBtn.textContent = 'Retry';
          }
          if (subEl) {
            subEl.textContent = String(err?.message || err || 'Install failed').slice(0, 72);
          }
        });
    }

    function runStoreRemove(target) {
      if (busy || !target) return;
      busy = true;
      busyMode = 'remove';
      decorateNativeChromeStoreButtons();
      syncPillUi(target);
      void sendToRust({
        type: 'WEBEXT_STORE_REMOVE',
        storeSource: target.storeSource,
        storeId: target.storeId,
      })
        .then((res) => {
          busy = false;
          busyMode = '';
          installed = Boolean(res && res.installed);
          decorateNativeChromeStoreButtons();
          syncPillUi(target);
        })
        .catch(() => {
          busy = false;
          busyMode = '';
          decorateNativeChromeStoreButtons();
          syncPillUi(target);
        });
    }

    function syncStoreUi() {
      const target = detectStoreTarget();
      if (!target) {
        activeKey = '';
        nativeCwsDecorated = false;
        removeBanner();
        return;
      }
      const key = `${target.storeSource}:${target.storeId}`;
      const changed = key !== activeKey;
      if (changed) {
        activeKey = key;
        installed = false;
      }

      if (isChromeStore) {
        nativeCwsDecorated = decorateNativeChromeStoreButtons();
        if (nativeCwsDecorated) {
          removeBanner();
        } else if (key !== dismissedForKey) {
          ensureBanner(target);
          syncPillUi(target);
        }
      } else {
        if (key === dismissedForKey) {
          removeBanner();
        } else {
          ensureBanner(target);
          syncPillUi(target);
        }
      }

      if (changed && !busy) {
        void sendToRust({
          type: 'WEBEXT_STORE_STATUS',
          storeSource: target.storeSource,
          storeId: target.storeId,
        })
          .then((res) => {
            if (activeKey !== key || !res) return;
            supported = Boolean(res.supported);
            installed = Boolean(res.installed);
            if (isChromeStore) {
              nativeCwsDecorated = decorateNativeChromeStoreButtons();
              if (nativeCwsDecorated) {
                removeBanner();
              } else {
                syncPillUi(target);
              }
            } else {
              syncPillUi(target);
            }
          })
          .catch(() => {});
      }
    }

    if (isChromeStore) {
      window.addEventListener(
        'click',
        (event) => {
          const button = event.target && event.target.closest && event.target.closest('button[data-wb-cws]');
          if (!button) return;
          event.preventDefault();
          event.stopImmediatePropagation();
          if (busy || !supported) return;
          const cur = detectStoreTarget();
          if (!cur) return;
          if (installed) {
            runStoreRemove(cur);
          } else {
            runStoreInstall(cur);
          }
        },
        true
      );
      let queued = false;
      const mo = new MutationObserver(() => {
        if (queued) return;
        queued = true;
        requestAnimationFrame(() => {
          queued = false;
          syncStoreUi();
        });
      });
      if (document.documentElement) {
        mo.observe(document.documentElement, {
          childList: true,
          subtree: true,
          attributes: true,
          attributeFilter: ['disabled'],
        });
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
