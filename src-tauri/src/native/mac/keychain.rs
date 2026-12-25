use super::super::{SavedCredential, SavedCredentialSummary};
use std::ffi::{c_char, c_void, CStr};

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type CFDataRef = *const c_void;
type CFArrayRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFMutableDictionaryRef = *mut c_void;
type CFAllocatorRef = *const c_void;
type CFIndex = isize;
type OSStatus = i32;

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const ERR_SEC_SUCCESS: OSStatus = 0;
const ERR_SEC_DUPLICATE_ITEM: OSStatus = -25299;
const ERR_SEC_ITEM_NOT_FOUND: OSStatus = -25300;
const NAVIGATOR_KEYCHAIN_COMMENT: &str = "Saved by Navigator Browser";

#[repr(C)]
struct CFDictionaryCallBacks {
    _private: [u8; 0],
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFAllocatorDefault: CFAllocatorRef;
    static kCFBooleanTrue: CFTypeRef;
    static kCFTypeDictionaryKeyCallBacks: CFDictionaryCallBacks;
    static kCFTypeDictionaryValueCallBacks: CFDictionaryCallBacks;

    fn CFRelease(cf: CFTypeRef);
    fn CFDictionaryCreateMutable(
        allocator: CFAllocatorRef,
        capacity: CFIndex,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFMutableDictionaryRef;
    fn CFDictionarySetValue(
        the_dict: CFMutableDictionaryRef,
        key: *const c_void,
        value: *const c_void,
    );
    fn CFDictionaryGetValue(the_dict: CFDictionaryRef, key: *const c_void) -> *const c_void;
    fn CFStringCreateWithBytes(
        alloc: CFAllocatorRef,
        bytes: *const u8,
        num_bytes: CFIndex,
        encoding: u32,
        is_external_representation: u8,
    ) -> CFStringRef;
    fn CFStringGetLength(the_string: CFStringRef) -> CFIndex;
    fn CFStringGetMaximumSizeForEncoding(length: CFIndex, encoding: u32) -> CFIndex;
    fn CFStringGetCString(
        the_string: CFStringRef,
        buffer: *mut c_char,
        buffer_size: CFIndex,
        encoding: u32,
    ) -> u8;
    fn CFDataCreate(allocator: CFAllocatorRef, bytes: *const u8, length: CFIndex) -> CFDataRef;
    fn CFDataGetBytePtr(the_data: CFDataRef) -> *const u8;
    fn CFDataGetLength(the_data: CFDataRef) -> CFIndex;
    fn CFArrayGetCount(the_array: CFArrayRef) -> CFIndex;
    fn CFArrayGetValueAtIndex(the_array: CFArrayRef, idx: CFIndex) -> *const c_void;
}

#[link(name = "Security", kind = "framework")]
extern "C" {
    static kSecClass: CFStringRef;
    static kSecClassInternetPassword: CFStringRef;
    static kSecAttrServer: CFStringRef;
    static kSecAttrAccount: CFStringRef;
    static kSecAttrProtocol: CFStringRef;
    static kSecAttrProtocolHTTPS: CFStringRef;
    static kSecAttrProtocolHTTP: CFStringRef;
    static kSecAttrLabel: CFStringRef;
    static kSecAttrComment: CFStringRef;
    static kSecValueData: CFStringRef;
    static kSecMatchLimit: CFStringRef;
    static kSecMatchLimitAll: CFStringRef;
    static kSecReturnAttributes: CFStringRef;
    static kSecReturnData: CFStringRef;

    fn SecItemAdd(attributes: CFDictionaryRef, result: *mut CFTypeRef) -> OSStatus;
    fn SecItemCopyMatching(query: CFDictionaryRef, result: *mut CFTypeRef) -> OSStatus;
    fn SecItemUpdate(query: CFDictionaryRef, attributes_to_update: CFDictionaryRef) -> OSStatus;
    fn SecItemDelete(query: CFDictionaryRef) -> OSStatus;
}

struct OwnedCF(CFTypeRef);

impl OwnedCF {
    fn from_ptr(ptr: CFTypeRef) -> Option<Self> {
        if ptr.is_null() {
            None
        } else {
            Some(Self(ptr))
        }
    }

    fn as_ptr(&self) -> CFTypeRef {
        self.0
    }
}

impl Drop for OwnedCF {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) };
        }
    }
}

struct OwnedMutableDict(CFMutableDictionaryRef);

impl OwnedMutableDict {
    fn new() -> Option<Self> {
        let dict = unsafe {
            CFDictionaryCreateMutable(
                kCFAllocatorDefault,
                0,
                &kCFTypeDictionaryKeyCallBacks as *const CFDictionaryCallBacks as *const c_void,
                &kCFTypeDictionaryValueCallBacks as *const CFDictionaryCallBacks as *const c_void,
            )
        };
        if dict.is_null() {
            None
        } else {
            Some(Self(dict))
        }
    }

