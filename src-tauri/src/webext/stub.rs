use super::{ExtensionCommandInfo, ExtensionDiagnosticEntry, MenuExtensionItem};
use crate::native::WebExtensionRuntimeStatus;
use crate::settings::WebExtensionRecord;
use crate::state::AppState;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::AppHandle;

pub fn init_web_extension_host(_app: AppHandle, _state: Arc<AppState>) {}

pub fn cached_menu_extensions() -> Vec<MenuExtensionItem> {
    Vec::new()
}

pub fn is_web_extension_supported_native() -> bool {
    false
}

pub fn get_web_extension_runtime_status_native() -> WebExtensionRuntimeStatus {
    WebExtensionRuntimeStatus {
        supported: false,
        macos_version: "unsupported".to_string(),
        min_required_version: "15.4".to_string(),
        target_min_version: "12.0".to_string(),
        loaded_ids: Vec::new(),
        load_errors: HashMap::new(),
    }
}

pub fn confirm_remove_web_extension_native(
    _app: &AppHandle,
    _ext_name: String,
) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(true);
    rx
}

pub fn pick_web_extension_source_native(
    _app: &AppHandle,
) -> tokio::sync::oneshot::Receiver<Option<PathBuf>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(None);
    rx
}

pub fn list_menu_extensions_native(
    _app: &AppHandle,
) -> tokio::sync::oneshot::Receiver<Vec<MenuExtensionItem>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(Vec::new());
    rx
}

pub fn open_extension_popup_native(
    _app: &AppHandle,
    _ext_id: String,
    _anchor_x: Option<f64>,
) -> Result<(), String> {
    Err("WKWebExtension is only available on macOS 15.4+.".to_string())
}

pub fn open_extension_options_native(_app: &AppHandle, _ext_id: String) -> Result<(), String> {
    Err("WKWebExtension is only available on macOS 15.4+.".to_string())
}

pub fn notify_tab_opened_native(
    _app: &AppHandle,
    _tab_id: String,
    _webview: Option<tauri::Webview>,
    _is_active: bool,
) {
}

pub fn notify_tab_activated_native(_app: &AppHandle, _tab_id: String) {}

pub fn notify_tab_closed_native(_app: &AppHandle, _tab_id: String) {}

pub fn notify_tab_webview_detached_native(_app: &AppHandle, _tab_id: String) {}

pub fn notify_tab_properties_changed_native(_app: &AppHandle, _tab_id: String, _properties: usize) {}

pub fn notify_window_opened_native(_app: &AppHandle, _win_id: String) {}

pub fn notify_window_closed_native(_app: &AppHandle, _win_id: String) {}

pub fn notify_window_focus_native(_app: &AppHandle, _focused: bool) {}

pub fn get_extension_diagnostics_native(
    _ext_id: Option<&str>,
) -> HashMap<String, Vec<ExtensionDiagnosticEntry>> {
    HashMap::new()
}

pub fn list_extension_commands_native(_app: &AppHandle, _ext_id: &str) -> Vec<ExtensionCommandInfo> {
    Vec::new()
}

pub fn set_extension_command_shortcut_native(
    _app: &AppHandle,
    _ext_id: &str,
    _command_id: &str,
    _shortcut: &str,
) -> Result<(), String> {
    Err("Web extensions are only supported on macOS 15.4+.".to_string())
}

pub fn clear_extension_diagnostics_native(_ext_id: &str) {}

pub fn refresh_menu_extensions_native(_app: &AppHandle) {}

pub fn unload_extension_context_native(_app: &AppHandle, _ext_id: String) -> Result<(), String> {
    Err("Web extensions are only supported on macOS.".to_string())
}

pub fn sync_web_extensions_native(
    _app: &AppHandle,
    _data_dir: PathBuf,
    _enabled: bool,
    _records: Vec<WebExtensionRecord>,
) -> tokio::sync::oneshot::Receiver<WebExtensionRuntimeStatus> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(get_web_extension_runtime_status_native());
    rx
}

