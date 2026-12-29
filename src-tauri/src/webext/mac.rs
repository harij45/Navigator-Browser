use super::{
    encode_native_message, ensure_extension_compat_files, native_messaging_search_dirs,
    read_native_message, resolve_extension_resource_dir, resolve_native_host_for_candidates,
    tab_props, ExtensionCommandInfo, ExtensionDiagnosticEntry, MenuExtensionItem, CHROME_EXT_COMPAT_JS,
};
use crate::native::WebExtensionRuntimeStatus;
use crate::settings::WebExtensionRecord;
use crate::state::AppState;
use base64::Engine as _;
use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, AnyProtocol, Bool, NSObject, ProtocolObject};
use objc2::{
    define_class, msg_send, sel, AnyThread, ClassType, DefinedClass, MainThreadMarker,
    MainThreadOnly,
};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSOpenPanel, NSView, NSWindow,
};
use objc2_foundation::{
    NSArray, NSDate, NSError, NSNotFound, NSObjectProtocol, NSPoint, NSProcessInfo, NSRect,
    NSSet, NSSize, NSString, NSURL,
};
use objc2_web_kit::{
    WKScriptMessage, WKScriptMessageHandler, WKUserContentController, WKWebView,
    WKWebViewConfiguration, WKWebsiteDataStore,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, Once, OnceLock};
use tauri::{AppHandle, Manager};

struct HostHandle {
    app: AppHandle,
    state: Arc<AppState>,
}

static HOST_HANDLE: OnceLock<HostHandle> = OnceLock::new();
static WEBEXT_RUNTIME_STATUS: OnceLock<Mutex<(Vec<String>, HashMap<String, String>)>> =
    OnceLock::new();
static MENU_EXTENSIONS_CACHE: OnceLock<Mutex<Vec<MenuExtensionItem>>> = OnceLock::new();
struct BlobDownloadSession {
    file: std::fs::File,
    temp_path: PathBuf,
    filename: Option<String>,
    mime: Option<String>,
    bytes_written: u64,
}

static EXT_BADGE_COLORS: OnceLock<Mutex<HashMap<String, (Option<String>, Option<String>)>>> =
    OnceLock::new();
static EXT_DIAGNOSTICS: OnceLock<Mutex<HashMap<String, Vec<ExtensionDiagnosticEntry>>>> =
    OnceLock::new();
static BLOB_DOWNLOAD_SESSIONS: OnceLock<Mutex<HashMap<String, BlobDownloadSession>>> =
    OnceLock::new();
static WEBEXT_SYNC_GENERATION: AtomicU64 = AtomicU64::new(0);
static POPUP_REQUEST_GEN: AtomicU64 = AtomicU64::new(0);
static NEXT_NATIVE_PORT_ID: AtomicU64 = AtomicU64::new(1);
static REGISTER_PROTOCOLS_ONCE: Once = Once::new();

const MAX_DIAGNOSTICS_PER_EXT: usize = 30;

fn badge_colors_cell() -> &'static Mutex<HashMap<String, (Option<String>, Option<String>)>> {
    EXT_BADGE_COLORS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn diagnostics_cell() -> &'static Mutex<HashMap<String, Vec<ExtensionDiagnosticEntry>>> {
    EXT_DIAGNOSTICS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn now_epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn is_safe_css_color(raw: &str) -> bool {
    let s = raw.trim();
    if s.is_empty() || s.len() > 40 {
        return false;
    }
    s.bytes().all(|b| {
        b.is_ascii_alphanumeric()
            || matches!(b, b'#' | b'(' | b')' | b',' | b'.' | b'%' | b' ' | b'-' | b'/')
    })
}

fn record_extension_diagnostic(ext_id: &str, level: &str, source: &str, message: &str) {
    let clean_id = ext_id.trim();
    let clean_msg = message.trim();
    if clean_id.is_empty() || clean_msg.is_empty() {
        return;
    }
    let mut map = diagnostics_cell().lock().unwrap();
    let list = map.entry(clean_id.to_string()).or_default();
    let truncated_msg: String = clean_msg.chars().take(500).collect();
    if list.last().is_some_and(|prev| prev.message == truncated_msg && prev.source == source) {
        return;
    }
    list.push(ExtensionDiagnosticEntry {
        timestamp_ms: now_epoch_ms(),
        level: level.to_string(),
        source: source.chars().take(120).collect(),
        message: truncated_msg.clone(),
    });
    eprintln!("[webext:{clean_id}:{level}:{source}] {truncated_msg}");
    if list.len() > MAX_DIAGNOSTICS_PER_EXT {
        let excess = list.len() - MAX_DIAGNOSTICS_PER_EXT;
        list.drain(0..excess);
    }
}

pub fn get_extension_diagnostics_native(
    ext_id: Option<&str>,
) -> HashMap<String, Vec<ExtensionDiagnosticEntry>> {
    let map = diagnostics_cell().lock().unwrap();
    if let Some(id) = ext_id.map(str::trim).filter(|s| !s.is_empty()) {
        let mut out = HashMap::new();
        if let Some(entries) = map.get(id) {
            out.insert(id.to_string(), entries.clone());
        }
        out
    } else {
        map.clone()
    }
}

pub fn clear_extension_diagnostics_native(ext_id: &str) {
    let id = ext_id.trim();
    if id.is_empty() {
        diagnostics_cell().lock().unwrap().clear();
    } else {
        diagnostics_cell().lock().unwrap().remove(id);
    }
}

const NATIVE_MSG_ERROR_DOMAIN: &str = "com.navigator.desktop.nativeMessaging";

unsafe fn make_native_msg_error(code: isize, message: &str) -> Option<Retained<NSError>> {
    let err_cls = AnyClass::get(c"NSError")?;
    let dict_cls = AnyClass::get(c"NSDictionary")?;
    let ns_domain = NSString::from_str(NATIVE_MSG_ERROR_DOMAIN);
    let key = NSString::from_str("NSLocalizedDescriptionKey");
    let val = NSString::from_str(message);
    let user_info: Option<Retained<AnyObject>> =
        msg_send![dict_cls, dictionaryWithObject: &*val, forKey: &*key];
    let user_info_ptr = user_info
        .as_ref()
        .map(|d| Retained::as_ptr(d) as *const AnyObject)
        .unwrap_or(std::ptr::null());
    msg_send![
        err_cls,
        errorWithDomain: &*ns_domain,
        code: code,
        userInfo: user_info_ptr
    ]
}

unsafe fn objc_to_json_bytes(obj: &AnyObject) -> Result<Vec<u8>, String> {
    let ser_cls =
        AnyClass::get(c"NSJSONSerialization").ok_or("NSJSONSerialization unavailable.")?;
    // NSJSONWritingFragmentsAllowed = 1 << 2
    let mut err: *mut NSError = std::ptr::null_mut();
    let data: Option<Retained<AnyObject>> = msg_send![
        ser_cls,
        dataWithJSONObject: obj,
        options: 4usize,
        error: &mut err
    ];
    let Some(data) = data else {
        let msg = if !err.is_null() {
            (&*err).localizedDescription().to_string()
        } else {
            "Message is not JSON-serializable.".to_string()
        };
        return Err(msg);
    };
    let len: usize = msg_send![&*data, length];
    if len == 0 {
        return Err("Serialized native message is empty.".to_string());
    }
    let bytes_ptr: *const u8 = msg_send![&*data, bytes];
    if bytes_ptr.is_null() {
        return Err("Serialized native message buffer is null.".to_string());
    }
    Ok(std::slice::from_raw_parts(bytes_ptr, len).to_vec())
}

unsafe fn json_bytes_to_objc(bytes: &[u8]) -> Result<Retained<AnyObject>, String> {
    let data_cls = AnyClass::get(c"NSData").ok_or("NSData unavailable.")?;
    let ser_cls =
        AnyClass::get(c"NSJSONSerialization").ok_or("NSJSONSerialization unavailable.")?;
    let data: Option<Retained<AnyObject>> = msg_send![
        data_cls,
        dataWithBytes: bytes.as_ptr() as *const std::ffi::c_void,
        length: bytes.len()
    ];
    let data = data.ok_or("Failed to wrap JSON bytes in NSData.")?;
    // NSJSONReadingFragmentsAllowed = 1 << 2
    let mut err: *mut NSError = std::ptr::null_mut();
    let obj: Option<Retained<AnyObject>> = msg_send![
        ser_cls,
        JSONObjectWithData: &*data,
        options: 4usize,
        error: &mut err
    ];
    match obj {
        Some(o) => Ok(o),
        None => {
            let msg = if !err.is_null() {
                (&*err).localizedDescription().to_string()
            } else {
                "Native messaging host returned invalid JSON.".to_string()
            };
            Err(msg)
        }
    }
}

/// Wrapper so a copied Objective-C reply block can be moved back to the main thread
/// without being accessed or dropped off the main thread.
struct SendReplyBlock(*mut block2::Block<dyn Fn(*mut AnyObject, *mut NSError)>);
unsafe impl Send for SendReplyBlock {}

impl SendReplyBlock {
    unsafe fn copy_from(
        handler: &DynBlock<dyn Fn(*mut AnyObject, *mut NSError)>,
    ) -> Option<Self> {
        let copied = RcBlock::copy(handler as *const _ as *mut _)?;
        Some(Self(RcBlock::into_raw(copied)))
    }

    unsafe fn invoke_and_drop(self, reply: *mut AnyObject, err: *mut NSError) {
        let Some(block) = RcBlock::from_raw(self.0) else {
            return;
        };
        block.call((reply, err));
    }
}

