  // ── Lightweight Per-Tab Network Telemetry (ResourceTiming Observer + MSE + Native Media) ──
  // Tracks uncapped ResourceTiming entries and MSE SourceBuffer.appendBuffer byte lengths
  // without touching fetch(), XMLHttpRequest, or ReadableStream bodies.
  const NET_SYM = Symbol.for('__wb_net_metrics_v1');
  try {
    if (!globalThis[NET_SYM]) {
      const originTs = (typeof performance !== 'undefined' && performance.timeOrigin)
        ? Math.round(performance.timeOrigin)
        : Date.now();
      const netState = {
        docId: `${originTs}-${Math.random().toString(36).slice(2, 8)}`,
        resBytes: 0,
        resReqs: 0,
        mseBytes: 0,
        mseOps: 0,
        nativeMediaBytes: 0,
        mediaSeen: new WeakMap(),
        observerActive: false,
      };
      globalThis[NET_SYM] = netState;

      if (typeof PerformanceObserver === 'function') {
        try {
          if (typeof performance !== 'undefined' && typeof performance.setResourceTimingBufferSize === 'function') {
            performance.setResourceTimingBufferSize(120);
          }
          let resBufferedCount = 0;
          const resObs = new PerformanceObserver((list) => {
            try {
              const entries = list.getEntries();
              for (let i = 0; i < entries.length; i++) {
                const e = entries[i];
                netState.resReqs += 1;
                const b = Number(e.transferSize || e.encodedBodySize || 0);
                if (b > 0) netState.resBytes += b;
              }
              resBufferedCount += entries.length;
              if (resBufferedCount >= 80 && typeof performance !== 'undefined' && typeof performance.clearResourceTimings === 'function') {
                resBufferedCount = 0;
                performance.clearResourceTimings();
              }
            } catch {}
          });
          resObs.observe({ type: 'resource', buffered: true });
          netState.observerActive = true;
          if (typeof performance !== 'undefined' && typeof performance.addEventListener === 'function') {
            performance.addEventListener('resourcetimingbufferfull', () => {
              resBufferedCount = 0;
              try { performance.clearResourceTimings(); } catch {}
            });
          }
        } catch {}
      }

      const wrapAppendBuffer = (proto) => {
        if (!proto || typeof proto.appendBuffer !== 'function' || proto.appendBuffer.__wbNetHooked) return;
        const origAppend = proto.appendBuffer;
        const wrappedAppend = function(data) {
          try {
            const len = data && typeof data.byteLength === 'number' ? data.byteLength : 0;
            if (len > 0) {
              netState.mseBytes += len;
              netState.mseOps += 1;
            }
          } catch {}
          return origAppend.apply(this, arguments);
        };
        wrappedAppend.__wbNetHooked = true;
        try {
          Object.defineProperty(proto, 'appendBuffer', {
            value: wrappedAppend,
            configurable: true,
            writable: true,
          });
        } catch {
          try { proto.appendBuffer = wrappedAppend; } catch {}
        }
      };
      if (typeof SourceBuffer !== 'undefined' && SourceBuffer.prototype) {
        wrapAppendBuffer(SourceBuffer.prototype);
      }
      if (typeof ManagedSourceBuffer !== 'undefined' && ManagedSourceBuffer.prototype) {
        wrapAppendBuffer(ManagedSourceBuffer.prototype);
      }
    }
  } catch {}

  // ── Lightweight Tab Sleep-Guard Activity Tracker (calls, uploads, unsaved forms) ──
  // Used by Performance Monitor & tab sleeping to avoid unloading active calls,
  // in-flight uploads, or unsaved user form edits.
  const ACT_SYM = Symbol.for('__wb_tab_activity_v1');
  try {
    if (!globalThis[ACT_SYM]) {
      const liveTracks = new Set();
      const activePcs = new Set();
      const actState = {
        activeUploads: 0,
        unsavedForm: false,
        get liveTracks() {
          for (const t of Array.from(liveTracks)) {
            if (!t || t.readyState === 'ended') liveTracks.delete(t);
          }
          return liveTracks.size;
        },
        isOnCall() {
          for (const t of Array.from(liveTracks)) {
            if (!t || t.readyState === 'ended') liveTracks.delete(t);
          }
          if (liveTracks.size > 0) return true;
          for (const pc of Array.from(activePcs)) {
            const st = pc && (pc.connectionState || pc.iceConnectionState);
            if (!pc || st === 'closed' || st === 'failed') {
              activePcs.delete(pc);
            } else if (st === 'connected' || st === 'connecting' || st === 'completed') {
              return true;
            }
          }
          return false;
        },
      };
      globalThis[ACT_SYM] = actState;

      const trackStream = (stream) => {
        try {
          if (!stream || typeof stream.getTracks !== 'function') return;
          for (const tr of stream.getTracks()) {
            if (!tr || tr.readyState === 'ended') continue;
            liveTracks.add(tr);
            tr.addEventListener('ended', () => liveTracks.delete(tr), { once: true });
          }
        } catch {}
      };
      if (navigator.mediaDevices) {
        for (const fnName of ['getUserMedia', 'getDisplayMedia']) {
          if (typeof navigator.mediaDevices[fnName] === 'function') {
            const origFn = navigator.mediaDevices[fnName].bind(navigator.mediaDevices);
            try {
              Object.defineProperty(navigator.mediaDevices, fnName, {
                value(...args) {
                  return Promise.resolve(origFn(...args)).then((stream) => {
                    trackStream(stream);
                    return stream;
                  });
                },
                configurable: true,
                writable: true,
              });
            } catch {}
          }
        }
      }
      if (typeof window.RTCPeerConnection === 'function') {
        const OrigRTC = window.RTCPeerConnection;
        try {
          const WrappedRTC = function (...args) {
            const pc = new OrigRTC(...args);
            activePcs.add(pc);
            try {
              pc.addEventListener('connectionstatechange', () => {
                if (pc.connectionState === 'closed' || pc.connectionState === 'failed') {
                  activePcs.delete(pc);
                }
              });
            } catch {}
            return pc;
          };
          WrappedRTC.prototype = OrigRTC.prototype;
          Object.setPrototypeOf(WrappedRTC, OrigRTC);
          window.RTCPeerConnection = WrappedRTC;
        } catch {}
      }

      const hasUploadBody = (body) => {
        if (body == null) return false;
        if (typeof body === 'string') return body.length > 0;
        if (typeof FormData !== 'undefined' && body instanceof FormData) return true;
        if (typeof Blob !== 'undefined' && body instanceof Blob) return body.size > 0;
        if (typeof ArrayBuffer !== 'undefined' && (body instanceof ArrayBuffer || ArrayBuffer.isView(body))) {
          return body.byteLength > 0;
        }
        return true;
      };
      if (typeof XMLHttpRequest === 'function' && XMLHttpRequest.prototype) {
        const origSend = XMLHttpRequest.prototype.send;
        XMLHttpRequest.prototype.send = function (body) {
          if (hasUploadBody(body)) {
            actState.activeUploads += 1;
            let done = false;
            const finish = () => {
              if (done) return;
              done = true;
              actState.activeUploads = Math.max(0, actState.activeUploads - 1);
            };
            try {
              this.addEventListener('loadend', finish, { once: true });
              this.addEventListener('abort', finish, { once: true });
              this.addEventListener('error', finish, { once: true });
            } catch {
              finish();
            }
          }
          return origSend.apply(this, arguments);
        };
      }
      if (typeof window.fetch === 'function') {
        const origFetch = window.fetch.bind(window);
        window.fetch = function (input, init) {
          const method = String(
            (init && init.method) || (input && typeof input === 'object' && input.method) || 'GET'
          ).toUpperCase();
          const isUpload =
            (method === 'POST' || method === 'PUT' || method === 'PATCH') &&
            hasUploadBody(init && init.body);
          if (!isUpload) return origFetch(input, init);
          actState.activeUploads += 1;
          let done = false;
          const finish = () => {
            if (done) return;
            done = true;
            actState.activeUploads = Math.max(0, actState.activeUploads - 1);
          };
          try {
            return Promise.resolve(origFetch(input, init)).finally(finish);
          } catch (err) {
            finish();
            throw err;
          }
        };
      }

      const isTrackableField = (el) => {
        if (!el || el.nodeType !== 1) return false;
        if (el.isContentEditable) return true;
        const tag = String(el.tagName || '').toUpperCase();
        if (tag === 'TEXTAREA' || tag === 'SELECT') return true;
        if (tag === 'INPUT') {
          const type = String(el.type || 'text').toLowerCase();
          return !['search', 'button', 'submit', 'reset', 'image', 'hidden'].includes(type);
        }
        return false;
      };
      document.addEventListener(
        'input',
        (e) => {
          if (e && e.isTrusted && isTrackableField(e.target)) {
            actState.unsavedForm = true;
          }
        },
        true
      );
      document.addEventListener(
        'change',
        (e) => {
          if (e && e.isTrusted && isTrackableField(e.target)) {
            actState.unsavedForm = true;
          }
        },
        true
      );
      document.addEventListener(
        'submit',
        () => {
          actState.unsavedForm = false;
        },
        true
      );
      document.addEventListener(
        'reset',
        () => {
          actState.unsavedForm = false;
        },
        true
      );
    }
  } catch {}

  try {
    const reportedBlocked = new Set();
    window.addEventListener(
      'error',
      (ev) => {
        try {
          const el = ev && ev.target;
          if (!el || el === window || !el.tagName) return;
          const tag = String(el.tagName).toUpperCase();
          if (tag !== 'SCRIPT' && tag !== 'IMG' && tag !== 'IFRAME' && tag !== 'LINK') return;
          const rawUrl = el.src || el.href || '';
          if (!rawUrl || !rawUrl.startsWith('http')) return;
          const parsed = new URL(rawUrl, location.href);
          if (parsed.hostname === location.hostname) return;
          const key = `${parsed.hostname}|${parsed.pathname}`;
          if (reportedBlocked.has(key)) return;
          if (reportedBlocked.size > 400) reportedBlocked.clear();
          reportedBlocked.add(key);
          void sendToRust({ type: 'TAB_BLOCKED_COUNT', host: parsed.hostname }).catch(() => {});
        } catch {}
      },
      true
    );
  } catch {}