    unsafe fn set(&self, key: CFTypeRef, value: CFTypeRef) {
        CFDictionarySetValue(self.0, key, value);
    }

    fn as_dict(&self) -> CFDictionaryRef {
        self.0 as CFDictionaryRef
    }
}

impl Drop for OwnedMutableDict {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0 as CFTypeRef) };
        }
    }
}

unsafe fn make_cf_string(s: &str) -> Option<OwnedCF> {
    let ptr = CFStringCreateWithBytes(
        kCFAllocatorDefault,
        s.as_ptr(),
        s.len() as CFIndex,
        K_CF_STRING_ENCODING_UTF8,
        0,
    );
    OwnedCF::from_ptr(ptr)
}

unsafe fn make_cf_data(bytes: &[u8]) -> Option<OwnedCF> {
    let ptr = CFDataCreate(kCFAllocatorDefault, bytes.as_ptr(), bytes.len() as CFIndex);
    OwnedCF::from_ptr(ptr)
}

unsafe fn cf_string_to_rust(cf_str: CFStringRef) -> Option<String> {
    if cf_str.is_null() {
        return None;
    }
    let len = CFStringGetLength(cf_str);
    let max_size = CFStringGetMaximumSizeForEncoding(len, K_CF_STRING_ENCODING_UTF8) + 1;
    if max_size <= 1 {
        return Some(String::new());
    }
    let mut buf = vec![0u8; max_size as usize];
    let ok = CFStringGetCString(
        cf_str,
        buf.as_mut_ptr() as *mut c_char,
        max_size,
        K_CF_STRING_ENCODING_UTF8,
    );
    if ok == 0 {
        return None;
    }
    CStr::from_ptr(buf.as_ptr() as *const c_char)
        .to_str()
        .ok()
        .map(|s| s.to_string())
}

unsafe fn cf_data_to_string(cf_data: CFDataRef) -> Option<String> {
    if cf_data.is_null() {
        return None;
    }
    let len = CFDataGetLength(cf_data);
    if len <= 0 {
        return Some(String::new());
    }
    let ptr = CFDataGetBytePtr(cf_data);
    if ptr.is_null() {
        return None;
    }
    let slice = std::slice::from_raw_parts(ptr, len as usize);
    String::from_utf8(slice.to_vec()).ok()
}

fn normalize_host(host: &str) -> String {
    host.trim().to_ascii_lowercase()
}

pub fn keychain_find_credentials_native(host: &str) -> Vec<SavedCredential> {
    let clean_host = normalize_host(host);
    if clean_host.is_empty() {
        return Vec::new();
    }
    unsafe {
        let Some(query) = OwnedMutableDict::new() else {
            return Vec::new();
        };
        let Some(cf_host) = make_cf_string(&clean_host) else {
            return Vec::new();
        };
        let Some(cf_comment) = make_cf_string(NAVIGATOR_KEYCHAIN_COMMENT) else {
            return Vec::new();
        };
        query.set(kSecClass, kSecClassInternetPassword);
        query.set(kSecAttrServer, cf_host.as_ptr());
        query.set(kSecAttrComment, cf_comment.as_ptr());
        query.set(kSecReturnAttributes, kCFBooleanTrue);
        query.set(kSecReturnData, kCFBooleanTrue);
        query.set(kSecMatchLimit, kSecMatchLimitAll);

        let mut result: CFTypeRef = std::ptr::null();
        let status = SecItemCopyMatching(query.as_dict(), &mut result);
        if status != ERR_SEC_SUCCESS || result.is_null() {
            return Vec::new();
        }
        let Some(owned_res) = OwnedCF::from_ptr(result) else {
            return Vec::new();
        };
        let arr = owned_res.as_ptr() as CFArrayRef;
        let count = CFArrayGetCount(arr);
        let mut out = Vec::new();
        for i in 0..count {
            let dict = CFArrayGetValueAtIndex(arr, i) as CFDictionaryRef;
            if dict.is_null() {
                continue;
            }
            let acct_ptr = CFDictionaryGetValue(dict, kSecAttrAccount) as CFStringRef;
            let data_ptr = CFDictionaryGetValue(dict, kSecValueData) as CFDataRef;
            let Some(username) = cf_string_to_rust(acct_ptr) else {
                continue;
            };
            let Some(password) = cf_data_to_string(data_ptr) else {
                continue;
            };
            if !username.is_empty() && !password.is_empty() {
                out.push(SavedCredential {
                    host: clean_host.clone(),
                    username,
                    password,
                });
            }
        }
        out
    }
}