fn read_gecko_extension_ids(data_dir: &std::path::Path, stored_rel: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let ext_root = data_dir.join("web-extensions");
    let Ok(res_dir) = resolve_extension_resource_dir(&ext_root, stored_rel) else {
        return ids;
    };
    for name in ["manifest.orig.json", "manifest.json"] {
        let Ok(raw) = std::fs::read_to_string(res_dir.join(name)) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        for section in ["browser_specific_settings", "applications"] {
            if let Some(gid) = val
                .get(section)
                .and_then(|s| s.get("gecko"))
                .and_then(|g| g.get("id"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if !ids.iter().any(|existing: &String| existing.eq_ignore_ascii_case(gid)) {
                    ids.push(gid.to_string());
                }
            }
        }
        if !ids.is_empty() {
            break;
        }
    }
    ids
}

fn resolve_host_for_context(
    host_name: &str,
    ext_id: &str,
    base_url: Option<&str>,
) -> Result<(PathBuf, String), String> {
    let (data_dir, store_id, stored_rel) = if let Some(host) = HOST_HANDLE.get() {
        let guard = host.state.inner.read().unwrap();
        let (sid, rel) = guard
            .browser_settings
            .extensions
            .web_extensions
            .iter()
            .find(|r| r.id == ext_id)
            .map(|r| (r.store_id.clone(), r.path.clone()))
            .unwrap_or_default();
        (Some(host.state.data_dir.clone()), sid, rel)
    } else {
        (None, String::new(), String::new())
    };
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let search_dirs = native_messaging_search_dirs(home.as_deref(), data_dir.as_deref());

    let mut candidate_origins = Vec::new();
    if !store_id.is_empty() {
        candidate_origins.push(format!("chrome-extension://{store_id}/"));
    }
    if !ext_id.is_empty() {
        candidate_origins.push(format!("chrome-extension://{ext_id}/"));
    }
    if let Some(url) = base_url {
        if !url.is_empty() {
            candidate_origins.push(url.to_string());
        }
    }

    let mut candidate_extension_ids = Vec::new();
    if let Some(ref d) = data_dir {
        if !stored_rel.is_empty() {
            candidate_extension_ids.extend(read_gecko_extension_ids(d, &stored_rel));
        }
    }
    if !store_id.is_empty() {
        candidate_extension_ids.push(store_id);
    }
    if !ext_id.is_empty() {
        candidate_extension_ids.push(ext_id.to_string());
    }

    match resolve_native_host_for_candidates(
        host_name,
        &search_dirs,
        &candidate_origins,
        &candidate_extension_ids,
    ) {
        Ok(pair) => {
            eprintln!(
                "[native-messaging:{host_name}] resolved '{}' for {ext_id}",
                pair.0.display()
            );
            Ok(pair)
        }
        Err(err) => {
            eprintln!("[native-messaging:{host_name}] resolve failed for {ext_id}: {err}");
            Err(err)
        }
    }
}

fn spawn_native_host_process(
    exec_path: &PathBuf,
    origin: &str,
) -> Result<Child, String> {
    let mut cmd = Command::new(exec_path);
    cmd.arg(origin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(parent) = exec_path.parent() {
        cmd.current_dir(parent);
    }
    cmd.spawn()
        .map_err(|e| format!("Failed to start native messaging host: {e}"))
}

fn spawn_stderr_drain(
    host_name: String,
    stderr: std::process::ChildStderr,
    last_stderr: Arc<Mutex<String>>,
) {
    let _ = std::thread::Builder::new()
        .name(format!("webext-native-stderr-{host_name}"))
        .spawn(move || {
            let reader = BufReader::new(stderr);
            let mut total = 0usize;
            for line_res in reader.lines() {
                let Ok(line) = line_res else {
                    break;
                };
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                eprintln!("[native-messaging:{host_name}] {trimmed}");
                if total < 4096 {
                    let mut buf = last_stderr.lock().unwrap();
                    if !buf.is_empty() {
                        buf.push(' ');
                    }
                    let take = trimmed.chars().take(512).collect::<String>();
                    total += take.len();
                    buf.push_str(&take);
                }
            }
        });
}

fn format_host_exit_error(
    host_name: &str,
    status: Option<std::process::ExitStatus>,
    last_stderr: &Arc<Mutex<String>>,
) -> String {
    let detail = last_stderr.lock().unwrap().trim().to_string();
    let base = match status {
        Some(st) => {
            if let Some(sig) = st.signal() {
                format!(
                    "Native messaging host '{host_name}' was terminated by signal {sig}."
                )
            } else if let Some(code) = st.code() {
                format!(
                    "Native messaging host '{host_name}' exited with code {code}."
                )
            } else {
                format!("Native messaging host '{host_name}' exited.")
            }
        }
        None => format!("Native messaging host '{host_name}' disconnected."),
    };
    if detail.is_empty() {
        base
    } else {
        format!("{base} ({detail})")
    }
}

unsafe fn context_identity(context: &AnyObject) -> (String, Option<String>) {
    let ext_id: Option<Retained<NSString>> = msg_send![context, uniqueIdentifier];
    let base_url: Option<Retained<NSURL>> = msg_send![context, baseURL];
    let url_str = base_url
        .and_then(|u| u.absoluteString())
        .map(|s| s.to_string());
    (ext_id.map(|s| s.to_string()).unwrap_or_default(), url_str)
}

struct NativePortState {
    ext_id: String,
    port: Retained<AnyObject>,
    writer_tx: Mutex<Option<mpsc::Sender<Vec<u8>>>>,
    child: Arc<Mutex<Option<Child>>>,
    closed: Arc<AtomicBool>,
}

unsafe fn disconnect_and_remove_port_on_main(port_id: u64, err_msg: Option<&str>) {
    let entry = NATIVE_PORTS.with(|map| map.borrow_mut().remove(&port_id));
    let Some(state) = entry else {
        return;
    };
    state.closed.store(true, Ordering::SeqCst);

    let null_ptr: *const AnyObject = std::ptr::null();
    let _: () = msg_send![&*state.port, setMessageHandler: null_ptr];
    let _: () = msg_send![&*state.port, setDisconnectHandler: null_ptr];

    // Drop writer sender to close stdin pipe cleanly.
    if let Ok(mut tx) = state.writer_tx.lock() {
        let _ = tx.take();
    }

    // Terminate and reap the child off the main thread.
    let child_arc = state.child.clone();
    let _ = std::thread::Builder::new()
        .name(format!("webext-native-reap-{port_id}"))
        .spawn(move || {
            if let Some(mut child) = child_arc.lock().unwrap().take() {
                if matches!(child.try_wait(), Ok(None)) {
                    let _ = child.kill();
                }
                let _ = child.wait();
            }
        });

    let already_disconnected: bool = msg_send![&*state.port, isDisconnected];
    if !already_disconnected {
        if let Some(msg) = err_msg {
            if let Some(ns_err) = make_native_msg_error(1, msg) {
                let _: () = msg_send![&*state.port, disconnectWithError: &*ns_err];
            } else {
                let _: () = msg_send![&*state.port, disconnect];
            }
        } else {
            let _: () = msg_send![&*state.port, disconnect];
        }
    }
    drop(state.port);
}

unsafe fn disconnect_ports_for_extension_on_main(ext_id: &str) {
    let ids: Vec<u64> = NATIVE_PORTS.with(|map| {
        map.borrow()
            .iter()
            .filter(|(_, st)| st.ext_id == ext_id)
            .map(|(id, _)| *id)
            .collect()
    });
    for id in ids {
        disconnect_and_remove_port_on_main(id, None);
    }
}

static HAS_LOADED_EXTENSIONS: AtomicBool = AtomicBool::new(false);

fn status_cell() -> &'static Mutex<(Vec<String>, HashMap<String, String>)> {
    WEBEXT_RUNTIME_STATUS.get_or_init(|| Mutex::new((Vec::new(), HashMap::new())))
}

fn menu_cache_cell() -> &'static Mutex<Vec<MenuExtensionItem>> {
    MENU_EXTENSIONS_CACHE.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn init_web_extension_host(app: AppHandle, state: Arc<AppState>) {
    let _ = HOST_HANDLE.set(HostHandle {
        app: app.clone(),
        state,
    });
    let _ = app.run_on_main_thread(move || unsafe {
        let _ = ensure_controller_on_main();
    });
}

pub fn cached_menu_extensions() -> Vec<MenuExtensionItem> {
    menu_cache_cell().lock().unwrap().clone()
}

// ── Objective-C Bridge Classes (macOS 15.4+ runtime-safe protocol conformance) ──

struct ExtTabIvars {
    tab_id: String,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "NavigatorExtTab"]
    #[ivars = ExtTabIvars]
    struct NavigatorExtTab;

    unsafe impl NSObjectProtocol for NavigatorExtTab {}

    #[allow(non_snake_case)]
    impl NavigatorExtTab {
        #[unsafe(method_id(windowForWebExtensionContext:))]
        unsafe fn windowForWebExtensionContext(
            &self,
            _context: &AnyObject,
        ) -> Option<Retained<AnyObject>> {
            let wid = HOST_HANDLE
                .get()
                .and_then(|h| {
                    let guard = h.state.inner.read().unwrap();
                    guard
                        .window_id_for_tab(&self.ivars().tab_id)
                        .or_else(|| Some(guard.focused_window_id.clone()))
                })
                .unwrap_or_else(|| "main".to_string());
            let w = get_or_create_window_obj(&wid);
            Some(Retained::into_super(w).into())
        }

        #[unsafe(method(indexInWindowForWebExtensionContext:))]
        unsafe fn indexInWindowForWebExtensionContext(&self, _context: &AnyObject) -> usize {
            let Some(host) = HOST_HANDLE.get() else {
                return NSNotFound as usize;
            };
            let guard = host.state.inner.read().unwrap();
            guard
                .window_id_for_tab(&self.ivars().tab_id)
                .and_then(|wid| guard.window(&wid))
                .and_then(|w| w.tabs.iter().position(|t| t.id == self.ivars().tab_id))
                .unwrap_or(NSNotFound as usize)
        }

        #[unsafe(method_id(webViewForWebExtensionContext:))]
        unsafe fn webViewForWebExtensionContext(
            &self,
            _context: &AnyObject,
        ) -> Option<Retained<WKWebView>> {
            TAB_WEBVIEWS.with(|m| m.borrow().get(&self.ivars().tab_id).cloned())
        }

        #[unsafe(method_id(titleForWebExtensionContext:))]
        unsafe fn titleForWebExtensionContext(
            &self,
            _context: &AnyObject,
        ) -> Option<Retained<NSString>> {
            (|| {
                let host = HOST_HANDLE.get()?;
                let guard = host.state.inner.read().unwrap();
                let tab = guard.tab_by_id(&self.ivars().tab_id)?;
                Some(NSString::from_str(&tab.title))
            })()
        }

        #[unsafe(method_id(urlForWebExtensionContext:))]
        unsafe fn urlForWebExtensionContext(
            &self,
            _context: &AnyObject,
        ) -> Option<Retained<NSURL>> {
            (|| {
                if let Some(wk) =
                    TAB_WEBVIEWS.with(|m| m.borrow().get(&self.ivars().tab_id).cloned())
                {
                    if let Some(u) = wk.URL() {
                        let s = u
                            .absoluteString()
                            .map(|ns| ns.to_string())
                            .unwrap_or_default();
                        if !s.is_empty() && s != "about:blank" {
                            return Some(u);
                        }
                    }
                }
                let host = HOST_HANDLE.get()?;
                let guard = host.state.inner.read().unwrap();
                let tab = guard.tab_by_id(&self.ivars().tab_id)?;
                if tab.url.trim().is_empty() {
                    return NSURL::URLWithString(&NSString::from_str("about:blank"));
                }
                NSURL::URLWithString(&NSString::from_str(&tab.url))
            })()
        }

        #[unsafe(method_id(pendingURLForWebExtensionContext:))]
        unsafe fn pendingURLForWebExtensionContext(
            &self,
            _context: &AnyObject,
        ) -> Option<Retained<NSURL>> {
            (|| {
                let host = HOST_HANDLE.get()?;
                let guard = host.state.inner.read().unwrap();
                let tab = guard.tab_by_id(&self.ivars().tab_id)?;
                if !tab.loading || tab.url.trim().is_empty() {
                    return None;
                }
                NSURL::URLWithString(&NSString::from_str(&tab.url))
            })()
        }

        #[unsafe(method(isLoadingCompleteForWebExtensionContext:))]
        unsafe fn isLoadingCompleteForWebExtensionContext(
            &self,
            _context: &AnyObject,
        ) -> bool {
            if let Some(host) = HOST_HANDLE.get() {
                let guard = host.state.inner.read().unwrap();
                guard
                    .tab_by_id(&self.ivars().tab_id)
                    .map(|t| !t.loading)
                    .unwrap_or(true)
            } else {
                true
            }
        }

        #[unsafe(method(isSelectedForWebExtensionContext:))]
        unsafe fn isSelectedForWebExtensionContext(&self, _context: &AnyObject) -> bool {
            if let Some(host) = HOST_HANDLE.get() {
                let guard = host.state.inner.read().unwrap();
                guard
                    .window_id_for_tab(&self.ivars().tab_id)
                    .and_then(|wid| guard.window(&wid))
                    .map(|w| w.active_tab_id.as_deref() == Some(self.ivars().tab_id.as_str()))
                    .unwrap_or(false)
            } else {
                false
            }
        }

        #[unsafe(method(isPinnedForWebExtensionContext:))]
        unsafe fn isPinnedForWebExtensionContext(&self, _context: &AnyObject) -> bool {
            if let Some(host) = HOST_HANDLE.get() {
                let guard = host.state.inner.read().unwrap();
                guard
                    .tab_by_id(&self.ivars().tab_id)
                    .map(|t| t.pinned)
                    .unwrap_or(false)
            } else {
                false
            }
        }

        #[unsafe(method(setPinned:forWebExtensionContext:completionHandler:))]
        unsafe fn setPinned_forWebExtensionContext_completionHandler(
            &self,
            pinned: bool,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            if let Some(host) = HOST_HANDLE.get() {
                let tab_id = self.ivars().tab_id.clone();
                let win_id = {
                    let mut guard = host.state.inner.write().unwrap();
                    let wid = guard.window_id_for_tab(&tab_id);
                    if let Some(ref w) = wid {
                        if let Some(win) = guard.window_mut(w) {
                            win.set_tab_pinned(&tab_id, pinned);
                        }
                    }
                    wid
                };
                if let Some(w) = win_id {
                    let snap = host.state.snapshot_for_window(&w);
                    crate::emit_chrome_state_snapshot_for_window(&host.app, &host.state, &w, &snap);
                }
            }
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(isReaderModeAvailableForWebExtensionContext:))]
        unsafe fn isReaderModeAvailableForWebExtensionContext(
            &self,
            _context: &AnyObject,
        ) -> bool {
            if let Some(host) = HOST_HANDLE.get() {
                let guard = host.state.inner.read().unwrap();
                guard
                    .tab_by_id(&self.ivars().tab_id)
                    .map(|t| t.is_web())
                    .unwrap_or(false)
            } else {
                false
            }
        }

        #[unsafe(method(isReaderModeActiveForWebExtensionContext:))]
        unsafe fn isReaderModeActiveForWebExtensionContext(
            &self,
            _context: &AnyObject,
        ) -> bool {
            if let Some(host) = HOST_HANDLE.get() {
                let guard = host.state.inner.read().unwrap();
                guard
                    .tab_by_id(&self.ivars().tab_id)
                    .map(|t| t.reader_mode)
                    .unwrap_or(false)
            } else {
                false
            }
        }

        #[unsafe(method(setReaderModeActive:forWebExtensionContext:completionHandler:))]
        unsafe fn setReaderModeActive_forWebExtensionContext_completionHandler(
            &self,
            active: bool,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            if let Some(host) = HOST_HANDLE.get() {
                let tab_id = self.ivars().tab_id.clone();
                let cur_active = host
                    .state
                    .inner
                    .read()
                    .unwrap()
                    .tab_by_id(&tab_id)
                    .map(|t| t.reader_mode)
                    .unwrap_or(false);
                if cur_active != active {
                    let app_c = host.app.clone();
                    let state_c = host.state.clone();
                    let win_id = host
                        .state
                        .inner
                        .read()
                        .unwrap()
                        .window_id_for_tab(&tab_id)
                        .unwrap_or_else(|| host.state.focused_window_id());
                    tauri::async_runtime::spawn(async move {
                        let _ = crate::toggle_reader_mode_in_window(&app_c, &state_c, &win_id).await;
                    });
                }
            }
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(setSelected:forWebExtensionContext:completionHandler:))]
        unsafe fn setSelected_forWebExtensionContext_completionHandler(
            &self,
            selected: bool,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            if selected {
                if let Some(host) = HOST_HANDLE.get() {
                    let app = host.app.clone();
                    let state = host.state.clone();
                    let tab_id = self.ivars().tab_id.clone();
                    let _ = crate::switch_to_tab(&app, &state, &tab_id);
                }
            }
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(duplicateUsingConfiguration:forWebExtensionContext:completionHandler:))]
        unsafe fn duplicateUsingConfiguration_forWebExtensionContext_completionHandler(
            &self,
            configuration: &AnyObject,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut AnyObject, *mut NSError)>,
        ) {
            let mut dup_tab: Option<Retained<NavigatorExtTab>> = None;
            if let Some(host) = HOST_HANDLE.get() {
                let should_be_active: bool = msg_send![configuration, shouldBeActive];
                let current_url = {
                    let guard = host.state.inner.read().unwrap();
                    guard
                        .tab_by_id(&self.ivars().tab_id)
                        .map(|t| t.url.clone())
                        .unwrap_or_default()
                };
                if current_url.trim().is_empty() {
                    let snap = crate::create_new_home_tab(&host.app, &host.state);
                    if let Some(id) = snap.active_tab_id {
                        dup_tab = Some(get_or_create_tab_obj(&id));
                    }
                } else if let Ok(new_id) = crate::open_url_in_new_tab(
                    &host.app,
                    &host.state,
                    &current_url,
                    should_be_active,
                    Some(&self.ivars().tab_id),
                ) {
                    dup_tab = Some(get_or_create_tab_obj(&new_id));
                }
            }
            let ptr = dup_tab
                .as_ref()
                .map(|t| Retained::as_ptr(t) as *mut AnyObject)
                .unwrap_or(std::ptr::null_mut());
            completion_handler.call((ptr, std::ptr::null_mut()));
        }

        #[unsafe(method(takeSnapshotUsingConfiguration:forWebExtensionContext:completionHandler:))]
        unsafe fn takeSnapshotUsingConfiguration_forWebExtensionContext_completionHandler(
            &self,
            configuration: Option<&AnyObject>,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut AnyObject, *mut NSError)>,
        ) {
            if let Some(wk) =
                TAB_WEBVIEWS.with(|m| m.borrow().get(&self.ivars().tab_id).cloned())
            {
                let cfg_ptr: *const AnyObject = configuration
                    .map(|c| c as *const AnyObject)
                    .unwrap_or(std::ptr::null());
                let _: () = msg_send![
                    &*wk,
                    takeSnapshotWithConfiguration: cfg_ptr,
                    completionHandler: completion_handler
                ];
            } else {
                completion_handler.call((std::ptr::null_mut(), std::ptr::null_mut()));
            }
        }

        #[unsafe(method(detectWebpageLocaleForWebExtensionContext:completionHandler:))]
        unsafe fn detectWebpageLocaleForWebExtensionContext_completionHandler(
            &self,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut AnyObject, *mut NSError)>,
        ) {
            let locale_opt: Option<Retained<AnyObject>> = AnyClass::get(c"NSLocale")
                .and_then(|cls| msg_send![cls, currentLocale]);
            let ptr = locale_opt
                .as_ref()
                .map(|l| Retained::as_ptr(l) as *mut AnyObject)
                .unwrap_or(std::ptr::null_mut());
            completion_handler.call((ptr, std::ptr::null_mut()));
        }

        #[unsafe(method(isPlayingAudioForWebExtensionContext:))]
        unsafe fn isPlayingAudioForWebExtensionContext(&self, _context: &AnyObject) -> bool {
            if let Some(host) = HOST_HANDLE.get() {
                let guard = host.state.inner.read().unwrap();
                guard
                    .tab_by_id(&self.ivars().tab_id)
                    .map(|t| t.audible)
                    .unwrap_or(false)
            } else {
                false
            }
        }

        #[unsafe(method(isMutedForWebExtensionContext:))]
        unsafe fn isMutedForWebExtensionContext(&self, _context: &AnyObject) -> bool {
            if let Some(host) = HOST_HANDLE.get() {
                let guard = host.state.inner.read().unwrap();
                guard
                    .tab_by_id(&self.ivars().tab_id)
                    .map(|t| t.muted)
                    .unwrap_or(false)
            } else {
                false
            }
        }

        #[unsafe(method(setMuted:forWebExtensionContext:completionHandler:))]
        unsafe fn setMuted_forWebExtensionContext_completionHandler(
            &self,
            muted: bool,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            if let Some(host) = HOST_HANDLE.get() {
                let tab_id = self.ivars().tab_id.clone();
                {
                    let mut guard = host.state.inner.write().unwrap();
                    if let Some(t) = guard.tab_by_id_mut(&tab_id) {
                        t.muted = muted;
                    }
                }
                if let Some(wv) = host.app.get_webview(&tab_id) {
                    crate::apply_tab_muted_to_webview(&wv, muted);
                }
                crate::webext::notify_tab_properties_changed_native(
                    &host.app,
                    tab_id,
                    tab_props::MUTED,
                );
                crate::bridge::emit_chrome_state(&host.app, &host.state);
            }
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(sizeForWebExtensionContext:))]
        unsafe fn sizeForWebExtensionContext(&self, _context: &AnyObject) -> NSSize {
            if let Some(wk) =
                TAB_WEBVIEWS.with(|m| m.borrow().get(&self.ivars().tab_id).cloned())
            {
                return wk.bounds().size;
            }
            NSSize::new(1280.0, 800.0)
        }

        #[unsafe(method(zoomFactorForWebExtensionContext:))]
        unsafe fn zoomFactorForWebExtensionContext(&self, _context: &AnyObject) -> f64 {
            if let Some(wk) =
                TAB_WEBVIEWS.with(|m| m.borrow().get(&self.ivars().tab_id).cloned())
            {
                let z: f64 = msg_send![&*wk, pageZoom];
                if z > 0.0 {
                    return z;
                }
            }
            1.0
        }

        #[unsafe(method(setZoomFactor:forWebExtensionContext:completionHandler:))]
        unsafe fn setZoomFactor_forWebExtensionContext_completionHandler(
            &self,
            zoom: f64,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            if let Some(wk) =
                TAB_WEBVIEWS.with(|m| m.borrow().get(&self.ivars().tab_id).cloned())
            {
                let clamped = zoom.clamp(0.5, 3.0);
                let _: () = msg_send![&*wk, setPageZoom: clamped];
            }
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(loadURL:forWebExtensionContext:completionHandler:))]
        unsafe fn loadURL_forWebExtensionContext_completionHandler(
            &self,
            url: &NSURL,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            if let Some(host) = HOST_HANDLE.get() {
                if let Some(url_str) = url.absoluteString().map(|s| s.to_string()) {
                    let tab_id = self.ivars().tab_id.clone();
                    if let Some(wv) = host.app.get_webview(&tab_id) {
                        if let Ok(parsed) = url::Url::parse(&url_str) {
                            let _ = wv.navigate(parsed);
                        }
                    } else {
                        let app = host.app.clone();
                        let state = host.state.clone();
                        let _ = crate::navigate_tab_by_id_from_ext(&app, &state, &tab_id, &url_str);
                    }
                }
            }
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(reloadFromOrigin:forWebExtensionContext:completionHandler:))]
        unsafe fn reloadFromOrigin_forWebExtensionContext_completionHandler(
            &self,
            from_origin: bool,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            if let Some(wk) =
                TAB_WEBVIEWS.with(|m| m.borrow().get(&self.ivars().tab_id).cloned())
            {
                if from_origin {
                    let _: *mut AnyObject = msg_send![&*wk, reloadFromOrigin];
                } else {
                    let _: *mut AnyObject = msg_send![&*wk, reload];
                }
            }
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(goBackForWebExtensionContext:completionHandler:))]
        unsafe fn goBackForWebExtensionContext_completionHandler(
            &self,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            if let Some(wk) =
                TAB_WEBVIEWS.with(|m| m.borrow().get(&self.ivars().tab_id).cloned())
            {
                let _: *mut AnyObject = msg_send![&*wk, goBack];
            }
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(goForwardForWebExtensionContext:completionHandler:))]
        unsafe fn goForwardForWebExtensionContext_completionHandler(
            &self,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            if let Some(wk) =
                TAB_WEBVIEWS.with(|m| m.borrow().get(&self.ivars().tab_id).cloned())
            {
                let _: *mut AnyObject = msg_send![&*wk, goForward];
            }
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(activateForWebExtensionContext:completionHandler:))]
        unsafe fn activateForWebExtensionContext_completionHandler(
            &self,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            if let Some(host) = HOST_HANDLE.get() {
                let app = host.app.clone();
                let state = host.state.clone();
                let tab_id = self.ivars().tab_id.clone();
                let _ = crate::switch_to_tab(&app, &state, &tab_id);
            }
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(closeForWebExtensionContext:completionHandler:))]
        unsafe fn closeForWebExtensionContext_completionHandler(
            &self,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            if let Some(host) = HOST_HANDLE.get() {
                let app = host.app.clone();
                let state = host.state.clone();
                let tab_id = self.ivars().tab_id.clone();
                let _ = crate::close_tab_by_id(&app, &state, &tab_id);
            }
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(shouldGrantPermissionsOnUserGestureForWebExtensionContext:))]
        unsafe fn shouldGrantPermissionsOnUserGestureForWebExtensionContext(
            &self,
            _context: &AnyObject,
        ) -> bool {
            true
        }

        #[unsafe(method(shouldBypassPermissionsForWebExtensionContext:))]
        unsafe fn shouldBypassPermissionsForWebExtensionContext(
            &self,
            _context: &AnyObject,
        ) -> bool {
            false
        }
    }
);

impl NavigatorExtTab {
    fn new_for_tab(tab_id: String) -> Retained<Self> {
        let this = Self::alloc().set_ivars(ExtTabIvars { tab_id });
        unsafe { msg_send![super(this), init] }
    }
}

struct ExtWindowIvars {
    win_id: String,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "NavigatorExtWindow"]
    #[ivars = ExtWindowIvars]
    struct NavigatorExtWindow;

    unsafe impl NSObjectProtocol for NavigatorExtWindow {}

    #[allow(non_snake_case)]
    impl NavigatorExtWindow {
        #[unsafe(method_id(tabsForWebExtensionContext:))]
        unsafe fn tabsForWebExtensionContext(
            &self,
            _context: &AnyObject,
        ) -> Retained<NSArray<AnyObject>> {
            let mut objs: Vec<Retained<AnyObject>> = Vec::new();
            if let Some(host) = HOST_HANDLE.get() {
                let tab_ids: Vec<String> = {
                    let guard = host.state.inner.read().unwrap();
                    guard
                        .window(&self.ivars().win_id)
                        .map(|w| w.tabs.iter().map(|t| t.id.clone()).collect())
                        .unwrap_or_default()
                };
                for id in tab_ids {
                    let tab_obj = get_or_create_tab_obj(&id);
                    objs.push(Retained::into_super(tab_obj).into());
                }
            }
            NSArray::from_retained_slice(&objs)
        }

        #[unsafe(method_id(activeTabForWebExtensionContext:))]
        unsafe fn activeTabForWebExtensionContext(
            &self,
            _context: &AnyObject,
        ) -> Option<Retained<AnyObject>> {
            (|| {
                let host = HOST_HANDLE.get()?;
                let active_id = host
                    .state
                    .inner
                    .read()
                    .unwrap()
                    .window(&self.ivars().win_id)
                    .and_then(|w| w.active_tab_id.clone())?;
                let tab_obj = get_or_create_tab_obj(&active_id);
                Some(Retained::into_super(tab_obj).into())
            })()
        }

        #[unsafe(method(windowTypeForWebExtensionContext:))]
        unsafe fn windowTypeForWebExtensionContext(&self, _context: &AnyObject) -> isize {
            0 // WKWebExtensionWindowTypeNormal
        }

        #[unsafe(method(windowStateForWebExtensionContext:))]
        unsafe fn windowStateForWebExtensionContext(&self, _context: &AnyObject) -> isize {
            if let Some(host) = HOST_HANDLE.get() {
                if let Some(win) = host.app.get_window(&self.ivars().win_id) {
                    if win.is_fullscreen().unwrap_or(false) {
                        return 3; // Fullscreen
                    }
                    if win.is_minimized().unwrap_or(false) {
                        return 1; // Minimized
                    }
                    if win.is_maximized().unwrap_or(false) {
                        return 2; // Maximized
                    }
                }
            }
            0 // Normal
        }

        #[unsafe(method(isPrivateForWebExtensionContext:))]
        unsafe fn isPrivateForWebExtensionContext(&self, _context: &AnyObject) -> bool {
            HOST_HANDLE
                .get()
                .map(|h| {
                    h.state.is_window_private(&self.ivars().win_id)
                        || !h.state.inner.read().unwrap().browser_settings.keep_signed_in
                })
                .unwrap_or(false)
        }

        #[unsafe(method(frameForWebExtensionContext:))]
        unsafe fn frameForWebExtensionContext(&self, _context: &AnyObject) -> NSRect {
            if let Some(ns_win) = get_ns_window_for_id(&self.ivars().win_id) {
                return ns_win.frame();
            }
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1280.0, 820.0))
        }

        #[unsafe(method(screenFrameForWebExtensionContext:))]
        unsafe fn screenFrameForWebExtensionContext(&self, _context: &AnyObject) -> NSRect {
            if let Some(ns_win) = get_ns_window_for_id(&self.ivars().win_id) {
                if let Some(screen) = ns_win.screen() {
                    return screen.frame();
                }
            }
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1440.0, 900.0))
        }

        #[unsafe(method(focusForWebExtensionContext:completionHandler:))]
        unsafe fn focusForWebExtensionContext_completionHandler(
            &self,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            if let Some(host) = HOST_HANDLE.get() {
                if let Some(win) = host.app.get_window(&self.ivars().win_id) {
                    let _ = win.set_focus();
                }
            }
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(setWindowState:forWebExtensionContext:completionHandler:))]
        unsafe fn setWindowState_forWebExtensionContext_completionHandler(
            &self,
            state: isize,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            if let Some(host) = HOST_HANDLE.get() {
                if let Some(win) = host.app.get_window(&self.ivars().win_id) {
                    match state {
                        1 => {
                            let _ = win.minimize();
                        }
                        2 => {
                            let _ = win.maximize();
                        }
                        3 => {
                            let _ = win.set_fullscreen(true);
                        }
                        _ => {
                            let _ = win.set_fullscreen(false);
                            let _ = win.unminimize();
                            let _ = win.unmaximize();
                        }
                    }
                }
            }
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(setFrame:forWebExtensionContext:completionHandler:))]
        unsafe fn setFrame_forWebExtensionContext_completionHandler(
            &self,
            frame: NSRect,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            if let Some(ns_win) = get_ns_window_for_id(&self.ivars().win_id) {
                if frame.size.width >= 320.0 && frame.size.height >= 240.0 {
                    let _: () = msg_send![&*ns_win, setFrame: frame, display: true];
                }
            }
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(closeForWebExtensionContext:completionHandler:))]
        unsafe fn closeForWebExtensionContext_completionHandler(
            &self,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            if let Some(host) = HOST_HANDLE.get() {
                if let Some(win) = host.app.get_window(&self.ivars().win_id) {
                    let _ = win.close();
                }
            }
            completion_handler.call((std::ptr::null_mut(),));
        }
    }
);

impl NavigatorExtWindow {
    fn new_for_window(win_id: String) -> Retained<Self> {
        let this = Self::alloc().set_ivars(ExtWindowIvars { win_id });
        unsafe { msg_send![super(this), init] }
    }
}

unsafe fn prompt_extension_permission_dialog(
    context: &AnyObject,
    heading: &str,
    items: &[String],
) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let ext_name = {
        let ext_obj: Option<Retained<AnyObject>> = msg_send![context, webExtension];
        ext_obj
            .and_then(|e| {
                let s: Option<Retained<NSString>> = msg_send![&*e, displayName];
                s.map(|ns| ns.to_string())
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "This extension".to_string())
    };
    let mut shown: Vec<String> = items.iter().take(8).cloned().collect();
    if items.len() > 8 {
        shown.push(format!("… and {} more", items.len() - 8));
    }
    let body = if shown.is_empty() {
        format!("“{ext_name}” is requesting additional permissions.")
    } else {
        format!(
            "“{ext_name}” is requesting permission to:\n\n• {}",
            shown.join("\n• ")
        )
    };
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(&NSString::from_str(heading));
    alert.setInformativeText(&NSString::from_str(&body));
    alert.addButtonWithTitle(&NSString::from_str("Allow"));
    alert.addButtonWithTitle(&NSString::from_str("Deny"));
    alert.runModal() == NSAlertFirstButtonReturn
}

