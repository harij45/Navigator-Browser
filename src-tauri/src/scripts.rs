use crate::settings::PermissionSettings;
use std::sync::OnceLock;

const CONTEXT_MENU_HELPERS_JS: &str = include_str!("tab_scripts/context_menu_helpers.js");
const FIND_IN_PAGE_HELPERS_JS: &str = include_str!("tab_scripts/find_in_page.js");
const LINK_PREVIEW_HELPERS_JS: &str = include_str!("tab_scripts/link_preview.js");
const MEDIA_PIP_HELPERS_JS: &str = include_str!("tab_scripts/media_pip.js");
const MEDIA_REMUX_HELPERS_JS: &str = include_str!("tab_scripts/media_remux_helpers.js");
const NAVIGATION_HELPERS_JS: &str = include_str!("tab_scripts/navigation.js");
const PASSWORD_MANAGER_HELPERS_JS: &str = include_str!("tab_scripts/password_manager.js");
const PERMISSION_HELPERS_JS: &str = include_str!("tab_scripts/permissions.js");
const READER_MODE_JS: &str = include_str!("tab_scripts/reader_mode.js");
const STORE_EXT_HELPER_JS: &str = include_str!("tab_scripts/store_ext_helper.js");
const TAB_INIT_TEMPLATE: &str = include_str!("tab_scripts/tab_init.js");
const TELEMETRY_HELPERS_JS: &str = include_str!("tab_scripts/telemetry.js");

/// Safely strips full-line `//` comments and leading/trailing horizontal whitespace
/// without modifying strings, URLs, regexes, or template literals.
fn compact_js_lines(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    for line in src.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            continue;
        }
        out.push_str(trimmed);
        out.push('\n');
    }
    out
}

fn cached_tab_init_base() -> &'static str {
    static BASE: OnceLock<String> = OnceLock::new();
    BASE.get_or_init(|| {
        let combined = TAB_INIT_TEMPLATE
            .replace("__TELEMETRY_HELPERS__", TELEMETRY_HELPERS_JS)
            .replace("__PERMISSION_HELPERS__", PERMISSION_HELPERS_JS)
            .replace("__CONTEXT_MENU_HELPERS__", CONTEXT_MENU_HELPERS_JS)
            .replace("__MEDIA_REMUX_HELPERS__", MEDIA_REMUX_HELPERS_JS)
            .replace("__FIND_IN_PAGE_HELPERS__", FIND_IN_PAGE_HELPERS_JS)
            .replace("__NAVIGATION_HELPERS__", NAVIGATION_HELPERS_JS)
            .replace("__MEDIA_PIP_HELPERS__", MEDIA_PIP_HELPERS_JS)
            .replace("__PASSWORD_MANAGER_HELPERS__", PASSWORD_MANAGER_HELPERS_JS)
            .replace("__LINK_PREVIEW_HELPERS__", LINK_PREVIEW_HELPERS_JS);
        compact_js_lines(&combined)
    })
}

pub fn reader_mode_script() -> &'static str {
    static SCRIPT: OnceLock<String> = OnceLock::new();
    SCRIPT.get_or_init(|| compact_js_lines(READER_MODE_JS))
}

pub fn store_ext_helper_script() -> &'static str {
    static SCRIPT: OnceLock<String> = OnceLock::new();
    SCRIPT.get_or_init(|| compact_js_lines(STORE_EXT_HELPER_JS))
}

pub fn build_tab_init_script(
    bridge_token: &str,
    perms: &PermissionSettings,
    media_remux_available: bool,
) -> String {
    let token_json = serde_json::to_string(bridge_token).unwrap_or_else(|_| "\"\"".to_string());
    let deny_cam = perms.camera != "ask";
    let deny_mic = perms.microphone != "ask";
    let deny_geo = perms.location != "ask";
    let deny_notif = perms.notifications != "ask";

    cached_tab_init_base()
        .replace("__TOKEN_JSON__", &token_json)
        .replace("__DENY_CAMERA__", if deny_cam { "true" } else { "false" })
        .replace("__DENY_MICROPHONE__", if deny_mic { "true" } else { "false" })
        .replace("__DENY_LOCATION__", if deny_geo { "true" } else { "false" })
        .replace("__DENY_NOTIFICATIONS__", if deny_notif { "true" } else { "false" })
        .replace(
            "__MEDIA_REMUX_AVAILABLE__",
            if media_remux_available { "true" } else { "false" },
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_tab_script_includes_core_browser_features() {
        let tab_script = build_tab_init_script("tok-456", &PermissionSettings::default(), true);
        assert!(tab_script.contains("tok-456"));
        assert!(tab_script.contains("__wb_tab_dispatch"));
        assert!(tab_script.contains("tab_bridge_request"));
        assert!(tab_script.contains("OPEN_LINK_IN_TAB"));
        assert!(tab_script.contains("CYCLE_TAB"));
        assert!(tab_script.contains("TAB_AUDIO_STATE"));
        assert!(tab_script.contains("PAGE_NAVIGATED"));
        assert!(tab_script.contains("User denied Geolocation"));
        assert!(tab_script.contains("requestPermission"));
        assert!(tab_script.contains("CONTEXT_MENU_TARGET"));
        assert!(tab_script.contains("FETCH_BLOB_FOR_DOWNLOAD"));
        assert!(tab_script.contains("FIND_IN_PAGE"));
        assert!(tab_script.contains("REQUEST_SITE_PERMISSION"));
        assert!(tab_script.contains("PREPARE_MEDIA_REMUX"));
        assert!(tab_script.contains("installMediaRemuxSupport"));
        assert!(tab_script.contains("TOGGLE_READER_MODE"));
        assert!(tab_script.contains("isYouTubeHost"));
        assert!(tab_script.contains("__wb_yt_vol_slider_fix"));
        assert!(tab_script.contains("ytp-volume-slider-handle"));
        assert!(tab_script.contains("__wb_net_metrics_v1"));
        assert!(tab_script.contains("SourceBuffer.prototype"));
        assert!(tab_script.contains("HTMLVideoElement.prototype.setAttribute"));
        assert!(!tab_script.contains(" Element.prototype.setAttribute ="));
        assert!(!tab_script.contains(".innerHTML ="));
        assert!(!tab_script.contains("detectCurrentPlatform"));

        // Verify the full generated JS + lazy helper scripts parse cleanly with Node when available
        for (name, script) in [
            ("tab-init", tab_script.as_str()),
            ("reader-mode", reader_mode_script()),
            ("store-ext", store_ext_helper_script()),
        ] {
            let tmp = std::env::temp_dir().join(format!(
                "wb-{name}-check-{}.js",
                uuid::Uuid::new_v4().simple()
            ));
            std::fs::write(&tmp, script).unwrap();
            if let Ok(output) = std::process::Command::new("node")
                .arg("--check")
                .arg(&tmp)
                .output()
            {
                assert!(
                    output.status.success(),
                    "Generated {name} script has JS syntax error: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            let _ = std::fs::remove_file(&tmp);
        }
    }
}
