(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const shell = document.getElementById('siteInfoShell');
  const siteStatusIcon = document.getElementById('siteStatusIcon');
  const siteHost = document.getElementById('siteHost');
  const siteStatusText = document.getElementById('siteStatusText');
  const certSection = document.getElementById('certSection');
  const certSubject = document.getElementById('certSubject');
  const certIssuer = document.getElementById('certIssuer');
  const viewCertBtn = document.getElementById('viewCertBtn');
  const permsSection = document.getElementById('permsSection');
  const sitePermsList = document.getElementById('sitePermsList');
  const cookieCountText = document.getElementById('cookieCountText');
  const passwordsSection = document.getElementById('passwordsSection');
  const siteCredsList = document.getElementById('siteCredsList');
  const forgetSiteBtn = document.getElementById('forgetSiteBtn');
  const shieldSection = document.getElementById('shieldSection');
  const shieldStatusText = document.getElementById('shieldStatusText');
  const shieldToggleBtn = document.getElementById('shieldToggleBtn');
  const managePasswordsBtn = document.getElementById('managePasswordsBtn');

  const LOCK_SVG =
    '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="11" width="18" height="11" rx="2"></rect><path d="M7 11V7a5 5 0 0 1 10 0v4"></path></svg>';
  const WARN_SVG =
    '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"><path d="M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z"></path><line x1="12" y1="9" x2="12" y2="13"></line><line x1="12" y1="17" x2="12.01" y2="17"></line></svg>';

  const PERM_DEFS = [
    { key: 'camera', label: 'Camera' },
    { key: 'microphone', label: 'Microphone' },
    { key: 'location', label: 'Location' },
    { key: 'notifications', label: 'Notifications' },
    { key: 'autoplay', label: 'Autoplay', extra: [['mute', 'Mute']] },
    { key: 'popups', label: 'Pop-ups' },
    { key: 'clipboard', label: 'Clipboard' },
    { key: 'screen_capture', label: 'Screen Sharing' },
  ];

  let currentInfo = null;
  let resizeFrame = null;
  let lastRequestedHeight = null;

  function scheduleSiteInfoResize(force = false) {
    if (force) lastRequestedHeight = null;
    if (resizeFrame !== null) return;
    resizeFrame = requestAnimationFrame(() => {
      resizeFrame = null;
      if (!shell) return;
      const top = shell.getBoundingClientRect().top;
      let bottom = 0;
      for (const child of shell.children) {
        if (child.hidden) continue;
        const rect = child.getBoundingClientRect();
        if (rect.height > 0) bottom = Math.max(bottom, rect.bottom - top + shell.scrollTop);
      }
      const padding = parseFloat(getComputedStyle(shell).paddingBottom) || 0;
      const height = Math.ceil(bottom + padding);
      if (height <= 0 || height === lastRequestedHeight) return;
      lastRequestedHeight = height;
      void invoke('chrome_resize_site_info_popover', { height }).catch(() => {
        if (lastRequestedHeight === height) lastRequestedHeight = null;
      });
    });
  }

  function renderPermissions(info) {
    if (!sitePermsList) return;
    sitePermsList.replaceChildren();
    const perms = info?.permissions || {};
    const defaultPerms = info?.defaultPermissions || {};
    const origin = info?.origin || '';
    for (const def of PERM_DEFS) {
      const row = document.createElement('div');
      row.className = 'site-info-perm-row';

      const lbl = document.createElement('span');
      lbl.className = 'site-info-perm-label';
      lbl.textContent = def.label;

      const select = document.createElement('select');
      select.className = 'site-info-perm-select';
      select.setAttribute('aria-label', `${def.label} permission`);
      const currentVal = String(perms[def.key] || 'default').toLowerCase();
      const globalDefault = String(defaultPerms[def.key] || (def.key === 'popups' ? 'block' : (def.key === 'autoplay' ? 'allow' : 'ask'))).toLowerCase();
      const defaultLabel = globalDefault === 'deny' || globalDefault === 'block'
        ? 'Block (default)'
        : globalDefault === 'mute'
          ? 'Mute (default)'
          : globalDefault === 'allow'
            ? 'Allow (default)'
            : 'Ask (default)';
      const opts = [
        ['default', defaultLabel],
        ['allow', 'Allow'],
        ...(Array.isArray(def.extra) ? def.extra : []),
        ['deny', 'Block'],
      ];
      for (const [val, text] of opts) {
        const opt = document.createElement('option');
        opt.value = val;
        opt.textContent = text;
        if (val === currentVal) opt.selected = true;
        select.appendChild(opt);
      }
      select.disabled = !origin;
      select.addEventListener('change', () => {
        if (!origin) return;
        void invoke('chrome_set_site_permission', {
          origin,
          permission: def.key,
          decision: select.value,
        }).catch(err => console.error(err));
      });

      row.append(lbl, select);
      sitePermsList.appendChild(row);
    }
  }

  function renderCredentials(info) {
    if (!passwordsSection || !siteCredsList) return;
    const creds = Array.isArray(info?.savedCredentials) ? info.savedCredentials : [];
    siteCredsList.replaceChildren();
    passwordsSection.hidden = creds.length === 0;
    for (const cred of creds) {
      const row = document.createElement('div');
      row.className = 'site-info-cred-row';

      const user = document.createElement('span');
      user.className = 'site-info-cred-user';
      user.textContent = cred.username || '(No username)';

      const delBtn = document.createElement('button');
      delBtn.type = 'button';
      delBtn.className = 'site-info-pill-btn danger';
      delBtn.textContent = 'Remove';
      delBtn.addEventListener('click', () => {
        delBtn.disabled = true;
        void invoke('chrome_delete_saved_credential', {
          host: cred.host || info.host,
          username: cred.username,
        })
          .then(() => refreshSiteInfo())
          .catch(err => {
            console.error(err);
            delBtn.disabled = false;
          });
      });

      row.append(user, delBtn);
      siteCredsList.appendChild(row);
    }
  }

  function renderSiteInfo(info) {
    currentInfo = info;
    if (!info || !info.isWeb) {
      if (siteHost) siteHost.textContent = 'Internal Page';
      if (siteStatusText) siteStatusText.textContent = 'No external website connection';
      if (siteStatusIcon) {
        siteStatusIcon.className = 'site-info-status-icon is-secure';
        siteStatusIcon.innerHTML = LOCK_SVG;
      }
      if (certSection) certSection.hidden = true;
      if (shieldSection) shieldSection.hidden = true;
      if (permsSection) permsSection.hidden = true;
      if (passwordsSection) passwordsSection.hidden = true;
      if (forgetSiteBtn) forgetSiteBtn.disabled = true;
      scheduleSiteInfoResize(true);
      return;
    }

    document.body.dataset.private = info.isPrivate ? 'true' : 'false';
    if (certSection) certSection.hidden = false;
    if (shieldSection) shieldSection.hidden = false;
    if (permsSection) permsSection.hidden = false;
    if (shieldStatusText && shieldToggleBtn) {
      const globalOn = Boolean(info.contentBlockerEnabled);
      const sitePaused = Boolean(info.contentBlockerPaused);
      if (!globalOn) {
        shieldStatusText.textContent = 'Turned off in Settings';
        shieldToggleBtn.hidden = true;
      } else if (sitePaused) {
        shieldStatusText.textContent = 'Paused for this site';
        shieldToggleBtn.hidden = false;
        shieldToggleBtn.textContent = 'Resume blocking';
      } else {
        const blockedCount = Number(info.blockedCount || 0);
        shieldStatusText.textContent = blockedCount > 0
          ? `Blocking ads & trackers (${blockedCount} blocked)`
          : 'Blocking ads & trackers';
        shieldToggleBtn.hidden = false;
        shieldToggleBtn.textContent = 'Pause on this site';
      }
    }
    if (forgetSiteBtn) forgetSiteBtn.disabled = false;

    const isSecure = Boolean(info.isSecure);
    if (siteHost) siteHost.textContent = info.host || info.origin || info.url;
    if (siteStatusIcon) {
      siteStatusIcon.className = `site-info-status-icon ${isSecure ? 'is-secure' : 'is-insecure'}`;
      siteStatusIcon.innerHTML = isSecure ? LOCK_SVG : WARN_SVG;
    }
    if (siteStatusText) {
      siteStatusText.textContent = isSecure
        ? 'Connection is secure (HTTPS)'
        : 'Connection is not secure (HTTP)';
    }

    const cert = info.certificate || {};
    if (cert.hasCertificate) {
      if (certSubject) certSubject.textContent = cert.subject || info.host || 'Valid certificate';
      if (certIssuer) {
        certIssuer.textContent = cert.issuer
          ? `Issued by ${cert.issuer}`
          : `${cert.chainCount || 1} certificate(s) in chain`;
      }
      if (viewCertBtn) viewCertBtn.hidden = false;
    } else {
      if (certSubject) {
        certSubject.textContent = isSecure ? 'TLS certificate verified' : 'No TLS certificate';
      }
      if (certIssuer) {
        certIssuer.textContent = isSecure ? 'Encrypted HTTPS session' : 'Unencrypted connection';
      }
      if (viewCertBtn) viewCertBtn.hidden = !isSecure;
    }

    const count = Number(info.cookieCount || 0);
    if (cookieCountText) {
      cookieCountText.textContent = count === 1 ? '1 cookie in use' : `${count} cookies in use`;
    }

    renderPermissions(info);
    renderCredentials(info);
    scheduleSiteInfoResize(true);
  }

  function refreshSiteInfo() {
    void invoke('chrome_get_site_info')
      .then(renderSiteInfo)
      .catch(err => console.error(err));
  }

  shieldToggleBtn?.addEventListener('click', () => {
    const host = currentInfo?.host;
    if (!host) return;
    shieldToggleBtn.disabled = true;
    void invoke('chrome_toggle_site_content_blocker', { host })
      .then(() => refreshSiteInfo())
      .catch(err => console.error(err))
      .finally(() => { shieldToggleBtn.disabled = false; });
  });

  managePasswordsBtn?.addEventListener('click', () => {
    void invoke('chrome_hide_site_info_popover').catch(() => {});
    void invoke('chrome_open_internal_page', { page: 'passwords' }).catch(err => console.error(err));
  });

  viewCertBtn?.addEventListener('click', () => {
    void invoke('chrome_hide_site_info_popover').catch(() => {});
    void invoke('chrome_show_site_certificate').catch(err => console.error(err));
  });

  forgetSiteBtn?.addEventListener('click', () => {
    const target = currentInfo?.origin || currentInfo?.url || '';
    if (!target) return;
    forgetSiteBtn.disabled = true;
    forgetSiteBtn.textContent = 'Forgetting…';
    void invoke('chrome_forget_site', { originOrUrl: target })
      .then(() => {
        forgetSiteBtn.textContent = 'Forget This Site';
        forgetSiteBtn.disabled = false;
      })
      .catch(err => {
        console.error(err);
        forgetSiteBtn.textContent = 'Forget This Site';
        forgetSiteBtn.disabled = false;
      });
  });

  window.addEventListener('keydown', e => {
    if (e.key === 'Escape') {
      e.preventDefault();
      void invoke('chrome_hide_site_info_popover').catch(() => {});
    }
  });

  window.addEventListener('resize', () => scheduleSiteInfoResize());

  window.addEventListener('blur', () => {
    void invoke('chrome_hide_site_info_popover').catch(() => {});
  });

  if (document.fonts?.ready) {
    void document.fonts.ready.then(() => scheduleSiteInfoResize());
  }

  void listen('site-info-open', () => {
    if (shell) shell.scrollTop = 0;
    scheduleSiteInfoResize(true);
    refreshSiteInfo();
  });
  refreshSiteInfo();
})();
