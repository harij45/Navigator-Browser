(() => {
  const { invoke } = window.__TAURI__.core;
  const params = new URLSearchParams(window.location.search);
  const id = params.get('id') || '';

  const urlEl = document.getElementById('vsUrl');
  const toastEl = document.getElementById('vsToast');
  const wrapToggle = document.getElementById('vsWrapToggle');
  const copyBtn = document.getElementById('vsCopyBtn');
  const codeWrap = document.getElementById('vsCodeWrap');
  const tableEl = document.getElementById('vsTable');
  const bodyEl = document.getElementById('vsBody');
  const emptyEl = document.getElementById('vsEmpty');

  let rawHtml = '';
  let toastTimer = null;

  function showToast(msg) {
    if (!toastEl) return;
    toastEl.textContent = msg;
    toastEl.hidden = false;
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { toastEl.hidden = true; }, 1800);
  }

  wrapToggle?.addEventListener('change', () => {
    codeWrap?.classList.toggle('vs-wrap', Boolean(wrapToggle.checked));
  });

  copyBtn?.addEventListener('click', () => {
    if (!rawHtml) return;
    navigator.clipboard?.writeText(rawHtml)
      .then(() => showToast('Copied'))
      .catch(() => showToast('Copy failed'));
  });

  function renderSource(url, html) {
    rawHtml = String(html || '');
    if (urlEl) {
      urlEl.textContent = url || '';
      urlEl.title = url || '';
    }
    if (!rawHtml) {
      if (emptyEl) {
        emptyEl.textContent = 'No source available for this page.';
        emptyEl.hidden = false;
      }
      if (tableEl) tableEl.hidden = true;
      return;
    }
    if (emptyEl) emptyEl.hidden = true;
    if (tableEl) tableEl.hidden = false;
    if (!bodyEl) return;

    const lines = rawHtml.split(/\r?\n/);
    const frag = document.createDocumentFragment();
    for (let i = 0; i < lines.length; i++) {
      const tr = document.createElement('tr');
      const tdNum = document.createElement('td');
      tdNum.className = 'vs-ln';
      tdNum.textContent = String(i + 1);
      const tdCode = document.createElement('td');
      tdCode.className = 'vs-line';
      tdCode.textContent = lines[i];
      tr.appendChild(tdNum);
      tr.appendChild(tdCode);
      frag.appendChild(tr);
    }
    bodyEl.innerHTML = '';
    bodyEl.appendChild(frag);
  }

  if (!id) {
    renderSource('', '');
    return;
  }

  invoke('chrome_get_page_source', { id })
    .then(res => {
      if (res && typeof res.html === 'string') {
        renderSource(res.url || '', res.html);
      } else {
        renderSource('', '');
      }
    })
    .catch(() => renderSource('', ''));
})();
