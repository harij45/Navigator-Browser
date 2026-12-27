use block2::RcBlock;
use objc2::runtime::AnyObject;
use objc2::{msg_send, MainThreadMarker};
use objc2_foundation::NSString;
use objc2_web_kit::{WKWebView, WKWebsiteDataStore};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::Manager;

use super::shared_private_website_data_store_on_main;
use super::webkit_private::{
    probe_gpu_process_identifier, probe_network_process_identifier, probe_web_process_identifier,
    probe_webview_network_process_identifier,
};
use crate::native::{
    ProcessNetworkSample, ProcessNetworkSnapshot, ProcessRusageSample, TabPageMetrics,
    WebviewPidSnapshot,
};

const RUSAGE_INFO_V4: i32 = 4;

#[repr(C)]
#[derive(Clone, Copy)]
struct RusageInfoV4 {
    ri_uuid: [u8; 16],
    ri_user_time: u64,
    ri_system_time: u64,
    ri_pkg_idle_wkups: u64,
    ri_interrupt_wkups: u64,
    ri_pageins: u64,
    ri_wired_size: u64,
    ri_resident_size: u64,
    ri_phys_footprint: u64,
    ri_proc_start_abstime: u64,
    ri_proc_exit_abstime: u64,
    ri_child_user_time: u64,
    ri_child_system_time: u64,
    ri_child_pkg_idle_wkups: u64,
    ri_child_interrupt_wkups: u64,
    ri_child_pageins: u64,
    ri_child_elapsed_abstime: u64,
    ri_diskio_bytesread: u64,
    ri_diskio_byteswritten: u64,
    ri_cpu_time_qos_default: u64,
    ri_cpu_time_qos_maintenance: u64,
    ri_cpu_time_qos_background: u64,
    ri_cpu_time_qos_utility: u64,
    ri_cpu_time_qos_legacy: u64,
    ri_cpu_time_qos_user_initiated: u64,
    ri_cpu_time_qos_user_interactive: u64,
    ri_billed_system_time: u64,
    ri_serviced_system_time: u64,
    ri_logical_writes: u64,
    ri_lifetime_max_phys_footprint: u64,
    ri_instructions: u64,
    ri_cycles: u64,
    ri_billed_energy: u64,
    ri_serviced_energy: u64,
    ri_interval_max_phys_footprint: u64,
    ri_runnable_time: u64,
}

#[repr(C)]
struct MachTimebaseInfo {
    numer: u32,
    denom: u32,
}

extern "C" {
    fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut c_void) -> i32;
    fn proc_listchildpids(ppid: i32, buffer: *mut c_void, buffersize: i32) -> i32;
    fn mach_timebase_info(info: *mut MachTimebaseInfo) -> i32;
    fn sysctlbyname(
        name: *const std::ffi::c_char,
        oldp: *mut c_void,
        oldlenp: *mut usize,
        newp: *mut c_void,
        newlen: usize,
    ) -> i32;
}

fn mach_ticks_to_ns_ratio() -> (u64, u64) {
    static RATIO: OnceLock<(u64, u64)> = OnceLock::new();
    *RATIO.get_or_init(|| {
        let mut info = MachTimebaseInfo { numer: 1, denom: 1 };
        let rc = unsafe { mach_timebase_info(&mut info) };
        if rc == 0 && info.numer > 0 && info.denom > 0 {
            (info.numer as u64, info.denom as u64)
        } else {
            (1, 1)
        }
    })
}

