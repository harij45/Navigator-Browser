use super::*;

pub fn detected_safari_version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| {
        unsafe {
            let path = NSString::from_str("/Applications/Safari.app");
            if let Some(bundle) = NSBundle::bundleWithPath(&path) {
                let key = NSString::from_str("CFBundleShortVersionString");
                let val_opt: Option<Retained<AnyObject>> =
                    msg_send![&*bundle, objectForInfoDictionaryKey: &*key];
                if let Some(val) = val_opt {
                    let desc: Retained<NSString> = msg_send![&*val, description];
                    let ver = desc.to_string().trim().to_string();
                    if !ver.is_empty()
                        && ver.len() <= 24
                        && ver.chars().all(|c| c.is_ascii_digit() || c == '.')
                    {
                        return ver;
                    }
                }
            }
        }
        "18.6".to_string()
    })
}

pub fn safari_application_name_for_ua() -> &'static str {
    static APP_NAME: OnceLock<String> = OnceLock::new();
    APP_NAME.get_or_init(|| format!("Version/{} Safari/605.1.15", detected_safari_version()))
}

pub fn default_safari_ua() -> &'static str {
    static UA: OnceLock<String> = OnceLock::new();
    UA.get_or_init(|| {
        format!(
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/{} Safari/605.1.15",
            detected_safari_version()
        )
    })
}

pub fn prompt_site_permission_native(
    app: &tauri::AppHandle,
    tab_id: Option<String>,
    origin: String,
    permission: String,
) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || unsafe {
        if let Some(saved) = lookup_saved_site_permission(&origin, &permission) {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(saved == "allow");
            }
            return;
        }
        if permissions::is_session_permission_allowed(&origin, &permission) {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(true);
            }
            return;
        }
        let host = Url::parse(&origin)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.to_string()))
            .unwrap_or_else(|| origin.clone());
        let label = match permission.as_str() {
            "location" => "location",
            "notifications" => "notifications",
            "camera" => "camera",
            "microphone" => "microphone",
            "clipboard" => "clipboard",
            "screen_capture" => "screen sharing",
            "autoplay" => "autoplay",
            "popups" => "pop-ups",
            _ => permission.as_str(),
        };
        let origin_for_cb = origin.clone();
        let perm_for_cb = permission.clone();
        let tx_for_cb = tx_cell.clone();
        request_site_permission_popover_on_main(
            tab_id,
            origin,
            host,
            permission.clone(),
            label.to_string(),
            Box::new(move |ok, remember| {
                if ok && !origin_for_cb.is_empty() {
                    permissions::mark_session_permission_allowed(&origin_for_cb, &perm_for_cb);
                    if remember {
                        save_site_permission(&origin_for_cb, &perm_for_cb, "allow");
                    }
                }
                if let Some(sender) = tx_for_cb.lock().unwrap().take() {
                    let _ = sender.send(ok);
                }
            }),
        );
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(false);
        }
    }
    rx
}

pub fn get_default_browser_status_native() -> DefaultBrowserStatus {
    let bundle_url = NSBundle::mainBundle().bundleURL();
    let bundle_path = bundle_url.path().map(|p| p.to_string()).unwrap_or_default();
    let is_bundled_app = bundle_path.ends_with(".app");

    let ws = NSWorkspace::sharedWorkspace();
    let probe = NSURL::URLWithString(&NSString::from_str("https://example.com"));
    let current_app_url = probe.and_then(|u| ws.URLForApplicationToOpenURL(&u));
    let current_path = current_app_url
        .as_ref()
        .and_then(|u| u.path())
        .map(|p| p.to_string());
    let current_default_name = current_path.as_ref().and_then(|p| {
        std::path::Path::new(p)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())
    });
    let is_default = is_bundled_app
        && current_path
            .as_deref()
            .map(|p| p.trim_end_matches('/') == bundle_path.trim_end_matches('/'))
            .unwrap_or(false);

    DefaultBrowserStatus {
        is_default,
        is_bundled_app,
        current_default_name,
    }
}

