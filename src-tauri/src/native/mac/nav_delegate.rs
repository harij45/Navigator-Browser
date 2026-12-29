use super::*;

pub(super) struct WbWebViewNavigationDelegateIvars {
    label: String,
    original: Option<Retained<ProtocolObject<dyn WKNavigationDelegate>>>,
    crash_recoveries: RefCell<(u32, std::time::Instant)>,
    sw_recoveries: RefCell<(u32, std::time::Instant)>,
    last_main_url: RefCell<Option<String>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = WbWebViewNavigationDelegateIvars]
    pub(super) struct WbWebViewNavigationDelegate;

    unsafe impl NSObjectProtocol for WbWebViewNavigationDelegate {}

    #[allow(non_snake_case)]
    unsafe impl WKNavigationDelegate for WbWebViewNavigationDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        unsafe fn webView_decidePolicyForNavigationAction_decisionHandler(
            &self,
            web_view: &WKWebView,
            navigation_action: &WKNavigationAction,
            decision_handler: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            let should_download = navigation_action
                .respondsToSelector(sel!(shouldPerformDownload))
                && navigation_action.shouldPerformDownload();
            let nav_type = navigation_action.navigationType();

            let is_main_frame = navigation_action
                .targetFrame()
                .map(|f| f.isMainFrame())
                .unwrap_or(false);
            let action_url = navigation_action
                .request()
                .URL()
                .and_then(|u| u.absoluteString())
                .map(|s| s.to_string())
                .unwrap_or_default();

            if is_main_frame
                && (action_url.starts_with("http://")
                    || action_url.starts_with("https://")
                    || action_url.starts_with("webkit-extension://")
                    || action_url.starts_with("safari-web-extension://"))
            {
                *self.ivars().last_main_url.borrow_mut() = Some(action_url.clone());
            }

            // Handle Safe Browsing warning "Go Back to Safety" button.
            if action_url.starts_with("navigator-sb-back://") {
                if web_view.canGoBack() {
                    let _ = web_view.goBack();
                } else if let Some(ns_blank) = NSURL::URLWithString(&NSString::from_str("about:blank")) {
                    let req = NSURLRequest::requestWithURL(&ns_blank);
                    let _ = web_view.loadRequest(&req);
                }
                decision_handler.call((WKNavigationActionPolicy::Cancel,));
                return;
            }

            // Handle Safe Browsing warning "Visit anyway (unsafe)" override link.
            if let Some(encoded_target) = action_url.strip_prefix("navigator-sb-allow://") {
                let decoded = percent_encoding::percent_decode_str(encoded_target)
                    .decode_utf8_lossy()
                    .to_string();
                if let Ok(parsed) = Url::parse(&decoded) {
                    if matches!(parsed.scheme(), "http" | "https") {
                        if let Some(host) = parsed.host_str() {
                            crate::safebrowsing::allow_host_for_session(host);
                        }
                        if let Some(ns_url) =
                            NSURL::URLWithString(&NSString::from_str(parsed.as_str()))
                        {
                            let req = NSURLRequest::requestWithURL(&ns_url);
                            let _ = web_view.loadRequest(&req);
                        }
                    }
                }
                decision_handler.call((WKNavigationActionPolicy::Cancel,));
                return;
            }

            // Handle HTTPS-Only Mode "Continue to HTTP Site" opt-in link.
            if let Some(encoded_http) = action_url.strip_prefix("navigator-https-allow://") {
                let decoded = percent_encoding::percent_decode_str(encoded_http)
                    .decode_utf8_lossy()
                    .to_string();
                if let Ok(parsed) = Url::parse(&decoded) {
                    if parsed.scheme() == "http" {
                        if let Some(host) = parsed.host_str() {
                            https_http_exceptions()
                                .lock()
                                .unwrap()
                                .insert(host.to_ascii_lowercase());
                        }
                        https_upgrade_attempts()
                            .lock()
                            .unwrap()
                            .remove(&self.ivars().label);
                        if let Some(ns_url) = NSURL::URLWithString(&NSString::from_str(parsed.as_str())) {
                            let req = NSURLRequest::requestWithURL(&ns_url);
                            let _ = web_view.loadRequest(&req);
                        }
                    }
                }
                decision_handler.call((WKNavigationActionPolicy::Cancel,));
                return;
            }

            // Always allow WebKit extension scheme and local file:// navigations (e.g.
            // built-in PDF viewer tabs) directly so wry/Tauri's default navigation
            // delegate never rejects them.
            if action_url.starts_with("webkit-extension://")
                || action_url.starts_with("safari-web-extension://")
                || action_url.starts_with("file://")
            {
                decision_handler.call((WKNavigationActionPolicy::Allow,));
                return;
            }

            // Tracking parameter stripping for top-level GET navigations (with 2s loop guard).
            if is_main_frame
                && is_strip_tracking_params_enabled()
                && (action_url.starts_with("http://") || action_url.starts_with("https://"))
            {
                let is_get = navigation_action
                    .request()
                    .HTTPMethod()
                    .map(|m| m.to_string().eq_ignore_ascii_case("GET"))
                    .unwrap_or(true);
                if is_get {
                    if let Some(cleaned) = crate::url_clean::strip_tracking_params(&action_url) {
                        static CLEAN_RECENT: std::sync::OnceLock<
                            Mutex<HashMap<String, (String, std::time::Instant)>>,
                        > = std::sync::OnceLock::new();
                        let map = CLEAN_RECENT.get_or_init(|| Mutex::new(HashMap::new()));
                        let mut guard = map.lock().unwrap();
                        let recently_redirected = guard
                            .get(&self.ivars().label)
                            .is_some_and(|(u, ts)| u == &cleaned && ts.elapsed().as_secs() < 2);
                        if !recently_redirected {
                            guard.insert(
                                self.ivars().label.clone(),
                                (cleaned.clone(), std::time::Instant::now()),
                            );
                            drop(guard);
                            if let Some(ns_url) =
                                NSURL::URLWithString(&NSString::from_str(&cleaned))
                            {
                                let req = NSURLRequest::requestWithURL(&ns_url);
                                let _ = web_view.loadRequest(&req);
                                decision_handler.call((WKNavigationActionPolicy::Cancel,));
                                return;
                            }
                        }
                    }
                }
            }

            // Phishing / Malware Safe Browsing: check top-level navigations locally before loading.
            if is_main_frame
                && (action_url.starts_with("http://") || action_url.starts_with("https://"))
            {
                if let Some(verdict) = crate::safebrowsing::check_navigation_url(&action_url) {
                    let html =
                        crate::safebrowsing::build_safe_browsing_warning_html(&action_url, &verdict);
                    let ns_html = NSString::from_str(&html);
                    let base = NSURL::URLWithString(&NSString::from_str(&action_url));
                    let _ = web_view.loadHTMLString_baseURL(&ns_html, base.as_deref());
                    decision_handler.call((WKNavigationActionPolicy::Cancel,));
                    return;
                }
            }

            // HTTPS-Only Mode: automatically upgrade top-level HTTP navigations for non-local hosts.
            if is_main_frame
                && HTTPS_ONLY_ENABLED.load(Ordering::SeqCst)
                && action_url.starts_with("http://")
            {
                if let Ok(mut parsed) = Url::parse(&action_url) {
                    if let Some(host) = parsed.host_str() {
                        let host_lower = host.to_ascii_lowercase();
                        let allowed = is_local_or_private_host(&host_lower)
                            || https_http_exceptions().lock().unwrap().contains(&host_lower);
                        if !allowed {
                            let orig_http = action_url.clone();
                            let _ = parsed.set_scheme("https");
                            if let Some(ns_url) =
                                NSURL::URLWithString(&NSString::from_str(parsed.as_str()))
                            {
                                https_upgrade_attempts()
                                    .lock()
                                    .unwrap()
                                    .insert(self.ivars().label.clone(), orig_http);
                                let req = NSURLRequest::requestWithURL(&ns_url);
                                let _ = web_view.loadRequest(&req);
                                decision_handler.call((WKNavigationActionPolicy::Cancel,));
                                return;
                            }
                        }
                    }
                }
            }

            // Only honor shouldPerformDownload on explicit user link clicks (<a download>).
            // Programmatic loads (URL bar), reloads, and redirects should never silently
            // hijack a webpage into an HTML download.
            if should_download {
                if nav_type != WKNavigationType::LinkActivated {
                    decision_handler.call((WKNavigationActionPolicy::Allow,));
                    return;
                }
                let act_url = navigation_action
                    .request()
                    .URL()
                    .and_then(|u| u.absoluteString())
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                if act_url.starts_with("http://") || act_url.starts_with("https://") {
                    let referer = web_view
                        .URL()
                        .and_then(|u| u.absoluteString())
                        .map(|s| s.to_string());
                    if notify_http_download(
                        &self.ivars().label,
                        &act_url,
                        None,
                        referer,
                        is_main_frame,
                    ) {
                        decision_handler.call((WKNavigationActionPolicy::Cancel,));
                        return;
                    }
                }
            }

            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:decidePolicyForNavigationAction:decisionHandler:)) {
                    WKNavigationDelegate::webView_decidePolicyForNavigationAction_decisionHandler(
                        &**orig,
                        web_view,
                        navigation_action,
                        decision_handler,
                    );
                    return;
                }
            }
            decision_handler.call((WKNavigationActionPolicy::Allow,));
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        unsafe fn webView_decidePolicyForNavigationResponse_decisionHandler(
            &self,
            web_view: &WKWebView,
            navigation_response: &WKNavigationResponse,
            decision_handler: &DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            let can_show = navigation_response.canShowMIMEType();
            let is_main = navigation_response.isForMainFrame();
            // WebKit on macOS can deliver a nil -[WKNavigationResponse response] with
            // canShowMIMEType == false when a site's Service Worker (e.g. YouTube sw.js)
            // intercepts a navigation. Read it as Option so we never panic or convert the
            // page into a download, and self-heal by purging stale Service Worker
            // registrations and reloading once.
            let resp_opt: Option<Retained<NSURLResponse>> =
                msg_send![navigation_response, response];
            let Some(resp) = resp_opt else {
                decision_handler.call((WKNavigationResponsePolicy::Cancel,));
                if is_main {
                    let should_recover = {
                        let mut st = self.ivars().sw_recoveries.borrow_mut();
                        let now = std::time::Instant::now();
                        if now.duration_since(st.1) > std::time::Duration::from_secs(15) {
                            st.0 = 0;
                            st.1 = now;
                        }
                        if st.0 < 1 {
                            st.0 += 1;
                            true
                        } else {
                            false
                        }
                    };
                    if should_recover {
                        let target_url = self
                            .ivars()
                            .last_main_url
                            .borrow()
                            .clone()
                            .or_else(|| {
                                web_view
                                    .URL()
                                    .and_then(|u| u.absoluteString())
                                    .map(|s| s.to_string())
                                    .filter(|u| {
                                        u.starts_with("http://") || u.starts_with("https://")
                                    })
                            });
                        let target_host = target_url
                            .as_deref()
                            .and_then(|u| Url::parse(u).ok())
                            .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                            .unwrap_or_default();
                        let wk_retained = web_view.retain();
                        let store = web_view.configuration().websiteDataStore();
                        let sw_types = NSSet::setWithArray(&NSArray::from_slice(&[
                            WKWebsiteDataTypeServiceWorkerRegistrations,
                        ]));
                        let reload_target = target_url.clone();
                        let store_for_remove = store.clone();
                        let types_for_remove = sw_types.clone();
                        let fetch_block = RcBlock::new(
                            move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
                                let arr = records.as_ref();
                                let mut matched: Vec<Retained<WKWebsiteDataRecord>> = Vec::new();
                                if !target_host.is_empty() {
                                    for i in 0..arr.count() {
                                        let rec = arr.objectAtIndex(i);
                                        let name = rec.displayName().to_string().to_ascii_lowercase();
                                        if target_host == name
                                            || target_host.ends_with(&format!(".{name}"))
                                        {
                                            matched.push(rec);
                                        }
                                    }
                                }
                                let wk_after = wk_retained.clone();
                                let url_after = reload_target.clone();
                                let done_block = RcBlock::new(move || {
                                    if let Some(url_str) = url_after.as_deref() {
                                        if let Some(ns_url) =
                                            NSURL::URLWithString(&NSString::from_str(url_str))
                                        {
                                            let req = NSURLRequest::requestWithURL(&ns_url);
                                            let _ = wk_after.loadRequest(&req);
                                            return;
                                        }
                                    }
                                    let _ = wk_after.reloadFromOrigin();
                                });
                                if !matched.is_empty() {
                                    let refs: Vec<&WKWebsiteDataRecord> =
                                        matched.iter().map(|r| &**r).collect();
                                    let to_remove = NSArray::from_slice(&refs);
                                    store_for_remove
                                        .removeDataOfTypes_forDataRecords_completionHandler(
                                            &types_for_remove,
                                            &to_remove,
                                            &done_block,
                                        );
                                } else {
                                    let since = NSDate::distantPast();
                                    store_for_remove
                                        .removeDataOfTypes_modifiedSince_completionHandler(
                                            &types_for_remove,
                                            &since,
                                            &done_block,
                                        );
                                }
                            },
                        );
                        store.fetchDataRecordsOfTypes_completionHandler(&sw_types, &fetch_block);
                    } else {
                        notify_navigation_idle(&self.ivars().label);
                    }
                }
                return;
            };
            let resp_url_str = resp
                .URL()
                .and_then(|u| u.absoluteString())
                .map(|s| s.to_string())
                .unwrap_or_default();
            if resp_url_str.starts_with("webkit-extension://")
                || resp_url_str.starts_with("safari-web-extension://")
            {
                decision_handler.call((WKNavigationResponsePolicy::Allow,));
                return;
            }

            let mime_raw = resp.MIMEType().map(|s| s.to_string()).unwrap_or_default();
            let mime_base = mime_raw
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let expected_len = resp.expectedContentLength();

            let (status_code, is_attachment) =
                if let Some(http) = resp.downcast_ref::<NSHTTPURLResponse>() {
                    let cd = http
                        .valueForHTTPHeaderField(&NSString::from_str("Content-Disposition"))
                        .map(|s| s.to_string())
                        .unwrap_or_default();
                    let attachment = cd
                        .split(';')
                        .next()
                        .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("attachment"));
                    (http.statusCode(), attachment)
                } else {
                    (200, false)
                };

            // 1. Never convert HTTP redirects (e.g. youtube.com 301 application/binary)
            //    or empty/error responses into downloads.
            if (300..400).contains(&status_code)
                || status_code == 204
                || status_code == 205
                || status_code >= 400
            {
                decision_handler.call((WKNavigationResponsePolicy::Allow,));
                return;
            }

            // 2. Explicit Content-Disposition: attachment on a 2xx response -> download.
            if is_attachment {
                let resp_url = resp
                    .URL()
                    .and_then(|u| u.absoluteString())
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                if resp_url.starts_with("http://") || resp_url.starts_with("https://") {
                    let suggested = resp.suggestedFilename().map(|s| s.to_string());
                    let referer = web_view
                        .URL()
                        .and_then(|u| u.absoluteString())
                        .map(|s| s.to_string());
                    if notify_http_download(
                        &self.ivars().label,
                        &resp_url,
                        suggested,
                        referer,
                        is_main,
                    ) {
                        decision_handler.call((WKNavigationResponsePolicy::Cancel,));
                        return;
                    }
                }
                decision_handler.call((WKNavigationResponsePolicy::Download,));
                return;
            }

            // 3. Always display HTML documents unless explicitly marked as attachment.
            if matches!(mime_base.as_str(), "text/html" | "application/xhtml+xml") {
                if is_main {
                    set_tab_pdf_mime(&self.ivars().label, false);
                }
                decision_handler.call((WKNavigationResponsePolicy::Allow,));
                return;
            }

            // 3b. Render PDFs inline via WebKit's built-in PDF viewer unless marked attachment.
            if matches!(
                mime_base.as_str(),
                "application/pdf" | "application/x-pdf" | "text/pdf"
            ) {
                if is_main {
                    set_tab_pdf_mime(&self.ivars().label, true);
                }
                decision_handler.call((WKNavigationResponsePolicy::Allow,));
                return;
            }

            // 4. Non-displayable MIME types -> download for main-frame navigations, but never
            //    convert non-attachment hidden subframe probes (e.g. Google/YouTube RPC/binary
            //    iframes) or zero-byte probes into spurious file downloads.
            if !can_show {
                let is_probe_mime = matches!(
                    mime_base.as_str(),
                    "application/binary"
                        | "application/json"
                        | "application/javascript"
                        | "text/javascript"
                        | "application/x-javascript"
                        | "application/x-protobuf"
                        | "text/event-stream"
                        | ""
                );
                if (!is_main && (is_probe_mime || expected_len == 0))
                    || (mime_base == "application/binary" && expected_len == 0)
                {
                    decision_handler.call((WKNavigationResponsePolicy::Cancel,));
                    return;
                }
                let resp_url = resp
                    .URL()
                    .and_then(|u| u.absoluteString())
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                if resp_url.starts_with("http://") || resp_url.starts_with("https://") {
                    let suggested = resp.suggestedFilename().map(|s| s.to_string());
                    let referer = web_view
                        .URL()
                        .and_then(|u| u.absoluteString())
                        .map(|s| s.to_string());
                    if notify_http_download(
                        &self.ivars().label,
                        &resp_url,
                        suggested,
                        referer,
                        is_main,
                    ) {
                        decision_handler.call((WKNavigationResponsePolicy::Cancel,));
                        return;
                    }
                }
                decision_handler.call((WKNavigationResponsePolicy::Download,));
                return;
            }

            decision_handler.call((WKNavigationResponsePolicy::Allow,));
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        unsafe fn webView_didStartProvisionalNavigation(
            &self,
            web_view: &WKWebView,
            navigation: Option<&WKNavigation>,
        ) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:didStartProvisionalNavigation:)) {
                    WKNavigationDelegate::webView_didStartProvisionalNavigation(
                        &**orig,
                        web_view,
                        navigation,
                    );
                }
            }
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        unsafe fn webView_didCommitNavigation(
            &self,
            web_view: &WKWebView,
            navigation: Option<&WKNavigation>,
        ) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:didCommitNavigation:)) {
                    WKNavigationDelegate::webView_didCommitNavigation(
                        &**orig,
                        web_view,
                        navigation,
                    );
                }
            }
            notify_nav_history_state(
                &self.ivars().label,
                web_view.canGoBack(),
                web_view.canGoForward(),
            );
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        unsafe fn webView_didFinishNavigation(
            &self,
            web_view: &WKWebView,
            navigation: Option<&WKNavigation>,
        ) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:didFinishNavigation:)) {
                    WKNavigationDelegate::webView_didFinishNavigation(
                        &**orig,
                        web_view,
                        navigation,
                    );
                }
            }
            https_upgrade_attempts()
                .lock()
                .unwrap()
                .remove(&self.ivars().label);
            notify_nav_history_state(
                &self.ivars().label,
                web_view.canGoBack(),
                web_view.canGoForward(),
            );
            if !web_view.isLoading() {
                notify_navigation_idle(&self.ivars().label);
            }
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        unsafe fn webView_didFailProvisionalNavigation_withError(
            &self,
            web_view: &WKWebView,
            navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:didFailProvisionalNavigation:withError:)) {
                    WKNavigationDelegate::webView_didFailProvisionalNavigation_withError(
                        &**orig,
                        web_view,
                        navigation,
                        error,
                    );
                }
            }
            if !web_view.isLoading() {
                notify_navigation_idle(&self.ivars().label);
            }

            // Render a friendly built-in error page for real provisional navigation failures
            // (ignore user cancellations -999, policy-change interrupts 102, and plugin loads 204).
            let code = error.code();
            if code != -999 && code != 102 && code != 204 {
                if let Some(orig_http) = https_upgrade_attempts()
                    .lock()
                    .unwrap()
                    .remove(&self.ivars().label)
                {
                    let desc = error.localizedDescription().to_string();
                    let html = build_https_only_warning_html(&orig_http, &desc);
                    let ns_html = NSString::from_str(&html);
                    let base_url = NSURL::URLWithString(&NSString::from_str(&orig_http));
                    let _ = web_view.loadHTMLString_baseURL(&ns_html, base_url.as_deref());
                    return;
                }
                let failing_url = self
                    .ivars()
                    .last_main_url
                    .borrow()
                    .clone()
                    .or_else(|| {
                        web_view
                            .URL()
                            .and_then(|u| u.absoluteString())
                            .map(|s| s.to_string())
                    })
                    .unwrap_or_default();
                if failing_url.starts_with("http://") || failing_url.starts_with("https://") {
                    let desc = error.localizedDescription().to_string();
                    let html = build_navigation_error_html(&failing_url, code, &desc);
                    let ns_html = NSString::from_str(&html);
                    let base_url = NSURL::URLWithString(&NSString::from_str(&failing_url));
                    let _ = web_view.loadHTMLString_baseURL(&ns_html, base_url.as_deref());
                }
            }
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        unsafe fn webView_didFailNavigation_withError(
            &self,
            web_view: &WKWebView,
            navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:didFailNavigation:withError:)) {
                    WKNavigationDelegate::webView_didFailNavigation_withError(
                        &**orig,
                        web_view,
                        navigation,
                        error,
                    );
                }
            }
            if !web_view.isLoading() {
                notify_navigation_idle(&self.ivars().label);
            }
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        unsafe fn webView_navigationAction_didBecomeDownload(
            &self,
            web_view: &WKWebView,
            navigation_action: &WKNavigationAction,
            download: &WKDownload,
        ) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:navigationAction:didBecomeDownload:)) {
                    WKNavigationDelegate::webView_navigationAction_didBecomeDownload(
                        &**orig,
                        web_view,
                        navigation_action,
                        download,
                    );
                }
            }
            if !web_view.isLoading() {
                notify_navigation_idle(&self.ivars().label);
            }
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        unsafe fn webView_navigationResponse_didBecomeDownload(
            &self,
            web_view: &WKWebView,
            navigation_response: &WKNavigationResponse,
            download: &WKDownload,
        ) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:navigationResponse:didBecomeDownload:)) {
                    WKNavigationDelegate::webView_navigationResponse_didBecomeDownload(
                        &**orig,
                        web_view,
                        navigation_response,
                        download,
                    );
                }
            }
            if !web_view.isLoading() {
                notify_navigation_idle(&self.ivars().label);
            }
        }

        #[unsafe(method(webView:didReceiveAuthenticationChallenge:completionHandler:))]
        unsafe fn webView_didReceiveAuthenticationChallenge_completionHandler(
            &self,
            web_view: &WKWebView,
            challenge: *mut AnyObject,
            completion_handler: &DynBlock<dyn Fn(isize, *mut AnyObject)>,
        ) {
            if challenge.is_null() {
                completion_handler.call((1, std::ptr::null_mut()));
                return;
            }
            let ps: *mut AnyObject = msg_send![challenge, protectionSpace];
            if ps.is_null() {
                completion_handler.call((1, std::ptr::null_mut()));
                return;
            }
            let method_ns: Option<Retained<NSString>> = msg_send![ps, authenticationMethod];
            let method = method_ns.map(|s| s.to_string()).unwrap_or_default();
            let host_ns: Option<Retained<NSString>> = msg_send![ps, host];
            let host = host_ns.map(|s| s.to_string()).unwrap_or_default();
            let port: isize = msg_send![ps, port];

            if method == "NSURLAuthenticationMethodServerTrust" {
                let server_trust: *mut std::ffi::c_void = msg_send![ps, serverTrust];
                if server_trust.is_null() {
                    completion_handler.call((1, std::ptr::null_mut()));
                    return;
                }
                let host_key = format!("{}:{port}", host.to_ascii_lowercase());
                let already_accepted = accepted_cert_hosts().lock().unwrap().contains(&host_key);
                if already_accepted {
                    if let Some(cred_cls) = AnyClass::get(c"NSURLCredential") {
                        let cred: Option<Retained<AnyObject>> =
                            msg_send![cred_cls, credentialForTrust: server_trust];
                        if let Some(cred) = cred {
                            completion_handler
                                .call((0, Retained::as_ptr(&cred) as *mut AnyObject));
                            return;
                        }
                    }
                    completion_handler.call((1, std::ptr::null_mut()));
                    return;
                }
                let trusted = SecTrustEvaluateWithError(server_trust, std::ptr::null_mut());
                if trusted {
                    completion_handler.call((1, std::ptr::null_mut()));
                    return;
                }
                let proceed = MainThreadMarker::new()
                    .map(|mtm| show_ssl_warning_nsalert(mtm, &host))
                    .unwrap_or(false);
                if proceed {
                    accepted_cert_hosts().lock().unwrap().insert(host_key);
                    if let Some(cred_cls) = AnyClass::get(c"NSURLCredential") {
                        let cred: Option<Retained<AnyObject>> =
                            msg_send![cred_cls, credentialForTrust: server_trust];
                        if let Some(cred) = cred {
                            completion_handler
                                .call((0, Retained::as_ptr(&cred) as *mut AnyObject));
                            return;
                        }
                    }
                }
                completion_handler.call((2, std::ptr::null_mut()));
                return;
            }

            if method == "NSURLAuthenticationMethodHTTPBasic"
                || method == "NSURLAuthenticationMethodHTTPDigest"
            {
                let realm_ns: Option<Retained<NSString>> = msg_send![ps, realm];
                let realm = realm_ns.map(|s| s.to_string()).unwrap_or_default();
                let fail_count: isize = msg_send![challenge, previousFailureCount];
                let creds = MainThreadMarker::new()
                    .and_then(|mtm| show_http_auth_nsalert(mtm, &host, &realm, fail_count > 0));
                if let Some((user, pass)) = creds {
                    if let Some(cred_cls) = AnyClass::get(c"NSURLCredential") {
                        let ns_user = NSString::from_str(&user);
                        let ns_pass = NSString::from_str(&pass);
                        let cred: Option<Retained<AnyObject>> = msg_send![
                            cred_cls,
                            credentialWithUser: &*ns_user,
                            password: &*ns_pass,
                            persistence: 1isize
                        ];
                        if let Some(cred) = cred {
                            completion_handler
                                .call((0, Retained::as_ptr(&cred) as *mut AnyObject));
                            return;
                        }
                    }
                }
                completion_handler.call((2, std::ptr::null_mut()));
                return;
            }

            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:didReceiveAuthenticationChallenge:completionHandler:)) {
                    let _: () = msg_send![
                        &**orig,
                        webView: web_view,
                        didReceiveAuthenticationChallenge: challenge,
                        completionHandler: completion_handler
                    ];
                    return;
                }
            }
            completion_handler.call((1, std::ptr::null_mut()));
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        unsafe fn webViewWebContentProcessDidTerminate(&self, web_view: &WKWebView) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webViewWebContentProcessDidTerminate:)) {
                    WKNavigationDelegate::webViewWebContentProcessDidTerminate(
                        &**orig,
                        web_view,
                    );
                }
            }
            // Do not auto-reload if the user explicitly ended this tab's process from Performance Monitor.
            if consume_intentionally_terminated_tab(&self.ivars().label) {
                notify_navigation_idle(&self.ivars().label);
                return;
            }
            // Recover from blank white screen if WebKit's WebContent process crashed
            let should_reload = {
                let mut st = self.ivars().crash_recoveries.borrow_mut();
                let now = std::time::Instant::now();
                if now.duration_since(st.1) > std::time::Duration::from_secs(15) {
                    st.0 = 0;
                    st.1 = now;
                }
                if st.0 < 2 {
                    st.0 += 1;
                    true
                } else {
                    false
                }
            };
            if should_reload {
                let fallback = self.ivars().last_main_url.borrow().clone();
                reload_wk_webview_on_main(web_view, fallback.as_deref());
            } else {
                notify_navigation_idle(&self.ivars().label);
            }
        }
    }
);

impl WbWebViewNavigationDelegate {
    pub(super) fn new(
        mtm: MainThreadMarker,
        label: String,
        original: Option<Retained<ProtocolObject<dyn WKNavigationDelegate>>>,
        initial_url: Option<String>,
    ) -> Retained<Self> {
        let alloc = mtm
            .alloc::<WbWebViewNavigationDelegate>()
            .set_ivars(WbWebViewNavigationDelegateIvars {
                label,
                original,
                crash_recoveries: RefCell::new((0, std::time::Instant::now())),
                sw_recoveries: RefCell::new((0, std::time::Instant::now())),
                last_main_url: RefCell::new(initial_url),
            });
        unsafe { msg_send![super(alloc), init] }
    }
}