pub fn system_hardware_info_native() -> (u64, u32) {
    static HW: OnceLock<(u64, u32)> = OnceLock::new();
    *HW.get_or_init(|| {
        let mut mem: u64 = 0;
        let mut mem_len = std::mem::size_of::<u64>();
        let mem_ok = unsafe {
            sysctlbyname(
                c"hw.memsize".as_ptr(),
                (&mut mem as *mut u64).cast(),
                &mut mem_len,
                std::ptr::null_mut(),
                0,
            )
        };
        let total_mem = if mem_ok == 0 && mem > 0 {
            mem
        } else {
            16 * 1024 * 1024 * 1024
        };

        let mut cpus: u32 = 0;
        let mut cpu_len = std::mem::size_of::<u32>();
        let cpu_ok = unsafe {
            sysctlbyname(
                c"hw.logicalcpu".as_ptr(),
                (&mut cpus as *mut u32).cast(),
                &mut cpu_len,
                std::ptr::null_mut(),
                0,
            )
        };
        let logical_cpus = if cpu_ok == 0 && cpus > 0 {
            cpus
        } else {
            std::thread::available_parallelism()
                .map(|n| n.get() as u32)
                .unwrap_or(8)
        };
        (total_mem, logical_cpus)
    })
}

pub fn sample_process_rusage_native(pid: i32) -> Option<ProcessRusageSample> {
    if pid <= 0 {
        return None;
    }
    let mut ru: RusageInfoV4 = unsafe { std::mem::zeroed() };
    let rc = unsafe { proc_pid_rusage(pid, RUSAGE_INFO_V4, (&mut ru as *mut RusageInfoV4).cast()) };
    if rc != 0 {
        return None;
    }
    let (numer, denom) = mach_ticks_to_ns_ratio();
    let total_ticks = ru.ri_user_time.saturating_add(ru.ri_system_time);
    let cpu_time_ns = ((total_ticks as u128) * (numer as u128) / (denom as u128)) as u64;
    let phys = if ru.ri_phys_footprint > 0 {
        ru.ri_phys_footprint
    } else {
        ru.ri_resident_size
    };
    Some(ProcessRusageSample {
        pid,
        phys_footprint_bytes: phys,
        resident_bytes: ru.ri_resident_size,
        cpu_time_ns,
        disk_read_bytes: ru.ri_diskio_bytesread,
        disk_write_bytes: ru.ri_diskio_byteswritten,
    })
}

const NETTOP_IDLE_TIMEOUT: Duration = Duration::from_secs(12);
const NETTOP_RETRY_COOLDOWN: Duration = Duration::from_secs(5);

#[derive(Default)]
struct NettopState {
    running: bool,
    ready: bool,
    frame_seq: u64,
    last_frame_at: Option<Instant>,
    last_frame_dt: f64,
    last_polled_at: Option<Instant>,
    last_exit_at: Option<Instant>,
    /// Per-PID cumulative (rx_bytes, tx_bytes) since monitor started
    pid_totals: HashMap<i32, (u64, u64)>,
    /// Per-PID latest frame (rx_rate_bps, tx_rate_bps, frame_seq)
    pid_rates: HashMap<i32, (f64, f64, u64)>,
}

static NETTOP_STATE: OnceLock<Mutex<NettopState>> = OnceLock::new();
static NETTOP_STOP: AtomicBool = AtomicBool::new(false);
static NETTOP_CHILD_PID: AtomicI32 = AtomicI32::new(0);