pub fn keychain_list_all_credentials_native() -> Vec<SavedCredentialSummary> {
    unsafe {
        let Some(query) = OwnedMutableDict::new() else {
            return Vec::new();
        };
        let Some(cf_comment) = make_cf_string(NAVIGATOR_KEYCHAIN_COMMENT) else {
            return Vec::new();
        };
        query.set(kSecClass, kSecClassInternetPassword);
        query.set(kSecAttrComment, cf_comment.as_ptr());
        query.set(kSecReturnAttributes, kCFBooleanTrue);
        query.set(kSecMatchLimit, kSecMatchLimitAll);

        let mut result: CFTypeRef = std::ptr::null();
        let status = SecItemCopyMatching(query.as_dict(), &mut result);
        if status != ERR_SEC_SUCCESS || result.is_null() {
            return Vec::new();
        }
        let Some(owned_res) = OwnedCF::from_ptr(result) else {
            return Vec::new();
        };
        let arr = owned_res.as_ptr() as CFArrayRef;
        let count = CFArrayGetCount(arr);
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for i in 0..count {
            let dict = CFArrayGetValueAtIndex(arr, i) as CFDictionaryRef;
            if dict.is_null() {
                continue;
            }
            let host_ptr = CFDictionaryGetValue(dict, kSecAttrServer) as CFStringRef;
            let acct_ptr = CFDictionaryGetValue(dict, kSecAttrAccount) as CFStringRef;
            if let (Some(host), Some(username)) =
                (cf_string_to_rust(host_ptr), cf_string_to_rust(acct_ptr))
            {
                let h = normalize_host(&host);
                let u = username.trim().to_string();
                if !h.is_empty() && !u.is_empty() && seen.insert((h.clone(), u.clone())) {
                    out.push(SavedCredentialSummary { host: h, username: u });
                }
            }
        }
        out.sort_by(|a, b| {
            a.host
                .to_lowercase()
                .cmp(&b.host.to_lowercase())
                .then_with(|| a.username.to_lowercase().cmp(&b.username.to_lowercase()))
        });
        out
    }
}

pub fn keychain_get_credential_password_native(host: &str, username: &str) -> Option<String> {
    let clean_host = normalize_host(host);
    let clean_user = username.trim();
    if clean_host.is_empty() || clean_user.is_empty() {
        return None;
    }
    unsafe {
        let query = OwnedMutableDict::new()?;
        let cf_host = make_cf_string(&clean_host)?;
        let cf_user = make_cf_string(clean_user)?;
        let cf_comment = make_cf_string(NAVIGATOR_KEYCHAIN_COMMENT)?;
        query.set(kSecClass, kSecClassInternetPassword);
        query.set(kSecAttrServer, cf_host.as_ptr());
        query.set(kSecAttrAccount, cf_user.as_ptr());
        query.set(kSecAttrComment, cf_comment.as_ptr());
        query.set(kSecReturnData, kCFBooleanTrue);

        let mut result: CFTypeRef = std::ptr::null();
        let status = SecItemCopyMatching(query.as_dict(), &mut result);
        if status != ERR_SEC_SUCCESS || result.is_null() {
            return None;
        }
        let owned_res = OwnedCF::from_ptr(result)?;
        cf_data_to_string(owned_res.as_ptr() as CFDataRef)
    }
}

pub fn keychain_list_credentials_for_host_native(host: &str) -> Vec<SavedCredentialSummary> {
    let clean_host = normalize_host(host);
    if clean_host.is_empty() {
        return Vec::new();
    }
    unsafe {
        let Some(query) = OwnedMutableDict::new() else {
            return Vec::new();
        };
        let Some(cf_host) = make_cf_string(&clean_host) else {
            return Vec::new();
        };
        let Some(cf_comment) = make_cf_string(NAVIGATOR_KEYCHAIN_COMMENT) else {
            return Vec::new();
        };
        query.set(kSecClass, kSecClassInternetPassword);
        query.set(kSecAttrServer, cf_host.as_ptr());
        query.set(kSecAttrComment, cf_comment.as_ptr());
        query.set(kSecReturnAttributes, kCFBooleanTrue);
        query.set(kSecMatchLimit, kSecMatchLimitAll);

        let mut result: CFTypeRef = std::ptr::null();
        let status = SecItemCopyMatching(query.as_dict(), &mut result);
        if status != ERR_SEC_SUCCESS || result.is_null() {
            return Vec::new();
        }
        let Some(owned_res) = OwnedCF::from_ptr(result) else {
            return Vec::new();
        };
        let arr = owned_res.as_ptr() as CFArrayRef;
        let count = CFArrayGetCount(arr);
        let mut out = Vec::new();
        for i in 0..count {
            let dict = CFArrayGetValueAtIndex(arr, i) as CFDictionaryRef;
            if dict.is_null() {
                continue;
            }
            let acct_ptr = CFDictionaryGetValue(dict, kSecAttrAccount) as CFStringRef;
            if let Some(username) = cf_string_to_rust(acct_ptr) {
                if !username.is_empty() {
                    out.push(SavedCredentialSummary {
                        host: clean_host.clone(),
                        username,
                    });
                }
            }
        }
        out
    }
}