unsafe fn describe_nsset_items(set_obj: &AnyObject, kind: &str) -> Vec<String> {
    let mut out = Vec::new();
    let arr: Option<Retained<NSArray<AnyObject>>> = msg_send![set_obj, allObjects];
    if let Some(arr) = arr {
        for i in 0..arr.count() {
            let item = arr.objectAtIndex(i);
            let label = match kind {
                "url" => {
                    let s: Option<Retained<NSString>> = msg_send![&*item, absoluteString];
                    s.map(|ns| ns.to_string())
                }
                "pattern" => {
                    let s: Option<Retained<NSString>> = msg_send![&*item, string];
                    s.map(|ns| ns.to_string())
                }
                _ => {
                    let s: Option<Retained<NSString>> = msg_send![&*item, description];
                    s.map(|ns| ns.to_string())
                }
            };
            if let Some(text) = label {
                let t = text.trim();
                if !t.is_empty() {
                    out.push(t.to_string());
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

struct ExtMsgHandlerIvars;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WbExtScriptMessageHandler"]
    #[ivars = ExtMsgHandlerIvars]
    struct WbExtScriptMessageHandler;

    unsafe impl NSObjectProtocol for WbExtScriptMessageHandler {}

    unsafe impl WKScriptMessageHandler for WbExtScriptMessageHandler {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        unsafe fn user_content_controller_did_receive_script_message(
            &self,
            _ucc: &WKUserContentController,
            message: &WKScriptMessage,
        ) {
            let name = message.name().to_string();
            let body = message.body();
            let Ok(json_bytes) = objc_to_json_bytes(&body) else {
                return;
            };
            let Ok(val) = serde_json::from_slice::<serde_json::Value>(&json_bytes) else {
                return;
            };
            let ext_id = val
                .get("extId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if ext_id.is_empty() {
                return;
            }
            if name == "__wbExtBadge" {
                let kind = val.get("kind").and_then(|v| v.as_str()).unwrap_or("");
                let color = val.get("color").and_then(|v| v.as_str()).unwrap_or("").trim();
                if is_safe_css_color(color) {
                    let changed = {
                        let mut map = badge_colors_cell().lock().unwrap();
                        let entry = map.entry(ext_id.to_string()).or_insert((None, None));
                        let next = Some(color.to_string());
                        if kind == "bg" && entry.0 != next {
                            entry.0 = next;
                            true
                        } else if kind == "fg" && entry.1 != next {
                            entry.1 = next;
                            true
                        } else {
                            false
                        }
                    };
                    if changed {
                        refresh_menu_extensions_cache_on_main();
                    }
                }
            } else if name == "__wbExtDiag" {
                let level = val.get("level").and_then(|v| v.as_str()).unwrap_or("error");
                let source = val.get("source").and_then(|v| v.as_str()).unwrap_or("extension");
                let msg = val.get("message").and_then(|v| v.as_str()).unwrap_or("");
                record_extension_diagnostic(ext_id, level, source, msg);
            } else if name == "__wbExtDownload" {
                let action = val.get("action").and_then(|v| v.as_str()).unwrap_or("");
                if !action.is_empty() {
                    let transfer_id = val
                        .get("transferId")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if transfer_id.is_empty() {
                        return;
                    }
                    let sessions = BLOB_DOWNLOAD_SESSIONS.get_or_init(|| Mutex::new(HashMap::new()));
                    if action == "blob_start" {
                        let filename = val
                            .get("filename")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(String::from);
                        let mime = val
                            .get("mime")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(String::from);
                        let temp_path = std::env::temp_dir()
                            .join(format!("navigator-ext-dl-{}.part", uuid::Uuid::new_v4()));
                        match std::fs::File::create(&temp_path) {
                            Ok(file) => {
                                eprintln!(
                                    "[webext:{ext_id}] blob download started: id={transfer_id} filename={filename:?}"
                                );
                                let mut guard = sessions.lock().unwrap();
                                guard.insert(
                                    transfer_id,
                                    BlobDownloadSession {
                                        file,
                                        temp_path,
                                        filename,
                                        mime,
                                        bytes_written: 0,
                                    },
                                );
                            }
                            Err(err) => {
                                eprintln!(
                                    "[webext:{ext_id}] blob download create temp failed: {err}"
                                );
                            }
                        }
                    } else if action == "blob_chunk" {
                        if let Some(b64) = val.get("data").and_then(|v| v.as_str()) {
                            if let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(b64) {
                                let mut guard = sessions.lock().unwrap();
                                if let Some(sess) = guard.get_mut(&transfer_id) {
                                    if sess.file.write_all(&decoded).is_ok() {
                                        sess.bytes_written = sess.bytes_written.saturating_add(decoded.len() as u64);
                                    }
                                }
                            }
                        }
                    } else if action == "blob_end" {
                        let removed = { sessions.lock().unwrap().remove(&transfer_id) };
                        if let Some(mut sess) = removed {
                            let _ = sess.file.flush();
                            drop(sess.file);
                            eprintln!(
                                "[webext:{ext_id}] blob download complete: {} bytes -> {:?}",
                                sess.bytes_written, sess.filename
                            );
                            if let Some(host) = HOST_HANDLE.get() {
                                crate::downloader::start_temp_file_download(
                                    host.app.clone(),
                                    host.state.clone(),
                                    sess.temp_path,
                                    sess.filename,
                                    sess.mime,
                                    false,
                                );
                            } else {
                                let _ = std::fs::remove_file(&sess.temp_path);
                            }
                        }
                    } else if action == "blob_abort" {
                        let removed = { sessions.lock().unwrap().remove(&transfer_id) };
                        if let Some(sess) = removed {
                            drop(sess.file);
                            let _ = std::fs::remove_file(&sess.temp_path);
                        }
                    }
                    return;
                }

                let raw_url = val
                    .get("url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                if raw_url.is_empty() {
                    return;
                }
                let filename = val
                    .get("filename")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                let referer = val
                    .get("referer")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                let url_preview: String = raw_url.chars().take(120).collect();
                eprintln!(
                    "[webext:{ext_id}] download requested: url={url_preview} filename={filename:?}"
                );
                if let Some(host) = HOST_HANDLE.get() {
                    if raw_url.starts_with("http://") || raw_url.starts_with("https://") {
                        if let Ok(parsed) = url::Url::parse(raw_url) {
                            let suggested_path = filename.map(PathBuf::from);
                            crate::downloader::start_http_download(
                                host.app.clone(),
                                host.state.clone(),
                                parsed,
                                suggested_path,
                                referer,
                                false,
                            );
                        }
                    } else if raw_url.starts_with("data:") {
                        crate::downloader::start_data_url_download(
                            host.app.clone(),
                            host.state.clone(),
                            raw_url.to_string(),
                            filename,
                            false,
                        );
                    }
                }
            }
        }
    }
);

impl WbExtScriptMessageHandler {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(ExtMsgHandlerIvars);
        unsafe { msg_send![super(this), init] }
    }
}

struct ExtDelegateIvars;

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "NavigatorExtControllerDelegate"]
    #[ivars = ExtDelegateIvars]
    struct NavigatorExtControllerDelegate;

    unsafe impl NSObjectProtocol for NavigatorExtControllerDelegate {}

    #[allow(non_snake_case)]
    impl NavigatorExtControllerDelegate {
        #[unsafe(method_id(webExtensionController:openWindowsForExtensionContext:))]
        unsafe fn webExtensionController_openWindowsForExtensionContext(
            &self,
            _controller: &AnyObject,
            _context: &AnyObject,
        ) -> Retained<NSArray<AnyObject>> {
            let mut objs: Vec<Retained<AnyObject>> = Vec::new();
            if let Some(host) = HOST_HANDLE.get() {
                let (focused_id, all_ids): (String, Vec<String>) = {
                    let guard = host.state.inner.read().unwrap();
                    let focused = guard.focused_window_id.clone();
                    let mut ids: Vec<String> = guard.windows.keys().cloned().collect();
                    ids.sort();
                    (focused, ids)
                };
                if all_ids.contains(&focused_id) {
                    let w = get_or_create_window_obj(&focused_id);
                    objs.push(Retained::into_super(w).into());
                }
                for wid in all_ids {
                    if wid != focused_id {
                        let w = get_or_create_window_obj(&wid);
                        objs.push(Retained::into_super(w).into());
                    }
                }
            }
            if objs.is_empty() {
                if let Some(w) = ensure_main_window_obj() {
                    objs.push(Retained::into_super(w).into());
                }
            }
            NSArray::from_retained_slice(&objs)
        }

        #[unsafe(method_id(webExtensionController:focusedWindowForExtensionContext:))]
        unsafe fn webExtensionController_focusedWindowForExtensionContext(
            &self,
            _controller: &AnyObject,
            _context: &AnyObject,
        ) -> Option<Retained<AnyObject>> {
            let wid = HOST_HANDLE
                .get()
                .map(|h| h.state.focused_window_id())
                .unwrap_or_else(|| "main".to_string());
            let w = get_or_create_window_obj(&wid);
            Some(Retained::into_super(w).into())
        }

        #[unsafe(method(webExtensionController:openNewWindowUsingConfiguration:forExtensionContext:completionHandler:))]
        unsafe fn webExtensionController_openNewWindowUsingConfiguration_forExtensionContext_completionHandler(
            &self,
            _controller: &AnyObject,
            configuration: &AnyObject,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut AnyObject, *mut NSError)>,
        ) {
            let mut created_win_obj: Option<Retained<NavigatorExtWindow>> = None;
            if let Some(host) = HOST_HANDLE.get() {
                let should_focus: bool = msg_send![configuration, shouldBeFocused];
                let should_be_private: bool = msg_send![configuration, shouldBePrivate];
                let req_frame: NSRect = msg_send![configuration, frame];
                let urls_opt: Option<Retained<NSArray<NSURL>>> =
                    msg_send![configuration, tabURLs];
                let mut url_list: Vec<String> = Vec::new();
                if let Some(urls) = urls_opt {
                    for i in 0..urls.count() {
                        let url = urls.objectAtIndex(i);
                        if let Some(s) = url.absoluteString().map(|ns| ns.to_string()) {
                            let trimmed = s.trim();
                            if !trimmed.is_empty() {
                                url_list.push(trimmed.to_string());
                            }
                        }
                    }
                }
                let first_url = url_list.first().map(String::as_str);
                let initial_pos = if req_frame.origin.x.is_finite()
                    && req_frame.origin.y.is_finite()
                    && req_frame.size.width >= 320.0
                    && req_frame.size.height >= 240.0
                {
                    Some((req_frame.origin.x, req_frame.origin.y))
                } else {
                    None
                };
                match crate::create_browser_window(
                    &host.app,
                    &host.state,
                    should_be_private,
                    first_url,
                    None,
                    initial_pos,
                    false,
                ) {
                    Ok(new_wid) => {
                        for extra_url in url_list.iter().skip(1) {
                            let _ = crate::open_url_in_new_tab_in_window(
                                &host.app,
                                &host.state,
                                &new_wid,
                                extra_url,
                                false,
                                None,
                            );
                        }
                        if req_frame.size.width >= 320.0 && req_frame.size.height >= 240.0 {
                            if let Some(ns_win) = get_ns_window_for_id(&new_wid) {
                                let _: () =
                                    msg_send![&*ns_win, setFrame: req_frame, display: true];
                            }
                        }
                        if should_focus {
                            if let Some(win) = host.app.get_window(&new_wid) {
                                let _ = win.set_focus();
                            }
                        }
                        created_win_obj = Some(get_or_create_window_obj(&new_wid));
                    }
                    Err(err) => {
                        eprintln!("[webext] openNewWindow failed: {err}");
                        if let Some(u) = first_url {
                            let _ = crate::open_url_in_new_tab(
                                &host.app,
                                &host.state,
                                u,
                                true,
                                None,
                            );
                        }
                        created_win_obj = ensure_main_window_obj();
                    }
                }
            }
            let ptr = created_win_obj
                .as_ref()
                .map(|w| Retained::as_ptr(w) as *mut AnyObject)
                .unwrap_or(std::ptr::null_mut());
            completion_handler.call((ptr, std::ptr::null_mut()));
        }

        #[unsafe(method(webExtensionController:openNewTabUsingConfiguration:forExtensionContext:completionHandler:))]
        unsafe fn webExtensionController_openNewTabUsingConfiguration_forExtensionContext_completionHandler(
            &self,
            _controller: &AnyObject,
            configuration: &AnyObject,
            _context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut AnyObject, *mut NSError)>,
        ) {
            let mut created_tab: Option<Retained<NavigatorExtTab>> = None;
            if let Some(host) = HOST_HANDLE.get() {
                let url_opt: Option<Retained<NSURL>> = msg_send![configuration, url];
                let should_be_active: bool = msg_send![configuration, shouldBeActive];
                let target_win_opt: Option<Retained<AnyObject>> =
                    msg_send![configuration, window];
                let target_wid = target_win_opt
                    .as_ref()
                    .and_then(|obj| find_window_id_for_obj(Retained::as_ptr(obj)))
                    .unwrap_or_else(|| host.state.focused_window_id());
                let url_str = url_opt
                    .and_then(|u| u.absoluteString())
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                if url_str.is_empty() {
                    let snap = crate::create_new_home_tab_in_window(&host.app, &host.state, &target_wid);
                    if let Some(id) = snap.active_tab_id {
                        created_tab = Some(get_or_create_tab_obj(&id));
                    }
                } else if let Ok(tab_id) = crate::open_url_in_new_tab_in_window(
                    &host.app,
                    &host.state,
                    &target_wid,
                    &url_str,
                    should_be_active,
                    None,
                ) {
                    created_tab = Some(get_or_create_tab_obj(&tab_id));
                }
            }
            let ptr = created_tab
                .as_ref()
                .map(|t| Retained::as_ptr(t) as *mut AnyObject)
                .unwrap_or(std::ptr::null_mut());
            completion_handler.call((ptr, std::ptr::null_mut()));
        }

        #[unsafe(method(webExtensionController:openOptionsPageForExtensionContext:completionHandler:))]
        unsafe fn webExtensionController_openOptionsPageForExtensionContext_completionHandler(
            &self,
            _controller: &AnyObject,
            context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            if let Some(host) = HOST_HANDLE.get() {
                let opt_url: Option<Retained<NSURL>> = msg_send![context, optionsPageURL];
                if let Some(url_str) =
                    opt_url.and_then(|u| u.absoluteString()).map(|s| s.to_string())
                {
                    let _ = crate::open_url_in_new_tab(
                        &host.app,
                        &host.state,
                        &url_str,
                        true,
                        None,
                    );
                }
            }
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(webExtensionController:promptForPermissions:inTab:forExtensionContext:completionHandler:))]
        unsafe fn webExtensionController_promptForPermissions_inTab_forExtensionContext_completionHandler(
            &self,
            _controller: &AnyObject,
            permissions: &AnyObject,
            _tab: Option<&AnyObject>,
            context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut AnyObject, *mut NSDate)>,
        ) {
            let items = describe_nsset_items(permissions, "perm");
            let allowed = prompt_extension_permission_dialog(
                context,
                "Allow Extension Permissions?",
                &items,
            );
            if allowed {
                let ptr = (permissions as *const AnyObject) as *mut AnyObject;
                completion_handler.call((ptr, std::ptr::null_mut()));
            } else {
                let empty: Retained<NSSet<NSObject>> = NSSet::new();
                completion_handler.call((
                    Retained::as_ptr(&empty) as *mut AnyObject,
                    std::ptr::null_mut(),
                ));
            }
        }

        #[unsafe(method(webExtensionController:promptForPermissionToAccessURLs:inTab:forExtensionContext:completionHandler:))]
        unsafe fn webExtensionController_promptForPermissionToAccessURLs_inTab_forExtensionContext_completionHandler(
            &self,
            _controller: &AnyObject,
            urls: &AnyObject,
            _tab: Option<&AnyObject>,
            context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut AnyObject, *mut NSDate)>,
        ) {
            let items = describe_nsset_items(urls, "url");
            let allowed = prompt_extension_permission_dialog(
                context,
                "Allow Website Access?",
                &items,
            );
            if allowed {
                let ptr = (urls as *const AnyObject) as *mut AnyObject;
                completion_handler.call((ptr, std::ptr::null_mut()));
            } else {
                let empty: Retained<NSSet<NSObject>> = NSSet::new();
                completion_handler.call((
                    Retained::as_ptr(&empty) as *mut AnyObject,
                    std::ptr::null_mut(),
                ));
            }
        }

        #[unsafe(method(webExtensionController:promptForPermissionMatchPatterns:inTab:forExtensionContext:completionHandler:))]
        unsafe fn webExtensionController_promptForPermissionMatchPatterns_inTab_forExtensionContext_completionHandler(
            &self,
            _controller: &AnyObject,
            match_patterns: &AnyObject,
            _tab: Option<&AnyObject>,
            context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut AnyObject, *mut NSDate)>,
        ) {
            let items = describe_nsset_items(match_patterns, "pattern");
            let allowed = prompt_extension_permission_dialog(
                context,
                "Allow Site Pattern Access?",
                &items,
            );
            if allowed {
                let ptr = (match_patterns as *const AnyObject) as *mut AnyObject;
                completion_handler.call((ptr, std::ptr::null_mut()));
            } else {
                let empty: Retained<NSSet<NSObject>> = NSSet::new();
                completion_handler.call((
                    Retained::as_ptr(&empty) as *mut AnyObject,
                    std::ptr::null_mut(),
                ));
            }
        }

        #[unsafe(method(webExtensionController:didUpdateAction:forExtensionContext:))]
        unsafe fn webExtensionController_didUpdateAction_forExtensionContext(
            &self,
            _controller: &AnyObject,
            _action: &AnyObject,
            _context: &AnyObject,
        ) {
            refresh_menu_extensions_cache_on_main();
        }

        #[unsafe(method(webExtensionController:presentPopupForAction:forExtensionContext:completionHandler:))]
        unsafe fn webExtensionController_presentPopupForAction_forExtensionContext_completionHandler(
            &self,
            _controller: &AnyObject,
            action: &AnyObject,
            context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            DELEGATE_PRESENTED_POPUP.with(|f| *f.borrow_mut() = true);
            let anchor_x = PENDING_POPUP_ANCHOR_X.with(|c| c.borrow_mut().take());
            let pending_ext = PENDING_POPUP_EXT_ID.with(|c| c.borrow_mut().take());
            let ext_id = pending_ext.or_else(|| {
                let uid: Option<Retained<NSString>> = msg_send![context, uniqueIdentifier];
                uid.map(|s| s.to_string()).filter(|s| !s.is_empty())
            });
            present_action_popover_on_main(action, anchor_x, ext_id.as_deref());
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(webExtensionController:sendMessage:toApplicationWithIdentifier:forExtensionContext:replyHandler:))]
        unsafe fn webExtensionController_sendMessage_toApplicationWithIdentifier_forExtensionContext_replyHandler(
            &self,
            _controller: &AnyObject,
            message: &AnyObject,
            app_id: Option<&NSString>,
            context: &AnyObject,
            reply_handler: &DynBlock<dyn Fn(*mut AnyObject, *mut NSError)>,
        ) {
            let Some(host) = HOST_HANDLE.get() else {
                if let Some(err) = make_native_msg_error(1, "Native messaging host bridge unavailable.") {
                    reply_handler.call((std::ptr::null_mut(), Retained::as_ptr(&err) as *mut NSError));
                } else {
                    reply_handler.call((std::ptr::null_mut(), std::ptr::null_mut()));
                }
                return;
            };
            let app_handle = host.app.clone();
            let host_name = app_id.map(|s| s.to_string()).unwrap_or_default().trim().to_string();
            if host_name.is_empty() {
                if let Some(err) = make_native_msg_error(3, "Missing native messaging host identifier.") {
                    reply_handler.call((std::ptr::null_mut(), Retained::as_ptr(&err) as *mut NSError));
                } else {
                    reply_handler.call((std::ptr::null_mut(), std::ptr::null_mut()));
                }
                return;
            }
            let (ext_id, base_url) = context_identity(context);
            let (exec_path, origin) =
                match resolve_host_for_context(&host_name, &ext_id, base_url.as_deref()) {
                    Ok(pair) => {
                        eprintln!(
                            "[webext:{ext_id}] sendNativeMessage: host={host_name} exec={}",
                            pair.0.display()
                        );
                        pair
                    }
                    Err(msg) => {
                        eprintln!("[webext:{ext_id}] sendNativeMessage host '{host_name}' failed: {msg}");
                        if let Some(err) = make_native_msg_error(1, &msg) {
                            reply_handler.call((
                                std::ptr::null_mut(),
                                Retained::as_ptr(&err) as *mut NSError,
                            ));
                        } else {
                            reply_handler.call((std::ptr::null_mut(), std::ptr::null_mut()));
                        }
                        return;
                    }
                };
            let framed = match objc_to_json_bytes(message).and_then(|b| encode_native_message(&b))
            {
                Ok(f) => f,
                Err(msg) => {
                    if let Some(err) = make_native_msg_error(3, &msg) {
                        reply_handler.call((
                            std::ptr::null_mut(),
                            Retained::as_ptr(&err) as *mut NSError,
                        ));
                    } else {
                        reply_handler.call((std::ptr::null_mut(), std::ptr::null_mut()));
                    }
                    return;
                }
            };
            let Some(reply_box) = SendReplyBlock::copy_from(reply_handler) else {
                return;
            };

            let _ = std::thread::Builder::new()
                .name(format!("webext-native-send-{host_name}"))
                .spawn(move || {
                    let result: Result<Vec<u8>, String> = (|| {
                        let mut child = spawn_native_host_process(&exec_path, &origin)?;
                        let mut stdin = child
                            .stdin
                            .take()
                            .ok_or("Failed to open stdin for native messaging host.")?;
                        let mut stdout = child
                            .stdout
                            .take()
                            .ok_or("Failed to open stdout for native messaging host.")?;
                        let last_stderr = Arc::new(Mutex::new(String::new()));
                        if let Some(stderr) = child.stderr.take() {
                            spawn_stderr_drain(host_name.clone(), stderr, last_stderr.clone());
                        }
                        stdin
                            .write_all(&framed)
                            .and_then(|_| stdin.flush())
                            .map_err(|e| {
                                format!(
                                    "Failed sending message to native host '{host_name}': {e}"
                                )
                            })?;

                        let (tx, rx) = mpsc::channel();
                        std::thread::Builder::new()
                            .name(format!("webext-native-send-read-{host_name}"))
                            .spawn(move || {
                                let res = read_native_message(&mut stdout);
                                let _ = tx.send(res);
                            })
                            .map_err(|e| format!("Failed spawning native host reader: {e}"))?;
                        let read_res = match rx.recv_timeout(std::time::Duration::from_secs(30)) {
                            Ok(r) => r,
                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                Err(format!("Native host '{host_name}' timed out waiting for a reply."))
                            }
                            Err(mpsc::RecvTimeoutError::Disconnected) => {
                                Err(format!("Native host '{host_name}' reader stopped unexpectedly."))
                            }
                        };
                        drop(stdin);

                        let status = match child.try_wait() {
                            Ok(Some(st)) => Some(st),
                            _ => {
                                let _ = child.kill();
                                child.wait().ok()
                            }
                        };

                        match read_res {
                            Ok(Some(payload)) => Ok(payload),
                            Ok(None) => {
                                Err(format_host_exit_error(&host_name, status, &last_stderr))
                            }
                            Err(err) => {
                                let detail = last_stderr.lock().unwrap().trim().to_string();
                                if detail.is_empty() {
                                    Err(err)
                                } else {
                                    Err(format!("{err} ({detail})"))
                                }
                            }
                        }
                    })();

                    let _ = app_handle.run_on_main_thread(move || unsafe {
                        match result {
                            Ok(json_bytes) => match json_bytes_to_objc(&json_bytes) {
                                Ok(obj) => {
                                    reply_box.invoke_and_drop(
                                        Retained::as_ptr(&obj) as *mut AnyObject,
                                        std::ptr::null_mut(),
                                    );
                                }
                                Err(msg) => {
                                    let err = make_native_msg_error(3, &msg);
                                    let err_ptr = err
                                        .as_ref()
                                        .map(|e| Retained::as_ptr(e) as *mut NSError)
                                        .unwrap_or(std::ptr::null_mut());
                                    reply_box.invoke_and_drop(std::ptr::null_mut(), err_ptr);
                                }
                            },
                            Err(msg) => {
                                let err = make_native_msg_error(1, &msg);
                                let err_ptr = err
                                    .as_ref()
                                    .map(|e| Retained::as_ptr(e) as *mut NSError)
                                    .unwrap_or(std::ptr::null_mut());
                                reply_box.invoke_and_drop(std::ptr::null_mut(), err_ptr);
                            }
                        }
                    });
                });
        }

        #[unsafe(method(webExtensionController:connectUsingMessagePort:forExtensionContext:completionHandler:))]
        unsafe fn webExtensionController_connectUsingMessagePort_forExtensionContext_completionHandler(
            &self,
            _controller: &AnyObject,
            port: &AnyObject,
            context: &AnyObject,
            completion_handler: &DynBlock<dyn Fn(*mut NSError)>,
        ) {
            let fail = |code: isize, msg: &str| {
                if let Some(err) = make_native_msg_error(code, msg) {
                    completion_handler.call((Retained::as_ptr(&err) as *mut NSError,));
                } else {
                    completion_handler.call((std::ptr::null_mut(),));
                }
            };
            let Some(host) = HOST_HANDLE.get() else {
                fail(1, "Native messaging host bridge unavailable.");
                return;
            };
            let Some(port_retained) = Retained::retain(port as *const AnyObject as *mut AnyObject)
            else {
                fail(1, "Failed to retain WKWebExtensionMessagePort.");
                return;
            };
            let app_id_ns: Option<Retained<NSString>> =
                msg_send![&*port_retained, applicationIdentifier];
            let host_name = app_id_ns
                .map(|s| s.to_string())
                .unwrap_or_default()
                .trim()
                .to_string();
            if host_name.is_empty() {
                fail(3, "Missing native messaging host identifier.");
                return;
            }
            let (ext_id, base_url) = context_identity(context);
            let (exec_path, origin) =
                match resolve_host_for_context(&host_name, &ext_id, base_url.as_deref()) {
                    Ok(pair) => pair,
                    Err(msg) => {
                        eprintln!("[webext:{ext_id}] nativeMessaging host '{host_name}' failed: {msg}");
                        fail(1, &msg);
                        return;
                    }
                };
            let mut child = match spawn_native_host_process(&exec_path, &origin) {
                Ok(c) => {
                    eprintln!("[webext:{ext_id}] nativeMessaging connected: host={host_name} exec={}", exec_path.display());
                    c
                }
                Err(msg) => {
                    eprintln!("[webext:{ext_id}] nativeMessaging spawn '{host_name}' failed: {msg}");
                    fail(1, &msg);
                    return;
                }
            };
            let Some(mut stdin) = child.stdin.take() else {
                let _ = child.kill();
                let _ = child.wait();
                fail(1, "Failed to open stdin for native messaging host.");
                return;
            };
            let Some(mut stdout) = child.stdout.take() else {
                drop(stdin);
                let _ = child.kill();
                let _ = child.wait();
                fail(1, "Failed to open stdout for native messaging host.");
                return;
            };
            let last_stderr = Arc::new(Mutex::new(String::new()));
            if let Some(stderr) = child.stderr.take() {
                spawn_stderr_drain(host_name.clone(), stderr, last_stderr.clone());
            }

            let port_id = NEXT_NATIVE_PORT_ID.fetch_add(1, Ordering::SeqCst);
            let closed = Arc::new(AtomicBool::new(false));
            let child_arc = Arc::new(Mutex::new(Some(child)));
            let (writer_tx, writer_rx) = mpsc::channel::<Vec<u8>>();

            // Dedicated writer thread so messageHandler never blocks the main thread.
            let _ = std::thread::Builder::new()
                .name(format!("webext-native-write-{port_id}"))
                .spawn(move || {
                    while let Ok(frame) = writer_rx.recv() {
                        if stdin.write_all(&frame).is_err() || stdin.flush().is_err() {
                            break;
                        }
                    }
                    drop(stdin);
                });

            let writer_tx_for_block = writer_tx.clone();
            let closed_for_msg = closed.clone();
            let app_for_msg = host.app.clone();
            let msg_block = RcBlock::new(move |message: *mut AnyObject, error: *mut NSError| {
                if closed_for_msg.load(Ordering::SeqCst) {
                    return;
                }
                if !error.is_null() {
                    let msg = unsafe { (&*error).localizedDescription().to_string() };
                    unsafe { disconnect_and_remove_port_on_main(port_id, Some(&msg)) };
                    return;
                }
                if message.is_null() {
                    return;
                }
                match unsafe {
                    objc_to_json_bytes(&*message).and_then(|b| encode_native_message(&b))
                } {
                    Ok(frame) => {
                        if writer_tx_for_block.send(frame).is_err() {
                            let _ = app_for_msg.run_on_main_thread(move || unsafe {
                                disconnect_and_remove_port_on_main(
                                    port_id,
                                    Some("Native messaging host pipe closed."),
                                );
                            });
                        }
                    }
                    Err(msg) => {
                        unsafe { disconnect_and_remove_port_on_main(port_id, Some(&msg)) };
                    }
                }
            });
            let _: () = msg_send![&*port_retained, setMessageHandler: &*msg_block];

            let disc_block = RcBlock::new(move |_error: *mut NSError| {
                unsafe { disconnect_and_remove_port_on_main(port_id, None) };
            });
            let _: () = msg_send![&*port_retained, setDisconnectHandler: &*disc_block];

            NATIVE_PORTS.with(|map| {
                map.borrow_mut().insert(
                    port_id,
                    NativePortState {
                        ext_id,
                        port: port_retained,
                        writer_tx: Mutex::new(Some(writer_tx)),
                        child: child_arc.clone(),
                        closed: closed.clone(),
                    },
                );
            });

            // Background stdout reader thread forwarding host frames to main thread.
            let app_for_read = host.app.clone();
            let closed_for_read = closed;
            let host_name_for_read = host_name;
            let _ = std::thread::Builder::new()
                .name(format!("webext-native-read-{port_id}"))
                .spawn(move || loop {
                    match read_native_message(&mut stdout) {
                        Ok(Some(json_bytes)) => {
                            if closed_for_read.load(Ordering::SeqCst) {
                                break;
                            }
                            let _ = app_for_read.run_on_main_thread(move || unsafe {
                                let port_opt = NATIVE_PORTS.with(|map| {
                                    map.borrow().get(&port_id).map(|st| st.port.clone())
                                });
                                let Some(port_obj) = port_opt else {
                                    return;
                                };
                                let is_disc: bool = msg_send![&*port_obj, isDisconnected];
                                if is_disc {
                                    disconnect_and_remove_port_on_main(port_id, None);
                                    return;
                                }
                                match json_bytes_to_objc(&json_bytes) {
                                    Ok(obj) => {
                                        let done = RcBlock::new(|_err: *mut NSError| {});
                                        let _: () = msg_send![
                                            &*port_obj,
                                            sendMessage: &*obj,
                                            completionHandler: &*done
                                        ];
                                    }
                                    Err(msg) => {
                                        disconnect_and_remove_port_on_main(port_id, Some(&msg));
                                    }
                                }
                            });
                        }
                        Ok(None) => {
                            if closed_for_read.load(Ordering::SeqCst) {
                                break;
                            }
                            let exit_err = {
                                let mut guard = child_arc.lock().unwrap();
                                let status = guard.as_mut().and_then(|c| match c.try_wait() {
                                    Ok(Some(st)) => Some(st),
                                    _ => {
                                        let _ = c.kill();
                                        c.wait().ok()
                                    }
                                });
                                match status {
                                    Some(st) if !st.success() => Some(format_host_exit_error(
                                        &host_name_for_read,
                                        Some(st),
                                        &last_stderr,
                                    )),
                                    _ => None,
                                }
                            };
                            let _ = app_for_read.run_on_main_thread(move || unsafe {
                                disconnect_and_remove_port_on_main(
                                    port_id,
                                    exit_err.as_deref(),
                                );
                            });
                            break;
                        }
                        Err(msg) => {
                            if closed_for_read.load(Ordering::SeqCst) {
                                break;
                            }
                            let detail = last_stderr.lock().unwrap().trim().to_string();
                            let full_msg = if detail.is_empty() {
                                msg
                            } else {
                                format!("{msg} ({detail})")
                            };
                            let _ = app_for_read.run_on_main_thread(move || unsafe {
                                disconnect_and_remove_port_on_main(port_id, Some(&full_msg));
                            });
                            break;
                        }
                    }
                });

            completion_handler.call((std::ptr::null_mut(),));
        }
    }
);

