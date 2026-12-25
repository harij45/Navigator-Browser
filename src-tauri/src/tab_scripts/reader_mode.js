(() => {
  const READER_SYM = Symbol.for('__wb_toggle_reader_mode');
  if (typeof globalThis[READER_SYM] === 'function') return;
  function notifyReaderState(active) {
    try {
      const fn = globalThis[Symbol.for('__wb_reader_notify')];
      if (typeof fn === 'function') fn(Boolean(active));
    } catch {}
  }
  // ── Distraction-Free Reader Mode (Readability-Style Extraction + Shadow DOM Overlay) ──
  const READER_HOST_ID = '__wb_reader_mode_host__';
  let readerKeyHandler = null;

  const READABILITY_UNLIKELY_RE =
    /-ad-|ai2html|banner|breadcrumbs|combx|comment|community|cover-wrap|disqus|extra|footer|gdpr|header|legends|menu|related|remark|replies|rss|shoutbox|sidebar|skyscraper|social|sponsor|supplemental|ad-break|agegate|pagination|pager|popup|yom-remote|newsletter|subscribe|cookie|consent|share-bar|share-buttons|promo|recommended/i;
  const READABILITY_OK_MAYBE_RE =
    /and|article|body|column|content|main|shadow|story|entry|post/i;
  const READABILITY_POSITIVE_RE =
    /article|body|content|entry|hentry|h-entry|main|page|pagination|post|text|blog|story|prose|markdown/i;
  const READABILITY_NEGATIVE_RE =
    /-ad-|hidden|^hid$| hid$| hid |^hid |banner|combx|comment|com-|contact|foot|footer|footnote|gdpr|masthead|media|meta|outbrain|promo|related|scroll|share|shoutbox|sidebar|skyscraper|sponsor|shopping|tags|tool|widget|nav|menu|subscribe|newsletter/i;

  function readMetaContent(selectors) {
    for (const sel of selectors) {
      try {
        const el = document.querySelector(sel);
        const val = el?.getAttribute('content')?.trim() || el?.textContent?.trim() || '';
        if (val) return val;
      } catch {}
    }
    return '';
  }

  function extractJsonLdArticleMeta() {
    const out = { title: '', byline: '', published: '', siteName: '' };
    try {
      const scripts = document.querySelectorAll('script[type="application/ld+json"]');
      for (const s of scripts) {
        let parsed = null;
        try { parsed = JSON.parse(s.textContent || ''); } catch { continue; }
        const queue = Array.isArray(parsed) ? [...parsed] : [parsed];
        while (queue.length) {
          const item = queue.shift();
          if (!item || typeof item !== 'object') continue;
          if (Array.isArray(item['@graph'])) queue.push(...item['@graph']);
          const t = String(item['@type'] || '');
          if (/Article|NewsArticle|BlogPosting|Report|ScholarlyArticle|WebPage/i.test(t)) {
            if (!out.title && typeof item.headline === 'string') out.title = item.headline.trim();
            if (!out.published && typeof item.datePublished === 'string') out.published = item.datePublished.trim();
            if (!out.siteName && item.publisher && typeof item.publisher.name === 'string') {
              out.siteName = item.publisher.name.trim();
            }
            if (!out.byline && item.author) {
              const authors = Array.isArray(item.author) ? item.author : [item.author];
              const names = authors
                .map((a) => (typeof a === 'string' ? a : a?.name || ''))
                .map((n) => String(n).trim())
                .filter(Boolean);
              if (names.length) out.byline = names.join(', ');
            }
          }
        }
      }
    } catch {}
    return out;
  }

  function formatPublishedDate(raw) {
    if (!raw) return '';
    try {
      const d = new Date(raw);
      if (!Number.isNaN(d.getTime())) {
        return d.toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
      }
    } catch {}
    return '';
  }

  function getLinkDensity(node) {
    const textLen = (node.textContent || '').trim().length;
    if (textLen === 0) return 0;
    let linkLen = 0;
    for (const a of node.querySelectorAll('a')) {
      const href = a.getAttribute('href') || '';
      const coeff = href.startsWith('#') ? 0.3 : 1;
      linkLen += ((a.textContent || '').trim().length) * coeff;
    }
    return linkLen / textLen;
  }

  function getClassWeight(node) {
    let weight = 0;
    const cls = typeof node.className === 'string' ? node.className : '';
    const id = typeof node.id === 'string' ? node.id : '';
    if (cls) {
      if (READABILITY_NEGATIVE_RE.test(cls)) weight -= 25;
      if (READABILITY_POSITIVE_RE.test(cls)) weight += 25;
    }
    if (id) {
      if (READABILITY_NEGATIVE_RE.test(id)) weight -= 25;
      if (READABILITY_POSITIVE_RE.test(id)) weight += 25;
    }
    return weight;
  }

  function resolveLazyImageSrc(img) {
    const attrs = ['data-src', 'data-original', 'data-lazy-src', 'data-url', 'data-actualsrc'];
    let src = (img.getAttribute('src') || '').trim();
    if (!src || src.startsWith('data:image/svg') || src.startsWith('data:image/gif')) {
      for (const a of attrs) {
        const v = (img.getAttribute(a) || '').trim();
        if (v && !v.startsWith('data:image/svg')) {
          src = v;
          break;
        }
      }
    }
    if (!src) {
      const srcset = (img.getAttribute('data-srcset') || img.getAttribute('srcset') || '').trim();
      if (srcset) {
        const parts = srcset.split(',').map((p) => p.trim().split(/\s+/)[0]).filter(Boolean);
        if (parts.length) src = parts[parts.length - 1];
      }
    }
    if (!src || src.startsWith('data:image/svg')) return '';
    try {
      return new URL(src, document.baseURI).href;
    } catch {
      return src;
    }
  }

  function extractReadableArticle() {
    const ld = extractJsonLdArticleMeta();
    const host = location.hostname.replace(/^www\./i, '');
    const siteName =
      readMetaContent(['meta[property="og:site_name"]', 'meta[name="application-name"]']) ||
      ld.siteName ||
      host;

    let title =
      readMetaContent(['meta[property="og:title"]', 'meta[name="twitter:title"]']) ||
      ld.title ||
      document.querySelector('article h1, main h1, h1')?.innerText?.trim() ||
      document.title ||
      host;
    if (title && siteName && title.length > siteName.length + 6) {
      const escapedSite = siteName.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
      title = title.replace(new RegExp(`\\s*[|\\-–—·:]\\s*${escapedSite}\\s*$`, 'i'), '').trim();
    }

    const byline =
      readMetaContent(['meta[name="author"]', 'meta[property="article:author"]', 'meta[name="byl"]']) ||
      ld.byline ||
      document.querySelector('[rel="author"], .byline, .author-name, .post-author, [itemprop="author"]')?.innerText?.trim() ||
      '';

    const rawDate =
      readMetaContent(['meta[property="article:published_time"]', 'meta[name="publish-date"]', 'meta[name="date"]']) ||
      ld.published ||
      document.querySelector('article time[datetime], time[datetime]')?.getAttribute('datetime')?.trim() ||
      '';
    const publishedDate = formatPublishedDate(rawDate);

    // Work on a detached clone of document.body so the live page is never mutated
    const workRoot = (document.body || document.documentElement).cloneNode(true);
    workRoot
      .querySelectorAll(
        'script, style, noscript, template, iframe, nav, footer, aside, form, button, input, select, textarea, svg, canvas, [role="navigation"], [role="banner"], [role="contentinfo"], [aria-hidden="true"], [hidden]'
      )
      .forEach((n) => n.remove());

    // Prune unlikely boilerplate containers before scoring
    for (const el of [...workRoot.querySelectorAll('*')]) {
      if (!el.parentNode) continue;
      const tag = el.tagName;
      if (tag === 'BODY' || tag === 'MAIN' || tag === 'ARTICLE') continue;
      const matchStr = `${typeof el.className === 'string' ? el.className : ''} ${el.id || ''}`;
      if (
        matchStr.trim() &&
        READABILITY_UNLIKELY_RE.test(matchStr) &&
        !READABILITY_OK_MAYBE_RE.test(matchStr)
      ) {
        el.remove();
      }
    }

    // Score candidate ancestor blocks from substantive text paragraphs (Readability algorithm)
    const scores = new Map();
    const initScore = (el) => {
      if (scores.has(el)) return scores.get(el);
      let base = 0;
      switch (el.tagName) {
        case 'ARTICLE': base = 10; break;
        case 'MAIN': base = 8; break;
        case 'DIV': base = 5; break;
        case 'SECTION': base = 4; break;
        case 'PRE': case 'TD': case 'BLOCKQUOTE': base = 3; break;
        case 'UL': case 'OL': case 'DL': base = -3; break;
        default: base = 0;
      }
      base += getClassWeight(el);
      scores.set(el, base);
      return base;
    };

    const textBlocks = workRoot.querySelectorAll('p, pre, td, blockquote, li');
    for (const block of textBlocks) {
      const parent = block.parentElement;
      if (!parent) continue;
      const text = (block.textContent || '').replace(/\s+/g, ' ').trim();
      if (text.length < 25) continue;
      const commas = (text.match(/[,，]/g) || []).length;
      const contentScore = 1 + commas + Math.min(Math.floor(text.length / 100), 3);
      scores.set(parent, initScore(parent) + contentScore);
      const grandParent = parent.parentElement;
      if (grandParent && grandParent !== workRoot) {
        scores.set(grandParent, initScore(grandParent) + contentScore / 2);
      }
    }

    // Also seed semantic containers directly
    for (const el of workRoot.querySelectorAll('article, main, [role="main"]')) {
      initScore(el);
    }

    let topCandidate = null;
    let topScore = 0;
    for (const [el, rawScore] of scores.entries()) {
      const adjusted = rawScore * (1 - getLinkDensity(el));
      scores.set(el, adjusted);
      if (adjusted > topScore) {
        topScore = adjusted;
        topCandidate = el;
      }
    }
    if (!topCandidate) topCandidate = workRoot;

    // Sibling inclusion pass: merge adjacent sibling sections belonging to the same article
    const articleContainer = document.createElement('div');
    const parentOfTop = topCandidate.parentElement;
    if (parentOfTop && topCandidate !== workRoot) {
      const siblingThreshold = Math.max(10, topScore * 0.2);
      const topClass = typeof topCandidate.className === 'string' ? topCandidate.className.trim() : '';
      for (const sib of [...parentOfTop.children]) {
        let include = sib === topCandidate;
        if (!include) {
          const sibScore = scores.get(sib) || 0;
          const bonus =
            topClass && typeof sib.className === 'string' && sib.className.trim() === topClass
              ? topScore * 0.2
              : 0;
          if (sibScore + bonus >= siblingThreshold) {
            include = true;
          } else if (sib.tagName === 'P') {
            const txt = (sib.textContent || '').trim();
            const ldRatio = getLinkDensity(sib);
            if ((txt.length > 80 && ldRatio < 0.25) || (txt.length > 0 && ldRatio === 0 && /\.( |$)/.test(txt))) {
              include = true;
            }
          }
        }
        if (include) {
          articleContainer.appendChild(sib.cloneNode(true));
        }
      }
    } else {
      articleContainer.appendChild(topCandidate.cloneNode(true));
    }

    // Clean and normalize extracted article DOM
    articleContainer.querySelectorAll('header').forEach((h) => {
      if ((h.textContent || '').trim().length < 220) h.remove();
    });

    const normTitle = title.toLowerCase().replace(/\s+/g, ' ').trim();
    const firstH1 = articleContainer.querySelector('h1');
    if (firstH1) {
      const h1Text = (firstH1.textContent || '').toLowerCase().replace(/\s+/g, ' ').trim();
      if (h1Text === normTitle || normTitle.startsWith(h1Text) || h1Text.startsWith(normTitle)) {
        firstH1.remove();
      }
    }

    let hasBodyImage = false;
    articleContainer.querySelectorAll('*').forEach((el) => {
      if (el.tagName === 'IMG') {
        const resolved = resolveLazyImageSrc(el);
        const w = Number(el.getAttribute('width') || 0);
        const h = Number(el.getAttribute('height') || 0);
        if (!resolved || (w > 0 && w < 32 && h > 0 && h < 32)) {
          el.remove();
          return;
        }
        el.setAttribute('src', resolved);
        el.setAttribute('loading', 'lazy');
        hasBodyImage = true;
      } else if (el.tagName === 'A') {
        const href = (el.getAttribute('href') || '').trim();
        if (href && !href.startsWith('#') && !href.startsWith('javascript:')) {
          try {
            el.setAttribute('href', new URL(href, document.baseURI).href);
            el.setAttribute('target', '_blank');
            el.setAttribute('rel', 'noopener noreferrer');
          } catch {}
        }
      }
      for (const attr of [...el.attributes]) {
        const name = attr.name.toLowerCase();
        const keep =
          (el.tagName === 'IMG' && (name === 'src' || name === 'alt' || name === 'loading')) ||
          (el.tagName === 'A' && (name === 'href' || name === 'target' || name === 'rel')) ||
          ((el.tagName === 'TD' || el.tagName === 'TH') && (name === 'colspan' || name === 'rowspan'));
        if (!keep) {
          el.removeAttribute(attr.name);
        }
      }
    });

    // Drop empty paragraphs/divs left behind after stripping junk
    articleContainer.querySelectorAll('p, div, section').forEach((el) => {
      if (!el.querySelector('img, pre, code, table, blockquote') && !(el.textContent || '').trim()) {
        el.remove();
      }
    });

    const heroImage = !hasBodyImage
      ? readMetaContent(['meta[property="og:image"]', 'meta[name="twitter:image"]'])
      : '';

    const plainText = (articleContainer.textContent || '').replace(/\s+/g, ' ').trim();
    const words = plainText ? plainText.split(/\s+/).length : 0;
    const readMins = Math.max(1, Math.round(words / 220));
    const bodyNodes = document.createDocumentFragment();
    while (articleContainer.firstChild) {
      bodyNodes.appendChild(articleContainer.firstChild);
    }
    return {
      title,
      byline,
      siteName,
      publishedDate,
      heroImage,
      host,
      readMins,
      bodyNodes,
    };
  }

  function exitReaderMode(notify) {
    const existing = document.getElementById(READER_HOST_ID);
    if (existing) existing.remove();
    if (readerKeyHandler) {
      window.removeEventListener('keydown', readerKeyHandler, true);
      readerKeyHandler = null;
    }
    document.documentElement.style.overflow = '';
    if (notify) {
      notifyReaderState(false);
    }
  }

  function toggleReaderMode() {
    if (document.getElementById(READER_HOST_ID)) {
      exitReaderMode(true);
      return { ok: true, active: false };
    }
    const article = extractReadableArticle();
    const host = document.createElement('div');
    host.id = READER_HOST_ID;
    host.style.cssText = 'position:fixed;inset:0;z-index:2147483647;';
    const shadow = host.attachShadow({ mode: 'open' });

    const prefersDark = window.matchMedia?.('(prefers-color-scheme: dark)')?.matches;
    let theme = prefersDark ? 'dark' : 'light';
    let fontSize = 18;
    let fontMode = 0; // 0 = serif, 1 = sans, 2 = mono
    let widthMode = 1; // 0 = narrow (600), 1 = medium (700), 2 = wide (840)
    const WIDTHS = [600, 700, 840];
    const WIDTH_LABELS = ['Narrow', 'Medium', 'Wide'];
    const FONT_LABELS = ['Serif', 'Sans', 'Mono'];
    const FONT_STACKS = [
      'New York, Georgia, "Iowan Old Style", Cambria, serif',
      '-apple-system, BlinkMacSystemFont, "SF Pro Text", sans-serif',
      'ui-monospace, SFMono-Regular, Menlo, monospace',
    ];

    const style = document.createElement('style');
    style.textContent = `
      :host { all: initial; }
      .wrap {
        position: fixed; inset: 0; overflow-y: auto;
        background: var(--bg); color: var(--fg);
        font-family: var(--font);
        transition: background 160ms ease, color 160ms ease;
      }
      .wrap[data-theme="light"] { --bg: #ffffff; --fg: #1b1e24; --muted: #626978; --bar: rgba(255,255,255,0.92); --border: rgba(0,0,0,0.09); --accent: #2563eb; --code: rgba(0,0,0,0.05); }
      .wrap[data-theme="sepia"] { --bg: #f6efe2; --fg: #2c2419; --muted: #6e5f4b; --bar: rgba(246,239,226,0.94); --border: rgba(44,36,25,0.12); --accent: #9a5b13; --code: rgba(44,36,25,0.07); }
      .wrap[data-theme="dark"]  { --bg: #141519; --fg: #e5e7ee; --muted: #8f96a6; --bar: rgba(20,21,25,0.92); --border: rgba(255,255,255,0.09); --accent: #60a5fa; --code: rgba(255,255,255,0.07); }
      .bar {
        position: sticky; top: 0; z-index: 2;
        display: flex; align-items: center; justify-content: space-between; gap: 12px;
        padding: 10px 22px; background: var(--bar); backdrop-filter: blur(14px);
        -webkit-backdrop-filter: blur(14px);
        border-bottom: 1px solid var(--border);
        font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", sans-serif;
      }
      .meta { font-size: 12px; color: var(--muted); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
      .controls { display: flex; align-items: center; gap: 6px; flex-shrink: 0; }
      .btn {
        appearance: none; border: 1px solid var(--border); background: transparent;
        color: var(--fg); border-radius: 7px; padding: 4px 10px; font-size: 12px;
        font-weight: 500; cursor: pointer;
      }
      .btn:hover { background: var(--code); }
      .btn.active { border-color: var(--accent); color: var(--accent); }
      .article {
        max-width: var(--col-w, 700px); margin: 40px auto 96px; padding: 0 26px;
        font-size: var(--size); line-height: 1.72;
        transition: max-width 150ms ease;
      }
      .reader-kicker {
        font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", sans-serif;
        font-size: 12px; font-weight: 600; text-transform: uppercase; letter-spacing: 0.05em;
        color: var(--accent); margin: 0 0 8px;
      }
      .article h1.reader-title {
        font-size: 1.9em; line-height: 1.22; margin: 0 0 10px; letter-spacing: -0.02em;
      }
      .reader-byline {
        font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", sans-serif;
        font-size: 13px; color: var(--muted); margin: 0 0 26px; padding-bottom: 18px;
        border-bottom: 1px solid var(--border);
      }
      .reader-hero {
        width: 100%; max-height: 440px; object-fit: cover; border-radius: 10px;
        margin: 0 0 26px; display: block;
      }
      .body p, .body li { margin: 0 0 1.05em; }
      .body h2, .body h3, .body h4 { margin: 1.5em 0 0.55em; line-height: 1.3; }
      .body a { color: var(--accent); text-decoration: underline; text-underline-offset: 2px; }
      .body img { max-width: 100%; height: auto; border-radius: 10px; margin: 18px 0; display: block; }
      .body figure { margin: 20px 0; }
      .body figcaption { font-size: 0.82em; color: var(--muted); margin-top: 6px; }
      .body table { width: 100%; border-collapse: collapse; margin: 18px 0; font-size: 0.9em; }
      .body th, .body td { border: 1px solid var(--border); padding: 7px 10px; text-align: left; }
      .body pre, .body code {
        font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
        background: var(--code); border-radius: 6px;
      }
      .body code { padding: 2px 5px; font-size: 0.86em; }
      .body pre { padding: 14px 16px; overflow-x: auto; line-height: 1.5; }
      .body pre code { padding: 0; background: none; }
      .body blockquote {
        margin: 18px 0; padding: 2px 0 2px 16px;
        border-left: 3px solid var(--accent); color: var(--muted);
      }
    `;

    // Build Reader Mode UI via DOM APIs (no innerHTML) so strict Trusted Types CSP never blocks it.
    const wrap = document.createElement('div');
    wrap.className = 'wrap';

    const bar = document.createElement('div');
    bar.className = 'bar';
    const metaEl = document.createElement('div');
    metaEl.className = 'meta';
    metaEl.textContent = `${article.siteName || article.host} · ${article.readMins} min read`;
    const controlsEl = document.createElement('div');
    controlsEl.className = 'controls';
    const makeBtn = (label, opts) => {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'btn';
      b.textContent = label;
      if (opts.act) b.dataset.act = opts.act;
      if (opts.themeBtn) b.dataset.themeBtn = opts.themeBtn;
      if (opts.title) b.title = opts.title;
      return b;
    };
    controlsEl.append(
      makeBtn('A−', { act: 'font-dec', title: 'Smaller text' }),
      makeBtn('A+', { act: 'font-inc', title: 'Larger text' }),
      makeBtn('Serif', { act: 'font-face', title: 'Cycle font family' }),
      makeBtn('Medium', { act: 'col-width', title: 'Cycle column width' }),
      makeBtn('Light', { themeBtn: 'light' }),
      makeBtn('Sepia', { themeBtn: 'sepia' }),
      makeBtn('Dark', { themeBtn: 'dark' }),
      makeBtn('Done', { act: 'close', title: 'Exit Reader Mode (Esc)' })
    );
    bar.append(metaEl, controlsEl);

    const articleEl = document.createElement('article');
    articleEl.className = 'article';
    if (article.siteName && article.siteName.toLowerCase() !== article.host.toLowerCase()) {
      const kicker = document.createElement('div');
      kicker.className = 'reader-kicker';
      kicker.textContent = article.siteName;
      articleEl.appendChild(kicker);
    }
    const titleEl = document.createElement('h1');
    titleEl.className = 'reader-title';
    titleEl.textContent = article.title;
    const bylineEl = document.createElement('div');
    bylineEl.className = 'reader-byline';
    bylineEl.textContent = [article.byline, article.publishedDate, `${article.readMins} min read`]
      .filter(Boolean)
      .join(' · ');
    articleEl.append(titleEl, bylineEl);

    if (article.heroImage) {
      const hero = document.createElement('img');
      hero.className = 'reader-hero';
      hero.src = article.heroImage;
      hero.alt = '';
      hero.addEventListener('error', () => hero.remove(), { once: true });
      articleEl.appendChild(hero);
    }

    const bodyEl = document.createElement('div');
    bodyEl.className = 'body';
    if (article.bodyNodes) {
      bodyEl.appendChild(article.bodyNodes);
    }
    articleEl.appendChild(bodyEl);
    wrap.append(bar, articleEl);

    const applyAppearance = () => {
      wrap.dataset.theme = theme;
      wrap.style.setProperty('--size', `${fontSize}px`);
      wrap.style.setProperty('--font', FONT_STACKS[fontMode]);
      wrap.style.setProperty('--col-w', `${WIDTHS[widthMode]}px`);
      const faceBtn = wrap.querySelector('[data-act="font-face"]');
      if (faceBtn) faceBtn.textContent = FONT_LABELS[fontMode];
      const widthBtn = wrap.querySelector('[data-act="col-width"]');
      if (widthBtn) widthBtn.textContent = WIDTH_LABELS[widthMode];
      wrap.querySelectorAll('[data-theme-btn]').forEach((b) => {
        b.classList.toggle('active', b.dataset.themeBtn === theme);
      });
    };
    applyAppearance();

    wrap.addEventListener('click', (e) => {
      const btn = e.target?.closest?.('button');
      if (!btn) return;
      const act = btn.dataset.act;
      if (act === 'close') {
        exitReaderMode(true);
      } else if (act === 'font-dec') {
        fontSize = Math.max(14, fontSize - 2);
        applyAppearance();
      } else if (act === 'font-inc') {
        fontSize = Math.min(28, fontSize + 2);
        applyAppearance();
      } else if (act === 'font-face') {
        fontMode = (fontMode + 1) % FONT_STACKS.length;
        applyAppearance();
      } else if (act === 'col-width') {
        widthMode = (widthMode + 1) % WIDTHS.length;
        applyAppearance();
      } else if (btn.dataset.themeBtn) {
        theme = btn.dataset.themeBtn;
        applyAppearance();
      }
    });

    shadow.append(style, wrap);
    document.documentElement.appendChild(host);
    document.documentElement.style.overflow = 'hidden';

    readerKeyHandler = (e) => {
      if (!e.isTrusted) return;
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopImmediatePropagation();
        exitReaderMode(true);
      }
    };
    window.addEventListener('keydown', readerKeyHandler, true);
    notifyReaderState(true);
    return { ok: true, active: true };
  }

  globalThis[READER_SYM] = toggleReaderMode;
})();
