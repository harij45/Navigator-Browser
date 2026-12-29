  // ── Tab Audio Detection & Click-to-Mute Controller ──
  const nativeMutedDesc = (() => {
    try {
      return Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, 'muted') || null;
    } catch {
      return null;
    }
  })();
  const nativeMediaPlay = (() => {
    try {
      return typeof HTMLMediaElement !== 'undefined' ? HTMLMediaElement.prototype.play : null;
    } catch {
      return null;
    }
  })();
  let tabMuted = false;
  let lastReportedAudible = false;
  let lastReportedPlayingVideo = false;
  let lastReportedPipActive = false;
  let audioReportTimer = null;
  let audioWatchTimer = null;
  const pageMutedState = new WeakMap();
  const trackedMedia = new Set();

  function getNativeMuted(el) {
    try {
      return nativeMutedDesc?.get ? Boolean(nativeMutedDesc.get.call(el)) : Boolean(el.muted);
    } catch {
      return false;
    }
  }
  function setNativeMuted(el, val) {
    try {
      if (nativeMutedDesc?.set) nativeMutedDesc.set.call(el, Boolean(val));
      else el.muted = Boolean(val);
    } catch {}
  }
  const nativeFullscreenHooked = new WeakSet();
  function rememberMedia(el) {
    if (!el || !(el instanceof HTMLMediaElement)) return;
    trackedMedia.add(el);
    if (!nativeFullscreenHooked.has(el)) {
      nativeFullscreenHooked.add(el);
      // Native video fullscreen (webkitEnterFullscreen) does not set
      // document.fullscreenElement and does not bubble these events.
      try {
        el.addEventListener('webkitbeginfullscreen', reportElementFullscreen, true);
        el.addEventListener('webkitendfullscreen', reportElementFullscreen, true);
      } catch {}
    }
    if (!pageMutedState.has(el)) {
      pageMutedState.set(el, getNativeMuted(el));
    }
    if (tabMuted && !getNativeMuted(el)) {
      setNativeMuted(el, true);
    }
  }
  function collectMediaElements(scanDom) {
    const out = new Set();
    for (const el of trackedMedia) {
      if (!el) continue;
      if (!el.isConnected && (el.paused || el.ended)) {
        trackedMedia.delete(el);
        continue;
      }
      out.add(el);
    }
    if (scanDom) {
      try {
        for (const el of document.querySelectorAll('video, audio')) {
          rememberMedia(el);
          out.add(el);
        }
      } catch {}
      try {
        for (const frame of document.querySelectorAll('iframe')) {
          try {
            const doc = frame.contentDocument;
            if (!doc) continue;
            for (const el of doc.querySelectorAll('video, audio')) {
              rememberMedia(el);
              out.add(el);
            }
          } catch {}
        }
      } catch {}
    }
    return out;
  }
  function mediaHasSound(el) {
    if (!el || el.paused || el.ended) return false;
    if ((el.readyState || 0) < 2) return false;
    if (Number(el.volume ?? 1) <= 0) return false;
    const pageWantsMuted = tabMuted
      ? (pageMutedState.has(el) ? Boolean(pageMutedState.get(el)) : false)
      : getNativeMuted(el);
    if (pageWantsMuted) return false;
    if (el.tagName === 'AUDIO') return true;
    try {
      const tracks = el.audioTracks;
      const decoded = el.webkitAudioDecodedByteCount;
      if (tracks && tracks.length > 0) return true;
      if (typeof decoded === 'number' && decoded > 0) return true;
      if (tracks && tracks.length === 0 && typeof decoded === 'number') return false;
    } catch {}
    return true;
  }
  function syncAudioWatcher(needsPoll) {
    if (needsPoll && !audioWatchTimer) {
      audioWatchTimer = setInterval(() => reportAudioState(false, false), 450);
    } else if (!needsPoll && audioWatchTimer) {
      clearInterval(audioWatchTimer);
      audioWatchTimer = null;
    }
  }
  function isVideoInPip(el) {
    try {
      if (!el) return false;
      if (document.pictureInPictureElement === el) return true;
      if (el.webkitPresentationMode === 'picture-in-picture') return true;
    } catch {}
    return false;
  }
  function isEligiblePlayingVideo(el) {
    try {
      if (!el || el.tagName !== 'VIDEO') return false;
      if (el.paused || el.ended) return false;
      if ((el.readyState || 0) < 2) return false;
      if ((el.videoWidth || 0) <= 0 || (el.videoHeight || 0) <= 0) return false;
      if (isVideoInPip(el)) return true;
      const cw = el.clientWidth || el.offsetWidth || 0;
      const ch = el.clientHeight || el.offsetHeight || 0;
      if (cw >= 140 && ch >= 80) return true;
      if (cw > 0 && ch > 0) return false;
      const r = el.getBoundingClientRect();
      return r.width >= 140 && r.height >= 80;
    } catch {
      return false;
    }
  }
  function reportAudioState(force, scanDom) {
    const media = collectMediaElements(Boolean(scanDom));
    let audible = false;
    let playingVideo = false;
    let pipActive = Boolean(document.pictureInPictureElement);
    let needsPoll = false;
    for (const el of media) {
      if (isVideoInPip(el)) {
        pipActive = true;
      }
      if (!el.paused && !el.ended) {
        if (mediaHasSound(el)) {
          audible = true;
        } else if (el.tagName === 'VIDEO' && !getNativeMuted(el) && Number(el.volume ?? 1) > 0) {
          needsPoll = true;
        }
        if (isEligiblePlayingVideo(el) || (el.tagName === 'VIDEO' && el.readyState >= 2)) {
          playingVideo = true;
        }
      }
    }
    syncAudioWatcher(needsPoll && !audible);
    if (
      !force &&
      audible === lastReportedAudible &&
      playingVideo === lastReportedPlayingVideo &&
      pipActive === lastReportedPipActive
    ) {
      return;
    }
    lastReportedAudible = audible;
    lastReportedPlayingVideo = playingVideo;
    lastReportedPipActive = pipActive;
    void sendToRust({ type: 'TAB_AUDIO_STATE', audible, playingVideo, pipActive }).then((res) => {
      if (res && typeof res.muted === 'boolean' && res.muted !== tabMuted) {
        setTabMuted(res.muted);
      }
    });
  }
  let audioVolumeThrottleTimer = null;
  function scheduleAudioReport(scanDom, isVolumeChange) {
    if (isVolumeChange) {
      if (audioVolumeThrottleTimer !== null) return;
      audioVolumeThrottleTimer = setTimeout(() => {
        audioVolumeThrottleTimer = null;
        reportAudioState(false, false);
      }, 200);
      return;
    }
    clearTimeout(audioReportTimer);
    audioReportTimer = setTimeout(() => reportAudioState(false, Boolean(scanDom)), 60);
  }
  function setTabMuted(nextMuted) {
    const muted = Boolean(nextMuted);
    tabMuted = muted;
    for (const el of collectMediaElements(true)) {
      if (muted) {
        if (!pageMutedState.has(el)) {
          pageMutedState.set(el, getNativeMuted(el));
        }
        setNativeMuted(el, true);
      } else {
        const restore = pageMutedState.has(el) ? Boolean(pageMutedState.get(el)) : false;
        setNativeMuted(el, restore);
      }
    }
    scheduleAudioReport(false);
  }
  try {
    if (nativeMutedDesc?.get && nativeMutedDesc?.set && nativeMutedDesc.configurable) {
      Object.defineProperty(HTMLMediaElement.prototype, 'muted', {
        configurable: true,
        enumerable: nativeMutedDesc.enumerable,
        get() {
          if (tabMuted) {
            return pageMutedState.has(this) ? Boolean(pageMutedState.get(this)) : false;
          }
          return Boolean(nativeMutedDesc.get.call(this));
        },
        set(val) {
          const next = Boolean(val);
          const prev = pageMutedState.has(this)
            ? Boolean(pageMutedState.get(this))
            : getNativeMuted(this);
          trackedMedia.add(this);
          pageMutedState.set(this, next);
          const targetNative = tabMuted ? true : next;
          if (getNativeMuted(this) !== targetNative) {
            nativeMutedDesc.set.call(this, targetNative);
          }
          if (prev !== next) {
            scheduleAudioReport(false, true);
          }
        },
      });
    }
    if (nativeMediaPlay) {
      HTMLMediaElement.prototype.play = function() {
        rememberMedia(this);
        scheduleAudioReport();
        const deferred = maybeDeferPlayForRemux(this);
        if (deferred) return deferred;
        return nativeMediaPlay.apply(this, arguments);
      };
    }
  } catch {}
  for (const evt of [
    'play',
    'playing',
    'pause',
    'ended',
    'volumechange',
    'emptied',
    'loadedmetadata',
    'loadeddata',
    'enterpictureinpicture',
    'leavepictureinpicture',
    'webkitpresentationmodechanged',
  ]) {
    document.addEventListener(evt, (e) => {
      if (evt === 'webkitpresentationmodechanged') {
        reportElementFullscreen();
      }
      const target = (e.target instanceof HTMLMediaElement)
        ? e.target
        : ((typeof e.composedPath === 'function' ? e.composedPath()[0] : null) || e.target);
      if (target instanceof HTMLMediaElement) {
        rememberMedia(target);
        if (evt === 'play' || evt === 'playing') {
          reportAudioState(false, false);
        } else {
          scheduleAudioReport(false, evt === 'volumechange');
        }
        if (target.tagName === 'VIDEO') {
          if (evt === 'play' || evt === 'playing') {
            onVideoPlaybackStarted(target);
          } else if (
            evt === 'enterpictureinpicture' ||
            evt === 'leavepictureinpicture' ||
            evt === 'webkitpresentationmodechanged' ||
            evt === 'emptied' ||
            evt === 'ended'
          ) {
            refreshFloatingPipButton();
          }
        }
      }
    }, true);
  }
  globalThis[Symbol.for('__wb_set_tab_muted')] = setTabMuted;
  installMediaRemuxSupport();

  // ── Native Picture-in-Picture, Firefox-style Video PiP Button & Element Fullscreen Bridge ──
  function collectVideosDeep(root, out, seen) {
    if (!root) return;
    try {
      const vids = root.querySelectorAll ? root.querySelectorAll('video') : [];
      for (const v of vids) {
        if (!v || seen.has(v)) continue;
        seen.add(v);
        out.push(v);
      }
      const all = root.querySelectorAll ? root.querySelectorAll('*') : [];
      for (const el of all) {
        if (el && el.shadowRoot) collectVideosDeep(el.shadowRoot, out, seen);
      }
      const frames = root.querySelectorAll ? root.querySelectorAll('iframe') : [];
      for (const frame of frames) {
        try {
          if (frame.contentDocument) collectVideosDeep(frame.contentDocument, out, seen);
        } catch {}
      }
    } catch {}
  }

  function pickBestVideoForPip() {
    const videos = [];
    collectVideosDeep(document, videos, new Set());
    let best = null;
    let bestScore = -1;
    for (const v of videos) {
      try {
        if ((v.readyState || 0) < 1 && !v.currentSrc && !v.srcObject) continue;
        const rect = v.getBoundingClientRect();
        const area = Math.max(0, rect.width) * Math.max(0, rect.height);
        let score = Math.min(area, 2000000) / 10000;
        if (!v.paused && !v.ended) score += 1000;
        if ((v.readyState || 0) >= 2) score += 200;
        if (v.videoWidth > 0 && v.videoHeight > 0) score += 150;
        if (score > bestScore) {
          bestScore = score;
          best = v;
        }
      } catch {}
    }
    return best;
  }

  function enterPipOnVideo(videoOpt) {
    try {
      const target = videoOpt || pickBestVideoForPip();
      if (!target) return false;
      if (isVideoInPip(target)) return true;
      void sendToRust({ type: 'TAB_PIP_INTENT' }).catch(() => {});
      try {
        target.disablePictureInPicture = false;
        target.removeAttribute('disablepictureinpicture');
      } catch {}
      if (
        typeof target.webkitSupportsPresentationMode === 'function' &&
        target.webkitSupportsPresentationMode('picture-in-picture')
      ) {
        target.webkitSetPresentationMode('picture-in-picture');
        scheduleAudioReport();
        return true;
      }
      if (typeof target.requestPictureInPicture === 'function') {
        void target.requestPictureInPicture().then(() => scheduleAudioReport()).catch(() => {
          void sendToRust({ type: 'TOGGLE_TAB_PIP' }).catch(() => {});
        });
        return true;
      }
      void sendToRust({ type: 'TOGGLE_TAB_PIP' }).catch(() => {});
      return true;
    } catch {}
    return false;
  }

  let lastPipVideo = null;
  let resumePipTimerA = null;
  let resumePipTimerB = null;

  function resumeVideoAfterPip(v) {
    if (!v) return;
    const tryPlay = () => {
      try {
        if (v.isConnected && v.paused && !v.ended) {
          void v.play().catch(() => {});
        }
      } catch {}
    };
    tryPlay();
    clearTimeout(resumePipTimerA);
    clearTimeout(resumePipTimerB);
    resumePipTimerA = setTimeout(tryPlay, 90);
    resumePipTimerB = setTimeout(tryPlay, 260);
  }

  function exitPipIfActive(keepPlaying) {
    try {
      const shouldKeep = Boolean(keepPlaying);
      let pipTarget = null;
      if (document.pictureInPictureElement && document.pictureInPictureElement.tagName === 'VIDEO') {
        pipTarget = document.pictureInPictureElement;
      }
      const videos = [];
      collectVideosDeep(document, videos, new Set());
      if (!pipTarget) {
        for (const v of videos) {
          try {
            if (v.webkitPresentationMode === 'picture-in-picture') {
              pipTarget = v;
              break;
            }
          } catch {}
        }
      }
      if (!pipTarget) return false;

      lastPipVideo = pipTarget;
      const wasPlaying = !pipTarget.paused && !pipTarget.ended;
      if (shouldKeep && wasPlaying) {
        const onExited = () => {
          if (!isVideoInPip(pipTarget)) {
            resumeVideoAfterPip(pipTarget);
          }
        };
        pipTarget.addEventListener('leavepictureinpicture', onExited, { once: true });
        pipTarget.addEventListener('webkitpresentationmodechanged', onExited, { once: true });
      }

      let exited = false;
      try {
        if (
          pipTarget.webkitPresentationMode === 'picture-in-picture' &&
          typeof pipTarget.webkitSetPresentationMode === 'function'
        ) {
          pipTarget.webkitSetPresentationMode('inline');
          exited = true;
        }
      } catch {}
      try {
        if (document.pictureInPictureElement) {
          void document.exitPictureInPicture().then(() => {
            if (shouldKeep && wasPlaying) resumeVideoAfterPip(pipTarget);
            scheduleAudioReport();
          }).catch(() => {});
          exited = true;
        }
      } catch {}

      if (exited && shouldKeep && wasPlaying) {
        resumeVideoAfterPip(pipTarget);
      }
      scheduleAudioReport();
      return exited;
    } catch {}
    return false;
  }

  function resumeLastPipVideo() {
    const v = lastPipVideo || pickBestVideoForPip();
    if (v) {
      resumeVideoAfterPip(v);
      scheduleAudioReport();
    }
  }

  function togglePictureInPicture() {
    if (exitPipIfActive(true)) return true;
    return enterPipOnVideo(null);
  }
  globalThis[Symbol.for('__wb_enter_pip')] = () => enterPipOnVideo(null);
  globalThis[Symbol.for('__wb_exit_pip')] = (keepPlaying) => exitPipIfActive(keepPlaying !== false);
  globalThis[Symbol.for('__wb_resume_after_pip')] = resumeLastPipVideo;
  globalThis[Symbol.for('__wb_toggle_pip')] = togglePictureInPicture;

  window.addEventListener('keydown', (e) => {
    if (!e.isTrusted) return;
    if (e.key === 'Escape' && e.shiftKey && !e.metaKey && !e.ctrlKey && !e.altKey) {
      void sendToRust({ type: 'CLOSE_PIP_KEEP_PLAYING' }).then((res) => {
        if (res && res.closed) {
          scheduleAudioReport();
        }
      }).catch(() => {});
    }
  }, true);

  // Firefox-style floating PiP toggle icon on the right-center edge inside the viewing video.
  const pipOverlay = (() => {
    let host = null;
    let btn = null;
    let targetVideo = null;
    let visible = false;
    let hoveringBtn = false;
    let pointerDragging = false;
    let hideTimer = null;
    let rafPos = null;
    let lastBtnLeft = -1;
    let lastBtnTop = -1;
    const shownFirstPlaySrc = new WeakMap();

    function isElementFullscreenNow() {
      return isElementFullscreenNowDeep();
    }

    function getEligibleVideoRect(v, skipStyleCheck) {
      try {
        if (!v || !v.isConnected) return null;
        if (isElementFullscreenNow() || isVideoInPip(v)) return null;
        if ((v.readyState || 0) < 2 && (v.videoWidth || 0) <= 0) return null;
        const r = v.getBoundingClientRect();
        if (r.width < 240 || r.height < 140) return null;
        if (r.bottom <= 20 || r.top >= window.innerHeight - 20) return null;
        if (r.right <= 20 || r.left >= window.innerWidth - 20) return null;
        if (!skipStyleCheck) {
          const cs = window.getComputedStyle(v);
          if (cs.visibility === 'hidden' || cs.display === 'none' || Number(cs.opacity) <= 0.05) {
            return null;
          }
        }
        return r;
      } catch {
        return null;
      }
    }

    function ensureUi() {
      if (host && host.isConnected && btn) return true;
      const rootEl = document.documentElement;
      if (!rootEl) return false;
      host = document.createElement('div');
      host.setAttribute('data-wb-pip-overlay', '1');
      host.style.cssText =
        'position:fixed !important;left:0 !important;top:0 !important;width:0 !important;height:0 !important;overflow:visible !important;pointer-events:none !important;z-index:2147483647 !important;margin:0 !important;padding:0 !important;border:0 !important;background:transparent !important;';
      const shadow = host.attachShadow({ mode: 'closed' });
      const style = document.createElement('style');
      style.textContent = `
        .wb-pip-btn {
          position: fixed;
          top: 0;
          left: 0;
          width: 34px;
          height: 30px;
          padding: 0;
          margin: 0;
          border-radius: 9px;
          border: 1px solid rgba(255, 255, 255, 0.22);
          background: rgba(18, 20, 28, 0.90);
          color: rgba(246, 248, 252, 0.94);
          box-shadow: 0 4px 16px rgba(0, 0, 0, 0.42), inset 0 1px 0 rgba(255, 255, 255, 0.12);
          display: flex;
          align-items: center;
          justify-content: center;
          cursor: pointer;
          pointer-events: none;
          opacity: 0;
          transform: translate3d(6px, -50%, 0) scale(0.92);
          transition: opacity 180ms cubic-bezier(0.22, 1, 0.36, 1), transform 180ms cubic-bezier(0.22, 1, 0.36, 1), background 140ms ease, border-color 140ms ease;
          outline: none;
          -webkit-user-select: none;
          user-select: none;
        }
        .wb-pip-btn.is-visible {
          opacity: 1;
          pointer-events: auto;
          transform: translate3d(0, -50%, 0) scale(1);
        }
        .wb-pip-btn.is-visible:hover {
          background: rgba(28, 32, 46, 0.94);
          border-color: rgba(255, 255, 255, 0.36);
          color: #ffffff;
          transform: translate3d(0, -50%, 0) scale(1.06);
        }
        .wb-pip-btn.is-visible:active {
          transform: translate3d(0, -50%, 0) scale(0.95);
        }
        .wb-pip-btn svg {
          display: block;
          pointer-events: none;
        }
      `;
      btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'wb-pip-btn';
      btn.title = 'Picture-in-Picture';
      btn.setAttribute('aria-label', 'Watch in Picture-in-Picture');
      // Build SVG via createElementNS so strict Trusted Types CSP (e.g. YouTube) never blocks it.
      const SVG_NS = 'http://www.w3.org/2000/svg';
      const svg = document.createElementNS(SVG_NS, 'svg');
      svg.setAttribute('width', '16');
      svg.setAttribute('height', '16');
      svg.setAttribute('viewBox', '0 0 24 24');
      svg.setAttribute('fill', 'none');
      svg.setAttribute('stroke', 'currentColor');
      svg.setAttribute('stroke-width', '1.95');
      svg.setAttribute('stroke-linecap', 'round');
      svg.setAttribute('stroke-linejoin', 'round');
      svg.setAttribute('aria-hidden', 'true');
      const outerRect = document.createElementNS(SVG_NS, 'rect');
      outerRect.setAttribute('x', '2.5');
      outerRect.setAttribute('y', '4.5');
      outerRect.setAttribute('width', '19');
      outerRect.setAttribute('height', '15');
      outerRect.setAttribute('rx', '2.5');
      const innerRect = document.createElementNS(SVG_NS, 'rect');
      innerRect.setAttribute('x', '11.5');
      innerRect.setAttribute('y', '11');
      innerRect.setAttribute('width', '7.5');
      innerRect.setAttribute('height', '6');
      innerRect.setAttribute('rx', '1.25');
      innerRect.setAttribute('fill', 'currentColor');
      innerRect.setAttribute('stroke', 'none');
      svg.appendChild(outerRect);
      svg.appendChild(innerRect);
      btn.appendChild(svg);

      btn.addEventListener('pointerenter', () => {
        hoveringBtn = true;
        clearTimeout(hideTimer);
        hideTimer = null;
      });
      btn.addEventListener('pointerleave', () => {
        hoveringBtn = false;
        scheduleHide(900);
      });
      const swallow = (e) => {
        e.preventDefault();
        e.stopPropagation();
        if (typeof e.stopImmediatePropagation === 'function') e.stopImmediatePropagation();
      };
      btn.addEventListener('pointerdown', swallow, true);
      btn.addEventListener('mousedown', swallow, true);
      btn.addEventListener('mouseup', swallow, true);
      btn.addEventListener('click', (e) => {
        swallow(e);
        const v = targetVideo;
        hideNow();
        if (v) {
          enterPipOnVideo(v);
        } else {
          togglePictureInPicture();
        }
      }, true);

      shadow.appendChild(style);
      shadow.appendChild(btn);
      rootEl.appendChild(host);
      return true;
    }

    function updatePosition(precomputedRect) {
      if (!btn || !targetVideo) {
        hideNow();
        return false;
      }
      const r = precomputedRect || getEligibleVideoRect(targetVideo);
      if (!r) {
        hideNow();
        return false;
      }
      const btnW = 34;
      const rightEdge = Math.min(r.right, window.innerWidth) - btnW - 14;
      const left = Math.round(Math.max(Math.max(r.left, 0) + 8, rightEdge));
      const visTop = Math.max(r.top, 0);
      const visBottom = Math.min(r.bottom, window.innerHeight);
      const centerY = Math.round(visTop + (visBottom - visTop) / 2);
      if (left !== lastBtnLeft) {
        lastBtnLeft = left;
        btn.style.left = `${left}px`;
      }
      if (centerY !== lastBtnTop) {
        lastBtnTop = centerY;
        btn.style.top = `${centerY}px`;
      }
      return true;
    }

    function schedulePosition() {
      if (!visible || rafPos !== null) return;
      rafPos = requestAnimationFrame(() => {
        rafPos = null;
        if (visible) updatePosition(null);
      });
    }

    function scheduleHide(delayMs) {
      clearTimeout(hideTimer);
      hideTimer = setTimeout(() => {
        hideTimer = null;
        if (!hoveringBtn) hideNow();
      }, delayMs);
    }

    function hideNow() {
      clearTimeout(hideTimer);
      hideTimer = null;
      visible = false;
      if (btn) btn.classList.remove('is-visible');
    }

    function showForVideo(v, autoHideMs, precomputedRect) {
      const r = precomputedRect || getEligibleVideoRect(v);
      if (!r) {
        if (targetVideo === v) hideNow();
        return;
      }
      if (!ensureUi()) return;
      targetVideo = v;
      if (!updatePosition(r)) return;
      visible = true;
      btn.classList.add('is-visible');
      if (!hoveringBtn) {
        scheduleHide(autoHideMs);
      }
    }

    function collectVideosFast(event) {
      const videos = [];
      const seen = new Set();
      // 1. O(depth) check via composedPath() — pierces open ShadowRoots without scanning the DOM.
      if (event && typeof event.composedPath === 'function') {
        try {
          for (const node of event.composedPath()) {
            if (node && node.tagName === 'VIDEO' && node.isConnected && !seen.has(node)) {
              seen.add(node);
              videos.push(node);
            }
          }
        } catch {}
      }
      // 2. Previously observed/playing media elements (O(1) when page has no media).
      for (const el of trackedMedia) {
        if (el && el.tagName === 'VIDEO' && el.isConnected && !seen.has(el)) {
          seen.add(el);
          videos.push(el);
        }
      }
      // 3. Live O(1) tag collection — avoids full DOM/shadow traversal on non-video pages.
      try {
        const liveVids = document.getElementsByTagName('video');
        for (let i = 0; i < liveVids.length; i += 1) {
          const v = liveVids[i];
          if (v && !seen.has(v)) {
            seen.add(v);
            videos.push(v);
          }
        }
      } catch {}
      return videos;
    }

    function findVideoAtPoint(event, x, y) {
      const videos = collectVideosFast(event);
      if (videos.length === 0) return null;
      let best = null;
      let bestRect = null;
      let bestScore = -1;
      for (const v of videos) {
        const r = getEligibleVideoRect(v, true);
        if (!r) continue;
        if (x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) {
          // Do not pop in the PiP overlay while interacting with bottom player controls
          // (volume slider, scrub bar, settings, fullscreen).
          const controlBarH = Math.min(72, r.height * 0.22);
          if (y > r.bottom - controlBarH) continue;
          try {
            const cs = window.getComputedStyle(v);
            if (cs.visibility === 'hidden' || cs.display === 'none' || Number(cs.opacity) <= 0.05) {
              continue;
            }
          } catch {}
          let score = 0;
          if (!v.paused && !v.ended) score += 100;
          score += Math.min(r.width * r.height, 2000000) / 100000;
          if (score > bestScore) {
            bestScore = score;
            best = v;
            bestRect = r;
          }
        }
      }
      return best ? { video: best, rect: bestRect } : null;
    }

    window.addEventListener('pointerdown', () => {
      if (!hoveringBtn) {
        pointerDragging = true;
        if (visible) hideNow();
      }
    }, { passive: true, capture: true });
    const endPointerDrag = () => { pointerDragging = false; };
    window.addEventListener('pointerup', endPointerDrag, { passive: true, capture: true });
    window.addEventListener('pointercancel', endPointerDrag, { passive: true, capture: true });
    window.addEventListener('blur', endPointerDrag);

    let lastMoveCheck = 0;
    const handlePointerMove = (e) => {
      if (hoveringBtn || isActivelyScrolling()) return;
      if (pointerDragging || (typeof e.buttons === 'number' && e.buttons !== 0)) {
        if (visible) hideNow();
        return;
      }
      const now = performance.now();
      if (now - lastMoveCheck < 140) return;
      lastMoveCheck = now;
      if (isElementFullscreenNow()) {
        if (visible) hideNow();
        return;
      }
      const hit = findVideoAtPoint(e, e.clientX, e.clientY);
      if (hit) {
        showForVideo(hit.video, 2200, hit.rect);
      } else if (visible) {
        scheduleHide(140);
      }
    };
    window.addEventListener('pointermove', handlePointerMove, { passive: true, capture: true });

    document.addEventListener('mouseleave', () => {
      if (!hoveringBtn && visible) scheduleHide(120);
    });
    scrollListeners.push(() => {
      if (visible && !hoveringBtn) hideNow();
    });
    window.addEventListener('resize', schedulePosition, { passive: true });

    return {
      onPlay(v) {
        const r = v ? getEligibleVideoRect(v) : null;
        if (!r) return;
        const srcKey = `${location.href}|${v.currentSrc || v.src || ''}`;
        if (shownFirstPlaySrc.get(v) !== srcKey) {
          shownFirstPlaySrc.set(v, srcKey);
          showForVideo(v, 2600, r);
        }
      },
      refresh() {
        if (isElementFullscreenNow()) {
          hideNow();
          return;
        }
        if (visible && targetVideo) {
          updatePosition(null);
        }
      },
    };
  })();

  function onVideoPlaybackStarted(v) {
    try { pipOverlay.onPlay(v); } catch {}
  }
  function refreshFloatingPipButton() {
    try { pipOverlay.refresh(); } catch {}
  }

  let lastElementFullscreen = false;
  function isElementFullscreenNowDeep() {
    try {
      if (document.fullscreenElement || document.webkitFullscreenElement) return true;
      const vids = document.getElementsByTagName('video');
      for (let i = 0; i < vids.length; i += 1) {
        const v = vids[i];
        if (!v) continue;
        if (v.webkitDisplayingFullscreen || v.webkitPresentationMode === 'fullscreen') return true;
      }
    } catch {}
    return false;
  }
  function reportElementFullscreen() {
    const active = isElementFullscreenNowDeep();
    refreshFloatingPipButton();
    if (active === lastElementFullscreen) return;
    lastElementFullscreen = active;
    void sendToRust({ type: 'TAB_ELEMENT_FULLSCREEN', active }).catch(() => {});
  }
  document.addEventListener('fullscreenchange', reportElementFullscreen, true);
  document.addEventListener('webkitfullscreenchange', reportElementFullscreen, true);
  document.addEventListener('webkitbeginfullscreen', reportElementFullscreen, true);
  document.addEventListener('webkitendfullscreen', reportElementFullscreen, true);

  try {
    let siteAutoplayPolicy = 'granted';
    let lastUserGestureAt = 0;
    for (const evName of ['pointerdown', 'keydown', 'click']) {
      document.addEventListener(evName, () => { lastUserGestureAt = performance.now(); }, { capture: true, passive: true });
    }
    void sendToRust({ type: 'QUERY_SITE_PERMISSION', permission: 'autoplay' })
      .then(r => {
        if (r && (r.state === 'mute' || r.state === 'denied' || r.state === 'granted')) {
          siteAutoplayPolicy = r.state;
        }
      })
      .catch(() => {});
    if (typeof HTMLMediaElement !== 'undefined' && HTMLMediaElement.prototype && typeof HTMLMediaElement.prototype.play === 'function') {
      const origPlay = HTMLMediaElement.prototype.play;
      HTMLMediaElement.prototype.play = function () {
        const userRecent = lastUserGestureAt > 0 && (performance.now() - lastUserGestureAt) < 1500;
        if (!userRecent) {
          if (siteAutoplayPolicy === 'denied') {
            return Promise.reject(new DOMException('Autoplay blocked by site permission.', 'NotAllowedError'));
          }
          if (siteAutoplayPolicy === 'mute') {
            try { this.muted = true; } catch {}
          }
        }
        return origPlay.apply(this, arguments);
      };
    }
  } catch {}

