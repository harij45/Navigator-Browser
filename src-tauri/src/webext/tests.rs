use super::compat::SW_COMPAT_ENTRY_FILENAME;
use super::*;

#[test]
fn installs_unpacked_extension_with_i18n_and_nested_root() {
    let base = std::env::temp_dir().join(format!("wb-ext-test-{}", uuid::Uuid::new_v4()));
    let src = base.join("source-outer");
    let nested = src.join("my-ext-root");
    let loc_en = nested.join("_locales").join("en");
    std::fs::create_dir_all(&loc_en).unwrap();
    std::fs::write(
        loc_en.join("messages.json"),
        r#"{"extName":{"message":"Demo Blocker"},"extDesc":{"message":"Test description"}}"#,
    )
    .unwrap();
    std::fs::write(
        nested.join("manifest.json"),
        r#"{
            "manifest_version": 3,
            "name": "__MSG_extName__",
            "description": "__MSG_extDesc__",
            "version": "1.2.3",
            "default_locale": "en",
            "permissions": ["declarativeNetRequest"],
            "action": { "default_popup": "popup.html" }
        }"#,
    )
    .unwrap();
    std::fs::write(nested.join("popup.html"), "<html><body>Hi</body></html>").unwrap();

    let data_dir = base.join("data");
    let rec = install_web_extension_package(&data_dir, &src).unwrap();
    assert_eq!(rec.name, "Demo Blocker");
    assert_eq!(rec.description, "Test description");
    assert_eq!(rec.version, "1.2.3");
    assert_eq!(rec.manifest_version, 3);
    assert!(rec.has_dnr);
    assert!(rec.enabled);

    let resolved =
        resolve_extension_resource_dir(&data_dir.join("web-extensions"), &rec.path).unwrap();
    assert!(resolved.join("manifest.json").is_file());
    assert!(resolved.join("popup.html").is_file());

    remove_web_extension_package(&data_dir, &rec.path);
    assert!(!data_dir.join("web-extensions").join(&rec.path).exists());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn parses_crx3_and_crx2_headers_to_zip_payload() {
    let fake_zip = b"PK\x03\x04dummy-zip-body-123456";

    // CRX3: "Cr24" + version(3) + header_len(5) + 5 header bytes + zip
    let mut crx3 = Vec::new();
    crx3.extend_from_slice(b"Cr24");
    crx3.extend_from_slice(&3u32.to_le_bytes());
    crx3.extend_from_slice(&5u32.to_le_bytes());
    crx3.extend_from_slice(&[1, 2, 3, 4, 5]);
    crx3.extend_from_slice(fake_zip);
    assert_eq!(extract_crx_zip_payload(&crx3).unwrap(), fake_zip);

    // CRX2: "Cr24" + version(2) + pub_key_len(3) + sig_len(4) + 7 bytes + zip
    let mut crx2 = Vec::new();
    crx2.extend_from_slice(b"Cr24");
    crx2.extend_from_slice(&2u32.to_le_bytes());
    crx2.extend_from_slice(&3u32.to_le_bytes());
    crx2.extend_from_slice(&4u32.to_le_bytes());
    crx2.extend_from_slice(&[0u8; 7]);
    crx2.extend_from_slice(fake_zip);
    assert_eq!(extract_crx_zip_payload(&crx2).unwrap(), fake_zip);

    // Raw ZIP passes through unchanged
    assert_eq!(extract_crx_zip_payload(fake_zip).unwrap(), fake_zip);
}

#[test]
fn normalizes_mv2_and_mv3_manifests_for_wkwebextension() {
    let mut mv3 = serde_json::json!({
        "manifest_version": 3,
        "name": "Dual Ext",
        "version": "1.0",
        "update_url": "https://clients2.google.com/service/update2/crx",
        "key": "MIIBIjAN...",
        "minimum_chrome_version": "110",
        "incognito": "split",
        "background": {
            "service_worker": "sw.js",
            "scripts": ["bg.js"],
            "persistent": false
        },
        "browser_action": { "default_popup": "p.html" },
        "permissions": ["storage", "tabs", "sidePanel", "offscreen", "https://*/*"]
    });
    let notes = normalize_manifest_for_wkwebextension(&mut mv3);
    assert!(!notes.is_empty());
    assert!(mv3.get("update_url").is_none());
    assert!(mv3.get("key").is_none());
    assert_eq!(mv3["incognito"], "spanning");
    assert_eq!(mv3["background"]["service_worker"], "sw.js");
    assert!(mv3["background"].get("scripts").is_none());
    assert!(mv3["background"].get("persistent").is_none());
    assert!(mv3.get("action").is_some());
    assert!(mv3.get("browser_action").is_none());
    let perms = mv3["permissions"].as_array().unwrap();
    assert_eq!(perms.len(), 3); // storage, tabs, https://*/*

    let mut mv2 = serde_json::json!({
        "manifest_version": 2,
        "name": "Legacy Ext",
        "version": "1.0",
        "background": { "scripts": ["bg.js"], "persistent": true },
        "permissions": ["storage", "webRequest", "webRequestBlocking", "<all_urls>"]
    });
    let notes2 = normalize_manifest_for_wkwebextension(&mut mv2);
    assert!(!notes2.is_empty());
    #[cfg(target_os = "macos")]
    assert_eq!(mv2["background"]["persistent"], true);
    #[cfg(not(target_os = "macos"))]
    assert_eq!(mv2["background"]["persistent"], false);
    let perms2: Vec<&str> = mv2["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert_eq!(
        perms2,
        vec!["storage", "webRequest", "<all_urls>", "declarativeNetRequest"]
    );
}

#[test]
fn parses_chrome_store_urls() {
    let id = "ddkjiahejlhfcafbddmgiahcphecmpfh";
    assert_eq!(
        parse_store_install_input(id).unwrap(),
        StoreInstallTarget::Chrome { ext_id: id.to_string() }
    );
    assert_eq!(
        parse_store_install_input(
            "https://chromewebstore.google.com/detail/ublock-origin-lite/ddkjiahejlhfcafbddmgiahcphecmpfh?hl=en"
        )
        .unwrap(),
        StoreInstallTarget::Chrome { ext_id: id.to_string() }
    );
    assert!(matches!(
        parse_store_install_input("https://example.com/ext/demo.crx").unwrap(),
        StoreInstallTarget::DirectUrl { .. }
    ));
}

