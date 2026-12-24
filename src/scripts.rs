use crate::settings::PermissionSettings;

const CONTEXT_MENU_HELPERS_JS: &str = include_str!("tab_scripts/context_menu_helpers.js");
const MEDIA_REMUX_HELPERS_JS: &str = include_str!("tab_scripts/media_remux_helpers.js");
const TAB_INIT_TEMPLATE: &str = include_str!("tab_scripts/tab_init.js");

pub fn build_tab_init_script(bridge_token: &str, perms: &PermissionSettings) -> String {
    let token_json = serde_json::to_string(bridge_token).unwrap_or_else(|_| "\"\"".to_string());
    let deny_cam = perms.camera != "ask";
    let deny_mic = perms.microphone != "ask";
    let deny_geo = perms.location != "ask";
    let deny_notif = perms.notifications != "ask";

    TAB_INIT_TEMPLATE
        .replace("__TOKEN_JSON__", &token_json)
        .replace("__DENY_CAMERA__", if deny_cam { "true" } else { "false" })
        .replace("__DENY_MICROPHONE__", if deny_mic { "true" } else { "false" })
        .replace("__DENY_LOCATION__", if deny_geo { "true" } else { "false" })
        .replace("__DENY_NOTIFICATIONS__", if deny_notif { "true" } else { "false" })
        .replace("__CONTEXT_MENU_HELPERS__", CONTEXT_MENU_HELPERS_JS)
        .replace("__MEDIA_REMUX_HELPERS__", MEDIA_REMUX_HELPERS_JS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_tab_script_includes_core_browser_features() {
        let tab_script = build_tab_init_script("tok-456", &PermissionSettings::default());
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
        assert!(tab_script.contains("__wb_net_metrics_v1"));
        assert!(tab_script.contains("SourceBuffer.prototype"));
        assert!(tab_script.contains("HTMLVideoElement.prototype.setAttribute"));
        assert!(!tab_script.contains(" Element.prototype.setAttribute ="));
        assert!(!tab_script.contains(".innerHTML ="));
        assert!(!tab_script.contains("detectCurrentPlatform"));

        // Verify the full generated JS parses cleanly with Node when available
        let tmp = std::env::temp_dir().join(format!(
            "wb-tab-script-check-{}.js",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::write(&tmp, &tab_script).unwrap();
        if let Ok(output) = std::process::Command::new("node")
            .arg("--check")
            .arg(&tmp)
            .output()
        {
            assert!(
                output.status.success(),
                "Generated tab init script has JS syntax error: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let _ = std::fs::remove_file(&tmp);
    }
}
