(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const currentWindow = window.__TAURI__?.window?.getCurrentWindow?.();

  const SVG_NS = 'http://www.w3.org/2000/svg';
  const POLL_MS = 1500;
  const MAX_HISTORY_SECS = 900; // 15 min max window
  const EMA_ALPHA = 0.45;

  // DOM refs
  const toolbarEl = document.getElementById('perfToolbar');
  const statusTextEl = document.getElementById('perfStatusText');
  const rangeGroupEl = document.getElementById('perfRangeGroup');
  const pauseBtn = document.getElementById('perfPauseBtn');
  const overflowBtn = document.getElementById('perfOverflowBtn');
  const overflowMenu = document.getElementById('perfOverflowMenu');
  const clearCacheItem = document.getElementById('perfClearCacheItem');
  const sleepIdleItem = document.getElementById('perfSleepIdleItem');
  const refreshItem = document.getElementById('perfRefreshItem');

  const summaryStripEl = document.getElementById('perfSummaryStrip');
  const sumMemVal = document.getElementById('sumMemVal');
  const sumMemMeta = document.getElementById('sumMemMeta');
  const sumCpuVal = document.getElementById('sumCpuVal');
  const sumCpuMeta = document.getElementById('sumCpuMeta');
  const sumNetVal = document.getElementById('sumNetVal');
  const sumNetMeta = document.getElementById('sumNetMeta');
  const sumDiskVal = document.getElementById('sumDiskVal');
  const sumDiskMeta = document.getElementById('sumDiskMeta');

  const detailGraphEl = document.getElementById('perfDetailGraph');
  const detailTitleEl = document.getElementById('perfDetailTitle');
  const detailStatsEl = document.getElementById('perfDetailStats');
  const detailCloseBtn = document.getElementById('perfDetailClose');
  const detailCanvasEl = document.getElementById('perfDetailCanvas');

  const alertBarEl = document.getElementById('perfAlertBar');
  const alertTextEl = document.getElementById('perfAlertText');
  const alertActionsEl = document.getElementById('perfAlertActions');

  const filterInput = document.getElementById('perfFilterInput');
  const tableMetaEl = document.getElementById('perfTableMeta');
  const freezeHintEl = document.getElementById('perfFreezeHint');
  const tableHeadEl = document.getElementById('perfTableHead');
  const tableBodyEl = document.getElementById('perfTableBody');
  const tableEmptyEl = document.getElementById('perfTableEmpty');

  const inspEmptyEl = document.getElementById('perfInspectorEmpty');
  const inspContentEl = document.getElementById('perfInspectorContent');
  const inspIconEl = document.getElementById('inspIcon');
  const inspNameEl = document.getElementById('inspName');
  const inspSubEl = document.getElementById('inspSub');
  const inspWarningEl = document.getElementById('inspWarning');
  const inspReloadBtn = document.getElementById('inspReloadBtn');
  const inspSleepBtn = document.getElementById('inspSleepBtn');
  const inspEndBtn = document.getElementById('inspEndBtn');
  const inspActionNoteEl = document.getElementById('inspActionNote');
  const inspPidEl = document.getElementById('inspPid');
  const inspMemEl = document.getElementById('inspMem');
  const inspCpuEl = document.getElementById('inspCpu');
  const inspNetEl = document.getElementById('inspNet');
  const inspDiskEl = document.getElementById('inspDisk');
  const inspStateEl = document.getElementById('inspState');
  const inspGraphsEl = document.getElementById('inspGraphs');
  const inspMemHistValEl = document.getElementById('inspMemHistVal');
  const inspCpuHistValEl = document.getElementById('inspCpuHistVal');
  const inspMemGraphEl = document.getElementById('inspMemGraph');
  const inspCpuGraphEl = document.getElementById('inspCpuGraph');
  const inspUnavailEl = document.getElementById('inspUnavail');

  const tooltipEl = document.getElementById('perfTooltip');
  const confirmBackdrop = document.getElementById('perfConfirmBackdrop');
  const confirmTitleEl = document.getElementById('perfConfirmTitle');
  const confirmBodyEl = document.getElementById('perfConfirmBody');
  const confirmCancelBtn = document.getElementById('perfConfirmCancel');
  const confirmOkBtn = document.getElementById('perfConfirmOk');
  const toastEl = document.getElementById('perfToast');

  // State
  let paused = false;
  let inFlight = false;
  let pollTimer = null;
  let toastTimer = null;
  let lastSnap = null;

  let rangeSecs = 60; // 60 | 300 | 900
  let selectedSummaryMetric = null; // null | 'memory' | 'cpu' | 'network' | 'disk'
  let sortCol = 'memory'; // 'name' | 'memory' | 'cpu' | 'network' | 'state'
  let sortDir = 'desc'; // 'asc' | 'desc'
  let pointerOverTable = false;
  let frozenOrderIds = null; // array of top-level row IDs while hovering table

  const expandedGroups = new Set(); // group IDs ("group:<pid>")
  let selectedRowKey = null; // top-level process.id OR "child:<groupId>:<tabId>"
  let visibleFlatKeys = []; // ordered list of rendered row keys for arrow-key navigation
  let pendingConfirmAction = null;

  // Smoothed values per key (EMA)
  const smoothedTotals = {
    cpu: null,
    net: null,
    netRx: null,
    netTx: null,
    disk: null,
  };
  const smoothedRows = new Map(); // id -> { cpu, net }

  // Timestamped history buffers (up to 15 min)
  const summaryHistory = {
    memory: [], // { ts, val }
    cpu: [],
    network: [],
    disk: [],
  };
  const procHistory = new Map(); // rowId -> { mem: [{ts,val}], cpu: [{ts,val}] }

  function formatBytes(bytes) {
    const n = Number(bytes);
    if (!Number.isFinite(n) || n < 0) return '—';
    if (n === 0) return '0 B';
    const units = ['B', 'KB', 'MB', 'GB', 'TB'];
    const idx = Math.min(units.length - 1, Math.floor(Math.log(n) / Math.log(1024)));
    const val = n / (1024 ** idx);
    if (idx === 0) return `${Math.round(val)} B`;
    if (val >= 100) return `${Math.round(val)} ${units[idx]}`;
    return `${val.toFixed(1)} ${units[idx]}`;
  }

  function formatRate(bps) {
    const n = Number(bps);
    if (!Number.isFinite(n) || n < 0) return '—';
    if (n < 1) return '0 B/s';
    return `${formatBytes(n)}/s`;
  }

  function formatCpu(pct) {
    const n = Number(pct);
    if (!Number.isFinite(n) || n < 0) return '—';
    if (n < 0.05) return '0.0%';
    return `${n.toFixed(1)}%`;
  }

  function formatRelTime(tsMs, nowMs) {
    const diff = Math.max(0, Math.round((nowMs - tsMs) / 1000));
    if (diff <= 1) return 'Now';
    if (diff < 60) return `${diff}s ago`;
    const m = Math.floor(diff / 60);
    const s = diff % 60;
    return s > 0 ? `${m}m ${s}s ago` : `${m}m ago`;
  }

  function smooth(prev, next, floor = 0.05) {
    if (!Number.isFinite(next)) return prev ?? 0;
    if (prev == null || !Number.isFinite(prev)) return next;
    const blended = prev * (1 - EMA_ALPHA) + next * EMA_ALPHA;
    return blended < floor ? 0 : blended;
  }

  function trimSeries(arr, nowMs) {
    const cutoff = nowMs - MAX_HISTORY_SECS * 1000 - 5000;
    while (arr.length > 0 && arr[0].ts < cutoff) {
      arr.shift();
    }
  }

  function sliceSeriesForRange(arr, nowMs) {
    const cutoff = nowMs - rangeSecs * 1000;
    const sliced = arr.filter((pt) => pt.ts >= cutoff);
    return sliced.length > 0 ? sliced : arr.slice(-1);
  }

  function showToast(msg, isErr = false) {
    if (!toastEl) return;
    toastEl.textContent = msg;
    toastEl.classList.toggle('is-err', Boolean(isErr));
    toastEl.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      toastEl.hidden = true;
    }, 2600);
  }

  function hideTooltip() {
    if (tooltipEl) tooltipEl.hidden = true;
  }

  function showTooltip(clientX, clientY, text) {
    if (!tooltipEl) return;
    tooltipEl.textContent = text;
    tooltipEl.hidden = false;
    const rect = tooltipEl.getBoundingClientRect();
    const x = Math.min(window.innerWidth - rect.width - 8, Math.max(8, clientX + 10));
    const y = Math.max(8, clientY - rect.height - 10);
    tooltipEl.style.left = `${x}px`;
    tooltipEl.style.top = `${y}px`;
  }

  function getAccentColor() {
    return getComputedStyle(document.body).getPropertyValue('--perf-accent').trim() || '#0a84ff';
  }

  function getDividerColor() {
    return getComputedStyle(document.body).getPropertyValue('--perf-divider').trim() || 'rgba(255,255,255,0.1)';
  }

  function getMutedTextColor() {
    return getComputedStyle(document.body).getPropertyValue('--perf-text-muted').trim() || '#71717a';
  }

  function renderInteractiveGraph(container, series, { height, formatVal, showAxes = false, gradKey, minCeiling = 1 }) {
    if (!container) return;
    const nowMs = lastSnap?.timestampMs || Date.now();
    const ptsRaw = sliceSeriesForRange(series, nowMs);
    const width = Math.max(120, Math.round(container.clientWidth || 180));
    const h = height;
    const padLeft = showAxes ? 52 : 2;
    const padRight = showAxes ? 8 : 2;
    const padTop = showAxes ? 8 : 3;
    const padBot = showAxes ? 18 : 2;
    const plotW = Math.max(10, width - padLeft - padRight);
    const plotH = Math.max(10, h - padTop - padBot);

    const maxVal = Math.max(minCeiling, ...ptsRaw.map((p) => p.val)) * 1.12;
    const accent = getAccentColor();
    const divider = getDividerColor();
    const muted = getMutedTextColor();

    const startTs = nowMs - rangeSecs * 1000;
    const spanMs = Math.max(1000, rangeSecs * 1000);

    const coords = ptsRaw.map((pt) => {
      const tRatio = ptsRaw.length === 1 ? 1 : Math.min(1, Math.max(0, (pt.ts - startTs) / spanMs));
      const x = padLeft + tRatio * plotW;
      const vRatio = Math.min(1, Math.max(0, pt.val / maxVal));
      const y = padTop + (1 - vRatio) * plotH;
      return { x, y, ts: pt.ts, val: pt.val };
    });

    const svg = document.createElementNS(SVG_NS, 'svg');
    svg.setAttribute('class', 'perf-graph-svg');
    svg.setAttribute('viewBox', `0 0 ${width} ${h}`);
    svg.setAttribute('preserveAspectRatio', 'none');

    const defs = document.createElementNS(SVG_NS, 'defs');
    const grad = document.createElementNS(SVG_NS, 'linearGradient');
    const gid = `perfGrad_${gradKey}`;
    grad.setAttribute('id', gid);
    grad.setAttribute('x1', '0');
    grad.setAttribute('y1', '0');
    grad.setAttribute('x2', '0');
    grad.setAttribute('y2', '1');
    const s1 = document.createElementNS(SVG_NS, 'stop');
    s1.setAttribute('offset', '0%');
    s1.setAttribute('stop-color', accent);
    s1.setAttribute('stop-opacity', showAxes ? '0.24' : '0.2');
    const s2 = document.createElementNS(SVG_NS, 'stop');
    s2.setAttribute('offset', '100%');
    s2.setAttribute('stop-color', accent);
    s2.setAttribute('stop-opacity', '0.01');
    grad.append(s1, s2);
    defs.appendChild(grad);
    svg.appendChild(defs);

    if (showAxes) {
      for (const frac of [0, 0.5, 1]) {
        const y = padTop + (1 - frac) * plotH;
        const gridLine = document.createElementNS(SVG_NS, 'line');
        gridLine.setAttribute('x1', String(padLeft));
        gridLine.setAttribute('x2', String(width - padRight));
        gridLine.setAttribute('y1', y.toFixed(1));
        gridLine.setAttribute('y2', y.toFixed(1));
        gridLine.setAttribute('stroke', divider);
        gridLine.setAttribute('stroke-width', '1');
        svg.appendChild(gridLine);

        const lbl = document.createElementNS(SVG_NS, 'text');
        lbl.setAttribute('x', String(padLeft - 6));
        lbl.setAttribute('y', (y + 3).toFixed(1));
        lbl.setAttribute('text-anchor', 'end');
        lbl.setAttribute('fill', muted);
        lbl.setAttribute('font-size', '9.5');
        lbl.textContent = formatVal(maxVal * frac);
        svg.appendChild(lbl);
      }

      const xLabels = [
        { x: padLeft, anchor: 'start', text: rangeSecs === 60 ? '1 min ago' : `${rangeSecs / 60} min ago` },
        { x: padLeft + plotW / 2, anchor: 'middle', text: rangeSecs === 60 ? '30s ago' : `${(rangeSecs / 120).toFixed(1).replace(/\.0$/, '')} min ago` },
        { x: width - padRight, anchor: 'end', text: 'Now' },
      ];
      for (const xl of xLabels) {
        const txt = document.createElementNS(SVG_NS, 'text');
        txt.setAttribute('x', xl.x.toFixed(1));
        txt.setAttribute('y', String(h - 3));
        txt.setAttribute('text-anchor', xl.anchor);
        txt.setAttribute('fill', muted);
        txt.setAttribute('font-size', '9.5');
        txt.textContent = xl.text;
        svg.appendChild(txt);
      }
    }

    if (coords.length >= 2) {
      const lineD = coords
        .map((c, i) => `${i === 0 ? 'M' : 'L'}${c.x.toFixed(1)},${c.y.toFixed(1)}`)
        .join(' ');
      const baseY = (padTop + plotH).toFixed(1);
      const areaD = `${lineD} L${coords[coords.length - 1].x.toFixed(1)},${baseY} L${coords[0].x.toFixed(1)},${baseY} Z`;

      const area = document.createElementNS(SVG_NS, 'path');
      area.setAttribute('d', areaD);
      area.setAttribute('fill', `url(#${gid})`);
      svg.appendChild(area);

      const line = document.createElementNS(SVG_NS, 'path');
      line.setAttribute('d', lineD);
      line.setAttribute('fill', 'none');
      line.setAttribute('stroke', accent);
      line.setAttribute('stroke-width', showAxes ? '1.75' : '1.4');
      line.setAttribute('stroke-linejoin', 'round');
      line.setAttribute('stroke-linecap', 'round');
      svg.appendChild(line);
    } else if (coords.length === 1) {
      const c = coords[0];
      const dot = document.createElementNS(SVG_NS, 'circle');
      dot.setAttribute('cx', c.x.toFixed(1));
      dot.setAttribute('cy', c.y.toFixed(1));
      dot.setAttribute('r', '2.2');
      dot.setAttribute('fill', accent);
      svg.appendChild(dot);
    }

    const hoverGuide = document.createElementNS(SVG_NS, 'line');
    hoverGuide.setAttribute('y1', String(padTop));
    hoverGuide.setAttribute('y2', String(padTop + plotH));
    hoverGuide.setAttribute('stroke', accent);
    hoverGuide.setAttribute('stroke-width', '1');
    hoverGuide.setAttribute('stroke-dasharray', '2 2');
    hoverGuide.style.display = 'none';

    const hoverDot = document.createElementNS(SVG_NS, 'circle');
    hoverDot.setAttribute('r', '3');
    hoverDot.setAttribute('fill', accent);
    hoverDot.style.display = 'none';
    svg.append(hoverGuide, hoverDot);

    svg.addEventListener('pointermove', (e) => {
      if (!coords.length) return;
      const rect = svg.getBoundingClientRect();
      const relX = ((e.clientX - rect.left) / Math.max(1, rect.width)) * width;
      let nearest = coords[0];
      let bestDist = Math.abs(coords[0].x - relX);
      for (let i = 1; i < coords.length; i++) {
        const d = Math.abs(coords[i].x - relX);
        if (d < bestDist) {
          bestDist = d;
          nearest = coords[i];
        }
      }
      hoverGuide.setAttribute('x1', nearest.x.toFixed(1));
      hoverGuide.setAttribute('x2', nearest.x.toFixed(1));
      hoverGuide.style.display = '';
      hoverDot.setAttribute('cx', nearest.x.toFixed(1));
      hoverDot.setAttribute('cy', nearest.y.toFixed(1));
      hoverDot.style.display = '';
      showTooltip(e.clientX, e.clientY, `${formatVal(nearest.val)} · ${formatRelTime(nearest.ts, nowMs)}`);
    });

    svg.addEventListener('pointerleave', () => {
      hoverGuide.style.display = 'none';
      hoverDot.style.display = 'none';
      hideTooltip();
    });

    container.replaceChildren(svg);
  }

  function makeKindIcon(kind, favicon) {
    if (favicon && /^(https?:|data:image\/)/i.test(favicon)) {
      const img = document.createElement('img');
      img.src = favicon;
      img.alt = '';
      img.addEventListener('error', () => { img.remove(); });
      return img;
    }
    const svg = document.createElementNS(SVG_NS, 'svg');
    svg.setAttribute('width', '14');
    svg.setAttribute('height', '14');
    svg.setAttribute('viewBox', '0 0 24 24');
    svg.setAttribute('fill', 'none');
    svg.setAttribute('stroke', 'currentColor');
    svg.setAttribute('stroke-width', '1.9');
    svg.setAttribute('stroke-linecap', 'round');
    svg.setAttribute('stroke-linejoin', 'round');

    if (kind === 'browser' || kind === 'ui') {
      svg.innerHTML = '<rect x="3" y="4" width="18" height="16" rx="2"></rect><line x1="3" y1="9" x2="21" y2="9"></line>';
    } else if (kind === 'gpu') {
      svg.innerHTML = '<rect x="4" y="4" width="16" height="16" rx="2"></rect><rect x="9" y="9" width="6" height="6"></rect>';
    } else if (kind === 'networking') {
      svg.innerHTML = '<circle cx="12" cy="12" r="9"></circle><line x1="3" y1="12" x2="21" y2="12"></line><path d="M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18"></path>';
    } else if (kind === 'extension') {
      svg.innerHTML = '<path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l2-2a2.1 2.1 0 0 1 0 3l-6 6a2.1 2.1 0 0 1-3 0l-6-6a2.1 2.1 0 0 1 0-3l6-6a2.1 2.1 0 0 1 3 0l1 1z"></path>';
    } else if (kind === 'tab_group') {
      svg.innerHTML = '<rect x="3" y="7" width="14" height="12" rx="2"></rect><path d="M7 7V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2h-2"></path>';
    } else {
      svg.innerHTML = '<circle cx="12" cy="12" r="8"></circle>';
    }
    return svg;
  }

  function getSmoothedRow(proc) {
    const s = smoothedRows.get(proc.id);
    return {
      cpu: proc.cpuPercent == null ? null : (s ? s.cpu : proc.cpuPercent),
      net: proc.networkRateBps == null ? null : (s ? s.net : proc.networkRateBps),
    };
  }

  function metricConfig(metric) {
    if (metric === 'memory') {
      return { title: 'Memory', series: summaryHistory.memory, format: formatBytes, minCeiling: 64 * 1024 * 1024 };
    }
    if (metric === 'cpu') {
      return { title: 'CPU (per-core)', series: summaryHistory.cpu, format: formatCpu, minCeiling: 10 };
    }
    if (metric === 'network') {
      return { title: 'Network', series: summaryHistory.network, format: formatRate, minCeiling: 1024 };
    }
    return { title: 'Disk I/O', series: summaryHistory.disk, format: formatRate, minCeiling: 1024 };
  }

  function renderSummary(snap) {
    const t = snap.totals || {};
    const c = snap.counts || {};

    sumMemVal.textContent = formatBytes(t.ramBytes || 0);
    sumMemMeta.textContent = `${Number(t.ramSystemPercent || 0).toFixed(1)}% of ${formatBytes(snap.systemMemoryBytes)} · ${t.processCount || 0} procs`;

    // Single CPU figure using Activity Monitor's per-core convention
    const dispCpu = smoothedTotals.cpu ?? Number(t.cpuPercent || 0);
    sumCpuVal.textContent = formatCpu(dispCpu);
    sumCpuMeta.textContent = `Per-core · ${snap.logicalCpus || 1} cores`;

    const dispNet = smoothedTotals.net ?? Number(t.networkRateBps || 0);
    const dispRx = smoothedTotals.netRx ?? Number(t.networkRxRateBps || 0);
    const dispTx = smoothedTotals.netTx ?? Number(t.networkTxRateBps || 0);
    sumNetVal.textContent = formatRate(dispNet);
    if (t.networkSource === 'kernel') {
      sumNetMeta.textContent = `↓ ${formatRate(dispRx)} · ↑ ${formatRate(dispTx)}`;
    } else {
      sumNetMeta.textContent = `Page estimate · ${formatBytes(t.networkTotalBytes || 0)}`;
    }

    const dispDisk = smoothedTotals.disk ?? Number(t.diskRateBps || 0);
    sumDiskVal.textContent = formatRate(dispDisk);
    sumDiskMeta.textContent = t.cacheLimitBytes > 0
      ? `Cache ${formatBytes(t.cacheBytes || 0)} / ${formatBytes(t.cacheLimitBytes)}`
      : `Cache ${formatBytes(t.cacheBytes || 0)}`;

    // Summary strip sparklines
    const graphs = summaryStripEl.querySelectorAll('.perf-summary-graph[data-graph]');
    for (const box of graphs) {
      const m = box.dataset.graph;
      const cfg = metricConfig(m);
      renderInteractiveGraph(box, cfg.series, {
        height: 30,
        formatVal: cfg.format,
        showAxes: false,
        gradKey: `sum_${m}`,
        minCeiling: cfg.minCeiling,
      });
    }

    // Selected expanded graph
    for (const cell of summaryStripEl.querySelectorAll('.perf-summary-cell[data-metric]')) {
      const isSel = cell.dataset.metric === selectedSummaryMetric;
      cell.classList.toggle('is-selected', isSel);
      cell.setAttribute('aria-pressed', String(isSel));
    }
    if (selectedSummaryMetric) {
      const cfg = metricConfig(selectedSummaryMetric);
      detailGraphEl.hidden = false;
      detailTitleEl.textContent = cfg.title;
      const pts = sliceSeriesForRange(cfg.series, snap.timestampMs || Date.now());
      const peak = pts.length ? Math.max(...pts.map((p) => p.val)) : 0;
      const avg = pts.length ? pts.reduce((a, b) => a + b.val, 0) / pts.length : 0;
      const rangeLbl = rangeSecs === 60 ? '1 min' : `${rangeSecs / 60} min`;
      detailStatsEl.textContent = `Last ${rangeLbl} · Peak ${cfg.format(peak)} · Average ${cfg.format(avg)}`;
      renderInteractiveGraph(detailCanvasEl, cfg.series, {
        height: 104,
        formatVal: cfg.format,
        showAxes: true,
        gradKey: `detail_${selectedSummaryMetric}`,
        minCeiling: cfg.minCeiling,
      });
    } else {
      detailGraphEl.hidden = true;
    }

    // Update overflow menu items
    if (sleepIdleItem) {
      const n = Number(c.sleepableTabs || 0);
      sleepIdleItem.textContent = n > 0 ? `Sleep idle tabs (${n})` : 'Sleep idle tabs';
      sleepIdleItem.disabled = n === 0;
    }
  }

  function renderSustainedAlert(snap) {
    const procs = Array.isArray(snap.processes) ? snap.processes : [];
    const flagged = procs
      .filter((p) => Boolean(p.highUseWarning))
      .sort((a, b) => (b.cpuPercent || 0) - (a.cpuPercent || 0));

    if (!flagged.length) {
      alertBarEl.hidden = true;
      return;
    }

    const top = flagged[0];
    const sm = getSmoothedRow(top);
    const extra = flagged.length > 1 ? ` (+${flagged.length - 1} more)` : '';
    alertTextEl.textContent = `${top.name} is using ${formatCpu(sm.cpu)} CPU for ${top.highCpuSecs}s${extra}.`;
    alertActionsEl.replaceChildren();

    const inspectBtn = document.createElement('button');
    inspectBtn.type = 'button';
    inspectBtn.className = 'perf-action-btn';
    inspectBtn.textContent = 'Select';
    inspectBtn.addEventListener('click', () => {
      selectedRowKey = top.id;
      renderAll();
    });
    alertActionsEl.appendChild(inspectBtn);

    if (top.canSleep && top.tabId) {
      const fixBtn = document.createElement('button');
      fixBtn.type = 'button';
      fixBtn.className = 'perf-action-btn is-danger-solid';
      fixBtn.textContent = 'Sleep tab';
      fixBtn.addEventListener('click', () => void runSleepTab(top.tabId));
      alertActionsEl.appendChild(fixBtn);
    } else if (top.canReload && top.tabId) {
      const fixBtn = document.createElement('button');
      fixBtn.type = 'button';
      fixBtn.className = 'perf-action-btn is-danger-solid';
      fixBtn.textContent = 'Reload tab';
      fixBtn.addEventListener('click', () => void runReloadRow(top));
      alertActionsEl.appendChild(fixBtn);
    } else if (top.canEnd) {
      const fixBtn = document.createElement('button');
      fixBtn.type = 'button';
      fixBtn.className = 'perf-action-btn is-danger-solid';
      fixBtn.textContent = top.endLabel || 'End process';
      fixBtn.addEventListener('click', () => openEndConfirmation(top));
      alertActionsEl.appendChild(fixBtn);
    }

    alertBarEl.hidden = false;
  }

  function sortProcesses(procs) {
    const mult = sortDir === 'asc' ? 1 : -1;
    const valOrNeg = (v) => (v == null || !Number.isFinite(v) ? -1 : v);

    return [...procs].sort((a, b) => {
      const sa = getSmoothedRow(a);
      const sb = getSmoothedRow(b);
      let cmp = 0;
      if (sortCol === 'name') {
        cmp = String(a.name || '').localeCompare(String(b.name || ''));
      } else if (sortCol === 'memory') {
        cmp = valOrNeg(a.ramBytes) - valOrNeg(b.ramBytes);
      } else if (sortCol === 'cpu') {
        cmp = valOrNeg(sa.cpu) - valOrNeg(sb.cpu);
      } else if (sortCol === 'network') {
        cmp = valOrNeg(sa.net) - valOrNeg(sb.net);
      } else if (sortCol === 'state') {
        cmp = String(a.state || '').localeCompare(String(b.state || ''));
      }
      if (cmp !== 0) return cmp * mult;
      // Tie-breaker: Memory descending then Name
      const ramDiff = valOrNeg(b.ramBytes) - valOrNeg(a.ramBytes);
      if (ramDiff !== 0) return ramDiff;
      return String(a.name || '').localeCompare(String(b.name || ''));
    });
  }

  function getOrderedProcesses(snap) {
    const all = Array.isArray(snap.processes) ? snap.processes : [];
    const q = String(filterInput?.value || '').trim().toLowerCase();
    const filtered = !q
      ? all
      : all.filter((p) => {
          const hay = `${p.name} ${p.subtitle} ${p.state} ${p.pid || ''}`.toLowerCase();
          if (hay.includes(q)) return true;
          if (Array.isArray(p.children)) {
            return p.children.some((ch) =>
              `${ch.title} ${ch.host} ${ch.url} ${ch.state}`.toLowerCase().includes(q)
            );
          }
          return false;
        });

    if (pointerOverTable && Array.isArray(frozenOrderIds)) {
      const byId = new Map(filtered.map((p) => [p.id, p]));
      const ordered = [];
      for (const id of frozenOrderIds) {
        const found = byId.get(id);
        if (found) {
          ordered.push(found);
          byId.delete(id);
        }
      }
      for (const leftover of sortProcesses(Array.from(byId.values()))) {
        ordered.push(leftover);
      }
      return ordered;
    }

    const sorted = sortProcesses(filtered);
    frozenOrderIds = sorted.map((p) => p.id);
    return sorted;
  }

  function updateColumnHeaders() {
    for (const btn of tableHeadEl.querySelectorAll('.perf-col-btn[data-sort]')) {
      const col = btn.dataset.sort;
      const isSorted = col === sortCol;
      btn.classList.toggle('is-sorted', isSorted);
      const base = col.charAt(0).toUpperCase() + col.slice(1);
      const label = col === 'cpu' ? 'CPU' : base;
      btn.textContent = isSorted ? `${label} ${sortDir === 'asc' ? '↑' : '↓'}` : label;
    }
  }

  function renderProcessTable(snap) {
    updateColumnHeaders();
    const ordered = getOrderedProcesses(snap);
    const totalCount = Array.isArray(snap.processes) ? snap.processes.length : 0;
    tableMetaEl.textContent = ordered.length === totalCount
      ? `${totalCount} ${totalCount === 1 ? 'item' : 'items'}`
      : `${ordered.length} of ${totalCount}`;
    freezeHintEl.hidden = !pointerOverTable;

    visibleFlatKeys = [];
    tableBodyEl.replaceChildren();

    if (!ordered.length) {
      tableEmptyEl.hidden = false;
      tableBodyEl.appendChild(tableEmptyEl);
      return;
    }

    const frag = document.createDocumentFragment();

    for (const proc of ordered) {
      const sm = getSmoothedRow(proc);
      const isGroup = proc.kind === 'tab_group' && Array.isArray(proc.children) && proc.children.length > 0;
      const isExpanded = isGroup && expandedGroups.has(proc.id);
      const isSelected = selectedRowKey === proc.id;

      visibleFlatKeys.push(proc.id);

      const row = document.createElement('div');
      row.className = `perf-row${isSelected ? ' is-selected' : ''}${proc.stateTone === 'muted' ? ' is-muted' : ''}`;
      row.setAttribute('role', 'row');
      row.dataset.rowKey = proc.id;

      // 1. Name
      const nameCell = document.createElement('div');
      nameCell.className = 'perf-name-cell';
      if (isGroup) {
        const disc = document.createElement('button');
        disc.type = 'button';
        disc.className = `perf-disclosure${isExpanded ? ' is-open' : ''}`;
        disc.setAttribute('aria-label', isExpanded ? 'Collapse shared process' : 'Expand shared process');
        disc.innerHTML = '<svg width="10" height="10" viewBox="0 0 16 16" fill="currentColor"><path d="M6 3.5L11.5 8 6 12.5z"/></svg>';
        disc.addEventListener('click', (e) => {
          e.stopPropagation();
          if (expandedGroups.has(proc.id)) expandedGroups.delete(proc.id);
          else expandedGroups.add(proc.id);
          renderProcessTable(lastSnap);
        });
        nameCell.appendChild(disc);
      }

      const iconWrap = document.createElement('span');
      iconWrap.className = 'perf-row-icon';
      iconWrap.appendChild(makeKindIcon(proc.kind, proc.favicon));
      nameCell.appendChild(iconWrap);

      const textWrap = document.createElement('div');
      textWrap.className = 'perf-name-text';
      const titleEl = document.createElement('span');
      titleEl.className = 'perf-name-title';
      titleEl.textContent = proc.name;
      const subEl = document.createElement('span');
      subEl.className = 'perf-name-sub';
      subEl.textContent = proc.subtitle;
      textWrap.append(titleEl, subEl);
      nameCell.appendChild(textWrap);

      // 2. Memory
      const memCell = document.createElement('div');
      memCell.className = 'perf-num-cell';
      if (proc.metricsUnavailable) {
        memCell.textContent = 'Unavailable';
        memCell.classList.add('is-muted');
      } else if (proc.ramBytes == null) {
        memCell.textContent = '—';
        memCell.classList.add('is-muted');
      } else if (proc.state === 'Sleeping') {
        memCell.textContent = '0 B';
        memCell.classList.add('is-muted');
      } else {
        memCell.textContent = formatBytes(proc.ramBytes);
      }

      // 3. CPU
      const cpuCell = document.createElement('div');
      cpuCell.className = 'perf-num-cell';
      if (proc.metricsUnavailable) {
        cpuCell.textContent = 'Unavailable';
        cpuCell.classList.add('is-muted');
      } else if (sm.cpu == null) {
        cpuCell.textContent = '—';
        cpuCell.classList.add('is-muted');
      } else {
        cpuCell.textContent = formatCpu(sm.cpu);
        if (proc.highUseWarning) cpuCell.classList.add('is-danger');
      }

      // 4. Network
      const netCell = document.createElement('div');
      netCell.className = 'perf-num-cell';
      if (proc.metricsUnavailable && proc.networkRateBps == null) {
        netCell.textContent = 'Unavailable';
        netCell.classList.add('is-muted');
      } else if (sm.net == null) {
        netCell.textContent = '—';
        netCell.classList.add('is-muted');
      } else {
        netCell.textContent = formatRate(sm.net);
        if (sm.net < 1) netCell.classList.add('is-muted');
      }

      // 5. State
      const stateCell = document.createElement('div');
      stateCell.className = `perf-state-cell is-${proc.stateTone || 'normal'}`;
      if (proc.stateTone === 'danger' || proc.stateTone === 'warn') {
        const dot = document.createElement('span');
        dot.className = 'perf-state-dot';
        stateCell.appendChild(dot);
      }
      const stateTxt = document.createElement('span');
      stateTxt.textContent = proc.state;
      stateCell.appendChild(stateTxt);

      row.append(nameCell, memCell, cpuCell, netCell, stateCell);
      row.addEventListener('click', () => {
        selectedRowKey = proc.id;
        renderProcessTable(lastSnap);
        renderInspector(lastSnap);
      });
      row.addEventListener('dblclick', () => {
        if (isGroup) {
          if (expandedGroups.has(proc.id)) expandedGroups.delete(proc.id);
          else expandedGroups.add(proc.id);
          renderProcessTable(lastSnap);
        } else if (proc.tabId) {
          void invoke('chrome_switch_tab', { tabId: proc.tabId }).catch(() => {});
        }
      });
      frag.appendChild(row);

      // Expanded child tabs inside a shared WebContent process (NO split/duplicated RAM/CPU!)
      if (isExpanded) {
        for (const ch of proc.children) {
          const childKey = `child:${proc.id}:${ch.tabId}`;
          visibleFlatKeys.push(childKey);
          const chSelected = selectedRowKey === childKey;

          const chRow = document.createElement('div');
          chRow.className = `perf-row is-child${chSelected ? ' is-selected' : ''}`;
          chRow.setAttribute('role', 'row');
          chRow.dataset.rowKey = childKey;

          const chName = document.createElement('div');
          chName.className = 'perf-name-cell';
          const chIcon = document.createElement('span');
          chIcon.className = 'perf-row-icon';
          chIcon.appendChild(makeKindIcon('tab', ch.favicon));
          const chText = document.createElement('div');
          chText.className = 'perf-name-text';
          const chTitle = document.createElement('span');
          chTitle.className = 'perf-name-title';
          chTitle.textContent = ch.title;
          const chSub = document.createElement('span');
          chSub.className = 'perf-name-sub';
          chSub.textContent = ch.host;
          chText.append(chTitle, chSub);
          chName.append(chIcon, chText);

          const chMem = document.createElement('div');
          chMem.className = 'perf-num-cell is-muted';
          chMem.textContent = 'Shared';
          chMem.title = 'Memory is reported on the shared process row above';

          const chCpu = document.createElement('div');
          chCpu.className = 'perf-num-cell is-muted';
          chCpu.textContent = 'Shared';
          chCpu.title = 'CPU is reported on the shared process row above';

          const chNet = document.createElement('div');
          chNet.className = 'perf-num-cell';
          chNet.textContent = formatRate(ch.networkRateBps || 0);
          if ((ch.networkRateBps || 0) < 1) chNet.classList.add('is-muted');

          const chState = document.createElement('div');
          chState.className = `perf-state-cell is-${ch.stateTone || 'normal'}`;
          chState.textContent = ch.state;

          chRow.append(chName, chMem, chCpu, chNet, chState);
          chRow.addEventListener('click', () => {
            selectedRowKey = childKey;
            renderProcessTable(lastSnap);
            renderInspector(lastSnap);
          });
          chRow.addEventListener('dblclick', () => {
            void invoke('chrome_switch_tab', { tabId: ch.tabId }).catch(() => {});
          });
          frag.appendChild(chRow);
        }
      }
    }

    tableBodyEl.appendChild(frag);
  }

  function resolveSelection(snap) {
    if (!snap || !selectedRowKey) return null;
    const procs = Array.isArray(snap.processes) ? snap.processes : [];
    if (selectedRowKey.startsWith('child:')) {
      const rest = selectedRowKey.slice('child:'.length);
      const lastColon = rest.lastIndexOf(':');
      if (lastColon > 0) {
        const groupId = rest.slice(0, lastColon);
        const tabId = rest.slice(lastColon + 1);
        const parent = procs.find((p) => p.id === groupId);
        const child = parent?.children?.find((c) => c.tabId === tabId);
        if (parent && child) return { type: 'child', parent, child };
      }
      return null;
    }
    const proc = procs.find((p) => p.id === selectedRowKey);
    return proc ? { type: 'process', proc } : null;
  }

  function renderInspector(snap) {
    const sel = resolveSelection(snap);
    if (!sel) {
      inspEmptyEl.hidden = false;
      inspContentEl.hidden = true;
      return;
    }

    inspEmptyEl.hidden = true;
    inspContentEl.hidden = false;

    if (sel.type === 'child') {
      const { parent, child } = sel;
      inspIconEl.replaceChildren(makeKindIcon('tab', child.favicon));
      inspNameEl.textContent = child.title;
      inspSubEl.textContent = `${child.url || child.host} · Shared process (PID ${parent.pid})`;

      inspWarningEl.hidden = !parent.highUseWarning;
      if (parent.highUseWarning) {
        inspWarningEl.textContent = `${parent.highUseWarning} on shared PID ${parent.pid}.`;
      }

      inspReloadBtn.hidden = false;
      inspReloadBtn.disabled = false;
      inspReloadBtn.textContent = 'Reload';

      inspSleepBtn.hidden = false;
      inspSleepBtn.disabled = !child.canSleep;
      inspSleepBtn.textContent = 'Sleep tab';
      inspSleepBtn.title = child.canSleep ? 'Unload this tab to free memory' : (child.sleepBlockReason || '');

      inspEndBtn.hidden = false;
      inspEndBtn.disabled = false;
      inspEndBtn.textContent = 'End process';

      inspActionNoteEl.hidden = child.canSleep || !child.sleepBlockReason;
      inspActionNoteEl.textContent = child.sleepBlockReason ? `Cannot sleep: ${child.sleepBlockReason}` : '';

      inspPidEl.textContent = parent.pid ? `${parent.pid} (shared)` : 'Unavailable';
      inspMemEl.textContent = parent.ramBytes != null ? `${formatBytes(parent.ramBytes)} (process total)` : 'Unavailable';
      inspCpuEl.textContent = parent.cpuPercent != null ? `${formatCpu(getSmoothedRow(parent).cpu)} (process total)` : 'Unavailable';
      inspNetEl.textContent = `${formatRate(child.networkRateBps)} · ${formatBytes(child.networkTotalBytes)} (estimated)`;
      inspDiskEl.textContent = parent.diskTotalBytes != null
        ? `${formatRate((parent.diskReadRateBps || 0) + (parent.diskWriteRateBps || 0))} · ${formatBytes(parent.diskTotalBytes)}`
        : 'Unavailable';
      inspStateEl.textContent = child.state;

      const hist = procHistory.get(parent.id);
      if (hist && hist.mem.length > 0) {
        inspGraphsEl.hidden = false;
        inspMemHistValEl.textContent = formatBytes(parent.ramBytes || 0);
        inspCpuHistValEl.textContent = formatCpu(getSmoothedRow(parent).cpu || 0);
        renderInteractiveGraph(inspMemGraphEl, hist.mem, {
          height: 46,
          formatVal: formatBytes,
          gradKey: 'insp_mem',
          minCeiling: 32 * 1024 * 1024,
        });
        renderInteractiveGraph(inspCpuGraphEl, hist.cpu, {
          height: 46,
          formatVal: formatCpu,
          gradKey: 'insp_cpu',
          minCeiling: 10,
        });
      } else {
        inspGraphsEl.hidden = true;
      }
      inspUnavailEl.hidden = false;
      inspUnavailEl.textContent = `This tab shares WebContent process ${parent.pid} with ${parent.children.length - 1} other tab(s). Memory and CPU reflect the shared process without splitting.`;
      return;
    }

    const { proc } = sel;
    const sm = getSmoothedRow(proc);
    inspIconEl.replaceChildren(makeKindIcon(proc.kind, proc.favicon));
    inspNameEl.textContent = proc.name;
    inspSubEl.textContent = proc.subtitle;

    inspWarningEl.hidden = !proc.highUseWarning;
    if (proc.highUseWarning) {
      inspWarningEl.textContent = `${proc.highUseWarning}.`;
    }

    // Actions
    inspReloadBtn.hidden = !proc.canReload;
    inspReloadBtn.disabled = !proc.canReload;
    inspReloadBtn.textContent = proc.kind === 'extension' ? 'Reload extension' : 'Reload';

    const showSleep = proc.kind === 'tab' || proc.kind === 'tab_group';
    inspSleepBtn.hidden = !showSleep;
    inspSleepBtn.disabled = !proc.canSleep;
    inspSleepBtn.textContent = proc.kind === 'tab_group' ? 'Sleep eligible tabs' : 'Sleep tab';
    inspSleepBtn.title = proc.canSleep ? 'Unload tab to free memory' : (proc.sleepBlockReason || '');

    inspEndBtn.hidden = false;
    inspEndBtn.disabled = !proc.canEnd;
    inspEndBtn.textContent = proc.endLabel || 'End process';

    if (showSleep && !proc.canSleep && proc.sleepBlockReason) {
      inspActionNoteEl.hidden = false;
      inspActionNoteEl.textContent = `Cannot sleep: ${proc.sleepBlockReason}`;
    } else if (!proc.canEnd && (proc.kind === 'browser' || proc.kind === 'ui')) {
      inspActionNoteEl.hidden = false;
      inspActionNoteEl.textContent = 'Core browser processes cannot be ended.';
    } else {
      inspActionNoteEl.hidden = true;
    }

    // KV fields
    inspPidEl.textContent = proc.pid ? String(proc.pid) : (proc.state === 'Sleeping' ? 'Unloaded' : 'Unavailable');
    inspMemEl.textContent = proc.metricsUnavailable
      ? 'Unavailable'
      : (proc.ramBytes != null ? formatBytes(proc.ramBytes) : '—');
    inspCpuEl.textContent = proc.metricsUnavailable
      ? 'Unavailable'
      : (sm.cpu != null ? formatCpu(sm.cpu) : '—');

    if (proc.metricsUnavailable && proc.networkRateBps == null) {
      inspNetEl.textContent = 'Unavailable';
    } else if (sm.net != null) {
      const tot = proc.networkTotalBytes != null ? ` · ${formatBytes(proc.networkTotalBytes)}` : '';
      const est = proc.networkEstimated ? ' (est.)' : '';
      inspNetEl.textContent = `${formatRate(sm.net)}${tot}${est}`;
    } else {
      inspNetEl.textContent = '—';
    }

    if (proc.diskTotalBytes != null) {
      const rate = (proc.diskReadRateBps || 0) + (proc.diskWriteRateBps || 0);
      inspDiskEl.textContent = `${formatRate(rate)} · ${formatBytes(proc.diskTotalBytes)}`;
    } else {
      inspDiskEl.textContent = proc.metricsUnavailable ? 'Unavailable' : '—';
    }

    inspStateEl.textContent = proc.state;

    // Per-process history graphs
    const hist = procHistory.get(proc.id);
    if (!proc.metricsUnavailable && hist && hist.mem.length > 0 && proc.pid != null) {
      inspGraphsEl.hidden = false;
      inspMemHistValEl.textContent = formatBytes(proc.ramBytes || 0);
      inspCpuHistValEl.textContent = formatCpu(sm.cpu || 0);
      renderInteractiveGraph(inspMemGraphEl, hist.mem, {
        height: 46,
        formatVal: formatBytes,
        gradKey: 'insp_mem',
        minCeiling: 32 * 1024 * 1024,
      });
      renderInteractiveGraph(inspCpuGraphEl, hist.cpu, {
        height: 46,
        formatVal: formatCpu,
        gradKey: 'insp_cpu',
        minCeiling: 10,
      });
    } else {
      inspGraphsEl.hidden = true;
    }

    if (proc.unavailableReason) {
      inspUnavailEl.hidden = false;
      inspUnavailEl.textContent = proc.unavailableReason;
    } else {
      inspUnavailEl.hidden = true;
    }
  }

  function renderAll() {
    if (!lastSnap) return;
    renderSummary(lastSnap);
    renderSustainedAlert(lastSnap);
    renderProcessTable(lastSnap);
    renderInspector(lastSnap);
  }

  function ingestSnapshot(snap) {
    lastSnap = snap;
    const nowMs = Number(snap.timestampMs || Date.now());
    const t = snap.totals || {};

    smoothedTotals.cpu = smooth(smoothedTotals.cpu, Number(t.cpuPercent || 0), 0.05);
    smoothedTotals.net = smooth(smoothedTotals.net, Number(t.networkRateBps || 0), 1);
    smoothedTotals.netRx = smooth(smoothedTotals.netRx, Number(t.networkRxRateBps || 0), 1);
    smoothedTotals.netTx = smooth(smoothedTotals.netTx, Number(t.networkTxRateBps || 0), 1);
    smoothedTotals.disk = smooth(smoothedTotals.disk, Number(t.diskRateBps || 0), 1);

    summaryHistory.memory.push({ ts: nowMs, val: Number(t.ramBytes || 0) });
    summaryHistory.cpu.push({ ts: nowMs, val: smoothedTotals.cpu });
    summaryHistory.network.push({ ts: nowMs, val: smoothedTotals.net });
    summaryHistory.disk.push({ ts: nowMs, val: smoothedTotals.disk });
    trimSeries(summaryHistory.memory, nowMs);
    trimSeries(summaryHistory.cpu, nowMs);
    trimSeries(summaryHistory.network, nowMs);
    trimSeries(summaryHistory.disk, nowMs);

    const activeIds = new Set();
    for (const proc of snap.processes || []) {
      activeIds.add(proc.id);
      const prev = smoothedRows.get(proc.id);
      const smCpu = proc.cpuPercent == null ? null : smooth(prev?.cpu, Number(proc.cpuPercent), 0.05);
      const smNet = proc.networkRateBps == null ? null : smooth(prev?.net, Number(proc.networkRateBps), 1);
      smoothedRows.set(proc.id, { cpu: smCpu, net: smNet });

      if (proc.pid != null && proc.ramBytes != null && !proc.metricsUnavailable) {
        let ph = procHistory.get(proc.id);
        if (!ph) {
          ph = { mem: [], cpu: [] };
          procHistory.set(proc.id, ph);
        }
        ph.mem.push({ ts: nowMs, val: Number(proc.ramBytes) });
        ph.cpu.push({ ts: nowMs, val: smCpu ?? 0 });
        trimSeries(ph.mem, nowMs);
        trimSeries(ph.cpu, nowMs);
      }
    }
    for (const id of Array.from(smoothedRows.keys())) {
      if (!activeIds.has(id)) smoothedRows.delete(id);
    }
    for (const id of Array.from(procHistory.keys())) {
      if (!activeIds.has(id)) procHistory.delete(id);
    }

    // Default-select the top process once on first load
    if (!selectedRowKey && snap.processes?.length) {
      const sorted = sortProcesses(snap.processes);
      if (sorted[0]) selectedRowKey = sorted[0].id;
    }

    renderAll();
  }

  async function sampleNow() {
    if (inFlight) return;
    inFlight = true;
    try {
      const snap = await invoke('chrome_get_performance_snapshot');
      ingestSnapshot(snap);
    } catch (err) {
      console.error('Performance snapshot error:', err);
    } finally {
      inFlight = false;
    }
  }

  let windowHidden = false;

  function syncPolling() {
    clearInterval(pollTimer);
    pollTimer = null;
    const active = !paused && !document.hidden && !windowHidden;
    pauseBtn.textContent = paused ? 'Resume' : 'Pause';
    pauseBtn.setAttribute('aria-pressed', String(paused));
    pauseBtn.classList.toggle('is-active', paused);
    statusTextEl.textContent = paused ? 'Paused' : 'Live';
    statusTextEl.classList.toggle('is-paused', paused);

    if (active) {
      pollTimer = setInterval(() => {
        if (!paused && !document.hidden && !windowHidden) void sampleNow();
      }, POLL_MS);
    } else {
      // Stop background nettop helper immediately when hidden or paused.
      void invoke('chrome_stop_performance_monitor').catch(() => {});
    }
  }

  // ── Actions ──
  async function runSleepTab(tabId) {
    try {
      await invoke('chrome_sleep_tab', { tabId });
      showToast('Tab put to sleep');
      await sampleNow();
    } catch (err) {
      showToast(String(err), true);
    }
  }

  async function runReloadRow(proc) {
    try {
      if (proc.kind === 'extension' && proc.extensionId) {
        await invoke('chrome_reload_web_extension', { id: proc.extensionId });
        showToast(`Reloaded ${proc.name}`);
      } else if (proc.kind === 'tab_group' && proc.children?.length) {
        for (const ch of proc.children) {
          await invoke('chrome_reload_tab', { tabId: ch.tabId });
        }
        showToast(`Reloaded ${proc.children.length} tabs`);
      } else if (proc.tabId) {
        await invoke('chrome_reload_tab', { tabId: proc.tabId });
        showToast(`Reloaded ${proc.name}`);
      }
      await sampleNow();
    } catch (err) {
      showToast(String(err), true);
    }
  }

  function openEndConfirmation(proc, childTab = null) {
    if (!confirmBackdrop) return;
    if (childTab) {
      confirmTitleEl.textContent = `End shared process (PID ${proc.pid})?`;
      confirmBodyEl.textContent = `This ends PID ${proc.pid}, which is shared by ${proc.children.length} tabs including “${childTab.title}”. Unsaved work in those tabs may be lost.`;
      confirmOkBtn.textContent = 'End process';
      pendingConfirmAction = async () => {
        await invoke('chrome_end_performance_process', {
          pid: proc.pid,
          kind: 'tab_group',
          tabIds: proc.children.map((c) => c.tabId),
          extensionId: null,
        });
        showToast(`Ended process ${proc.pid}`);
        await sampleNow();
      };
    } else if (proc.kind === 'extension') {
      confirmTitleEl.textContent = `Disable “${proc.name}”?`;
      confirmBodyEl.textContent = 'This disables the extension and unloads its background worker until you re-enable it in Extensions.';
      confirmOkBtn.textContent = 'Disable extension';
      pendingConfirmAction = async () => {
        await invoke('chrome_end_performance_process', {
          pid: null,
          kind: 'extension',
          tabIds: null,
          extensionId: proc.extensionId,
        });
        showToast(`Disabled ${proc.name}`);
        await sampleNow();
      };
    } else if (proc.kind === 'tab_group') {
      confirmTitleEl.textContent = `End shared process (PID ${proc.pid})?`;
      confirmBodyEl.textContent = `Ending PID ${proc.pid} will terminate ${proc.children.length} tabs sharing this process. You can reload them afterward.`;
      confirmOkBtn.textContent = 'End process';
      pendingConfirmAction = async () => {
        await invoke('chrome_end_performance_process', {
          pid: proc.pid,
          kind: 'tab_group',
          tabIds: proc.children.map((c) => c.tabId),
          extensionId: null,
        });
        showToast(`Ended process ${proc.pid}`);
        await sampleNow();
      };
    } else if (proc.kind === 'tab' && !proc.pid) {
      confirmTitleEl.textContent = `Close “${proc.name}”?`;
      confirmBodyEl.textContent = 'This tab is not running in an active web process and will be closed.';
      confirmOkBtn.textContent = 'Close tab';
      pendingConfirmAction = async () => {
        await invoke('chrome_end_performance_process', {
          pid: null,
          kind: 'tab',
          tabIds: proc.tabId ? [proc.tabId] : [],
          extensionId: null,
        });
        showToast(`Closed ${proc.name}`);
        await sampleNow();
      };
    } else {
      const pidTxt = proc.pid ? ` (PID ${proc.pid})` : '';
      confirmTitleEl.textContent = `End “${proc.name}”${pidTxt}?`;
      confirmBodyEl.textContent = proc.kind === 'tab'
        ? 'Ending this web process frees its memory immediately. Unsaved page data may be lost; you can reload the tab afterward.'
        : 'Ending this WebKit process will terminate it immediately. WebKit will restart it automatically when needed.';
      confirmOkBtn.textContent = 'End process';
      pendingConfirmAction = async () => {
        await invoke('chrome_end_performance_process', {
          pid: proc.pid,
          kind: proc.kind,
          tabIds: proc.tabId ? [proc.tabId] : null,
          extensionId: null,
        });
        showToast(`Ended ${proc.name}`);
        await sampleNow();
      };
    }
    confirmBackdrop.hidden = false;
    confirmOkBtn.focus();
  }

  function closeConfirmModal() {
    confirmBackdrop.hidden = true;
    pendingConfirmAction = null;
  }

  function closeOverflowMenu() {
    overflowMenu.hidden = true;
    overflowBtn.setAttribute('aria-expanded', 'false');
  }

  // ── Event Listeners ──
  toolbarEl?.addEventListener('mousedown', (e) => {
    if (e.button !== 0 || !currentWindow) return;
    if (e.target.closest('button, input, a, .perf-menu')) return;
    currentWindow.startDragging().catch(() => {});
  });

  rangeGroupEl?.addEventListener('click', (e) => {
    const btn = e.target.closest('.perf-seg-btn[data-range]');
    if (!btn) return;
    rangeSecs = Number(btn.dataset.range) || 60;
    for (const b of rangeGroupEl.querySelectorAll('.perf-seg-btn')) {
      b.classList.toggle('is-active', b === btn);
    }
    renderAll();
  });

  pauseBtn?.addEventListener('click', () => {
    paused = !paused;
    syncPolling();
    if (!paused) void sampleNow();
  });

  overflowBtn?.addEventListener('click', (e) => {
    e.stopPropagation();
    const next = overflowMenu.hidden;
    overflowMenu.hidden = !next;
    overflowBtn.setAttribute('aria-expanded', String(next));
  });

  document.addEventListener('click', (e) => {
    if (!overflowMenu.hidden && !e.target.closest('.perf-overflow-wrap')) {
      closeOverflowMenu();
    }
  });

  clearCacheItem?.addEventListener('click', () => {
    closeOverflowMenu();
    void invoke('chrome_clear_site_data', { domain: null, cacheOnly: true })
      .then(() => {
        showToast('Disk and memory caches cleared');
        return sampleNow();
      })
      .catch((err) => showToast(String(err), true));
  });

  sleepIdleItem?.addEventListener('click', () => {
    closeOverflowMenu();
    void invoke('chrome_sleep_idle_tabs_now')
      .then((res) => {
        const n = Number(res?.slept || 0);
        showToast(n > 0 ? `Put ${n} idle ${n === 1 ? 'tab' : 'tabs'} to sleep` : 'No eligible idle tabs to sleep');
        return sampleNow();
      })
      .catch((err) => showToast(String(err), true));
  });

  refreshItem?.addEventListener('click', () => {
    closeOverflowMenu();
    void sampleNow();
  });

  summaryStripEl?.addEventListener('click', (e) => {
    const cell = e.target.closest('.perf-summary-cell[data-metric]');
    if (!cell) return;
    const metric = cell.dataset.metric;
    selectedSummaryMetric = selectedSummaryMetric === metric ? null : metric;
    renderAll();
  });

  detailCloseBtn?.addEventListener('click', () => {
    selectedSummaryMetric = null;
    renderAll();
  });

  tableHeadEl?.addEventListener('click', (e) => {
    const btn = e.target.closest('.perf-col-btn[data-sort]');
    if (!btn) return;
    const col = btn.dataset.sort;
    if (sortCol === col) {
      sortDir = sortDir === 'desc' ? 'asc' : 'desc';
    } else {
      sortCol = col;
      sortDir = col === 'name' || col === 'state' ? 'asc' : 'desc';
    }
    frozenOrderIds = null;
    if (lastSnap) renderProcessTable(lastSnap);
  });

  // Hold row order steady while pointer is over the process table
  tableBodyEl?.addEventListener('pointerenter', () => {
    pointerOverTable = true;
    freezeHintEl.hidden = false;
  });

  tableBodyEl?.addEventListener('pointerleave', () => {
    pointerOverTable = false;
    freezeHintEl.hidden = true;
    frozenOrderIds = null;
    if (lastSnap) renderProcessTable(lastSnap);
  });

  filterInput?.addEventListener('input', () => {
    frozenOrderIds = null;
    if (lastSnap) renderProcessTable(lastSnap);
  });

  // Inspector action buttons
  inspReloadBtn?.addEventListener('click', () => {
    const sel = resolveSelection(lastSnap);
    if (!sel) return;
    if (sel.type === 'child') {
      void invoke('chrome_reload_tab', { tabId: sel.child.tabId })
        .then(() => {
          showToast(`Reloaded ${sel.child.title}`);
          return sampleNow();
        })
        .catch((err) => showToast(String(err), true));
    } else {
      void runReloadRow(sel.proc);
    }
  });

  inspSleepBtn?.addEventListener('click', () => {
    const sel = resolveSelection(lastSnap);
    if (!sel) return;
    if (sel.type === 'child' && sel.child.canSleep) {
      void runSleepTab(sel.child.tabId);
    } else if (sel.type === 'process' && sel.proc.kind === 'tab' && sel.proc.tabId && sel.proc.canSleep) {
      void runSleepTab(sel.proc.tabId);
    } else if (sel.type === 'process' && sel.proc.kind === 'tab_group') {
      const targets = (sel.proc.children || []).filter((c) => c.canSleep);
      void (async () => {
        let slept = 0;
        for (const ch of targets) {
          try {
            await invoke('chrome_sleep_tab', { tabId: ch.tabId });
            slept++;
          } catch {}
        }
        showToast(slept > 0 ? `Put ${slept} ${slept === 1 ? 'tab' : 'tabs'} to sleep` : 'No eligible tabs to sleep');
        await sampleNow();
      })();
    }
  });

  inspEndBtn?.addEventListener('click', () => {
    const sel = resolveSelection(lastSnap);
    if (!sel) return;
    if (sel.type === 'child') {
      openEndConfirmation(sel.parent, sel.child);
    } else if (sel.proc.canEnd) {
      openEndConfirmation(sel.proc);
    }
  });

  confirmCancelBtn?.addEventListener('click', closeConfirmModal);
  confirmBackdrop?.addEventListener('click', (e) => {
    if (e.target === confirmBackdrop) closeConfirmModal();
  });
  confirmOkBtn?.addEventListener('click', () => {
    const fn = pendingConfirmAction;
    closeConfirmModal();
    if (fn) {
      void fn().catch((err) => showToast(String(err), true));
    }
  });

  // Keyboard navigation: arrows, Delete to end, Cmd+F to filter, Escape to dismiss
  window.addEventListener('keydown', (e) => {
    if (!confirmBackdrop.hidden) {
      if (e.key === 'Escape') {
        e.preventDefault();
        closeConfirmModal();
      } else if (e.key === 'Enter') {
        e.preventDefault();
        confirmOkBtn.click();
      }
      return;
    }

    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      filterInput?.focus();
      filterInput?.select();
      return;
    }

    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'r') {
      e.preventDefault();
      void sampleNow();
      return;
    }

    if (e.key === 'Escape') {
      if (!overflowMenu.hidden) {
        closeOverflowMenu();
      } else if (filterInput && filterInput.value) {
        filterInput.value = '';
        frozenOrderIds = null;
        if (lastSnap) renderProcessTable(lastSnap);
      } else if (selectedSummaryMetric) {
        selectedSummaryMetric = null;
        renderAll();
      }
      return;
    }

    const inInput = document.activeElement === filterInput;
    if (inInput) return;

    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      if (!visibleFlatKeys.length) return;
      e.preventDefault();
      const idx = visibleFlatKeys.indexOf(selectedRowKey);
      const nextIdx = e.key === 'ArrowDown'
        ? (idx < 0 ? 0 : Math.min(visibleFlatKeys.length - 1, idx + 1))
        : (idx <= 0 ? 0 : idx - 1);
      selectedRowKey = visibleFlatKeys[nextIdx];
      renderProcessTable(lastSnap);
      renderInspector(lastSnap);
      const rowEl = tableBodyEl.querySelector(`.perf-row[data-row-key="${CSS.escape(selectedRowKey)}"]`);
      rowEl?.scrollIntoView({ block: 'nearest' });
      return;
    }

    if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
      const sel = resolveSelection(lastSnap);
      if (sel?.type === 'process' && sel.proc.kind === 'tab_group') {
        e.preventDefault();
        if (e.key === 'ArrowRight') expandedGroups.add(sel.proc.id);
        else expandedGroups.delete(sel.proc.id);
        renderProcessTable(lastSnap);
      } else if (e.key === 'ArrowLeft' && sel?.type === 'child') {
        e.preventDefault();
        selectedRowKey = sel.parent.id;
        renderProcessTable(lastSnap);
        renderInspector(lastSnap);
      }
      return;
    }

    if (e.key === 'Delete' || e.key === 'Backspace') {
      const sel = resolveSelection(lastSnap);
      if (!sel) return;
      e.preventDefault();
      if (sel.type === 'child') {
        openEndConfirmation(sel.parent, sel.child);
      } else if (sel.proc.canEnd) {
        openEndConfirmation(sel.proc);
      }
    }
  });

  document.addEventListener('visibilitychange', () => {
    syncPolling();
    if (!document.hidden && !paused) void sampleNow();
  });

  window.addEventListener('resize', () => {
    if (lastSnap) renderAll();
  });

  void listen('performance-window-shown', () => {
    windowHidden = false;
    if (!paused) void sampleNow();
    syncPolling();
  });

  void listen('performance-window-hidden', () => {
    windowHidden = true;
    syncPolling();
  });

  syncPolling();
  void sampleNow();
})();
