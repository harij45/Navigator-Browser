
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
  let mediaRemuxAvailable = true;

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

        const onDocClick = (ev) => {
          if (menuOpen && !host.contains(ev.target)) {
            setMenuOpen(false);
          }
        };
        const onElMove = () => wakePill();
        let ro = null;
        try {
          ro = new ResizeObserver(reposition);
          ro.observe(el);
        } catch {}
        window.addEventListener('resize', reposition, { passive: true });
        window.addEventListener('scroll', reposition, { passive: true, capture: true });
        document.addEventListener('fullscreenchange', reposition);
        document.addEventListener('webkitfullscreenchange', reposition);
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
            clearInterval(checkAliveInterval);
            try { if (ro) ro.disconnect(); } catch {}
            window.removeEventListener('resize', reposition);
            window.removeEventListener('scroll', reposition, true);
            document.removeEventListener('fullscreenchange', reposition);
            document.removeEventListener('webkitfullscreenchange', reposition);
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
    // Query availability once so canPlayType stays honest if ffmpeg is absent
    void sendToRust({ type: 'MEDIA_REMUX_STATUS' }).then((res) => {
      if (res && typeof res.available === 'boolean') {
        mediaRemuxAvailable = res.available;
      }
    }).catch(() => {});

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
      void sendToRust({ type: 'READER_MODE_STATE', active: false }).catch(() => {});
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
    void sendToRust({ type: 'READER_MODE_STATE', active: true }).catch(() => {});
    return { ok: true, active: true };
  }