fn nettop_state() -> &'static Mutex<NettopState> {
    NETTOP_STATE.get_or_init(|| Mutex::new(NettopState::default()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NettopCsvCols {
    proc_idx: usize,
    rx_idx: usize,
    tx_idx: usize,
}

fn parse_nettop_header(line: &str) -> Option<NettopCsvCols> {
    let trimmed = line.trim();
    if !trimmed.contains("bytes_in") || !trimmed.contains("bytes_out") {
        return None;
    }
    let cols: Vec<&str> = trimmed.split(',').map(|s| s.trim()).collect();
    let rx_idx = cols.iter().position(|&c| c.eq_ignore_ascii_case("bytes_in"))?;
    let tx_idx = cols.iter().position(|&c| c.eq_ignore_ascii_case("bytes_out"))?;
    let proc_idx = cols
        .iter()
        .position(|&c| c.is_empty() || c.eq_ignore_ascii_case("process"))
        .unwrap_or(0);
    Some(NettopCsvCols {
        proc_idx,
        rx_idx,
        tx_idx,
    })
}

fn parse_nettop_csv_line_with_cols(line: &str, cols: NettopCsvCols) -> Option<(i32, u64, u64)> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parts: Vec<&str> = trimmed.split(',').collect();
    let proc_col = parts.get(cols.proc_idx)?.trim();
    let rx_col = parts.get(cols.rx_idx)?.trim();
    let tx_col = parts.get(cols.tx_idx)?.trim();
    if proc_col.is_empty() {
        return None;
    }
    let (_, pid_str) = proc_col.rsplit_once('.')?;
    let pid = pid_str.parse::<i32>().ok()?;
    if pid <= 0 {
        return None;
    }
    let rx = rx_col.parse::<u64>().ok()?;
    let tx = tx_col.parse::<u64>().ok()?;
    Some((pid, rx, tx))
}

fn ensure_nettop_monitor_running() {
    let should_spawn = {
        let mut st = nettop_state().lock().unwrap();
        st.last_polled_at = Some(Instant::now());
        if st.running {
            false
        } else if st
            .last_exit_at
            .map(|t| t.elapsed() < NETTOP_RETRY_COOLDOWN)
            .unwrap_or(false)
        {
            false
        } else {
            st.running = true;
            NETTOP_STOP.store(false, Ordering::SeqCst);
            true
        }
    };
    if !should_spawn {
        return;
    }

    let _ = std::thread::Builder::new()
        .name("wb-nettop-monitor".to_string())
        .spawn(|| {
            let child_res = Command::new("/usr/bin/nettop")
                .args([
                    "-n",
                    "-P",
                    "-L",
                    "0",
                    "-s",
                    "1",
                    "-d",
                    "-J",
                    "bytes_in,bytes_out",
                    "-x",
                ])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .stdout(Stdio::piped())
                .spawn();

            let Ok(mut child) = child_res else {
                let mut st = nettop_state().lock().unwrap();
                st.running = false;
                st.last_exit_at = Some(Instant::now());
                return;
            };

            NETTOP_CHILD_PID.store(child.id() as i32, Ordering::SeqCst);
            let Some(stdout) = child.stdout.take() else {
                let _ = child.kill();
                let _ = child.wait();
                NETTOP_CHILD_PID.store(0, Ordering::SeqCst);
                let mut st = nettop_state().lock().unwrap();
                st.running = false;
                st.last_exit_at = Some(Instant::now());
                return;
            };

            let mut reader = BufReader::new(stdout);
            let mut line = String::with_capacity(128);
            let mut seen_header = false;
            let mut csv_cols = NettopCsvCols {
                proc_idx: 0,
                rx_idx: 1,
                tx_idx: 2,
            };
            let mut frame_idx: u64 = 0;
            let mut prev_header_at: Option<Instant> = None;
            let mut cur_frame_dt: f64 = 1.0;
            let mut cur_frame_seq: u64 = 0;

            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }

                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }

                if let Some(parsed_cols) = parse_nettop_header(trimmed) {
                    csv_cols = parsed_cols;
                    let now = Instant::now();
                    if seen_header {
                        frame_idx = frame_idx.saturating_add(1);
                    } else {
                        seen_header = true;
                        frame_idx = 0;
                    }

                    let should_stop = {
                        let mut st = nettop_state().lock().unwrap();
                        let idle = st
                            .last_polled_at
                            .map(|t| t.elapsed() >= NETTOP_IDLE_TIMEOUT)
                            .unwrap_or(true);
                        if NETTOP_STOP.load(Ordering::SeqCst) || idle {
                            true
                        } else {
                            if frame_idx >= 1 {
                                cur_frame_dt = prev_header_at
                                    .map(|t| now.duration_since(t).as_secs_f64())
                                    .unwrap_or(1.0)
                                    .clamp(0.15, 10.0);
                                st.frame_seq = st.frame_seq.saturating_add(1);
                                cur_frame_seq = st.frame_seq;
                                st.last_frame_at = Some(now);
                                st.last_frame_dt = cur_frame_dt;
                                st.ready = true;
                            }
                            prev_header_at = Some(now);
                            false
                        }
                    };
                    if should_stop {
                        break;
                    }
                    continue;
                }

                // Skip frame 0 (initial cumulative snapshot on already-open sockets)
                if !seen_header || frame_idx == 0 {
                    continue;
                }

                if let Some((pid, rx, tx)) = parse_nettop_csv_line_with_cols(trimmed, csv_cols) {
                    let rx_bps = (rx as f64) / cur_frame_dt;
                    let tx_bps = (tx as f64) / cur_frame_dt;
                    let mut st = nettop_state().lock().unwrap();
                    let entry = st.pid_totals.entry(pid).or_insert((0, 0));
                    entry.0 = entry.0.saturating_add(rx);
                    entry.1 = entry.1.saturating_add(tx);
                    st.pid_rates.insert(pid, (rx_bps, tx_bps, cur_frame_seq));
                }
            }

            let _ = child.kill();
            let _ = child.wait();
            NETTOP_CHILD_PID.store(0, Ordering::SeqCst);
            let mut st = nettop_state().lock().unwrap();
            st.running = false;
            st.last_exit_at = Some(Instant::now());
        });
}