#[test]
fn normalizes_firefox_manifest_keys_while_keeping_mv3_background_scripts() {
    let mut ff_mv3 = serde_json::json!({
        "manifest_version": 3,
        "name": "Firefox Add-on",
        "version": "2.0",
        "browser_specific_settings": {
            "gecko": { "id": "addon@example.com", "strict_min_version": "109.0" }
        },
        "sidebar_action": { "default_panel": "sidebar.html" },
        "background": { "scripts": ["background.js"] },
        "permissions": ["storage", "tabs", "contextualIdentities"]
    });
    let notes = normalize_manifest_for_wkwebextension(&mut ff_mv3);
    assert!(!notes.is_empty());
    assert!(ff_mv3.get("browser_specific_settings").is_none());
    assert!(ff_mv3.get("sidebar_action").is_none());
    assert_eq!(ff_mv3["background"]["scripts"], serde_json::json!(["background.js"]));
    let perms: Vec<&str> = ff_mv3["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert_eq!(perms, vec!["storage", "tabs"]);
}

#[test]
fn sanitizes_empty_manifest_commands_and_bridges_mv2_webrequestblocking() {
    let mut ubo_mv2 = serde_json::json!({
        "manifest_version": 2,
        "name": "uBlock Origin",
        "version": "1.78.2",
        "background": { "page": "background.html" },
        "permissions": ["storage", "webRequest", "webRequestBlocking", "<all_urls>"],
        "commands": {
            "_execute_browser_action": {},
            "launch-element-zapper": {
                "suggested_key": { "default": "", "mac": "" },
                "description": "Enter element zapper mode"
            },
            "launch-logger": {
                "suggested_key": { "default": "Alt+Shift+L", "mac": "" },
                "description": "Open logger"
            },
            "broken-empty": {
                "suggested_key": { "default": "" }
            }
        }
    });
    let notes = normalize_manifest_for_wkwebextension(&mut ubo_mv2);
    assert!(notes.iter().any(|n| n.contains("commands")));
    assert!(notes.iter().any(|n| n.contains("declarativeNetRequest")));
    assert!(ubo_mv2["commands"].get("_execute_browser_action").is_none());
    assert!(ubo_mv2["commands"]["launch-element-zapper"].get("suggested_key").is_none());
    assert_eq!(
        ubo_mv2["commands"]["launch-logger"]["suggested_key"],
        serde_json::json!({ "default": "Alt+Shift+L" })
    );
    assert!(ubo_mv2["commands"].get("broken-empty").is_none());
    let perms: Vec<&str> = ubo_mv2["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(perms.contains(&"declarativeNetRequest"));
    assert!(!perms.contains(&"webRequestBlocking"));
}

#[test]
fn validates_native_messaging_host_names() {
    assert!(is_valid_native_host_name("com.apple.passwordmanager"));
    assert!(is_valid_native_host_name("my_host_1"));
    assert!(!is_valid_native_host_name(""));
    assert!(!is_valid_native_host_name(".leading"));
    assert!(!is_valid_native_host_name("trailing."));
    assert!(!is_valid_native_host_name("double..dot"));
    assert!(!is_valid_native_host_name("../escape"));
    assert!(!is_valid_native_host_name("bad/slash"));
    assert!(!is_valid_native_host_name("has space"));
}

#[test]
fn roundtrips_native_messaging_stdio_frames() {
    let msg = br#"{"cmd":"ping","n":42}"#;
    let framed = encode_native_message(msg).unwrap();
    assert_eq!(u32::from_le_bytes(framed[..4].try_into().unwrap()) as usize, msg.len());

    let mut cursor = std::io::Cursor::new(&framed);
    assert_eq!(read_native_message(&mut cursor).unwrap().unwrap(), msg);
    // Clean EOF after complete frame returns None
    assert!(read_native_message(&mut cursor).unwrap().is_none());

    // Truncated header fails
    let mut short_hdr = std::io::Cursor::new(&[1u8, 0]);
    assert!(read_native_message(&mut short_hdr).is_err());

    // Zero-length message fails
    let zero_bytes = 0u32.to_le_bytes();
    let mut zero_len = std::io::Cursor::new(&zero_bytes);
    assert!(read_native_message(&mut zero_len).is_err());

    // Oversized host message (> 1 MiB) fails
    let huge = ((NATIVE_MSG_MAX_FROM_HOST + 1) as u32).to_le_bytes();
    let mut huge_hdr = std::io::Cursor::new(&huge);
    assert!(read_native_message(&mut huge_hdr).is_err());
}

#[test]
fn resolves_native_host_manifest_and_matches_origins() {
    let base = std::env::temp_dir().join(format!("wb-nm-test-{}", uuid::Uuid::new_v4()));
    let hosts_dir = base.join("NativeMessagingHosts");
    std::fs::create_dir_all(&hosts_dir).unwrap();
    let exec_path = base.join("demo-host");
    std::fs::write(&exec_path, "#!/bin/sh\n").unwrap();

    let manifest_json = serde_json::json!({
        "name": "com.example.demo",
        "description": "Demo native host",
        "path": exec_path.to_string_lossy(),
        "type": "stdio",
        "allowed_origins": ["chrome-extension://pejdijmoenmkgeppbflobdenhhabjlaj/"]
    });
    std::fs::write(
        hosts_dir.join("com.example.demo.json"),
        serde_json::to_string(&manifest_json).unwrap(),
    )
    .unwrap();

    let (manifest, resolved_exec) =
        resolve_native_host_manifest("com.example.demo", &[hosts_dir.clone()]).unwrap();
    assert_eq!(resolved_exec, exec_path);
    assert_eq!(
        match_allowed_native_origin(
            &manifest,
            &[
                "chrome-extension://ext-internal/".to_string(),
                "chrome-extension://pejdijmoenmkgeppbflobdenhhabjlaj".to_string(),
            ],
        ),
        Some("chrome-extension://pejdijmoenmkgeppbflobdenhhabjlaj/".to_string())
    );
    assert!(match_allowed_native_origin(
        &manifest,
        &["chrome-extension://other/".to_string()]
    )
    .is_none());

    assert!(resolve_native_host_manifest("../bad", &[hosts_dir.clone()]).is_err());
    assert!(resolve_native_host_manifest("com.example.missing", &[hosts_dir.clone()]).is_err());

    // Firefox manifest with `allowed_extensions` in a second directory (e.g. Mozilla/NativeMessagingHosts)
    let mozilla_dir = base.join("MozillaNativeMessagingHosts");
    std::fs::create_dir_all(&mozilla_dir).unwrap();
    let ff_manifest = serde_json::json!({
        "name": "com.example.demo",
        "description": "Demo Firefox native host",
        "path": exec_path.to_string_lossy(),
        "type": "stdio",
        "allowed_extensions": ["{b9db16a4-6edc-47ec-a1f4-b86292ed211d}"]
    });
    std::fs::write(
        mozilla_dir.join("com.example.demo.json"),
        serde_json::to_string(&ff_manifest).unwrap(),
    )
    .unwrap();

    // Even when the Chrome dir comes first and forbids the Firefox caller,
    // resolve_native_host_for_candidates continues to the Mozilla dir and matches allowed_extensions.
    let (ff_exec, ff_matched) = resolve_native_host_for_candidates(
        "com.example.demo",
        &[hosts_dir, mozilla_dir],
        &["chrome-extension://ext-ff/".to_string()],
        &["{b9db16a4-6edc-47ec-a1f4-b86292ed211d}".to_string()],
    )
    .unwrap();
    assert_eq!(ff_exec, exec_path);
    assert_eq!(ff_matched, "{b9db16a4-6edc-47ec-a1f4-b86292ed211d}");

    let _ = std::fs::remove_dir_all(&base);
}

fn make_synthetic_zip(entry_name: &str, uncompressed_size: u32, is_symlink: bool) -> Vec<u8> {
    let mut buf = Vec::new();
    let name_bytes = entry_name.as_bytes();
    // Minimal Local File Header (30 bytes + name)
    buf.extend_from_slice(b"PK\x03\x04");
    buf.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    buf.extend_from_slice(&0u32.to_le_bytes()); // crc
    buf.extend_from_slice(&0u32.to_le_bytes()); // comp
    buf.extend_from_slice(&uncompressed_size.to_le_bytes());
    buf.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(name_bytes);

    let cd_offset = buf.len() as u32;
    // Central Directory Header (46 bytes + name)
    buf.extend_from_slice(b"PK\x01\x02");
    let version_made_by: u16 = (3u16 << 8) | 20; // Unix
    buf.extend_from_slice(&version_made_by.to_le_bytes());
    buf.extend_from_slice(&20u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // crc
    buf.extend_from_slice(&0u32.to_le_bytes()); // comp
    buf.extend_from_slice(&uncompressed_size.to_le_bytes());
    buf.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    let ext_attrs: u32 = if is_symlink {
        0o120777u32 << 16
    } else {
        0o100644u32 << 16
    };
    buf.extend_from_slice(&ext_attrs.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // local hdr offset
    buf.extend_from_slice(name_bytes);
    let cd_size = (buf.len() as u32) - cd_offset;

    // End of Central Directory (22 bytes)
    buf.extend_from_slice(b"PK\x05\x06");
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&cd_size.to_le_bytes());
    buf.extend_from_slice(&cd_offset.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf
}

#[test]
fn rejects_zip_slip_symlinks_and_zip_bombs() {
    let safe = make_synthetic_zip("manifest.json", 512, false);
    assert!(validate_zip_bytes_safety(&safe).is_ok());

    let traversal = make_synthetic_zip("../evil.sh", 16, false);
    assert!(validate_zip_bytes_safety(&traversal).is_err());

    let abs = make_synthetic_zip("/etc/passwd", 16, false);
    assert!(validate_zip_bytes_safety(&abs).is_err());

    let symlink = make_synthetic_zip("link.js", 16, true);
    assert!(validate_zip_bytes_safety(&symlink).is_err());

    let bomb = make_synthetic_zip("huge.bin", 200 * 1024 * 1024, false);
    assert!(validate_zip_bytes_safety(&bomb).is_err());
}

#[test]
fn chrome_compat_shim_and_sw_wrapper_are_valid_and_idempotent() {
    let base = std::env::temp_dir().join(format!(
        "wb-webext-compat-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let bg_dir = base.join("bg");
    std::fs::create_dir_all(&bg_dir).unwrap();
    std::fs::write(bg_dir.join("background.js"), "console.log('bg');\n").unwrap();
    let orig_manifest = serde_json::json!({
        "manifest_version": 3,
        "name": "Bitwarden Test",
        "version": "1.0.0",
        "side_panel": { "default_path": "popup/index.html" },
        "background": { "service_worker": "bg/background.js", "type": "module" },
        "permissions": ["storage", "tabs", "idle", "notifications", "offscreen"]
    });
    std::fs::write(
        base.join("manifest.json"),
        serde_json::to_string_pretty(&orig_manifest).unwrap(),
    )
    .unwrap();

    let notes1 = ensure_extension_compat_files(&base);
    assert!(!notes1.is_empty());
    assert!(base.join(CHROME_EXT_COMPAT_FILENAME).is_file());
    assert!(bg_dir.join(SW_COMPAT_ENTRY_FILENAME).is_file());
    assert!(base.join("manifest.orig.json").is_file());

    let updated: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(base.join("manifest.json")).unwrap())
            .unwrap();
    assert!(updated.get("side_panel").is_none());
    assert_eq!(
        updated["background"]["service_worker"].as_str(),
        Some("bg/__wb_sw_entry.js")
    );
    let sw_entry = std::fs::read_to_string(bg_dir.join(SW_COMPAT_ENTRY_FILENAME)).unwrap();
    assert!(sw_entry.contains("import \"/__wb_chrome_compat.js\";"));
    assert!(sw_entry.contains("import \"./background.js\";"));

    // Second pass must be idempotent (does not double-wrap).
    let notes2 = ensure_extension_compat_files(&base);
    assert!(notes2.is_empty());

    // Syntax-check CHROME_EXT_COMPAT_JS with node if installed.
    if let Ok(status) = std::process::Command::new("node")
        .arg("--check")
        .arg(base.join(CHROME_EXT_COMPAT_FILENAME))
        .status()
    {
        assert!(status.success(), "CHROME_EXT_COMPAT_JS failed node --check");
    }

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn compat_shim_disables_websocket_only_in_service_worker_scope() {
    let sw_script = format!(
        r#"
globalThis.chrome = {{ runtime: {{ id: 'test-ext' }} }};
globalThis.WebSocket = function WebSocket() {{}};
class ServiceWorkerGlobalScope {{}}
globalThis.ServiceWorkerGlobalScope = ServiceWorkerGlobalScope;
Object.setPrototypeOf(globalThis, ServiceWorkerGlobalScope.prototype);
{CHROME_EXT_COMPAT_JS}
if (globalThis.WebSocket !== undefined) {{
  console.error('WebSocket must be hidden in service worker scope');
  process.exit(1);
}}
"#
    );
    let page_script = format!(
        r#"
globalThis.window = globalThis;
globalThis.chrome = {{ runtime: {{ id: 'test-ext' }} }};
globalThis.WebSocket = function WebSocket() {{}};
{CHROME_EXT_COMPAT_JS}
if (typeof globalThis.WebSocket !== 'function') {{
  console.error('WebSocket must stay available in page scope');
  process.exit(1);
}}
"#
    );
    for (label, script) in [("service worker", sw_script), ("page", page_script)] {
        if let Ok(output) = std::process::Command::new("node")
            .arg("-e")
            .arg(&script)
            .output()
        {
            assert!(
                output.status.success(),
                "{label} websocket compat test failed: stdout={} stderr={}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}

#[test]
fn compat_shim_guards_unsupported_wkwebextension_permissions() {
    let script = format!(
        r#"
const nativeCalls = [];
const chromeObj = {{
  runtime: {{ id: 'test-ext', getManifest: () => ({{}}) }},
  permissions: {{
    contains(details, cb) {{
      nativeCalls.push(['contains', details]);
      const ok = details.permissions ? details.permissions.every(p => p !== 'privacy') : true;
      if (cb) {{ cb(ok); return; }}
      return Promise.resolve(ok);
    }},
    request(details, cb) {{
      nativeCalls.push(['request', details]);
      if (cb) {{ cb(true); return; }}
      return Promise.resolve(true);
    }},
    remove(details, cb) {{
      nativeCalls.push(['remove', details]);
      if (cb) {{ cb(true); return; }}
      return Promise.resolve(true);
    }},
  }},
}};
globalThis.chrome = chromeObj;
{CHROME_EXT_COMPAT_JS}

(async () => {{
  const assert = (cond, msg) => {{ if (!cond) {{ console.error(msg); process.exit(1); }} }};
  // Unsupported permission returns false without hitting native API (Promise & callback).
  assert((await chrome.permissions.contains({{ permissions: ['privacy'] }})) === false, 'contains privacy promise');
  let cbVal = null;
  chrome.permissions.contains({{ permissions: ['tabs', 'privacy'] }}, v => {{ cbVal = v; }});
  assert(cbVal === false, 'contains mixed callback');
  assert((await chrome.permissions.request({{ permissions: ['privacy'] }})) === false, 'request privacy');
  assert((await chrome.permissions.remove({{ permissions: ['privacy'] }})) === false, 'remove privacy');
  assert(nativeCalls.length === 0, 'native should not be called for unsupported perms');

  // Supported permission passes through untouched.
  assert((await chrome.permissions.contains({{ permissions: ['tabs'] }})) === true, 'contains tabs');
  assert(nativeCalls.length === 1 && nativeCalls[0][0] === 'contains', 'contains tabs delegated');

  // Mixed remove strips unsupported perms and delegates supported remainder.
  assert((await chrome.permissions.remove({{ permissions: ['tabs', 'privacy'] }})) === true, 'remove mixed');
  assert(nativeCalls.length === 2 && JSON.stringify(nativeCalls[1][1].permissions) === '["tabs"]', 'remove mixed filtered');
}})().catch(e => {{ console.error(e); process.exit(1); }});
"#
    );

    if let Ok(output) = std::process::Command::new("node")
        .arg("-e")
        .arg(&script)
        .output()
    {
        assert!(
            output.status.success(),
            "permissions compat test failed: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn self_heals_installed_mv2_extension_and_injects_bg_and_content_shims() {
    let base = std::env::temp_dir().join(format!(
        "wb-webext-mv2-heal-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(base.join("js")).unwrap();
    std::fs::write(
        base.join("background.html"),
        "<!doctype html><html><head><title>BG</title></head><body><script src=\"js/bg.js\"></script></body></html>",
    )
    .unwrap();
    std::fs::write(base.join("js/bg.js"), "console.log('bg');\n").unwrap();
    std::fs::write(base.join("js/vapi-client.js"), "").unwrap();
    std::fs::write(base.join("js/contentscript.js"), "").unwrap();

    // Original manifest has MV2 persistent background + content scripts
    let orig_manifest = serde_json::json!({
        "manifest_version": 2,
        "name": "uBlock Origin Test",
        "version": "1.62.0",
        "background": { "page": "background.html", "persistent": true },
        "permissions": ["storage", "webRequest", "webRequestBlocking", "<all_urls>"],
        "content_scripts": [
            { "matches": ["<all_urls>"], "js": ["js/vapi-client.js", "js/contentscript.js"] },
            { "matches": ["<all_urls>"], "js": ["js/main.js"], "world": "MAIN" }
        ]
    });
    std::fs::write(
        base.join("manifest.orig.json"),
        serde_json::to_string_pretty(&orig_manifest).unwrap(),
    )
    .unwrap();

    // Stale manifest.json on disk from earlier build forced persistent: false
    let mut stale_manifest = orig_manifest.clone();
    stale_manifest["background"]["persistent"] = serde_json::json!(false);
    std::fs::write(
        base.join("manifest.json"),
        serde_json::to_string_pretty(&stale_manifest).unwrap(),
    )
    .unwrap();

    let notes1 = ensure_extension_compat_files(&base);
    assert!(!notes1.is_empty());
    let healed: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(base.join("manifest.json")).unwrap())
            .unwrap();
    #[cfg(target_os = "macos")]
    assert_eq!(healed["background"]["persistent"], true);
    assert_eq!(
        healed["content_scripts"][0]["js"][0].as_str(),
        Some(CONTENT_EXT_COMPAT_FILENAME)
    );
    // MAIN world script must not receive the isolated-world prelude
    assert_eq!(healed["content_scripts"][1]["js"][0].as_str(), Some("js/main.js"));

    let bg_html = std::fs::read_to_string(base.join("background.html")).unwrap();
    assert!(bg_html.contains(&format!("<script src=\"/{CHROME_EXT_COMPAT_FILENAME}\"></script>")));
    assert!(base.join("background.html.__wb_orig").is_file());
    assert!(base.join(CONTENT_EXT_COMPAT_FILENAME).is_file());

    // Syntax check __wb_content_compat.js
    if let Ok(status) = std::process::Command::new("node")
        .arg("--check")
        .arg(base.join(CONTENT_EXT_COMPAT_FILENAME))
        .status()
    {
        assert!(status.success(), "CONTENT_EXT_COMPAT_JS failed node --check");
    }

    // Second pass must be 100% idempotent
    let notes2 = ensure_extension_compat_files(&base);
    assert!(notes2.is_empty(), "expected idempotent second pass, got: {notes2:?}");

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn compat_shim_batches_safe_dnr_rules_and_matches_bare_domains_in_contentscripts() {
    let script = format!(
        r#"
const dnrCalls = [];
const regCalls = [];
const execCalls = [];
const listeners = {{ onBeforeRequest: [], onCommitted: [], onUpdated: [] }};

const makeMockEvent = list => ({{
  addListener(fn) {{ list.push(fn); }},
  removeListener(fn) {{ const i = list.indexOf(fn); if (i >= 0) list.splice(i, 1); }},
  hasListener(fn) {{ return list.includes(fn); }},
}});

globalThis.window = globalThis;
globalThis.chrome = {{
  runtime: {{ id: 'ubo-test', getManifest: () => ({{ manifest_version: 2 }}) }},
  webRequest: {{ onBeforeRequest: makeMockEvent(listeners.onBeforeRequest) }},
  webNavigation: {{ onCommitted: makeMockEvent(listeners.onCommitted) }},
  tabs: {{
    onUpdated: makeMockEvent(listeners.onUpdated),
    executeScript(tabId, details) {{ execCalls.push({{ tabId, details }}); return Promise.resolve(); }},
    insertCSS() {{ return Promise.resolve(); }},
  }},
  scripting: {{
    registerContentScripts(scripts) {{ regCalls.push(scripts); return Promise.resolve(); }},
    unregisterContentScripts() {{ return Promise.resolve(); }},
  }},
  declarativeNetRequest: {{
    updateSessionRules(opts) {{ dnrCalls.push(opts); return Promise.resolve(); }},
  }},
}};
globalThis.browser = globalThis.chrome;

{CHROME_EXT_COMPAT_JS}

(async () => {{
  const assert = (cond, msg) => {{ if (!cond) {{ console.error(msg); process.exit(1); }} }};

  // 1. Register contentScript with BOTH file (leading slash) and inline code for *://*.youtube.com/*
  await browser.contentScripts.register({{
    matches: ['*://*.youtube.com/*'],
    js: [{{ file: '/js/scriptlet.js' }}, {{ code: 'window.__x=1;' }}],
  }});
  assert(regCalls.length === 1, 'file script should be registered via scripting.registerContentScripts');
  const regJs = regCalls[0][0].js;
  assert(
    JSON.stringify(regJs) === JSON.stringify(['__wb_content_compat.js', 'js/scriptlet.js']),
    'expected compat prelude + normalized relative path, got ' + JSON.stringify(regJs)
  );

  // Simulate both onCommitted and tabs.onUpdated firing simultaneously on bare domain + www subdomain
  for (const fn of listeners.onCommitted) fn({{ tabId: 7, frameId: 0, url: 'https://youtube.com/watch?v=1' }});
  for (const fn of listeners.onUpdated) fn(7, {{ status: 'loading', url: 'https://youtube.com/watch?v=1' }}, {{}});
  for (const fn of listeners.onCommitted) fn({{ tabId: 8, frameId: 0, url: 'https://www.youtube.com/watch?v=2' }});
  assert(execCalls.length === 2, 'expected 1 bare-domain + 1 www injection (no duplicate), got ' + execCalls.length);

  // 2. Fire 20 rapid YouTube-like blocking calls with metacharacters + redirect decisions
  chrome.webRequest.onBeforeRequest.addListener(
    details => {{
      if (details.url.includes('ext-redir')) return {{ redirectUrl: 'webkit-extension://abc/web_accessible_resources/noop.js' }};
      if (details.url.includes('about-redir')) return {{ redirectUrl: 'about:blank' }};
      return {{ cancel: true }};
    }},
    {{ urls: ['<all_urls>'] }},
    ['blocking']
  );
  const cb = listeners.onBeforeRequest[0];
  for (let i = 0; i < 20; i++) {{
    cb({{ url: `https://www.youtube.com/pagead/adview?cmt=${{i}}&foo=a|b^c*d`, type: 'xmlhttprequest' }});
  }}
  cb({{ url: 'https://www.youtube.com/ext-redir/test.js', type: 'script' }});
  cb({{ url: 'https://www.youtube.com/about-redir/test.html', type: 'sub_frame' }});

  // Immediately after burst, 0 synchronous DNR calls should have been fired (debounced).
  assert(dnrCalls.length === 0, 'DNR updates must be debounced, got immediate count ' + dnrCalls.length);

  await new Promise(r => setTimeout(r, 500));
  assert(dnrCalls.length === 1, 'expected 1 batched updateSessionRules call, got ' + dnrCalls.length);
  const added = dnrCalls[0].addRules || [];
  assert(added.length > 0 && added.length <= 5, 'expected promoted compact rule set, got ' + added.length);

  for (const rule of added) {{
    const uf = rule.condition && rule.condition.urlFilter;
    assert(typeof uf === 'string' && uf.startsWith('|'), 'urlFilter must be start-anchored: ' + uf);
    const body = uf.slice(1);
    assert(!/[*|^]/.test(body), 'urlFilter body must not contain raw metacharacters: ' + uf);
  }}
  assert(
    added.some(r => r.condition.urlFilter === '|https://www.youtube.com/pagead/adview'),
    'expected repeated /pagead/adview query pings to promote to origin+path rule'
  );
  assert(
    added.some(r => r.action.type === 'redirect' && r.action.redirect.extensionPath === '/web_accessible_resources/noop.js'),
    'expected extension redirect URL to convert to redirect.extensionPath'
  );
  assert(
    added.some(r => r.condition.urlFilter.includes('about-redir') && r.action.type === 'block'),
    'expected about:blank redirect to fall back safely to block'
  );
}})().catch(e => {{ console.error(e); process.exit(1); }});
"#
    );

    if let Ok(output) = std::process::Command::new("node")
        .arg("-e")
        .arg(&script)
        .output()
    {
        assert!(
            output.status.success(),
            "DNR batching / contentScripts compat test failed: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn content_compat_normalizes_two_arg_send_message_and_locks_globals() {
    let script = format!(
        r#"
'use strict';
const calls = [];
const nativeApi = {{
  runtime: {{
    id: 'ext-self-id',
    getURL: p => 'webkit-extension://ext-self-id/' + p,
    sendMessage(...args) {{
      calls.push(args);
      return Promise.resolve({{ ok: true }});
    }},
  }},
}};
globalThis.browser = nativeApi;

{CONTENT_EXT_COMPAT_JS}

const assert = (cond, msg) => {{ if (!cond) {{ console.error(msg); process.exit(1); }} }};
assert(globalThis.chrome === nativeApi, 'chrome should mirror browser');
assert(typeof globalThis.requestIdleCallback === 'function', 'requestIdleCallback missing');

// 2-arg self sendMessage strips extensionId
chrome.runtime.sendMessage('ext-self-id', {{ ping: 1 }});
assert(calls.length === 1 && calls[0].length === 1 && calls[0][0].ping === 1, 'self 2-arg sendMessage should strip id');

// External extensionId stays 2-arg
chrome.runtime.sendMessage('other-ext-id', {{ ping: 2 }});
assert(calls.length === 2 && calls[1].length === 2 && calls[1][0] === 'other-ext-id', 'external 2-arg sendMessage should keep id');

// Normal 1-arg sendMessage passes through
browser.runtime.sendMessage({{ ping: 3 }});
assert(calls.length === 3 && calls[2].length === 1 && calls[2][0].ping === 3, '1-arg sendMessage failed');

// Overwriting globals must not throw in strict mode and must keep nativeApi intact
globalThis.chrome = {{ hacked: true }};
globalThis.browser = {{ hacked: true }};
assert(globalThis.chrome === nativeApi, 'globalThis.chrome was clobbered');
assert(globalThis.browser === nativeApi, 'globalThis.browser was clobbered');
"#
    );

    if let Ok(output) = std::process::Command::new("node")
        .arg("-e")
        .arg(&script)
        .output()
    {
        assert!(
            output.status.success(),
            "content compat test failed: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn compat_shim_fills_sender_frame_id_and_wraps_execute_script_and_stubs() {
    let script = format!(
        r#"
const msgListeners = [];
const sendCalls = [];
const execCalls = [];
globalThis.__wb_ext_background = true;
const nativeChrome = {{
  runtime: {{
    id: 'proton-test-id',
    getManifest: () => ({{ manifest_version: 3, version: '2.0.0' }}),
    sendMessage(...args) {{
      sendCalls.push(args);
      return Promise.resolve('ok');
    }},
    onMessage: {{
      addListener(fn) {{ msgListeners.push(fn); }},
      removeListener(fn) {{ const i = msgListeners.indexOf(fn); if (i >= 0) msgListeners.splice(i, 1); }},
      hasListener(fn) {{ return msgListeners.includes(fn); }},
    }},
  }},
  action: {{}},
  scripting: {{
    executeScript(details) {{
      execCalls.push(details);
      return Promise.resolve([]);
    }},
  }},
}};
globalThis.chrome = nativeChrome;
globalThis.browser = nativeChrome;

{CHROME_EXT_COMPAT_JS}

(async () => {{
  const assert = (cond, msg) => {{ if (!cond) {{ console.error(msg); process.exit(1); }} }};

  // 1. sender.frameId defaulted to 0 when omitted, preserved when present
  const received = [];
  const handler = (msg, sender) => {{ received.push({{ msg, frameId: sender.frameId, tabId: sender.tab && sender.tab.id }}); return true; }};
  chrome.runtime.onMessage.addListener(handler);
  assert(chrome.runtime.onMessage.hasListener(handler) === true, 'hasListener should be true');
  assert(msgListeners.length === 1, 'listener should be registered');
  const rv = msgListeners[0]({{ a: 1 }}, {{ tab: {{ id: 42 }} }}, () => {{}});
  assert(rv === true, 'listener return value must be preserved');
  msgListeners[0]({{ a: 2 }}, {{ tab: {{ id: 42 }}, frameId: 7 }}, () => {{}});
  assert(received[0].frameId === 0 && received[0].tabId === 42, 'missing frameId should default to 0');
  assert(received[1].frameId === 7, 'explicit frameId should be preserved');
  chrome.runtime.onMessage.removeListener(handler);
  assert(chrome.runtime.onMessage.hasListener(handler) === false && msgListeners.length === 0, 'removeListener failed');

  // 2. 2-arg self sendMessage normalization
  await chrome.runtime.sendMessage('proton-test-id', {{ hello: 'world' }});
  assert(sendCalls.length === 1 && sendCalls[0].length === 1 && sendCalls[0][0].hello === 'world', '2-arg self sendMessage failed');

  // 3. scripting.executeScript prepends compat prelude for ISOLATED and MAIN worlds
  await chrome.scripting.executeScript({{ target: {{ tabId: 1 }}, files: ['/client.js'] }});
  assert(
    JSON.stringify(execCalls[0].files) === JSON.stringify(['__wb_content_compat.js', 'client.js']),
    'ISOLATED executeScript files mismatch: ' + JSON.stringify(execCalls[0].files)
  );
  await chrome.scripting.executeScript({{ target: {{ tabId: 1 }}, world: 'MAIN', files: ['/elements.js'] }});
  assert(
    JSON.stringify(execCalls[1].files) === JSON.stringify(['__wb_main_idle_compat.js', 'elements.js']),
    'MAIN executeScript files mismatch: ' + JSON.stringify(execCalls[1].files)
  );

  // 4. Harmless stubs exist while offscreen/sidePanel remain intentionally undefined
  assert(chrome.tabGroups && chrome.tabGroups.TAB_GROUP_ID_NONE === -1, 'tabGroups missing');
  assert(Array.isArray(await chrome.tabGroups.query({{}})), 'tabGroups.query failed');
  assert(Array.isArray(await chrome.fontSettings.getFontList()), 'fontSettings.getFontList failed');
  assert((await chrome.action.openPopup()) === undefined, 'action.openPopup failed');
  assert(chrome.offscreen === undefined, 'offscreen must stay undefined');
  assert(chrome.sidePanel === undefined, 'sidePanel must stay undefined');

  // 5. globalThis.chrome/browser locked in background context
  globalThis.chrome = {{}};
  assert(globalThis.chrome === nativeChrome, 'chrome should remain locked in background context');
}})().catch(e => {{ console.error(e); process.exit(1); }});
"#
    );

    if let Ok(output) = std::process::Command::new("node")
        .arg("-e")
        .arg(&script)
        .output()
    {
        assert!(
            output.status.success(),
            "MV3 runtime/scripting/stubs compat test failed: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn compat_shim_synthesizes_on_installed_when_native_does_not_fire() {
    let script = format!(
        r#"
function runScenario(initialStoredVersion, fireNative) {{
  return new Promise((resolve, reject) => {{
    const store = new Map();
    if (initialStoredVersion !== undefined) store.set('version', initialStoredVersion);
    const nativeInstalled = [];
    const vm = require('vm');
    const sandbox = {{
      console,
      setTimeout,
      clearTimeout,
      Promise,
      Set,
      Map,
      WeakMap,
      Symbol,
      Object,
      Array,
      String,
      Number,
      Boolean,
      Date,
      Math,
      JSON,
      Error,
      RegExp,
      __wb_ext_background: true,
      __wb_onInstalled_delay_ms: 25,
      indexedDB: {{
        open() {{
          const req = {{}};
          const db = {{
            objectStoreNames: {{ contains: () => true }},
            createObjectStore() {{}},
            transaction() {{
              return {{
                objectStore() {{
                  return {{
                    get(k) {{
                      const r = {{}};
                      setTimeout(() => {{ r.result = store.get(k); if (r.onsuccess) r.onsuccess(); }}, 1);
                      return r;
                    }},
                    put(v, k) {{ store.set(k, v); }},
                  }};
                }},
              }};
            }},
          }};
          setTimeout(() => {{ req.result = db; if (req.onsuccess) req.onsuccess(); }}, 1);
          return req;
        }},
      }},
      chrome: {{
        runtime: {{
          id: 'oninst-test',
          getManifest: () => ({{ version: '1.2.3' }}),
          onInstalled: {{
            addListener(fn) {{ nativeInstalled.push(fn); }},
            removeListener(fn) {{ const i = nativeInstalled.indexOf(fn); if (i >= 0) nativeInstalled.splice(i, 1); }},
          }},
        }},
      }},
    }};
    sandbox.globalThis = sandbox;
    sandbox.browser = sandbox.chrome;
    vm.runInNewContext({compat_src}, sandbox);

    const events = [];
    sandbox.chrome.runtime.onInstalled.addListener(details => events.push(details));
    if (fireNative) {{
      for (const fn of nativeInstalled) fn({{ reason: 'install', native: true }});
    }}
    setTimeout(() => resolve({{ events, stored: store.get('version') }}), 90);
  }});
}}

(async () => {{
  const assert = (cond, msg) => {{ if (!cond) {{ console.error(msg); process.exit(1); }} }};

  const s1 = await runScenario(undefined, false);
  assert(s1.events.length === 1 && s1.events[0].reason === 'install', 'expected synthetic install: ' + JSON.stringify(s1));
  assert(s1.stored === '1.2.3', 'expected version persisted');

  const s2 = await runScenario('1.0.0', false);
  assert(s2.events.length === 1 && s2.events[0].reason === 'update' && s2.events[0].previousVersion === '1.0.0', 'expected synthetic update: ' + JSON.stringify(s2));

  const s3 = await runScenario('1.2.3', false);
  assert(s3.events.length === 0, 'same version must not refire onInstalled: ' + JSON.stringify(s3));

  const s4 = await runScenario(undefined, true);
  assert(s4.events.length === 1 && s4.events[0].native === true, 'native onInstalled must suppress synthetic duplicate: ' + JSON.stringify(s4));
}})().catch(e => {{ console.error(e); process.exit(1); }});
"#,
        compat_src = serde_json::to_string(CHROME_EXT_COMPAT_JS).unwrap()
    );

    if let Ok(output) = std::process::Command::new("node")
        .arg("-e")
        .arg(&script)
        .output()
    {
        assert!(
            output.status.success(),
            "synthetic onInstalled compat test failed: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn compat_shim_fixes_onconnect_frameid_commands_getall_and_scripting_fallback() {
    let script = format!(
        r#"
const vm = require('vm');
const compatSrc = {compat_src};
const contentSrc = {content_src};
const assert = (cond, msg) => {{ if (!cond) {{ console.error(msg); process.exit(1); }} }};

(async () => {{
  const connectListeners = [];
  const regCalls = [];
  const sentMessages = [];
  const chromeObj = {{
    runtime: {{
      id: 'bitwarden-test',
      getManifest: () => ({{ version: '2026.1.0' }}),
      getURL: p => 'webkit-extension://bitwarden-test/' + String(p || '').replace(/^\/+/, ''),
      onConnect: {{
        addListener(fn) {{ connectListeners.push(fn); }},
        removeListener(fn) {{ const i = connectListeners.indexOf(fn); if (i >= 0) connectListeners.splice(i, 1); }},
        hasListener(fn) {{ return connectListeners.includes(fn); }},
      }},
    }},
    commands: {{
      getAll() {{
        return Promise.resolve([
          {{ name: '_execute_action', description: undefined, shortcut: undefined }},
          {{ name: 'autofill_login', description: 'Autofill', shortcut: 'Command+Shift+L' }},
        ]);
      }},
    }},
    i18n: {{
      getMessage: k => k,
      getUILanguage: () => undefined,
    }},
    scripting: {{
      registerContentScripts(items) {{
        regCalls.push(items);
        if (items.some(x => 'matchOriginAsFallback' in x)) {{
          return Promise.reject(new Error('Unsupported key matchOriginAsFallback'));
        }}
        return Promise.resolve();
      }},
    }},
    tabs: {{
      sendMessage(tabId, msg, opts) {{
        sentMessages.push({{ tabId, msg, opts }});
        return Promise.resolve({{ ok: true }});
      }},
    }},
  }};
  const ctx = vm.createContext({{
    console,
    setTimeout,
    clearTimeout,
    Promise,
    Object,
    Array,
    Map,
    Set,
    WeakMap,
    Symbol,
    Proxy,
    Error,
    navigator: {{ language: 'en-US', userAgent: 'Mozilla/5.0 Version/18.0 Safari/605.1.15' }},
    location: {{ protocol: 'webkit-extension:', hostname: 'bitwarden-test', pathname: '/overlay/menu.html', href: 'webkit-extension://bitwarden-test/overlay/menu.html', origin: 'webkit-extension://bitwarden-test' }},
    chrome: chromeObj,
    browser: chromeObj,
  }});
  ctx.globalThis = ctx;
  ctx.window = ctx;
  vm.runInContext(compatSrc, ctx);

  // 1. Extension iframe UA gets Chrome token parity
  assert(ctx.navigator.userAgent.includes('Chrome/'), 'extension doc UA should include Chrome/');

  // 2. runtime.onConnect fills missing port.sender.frameId = 0
  let seenFrameId = -1;
  ctx.chrome.runtime.onConnect.addListener(port => {{ seenFrameId = port.sender.frameId; }});
  for (const fn of connectListeners) fn({{ name: 'autofill-inline-menu-list', sender: {{ tab: {{ id: 7 }} }} }});
  assert(seenFrameId === 0, 'expected onConnect port.sender.frameId to default to 0, got ' + seenFrameId);

  // 3. commands.getAll guarantees string shortcut/description (no undefined.split crash)
  const cmds = await ctx.chrome.commands.getAll();
  assert(cmds.length === 2, 'expected 2 commands');
  assert(typeof cmds[0].shortcut === 'string' && cmds[0].shortcut === '', 'unbound shortcut must be empty string');
  assert(typeof cmds[0].description === 'string', 'description must be string');

  // 4. i18n.getUILanguage falls back to non-empty string
  assert(ctx.chrome.i18n.getUILanguage() === 'en-US', 'getUILanguage fallback failed');

  // 5. registerContentScripts retries without matchOriginAsFallback
  await ctx.chrome.scripting.registerContentScripts([
    {{ id: 'bw-overlay', matches: ['https://*/*'], js: ['/content/bootstrap-autofill-overlay.js'], matchOriginAsFallback: true }},
  ]);
  assert(regCalls.length === 2, 'expected retry after matchOriginAsFallback rejection');
  assert(!('matchOriginAsFallback' in regCalls[1][0]), 'retry must strip matchOriginAsFallback');

  // 6. tabs.sendMessage strips nullish frameId
  await ctx.chrome.tabs.sendMessage(7, {{ command: 'ping' }}, {{ frameId: undefined }});
  assert(sentMessages.length === 1 && sentMessages[0].opts === undefined, 'nullish frameId option should be omitted');

  // 7. CONTENT_EXT_COMPAT_JS supplies chrome.storage fallback when missing
  const contentChrome = {{ runtime: {{ id: 'bw', sendMessage: m => m, getURL: p => 'webkit-extension://bw/' + p }} }};
  const cCtx = vm.createContext({{ console, Promise, Object, Array, Set, Symbol, chrome: contentChrome }});
  cCtx.globalThis = cCtx;
  cCtx.window = cCtx;
  vm.runInContext(contentSrc, cCtx);
  assert(cCtx.chrome.storage && typeof cCtx.chrome.storage.local.get === 'function', 'content compat must provide chrome.storage.local fallback');
}})().catch(e => {{ console.error(e); process.exit(1); }});
"#,
        compat_src = serde_json::to_string(CHROME_EXT_COMPAT_JS).unwrap(),
        content_src = serde_json::to_string(CONTENT_EXT_COMPAT_JS).unwrap(),
    );

    if let Ok(output) = std::process::Command::new("node")
        .arg("-e")
        .arg(&script)
        .output()
    {
        assert!(
            output.status.success(),
            "Bitwarden compat shim test failed: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
