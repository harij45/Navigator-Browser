#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabContextMenuAction {
    TogglePin,
    Duplicate,
    Reload,
    ToggleMute,
    PutToSleep,
    Close,
    CloseOthers,
    CloseToRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextDownloadKind {
    Image,
    Link,
    Media,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextMenuAction {
    Back,
    Forward,
    Reload,
    OpenLinkInNewTab,
    OpenLinkInNewWindow,
    OpenLinkInPrivateWindow,
    CopyLinkAddress,
    OpenImageInNewTab,
    CopyImageAddress,
    SearchSelection,
    ToggleBookmark,
    ToggleReaderMode,
    CopyPageUrl,
    TranslatePage,
    TranslateSelection,
    FindInPage,
    PrintPage,
    ViewPageSource,
    TogglePictureInPicture,
    CaptureFullPage,
    CaptureSelection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildWebviewResizeMode {
    TopBar,
    ContentFill,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FullscreenEventKind {
    WillEnter,
    DidEnter,
    WillExit,
    DidExit,
}

#[derive(Debug, Clone, Default)]
pub struct ContextMenuPageInfo {
    pub is_bookmarked: bool,
    pub is_reader_mode: bool,
    pub search_engine_name: String,
    pub link_url: Option<String>,
    pub image_url: Option<String>,
    pub selected_text: Option<String>,
    pub is_editable: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ProcessRusageSample {
    pub pid: i32,
    pub phys_footprint_bytes: u64,
    pub resident_bytes: u64,
    pub cpu_time_ns: u64,
    pub disk_read_bytes: u64,
    pub disk_write_bytes: u64,
}

#[derive(Debug, Clone, Default)]
pub struct WebviewPidSnapshot {
    pub webview_pids: std::collections::HashMap<String, i32>,
    pub network_pids: Vec<i32>,
    pub gpu_pids: Vec<i32>,
}

#[derive(Debug, Clone, Default)]
pub struct ProcessNetworkSample {
    pub pid: i32,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub rx_rate_bps: f64,
    pub tx_rate_bps: f64,
}

#[derive(Debug, Clone, Default)]
pub struct ProcessNetworkSnapshot {
    pub samples: std::collections::HashMap<i32, ProcessNetworkSample>,
    pub frame_seq: u64,
    pub frame_elapsed_secs: f64,
    pub ready: bool,
}

#[derive(Debug, Clone, Default)]
pub struct TabPageMetrics {
    pub network_bytes: u64,
    pub request_count: u32,
    pub dom_nodes: u32,
    pub doc_id: String,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultBrowserStatus {
    pub is_default: bool,
    pub is_bundled_app: bool,
    pub current_default_name: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebExtensionRuntimeStatus {
    pub supported: bool,
    pub macos_version: String,
    pub min_required_version: String,
    pub target_min_version: String,
    pub loaded_ids: Vec<String>,
    pub load_errors: std::collections::HashMap<String, String>,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteCertificateInfo {
    pub has_certificate: bool,
    pub subject: Option<String>,
    pub issuer: Option<String>,
    pub chain_count: usize,
    pub is_secure: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedCredentialSummary {
    pub host: String,
    pub username: String,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedCredential {
    pub host: String,
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone)]
pub struct ClosedTabMenuEntry {
    pub title: String,
    pub url: String,
    pub closed_index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClosedTabMenuAction {
    ReopenLast,
    Reopen(usize),
    ClearAll,
}


#[cfg(target_os = "macos")]
mod mac;
#[cfg(not(target_os = "macos"))]
mod stub;

#[cfg(target_os = "macos")]
pub use mac::{
    activate_app_native, animate_webview_card_appearance, animate_webview_layer,
    apply_pip_and_fullscreen_to_config_on_main, apply_webview_browser_settings,
    attach_cached_content_blocker_on_main,
    bring_webview_to_front, capture_webview_screenshot_native,
    capture_webview_viewport_slice_native, cleanup_ns_window_fullscreen_state,
    cleanup_webview_native, clear_service_worker_registrations_native, clear_website_data_native,
    collect_webview_pids_native, configure_child_webview_autoresizing, configure_macos_traffic_lights,
    configure_macos_window_chrome_and_fullscreen,
    configure_tab_webview_native, copy_text_to_clipboard_native, count_cookies_for_host_native,
    current_mouse_screen_pos_and_buttons_native, current_mouse_screen_pos_and_buttons_on_main,
    decode_png_rgba_native, default_safari_ua, detect_system_dark_mode_native,
    detected_safari_version,
    enter_pip_for_tab_native, escape_back_trap_webview_native, exit_pip_for_tab_native,
    get_cookie_header_for_url_native, get_default_browser_status_native,
    go_back_webview_native, go_forward_webview_native, hard_reload_webview_native,
    inspect_webview_certificate_native, install_webview_drag_drop_hook, install_webview_ui_delegate,
    is_cursor_inside_webview_native, is_ns_window_fullscreen,
    is_ns_window_fullscreen_transitioning, is_ns_window_on_active_space,
    is_webview_fullscreen_native_sync, is_webview_in_pip_native_sync, is_webview_non_persistent_native,
    keep_webview_awake_for_media_native, keychain_delete_credential_native,
    keychain_find_credentials_native, keychain_get_credential_password_native,
    keychain_list_all_credentials_native, keychain_list_credentials_for_host_native,
    keychain_save_credential_native,
    list_direct_child_pids_native, list_website_data_domains_native, load_file_url_native,
    nettop_monitor_pid_native,
    open_web_inspector_native,
    pause_webview_media_if_not_pip_native, pause_webview_media_native,
    pick_download_folder_native, pick_export_bookmarks_html_native,
    pick_home_background_image_native, pick_import_bookmarks_html_native,
    pick_save_path_native, prewarm_webkit_networking_native, prompt_site_permission_native,
    read_webview_progress_native,
    register_active_space_change_observer, register_app_hide_observers,
    register_context_menu_action_handler,
    register_context_menu_download_handler, register_context_menu_info_provider,
    register_file_drop_callback,
    register_http_download_callback, register_nav_history_state_callback,
    register_navigation_idle_callback,
    register_shift_escape_monitor, register_site_permission_callbacks,
    register_system_theme_observer,
    release_prewarm_webkit_webview_native, reload_webview_native,
    reposition_macos_traffic_lights, request_set_default_browser_native,
    reset_shared_private_website_data_store_native, safari_application_name_for_ua,
    sample_process_network_native, sample_process_rusage_native, sample_tab_page_metrics_native,
    send_webview_to_back, set_https_only_mode_native, set_macos_traffic_lights_hidden,
    set_media_capture_permissions,
    set_webview_border_alpha,
    set_webview_page_zoom_native, set_window_appearance_native, shared_ephemeral_website_data_store_on_main,
    shared_private_website_data_store_on_main,
    show_back_forward_menu_native, show_closed_tabs_menu_native, show_tab_context_menu_native,
    show_webview_certificate_panel_native,
    stitch_vertical_png_tiles_native, stop_loading_webview_native,
    stop_process_network_monitor_native,
    style_webview_card, sync_content_blocker_native, sync_webview_nav_state_native,
    system_hardware_info_native,
    toggle_picture_in_picture_native, trash_file_native,
};

#[cfg(not(target_os = "macos"))]
pub use stub::*;
