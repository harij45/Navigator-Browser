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

