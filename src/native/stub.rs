use super::{
    ChildWebviewResizeMode, ContextDownloadKind, ContextMenuAction, ContextMenuPageInfo,
    DefaultBrowserStatus, FullscreenEventKind, ProcessNetworkSnapshot, ProcessRusageSample,
    SavedCredential, SavedCredentialSummary, SiteCertificateInfo, TabContextMenuAction,
    TabPageMetrics, WebviewPidSnapshot,
};


pub fn system_hardware_info_native() -> (u64, u32) {
    let cpus = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(4);
    (16 * 1024 * 1024 * 1024, cpus)
}

pub fn sample_process_rusage_native(_pid: i32) -> Option<ProcessRusageSample> {
    None
}

pub fn sample_process_network_native(_pids: &[i32]) -> ProcessNetworkSnapshot {
    ProcessNetworkSnapshot::default()
}

pub fn nettop_monitor_pid_native() -> Option<i32> {
    None
}

pub fn stop_process_network_monitor_native() {}

pub fn list_direct_child_pids_native(_ppid: i32) -> Vec<i32> {
    Vec::new()
}

pub fn collect_webview_pids_native(
    _app: &tauri::AppHandle,
    _labels: Vec<String>,
    _include_private_store: bool,
    _include_ephemeral_store: bool,
) -> tokio::sync::oneshot::Receiver<WebviewPidSnapshot> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(WebviewPidSnapshot::default());
    rx
}

pub fn sample_tab_page_metrics_native(
    _webview: &tauri::Webview,
) -> tokio::sync::oneshot::Receiver<TabPageMetrics> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(TabPageMetrics::default());
    rx
}

pub fn set_macos_traffic_lights_hidden(_ns_window_ptr: *mut std::ffi::c_void, _hidden: bool) {}

pub fn reposition_macos_traffic_lights(
    _ns_window_ptr: *mut std::ffi::c_void,
    _x_inset: f64,
    _bar_height: f64,
) {
}

pub fn configure_macos_traffic_lights(
    _ns_window_ptr: *mut std::ffi::c_void,
    _x_inset: f64,
    _bar_height: f64,
) {
}

pub fn configure_macos_window_chrome_and_fullscreen<F>(
    _ns_window_ptr: *mut std::ffi::c_void,
    _x_inset: f64,
    _bar_height: f64,
    _on_fullscreen: F,
) where
    F: Fn(FullscreenEventKind) + Send + Sync + 'static,
{
}

pub fn is_ns_window_fullscreen_transitioning(_ns_window_ptr: *mut std::ffi::c_void) -> bool {
    false
}

pub fn is_ns_window_fullscreen(_ns_window_ptr: *mut std::ffi::c_void) -> bool {
    false
}

pub fn cleanup_ns_window_fullscreen_state(_ns_window_ptr: *mut std::ffi::c_void) {}

pub fn configure_child_webview_autoresizing(
    _webview: &tauri::Webview,
    _mode: ChildWebviewResizeMode,
) {
}

pub fn animate_webview_card_appearance(
    _webview: &tauri::Webview,
    _corner_radius: f64,
    _border_alpha: f64,
    _duration: f64,
) {
}

pub fn pause_webview_media_if_not_pip_native(_webview: &tauri::Webview) {}

pub fn toggle_picture_in_picture_native(_webview: &tauri::Webview) {}

pub fn enter_pip_for_tab_native(_webview: &tauri::Webview) {}

pub fn exit_pip_for_tab_native(_webview: &tauri::Webview, _keep_playing: bool) {}

pub fn is_webview_in_pip_native_sync(_webview: &tauri::Webview) -> bool {
    false
}

pub fn is_webview_fullscreen_native_sync(_webview: &tauri::Webview) -> bool {
    false
}

pub fn is_ns_window_on_active_space(_ns_window_ptr: *mut std::ffi::c_void) -> bool {
    true
}

pub fn register_active_space_change_observer<F: Fn() + Send + Sync + 'static>(
    _on_space_change: F,
) {
}

