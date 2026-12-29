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

