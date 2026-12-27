use crate::downloads::DownloadState;
use crate::native::{
    collect_webview_pids_native, list_direct_child_pids_native, nettop_monitor_pid_native,
    sample_process_network_native, sample_process_rusage_native, sample_tab_page_metrics_native,
    system_hardware_info_native, ProcessNetworkSnapshot, ProcessRusageSample, TabPageMetrics,
};
use crate::state::{win_wv_label, AppState, InternalPage};
use crate::tab_ops::{can_sleep_tab, dir_size_bytes};
use crate::{is_tab_in_element_fullscreen, is_tab_in_pip, is_tab_playing_video};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};
use url::Url;

const SUSTAINED_HIGH_CPU_TRIGGER_PCT: f64 = 50.0;
const SUSTAINED_HIGH_CPU_CLEAR_PCT: f64 = 45.0;
const SUSTAINED_HIGH_CPU_SECS: u64 = 30;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct TabActivityGuards {
    pub on_call: bool,
    pub uploading: bool,
    pub unsaved_form: bool,
}

impl TabActivityGuards {
    pub fn sleep_block_reason(self) -> Option<&'static str> {
        if self.on_call {
            Some("On a call")
        } else if self.uploading {
            Some("Uploading")
        } else if self.unsaved_form {
            Some("Unsaved form input")
        } else {
            None
        }
    }
}

fn tab_activity_guards() -> &'static Mutex<HashMap<String, (TabActivityGuards, Instant)>> {
    static MAP: OnceLock<Mutex<HashMap<String, (TabActivityGuards, Instant)>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn update_tab_activity_guard(tab_id: &str, guards: TabActivityGuards) {
    let mut map = tab_activity_guards().lock().unwrap();
    map.insert(tab_id.to_string(), (guards, Instant::now()));
}

pub(crate) fn tab_activity_sleep_block_reason(tab_id: &str) -> Option<&'static str> {
    let map = tab_activity_guards().lock().unwrap();
    let (guards, at) = map.get(tab_id)?;
    if at.elapsed() > Duration::from_secs(120) {
        return None;
    }
    guards.sleep_block_reason()
}