pub fn nettop_monitor_pid_native() -> Option<i32> {
    let pid = NETTOP_CHILD_PID.load(Ordering::SeqCst);
    if pid > 0 {
        Some(pid)
    } else {
        None
    }
}

pub fn stop_process_network_monitor_native() {
    NETTOP_STOP.store(true, Ordering::SeqCst);
    let pid = NETTOP_CHILD_PID.load(Ordering::SeqCst);
    if pid > 0 {
        unsafe {
            extern "C" {
                fn kill(pid: i32, sig: i32) -> i32;
            }
            let _ = kill(pid, 15); // SIGTERM
        }
    }
}

pub fn sample_process_network_native(pids: &[i32]) -> ProcessNetworkSnapshot {
    ensure_nettop_monitor_running();
    let st = nettop_state().lock().unwrap();
    let frame_elapsed = st
        .last_frame_at
        .map(|t| t.elapsed().as_secs_f64())
        .unwrap_or(f64::INFINITY);
    let fresh = st.ready && frame_elapsed <= 3.5;

    let mut samples = HashMap::with_capacity(pids.len());
    for &pid in pids {
        let (rx_bytes, tx_bytes) = st.pid_totals.get(&pid).copied().unwrap_or((0, 0));
        let (rx_rate_bps, tx_rate_bps) = if fresh {
            if let Some(&(rx_r, tx_r, seq)) = st.pid_rates.get(&pid) {
                // Only treat rate as active if seen in the latest or immediately prior frame
                if st.frame_seq.saturating_sub(seq) <= 1 {
                    (rx_r, tx_r)
                } else {
                    (0.0, 0.0)
                }
            } else {
                (0.0, 0.0)
            }
        } else {
            (0.0, 0.0)
        };
        if rx_bytes > 0 || tx_bytes > 0 || rx_rate_bps > 0.0 || tx_rate_bps > 0.0 {
            samples.insert(
                pid,
                ProcessNetworkSample {
                    pid,
                    rx_bytes,
                    tx_bytes,
                    rx_rate_bps,
                    tx_rate_bps,
                },
            );
        }
    }

    ProcessNetworkSnapshot {
        samples,
        frame_seq: st.frame_seq,
        frame_elapsed_secs: if frame_elapsed.is_finite() {
            frame_elapsed
        } else {
            0.0
        },
        ready: st.ready && st.running,
    }
}

pub fn list_direct_child_pids_native(ppid: i32) -> Vec<i32> {
    if ppid <= 0 {
        return Vec::new();
    }
    let mut buf = vec![0i32; 64];
    let bytes = (buf.len() * std::mem::size_of::<i32>()) as i32;
    let count = unsafe { proc_listchildpids(ppid, buf.as_mut_ptr().cast(), bytes) };
    if count <= 0 {
        return Vec::new();
    }
    buf.into_iter()
        .take(count as usize)
        .filter(|&p| p > 0)
        .collect()
}

