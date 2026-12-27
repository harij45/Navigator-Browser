(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const titleEl = document.getElementById('confirmDlgTitle');
  const badgeEl = document.getElementById('confirmDlgBadge');
  const messageEl = document.getElementById('confirmDlgMessage');
  const cancelBtn = document.getElementById('confirmDlgCancelBtn');
  const confirmBtn = document.getElementById('confirmDlgConfirmBtn');
  const confirmLabelEl = document.getElementById('confirmDlgConfirmLabel');

  let openedAt = Date.now();
  let resolving = false;

  function renderPayload(data) {
    if (!data || typeof data !== 'object') return;
    openedAt = Date.now();
    resolving = false;

    if (titleEl && typeof data.title === 'string') {
      titleEl.textContent = data.title;
    }
    if (badgeEl) {
      const badge = String(data.badge || '').trim();
      badgeEl.textContent = badge;
      badgeEl.hidden = !badge;
    }
    if (messageEl && typeof data.message === 'string') {
      messageEl.textContent = data.message;
    }
    if (cancelBtn && typeof data.cancelLabel === 'string') {
      cancelBtn.textContent = data.cancelLabel;
    }
    if (confirmLabelEl && typeof data.confirmLabel === 'string') {
      confirmLabelEl.textContent = data.confirmLabel;
    }
    if (cancelBtn) cancelBtn.disabled = false;
    if (confirmBtn) confirmBtn.disabled = false;

    requestAnimationFrame(() => {
      confirmBtn?.focus({ preventScroll: true });
    });
  }

  function resolve(confirmed) {
    if (resolving) return;
    resolving = true;
    if (cancelBtn) cancelBtn.disabled = true;
    if (confirmBtn) confirmBtn.disabled = true;
    void invoke('chrome_resolve_confirm_dialog', { confirmed: Boolean(confirmed) }).catch(() => {
      resolving = false;
      if (cancelBtn) cancelBtn.disabled = false;
      if (confirmBtn) confirmBtn.disabled = false;
    });
  }

  cancelBtn?.addEventListener('click', () => resolve(false));
  confirmBtn?.addEventListener('click', () => resolve(true));

  window.addEventListener('keydown', e => {
    if (e.key === 'Escape') {
      e.preventDefault();
      resolve(false);
    } else if (e.key === 'Enter') {
      e.preventDefault();
      if (document.activeElement === cancelBtn) {
        resolve(false);
      } else {
        resolve(true);
      }
    }
  });

  window.addEventListener('blur', () => {
    if (Date.now() - openedAt < 240) return;
    resolve(false);
  });

  void listen('confirm-dialog-data', event => renderPayload(event.payload));
  void invoke('chrome_get_confirm_dialog_state')
    .then(data => {
      if (data) renderPayload(data);
    })
    .catch(() => {});
})();
