use super::*;

pub(super) struct WbWebViewUIDelegateIvars {
    tab_id: String,
    original: Option<Retained<ProtocolObject<dyn WKUIDelegate>>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = WbWebViewUIDelegateIvars]
    pub(super) struct WbWebViewUIDelegate;

    unsafe impl NSObjectProtocol for WbWebViewUIDelegate {}

    #[allow(non_snake_case)]
    unsafe impl WKUIDelegate for WbWebViewUIDelegate {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        unsafe fn webView_createWebViewWithConfiguration_forNavigationAction_windowFeatures(
            &self,
            web_view: &WKWebView,
            configuration: &WKWebViewConfiguration,
            navigation_action: &WKNavigationAction,
            window_features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            let nav_type = navigation_action.navigationType();
            let target_url_str = navigation_action
                .request()
                .URL()
                .and_then(|u| u.absoluteString())
                .map(|s| s.to_string())
                .unwrap_or_default();
            let has_popup_size =
                window_features.width().is_some() || window_features.height().is_some();

            let mut block_popup = false;

            // Block script-initiated blank popunders (window.open("", "_blank")) without popup size.
            if target_url_str.is_empty() || target_url_str.starts_with("about:") {
                if !has_popup_size {
                    block_popup = true;
                }
            } else if let Ok(parsed_target) = Url::parse(&target_url_str) {
                let is_http = matches!(parsed_target.scheme(), "http" | "https");
                if is_http && !crate::should_allow_popup_window(&parsed_target, has_popup_size) {
                    let main_url = web_view
                        .URL()
                        .and_then(|u| u.absoluteString())
                        .and_then(|s| Url::parse(&s.to_string()).ok());
                    let source_frame = navigation_action.sourceFrame();
                    let (source_is_main, frame_url) = if let Some(f) = source_frame.as_deref() {
                        let url = f
                            .request()
                            .URL()
                            .and_then(|u| u.absoluteString())
                            .and_then(|s| Url::parse(&s.to_string()).ok());
                        (f.isMainFrame(), url)
                    } else {
                        (true, None)
                    };

                    let same_as_main = main_url
                        .as_ref()
                        .map(|m| is_same_site_url(m, &parsed_target))
                        .unwrap_or(false);
                    let same_as_frame = frame_url
                        .as_ref()
                        .map(|f| is_same_site_url(f, &parsed_target))
                        .unwrap_or(false);

                    // Consult per-site "popups" override: "allow" permits script popups on this origin.
                    let popup_allowed_for_origin = main_url
                        .as_ref()
                        .and_then(|u| {
                            let origin = u.origin().ascii_serialization();
                            (origin != "null").then_some(origin)
                        })
                        .and_then(|origin| lookup_saved_site_permission(&origin, "popups"))
                        .is_some_and(|dec| dec == "allow");

                    // Block cross-site script-triggered popunders (e.g. window.open on video click)
                    // and cross-site popups spawned from third-party subframes (e.g. embedded players).
                    if !popup_allowed_for_origin
                        && (!same_as_main && !same_as_frame)
                        && (nav_type != WKNavigationType::LinkActivated || !source_is_main)
                    {
                        block_popup = true;
                    }
                }
            }

            if block_popup {
                None
            } else if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:)) {
                    WKUIDelegate::webView_createWebViewWithConfiguration_forNavigationAction_windowFeatures(
                        &**orig,
                        web_view,
                        configuration,
                        navigation_action,
                        window_features,
                    )
                } else {
                    None
                }
            } else {
                None
            }
        }

        #[unsafe(method(webViewDidClose:))]
        unsafe fn webViewDidClose(&self, web_view: &WKWebView) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webViewDidClose:)) {
                    WKUIDelegate::webViewDidClose(&**orig, web_view);
                }
            }
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        unsafe fn webView_runOpenPanelWithParameters_initiatedByFrame_completionHandler(
            &self,
            web_view: &WKWebView,
            parameters: &WKOpenPanelParameters,
            frame: &WKFrameInfo,
            completion_handler: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:)) {
                    WKUIDelegate::webView_runOpenPanelWithParameters_initiatedByFrame_completionHandler(
                        &**orig,
                        web_view,
                        parameters,
                        frame,
                        completion_handler,
                    );
                    return;
                }
            }
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        unsafe fn webView_runJavaScriptAlertPanelWithMessage_initiatedByFrame_completionHandler(
            &self,
            _web_view: &WKWebView,
            message: &NSString,
            frame: &WKFrameInfo,
            completion_handler: &DynBlock<dyn Fn()>,
        ) {
            if let Some(mtm) = MainThreadMarker::new() {
                let alert = make_js_alert(mtm, frame, message);
                alert.addButtonWithTitle(&NSString::from_str("OK"));
                let _ = alert.runModal();
            }
            completion_handler.call(());
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        unsafe fn webView_runJavaScriptConfirmPanelWithMessage_initiatedByFrame_completionHandler(
            &self,
            _web_view: &WKWebView,
            message: &NSString,
            frame: &WKFrameInfo,
            completion_handler: &DynBlock<dyn Fn(Bool)>,
        ) {
            let confirmed = if let Some(mtm) = MainThreadMarker::new() {
                let alert = make_js_alert(mtm, frame, message);
                alert.addButtonWithTitle(&NSString::from_str("OK"));
                alert.addButtonWithTitle(&NSString::from_str("Cancel"));
                alert.runModal() == NSAlertFirstButtonReturn
            } else {
                false
            };
            completion_handler.call((Bool::new(confirmed),));
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        unsafe fn webView_runJavaScriptTextInputPanelWithPrompt_defaultText_initiatedByFrame_completionHandler(
            &self,
            _web_view: &WKWebView,
            prompt: &NSString,
            default_text: Option<&NSString>,
            frame: &WKFrameInfo,
            completion_handler: &DynBlock<dyn Fn(*mut NSString)>,
        ) {
            if let Some(mtm) = MainThreadMarker::new() {
                let alert = make_js_alert(mtm, frame, prompt);
                alert.addButtonWithTitle(&NSString::from_str("OK"));
                alert.addButtonWithTitle(&NSString::from_str("Cancel"));
                let input = NSTextField::initWithFrame(
                    mtm.alloc(),
                    NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(280.0, 24.0)),
                );
                if let Some(default_val) = default_text {
                    input.setStringValue(default_val);
                }
                let input_view: &NSView = input.as_ref();
                alert.setAccessoryView(Some(input_view));
                alert.layout();
                let input_responder: &NSResponder = input.as_ref();
                let _ = alert.window().makeFirstResponder(Some(input_responder));
                if alert.runModal() == NSAlertFirstButtonReturn {
                    let val = input.stringValue();
                    completion_handler.call((Retained::as_ptr(&val) as *mut NSString,));
                    return;
                }
            }
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        unsafe fn webView_requestMediaCapturePermissionForOrigin_initiatedByFrame_type_decisionHandler(
            &self,
            _web_view: &WKWebView,
            origin: &WKSecurityOrigin,
            _frame: &WKFrameInfo,
            capture_type: WKMediaCaptureType,
            decision_handler: &DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            let cam_ask = ALLOW_CAMERA_PROMPT.load(Ordering::SeqCst);
            let mic_ask = ALLOW_MIC_PROMPT.load(Ordering::SeqCst);
            let (origin_key, display_host) = format_wk_origin(origin);

            let (perms, perm_key, label, wants_cam, wants_mic): (
                Vec<(&str, bool)>,
                &str,
                &str,
                bool,
                bool,
            ) = if capture_type == WKMediaCaptureType::Camera {
                (vec![("camera", cam_ask)], "camera", "camera", true, false)
            } else if capture_type == WKMediaCaptureType::Microphone {
                (
                    vec![("microphone", mic_ask)],
                    "microphone",
                    "microphone",
                    false,
                    true,
                )
            } else {
                (
                    vec![("camera", cam_ask), ("microphone", mic_ask)],
                    "camera+microphone",
                    "camera and microphone",
                    true,
                    true,
                )
            };

            let Some(mtm) = MainThreadMarker::new() else {
                decision_handler.call((WKPermissionDecision::Deny,));
                return;
            };
            let guard = WkDecisionGuard::new(decision_handler.copy());
            match check_site_permissions_without_prompt(&origin_key, &perms) {
                Some(false) => {
                    guard.finish(WKPermissionDecision::Deny);
                }
                Some(true) => {
                    permissions::ensure_os_media_access_on_main(
                        mtm,
                        wants_cam,
                        wants_mic,
                        Box::new(move |os_ok| {
                            guard.finish(if os_ok {
                                WKPermissionDecision::Grant
                            } else {
                                WKPermissionDecision::Deny
                            });
                        }),
                    );
                }
                None => {
                    let tab_id = Some(self.ivars().tab_id.clone());
                    let perm_names: Vec<&'static str> = perms.iter().map(|(p, _)| *p).collect();
                    let origin_for_cb = origin_key.clone();
                    request_site_permission_popover_on_main(
                        tab_id,
                        origin_key,
                        display_host,
                        perm_key.to_string(),
                        label.to_string(),
                        Box::new(move |allowed, remember| {
                            if !allowed {
                                guard.finish(WKPermissionDecision::Deny);
                                return;
                            }
                            record_site_permission_grant(&origin_for_cb, &perm_names, remember);
                            if let Some(mtm_now) = MainThreadMarker::new() {
                                permissions::ensure_os_media_access_on_main(
                                    mtm_now,
                                    wants_cam,
                                    wants_mic,
                                    Box::new(move |os_ok| {
                                        guard.finish(if os_ok {
                                            WKPermissionDecision::Grant
                                        } else {
                                            WKPermissionDecision::Deny
                                        });
                                    }),
                                );
                            } else {
                                guard.finish(WKPermissionDecision::Deny);
                            }
                        }),
                    );
                }
            }
        }

        #[unsafe(method(webView:requestDeviceOrientationAndMotionPermissionForOrigin:initiatedByFrame:decisionHandler:))]
        unsafe fn webView_requestDeviceOrientationAndMotionPermissionForOrigin_initiatedByFrame_decisionHandler(
            &self,
            _web_view: &WKWebView,
            _origin: &WKSecurityOrigin,
            _frame: &WKFrameInfo,
            decision_handler: &DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            decision_handler.call((WKPermissionDecision::Deny,));
        }
    }

    impl WbWebViewUIDelegate {
        #[allow(non_snake_case)]
        #[unsafe(method(webView:requestGeolocationPermissionForOrigin:initiatedByFrame:decisionHandler:))]
        unsafe fn webView_requestGeolocationPermissionForOrigin_initiatedByFrame_decisionHandler(
            &self,
            _web_view: &WKWebView,
            origin: &WKSecurityOrigin,
            _frame: &WKFrameInfo,
            decision_handler: &DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            let loc_ask = ALLOW_LOCATION_PROMPT.load(Ordering::SeqCst);
            let (origin_key, display_host) = format_wk_origin(origin);
            let Some(mtm) = MainThreadMarker::new() else {
                decision_handler.call((WKPermissionDecision::Deny,));
                return;
            };
            let guard = WkDecisionGuard::new(decision_handler.copy());
            match check_site_permissions_without_prompt(&origin_key, &[("location", loc_ask)]) {
                Some(false) => guard.finish(WKPermissionDecision::Deny),
                Some(true) => {
                    let ok = permissions::ensure_os_location_access_on_main(mtm);
                    guard.finish(if ok {
                        WKPermissionDecision::Grant
                    } else {
                        WKPermissionDecision::Deny
                    });
                }
                None => {
                    let tab_id = Some(self.ivars().tab_id.clone());
                    let origin_for_cb = origin_key.clone();
                    request_site_permission_popover_on_main(
                        tab_id,
                        origin_key,
                        display_host,
                        "location".to_string(),
                        "location".to_string(),
                        Box::new(move |allowed, remember| {
                            if !allowed {
                                guard.finish(WKPermissionDecision::Deny);
                                return;
                            }
                            record_site_permission_grant(&origin_for_cb, &["location"], remember);
                            let ok = MainThreadMarker::new()
                                .map(|m| permissions::ensure_os_location_access_on_main(m))
                                .unwrap_or(false);
                            guard.finish(if ok {
                                WKPermissionDecision::Grant
                            } else {
                                WKPermissionDecision::Deny
                            });
                        }),
                    );
                }
            }
        }

        #[allow(non_snake_case)]
        #[unsafe(method(_webView:requestGeolocationPermissionForOrigin:initiatedByFrame:decisionHandler:))]
        unsafe fn _webView_requestGeolocationPermissionForOrigin_initiatedByFrame_decisionHandler(
            &self,
            _web_view: &WKWebView,
            origin: &WKSecurityOrigin,
            _frame: &WKFrameInfo,
            decision_handler: &DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            let loc_ask = ALLOW_LOCATION_PROMPT.load(Ordering::SeqCst);
            let (origin_key, display_host) = format_wk_origin(origin);
            let Some(mtm) = MainThreadMarker::new() else {
                decision_handler.call((WKPermissionDecision::Deny,));
                return;
            };
            let guard = WkDecisionGuard::new(decision_handler.copy());
            match check_site_permissions_without_prompt(&origin_key, &[("location", loc_ask)]) {
                Some(false) => guard.finish(WKPermissionDecision::Deny),
                Some(true) => {
                    let ok = permissions::ensure_os_location_access_on_main(mtm);
                    guard.finish(if ok {
                        WKPermissionDecision::Grant
                    } else {
                        WKPermissionDecision::Deny
                    });
                }
                None => {
                    let tab_id = Some(self.ivars().tab_id.clone());
                    let origin_for_cb = origin_key.clone();
                    request_site_permission_popover_on_main(
                        tab_id,
                        origin_key,
                        display_host,
                        "location".to_string(),
                        "location".to_string(),
                        Box::new(move |allowed, remember| {
                            if !allowed {
                                guard.finish(WKPermissionDecision::Deny);
                                return;
                            }
                            record_site_permission_grant(&origin_for_cb, &["location"], remember);
                            let ok = MainThreadMarker::new()
                                .map(|m| permissions::ensure_os_location_access_on_main(m))
                                .unwrap_or(false);
                            guard.finish(if ok {
                                WKPermissionDecision::Grant
                            } else {
                                WKPermissionDecision::Deny
                            });
                        }),
                    );
                }
            }
        }

        #[allow(non_snake_case)]
        #[unsafe(method(_webView:requestGeolocationPermissionForFrame:decisionHandler:))]
        unsafe fn _webView_requestGeolocationPermissionForFrame_decisionHandler(
            &self,
            _web_view: &WKWebView,
            frame: &WKFrameInfo,
            decision_handler: &DynBlock<dyn Fn(Bool)>,
        ) {
            let loc_ask = ALLOW_LOCATION_PROMPT.load(Ordering::SeqCst);
            let origin = frame.securityOrigin();
            let (origin_key, display_host) = format_wk_origin(&origin);
            let Some(mtm) = MainThreadMarker::new() else {
                decision_handler.call((Bool::NO,));
                return;
            };
            let guard = BoolDecisionGuard::new(decision_handler.copy());
            match check_site_permissions_without_prompt(&origin_key, &[("location", loc_ask)]) {
                Some(false) => guard.finish(false),
                Some(true) => {
                    guard.finish(permissions::ensure_os_location_access_on_main(mtm));
                }
                None => {
                    let tab_id = Some(self.ivars().tab_id.clone());
                    let origin_for_cb = origin_key.clone();
                    request_site_permission_popover_on_main(
                        tab_id,
                        origin_key,
                        display_host,
                        "location".to_string(),
                        "location".to_string(),
                        Box::new(move |allowed, remember| {
                            if !allowed {
                                guard.finish(false);
                                return;
                            }
                            record_site_permission_grant(&origin_for_cb, &["location"], remember);
                            let ok = MainThreadMarker::new()
                                .map(|m| permissions::ensure_os_location_access_on_main(m))
                                .unwrap_or(false);
                            guard.finish(ok);
                        }),
                    );
                }
            }
        }

        #[allow(non_snake_case)]
        #[unsafe(method(_webView:requestNotificationPermissionForSecurityOrigin:decisionHandler:))]
        unsafe fn _webView_requestNotificationPermissionForSecurityOrigin_decisionHandler(
            &self,
            _web_view: &WKWebView,
            origin: &WKSecurityOrigin,
            decision_handler: &DynBlock<dyn Fn(Bool)>,
        ) {
            let notif_ask = ALLOW_NOTIFICATIONS_PROMPT.load(Ordering::SeqCst);
            let (origin_key, display_host) = format_wk_origin(origin);
            let Some(mtm) = MainThreadMarker::new() else {
                decision_handler.call((Bool::NO,));
                return;
            };
            let guard = BoolDecisionGuard::new(decision_handler.copy());
            match check_site_permissions_without_prompt(&origin_key, &[("notifications", notif_ask)]) {
                Some(false) => guard.finish(false),
                Some(true) => {
                    permissions::ensure_os_notification_access_on_main(
                        mtm,
                        Box::new(move |os_ok| {
                            guard.finish(os_ok);
                        }),
                    );
                }
                None => {
                    let tab_id = Some(self.ivars().tab_id.clone());
                    let origin_for_cb = origin_key.clone();
                    request_site_permission_popover_on_main(
                        tab_id,
                        origin_key,
                        display_host,
                        "notifications".to_string(),
                        "notifications".to_string(),
                        Box::new(move |allowed, remember| {
                            if !allowed {
                                guard.finish(false);
                                return;
                            }
                            record_site_permission_grant(&origin_for_cb, &["notifications"], remember);
                            if let Some(mtm_now) = MainThreadMarker::new() {
                                permissions::ensure_os_notification_access_on_main(
                                    mtm_now,
                                    Box::new(move |os_ok| {
                                        guard.finish(os_ok);
                                    }),
                                );
                            } else {
                                guard.finish(false);
                            }
                        }),
                    );
                }
            }
        }

        #[allow(non_snake_case)]
        #[unsafe(method(_webView:queryPermission:forOrigin:completionHandler:))]
        unsafe fn _webView_queryPermission_forOrigin_completionHandler(
            &self,
            _web_view: &WKWebView,
            name: &NSString,
            origin: &WKSecurityOrigin,
            completion_handler: &DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            let (origin_key, _) = format_wk_origin(origin);
            let norm = permissions::normalize_perm_key(&name.to_string());
            let decision = match norm {
                "camera" => evaluate_site_permission_decision(
                    &origin_key,
                    "camera",
                    ALLOW_CAMERA_PROMPT.load(Ordering::SeqCst),
                ),
                "microphone" => evaluate_site_permission_decision(
                    &origin_key,
                    "microphone",
                    ALLOW_MIC_PROMPT.load(Ordering::SeqCst),
                ),
                "location" => evaluate_site_permission_decision(
                    &origin_key,
                    "location",
                    ALLOW_LOCATION_PROMPT.load(Ordering::SeqCst),
                ),
                "notifications" => evaluate_site_permission_decision(
                    &origin_key,
                    "notifications",
                    ALLOW_NOTIFICATIONS_PROMPT.load(Ordering::SeqCst),
                ),
                _ => WKPermissionDecision::Prompt,
            };
            completion_handler.call((decision,));
        }
    }
);

impl WbWebViewUIDelegate {
    pub(super) fn new(
        mtm: MainThreadMarker,
        tab_id: String,
        original: Option<Retained<ProtocolObject<dyn WKUIDelegate>>>,
    ) -> Retained<Self> {
        let alloc = mtm
            .alloc::<WbWebViewUIDelegate>()
            .set_ivars(WbWebViewUIDelegateIvars { tab_id, original });
        unsafe { msg_send![super(alloc), init] }
    }
}

unsafe fn make_js_alert(
    mtm: MainThreadMarker,
    frame: &WKFrameInfo,
    body: &NSString,
) -> Retained<NSAlert> {
    let host = frame
        .securityOrigin()
        .host()
        .to_string();
    let clean_host = host.trim();
    let title = if clean_host.is_empty()
        || clean_host == "127.0.0.1"
        || clean_host == "localhost"
    {
        "Navigator".to_string()
    } else {
        format!("{clean_host} says")
    };
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(&NSString::from_str(&title));
    alert.setInformativeText(body);
    alert
}
