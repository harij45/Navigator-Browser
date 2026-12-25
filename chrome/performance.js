(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const currentWindow = window.__TAURI__?.window?.getCurrentWindow?.();

  const SVG_NS = 'http://www.w3.org/2000/svg';
  const POLL_MS = 1500;
  const MAX_HISTORY = 48;
  const GAUGE_CIRC = 2 * Math.PI * 22; // r = 22
  const DONUT_CIRC = 2 * Math.PI * 58; // r = 58

  // DOM refs
  const headerEl = document.getElementById('perfHeader');
  const livePill = document.getElementById('perfLivePill');
  const liveText = document.getElementById('perfLiveText');
  const metaPill = document.getElementById('perfMetaPill');
  const sleepIdleBtn = document.getElementById('perfSleepIdleBtn');
  const clearCacheBtn = document.getElementById('perfClearCacheBtn');
  const pauseBtn = document.getElementById('perfPauseBtn');
  const refreshBtn = document.getElementById('perfRefreshBtn');

  const kpiRamVal = document.getElementById('kpiRamVal');
  const kpiRamSub = document.getElementById('kpiRamSub');
  const kpiRamPeak = document.getElementById('kpiRamPeak');
  const kpiRamArc = document.getElementById('kpiRamArc');
  const kpiRamPct = document.getElementById('kpiRamPct');
  const sparkRam = document.getElementById('sparkRam');

  const kpiCpuVal = document.getElementById('kpiCpuVal');
  const kpiCpuSub = document.getElementById('kpiCpuSub');
  const kpiCpuCores = document.getElementById('kpiCpuCores');
  const kpiCpuArc = document.getElementById('kpiCpuArc');
  const kpiCpuPct = document.getElementById('kpiCpuPct');
  const sparkCpu = document.getElementById('sparkCpu');

  const kpiNetRate = document.getElementById('kpiNetRate');
  const kpiNetSub = document.getElementById('kpiNetSub');
  const kpiNetDownloads = document.getElementById('kpiNetDownloads');
  const kpiNetTotal = document.getElementById('kpiNetTotal');
  const sparkNet = document.getElementById('sparkNet');

  const kpiWinCount = document.getElementById('kpiWinCount');
  const kpiTabsVal = document.getElementById('kpiTabsVal');
  const kpiTabsUnit = document.getElementById('kpiTabsUnit');
  const kpiTabsBar = document.getElementById('kpiTabsBar');
  const kpiDiskRate = document.getElementById('kpiDiskRate');
  const kpiCacheVal = document.getElementById('kpiCacheVal');

  const allocProcBadge = document.getElementById('allocProcBadge');
  const donutSvg = document.getElementById('perfDonutSvg');
  const donutCenterLabel = document.getElementById('donutCenterLabel');
  const donutCenterVal = document.getElementById('donutCenterVal');
  const donutCenterSub = document.getElementById('donutCenterSub');
  const legendEl = document.getElementById('perfLegend');
  const stackedBarEl = document.getElementById('perfStackedBar');

  const subExtBadge = document.getElementById('subExtBadge');
  const subsystemsGrid = document.getElementById('perfSubsystemsGrid');
  const extStrip = document.getElementById('perfExtStrip');

  const tabsCountBadge = document.getElementById('perfTabsCountBadge');
  const filterGroup = document.getElementById('perfFilterGroup');
  const sortGroup = document.getElementById('perfSortGroup');
  const tabSearchInput = document.getElementById('perfTabSearch');
  const tabsListEl = document.getElementById('perfTabsList');
  const tabsEmptyEl = document.getElementById('perfTabsEmpty');
  const toastEl = document.getElementById('perfToast');

  // State
  let paused = false;
  let inFlight = false;
  let pollTimer = null;
  let toastTimer = null;
  let lastSnap = null;
  let hoveredCategoryId = null;
  let activeFilter = 'all'; // 'all' | 'awake' | 'sleeping'
  let activeSort = 'ram'; // 'ram' | 'cpu' | 'network' | 'dom'
  let peakRamBytes = 0;

  const history = {
    ram: [],
    cpu: [],
    net: [],
  };

  function formatBytes(bytes) {
    const n = Number(bytes || 0);
    if (!Number.isFinite(n) || n <= 0) return '0 B';
    const units = ['B', 'KB', 'MB', 'GB', 'TB'];
    const idx = Math.min(units.length - 1, Math.floor(Math.log(n) / Math.log(1024)));
    const val = n / (1024 ** idx);
    if (idx === 0) return `${Math.round(val)} B`;
    if (val >= 100) return `${Math.round(val)} ${units[idx]}`;
    return `${val.toFixed(1)} ${units[idx]}`;
  }

  function formatRate(bps) {
    const n = Number(bps || 0);
    if (!Number.isFinite(n) || n < 1) return '0 B/s';
    return `${formatBytes(n)}/s`;
  }

  function formatCount(n) {
    const num = Number(n || 0);
    if (!Number.isFinite(num) || num <= 0) return '—';
    if (num >= 10000) return `${(num / 1000).toFixed(0)}k`;
    if (num >= 1000) return `${(num / 1000).toFixed(1)}k`;
    return String(Math.round(num));
  }

  function formatUptime(secs) {
    const s = Math.max(0, Math.floor(Number(secs || 0)));
    if (s < 60) return `${s}s`;
    const m = Math.floor(s / 60);
    if (m < 60) return `${m}m`;
    const h = Math.floor(m / 60);
    const rm = m % 60;
    return rm > 0 ? `${h}h ${rm}m` : `${h}h`;
  }

  function showToast(msg, isErr = false) {
    if (!toastEl) return;
    toastEl.textContent = msg;
    toastEl.classList.toggle('is-err', Boolean(isErr));
    toastEl.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      toastEl.hidden = true;
    }, 2400);
  }

  function pushHistory(arr, value) {
    arr.push(Number.isFinite(value) ? Math.max(0, value) : 0);
    if (arr.length > MAX_HISTORY) arr.shift();
  }

  function renderSparkline(svgEl, series, strokeColor, gradId) {
    if (!svgEl) return;
    const w = 180;
    const h = 34;
    const padTop = 4;
    const padBot = 2;
    const vals = series.length >= 2 ? series : [series[0] || 0, series[0] || 0];
    const maxVal = Math.max(1, ...vals) * 1.12;
    const step = w / Math.max(1, vals.length - 1);

    const pts = vals.map((v, i) => {
      const x = i * step;
      const ratio = Math.min(1, Math.max(0, v / maxVal));
      const y = h - padBot - ratio * (h - padTop - padBot);
      return [x, y];
    });

    const lineD = pts
      .map(([x, y], i) => `${i === 0 ? 'M' : 'L'}${x.toFixed(1)},${y.toFixed(1)}`)
      .join(' ');
    const areaD = `${lineD} L${w},${h} L0,${h} Z`;

    svgEl.replaceChildren();
    const defs = document.createElementNS(SVG_NS, 'defs');
    const grad = document.createElementNS(SVG_NS, 'linearGradient');
    grad.setAttribute('id', gradId);
    grad.setAttribute('x1', '0');
    grad.setAttribute('y1', '0');
    grad.setAttribute('x2', '0');
    grad.setAttribute('y2', '1');
    const stop1 = document.createElementNS(SVG_NS, 'stop');
    stop1.setAttribute('offset', '0%');
    stop1.setAttribute('stop-color', strokeColor);
    stop1.setAttribute('stop-opacity', '0.34');
    const stop2 = document.createElementNS(SVG_NS, 'stop');
    stop2.setAttribute('offset', '100%');
    stop2.setAttribute('stop-color', strokeColor);
    stop2.setAttribute('stop-opacity', '0.02');
    grad.append(stop1, stop2);
    defs.appendChild(grad);

    const area = document.createElementNS(SVG_NS, 'path');
    area.setAttribute('d', areaD);
    area.setAttribute('fill', `url(#${gradId})`);

    const line = document.createElementNS(SVG_NS, 'path');
    line.setAttribute('d', lineD);
    line.setAttribute('fill', 'none');
    line.setAttribute('stroke', strokeColor);
    line.setAttribute('stroke-width', '1.75');
    line.setAttribute('stroke-linejoin', 'round');
    line.setAttribute('stroke-linecap', 'round');

    const [lx, ly] = pts[pts.length - 1];
    const dot = document.createElementNS(SVG_NS, 'circle');
    dot.setAttribute('cx', lx.toFixed(1));
    dot.setAttribute('cy', ly.toFixed(1));
    dot.setAttribute('r', '2.5');
    dot.setAttribute('fill', strokeColor);

    svgEl.append(defs, area, line, dot);
  }

  function setGaugeArc(circleEl, pctEl, percent) {
    const clamped = Math.min(100, Math.max(0, Number(percent || 0)));
    if (circleEl) {
      const offset = GAUGE_CIRC * (1 - clamped / 100);
      circleEl.style.strokeDasharray = GAUGE_CIRC.toFixed(2);
      circleEl.style.strokeDashoffset = offset.toFixed(2);
    }
    if (pctEl) {
      pctEl.textContent = clamped >= 10 || clamped === 0 ? `${Math.round(clamped)}%` : `${clamped.toFixed(1)}%`;
    }
  }

  function updateDonutCenter(snap) {
    if (!snap) return;
    const totalRam = Math.max(1, Number(snap.totals?.ramBytes || 0));
    const cats = Array.isArray(snap.categories) ? snap.categories : [];
    const active = hoveredCategoryId ? cats.find(c => c.id === hoveredCategoryId) : null;
    if (active) {
      const share = (active.ramBytes / totalRam) * 100;
      if (donutCenterLabel) donutCenterLabel.textContent = active.label;
      if (donutCenterVal) donutCenterVal.textContent = formatBytes(active.ramBytes);
      if (donutCenterSub) {
        donutCenterSub.textContent = `${share.toFixed(1)}% · ${active.cpuPercent.toFixed(1)}% CPU`;
        donutCenterSub.style.color = active.color;
      }
    } else {
      if (donutCenterLabel) donutCenterLabel.textContent = 'Total RAM';
      if (donutCenterVal) donutCenterVal.textContent = formatBytes(snap.totals?.ramBytes || 0);
      if (donutCenterSub) {
        donutCenterSub.textContent = `${Number(snap.totals?.ramSystemPercent || 0).toFixed(1)}% of system`;
        donutCenterSub.style.color = '#38bdf8';
      }
    }
  }

  function syncHoverHighlight() {
    if (!lastSnap) return;
    updateDonutCenter(lastSnap);
    if (donutSvg) {
      for (const seg of donutSvg.querySelectorAll('.perf-donut-seg')) {
        const id = seg.dataset.catId;
        seg.classList.toggle('is-active', Boolean(hoveredCategoryId && id === hoveredCategoryId));
        seg.classList.toggle('is-dim', Boolean(hoveredCategoryId && id !== hoveredCategoryId));
      }
    }
    if (legendEl) {
      for (const row of legendEl.querySelectorAll('.perf-legend-row')) {
        row.classList.toggle('is-active', Boolean(hoveredCategoryId && row.dataset.catId === hoveredCategoryId));
      }
    }
    if (stackedBarEl) {
      for (const seg of stackedBarEl.querySelectorAll('.perf-stacked-seg')) {
        seg.style.opacity = hoveredCategoryId && seg.dataset.catId !== hoveredCategoryId ? '0.32' : '1';
      }
    }
  }

  function renderAllocation(snap) {
    const cats = Array.isArray(snap.categories) ? snap.categories : [];
    const totalRam = cats.reduce((acc, c) => acc + Number(c.ramBytes || 0), 0);
    const denom = Math.max(1, totalRam);

    if (allocProcBadge) {
      const pCount = Number(snap.totals?.processCount || 0);
      allocProcBadge.textContent = `${pCount} ${pCount === 1 ? 'process' : 'processes'}`;
    }

    // SVG Donut
    if (donutSvg) {
      donutSvg.replaceChildren();
      const track = document.createElementNS(SVG_NS, 'circle');
      track.setAttribute('cx', '80');
      track.setAttribute('cy', '80');
      track.setAttribute('r', '58');
      track.setAttribute('fill', 'none');
      track.setAttribute(
        'stroke',
        document.documentElement.dataset.theme === 'light'
          ? 'rgba(210,134,128,0.18)'
          : 'rgba(255,255,255,0.06)'
      );
      track.setAttribute('stroke-width', '18');
      donutSvg.appendChild(track);

      let offset = 0;
      const gap = 2.2;
      for (const cat of cats) {
        const bytes = Number(cat.ramBytes || 0);
        if (bytes <= 0) continue;
        const frac = bytes / denom;
        const len = Math.max(3, frac * DONUT_CIRC - gap);
        const seg = document.createElementNS(SVG_NS, 'circle');
        seg.setAttribute('class', 'perf-donut-seg');
        seg.setAttribute('cx', '80');
        seg.setAttribute('cy', '80');
        seg.setAttribute('r', '58');
        seg.setAttribute('stroke', cat.color || '#38bdf8');
        seg.setAttribute('stroke-dasharray', `${len.toFixed(2)} ${(DONUT_CIRC - len).toFixed(2)}`);
        seg.setAttribute('stroke-dashoffset', (-offset).toFixed(2));
        seg.dataset.catId = cat.id;
        seg.addEventListener('pointerenter', () => {
          hoveredCategoryId = cat.id;
          syncHoverHighlight();
        });
        seg.addEventListener('pointerleave', () => {
          hoveredCategoryId = null;
          syncHoverHighlight();
        });
        donutSvg.appendChild(seg);
        offset += frac * DONUT_CIRC;
      }
    }

    // Legend
    if (legendEl) {
      legendEl.replaceChildren();
      for (const cat of cats) {
        const bytes = Number(cat.ramBytes || 0);
        const pct = totalRam > 0 ? (bytes / totalRam) * 100 : 0;
        const row = document.createElement('div');
        row.className = 'perf-legend-row';
        row.dataset.catId = cat.id;
        row.title = `${cat.label}: ${cat.detail || ''} (${cat.cpuPercent.toFixed(1)}% CPU)`;

        const dot = document.createElement('span');
        dot.className = 'perf-legend-dot';
        dot.style.background = cat.color || '#38bdf8';

        const name = document.createElement('span');
        name.className = 'perf-legend-name';
        name.textContent = cat.label;

        const val = document.createElement('span');
        val.className = 'perf-legend-val';
        val.textContent = formatBytes(bytes);

        const pctEl = document.createElement('span');
        pctEl.className = 'perf-legend-pct';
        pctEl.textContent = `${pct.toFixed(0)}%`;

        row.append(dot, name, val, pctEl);
        row.addEventListener('pointerenter', () => {
          hoveredCategoryId = cat.id;
          syncHoverHighlight();
        });
        row.addEventListener('pointerleave', () => {
          hoveredCategoryId = null;
          syncHoverHighlight();
        });
        legendEl.appendChild(row);
      }
    }

    // Stacked Horizontal Bar
    if (stackedBarEl) {
      stackedBarEl.replaceChildren();
      for (const cat of cats) {
        const bytes = Number(cat.ramBytes || 0);
        if (bytes <= 0) continue;
        const pct = (bytes / denom) * 100;
        const seg = document.createElement('div');
        seg.className = 'perf-stacked-seg';
        seg.dataset.catId = cat.id;
        seg.style.width = `${Math.max(1.2, pct).toFixed(2)}%`;
        seg.style.background = cat.color || '#38bdf8';
        seg.title = `${cat.label}: ${formatBytes(bytes)} (${pct.toFixed(1)}%)`;
        stackedBarEl.appendChild(seg);
      }
    }

    syncHoverHighlight();
  }

  function renderSubsystems(snap) {
    const subs = Array.isArray(snap.subsystems) ? snap.subsystems : [];
    const exts = Array.isArray(snap.extensions) ? snap.extensions : [];
    const totalRam = Math.max(1, Number(snap.totals?.ramBytes || 0));

    if (subExtBadge) {
      const loaded = Number(snap.counts?.extensionsLoaded || 0);
      const total = Number(snap.counts?.extensionsTotal || 0);
      subExtBadge.textContent = total > 0 ? `${loaded}/${total} extensions` : 'No extensions';
    }

    if (subsystemsGrid) {
      subsystemsGrid.replaceChildren();
      for (const sub of subs) {
        const tile = document.createElement('div');
        tile.className = 'perf-sub-tile';
        tile.title = `${sub.name} — ${sub.role}`;

        const head = document.createElement('div');
        head.className = 'perf-sub-head';

        const nameWrap = document.createElement('div');
        nameWrap.className = 'perf-sub-name-wrap';
        const dot = document.createElement('span');
        dot.className = 'perf-sub-dot';
        dot.style.background = sub.color || '#38bdf8';
        const name = document.createElement('span');
        name.className = 'perf-sub-name';
        name.textContent = sub.name;
        nameWrap.append(dot, name);

        const ram = document.createElement('span');
        ram.className = 'perf-sub-ram';
        if (sub.id === 'extensions') {
          ram.textContent = sub.status;
        } else if (sub.id === 'helpers' && sub.ramBytes === 0) {
          ram.textContent = formatBytes(snap.totals?.cacheBytes || 0);
        } else {
          ram.textContent = formatBytes(sub.ramBytes);
        }
        head.append(nameWrap, ram);

        const meta = document.createElement('div');
        meta.className = 'perf-sub-meta';
        const status = document.createElement('span');
        status.className = 'perf-sub-status';
        const subNetRate = Number(sub.networkRateBps || 0);
        if (sub.id === 'extensions') {
          status.textContent = sub.role;
        } else if ((sub.id === 'networking' || sub.id === 'helpers') && subNetRate >= 512) {
          status.textContent = `${formatRate(subNetRate)} · ${sub.status}`;
        } else {
          status.textContent = sub.status;
        }
        const cpu = document.createElement('span');
        cpu.textContent = sub.id === 'extensions'
          ? ''
          : `${Number(sub.cpuPercent || 0).toFixed(1)}% CPU`;
        meta.append(status, cpu);

        const track = document.createElement('div');
        track.className = 'perf-sub-bar-track';
        const fill = document.createElement('div');
        fill.className = 'perf-sub-bar-fill';
        fill.style.background = sub.color || '#38bdf8';
        let barPct = 0;
        if (sub.id === 'extensions') {
          const total = Math.max(1, Number(snap.counts?.extensionsTotal || 0));
          barPct = (Number(snap.counts?.extensionsLoaded || 0) / total) * 100;
        } else if (sub.id === 'helpers' && sub.ramBytes === 0 && snap.totals?.cacheLimitBytes > 0) {
          barPct = Math.min(100, (Number(snap.totals?.cacheBytes || 0) / Number(snap.totals.cacheLimitBytes)) * 100);
        } else {
          barPct = Math.min(100, (Number(sub.ramBytes || 0) / totalRam) * 100);
        }
        fill.style.width = `${Math.max(barPct > 0 ? 3 : 0, barPct).toFixed(1)}%`;
        track.appendChild(fill);

        tile.append(head, meta, track);
        subsystemsGrid.appendChild(tile);
      }
    }

    if (extStrip) {
      extStrip.replaceChildren();
      extStrip.hidden = exts.length === 0;
      for (const ext of exts) {
        const chip = document.createElement('button');
        chip.type = 'button';
        chip.className = `perf-ext-chip${ext.loaded ? '' : ' is-off'}`;
        chip.textContent = ext.name || 'Extension';
        chip.title = ext.loaded
          ? `${ext.name} (Active) — click to reload and reclaim memory`
          : `${ext.name} (Inactive)`;
        chip.disabled = !ext.loaded;
        chip.addEventListener('click', () => {
          chip.disabled = true;
          void invoke('chrome_reload_web_extension', { id: ext.id })
            .then(() => showToast(`Reloaded ${ext.name || 'extension'}`))
            .catch(err => showToast(String(err), true))
            .finally(() => {
              chip.disabled = false;
            });
        });
        extStrip.appendChild(chip);
      }
    }
  }

  function renderTabsTable(snap) {
    if (!tabsListEl) return;
    const allTabs = Array.isArray(snap.tabs) ? snap.tabs : [];
    const q = String(tabSearchInput?.value || '').trim().toLowerCase();

    let list = allTabs.filter(t => {
      if (activeFilter === 'awake' && t.state !== 'active' && t.state !== 'live') return false;
      if (activeFilter === 'sleeping' && t.state !== 'sleeping') return false;
      if (q) {
        const hay = `${t.title || ''} ${t.host || ''} ${t.url || ''}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });

    list = [...list].sort((a, b) => {
      if (activeSort === 'cpu') {
        if (b.cpuPercent !== a.cpuPercent) return b.cpuPercent - a.cpuPercent;
      } else if (activeSort === 'network') {
        if (b.networkRateBps !== a.networkRateBps) return b.networkRateBps - a.networkRateBps;
        if (b.networkTotalBytes !== a.networkTotalBytes) return b.networkTotalBytes - a.networkTotalBytes;
      } else if (activeSort === 'dom') {
        if (b.domNodes !== a.domNodes) return b.domNodes - a.domNodes;
      }
      if (b.ramBytes !== a.ramBytes) return b.ramBytes - a.ramBytes;
      if (a.state === 'active' && b.state !== 'active') return -1;
      if (b.state === 'active' && a.state !== 'active') return 1;
      return String(a.title || '').localeCompare(String(b.title || ''));
    });

    if (tabsCountBadge) {
      tabsCountBadge.textContent = list.length === allTabs.length
        ? `${allTabs.length} ${allTabs.length === 1 ? 'tab' : 'tabs'}`
        : `${list.length} / ${allTabs.length} tabs`;
    }

    const maxTabRam = Math.max(1, ...allTabs.map(t => Number(t.ramBytes || 0)));

    tabsListEl.replaceChildren();
    if (!list.length) {
      if (tabsEmptyEl) {
        tabsEmptyEl.hidden = false;
        tabsListEl.appendChild(tabsEmptyEl);
      }
      return;
    }

    const frag = document.createDocumentFragment();
    for (const tab of list) {
      const isSleeping = tab.state === 'sleeping';
      const row = document.createElement('div');
      row.className = `perf-tab-row${isSleeping ? ' is-sleeping' : ''}`;

      // 1. Identity
      const ident = document.createElement('div');
      ident.className = 'perf-tab-ident';
      if (tab.favicon && /^(https?:|data:image\/)/i.test(tab.favicon)) {
        const img = document.createElement('img');
        img.className = 'perf-tab-fav';
        img.src = tab.favicon;
        img.alt = '';
        img.addEventListener('error', () => { img.style.visibility = 'hidden'; });
        ident.appendChild(img);
      } else {
        const fb = document.createElement('span');
        fb.className = 'perf-tab-fav-fallback';
        fb.textContent = String(tab.title || tab.host || '•').trim().charAt(0).toUpperCase() || '•';
        ident.appendChild(fb);
      }

      const copy = document.createElement('div');
      copy.className = 'perf-tab-copy';
      const titleLine = document.createElement('div');
      titleLine.className = 'perf-tab-title-line';
      const titleEl = document.createElement('span');
      titleEl.className = 'perf-tab-title';
      titleEl.textContent = tab.title || tab.host || 'New Tab';
      titleEl.title = tab.url || tab.title || '';
      titleLine.appendChild(titleEl);

      const addBadge = (txt, cls) => {
        const b = document.createElement('span');
        b.className = `perf-badge ${cls}`;
        b.textContent = txt;
        titleLine.appendChild(b);
      };
      if (tab.state === 'active') addBadge('Active', 'is-active');
      if (isSleeping) addBadge('Sleeping', 'is-sleeping');
      if (tab.pinned) addBadge('Pin', 'is-pin');
      if (tab.audible) addBadge('Audio', 'is-audio');
      if (tab.inPip) addBadge('PiP', 'is-pip');
      if (tab.hasRemux) addBadge('MKV', 'is-pip');
      if (tab.isPrivate) addBadge('Private', 'is-private');

      const hostEl = document.createElement('div');
      hostEl.className = 'perf-tab-host';
      hostEl.textContent = snap.counts?.windows > 1
        ? `${tab.windowLabel} · ${tab.host}`
        : tab.host;
      copy.append(titleLine, hostEl);
      ident.appendChild(copy);

      // 2. RAM cell
      const ramCell = document.createElement('div');
      ramCell.className = 'perf-ram-cell';
      const ramTop = document.createElement('div');
      ramTop.className = 'perf-ram-top';
      const ramVal = document.createElement('span');
      ramVal.className = 'perf-ram-val';
      ramVal.textContent = tab.ramBytes > 0 ? formatBytes(tab.ramBytes) : (isSleeping ? '0 B' : 'Shared');
      const ramPid = document.createElement('span');
      ramPid.className = 'perf-ram-pid';
      ramPid.textContent = tab.pid
        ? (tab.sharedPid ? `PID ${tab.pid} (shared)` : `PID ${tab.pid}`)
        : (isSleeping ? 'Unloaded' : 'UI');
      ramTop.append(ramVal, ramPid);

      const ramTrack = document.createElement('div');
      ramTrack.className = 'perf-ram-track';
      const ramFill = document.createElement('div');
      ramFill.className = 'perf-ram-fill';
      const ramPct = tab.ramBytes > 0 ? Math.min(100, (tab.ramBytes / maxTabRam) * 100) : 0;
      ramFill.style.width = `${ramPct.toFixed(1)}%`;
      ramTrack.appendChild(ramFill);
      ramCell.append(ramTop, ramTrack);

      // 3. CPU cell
      const cpuWrap = document.createElement('div');
      const cpuPill = document.createElement('span');
      const cpuNum = Number(tab.cpuPercent || 0);
      cpuPill.className = `perf-cpu-pill${cpuNum >= 25 ? ' is-hot' : cpuNum >= 5 ? ' is-warm' : ''}`;
      cpuPill.textContent = tab.pid ? `${cpuNum.toFixed(1)}%` : '—';
      cpuWrap.appendChild(cpuPill);

      // 4. Network cell
      const netCell = document.createElement('div');
      netCell.className = 'perf-net-cell';
      const netPrimary = document.createElement('span');
      const liveRate = Number(tab.networkRateBps || 0);
      const isLiveNet = liveRate >= 128;
      netPrimary.className = `perf-net-primary${isLiveNet ? ' is-live' : ''}`;
      netPrimary.textContent = isLiveNet
        ? formatRate(liveRate)
        : (tab.networkTotalBytes > 0 ? formatBytes(tab.networkTotalBytes) : '—');
      const netSecondary = document.createElement('span');
      netSecondary.className = 'perf-net-secondary';
      netSecondary.textContent = isLiveNet
        ? `${formatBytes(tab.networkTotalBytes)} · ${tab.requestCount} req`
        : (tab.requestCount > 0 ? `${tab.requestCount} requests` : (isSleeping ? 'Idle' : '0 req'));
      netCell.append(netPrimary, netSecondary);

      // 5. DOM cell
      const domEl = document.createElement('div');
      const domCount = Number(tab.domNodes || 0);
      domEl.className = `perf-dom-val${domCount >= 8000 ? ' is-heavy' : ''}`;
      domEl.textContent = formatCount(domCount);
      if (domCount > 0) domEl.title = `${domCount.toLocaleString()} DOM elements`;

      // 6. Actions cell
      const actions = document.createElement('div');
      actions.className = 'perf-row-actions';

      const focusBtn = document.createElement('button');
      focusBtn.type = 'button';
      focusBtn.className = 'perf-row-btn';
      focusBtn.textContent = 'Focus';
      focusBtn.dataset.tabAction = 'focus';
      focusBtn.dataset.tabId = tab.tabId;
      actions.appendChild(focusBtn);

      if (tab.canSleep) {
        const sleepBtn = document.createElement('button');
        sleepBtn.type = 'button';
        sleepBtn.className = 'perf-row-btn';
        sleepBtn.textContent = 'Sleep';
        sleepBtn.title = 'Unload this tab to free RAM';
        sleepBtn.dataset.tabAction = 'sleep';
        sleepBtn.dataset.tabId = tab.tabId;
        actions.appendChild(sleepBtn);
      }

      const closeBtn = document.createElement('button');
      closeBtn.type = 'button';
      closeBtn.className = 'perf-row-btn danger';
      closeBtn.textContent = '×';
      closeBtn.title = 'Close tab';
      closeBtn.setAttribute('aria-label', 'Close tab');
      closeBtn.dataset.tabAction = 'close';
      closeBtn.dataset.tabId = tab.tabId;
      actions.appendChild(closeBtn);

      row.append(ident, ramCell, cpuWrap, netCell, domEl, actions);
      frag.appendChild(row);
    }
    tabsListEl.appendChild(frag);
  }

  function renderSnapshot(snap) {
    if (!snap) return;
    lastSnap = snap;
    const t = snap.totals || {};
    const c = snap.counts || {};

    const ramBytes = Number(t.ramBytes || 0);
    if (ramBytes > peakRamBytes) peakRamBytes = ramBytes;
    const cpuPct = Number(t.cpuPercent || 0);
    const netRate = Number(t.networkRateBps || 0);

    pushHistory(history.ram, ramBytes);
    pushHistory(history.cpu, cpuPct);
    pushHistory(history.net, netRate);

    if (metaPill) {
      metaPill.textContent = `Up ${formatUptime(snap.uptimeSecs)} · ${t.processCount || 0} procs`;
    }
    if (sleepIdleBtn) {
      const sleepable = Number(c.sleepableTabs || 0);
      sleepIdleBtn.textContent = sleepable > 0 ? `Sleep Idle (${sleepable})` : 'Sleep Idle';
      sleepIdleBtn.disabled = sleepable === 0;
    }

    // KPI 1: RAM
    if (kpiRamVal) kpiRamVal.textContent = formatBytes(ramBytes);
    if (kpiRamPeak) kpiRamPeak.textContent = `Peak ${formatBytes(peakRamBytes)}`;
    if (kpiRamSub) {
      kpiRamSub.textContent = `${Number(t.ramSystemPercent || 0).toFixed(1)}% of ${formatBytes(snap.systemMemoryBytes)}`;
    }
    setGaugeArc(kpiRamArc, kpiRamPct, t.ramSystemPercent);
    renderSparkline(sparkRam, history.ram, '#38bdf8', 'gradRam');

    // KPI 2: CPU
    if (kpiCpuVal) kpiCpuVal.textContent = `${cpuPct.toFixed(1)}%`;
    if (kpiCpuCores) kpiCpuCores.textContent = `${snap.logicalCpus || 1} cores`;
    if (kpiCpuSub) {
      kpiCpuSub.textContent = `${Number(t.cpuCapacityPercent || 0).toFixed(1)}% total capacity`;
    }
    setGaugeArc(kpiCpuArc, kpiCpuPct, t.cpuCapacityPercent);
    renderSparkline(sparkCpu, history.cpu, '#a78bfa', 'gradCpu');

    // KPI 3: Network
    const rxRate = Number(t.networkRxRateBps || 0);
    const txRate = Number(t.networkTxRateBps || 0);
    if (kpiNetRate) kpiNetRate.textContent = formatRate(netRate);
    if (kpiNetTotal) kpiNetTotal.textContent = formatBytes(t.networkTotalBytes || 0);
    if (kpiNetDownloads) {
      if (t.activeDownloads > 0) {
        kpiNetDownloads.textContent = `${t.activeDownloads} DL · ${formatRate(t.downloadSpeedBps)}`;
      } else if (t.activeRemuxSessions > 0) {
        kpiNetDownloads.textContent = `${t.activeRemuxSessions} MKV stream`;
      } else if (netRate >= 1024 * 1024) {
        kpiNetDownloads.textContent = 'Streaming';
      } else if (netRate >= 1024) {
        kpiNetDownloads.textContent = 'Active';
      } else {
        kpiNetDownloads.textContent = 'Idle';
      }
    }
    if (kpiNetSub) {
      if (t.networkSource === 'kernel') {
        kpiNetSub.textContent = `↓ ${formatRate(rxRate)} · ↑ ${formatRate(txRate)}`;
      } else if (t.activeDownloads > 0) {
        kpiNetSub.textContent = `Downloading ${formatRate(t.downloadSpeedBps)}`;
      } else {
        kpiNetSub.textContent = `↓ ${formatRate(rxRate)} · Warming up…`;
      }
    }
    renderSparkline(sparkNet, history.net, '#34d399', 'gradNet');

    // KPI 4: Tabs, Disk & Cache
    if (kpiWinCount) {
      const w = Number(c.windows || 1);
      kpiWinCount.textContent = `${w} ${w === 1 ? 'window' : 'windows'}`;
    }
    if (kpiTabsVal) kpiTabsVal.textContent = `${c.awakeTabs || 0} / ${c.totalTabs || 0}`;
    if (kpiTabsUnit) {
      kpiTabsUnit.textContent = c.sleepingTabs > 0
        ? `awake · ${c.sleepingTabs} sleeping`
        : 'tabs awake';
    }
    if (kpiTabsBar) {
      kpiTabsBar.replaceChildren();
      const total = Math.max(1, Number(c.totalTabs || 0));
      const slices = [
        { count: Number(c.awakeTabs || 0), color: '#38bdf8', label: 'Awake' },
        { count: Number(c.sleepingTabs || 0), color: '#64748b', label: 'Sleeping' },
        { count: Number(c.internalTabs || 0), color: '#a78bfa', label: 'Browser pages' },
      ];
      for (const s of slices) {
        if (s.count <= 0) continue;
        const el = document.createElement('div');
        el.className = 'perf-seg-slice';
        el.style.width = `${(s.count / total) * 100}%`;
        el.style.background = s.color;
        el.title = `${s.label}: ${s.count}`;
        kpiTabsBar.appendChild(el);
      }
    }
    if (kpiDiskRate) {
      const ioRate = Number(t.diskReadRateBps || 0) + Number(t.diskWriteRateBps || 0);
      kpiDiskRate.textContent = ioRate >= 1024
        ? formatRate(ioRate)
        : `Total ${formatBytes(t.diskTotalBytes || 0)}`;
    }
    if (kpiCacheVal) {
      kpiCacheVal.textContent = t.cacheLimitBytes > 0
        ? `${formatBytes(t.cacheBytes || 0)} / ${formatBytes(t.cacheLimitBytes)}`
        : formatBytes(t.cacheBytes || 0);
    }

    renderAllocation(snap);
    renderSubsystems(snap);
    renderTabsTable(snap);
  }

  async function sampleNow() {
    if (inFlight) return;
    inFlight = true;
    try {
      const snap = await invoke('chrome_get_performance_snapshot');
      renderSnapshot(snap);
    } catch (err) {
      console.error('Performance snapshot error:', err);
    } finally {
      inFlight = false;
    }
  }

  function syncPolling() {
    clearInterval(pollTimer);
    pollTimer = null;
    if (livePill) livePill.classList.toggle('is-paused', paused);
    if (liveText) liveText.textContent = paused ? 'Paused' : 'Live · 1.5s';
    if (pauseBtn) pauseBtn.textContent = paused ? 'Resume' : 'Pause';
    if (!paused && !document.hidden) {
      pollTimer = setInterval(() => {
        if (!paused && !document.hidden) void sampleNow();
      }, POLL_MS);
    }
  }

  // Controls
  headerEl?.addEventListener('mousedown', e => {
    if (e.button !== 0 || !currentWindow) return;
    if (e.target.closest('button, input, a')) return;
    currentWindow.startDragging().catch(() => {});
  });

  pauseBtn?.addEventListener('click', () => {
    paused = !paused;
    syncPolling();
    if (!paused) void sampleNow();
  });

  refreshBtn?.addEventListener('click', () => {
    void sampleNow();
  });

  sleepIdleBtn?.addEventListener('click', () => {
    sleepIdleBtn.disabled = true;
    void invoke('chrome_sleep_idle_tabs_now')
      .then(res => {
        const n = Number(res?.slept || 0);
        showToast(n > 0 ? `Put ${n} idle ${n === 1 ? 'tab' : 'tabs'} to sleep` : 'No eligible idle tabs to sleep');
        return sampleNow();
      })
      .catch(err => showToast(String(err), true));
  });

  clearCacheBtn?.addEventListener('click', () => {
    clearCacheBtn.disabled = true;
    void invoke('chrome_clear_site_data', { domain: null, cacheOnly: true })
      .then(() => {
        showToast('WebKit disk & memory caches cleared');
        return sampleNow();
      })
      .catch(err => showToast(String(err), true))
      .finally(() => {
        clearCacheBtn.disabled = false;
      });
  });

  filterGroup?.addEventListener('click', e => {
    const btn = e.target?.closest?.('.perf-pill-btn[data-filter]');
    if (!btn) return;
    activeFilter = btn.dataset.filter || 'all';
    for (const b of filterGroup.querySelectorAll('.perf-pill-btn')) {
      b.classList.toggle('is-active', b === btn);
    }
    if (lastSnap) renderTabsTable(lastSnap);
  });

  sortGroup?.addEventListener('click', e => {
    const btn = e.target?.closest?.('.perf-pill-btn[data-sort]');
    if (!btn) return;
    activeSort = btn.dataset.sort || 'ram';
    for (const b of sortGroup.querySelectorAll('.perf-pill-btn')) {
      b.classList.toggle('is-active', b === btn);
    }
    if (lastSnap) renderTabsTable(lastSnap);
  });

  tabSearchInput?.addEventListener('input', () => {
    if (lastSnap) renderTabsTable(lastSnap);
  });

  tabsListEl?.addEventListener('click', e => {
    const btn = e.target?.closest?.('button[data-tab-action][data-tab-id]');
    if (!btn) return;
    const action = btn.dataset.tabAction;
    const tabId = btn.dataset.tabId;
    if (!tabId) return;
    btn.disabled = true;
    if (action === 'focus') {
      void invoke('chrome_switch_tab', { tabId })
        .catch(err => showToast(String(err), true))
        .finally(() => { btn.disabled = false; });
    } else if (action === 'sleep') {
      void invoke('chrome_sleep_tab', { tabId })
        .then(() => {
          showToast('Tab put to sleep');
          return sampleNow();
        })
        .catch(err => {
          showToast(String(err), true);
          btn.disabled = false;
        });
    } else if (action === 'close') {
      void invoke('chrome_close_tab', { tabId })
        .then(() => sampleNow())
        .catch(err => {
          showToast(String(err), true);
          btn.disabled = false;
        });
    }
  });

  document.addEventListener('visibilitychange', () => {
    syncPolling();
    if (!document.hidden && !paused) void sampleNow();
  });

  window.addEventListener('keydown', e => {
    if (e.key === 'Escape') {
      if (tabSearchInput && tabSearchInput.value) {
        tabSearchInput.value = '';
        if (lastSnap) renderTabsTable(lastSnap);
      }
    } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'r') {
      e.preventDefault();
      void sampleNow();
    }
  });

  void listen('performance-window-shown', () => {
    if (!paused) void sampleNow();
    syncPolling();
  });

  syncPolling();
  void sampleNow();
})();
