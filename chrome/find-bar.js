(() => {
  const { invoke } = window.__TAURI__.core;
  const currentWebview = window.__TAURI__.webview?.getCurrentWebview?.();
  const listen = currentWebview?.listen
    ? (event, handler) => currentWebview.listen(event, handler)
    : window.__TAURI__.event.listen;

  const findInput = document.getElementById('findInput');
  const findCount = document.getElementById('findCount');
  const prevBtn = document.getElementById('findPrevBtn');
  const nextBtn = document.getElementById('findNextBtn');
  const closeBtn = document.getElementById('findCloseBtn');

  let debounceTimer = null;
  let seq = 0;

  function updateCount(query, res) {
    if (!findCount) return;
    const q = String(query || '');
    if (!q) {
      findCount.textContent = '';
      findCount.classList.remove('is-empty');
      return;
    }
    const total = Number(res?.total || 0);
    const active = Number(res?.activeIndex || 0);
    findCount.textContent = `${active}/${total}`;
    findCount.classList.toggle('is-empty', total === 0);
  }

  async function runQuery(query) {
    const mySeq = ++seq;
    try {
      const res = await invoke('chrome_find_in_page', { query });
      if (mySeq === seq) {
        updateCount(query, res);
      }
    } catch {
      if (mySeq === seq) updateCount(query, { total: 0, activeIndex: 0 });
    }
  }

  async function step(delta) {
    const q = findInput?.value || '';
    if (!q) return;
    try {
      const res = await invoke('chrome_find_step', { delta });
      updateCount(q, res);
    } catch {}
  }

  function closeBar() {
    clearTimeout(debounceTimer);
    void invoke('chrome_close_find_bar').catch(() => {});
  }

  const STRAY_PUA_RE = /[\u0000-\u001F\u007F\uF700-\uF747]/g;

  findInput?.addEventListener('beforeinput', e => {
    if (typeof e.data === 'string' && STRAY_PUA_RE.test(e.data)) {
      STRAY_PUA_RE.lastIndex = 0;
      e.preventDefault();
    }
    STRAY_PUA_RE.lastIndex = 0;
  });

  findInput?.addEventListener('input', () => {
    clearTimeout(debounceTimer);
    let q = findInput.value;
    if (STRAY_PUA_RE.test(q)) {
      STRAY_PUA_RE.lastIndex = 0;
      const selStart = findInput.selectionStart ?? q.length;
      const prefixClean = q.slice(0, selStart).replace(STRAY_PUA_RE, '');
      q = q.replace(STRAY_PUA_RE, '');
      findInput.value = q;
      findInput.setSelectionRange(prefixClean.length, prefixClean.length);
    }
    STRAY_PUA_RE.lastIndex = 0;
    debounceTimer = setTimeout(() => void runQuery(q), 45);
  });

  findInput?.addEventListener('keydown', e => {
    if (e.key === 'Enter') {
      e.preventDefault();
      void step(e.shiftKey ? -1 : 1);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      closeBar();
    }
  });

  window.addEventListener('keydown', e => {
    if (e.key === 'Escape') {
      e.preventDefault();
      closeBar();
    }
  });

  prevBtn?.addEventListener('click', () => void step(-1));
  nextBtn?.addEventListener('click', () => void step(1));
  closeBtn?.addEventListener('click', closeBar);

  void listen('find-bar-open', () => {
    if (!findInput) return;
    findInput.focus();
    findInput.select();
    if (findInput.value) {
      void runQuery(findInput.value);
    } else {
      updateCount('', null);
    }
  });

  void listen('find-bar-step', event => {
    const delta = Number(event.payload) < 0 ? -1 : 1;
    void step(delta);
  });

  if (findInput) {
    findInput.focus();
    findInput.select();
  }
})();
