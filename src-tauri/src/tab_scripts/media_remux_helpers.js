
  // ── Transparent MKV / Unsupported-Container HLS Remux Bridge ──
  const nativeMediaSrcDesc = (() => {
    try {
      return Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, 'src') || null;
    } catch {
      return null;
    }
  })();
  const nativeMediaLoad = (() => {
    try {
      return typeof HTMLMediaElement !== 'undefined' ? HTMLMediaElement.prototype.load : null;
    } catch {
      return null;
    }
  })();
  const nativeCanPlayType = (() => {
    try {
      return typeof HTMLMediaElement !== 'undefined' ? HTMLMediaElement.prototype.canPlayType : null;
    } catch {
      return null;
    }
  })();
  const nativeSetAttribute = (() => {
    try {
      return typeof Element !== 'undefined' ? Element.prototype.setAttribute : null;
    } catch {
      return null;
    }
  })();
  const nativeRemoveAttribute = (() => {
    try {
      return typeof Element !== 'undefined' ? Element.prototype.removeAttribute : null;
    } catch {
      return null;
    }
  })();

  const remuxStateMap = new WeakMap();
  const remuxAttemptedMap = new WeakMap();
  const remuxSeqMap = new WeakMap();
  const remuxProxiedSet = new WeakSet();
  let mediaRemuxAvailable = __MEDIA_REMUX_AVAILABLE__;

  function isLoopbackRemuxUrl(raw) {
    const s = String(raw || '').trim();
    return /^http:\/\/127\.0\.0\.1:\d+\/wb-media\//i.test(s);
  }

  function resolveHttpUrl(raw) {
    const s = String(raw || '').trim();
    if (!s) return '';
    if (s.startsWith('blob:') || s.startsWith('data:') || s.startsWith('mediasource:')) return '';
    try {
      const u = new URL(s, location.href);
      if (u.protocol === 'http:' || u.protocol === 'https:') return u.href;
    } catch {}
    return '';
  }

  function looksLikeUnsupportedContainerUrl(raw) {
    const abs = resolveHttpUrl(raw);
    if (!abs || isLoopbackRemuxUrl(abs)) return false;
    try {
      const u = new URL(abs);
      let decodedPath = u.pathname || '';
      try { decodedPath = decodeURIComponent(decodedPath); } catch {}
      if (/\.(mkv|mka|mks|avi|flv|wmv|ogv|mts|m2ts)$/i.test(decodedPath)) {
        return true;
      }
      for (const [, val] of u.searchParams) {
        let dec = val;
        try { dec = decodeURIComponent(val); } catch {}
        if (/\.(mkv|mka|mks|avi|flv|wmv|ogv|mts|m2ts)$/i.test(dec)) {
          return true;
        }
      }
    } catch {}
    return false;
  }

  function getNativeMediaSrc(el) {
    try {
      if (nativeMediaSrcDesc?.get) return String(nativeMediaSrcDesc.get.call(el) || '');
      return String(el.getAttribute?.('src') || '');
    } catch {
      return '';
    }
  }

  function setNativeMediaSrc(el, url) {
    try {
      if (nativeMediaSrcDesc?.set) {
        nativeMediaSrcDesc.set.call(el, url);
      } else if (nativeSetAttribute) {
        nativeSetAttribute.call(el, 'src', url);
      }
    } catch {}
  }

  function nextRemuxSeq(el) {
    const next = (remuxSeqMap.get(el) || 0) + 1;
    remuxSeqMap.set(el, next);
    return next;
  }

  function markRemuxAttempted(el, url) {
    let set = remuxAttemptedMap.get(el);
    if (!set) {
      set = new Set();
      remuxAttemptedMap.set(el, set);
    }
    set.add(url);
  }

  function wasRemuxAttempted(el, url) {
    const set = remuxAttemptedMap.get(el);
    return Boolean(set && set.has(url));
  }

  const remuxTrackUiMap = new WeakMap();

  function teardownRemuxTracksUi(el) {
    const ui = remuxTrackUiMap.get(el);
    if (ui) {
      remuxTrackUiMap.delete(el);
      try { ui.cleanup(); } catch {}
    }
    try {
      const tracks = el.querySelectorAll('track[data-wb-remux-track="1"]');
      for (const tr of tracks) tr.remove();
    } catch {}
  }

  function formatTrackLabel(track, idx, kind) {
    const parts = [];
    if (track.title && String(track.title).trim()) {
      parts.push(String(track.title).trim());
    }
    const lang = track.language && String(track.language).trim() && String(track.language).toLowerCase() !== 'und'
      ? String(track.language).trim().toUpperCase()
      : '';
    if (lang && !parts.some((p) => p.toUpperCase().includes(lang))) {
      parts.push(lang);
    }
    if (kind === 'audio') {
      const ch = Number(track.channels || 0);
      if (ch === 6) parts.push('5.1');
      else if (ch === 8) parts.push('7.1');
      else if (ch === 2) parts.push('Stereo');
      else if (ch === 1) parts.push('Mono');
      if (track.codec) parts.push(String(track.codec).toUpperCase());
    }
    if (parts.length === 0) {
      return (kind === 'audio' ? 'Audio ' : 'Subtitle ') + String(idx + 1);
    }
    return parts.join(' · ');
  }

  function attachRemuxTracksUi(el, hlsUrl, seq) {
    teardownRemuxTracksUi(el);
    const baseUrl = String(hlsUrl || '').replace(/\/[^/]+$/, '');
    if (!baseUrl) return;

    fetch(baseUrl + '/tracks.json', { mode: 'cors', credentials: 'omit' })
      .then((r) => (r.ok ? r.json() : null))
      .then((data) => {
        if (!data || remuxSeqMap.get(el) !== seq || !el.isConnected) return;
        const audioTracks = Array.isArray(data.audioTracks) ? data.audioTracks : [];
        const subtitleTracks = Array.isArray(data.subtitleTracks) ? data.subtitleTracks : [];
        let activeAudioIndex = typeof data.activeAudioIndex === 'number' ? data.activeAudioIndex : null;
        let activeSubIndex = -1;

        // Populate native <track> elements for embedded text subtitles (disabled until chosen)
        const trackElements = new Map();
        for (let i = 0; i < subtitleTracks.length; i += 1) {
          const st = subtitleTracks[i];
          try {
            const tr = document.createElement('track');
            tr.kind = 'subtitles';
            tr.setAttribute('data-wb-remux-track', '1');
            tr.label = formatTrackLabel(st, i, 'subtitle');
            if (st.language) tr.srclang = String(st.language).slice(0, 8);
            tr.src = baseUrl + '/sub_' + String(st.index) + '.vtt';
            el.appendChild(tr);
            if (tr.track) tr.track.mode = 'disabled';
            trackElements.set(st.index, tr);
          } catch {}
        }

        if (audioTracks.length <= 1 && subtitleTracks.length === 0) {
          return;
        }

        const host = document.createElement('div');
        host.setAttribute('data-wb-remux-tracks-host', '1');
        host.style.cssText = 'position:fixed;z-index:2147483645;pointer-events:none;transition:opacity 180ms ease;opacity:0.42;';
        const shadow = host.attachShadow({ mode: 'closed' });

        const style = document.createElement('style');
        style.textContent = [
          ':host{font-family:-apple-system,BlinkMacSystemFont,"SF Pro Text",system-ui,sans-serif;font-size:12px;color:#f3f5f8;}',
          '.wrap{position:relative;pointer-events:auto;display:flex;flex-direction:column;align-items:flex-end;gap:6px;}',
          '.btn{appearance:none;border:1px solid rgba(255,255,255,0.18);background:rgba(16,18,24,0.78);color:#f3f5f8;border-radius:999px;padding:5px 10px;font-size:11px;font-weight:600;letter-spacing:0.01em;cursor:pointer;backdrop-filter:blur(12px);-webkit-backdrop-filter:blur(12px);box-shadow:0 4px 14px rgba(0,0,0,0.35);display:inline-flex;align-items:center;gap:5px;}',
          '.btn:hover{background:rgba(28,32,42,0.92);border-color:rgba(255,255,255,0.3);}',
          '.menu{display:none;min-width:210px;max-width:290px;max-height:300px;overflow-y:auto;background:rgba(18,20,26,0.94);border:1px solid rgba(255,255,255,0.14);border-radius:10px;padding:6px;box-shadow:0 12px 32px rgba(0,0,0,0.55);backdrop-filter:blur(18px);-webkit-backdrop-filter:blur(18px);}',
          '.menu.open{display:block;}',
          '.sec{font-size:10px;font-weight:700;text-transform:uppercase;letter-spacing:0.06em;color:rgba(255,255,255,0.52);padding:5px 8px 3px;}',
          '.item{appearance:none;width:100%;text-align:left;background:transparent;border:none;color:#eef1f6;border-radius:6px;padding:6px 8px;font-size:12px;cursor:pointer;display:flex;align-items:center;justify-content:space-between;gap:8px;}',
          '.item:hover{background:rgba(255,255,255,0.1);}',
          '.item.active{background:rgba(99,160,255,0.2);color:#9cc4ff;font-weight:600;}',
          '.chk{font-size:11px;opacity:0.95;flex-shrink:0;}',
          '.lbl{overflow:hidden;text-overflow:ellipsis;white-space:nowrap;}',
          '.div{height:1px;background:rgba(255,255,255,0.09);margin:5px 4px;}',
        ].join('');

        const wrap = document.createElement('div');
        wrap.className = 'wrap';

        const btn = document.createElement('button');
        btn.type = 'button';
        btn.className = 'btn';
        btn.textContent = 'Tracks';

        const menu = document.createElement('div');
        menu.className = 'menu';

        let menuOpen = false;
        let idleTimer = null;

        function wakePill() {
          host.style.opacity = '1';
          if (idleTimer) clearTimeout(idleTimer);
          if (!menuOpen) {
            idleTimer = setTimeout(() => {
              if (!menuOpen) host.style.opacity = '0.22';
            }, 2600);
          }
        }

        function renderMenu() {
          while (menu.firstChild) menu.removeChild(menu.firstChild);

          if (audioTracks.length > 0) {
            const sec = document.createElement('div');
            sec.className = 'sec';
            sec.textContent = 'Audio';
            menu.appendChild(sec);

            audioTracks.forEach((tr, idx) => {
              const item = document.createElement('button');
              item.type = 'button';
              item.className = 'item' + (activeAudioIndex === tr.index ? ' active' : '');
              const lbl = document.createElement('span');
              lbl.className = 'lbl';
              lbl.textContent = formatTrackLabel(tr, idx, 'audio');
              const chk = document.createElement('span');
              chk.className = 'chk';
              chk.textContent = activeAudioIndex === tr.index ? '✓' : '';
              item.appendChild(lbl);
              item.appendChild(chk);
              item.addEventListener('click', (ev) => {
                ev.stopPropagation();
                if (activeAudioIndex === tr.index) {
                  setMenuOpen(false);
                  return;
                }
                const savedTime = Number.isFinite(el.currentTime) ? el.currentTime : 0;
                const wasPlaying = !el.paused && !el.ended;
                activeAudioIndex = tr.index;
                renderMenu();
                setMenuOpen(false);

                const targetUrl = baseUrl + '/audio_' + String(tr.index) + '.m3u8';
                const onLoaded = () => {
                  try {
                    if (savedTime > 0.25 && Number.isFinite(el.duration) && savedTime < el.duration) {
                      el.currentTime = savedTime;
                    } else if (savedTime > 0.25) {
                      el.currentTime = savedTime;
                    }
                  } catch {}
                  if (wasPlaying && nativeMediaPlay) {
                    try { void nativeMediaPlay.call(el); } catch {}
                  }
                };
                el.addEventListener('loadedmetadata', onLoaded, { once: true });
                setNativeMediaSrc(el, targetUrl);
                if (nativeMediaLoad) {
                  try { nativeMediaLoad.call(el); } catch {}
                }
              });
              menu.appendChild(item);
            });
          }

          if (audioTracks.length > 0 && subtitleTracks.length > 0) {
            const div = document.createElement('div');
            div.className = 'div';
            menu.appendChild(div);
          }

          if (subtitleTracks.length > 0) {
            const sec = document.createElement('div');
            sec.className = 'sec';
            sec.textContent = 'Subtitles';
            menu.appendChild(sec);

            const offItem = document.createElement('button');
            offItem.type = 'button';
            offItem.className = 'item' + (activeSubIndex === -1 ? ' active' : '');
            const offLbl = document.createElement('span');
            offLbl.className = 'lbl';
            offLbl.textContent = 'Off';
            const offChk = document.createElement('span');
            offChk.className = 'chk';
            offChk.textContent = activeSubIndex === -1 ? '✓' : '';
            offItem.appendChild(offLbl);
            offItem.appendChild(offChk);
            offItem.addEventListener('click', (ev) => {
              ev.stopPropagation();
              activeSubIndex = -1;
              for (const trEl of trackElements.values()) {
                try { if (trEl.track) trEl.track.mode = 'disabled'; } catch {}
              }
              renderMenu();
              setMenuOpen(false);
            });
            menu.appendChild(offItem);

            subtitleTracks.forEach((tr, idx) => {
              const item = document.createElement('button');
              item.type = 'button';
              item.className = 'item' + (activeSubIndex === tr.index ? ' active' : '');
              const lbl = document.createElement('span');
              lbl.className = 'lbl';
              lbl.textContent = formatTrackLabel(tr, idx, 'subtitle');
              const chk = document.createElement('span');
              chk.className = 'chk';
              chk.textContent = activeSubIndex === tr.index ? '✓' : '';
              item.appendChild(lbl);
              item.appendChild(chk);
              item.addEventListener('click', (ev) => {
                ev.stopPropagation();
                activeSubIndex = tr.index;
                for (const [k, trEl] of trackElements.entries()) {
                  try {
                    if (trEl.track) {
                      trEl.track.mode = k === tr.index ? 'showing' : 'disabled';
                    }
                  } catch {}
                }
                renderMenu();
                setMenuOpen(false);
              });
              menu.appendChild(item);
            });
          }
        }

        function setMenuOpen(next) {
          menuOpen = Boolean(next);
          menu.classList.toggle('open', menuOpen);
          if (menuOpen) {
            host.style.opacity = '1';
            if (idleTimer) clearTimeout(idleTimer);
          } else {
            wakePill();
          }
        }

        btn.addEventListener('click', (ev) => {
          ev.stopPropagation();
          setMenuOpen(!menuOpen);
        });
        wrap.addEventListener('pointerenter', wakePill);
        wrap.addEventListener('pointermove', wakePill);
        wrap.appendChild(btn);
        wrap.appendChild(menu);
        shadow.appendChild(style);
        shadow.appendChild(wrap);

        const mountTarget = () => document.fullscreenElement || document.webkitFullscreenElement || document.body || document.documentElement;
        function ensureMounted() {
          const target = mountTarget();
          if (target && host.parentNode !== target) {
            try { target.appendChild(host); } catch {}
          }
        }

        function reposition() {
          if (!el.isConnected) {
            teardownRemuxTracksUi(el);
            return;
          }
          ensureMounted();
          const rect = el.getBoundingClientRect();
          if (rect.width < 120 || rect.height < 80) {
            host.style.display = 'none';
            return;
          }
          host.style.display = 'block';
          host.style.top = Math.max(8, Math.round(rect.top + 14)) + 'px';
          host.style.right = Math.max(8, Math.round(window.innerWidth - rect.right + 14)) + 'px';
        }

        let repositionRaf = null;
        function scheduleReposition() {
          if (repositionRaf !== null) return;
          repositionRaf = requestAnimationFrame(() => {
            repositionRaf = null;
            reposition();
          });
        }

        const onDocClick = (ev) => {
          if (menuOpen && !host.contains(ev.target)) {
            setMenuOpen(false);
          }
        };
        const onElMove = () => wakePill();
        let ro = null;
        try {
          ro = new ResizeObserver(scheduleReposition);
          ro.observe(el);
        } catch {}
        window.addEventListener('resize', scheduleReposition, { passive: true });
        window.addEventListener('scroll', scheduleReposition, { passive: true, capture: true });
        document.addEventListener('fullscreenchange', scheduleReposition);
        document.addEventListener('webkitfullscreenchange', scheduleReposition);
        document.addEventListener('click', onDocClick, true);
        el.addEventListener('pointermove', onElMove, { passive: true });
        const checkAliveInterval = setInterval(() => {
          if (!el.isConnected) teardownRemuxTracksUi(el);
        }, 2500);

        renderMenu();
        reposition();
        wakePill();

        remuxTrackUiMap.set(el, {
          cleanup() {
            if (idleTimer) clearTimeout(idleTimer);
            if (repositionRaf !== null) {
              cancelAnimationFrame(repositionRaf);
              repositionRaf = null;
            }
            clearInterval(checkAliveInterval);
            try { if (ro) ro.disconnect(); } catch {}
            window.removeEventListener('resize', scheduleReposition);
            window.removeEventListener('scroll', scheduleReposition, true);
            document.removeEventListener('fullscreenchange', scheduleReposition);
            document.removeEventListener('webkitfullscreenchange', scheduleReposition);
            document.removeEventListener('click', onDocClick, true);
            el.removeEventListener('pointermove', onElMove);
            try { host.remove(); } catch {}
          },
        });
      })
      .catch(() => {});
  }

  function cancelPendingRemux(el, notifyCleanup) {
    nextRemuxSeq(el);
    teardownRemuxTracksUi(el);
    const st = remuxStateMap.get(el);
    if (st) {
      st.pending = false;
      remuxStateMap.delete(el);
      if (Array.isArray(st.playWaiters)) {
        for (const w of st.playWaiters) {
          try { w.resolve(); } catch {}
        }
      }
    }
    if (notifyCleanup && remuxProxiedSet.has(el)) {
      remuxProxiedSet.delete(el);
      void sendToRust({ type: 'CLEANUP_MEDIA_REMUX' }).catch(() => {});
    }
  }

  function maybeDeferPlayForRemux(el) {
    const st = remuxStateMap.get(el);
    if (!st || !st.pending) return null;
    st.wantPlay = true;
    return new Promise((resolve, reject) => {
      st.playWaiters.push({ resolve, reject });
    });
  }

  function startMediaRemuxForElement(el, rawUrl, autoPlay, fallbackToNativeOnFail) {
    const absUrl = resolveHttpUrl(rawUrl);
    if (!absUrl || isLoopbackRemuxUrl(absUrl)) return false;

    const seq = nextRemuxSeq(el);
    markRemuxAttempted(el, absUrl);
    const state = {
      seq,
      pending: true,
      originalUrl: absUrl,
      wantPlay: Boolean(autoPlay || el.autoplay),
      playWaiters: [],
    };
    remuxStateMap.set(el, state);

    void sendToRust({
      type: 'PREPARE_MEDIA_REMUX',
      url: absUrl,
      pageUrl: location.href,
    }).then((res) => {
      if (remuxSeqMap.get(el) !== seq) return;
      state.pending = false;
      remuxStateMap.delete(el);

      if (res && res.ok && typeof res.hlsUrl === 'string' && res.hlsUrl) {
        remuxProxiedSet.add(el);
        // Remove child <source> tags so native <video src="...m3u8"> takes precedence cleanly
        try {
          const sources = el.querySelectorAll('source');
          for (const s of sources) s.remove();
        } catch {}
        setNativeMediaSrc(el, res.hlsUrl);
        attachRemuxTracksUi(el, res.hlsUrl, seq);
        if (nativeMediaLoad) {
          try { nativeMediaLoad.call(el); } catch {}
        }
        if (state.wantPlay && nativeMediaPlay) {
          let p = null;
          try { p = nativeMediaPlay.call(el); } catch {}
          if (p && typeof p.then === 'function') {
            p.then(
              (val) => {
                for (const w of state.playWaiters) {
                  try { w.resolve(val); } catch {}
                }
              },
              (err) => {
                for (const w of state.playWaiters) {
                  try { w.reject(err); } catch {}
                }
              }
            );
          } else {
            for (const w of state.playWaiters) {
              try { w.resolve(p); } catch {}
            }
          }
        } else {
          for (const w of state.playWaiters) {
            try { w.resolve(); } catch {}
          }
        }
      } else {
        if (res && res.available === false) {
          mediaRemuxAvailable = false;
        }
        if (fallbackToNativeOnFail) {
          setNativeMediaSrc(el, absUrl);
          if (nativeMediaLoad) {
            try { nativeMediaLoad.call(el); } catch {}
          }
          if (state.wantPlay && nativeMediaPlay) {
            try {
              const p = nativeMediaPlay.call(el);
              if (p && typeof p.then === 'function') {
                p.then(
                  (v) => state.playWaiters.forEach((w) => { try { w.resolve(v); } catch {} }),
                  (e) => state.playWaiters.forEach((w) => { try { w.reject(e); } catch {} })
                );
                return;
              }
            } catch {}
          }
        } else {
          // Reactive error fallback failed: re-dispatch error so the page can show its own UI
          try {
            el.dispatchEvent(new Event('error'));
          } catch {}
        }
        for (const w of state.playWaiters) {
          try { w.resolve(); } catch {}
        }
      }
    });

    return true;
  }

  function installMediaRemuxSupport() {
    if (!mediaRemuxAvailable) return;

    // 1. Report Matroska/MKV support in canPlayType so players (like Stremio Web) don't bail early
    if (nativeCanPlayType) {
      try {
        HTMLMediaElement.prototype.canPlayType = function(type) {
          const nativeRes = nativeCanPlayType.call(this, type);
          if (nativeRes) return nativeRes;
          if (mediaRemuxAvailable) {
            const t = String(type || '').toLowerCase();
            if (
              t.includes('matroska') ||
              t.includes('x-matroska') ||
              t.includes('video/avi') ||
              t.includes('video/x-msvideo')
            ) {
              return 'maybe';
            }
          }
          return nativeRes;
        };
      } catch {}
    }

    // 2. Proactive interception on video.src = "...mkv"
    if (nativeMediaSrcDesc?.get && nativeMediaSrcDesc?.set && nativeMediaSrcDesc.configurable) {
      try {
        Object.defineProperty(HTMLMediaElement.prototype, 'src', {
          configurable: true,
          enumerable: nativeMediaSrcDesc.enumerable,
          get() {
            const st = remuxStateMap.get(this);
            if (st && st.pending && st.originalUrl) return st.originalUrl;
            return nativeMediaSrcDesc.get.call(this);
          },
          set(val) {
            const raw = String(val ?? '').trim();
            if (!raw) {
              cancelPendingRemux(this, true);
              nativeMediaSrcDesc.set.call(this, val);
              return;
            }
            if (
              mediaRemuxAvailable &&
              this instanceof HTMLVideoElement &&
              looksLikeUnsupportedContainerUrl(raw)
            ) {
              startMediaRemuxForElement(this, raw, Boolean(this.autoplay), true);
              return;
            }
            cancelPendingRemux(this, !isLoopbackRemuxUrl(raw));
            nativeMediaSrcDesc.set.call(this, val);
          },
        });
      } catch {}
    }

    // 3. Defer video.load() while remux session URL is being created (~2ms)
    if (nativeMediaLoad) {
      try {
        HTMLMediaElement.prototype.load = function() {
          const st = remuxStateMap.get(this);
          if (st && st.pending) return;
          return nativeMediaLoad.apply(this, arguments);
        };
      } catch {}
    }

    // 4. Proactive interception on video.setAttribute('src', '...mkv') and removeAttribute('src')
    //    Scoped strictly to HTMLVideoElement.prototype so non-video DOM elements incur zero
    //    JS overhead and never interfere with Trusted Types or SPA frameworks.
    if (nativeSetAttribute && typeof HTMLVideoElement !== 'undefined' && HTMLVideoElement.prototype) {
      try {
        HTMLVideoElement.prototype.setAttribute = function(name, value) {
          if (String(name || '').toLowerCase() === 'src') {
            const raw = String(value ?? '').trim();
            if (!raw) {
              cancelPendingRemux(this, true);
              return nativeSetAttribute.call(this, name, value);
            }
            if (mediaRemuxAvailable && looksLikeUnsupportedContainerUrl(raw)) {
              startMediaRemuxForElement(this, raw, Boolean(this.autoplay), true);
              return;
            }
            cancelPendingRemux(this, !isLoopbackRemuxUrl(raw));
          }
          return nativeSetAttribute.call(this, name, value);
        };
      } catch {}
    }
    if (nativeRemoveAttribute && typeof HTMLVideoElement !== 'undefined' && HTMLVideoElement.prototype) {
      try {
        HTMLVideoElement.prototype.removeAttribute = function(name) {
          if (String(name || '').toLowerCase() === 'src') {
            cancelPendingRemux(this, true);
          }
          return nativeRemoveAttribute.call(this, name);
        };
      } catch {}
    }

    // 5. Reactive capture-phase error interception for opaque redirect URLs (e.g. TorBox/Torrentio)
    //    and MP4/WebM files with unsupported codecs (AC3/EAC3/DTS/HEVC-in-MKV)
    document.addEventListener('error', (e) => {
      if (!mediaRemuxAvailable) return;
      const target = e.target;
      let videoEl = null;
      let candidateUrl = '';
      if (target instanceof HTMLVideoElement) {
        videoEl = target;
        const code = videoEl.error?.code || 0;
        // Intercept MEDIA_ERR_DECODE (3), MEDIA_ERR_SRC_NOT_SUPPORTED (4), or unspecified load failure
        if (code !== 0 && code !== 3 && code !== 4) return;
        candidateUrl =
          resolveHttpUrl(videoEl.currentSrc) ||
          resolveHttpUrl(getNativeMediaSrc(videoEl)) ||
          resolveHttpUrl(videoEl.querySelector('source[src]')?.src);
      } else if (
        target instanceof HTMLSourceElement &&
        target.parentElement instanceof HTMLVideoElement
      ) {
        videoEl = target.parentElement;
        candidateUrl = resolveHttpUrl(target.src || target.getAttribute('src'));
      }
      if (!videoEl || !candidateUrl || isLoopbackRemuxUrl(candidateUrl)) return;
      if (wasRemuxAttempted(videoEl, candidateUrl)) return;

      // Shield the page's error handler while we transparently switch to the HLS remux stream
      e.stopImmediatePropagation();
      e.preventDefault();
      startMediaRemuxForElement(videoEl, candidateUrl, true, false);
    }, true);

    window.addEventListener('pagehide', () => {
      void sendToRust({ type: 'CLEANUP_MEDIA_REMUX' }).catch(() => {});
    });
  }
