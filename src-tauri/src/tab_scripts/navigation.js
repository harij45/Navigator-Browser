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