pub fn register_shift_escape_monitor<F: Fn() -> bool + Send + Sync + 'static>(
    _on_shift_esc: F,
) {
}

pub fn keep_webview_awake_for_media_native(_webview: &tauri::Webview) {}

pub fn send_webview_to_back(_webview: &tauri::Webview) {}

pub fn cleanup_webview_native(_webview: &tauri::Webview) {}

pub fn prewarm_webkit_networking_native() {}

pub fn release_prewarm_webkit_webview_native() {}

pub fn configure_tab_webview_native(
    _webview: &tauri::Webview,
    _page_zoom: f64,
    _allow_pip_and_fullscreen: bool,
    _suspend_hidden: bool,
    _allow_back_forward_swipe: bool,
    _corner_radius: f64,
    _border_alpha: f64,
    _initial_url: Option<String>,
) {
}

pub fn apply_webview_browser_settings(
    _webview: &tauri::Webview,
    _page_zoom: f64,
    _allow_pip_and_fullscreen: bool,
    _suspend_hidden: bool,
    _allow_back_forward_swipe: bool,
) {
}

pub fn set_media_capture_permissions(_camera_ask: bool, _mic_ask: bool) {}

pub fn register_http_download_callback<F>(_cb: F)
where
    F: Fn(&str, &str, Option<String>, Option<String>, bool) + Send + Sync + 'static,
{
}

pub fn register_navigation_idle_callback<F>(_cb: F)
where
    F: Fn(&str) + Send + Sync + 'static,
{
}

pub fn register_nav_history_state_callback<F>(_cb: F)
where
    F: Fn(&str, bool, bool) + Send + Sync + 'static,
{
}

pub fn sync_webview_nav_state_native(_webview: &tauri::Webview) {}

pub fn show_closed_tabs_menu_native(
    _webview: &tauri::Webview,
    _entries: Vec<super::ClosedTabMenuEntry>,
) -> tokio::sync::oneshot::Receiver<Option<super::ClosedTabMenuAction>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(None);
    rx
}

pub fn register_site_permission_callbacks<L, S>(_lookup: L, _save: S)
where
    L: Fn(&str, &str) -> Option<String> + Send + Sync + 'static,
    S: Fn(&str, &str, &str) + Send + Sync + 'static,
{
}

pub fn stop_loading_webview_native(_webview: &tauri::Webview) {}

pub fn go_back_webview_native(webview: &tauri::Webview) {
    let _ = webview.eval("window.history.back();");
}

pub fn escape_back_trap_webview_native(
    webview: &tauri::Webview,
    _trapped_url: String,
    _via_url: Option<String>,
) {
    let _ = webview.eval("window.history.go(-2);");
}

pub fn show_back_forward_menu_native(_webview: &tauri::Webview, _is_back: bool) {}

pub fn go_forward_webview_native(webview: &tauri::Webview) {
    let _ = webview.eval("window.history.forward();");
}

pub fn reload_webview_native(webview: &tauri::Webview, _fallback_url: Option<String>) {
    let _ = webview.reload();
}

pub fn read_webview_progress_native(
    _webview: &tauri::Webview,
) -> tokio::sync::oneshot::Receiver<(bool, f64)> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send((false, 0.0));
    rx
}

pub fn is_webview_non_persistent_native(
    _webview: &tauri::Webview,
) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(false);
    rx
}

pub fn prompt_site_permission_native(
    _app: &tauri::AppHandle,
    _origin: String,
    _permission: String,
) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(false);
    rx
}

pub fn get_default_browser_status_native() -> DefaultBrowserStatus {
    DefaultBrowserStatus {
        is_default: false,
        is_bundled_app: false,
        current_default_name: None,
    }
}

pub fn request_set_default_browser_native(
    _app: &tauri::AppHandle,
) -> tokio::sync::oneshot::Receiver<Result<(), String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(Err("Default browser setting is only available on macOS.".to_string()));
    rx
}

pub fn list_website_data_domains_native(
    _app: &tauri::AppHandle,
) -> tokio::sync::oneshot::Receiver<Vec<String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(Vec::new());
    rx
}

