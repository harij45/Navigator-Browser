(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;

  const toastEl = document.getElementById('extPageToast');
  const searchInput = document.getElementById('extSearchInput');
  const addFileBtn = document.getElementById('extAddFileBtn');
  const checkUpdatesBtn = document.getElementById('extCheckUpdatesBtn');
  const masterSwitch = document.getElementById('extMasterSwitch');
  const runtimeStatusEl = document.getElementById('extRuntimeStatus');
  const storeUrlInput = document.getElementById('extStoreUrlInput');
  const installUrlBtn = document.getElementById('extInstallUrlBtn');
  const openChromeStoreBtn = document.getElementById('extOpenChromeStoreBtn');
  const openFirefoxStoreBtn = document.getElementById('extOpenFirefoxStoreBtn');
  const listHeader = document.getElementById('extListHeader');
  const listCountEl = document.getElementById('extListCount');
  const cardsGrid = document.getElementById('extCardsGrid');
  const emptyState = document.getElementById('extEmptyState');
  const emptyTitle = document.getElementById('extEmptyTitle');
  const emptySub = document.getElementById('extEmptySub');

  const FALLBACK_ICON_SVG =
    '<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M19.439 7.85c-.049.322.059.648.289.878l1.568 1.568c.47.47.706 1.087.706 1.704s-.235 1.233-.706 1.704l-1.611 1.611a.98.98 0 0 1-.837.276c-.47-.07-.802-.48-.968-.925a2.501 2.501 0 1 0-3.214 3.214c.446.166.855.497.925.968a.979.979 0 0 1-.276.837l-1.61 1.61a2.404 2.404 0 0 1-1.705.707 2.402 2.402 0 0 1-1.704-.706l-1.568-1.568a1.026 1.026 0 0 0-.877-.29c-.493.074-.84.504-1.02.968a2.5 2.5 0 1 1-3.237-3.237c.464-.18.894-.527.967-1.02a1.026 1.026 0 0 0-.289-.877l-1.568-1.568A2.402 2.402 0 0 1 1.998 12c0-.617.236-1.234.706-1.704L4.23 8.77c.24-.24.581-.353.917-.303.515.077.877.528 1.073 1.01a2.5 2.5 0 1 0 3.259-3.259c-.482-.196-.933-.558-1.01-1.073-.05-.336.062-.676.303-.917l1.525-1.525A2.402 2.402 0 0 1 12 1.998c.617 0 1.234.236 1.704.706l1.568 1.568c.23.23.556.338.877.29.493-.074.84-.504 1.02-.968a2.5 2.5 0 1 1 3.237 3.237c-.464.18-.894.527-.967 1.02z"></path></svg>';

  const PRIVATE_SVG =
    '<svg width="12.5" height="12.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2 12h20"></path><path d="M5 12l2-7h10l2 7"></path><circle cx="8" cy="16.5" r="2.5"></circle><circle cx="16" cy="16.5" r="2.5"></circle><path d="M10.5 16.5h3"></path></svg>';

  const PIN_SVG =
    '<svg width="12.5" height="12.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="12" y1="17" x2="12" y2="22"></line><path d="M5 17h14v-1.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V6h1a2 2 0 0 0 0-4H8a2 2 0 0 0 0 4h1v4.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24Z"></path></svg>';

  let currentState = {
    enabled: false,
    extensions: [],
    runtime: {},
    menuItems: [],
    diagnostics: {},
    availableUpdates: [],
  };
  let toastTimer = null;
  const openDiagnosticsIds = new Set();
  const openShortcutsIds = new Set();
  const loadedCommandsCache = new Map();

  function showToast(msg, isError = false) {
    if (!toastEl) return;
    clearTimeout(toastTimer);
    toastEl.textContent = msg;
    toastEl.className = `settings-toast-pill ${isError ? 'err' : 'ok'}`;
    toastEl.hidden = false;
    toastTimer = setTimeout(() => {
      toastEl.hidden = true;
    }, isError ? 3600 : 2200);
  }

  function render() {
    const rt = currentState.runtime || {};
    const supported = Boolean(rt.supported);
    const masterEnabled = Boolean(currentState.enabled);
    const allExts = Array.isArray(currentState.extensions) ? currentState.extensions : [];
    const menuMap = new Map();
    for (const item of Array.isArray(currentState.menuItems) ? currentState.menuItems : []) {
      if (item && item.id) menuMap.set(item.id, item);
    }

    if (runtimeStatusEl) {
      if (supported) {
        const loadedCount = Array.isArray(rt.loadedIds) ? rt.loadedIds.length : 0;
        const pinnedCount = allExts.filter(e => e.pinned && e.enabled).length;
        runtimeStatusEl.textContent =
          `WKWebExtension active on macOS ${rt.macosVersion || ''} · ${loadedCount} loaded · ${pinnedCount} pinned to toolbar`;
      } else {
        runtimeStatusEl.textContent =
          `Unavailable on macOS ${rt.macosVersion || 'current OS'} — WKWebExtension requires macOS ${rt.minRequiredVersion || '15.4'}+.`;
      }
    }

    if (masterSwitch) {
      masterSwitch.disabled = !supported;
      masterSwitch.setAttribute('aria-checked', String(supported && masterEnabled));
    }
    if (addFileBtn) addFileBtn.disabled = !supported;
    if (installUrlBtn) installUrlBtn.disabled = !supported;
    if (storeUrlInput) storeUrlInput.disabled = !supported;

    const query = String(searchInput?.value || '').trim().toLowerCase();
    const filtered = query
      ? allExts.filter(ext => {
          const hay = `${ext.name || ''} ${ext.description || ''} ${ext.storeSource || ''} ${ext.storeId || ''}`.toLowerCase();
          return hay.includes(query);
        })
      : allExts;

    const loadedSet = new Set(Array.isArray(rt.loadedIds) ? rt.loadedIds : []);
    const errMap = rt.loadErrors && typeof rt.loadErrors === 'object' ? rt.loadErrors : {};
    const diagMap = currentState.diagnostics && typeof currentState.diagnostics === 'object'
      ? currentState.diagnostics
      : {};
    const updateMap = new Map();
    for (const u of Array.isArray(currentState.availableUpdates) ? currentState.availableUpdates : []) {
      if (u && u.id) updateMap.set(u.id, u);
    }

    if (listHeader && listCountEl) {
      listHeader.hidden = allExts.length === 0;
      const shownLabel = query
        ? `${filtered.length} of ${allExts.length} extension${allExts.length === 1 ? '' : 's'}`
        : `${allExts.length} extension${allExts.length === 1 ? '' : 's'}`;
      listCountEl.textContent = shownLabel;
    }

    cardsGrid.replaceChildren();
    if (filtered.length === 0) {
      emptyState.hidden = false;
      if (allExts.length > 0 && query) {
        emptyTitle.textContent = 'No matching extensions';
        emptySub.textContent = `Nothing matched “${searchInput.value.trim()}”.`;
      } else if (!supported) {
        emptyTitle.textContent = 'WebExtensions require macOS 15.4+';
        emptySub.textContent = 'Apple WKWebExtension is not available on this version of macOS.';
      } else {
        emptyTitle.textContent = 'No extensions installed yet';
        emptySub.textContent =
          'Browse the Chrome Web Store or Firefox Add-ons, paste a store URL above, or load a local .crx, .xpi, .zip, or unpacked folder.';
      }
      return;
    }

    emptyState.hidden = true;

    for (const ext of filtered) {
      const menuMeta = menuMap.get(ext.id);
      const isLoaded = loadedSet.has(ext.id);
      const runtimeErr = errMap[ext.id];
      const normNotes = Array.isArray(ext.normalizedNotes) ? ext.normalizedNotes : [];
      const hasOptions = Boolean(menuMeta?.hasOptionsPage || ext.hasOptionsPage);

      const card = document.createElement('article');
      card.className = `ext-card${ext.enabled && masterEnabled ? '' : ' is-disabled'}`;

      const top = document.createElement('div');
      top.className = 'ext-card-top';

      const iconBox = document.createElement('div');
      iconBox.className = 'ext-card-icon';
      if (typeof menuMeta?.iconDataUrl === 'string' && menuMeta.iconDataUrl.startsWith('data:image/')) {
        const img = document.createElement('img');
        img.src = menuMeta.iconDataUrl;
        img.alt = '';
        img.className = 'ext-card-icon-img';
        iconBox.appendChild(img);
      } else {
        iconBox.innerHTML = FALLBACK_ICON_SVG;
      }

      const info = document.createElement('div');
      info.className = 'ext-card-info';

      const titleRow = document.createElement('div');
      titleRow.className = 'ext-card-title-row';

      const title = document.createElement('div');
      title.className = 'ext-card-name';
      title.textContent = ext.name || 'Extension';

      const ver = document.createElement('span');
      ver.className = 'ext-card-version';
      ver.textContent = ext.version ? `v${ext.version}` : '';

      titleRow.append(title);
      if (ext.version) titleRow.append(ver);

      const badges = document.createElement('div');
      badges.className = 'ext-card-badges';

      const mvPill = document.createElement('span');
      mvPill.className = `settings-cat-pill ${ext.manifestVersion === 3 ? 'cat-fixes' : 'cat-malware'}`;
      mvPill.textContent = `MV${ext.manifestVersion || '?'}`;
      badges.appendChild(mvPill);

      if (ext.storeSource === 'chrome') {
        const srcPill = document.createElement('span');
        srcPill.className = 'settings-cat-pill cat-privacy';
        srcPill.textContent = 'Chrome';
        badges.appendChild(srcPill);
      } else if (ext.storeSource === 'firefox') {
        const srcPill = document.createElement('span');
        srcPill.className = 'settings-cat-pill cat-annoyances';
        srcPill.textContent = 'Firefox';
        badges.appendChild(srcPill);
      }

      if (ext.hasDnr) {
        const dnrPill = document.createElement('span');
        dnrPill.className = 'settings-cat-pill cat-ads';
        dnrPill.textContent = 'DNR';
        badges.appendChild(dnrPill);
      }

      if (ext.pinned) {
        const pinPill = document.createElement('span');
        pinPill.className = 'settings-cat-pill cat-fixes';
        pinPill.textContent = 'Pinned';
        badges.appendChild(pinPill);
      }

      if (ext.allowedInPrivate) {
        const privPill = document.createElement('span');
        privPill.className = 'settings-cat-pill cat-privacy';
        privPill.textContent = 'Private windows';
        badges.appendChild(privPill);
      }

      const desc = document.createElement('div');
      desc.className = 'ext-card-desc';
      desc.textContent = ext.description || 'No description provided.';

      const statusLine = document.createElement('div');
      statusLine.className = 'ext-card-status';
      if (isLoaded && runtimeErr) {
        statusLine.classList.add('is-warn');
        statusLine.textContent = `Loaded (notice): ${runtimeErr}`;
      } else if (runtimeErr) {
        statusLine.classList.add('is-error');
        statusLine.textContent = `Load error: ${runtimeErr}`;
      } else if (ext.warning) {
        statusLine.classList.add('is-warn');
        statusLine.textContent = ext.warning;
      } else if (isLoaded) {
        statusLine.classList.add('is-ok');
        statusLine.textContent =
          normNotes.length > 0
            ? `Active · ${normNotes.length} compatibility fix${normNotes.length === 1 ? '' : 'es'} applied`
            : 'Active in WKWebExtensionController';
      } else {
        statusLine.textContent = ext.enabled
          ? (masterEnabled ? 'Waiting to load…' : 'Paused (WebExtensions master switch is off)')
          : 'Disabled';
      }

      info.append(titleRow, badges, desc, statusLine);

      const toggleSw = document.createElement('button');
      toggleSw.type = 'button';
      toggleSw.className = 'settings-switch-btn';
      toggleSw.setAttribute('role', 'switch');
      toggleSw.setAttribute('aria-checked', String(Boolean(ext.enabled)));
      toggleSw.setAttribute('aria-label', `Toggle ${ext.name || 'extension'}`);
      toggleSw.disabled = !supported;
      toggleSw.addEventListener('click', () => {
        const next = toggleSw.getAttribute('aria-checked') !== 'true';
        toggleSw.setAttribute('aria-checked', String(next));
        toggleSw.disabled = true;
        void invoke('chrome_toggle_web_extension', { id: ext.id, enabled: next })
          .then(res => {
            if (res?.extensionsState) {
              currentState = res.extensionsState;
              render();
            } else {
              void loadState();
            }
            showToast(next ? `Enabled ${ext.name}` : `Disabled ${ext.name}`);
          })
          .catch(err => {
            showToast(String(err), true);
            void loadState();
          });
      });

      top.append(iconBox, info, toggleSw);

      const footer = document.createElement('div');
      footer.className = 'ext-card-footer';

      const leftActions = document.createElement('div');
      leftActions.className = 'ext-card-actions';

      const pinBtn = document.createElement('button');
      pinBtn.type = 'button';
      pinBtn.className = `dl-win-btn ext-pin-btn${ext.pinned ? ' is-pinned' : ''}`;
      pinBtn.innerHTML = `${PIN_SVG}<span>${ext.pinned ? 'Unpin' : 'Pin to toolbar'}</span>`;
      pinBtn.disabled = !supported;
      pinBtn.addEventListener('click', () => {
        const nextPinned = !ext.pinned;
        pinBtn.disabled = true;
        void invoke('chrome_pin_web_extension', { id: ext.id, pinned: nextPinned })
          .then(res => {
            if (res?.extensionsState) {
              currentState = res.extensionsState;
              render();
            } else {
              void loadState();
            }
            showToast(nextPinned ? `Pinned ${ext.name} to toolbar` : `Unpinned ${ext.name}`);
          })
          .catch(err => {
            showToast(String(err), true);
            pinBtn.disabled = false;
          });
      });
      leftActions.appendChild(pinBtn);

      const privateToggle = document.createElement('div');
      privateToggle.className = 'ext-private-toggle';
      const privateLbl = document.createElement('span');
      privateLbl.className = 'ext-private-label';
      privateLbl.textContent = 'Private windows';
      const privateSw = document.createElement('button');
      privateSw.type = 'button';
      privateSw.className = 'settings-switch-btn';
      privateSw.setAttribute('role', 'switch');
      privateSw.setAttribute('aria-checked', String(Boolean(ext.allowedInPrivate)));
      privateSw.setAttribute('aria-label', `Allow ${ext.name || 'extension'} in private windows`);
      privateSw.title = ext.allowedInPrivate
        ? 'Stop running this extension in private windows'
        : 'Allow this extension to run in private windows';
      privateSw.disabled = !supported;
      privateSw.addEventListener('click', () => {
        const next = privateSw.getAttribute('aria-checked') !== 'true';
        privateSw.setAttribute('aria-checked', String(next));
        privateSw.disabled = true;
        void invoke('chrome_set_extension_private_access', { id: ext.id, allowed: next })
          .then(() => {
            showToast(next ? `Allowed ${ext.name} in private windows` : `Blocked ${ext.name} in private windows`);
            void loadState();
          })
          .catch(err => {
            showToast(String(err), true);
            privateSw.setAttribute('aria-checked', String(!next));
            privateSw.disabled = false;
          });
      });
      privateToggle.append(privateLbl, privateSw);
      leftActions.appendChild(privateToggle);

      if (isLoaded && ext.enabled && masterEnabled) {
        const reloadBtn = document.createElement('button');
        reloadBtn.type = 'button';
        reloadBtn.className = 'dl-win-btn';
        reloadBtn.textContent = 'Reload';
        reloadBtn.title = 'Restart this extension to reclaim its memory';
        reloadBtn.addEventListener('click', () => {
          reloadBtn.disabled = true;
          void invoke('chrome_reload_web_extension', { id: ext.id })
            .then(() => {
              showToast(`Reloaded ${ext.name || 'extension'}`);
              void loadState();
            })
            .catch(err => {
              showToast(String(err), true);
              reloadBtn.disabled = false;
            });
        });
        leftActions.appendChild(reloadBtn);

        const openBtn = document.createElement('button');
        openBtn.type = 'button';
        openBtn.className = 'dl-win-btn';
        openBtn.textContent = menuMeta?.hasPopup ? 'Open Popup' : 'Run Action';
        openBtn.addEventListener('click', () => {
          void invoke('chrome_open_extension_popup', { id: ext.id }).catch(err =>
            showToast(String(err), true)
          );
        });
        leftActions.appendChild(openBtn);
      }

      if (hasOptions && isLoaded) {
        const optsBtn = document.createElement('button');
        optsBtn.type = 'button';
        optsBtn.className = 'dl-win-btn';
        optsBtn.textContent = 'Options';
        optsBtn.addEventListener('click', () => {
          void invoke('chrome_open_extension_options', { id: ext.id }).catch(err =>
            showToast(String(err), true)
          );
        });
        leftActions.appendChild(optsBtn);
      }

      const diagEntries = Array.isArray(diagMap[ext.id]) ? diagMap[ext.id] : [];
      if (diagEntries.length > 0) {
        const diagBtn = document.createElement('button');
        diagBtn.type = 'button';
        diagBtn.className = `dl-win-btn ext-diag-toggle-btn${openDiagnosticsIds.has(ext.id) ? ' is-open' : ''}`;
        diagBtn.textContent = `Diagnostics (${diagEntries.length})`;
        diagBtn.addEventListener('click', () => {
          if (openDiagnosticsIds.has(ext.id)) {
            openDiagnosticsIds.delete(ext.id);
          } else {
            openDiagnosticsIds.add(ext.id);
          }
          render();
        });
        leftActions.appendChild(diagBtn);
      }

      const removeBtn = document.createElement('button');
      removeBtn.type = 'button';
      removeBtn.className = 'dl-win-btn danger';
      removeBtn.textContent = 'Remove';
      removeBtn.addEventListener('click', () => {
        removeBtn.disabled = true;
        void invoke('chrome_remove_web_extension', { id: ext.id })
          .then(res => {
            if (res?.extensionsState) {
              currentState = res.extensionsState;
              render();
            } else {
              void loadState();
            }
            showToast(`Removed ${ext.name || 'extension'}`);
          })
          .catch(err => {
            showToast(String(err), true);
            removeBtn.disabled = false;
          });
      });

      const availUpd = updateMap.get(ext.id);
      if (availUpd) {
        const updBtn = document.createElement('button');
        updBtn.type = 'button';
        updBtn.className = 'dl-win-btn primary';
        updBtn.textContent = `Update to v${availUpd.latestVersion}`;
        updBtn.addEventListener('click', () => {
          updBtn.disabled = true;
          updBtn.textContent = 'Updating…';
          void invoke('chrome_update_web_extension', { id: ext.id })
            .then(() => {
              showToast(`Updated ${ext.name || 'extension'} to v${availUpd.latestVersion}`);
              void loadState();
            })
            .catch(err => {
              showToast(String(err), true);
              updBtn.disabled = false;
              updBtn.textContent = `Update to v${availUpd.latestVersion}`;
            });
        });
        leftActions.appendChild(updBtn);
      }

      if (isLoaded) {
        const scBtn = document.createElement('button');
        scBtn.type = 'button';
        scBtn.className = 'dl-win-btn';
        scBtn.textContent = 'Shortcuts';
        scBtn.addEventListener('click', () => {
          if (openShortcutsIds.has(ext.id)) {
            openShortcutsIds.delete(ext.id);
            render();
          } else {
            openShortcutsIds.add(ext.id);
            void invoke('chrome_get_extension_commands', { id: ext.id })
              .then(cmds => {
                loadedCommandsCache.set(ext.id, Array.isArray(cmds) ? cmds : []);
                render();
              })
              .catch(() => {
                loadedCommandsCache.set(ext.id, []);
                render();
              });
          }
        });
        leftActions.appendChild(scBtn);
      }

      // Per-site host access control
      const hostSel = document.createElement('select');
      hostSel.className = 'settings-select';
      hostSel.style.cssText = 'height:26px;font-size:11.5px;padding:0 6px;';
      hostSel.setAttribute('aria-label', `Site access for ${ext.name || 'extension'}`);
      for (const [val, lbl] of [
        ['all_sites', 'On all sites'],
        ['on_click', 'On click'],
        ['specific_sites', 'On specific sites'],
      ]) {
        const opt = document.createElement('option');
        opt.value = val;
        opt.textContent = lbl;
        if ((ext.hostAccessMode || 'all_sites') === val) opt.selected = true;
        hostSel.appendChild(opt);
      }
      hostSel.addEventListener('change', () => {
        const mode = hostSel.value;
        let hosts = Array.isArray(ext.allowedHosts) ? ext.allowedHosts : [];
        if (mode === 'specific_sites' && hosts.length === 0) {
          const entered = window.prompt('Enter allowed hostnames (comma-separated, e.g. github.com, docs.rs):', '');
          if (entered === null) {
            hostSel.value = ext.hostAccessMode || 'all_sites';
            return;
          }
          hosts = entered.split(',').map(s => s.trim()).filter(Boolean);
        }
        void invoke('chrome_set_extension_host_access', {
          id: ext.id,
          hostAccessMode: mode,
          allowedHosts: hosts,
        })
          .then(() => {
            showToast('Site access updated');
            void loadState();
          })
          .catch(err => showToast(String(err), true));
      });
      leftActions.appendChild(hostSel);

      footer.append(leftActions, removeBtn);
      card.append(top, footer);

      if (openShortcutsIds.has(ext.id)) {
        const scPanel = document.createElement('div');
        scPanel.className = 'ext-diag-panel';
        const cmds = loadedCommandsCache.get(ext.id) || [];
        if (cmds.length === 0) {
          const empty = document.createElement('div');
          empty.className = 'ext-card-status';
          empty.textContent = 'No keyboard shortcuts declared by this extension.';
          scPanel.appendChild(empty);
        } else {
          for (const cmd of cmds) {
            const row = document.createElement('div');
            row.style.cssText = 'display:flex;align-items:center;justify-content:space-between;gap:8px;padding:4px 0;';
            const lbl = document.createElement('span');
            lbl.style.fontSize = '12px';
            lbl.textContent = cmd.description || cmd.identifier;
            const input = document.createElement('button');
            input.type = 'button';
            input.className = 'dl-win-btn';
            input.textContent = cmd.shortcut || 'Not set';
            input.title = 'Click and press a new key combination (Esc to clear)';
            input.addEventListener('click', () => {
              input.textContent = 'Press keys…';
              const onKey = ev => {
                ev.preventDefault();
                ev.stopPropagation();
                window.removeEventListener('keydown', onKey, true);
                if (ev.key === 'Escape') {
                  void invoke('chrome_set_extension_command_shortcut', {
                    id: ext.id,
                    commandId: cmd.identifier,
                    shortcut: '',
                  }).then(() => {
                    cmd.shortcut = '';
                    showToast('Shortcut cleared');
                    render();
                  }).catch(err => showToast(String(err), true));
                  return;
                }
                const parts = [];
                if (ev.ctrlKey) parts.push('Ctrl');
                if (ev.altKey) parts.push('Option');
                if (ev.shiftKey) parts.push('Shift');
                if (ev.metaKey) parts.push('Cmd');
                const k = String(ev.key || '');
                if (['Control', 'Alt', 'Shift', 'Meta'].includes(k) || !k) {
                  render();
                  return;
                }
                parts.push(k.toUpperCase());
                const spec = parts.join('+');
                void invoke('chrome_set_extension_command_shortcut', {
                  id: ext.id,
                  commandId: cmd.identifier,
                  shortcut: spec,
                }).then(() => {
                  cmd.shortcut = spec;
                  showToast(`Shortcut set to ${spec}`);
                  render();
                }).catch(err => showToast(String(err), true));
              };
              window.addEventListener('keydown', onKey, true);
            });
            row.append(lbl, input);
            scPanel.appendChild(row);
          }
        }
        card.appendChild(scPanel);
      }

      if (diagEntries.length > 0 && openDiagnosticsIds.has(ext.id)) {
        const panel = document.createElement('div');
        panel.className = 'ext-diag-panel';

        const panelHead = document.createElement('div');
        panelHead.className = 'ext-diag-head';
        const panelTitle = document.createElement('span');
        panelTitle.textContent = `Runtime Diagnostics (${diagEntries.length})`;
        const clearBtn = document.createElement('button');
        clearBtn.type = 'button';
        clearBtn.className = 'ext-diag-clear-btn';
        clearBtn.textContent = 'Clear';
        clearBtn.addEventListener('click', () => {
          void invoke('chrome_clear_extension_diagnostics', { id: ext.id })
            .then(() => {
              openDiagnosticsIds.delete(ext.id);
              void loadState();
            })
            .catch(err => showToast(String(err), true));
        });
        panelHead.append(panelTitle, clearBtn);

        const logList = document.createElement('div');
        logList.className = 'ext-diag-list';
        for (const item of diagEntries.slice().reverse()) {
          const row = document.createElement('div');
          row.className = `ext-diag-row level-${item.level || 'error'}`;
          const ts = item.timestampMs ? new Date(item.timestampMs).toLocaleTimeString() : '';
          const meta = document.createElement('span');
          meta.className = 'ext-diag-meta';
          meta.textContent = `${ts} · ${item.source || 'runtime'}`;
          const msg = document.createElement('div');
          msg.className = 'ext-diag-msg';
          msg.textContent = item.message || '';
          row.append(meta, msg);
          logList.appendChild(row);
        }

        panel.append(panelHead, logList);
        card.appendChild(panel);
      }

      cardsGrid.appendChild(card);
    }
  }

  async function loadState() {
    try {
      const payload = await invoke('chrome_get_web_extensions_status');
      if (payload) {
        currentState = payload;
        render();
      }
    } catch (err) {
      console.error(err);
    }
  }

  masterSwitch?.addEventListener('click', () => {
    const next = masterSwitch.getAttribute('aria-checked') !== 'true';
    masterSwitch.setAttribute('aria-checked', String(next));
    masterSwitch.disabled = true;
    void invoke('chrome_set_web_extensions_enabled', { enabled: next })
      .then(res => {
        if (res?.extensionsState) {
          currentState = res.extensionsState;
          render();
        } else {
          void loadState();
        }
        showToast(next ? 'WebExtensions enabled' : 'WebExtensions paused');
      })
      .catch(err => {
        showToast(String(err), true);
        void loadState();
      });
  });

  checkUpdatesBtn?.addEventListener('click', () => {
    checkUpdatesBtn.disabled = true;
    checkUpdatesBtn.textContent = 'Checking…';
    void invoke('chrome_check_extension_updates')
      .then(res => {
        const count = Array.isArray(res?.updates) ? res.updates.length : 0;
        showToast(count > 0 ? `${count} update${count === 1 ? '' : 's'} available` : 'All extensions are up to date');
        void loadState();
      })
      .catch(err => showToast(String(err), true))
      .finally(() => {
        checkUpdatesBtn.disabled = false;
        checkUpdatesBtn.textContent = 'Check Updates';
      });
  });

  addFileBtn?.addEventListener('click', () => {
    addFileBtn.disabled = true;
    void invoke('chrome_install_web_extension')
      .then(res => {
        if (res?.picked) {
          const nm = res.extension?.name || 'Extension';
          showToast(res.extension?.warning ? `${nm} added (check note)` : `Added ${nm}`);
          void loadState();
        }
      })
      .catch(err => showToast(String(err), true))
      .finally(() => {
        addFileBtn.disabled = !currentState.runtime?.supported;
      });
  });

  installUrlBtn?.addEventListener('click', () => {
    const rawUrl = String(storeUrlInput?.value || '').trim();
    if (!rawUrl) {
      showToast('Paste a Chrome Web Store or Firefox Add-ons URL, or extension ID', true);
      storeUrlInput?.focus();
      return;
    }
    installUrlBtn.disabled = true;
    const prev = installUrlBtn.textContent;
    installUrlBtn.textContent = 'Installing…';
    void invoke('chrome_install_web_extension_url', { url: rawUrl })
      .then(res => {
        if (storeUrlInput) storeUrlInput.value = '';
        const nm = res?.extension?.name || 'Extension';
        showToast(res?.extension?.warning ? `${nm} installed (check note)` : `Installed ${nm}`);
        void loadState();
      })
      .catch(err => showToast(String(err), true))
      .finally(() => {
        installUrlBtn.disabled = !currentState.runtime?.supported;
        installUrlBtn.textContent = prev;
      });
  });

  storeUrlInput?.addEventListener('keydown', e => {
    if (e.key === 'Enter') {
      e.preventDefault();
      installUrlBtn?.click();
    }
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

  searchInput?.addEventListener('input', () => render());

  void listen('extensions-updated', event => {
    if (event?.payload) {
      currentState = event.payload;
      render();
    }
  });

  void listen('menu-extensions', event => {
    if (Array.isArray(event?.payload?.extensions)) {
      currentState.menuItems = event.payload.extensions;
      render();
    }
  });

  void loadState();
})();
