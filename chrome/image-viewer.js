(() => {
  'use strict';

  const invoke = window.__TAURI__?.core?.invoke;
  const stageEl = document.getElementById('ivStage');
  const canvasEl = document.getElementById('ivCanvas');
  const imgEl = document.getElementById('ivImage');
  const statusEl = document.getElementById('ivStatus');
  const filenameEl = document.getElementById('ivFilename');
  const metaEl = document.getElementById('ivMeta');
  const zoomOutBtn = document.getElementById('ivZoomOutBtn');
  const zoomFitBtn = document.getElementById('ivZoomFitBtn');
  const zoomInBtn = document.getElementById('ivZoomInBtn');
  const actualBtn = document.getElementById('ivActualBtn');
  const rotateLeftBtn = document.getElementById('ivRotateLeftBtn');
  const rotateRightBtn = document.getElementById('ivRotateRightBtn');
  const bgToggleBtn = document.getElementById('ivBgToggleBtn');
  const revealBtn = document.getElementById('ivRevealBtn');
  const openExtBtn = document.getElementById('ivOpenExtBtn');

  const params = new URLSearchParams(window.location.search);
  const filePath = params.get('path') || '';

  let naturalW = 0;
  let naturalH = 0;
  let fileSizeBytes = 0;
  let scale = 1;
  let fitMode = true;
  let rotation = 0; // degrees: 0, 90, 180, 270
  let panX = 0;
  let panY = 0;
  let isDragging = false;
  let dragStartX = 0;
  let dragStartY = 0;
  let dragOrigPanX = 0;
  let dragOrigPanY = 0;

  function formatBytes(bytes) {
    const n = Number(bytes || 0);
    if (!Number.isFinite(n) || n <= 0) return '';
    const units = ['B', 'KB', 'MB', 'GB'];
    const idx = Math.min(units.length - 1, Math.floor(Math.log(n) / Math.log(1024)));
    const val = n / (1024 ** idx);
    return `${val >= 100 || idx === 0 ? Math.round(val) : val.toFixed(1)} ${units[idx]}`;
  }

  function computeFitScale() {
    if (!naturalW || !naturalH || !stageEl) return 1;
    const rect = stageEl.getBoundingClientRect();
    const pad = 36;
    const availW = Math.max(80, rect.width - pad);
    const availH = Math.max(80, rect.height - pad);
    const rotated = Math.abs(rotation) % 180 === 90;
    const imgW = rotated ? naturalH : naturalW;
    const imgH = rotated ? naturalW : naturalH;
    const s = Math.min(availW / imgW, availH / imgH, 1);
    return Math.max(0.05, Math.min(s, 8));
  }

  function applyTransform() {
    if (!canvasEl) return;
    canvasEl.style.transform = `translate(${panX.toFixed(1)}px, ${panY.toFixed(1)}px) scale(${scale.toFixed(4)}) rotate(${rotation}deg)`;
    if (zoomFitBtn) {
      zoomFitBtn.textContent = `${Math.round(scale * 100)}%`;
      zoomFitBtn.classList.toggle('is-active', fitMode);
    }
    if (actualBtn) {
      actualBtn.classList.toggle('is-active', !fitMode && Math.abs(scale - 1) < 0.01);
    }
  }

  function setFit() {
    fitMode = true;
    panX = 0;
    panY = 0;
    scale = computeFitScale();
    applyTransform();
  }

  function setZoom(nextScale, keepPan = true) {
    fitMode = false;
    scale = Math.max(0.05, Math.min(16, nextScale));
    if (!keepPan) {
      panX = 0;
      panY = 0;
    }
    applyTransform();
  }

  function stepZoom(factor) {
    setZoom(scale * factor, true);
  }

  function updateMeta() {
    if (!metaEl) return;
    const parts = [];
    if (naturalW && naturalH) parts.push(`${naturalW} × ${naturalH}`);
    const sz = formatBytes(fileSizeBytes);
    if (sz) parts.push(sz);
    metaEl.textContent = parts.join(' · ');
  }

  function showError(msg) {
    if (statusEl) {
      statusEl.hidden = false;
      statusEl.classList.add('is-error');
      statusEl.textContent = msg;
    }
    if (canvasEl) canvasEl.hidden = true;
  }

  zoomOutBtn?.addEventListener('click', () => stepZoom(1 / 1.25));
  zoomInBtn?.addEventListener('click', () => stepZoom(1.25));
  zoomFitBtn?.addEventListener('click', () => setFit());
  actualBtn?.addEventListener('click', () => setZoom(1, false));
  rotateLeftBtn?.addEventListener('click', () => {
    rotation = (rotation - 90 + 360) % 360;
    if (fitMode) setFit();
    else applyTransform();
  });
  rotateRightBtn?.addEventListener('click', () => {
    rotation = (rotation + 90) % 360;
    if (fitMode) setFit();
    else applyTransform();
  });
  bgToggleBtn?.addEventListener('click', () => {
    const on = stageEl?.classList.toggle('checkerboard');
    bgToggleBtn.classList.toggle('is-active', Boolean(on));
  });
  revealBtn?.addEventListener('click', () => {
    if (!filePath || !invoke) return;
    void invoke('chrome_reveal_local_file', { path: filePath }).catch(() => {});
  });
  openExtBtn?.addEventListener('click', () => {
    if (!filePath || !invoke) return;
    void invoke('chrome_open_local_file_externally', { path: filePath }).catch(() => {});
  });

  stageEl?.addEventListener('wheel', e => {
    if (!naturalW) return;
    e.preventDefault();
    const delta = -e.deltaY;
    const factor = delta > 0 ? 1.12 : 1 / 1.12;
    setZoom(scale * factor, true);
  }, { passive: false });

  stageEl?.addEventListener('dblclick', () => {
    if (!naturalW) return;
    if (fitMode) {
      setZoom(1, false);
    } else {
      setFit();
    }
  });

  stageEl?.addEventListener('pointerdown', e => {
    if (e.button !== 0 || !naturalW) return;
    isDragging = true;
    dragStartX = e.clientX;
    dragStartY = e.clientY;
    dragOrigPanX = panX;
    dragOrigPanY = panY;
    stageEl.classList.add('is-dragging');
    try { stageEl.setPointerCapture(e.pointerId); } catch {}
  });

  stageEl?.addEventListener('pointermove', e => {
    if (!isDragging) return;
    panX = dragOrigPanX + (e.clientX - dragStartX);
    panY = dragOrigPanY + (e.clientY - dragStartY);
    applyTransform();
  });

  const endDrag = () => {
    if (!isDragging) return;
    isDragging = false;
    stageEl?.classList.remove('is-dragging');
  };
  stageEl?.addEventListener('pointerup', endDrag);
  stageEl?.addEventListener('pointercancel', endDrag);

  window.addEventListener('resize', () => {
    if (fitMode && naturalW) {
      scale = computeFitScale();
      applyTransform();
    }
  });

  window.addEventListener('keydown', e => {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    const key = e.key;
    if (key === '+' || key === '=') {
      e.preventDefault();
      stepZoom(1.25);
    } else if (key === '-') {
      e.preventDefault();
      stepZoom(1 / 1.25);
    } else if (key === '0') {
      e.preventDefault();
      setFit();
    } else if (key === '1') {
      e.preventDefault();
      setZoom(1, false);
    } else if (key === 'r' || key === 'R') {
      e.preventDefault();
      rotation = e.shiftKey ? (rotation - 90 + 360) % 360 : (rotation + 90) % 360;
      if (fitMode) setFit();
      else applyTransform();
    } else if (key === 'b' || key === 'B') {
      e.preventDefault();
      const on = stageEl?.classList.toggle('checkerboard');
      bgToggleBtn?.classList.toggle('is-active', Boolean(on));
    }
  });

  async function loadImage() {
    if (!filePath) {
      showError('No image file specified.');
      return;
    }
    const baseName = filePath.split('/').pop() || filePath;
    if (filenameEl) {
      filenameEl.textContent = baseName;
      filenameEl.title = filePath;
    }
    document.title = baseName;

    if (!invoke) {
      showError('Image viewer bridge is unavailable.');
      return;
    }
    try {
      const res = await invoke('chrome_read_local_image', { path: filePath });
      if (!res || !res.dataUrl) {
        showError('Unable to load image data.');
        return;
      }
      fileSizeBytes = Number(res.sizeBytes || 0);
      if (res.filename && filenameEl) {
        filenameEl.textContent = res.filename;
        filenameEl.title = res.path || filePath;
        document.title = res.filename;
      }
      imgEl.onload = () => {
        naturalW = imgEl.naturalWidth || 0;
        naturalH = imgEl.naturalHeight || 0;
        if (statusEl) statusEl.hidden = true;
        if (canvasEl) canvasEl.hidden = false;
        updateMeta();
        setFit();
      };
      imgEl.onerror = () => {
        showError('This image format could not be decoded by WebKit. Try opening it externally.');
      };
      imgEl.src = res.dataUrl;
    } catch (err) {
      showError(typeof err === 'string' ? err : (err?.message || 'Failed to open image.'));
    }
  }

  void loadImage();
})();