pub fn terminate_process_pid_native(pid: i32) -> Result<(), String> {
    if pid <= 0 {
        return Err("Invalid process ID.".to_string());
    }
    let self_pid = std::process::id() as i32;
    if pid == self_pid {
        return Err("Cannot end the main browser process.".to_string());
    }
    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    let rc = unsafe { kill(pid, 15) }; // SIGTERM
    if rc == 0 {
        Ok(())
    } else {
        Err(format!("Failed to end process {pid}."))
    }
}

pub fn collect_webview_pids_native(
    app: &tauri::AppHandle,
    labels: Vec<String>,
    include_private_store: bool,
    include_ephemeral_store: bool,
) -> tokio::sync::oneshot::Receiver<WebviewPidSnapshot> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fb = tx_cell.clone();
    let app_c = app.clone();

    let scheduled = app.run_on_main_thread(move || {
        let mut snap = WebviewPidSnapshot::default();
        let gpu_set: HashSet<i32> = HashSet::new();
        let mut net_set: HashSet<i32> = HashSet::new();
        let mut net_api_seen = false;
        let mut net_api_ok = false;

        if let Some(mtm) = MainThreadMarker::new() {
            unsafe {
                let default_store = WKWebsiteDataStore::defaultDataStore(mtm);
                let p = probe_network_process_identifier(&default_store);
                net_api_seen = true;
                net_api_ok |= p.selector_available;
                if let Some(pid) = p.pid {
                    net_set.insert(pid);
                }
                if include_private_store {
                    let priv_store = shared_private_website_data_store_on_main(mtm);
                    let p = probe_network_process_identifier(&priv_store);
                    net_api_ok |= p.selector_available;
                    if let Some(pid) = p.pid {
                        net_set.insert(pid);
                    }
                }
                if include_ephemeral_store {
                    let eph_store = crate::native::shared_ephemeral_website_data_store_on_main(mtm);
                    let p = probe_network_process_identifier(&eph_store);
                    net_api_ok |= p.selector_available;
                    if let Some(pid) = p.pid {
                        net_set.insert(pid);
                    }
                }
            }
        }

        let map_cell = Arc::new(Mutex::new((
            HashMap::<String, i32>::new(),
            gpu_set,
            net_set,
            false, // web_api_seen
            false, // web_api_ok
            false, // gpu_api_seen
            false, // gpu_api_ok
            net_api_seen,
            net_api_ok,
        )));

        for lbl in labels {
            if let Some(wv) = app_c.get_webview(&lbl) {
                let lbl_c = lbl.clone();
                let cell_c = map_cell.clone();
                let _ = wv.with_webview(move |pv| unsafe {
                    let wk = pv.inner() as *const WKWebView;
                    if wk.is_null() {
                        return;
                    }
                    let wk_ref = &*wk;
                    let mut guard = cell_c.lock().unwrap();

                    let wp = probe_web_process_identifier(wk_ref);
                    guard.3 = true;
                    guard.4 |= wp.selector_available;
                    if let Some(pid) = wp.pid {
                        guard.0.insert(lbl_c, pid);
                    }

                    let gp = probe_gpu_process_identifier(wk_ref);
                    guard.5 = true;
                    guard.6 |= gp.selector_available;
                    if let Some(gpid) = gp.pid {
                        guard.1.insert(gpid);
                    }

                    let store = wk_ref.configuration().websiteDataStore();
                    let np = probe_network_process_identifier(&store);
                    guard.7 = true;
                    guard.8 |= np.selector_available;
                    if let Some(npid) = np.pid {
                        guard.2.insert(npid);
                    }
                    let wnp = probe_webview_network_process_identifier(wk_ref);
                    guard.8 |= wnp.selector_available;
                    if let Some(npid) = wnp.pid {
                        guard.2.insert(npid);
                    }
                });
            }
        }

        let (wv_pids, gpus, nets, web_seen, web_ok, gpu_seen, gpu_ok, net_seen, net_ok) = {
            let mut guard = map_cell.lock().unwrap();
            (
                std::mem::take(&mut guard.0),
                std::mem::take(&mut guard.1),
                std::mem::take(&mut guard.2),
                guard.3,
                guard.4,
                guard.5,
                guard.6,
                guard.7,
                guard.8,
            )
        };
        snap.webview_pids = wv_pids;
        snap.gpu_pids = gpus.into_iter().collect();
        snap.network_pids = nets.into_iter().collect();
        snap.gpu_pids.sort_unstable();
        snap.network_pids.sort_unstable();
        snap.web_pid_api_available = !web_seen || web_ok;
        snap.gpu_pid_api_available = !gpu_seen || gpu_ok;
        snap.network_pid_api_available = !net_seen || net_ok;

        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(snap);
        }
    });

    if scheduled.is_err() {
        if let Some(sender) = tx_fb.lock().unwrap().take() {
            let _ = sender.send(WebviewPidSnapshot::default());
        }
    }
    rx
}

