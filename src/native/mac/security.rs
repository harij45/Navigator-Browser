use super::super::SiteCertificateInfo;
use super::{
    shared_ephemeral_website_data_store_on_main, shared_private_website_data_store_on_main,
};
use block2::RcBlock;
use objc2::msg_send;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::MainThreadMarker;
use objc2_app_kit::NSView;
use objc2_foundation::{NSArray, NSBundle, NSDate, NSHTTPCookie, NSString};
use objc2_web_kit::{WKWebView, WKWebsiteDataStore};
use std::ffi::{c_char, c_void, CStr};
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type CFArrayRef = *const c_void;
type SecTrustRef = *mut c_void;
type SecCertificateRef = *const c_void;
type CFIndex = isize;

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: CFTypeRef);
    fn CFArrayGetCount(the_array: CFArrayRef) -> CFIndex;
    fn CFArrayGetValueAtIndex(the_array: CFArrayRef, idx: CFIndex) -> *const c_void;
    fn CFStringGetLength(the_string: CFStringRef) -> CFIndex;
    fn CFStringGetMaximumSizeForEncoding(length: CFIndex, encoding: u32) -> CFIndex;
    fn CFStringGetCString(
        the_string: CFStringRef,
        buffer: *mut c_char,
        buffer_size: CFIndex,
        encoding: u32,
    ) -> u8;
}

#[link(name = "Security", kind = "framework")]
extern "C" {
    fn SecTrustCopyCertificateChain(trust: SecTrustRef) -> CFArrayRef;
    fn SecCertificateCopySubjectSummary(certificate: SecCertificateRef) -> CFStringRef;
}

unsafe fn cf_string_to_rust_and_release(cf_str: CFStringRef) -> Option<String> {
    if cf_str.is_null() {
        return None;
    }
    let len = CFStringGetLength(cf_str);
    let max_size = CFStringGetMaximumSizeForEncoding(len, K_CF_STRING_ENCODING_UTF8) + 1;
    let out = if max_size > 1 {
        let mut buf = vec![0u8; max_size as usize];
        let ok = CFStringGetCString(
            cf_str,
            buf.as_mut_ptr() as *mut c_char,
            max_size,
            K_CF_STRING_ENCODING_UTF8,
        );
        if ok != 0 {
            CStr::from_ptr(buf.as_ptr() as *const c_char)
                .to_str()
                .ok()
                .map(|s| s.to_string())
        } else {
            None
        }
    } else {
        None
    };
    CFRelease(cf_str);
    out
}

pub fn inspect_webview_certificate_native(
    webview: &tauri::Webview,
) -> tokio::sync::oneshot::Receiver<SiteCertificateInfo> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();

    let scheduled = webview.with_webview(move |pv| unsafe {
        let mut info = SiteCertificateInfo::default();
        let wk = pv.inner() as *const WKWebView;
        if !wk.is_null() {
            let wk_ref = &*wk;
            let has_only_secure: Bool = msg_send![wk_ref, hasOnlySecureContent];
            info.is_secure = has_only_secure.as_bool();
            let trust: SecTrustRef = msg_send![wk_ref, serverTrust];
            if !trust.is_null() {
                let chain = SecTrustCopyCertificateChain(trust);
                if !chain.is_null() {
                    let count = CFArrayGetCount(chain);
                    if count > 0 {
                        info.has_certificate = true;
                        info.chain_count = count as usize;
                        let leaf = CFArrayGetValueAtIndex(chain, 0) as SecCertificateRef;
                        if !leaf.is_null() {
                            info.subject =
                                cf_string_to_rust_and_release(SecCertificateCopySubjectSummary(leaf));
                        }
                        if count > 1 {
                            let issuer_cert = CFArrayGetValueAtIndex(chain, 1) as SecCertificateRef;
                            if !issuer_cert.is_null() {
                                info.issuer = cf_string_to_rust_and_release(
                                    SecCertificateCopySubjectSummary(issuer_cert),
                                );
                            }
                        } else {
                            info.issuer = info.subject.clone();
                        }
                    }
                    CFRelease(chain);
                }
            }
        }
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(info);
        }
    });

    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(SiteCertificateInfo::default());
        }
    }

    rx
}

pub fn show_webview_certificate_panel_native(
    webview: &tauri::Webview,
) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();

    let scheduled = webview.with_webview(move |pv| unsafe {
        let mut shown = false;
        let wk = pv.inner() as *const WKWebView;
        if !wk.is_null() {
            let wk_ref = &*wk;
            let trust: SecTrustRef = msg_send![wk_ref, serverTrust];
            if !trust.is_null() {
                let panel_cls = AnyClass::get(c"SFCertificatePanel").or_else(|| {
                    let path = NSString::from_str(
                        "/System/Library/Frameworks/SecurityInterface.framework",
                    );
                    if let Some(bundle) = NSBundle::bundleWithPath(&path) {
                        let _: Bool = msg_send![&*bundle, load];
                    }
                    AnyClass::get(c"SFCertificatePanel")
                });
                if let Some(cls) = panel_cls {
                    let panel: *mut AnyObject = msg_send![cls, sharedCertificatePanel];
                    if !panel.is_null() {
                        let _: () = msg_send![panel, setShowsHelp: Bool::NO];
                        let ns_view = pv.inner() as *const NSView;
                        let win_opt = if !ns_view.is_null() {
                            (&*ns_view).window()
                        } else {
                            None
                        };
                        if let Some(win) = win_opt {
                            let _: () = msg_send![
                                panel,
                                beginSheetForWindow: &*win,
                                modalDelegate: std::ptr::null::<AnyObject>(),
                                didEndSelector: std::ptr::null::<c_void>(),
                                contextInfo: std::ptr::null_mut::<c_void>(),
                                trust: trust,
                                showGroup: Bool::YES
                            ];
                            shown = true;
                        } else {
                            let _: isize = msg_send![
                                panel,
                                runModalForTrust: trust,
                                showGroup: Bool::YES
                            ];
                            shown = true;
                        }
                    }
                }
            }
        }
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(shown);
        }
    });

    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(false);
        }
    }

    rx
}

pub fn count_cookies_for_host_native(
    app: &tauri::AppHandle,
    host: String,
    is_private: bool,
    keep_signed_in: bool,
) -> tokio::sync::oneshot::Receiver<usize> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let target_host = host.trim().to_ascii_lowercase();

    let scheduled = app.run_on_main_thread(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(0);
            }
            return;
        };
        if target_host.is_empty() {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(0);
            }
            return;
        }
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
                let arr = cookies.as_ref();
                let mut count = 0usize;
                for i in 0..arr.count() {
                    let c = arr.objectAtIndex(i);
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
                    if target_host == clean_domain
                        || target_host
                            .strip_suffix(clean_domain)
                            .is_some_and(|prefix| prefix.ends_with('.'))
                    {
                        count += 1;
                    }
                }
                if let Some(sender) = tx_block.lock().unwrap().take() {
                    let _ = sender.send(count);
                }
            });
            cookie_store.getAllCookies(&block);
        }
    });

    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(0);
        }
    }

    rx
}
