use super::*;

pub fn list_website_data_domains_native(
    app: &tauri::AppHandle,
) -> tokio::sync::oneshot::Receiver<Vec<String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(Vec::new());
            }
            return;
        };
        unsafe {
            let store = WKWebsiteDataStore::defaultDataStore(mtm);
            let data_types = WKWebsiteDataStore::allWebsiteDataTypes(mtm);
            let tx_block = tx_cell.clone();
            let block = RcBlock::new(
                move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
                    let arr = records.as_ref();
                    let mut domains: Vec<String> = Vec::new();
                    for i in 0..arr.count() {
                        let rec = arr.objectAtIndex(i);
                        let name = rec.displayName().to_string().trim().to_string();
                        if !name.is_empty()
                            && !domains.iter().any(|d| d.eq_ignore_ascii_case(&name))
                        {
                            domains.push(name);
                        }
                    }
                    domains.sort_by_key(|d| d.to_ascii_lowercase());
                    if let Some(sender) = tx_block.lock().unwrap().take() {
                        let _ = sender.send(domains);
                    }
                },
            );
            store.fetchDataRecordsOfTypes_completionHandler(&data_types, &block);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(Vec::new());
        }
    }
    rx
}

pub fn clear_service_worker_registrations_native(app: &tauri::AppHandle) {
    // Only purge YouTube's Service Worker registration (known macOS WKWebView nil
    // NSURLResponse offender) so modern web apps (Gemini, Google Workspace, PWAs) keep
    // their Service Workers intact across restarts.
    let _ = app.run_on_main_thread(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        unsafe {
            let store = WKWebsiteDataStore::defaultDataStore(mtm);
            let sw_types = NSSet::setWithArray(&NSArray::from_slice(&[
                WKWebsiteDataTypeServiceWorkerRegistrations,
            ]));
            let store_for_remove = store.clone();
            let types_for_remove = sw_types.clone();
            let fetch_block = RcBlock::new(move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
                let arr = records.as_ref();
                let mut matched: Vec<Retained<WKWebsiteDataRecord>> = Vec::new();
                for i in 0..arr.count() {
                    let rec = arr.objectAtIndex(i);
                    let name = rec.displayName().to_string().to_ascii_lowercase();
                    if name == "youtube.com" || name.ends_with(".youtube.com") {
                        matched.push(rec);
                    }
                }
                if matched.is_empty() {
                    return;
                }
                let refs: Vec<&WKWebsiteDataRecord> = matched.iter().map(|r| &**r).collect();
                let to_remove = NSArray::from_slice(&refs);
                let done = RcBlock::new(|| {});
                store_for_remove.removeDataOfTypes_forDataRecords_completionHandler(
                    &types_for_remove,
                    &to_remove,
                    &done,
                );
            });
            store.fetchDataRecordsOfTypes_completionHandler(&sw_types, &fetch_block);
        }
    });
}

pub fn clear_browsing_data_native(
    app: &tauri::AppHandle,
    clear_cookies: bool,
    clear_cache: bool,
    modified_since_unix: Option<i64>,
) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if !clear_cookies && !clear_cache {
        let _ = tx.send(true);
        return rx;
    }
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(false);
            }
            return;
        };
        unsafe {
            let store = WKWebsiteDataStore::defaultDataStore(mtm);
            let mut types: Vec<&NSString> = Vec::new();
            if clear_cookies {
                types.push(WKWebsiteDataTypeCookies);
                types.push(WKWebsiteDataTypeLocalStorage);
                types.push(WKWebsiteDataTypeSessionStorage);
                types.push(WKWebsiteDataTypeIndexedDBDatabases);
                types.push(WKWebsiteDataTypeWebSQLDatabases);
                types.push(WKWebsiteDataTypeServiceWorkerRegistrations);
            }
            if clear_cache {
                types.push(WKWebsiteDataTypeDiskCache);
                types.push(WKWebsiteDataTypeMemoryCache);
                types.push(WKWebsiteDataTypeFetchCache);
            }
            let arr = NSArray::from_slice(&types);
            let data_types = NSSet::setWithArray(&arr);
            let since = match modified_since_unix {
                Some(ts) => NSDate::dateWithTimeIntervalSince1970(ts as f64),
                None => NSDate::distantPast(),
            };
            let tx_done = tx_cell.clone();
            let block = RcBlock::new(move || {
                if let Some(sender) = tx_done.lock().unwrap().take() {
                    let _ = sender.send(true);
                }
            });
            store.removeDataOfTypes_modifiedSince_completionHandler(
                &data_types,
                &since,
                &block,
            );
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(false);
        }
    }
    rx
}