impl NavigatorExtControllerDelegate {
    fn new_delegate() -> Retained<Self> {
        let this = Self::alloc().set_ivars(ExtDelegateIvars);
        unsafe { msg_send![super(this), init] }
    }
}

struct ExtPopupViewIvars {
    locked_size: Cell<NSSize>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "NavigatorExtPopupView"]
    #[ivars = ExtPopupViewIvars]
    struct NavigatorExtPopupView;

    unsafe impl NSObjectProtocol for NavigatorExtPopupView {}

    impl NavigatorExtPopupView {
        #[unsafe(method(intrinsicContentSize))]
        fn intrinsic_content_size(&self) -> NSSize {
            self.ivars().locked_size.get()
        }
    }
);

impl NavigatorExtPopupView {
    fn new_with_size(mtm: MainThreadMarker, size: NSSize) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(ExtPopupViewIvars {
            locked_size: Cell::new(size),
        });
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), size);
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    unsafe fn set_locked_size(&self, size: NSSize) {
        self.ivars().locked_size.set(size);
        let _: () = msg_send![self, invalidateIntrinsicContentSize];
    }
}

struct ActivePopupState {
    popover: Retained<AnyObject>,
    action: Retained<AnyObject>,
    webview: Retained<WKWebView>,
    canvas: Retained<NavigatorExtPopupView>,
    view_controller: Retained<AnyObject>,
    ext_id: Option<String>,
    gen: u64,
    alive: Arc<AtomicBool>,
}

impl Drop for ActivePopupState {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::SeqCst);
    }
}

struct ExtPopoverDelegateIvars;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NavigatorExtPopoverDelegate"]
    #[ivars = ExtPopoverDelegateIvars]
    struct NavigatorExtPopoverDelegate;

    unsafe impl NSObjectProtocol for NavigatorExtPopoverDelegate {}

    impl NavigatorExtPopoverDelegate {
        /// Clears our strong reference and asks WebKit to close the action popup once
        /// the popover closes (whether explicitly or via Esc / outside click), so closed
        /// popups never leak their WKWebView or web process.
        #[unsafe(method(popoverDidClose:))]
        unsafe fn popover_did_close(&self, notification: &objc2_foundation::NSNotification) {
            let Some(closed) = notification.object() else {
                return;
            };
            let closed_ptr: *const AnyObject = Retained::as_ptr(&closed) as *const AnyObject;
            let closed_state = ACTIVE_POPUP.with(|cell| {
                let Ok(mut slot) = cell.try_borrow_mut() else {
                    return None;
                };
                let is_match = slot
                    .as_ref()
                    .map(|cur| Retained::as_ptr(&cur.popover) as *const AnyObject == closed_ptr)
                    .unwrap_or(false);
                if is_match {
                    slot.take()
                } else {
                    None
                }
            });
            if let Some(state) = closed_state {
                state.alive.store(false, Ordering::SeqCst);
                let cur_size = state.canvas.ivars().locked_size.get();
                cache_popover_size_if_valid(state.ext_id.as_deref(), cur_size);
                if let Some(ref id) = state.ext_id {
                    LAST_POPUP_DISMISSED.with(|m| {
                        m.borrow_mut()
                            .insert(id.clone(), std::time::Instant::now());
                    });
                }
                let _: () = msg_send![&*state.webview, removeFromSuperview];
                let can_close: bool = msg_send![&*state.action, respondsToSelector: sel!(closePopup)];
                if can_close {
                    let _: () = msg_send![&*state.action, closePopup];
                }
            }
        }
    }
);

impl NavigatorExtPopoverDelegate {
    fn new_delegate(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(ExtPopoverDelegateIvars);
        unsafe { msg_send![super(this), init] }
    }
}

thread_local! {
    static CONTROLLER: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
    static DELEGATE: RefCell<Option<Retained<NavigatorExtControllerDelegate>>> = const { RefCell::new(None) };
    static MSG_HANDLER: RefCell<Option<Retained<WbExtScriptMessageHandler>>> = const { RefCell::new(None) };
    static WINDOW_OBJECTS: RefCell<HashMap<String, Retained<NavigatorExtWindow>>> = RefCell::new(HashMap::new());
    static TAB_OBJECTS: RefCell<HashMap<String, Retained<NavigatorExtTab>>> = RefCell::new(HashMap::new());
    static TAB_WEBVIEWS: RefCell<HashMap<String, Retained<WKWebView>>> = RefCell::new(HashMap::new());
    static OPENED_TABS: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    static LAST_ACTIVE_TAB_ID: RefCell<Option<String>> = const { RefCell::new(None) };
    static LOADED_CONTEXTS: RefCell<HashMap<String, Retained<AnyObject>>> = RefCell::new(HashMap::new());
    static NATIVE_PORTS: RefCell<HashMap<u64, NativePortState>> = RefCell::new(HashMap::new());
    static ACTIVE_POPUP: RefCell<Option<ActivePopupState>> = const { RefCell::new(None) };
    static LAST_POPUP_DISMISSED: RefCell<HashMap<String, std::time::Instant>> = RefCell::new(HashMap::new());
    // NSPopover.delegate is a weak reference, so we must own the delegate ourselves.
    static POPOVER_DELEGATE: RefCell<Option<Retained<NavigatorExtPopoverDelegate>>> = const { RefCell::new(None) };
    static LAST_POPUP_SIZES: RefCell<HashMap<String, NSSize>> = RefCell::new(HashMap::new());
    static DELEGATE_PRESENTED_POPUP: RefCell<bool> = const { RefCell::new(false) };
    static PENDING_POPUP_ANCHOR_X: RefCell<Option<f64>> = const { RefCell::new(None) };
    static PENDING_POPUP_EXT_ID: RefCell<Option<String>> = const { RefCell::new(None) };
    static KEY_COMMAND_MONITOR: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

unsafe fn install_command_key_monitor_on_main() {
    KEY_COMMAND_MONITOR.with(|cell| {
        if cell.borrow().is_some() {
            return;
        }
        let Some(ns_event_cls) = AnyClass::get(c"NSEvent") else {
            return;
        };
        // NSEventMaskKeyDown == 1 << 10
        const NS_EVENT_MASK_KEY_DOWN: u64 = 1u64 << 10;
        // NSEventModifierFlagControl (1<<18) | Option (1<<19) | Command (1<<20)
        const MODIFIER_MASK: usize = (1 << 18) | (1 << 19) | (1 << 20);
        let block = RcBlock::new(|event: *mut AnyObject| -> *mut AnyObject {
            if event.is_null() {
                return event;
            }
            let has_contexts = LOADED_CONTEXTS.with(|m| !m.borrow().is_empty());
            if !has_contexts {
                return event;
            }
            let flags: usize = msg_send![event, modifierFlags];
            if (flags & MODIFIER_MASK) == 0 {
                return event;
            }
            let contexts: Vec<Retained<AnyObject>> =
                LOADED_CONTEXTS.with(|m| m.borrow().values().cloned().collect());
            for ctx in contexts {
                let handled: Bool = msg_send![&*ctx, performCommandForEvent: event];
                if handled.as_bool() {
                    return std::ptr::null_mut();
                }
            }
            event
        });
        let monitor: Option<Retained<AnyObject>> = msg_send![
            ns_event_cls,
            addLocalMonitorForEventsMatchingMask: NS_EVENT_MASK_KEY_DOWN,
            handler: &*block
        ];
        *cell.borrow_mut() = monitor;
    });
}

unsafe fn attach_runtime_protocols() {
    REGISTER_PROTOCOLS_ONCE.call_once(|| {
        if let Some(proto) = AnyProtocol::get(c"WKWebExtensionTab") {
            let cls = (NavigatorExtTab::class() as *const AnyClass) as *mut _;
            let _ = objc2::ffi::class_addProtocol(cls, (proto as *const AnyProtocol) as *const _);
        }
        if let Some(proto) = AnyProtocol::get(c"WKWebExtensionWindow") {
            let cls = (NavigatorExtWindow::class() as *const AnyClass) as *mut _;
            let _ = objc2::ffi::class_addProtocol(cls, (proto as *const AnyProtocol) as *const _);
        }
        if let Some(proto) = AnyProtocol::get(c"WKWebExtensionControllerDelegate") {
            let cls =
                (NavigatorExtControllerDelegate::class() as *const AnyClass) as *mut _;
            let _ = objc2::ffi::class_addProtocol(cls, (proto as *const AnyProtocol) as *const _);
        }
    });
}

unsafe fn get_or_create_window_obj(win_id: &str) -> Retained<NavigatorExtWindow> {
    attach_runtime_protocols();
    WINDOW_OBJECTS.with(|map| {
        let mut guard = map.borrow_mut();
        if let Some(existing) = guard.get(win_id) {
            return existing.clone();
        }
        let win = NavigatorExtWindow::new_for_window(win_id.to_string());
        guard.insert(win_id.to_string(), win.clone());
        win
    })
}

unsafe fn find_window_id_for_obj(ptr: *const AnyObject) -> Option<String> {
    WINDOW_OBJECTS.with(|map| {
        for (wid, w) in map.borrow().iter() {
            if (Retained::as_ptr(w) as *const AnyObject) == ptr {
                return Some(wid.clone());
            }
        }
        None
    })
}

unsafe fn ensure_main_window_obj() -> Option<Retained<NavigatorExtWindow>> {
    let wid = HOST_HANDLE
        .get()
        .map(|h| h.state.focused_window_id())
        .unwrap_or_else(|| "main".to_string());
    Some(get_or_create_window_obj(&wid))
}

unsafe fn get_or_create_tab_obj(tab_id: &str) -> Retained<NavigatorExtTab> {
    attach_runtime_protocols();
    TAB_OBJECTS.with(|map| {
        let mut guard = map.borrow_mut();
        if let Some(existing) = guard.get(tab_id) {
            return existing.clone();
        }
        let tab = NavigatorExtTab::new_for_tab(tab_id.to_string());
        guard.insert(tab_id.to_string(), tab.clone());
        tab
    })
}

unsafe fn get_ns_window_for_id(win_id: &str) -> Option<Retained<NSWindow>> {
    let host = HOST_HANDLE.get()?;
    let win = host
        .app
        .get_window(win_id)
        .or_else(|| host.app.get_window("main"))?;
    let ptr = win.ns_window().ok()? as *mut NSWindow;
    if ptr.is_null() {
        return None;
    }
    Retained::retain(ptr)
}

unsafe fn get_main_ns_window() -> Option<Retained<NSWindow>> {
    let host = HOST_HANDLE.get()?;
    let wid = host.state.focused_window_id();
    get_ns_window_for_id(&wid)
}

unsafe fn attach_extension_compat_to_ucc(mtm: MainThreadMarker, ucc: &WKUserContentController) {
    // Register lightweight message handlers for real badge colors & runtime diagnostics.
    let msg_handler = MSG_HANDLER.with(|cell| {
        let mut guard = cell.borrow_mut();
        if let Some(existing) = guard.as_ref() {
            return existing.clone();
        }
        let created = WbExtScriptMessageHandler::new(mtm);
        *guard = Some(created.clone());
        created
    });
    let handler_proto = ProtocolObject::from_ref(&*msg_handler);
    ucc.addScriptMessageHandler_name(handler_proto, &NSString::from_str("__wbExtBadge"));
    ucc.addScriptMessageHandler_name(handler_proto, &NSString::from_str("__wbExtDiag"));
    ucc.addScriptMessageHandler_name(handler_proto, &NSString::from_str("__wbExtDownload"));

    // Inject our additive Chrome MV3/MV2 API compatibility shim at document-start into
    // every extension web view (popups, options pages, extension tabs, background pages).
    if let Some(us_cls) = AnyClass::get(c"WKUserScript") {
        let alloc: *mut AnyObject = msg_send![us_cls, alloc];
        if !alloc.is_null() {
            let src = NSString::from_str(CHROME_EXT_COMPAT_JS);
            // WKUserScriptInjectionTimeAtDocumentStart == 0
            let script_ptr: *mut AnyObject = msg_send![
                alloc,
                initWithSource: &*src,
                injectionTime: 0isize,
                forMainFrameOnly: Bool::NO
            ];
            if let Some(script) = Retained::from_raw(script_ptr) {
                let _: () = msg_send![ucc, addUserScript: &*script];
            }
        }
    }
}

/// Attaches a fast-exiting extension-only compat script to regular web tab
/// `WKUserContentController`s so embedded `webkit-extension://` iframes inside
/// webpages (e.g. Bitwarden's `overlay/button.html` and `overlay/menu.html`
/// inline autofill overlays) receive the full Chrome MV3 compat shim, Chrome UA
/// parity, and runtime diagnostics without affecting normal `http(s)://` pages.
unsafe fn attach_extension_subframe_compat_to_ucc(
    mtm: MainThreadMarker,
    ucc: &WKUserContentController,
) {
    let msg_handler = MSG_HANDLER.with(|cell| {
        let mut guard = cell.borrow_mut();
        if let Some(existing) = guard.as_ref() {
            return existing.clone();
        }
        let created = WbExtScriptMessageHandler::new(mtm);
        *guard = Some(created.clone());
        created
    });
    let handler_proto = ProtocolObject::from_ref(&*msg_handler);
    ucc.addScriptMessageHandler_name(handler_proto, &NSString::from_str("__wbExtDiag"));

    if let Some(us_cls) = AnyClass::get(c"WKUserScript") {
        let alloc: *mut AnyObject = msg_send![us_cls, alloc];
        if !alloc.is_null() {
            let guarded_src = format!(
                "(function(){{if(!globalThis.location||!String(globalThis.location.protocol||'').endsWith('-extension:'))return;\n{CHROME_EXT_COMPAT_JS}\n}})();"
            );
            let src = NSString::from_str(&guarded_src);
            let script_ptr: *mut AnyObject = msg_send![
                alloc,
                initWithSource: &*src,
                injectionTime: 0isize,
                forMainFrameOnly: Bool::NO
            ];
            if let Some(script) = Retained::from_raw(script_ptr) {
                let _: () = msg_send![ucc, addUserScript: &*script];
            }
        }
    }
}

unsafe fn configure_extension_base_webview_config(cfg: &AnyObject) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let existing_opt: Option<Retained<WKWebViewConfiguration>> =
        msg_send![cfg, webViewConfiguration];
    let wv_cfg = existing_opt.unwrap_or_else(|| WKWebViewConfiguration::new(mtm));

    // Advertise a Chrome-compatible token (alongside Safari/605.1.15) ONLY inside extension
    // pages and MV3 service workers so Chrome Web Store extensions take their standard Chrome
    // MV3 code path. Omitting "Chrome/" causes extensions like Bitwarden to misdetect themselves
    // as a macOS Safari App Extension bundled with `com.bitwarden.desktop` and spin infinitely
    // calling `browser.runtime.sendNativeMessage("com.bitwarden.desktop", {command: "sleep"})`
    // (100% CPU, >1 GB RAM leak, and starved popup loading).
    // Regular web tabs still use `crate::native::safari_application_name_for_ua()`.
    let ua_app_name = NSString::from_str("Chrome/134.0.0.0 Safari/605.1.15");
    wv_cfg.setApplicationNameForUserAgent(Some(&ua_app_name));

    // Allow extension popups/options pages to open OAuth/SSO/popout windows cleanly,
    // and allow Web Inspector inspection of extension popups & background pages.
    let prefs = wv_cfg.preferences();
    #[allow(deprecated)]
    prefs.setJavaScriptCanOpenWindowsAutomatically(true);
    let yes_num: Option<Retained<AnyObject>> = AnyClass::get(c"NSNumber")
        .and_then(|cls| msg_send![cls, numberWithBool: Bool::YES]);
    if let Some(yes_val) = yes_num {
        let key = NSString::from_str("developerExtrasEnabled");
        let _: () = msg_send![&*prefs, setValue: &*yes_val, forKey: &*key];
    }

    let ucc = wv_cfg.userContentController();
    attach_extension_compat_to_ucc(mtm, &ucc);

    let _: () = msg_send![cfg, setWebViewConfiguration: &*wv_cfg];
}

