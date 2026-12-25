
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