pub fn clear_website_data_native(
    app: &tauri::AppHandle,
    domains: Option<Vec<String>>,
    cache_only: bool,
) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(false);
            }
            return;
        };
        unsafe {
            let store = WKWebsiteDataStore::defaultDataStore(mtm);
            let data_types: Retained<NSSet<NSString>> = if cache_only {
                let arr = NSArray::from_slice(&[
                    WKWebsiteDataTypeDiskCache,
                    WKWebsiteDataTypeMemoryCache,
                ]);
                NSSet::setWithArray(&arr)
            } else {
                WKWebsiteDataStore::allWebsiteDataTypes(mtm)
            };

            match domains {
                None => {
                    let since = NSDate::distantPast();
                    let tx_done = tx_cell.clone();
                    let block = RcBlock::new(move || {
                        if let Some(sender) = tx_done.lock().unwrap().take() {
                            let _ = sender.send(true);
                        }
                    });
                    store.removeDataOfTypes_modifiedSince_completionHandler(
                        &data_types,
                        &since,
                        &block,
                    );
                }
                Some(target_domains) => {
                    let lowered: Vec<String> = target_domains
                        .into_iter()
                        .map(|d| d.to_ascii_lowercase())
                        .collect();
                    let store_for_remove = store.clone();
                    let types_for_remove = data_types.clone();
                    let tx_done = tx_cell.clone();
                    let fetch_block = RcBlock::new(
                        move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
                            let arr = records.as_ref();
                            let mut matched: Vec<Retained<WKWebsiteDataRecord>> = Vec::new();
                            for i in 0..arr.count() {
                                let rec = arr.objectAtIndex(i);
                                let name = rec.displayName().to_string().to_ascii_lowercase();
                                if lowered
                                    .iter()
                                    .any(|d| name == *d || name.ends_with(&format!(".{d}")))
                                {
                                    matched.push(rec);
                                }
                            }
                            if matched.is_empty() {
                                if let Some(sender) = tx_done.lock().unwrap().take() {
                                    let _ = sender.send(true);
                                }
                                return;
                            }
                            let refs: Vec<&WKWebsiteDataRecord> =
                                matched.iter().map(|r| &**r).collect();
                            let to_remove = NSArray::from_slice(&refs);
                            let tx_final = tx_done.clone();
                            let remove_block = RcBlock::new(move || {
                                if let Some(sender) = tx_final.lock().unwrap().take() {
                                    let _ = sender.send(true);
                                }
                            });
                            store_for_remove.removeDataOfTypes_forDataRecords_completionHandler(
                                &types_for_remove,
                                &to_remove,
                                &remove_block,
                            );
                        },
                    );
                    store.fetchDataRecordsOfTypes_completionHandler(&data_types, &fetch_block);
                }
            }
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(false);
        }
    }
    rx
}

pub fn is_webview_non_persistent_native(
    webview: &tauri::Webview,
) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        let non_persistent = if !wk.is_null() {
            let wk_ref = &*wk;
            let config = wk_ref.configuration();
            let store = config.websiteDataStore();
            !store.isPersistent()
        } else {
            false
        };
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(non_persistent);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(false);
        }
    }
    rx
}