unsafe fn ensure_controller_on_main() -> Option<Retained<AnyObject>> {
    attach_runtime_protocols();
    CONTROLLER.with(|cell| {
        if let Some(existing) = cell.borrow().as_ref() {
            return Some(existing.clone());
        }
        let ctrl_cls = AnyClass::get(c"WKWebExtensionController")?;
        // Always use a persistent controller configuration so extension storage
        // (e.g. Bitwarden vault/settings) survives restarts; private tabs still isolate
        // website data via their own non-persistent WKWebsiteDataStore.
        let cfg_opt: Option<Retained<AnyObject>> =
            AnyClass::get(c"WKWebExtensionControllerConfiguration")
                .and_then(|cfg_cls| msg_send![cfg_cls, defaultConfiguration]);
        if let Some(ref cfg) = cfg_opt {
            configure_extension_base_webview_config(cfg);
        }
        let alloc: *mut AnyObject = msg_send![ctrl_cls, alloc];
        if alloc.is_null() {
            return None;
        }
        let init_ptr: *mut AnyObject = if let Some(ref cfg) = cfg_opt {
            msg_send![alloc, initWithConfiguration: &**cfg]
        } else {
            msg_send![alloc, init]
        };
        let init_obj = Retained::from_raw(init_ptr)?;

        let delegate = NavigatorExtControllerDelegate::new_delegate();
        let _: () = msg_send![&*init_obj, setDelegate: &*delegate];
        DELEGATE.with(|d| *d.borrow_mut() = Some(delegate));

        *cell.borrow_mut() = Some(init_obj.clone());

        if let Some(ext_win) = ensure_main_window_obj() {
            let _: () = msg_send![&*init_obj, didOpenWindow: &*ext_win];
            let _: () = msg_send![&*init_obj, didFocusWindow: &*ext_win];
        }
        install_command_key_monitor_on_main();
        Some(init_obj)
    })
}

pub fn is_web_extension_supported_native() -> bool {
    AnyClass::get(c"WKWebExtension").is_some()
        && AnyClass::get(c"WKWebExtensionController").is_some()
        && AnyClass::get(c"WKWebExtensionContext").is_some()
}

pub fn get_web_extension_runtime_status_native() -> WebExtensionRuntimeStatus {
    let ver = NSProcessInfo::processInfo().operatingSystemVersion();
    let macos_version = if ver.patchVersion > 0 {
        format!(
            "{}.{}.{}",
            ver.majorVersion, ver.minorVersion, ver.patchVersion
        )
    } else {
        format!("{}.{}", ver.majorVersion, ver.minorVersion)
    };
    let supported = is_web_extension_supported_native();
    let (loaded_ids, load_errors) = status_cell().lock().unwrap().clone();
    WebExtensionRuntimeStatus {
        supported,
        macos_version,
        min_required_version: "15.4".to_string(),
        target_min_version: "12.0".to_string(),
        loaded_ids,
        load_errors,
    }
}

struct SendConfigPtr(*mut WKWebViewConfiguration);
unsafe impl Send for SendConfigPtr {}

unsafe fn build_tab_configuration_on_main(
    mtm: MainThreadMarker,
    persistent: bool,
    is_private: bool,
    target_url: Option<&str>,
    allow_pip_and_fullscreen: bool,
) -> Retained<WKWebViewConfiguration> {
    // Extension pages (`webkit-extension://`, `safari-web-extension://`) MUST be created with
    // the owning `WKWebExtensionContext.webViewConfiguration`, which wires up
    // `_requiredWebExtensionBaseURL`, MV3 CSP mode, and extension API bindings; a generic
    // `WKWebViewConfiguration` leaves extension options/dashboard tabs blank.
    if let Some(url_str) = target_url {
        if url_str.starts_with("webkit-extension://")
            || url_str.starts_with("safari-web-extension://")
            || url_str.starts_with("chrome-extension://")
        {
            if let (Some(ctrl), Some(ns_url)) = (
                ensure_controller_on_main(),
                NSURL::URLWithString(&NSString::from_str(url_str)),
            ) {
                let ctx_opt: Option<Retained<AnyObject>> =
                    msg_send![&*ctrl, extensionContextForURL: &*ns_url];
                if let Some(ctx) = ctx_opt {
                    let ext_cfg_opt: Option<Retained<WKWebViewConfiguration>> =
                        msg_send![&*ctx, webViewConfiguration];
                    if let Some(ext_cfg) = ext_cfg_opt {
                        // `WKWebExtensionContext.webViewConfiguration` shallow-copies the
                        // controller's shared `WKUserContentController`. Isolate this tab's
                        // controller before handing it to Tauri/wry so Tauri's `ipc` init
                        // script is never added to the shared controller used by extension
                        // popups and background pages (which have no `ipc` message handler).
                        let copied: Option<Retained<WKWebViewConfiguration>> =
                            msg_send![&*ext_cfg, copy];
                        let target_cfg = copied.unwrap_or(ext_cfg);
                        let fresh_ucc = WKUserContentController::new(mtm);
                        attach_extension_compat_to_ucc(mtm, &fresh_ucc);
                        target_cfg.setUserContentController(&fresh_ucc);
                        if target_cfg.respondsToSelector(sel!(setWebExtensionController:)) {
                            let _: () =
                                msg_send![&*target_cfg, setWebExtensionController: &*ctrl];
                        }
                        return target_cfg;
                    }
                }
            }
        }
    }

    let config = WKWebViewConfiguration::new(mtm);
    let ua_app_name = NSString::from_str(crate::native::safari_application_name_for_ua());
    config.setApplicationNameForUserAgent(Some(&ua_app_name));
    let store = if persistent {
        WKWebsiteDataStore::defaultDataStore(mtm)
    } else if is_private {
        crate::native::shared_private_website_data_store_on_main(mtm)
    } else {
        crate::native::shared_ephemeral_website_data_store_on_main(mtm)
    };
    config.setWebsiteDataStore(&store);

    // Configure Picture-in-Picture and Element Fullscreen preferences BEFORE WKWebView init
    // so WebKit's WebPageProxy / media presentation pipeline initializes with them enabled.
    crate::native::apply_pip_and_fullscreen_to_config_on_main(&config, allow_pip_and_fullscreen);
    crate::native::attach_cached_content_blocker_on_main(&config.userContentController());

    let should_attach_ext = HAS_LOADED_EXTENSIONS.load(Ordering::Relaxed)
        || HOST_HANDLE
            .get()
            .map(|h| {
                h.state
                    .inner
                    .read()
                    .map(|g| g.browser_settings.extensions.experimental_web_extensions)
                    .unwrap_or(false)
            })
            .unwrap_or(false);
    if should_attach_ext && is_web_extension_supported_native() {
        if let Some(ctrl) = ensure_controller_on_main() {
            if config.respondsToSelector(sel!(setWebExtensionController:)) {
                let _: () = msg_send![&*config, setWebExtensionController: &*ctrl];
            }
            attach_extension_subframe_compat_to_ucc(mtm, &config.userContentController());
        }
    }
    config
}

/// Creates a `WKWebViewConfiguration` for a tab (using `WKWebExtensionContext.webViewConfiguration`
/// for extension pages, or a shared `WKWebExtensionController`-attached configuration for regular
/// web tabs; for non-persistent/private windows this always attaches the shared ephemeral
/// `WKWebsiteDataStore`), safely callable from BOTH the main thread and Tauri IPC worker threads.
pub fn create_tab_webview_configuration_native(
    app: &AppHandle,
    persistent: bool,
    is_private: bool,
    target_url: Option<String>,
    allow_pip_and_fullscreen: bool,
) -> Option<Retained<WKWebViewConfiguration>> {
    if let Some(mtm) = MainThreadMarker::new() {
        return Some(unsafe {
            build_tab_configuration_on_main(
                mtm,
                persistent,
                is_private,
                target_url.as_deref(),
                allow_pip_and_fullscreen,
            )
        });
    }
    let (tx, rx) = std::sync::mpsc::sync_channel::<Option<SendConfigPtr>>(1);
    let scheduled = app.run_on_main_thread(move || {
        let ptr = MainThreadMarker::new().map(|mtm| {
            let cfg = unsafe {
                build_tab_configuration_on_main(
                    mtm,
                    persistent,
                    is_private,
                    target_url.as_deref(),
                    allow_pip_and_fullscreen,
                )
            };
            SendConfigPtr(Retained::into_raw(cfg))
        });
        let _ = tx.send(ptr);
    });
    if scheduled.is_err() {
        return None;
    }
    rx.recv()
        .ok()
        .flatten()
        .and_then(|wrap| unsafe { Retained::from_raw(wrap.0) })
}

pub fn confirm_remove_web_extension_native(
    app: &AppHandle,
    ext_name: String,
) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fb = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let confirmed = MainThreadMarker::new()
            .map(|mtm| {
                let alert = NSAlert::new(mtm);
                alert.setAlertStyle(NSAlertStyle::Warning);
                let title = if ext_name.trim().is_empty() {
                    "Remove this extension from Navigator?".to_string()
                } else {
                    format!("Remove “{}” from Navigator?", ext_name.trim())
                };
                alert.setMessageText(&NSString::from_str(&title));
                alert.setInformativeText(&NSString::from_str(
                    "The extension and its local files will be removed from Navigator.",
                ));
                alert.addButtonWithTitle(&NSString::from_str("Remove"));
                alert.addButtonWithTitle(&NSString::from_str("Cancel"));
                alert.runModal() == NSAlertFirstButtonReturn
            })
            .unwrap_or(false);
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(confirmed);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fb.lock().unwrap().take() {
            let _ = sender.send(false);
        }
    }
    rx
}

pub fn pick_web_extension_source_native(
    app: &AppHandle,
) -> tokio::sync::oneshot::Receiver<Option<PathBuf>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let res = MainThreadMarker::new().and_then(|mtm| {
            let panel = NSOpenPanel::openPanel(mtm);
            panel.setCanChooseFiles(true);
            panel.setCanChooseDirectories(true);
            panel.setCanCreateDirectories(false);
            panel.setAllowsMultipleSelection(false);
            panel.setTitle(Some(&NSString::from_str(
                "Choose Extension Folder, .crx, .xpi, or .zip",
            )));
            panel.setPrompt(Some(&NSString::from_str("Add Extension")));
            #[allow(deprecated)]
            {
                let exts = NSArray::from_slice(&[
                    &*NSString::from_str("crx"),
                    &*NSString::from_str("xpi"),
                    &*NSString::from_str("zip"),
                ]);
                panel.setAllowedFileTypes(Some(&exts));
            }
            if panel.runModal() == 1 {
                panel
                    .URL()
                    .and_then(|u| u.path())
                    .map(|p| PathBuf::from(p.to_string()))
            } else {
                None
            }
        });
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(res);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(None);
        }
    }
    rx
}

unsafe fn grant_extension_context_permissions(
    ext_obj: &AnyObject,
    ctx_obj: &AnyObject,
    host_access_mode: &str,
    allowed_hosts: &[String],
) {
    const GRANTED_EXPLICITLY: isize = 3;
    const UNKNOWN: isize = 0;

    let req_perms: Option<Retained<AnyObject>> = msg_send![ext_obj, requestedPermissions];
    if let Some(perms_set) = req_perms {
        let arr: Option<Retained<NSArray<AnyObject>>> = msg_send![&*perms_set, allObjects];
        if let Some(arr) = arr {
            for i in 0..arr.count() {
                let perm = arr.objectAtIndex(i);
                let _: () = msg_send![
                    ctx_obj,
                    setPermissionStatus: GRANTED_EXPLICITLY,
                    forPermission: &*perm
                ];
            }
        }
    }

    let req_patterns: Option<Retained<AnyObject>> =
        msg_send![ext_obj, allRequestedMatchPatterns];
    match host_access_mode {
        "on_click" => {
            if let Some(pat_set) = req_patterns {
                let arr: Option<Retained<NSArray<AnyObject>>> = msg_send![&*pat_set, allObjects];
                if let Some(arr) = arr {
                    for i in 0..arr.count() {
                        let pat = arr.objectAtIndex(i);
                        let _: () = msg_send![
                            ctx_obj,
                            setPermissionStatus: UNKNOWN,
                            forMatchPattern: &*pat
                        ];
                    }
                }
            }
        }
        "specific_sites" => {
            if let Some(pat_set) = req_patterns {
                let arr: Option<Retained<NSArray<AnyObject>>> = msg_send![&*pat_set, allObjects];
                if let Some(arr) = arr {
                    for i in 0..arr.count() {
                        let pat = arr.objectAtIndex(i);
                        let _: () = msg_send![
                            ctx_obj,
                            setPermissionStatus: UNKNOWN,
                            forMatchPattern: &*pat
                        ];
                    }
                }
            }
            if let Some(pat_cls) = AnyClass::get(c"WKWebExtensionMatchPattern") {
                for host in allowed_hosts {
                    for template in [
                        format!("https://*.{host}/*"),
                        format!("http://*.{host}/*"),
                        format!("https://{host}/*"),
                        format!("http://{host}/*"),
                    ] {
                        let ns = NSString::from_str(&template);
                        let mut err: *mut NSError = std::ptr::null_mut();
                        let pat_opt: Option<Retained<AnyObject>> = msg_send![
                            pat_cls,
                            matchPatternWithString: &*ns,
                            error: &mut err
                        ];
                        if let Some(pat) = pat_opt {
                            let _: () = msg_send![
                                ctx_obj,
                                setPermissionStatus: GRANTED_EXPLICITLY,
                                forMatchPattern: &*pat
                            ];
                        }
                    }
                }
            }
        }
        _ => {
            if let Some(pat_set) = req_patterns {
                let arr: Option<Retained<NSArray<AnyObject>>> = msg_send![&*pat_set, allObjects];
                if let Some(arr) = arr {
                    for i in 0..arr.count() {
                        let pat = arr.objectAtIndex(i);
                        let _: () = msg_send![
                            ctx_obj,
                            setPermissionStatus: GRANTED_EXPLICITLY,
                            forMatchPattern: &*pat
                        ];
                    }
                }
            }
        }
    }
}

pub fn format_shortcut_spec(key: &str, flags: usize) -> String {
    let clean_key = key.trim().to_ascii_uppercase();
    if clean_key.is_empty() {
        return String::new();
    }
    let mut parts = Vec::new();
    if (flags & (1 << 18)) != 0 {
        parts.push("Ctrl");
    }
    if (flags & (1 << 19)) != 0 {
        parts.push("Option");
    }
    if (flags & (1 << 17)) != 0 {
        parts.push("Shift");
    }
    if (flags & (1 << 20)) != 0 {
        parts.push("Cmd");
    }
    parts.push(&clean_key);
    parts.join("+")
}

pub fn parse_shortcut_spec(spec: &str) -> Option<(String, usize)> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Some((String::new(), 0));
    }
    let mut flags: usize = 0;
    let mut key: Option<String> = None;
    for raw in trimmed.split('+') {
        let part = raw.trim();
        match part.to_ascii_lowercase().as_str() {
            "cmd" | "command" | "meta" | "⌘" => flags |= 1 << 20,
            "shift" | "⇧" => flags |= 1 << 17,
            "alt" | "option" | "opt" | "⌥" => flags |= 1 << 19,
            "ctrl" | "control" | "⌃" => flags |= 1 << 18,
            "" => {}
            other => key = Some(other.to_ascii_lowercase()),
        }
    }
    key.map(|k| (k, flags))
}

unsafe fn apply_extension_custom_shortcuts_on_main(
    ctx_obj: &AnyObject,
    custom_shortcuts: &HashMap<String, String>,
) {
    if custom_shortcuts.is_empty() {
        return;
    }
    let cmds_opt: Option<Retained<NSArray<AnyObject>>> = msg_send![ctx_obj, commands];
    let Some(cmds) = cmds_opt else {
        return;
    };
    for i in 0..cmds.count() {
        let cmd = cmds.objectAtIndex(i);
        let ident_ns: Option<Retained<NSString>> = msg_send![&*cmd, identifier];
        let Some(ident) = ident_ns.map(|s| s.to_string()) else {
            continue;
        };
        let Some(spec) = custom_shortcuts.get(&ident) else {
            continue;
        };
        let Some((key, flags)) = parse_shortcut_spec(spec) else {
            continue;
        };
        let can_key: Bool = msg_send![&*cmd, respondsToSelector: sel!(setActivationKey:)];
        let can_mod: Bool = msg_send![&*cmd, respondsToSelector: sel!(setModifierFlags:)];
        if can_key.as_bool() {
            if key.is_empty() {
                let _: () = msg_send![&*cmd, setActivationKey: std::ptr::null::<NSString>()];
            } else {
                let ns_key = NSString::from_str(&key);
                let _: () = msg_send![&*cmd, setActivationKey: &*ns_key];
            }
        }
        if can_mod.as_bool() {
            let _: () = msg_send![&*cmd, setModifierFlags: flags];
        }
    }
}

