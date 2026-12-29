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
    SplitWithActive,
    NewSplitTab,
    RemoveFromSplit,
    UnsplitAll,
    SwapSplitLeft,
    SwapSplitRight,
    EqualizeSplitWidths,
    SplitSelectedTabs,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct TabSplitMenuInfo {
    pub in_split: bool,
    pub split_count: usize,
    pub can_add_to_active_split: bool,
    pub can_split_with_new: bool,
    pub can_move_left: bool,
    pub can_move_right: bool,
    pub can_equalize: bool,
    pub can_split_selected: bool,
    pub is_active: bool,
}

#[derive(Debug, Clone)]
pub struct SplitDividerSpec {
    pub divider_index: usize,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub pane_count: usize,
    pub can_add_pane: bool,
    pub can_equalize: bool,
}

#[derive(Debug, Clone)]
pub enum SplitDividerEvent {
    Drag {
        win_id: String,
        divider_index: usize,
        window_x: f64,
    },
    EndDrag {
        win_id: String,
    },
    Reset {
        win_id: String,
        divider_index: usize,
    },
    SwapAdjacent {
        win_id: String,
        divider_index: usize,
    },
    NewSplitTab {
        win_id: String,
    },
    RemovePane {
        win_id: String,
        pane_index: usize,
    },
    UnsplitAll {
        win_id: String,
    },
    ClosePane {
        win_id: String,
        pane_index: usize,
    },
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
    OpenLinkInSplitView,
    OpenLinkInNewWindow,
    OpenLinkInPrivateWindow,
    CopyLinkAddress,
    CopyCleanLink,
    ShareLink,
    SharePage,
    OpenImageInNewTab,
    CopyImageAddress,
    SearchSelection,
    ToggleBookmark,
    ToggleReaderMode,
    CopyPageUrl,
    CopyCleanPageUrl,
    TranslatePage,
    TranslateSelection,
    FindInPage,
    PrintPage,
    ViewPageSource,
    TogglePictureInPicture,
    CaptureFullPage,
    CaptureSelection,
    SwapSplitLeft,
    SwapSplitRight,
    EqualizeSplitWidths,
    NewSplitTab,
    RemoveFromSplit,
    UnsplitAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildWebviewResizeMode {
    TopBar,
    ContentFill,
    Manual,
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
    pub in_split: bool,
    pub split_count: usize,
    pub can_move_split_left: bool,
    pub can_move_split_right: bool,
    pub can_equalize_split: bool,
    pub can_add_split_tab: bool,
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
    pub web_pid_api_available: bool,
    pub gpu_pid_api_available: bool,
    pub network_pid_api_available: bool,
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
    pub on_call: bool,
    pub uploading: bool,
    pub unsaved_form: bool,
}

#[derive(Debug, Clone)]
pub struct SitePermissionPromptRequest {
    pub request_id: String,
    pub tab_id: Option<String>,
    pub origin: String,
    pub host: String,
    pub permission_key: String,
    pub permission_label: String,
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

#[derive(Debug, Clone)]
pub struct BookmarkFolderMenuItem {
    pub title: String,
    pub url: String,
    pub folder: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BookmarkFolderMenuAction {
    OpenUrl { url: String, new_tab: bool },
    OpenAllInFolder(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BookmarkPickerAction {
    SaveToFolder(String),
    RemoveBookmark,
    ManageBookmarks,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdfZoomMode {
    FitWidth,
    FitPage,
    Actual,
    Custom,
}

#[derive(Debug, Clone)]
pub enum PdfViewEvent {
    StateChanged {
        win_id: String,
        tab_id: String,
        page: usize,
        page_count: usize,
        zoom: f64,
        zoom_mode: String,
    },
    DocumentMutated {
        win_id: String,
        tab_id: String,
        output_path: std::path::PathBuf,
    },
    Shortcut {
        win_id: String,
        action: String,
    },
}


#[cfg(target_os = "macos")]
mod mac;
#[cfg(not(target_os = "macos"))]
mod stub;

#[cfg(target_os = "macos")]
pub use mac::{
    activate_app_native, add_pdf_note_native, animate_webview_border_alpha_native,
    animate_webview_card_appearance, animate_webview_frame_native, animate_webview_layer,
    apply_pip_and_fullscreen_to_config_on_main, apply_webview_browser_settings,
    attach_cached_content_blocker_on_main, authenticate_local_user_native,
    bring_webview_to_front, capture_webview_screenshot_native,
    capture_webview_viewport_slice_native, cleanup_native_pdf_view, cleanup_ns_window_fullscreen_state,
    cleanup_split_dividers_native, cleanup_webview_native, clear_service_worker_registrations_native,
    clear_browsing_data_native, clear_tab_pdf_mime_native, clear_website_data_native,
    collect_webview_pids_native, configure_child_webview_autoresizing, configure_macos_traffic_lights,
    configure_macos_window_chrome_and_fullscreen,
    configure_tab_webview_native, confirm_close_tabs_native, copy_secret_to_clipboard_native,
    copy_text_to_clipboard_native, count_cookies_for_host_native,
    current_mouse_screen_pos_and_buttons_native, current_mouse_screen_pos_and_buttons_on_main,
    decode_png_rgba_native, default_safari_ua, detect_system_dark_mode_native,
    detected_safari_version,
    escape_back_trap_webview_native, exit_pip_for_tab_native, find_in_pdf_webview_native,
    clear_all_session_permissions, clear_session_permission, clear_session_permissions_for_origin,
    ensure_os_permission_native, is_session_permission_allowed, mark_session_permission_allowed,
    show_site_notification_native,
    get_cookie_header_for_url_native, get_default_browser_status_native,
    go_back_webview_native, go_forward_webview_native, hard_reload_webview_native,
    hide_native_pdf_view, highlight_pdf_text_native, inspect_pdf_file_native,
    inspect_webview_certificate_native, install_webview_drag_drop_hook, install_webview_ui_delegate,
    is_cursor_inside_webview_native, is_ns_window_fullscreen,
    is_ns_window_fullscreen_transitioning, is_passwords_auth_unlocked_native,
    is_tab_pdf_mime_native,
    is_webview_in_pip_native_sync, is_webview_non_persistent_native,
    is_webview_playing_media_native_sync,
    keep_webview_awake_for_media_native, keychain_delete_credential_native,
    keychain_find_credentials_native, keychain_get_credential_password_native,
    keychain_list_all_credentials_native, keychain_list_credentials_for_host_native,
    keychain_save_credential_native,
    list_direct_child_pids_native, list_website_data_domains_native, load_file_url_native,
    lock_passwords_auth_native,
    mark_tab_intentionally_terminated_native, native_pdf_find, native_pdf_find_step,
    native_pdf_get_state, native_pdf_go_to_page, native_pdf_highlight_selection, native_pdf_print,
    native_pdf_set_draw_mode, native_pdf_set_editing_mode, native_pdf_set_zoom,
    native_pdf_step_zoom, nettop_monitor_pid_native,
    open_web_inspector_native,
    pause_webview_media_if_not_pip_native, pause_webview_media_native,
    pick_download_folder_native, pick_export_bookmarks_html_native, pick_export_csv_native,
    pick_home_background_image_native, pick_import_bookmarks_html_native, pick_import_csv_native,
    pick_save_path_native, prewarm_webkit_networking_native, prompt_site_permission_native,
    read_pdf_webview_current_page_native, read_webview_progress_native,
    register_app_hide_observers,
    register_context_menu_action_handler,
    register_context_menu_download_handler, register_context_menu_info_provider,
    register_file_drop_callback, start_file_drag_native,
    register_http_download_callback, register_nav_history_state_callback,
    register_navigation_idle_callback, register_pdf_mime_changed_callback,
    register_pdf_view_callback, register_shift_escape_monitor, register_site_permission_callbacks,
    register_site_permission_prompt_callback,
    register_split_divider_callback, register_system_theme_observer,
    release_prewarm_webkit_webview_native, reload_webview_native, remove_pdf_highlights_native,
    render_file_thumbnail_data_url_native, render_pdf_thumbnails_native,
    reposition_macos_traffic_lights, request_set_default_browser_native,
    reset_shared_private_website_data_store_native, rotate_pdf_pages_native,
    safari_application_name_for_ua,
    sample_process_network_native, sample_process_rusage_native, sample_tab_page_metrics_native,
    scroll_pdf_webview_to_page_native, search_pdf_text_native,
    send_webview_to_back, set_autoplay_policy_native, set_https_only_mode_native,
    set_macos_traffic_lights_hidden,
    set_media_capture_permissions, set_site_permission_defaults,
    set_strip_tracking_params_native,
    set_webview_border_alpha,
    set_webview_page_zoom_native, set_window_appearance_native, shared_ephemeral_website_data_store_on_main,
    shared_private_website_data_store_on_main,
    show_back_forward_menu_native, show_bookmark_folder_menu_native,
    show_bookmark_folder_picker_native, show_closed_tabs_menu_native, show_pdf_zoom_menu_native,
    show_share_sheet_native,
    show_tab_context_menu_native,
    show_webview_certificate_panel_native,
    stitch_vertical_png_tiles_native, stop_loading_webview_native,
    stop_process_network_monitor_native,
    style_webview_card, sync_content_blocker_lists_native, sync_content_blocker_native, sync_native_pdf_view,
    sync_split_dividers_native, sync_webview_nav_state_native,
    system_hardware_info_native, terminate_process_pid_native,
    toggle_picture_in_picture_native, trash_file_native, window_mouse_logical_pos_native,
    zoom_mode_from_str, zoom_mode_to_str,
    PdfDocumentSummary, PdfOutlineNode, PdfSearchMatch,
};

#[cfg(not(target_os = "macos"))]
pub use stub::*;
