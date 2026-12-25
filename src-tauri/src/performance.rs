use crate::downloads::DownloadState;
use crate::native::{
    collect_webview_pids_native, list_direct_child_pids_native, nettop_monitor_pid_native,
    sample_process_network_native, sample_process_rusage_native, sample_tab_page_metrics_native,
    system_hardware_info_native, ProcessNetworkSnapshot, ProcessRusageSample, TabPageMetrics,
};
use crate::state::{win_wv_label, AppState, InternalPage};
use crate::tab_ops::{can_sleep_tab, dir_size_bytes};
use crate::{is_tab_in_pip, is_tab_playing_video};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};
use url::Url;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerformanceTotals {
    pub ram_bytes: u64,
    pub ram_system_percent: f64,
    pub cpu_percent: f64,
    pub cpu_capacity_percent: f64,
    pub network_rate_bps: f64,
    pub network_rx_rate_bps: f64,
    pub network_tx_rate_bps: f64,
    pub network_total_bytes: u64,
    pub network_source: String,
    pub download_speed_bps: f64,
    pub active_downloads: usize,
    pub disk_read_rate_bps: f64,
    pub disk_write_rate_bps: f64,
    pub disk_total_bytes: u64,
    pub process_count: usize,
    pub active_remux_sessions: usize,
    pub cache_bytes: u64,
    pub cache_limit_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerformanceCounts {
    pub windows: usize,
    pub total_tabs: usize,
    pub awake_tabs: usize,
    pub sleeping_tabs: usize,
    pub internal_tabs: usize,
    pub audible_tabs: usize,
    pub pip_tabs: usize,
    pub sleepable_tabs: usize,
    pub extensions_loaded: usize,
    pub extensions_total: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceCategory {
    pub id: String,
    pub label: String,
    pub color: String,
    pub ram_bytes: u64,
    pub cpu_percent: f64,
    pub process_count: usize,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubsystemEntry {
    pub id: String,
    pub name: String,
    pub role: String,
    pub color: String,
    pub pids: Vec<i32>,
    pub ram_bytes: u64,
    pub cpu_percent: f64,
    pub disk_bytes: u64,
    pub network_rate_bps: f64,
    pub status: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TabPerformanceEntry {
    pub tab_id: String,
    pub window_id: String,
    pub window_label: String,
    pub is_private: bool,
    pub title: String,
    pub host: String,
    pub url: String,
    pub favicon: Option<String>,
    pub state: String, // "active" | "live" | "sleeping" | "internal" | "home"
    pub pinned: bool,
    pub audible: bool,
    pub muted: bool,
    pub in_pip: bool,
    pub playing_video: bool,
    pub has_remux: bool,
    pub can_sleep: bool,
    pub pid: Option<i32>,
    pub shared_pid: bool,
    pub ram_bytes: u64,
    pub cpu_percent: f64,
    pub network_rate_bps: f64,
    pub network_total_bytes: u64,
    pub request_count: u32,
    pub dom_nodes: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionPerfEntry {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub loaded: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerformanceSnapshot {
    pub timestamp_ms: u64,
    pub uptime_secs: u64,
    pub system_memory_bytes: u64,
    pub logical_cpus: u32,
    pub totals: PerformanceTotals,
    pub counts: PerformanceCounts,
    pub categories: Vec<ResourceCategory>,
    pub subsystems: Vec<SubsystemEntry>,
    pub tabs: Vec<TabPerformanceEntry>,
    pub extensions: Vec<ExtensionPerfEntry>,
}

struct PrevPidState {
    at: Instant,
    cpu_ns: u64,
    disk_read: u64,
    disk_write: u64,
}

struct PrevTabNetState {
    at: Instant,
    doc_id: String,
    last_bytes: u64,
    cumulative_bytes: u64,
}

struct PerfTracker {
    started_at: Instant,
    prev_pids: HashMap<i32, PrevPidState>,
    prev_os_net: HashMap<i32, (u64, u64)>,
    last_os_pid_rates: HashMap<i32, (f64, f64)>,
    last_os_frame_seq: u64,
    os_net_total_rx: u64,
    os_net_total_tx: u64,
    prev_tab_net: HashMap<String, PrevTabNetState>,
    closed_tab_net_bytes: u64,
    cached_cache_bytes: u64,
    last_cache_scan: Option<Instant>,
    cache_scan_in_flight: bool,
}

impl Default for PerfTracker {
    fn default() -> Self {
        Self {
            started_at: Instant::now(),
            prev_pids: HashMap::new(),
            prev_os_net: HashMap::new(),
            last_os_pid_rates: HashMap::new(),
            last_os_frame_seq: 0,
            os_net_total_rx: 0,
            os_net_total_tx: 0,
            prev_tab_net: HashMap::new(),
            closed_tab_net_bytes: 0,
            cached_cache_bytes: 0,
            last_cache_scan: None,
            cache_scan_in_flight: false,
        }
    }
}

fn perf_tracker() -> &'static Mutex<PerfTracker> {
    static TRACKER: OnceLock<Mutex<PerfTracker>> = OnceLock::new();
    TRACKER.get_or_init(|| Mutex::new(PerfTracker::default()))
}

fn maybe_refresh_cache_size_async() {
    let should_scan = {
        let mut t = perf_tracker().lock().unwrap();
        let stale = t
            .last_cache_scan
            .map(|ts| ts.elapsed() >= Duration::from_secs(20))
            .unwrap_or(true);
        if stale && !t.cache_scan_in_flight {
            t.cache_scan_in_flight = true;
            true
        } else {
            false
        }
    };
    if !should_scan {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let total = tokio::task::spawn_blocking(|| {
            let Some(home) = std::env::var_os("HOME") else {
                return 0u64;
            };
            let hp = PathBuf::from(home);
            let dirs = [
                hp.join("Library/Caches/com.navigator.desktop"),
                hp.join("Library/WebKit/com.navigator.desktop/NetworkCache"),
            ];
            dirs.iter()
                .fold(0u64, |acc, d| acc.saturating_add(dir_size_bytes(d)))
        })
        .await
        .unwrap_or(0);
        let mut t = perf_tracker().lock().unwrap();
        t.cached_cache_bytes = total;
        t.last_cache_scan = Some(Instant::now());
        t.cache_scan_in_flight = false;
    });
}

fn compute_pid_rates(
    tracker: &mut PerfTracker,
    samples: &HashMap<i32, ProcessRusageSample>,
    now: Instant,
    max_cpu_pct: f64,
) -> HashMap<i32, (f64, f64, f64)> {
    let mut rates = HashMap::with_capacity(samples.len());
    for (&pid, s) in samples {
        let (cpu_pct, read_bps, write_bps) = if let Some(prev) = tracker.prev_pids.get(&pid) {
            let dt = now.duration_since(prev.at).as_secs_f64();
            if dt >= 0.05 {
                let d_cpu = s.cpu_time_ns.saturating_sub(prev.cpu_ns) as f64;
                let cpu = ((d_cpu / (dt * 1_000_000_000.0)) * 100.0).clamp(0.0, max_cpu_pct);
                let d_read = s.disk_read_bytes.saturating_sub(prev.disk_read) as f64 / dt;
                let d_write = s.disk_write_bytes.saturating_sub(prev.disk_write) as f64 / dt;
                (cpu, d_read, d_write)
            } else {
                (0.0, 0.0, 0.0)
            }
        } else {
            (0.0, 0.0, 0.0)
        };
        rates.insert(pid, (cpu_pct, read_bps, write_bps));
        tracker.prev_pids.insert(
            pid,
            PrevPidState {
                at: now,
                cpu_ns: s.cpu_time_ns,
                disk_read: s.disk_read_bytes,
                disk_write: s.disk_write_bytes,
            },
        );
    }
    tracker.prev_pids.retain(|pid, _| samples.contains_key(pid));
    rates
}

/// Computes per-PID (rx_bps, tx_bps) and cumulative OS network bytes across exact `nettop`
/// 1-second frames without polling-interval aliasing.
fn compute_os_network_rates(
    tracker: &mut PerfTracker,
    net_snap: &ProcessNetworkSnapshot,
    active_pids: &HashSet<i32>,
) -> (HashMap<i32, (f64, f64)>, u64) {
    if !net_snap.ready {
        return (
            HashMap::new(),
            tracker.os_net_total_rx.saturating_add(tracker.os_net_total_tx),
        );
    }

    let frame_delta = net_snap
        .frame_seq
        .saturating_sub(tracker.last_os_frame_seq);

    if frame_delta > 0 {
        let denom_secs = (frame_delta as f64).max(1.0);
        let mut new_rates: HashMap<i32, (f64, f64)> = HashMap::with_capacity(net_snap.samples.len());
        for (&pid, s) in &net_snap.samples {
            if !active_pids.contains(&pid) {
                continue;
            }
            let prev = tracker.prev_os_net.get(&pid).copied();
            let (d_rx, d_tx) = match prev {
                Some((prx, ptx)) => {
                    let dr = if s.rx_bytes >= prx {
                        s.rx_bytes - prx
                    } else {
                        s.rx_bytes
                    };
                    let dt = if s.tx_bytes >= ptx {
                        s.tx_bytes - ptx
                    } else {
                        s.tx_bytes
                    };
                    (dr, dt)
                }
                None => (s.rx_bytes, s.tx_bytes),
            };
            tracker.os_net_total_rx = tracker.os_net_total_rx.saturating_add(d_rx);
            tracker.os_net_total_tx = tracker.os_net_total_tx.saturating_add(d_tx);
            tracker.prev_os_net.insert(pid, (s.rx_bytes, s.tx_bytes));

            let rx_rate = if prev.is_some() {
                (d_rx as f64) / denom_secs
            } else {
                s.rx_rate_bps.max((d_rx as f64) / denom_secs)
            };
            let tx_rate = if prev.is_some() {
                (d_tx as f64) / denom_secs
            } else {
                s.tx_rate_bps.max((d_tx as f64) / denom_secs)
            };
            if rx_rate > 0.0 || tx_rate > 0.0 {
                new_rates.insert(pid, (rx_rate, tx_rate));
            }
        }
        tracker.prev_os_net.retain(|pid, _| active_pids.contains(pid));
        tracker.last_os_frame_seq = net_snap.frame_seq;
        tracker.last_os_pid_rates = new_rates;
    } else if net_snap.frame_elapsed_secs > 3.5 {
        tracker.last_os_pid_rates.clear();
    }

    (
        tracker.last_os_pid_rates.clone(),
        tracker.os_net_total_rx.saturating_add(tracker.os_net_total_tx),
    )
}

struct TabMetaRow {
    tab_id: String,
    window_id: String,
    window_label: String,
    is_private: bool,
    title: String,
    host: String,
    url: String,
    favicon: Option<String>,
    is_active: bool,
    is_web: bool,
    is_home: bool,
    is_internal: bool,
    is_created: bool,
    sleeping: bool,
    pinned: bool,
    audible: bool,
    muted: bool,
    can_sleep: bool,
    has_remux: bool,
}

fn extract_host(raw: &str) -> String {
    if raw.trim().is_empty() {
        return "New Tab".to_string();
    }
    if raw.starts_with("navigator://") {
        return raw.to_string();
    }
    Url::parse(raw)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.strip_prefix("www.").unwrap_or(h).to_string()))
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| raw.to_string())
}

pub async fn collect_performance_snapshot(
    app: &AppHandle,
    state: &Arc<AppState>,
) -> PerformanceSnapshot {
    maybe_refresh_cache_size_async();

    let (
        tab_rows,
        chrome_ui_labels,
        has_private_win,
        window_count,
        cache_limit_mb,
        ext_records,
        webext_master,
        keep_signed_in,
    ) = {
        let guard = state.inner.read().unwrap();
        let mut rows = Vec::new();
        let mut ui_labels = vec!["downloads".to_string(), "performance".to_string()];
        let mut win_ids: Vec<String> = guard.windows.keys().cloned().collect();
        win_ids.sort();
        let mut norm_idx = 0usize;
        let mut priv_idx = 0usize;
        let has_priv = guard.has_any_private_window();

        for wid in &win_ids {
            let Some(win) = guard.window(wid) else {
                continue;
            };
            let wlabel = if win.is_private {
                priv_idx += 1;
                if priv_idx == 1 {
                    "Private".to_string()
                } else {
                    format!("Private {priv_idx}")
                }
            } else {
                norm_idx += 1;
                if norm_idx == 1 {
                    "Main".to_string()
                } else {
                    format!("Window {norm_idx}")
                }
            };

            for base in [
                "browser-bar",
                "browser-home",
                "tab-popover",
                "menu-popover",
                "omnibox-popover",
                "find-bar",
                "download-toast",
                "tab-search",
            ] {
                ui_labels.push(win_wv_label(wid, base));
            }
            for page in InternalPage::ALL {
                ui_labels.push(win_wv_label(wid, page.webview_label()));
            }

            for tab in &win.tabs {
                let is_active = win.active_tab_id.as_deref() == Some(tab.id.as_str());
                let is_created = win.created_tab_webviews.contains(&tab.id);
                rows.push(TabMetaRow {
                    tab_id: tab.id.clone(),
                    window_id: wid.clone(),
                    window_label: wlabel.clone(),
                    is_private: win.is_private,
                    title: tab.title.clone(),
                    host: extract_host(&tab.url),
                    url: tab.url.clone(),
                    favicon: tab.favicon.clone(),
                    is_active,
                    is_web: tab.is_web(),
                    is_home: tab.is_home(),
                    is_internal: tab.is_internal(),
                    is_created,
                    sleeping: tab.sleeping,
                    pinned: tab.pinned,
                    audible: tab.audible,
                    muted: tab.muted,
                    can_sleep: false, // filled right after releasing lock
                    has_remux: false,
                });
            }
        }
        (
            rows,
            ui_labels,
            has_priv,
            guard.windows.len(),
            guard.browser_settings.cache_size_limit_mb,
            guard.browser_settings.extensions.web_extensions.clone(),
            guard.browser_settings.extensions.experimental_web_extensions,
            guard.browser_settings.keep_signed_in,
        )
    };

    let mut tab_rows = tab_rows;
    for row in &mut tab_rows {
        row.can_sleep = can_sleep_tab(state, &row.tab_id);
        row.has_remux = state.media_remux.has_active_session_for_tab(&row.tab_id);
    }

    // 1. Collect WebKit PIDs for all tabs + chrome UI webviews + Networking + GPU processes
    let mut all_labels: Vec<String> = chrome_ui_labels.clone();
    for row in &tab_rows {
        if row.is_web && row.is_created {
            all_labels.push(row.tab_id.clone());
        }
    }
    let pid_rx = collect_webview_pids_native(app, all_labels, has_private_win, !keep_signed_in);
    let pid_snap = tokio::time::timeout(Duration::from_millis(600), pid_rx)
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or_default();

    // 2. Sample per-tab JS performance metrics (network transfer, requests, DOM count) in parallel
    let mut page_metric_tasks = Vec::new();
    for row in &tab_rows {
        if row.is_web && row.is_created && !row.sleeping {
            if let Some(wv) = app.get_webview(&row.tab_id) {
                let tid = row.tab_id.clone();
                let rx = sample_tab_page_metrics_native(&wv);
                page_metric_tasks.push((tid, rx));
            }
        }
    }
    let mut tab_page_metrics: HashMap<String, TabPageMetrics> = HashMap::new();
    let probe_deadline = tokio::time::Instant::now() + Duration::from_millis(260);
    for (tid, rx) in page_metric_tasks {
        let remaining = probe_deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        if let Ok(Ok(m)) = tokio::time::timeout(remaining, rx).await {
            tab_page_metrics.insert(tid, m);
        }
    }

    // 3. Gather every unique PID owned by the browser and sample macOS rusage_info_v4 + kernel network
    let self_pid = std::process::id() as i32;
    let nettop_pid = nettop_monitor_pid_native();
    let child_pids: Vec<i32> = list_direct_child_pids_native(self_pid)
        .into_iter()
        .filter(|&p| Some(p) != nettop_pid)
        .collect();
    let mut unique_pids: HashSet<i32> = HashSet::new();
    unique_pids.insert(self_pid);
    for &p in &pid_snap.network_pids {
        if p > 0 {
            unique_pids.insert(p);
        }
    }
    for &p in &pid_snap.gpu_pids {
        if p > 0 {
            unique_pids.insert(p);
        }
    }
    for &p in pid_snap.webview_pids.values() {
        if p > 0 {
            unique_pids.insert(p);
        }
    }
    for &p in &child_pids {
        if p > 0 {
            unique_pids.insert(p);
        }
    }

    let pid_list: Vec<i32> = unique_pids.iter().copied().collect();
    let os_net_snap = sample_process_network_native(&pid_list);

    let mut rusage_map: HashMap<i32, ProcessRusageSample> = HashMap::with_capacity(unique_pids.len());
    for &pid in &pid_list {
        if let Some(sample) = sample_process_rusage_native(pid) {
            rusage_map.insert(pid, sample);
        }
    }

    let (system_memory_bytes, logical_cpus) = system_hardware_info_native();
    let max_cpu_pct = (logical_cpus.max(1) as f64) * 100.0;
    let now = Instant::now();

    // 4. Compute CPU %, Disk I/O, OS network rates & per-tab network deltas under tracker lock
    let (
        pid_rates,
        os_pid_net_rates,
        os_net_total_bytes,
        tab_net_rates,
        session_tab_net_total,
        uptime_secs,
        cached_cache_bytes,
    ) = {
        let mut tracker = perf_tracker().lock().unwrap();
        let rates = compute_pid_rates(&mut tracker, &rusage_map, now, max_cpu_pct);
        let (os_net_rates, os_net_total) =
            compute_os_network_rates(&mut tracker, &os_net_snap, &unique_pids);

        let active_tab_ids: HashSet<&str> = tab_rows.iter().map(|r| r.tab_id.as_str()).collect();
        let mut removed_bytes = 0u64;
        tracker.prev_tab_net.retain(|tid, st| {
            if active_tab_ids.contains(tid.as_str()) {
                true
            } else {
                removed_bytes = removed_bytes.saturating_add(st.cumulative_bytes);
                false
            }
        });
        tracker.closed_tab_net_bytes = tracker.closed_tab_net_bytes.saturating_add(removed_bytes);

        let mut net_rates: HashMap<String, (f64, u64)> = HashMap::new();
        for row in &tab_rows {
            if let Some(m) = tab_page_metrics.get(&row.tab_id) {
                let entry = tracker
                    .prev_tab_net
                    .entry(row.tab_id.clone())
                    .or_insert_with(|| PrevTabNetState {
                        at: now,
                        doc_id: m.doc_id.clone(),
                        last_bytes: m.network_bytes,
                        cumulative_bytes: m.network_bytes,
                    });
                let dt = now.duration_since(entry.at).as_secs_f64();
                let same_doc = if !m.doc_id.is_empty() && !entry.doc_id.is_empty() {
                    entry.doc_id == m.doc_id
                } else {
                    m.network_bytes >= entry.last_bytes
                };
                let delta = if same_doc {
                    m.network_bytes.saturating_sub(entry.last_bytes)
                } else {
                    m.network_bytes
                };
                entry.cumulative_bytes = entry.cumulative_bytes.saturating_add(delta);
                entry.last_bytes = m.network_bytes;
                entry.doc_id = m.doc_id.clone();
                entry.at = now;
                let rate = if dt >= 0.1 { (delta as f64) / dt } else { 0.0 };
                net_rates.insert(row.tab_id.clone(), (rate, entry.cumulative_bytes));
            } else if let Some(existing) = tracker.prev_tab_net.get(&row.tab_id) {
                net_rates.insert(row.tab_id.clone(), (0.0, existing.cumulative_bytes));
            }
        }

        let live_sum: u64 = tracker
            .prev_tab_net
            .values()
            .fold(0u64, |acc, s| acc.saturating_add(s.cumulative_bytes));
        let total_tab_net = tracker.closed_tab_net_bytes.saturating_add(live_sum);
        (
            rates,
            os_net_rates,
            os_net_total,
            net_rates,
            total_tab_net,
            tracker.started_at.elapsed().as_secs(),
            tracker.cached_cache_bytes,
        )
    };

    // 5. Partition unique PIDs into mutually exclusive categories (zero double counting!)
    let mut assigned: HashSet<i32> = HashSet::new();
    let core_pids: Vec<i32> = if rusage_map.contains_key(&self_pid) {
        assigned.insert(self_pid);
        vec![self_pid]
    } else {
        Vec::new()
    };

    let mut net_pids: Vec<i32> = Vec::new();
    for &p in &pid_snap.network_pids {
        if rusage_map.contains_key(&p) && assigned.insert(p) {
            net_pids.push(p);
        }
    }

    let mut gpu_pids: Vec<i32> = Vec::new();
    for &p in &pid_snap.gpu_pids {
        if rusage_map.contains_key(&p) && assigned.insert(p) {
            gpu_pids.push(p);
        }
    }

    // Count how many tabs share each WebContent PID
    let mut tab_pid_counts: HashMap<i32, usize> = HashMap::new();
    let mut tab_unique_pids: Vec<i32> = Vec::new();
    for row in &tab_rows {
        if row.is_web && row.is_created && !row.sleeping {
            if let Some(&pid) = pid_snap.webview_pids.get(&row.tab_id) {
                if rusage_map.contains_key(&pid) {
                    *tab_pid_counts.entry(pid).or_insert(0) += 1;
                    if assigned.insert(pid) {
                        tab_unique_pids.push(pid);
                    }
                }
            }
        }
    }

    let mut chrome_ui_pids: Vec<i32> = Vec::new();
    for lbl in &chrome_ui_labels {
        if let Some(&pid) = pid_snap.webview_pids.get(lbl) {
            if rusage_map.contains_key(&pid) && assigned.insert(pid) {
                chrome_ui_pids.push(pid);
            }
        }
    }

    let mut helper_pids: Vec<i32> = Vec::new();
    for &p in &child_pids {
        if rusage_map.contains_key(&p) && assigned.insert(p) {
            helper_pids.push(p);
        }
    }

    let sum_group = |pids: &[i32]| -> (u64, f64, u64, f64) {
        let mut ram = 0u64;
        let mut cpu = 0.0f64;
        let mut disk = 0u64;
        let mut net_bps = 0.0f64;
        for &p in pids {
            if let Some(s) = rusage_map.get(&p) {
                ram = ram.saturating_add(s.phys_footprint_bytes);
                disk = disk
                    .saturating_add(s.disk_read_bytes)
                    .saturating_add(s.disk_write_bytes);
            }
            if let Some(&(c, _, _)) = pid_rates.get(&p) {
                cpu += c;
            }
            if let Some(&(rx, tx)) = os_pid_net_rates.get(&p) {
                net_bps += rx + tx;
            }
        }
        (ram, cpu, disk, net_bps)
    };

    let (core_ram, core_cpu, core_disk, core_net_bps) = sum_group(&core_pids);
    let (net_ram, net_cpu, net_disk, webkit_net_bps) = sum_group(&net_pids);
    let (gpu_ram, gpu_cpu, gpu_disk, gpu_net_bps) = sum_group(&gpu_pids);
    let (tabs_ram, tabs_cpu, _tabs_disk, _tabs_os_net_bps) = sum_group(&tab_unique_pids);
    let (ui_ram, ui_cpu, ui_disk, ui_net_bps) = sum_group(&chrome_ui_pids);
    let (helper_ram, helper_cpu, helper_disk, helper_net_bps) = sum_group(&helper_pids);

    // 6. Compute aggregate totals across all unique sampled PIDs
    let mut total_ram = 0u64;
    let mut total_cpu = 0.0f64;
    let mut total_disk_read_rate = 0.0f64;
    let mut total_disk_write_rate = 0.0f64;
    let mut total_disk_bytes = 0u64;
    for (&pid, s) in &rusage_map {
        total_ram = total_ram.saturating_add(s.phys_footprint_bytes);
        total_disk_bytes = total_disk_bytes
            .saturating_add(s.disk_read_bytes)
            .saturating_add(s.disk_write_bytes);
        if let Some(&(c, r, w)) = pid_rates.get(&pid) {
            total_cpu += c;
            total_disk_read_rate += r;
            total_disk_write_rate += w;
        }
    }

    // 7. Downloads & Extensions & Remux stats
    let dl_snap = state.downloads_snapshot();
    let mut active_downloads = 0usize;
    let mut download_speed_bps = 0.0f64;
    let mut downloaded_total_bytes = 0u64;
    for item in &dl_snap.items {
        downloaded_total_bytes = downloaded_total_bytes.saturating_add(item.downloaded_bytes);
        if matches!(item.state, DownloadState::Downloading) {
            active_downloads += 1;
            download_speed_bps += item.speed_bps.max(0.0);
        }
    }

    let ext_runtime = crate::webext::get_web_extension_runtime_status_native();
    let loaded_ext_set: HashSet<String> = ext_runtime.loaded_ids.into_iter().collect();
    let extensions: Vec<ExtensionPerfEntry> = ext_records
        .iter()
        .map(|rec| ExtensionPerfEntry {
            id: rec.id.clone(),
            name: rec.name.clone(),
            enabled: webext_master && rec.enabled,
            loaded: webext_master && rec.enabled && loaded_ext_set.contains(&rec.id),
        })
        .collect();
    let extensions_loaded = extensions.iter().filter(|e| e.loaded).count();
    let extensions_total = extensions.len();
    let active_remux_sessions = state.media_remux.active_session_count();

    // 8. Build per-tab entries
    let mut tabs: Vec<TabPerformanceEntry> = Vec::with_capacity(tab_rows.len());
    let mut awake_tabs = 0usize;
    let mut sleeping_tabs = 0usize;
    let mut internal_tabs = 0usize;
    let mut audible_tabs = 0usize;
    let mut pip_tabs = 0usize;
    let mut sleepable_tabs = 0usize;
    let mut tab_network_rate_sum = 0.0f64;

    for row in tab_rows {
        let in_pip = is_tab_in_pip(&row.tab_id);
        let playing_video = is_tab_playing_video(&row.tab_id);
        if row.audible {
            audible_tabs += 1;
        }
        if in_pip {
            pip_tabs += 1;
        }
        if row.can_sleep {
            sleepable_tabs += 1;
        }

        let state_str = if row.is_home {
            internal_tabs += 1;
            "home"
        } else if row.is_internal {
            internal_tabs += 1;
            "internal"
        } else if row.sleeping || !row.is_created {
            sleeping_tabs += 1;
            "sleeping"
        } else if row.is_active {
            awake_tabs += 1;
            "active"
        } else {
            awake_tabs += 1;
            "live"
        };

        let pid_opt = if row.is_web && row.is_created && !row.sleeping {
            pid_snap.webview_pids.get(&row.tab_id).copied()
        } else {
            None
        };
        let share_count = pid_opt
            .and_then(|p| tab_pid_counts.get(&p).copied())
            .unwrap_or(1)
            .max(1);
        let shared_pid = share_count > 1;
        let (ram_bytes, cpu_percent) = if let Some(pid) = pid_opt {
            let raw_ram = rusage_map
                .get(&pid)
                .map(|s| s.phys_footprint_bytes)
                .unwrap_or(0);
            let raw_cpu = pid_rates.get(&pid).map(|r| r.0).unwrap_or(0.0);
            (raw_ram / (share_count as u64), raw_cpu / (share_count as f64))
        } else {
            (0, 0.0)
        };

        let page_m = tab_page_metrics.get(&row.tab_id).cloned().unwrap_or_default();
        let (net_rate, net_total) = tab_net_rates
            .get(&row.tab_id)
            .copied()
            .unwrap_or((0.0, page_m.network_bytes));
        tab_network_rate_sum += net_rate;

        tabs.push(TabPerformanceEntry {
            tab_id: row.tab_id,
            window_id: row.window_id,
            window_label: row.window_label,
            is_private: row.is_private,
            title: row.title,
            host: row.host,
            url: row.url,
            favicon: row.favicon,
            state: state_str.to_string(),
            pinned: row.pinned,
            audible: row.audible,
            muted: row.muted,
            in_pip,
            playing_video,
            has_remux: row.has_remux,
            can_sleep: row.can_sleep,
            pid: pid_opt,
            shared_pid,
            ram_bytes,
            cpu_percent,
            network_rate_bps: net_rate,
            network_total_bytes: net_total,
            request_count: page_m.request_count,
            dom_nodes: page_m.dom_nodes,
        });
    }

    let (os_rx_rate_bps, os_tx_rate_bps) = os_pid_net_rates
        .values()
        .fold((0.0f64, 0.0f64), |(rx, tx), &(r, t)| (rx + r, tx + t));
    let fallback_rx_rate = tab_network_rate_sum + download_speed_bps;
    let fallback_total = session_tab_net_total.saturating_add(downloaded_total_bytes);

    let (network_rx_rate_bps, network_tx_rate_bps, network_rate_bps, network_total_bytes, network_source) =
        if os_net_snap.ready {
            let rx = os_rx_rate_bps;
            let tx = os_tx_rate_bps;
            (
                rx,
                tx,
                rx + tx,
                os_net_total_bytes.max(fallback_total),
                "kernel".to_string(),
            )
        } else {
            (
                fallback_rx_rate,
                0.0,
                fallback_rx_rate,
                fallback_total,
                "page".to_string(),
            )
        };
    let ram_system_percent = if system_memory_bytes > 0 {
        ((total_ram as f64) / (system_memory_bytes as f64)) * 100.0
    } else {
        0.0
    };
    let cpu_capacity_percent = if max_cpu_pct > 0.0 {
        (total_cpu / max_cpu_pct) * 100.0
    } else {
        0.0
    };

    let categories = vec![
        ResourceCategory {
            id: "tabs".to_string(),
            label: "Web Tabs".to_string(),
            color: "#38bdf8".to_string(),
            ram_bytes: tabs_ram,
            cpu_percent: tabs_cpu,
            process_count: tab_unique_pids.len(),
            detail: format!("{awake_tabs} awake · {sleeping_tabs} sleeping"),
        },
        ResourceCategory {
            id: "core".to_string(),
            label: "Browser Core".to_string(),
            color: "#a78bfa".to_string(),
            ram_bytes: core_ram,
            cpu_percent: core_cpu,
            process_count: core_pids.len(),
            detail: "Rust backend & native shell".to_string(),
        },
        ResourceCategory {
            id: "chromeUi".to_string(),
            label: "Browser UI".to_string(),
            color: "#34d399".to_string(),
            ram_bytes: ui_ram,
            cpu_percent: ui_cpu,
            process_count: chrome_ui_pids.len(),
            detail: format!("{window_count} window chrome & overlays"),
        },
        ResourceCategory {
            id: "gpu".to_string(),
            label: "WebKit GPU".to_string(),
            color: "#fbbf24".to_string(),
            ram_bytes: gpu_ram,
            cpu_percent: gpu_cpu,
            process_count: gpu_pids.len(),
            detail: "Metal compositing & video decode".to_string(),
        },
        ResourceCategory {
            id: "networking".to_string(),
            label: "Networking".to_string(),
            color: "#fb7185".to_string(),
            ram_bytes: net_ram,
            cpu_percent: net_cpu,
            process_count: net_pids.len(),
            detail: "HTTP/2, TLS, cookies & cache".to_string(),
        },
        ResourceCategory {
            id: "helpers".to_string(),
            label: "Media & Helpers".to_string(),
            color: "#818cf8".to_string(),
            ram_bytes: helper_ram,
            cpu_percent: helper_cpu,
            process_count: helper_pids.len(),
            detail: if active_remux_sessions > 0 {
                format!("{active_remux_sessions} active MKV remux")
            } else {
                "Idle helper pool".to_string()
            },
        },
    ];

    let subsystems = vec![
        SubsystemEntry {
            id: "core".to_string(),
            name: "Browser Core".to_string(),
            role: "Rust runtime, IPC & windowing".to_string(),
            color: "#a78bfa".to_string(),
            pids: core_pids,
            ram_bytes: core_ram,
            cpu_percent: core_cpu,
            disk_bytes: core_disk,
            network_rate_bps: core_net_bps,
            status: format!("PID {self_pid}"),
        },
        SubsystemEntry {
            id: "networking".to_string(),
            name: "WebKit Networking".to_string(),
            role: "HTTP/2, QUIC/HTTP3, TLS & cookies".to_string(),
            color: "#fb7185".to_string(),
            pids: net_pids.clone(),
            ram_bytes: net_ram,
            cpu_percent: net_cpu,
            disk_bytes: net_disk,
            network_rate_bps: webkit_net_bps,
            status: if active_downloads > 0 {
                format!("{active_downloads} active download(s)")
            } else if net_pids.len() > 1 {
                format!("{} data stores", net_pids.len())
            } else {
                "Connected".to_string()
            },
        },
        SubsystemEntry {
            id: "gpu".to_string(),
            name: "WebKit GPU & Media".to_string(),
            role: "Metal layers, WebGL & hardware decode".to_string(),
            color: "#fbbf24".to_string(),
            pids: gpu_pids,
            ram_bytes: gpu_ram,
            cpu_percent: gpu_cpu,
            disk_bytes: gpu_disk,
            network_rate_bps: gpu_net_bps,
            status: if pip_tabs > 0 {
                format!("{pip_tabs} PiP active")
            } else if audible_tabs > 0 {
                format!("{audible_tabs} playing media")
            } else {
                "Hardware accelerated".to_string()
            },
        },
        SubsystemEntry {
            id: "chromeUi".to_string(),
            name: "Browser UI Shell".to_string(),
            role: "Tab bar, popovers & internal pages".to_string(),
            color: "#34d399".to_string(),
            pids: chrome_ui_pids.clone(),
            ram_bytes: ui_ram,
            cpu_percent: ui_cpu,
            disk_bytes: ui_disk,
            network_rate_bps: ui_net_bps,
            status: format!("{} WebContent proc(s)", chrome_ui_pids.len()),
        },
        SubsystemEntry {
            id: "extensions".to_string(),
            name: "Extensions Runtime".to_string(),
            role: "WKWebExtension service workers & DNR".to_string(),
            color: "#38bdf8".to_string(),
            pids: Vec::new(),
            ram_bytes: 0,
            cpu_percent: 0.0,
            disk_bytes: 0,
            network_rate_bps: 0.0,
            status: if !webext_master {
                "Disabled".to_string()
            } else {
                format!("{extensions_loaded} / {extensions_total} active")
            },
        },
        SubsystemEntry {
            id: "helpers".to_string(),
            name: "Media Remuxer & Cache".to_string(),
            role: "Local MKV HLS bridge & WebKit disk cache".to_string(),
            color: "#818cf8".to_string(),
            pids: helper_pids,
            ram_bytes: helper_ram,
            cpu_percent: helper_cpu,
            disk_bytes: helper_disk.saturating_add(cached_cache_bytes),
            network_rate_bps: helper_net_bps,
            status: if active_remux_sessions > 0 {
                format!("{active_remux_sessions} MKV stream(s)")
            } else if cache_limit_mb > 0 {
                format!("Cap {cache_limit_mb} MB")
            } else {
                "Unlimited cache".to_string()
            },
        },
    ];

    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    PerformanceSnapshot {
        timestamp_ms,
        uptime_secs,
        system_memory_bytes,
        logical_cpus,
        totals: PerformanceTotals {
            ram_bytes: total_ram,
            ram_system_percent,
            cpu_percent: total_cpu,
            cpu_capacity_percent,
            network_rate_bps,
            network_rx_rate_bps,
            network_tx_rate_bps,
            network_total_bytes,
            network_source,
            download_speed_bps,
            active_downloads,
            disk_read_rate_bps: total_disk_read_rate,
            disk_write_rate_bps: total_disk_write_rate,
            disk_total_bytes: total_disk_bytes,
            process_count: rusage_map.len(),
            active_remux_sessions,
            cache_bytes: cached_cache_bytes,
            cache_limit_bytes: (cache_limit_mb as u64).saturating_mul(1024 * 1024),
        },
        counts: PerformanceCounts {
            windows: window_count,
            total_tabs: tabs.len(),
            awake_tabs,
            sleeping_tabs,
            internal_tabs,
            audible_tabs,
            pip_tabs,
            sleepable_tabs,
            extensions_loaded,
            extensions_total,
        },
        categories,
        subsystems,
        tabs,
        extensions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pid_rate_computation_scales_cpu_and_disk_deltas_accurately() {
        let mut tracker = PerfTracker::default();
        let t0 = Instant::now();
        let mut s0 = HashMap::new();
        s0.insert(
            100,
            ProcessRusageSample {
                pid: 100,
                phys_footprint_bytes: 50_000_000,
                resident_bytes: 60_000_000,
                cpu_time_ns: 1_000_000_000,
                disk_read_bytes: 10_000,
                disk_write_bytes: 20_000,
            },
        );
        let r0 = compute_pid_rates(&mut tracker, &s0, t0, 800.0);
        assert_eq!(r0.get(&100).unwrap().0, 0.0);

        let t1 = t0 + Duration::from_secs(2);
        let mut s1 = HashMap::new();
        s1.insert(
            100,
            ProcessRusageSample {
                pid: 100,
                phys_footprint_bytes: 55_000_000,
                resident_bytes: 65_000_000,
                cpu_time_ns: 1_500_000_000, // +0.5s CPU over 2s wall = 25%
                disk_read_bytes: 14_000,    // +4000 B / 2s = 2000 B/s
                disk_write_bytes: 28_000,   // +8000 B / 2s = 4000 B/s
            },
        );
        let r1 = compute_pid_rates(&mut tracker, &s1, t1, 800.0);
        let (cpu, rd, wr) = *r1.get(&100).unwrap();
        assert!((cpu - 25.0).abs() < 0.1, "expected 25% cpu, got {cpu}");
        assert!((rd - 2000.0).abs() < 1.0);
        assert!((wr - 4000.0).abs() < 1.0);
    }

    #[test]
    fn os_network_rate_computation_avoids_polling_aliasing() {
        use crate::native::ProcessNetworkSample;

        let mut tracker = PerfTracker::default();
        let active: HashSet<i32> = [500].into_iter().collect();

        // Frame 1: 10 MB received in 1s frame
        let mut s1 = ProcessNetworkSnapshot {
            ready: true,
            frame_seq: 1,
            frame_elapsed_secs: 0.2,
            samples: HashMap::new(),
        };
        s1.samples.insert(
            500,
            ProcessNetworkSample {
                pid: 500,
                rx_bytes: 10_000_000,
                tx_bytes: 50_000,
                rx_rate_bps: 10_000_000.0,
                tx_rate_bps: 50_000.0,
            },
        );
        let (r1, tot1) = compute_os_network_rates(&mut tracker, &s1, &active);
        assert_eq!(tot1, 10_050_000);
        assert!((r1.get(&500).unwrap().0 - 10_000_000.0).abs() < 1.0);

        // Frame 3 (2 frames elapsed during a 1.5s poll): +20 MB over 2 frames = exact 10 MB/s!
        let mut s2 = ProcessNetworkSnapshot {
            ready: true,
            frame_seq: 3,
            frame_elapsed_secs: 0.1,
            samples: HashMap::new(),
        };
        s2.samples.insert(
            500,
            ProcessNetworkSample {
                pid: 500,
                rx_bytes: 30_000_000,
                tx_bytes: 150_000,
                rx_rate_bps: 10_000_000.0,
                tx_rate_bps: 50_000.0,
            },
        );
        let (r2, tot2) = compute_os_network_rates(&mut tracker, &s2, &active);
        assert_eq!(tot2, 30_150_000);
        let (rx_rate, tx_rate) = *r2.get(&500).unwrap();
        assert!((rx_rate - 10_000_000.0).abs() < 1.0, "expected 10 MB/s, got {rx_rate}");
        assert!((tx_rate - 50_000.0).abs() < 1.0, "expected 50 KB/s, got {tx_rate}");
    }
}