const TAB_PERF_PROBE_JS: &str = r#"(() => {
  try {
    const sym = Symbol.for('__wb_net_metrics_v1');
    const st = globalThis[sym];
    let bytes = 0;
    let reqs = 0;
    let docId = st && st.docId ? String(st.docId) : '';
    if (!docId && typeof performance !== 'undefined' && performance.timeOrigin) {
      docId = String(Math.round(performance.timeOrigin));
    }

    if (typeof performance !== 'undefined' && typeof performance.getEntriesByType === 'function') {
      const navs = performance.getEntriesByType('navigation') || [];
      for (let i = 0; i < navs.length; i++) {
        const e = navs[i];
        bytes += Number(e.transferSize || e.encodedBodySize || 0);
        reqs += 1;
      }
      if (st && st.observerActive) {
        bytes += Number(st.resBytes || 0);
        reqs += Number(st.resReqs || 0);
      } else {
        const res = performance.getEntriesByType('resource') || [];
        reqs += res.length;
        for (let i = 0; i < res.length; i++) {
          const e = res[i];
          bytes += Number(e.transferSize || e.encodedBodySize || 0);
        }
      }
    }

    const mseBytes = st ? Number(st.mseBytes || 0) : 0;
    const mseOps = st ? Number(st.mseOps || 0) : 0;
    bytes += mseBytes;
    reqs += mseOps;

    let nativeBytes = st ? Number(st.nativeMediaBytes || 0) : 0;
    if (document && typeof document.getElementsByTagName === 'function') {
      const seen = st && st.mediaSeen ? st.mediaSeen : null;
      const tags = ['video', 'audio'];
      for (let t = 0; t < tags.length; t++) {
        const els = document.getElementsByTagName(tags[t]);
        for (let i = 0; i < els.length; i++) {
          const el = els[i];
          if (!el) continue;
          const src = String(el.currentSrc || el.src || '');
          if (mseBytes > 0 && src.startsWith('blob:')) continue;
          const dec = Number(el.webkitVideoDecodedByteCount || 0) + Number(el.webkitAudioDecodedByteCount || 0);
          if (dec > 0) {
            if (seen) {
              const prev = Number(seen.get(el) || 0);
              const delta = dec >= prev ? (dec - prev) : dec;
              if (delta > 0) {
                st.nativeMediaBytes = Number(st.nativeMediaBytes || 0) + delta;
                nativeBytes = st.nativeMediaBytes;
              }
              seen.set(el, dec);
            } else {
              nativeBytes += dec;
            }
          }
        }
      }
    }
    bytes += nativeBytes;

    const domNodes = document && document.getElementsByTagName ? document.getElementsByTagName('*').length : 0;
    const act = globalThis[Symbol.for('__wb_tab_activity_v1')];
    let onCall = false;
    let uploading = false;
    let unsavedForm = false;
    if (act) {
      try {
        onCall = typeof act.isOnCall === 'function' ? Boolean(act.isOnCall()) : Boolean(act.liveTracks > 0);
        uploading = Number(act.activeUploads || 0) > 0;
        unsavedForm = Boolean(act.unsavedForm);
      } catch {}
    }
    return JSON.stringify({
      bytes: Math.max(0, Math.round(bytes)),
      reqs: Math.max(0, Math.round(reqs)),
      domNodes,
      docId,
      onCall,
      uploading,
      unsavedForm,
    });
  } catch {
    return '{"bytes":0,"reqs":0,"domNodes":0,"docId":"","onCall":false,"uploading":false,"unsavedForm":false}';
  }
})()"#;