pub fn detected_safari_version() -> &'static str {
    "18.6"
}

pub fn safari_application_name_for_ua() -> &'static str {
    "Version/18.6 Safari/605.1.15"
}

pub fn default_safari_ua() -> &'static str {
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.6 Safari/605.1.15"
}

pub fn clear_service_worker_registrations_native(_app: &tauri::AppHandle) {}

pub fn clear_website_data_native(
    _app: &tauri::AppHandle,
    _domains: Option<Vec<String>>,
    _cache_only: bool,
) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(true);
    rx
}

pub fn install_webview_ui_delegate(_webview: &tauri::Webview) {}

pub fn pause_webview_media_native(_webview: &tauri::Webview) {}

pub fn register_app_hide_observers<F: Fn() + Send + Sync + 'static>(_on_hide: F) {}

pub fn animate_webview_layer(
    _webview: &tauri::Webview,
    _from_dx: f64,
    _from_opacity: f64,
    _duration: f64,
) {
}

pub fn style_webview_card(_webview: &tauri::Webview, _corner_radius: f64, _border_alpha: f64) {}

pub fn set_webview_border_alpha(_webview: &tauri::Webview, _border_alpha: f64) {}

pub fn bring_webview_to_front(_webview: &tauri::Webview) {}

pub fn is_cursor_inside_webview_native(
    _webview: &tauri::Webview,
    _pad_top: f64,
    _pad_side: f64,
    _pad_bottom: f64,
) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(false);
    rx
}

pub fn pick_home_background_image_native(
    _app: &tauri::AppHandle,
) -> tokio::sync::oneshot::Receiver<Option<std::path::PathBuf>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(None);
    rx
}

pub fn pick_download_folder_native(
    _app: &tauri::AppHandle,
    _initial_dir: Option<std::path::PathBuf>,
) -> tokio::sync::oneshot::Receiver<Option<String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(None);
    rx
}

pub fn pick_save_path_native(
    _app: &tauri::AppHandle,
    _initial_dir: Option<std::path::PathBuf>,
    _suggested_name: String,
) -> tokio::sync::oneshot::Receiver<Option<std::path::PathBuf>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(None);
    rx
}

pub fn register_context_menu_download_handler<
    F: Fn(ContextDownloadKind, Option<String>, Option<String>) + Send + Sync + 'static,
>(
    _cb: F,
) {
}

pub fn register_context_menu_action_handler<
    F: Fn(ContextMenuAction, Option<String>, Option<String>) + Send + Sync + 'static,
>(
    _cb: F,
) {
}

pub fn register_context_menu_info_provider<
    F: Fn(Option<String>, Option<String>) -> ContextMenuPageInfo + Send + Sync + 'static,
>(
    _cb: F,
) {
}

pub fn copy_text_to_clipboard_native(_text: &str) {}

pub fn activate_app_native(_app: &tauri::AppHandle) {}

pub fn reset_shared_private_website_data_store_native(_app: &tauri::AppHandle) {}

pub fn current_mouse_screen_pos_and_buttons_on_main() -> Option<(f64, f64, usize)> {
    None
}

pub fn current_mouse_screen_pos_and_buttons_native(
    _app: &tauri::AppHandle,
) -> tokio::sync::oneshot::Receiver<Option<(f64, f64, usize)>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(None);
    rx
}

pub fn get_cookie_header_for_url_native(
    _app: &tauri::AppHandle,
    _url: url::Url,
    _is_private: bool,
    _keep_signed_in: bool,
) -> tokio::sync::oneshot::Receiver<Option<String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(None);
    rx
}

pub fn trash_file_native(path: &std::path::Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    std::fs::remove_file(path).map_err(|e| e.to_string())
}

pub fn set_webview_page_zoom_native(_webview: &tauri::Webview, _page_zoom: f64) {}

pub fn open_web_inspector_native(_webview: &tauri::Webview) {}

