(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const bodyEl = document.getElementById('settingsBody');
  const searchInput = document.getElementById('settingsSearchInput');
  const toastEl = document.getElementById('settingsToast');
  const emptyState = document.getElementById('settingsEmptyState');

  const searchEngineSel = document.getElementById('setSearchEngine');
  const customUaWrap = document.getElementById('customUaWrap');
  const customUaInput = document.getElementById('setCustomUa');
  const defaultZoomSel = document.getElementById('setDefaultZoom');
  const tabSleepSel = document.getElementById('setTabSleepMinutes');
  const cacheLimitSel = document.getElementById('setCacheLimit');
  const toastAutoHideSel = document.getElementById('setToastAutoHide');
  const downloadDirDesc = document.getElementById('downloadDirDesc');
  const dataDirDesc = document.getElementById('dataDirDesc');
  const siteDataList = document.getElementById('siteDataList');
  const clearSiteInput = document.getElementById('clearSiteInput');
  const defaultBrowserDesc = document.getElementById('defaultBrowserDesc');
  const setDefaultBrowserBtn = document.getElementById('setDefaultBrowserBtn');
  const savedPermissionsWrap = document.getElementById('savedPermissionsWrap');
  const savedPermissionsList = document.getElementById('savedPermissionsList');
  const homeBgThumb = document.getElementById('homeBgThumb');
  const homeBgPlaceholder = document.getElementById('homeBgPlaceholder');
  const homeBgDesc = document.getElementById('homeBgDesc');
  const pickHomeBgBtn = document.getElementById('pickHomeBgBtn');
  const clearHomeBgBtn = document.getElementById('clearHomeBgBtn');

  const webExtCompatDesc = document.getElementById('webExtCompatDesc');
  const webExtMasterSwitch = document.getElementById('webExtMasterSwitch');
  const webExtBodyRow = document.getElementById('webExtBodyRow');
  const installWebExtBtn = document.getElementById('installWebExtBtn');
  const webExtStoreUrlInput = document.getElementById('webExtStoreUrlInput');
  const installWebExtUrlBtn = document.getElementById('installWebExtUrlBtn');
  const openExtensionsPageBtn = document.getElementById('openExtensionsPageBtn');
  const openChromeStoreBtn = document.getElementById('openChromeStoreBtn');
  const openFirefoxStoreBtn = document.getElementById('openFirefoxStoreBtn');
  const webExtensionsListEl = document.getElementById('webExtensionsList');

  const clearSiteBtn = document.getElementById('clearSiteBtn');
  const clearAllSitesBtn = document.getElementById('clearAllSitesBtn');
  const refreshSessionsBtn = document.getElementById('refreshSessionsBtn');
  const clearCacheBtn = document.getElementById('clearCacheBtn');
  const pickDownloadDirBtn = document.getElementById('pickDownloadDirBtn');
  const revealDownloadsDirBtn = document.getElementById('revealDownloadsDirBtn');
  const openDownloadsWinBtn = document.getElementById('openDownloadsWinBtn');
  const openPerfWinBtn = document.getElementById('openPerfWinBtn');
  const revealDataDirBtn = document.getElementById('revealDataDirBtn');
  const resetSettingsBtn = document.getElementById('resetSettingsBtn');
  const resetBrowserDataBtn = document.getElementById('resetBrowserDataBtn');
  const openPasswordsPageBtn = document.getElementById('openPasswordsPageBtn');
  const cbAllowWrap = document.getElementById('contentBlockerAllowlistWrap');
  const cbAllowList = document.getElementById('contentBlockerAllowlist');
  const filterListsStatusDesc = document.getElementById('filterListsStatusDesc');
  const refreshFilterListsBtn = document.getElementById('refreshFilterListsBtn');
  const customFilterRulesInput = document.getElementById('customFilterRulesInput');
  const saveCustomFilterRulesBtn = document.getElementById('saveCustomFilterRulesBtn');
  const importBrowserSel = document.getElementById('importBrowserSel');
  const importBmChk = document.getElementById('importBmChk');
  const importHistChk = document.getElementById('importHistChk');
  const importBrowserBtn = document.getElementById('importBrowserBtn');
  const importBrowserNote = document.getElementById('importBrowserNote');

  let currentSettings = null;
  let toastTimer = null;
  let customUaTimer = null;
  let resetDataConfirmTimer = null;
  let resetDataArmed = false;

  function showToast(msg, isError = false) {
    if (!toastEl) return;
    clearTimeout(toastTimer);
    toastEl.textContent = msg;
    toastEl.className = `settings-toast-pill ${isError ? 'err' : 'ok'}`;
    toastEl.hidden = false;
    toastTimer = setTimeout(() => {
      toastEl.hidden = true;
    }, isError ? 3600 : 2000);
  }

  function getNested(obj, path) {
    return path.split('.').reduce((acc, key) => (acc && typeof acc === 'object' ? acc[key] : undefined), obj);
  }

  function buildNestedPatch(path, value) {
    const parts = path.split('.');
    const root = {};
    let cur = root;
    for (let i = 0; i < parts.length - 1; i++) {
      cur[parts[i]] = {};
      cur = cur[parts[i]];
    }
    cur[parts[parts.length - 1]] = value;
    return root;
  }

  function renderSettingsPayload(payload) {
    if (!payload || !payload.settings) return;
    const s = payload.settings;
    currentSettings = s;

    if (searchEngineSel) searchEngineSel.value = s.searchEngine || 'duckduckgo';
    if (defaultZoomSel) {
      const z = Number(s.defaultZoom || 1).toFixed(2).replace(/\.00$/, '').replace(/(\.\d)0$/, '$1');
      defaultZoomSel.value = z;
    }
    if (customUaWrap) customUaWrap.hidden = s.userAgentMode !== 'custom';
    if (customUaInput && document.activeElement !== customUaInput) {
      customUaInput.value = s.customUserAgent || '';
    }
    if (tabSleepSel) tabSleepSel.value = String(s.tabSleepMinutes ?? 0);
    if (cacheLimitSel) cacheLimitSel.value = String(s.cacheSizeLimitMb ?? 500);
    if (toastAutoHideSel) toastAutoHideSel.value = String(s.downloads?.toastAutoHideSecs ?? 5);
    if (customFilterRulesInput && document.activeElement !== customFilterRulesInput) {
      customFilterRulesInput.value = Array.isArray(s.filterLists?.customRules)
        ? s.filterLists.customRules.join('\n')
        : '';
    }
    if (filterListsStatusDesc) {
      const ts = Number(s.filterLists?.lastUpdatedUnix || 0);
      filterListsStatusDesc.textContent = ts > 0
        ? `Blocks third-party ads, trackers, and cookie banners natively inside WebKit · Updated ${new Date(ts * 1000).toLocaleDateString()}.`
        : 'Blocks third-party ads, trackers, and cookie banners natively inside WebKit.';
    }

    if (downloadDirDesc && payload.effectiveDownloadDir) {
      downloadDirDesc.textContent = payload.effectiveDownloadDir;
      downloadDirDesc.title = payload.effectiveDownloadDir;
    }
    if (dataDirDesc && payload.dataDir) {
      dataDirDesc.textContent = payload.dataDir;
      dataDirDesc.title = payload.dataDir;
    }

    bodyEl.querySelectorAll('[data-setting-switch]').forEach(btn => {
      const val = Boolean(getNested(s, btn.dataset.settingSwitch));
      btn.setAttribute('aria-checked', String(val));
    });

    bodyEl.querySelectorAll('[data-setting-radio]').forEach(group => {
      const val = String(getNested(s, group.dataset.settingRadio) ?? '');
      group.querySelectorAll('.settings-seg-btn').forEach(btn => {
        btn.setAttribute('aria-checked', String(btn.dataset.val === val));
      });
    });

    if (cbAllowWrap && cbAllowList) {
      const allow = Array.isArray(s.contentBlockerAllowlist) ? s.contentBlockerAllowlist : [];
      cbAllowList.replaceChildren();
      cbAllowWrap.hidden = allow.length === 0;
      for (const host of allow) {
        const row = document.createElement('div');
        row.className = 'settings-session-row';
        const span = document.createElement('span');
        span.className = 'settings-session-domain';
        span.textContent = host;
        const btn = document.createElement('button');
        btn.type = 'button';
        btn.className = 'dl-win-btn';
        btn.textContent = 'Resume blocking';
        btn.addEventListener('click', () => {
          void invoke('chrome_toggle_site_content_blocker', { host })
            .then(() => showToast(`Blocking resumed on ${host}`))
            .catch(err => showToast(String(err), true));
        });
        row.append(span, btn);
        cbAllowList.appendChild(row);
      }
    }
  }

  function renderWebExtensions(extensions, runtime, masterEnabled) {
    const rt = runtime || {};
    const supported = Boolean(rt.supported);
    if (webExtCompatDesc) {
      if (supported) {
        const loadedCount = Array.isArray(rt.loadedIds) ? rt.loadedIds.length : 0;
        webExtCompatDesc.textContent =
          `Supported on macOS ${rt.macosVersion || ''} (requires ${rt.minRequiredVersion || '15.4'}+; app targets ${rt.targetMinVersion || '12.0'}+). ` +
          `${loadedCount} extension${loadedCount === 1 ? '' : 's'} active for new tabs.`;
      } else {
        webExtCompatDesc.textContent =
          `Unavailable on macOS ${rt.macosVersion || 'current OS'} — WKWebExtension requires macOS ${rt.minRequiredVersion || '15.4'}+ (app targets ${rt.targetMinVersion || '12.0'}+).`;
      }
    }
    if (webExtMasterSwitch) {
      webExtMasterSwitch.disabled = !supported;
      webExtMasterSwitch.setAttribute('aria-checked', String(supported && Boolean(masterEnabled)));
    }
    if (webExtBodyRow) {
      webExtBodyRow.classList.toggle('is-dimmed', !supported || !masterEnabled);
    }
    if (installWebExtBtn) {
      installWebExtBtn.disabled = !supported;
    }
    if (installWebExtUrlBtn) {
      installWebExtUrlBtn.disabled = !supported;
    }
    if (webExtStoreUrlInput) {
      webExtStoreUrlInput.disabled = !supported;
    }

    if (!webExtensionsListEl) return;
    const list = Array.isArray(extensions) ? extensions : [];
    const loadedSet = new Set(Array.isArray(rt.loadedIds) ? rt.loadedIds : []);
    const errMap = rt.loadErrors && typeof rt.loadErrors === 'object' ? rt.loadErrors : {};
    webExtensionsListEl.replaceChildren();

    if (list.length === 0) {
      const empty = document.createElement('div');
      empty.className = 'settings-session-empty';
      empty.textContent = supported
        ? 'No extensions installed yet. Browse the Chrome Web Store or Firefox Add-ons for 1-click install, paste a store URL/ID above, or load a .crx, .xpi, .zip, or folder.'
        : 'WKWebExtension requires macOS 15.4 or newer.';
      webExtensionsListEl.appendChild(empty);
      return;
    }

    for (const ext of list) {
      const row = document.createElement('div');
      row.className = 'settings-session-row settings-filter-row';

      const left = document.createElement('div');
      left.className = 'settings-filter-copy';

      const titleLine = document.createElement('div');
      titleLine.className = 'settings-filter-title-line';

      const name = document.createElement('span');
      name.className = 'settings-session-name';
      name.textContent = `${ext.name || 'Extension'}${ext.version ? ` v${ext.version}` : ''}`;

      const mv = document.createElement('span');
      mv.className = `settings-cat-pill ${ext.manifestVersion === 3 ? 'cat-fixes' : 'cat-malware'}`;
      mv.textContent = `MV${ext.manifestVersion || '?'}`;
      titleLine.append(name, mv);

      if (ext.storeSource === 'chrome') {
        const srcPill = document.createElement('span');
        srcPill.className = 'settings-cat-pill cat-privacy';
        srcPill.textContent = 'Chrome';
        titleLine.appendChild(srcPill);
      } else if (ext.storeSource === 'firefox') {
        const srcPill = document.createElement('span');
        srcPill.className = 'settings-cat-pill cat-annoyances';
        srcPill.textContent = 'Firefox';
        titleLine.appendChild(srcPill);
      }

      if (ext.hasDnr) {
        const dnr = document.createElement('span');
        dnr.className = 'settings-cat-pill cat-ads';
        dnr.textContent = 'declarativeNetRequest';
        titleLine.appendChild(dnr);
      }

      const meta = document.createElement('div');
      meta.className = 'settings-filter-meta';
      const runtimeErr = errMap[ext.id];
      const isLoaded = loadedSet.has(ext.id);
      const normNotes = Array.isArray(ext.normalizedNotes) ? ext.normalizedNotes : [];
      if (isLoaded && runtimeErr) {
        meta.classList.add('is-warn');
        meta.textContent = `Loaded (notice): ${runtimeErr}`;
      } else if (runtimeErr) {
        meta.classList.add('is-error');
        meta.textContent = `Load error: ${runtimeErr}`;
      } else if (ext.warning) {
        meta.classList.add('is-warn');
        meta.textContent = ext.warning;
      } else if (isLoaded) {
        meta.classList.add('is-ok');
        const descPart = ext.description ? `Loaded · ${ext.description}` : 'Loaded in WKWebExtensionController';
        meta.textContent = normNotes.length > 0 ? `${descPart} (${normNotes.length} compatibility fix${normNotes.length === 1 ? '' : 'es'})` : descPart;
      } else {
        meta.textContent = ext.enabled
          ? (masterEnabled ? 'Ready (enable WebExtensions to load)' : 'Paused (WebExtensions switch is off)')
          : 'Disabled';
      }

      left.append(titleLine, meta);

      const actions = document.createElement('div');
      actions.className = 'settings-row-actions';

      const pinBtn = document.createElement('button');
      pinBtn.type = 'button';
      pinBtn.className = 'dl-win-btn';
      pinBtn.textContent = ext.pinned ? 'Unpin' : 'Pin';
      pinBtn.disabled = !supported;
      pinBtn.addEventListener('click', () => {
        pinBtn.disabled = true;
        void invoke('chrome_pin_web_extension', { id: ext.id, pinned: !ext.pinned })
          .then(() => showToast(ext.pinned ? `Unpinned ${ext.name}` : `Pinned ${ext.name} to toolbar`))
          .catch(err => {
            showToast(String(err), true);
            pinBtn.disabled = false;
          });
      });
      actions.appendChild(pinBtn);

      if (ext.hasOptionsPage && isLoaded) {
        const optsBtn = document.createElement('button');
        optsBtn.type = 'button';
        optsBtn.className = 'dl-win-btn';
        optsBtn.textContent = 'Options';
        optsBtn.addEventListener('click', () => {
          void invoke('chrome_open_extension_options', { id: ext.id }).catch(err =>
            showToast(String(err), true)
          );
        });
        actions.appendChild(optsBtn);
      }

      const rmBtn = document.createElement('button');
      rmBtn.type = 'button';
      rmBtn.className = 'dl-win-btn danger';
      rmBtn.textContent = 'Remove';
      rmBtn.addEventListener('click', () => {
        rmBtn.disabled = true;
        void invoke('chrome_remove_web_extension', { id: ext.id })
          .then(res => {
            if (res?.extensionsState) renderExtensionsPayload(res.extensionsState);
            else void loadExtensionsStatus();
            showToast(`Removed ${ext.name || 'extension'}`);
          })
          .catch(err => {
            showToast(String(err), true);
            rmBtn.disabled = false;
          });
      });

      const sw = document.createElement('button');
      sw.type = 'button';
      sw.className = 'settings-switch-btn';
      sw.setAttribute('role', 'switch');
      sw.setAttribute('aria-checked', String(Boolean(ext.enabled)));
      sw.setAttribute('aria-label', `Toggle ${ext.name || 'extension'}`);
      sw.disabled = !supported;
      sw.addEventListener('click', () => {
        const next = sw.getAttribute('aria-checked') !== 'true';
        sw.setAttribute('aria-checked', String(next));
        sw.disabled = true;
        void invoke('chrome_toggle_web_extension', { id: ext.id, enabled: next })
          .then(() => {
            void loadExtensionsStatus();
            showToast(next ? `Enabled ${ext.name}` : `Disabled ${ext.name}`);
          })
          .catch(err => {
            showToast(String(err), true);
            sw.setAttribute('aria-checked', String(!next));
          })
          .finally(() => { sw.disabled = !supported; });
      });

      actions.append(rmBtn, sw);
      row.append(left, actions);
      webExtensionsListEl.appendChild(row);
    }
  }

  function renderExtensionsPayload(payload) {
    if (!payload) return;
    renderWebExtensions(
      payload.extensions || [],
      payload.runtime || null,
      Boolean(payload.enabled),
    );
  }

  async function loadExtensionsStatus() {
    try {
      const payload = await invoke('chrome_get_web_extensions_status');
      renderExtensionsPayload(payload);
    } catch {}
  }

  function renderSiteDataDomains(domains) {
    if (!siteDataList) return;
    const list = Array.isArray(domains) ? domains.filter(Boolean) : [];
    siteDataList.innerHTML = '';

    if (list.length === 0) {
      const empty = document.createElement('div');
      empty.className = 'settings-session-empty';
      empty.textContent = 'No stored website data yet.';
      siteDataList.appendChild(empty);
      return;
    }

    for (const domain of list) {
      const row = document.createElement('div');
      row.className = 'settings-session-row';

      const left = document.createElement('div');
      left.className = 'settings-session-info';

      const dot = document.createElement('span');
      dot.className = 'settings-session-dot is-on';

      const name = document.createElement('span');
      name.className = 'settings-session-name';
      name.textContent = domain;

      left.append(dot, name);

      const clearBtn = document.createElement('button');
      clearBtn.type = 'button';
      clearBtn.className = 'dl-win-btn';
      clearBtn.textContent = 'Clear';
      clearBtn.addEventListener('click', () => {
        clearBtn.disabled = true;
        void invoke('chrome_clear_site_data', { domain, cacheOnly: false })
          .then(res => {
            renderSiteDataDomains(res?.domains || []);
            showToast(`Cleared data for ${domain}`);
          })
          .catch(err => {
            showToast(String(err), true);
            clearBtn.disabled = false;
          });
      });

      row.append(left, clearBtn);
      siteDataList.appendChild(row);
    }
  }

  async function persistPatch(patch, toastMsg) {
    try {
      const updated = await invoke('chrome_update_settings', { patch });
      renderSettingsPayload(updated);
      if (toastMsg) showToast(toastMsg);
    } catch (err) {
      showToast(String(err), true);
    }
  }

  async function loadSiteDataDomains() {
    if (refreshSessionsBtn) refreshSessionsBtn.disabled = true;
    try {
      const res = await invoke('chrome_get_site_data_domains');
      renderSiteDataDomains(res?.domains || []);
    } catch {
      renderSiteDataDomains([]);
    } finally {
      if (refreshSessionsBtn) refreshSessionsBtn.disabled = false;
    }
  }

  function renderDefaultBrowserStatus(status) {
    if (!defaultBrowserDesc || !setDefaultBrowserBtn) return;
    if (!status) {
      defaultBrowserDesc.textContent = 'Default browser status unavailable.';
      return;
    }
    if (status.isDefault) {
      defaultBrowserDesc.textContent = 'Navigator is currently your default macOS web browser.';
      setDefaultBrowserBtn.textContent = 'Default browser';
      setDefaultBrowserBtn.disabled = true;
    } else if (!status.isBundledApp) {
      const cur = status.currentDefaultName ? ` Currently: ${status.currentDefaultName}.` : '';
      defaultBrowserDesc.textContent = `Running as a dev build — package Navigator.app to set as default.${cur}`;
      setDefaultBrowserBtn.textContent = 'Set as default';
      setDefaultBrowserBtn.disabled = false;
    } else {
      const cur = status.currentDefaultName ? `Currently set to ${status.currentDefaultName}.` : 'Navigator is not your default browser.';
      defaultBrowserDesc.textContent = cur;
      setDefaultBrowserBtn.textContent = 'Set as default';
      setDefaultBrowserBtn.disabled = false;
    }
  }

  async function loadDefaultBrowserStatus() {
    try {
      const status = await invoke('chrome_get_default_browser_status');
      renderDefaultBrowserStatus(status);
    } catch {
      renderDefaultBrowserStatus(null);
    }
  }

  function renderSavedPermissions(rules) {
    if (!savedPermissionsWrap || !savedPermissionsList) return;
    const list = Array.isArray(rules) ? rules : [];
    savedPermissionsWrap.hidden = list.length === 0;
    savedPermissionsList.innerHTML = '';
    for (const rule of list) {
      const row = document.createElement('div');
      row.className = 'settings-session-row';

      const left = document.createElement('div');
      left.className = 'settings-session-info';

      const dot = document.createElement('span');
      dot.className = `settings-session-dot ${rule.decision === 'allow' ? 'is-on' : ''}`;

      const name = document.createElement('span');
      name.className = 'settings-session-name';
      name.textContent = `${rule.origin.replace(/^https?:\/\//i, '')} · ${rule.permission}`;

      const status = document.createElement('span');
      status.className = `settings-session-status ${rule.decision === 'allow' ? 'is-on' : ''}`;
      status.textContent = rule.decision === 'allow' ? 'Allowed' : 'Denied';

      left.append(dot, name, status);

      const resetBtn = document.createElement('button');
      resetBtn.type = 'button';
      resetBtn.className = 'dl-win-btn';
      resetBtn.textContent = 'Reset';
      resetBtn.addEventListener('click', () => {
        resetBtn.disabled = true;
        void invoke('chrome_remove_site_permission', {
          origin: rule.origin,
          permission: rule.permission,
        })
          .then(res => {
            renderSavedPermissions(res?.rules || []);
            showToast(`Reset ${rule.permission} permission`);
          })
          .catch(err => {
            showToast(String(err), true);
            resetBtn.disabled = false;
          });
      });

      row.append(left, resetBtn);
      savedPermissionsList.appendChild(row);
    }
  }

  function renderHomeBackground(res) {
    const hasImage = Boolean(res?.hasImage && res?.dataUrl);
    if (homeBgThumb && homeBgPlaceholder) {
      if (hasImage) {
        homeBgThumb.src = res.dataUrl;
        homeBgThumb.hidden = false;
        homeBgPlaceholder.hidden = true;
      } else {
        homeBgThumb.hidden = true;
        homeBgThumb.removeAttribute('src');
        homeBgPlaceholder.hidden = false;
      }
    }
    if (homeBgDesc) {
      const label = hasImage
        ? `${res.name || 'Custom image'} · fills home page.`
        : 'No image selected.';
      homeBgDesc.textContent = label;
      homeBgDesc.title = hasImage ? (res.name || '') : '';
    }
    if (clearHomeBgBtn) clearHomeBgBtn.hidden = !hasImage;
  }

  async function loadHomeBackground() {
    try {
      const res = await invoke('chrome_get_home_background');
      renderHomeBackground(res);
    } catch {
      renderHomeBackground(null);
    }
  }

  async function loadSavedPermissions() {
    try {
      const res = await invoke('chrome_get_site_permissions');
      renderSavedPermissions(res?.rules || []);
    } catch {
      renderSavedPermissions([]);
    }
  }

  function applySearchFilter() {
    const q = String(searchInput?.value || '').trim().toLowerCase();
    const groups = [...bodyEl.querySelectorAll('.settings-group')];
    let anyVisible = false;

    for (const group of groups) {
      if (!q) {
        group.hidden = false;
        group.querySelectorAll('.settings-card').forEach(c => { c.hidden = false; });
        group.querySelectorAll('.settings-sub-heading').forEach(h => { h.hidden = false; });
        group.querySelectorAll('.settings-row').forEach(r => { r.hidden = false; });
        anyVisible = true;
        continue;
      }
      const groupHay = `${group.dataset.search || ''} ${group.querySelector('.settings-group-label')?.textContent || ''}`.toLowerCase();
      const rows = [...group.querySelectorAll('.settings-row')];
      let groupHasMatch = false;
      for (const row of rows) {
        const rowHay = `${row.dataset.search || ''} ${row.textContent || ''}`.toLowerCase();
        const match = rowHay.includes(q);
        row.hidden = !match;
        if (match) groupHasMatch = true;
      }
      if (!groupHasMatch && groupHay.includes(q)) {
        rows.forEach(r => { r.hidden = false; });
        groupHasMatch = true;
      }
      group.querySelectorAll('.settings-card').forEach(card => {
        const cardRows = [...card.querySelectorAll('.settings-row')];
        card.hidden = cardRows.length > 0 && cardRows.every(r => r.hidden);
      });
      group.querySelectorAll('.settings-sub-heading').forEach(heading => {
        const nextCard = heading.nextElementSibling;
        heading.hidden = Boolean(nextCard && nextCard.classList.contains('settings-card') && nextCard.hidden);
      });
      group.hidden = !groupHasMatch;
      if (groupHasMatch) anyVisible = true;
    }

    if (emptyState) emptyState.hidden = anyVisible;
  }

  bodyEl?.addEventListener('click', e => {
    const sw = e.target?.closest?.('[data-setting-switch]');
    if (sw) {
      if (sw.disabled) return;
      const path = sw.dataset.settingSwitch;
      const next = sw.getAttribute('aria-checked') !== 'true';
      sw.setAttribute('aria-checked', String(next));
      void persistPatch(buildNestedPatch(path, next));
      return;
    }

    const radioBtn = e.target?.closest?.('[data-setting-radio] .settings-seg-btn');
    if (radioBtn) {
      const group = radioBtn.closest('[data-setting-radio]');
      const path = group.dataset.settingRadio;
      let val = radioBtn.dataset.val;
      if (path === 'maxAliveWebviews') val = Number(val);
      group.querySelectorAll('.settings-seg-btn').forEach(b => {
        b.setAttribute('aria-checked', String(b === radioBtn));
      });
      void persistPatch(buildNestedPatch(path, val));
    }
  });

  searchEngineSel?.addEventListener('change', () => {
    void persistPatch({ searchEngine: searchEngineSel.value }, 'Search engine updated');
  });

  defaultZoomSel?.addEventListener('change', () => {
    const z = Number(defaultZoomSel.value) || 1;
    void persistPatch({ defaultZoom: z }, `Zoom set to ${Math.round(z * 100)}%`);
  });

  customUaInput?.addEventListener('input', () => {
    clearTimeout(customUaTimer);
    customUaTimer = setTimeout(() => {
      void persistPatch({ customUserAgent: customUaInput.value });
    }, 320);
  });

  tabSleepSel?.addEventListener('change', () => {
    const mins = Number(tabSleepSel.value) || 0;
    void persistPatch({ tabSleepMinutes: mins }, mins > 0 ? `Tabs sleep after ${mins}m` : 'Tab sleeping turned off');
  });

  cacheLimitSel?.addEventListener('change', () => {
    void persistPatch({ cacheSizeLimitMb: Number(cacheLimitSel.value) || 0 });
  });

  toastAutoHideSel?.addEventListener('change', () => {
    void persistPatch(buildNestedPatch('downloads.toastAutoHideSecs', Number(toastAutoHideSel.value) || 0));
  });

  installWebExtBtn?.addEventListener('click', () => {
    installWebExtBtn.disabled = true;
    void invoke('chrome_install_web_extension')
      .then(res => {
        if (res?.picked) {
          void loadExtensionsStatus();
          const nm = res.extension?.name || 'Extension';
          showToast(res.extension?.warning ? `${nm} added (check compatibility note)` : `Added ${nm}`);
        }
      })
      .catch(err => showToast(String(err), true))
      .finally(() => { installWebExtBtn.disabled = false; });
  });

  installWebExtUrlBtn?.addEventListener('click', () => {
    const rawUrl = String(webExtStoreUrlInput?.value || '').trim();
    if (!rawUrl) {
      showToast('Paste a Chrome Web Store or Firefox Add-ons URL, or extension ID', true);
      webExtStoreUrlInput?.focus();
      return;
    }
    installWebExtUrlBtn.disabled = true;
    const prevLabel = installWebExtUrlBtn.textContent;
    installWebExtUrlBtn.textContent = 'Installing…';
    void invoke('chrome_install_web_extension_url', { url: rawUrl })
      .then(res => {
        void loadExtensionsStatus();
        if (webExtStoreUrlInput) webExtStoreUrlInput.value = '';
        const nm = res?.extension?.name || 'Extension';
        showToast(res?.extension?.warning ? `${nm} installed (check compatibility note)` : `Installed ${nm}`);
      })
      .catch(err => showToast(String(err), true))
      .finally(() => {
        installWebExtUrlBtn.disabled = false;
        installWebExtUrlBtn.textContent = prevLabel;
      });
  });

  webExtStoreUrlInput?.addEventListener('keydown', e => {
    if (e.key === 'Enter') {
      e.preventDefault();
      installWebExtUrlBtn?.click();
    }
  });

  openExtensionsPageBtn?.addEventListener('click', () => {
    void invoke('chrome_open_internal_page', { page: 'extensions' }).catch(err =>
      showToast(String(err), true)
    );
  });

  openChromeStoreBtn?.addEventListener('click', () => {
    void invoke('chrome_open_url', {
      url: 'https://chromewebstore.google.com/',
      newTab: true,
    }).catch(err => showToast(String(err), true));
  });

  openFirefoxStoreBtn?.addEventListener('click', () => {
    void invoke('chrome_open_url', {
      url: 'https://addons.mozilla.org/firefox/extensions/',
      newTab: true,
    }).catch(err => showToast(String(err), true));
  });

  clearSiteBtn?.addEventListener('click', () => {
    const rawDomain = String(clearSiteInput?.value || '').trim();
    if (!rawDomain) {
      showToast('Enter a domain to clear', true);
      clearSiteInput?.focus();
      return;
    }
    clearSiteBtn.disabled = true;
    void invoke('chrome_clear_site_data', { domain: rawDomain, cacheOnly: false })
      .then(res => {
        if (res?.domains) renderSiteDataDomains(res.domains);
        if (clearSiteInput) clearSiteInput.value = '';
        showToast(`Cleared data for ${rawDomain}`);
      })
      .catch(err => showToast(String(err), true))
      .finally(() => { clearSiteBtn.disabled = false; });
  });

  clearSiteInput?.addEventListener('keydown', e => {
    if (e.key === 'Enter') {
      e.preventDefault();
      clearSiteBtn?.click();
    }
  });

  clearAllSitesBtn?.addEventListener('click', () => {
    clearAllSitesBtn.disabled = true;
    void invoke('chrome_clear_site_data', { domain: null, cacheOnly: false })
      .then(res => {
        if (res?.domains) renderSiteDataDomains(res.domains);
        showToast('Cleared data for all sites');
      })
      .catch(err => showToast(String(err), true))
      .finally(() => { clearAllSitesBtn.disabled = false; });
  });

  clearCacheBtn?.addEventListener('click', () => {
    clearCacheBtn.disabled = true;
    void invoke('chrome_clear_site_data', { domain: null, cacheOnly: true })
      .then(() => showToast('Browser cache cleared'))
      .catch(err => showToast(String(err), true))
      .finally(() => { clearCacheBtn.disabled = false; });
  });

  refreshSessionsBtn?.addEventListener('click', () => {
    void loadSiteDataDomains();
  });

  setDefaultBrowserBtn?.addEventListener('click', () => {
    setDefaultBrowserBtn.disabled = true;
    void invoke('chrome_set_default_browser')
      .then(res => {
        if (res?.status) renderDefaultBrowserStatus(res.status);
        showToast('Default browser updated');
      })
      .catch(err => {
        showToast(String(err), true);
        void loadDefaultBrowserStatus();
      });
  });

  pickHomeBgBtn?.addEventListener('click', () => {
    pickHomeBgBtn.disabled = true;
    void invoke('chrome_pick_home_background')
      .then(res => {
        if (res?.picked) {
          void loadHomeBackground();
          showToast('Home background updated');
        }
      })
      .catch(err => showToast(String(err), true))
      .finally(() => { pickHomeBgBtn.disabled = false; });
  });

  clearHomeBgBtn?.addEventListener('click', () => {
    clearHomeBgBtn.disabled = true;
    void invoke('chrome_clear_home_background')
      .then(() => {
        renderHomeBackground(null);
        showToast('Home background removed');
      })
      .catch(err => showToast(String(err), true))
      .finally(() => { clearHomeBgBtn.disabled = false; });
  });

  pickDownloadDirBtn?.addEventListener('click', () => {
    pickDownloadDirBtn.disabled = true;
    void invoke('chrome_pick_download_folder')
      .then(res => {
        if (res?.picked) {
          if (downloadDirDesc && res.effectiveDownloadDir) {
            downloadDirDesc.textContent = res.effectiveDownloadDir;
            downloadDirDesc.title = res.effectiveDownloadDir;
          }
          showToast('Download folder updated');
        }
      })
      .catch(err => showToast(String(err), true))
      .finally(() => { pickDownloadDirBtn.disabled = false; });
  });

  revealDownloadsDirBtn?.addEventListener('click', () => {
    void invoke('chrome_reveal_downloads_folder').catch(err => showToast(String(err), true));
  });

  openDownloadsWinBtn?.addEventListener('click', () => {
    void invoke('chrome_open_downloads_window').catch(err => showToast(String(err), true));
  });

  openPerfWinBtn?.addEventListener('click', () => {
    void invoke('chrome_open_performance_window').catch(err => showToast(String(err), true));
  });

  revealDataDirBtn?.addEventListener('click', () => {
    void invoke('chrome_reveal_data_folder').catch(err => showToast(String(err), true));
  });

  resetSettingsBtn?.addEventListener('click', () => {
    resetSettingsBtn.disabled = true;
    void invoke('chrome_reset_settings')
      .then(payload => {
        renderSettingsPayload(payload);
        showToast('Settings reset to defaults');
      })
      .catch(err => showToast(String(err), true))
      .finally(() => { resetSettingsBtn.disabled = false; });
  });

  resetBrowserDataBtn?.addEventListener('click', () => {
    if (!resetDataArmed) {
      resetDataArmed = true;
      resetBrowserDataBtn.textContent = 'Click again to confirm';
      clearTimeout(resetDataConfirmTimer);
      resetDataConfirmTimer = setTimeout(() => {
        resetDataArmed = false;
        resetBrowserDataBtn.textContent = 'Reset browser data';
      }, 4000);
      return;
    }
    resetDataArmed = false;
    clearTimeout(resetDataConfirmTimer);
    resetBrowserDataBtn.textContent = 'Resetting…';
    resetBrowserDataBtn.disabled = true;
    void invoke('chrome_reset_browser_data')
      .then(res => {
        if (res?.domains) renderSiteDataDomains(res.domains);
        showToast('All browser data cleared');
      })
      .catch(err => showToast(String(err), true))
      .finally(() => {
        resetBrowserDataBtn.textContent = 'Reset browser data';
        resetBrowserDataBtn.disabled = false;
      });
  });

  searchInput?.addEventListener('input', applySearchFilter);

  window.addEventListener('keydown', e => {
    if (e.ctrlKey && !e.metaKey && !e.altKey && e.key === 'Tab') {
      e.preventDefault();
      void invoke('chrome_cycle_tab', { delta: e.shiftKey ? -1 : 1 }).catch(() => {});
    } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      searchInput?.focus();
      searchInput?.select();
    } else if (e.key === 'Escape' && searchInput?.value) {
      e.preventDefault();
      searchInput.value = '';
      applySearchFilter();
    }
  });

  void listen('settings-updated', event => renderSettingsPayload(event.payload));
  void listen('extensions-updated', event => renderExtensionsPayload(event.payload));
  void listen('home-background-updated', () => { void loadHomeBackground(); });
  void listen('site-permissions-updated', event => renderSavedPermissions(event.payload?.rules || []));
  void listen('focus-internal-search', () => {
    searchInput?.focus();
    searchInput?.select();
  });
  openPasswordsPageBtn?.addEventListener('click', () => {
    void invoke('chrome_open_internal_page', { page: 'passwords' }).catch(err =>
      showToast(String(err), true)
    );
  });

  const openAboutPageBtn = document.getElementById('openAboutPageBtn');
  const settingsAboutUpdatePill = document.getElementById('settingsAboutUpdatePill');
  const settingsAboutDesc = document.getElementById('settingsAboutDesc');

  function renderAboutCardUpdater(snap) {
    if (!snap) return;
    const ver = snap.currentVersion || '0.1.4';
    const isReady = snap.status === 'ready';
    const hasUpdate = snap.status === 'available' || isReady;
    if (openAboutPageBtn) {
      openAboutPageBtn.classList.toggle('has-update', hasUpdate);
    }
    if (settingsAboutDesc) {
      if (isReady && snap.latestVersion) {
        settingsAboutDesc.textContent = `Version ${ver} · Update v${snap.latestVersion} downloaded — restart to apply`;
      } else if (snap.status === 'available' && snap.latestVersion) {
        settingsAboutDesc.textContent = `Version ${ver} · Update v${snap.latestVersion} is available`;
      } else {
        settingsAboutDesc.textContent = `Version ${ver} · App info & software updates`;
      }
    }
    if (settingsAboutUpdatePill) {
      settingsAboutUpdatePill.classList.toggle('is-update', hasUpdate);
      if (isReady) {
        settingsAboutUpdatePill.textContent = 'Restart to update';
      } else if (snap.status === 'available') {
        settingsAboutUpdatePill.textContent = snap.latestVersion
          ? `Update v${snap.latestVersion}`
          : 'Update available';
      } else if (snap.status === 'up_to_date') {
        settingsAboutUpdatePill.textContent = 'Up to date';
      } else if (snap.status === 'checking') {
        settingsAboutUpdatePill.textContent = 'Checking…';
      } else if (snap.status === 'downloading') {
        settingsAboutUpdatePill.textContent = 'Downloading…';
      } else if (snap.status === 'verifying') {
        settingsAboutUpdatePill.textContent = 'Preparing…';
      } else {
        settingsAboutUpdatePill.textContent = 'Check for updates';
      }
    }
  }

  openAboutPageBtn?.addEventListener('click', () => {
    void invoke('chrome_open_about_window').catch(err =>
      showToast(String(err), true)
    );
  });
  void listen('updater-state-changed', event => renderAboutCardUpdater(event.payload));
  void invoke('chrome_get_updater_state').then(renderAboutCardUpdater).catch(() => {});

  let detectedBrowsers = [];
  function updateImportBrowserNote() {
    if (!importBrowserNote || !importBrowserSel) return;
    const picked = detectedBrowsers.find(b => b.id === importBrowserSel.value);
    if (picked && picked.note) {
      importBrowserNote.textContent = picked.note;
      importBrowserNote.hidden = false;
    } else {
      importBrowserNote.hidden = true;
    }
  }
  function loadImportableBrowsers() {
    if (!importBrowserSel || !importBrowserBtn) return;
    void invoke('chrome_detect_importable_browsers')
      .then(list => {
        detectedBrowsers = Array.isArray(list) ? list : [];
        importBrowserSel.replaceChildren();
        if (!detectedBrowsers.length) {
          const opt = document.createElement('option');
          opt.value = '';
          opt.textContent = 'No supported browsers found';
          importBrowserSel.appendChild(opt);
          importBrowserBtn.disabled = true;
          return;
        }
        importBrowserBtn.disabled = false;
        for (const b of detectedBrowsers) {
          const opt = document.createElement('option');
          opt.value = b.id;
          opt.textContent = b.needsPermission ? `${b.name} (Permission needed)` : b.name;
          importBrowserSel.appendChild(opt);
        }
        updateImportBrowserNote();
      })
      .catch(() => {});
  }
  importBrowserSel?.addEventListener('change', updateImportBrowserNote);
  importBrowserBtn?.addEventListener('click', () => {
    const browserId = importBrowserSel?.value;
    if (!browserId) return;
    const doBm = Boolean(importBmChk?.checked);
    const doHist = Boolean(importHistChk?.checked);
    if (!doBm && !doHist) {
      showToast('Select Bookmarks or History to import', true);
      return;
    }
    importBrowserBtn.disabled = true;
    importBrowserBtn.textContent = 'Importing…';
    void invoke('chrome_import_browser_data', {
      browserId,
      importBookmarks: doBm,
      importHistory: doHist,
    })
      .then(rep => {
        const msg = `Imported ${rep.bookmarksImported} bookmarks & ${rep.historyImported} history items from ${rep.browserName}`;
        if (rep.warning) {
          if (importBrowserNote) {
            importBrowserNote.textContent = rep.warning;
            importBrowserNote.hidden = false;
          }
          showToast(msg, false);
        } else {
          showToast(msg);
        }
      })
      .catch(err => showToast(String(err), true))
      .finally(() => {
        importBrowserBtn.disabled = false;
        importBrowserBtn.textContent = 'Import';
      });
  });

  refreshFilterListsBtn?.addEventListener('click', () => {
    refreshFilterListsBtn.disabled = true;
    refreshFilterListsBtn.textContent = 'Updating…';
    void invoke('chrome_refresh_filter_lists')
      .then(res => {
        showToast('Filter lists updated');
        if (filterListsStatusDesc && res?.lastUpdatedUnix) {
          filterListsStatusDesc.textContent =
            `Blocks third-party ads, trackers, and cookie banners natively inside WebKit · Updated ${new Date(res.lastUpdatedUnix * 1000).toLocaleDateString()}.`;
        }
      })
      .catch(err => showToast(String(err), true))
      .finally(() => {
        refreshFilterListsBtn.disabled = false;
        refreshFilterListsBtn.textContent = 'Update lists';
      });
  });

  saveCustomFilterRulesBtn?.addEventListener('click', () => {
    const lines = String(customFilterRulesInput?.value || '')
      .split(/\r?\n/)
      .map(l => l.trim())
      .filter(Boolean);
    void invoke('chrome_update_settings', { patch: { filterLists: { customRules: lines } } })
      .then(payload => {
        if (payload) renderSettingsPayload(payload);
        showToast(`Saved ${lines.length} custom rule${lines.length === 1 ? '' : 's'}`);
      })
      .catch(err => showToast(String(err), true));
  });

  void invoke('chrome_get_settings').then(renderSettingsPayload).catch(() => {});
  void loadExtensionsStatus();
  void loadSiteDataDomains();
  void loadDefaultBrowserStatus();
  void loadSavedPermissions();
  void loadHomeBackground();
  void loadImportableBrowsers();
})();
