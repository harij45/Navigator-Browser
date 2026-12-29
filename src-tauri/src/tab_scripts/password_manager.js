  // ── macOS Keychain Password Manager & Autofill (Shadow DOM, Trusted Types Safe) ──
  function installPasswordManager() {
    if (location.protocol !== 'https:' && location.protocol !== 'http:') return;
    const host = String(location.hostname || '').trim().toLowerCase();
    if (!host) return;

    const nativeInputValueSetter = (() => {
      try {
        return Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set || null;
      } catch {
        return null;
      }
    })();

    function setInputValueCompat(input, val) {
      if (!input) return;
      try {
        if (nativeInputValueSetter) {
          nativeInputValueSetter.call(input, val);
        } else {
          input.value = val;
        }
        input.dispatchEvent(new Event('input', { bubbles: true, composed: true }));
        input.dispatchEvent(new Event('change', { bubbles: true, composed: true }));
      } catch {}
    }

    function isVisibleInput(el) {
      if (!el || el.disabled || el.readOnly || el.type === 'hidden') return false;
      try {
        const rect = el.getBoundingClientRect();
        if (rect.width < 12 || rect.height < 12) return false;
        const cs = getComputedStyle(el);
        return cs.display !== 'none' && cs.visibility !== 'hidden' && cs.opacity !== '0';
      } catch {
        return false;
      }
    }

    function isUsernameCandidate(el) {
      if (!(el instanceof HTMLInputElement)) return false;
      const t = (el.type || 'text').toLowerCase();
      if (!['text', 'email', 'tel'].includes(t)) return false;
      if (!isVisibleInput(el)) return false;
      const hint = `${el.autocomplete || ''} ${el.name || ''} ${el.id || ''} ${el.placeholder || ''}`.toLowerCase();
      if (/search|otp|code|captcha|phone|zip|postal|city|country|first|last|coupon|promo/.test(hint)) {
        return false;
      }
      return true;
    }

    function findUsernameForPassword(pwInput) {
      const scope = pwInput.form || pwInput.closest('section, main, article, div') || document;
      const inputs = [...scope.querySelectorAll('input')];
      const pwIdx = inputs.indexOf(pwInput);
      const searchList = pwIdx > 0 ? inputs.slice(0, pwIdx).reverse() : inputs;
      for (const inp of searchList) {
        if (isUsernameCandidate(inp)) return inp;
      }
      if (scope !== document) {
        const allInputs = [...document.querySelectorAll('input')];
        const idx = allInputs.indexOf(pwInput);
        if (idx > 0) {
          for (let i = idx - 1; i >= Math.max(0, idx - 8); i--) {
            if (isUsernameCandidate(allInputs[i])) return allInputs[i];
          }
        }
      }
      return null;
    }

    function isExplicitLoginUsername(el) {
      if (!isUsernameCandidate(el)) return false;
      const t = (el.type || 'text').toLowerCase();
      const ac = (el.autocomplete || '').toLowerCase();
      if (ac.includes('username') || ac.includes('email')) return true;
      if (t === 'email') return true;
      const hint = `${el.name || ''} ${el.id || ''} ${el.placeholder || ''}`.toLowerCase();
      return /\b(user|username|userid|login|email|e-mail|account|identifier|signin)\b/.test(hint);
    }

    const PENDING_USER_KEY = '__wb_pw_last_user_v1';
    const PENDING_SAVE_KEY = '__wb_pw_pending_save_v1';

    function rememberTypedUsername(val) {
      const clean = String(val || '').trim();
      if (!clean || clean.length > 256) return;
      try {
        sessionStorage.setItem(PENDING_USER_KEY, JSON.stringify({ u: clean, ts: Date.now() }));
      } catch {}
    }

    function recallTypedUsername() {
      try {
        const raw = sessionStorage.getItem(PENDING_USER_KEY);
        if (!raw) return '';
        const parsed = JSON.parse(raw);
        if (parsed && typeof parsed.u === 'string' && Date.now() - Number(parsed.ts || 0) < 300000) {
          return parsed.u;
        }
      } catch {}
      return '';
    }

    function stashPendingSave(username, password) {
      if (!password) return;
      try {
        sessionStorage.setItem(
          PENDING_SAVE_KEY,
          JSON.stringify({ h: host, u: username || '', p: password, ts: Date.now() })
        );
      } catch {}
    }

    function clearPendingSave() {
      try { sessionStorage.removeItem(PENDING_SAVE_KEY); } catch {}
    }

    function findPasswordForUsername(userInput) {
      const scope = userInput.form || userInput.closest('section, main, article, div') || document;
      const pw = scope.querySelector('input[type="password"]') || document.querySelector('input[type="password"]');
      return pw && isVisibleInput(pw) ? pw : null;
    }

    let cachedCreds = null;
    let queryInFlight = null;
    async function fetchSavedCredentials(force = false) {
      if (!force && Array.isArray(cachedCreds)) return cachedCreds;
      if (queryInFlight) return queryInFlight;
      queryInFlight = sendToRust({ type: 'PASSWORD_QUERY' })
        .then((res) => {
          queryInFlight = null;
          if (res && res.ok && Array.isArray(res.credentials)) {
            cachedCreds = res.credentials;
            return cachedCreds;
          }
          cachedCreds = [];
          return [];
        })
        .catch(() => {
          queryInFlight = null;
          return [];
        });
      return queryInFlight;
    }

    // Floating Autofill Dropdown (Shadow DOM)
    let dropdownHost = null;
    let dropdownAnchor = null;

    function hideAutofillDropdown() {
      if (dropdownHost) {
        dropdownHost.remove();
        dropdownHost = null;
      }
      dropdownAnchor = null;
    }

    scrollListeners.push(() => {
      if (dropdownHost) hideAutofillDropdown();
    });

    function showAutofillDropdown(anchorInput, userInput, pwInput, creds) {
      hideAutofillDropdown();
      if (!anchorInput || !creds || creds.length === 0) return;
      const rect = anchorInput.getBoundingClientRect();
      if (rect.width < 20 || rect.height < 10) return;

      dropdownAnchor = anchorInput;
      const hostEl = document.createElement('div');
      hostEl.setAttribute('data-wb-pw-dropdown', '1');
      hostEl.style.cssText = 'position:fixed;z-index:2147483646;pointer-events:auto;';
      const top = Math.min(window.innerHeight - 160, Math.round(rect.bottom + 4));
      const left = Math.max(8, Math.min(window.innerWidth - 268, Math.round(rect.left)));
      hostEl.style.top = `${Math.max(8, top)}px`;
      hostEl.style.left = `${left}px`;
      hostEl.style.minWidth = `${Math.max(220, Math.min(320, Math.round(rect.width)))}px`;

      const shadow = hostEl.attachShadow({ mode: 'closed' });
      const style = document.createElement('style');
      style.textContent = [
        ':host{font-family:-apple-system,BlinkMacSystemFont,"SF Pro Text",system-ui,sans-serif;}',
        '.box{background:rgba(19,22,31,0.96);color:#f3f5f9;border:1px solid rgba(255,255,255,0.16);border-radius:9px;padding:5px;box-shadow:0 12px 30px rgba(0,0,0,0.48);backdrop-filter:blur(14px);-webkit-backdrop-filter:blur(14px);}',
        '.hdr{font-size:10px;font-weight:700;letter-spacing:0.06em;text-transform:uppercase;color:rgba(255,255,255,0.48);padding:4px 8px 5px;}',
        '.item{appearance:none;width:100%;border:none;background:transparent;color:#f3f5f9;border-radius:6px;padding:7px 8px;text-align:left;cursor:pointer;display:flex;flex-direction:column;gap:1px;}',
        '.item:hover{background:rgba(96,165,250,0.2);}',
        '.user{font-size:12.5px;font-weight:600;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;}',
        '.sub{font-size:10.5px;color:rgba(255,255,255,0.55);}',
        '@media (prefers-color-scheme: light){',
        '.box{background:rgba(255,251,250,0.97);color:#2b2121;border-color:rgba(224,108,117,0.3);box-shadow:0 12px 28px rgba(58,43,43,0.14);}',
        '.hdr{color:rgba(58,43,43,0.55);}',
        '.item{color:#2b2121;}',
        '.item:hover{background:rgba(224,108,117,0.12);}',
        '.sub{color:rgba(58,43,43,0.62);}',
        '}',
      ].join('');

      const box = document.createElement('div');
      box.className = 'box';
      const hdr = document.createElement('div');
      hdr.className = 'hdr';
      hdr.textContent = `Keychain Passwords · ${host}`;
      box.appendChild(hdr);

      for (const cred of creds.slice(0, 5)) {
        const item = document.createElement('button');
        item.type = 'button';
        item.className = 'item';
        const uEl = document.createElement('span');
        uEl.className = 'user';
        uEl.textContent = cred.username || '(No username)';
        const sEl = document.createElement('span');
        sEl.className = 'sub';
        sEl.textContent = 'Autofill from macOS Keychain';
        item.append(uEl, sEl);
        item.addEventListener('mousedown', (ev) => {
          ev.preventDefault();
          ev.stopPropagation();
          if (userInput && cred.username) setInputValueCompat(userInput, cred.username);
          if (pwInput && cred.password) setInputValueCompat(pwInput, cred.password);
          hideAutofillDropdown();
        });
        box.appendChild(item);
      }

      shadow.append(style, box);
      (document.body || document.documentElement).appendChild(hostEl);
      dropdownHost = hostEl;
    }

    function tryShowAutofillForInput(target) {
      if (!(target instanceof HTMLInputElement)) return;
      const isPw = target.type === 'password';
      const pwInput = isPw ? target : (isUsernameCandidate(target) ? findPasswordForUsername(target) : null);
      const isStandaloneUser = !isPw && !pwInput && isExplicitLoginUsername(target);
      if (!pwInput && !isStandaloneUser) return;
      const userInput = isPw ? findUsernameForPassword(pwInput) : target;
      void fetchSavedCredentials(false).then((creds) => {
        if (!creds || creds.length === 0) return;
        if (document.activeElement !== target) return;
        showAutofillDropdown(target, userInput, pwInput, creds);
      });
    }

    document.addEventListener('focusin', (e) => {
      tryShowAutofillForInput(e.target);
    }, true);

    document.addEventListener('click', (e) => {
      if (e.target instanceof HTMLInputElement && document.activeElement === e.target && !dropdownHost) {
        tryShowAutofillForInput(e.target);
      }
    }, true);

    document.addEventListener('input', (e) => {
      const target = e.target;
      if (target instanceof HTMLInputElement && isUsernameCandidate(target) && target.value) {
        rememberTypedUsername(target.value);
      }
    }, true);

    document.addEventListener('mousedown', (e) => {
      if (!dropdownHost) return;
      if (e.target === dropdownAnchor || dropdownHost.contains(e.target)) return;
      hideAutofillDropdown();
    }, true);
    window.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && dropdownHost) hideAutofillDropdown();
    }, true);

    // Save Password Prompt Banner (Shadow DOM)
    let saveBannerHost = null;
    let saveBannerTimer = null;

    function dismissSaveBanner() {
      clearTimeout(saveBannerTimer);
      saveBannerTimer = null;
      if (saveBannerHost) {
        saveBannerHost.remove();
        saveBannerHost = null;
      }
    }

    function showSavePasswordBanner(username, password) {
      dismissSaveBanner();
      if (!password) return;
      const hostEl = document.createElement('div');
      hostEl.setAttribute('data-wb-pw-save', '1');
      hostEl.style.cssText = 'position:fixed;top:14px;right:14px;z-index:2147483647;pointer-events:auto;';
      const shadow = hostEl.attachShadow({ mode: 'closed' });
      const style = document.createElement('style');
      style.textContent = [
        ':host{font-family:-apple-system,BlinkMacSystemFont,"SF Pro Text",system-ui,sans-serif;}',
        '.card{width:300px;background:rgba(19,22,31,0.96);color:#f3f5f9;border:1px solid rgba(255,255,255,0.16);border-radius:11px;padding:12px 14px;box-shadow:0 14px 34px rgba(0,0,0,0.52);backdrop-filter:blur(16px);-webkit-backdrop-filter:blur(16px);display:flex;flex-direction:column;gap:8px;}',
        '.title{font-size:13px;font-weight:650;color:#ffffff;}',
        '.meta{font-size:11.5px;color:rgba(255,255,255,0.68);overflow:hidden;text-overflow:ellipsis;white-space:nowrap;}',
        '.input{width:100%;box-sizing:border-box;height:28px;padding:0 8px;border-radius:6px;border:1px solid rgba(255,255,255,0.16);background:rgba(255,255,255,0.06);color:#ffffff;font:inherit;font-size:12px;outline:none;}',
        '.input:focus{border-color:rgba(96,165,250,0.65);}',
        '.actions{display:flex;justify-content:flex-end;gap:6px;margin-top:2px;}',
        '.btn{appearance:none;border-radius:6px;padding:5px 11px;font:inherit;font-size:12px;font-weight:550;cursor:pointer;border:1px solid rgba(255,255,255,0.15);background:rgba(255,255,255,0.07);color:#e5e7eb;}',
        '.btn:hover{background:rgba(255,255,255,0.14);}',
        '.btn.primary{background:#2563eb;border-color:#3b82f6;color:#ffffff;}',
        '.btn.primary:hover{background:#1d4ed8;}',
        '@media (prefers-color-scheme: light){',
        '.card{background:rgba(255,251,250,0.97);color:#2b2121;border-color:rgba(224,108,117,0.32);box-shadow:0 14px 34px rgba(58,43,43,0.16);}',
        '.title{color:#2b2121;}',
        '.meta{color:rgba(58,43,43,0.64);}',
        '.input{background:#ffffff;color:#2b2121;border-color:rgba(210,134,128,0.32);}',
        '.input:focus{border-color:#e06c75;}',
        '.btn{background:rgba(224,108,117,0.08);border-color:rgba(224,108,117,0.22);color:#3a2b2b;}',
        '.btn:hover{background:rgba(224,108,117,0.15);}',
        '.btn.primary{background:#e06c75;border-color:#e06c75;color:#ffffff;}',
        '.btn.primary:hover{background:#cc5a63;}',
        '}',
      ].join('');

      const card = document.createElement('div');
      card.className = 'card';
      const title = document.createElement('div');
      title.className = 'title';
      title.textContent = `Save password for ${host}?`;
      const meta = document.createElement('div');
      meta.className = 'meta';
      meta.textContent = 'Stored securely in macOS Keychain';

      const userField = document.createElement('input');
      userField.type = 'text';
      userField.className = 'input';
      userField.value = username || '';
      userField.placeholder = 'Username or email';

      const actions = document.createElement('div');
      actions.className = 'actions';
      const cancelBtn = document.createElement('button');
      cancelBtn.type = 'button';
      cancelBtn.className = 'btn';
      cancelBtn.textContent = 'Not Now';
      const saveBtn = document.createElement('button');
      saveBtn.type = 'button';
      saveBtn.className = 'btn primary';
      saveBtn.textContent = 'Save';

      cancelBtn.addEventListener('click', () => {
        clearPendingSave();
        dismissSaveBanner();
      });
      saveBtn.addEventListener('click', () => {
        const finalUser = userField.value.trim();
        if (!finalUser) {
          userField.focus();
          return;
        }
        saveBtn.disabled = true;
        saveBtn.textContent = 'Saving…';
        clearPendingSave();
        void sendToRust({
          type: 'PASSWORD_SAVE',
          username: finalUser,
          password,
        }).then((res) => {
          if (res && res.ok) {
            cachedCreds = null;
          }
          dismissSaveBanner();
        });
      });

      actions.append(cancelBtn, saveBtn);
      card.append(title, meta, userField, actions);
      shadow.append(style, card);
      (document.body || document.documentElement).appendChild(hostEl);
      saveBannerHost = hostEl;
      saveBannerTimer = setTimeout(() => {
        clearPendingSave();
        dismissSaveBanner();
      }, 25000);
    }

    function maybePromptSaveFromPasswordInput(pwInput) {
      if (!pwInput || !pwInput.value) return;
      const password = pwInput.value;
      const userInput = findUsernameForPassword(pwInput);
      const username = (userInput?.value || '').trim() || recallTypedUsername();
      if (!password) return;
      if (username) rememberTypedUsername(username);
      stashPendingSave(username, password);
      void fetchSavedCredentials(false).then((creds) => {
        const alreadySaved = Boolean(username) && (creds || []).some(
          (c) => c.username === username && c.password === password
        );
        if (alreadySaved) {
          clearPendingSave();
          return;
        }
        showSavePasswordBanner(username, password);
      });
    }

    // Resume a save prompt if the login form navigated immediately after submit
    try {
      const rawPending = sessionStorage.getItem(PENDING_SAVE_KEY);
      if (rawPending) {
        const p = JSON.parse(rawPending);
        if (p && p.p && Date.now() - Number(p.ts || 0) < 15000) {
          clearPendingSave();
          void fetchSavedCredentials(true).then((creds) => {
            const alreadySaved = Boolean(p.u) && (creds || []).some(
              (c) => c.username === p.u && c.password === p.p
            );
            if (!alreadySaved) {
              showSavePasswordBanner(p.u || '', p.p);
            }
          });
        } else {
          clearPendingSave();
        }
      }
    } catch {}

    document.addEventListener('submit', (e) => {
      const form = e.target;
      if (!(form instanceof HTMLFormElement)) return;
      const pw = form.querySelector('input[type="password"]');
      if (pw && pw.value) {
        maybePromptSaveFromPasswordInput(pw);
      }
    }, true);

    document.addEventListener('keydown', (e) => {
      if (e.key !== 'Enter') return;
      const target = e.target;
      if (target instanceof HTMLInputElement && target.type === 'password' && target.value) {
        maybePromptSaveFromPasswordInput(target);
      }
    }, true);

    document.addEventListener('click', (e) => {
      const btn = e.target && typeof e.target.closest === 'function'
        ? e.target.closest('button, input[type="submit"], [role="button"]')
        : null;
      if (!btn) return;
      const label = `${btn.textContent || ''} ${btn.value || ''} ${btn.getAttribute?.('aria-label') || ''}`.toLowerCase();
      const isSubmitBtn = btn.type === 'submit'
        || /\b(sign\s?in|log\s?in|login|continue|next|submit|sign\s?up|create\s?account)\b/.test(label);
      if (!isSubmitBtn) return;
      const scope = btn.form || btn.closest('form, section, main, article, div') || document;
      const pw = scope.querySelector('input[type="password"]') || document.querySelector('input[type="password"]');
      if (pw && pw.value && isVisibleInput(pw)) {
        maybePromptSaveFromPasswordInput(pw);
      }
    }, true);
  }

  globalThis[Symbol.for('__wb_reader_notify')] = (active) => {
    void sendToRust({ type: 'READER_MODE_STATE', active: Boolean(active) }).catch(() => {});
  };
  try {
    const h = String(location.hostname || '').toLowerCase();
    if (
      h === 'chromewebstore.google.com' ||
      h === 'chrome.google.com' ||
      h === 'addons.mozilla.org'
    ) {
      globalThis[Symbol.for('__wb_store_bridge')] = (msg) => sendToRust(msg);
    }
  } catch {}

  try {
    const AF_ATTR_MAP = {
      name: 'fullName',
      'given-name': 'fullName',
      email: 'email',
      tel: 'phone',
      'street-address': 'street',
      'address-line1': 'street',
      'address-level2': 'city',
      'address-level1': 'state',
      'postal-code': 'postalCode',
      'country-name': 'country',
      country: 'country',
    };
    let afHost = null;
    let afTimer = null;
    const hideAf = () => {
      if (afHost && afHost.parentNode) afHost.parentNode.removeChild(afHost);
      afHost = null;
    };
    const fillFormWithProfile = (targetInput, profile) => {
      const scope = targetInput.form || document;
      const inputs = scope.querySelectorAll('input[autocomplete]');
      for (const inp of inputs) {
        const ac = String(inp.getAttribute('autocomplete') || '').trim().toLowerCase().split(/\s+/).pop();
        const key = AF_ATTR_MAP[ac];
        if (!key || !profile[key]) continue;
        const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set;
        if (setter) setter.call(inp, String(profile[key]));
        else inp.value = String(profile[key]);
        inp.dispatchEvent(new Event('input', { bubbles: true }));
        inp.dispatchEvent(new Event('change', { bubbles: true }));
      }
      hideAf();
    };
    document.addEventListener('focusin', (ev) => {
      const inp = ev && ev.target;
      if (!inp || inp.tagName !== 'INPUT') return;
      const ac = String(inp.getAttribute('autocomplete') || '').trim().toLowerCase().split(/\s+/).pop();
      if (!AF_ATTR_MAP[ac]) return;
      if (location.protocol !== 'https:' && location.hostname !== 'localhost' && location.hostname !== '127.0.0.1') return;
      clearTimeout(afTimer);
      afTimer = setTimeout(() => {
        void sendToRust({ type: 'QUERY_AUTOFILL_PROFILES' })
          .then(res => {
            const profiles = Array.isArray(res?.profiles) ? res.profiles : [];
            if (!profiles.length || document.activeElement !== inp) return;
            hideAf();
            const rect = inp.getBoundingClientRect();
            const host = document.createElement('div');
            host.style.cssText = `position:fixed;left:${Math.max(8, rect.left)}px;top:${rect.bottom + 4}px;z-index:2147483646;`;
            const root = host.attachShadow({ mode: 'closed' });
            const box = document.createElement('div');
            box.style.cssText = 'background:#1b1d26;border:1px solid rgba(255,255,255,0.18);border-radius:9px;padding:4px;box-shadow:0 8px 24px rgba(0,0,0,0.42);font-family:-apple-system,system-ui,sans-serif;min-width:180px;';
            for (const p of profiles.slice(0, 4)) {
              const btn = document.createElement('button');
              btn.type = 'button';
              btn.textContent = `Fill: ${p.label || p.fullName || p.email || 'Profile'}`;
              btn.style.cssText = 'display:block;width:100%;text-align:left;padding:6px 10px;border:0;border-radius:6px;background:transparent;color:#f4f5f8;font-size:12px;cursor:pointer;';
              btn.addEventListener('mousedown', (me) => {
                me.preventDefault();
                fillFormWithProfile(inp, p);
              });
              box.appendChild(btn);
            }
            root.appendChild(box);
            document.documentElement.appendChild(host);
            afHost = host;
          })
          .catch(() => {});
      }, 120);
    }, true);
    document.addEventListener('focusout', () => {
      setTimeout(hideAf, 160);
    }, true);
  } catch {}