pub fn list_extension_commands_native(app: &AppHandle, ext_id: &str) -> Vec<ExtensionCommandInfo> {
    let target_id = ext_id.to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = app.run_on_main_thread(move || unsafe {
        let mut out = Vec::new();
        let ctx_opt = LOADED_CONTEXTS.with(|m| m.borrow().get(&target_id).cloned());
        if let Some(ctx) = ctx_opt {
            let cmds_opt: Option<Retained<NSArray<AnyObject>>> = msg_send![&*ctx, commands];
            if let Some(cmds) = cmds_opt {
                for i in 0..cmds.count() {
                    let cmd = cmds.objectAtIndex(i);
                    let ident: String = {
                        let s: Option<Retained<NSString>> = msg_send![&*cmd, identifier];
                        s.map(|v| v.to_string()).unwrap_or_default()
                    };
                    if ident.is_empty() {
                        continue;
                    }
                    let desc: String = {
                        let s: Option<Retained<NSString>> = msg_send![&*cmd, title];
                        s.map(|v| v.to_string()).unwrap_or_else(|| ident.clone())
                    };
                    let key: String = {
                        let s: Option<Retained<NSString>> = msg_send![&*cmd, activationKey];
                        s.map(|v| v.to_string()).unwrap_or_default()
                    };
                    let flags: usize = msg_send![&*cmd, modifierFlags];
                    out.push(ExtensionCommandInfo {
                        identifier: ident,
                        description: desc,
                        shortcut: format_shortcut_spec(&key, flags),
                    });
                }
            }
        }
        let _ = tx.send(out);
    });
    rx.recv_timeout(std::time::Duration::from_secs(2))
        .unwrap_or_default()
}

pub fn set_extension_command_shortcut_native(
    app: &AppHandle,
    ext_id: &str,
    command_id: &str,
    shortcut: &str,
) -> Result<(), String> {
    let Some((key, flags)) = parse_shortcut_spec(shortcut) else {
        return Err("Invalid shortcut format.".to_string());
    };
    let target_id = ext_id.to_string();
    let cmd_id = command_id.to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = app.run_on_main_thread(move || unsafe {
        let ctx_opt = LOADED_CONTEXTS.with(|m| m.borrow().get(&target_id).cloned());
        let Some(ctx) = ctx_opt else {
            let _ = tx.send(Err("Extension is not loaded.".to_string()));
            return;
        };
        let cmds_opt: Option<Retained<NSArray<AnyObject>>> = msg_send![&*ctx, commands];
        let Some(cmds) = cmds_opt else {
            let _ = tx.send(Err("Extension has no declared commands.".to_string()));
            return;
        };
        let mut found = false;
        for i in 0..cmds.count() {
            let cmd = cmds.objectAtIndex(i);
            let ident_ns: Option<Retained<NSString>> = msg_send![&*cmd, identifier];
            if ident_ns.map(|s| s.to_string()).as_deref() == Some(cmd_id.as_str()) {
                let can_key: Bool = msg_send![&*cmd, respondsToSelector: sel!(setActivationKey:)];
                let can_mod: Bool = msg_send![&*cmd, respondsToSelector: sel!(setModifierFlags:)];
                if can_key.as_bool() {
                    if key.is_empty() {
                        let _: () = msg_send![&*cmd, setActivationKey: std::ptr::null::<NSString>()];
                    } else {
                        let ns_key = NSString::from_str(&key);
                        let _: () = msg_send![&*cmd, setActivationKey: &*ns_key];
                    }
                }
                if can_mod.as_bool() {
                    let _: () = msg_send![&*cmd, setModifierFlags: flags];
                }
                found = true;
                break;
            }
        }
        if found {
            let _ = tx.send(Ok(()));
        } else {
            let _ = tx.send(Err("Command not found.".to_string()));
        }
    });
    rx.recv_timeout(std::time::Duration::from_secs(2))
        .unwrap_or_else(|_| Err("Timed out updating extension shortcut.".to_string()))
}

unsafe fn collect_ns_error_messages(obj: &AnyObject) -> Vec<String> {
    let mut msgs = Vec::new();
    let errs: Option<Retained<NSArray<NSError>>> = msg_send![obj, errors];
    if let Some(arr) = errs {
        for i in 0..arr.count() {
            let err = arr.objectAtIndex(i);
            let s = err.localizedDescription().to_string();
            if !s.trim().is_empty() && !msgs.contains(&s) {
                msgs.push(s);
            }
        }
    }
    msgs
}

unsafe fn ns_image_to_png_data_url(img: &AnyObject) -> Option<String> {
    let tiff: Option<Retained<AnyObject>> = msg_send![img, TIFFRepresentation];
    let tiff = tiff?;
    let rep_cls = AnyClass::get(c"NSBitmapImageRep")?;
    let rep: Option<Retained<AnyObject>> = msg_send![rep_cls, imageRepWithData: &*tiff];
    let rep = rep?;
    let dict_cls = AnyClass::get(c"NSDictionary")?;
    let empty_dict: Option<Retained<AnyObject>> = msg_send![dict_cls, dictionary];
    let empty_dict = empty_dict?;
    // NSBitmapImageFileTypePNG == 4
    let png_data: Option<Retained<AnyObject>> =
        msg_send![&*rep, representationUsingType: 4usize, properties: &*empty_dict];
    let png_data = png_data?;
    let len: usize = msg_send![&*png_data, length];
    if len == 0 || len > 512_000 {
        return None;
    }
    let bytes_ptr: *const u8 = msg_send![&*png_data, bytes];
    if bytes_ptr.is_null() {
        return None;
    }
    let slice = std::slice::from_raw_parts(bytes_ptr, len);
    let b64 = base64::engine::general_purpose::STANDARD.encode(slice);
    Some(format!("data:image/png;base64,{b64}"))
}

unsafe fn build_menu_extensions_on_main() -> Vec<MenuExtensionItem> {
    let Some(host) = HOST_HANDLE.get() else {
        return Vec::new();
    };
    let (records, active_tab_id) = {
        let guard = host.state.inner.read().unwrap();
        (
            guard.browser_settings.extensions.web_extensions.clone(),
            guard.focused_window().and_then(|w| w.active_tab_id.clone()),
        )
    };
    let active_tab_obj = active_tab_id
        .as_deref()
        .and_then(|id| TAB_OBJECTS.with(|m| m.borrow().get(id).cloned()));

    let mut items: Vec<MenuExtensionItem> = Vec::new();
    LOADED_CONTEXTS.with(|map| {
        let guard = map.borrow();
        for rec in &records {
            let Some(ctx) = guard.get(&rec.id) else {
                continue;
            };
            let tab_ptr: *const AnyObject = active_tab_obj
                .as_ref()
                .map(|t| Retained::as_ptr(t) as *const AnyObject)
                .unwrap_or(std::ptr::null());
            let action_opt: Option<Retained<AnyObject>> =
                msg_send![&**ctx, actionForTab: tab_ptr];
            let Some(action) = action_opt else {
                continue;
            };
            let presents_popup: bool = msg_send![&*action, presentsPopup];
            let enabled: bool = msg_send![&*action, isEnabled];
            let label: Option<Retained<NSString>> = msg_send![&*action, label];
            let badge: Option<Retained<NSString>> = msg_send![&*action, badgeText];
            let ext_obj: Option<Retained<AnyObject>> = msg_send![&**ctx, webExtension];
            let has_options_page = ext_obj
                .as_ref()
                .map(|e| {
                    let has_opt: bool = msg_send![&**e, hasOptionsPage];
                    has_opt
                })
                .unwrap_or(rec.has_options_page);
            let ext_display_name = ext_obj
                .as_ref()
                .and_then(|e| {
                    let s: Option<Retained<NSString>> = msg_send![&**e, displayName];
                    s.map(|ns| ns.to_string())
                })
                .unwrap_or_default();

            let mut name = label
                .map(|s| s.to_string())
                .unwrap_or_default()
                .trim()
                .to_string();
            if name.is_empty() {
                name = ext_display_name.trim().to_string();
            }
            if name.is_empty() {
                name = rec.name.clone();
            }
            let badge_text = badge
                .map(|s| s.to_string())
                .unwrap_or_default()
                .trim()
                .to_string();

            let icon_size = NSSize::new(18.0, 18.0);
            let icon_img: Option<Retained<AnyObject>> =
                msg_send![&*action, iconForSize: icon_size];
            let fallback_img = if icon_img.is_none() {
                ext_obj.as_ref().and_then(|e| {
                    let i: Option<Retained<AnyObject>> =
                        msg_send![&**e, actionIconForSize: icon_size];
                    i.or_else(|| msg_send![&**e, iconForSize: icon_size])
                })
            } else {
                None
            };
            let icon_data_url = icon_img
                .or(fallback_img)
                .and_then(|img| ns_image_to_png_data_url(&img));

            let (badge_bg_color, badge_text_color) = badge_colors_cell()
                .lock()
                .unwrap()
                .get(&rec.id)
                .cloned()
                .unwrap_or((None, None));

            items.push(MenuExtensionItem {
                id: rec.id.clone(),
                name,
                badge_text,
                badge_bg_color,
                badge_text_color,
                enabled,
                has_popup: presents_popup,
                has_options_page,
                pinned: rec.pinned,
                allowed_in_private: rec.allowed_in_private,
                icon_data_url,
            });
        }
    });
    items
}

unsafe fn refresh_menu_extensions_cache_on_main() {
    let items = build_menu_extensions_on_main();
    let changed = {
        let mut cache = menu_cache_cell().lock().unwrap();
        if *cache == items {
            false
        } else {
            *cache = items.clone();
            true
        }
    };
    if !changed {
        return;
    }
    if let Some(host) = HOST_HANDLE.get() {
        let payload = serde_json::json!({ "extensions": items });
        crate::emit_to_all_windows_chrome(
            &host.app,
            &host.state,
            "menu-popover",
            "menu-extensions",
            payload.clone(),
        );
        crate::emit_to_all_windows_chrome(
            &host.app,
            &host.state,
            "browser-bar",
            "menu-extensions",
            payload.clone(),
        );
        crate::emit_to_all_windows_chrome(
            &host.app,
            &host.state,
            "browser-extensions",
            "menu-extensions",
            payload,
        );
    }
}

pub fn refresh_menu_extensions_native(app: &AppHandle) {
    if !is_web_extension_supported_native() {
        return;
    }
    let _ = app.run_on_main_thread(move || unsafe {
        refresh_menu_extensions_cache_on_main();
    });
}

pub fn list_menu_extensions_native(
    app: &AppHandle,
) -> tokio::sync::oneshot::Receiver<Vec<MenuExtensionItem>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fb = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || unsafe {
        let items = build_menu_extensions_on_main();
        *menu_cache_cell().lock().unwrap() = items.clone();
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(items);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fb.lock().unwrap().take() {
            let _ = sender.send(cached_menu_extensions());
        }
    }
    rx
}

const POPUP_MEASURE_JS: &str = r#"(() => {
  const px = v => {
    const n = parseFloat(v);
    return Number.isFinite(n) && n > 0 ? n : 0;
  };
  const root = document.documentElement;
  if (!root) return '';
  let declaredW = 0, declaredH = 0;
  for (const sheet of Array.from(document.styleSheets || [])) {
    let rules;
    try { rules = sheet.cssRules; } catch (_) { continue; }
    for (const rule of Array.from(rules || [])) {
      if (!rule || !rule.style) continue;
      declaredW = Math.max(declaredW, px(rule.style.getPropertyValue('--popup-width')));
      declaredH = Math.max(declaredH, px(rule.style.getPropertyValue('--popup-height')));
    }
  }
  const curW = px(getComputedStyle(root).getPropertyValue('--popup-width'));
  const curH = px(getComputedStyle(root).getPropertyValue('--popup-height'));
  if (declaredW >= 80 && curW + 1 < declaredW) root.style.setProperty('--popup-width', declaredW + 'px');
  if (declaredH >= 80 && curH + 1 < declaredH) root.style.setProperty('--popup-height', declaredH + 'px');
  const rootStyle = getComputedStyle(root);
  const body = document.body;
  const bodyStyle = body ? getComputedStyle(body) : null;
  const width = Math.max(
    declaredW,
    px(rootStyle.width),
    px(rootStyle.getPropertyValue('--popup-width')),
    bodyStyle ? px(bodyStyle.width) : 0,
    root.scrollWidth || 0,
    body ? (body.scrollWidth || 0) : 0
  );
  const height = Math.max(
    declaredH,
    px(rootStyle.height),
    px(rootStyle.getPropertyValue('--popup-height')),
    bodyStyle ? px(bodyStyle.height) : 0,
    root.scrollHeight || 0,
    body ? (body.scrollHeight || 0) : 0
  );
  return JSON.stringify({ width, height });
})()"#;

unsafe fn cache_popover_size_if_valid(ext_id: Option<&str>, size: NSSize) {
    let Some(id) = ext_id else {
        return;
    };
    if size.width >= 50.0 && size.height >= 50.0 && size.width <= 1200.0 && size.height <= 1200.0 {
        LAST_POPUP_SIZES.with(|m| {
            m.borrow_mut().insert(id.to_string(), size);
        });
    }
}

unsafe fn fitted_popup_size(ns_win: &NSWindow, size: NSSize) -> NSSize {
    let screen_height = ns_win
        .screen()
        .map(|s| s.visibleFrame().size.height)
        .unwrap_or(900.0);
    let max_h = (screen_height - 80.0).min(640.0).max(200.0);
    NSSize::new(
        size.width.round().clamp(50.0, 800.0),
        size.height.round().clamp(50.0, max_h),
    )
}

unsafe fn parse_measured_popup_size(res: *mut AnyObject) -> Option<NSSize> {
    if res.is_null() {
        return None;
    }
    let desc: Retained<NSString> = msg_send![res, description];
    let raw_str = desc.to_string();
    let v = serde_json::from_str::<serde_json::Value>(&raw_str).ok()?;
    let w = v.get("width").and_then(|x| x.as_f64()).unwrap_or(0.0);
    let h = v.get("height").and_then(|x| x.as_f64()).unwrap_or(0.0);
    if w >= 50.0 && h >= 50.0 {
        Some(NSSize::new(w, h))
    } else {
        None
    }
}

unsafe fn update_active_popup_size_on_main(req_gen: u64, measured: NSSize) {
    let Some(ns_win) = get_main_ns_window() else {
        return;
    };
    let fitted = fitted_popup_size(&ns_win, measured);
    ACTIVE_POPUP.with(|cell| {
        let guard = cell.borrow();
        let Some(state) = guard.as_ref() else {
            return;
        };
        if state.gen != req_gen {
            return;
        }
        let is_shown: bool = msg_send![&*state.popover, isShown];
        if !is_shown {
            return;
        }
        let cur = state.canvas.ivars().locked_size.get();
        if (cur.width - fitted.width).abs() < 4.0 && (cur.height - fitted.height).abs() < 4.0 {
            return;
        }
        state.canvas.set_locked_size(fitted);
        let _: () = msg_send![&*state.view_controller, setPreferredContentSize: fitted];
        let _: () = msg_send![&*state.popover, setContentSize: fitted];
        cache_popover_size_if_valid(state.ext_id.as_deref(), fitted);
    });
}

unsafe fn close_active_popup_on_main(animate: bool) -> bool {
    let prev_opt = ACTIVE_POPUP.with(|cell| cell.borrow_mut().take());
    let Some(prev) = prev_opt else {
        return false;
    };
    prev.alive.store(false, Ordering::SeqCst);
    let cur_size = prev.canvas.ivars().locked_size.get();
    cache_popover_size_if_valid(prev.ext_id.as_deref(), cur_size);
    if let Some(ref id) = prev.ext_id {
        LAST_POPUP_DISMISSED.with(|m| {
            m.borrow_mut()
                .insert(id.clone(), std::time::Instant::now());
        });
    }
    let is_shown: bool = msg_send![&*prev.popover, isShown];
    if is_shown {
        let _: () = msg_send![&*prev.popover, setAnimates: Bool::new(animate)];
        let _: () = msg_send![&*prev.popover, performClose: std::ptr::null::<AnyObject>()];
    }
    let _: () = msg_send![&*prev.webview, removeFromSuperview];
    let can_close: bool = msg_send![&*prev.action, respondsToSelector: sel!(closePopup)];
    if can_close {
        let _: () = msg_send![&*prev.action, closePopup];
    }
    is_shown
}

