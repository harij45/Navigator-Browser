mod compat;
#[cfg(target_os = "macos")]
mod mac;
mod native_messaging;
mod package;
#[cfg(not(target_os = "macos"))]
mod stub;
#[cfg(test)]
mod tests;

pub use compat::{
    ensure_extension_compat_files, CHROME_EXT_COMPAT_FILENAME, CHROME_EXT_COMPAT_JS,
    CONTENT_EXT_COMPAT_FILENAME, CONTENT_EXT_COMPAT_JS, MAIN_IDLE_COMPAT_FILENAME,
    MAIN_IDLE_COMPAT_JS,
};
pub use native_messaging::{
    encode_native_message, is_valid_native_host_name, match_allowed_native_extension,
    match_allowed_native_origin, native_messaging_search_dirs, read_native_message,
    resolve_native_host_for_candidates, resolve_native_host_manifest, NativeHostManifest,
    NATIVE_MSG_MAX_FROM_HOST, NATIVE_MSG_MAX_TO_HOST,
};
pub use package::{
    check_extension_update, download_and_install_store_extension, extract_crx_zip_payload,
    install_web_extension_bytes, install_web_extension_package, is_newer_extension_version,
    normalize_manifest_for_wkwebextension, parse_chrome_updatecheck_xml, parse_store_install_input,
    remove_web_extension_package, resolve_extension_resource_dir,
    upgrade_installed_extension_in_place, validate_zip_bytes_safety, ExtensionUpdateCandidate,
    StoreInstallTarget,
};

#[cfg(target_os = "macos")]
pub use mac::{
    cached_menu_extensions, clear_extension_diagnostics_native,
    collect_extension_context_menu_groups_on_main, confirm_remove_web_extension_native,
    create_tab_webview_configuration_native,
    get_extension_diagnostics_native, get_web_extension_runtime_status_native,
    init_web_extension_host, is_web_extension_supported_native, list_extension_commands_native,
    list_menu_extensions_native,
    notify_tab_activated_native, notify_tab_closed_native, notify_tab_opened_native,
    notify_tab_properties_changed_native, notify_tab_webview_detached_native,
    notify_window_closed_native, notify_window_focus_native,
    notify_window_opened_native, open_extension_options_native, open_extension_popup_native,
    pick_web_extension_source_native, refresh_menu_extensions_native,
    set_extension_command_shortcut_native, sync_web_extensions_native,
    unload_extension_context_native, ExtensionContextMenuGroup,
};

#[cfg(not(target_os = "macos"))]
pub use stub::{
    cached_menu_extensions, clear_extension_diagnostics_native,
    confirm_remove_web_extension_native, get_extension_diagnostics_native,
    get_web_extension_runtime_status_native, init_web_extension_host,
    is_web_extension_supported_native, list_extension_commands_native,
    list_menu_extensions_native, notify_tab_activated_native,
    notify_tab_closed_native, notify_tab_opened_native, notify_tab_properties_changed_native,
    notify_window_closed_native, notify_window_focus_native, notify_window_opened_native,
    open_extension_options_native, open_extension_popup_native, pick_web_extension_source_native,
    refresh_menu_extensions_native, set_extension_command_shortcut_native,
    sync_web_extensions_native, unload_extension_context_native,
};

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuExtensionItem {
    pub id: String,
    pub name: String,
    pub badge_text: String,
    pub badge_bg_color: Option<String>,
    pub badge_text_color: Option<String>,
    pub enabled: bool,
    pub has_popup: bool,
    pub has_options_page: bool,
    pub pinned: bool,
    pub allowed_in_private: bool,
    pub icon_data_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionCommandInfo {
    pub identifier: String,
    pub description: String,
    pub shortcut: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionDiagnosticEntry {
    pub timestamp_ms: u64,
    pub level: String,
    pub source: String,
    pub message: String,
}

/// Bitmask mirroring `WKWebExtensionTabChangedProperties` (macOS 15.4+).
#[allow(dead_code)]
pub mod tab_props {
    pub const NONE: usize = 0;
    pub const LOADING: usize = 1 << 1;
    pub const MUTED: usize = 1 << 2;
    pub const PINNED: usize = 1 << 3;
    pub const PLAYING_AUDIO: usize = 1 << 4;
    pub const READER_MODE: usize = 1 << 5;
    pub const SIZE: usize = 1 << 6;
    pub const TITLE: usize = 1 << 7;
    pub const URL: usize = 1 << 8;
    pub const ZOOM_FACTOR: usize = 1 << 9;
}