pub fn sample_tab_page_metrics_native(
    webview: &tauri::Webview,
) -> tokio::sync::oneshot::Receiver<TabPageMetrics> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fb = tx_cell.clone();

    let scheduled = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if wk.is_null() {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(TabPageMetrics::default());
            }
            return;
        }
        let wk_ref = &*wk;
        let js = NSString::from_str(TAB_PERF_PROBE_JS);
        let tx_cb = tx_cell.clone();
        let block = RcBlock::new(move |val: *mut AnyObject, _err: *mut AnyObject| {
            let mut metrics = TabPageMetrics::default();
            if !val.is_null() {
                let desc: Option<objc2::rc::Retained<NSString>> = msg_send![val, description];
                if let Some(s) = desc {
                    if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&s.to_string()) {
                        metrics.network_bytes = parsed
                            .get("bytes")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                        metrics.request_count = parsed
                            .get("reqs")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0) as u32;
                        metrics.dom_nodes = parsed
                            .get("domNodes")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0) as u32;
                        metrics.doc_id = parsed
                            .get("docId")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        metrics.on_call = parsed
                            .get("onCall")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        metrics.uploading = parsed
                            .get("uploading")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        metrics.unsaved_form = parsed
                            .get("unsavedForm")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                    }
                }
            }
            if let Some(sender) = tx_cb.lock().unwrap().take() {
                let _ = sender.send(metrics);
            }
        });
        let _: () = msg_send![wk_ref, evaluateJavaScript: &*js, completionHandler: &*block];
    });

    if scheduled.is_err() {
        if let Some(sender) = tx_fb.lock().unwrap().take() {
            let _ = sender.send(TabPageMetrics::default());
        }
    }
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rusage_info_v4_matches_macos_abi_and_samples_self() {
        assert_eq!(std::mem::size_of::<RusageInfoV4>(), 296);
        let sample = sample_process_rusage_native(std::process::id() as i32)
            .expect("should sample current process rusage");
        assert!(sample.phys_footprint_bytes > 0);
        let (mem, cpus) = system_hardware_info_native();
        assert!(mem >= 1024 * 1024 * 512);
        assert!(cpus >= 1);
    }

    #[test]
    fn nettop_csv_parser_handles_dots_spaces_and_headers() {
        let std_cols = parse_nettop_header(",bytes_in,bytes_out,").expect("standard header");
        assert_eq!(
            std_cols,
            NettopCsvCols {
                proc_idx: 0,
                rx_idx: 1,
                tx_idx: 2
            }
        );
        assert_eq!(
            parse_nettop_csv_line_with_cols(",bytes_in,bytes_out,", std_cols),
            None
        );
        assert_eq!(parse_nettop_csv_line_with_cols("", std_cols), None);
        assert_eq!(
            parse_nettop_csv_line_with_cols("com.apple.WebKi.4812,15402000,98200,", std_cols),
            Some((4812, 15_402_000, 98_200))
        );
        assert_eq!(
            parse_nettop_csv_line_with_cols("AirPlay Receive.789,0,42,", std_cols),
            Some((789, 0, 42))
        );
        assert_eq!(
            parse_nettop_csv_line_with_cols("navigator.99102,1024,2048", std_cols),
            Some((99102, 1024, 2048))
        );
        assert_eq!(
            parse_nettop_csv_line_with_cols("badline,10,20,", std_cols),
            None
        );

        // macOS nettop with leading time column and swapped order
        let time_cols =
            parse_nettop_header("time,,bytes_out,bytes_in,").expect("time+swapped header");
        assert_eq!(
            parse_nettop_csv_line_with_cols(
                "21:01:59.123456,com.apple.WebKit.Networking.5123,4096,122880,",
                time_cols
            ),
            Some((5123, 122_880, 4096))
        );
    }
}