pub fn request_set_default_browser_native(
    app: &tauri::AppHandle,
) -> tokio::sync::oneshot::Receiver<Result<(), String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let bundle_url = NSBundle::mainBundle().bundleURL();
        let bundle_path = bundle_url.path().map(|p| p.to_string()).unwrap_or_default();
        if !bundle_path.ends_with(".app") {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(Err(
                    "Build and open Navigator.app to set it as your macOS default browser."
                        .to_string(),
                ));
            }
            return;
        }
        let ws = NSWorkspace::sharedWorkspace();
        let tx_done = tx_cell.clone();
        let block = RcBlock::new(move |err: *mut NSError| {
            let res = if err.is_null() {
                Ok(())
            } else {
                let msg = unsafe { (&*err).localizedDescription().to_string() };
                Err(msg)
            };
            if let Some(sender) = tx_done.lock().unwrap().take() {
                let _ = sender.send(res);
            }
        });
        ws.setDefaultApplicationAtURL_toOpenURLsWithScheme_completionHandler(
            &bundle_url,
            &NSString::from_str("http"),
            Some(&block),
        );
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(Err("Unable to schedule default browser request.".to_string()));
        }
    }
    rx
}

pub fn register_app_hide_observers<F: Fn() + Send + Sync + 'static>(on_hide: F) {
    let cb = Arc::new(on_hide);
    let center = NSNotificationCenter::defaultCenter();
    let queue = NSOperationQueue::mainQueue();
    for name in unsafe {
        [
            NSApplicationDidHideNotification,
            NSWindowDidMiniaturizeNotification,
        ]
    } {
        let cb_clone = cb.clone();
        let block = RcBlock::new(move |_notif: NonNull<NSNotification>| {
            cb_clone();
        });
        let token = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(name),
                None,
                Some(&queue),
                &block,
            )
        };
        HIDE_OBSERVERS.with(|list| list.borrow_mut().push(token));
    }
}


pub fn current_mouse_screen_pos_and_buttons_on_main() -> Option<(f64, f64, usize)> {
    let _mtm = MainThreadMarker::new()?;
    unsafe {
        let ns_event_cls = AnyClass::get(c"NSEvent")?;
        let pt: objc2_foundation::NSPoint = msg_send![ns_event_cls, mouseLocation];
        let buttons: usize = msg_send![ns_event_cls, pressedMouseButtons];
        let primary_h: f64 = AnyClass::get(c"NSScreen")
            .and_then(|scr_cls| {
                let screens: *mut AnyObject = msg_send![scr_cls, screens];
                if screens.is_null() {
                    return None;
                }
                let count: usize = msg_send![screens, count];
                if count == 0 {
                    return None;
                }
                let first: *mut AnyObject = msg_send![screens, objectAtIndex: 0usize];
                if first.is_null() {
                    return None;
                }
                let frame: objc2_foundation::NSRect = msg_send![first, frame];
                Some(frame.size.height)
            })
            .unwrap_or(900.0);
        Some((pt.x, primary_h - pt.y, buttons))
    }
}

pub fn current_mouse_screen_pos_and_buttons_native(
    app: &tauri::AppHandle,
) -> tokio::sync::oneshot::Receiver<Option<(f64, f64, usize)>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if let Some(res) = current_mouse_screen_pos_and_buttons_on_main() {
        let _ = tx.send(Some(res));
        return rx;
    }
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fb = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let res = current_mouse_screen_pos_and_buttons_on_main();
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(res);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fb.lock().unwrap().take() {
            let _ = sender.send(None);
        }
    }
    rx
}

pub fn activate_app_native(app: &tauri::AppHandle) {
    let _ = app.run_on_main_thread(|| {
        if let Some(mtm) = MainThreadMarker::new() {
            let ns_app = objc2_app_kit::NSApplication::sharedApplication(mtm);
            #[allow(deprecated)]
            ns_app.activateIgnoringOtherApps(true);
        }
    });
}

pub fn trash_file_native(path: &std::path::Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    unsafe {
        let Some(fm_cls) = AnyClass::get(c"NSFileManager") else {
            return std::fs::remove_file(path).map_err(|e| e.to_string());
        };
        let mgr: *mut AnyObject = msg_send![fm_cls, defaultManager];
        if mgr.is_null() {
            return std::fs::remove_file(path).map_err(|e| e.to_string());
        }
        let path_str = NSString::from_str(&path.to_string_lossy());
        let file_url = NSURL::fileURLWithPath_isDirectory(&path_str, path.is_dir());
        let mut err: *mut AnyObject = std::ptr::null_mut();
        let ok: Bool = msg_send![
            mgr,
            trashItemAtURL: &*file_url,
            resultingItemURL: std::ptr::null_mut::<*mut AnyObject>(),
            error: &mut err
        ];
        if ok.as_bool() {
            Ok(())
        } else {
            std::fs::remove_file(path).map_err(|e| e.to_string())
        }
    }
}