pub fn keychain_save_credential_native(
    host: &str,
    username: &str,
    password: &str,
    is_https: bool,
) -> Result<(), String> {
    let clean_host = normalize_host(host);
    let clean_user = username.trim();
    if clean_host.is_empty() || clean_user.is_empty() || password.is_empty() {
        return Err("Host, username, and password are required.".to_string());
    }
    unsafe {
        let Some(attrs) = OwnedMutableDict::new() else {
            return Err("Failed to allocate Keychain attributes.".to_string());
        };
        let Some(cf_host) = make_cf_string(&clean_host) else {
            return Err("Failed to encode host.".to_string());
        };
        let Some(cf_user) = make_cf_string(clean_user) else {
            return Err("Failed to encode username.".to_string());
        };
        let Some(cf_pass) = make_cf_data(password.as_bytes()) else {
            return Err("Failed to encode password.".to_string());
        };
        let Some(cf_label) = make_cf_string(&format!("Navigator ({clean_host})")) else {
            return Err("Failed to encode label.".to_string());
        };
        let Some(cf_comment) = make_cf_string(NAVIGATOR_KEYCHAIN_COMMENT) else {
            return Err("Failed to encode comment.".to_string());
        };

        let proto = if is_https {
            kSecAttrProtocolHTTPS
        } else {
            kSecAttrProtocolHTTP
        };

        attrs.set(kSecClass, kSecClassInternetPassword);
        attrs.set(kSecAttrServer, cf_host.as_ptr());
        attrs.set(kSecAttrAccount, cf_user.as_ptr());
        attrs.set(kSecAttrProtocol, proto);
        attrs.set(kSecAttrLabel, cf_label.as_ptr());
        attrs.set(kSecAttrComment, cf_comment.as_ptr());
        attrs.set(kSecValueData, cf_pass.as_ptr());

        let status = SecItemAdd(attrs.as_dict(), std::ptr::null_mut());
        if status == ERR_SEC_SUCCESS {
            return Ok(());
        }
        if status == ERR_SEC_DUPLICATE_ITEM {
            let Some(query) = OwnedMutableDict::new() else {
                return Err("Failed to allocate Keychain update query.".to_string());
            };
            query.set(kSecClass, kSecClassInternetPassword);
            query.set(kSecAttrServer, cf_host.as_ptr());
            query.set(kSecAttrAccount, cf_user.as_ptr());
            query.set(kSecAttrProtocol, proto);

            let Some(update) = OwnedMutableDict::new() else {
                return Err("Failed to allocate Keychain update dict.".to_string());
            };
            update.set(kSecValueData, cf_pass.as_ptr());
            update.set(kSecAttrComment, cf_comment.as_ptr());

            let upd_status = SecItemUpdate(query.as_dict(), update.as_dict());
            if upd_status == ERR_SEC_SUCCESS {
                return Ok(());
            }
            return Err(format!("Keychain update failed (OSStatus {upd_status})."));
        }
        Err(format!("Keychain save failed (OSStatus {status})."))
    }
}

pub fn keychain_delete_credential_native(host: &str, username: &str) -> Result<bool, String> {
    let clean_host = normalize_host(host);
    let clean_user = username.trim();
    if clean_host.is_empty() || clean_user.is_empty() {
        return Ok(false);
    }
    unsafe {
        let Some(query) = OwnedMutableDict::new() else {
            return Err("Failed to allocate Keychain delete query.".to_string());
        };
        let Some(cf_host) = make_cf_string(&clean_host) else {
            return Err("Failed to encode host.".to_string());
        };
        let Some(cf_user) = make_cf_string(clean_user) else {
            return Err("Failed to encode username.".to_string());
        };
        let Some(cf_comment) = make_cf_string(NAVIGATOR_KEYCHAIN_COMMENT) else {
            return Err("Failed to encode comment.".to_string());
        };
        query.set(kSecClass, kSecClassInternetPassword);
        query.set(kSecAttrServer, cf_host.as_ptr());
        query.set(kSecAttrAccount, cf_user.as_ptr());
        query.set(kSecAttrComment, cf_comment.as_ptr());

        let status = SecItemDelete(query.as_dict());
        if status == ERR_SEC_SUCCESS {
            Ok(true)
        } else if status == ERR_SEC_ITEM_NOT_FOUND {
            Ok(false)
        } else {
            Err(format!("Keychain delete failed (OSStatus {status})."))
        }
    }
}
