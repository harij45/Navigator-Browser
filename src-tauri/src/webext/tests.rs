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