pub fn show_tab_context_menu_native(
    _webview: &tauri::Webview,
    _is_pinned: bool,
    _is_muted: bool,
    _is_web: bool,
    _can_sleep: bool,
    _can_close_others: bool,
    _can_close_right: bool,
    _selected_count: usize,
) -> tokio::sync::oneshot::Receiver<Option<TabContextMenuAction>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(None);
    rx
}

pub fn attach_cached_content_blocker_on_main() {}

pub fn detect_system_dark_mode_native() -> bool {
    false
}

pub fn set_window_appearance_native(_ns_window_ptr: *mut std::ffi::c_void, _mode: &str) {}

pub fn register_system_theme_observer<F: Fn() + Send + Sync + 'static>(_on_change: F) {}

pub fn hard_reload_webview_native(_webview: &tauri::Webview, _fallback_url: Option<String>) {}

pub fn sync_content_blocker_native(
    _app: &tauri::AppHandle,
    _enabled: bool,
    _allowlist: Vec<String>,
    _webview_labels: Vec<String>,
) {
}

pub fn set_https_only_mode_native(_enabled: bool) {}

pub fn keychain_list_all_credentials_native() -> Vec<SavedCredentialSummary> {
    Vec::new()
}

pub fn keychain_get_credential_password_native(_host: &str, _username: &str) -> Option<String> {
    None
}

pub fn pick_import_bookmarks_html_native(
    _app: &tauri::AppHandle,
) -> tokio::sync::oneshot::Receiver<Option<std::path::PathBuf>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(None);
    rx
}

pub fn pick_export_bookmarks_html_native(
    _app: &tauri::AppHandle,
) -> tokio::sync::oneshot::Receiver<Option<std::path::PathBuf>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(None);
    rx
}

pub fn capture_webview_screenshot_native(
    _webview: &tauri::Webview,
    _rect: Option<(f64, f64, f64, f64)>,
) -> tokio::sync::oneshot::Receiver<Result<Vec<u8>, String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(Err("Screenshots are only available on macOS.".to_string()));
    rx
}

pub fn capture_webview_viewport_slice_native(
    _webview: &tauri::Webview,
    _top_ratio: f64,
    _height_ratio: f64,
) -> tokio::sync::oneshot::Receiver<Result<Vec<u8>, String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(Err("Screenshots are only available on macOS.".to_string()));
    rx
}

pub fn stitch_vertical_png_tiles_native(_tiles: Vec<Vec<u8>>) -> Result<Vec<u8>, String> {
    Err("Screenshots are only available on macOS.".to_string())
}

pub fn decode_png_rgba_native(_png_bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    None
}

pub fn inspect_webview_certificate_native(
    _webview: &tauri::Webview,
) -> tokio::sync::oneshot::Receiver<SiteCertificateInfo> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(SiteCertificateInfo::default());
    rx
}

pub fn show_webview_certificate_panel_native(
    _webview: &tauri::Webview,
) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(false);
    rx
}

pub fn count_cookies_for_host_native(
    _app: &tauri::AppHandle,
    _host: String,
    _is_private: bool,
    _keep_signed_in: bool,
) -> tokio::sync::oneshot::Receiver<usize> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let _ = tx.send(0);
    rx
}

pub fn keychain_find_credentials_native(_host: &str) -> Vec<SavedCredential> {
    Vec::new()
}

pub fn keychain_list_credentials_for_host_native(_host: &str) -> Vec<SavedCredentialSummary> {
    Vec::new()
}

pub fn keychain_save_credential_native(
    _host: &str,
    _username: &str,
    _password: &str,
    _is_https: bool,
) -> Result<(), String> {
    Err("Keychain integration is only available on macOS.".to_string())
}

pub fn keychain_delete_credential_native(_host: &str, _username: &str) -> Result<bool, String> {
    Ok(false)
}

pub fn register_file_drop_callback<F>(_cb: F)
where
    F: Fn(Option<String>, Vec<std::path::PathBuf>) + Send + Sync + 'static,
{
}

pub fn install_webview_drag_drop_hook(_webview: &tauri::Webview) {}

pub fn load_file_url_native(_webview: &tauri::Webview, _path: &std::path::Path) {}