pub(crate) fn is_verified_browser_child_pid(pid: i32) -> bool {
    if pid <= 0 || pid == std::process::id() as i32 {
        return false;
    }
    let t = perf_tracker().lock().unwrap();
    if t.known_killable_pids.contains(&pid) {
        return true;
    }
    drop(t);
    let self_pid = std::process::id() as i32;
    let nettop_pid = nettop_monitor_pid_native();
    list_direct_child_pids_native(self_pid)
        .into_iter()
        .any(|p| p == pid && Some(p) != nettop_pid)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerformanceTotals {
    pub ram_bytes: u64,
    pub ram_system_percent: f64,
    /// Single CPU percentage using Activity Monitor's per-core convention (100% = 1 full core).
    pub cpu_percent: f64,
    pub network_rate_bps: f64,
    pub network_rx_rate_bps: f64,
    pub network_tx_rate_bps: f64,
    pub network_total_bytes: u64,
    pub network_source: String, // "kernel" | "page"
    pub download_speed_bps: f64,
    pub active_downloads: usize,
    pub disk_read_rate_bps: f64,
    pub disk_write_rate_bps: f64,
    pub disk_rate_bps: f64,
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
    pub web_tabs: usize,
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
pub struct SharedTabChild {
    pub tab_id: String,
    pub window_id: String,
    pub window_label: String,
    pub is_private: bool,
    pub title: String,
    pub host: String,
    pub url: String,
    pub favicon: Option<String>,
    pub state: String,
    pub state_tone: String,
    pub pinned: bool,
    pub audible: bool,
    pub in_pip: bool,
    pub on_call: bool,
    pub uploading: bool,
    pub unsaved_form: bool,
    pub can_sleep: bool,
    pub sleep_block_reason: Option<String>,
    pub network_rate_bps: f64,
    pub network_total_bytes: u64,
    pub request_count: u32,
    pub dom_nodes: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessEntry {
    pub id: String,
    pub kind: String, // "browser" | "networking" | "gpu" | "ui" | "helper" | "tab" | "tab_group" | "extension"
    pub name: String,
    pub subtitle: String,
    pub favicon: Option<String>,
    pub pid: Option<i32>,
    pub ram_bytes: Option<u64>,
    pub cpu_percent: Option<f64>,
    pub network_rate_bps: Option<f64>,
    pub network_total_bytes: Option<u64>,
    pub network_estimated: bool,
    pub disk_read_rate_bps: Option<f64>,
    pub disk_write_rate_bps: Option<f64>,
    pub disk_total_bytes: Option<u64>,
    pub state: String,
    pub state_tone: String, // "normal" | "active" | "muted" | "warn" | "danger"
    pub metrics_unavailable: bool,
    pub unavailable_reason: Option<String>,
    pub high_use_warning: Option<String>,
    pub high_cpu_secs: u64,
    pub tab_id: Option<String>,
    pub extension_id: Option<String>,
    pub window_label: Option<String>,
    pub is_private: bool,
    pub can_reload: bool,
    pub can_sleep: bool,
    pub sleep_block_reason: Option<String>,
    pub can_end: bool,
    pub end_label: String,
    pub children: Vec<SharedTabChild>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerformanceSnapshot {
    pub timestamp_ms: u64,
    pub uptime_secs: u64,
    pub system_memory_bytes: u64,
    pub logical_cpus: u32,
    pub web_pid_api_available: bool,
    pub gpu_pid_api_available: bool,
    pub network_pid_api_available: bool,
    pub totals: PerformanceTotals,
    pub counts: PerformanceCounts,
    pub processes: Vec<ProcessEntry>,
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
    high_cpu_since: HashMap<i32, Instant>,
    known_killable_pids: HashSet<i32>,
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
            high_cpu_since: HashMap::new(),
            known_killable_pids: HashSet::new(),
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
) -> (HashMap<i32, (f64, f64, f64)>, HashMap<i32, u64>) {
    let mut rates = HashMap::with_capacity(samples.len());
    let mut high_cpu_secs = HashMap::new();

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

        if cpu_pct >= SUSTAINED_HIGH_CPU_TRIGGER_PCT {
            let since = *tracker.high_cpu_since.entry(pid).or_insert(now);
            let secs = now.duration_since(since).as_secs();
            if secs > 0 {
                high_cpu_secs.insert(pid, secs);
            }
        } else if cpu_pct < SUSTAINED_HIGH_CPU_CLEAR_PCT {
            tracker.high_cpu_since.remove(&pid);
        } else if let Some(&since) = tracker.high_cpu_since.get(&pid) {
            let secs = now.duration_since(since).as_secs();
            if secs > 0 {
                high_cpu_secs.insert(pid, secs);
            }
        }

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
    tracker
        .high_cpu_since
        .retain(|pid, _| samples.contains_key(pid));
    (rates, high_cpu_secs)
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
    is_visible_pane: bool,
    is_web: bool,
    is_home: bool,
    is_internal: bool,
    is_created: bool,
    sleeping: bool,
    pinned: bool,
    audible: bool,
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
        .and_then(|u| {
            u.host_str()
                .map(|h| h.strip_prefix("www.").unwrap_or(h).to_string())
        })
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| raw.to_string())
}

fn compute_sleep_block_reason(
    row: &TabMetaRow,
    in_pip: bool,
    playing_video: bool,
    in_fullscreen: bool,
    guards: TabActivityGuards,
) -> Option<String> {
    if !row.is_web {
        return Some("Browser page".to_string());
    }
    if row.sleeping || !row.is_created {
        return Some("Already sleeping".to_string());
    }
    if row.audible {
        return Some("Playing audio".to_string());
    }
    if let Some(reason) = guards.sleep_block_reason() {
        return Some(reason.to_string());
    }
    if in_pip {
        return Some("Picture-in-Picture".to_string());
    }
    if playing_video {
        return Some("Playing video".to_string());
    }
    if in_fullscreen {
        return Some("Fullscreen".to_string());
    }
    if row.has_remux {
        return Some("Streaming media".to_string());
    }
    if row.is_active || row.is_visible_pane {
        return Some("Active tab".to_string());
    }
    if row.pinned {
        return Some("Pinned tab".to_string());
    }
    None
}

fn describe_tab_state(
    row: &TabMetaRow,
    in_pip: bool,
    guards: TabActivityGuards,
    high_cpu_secs: u64,
) -> (String, String) {
    if high_cpu_secs >= SUSTAINED_HIGH_CPU_SECS {
        return ("High CPU".to_string(), "danger".to_string());
    }
    if row.is_home || row.is_internal {
        return ("Browser page".to_string(), "muted".to_string());
    }
    if row.sleeping || !row.is_created {
        return ("Sleeping".to_string(), "muted".to_string());
    }
    if guards.on_call {
        return ("On a call".to_string(), "warn".to_string());
    }
    if guards.uploading {
        return ("Uploading".to_string(), "warn".to_string());
    }
    if row.audible {
        return ("Playing audio".to_string(), "active".to_string());
    }
    if in_pip {
        return ("Picture-in-Picture".to_string(), "active".to_string());
    }
    if guards.unsaved_form {
        return ("Unsaved form".to_string(), "warn".to_string());
    }
    if row.is_active {
        return ("Active".to_string(), "active".to_string());
    }
    ("Running".to_string(), "normal".to_string())
}

fn combine_network_totals(
    os_ready: bool,
    os_rx_rate_bps: f64,
    os_tx_rate_bps: f64,
    os_net_total_bytes: u64,
    fallback_rx_rate: f64,
    fallback_total: u64,
) -> (f64, f64, f64, u64, String) {
    if os_ready && (os_rx_rate_bps > 0.0 || os_tx_rate_bps > 0.0) {
        let rx = os_rx_rate_bps.max(fallback_rx_rate);
        let tx = os_tx_rate_bps;
        (
            rx,
            tx,
            rx + tx,
            os_net_total_bytes.max(fallback_total),
            "kernel".to_string(),
        )
    } else if fallback_rx_rate > 0.0 {
        (
            fallback_rx_rate,
            0.0,
            fallback_rx_rate,
            os_net_total_bytes.max(fallback_total),
            "page".to_string(),
        )
    } else if os_ready {
        (
            0.0,
            0.0,
            0.0,
            os_net_total_bytes.max(fallback_total),
            "kernel".to_string(),
        )
    } else {
        (
            0.0,
            0.0,
            0.0,
            fallback_total,
            "page".to_string(),
        )
    }
}

fn format_high_cpu_warning(high_cpu_secs: u64) -> Option<String> {
    if high_cpu_secs >= SUSTAINED_HIGH_CPU_SECS {
        Some(format!(
            "Sustained CPU over 50% for {}s",
            high_cpu_secs
        ))
    } else {
        None
    }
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

            let visible_ids: HashSet<String> = win.visible_tab_ids().into_iter().collect();
            for tab in &win.tabs {
                let is_active = win.active_tab_id.as_deref() == Some(tab.id.as_str());
                let is_visible_pane = visible_ids.contains(&tab.id);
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
                    is_visible_pane,
                    is_web: tab.is_web(),
                    is_home: tab.is_home(),
                    is_internal: tab.is_internal(),
                    is_created,
                    sleeping: tab.sleeping,
                    pinned: tab.pinned,
                    audible: tab.audible,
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

    // 2. Sample per-tab JS performance & activity-guard metrics in parallel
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
            update_tab_activity_guard(
                &tid,
                TabActivityGuards {
                    on_call: m.on_call,
                    uploading: m.uploading,
                    unsaved_form: m.unsaved_form,
                },
            );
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

    // 4. Compute CPU %, Disk I/O, sustained high-CPU timers, OS network rates & per-tab network deltas
    let (
        pid_rates,
        high_cpu_secs_map,
        os_pid_net_rates,
        os_net_total_bytes,
        tab_net_rates,
        session_tab_net_total,
        uptime_secs,
        cached_cache_bytes,
    ) = {
        let mut tracker = perf_tracker().lock().unwrap();
        let (rates, high_secs) = compute_pid_rates(&mut tracker, &rusage_map, now, max_cpu_pct);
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
            high_secs,
            os_net_rates,
            os_net_total,
            net_rates,
            total_tab_net,
            tracker.started_at.elapsed().as_secs(),
            tracker.cached_cache_bytes,
        )
    };

    // 5. Partition unique PIDs cleanly (no double-counting!)
    let mut assigned: HashSet<i32> = HashSet::new();
    let has_core = rusage_map.contains_key(&self_pid);
    if has_core {
        assigned.insert(self_pid);
    }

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

    // Group live web tabs by their real OS PID (never splitting or duplicating shared PID numbers!)
    let mut tabs_by_pid: HashMap<i32, Vec<usize>> = HashMap::new();
    let mut tab_pid_order: Vec<i32> = Vec::new();
    let mut ungrouped_tab_indices: Vec<usize> = Vec::new();

    for (idx, row) in tab_rows.iter().enumerate() {
        if row.is_web && row.is_created && !row.sleeping {
            if let Some(&pid) = pid_snap.webview_pids.get(&row.tab_id) {
                if rusage_map.contains_key(&pid) {
                    if !tabs_by_pid.contains_key(&pid) {
                        tab_pid_order.push(pid);
                    }
                    tabs_by_pid.entry(pid).or_default().push(idx);
                    assigned.insert(pid);
                    continue;
                }
            }
        }
        ungrouped_tab_indices.push(idx);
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

    // Record verified killable PIDs (never self_pid or Browser UI shell PIDs).
    {
        let mut tracker = perf_tracker().lock().unwrap();
        tracker.known_killable_pids.clear();
        for &p in &net_pids {
            tracker.known_killable_pids.insert(p);
        }
        for &p in &gpu_pids {
            tracker.known_killable_pids.insert(p);
        }
        for &p in &tab_pid_order {
            tracker.known_killable_pids.insert(p);
        }
        for &p in &helper_pids {
            tracker.known_killable_pids.insert(p);
        }
    }

    // 6. Aggregate deduplicated totals across all unique sampled PIDs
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

    // 7. Downloads, extensions, remux stats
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
    let extensions_loaded = ext_records
        .iter()
        .filter(|rec| webext_master && rec.enabled && loaded_ext_set.contains(&rec.id))
        .count();
    let extensions_total = ext_records.len();
    let active_remux_sessions = state.media_remux.active_session_count();

    // Tab counts & per-tab page-network sum
    let mut web_tabs = 0usize;
    let mut awake_tabs = 0usize;
    let mut sleeping_tabs = 0usize;
    let mut internal_tabs = 0usize;
    let mut audible_tabs = 0usize;
    let mut pip_tabs = 0usize;
    let mut sleepable_tabs = 0usize;
    let mut tab_network_rate_sum = 0.0f64;

    let mut per_tab_computed: Vec<(bool, bool, bool, TabActivityGuards, bool, Option<String>, f64, u64, u32, u32)> =
        Vec::with_capacity(tab_rows.len());

    for row in &tab_rows {
        let in_pip = is_tab_in_pip(&row.tab_id);
        let playing_video = is_tab_playing_video(&row.tab_id);
        let in_fullscreen = is_tab_in_element_fullscreen(&row.tab_id);
        let page_m = tab_page_metrics.get(&row.tab_id).cloned().unwrap_or_default();
        let guards = TabActivityGuards {
            on_call: page_m.on_call,
            uploading: page_m.uploading,
            unsaved_form: page_m.unsaved_form,
        };
        let sleep_reason = compute_sleep_block_reason(row, in_pip, playing_video, in_fullscreen, guards);
        let can_sleep = sleep_reason.is_none() && can_sleep_tab(state, &row.tab_id);

        if row.is_web {
            web_tabs += 1;
            if row.sleeping || !row.is_created {
                sleeping_tabs += 1;
            } else {
                awake_tabs += 1;
            }
        } else {
            internal_tabs += 1;
        }
        if row.audible {
            audible_tabs += 1;
        }
        if in_pip {
            pip_tabs += 1;
        }
        if can_sleep {
            sleepable_tabs += 1;
        }

        let (net_rate, net_total) = tab_net_rates
            .get(&row.tab_id)
            .copied()
            .unwrap_or((0.0, page_m.network_bytes));
        tab_network_rate_sum += net_rate;

        per_tab_computed.push((
            in_pip,
            playing_video,
            in_fullscreen,
            guards,
            can_sleep,
            sleep_reason,
            net_rate,
            net_total,
            page_m.request_count,
            page_m.dom_nodes,
        ));
    }

    // 8. Build unified Process Table rows
    let mut processes: Vec<ProcessEntry> = Vec::new();

    let pid_net_stats = |pid: i32| -> (Option<f64>, Option<u64>) {
        if !os_net_snap.ready {
            return (None, None);
        }
        let rate = os_pid_net_rates.get(&pid).map(|&(rx, tx)| rx + tx).unwrap_or(0.0);
        let total = os_net_snap
            .samples
            .get(&pid)
            .map(|s| s.rx_bytes.saturating_add(s.tx_bytes))
            .unwrap_or(0);
        (Some(rate), Some(total))
    };

    // 8a. Live web tabs (single tab or grouped shared WebContent process)
    for &pid in &tab_pid_order {
        let Some(indices) = tabs_by_pid.get(&pid) else {
            continue;
        };
        let sample = rusage_map.get(&pid);
        let ram_bytes = sample.map(|s| s.phys_footprint_bytes);
        let (cpu_pct, disk_r, disk_w) = pid_rates
            .get(&pid)
            .copied()
            .unwrap_or((0.0, 0.0, 0.0));
        let disk_total = sample.map(|s| s.disk_read_bytes.saturating_add(s.disk_write_bytes));
        let high_secs = high_cpu_secs_map.get(&pid).copied().unwrap_or(0);
        let warning = format_high_cpu_warning(high_secs);

        if indices.len() == 1 {
            let idx = indices[0];
            let row = &tab_rows[idx];
            let (in_pip, _, _, guards, can_sleep, ref sleep_reason, net_rate, net_total, reqs, dom_nodes) =
                per_tab_computed[idx];
            let (state_label, state_tone) = describe_tab_state(row, in_pip, guards, high_secs);
            let title = if row.title.trim().is_empty() {
                row.host.clone()
            } else {
                row.title.clone()
            };
            let subtitle = if window_count > 1 {
                format!("{} · {}", row.window_label, row.host)
            } else {
                row.host.clone()
            };
            let _ = (reqs, dom_nodes);
            processes.push(ProcessEntry {
                id: format!("tab:{}", row.tab_id),
                kind: "tab".to_string(),
                name: title,
                subtitle,
                favicon: row.favicon.clone(),
                pid: Some(pid),
                ram_bytes,
                cpu_percent: Some(cpu_pct),
                network_rate_bps: Some(net_rate),
                network_total_bytes: Some(net_total),
                network_estimated: true,
                disk_read_rate_bps: Some(disk_r),
                disk_write_rate_bps: Some(disk_w),
                disk_total_bytes: disk_total,
                state: state_label,
                state_tone,
                metrics_unavailable: false,
                unavailable_reason: None,
                high_use_warning: warning,
                high_cpu_secs: high_secs,
                tab_id: Some(row.tab_id.clone()),
                extension_id: None,
                window_label: Some(row.window_label.clone()),
                is_private: row.is_private,
                can_reload: true,
                can_sleep,
                sleep_block_reason: sleep_reason.clone(),
                can_end: true,
                end_label: "End Process".to_string(),
                children: Vec::new(),
            });
        } else {
            let mut children = Vec::with_capacity(indices.len());
            let mut hosts: Vec<String> = Vec::new();
            let mut group_net_rate = 0.0f64;
            let mut group_net_total = 0u64;
            let mut any_active = false;
            let mut any_private = false;
            let mut any_sleepable = false;
            let mut first_favicon: Option<String> = None;

            for &idx in indices {
                let row = &tab_rows[idx];
                let (in_pip, _, _, guards, can_sleep, ref sleep_reason, net_rate, net_total, reqs, dom_nodes) =
                    per_tab_computed[idx];
                let (st_lbl, st_tone) = describe_tab_state(row, in_pip, guards, 0);
                if row.is_active {
                    any_active = true;
                }
                if row.is_private {
                    any_private = true;
                }
                if can_sleep {
                    any_sleepable = true;
                }
                if first_favicon.is_none() {
                    first_favicon = row.favicon.clone();
                }
                if !hosts.iter().any(|h| h == &row.host) {
                    hosts.push(row.host.clone());
                }
                group_net_rate += net_rate;
                group_net_total = group_net_total.saturating_add(net_total);

                children.push(SharedTabChild {
                    tab_id: row.tab_id.clone(),
                    window_id: row.window_id.clone(),
                    window_label: row.window_label.clone(),
                    is_private: row.is_private,
                    title: if row.title.trim().is_empty() {
                        row.host.clone()
                    } else {
                        row.title.clone()
                    },
                    host: row.host.clone(),
                    url: row.url.clone(),
                    favicon: row.favicon.clone(),
                    state: st_lbl,
                    state_tone: st_tone,
                    pinned: row.pinned,
                    audible: row.audible,
                    in_pip,
                    on_call: guards.on_call,
                    uploading: guards.uploading,
                    unsaved_form: guards.unsaved_form,
                    can_sleep,
                    sleep_block_reason: sleep_reason.clone(),
                    network_rate_bps: net_rate,
                    network_total_bytes: net_total,
                    request_count: reqs,
                    dom_nodes,
                });
            }

            let host_summary = if hosts.len() <= 2 {
                hosts.join(", ")
            } else {
                format!("{}, {} +{}", hosts[0], hosts[1], hosts.len() - 2)
            };
            let (group_state, group_tone) = if high_secs >= SUSTAINED_HIGH_CPU_SECS {
                ("High CPU".to_string(), "danger".to_string())
            } else if any_active {
                ("Active".to_string(), "active".to_string())
            } else {
                ("Shared".to_string(), "normal".to_string())
            };

            processes.push(ProcessEntry {
                id: format!("group:{pid}"),
                kind: "tab_group".to_string(),
                name: format!("Shared web process ({} tabs)", children.len()),
                subtitle: host_summary,
                favicon: first_favicon,
                pid: Some(pid),
                ram_bytes,
                cpu_percent: Some(cpu_pct),
                network_rate_bps: Some(group_net_rate),
                network_total_bytes: Some(group_net_total),
                network_estimated: true,
                disk_read_rate_bps: Some(disk_r),
                disk_write_rate_bps: Some(disk_w),
                disk_total_bytes: disk_total,
                state: group_state,
                state_tone: group_tone,
                metrics_unavailable: false,
                unavailable_reason: None,
                high_use_warning: warning,
                high_cpu_secs: high_secs,
                tab_id: None,
                extension_id: None,
                window_label: None,
                is_private: any_private,
                can_reload: true,
                can_sleep: any_sleepable,
                sleep_block_reason: if any_sleepable {
                    None
                } else {
                    Some("No eligible background tabs in this group".to_string())
                },
                can_end: true,
                end_label: "End Process".to_string(),
                children,
            });
        }
    }

    // 8b. Sleeping, internal, or PID-unavailable tabs
    for idx in ungrouped_tab_indices {
        let row = &tab_rows[idx];
        let (in_pip, _, _, guards, can_sleep, ref sleep_reason, net_rate, net_total, _, _) =
            per_tab_computed[idx];
        let is_live_web_without_pid = row.is_web && row.is_created && !row.sleeping;
        let is_sleeping = row.is_web && (row.sleeping || !row.is_created);
        let (state_label, state_tone) = describe_tab_state(row, in_pip, guards, 0);
        let title = if row.title.trim().is_empty() {
            row.host.clone()
        } else {
            row.title.clone()
        };
        let subtitle = if window_count > 1 {
            format!("{} · {}", row.window_label, row.host)
        } else {
            row.host.clone()
        };
        let unavailable = is_live_web_without_pid;
        let unavailable_reason = if is_live_web_without_pid {
            if !pid_snap.web_pid_api_available {
                Some("WKWebView did not expose _webProcessIdentifier on this macOS version.".to_string())
            } else {
                Some("WebKit has not assigned a process ID to this tab yet.".to_string())
            }
        } else if !row.is_web {
            Some("Rendered inside the Browser UI process.".to_string())
        } else {
            None
        };

        processes.push(ProcessEntry {
            id: format!("tab:{}", row.tab_id),
            kind: "tab".to_string(),
            name: title,
            subtitle,
            favicon: row.favicon.clone(),
            pid: None,
            ram_bytes: if is_sleeping { Some(0) } else { None },
            cpu_percent: if is_sleeping { Some(0.0) } else { None },
            network_rate_bps: if row.is_web { Some(net_rate) } else { None },
            network_total_bytes: if row.is_web { Some(net_total) } else { None },
            network_estimated: row.is_web,
            disk_read_rate_bps: None,
            disk_write_rate_bps: None,
            disk_total_bytes: None,
            state: state_label,
            state_tone,
            metrics_unavailable: unavailable,
            unavailable_reason,
            high_use_warning: None,
            high_cpu_secs: 0,
            tab_id: Some(row.tab_id.clone()),
            extension_id: None,
            window_label: Some(row.window_label.clone()),
            is_private: row.is_private,
            can_reload: row.is_web,
            can_sleep,
            sleep_block_reason: sleep_reason.clone(),
            can_end: true,
            end_label: "Close Tab".to_string(),
            children: Vec::new(),
        });
    }

    // 8c. Browser Core process
    if has_core {
        let sample = rusage_map.get(&self_pid);
        let (cpu_pct, disk_r, disk_w) = pid_rates.get(&self_pid).copied().unwrap_or((0.0, 0.0, 0.0));
        let (net_rate, net_total) = pid_net_stats(self_pid);
        let high_secs = high_cpu_secs_map.get(&self_pid).copied().unwrap_or(0);
        processes.push(ProcessEntry {
            id: "browser".to_string(),
            kind: "browser".to_string(),
            name: "Navigator Browser".to_string(),
            subtitle: "Main application process".to_string(),
            favicon: None,
            pid: Some(self_pid),
            ram_bytes: sample.map(|s| s.phys_footprint_bytes),
            cpu_percent: Some(cpu_pct),
            network_rate_bps: net_rate,
            network_total_bytes: net_total,
            network_estimated: false,
            disk_read_rate_bps: Some(disk_r),
            disk_write_rate_bps: Some(disk_w),
            disk_total_bytes: sample.map(|s| s.disk_read_bytes.saturating_add(s.disk_write_bytes)),
            state: if high_secs >= SUSTAINED_HIGH_CPU_SECS {
                "High CPU".to_string()
            } else {
                "Running".to_string()
            },
            state_tone: if high_secs >= SUSTAINED_HIGH_CPU_SECS {
                "danger".to_string()
            } else {
                "normal".to_string()
            },
            metrics_unavailable: false,
            unavailable_reason: None,
            high_use_warning: format_high_cpu_warning(high_secs),
            high_cpu_secs: high_secs,
            tab_id: None,
            extension_id: None,
            window_label: None,
            is_private: false,
            can_reload: false,
            can_sleep: false,
            sleep_block_reason: None,
            can_end: false,
            end_label: "End Process".to_string(),
            children: Vec::new(),
        });
    }

    // 8d. Browser UI WebContent process(es)
    for (i, &pid) in chrome_ui_pids.iter().enumerate() {
        let sample = rusage_map.get(&pid);
        let (cpu_pct, disk_r, disk_w) = pid_rates.get(&pid).copied().unwrap_or((0.0, 0.0, 0.0));
        let (net_rate, net_total) = pid_net_stats(pid);
        let high_secs = high_cpu_secs_map.get(&pid).copied().unwrap_or(0);
        let name = if chrome_ui_pids.len() == 1 {
            "Browser UI".to_string()
        } else {
            format!("Browser UI {}", i + 1)
        };
        processes.push(ProcessEntry {
            id: format!("ui:{pid}"),
            kind: "ui".to_string(),
            name,
            subtitle: "Toolbar, popovers & internal pages".to_string(),
            favicon: None,
            pid: Some(pid),
            ram_bytes: sample.map(|s| s.phys_footprint_bytes),
            cpu_percent: Some(cpu_pct),
            network_rate_bps: net_rate,
            network_total_bytes: net_total,
            network_estimated: false,
            disk_read_rate_bps: Some(disk_r),
            disk_write_rate_bps: Some(disk_w),
            disk_total_bytes: sample.map(|s| s.disk_read_bytes.saturating_add(s.disk_write_bytes)),
            state: if high_secs >= SUSTAINED_HIGH_CPU_SECS {
                "High CPU".to_string()
            } else {
                "Running".to_string()
            },
            state_tone: if high_secs >= SUSTAINED_HIGH_CPU_SECS {
                "danger".to_string()
            } else {
                "normal".to_string()
            },
            metrics_unavailable: false,
            unavailable_reason: None,
            high_use_warning: format_high_cpu_warning(high_secs),
            high_cpu_secs: high_secs,
            tab_id: None,
            extension_id: None,
            window_label: None,
            is_private: false,
            can_reload: false,
            can_sleep: false,
            sleep_block_reason: None,
            can_end: false,
            end_label: "End Process".to_string(),
            children: Vec::new(),
        });
    }

    // 8e. WebKit GPU process(es)
    if gpu_pids.is_empty() && !pid_snap.gpu_pid_api_available {
        processes.push(ProcessEntry {
            id: "gpu:unavailable".to_string(),
            kind: "gpu".to_string(),
            name: "GPU Process".to_string(),
            subtitle: "Metal compositing & hardware decode".to_string(),
            favicon: None,
            pid: None,
            ram_bytes: None,
            cpu_percent: None,
            network_rate_bps: None,
            network_total_bytes: None,
            network_estimated: false,
            disk_read_rate_bps: None,
            disk_write_rate_bps: None,
            disk_total_bytes: None,
            state: "Unavailable".to_string(),
            state_tone: "muted".to_string(),
            metrics_unavailable: true,
            unavailable_reason: Some("WKWebView did not expose _gpuProcessIdentifier.".to_string()),
            high_use_warning: None,
            high_cpu_secs: 0,
            tab_id: None,
            extension_id: None,
            window_label: None,
            is_private: false,
            can_reload: false,
            can_sleep: false,
            sleep_block_reason: None,
            can_end: false,
            end_label: "End Process".to_string(),
            children: Vec::new(),
        });
    } else {
        for (i, &pid) in gpu_pids.iter().enumerate() {
            let sample = rusage_map.get(&pid);
            let (cpu_pct, disk_r, disk_w) = pid_rates.get(&pid).copied().unwrap_or((0.0, 0.0, 0.0));
            let (net_rate, net_total) = pid_net_stats(pid);
            let high_secs = high_cpu_secs_map.get(&pid).copied().unwrap_or(0);
            let name = if gpu_pids.len() == 1 {
                "GPU Process".to_string()
            } else {
                format!("GPU Process {}", i + 1)
            };
            processes.push(ProcessEntry {
                id: format!("gpu:{pid}"),
                kind: "gpu".to_string(),
                name,
                subtitle: "Metal compositing & video decode".to_string(),
                favicon: None,
                pid: Some(pid),
                ram_bytes: sample.map(|s| s.phys_footprint_bytes),
                cpu_percent: Some(cpu_pct),
                network_rate_bps: net_rate,
                network_total_bytes: net_total,
                network_estimated: false,
                disk_read_rate_bps: Some(disk_r),
                disk_write_rate_bps: Some(disk_w),
                disk_total_bytes: sample.map(|s| s.disk_read_bytes.saturating_add(s.disk_write_bytes)),
                state: if high_secs >= SUSTAINED_HIGH_CPU_SECS {
                    "High CPU".to_string()
                } else if pip_tabs > 0 {
                    "Video active".to_string()
                } else {
                    "Running".to_string()
                },
                state_tone: if high_secs >= SUSTAINED_HIGH_CPU_SECS {
                    "danger".to_string()
                } else {
                    "normal".to_string()
                },
                metrics_unavailable: false,
                unavailable_reason: None,
                high_use_warning: format_high_cpu_warning(high_secs),
                high_cpu_secs: high_secs,
                tab_id: None,
                extension_id: None,
                window_label: None,
                is_private: false,
                can_reload: false,
                can_sleep: false,
                sleep_block_reason: None,
                can_end: true,
                end_label: "End Process".to_string(),
                children: Vec::new(),
            });
        }
    }

    // 8f. WebKit Networking process(es)
    if net_pids.is_empty() && !pid_snap.network_pid_api_available {
        processes.push(ProcessEntry {
            id: "net:unavailable".to_string(),
            kind: "networking".to_string(),
            name: "Networking Process".to_string(),
            subtitle: "HTTP, TLS, cookies & cache".to_string(),
            favicon: None,
            pid: None,
            ram_bytes: None,
            cpu_percent: None,
            network_rate_bps: None,
            network_total_bytes: None,
            network_estimated: false,
            disk_read_rate_bps: None,
            disk_write_rate_bps: None,
            disk_total_bytes: None,
            state: "Unavailable".to_string(),
            state_tone: "muted".to_string(),
            metrics_unavailable: true,
            unavailable_reason: Some(
                "WKWebsiteDataStore did not expose _networkProcessIdentifier.".to_string(),
            ),
            high_use_warning: None,
            high_cpu_secs: 0,
            tab_id: None,
            extension_id: None,
            window_label: None,
            is_private: false,
            can_reload: false,
            can_sleep: false,
            sleep_block_reason: None,
            can_end: false,
            end_label: "End Process".to_string(),
            children: Vec::new(),
        });
    } else {
        for (i, &pid) in net_pids.iter().enumerate() {
            let sample = rusage_map.get(&pid);
            let (cpu_pct, disk_r, disk_w) = pid_rates.get(&pid).copied().unwrap_or((0.0, 0.0, 0.0));
            let (net_rate, net_total) = pid_net_stats(pid);
            let high_secs = high_cpu_secs_map.get(&pid).copied().unwrap_or(0);
            let name = if net_pids.len() == 1 {
                "Networking Process".to_string()
            } else {
                format!("Networking Process {}", i + 1)
            };
            processes.push(ProcessEntry {
                id: format!("net:{pid}"),
                kind: "networking".to_string(),
                name,
                subtitle: if active_downloads > 0 {
                    format!("{active_downloads} active download(s)")
                } else {
                    "HTTP, TLS, cookies & disk cache".to_string()
                },
                favicon: None,
                pid: Some(pid),
                ram_bytes: sample.map(|s| s.phys_footprint_bytes),
                cpu_percent: Some(cpu_pct),
                network_rate_bps: net_rate,
                network_total_bytes: net_total,
                network_estimated: false,
                disk_read_rate_bps: Some(disk_r),
                disk_write_rate_bps: Some(disk_w),
                disk_total_bytes: sample.map(|s| s.disk_read_bytes.saturating_add(s.disk_write_bytes)),
                state: if high_secs >= SUSTAINED_HIGH_CPU_SECS {
                    "High CPU".to_string()
                } else if active_downloads > 0 {
                    "Downloading".to_string()
                } else {
                    "Running".to_string()
                },
                state_tone: if high_secs >= SUSTAINED_HIGH_CPU_SECS {
                    "danger".to_string()
                } else {
                    "normal".to_string()
                },
                metrics_unavailable: false,
                unavailable_reason: None,
                high_use_warning: format_high_cpu_warning(high_secs),
                high_cpu_secs: high_secs,
                tab_id: None,
                extension_id: None,
                window_label: None,
                is_private: false,
                can_reload: false,
                can_sleep: false,
                sleep_block_reason: None,
                can_end: true,
                end_label: "End Process".to_string(),
                children: Vec::new(),
            });
        }
    }

    // 8g. Active child helper processes (e.g. MKV media remuxer / native messaging hosts)
    // Only shown when real child processes exist — never conflated with disk cache size.
    for (i, &pid) in helper_pids.iter().enumerate() {
        let sample = rusage_map.get(&pid);
        let (cpu_pct, disk_r, disk_w) = pid_rates.get(&pid).copied().unwrap_or((0.0, 0.0, 0.0));
        let (net_rate, net_total) = pid_net_stats(pid);
        let high_secs = high_cpu_secs_map.get(&pid).copied().unwrap_or(0);
        let name = if active_remux_sessions > 0 && helper_pids.len() == 1 {
            "Media Remuxer".to_string()
        } else if active_remux_sessions > 0 {
            format!("Media Helper {}", i + 1)
        } else if helper_pids.len() == 1 {
            "Helper Process".to_string()
        } else {
            format!("Helper Process {}", i + 1)
        };
        processes.push(ProcessEntry {
            id: format!("helper:{pid}"),
            kind: "helper".to_string(),
            name,
            subtitle: if active_remux_sessions > 0 {
                format!("{active_remux_sessions} active media stream(s)")
            } else {
                "Browser child helper process".to_string()
            },
            favicon: None,
            pid: Some(pid),
            ram_bytes: sample.map(|s| s.phys_footprint_bytes),
            cpu_percent: Some(cpu_pct),
            network_rate_bps: net_rate,
            network_total_bytes: net_total,
            network_estimated: false,
            disk_read_rate_bps: Some(disk_r),
            disk_write_rate_bps: Some(disk_w),
            disk_total_bytes: sample.map(|s| s.disk_read_bytes.saturating_add(s.disk_write_bytes)),
            state: if high_secs >= SUSTAINED_HIGH_CPU_SECS {
                "High CPU".to_string()
            } else {
                "Running".to_string()
            },
            state_tone: if high_secs >= SUSTAINED_HIGH_CPU_SECS {
                "danger".to_string()
            } else {
                "normal".to_string()
            },
            metrics_unavailable: false,
            unavailable_reason: None,
            high_use_warning: format_high_cpu_warning(high_secs),
            high_cpu_secs: high_secs,
            tab_id: None,
            extension_id: None,
            window_label: None,
            is_private: false,
            can_reload: false,
            can_sleep: false,
            sleep_block_reason: None,
            can_end: true,
            end_label: "End Process".to_string(),
            children: Vec::new(),
        });
    }

    // 8h. Installed WebExtensions (WKWebExtensionContext does not expose per-extension OS PIDs,
    // so memory/CPU are honestly marked Unavailable rather than estimated or zeroed.)
    for rec in &ext_records {
        let is_enabled = webext_master && rec.enabled;
        let is_loaded = is_enabled && loaded_ext_set.contains(&rec.id);
        processes.push(ProcessEntry {
            id: format!("ext:{}", rec.id),
            kind: "extension".to_string(),
            name: rec.name.clone(),
            subtitle: format!("Extension · v{}", rec.version),
            favicon: None,
            pid: None,
            ram_bytes: None,
            cpu_percent: None,
            network_rate_bps: None,
            network_total_bytes: None,
            network_estimated: false,
            disk_read_rate_bps: None,
            disk_write_rate_bps: None,
            disk_total_bytes: None,
            state: if is_loaded {
                "Active".to_string()
            } else if is_enabled {
                "Starting".to_string()
            } else {
                "Disabled".to_string()
            },
            state_tone: if is_loaded {
                "normal".to_string()
            } else {
                "muted".to_string()
            },
            metrics_unavailable: true,
            unavailable_reason: Some(
                "WebKit does not expose per-extension process IDs for WKWebExtension workers."
                    .to_string(),
            ),
            high_use_warning: None,
            high_cpu_secs: 0,
            tab_id: None,
            extension_id: Some(rec.id.clone()),
            window_label: None,
            is_private: false,
            can_reload: is_loaded,
            can_sleep: false,
            sleep_block_reason: None,
            can_end: is_enabled,
            end_label: "Disable Extension".to_string(),
            children: Vec::new(),
        });
    }

    let (os_rx_rate_bps, os_tx_rate_bps) = os_pid_net_rates
        .values()
        .fold((0.0f64, 0.0f64), |(rx, tx), &(r, t)| (rx + r, tx + t));
    let fallback_rx_rate = tab_network_rate_sum + download_speed_bps;
    let fallback_total = session_tab_net_total.saturating_add(downloaded_total_bytes);

    let (
        network_rx_rate_bps,
        network_tx_rate_bps,
        network_rate_bps,
        network_total_bytes,
        network_source,
    ) = combine_network_totals(
        os_net_snap.ready,
        os_rx_rate_bps,
        os_tx_rate_bps,
        os_net_total_bytes,
        fallback_rx_rate,
        fallback_total,
    );
    let ram_system_percent = if system_memory_bytes > 0 {
        ((total_ram as f64) / (system_memory_bytes as f64)) * 100.0
    } else {
        0.0
    };

    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    PerformanceSnapshot {
        timestamp_ms,
        uptime_secs,
        system_memory_bytes,
        logical_cpus,
        web_pid_api_available: pid_snap.web_pid_api_available,
        gpu_pid_api_available: pid_snap.gpu_pid_api_available,
        network_pid_api_available: pid_snap.network_pid_api_available,
        totals: PerformanceTotals {
            ram_bytes: total_ram,
            ram_system_percent,
            cpu_percent: total_cpu,
            network_rate_bps,
            network_rx_rate_bps,
            network_tx_rate_bps,
            network_total_bytes,
            network_source,
            download_speed_bps,
            active_downloads,
            disk_read_rate_bps: total_disk_read_rate,
            disk_write_rate_bps: total_disk_write_rate,
            disk_rate_bps: total_disk_read_rate + total_disk_write_rate,
            disk_total_bytes: total_disk_bytes,
            process_count: rusage_map.len(),
            active_remux_sessions,
            cache_bytes: cached_cache_bytes,
            cache_limit_bytes: (cache_limit_mb as u64).saturating_mul(1024 * 1024),
        },
        counts: PerformanceCounts {
            windows: window_count,
            total_tabs: tab_rows.len(),
            web_tabs,
            awake_tabs,
            sleeping_tabs,
            internal_tabs,
            audible_tabs,
            pip_tabs,
            sleepable_tabs,
            extensions_loaded,
            extensions_total,
        },
        processes,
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
        let (r0, _) = compute_pid_rates(&mut tracker, &s0, t0, 800.0);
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
        let (r1, high1) = compute_pid_rates(&mut tracker, &s1, t1, 800.0);
        let (cpu, rd, wr) = *r1.get(&100).unwrap();
        assert!((cpu - 25.0).abs() < 0.1, "expected 25% cpu, got {cpu}");
        assert!((rd - 2000.0).abs() < 1.0);
        assert!((wr - 4000.0).abs() < 1.0);
        assert!(high1.get(&100).is_none());
    }

    #[test]
    fn sustained_high_cpu_flags_only_after_30_seconds() {
        let mut tracker = PerfTracker::default();
        let t0 = Instant::now();
        let make = |cpu_ns: u64| {
            let mut m = HashMap::new();
            m.insert(
                200,
                ProcessRusageSample {
                    pid: 200,
                    phys_footprint_bytes: 100_000_000,
                    resident_bytes: 100_000_000,
                    cpu_time_ns: cpu_ns,
                    disk_read_bytes: 0,
                    disk_write_bytes: 0,
                },
            );
            m
        };
        let _ = compute_pid_rates(&mut tracker, &make(0), t0, 800.0);
        // 10s at 80% CPU -> starts timer, not yet flagged (>=30s)
        let (_, h1) = compute_pid_rates(&mut tracker, &make(8_000_000_000), t0 + Duration::from_secs(10), 800.0);
        assert_eq!(h1.get(&200).copied().unwrap_or(0), 0);
        assert!(format_high_cpu_warning(h1.get(&200).copied().unwrap_or(0)).is_none());

        // +31s at 80% CPU -> now sustained for 31s -> flagged!
        let (_, h2) = compute_pid_rates(
            &mut tracker,
            &make(8_000_000_000 + 24_800_000_000),
            t0 + Duration::from_secs(41),
            800.0,
        );
        let secs = h2.get(&200).copied().unwrap_or(0);
        assert!(secs >= 30, "expected >=30s sustained high CPU, got {secs}");
        assert!(format_high_cpu_warning(secs).is_some());

        // Drops to 10% CPU -> clears timer
        let (_, h3) = compute_pid_rates(
            &mut tracker,
            &make(8_000_000_000 + 24_800_000_000 + 200_000_000),
            t0 + Duration::from_secs(43),
            800.0,
        );
        assert!(h3.get(&200).is_none());
    }

    #[test]
    fn sleep_guards_block_calls_uploads_and_unsaved_forms() {
        let call = TabActivityGuards {
            on_call: true,
            uploading: false,
            unsaved_form: false,
        };
        assert_eq!(call.sleep_block_reason(), Some("On a call"));

        let up = TabActivityGuards {
            on_call: false,
            uploading: true,
            unsaved_form: false,
        };
        assert_eq!(up.sleep_block_reason(), Some("Uploading"));

        let form = TabActivityGuards {
            on_call: false,
            uploading: false,
            unsaved_form: true,
        };
        assert_eq!(form.sleep_block_reason(), Some("Unsaved form input"));

        let clear = TabActivityGuards::default();
        assert_eq!(clear.sleep_block_reason(), None);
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
        assert!(
            (rx_rate - 10_000_000.0).abs() < 1.0,
            "expected 10 MB/s, got {rx_rate}"
        );
        assert!(
            (tx_rate - 50_000.0).abs() < 1.0,
            "expected 50 KB/s, got {tx_rate}"
        );
    }

    #[test]
    fn combine_network_totals_never_shows_zero_when_tabs_stream_traffic() {
        // Kernel nettop is ready but missed WebKit traffic (0 B/s) while YouTube streams 120 KB/s
        let (rx, tx, total_rate, total_bytes, source) =
            combine_network_totals(true, 0.0, 0.0, 0, 120_000.0, 4_500_000);
        assert_eq!(rx, 120_000.0);
        assert_eq!(tx, 0.0);
        assert_eq!(total_rate, 120_000.0);
        assert_eq!(total_bytes, 4_500_000);
        assert_eq!(source, "page");

        // Kernel nettop sees full traffic (higher than page estimate) + upload
        let (rx2, tx2, total_rate2, _, source2) =
            combine_network_totals(true, 250_000.0, 15_000.0, 10_000_000, 120_000.0, 4_500_000);
        assert_eq!(rx2, 250_000.0);
        assert_eq!(tx2, 15_000.0);
        assert_eq!(total_rate2, 265_000.0);
        assert_eq!(source2, "kernel");
    }
}
