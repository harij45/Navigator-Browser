
  function toAbsMediaUrl(raw) {
    const s = String(raw || '').trim();
    if (!s) return '';
    if (s.startsWith('data:') || s.startsWith('blob:')) return s;
    try {
      const resolved = new URL(s, location.href);
      if (resolved.protocol === 'http:' || resolved.protocol === 'https:') {
        return resolved.href;
      }
    } catch {}
    return '';
  }

  function extractBgImageUrl(el) {
    try {
      if (!el || el.nodeType !== 1) return '';
      const bg = getComputedStyle(el).backgroundImage || '';
      if (!bg || bg === 'none') return '';
      const m = bg.match(/url\(\s*["']?([^"')]+)["']?\s*\)/i);
      return m?.[1] ? toAbsMediaUrl(m[1]) : '';
    } catch {
      return '';
    }
  }

  function collectElementsAtPoint(x, y) {
    const out = [];
    const seen = new Set();
    const visitRoot = (root) => {
      if (!root || typeof root.elementsFromPoint !== 'function') return;
      let list = [];
      try { list = root.elementsFromPoint(x, y) || []; } catch {}
      for (const el of list) {
        if (!el || seen.has(el)) continue;
        seen.add(el);
        out.push(el);
        if (el.shadowRoot) visitRoot(el.shadowRoot);
      }
    };
    visitRoot(document);
    return out;
  }

  function pointInRect(el, x, y) {
    try {
      const r = el.getBoundingClientRect();
      return r.width > 1 && r.height > 1 && x >= r.left - 2 && x <= r.right + 2 && y >= r.top - 2 && y <= r.bottom + 2;
    } catch {
      return false;
    }
  }

  function installContextMenuCapture() {
    window.addEventListener('contextmenu', (e) => {
      if (!e.isTrusted) return;
      try {
        const candidates = [];
        const seen = new Set();
        const pushEl = (el) => {
          if (el && el.nodeType === 1 && !seen.has(el)) {
            seen.add(el);
            candidates.push(el);
          }
        };
        if (typeof e.composedPath === 'function') {
          for (const node of e.composedPath()) pushEl(node);
        }
        pushEl(e.target);
        for (const el of collectElementsAtPoint(e.clientX, e.clientY)) pushEl(el);

        let imageUrl = '';
        let mediaUrl = '';
        let linkUrl = '';
        let downloadAttr = '';

        for (const el of candidates) {
          const tag = String(el.tagName || '').toUpperCase();
          if (!imageUrl) {
            if (tag === 'IMG') {
              imageUrl = toAbsMediaUrl(el.currentSrc || el.src);
            } else if (String(el.localName || '').toLowerCase() === 'image') {
              imageUrl = toAbsMediaUrl(el.getAttribute('href') || el.getAttribute('xlink:href'));
            } else if (tag === 'PICTURE') {
              const img = el.querySelector('img');
              if (img) imageUrl = toAbsMediaUrl(img.currentSrc || img.src);
            }
          }
          if (!mediaUrl && (tag === 'VIDEO' || tag === 'AUDIO')) {
            const src = el.currentSrc || el.src || el.querySelector('source[src]')?.src;
            mediaUrl = toAbsMediaUrl(src);
          }
          if (!linkUrl && tag === 'A' && el.href) {
            const href = toAbsMediaUrl(el.href);
            if (href) {
              linkUrl = href;
              downloadAttr = String(el.getAttribute('download') || '').trim();
            }
          }
        }

        if (!imageUrl) {
          const checkedImgs = new Set();
          let hops = 0;
          for (const el of candidates) {
            if (hops >= 6) break;
            const tag = String(el.tagName || '').toUpperCase();
            if (tag === 'BODY' || tag === 'HTML' || tag === 'MAIN') continue;
            if (typeof el.querySelectorAll !== 'function' || (el.children && el.children.length > 24)) continue;
            hops++;
            const imgs = el.querySelectorAll('img');
            for (const img of imgs) {
              if (checkedImgs.has(img)) continue;
              checkedImgs.add(img);
              if (pointInRect(img, e.clientX, e.clientY)) {
                const candidate = toAbsMediaUrl(img.currentSrc || img.src);
                if (candidate) { imageUrl = candidate; break; }
              }
            }
            if (imageUrl) break;
          }
        }

        if (!imageUrl) {
          let bgHops = 0;
          for (const el of candidates) {
            if (bgHops >= 6) break;
            const tag = String(el.tagName || '').toUpperCase();
            if (tag === 'BODY' || tag === 'HTML') continue;
            bgHops++;
            const bg = extractBgImageUrl(el);
            if (bg) { imageUrl = bg; break; }
          }
        }

        if (!mediaUrl) {
          const checkedVids = new Set();
          let hops = 0;
          for (const el of candidates) {
            if (hops >= 6) break;
            const tag = String(el.tagName || '').toUpperCase();
            if (tag === 'BODY' || tag === 'HTML' || tag === 'MAIN') continue;
            if (typeof el.querySelectorAll !== 'function' || (el.children && el.children.length > 24)) continue;
            hops++;
            const vids = el.querySelectorAll('video');
            for (const vid of vids) {
              if (checkedVids.has(vid)) continue;
              checkedVids.add(vid);
              if (pointInRect(vid, e.clientX, e.clientY)) {
                const candidate = toAbsMediaUrl(vid.currentSrc || vid.src || vid.querySelector('source[src]')?.src);
                if (candidate) { mediaUrl = candidate; break; }
              }
            }
            if (mediaUrl) break;
          }
        }

        let selectedText = '';
        try {
          const sel = window.getSelection ? String(window.getSelection() || '').trim() : '';
          if (sel) selectedText = sel.slice(0, 500);
        } catch {}
        let isEditable = false;
        try {
          const t = e.target;
          if (t && t.nodeType === 1) {
            const tag = String(t.tagName || '').toUpperCase();
            if (tag === 'TEXTAREA' || t.isContentEditable) {
              isEditable = true;
            } else if (tag === 'INPUT') {
              const it = String(t.type || 'text').toLowerCase();
              if (!['button', 'submit', 'reset', 'checkbox', 'radio', 'image', 'file', 'range', 'color'].includes(it)) {
                isEditable = true;
              }
            }
          }
        } catch {}

        void sendToRust({
          type: 'CONTEXT_MENU_TARGET',
          imageUrl: imageUrl || null,
          mediaUrl: mediaUrl || null,
          linkUrl: linkUrl || null,
          downloadAttr: downloadAttr || null,
          pageUrl: location.href,
          selectedText: selectedText || null,
          isEditable,
        }).catch(() => {});
      } catch {}
    }, true);
  }

  function fetchBlobForDownload(payload) {
    const rawUrl = String(payload?.url || '').trim();
    if (!rawUrl) return;
    const filenameHint = String(payload?.filenameHint || '').trim();
    fetch(rawUrl)
      .then(r => r.blob())
      .then(blob => new Promise((resolve, reject) => {
        const fr = new FileReader();
        fr.onload = () => resolve(String(fr.result || ''));
        fr.onerror = () => reject(new Error('FileReader failed'));
        fr.readAsDataURL(blob);
      }))
      .then(dataUrl => {
        if (typeof dataUrl === 'string' && dataUrl.startsWith('data:')) {
          void sendToRust({ type: 'DOWNLOAD_DATA_URL', dataUrl, filenameHint }).catch(() => {});
        }
      })
      .catch(() => {});
  }

  function installStoreExtensionHelper() {
    const host = String(location.hostname || '').toLowerCase();
    const isChromeStore = host === 'chromewebstore.google.com' || host === 'chrome.google.com';
    if (!isChromeStore) return;

    let dismissedForKey = '';
    let activeKey = '';
    let hostEl = null;
    let pillBtn = null;
    let subEl = null;
    let busy = false;

    function detectChromeStoreTarget() {
      const h = String(location.hostname || '').toLowerCase();
      if (h !== 'chromewebstore.google.com' && h !== 'chrome.google.com') return null;
      const parts = String(location.pathname || '').split('/').filter(Boolean);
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

    function removeBanner() {
      if (hostEl && hostEl.parentNode) {
        hostEl.parentNode.removeChild(hostEl);
      }
      hostEl = null;
      pillBtn = null;
      subEl = null;
    }

    function ensureBanner(target) {
      if (hostEl && document.documentElement.contains(hostEl)) return;
      removeBanner();
      hostEl = document.createElement('div');
      hostEl.id = '__wb_store_ext_bar';
      hostEl.style.cssText = 'position:fixed;top:14px;right:16px;z-index:2147483647;font-family:-apple-system,BlinkMacSystemFont,"SF Pro Text",system-ui,sans-serif;';
      const shadow = hostEl.attachShadow({ mode: 'closed' });
      const style = document.createElement('style');
      style.textContent = `
        .wb-pill {
          display:flex;align-items:center;gap:10px;
          background:rgba(24,24,28,0.92);color:#f5f5f7;
          border:1px solid rgba(255,255,255,0.16);border-radius:12px;
          padding:8px 10px 8px 12px;box-shadow:0 10px 28px rgba(0,0,0,0.34);
          backdrop-filter:blur(16px);-webkit-backdrop-filter:blur(16px);
          font-size:12.5px;line-height:1.25;max-width:340px;
        }
        .wb-meta { display:flex;flex-direction:column;gap:2px;min-width:0; }
        .wb-title { font-weight:600;white-space:nowrap;overflow:hidden;text-overflow:ellipsis; }
        .wb-sub { font-size:11px;color:rgba(245,245,247,0.72);white-space:nowrap;overflow:hidden;text-overflow:ellipsis; }
        .wb-btn {
          border:0;border-radius:8px;padding:6px 12px;cursor:pointer;
          font-weight:600;font-size:12px;white-space:nowrap;
          background:#0a84ff;color:#fff;transition:opacity 0.14s ease,transform 0.12s ease;
        }
        .wb-btn:hover:not(:disabled) { opacity:0.92; }
        .wb-btn:active:not(:disabled) { transform:scale(0.97); }
        .wb-btn:disabled { opacity:0.65;cursor:default; }
        .wb-btn.is-done { background:#28a745; }
        .wb-btn.is-err { background:#d9534f; }
        .wb-close {
          border:0;background:transparent;color:rgba(245,245,247,0.65);
          cursor:pointer;font-size:15px;line-height:1;padding:2px 4px;border-radius:6px;
        }
        .wb-close:hover { color:#fff;background:rgba(255,255,255,0.12); }
      `;
      const wrap = document.createElement('div');
      wrap.className = 'wb-pill';
      const meta = document.createElement('div');
      meta.className = 'wb-meta';
      const title = document.createElement('div');
      title.className = 'wb-title';
      title.textContent = 'Navigator Extensions';
      subEl = document.createElement('div');
      subEl.className = 'wb-sub';
      subEl.textContent = target.storeLabel;
      meta.append(title, subEl);

      pillBtn = document.createElement('button');
      pillBtn.type = 'button';
      pillBtn.className = 'wb-btn';
      pillBtn.textContent = 'Add to Navigator';

      const closeBtn = document.createElement('button');
      closeBtn.type = 'button';
      closeBtn.className = 'wb-close';
      closeBtn.setAttribute('aria-label', 'Dismiss');
      closeBtn.textContent = '×';
      closeBtn.addEventListener('click', () => {
        dismissedForKey = activeKey;
        removeBanner();
      });

      pillBtn.addEventListener('click', () => {
        if (busy) return;
        const cur = detectChromeStoreTarget();
        if (!cur) return;
        runStoreInstall(cur.installUrl);
      });

      wrap.append(meta, pillBtn, closeBtn);
      shadow.append(style, wrap);
      (document.body || document.documentElement).appendChild(hostEl);
    }

    function runStoreInstall(url) {
      if (busy) return;
      busy = true;
      if (pillBtn) {
        pillBtn.disabled = true;
        pillBtn.className = 'wb-btn';
        pillBtn.textContent = 'Installing…';
      }
      if (subEl) subEl.textContent = 'Downloading & normalizing…';
      void sendToRust({ type: 'WEBEXT_STORE_INSTALL', url })
        .then((res) => {
          busy = false;
          if (res && res.ok) {
            const nm = res.extension?.name || 'Extension';
            if (pillBtn) {
              pillBtn.disabled = false;
              pillBtn.className = 'wb-btn is-done';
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
            pillBtn.disabled = false;
            pillBtn.className = 'wb-btn is-err';
            pillBtn.textContent = 'Retry';
          }
          if (subEl) {
            subEl.textContent = String(err?.message || err || 'Install failed').slice(0, 72);
          }
        });
    }

    function syncStoreUi() {
      const target = detectChromeStoreTarget();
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
          pillBtn.disabled = false;
          pillBtn.className = 'wb-btn';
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
                pillBtn.disabled = true;
                pillBtn.textContent = 'macOS 15.4+';
              }
              return;
            }
            if (res.installed && pillBtn && !busy) {
              pillBtn.className = 'wb-btn is-done';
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