unsafe fn show_custom_popup_on_main(
    action: Retained<AnyObject>,
    popup_wv: Retained<WKWebView>,
    initial_size: NSSize,
    anchor_x: Option<f64>,
    ext_id: Option<String>,
    req_gen: u64,
) {
    if POPUP_REQUEST_GEN.load(Ordering::SeqCst) != req_gen {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(ns_win) = get_main_ns_window() else {
        return;
    };
    let Some(content_view) = ns_win.contentView() else {
        return;
    };
    let Some(vc_cls) = AnyClass::get(c"NSViewController") else {
        return;
    };
    let Some(pop_cls) = AnyClass::get(c"NSPopover") else {
        return;
    };

    let _ = close_active_popup_on_main(false);

    let size = fitted_popup_size(&ns_win, initial_size);
    let canvas = NavigatorExtPopupView::new_with_size(mtm, size);
    // NSLayoutPriorityRequired == 1000.0; Orientation: 0 = Horizontal, 1 = Vertical
    let _: () = msg_send![&*canvas, setContentHuggingPriority: 1000.0f32, forOrientation: 0isize];
    let _: () = msg_send![&*canvas, setContentHuggingPriority: 1000.0f32, forOrientation: 1isize];
    let _: () = msg_send![&*canvas, setContentCompressionResistancePriority: 1000.0f32, forOrientation: 0isize];
    let _: () = msg_send![&*canvas, setContentCompressionResistancePriority: 1000.0f32, forOrientation: 1isize];

    let _: () = msg_send![&*popup_wv, removeFromSuperview];
    let _: () = msg_send![&*popup_wv, setTranslatesAutoresizingMaskIntoConstraints: Bool::NO];
    let _: () = msg_send![&*popup_wv, setContentHuggingPriority: 1.0f32, forOrientation: 0isize];
    let _: () = msg_send![&*popup_wv, setContentHuggingPriority: 1.0f32, forOrientation: 1isize];
    let _: () = msg_send![&*popup_wv, setContentCompressionResistancePriority: 1.0f32, forOrientation: 0isize];
    let _: () = msg_send![&*popup_wv, setContentCompressionResistancePriority: 1.0f32, forOrientation: 1isize];
    let _: () = msg_send![&*canvas, addSubview: &*popup_wv];

    // Pin popup_wv edges to canvas so NSPopover resizes smoothly without WebKit's 50x50 collapse.
    let wv_lead: Retained<AnyObject> = msg_send![&*popup_wv, leadingAnchor];
    let wv_trail: Retained<AnyObject> = msg_send![&*popup_wv, trailingAnchor];
    let wv_top: Retained<AnyObject> = msg_send![&*popup_wv, topAnchor];
    let wv_bot: Retained<AnyObject> = msg_send![&*popup_wv, bottomAnchor];
    let cv_lead: Retained<AnyObject> = msg_send![&*canvas, leadingAnchor];
    let cv_trail: Retained<AnyObject> = msg_send![&*canvas, trailingAnchor];
    let cv_top: Retained<AnyObject> = msg_send![&*canvas, topAnchor];
    let cv_bot: Retained<AnyObject> = msg_send![&*canvas, bottomAnchor];
    let c1: Retained<AnyObject> = msg_send![&*wv_lead, constraintEqualToAnchor: &*cv_lead];
    let c2: Retained<AnyObject> = msg_send![&*wv_trail, constraintEqualToAnchor: &*cv_trail];
    let c3: Retained<AnyObject> = msg_send![&*wv_top, constraintEqualToAnchor: &*cv_top];
    let c4: Retained<AnyObject> = msg_send![&*wv_bot, constraintEqualToAnchor: &*cv_bot];
    for c in [&c1, &c2, &c3, &c4] {
        let _: () = msg_send![&**c, setActive: Bool::YES];
    }

    let vc_alloc: *mut AnyObject = msg_send![vc_cls, alloc];
    let vc_ptr: *mut AnyObject = msg_send![vc_alloc, init];
    let Some(vc) = Retained::from_raw(vc_ptr) else {
        return;
    };
    let _: () = msg_send![&*vc, setView: &*canvas];
    let _: () = msg_send![&*vc, setPreferredContentSize: size];

    let pop_alloc: *mut AnyObject = msg_send![pop_cls, alloc];
    let pop_ptr: *mut AnyObject = msg_send![pop_alloc, init];
    let Some(popover) = Retained::from_raw(pop_ptr) else {
        return;
    };

    let delegate = POPOVER_DELEGATE.with(|cell| {
        let mut guard = cell.borrow_mut();
        if guard.is_none() {
            *guard = Some(NavigatorExtPopoverDelegate::new_delegate(mtm));
        }
        guard.as_ref().expect("popover delegate initialized").clone()
    });
    // NSPopoverBehaviorTransient == 1 so clicking outside or pressing Esc dismisses it.
    let _: () = msg_send![&*popover, setBehavior: 1isize];
    let _: () = msg_send![&*popover, setAnimates: Bool::YES];
    let _: () = msg_send![&*popover, setDelegate: &*delegate];
    let _: () = msg_send![&*popover, setContentViewController: &*vc];
    let _: () = msg_send![&*popover, setContentSize: size];
    let eff_app: Option<Retained<AnyObject>> = msg_send![&*ns_win, effectiveAppearance];
    if let Some(app_obj) = eff_app {
        let _: () = msg_send![&*popover, setAppearance: &*app_obj];
    }

    // Ensure host window is key so the popup immediately accepts keyboard input.
    let _: () = msg_send![&*ns_win, makeKeyAndOrderFront: std::ptr::null::<AnyObject>()];

    let bounds = content_view.bounds();
    let btn_w = 28.0_f64;
    let btn_h = 28.0_f64;
    let x = match anchor_x {
        Some(ax) if ax.is_finite() => {
            (ax - btn_w * 0.5).clamp(8.0, (bounds.size.width - btn_w - 8.0).max(8.0))
        }
        _ => (bounds.size.width - 38.0).max(8.0),
    };
    let (y, preferred_edge) = if content_view.isFlipped() {
        (6.0, 3usize) // NSRectEdgeMaxY (below rect in flipped coords)
    } else {
        ((bounds.size.height - 34.0).max(0.0), 1usize) // NSRectEdgeMinY (below rect in standard AppKit coords)
    };
    let anchor_rect = NSRect::new(NSPoint::new(x, y), NSSize::new(btn_w, btn_h));
    let view_ref: &NSView = &content_view;
    let _: () = msg_send![
        &*popover,
        showRelativeToRect: anchor_rect,
        ofView: view_ref,
        preferredEdge: preferred_edge
    ];
    cache_popover_size_if_valid(ext_id.as_deref(), size);

    let alive = Arc::new(AtomicBool::new(true));
    let alive_poll = alive.clone();
    ACTIVE_POPUP.with(|cell| {
        *cell.borrow_mut() = Some(ActivePopupState {
            popover,
            action,
            webview: popup_wv,
            canvas,
            view_controller: vc,
            ext_id,
            gen: req_gen,
            alive,
        });
    });

    // Track dynamic popup resizing (SPA route switches, dropdowns, late-rendered content)
    // while the popover remains visible, stopping immediately on close.
    if let Some(host) = HOST_HANDLE.get() {
        let app_poll = host.app.clone();
        std::thread::spawn(move || {
            while alive_poll.load(Ordering::Relaxed)
                && POPUP_REQUEST_GEN.load(Ordering::SeqCst) == req_gen
            {
                std::thread::sleep(std::time::Duration::from_millis(200));
                if !alive_poll.load(Ordering::Relaxed)
                    || POPUP_REQUEST_GEN.load(Ordering::SeqCst) != req_gen
                {
                    break;
                }
                let alive_inner = alive_poll.clone();
                let scheduled = app_poll.run_on_main_thread(move || {
                    if !alive_inner.load(Ordering::Relaxed)
                        || POPUP_REQUEST_GEN.load(Ordering::SeqCst) != req_gen
                    {
                        return;
                    }
                    let wv_opt = ACTIVE_POPUP.with(|cell| {
                        let guard = cell.borrow();
                        let state = guard.as_ref()?;
                        if state.gen != req_gen {
                            return None;
                        }
                        let shown: bool = msg_send![&*state.popover, isShown];
                        if !shown {
                            return None;
                        }
                        Some(state.webview.clone())
                    });
                    let Some(wv) = wv_opt else {
                        alive_inner.store(false, Ordering::SeqCst);
                        return;
                    };
                    let js = NSString::from_str(POPUP_MEASURE_JS);
                    let cb = RcBlock::new(move |res: *mut AnyObject, _err: *mut NSError| {
                        if let Some(measured) = parse_measured_popup_size(res) {
                            update_active_popup_size_on_main(req_gen, measured);
                        }
                    });
                    let _: () = msg_send![
                        &*wv,
                        evaluateJavaScript: &*js,
                        completionHandler: &*cb
                    ];
                });
                if scheduled.is_err() {
                    break;
                }
            }
        });
    }
}

unsafe fn present_action_popover_on_main(
    action: &AnyObject,
    anchor_x: Option<f64>,
    ext_id: Option<&str>,
) {
    let presents_popup: bool = msg_send![action, presentsPopup];
    if !presents_popup {
        return;
    }
    let popup_wv_opt: Option<Retained<WKWebView>> = msg_send![action, popupWebView];
    let Some(popup_wv) = popup_wv_opt else {
        return;
    };

    // Enable Web Inspector on extension popup webviews for easy debugging.
    if popup_wv.respondsToSelector(sel!(setInspectable:)) {
        let _: () = msg_send![&*popup_wv, setInspectable: Bool::YES];
    }
    let prefs = popup_wv.configuration().preferences();
    if let Some(yes_val) = AnyClass::get(c"NSNumber")
        .and_then(|cls| -> Option<Retained<AnyObject>> { msg_send![cls, numberWithBool: Bool::YES] })
    {
        let key = NSString::from_str("developerExtrasEnabled");
        let _: () = msg_send![&*prefs, setValue: &*yes_val, forKey: &*key];
    }

    // If a popup is already open for this same extension, close it (toggle).
    let already_same = ACTIVE_POPUP.with(|cell| {
        cell.borrow()
            .as_ref()
            .is_some_and(|cur| cur.ext_id.as_deref() == ext_id)
    });
    if already_same {
        let _ = close_active_popup_on_main(true);
        return;
    }

    let Some(action_retained) = Retained::retain(action as *const AnyObject as *mut AnyObject) else {
        return;
    };
    let req_gen = POPUP_REQUEST_GEN.load(Ordering::SeqCst);
    let ext_owned = ext_id.map(|s| s.to_string());
    let fallback_size = ext_owned
        .as_deref()
        .and_then(|id| LAST_POPUP_SIZES.with(|m| m.borrow().get(id).copied()))
        .unwrap_or_else(|| NSSize::new(380.0, 480.0));

    // Measure declared CSS / DOM dimensions before presenting so the popover opens at
    // the right size immediately instead of collapsing to WebKit's tiny default rect.
    let js = NSString::from_str(POPUP_MEASURE_JS);
    let wv_for_cb = popup_wv.clone();
    let cb = RcBlock::new(move |res: *mut AnyObject, _err: *mut NSError| {
        let measured = parse_measured_popup_size(res).unwrap_or(fallback_size);
        show_custom_popup_on_main(
            action_retained.clone(),
            wv_for_cb.clone(),
            measured,
            anchor_x,
            ext_owned.clone(),
            req_gen,
        );
    });
    let _: () = msg_send![
        &*popup_wv,
        evaluateJavaScript: &*js,
        completionHandler: &*cb
    ];
}

pub fn open_extension_popup_native(
    app: &AppHandle,
    ext_id: String,
    anchor_x: Option<f64>,
) -> Result<(), String> {
    if !is_web_extension_supported_native() {
        return Err("WKWebExtension requires macOS 15.4 or newer.".to_string());
    }
    let app_c = app.clone();
    app.run_on_main_thread(move || unsafe {
        // Toggle closed if the user clicked the same extension while its popover is already visible.
        let is_same_open = ACTIVE_POPUP.with(|cell| {
            cell.borrow()
                .as_ref()
                .is_some_and(|cur| cur.ext_id.as_deref() == Some(ext_id.as_str()))
        });
        if is_same_open {
            let _ = close_active_popup_on_main(false);
            return;
        }

        // If this popup was just dismissed by clicking its own toolbar button (transient popover
        // closes on mousedown before the click IPC arrives), treat the click as a close.
        let recently_dismissed = LAST_POPUP_DISMISSED.with(|m| {
            let mut map = m.borrow_mut();
            if let Some(ts) = map.get(&ext_id).copied() {
                if ts.elapsed() < std::time::Duration::from_millis(380) {
                    map.remove(&ext_id);
                    return true;
                }
            }
            false
        });
        if recently_dismissed {
            return;
        }

        // Wait a tick if a different extension popover is still closing so WebKit doesn't
        // drop the next `performActionForTab:` request mid-transition.
        let closed_other = close_active_popup_on_main(false);
        if closed_other {
            let app_retry = app_c.clone();
            let ext_retry = ext_id.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(120));
                let _ = open_extension_popup_native(&app_retry, ext_retry, anchor_x);
            });
            return;
        }

        let ctx_opt = LOADED_CONTEXTS.with(|m| m.borrow().get(&ext_id).cloned());
        let Some(ctx) = ctx_opt else {
            return;
        };
        let active_tab_obj = HOST_HANDLE.get().and_then(|h| {
            let active_id = h
                .state
                .inner
                .read()
                .unwrap()
                .focused_window()
                .and_then(|w| w.active_tab_id.clone())?;
            TAB_OBJECTS.with(|m| m.borrow().get(&active_id).cloned())
        });
        let wid = HOST_HANDLE
            .get()
            .map(|h| h.state.focused_window_id())
            .unwrap_or_else(|| "main".to_string());
        if let Some(win) = app_c.get_window(&wid) {
            let _ = win.set_focus();
        }
        let tab_ptr: *const AnyObject = active_tab_obj
            .as_ref()
            .map(|t| Retained::as_ptr(t) as *const AnyObject)
            .unwrap_or(std::ptr::null());

        // Signal active user gesture so `activeTab` permissions unlock automatically.
        if !tab_ptr.is_null() {
            let _: () = msg_send![&*ctx, userGesturePerformedInTab: tab_ptr];
        }

        let action_opt: Option<Retained<AnyObject>> =
            msg_send![&*ctx, actionForTab: tab_ptr];
        let presents_popup = action_opt
            .as_ref()
            .map(|a| {
                let p: bool = msg_send![&**a, presentsPopup];
                p
            })
            .unwrap_or(false);

        let req_gen = POPUP_REQUEST_GEN.fetch_add(1, Ordering::SeqCst) + 1;
        PENDING_POPUP_ANCHOR_X.with(|c| *c.borrow_mut() = anchor_x);
        PENDING_POPUP_EXT_ID.with(|c| *c.borrow_mut() = Some(ext_id.clone()));
        DELEGATE_PRESENTED_POPUP.with(|f| *f.borrow_mut() = false);

        // `performActionForTab:` asynchronously preloads the popup WKWebView and calls
        // `webExtensionController:presentPopupForAction:forExtensionContext:completionHandler:`
        // once the popup page finishes loading and computing its layout size.
        // Do NOT synchronously present the popover here — presenting before load finishes
        // collapses SPA popups (e.g. Bitwarden) to a tiny blank popover.
        let _: () = msg_send![&*ctx, performActionForTab: tab_ptr];

        let already_presented = DELEGATE_PRESENTED_POPUP.with(|f| *f.borrow());
        if presents_popup && !already_presented {
            // Safety fallback: if a popup hangs on a slow external resource and WebKit
            // hasn't fired the delegate callback after 1.2s, present it anyway.
            let app_fb = app_c.clone();
            let ext_fb = ext_id.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(1200));
                if POPUP_REQUEST_GEN.load(Ordering::SeqCst) != req_gen {
                    return;
                }
                let _ = app_fb.run_on_main_thread(move || {
                    if POPUP_REQUEST_GEN.load(Ordering::SeqCst) != req_gen {
                        return;
                    }
                    if DELEGATE_PRESENTED_POPUP.with(|f| *f.borrow()) {
                        return;
                    }
                    let ctx_now = LOADED_CONTEXTS.with(|m| m.borrow().get(&ext_fb).cloned());
                    let Some(ctx_now) = ctx_now else {
                        return;
                    };
                    let active_tab_now = HOST_HANDLE.get().and_then(|h| {
                        let aid = h
                            .state
                            .inner
                            .read()
                            .unwrap()
                            .focused_window()
                            .and_then(|w| w.active_tab_id.clone())?;
                        TAB_OBJECTS.with(|m| m.borrow().get(&aid).cloned())
                    });
                    let tptr: *const AnyObject = active_tab_now
                        .as_ref()
                        .map(|t| Retained::as_ptr(t) as *const AnyObject)
                        .unwrap_or(std::ptr::null());
                    let act_now: Option<Retained<AnyObject>> =
                        msg_send![&*ctx_now, actionForTab: tptr];
                    if let Some(act) = act_now {
                        let ax = PENDING_POPUP_ANCHOR_X.with(|c| c.borrow_mut().take());
                        let _ = PENDING_POPUP_EXT_ID.with(|c| c.borrow_mut().take());
                        DELEGATE_PRESENTED_POPUP.with(|f| *f.borrow_mut() = true);
                        present_action_popover_on_main(&act, ax.or(anchor_x), Some(&ext_fb));
                    }
                });
            });
        }
        refresh_menu_extensions_cache_on_main();
    })
    .map_err(|e| e.to_string())
}

pub fn open_extension_options_native(app: &AppHandle, ext_id: String) -> Result<(), String> {
    if !is_web_extension_supported_native() {
        return Err("WKWebExtension requires macOS 15.4 or newer.".to_string());
    }
    app.run_on_main_thread(move || unsafe {
        let ctx_opt = LOADED_CONTEXTS.with(|m| m.borrow().get(&ext_id).cloned());
        let Some(ctx) = ctx_opt else {
            return;
        };
        let opt_url: Option<Retained<NSURL>> = msg_send![&*ctx, optionsPageURL];
        let Some(url_str) = opt_url
            .and_then(|u| u.absoluteString())
            .map(|s| s.to_string())
        else {
            return;
        };
        if let Some(host) = HOST_HANDLE.get() {
            if let Ok(tab_id) =
                crate::open_url_in_new_tab(&host.app, &host.state, &url_str, true, None)
            {
                let ext_name = {
                    let guard = host.state.inner.read().unwrap();
                    guard
                        .browser_settings
                        .extensions
                        .web_extensions
                        .iter()
                        .find(|e| e.id == ext_id)
                        .map(|e| e.name.clone())
                        .filter(|n| !n.trim().is_empty())
                };
                if let Some(name) = ext_name {
                    let mut guard = host.state.inner.write().unwrap();
                    if let Some(tab) = guard.tab_by_id_mut(&tab_id) {
                        tab.title = format!("{name} — Options");
                    }
                }
                crate::emit_chrome_state(&host.app, &host.state);
            }
            let wid = host.state.focused_window_id();
            if let Some(win) = host.app.get_window(&wid) {
                let _ = win.unminimize();
                let _ = win.show();
                let _ = win.set_focus();
            }
        }
    })
    .map_err(|e| e.to_string())
}

pub struct ExtensionContextMenuGroup {
    pub name: String,
    pub icon: Option<Retained<AnyObject>>,
    pub items: Vec<Retained<AnyObject>>,
}

/// Collects functional, named `WKWebExtensionCommand` shortcut items grouped per loaded
/// extension, along with the list of all loaded extension display names (lowercased) so the
/// context menu builder can also group WebKit's auto-injected `chrome.contextMenus` items into
/// a single compact `Extensions` submenu.
pub unsafe fn collect_extension_context_menu_groups_on_main(
    existing_titles: &HashSet<String>,
    tab_id: Option<&str>,
) -> (Vec<ExtensionContextMenuGroup>, Vec<String>) {
    let mut groups: Vec<ExtensionContextMenuGroup> = Vec::new();
    let mut loaded_names: Vec<String> = Vec::new();
    if !is_web_extension_supported_native() {
        return (groups, loaded_names);
    }
    let Some(host) = HOST_HANDLE.get() else {
        return (groups, loaded_names);
    };
    let records = {
        let guard = host.state.inner.read().unwrap();
        guard.browser_settings.extensions.web_extensions.clone()
    };
    let target_tab_id = tab_id.map(|s| s.to_string()).or_else(|| {
        host.state
            .inner
            .read()
            .unwrap()
            .focused_window()
            .and_then(|w| w.active_tab_id.clone())
    });
    let tab_obj = target_tab_id
        .as_deref()
        .and_then(|tid| TAB_OBJECTS.with(|m| m.borrow().get(tid).cloned()));
    let tab_ptr: *const AnyObject = tab_obj
        .as_ref()
        .map(|t| Retained::as_ptr(t) as *const AnyObject)
        .unwrap_or(std::ptr::null());

    let loaded_pairs: Vec<(crate::settings::WebExtensionRecord, Retained<AnyObject>)> =
        LOADED_CONTEXTS.with(|m| {
            let guard = m.borrow();
            records
                .into_iter()
                .filter_map(|rec| guard.get(&rec.id).cloned().map(|ctx| (rec, ctx)))
                .collect()
        });
    if loaded_pairs.is_empty() {
        return (groups, loaded_names);
    }

    let icon_size = NSSize::new(16.0, 16.0);
    let mut seen_titles: HashSet<String> = existing_titles.clone();

    for (rec, ctx) in loaded_pairs {
        let ext_obj: Option<Retained<AnyObject>> = msg_send![&*ctx, webExtension];
        let mut display_name = rec.name.trim().to_string();
        if let Some(ref e) = ext_obj {
            let short_ns: Option<Retained<NSString>> = msg_send![&**e, displayShortName];
            let full_ns: Option<Retained<NSString>> = msg_send![&**e, displayName];
            if let Some(s) = short_ns.map(|v| v.to_string().trim().to_string()).filter(|v| !v.is_empty()) {
                loaded_names.push(s.to_ascii_lowercase());
                if display_name.is_empty() {
                    display_name = s;
                }
            }
            if let Some(s) = full_ns.map(|v| v.to_string().trim().to_string()).filter(|v| !v.is_empty()) {
                loaded_names.push(s.to_ascii_lowercase());
                if display_name.is_empty() {
                    display_name = s;
                }
            }
        }
        if !display_name.is_empty() {
            loaded_names.push(display_name.to_ascii_lowercase());
        } else {
            display_name = "Extension".to_string();
        }

        let action_opt: Option<Retained<AnyObject>> = msg_send![&*ctx, actionForTab: tab_ptr];
        let icon_img: Option<Retained<AnyObject>> = action_opt
            .as_ref()
            .and_then(|act| msg_send![&**act, iconForSize: icon_size])
            .or_else(|| {
                ext_obj.as_ref().and_then(|e| {
                    let i: Option<Retained<AnyObject>> =
                        msg_send![&**e, actionIconForSize: icon_size];
                    i.or_else(|| msg_send![&**e, iconForSize: icon_size])
                })
            });
        if let Some(ref img) = icon_img {
            let _: () = msg_send![&**img, setSize: icon_size];
        }

        let cmds_opt: Option<Retained<NSArray<AnyObject>>> = msg_send![&*ctx, commands];
        let mut group_items: Vec<Retained<AnyObject>> = Vec::new();
        if let Some(cmds) = cmds_opt {
            for i in 0..cmds.count() {
                let cmd = cmds.objectAtIndex(i);
                let ident_ns: Option<Retained<NSString>> = msg_send![&*cmd, identifier];
                let ident = ident_ns.map(|s| s.to_string()).unwrap_or_default();
                // Skip toolbar-action triggers so raw extension names / tooltips never appear.
                if matches!(
                    ident.as_str(),
                    "_execute_action" | "_execute_browser_action" | "_execute_page_action"
                ) {
                    continue;
                }
                let title_ns: Option<Retained<NSString>> = msg_send![&*cmd, title];
                let raw_title = title_ns
                    .map(|s| {
                        s.to_string()
                            .lines()
                            .next()
                            .unwrap_or("")
                            .trim()
                            .to_string()
                    })
                    .unwrap_or_default();
                if raw_title.is_empty() {
                    continue;
                }
                if !seen_titles.insert(raw_title.to_ascii_lowercase()) {
                    continue;
                }
                let item_opt: Option<Retained<AnyObject>> = msg_send![&*cmd, menuItem];
                let Some(item) = item_opt else {
                    continue;
                };
                let ns_title = NSString::from_str(&raw_title);
                let _: () = msg_send![&*item, setTitle: &*ns_title];
                group_items.push(item);
            }
        }

        if !group_items.is_empty() {
            if !tab_ptr.is_null() {
                let _: () = msg_send![&*ctx, userGesturePerformedInTab: tab_ptr];
            }
            groups.push(ExtensionContextMenuGroup {
                name: display_name,
                icon: icon_img,
                items: group_items,
            });
        }
    }

    (groups, loaded_names)
}

// ── Tab & Window Lifecycle Notifications into WKWebExtensionController ──

unsafe fn notify_all_open_tabs_changed_on_main(ctrl: &AnyObject) {
    let tabs: Vec<Retained<NavigatorExtTab>> =
        TAB_OBJECTS.with(|m| m.borrow().values().cloned().collect());
    let props = tab_props::URL | tab_props::TITLE | tab_props::LOADING;
    for tab_obj in tabs {
        let _: () = msg_send![ctrl, didChangeTabProperties: props, forTab: &*tab_obj];
    }
}

