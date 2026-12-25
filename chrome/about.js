(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const backBtn = document.getElementById('aboutBackToSettingsBtn');
  const toastEl = document.getElementById('aboutToast');
  const versionBadge = document.getElementById('aboutVersionBadge');
  const updateDot = document.getElementById('aboutUpdateDot');
  const updateTitle = document.getElementById('aboutUpdateTitle');
  const updateDesc = document.getElementById('aboutUpdateDesc');
  const checkBtn = document.getElementById('aboutCheckBtn');
  const installBtn = document.getElementById('aboutInstallBtn');
  const progressWrap = document.getElementById('aboutProgressWrap');
  const progressFill = document.getElementById('aboutProgressFill');
  const progressMeta = document.getElementById('aboutProgressMeta');
  const releaseNotesWrap = document.getElementById('aboutReleaseNotes');
  const releaseNotesBody = document.getElementById('aboutReleaseNotesBody');
  const infoVersion = document.getElementById('aboutInfoVersion');
  const infoArch = document.getElementById('aboutInfoArch');
  const infoOs = document.getElementById('aboutInfoOs');
  const infoEngine = document.getElementById('aboutInfoEngine');
  const infoBundle = document.getElementById('aboutInfoBundle');
  const infoDataDir = document.getElementById('aboutInfoDataDir');
  const revealDataBtn = document.getElementById('aboutRevealDataBtn');

  let currentSnap = null;
  let toastTimer = null;

  function showToast(text, isError = false) {
    if (!toastEl) return;
    clearTimeout(toastTimer);
    toastEl.textContent = text;
    toastEl.classList.toggle('is-error', isError);
    toastEl.hidden = false;
    toastTimer = setTimeout(() => {
      toastEl.hidden = true;
    }, 3200);
  }

  function formatBytes(n) {
    const num = Number(n) || 0;
    if (num < 1024) return `${num} B`;
    if (num < 1024 * 1024) return `${(num / 1024).toFixed(1)} KB`;
    return `${(num / (1024 * 1024)).toFixed(1)} MB`;
  }

  function formatCheckedTime(iso) {
    if (!iso) return '';
    try {
      const d = new Date(iso);
      if (Number.isNaN(d.getTime())) return '';
      return `Last checked ${d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}`;
    } catch {
      return '';
    }
  }

  function renderUpdater(snap) {
    if (!snap) return;
    currentSnap = snap;
    const ver = snap.currentVersion || '0.1.0';
    if (versionBadge) versionBadge.textContent = `Version ${ver}`;
    if (infoVersion) infoVersion.textContent = ver;
    if (infoArch) infoArch.textContent = snap.arch || '—';
    if (infoOs) infoOs.textContent = snap.osLabel || 'macOS';
    if (infoEngine) {
      infoEngine.textContent = snap.webkitVersion
        ? `WebKit (Safari ${snap.webkitVersion})`
        : 'WebKit';
    }
    if (infoBundle) {
      infoBundle.textContent = snap.isBundledApp ? 'Packaged App (.app)' : 'Development Build';
    }
    if (infoDataDir) infoDataDir.textContent = snap.dataDir || '—';

    const status = snap.status || 'idle';
    if (updateDot) {
      updateDot.className = `about-update-dot status-${status}`;
    }

    const busy = status === 'checking' || status === 'downloading' || status === 'installing';
    const hasUpdate = status === 'available';

    if (checkBtn) {
      checkBtn.hidden = hasUpdate || status === 'downloading' || status === 'installing';
      checkBtn.disabled = busy;
      checkBtn.textContent = status === 'checking' ? 'Checking…' : 'Check for Updates';
    }
    if (installBtn) {
      installBtn.hidden = !hasUpdate;
      installBtn.disabled = busy || !snap.downloadUrl;
      installBtn.textContent = snap.latestVersion
        ? `Update to v${snap.latestVersion}`
        : 'Download & Install';
    }

    if (progressWrap) {
      const showProg = status === 'downloading' || status === 'installing';
      progressWrap.hidden = !showProg;
      if (showProg) {
        const pct = Math.round(Math.max(0, Math.min(1, Number(snap.progress) || 0)) * 100);
        if (progressFill) progressFill.style.width = `${status === 'installing' ? 100 : Math.max(4, pct)}%`;
        if (progressMeta) {
          if (status === 'installing') {
            progressMeta.textContent = 'Installing update and relaunching Navigator…';
          } else if (snap.totalBytes) {
            progressMeta.textContent = `Downloading… ${formatBytes(snap.downloadedBytes)} / ${formatBytes(snap.totalBytes)} (${pct}%)`;
          } else {
            progressMeta.textContent = `Downloading… ${formatBytes(snap.downloadedBytes)}`;
          }
        }
      }
    }

    if (releaseNotesWrap && releaseNotesBody) {
      const notes = String(snap.releaseNotes || '').trim();
      releaseNotesWrap.hidden = !(hasUpdate && notes);
      if (hasUpdate && notes) {
        releaseNotesBody.textContent = notes;
      }
    }

    const checkedStr = formatCheckedTime(snap.lastCheckedAt);
    if (status === 'available') {
      if (updateTitle) updateTitle.textContent = `Navigator v${snap.latestVersion || ''} is available`;
      if (updateDesc) {
        updateDesc.textContent = snap.isBundledApp
          ? 'Click Update to download, verify, and relaunch automatically.'
          : 'A new version is available. Automatic installation runs inside the packaged Navigator app.';
      }
    } else if (status === 'up_to_date') {
      if (updateTitle) updateTitle.textContent = 'Navigator is up to date';
      if (updateDesc) {
        updateDesc.textContent = checkedStr
          ? `You are on the latest version (${ver}). ${checkedStr}.`
          : `You are on the latest version (${ver}).`;
      }
    } else if (status === 'checking') {
      if (updateTitle) updateTitle.textContent = 'Checking for updates…';
      if (updateDesc) updateDesc.textContent = 'Looking for the latest version of Navigator…';
    } else if (status === 'downloading') {
      if (updateTitle) updateTitle.textContent = `Downloading Navigator v${snap.latestVersion || ''}…`;
      if (updateDesc) updateDesc.textContent = 'You can keep browsing while the update downloads.';
    } else if (status === 'installing') {
      if (updateTitle) updateTitle.textContent = 'Installing update…';
      if (updateDesc) updateDesc.textContent = 'Navigator will restart automatically in a moment.';
    } else if (status === 'error') {
      if (updateTitle) updateTitle.textContent = 'Unable to check for updates';
      if (updateDesc) updateDesc.textContent = snap.error || 'Could not reach the update server.';
    } else {
      if (updateTitle) updateTitle.textContent = 'Check for updates';
      if (updateDesc) {
        updateDesc.textContent = 'Keep Navigator up to date with the latest features and fixes.';
      }
    }
  }

  backBtn?.addEventListener('click', () => {
    void invoke('chrome_open_internal_page', { page: 'settings' }).catch(() => {});
  });

  checkBtn?.addEventListener('click', () => {
    void invoke('chrome_check_for_updates')
      .then(renderUpdater)
      .catch(err => showToast(String(err), true));
  });

  installBtn?.addEventListener('click', () => {
    void invoke('chrome_install_update')
      .then(renderUpdater)
      .catch(err => showToast(String(err), true));
  });

  revealDataBtn?.addEventListener('click', () => {
    void invoke('chrome_reveal_data_folder').catch(err => showToast(String(err), true));
  });

  void listen('updater-state-changed', event => renderUpdater(event.payload));
  void invoke('chrome_get_updater_state').then(renderUpdater).catch(() => {});
})();