pub fn shared_private_website_data_store_on_main(
    mtm: MainThreadMarker,
) -> Retained<WKWebsiteDataStore> {
    SHARED_PRIVATE_DATA_STORE.with(|cell| {
        let mut slot = cell.borrow_mut();
        if let Some(existing) = slot.as_ref() {
            return existing.clone();
        }
        let store = unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) };
        *slot = Some(store.clone());
        store
    })
}

/// Ephemeral store for normal windows when "keep signed in" is off. Kept separate
/// from the private store so private and normal sessions never share cookies.
pub fn shared_ephemeral_website_data_store_on_main(
    mtm: MainThreadMarker,
) -> Retained<WKWebsiteDataStore> {
    SHARED_EPHEMERAL_DATA_STORE.with(|cell| {
        let mut slot = cell.borrow_mut();
        if let Some(existing) = slot.as_ref() {
            return existing.clone();
        }
        let store = unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) };
        *slot = Some(store.clone());
        store
    })
}

pub fn reset_shared_private_website_data_store_native(app: &tauri::AppHandle) {
    let _ = app.run_on_main_thread(|| {
        SHARED_PRIVATE_DATA_STORE.with(|cell| {
            *cell.borrow_mut() = None;
        });
    });
}

pub fn get_cookie_header_for_url_native(
    app: &tauri::AppHandle,
    url: Url,
    is_private: bool,
    keep_signed_in: bool,
) -> tokio::sync::oneshot::Receiver<Option<String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(None);
            }
            return;
        };
        let target_host = url.host_str().unwrap_or("").to_ascii_lowercase();
        let target_path = if url.path().is_empty() {
            "/".to_string()
        } else {
            url.path().to_string()
        };
        let is_https = url.scheme() == "https";
        let now_secs = NSDate::date().timeIntervalSince1970();

        unsafe {
            let store = if is_private {
                shared_private_website_data_store_on_main(mtm)
            } else if keep_signed_in {
                WKWebsiteDataStore::defaultDataStore(mtm)
            } else {
                shared_ephemeral_website_data_store_on_main(mtm)
            };
            let cookie_store = store.httpCookieStore();
            let tx_block = tx_cell.clone();
            let block = RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
                let mut pairs: Vec<String> = Vec::new();
                let arr = cookies.as_ref();
                let len = arr.count();
                for i in 0..len {
                    let c = arr.objectAtIndex(i);
                    if c.isSecure() && !is_https {
                        continue;
                    }
                    if let Some(exp) = c.expiresDate() {
                        if exp.timeIntervalSince1970() <= now_secs {
                            continue;
                        }
                    }
                    let raw_domain = c.domain().to_string().to_ascii_lowercase();
                    let clean_domain = raw_domain.trim_start_matches('.');
                    if clean_domain.is_empty() {
                        continue;
                    }
                    let domain_matches = target_host == clean_domain
                        || target_host
                            .strip_suffix(clean_domain)
                            .is_some_and(|prefix| prefix.ends_with('.'));
                    if !domain_matches {
                        continue;
                    }
                    let c_path = c.path().to_string();
                    let path_matches = if c_path.is_empty() || c_path == "/" {
                        true
                    } else {
                        target_path == c_path
                            || target_path.starts_with(c_path.trim_end_matches('/'))
                    };
                    if !path_matches {
                        continue;
                    }
                    let name = c.name().to_string();
                    let value = c.value().to_string();
                    if !name.is_empty() {
                        pairs.push(format!("{name}={value}"));
                    }
                }
                let header = if pairs.is_empty() {
                    None
                } else {
                    Some(pairs.join("; "))
                };
                if let Some(sender) = tx_block.lock().unwrap().take() {
                    let _ = sender.send(header);
                }
            });
            cookie_store.getAllCookies(&block);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(None);
        }
    }
    rx
}
