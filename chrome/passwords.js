(() => {
  const { invoke } = window.__TAURI__.core;

  const searchInput = document.getElementById('pwSearchInput');
  const toggleAddBtn = document.getElementById('toggleAddPwBtn');
  const importCsvBtn = document.getElementById('importCsvBtn');
  const exportCsvBtn = document.getElementById('exportCsvBtn');
  const lockPwBtn = document.getElementById('lockPwBtn');
  const toggleAddAfBtn = document.getElementById('toggleAddAfBtn');
  const afForm = document.getElementById('afForm');
  const afCancelBtn = document.getElementById('afCancelBtn');
  const afList = document.getElementById('afList');
  const formEl = document.getElementById('pwForm');
  const formTitleEl = document.getElementById('pwFormTitle');
  const hostInput = document.getElementById('pwHostInput');
  const userInput = document.getElementById('pwUserInput');
  const passInput = document.getElementById('pwPassInput');
  const genBtn = document.getElementById('pwGenBtn');
  const cancelBtn = document.getElementById('pwCancelBtn');
  const cardEl = document.getElementById('pwCard');
  const listEl = document.getElementById('pwList');
  const emptyEl = document.getElementById('pwEmpty');
  const emptyTitleEl = document.getElementById('pwEmptyTitle');
  const emptySubEl = document.getElementById('pwEmptySub');
  const toastEl = document.getElementById('pwToast');

  let allCreds = [];
  let revealedMap = new Map();
  let editingOrig = null;
  let toastTimer = null;

  function showToast(msg) {
    if (!toastEl) return;
    toastEl.textContent = msg;
    toastEl.hidden = false;
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { toastEl.hidden = true; }, 2000);
  }

  function credKey(host, username) {
    return `${host}\0${username}`;
  }

  function generateStrongPassword(len = 20) {
    const upper = 'ABCDEFGHJKLMNPQRSTUVWXYZ';
    const lower = 'abcdefghijkmnopqrstuvwxyz';
    const digits = '23456789';
    const symbols = '!@#$%^&*-_=+?';
    const all = upper + lower + digits + symbols;
    const bytes = new Uint32Array(len);
    crypto.getRandomValues(bytes);
    const chars = [
      upper[bytes[0] % upper.length],
      lower[bytes[1] % lower.length],
      digits[bytes[2] % digits.length],
      symbols[bytes[3] % symbols.length],
    ];
    for (let i = 4; i < len; i++) {
      chars.push(all[bytes[i] % all.length]);
    }
    for (let i = chars.length - 1; i > 0; i--) {
      const j = bytes[i] % (i + 1);
      [chars[i], chars[j]] = [chars[j], chars[i]];
    }
    return chars.join('');
  }

  function openForm(entry) {
    if (!formEl) return;
    formEl.hidden = false;
    if (entry) {
      editingOrig = { host: entry.host, username: entry.username };
      if (formTitleEl) formTitleEl.textContent = 'Edit password';
      if (hostInput) hostInput.value = entry.host;
      if (userInput) userInput.value = entry.username;
      if (passInput) {
        passInput.value = '';
        passInput.type = 'password';
      }
      invoke('chrome_reveal_credential', { host: entry.host, username: entry.username })
        .then(pw => {
          if (passInput && typeof pw === 'string') passInput.value = pw;
        })
        .catch(() => {});
    } else {
      editingOrig = null;
      if (formTitleEl) formTitleEl.textContent = 'Add password';
      if (hostInput) hostInput.value = '';
      if (userInput) userInput.value = '';
      if (passInput) {
        passInput.value = '';
        passInput.type = 'password';
      }
    }
    hostInput?.focus();
  }

  function closeForm() {
    if (formEl) formEl.hidden = true;
    editingOrig = null;
    if (passInput) {
      passInput.value = '';
      passInput.type = 'password';
    }
  }

  function copyText(text, label) {
    navigator.clipboard?.writeText(text)
      .then(() => showToast(`${label} copied`))
      .catch(() => showToast('Copy failed'));
  }

  function render() {
    if (!listEl || !cardEl || !emptyEl) return;
    const q = String(searchInput?.value || '').trim().toLowerCase();
    const filtered = q
      ? allCreds.filter(c =>
        String(c.host || '').toLowerCase().includes(q)
        || String(c.username || '').toLowerCase().includes(q))
      : allCreds;

    if (!filtered.length) {
      cardEl.hidden = true;
      emptyEl.hidden = false;
      if (q) {
        if (emptyTitleEl) emptyTitleEl.textContent = `No matches for “${searchInput.value.trim()}”`;
        if (emptySubEl) emptySubEl.textContent = 'Try a different website or username.';
      } else {
        if (emptyTitleEl) emptyTitleEl.textContent = 'No saved passwords yet';
        if (emptySubEl) emptySubEl.textContent = 'Passwords you save when signing into websites are stored securely in macOS Keychain and appear here.';
      }
      return;
    }

    emptyEl.hidden = true;
    cardEl.hidden = false;
    listEl.innerHTML = '';

    for (const c of filtered) {
      const key = credKey(c.host, c.username);
      const revealedPw = revealedMap.get(key);

      const row = document.createElement('div');
      row.className = 'settings-row';

      const copy = document.createElement('div');
      copy.className = 'settings-row-copy';

      const title = document.createElement('div');
      title.className = 'settings-row-title';
      title.textContent = c.host;

      const desc = document.createElement('div');
      desc.className = 'settings-row-desc';
      desc.style.fontFamily = revealedPw ? 'ui-monospace, SFMono-Regular, Menlo, monospace' : '';
      desc.textContent = revealedPw ? `${c.username} · ${revealedPw}` : `${c.username} · ••••••••••••`;

      copy.appendChild(title);
      copy.appendChild(desc);

      const actions = document.createElement('div');
      actions.className = 'settings-row-actions';

      const revealBtn = document.createElement('button');
      revealBtn.type = 'button';
      revealBtn.className = 'dl-win-btn';
      revealBtn.textContent = revealedPw ? 'Hide' : 'Reveal';
      revealBtn.addEventListener('click', () => {
        if (revealedMap.has(key)) {
          revealedMap.delete(key);
          render();
        } else {
          invoke('chrome_reveal_credential', { host: c.host, username: c.username })
            .then(pw => {
              revealedMap.set(key, String(pw || ''));
              render();
            })
            .catch(err => showToast(String(err || 'Could not reveal password')));
        }
      });

      const copyUserBtn = document.createElement('button');
      copyUserBtn.type = 'button';
      copyUserBtn.className = 'dl-win-btn';
      copyUserBtn.textContent = 'Copy user';
      copyUserBtn.addEventListener('click', () => copyText(c.username, 'Username'));

      const copyPwBtn = document.createElement('button');
      copyPwBtn.type = 'button';
      copyPwBtn.className = 'dl-win-btn';
      copyPwBtn.textContent = 'Copy password';
      copyPwBtn.addEventListener('click', () => {
        invoke('chrome_copy_credential_password', { host: c.host, username: c.username })
          .then(res => {
            const secs = Number(res?.clearAfterSecs || 45);
            showToast(`Password copied (clears in ${secs}s)`);
          })
          .catch(err => showToast(String(err || 'Could not copy password')));
      });

      const editBtn = document.createElement('button');
      editBtn.type = 'button';
      editBtn.className = 'dl-win-btn';
      editBtn.textContent = 'Edit';
      editBtn.addEventListener('click', () => openForm(c));

      const delBtn = document.createElement('button');
      delBtn.type = 'button';
      delBtn.className = 'dl-win-btn danger';
      delBtn.textContent = 'Delete';
      delBtn.addEventListener('click', () => {
        invoke('chrome_delete_saved_credential', { host: c.host, username: c.username })
          .then(() => {
            revealedMap.delete(key);
            showToast('Deleted');
            loadCredentials();
          })
          .catch(err => showToast(String(err || 'Delete failed')));
      });

      actions.appendChild(revealBtn);
      actions.appendChild(copyUserBtn);
      actions.appendChild(copyPwBtn);
      actions.appendChild(editBtn);
      actions.appendChild(delBtn);

      row.appendChild(copy);
      row.appendChild(actions);
      listEl.appendChild(row);
    }
  }

  function loadCredentials() {
    invoke('chrome_list_all_credentials')
      .then(items => {
        allCreds = Array.isArray(items) ? items : [];
        render();
      })
      .catch(() => {
        allCreds = [];
        render();
      });
  }

  toggleAddBtn?.addEventListener('click', () => {
    if (formEl && !formEl.hidden && !editingOrig) closeForm();
    else openForm(null);
  });
  cancelBtn?.addEventListener('click', closeForm);
  genBtn?.addEventListener('click', () => {
    if (!passInput) return;
    passInput.value = generateStrongPassword(20);
    passInput.type = 'text';
    passInput.focus();
    passInput.select();
  });
  searchInput?.addEventListener('input', render);

  formEl?.addEventListener('submit', (e) => {
    e.preventDefault();
    const host = String(hostInput?.value || '').trim().replace(/^https?:\/\//i, '').split('/')[0];
    const username = String(userInput?.value || '').trim();
    const password = String(passInput?.value || '');
    if (!host || !username || !password) return;

    const promise = editingOrig
      ? invoke('chrome_update_credential', {
        oldHost: editingOrig.host,
        oldUsername: editingOrig.username,
        host,
        username,
        password,
      })
      : invoke('chrome_save_credential', { host, username, password });

    promise
      .then(() => {
        if (editingOrig) revealedMap.delete(credKey(editingOrig.host, editingOrig.username));
        revealedMap.delete(credKey(host, username));
        closeForm();
        showToast(editingOrig ? 'Password updated' : 'Password saved');
        loadCredentials();
      })
      .catch(err => showToast(String(err || 'Could not save password')));
  });

  importCsvBtn?.addEventListener('click', () => {
    invoke('chrome_import_credentials_csv')
      .then(res => {
        if (res?.canceled) return;
        showToast(`Imported ${res?.imported || 0} passwords (${res?.skipped || 0} skipped)`);
        loadCredentials();
      })
      .catch(err => showToast(String(err || 'Import failed')));
  });

  exportCsvBtn?.addEventListener('click', () => {
    if (!window.confirm('Export all saved passwords to an unencrypted CSV file? Keep this file secure and delete it after importing elsewhere.')) {
      return;
    }
    invoke('chrome_export_credentials_csv')
      .then(res => {
        if (res?.canceled) return;
        showToast(`Exported ${res?.exported || 0} passwords`);
      })
      .catch(err => showToast(String(err || 'Export failed')));
  });

  lockPwBtn?.addEventListener('click', () => {
    revealedMap.clear();
    render();
    invoke('chrome_lock_passwords')
      .then(() => showToast('Passwords locked'))
      .catch(() => {});
  });

  function loadAutofillProfiles() {
    if (!afList) return;
    invoke('chrome_get_autofill_profiles')
      .then(items => {
        const list = Array.isArray(items) ? items : [];
        afList.replaceChildren();
        if (!list.length) {
          const empty = document.createElement('div');
          empty.className = 'settings-session-empty';
          empty.textContent = 'No contact profiles saved yet.';
          afList.appendChild(empty);
          return;
        }
        for (const p of list) {
          const row = document.createElement('div');
          row.className = 'settings-row';
          const copy = document.createElement('div');
          copy.className = 'settings-row-copy';
          const title = document.createElement('div');
          title.className = 'settings-row-title';
          title.textContent = p.label || p.fullName || p.email || 'Profile';
          const desc = document.createElement('div');
          desc.className = 'settings-row-desc';
          desc.textContent = [p.fullName, p.email, p.phone, [p.street, p.city, p.postalCode].filter(Boolean).join(', ')].filter(Boolean).join(' · ') || 'Empty profile';
          copy.append(title, desc);
          const actions = document.createElement('div');
          actions.className = 'settings-row-actions';
          const delBtn = document.createElement('button');
          delBtn.type = 'button';
          delBtn.className = 'dl-win-btn danger';
          delBtn.textContent = 'Delete';
          delBtn.addEventListener('click', () => {
            invoke('chrome_delete_autofill_profile', { id: p.id })
              .then(() => { showToast('Profile deleted'); loadAutofillProfiles(); })
              .catch(() => {});
          });
          actions.appendChild(delBtn);
          row.append(copy, actions);
          afList.appendChild(row);
        }
      })
      .catch(() => {});
  }

  toggleAddAfBtn?.addEventListener('click', () => {
    if (afForm) afForm.hidden = !afForm.hidden;
  });
  afCancelBtn?.addEventListener('click', () => {
    if (afForm) afForm.hidden = true;
  });
  afForm?.addEventListener('submit', (e) => {
    e.preventDefault();
    const profile = {
      id: '',
      label: document.getElementById('afLabelInput')?.value || '',
      fullName: document.getElementById('afNameInput')?.value || '',
      email: document.getElementById('afEmailInput')?.value || '',
      phone: document.getElementById('afPhoneInput')?.value || '',
      street: document.getElementById('afStreetInput')?.value || '',
      city: document.getElementById('afCityInput')?.value || '',
      state: document.getElementById('afStateInput')?.value || '',
      postalCode: document.getElementById('afPostalInput')?.value || '',
      country: document.getElementById('afCountryInput')?.value || '',
    };
    invoke('chrome_save_autofill_profile', { profile })
      .then(() => {
        afForm.reset();
        afForm.hidden = true;
        showToast('Profile saved');
        loadAutofillProfiles();
      })
      .catch(err => showToast(String(err || 'Could not save profile')));
  });

  loadCredentials();
  loadAutofillProfiles();
})();
