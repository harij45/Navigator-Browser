//! macOS Touch ID / Apple Watch / Login Password authentication gate via `LocalAuthentication.framework`.
//! Includes a short in-memory grace window (120s) so users aren't re-prompted on every single click
//! inside `navigator://passwords`, plus a safe fallback on machines with no passcode configured.

use block2::RcBlock;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_foundation::{NSError, NSString};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[link(name = "LocalAuthentication", kind = "framework")]
extern "C" {}

const LA_POLICY_DEVICE_OWNER_AUTHENTICATION: isize = 2;
const LA_ERROR_PASSCODE_NOT_SET: isize = -5;
const AUTH_GRACE_WINDOW: Duration = Duration::from_secs(120);

fn last_auth_unlock() -> &'static Mutex<Option<Instant>> {
    static CELL: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    CELL.get_or_init(|| Mutex::new(None))
}

pub fn is_passwords_auth_unlocked_native() -> bool {
    last_auth_unlock()
        .lock()
        .unwrap()
        .is_some_and(|ts| ts.elapsed() < AUTH_GRACE_WINDOW)
}

pub fn lock_passwords_auth_native() {
    *last_auth_unlock().lock().unwrap() = None;
}

pub fn authenticate_local_user_native(
    reason: String,
) -> tokio::sync::oneshot::Receiver<Result<(), String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if is_passwords_auth_unlocked_native() {
        let _ = tx.send(Ok(()));
        return rx;
    }

    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();

    std::thread::spawn(move || unsafe {
        let Some(la_cls) = AnyClass::get(c"LAContext") else {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(Ok(()));
            }
            return;
        };
        let alloc: *mut AnyObject = msg_send![la_cls, alloc];
        let ctx_ptr: *mut AnyObject = msg_send![alloc, init];
        let Some(ctx) = Retained::from_raw(ctx_ptr) else {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(Err("Failed to initialize LocalAuthentication context.".to_string()));
            }
            return;
        };

        let mut err_ptr: *mut NSError = std::ptr::null_mut();
        let can_eval: Bool = msg_send![
            &*ctx,
            canEvaluatePolicy: LA_POLICY_DEVICE_OWNER_AUTHENTICATION,
            error: &mut err_ptr
        ];
        if !can_eval.as_bool() {
            let code = if !err_ptr.is_null() {
                (&*err_ptr).code()
            } else {
                0
            };
            if code == LA_ERROR_PASSCODE_NOT_SET {
                // Do not lock out users on Macs/VMs with no login passcode configured.
                *last_auth_unlock().lock().unwrap() = Some(Instant::now());
                if let Some(sender) = tx_cell.lock().unwrap().take() {
                    let _ = sender.send(Ok(()));
                }
            } else {
                let msg = if !err_ptr.is_null() {
                    (&*err_ptr).localizedDescription().to_string()
                } else {
                    "System authentication is unavailable.".to_string()
                };
                if let Some(sender) = tx_cell.lock().unwrap().take() {
                    let _ = sender.send(Err(msg));
                }
            }
            return;
        }

        let ns_reason = NSString::from_str(&reason);
        let tx_block = tx_fallback.clone();
        let ctx_keep = ctx.clone();
        let block = RcBlock::new(move |success: Bool, eval_err: *mut NSError| {
            let _keep_alive = &ctx_keep;
            let result = if success.as_bool() {
                *last_auth_unlock().lock().unwrap() = Some(Instant::now());
                Ok(())
            } else {
                let msg = if !eval_err.is_null() {
                    (&*eval_err).localizedDescription().to_string()
                } else {
                    "Authentication canceled.".to_string()
                };
                Err(msg)
            };
            if let Some(sender) = tx_block.lock().unwrap().take() {
                let _ = sender.send(result);
            }
        });
        let _: () = msg_send![
            &*ctx,
            evaluatePolicy: LA_POLICY_DEVICE_OWNER_AUTHENTICATION,
            localizedReason: &*ns_reason,
            reply: &*block
        ];
    });

    rx
}