unsafe fn notify_tab_opened_on_main(
    tab_id: String,
    new_wk: Option<Retained<WKWebView>>,
    is_active: bool,
) {
    let Some(ctrl) = ensure_controller_on_main() else {
        return;
    };
    let prev_wk_ptr = TAB_WEBVIEWS.with(|m| {
        m.borrow()
            .get(&tab_id)
            .map(|w| Retained::as_ptr(w) as usize)
    });
    let new_wk_ptr = new_wk
        .as_ref()
        .map(|w| Retained::as_ptr(w) as usize);
    if let Some(ref wk) = new_wk {
        TAB_WEBVIEWS.with(|m| {
            m.borrow_mut().insert(tab_id.clone(), wk.clone());
        });
    }

    let newly_opened = OPENED_TABS.with(|s| s.borrow_mut().insert(tab_id.clone()));
    let tab_obj = if newly_opened {
        let obj = get_or_create_tab_obj(&tab_id);
        let _: () = msg_send![&*ctrl, didOpenTab: &*obj];
        obj
    } else if new_wk_ptr.is_some() && new_wk_ptr != prev_wk_ptr {
        // A real WKWebView was newly attached (e.g. waking from sleep or replacing a
        // tab webview across extension/image-viewer origin boundaries). Replace the
        // tab object in WKWebExtensionController so WebKit does not keep a cached nil
        // or stale WKWebView pointer from the earlier didOpenTab:.
        let old_tab_obj = TAB_OBJECTS.with(|m| m.borrow_mut().remove(&tab_id));
        let new_tab_obj = get_or_create_tab_obj(&tab_id);
        if let Some(ref old_obj) = old_tab_obj {
            let _: () = msg_send![&*ctrl, didReplaceTab: &**old_obj, withTab: &*new_tab_obj];
        } else {
            let _: () = msg_send![&*ctrl, didOpenTab: &*new_tab_obj];
        }
        let props = tab_props::URL | tab_props::TITLE | tab_props::LOADING;
        let _: () = msg_send![&*ctrl, didChangeTabProperties: props, forTab: &*new_tab_obj];
        new_tab_obj
    } else {
        let obj = get_or_create_tab_obj(&tab_id);
        let props = tab_props::URL | tab_props::TITLE | tab_props::LOADING;
        let _: () = msg_send![&*ctrl, didChangeTabProperties: props, forTab: &*obj];
        obj
    };

    if is_active {
        let prev_tab = LAST_ACTIVE_TAB_ID.with(|cell| {
            let prev_id = cell.borrow().clone();
            *cell.borrow_mut() = Some(tab_id.clone());
            prev_id
                .filter(|p| p != &tab_id)
                .and_then(|p| TAB_OBJECTS.with(|m| m.borrow().get(&p).cloned()))
        });
        let prev_ptr: *const AnyObject = prev_tab
            .as_ref()
            .map(|p| Retained::as_ptr(p) as *const AnyObject)
            .unwrap_or(std::ptr::null());
        let _: () = msg_send![&*ctrl, didActivateTab: &*tab_obj, previousActiveTab: prev_ptr];
    }
    refresh_menu_extensions_cache_on_main();
}

pub fn notify_tab_opened_native(
    app: &AppHandle,
    tab_id: String,
    webview: Option<tauri::Webview>,
    is_active: bool,
) {
    if !is_web_extension_supported_native() {
        return;
    }
    if let Some(wv) = webview {
        let tid = tab_id.clone();
        // Run TAB_WEBVIEWS insertion AND didOpenTab:/didReplaceTab:/didActivateTab:
        // directly inside `with_webview` because Tauri dispatches `with_webview`
        // asynchronously onto tao's event loop even from the main thread.
        let scheduled = wv.with_webview(move |pv| unsafe {
            let ptr = pv.inner() as *mut WKWebView;
            let retained = if !ptr.is_null() {
                Retained::retain(ptr)
            } else {
                None
            };
            notify_tab_opened_on_main(tid, retained, is_active);
        });
        if scheduled.is_err() {
            let _ = app.run_on_main_thread(move || unsafe {
                notify_tab_opened_on_main(tab_id, None, is_active);
            });
        }
        return;
    }
    let _ = app.run_on_main_thread(move || unsafe {
        notify_tab_opened_on_main(tab_id, None, is_active);
    });
}

/// Drops a tab's cached `WKWebView` pointer when its webview is closed without
/// closing the tab itself (sleep, LRU eviction, origin-boundary recreation, or
/// reset-to-home) so `webViewForWebExtensionContext:` never returns a dead view.
pub fn notify_tab_webview_detached_native(app: &AppHandle, tab_id: String) {
    if !is_web_extension_supported_native() {
        return;
    }
    let _ = app.run_on_main_thread(move || {
        TAB_WEBVIEWS.with(|m| {
            m.borrow_mut().remove(&tab_id);
        });
    });
}

pub fn notify_tab_activated_native(app: &AppHandle, tab_id: String) {
    if !is_web_extension_supported_native() {
        return;
    }
    let _ = app.run_on_main_thread(move || unsafe {
        let Some(ctrl) = ensure_controller_on_main() else {
            return;
        };
        let tab_obj = get_or_create_tab_obj(&tab_id);
        let newly_opened = OPENED_TABS.with(|s| s.borrow_mut().insert(tab_id.clone()));
        if newly_opened {
            let _: () = msg_send![&*ctrl, didOpenTab: &*tab_obj];
        }
        let prev_tab = LAST_ACTIVE_TAB_ID.with(|cell| {
            let prev_id = cell.borrow().clone();
            if prev_id.as_deref() == Some(tab_id.as_str()) {
                return None;
            }
            *cell.borrow_mut() = Some(tab_id.clone());
            prev_id.and_then(|p| TAB_OBJECTS.with(|m| m.borrow().get(&p).cloned()))
        });
        let prev_ptr: *const AnyObject = prev_tab
            .as_ref()
            .map(|p| Retained::as_ptr(p) as *const AnyObject)
            .unwrap_or(std::ptr::null());
        let _: () = msg_send![&*ctrl, didActivateTab: &*tab_obj, previousActiveTab: prev_ptr];
        refresh_menu_extensions_cache_on_main();
    });
}

pub fn notify_tab_closed_native(app: &AppHandle, tab_id: String) {
    if !is_web_extension_supported_native() {
        return;
    }
    let _ = app.run_on_main_thread(move || unsafe {
        let ctrl = ensure_controller_on_main();
        TAB_WEBVIEWS.with(|m| {
            m.borrow_mut().remove(&tab_id);
        });
        OPENED_TABS.with(|s| {
            s.borrow_mut().remove(&tab_id);
        });
        LAST_ACTIVE_TAB_ID.with(|cell| {
            if cell.borrow().as_deref() == Some(tab_id.as_str()) {
                *cell.borrow_mut() = None;
            }
        });
        let removed_tab = TAB_OBJECTS.with(|m| m.borrow_mut().remove(&tab_id));
        if let (Some(ctrl), Some(tab_obj)) = (ctrl, removed_tab) {
            let _: () = msg_send![&*ctrl, didCloseTab: &*tab_obj, windowIsClosing: false];
        }
        refresh_menu_extensions_cache_on_main();
    });
}

pub fn notify_tab_properties_changed_native(app: &AppHandle, tab_id: String, properties: usize) {
    if !is_web_extension_supported_native()
        || properties == 0
        || !HAS_LOADED_EXTENSIONS.load(Ordering::Relaxed)
    {
        return;
    }
    let _ = app.run_on_main_thread(move || unsafe {
        let Some(ctrl) = ensure_controller_on_main() else {
            return;
        };
        let tab_obj = TAB_OBJECTS.with(|m| m.borrow().get(&tab_id).cloned());
        if let Some(tab_obj) = tab_obj {
            let _: () = msg_send![&*ctrl, didChangeTabProperties: properties, forTab: &*tab_obj];
        }
        if (properties & (tab_props::URL | tab_props::LOADING)) != 0 {
            refresh_menu_extensions_cache_on_main();
        }
    });
}

pub fn notify_window_opened_native(app: &AppHandle, win_id: String) {
    if !is_web_extension_supported_native() {
        return;
    }
    let _ = app.run_on_main_thread(move || unsafe {
        let Some(ctrl) = ensure_controller_on_main() else {
            return;
        };
        let ext_win = get_or_create_window_obj(&win_id);
        let _: () = msg_send![&*ctrl, didOpenWindow: &*ext_win];
        let _: () = msg_send![&*ctrl, didFocusWindow: &*ext_win];
    });
}

pub fn notify_window_closed_native(app: &AppHandle, win_id: String) {
    if !is_web_extension_supported_native() {
        return;
    }
    let _ = app.run_on_main_thread(move || unsafe {
        let ctrl = ensure_controller_on_main();
        let removed = WINDOW_OBJECTS.with(|m| m.borrow_mut().remove(&win_id));
        if let (Some(ctrl), Some(ext_win)) = (ctrl, removed) {
            let _: () = msg_send![&*ctrl, didCloseWindow: &*ext_win];
        }
    });
}

pub fn notify_window_focus_native(app: &AppHandle, focused: bool) {
    if !is_web_extension_supported_native() {
        return;
    }
    let _ = app.run_on_main_thread(move || unsafe {
        let Some(ctrl) = ensure_controller_on_main() else {
            return;
        };
        if focused {
            if let Some(ext_win) = ensure_main_window_obj() {
                let _: () = msg_send![&*ctrl, didFocusWindow: &*ext_win];
            }
        } else {
            let _: () = msg_send![&*ctrl, didFocusWindow: std::ptr::null::<AnyObject>()];
        }
    });
}

/// Unloads one extension context on the main thread so its web process can be
/// reclaimed. Used by the "Reload" action; a following `sync_web_extensions_native`
/// call reloads it from the extension's persisted state.
pub fn unload_extension_context_native(app: &AppHandle, ext_id: String) -> Result<(), String> {
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    app.run_on_main_thread(move || unsafe {
        disconnect_ports_for_extension_on_main(&ext_id);
        let ctx_opt = LOADED_CONTEXTS.with(|map| map.borrow_mut().remove(&ext_id));
        if let Some(ctx) = ctx_opt {
            let controller_opt = CONTROLLER.with(|cell| cell.borrow().clone());
            if let Some(controller) = controller_opt {
                let mut err: *mut NSError = std::ptr::null_mut();
                let ok: Bool = msg_send![
                    &*controller,
                    unloadExtensionContext: &*ctx,
                    error: &mut err
                ];
                if !ok.as_bool() && !err.is_null() {
                    eprintln!(
                        "[webext:{ext_id}] unload failed: {}",
                        (&*err).localizedDescription()
                    );
                }
            }
        }
        let _ = tx.send(());
    })
    .map_err(|e| e.to_string())?;
    let _ = rx.recv_timeout(std::time::Duration::from_secs(5));
    Ok(())
}

pub fn sync_web_extensions_native(
    app: &AppHandle,
    data_dir: PathBuf,
    enabled: bool,
    records: Vec<WebExtensionRecord>,
) -> tokio::sync::oneshot::Receiver<WebExtensionRuntimeStatus> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let gen = WEBEXT_SYNC_GENERATION.fetch_add(1, Ordering::SeqCst) + 1;

    let scheduled = app.run_on_main_thread(move || unsafe {
        let Some(ext_cls) = AnyClass::get(c"WKWebExtension") else {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(get_web_extension_runtime_status_native());
            }
            return;
        };
        let Some(ctx_cls) = AnyClass::get(c"WKWebExtensionContext") else {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(get_web_extension_runtime_status_native());
            }
            return;
        };
        let Some(controller) = ensure_controller_on_main() else {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(get_web_extension_runtime_status_native());
            }
            return;
        };

        let desired: Vec<WebExtensionRecord> = if enabled {
            records.into_iter().filter(|r| r.enabled).collect()
        } else {
            Vec::new()
        };
        let desired_ids: HashSet<String> = desired.iter().map(|r| r.id.clone()).collect();

        // Unload removed or disabled extension contexts
        LOADED_CONTEXTS.with(|map| {
            let mut guard = map.borrow_mut();
            let to_unload: Vec<String> = guard
                .keys()
                .filter(|id| !desired_ids.contains(*id))
                .cloned()
                .collect();
            for id in to_unload {
                disconnect_ports_for_extension_on_main(&id);
                if let Some(ctx) = guard.remove(&id) {
                    let mut err: *mut NSError = std::ptr::null_mut();
                    let _: Bool = msg_send![
                        &*controller,
                        unloadExtensionContext: &*ctx,
                        error: &mut err
                    ];
                }
            }
        });

        let to_load: Vec<WebExtensionRecord> = LOADED_CONTEXTS.with(|map| {
            let guard = map.borrow();
            desired
                .into_iter()
                .filter(|r| !guard.contains_key(&r.id))
                .collect()
        });

        if to_load.is_empty() {
            let loaded_ids: Vec<String> =
                LOADED_CONTEXTS.with(|m| m.borrow().keys().cloned().collect());
            HAS_LOADED_EXTENSIONS.store(!loaded_ids.is_empty(), Ordering::Relaxed);
            {
                let mut st = status_cell().lock().unwrap();
                st.0 = loaded_ids;
                st.1.retain(|k, _| desired_ids.contains(k));
            }
            notify_all_open_tabs_changed_on_main(&controller);
            refresh_menu_extensions_cache_on_main();
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(get_web_extension_runtime_status_native());
            }
            return;
        }

        let remaining = Rc::new(RefCell::new(to_load.len()));
        let errors = Rc::new(RefCell::new(HashMap::<String, String>::new()));
        let ext_root = data_dir.join("web-extensions");

        let finish_one = |rem_cell: &Rc<RefCell<usize>>,
                          err_cell: &Rc<RefCell<HashMap<String, String>>>,
                          tx_done: &Arc<Mutex<Option<tokio::sync::oneshot::Sender<WebExtensionRuntimeStatus>>>>| {
            let mut rem = rem_cell.borrow_mut();
            *rem = rem.saturating_sub(1);
            if *rem == 0 {
                if WEBEXT_SYNC_GENERATION.load(Ordering::SeqCst) == gen {
                    let loaded_ids: Vec<String> =
                        LOADED_CONTEXTS.with(|m| m.borrow().keys().cloned().collect());
                    HAS_LOADED_EXTENSIONS.store(!loaded_ids.is_empty(), Ordering::Relaxed);
                    let err_map = err_cell.borrow().clone();
                    {
                        let mut st = status_cell().lock().unwrap();
                        st.0 = loaded_ids;
                        st.1 = err_map;
                    }
                    refresh_menu_extensions_cache_on_main();
                }
                if let Some(sender) = tx_done.lock().unwrap().take() {
                    let _ = sender.send(get_web_extension_runtime_status_native());
                }
            }
        };

        for rec in to_load {
            let resolved_dir = match resolve_extension_resource_dir(&ext_root, &rec.path) {
                Ok(d) => d,
                Err(msg) => {
                    errors.borrow_mut().insert(rec.id.clone(), msg);
                    finish_one(&remaining, &errors, &tx_cell);
                    continue;
                }
            };
            // Ensure already-installed extensions also get manifest normalization and
            // non-destructive MV3 service-worker Chrome API shims on startup.
            let _ = ensure_extension_compat_files(&resolved_dir);
            let path_ns = NSString::from_str(&resolved_dir.to_string_lossy());
            let file_url = NSURL::fileURLWithPath_isDirectory(&path_ns, true);
            let rec_id = rec.id.clone();
            let rec_allowed_in_private = rec.allowed_in_private;
            let rec_host_mode = rec.host_access_mode.clone();
            let rec_allowed_hosts = rec.allowed_hosts.clone();
            let rec_custom_shortcuts = rec.custom_shortcuts.clone();
            let ctrl_clone = controller.clone();
            let rem_clone = remaining.clone();
            let err_clone = errors.clone();
            let tx_done = tx_cell.clone();

            let block = RcBlock::new(
                move |ext_ptr: *mut AnyObject, err_ptr: *mut NSError| {
                    if WEBEXT_SYNC_GENERATION.load(Ordering::SeqCst) == gen {
                        if !ext_ptr.is_null() {
                            if let Some(ext_retained) = Retained::retain(ext_ptr) {
                                let ctx_opt: Option<Retained<AnyObject>> =
                                    msg_send![ctx_cls, contextForExtension: &*ext_retained];
                                if let Some(ctx) = ctx_opt {
                                    let uid_ns = NSString::from_str(&rec_id);
                                    let _: () = msg_send![&*ctx, setUniqueIdentifier: &*uid_ns];
                                    // Use a stable deterministic origin per installed extension
                                    // so IndexedDB, localStorage, and caches persist across restarts.
                                    let host_slug: String = rec_id
                                        .chars()
                                        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                                        .collect::<String>()
                                        .to_ascii_lowercase();
                                    if !host_slug.is_empty() {
                                        let base_url_str =
                                            format!("webkit-extension://{host_slug}/");
                                        if let Some(base_ns_url) = NSURL::URLWithString(
                                            &NSString::from_str(&base_url_str),
                                        ) {
                                            let _: () =
                                                msg_send![&*ctx, setBaseURL: &*base_ns_url];
                                        }
                                    }
                                    let _: () = msg_send![&*ctx, setInspectable: true];
                                    // Chrome-style per-extension opt-in for private windows.
                                    let _: () = msg_send![
                                        &*ctx,
                                        setHasAccessToPrivateData: rec_allowed_in_private
                                    ];
                                    grant_extension_context_permissions(
                                        &ext_retained,
                                        &ctx,
                                        &rec_host_mode,
                                        &rec_allowed_hosts,
                                    );
                                    apply_extension_custom_shortcuts_on_main(
                                        &ctx,
                                        &rec_custom_shortcuts,
                                    );

                                    let mut load_err: *mut NSError = std::ptr::null_mut();
                                    let ok: Bool = msg_send![
                                        &*ctrl_clone,
                                        loadExtensionContext: &*ctx,
                                        error: &mut load_err
                                    ];
                                    if ok.as_bool() {
                                        LOADED_CONTEXTS.with(|m| {
                                            m.borrow_mut().insert(rec_id.clone(), ctx.clone());
                                        });
                                        // Wake MV3 service worker / background page immediately.
                                        let has_bg: bool =
                                            msg_send![&*ext_retained, hasBackgroundContent];
                                        if has_bg {
                                            let bg_id = rec_id.clone();
                                            let bg_block =
                                                RcBlock::new(move |bg_err: *mut NSError| {
                                                    if !bg_err.is_null() {
                                                        let msg = (&*bg_err)
                                                            .localizedDescription()
                                                            .to_string();
                                                        record_extension_diagnostic(
                                                            &bg_id,
                                                            "error",
                                                            "background",
                                                            &msg,
                                                        );
                                                        eprintln!(
                                                            "[webext:{bg_id}] background load error: {msg}"
                                                        );
                                                    }
                                                });
                                            let _: () = msg_send![
                                                &*ctx,
                                                loadBackgroundContentWithCompletionHandler: &*bg_block
                                            ];
                                        }
                                        // Surface non-fatal manifest/context warnings if any.
                                        let mut warn_msgs =
                                            collect_ns_error_messages(&ext_retained);
                                        for m in collect_ns_error_messages(&ctx) {
                                            if !warn_msgs.contains(&m) {
                                                warn_msgs.push(m);
                                            }
                                        }
                                        if !warn_msgs.is_empty() {
                                            for w in &warn_msgs {
                                                record_extension_diagnostic(
                                                    &rec_id,
                                                    "warn",
                                                    "manifest/context",
                                                    w,
                                                );
                                            }
                                            eprintln!(
                                                "[webext:{rec_id}] warnings: {}",
                                                warn_msgs.join("; ")
                                            );
                                            err_clone
                                                .borrow_mut()
                                                .insert(rec_id.clone(), warn_msgs.join("; "));
                                        }
                                    } else {
                                        let msg = if !load_err.is_null() {
                                            (&*load_err).localizedDescription().to_string()
                                        } else {
                                            "Failed to load extension context.".to_string()
                                        };
                                        err_clone.borrow_mut().insert(rec_id.clone(), msg);
                                    }
                                } else {
                                    err_clone.borrow_mut().insert(
                                        rec_id.clone(),
                                        "Could not create WKWebExtensionContext.".to_string(),
                                    );
                                }
                            }
                        } else {
                            let msg = if !err_ptr.is_null() {
                                (&*err_ptr).localizedDescription().to_string()
                            } else {
                                "Could not parse WebExtension package.".to_string()
                            };
                            err_clone.borrow_mut().insert(rec_id.clone(), msg);
                        }
                    }

                    let mut rem = rem_clone.borrow_mut();
                    *rem = rem.saturating_sub(1);
                    if *rem == 0 {
                        if WEBEXT_SYNC_GENERATION.load(Ordering::SeqCst) == gen {
                            let loaded_ids: Vec<String> = LOADED_CONTEXTS
                                .with(|m| m.borrow().keys().cloned().collect());
                            HAS_LOADED_EXTENSIONS.store(!loaded_ids.is_empty(), Ordering::Relaxed);
                            let err_map = err_clone.borrow().clone();
                            {
                                let mut st = status_cell().lock().unwrap();
                                st.0 = loaded_ids;
                                st.1 = err_map;
                            }
                            notify_all_open_tabs_changed_on_main(&ctrl_clone);
                            refresh_menu_extensions_cache_on_main();
                        }
                        if let Some(sender) = tx_done.lock().unwrap().take() {
                            let _ = sender.send(get_web_extension_runtime_status_native());
                        }
                    }
                },
            );

            let _: () = msg_send![
                ext_cls,
                extensionWithResourceBaseURL: &*file_url,
                completionHandler: &*block
            ];
        }
    });

    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(get_web_extension_runtime_status_native());
        }
    }
    rx
}

#[cfg(test)]
mod shortcut_tests {
    use super::*;

    #[test]
    fn shortcut_format_and_parse_roundtrip() {
        let flags = (1 << 20) | (1 << 17); // Cmd + Shift
        let formatted = format_shortcut_spec("u", flags);
        assert_eq!(formatted, "Shift+Cmd+U");
        let parsed = parse_shortcut_spec(&formatted).unwrap();
        assert_eq!(parsed, ("u".to_string(), flags));
        assert_eq!(parse_shortcut_spec(""), Some((String::new(), 0)));
        assert_eq!(parse_shortcut_spec("Cmd+Shift+"), None);
    }
}
