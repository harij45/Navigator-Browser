(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const versionLine = document.getElementById('aboutVersionLine');
  const archBadge = document.getElementById('aboutArchBadge');
  const copyBtn = document.getElementById('aboutCopyBtn');
  const copyLabel = document.getElementById('aboutCopyLabel');
  const statusBadge = document.getElementById('aboutStatusBadge');
  const updateStatus = document.getElementById('aboutUpdateStatus');
  const updateSub = document.getElementById('aboutUpdateSub');
  const notesToggle = document.getElementById('aboutNotesToggle');
  const pctPill = document.getElementById('aboutPctPill');
  const progressWrap = document.getElementById('aboutProgressWrap');
  const progressFill = document.getElementById('aboutProgressFill');
  const progressMeta = document.getElementById('aboutProgressMeta');
  const actionBtn = document.getElementById('aboutActionBtn');
  const releaseNotesWrap = document.getElementById('aboutReleaseNotes');
  const releaseNotesBody = document.getElementById('aboutReleaseNotesBody');
  const engineSpec = document.getElementById('aboutEngineSpec');
  const osSpec = document.getElementById('aboutOsSpec');
  const revealDataBtn = document.getElementById('aboutRevealDataBtn');

  let currentSnap = null;
  let notesOpen = false;
  let copyTimer = null;

  const STATUS_ICONS = {
    up_to_date: `<svg width="14" height="14" viewBox="0 0 16 16" fill="none"><path d="M3.5 8.4L6.6 11.4L12.6 4.8" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>`,
    checking: `<svg class="about-win-spin" width="14" height="14" viewBox="0 0 16 16" fill="none"><circle cx="8" cy="8" r="5.5" stroke="currentColor" stroke-opacity="0.24" stroke-width="1.7"/><path d="M13.5 8A5.5 5.5 0 0 0 8 2.5" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/></svg>`,
    available: `<svg width="14" height="14" viewBox="0 0 16 16" fill="none"><path d="M8 3.2V10.6M8 10.6L4.8 7.5M8 10.6L11.2 7.5M3.5 12.8H12.5" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"/></svg>`,
    ready: `<svg width="14" height="14" viewBox="0 0 16 16" fill="none"><path d="M12.8 8A4.8 4.8 0 1 1 11.3 4.5M11.3 4.5V2.4M11.3 4.5H9.2" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round"/></svg>`,
    error: `<svg width="14" height="14" viewBox="0 0 16 16" fill="none"><path d="M8 4.8V8.6M8 11.3H8.01" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/></svg>`,
    idle: `<svg width="14" height="14" viewBox="0 0 16 16" fill="none"><path d="M12.5 8A4.5 4.5 0 1 1 11 4.65M11 4.65V2.7M11 4.65H9.05" stroke="currentColor" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round"/></svg>`,
  };

  function iconForStatus(status) {
    if (status === 'up_to_date') return STATUS_ICONS.up_to_date;
    if (status === 'checking') return STATUS_ICONS.checking;
    if (status === 'available' || status === 'downloading' || status === 'verifying') {
      return STATUS_ICONS.available;
    }
    if (status === 'ready' || status === 'installing') return STATUS_ICONS.ready;
    if (status === 'error') return STATUS_ICONS.error;
    return STATUS_ICONS.idle;
  }

  function formatBytes(n) {
    const num = Number(n) || 0;
    if (num < 1024) return `${num} B`;
    if (num < 1024 * 1024) return `${(num / 1024).toFixed(1)} KB`;
    return `${(num / (1024 * 1024)).toFixed(1)} MB`;
  }

  function compactArch(raw) {
    const s = String(raw || '');
    if (s.toLowerCase().includes('apple silicon') || s.toLowerCase().includes('arm64')) {
      return 'Apple Silicon';
    }
    if (s.toLowerCase().includes('intel') || s.toLowerCase().includes('x86_64')) {
      return 'Intel';
    }
    return s;
  }

  function formatRelativeTime(iso) {
    if (!iso) return '';
    const ts = Date.parse(iso);
    if (!Number.isFinite(ts)) return '';
    const diffSec = Math.max(0, Math.floor((Date.now() - ts) / 1000));
    if (diffSec < 45) return 'Checked just now';
    const diffMin = Math.floor(diffSec / 60);
    if (diffMin < 60) return `Checked ${diffMin}m ago`;
    const diffHr = Math.floor(diffMin / 60);
    if (diffHr < 24) return `Checked ${diffHr}h ago`;
    return `Checked ${Math.floor(diffHr / 24)}d ago`;
  }

  function buildCopySummary(snap) {
    const ver = snap?.currentVersion || '0.1.4';
    const arch = compactArch(snap?.arch);
    const engine = snap?.webkitVersion ? `WebKit ${snap.webkitVersion}` : 'WebKit';
    const os = snap?.osLabel || 'macOS';
    return `Navigator ${ver}${arch ? ` (${arch})` : ''} · ${engine} · ${os}`;
  }

  function renderUpdater(snap) {
    if (!snap) return;
    currentSnap = snap;

    const ver = snap.currentVersion || '0.1.4';
    const arch = compactArch(snap.arch);
    if (versionLine) {
      versionLine.textContent = `Version ${ver}`;
    }
    if (archBadge) {
      archBadge.textContent = arch;
      archBadge.hidden = !arch;
    }
    if (engineSpec) {
      engineSpec.textContent = snap.webkitVersion ? `WebKit ${snap.webkitVersion}` : 'WebKit';
    }
    if (osSpec) {
      osSpec.textContent = snap.osLabel || 'macOS';
    }

    const status = snap.status || 'idle';
    if (statusBadge) {
      statusBadge.className = `about-win-status-badge status-${status}`;
      statusBadge.innerHTML = iconForStatus(status);
    }

    const notes = String(snap.releaseNotes || '').trim();
    const hasNotes = Boolean(notes) && (status === 'available' || status === 'ready');
    if (notesToggle) {
      notesToggle.hidden = !hasNotes;
      notesToggle.textContent = notesOpen ? 'Hide notes' : "What's new";
    }
    if (releaseNotesWrap && releaseNotesBody) {
      releaseNotesWrap.hidden = !(hasNotes && notesOpen);
      if (hasNotes) releaseNotesBody.textContent = notes;
    }

    const showProg = status === 'downloading' || status === 'verifying';
    const pct = Math.round(Math.max(0, Math.min(1, Number(snap.progress) || 0)) * 100);
    if (progressWrap) {
      progressWrap.hidden = !showProg;
      if (showProg) {
        if (progressFill) {
          progressFill.style.width = `${status === 'verifying' ? 100 : Math.max(4, pct)}%`;
        }
        if (progressMeta) {
          if (status === 'verifying') {
            progressMeta.textContent = 'Verifying and staging application bundle…';
          } else if (snap.totalBytes) {
            progressMeta.textContent = `${formatBytes(snap.downloadedBytes)} of ${formatBytes(snap.totalBytes)}`;
          } else {
            progressMeta.textContent = `${formatBytes(snap.downloadedBytes)} downloaded`;
          }
        }
      }
    }
    if (pctPill) {
      pctPill.hidden = !showProg;
      if (showProg) {
        pctPill.textContent = status === 'verifying' ? 'Verifying…' : `${pct}%`;
      }
    }

    if (actionBtn) {
      actionBtn.classList.remove('is-primary', 'is-restart');
      actionBtn.disabled = false;
      actionBtn.hidden = false;
    }

    let titleText = 'Check for software updates';
    let subText = 'Automatic checks run in the background';

    if (status === 'checking') {
      titleText = 'Checking for updates…';
      subText = 'Contacting update server';
      if (actionBtn) {
        actionBtn.textContent = 'Checking…';
        actionBtn.disabled = true;
      }
    } else if (status === 'available') {
      titleText = snap.latestVersion
        ? `Navigator ${snap.latestVersion} is available`
        : 'A new update is available';
      subText = !snap.isBundledApp
        ? 'Dev build — in-app install requires packaged app'
        : 'Ready to download in the background';
      if (actionBtn) {
        actionBtn.textContent = snap.latestVersion ? `Update` : 'Download';
        actionBtn.classList.add('is-primary');
        actionBtn.disabled = !snap.downloadUrl;
      }
    } else if (status === 'downloading') {
      titleText = snap.latestVersion
        ? `Downloading Navigator ${snap.latestVersion}…`
        : 'Downloading update…';
      subText = 'You can keep browsing while this finishes';
      if (actionBtn) actionBtn.hidden = true;
    } else if (status === 'verifying') {
      titleText = 'Preparing update…';
      subText = 'Checking integrity before restart';
      if (actionBtn) actionBtn.hidden = true;
    } else if (status === 'ready') {
      titleText = snap.latestVersion
        ? `Navigator ${snap.latestVersion} is ready`
        : 'Update is ready to install';
      subText = snap.verifiedMethod
        ? `Verified (${snap.verifiedMethod}) · Restart to finish updating`
        : 'Restart Navigator to finish updating';
      if (actionBtn) {
        actionBtn.textContent = 'Restart to Update';
        actionBtn.classList.add('is-restart');
      }
    } else if (status === 'installing') {
      titleText = 'Restarting Navigator…';
      subText = 'Applying update and relaunching';
      if (actionBtn) {
        actionBtn.textContent = 'Restarting…';
        actionBtn.disabled = true;
        actionBtn.classList.add('is-restart');
      }
    } else if (status === 'up_to_date') {
      titleText = 'Navigator is up to date';
      subText = formatRelativeTime(snap.lastCheckedAt) || 'Running the latest release';
      if (actionBtn) {
        actionBtn.textContent = 'Check Again';
      }
    } else if (status === 'error') {
      titleText = 'Update check failed';
      subText = snap.error || 'Unable to reach update server';
      if (actionBtn) {
        actionBtn.textContent = 'Try Again';
      }
    } else {
      if (actionBtn) {
        actionBtn.textContent = 'Check for Updates';
      }
    }

    if (updateStatus) updateStatus.textContent = titleText;
    if (updateSub) {
      updateSub.textContent = subText;
      updateSub.title = subText;
    }
  }

  async function copyVersionInfo() {
    const text = buildCopySummary(currentSnap);
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(text);
      } else {
        throw new Error('Clipboard unavailable');
      }
    } catch {
      const ta = document.createElement('textarea');
      ta.value = text;
      ta.style.position = 'fixed';
      ta.style.opacity = '0';
      document.body.appendChild(ta);
      ta.select();
      document.execCommand('copy');
      ta.remove();
    }
    if (copyBtn && copyLabel) {
      copyBtn.classList.add('is-copied');
      copyLabel.textContent = 'Copied';
      if (copyTimer) clearTimeout(copyTimer);
      copyTimer = setTimeout(() => {
        copyBtn.classList.remove('is-copied');
        copyLabel.textContent = 'Copy Info';
      }, 1500);
    }
  }

  copyBtn?.addEventListener('click', () => {
    void copyVersionInfo();
  });

  actionBtn?.addEventListener('click', () => {
    const status = currentSnap?.status || 'idle';
    if (status === 'ready') {
      void invoke('chrome_apply_update')
        .then(renderUpdater)
        .catch(err => {
          if (updateSub) updateSub.textContent = String(err);
        });
      return;
    }
    if (status === 'available') {
      void invoke('chrome_install_update')
        .then(renderUpdater)
        .catch(err => {
          if (updateSub) updateSub.textContent = String(err);
        });
      return;
    }
    void invoke('chrome_check_for_updates')
      .then(renderUpdater)
      .catch(err => {
        if (updateSub) updateSub.textContent = String(err);
      });
  });

  notesToggle?.addEventListener('click', () => {
    notesOpen = !notesOpen;
    if (currentSnap) renderUpdater(currentSnap);
  });

  revealDataBtn?.addEventListener('click', () => {
    void invoke('chrome_reveal_data_folder').catch(() => {});
  });

  window.addEventListener('keydown', e => {
    if (e.key === 'Escape') {
      e.preventDefault();
      const curWin = window.__TAURI__.window?.getCurrentWindow?.();
      if (curWin?.hide) {
        void curWin.hide().catch(() => {});
      }
    }
  });

  void listen('updater-state-changed', event => renderUpdater(event.payload));
  void invoke('chrome_get_updater_state').then(renderUpdater).catch(() => {});
})();
