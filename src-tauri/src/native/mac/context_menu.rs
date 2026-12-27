use super::super::{
    BookmarkFolderMenuAction, BookmarkFolderMenuItem, BookmarkPickerAction, ClosedTabMenuAction,
    ClosedTabMenuEntry, ContextDownloadKind, ContextMenuAction, ContextMenuPageInfo,
    TabContextMenuAction, TabSplitMenuInfo,
};
use super::{notify_nav_history_state, WK_LABELS};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, NSObject, Sel};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::NSView;
use objc2_foundation::{NSObjectProtocol, NSString, NSURL};
use objc2_web_kit::WKWebView;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

thread_local! {
    static CONTEXT_MENU_HANDLER: RefCell<Option<Retained<WbContextMenuHandler>>> = const { RefCell::new(None) };
}

type ContextMenuDownloadCb =
    Arc<dyn Fn(ContextDownloadKind, Option<String>, Option<String>) + Send + Sync>;
type ContextMenuActionCb =
    Arc<dyn Fn(ContextMenuAction, Option<String>, Option<String>) + Send + Sync>;
type ContextMenuInfoProvider =
    Arc<dyn Fn(Option<String>, Option<String>) -> ContextMenuPageInfo + Send + Sync>;

static CONTEXT_MENU_DOWNLOAD_CB: Mutex<Option<ContextMenuDownloadCb>> = Mutex::new(None);
static CONTEXT_MENU_ACTION_CB: Mutex<Option<ContextMenuActionCb>> = Mutex::new(None);
static CONTEXT_MENU_INFO_PROVIDER: Mutex<Option<ContextMenuInfoProvider>> = Mutex::new(None);
static HOOKED_MENU_CLASSES: OnceLock<Mutex<HashMap<usize, usize>>> = OnceLock::new();
static ACTIVE_MENU_CONTEXT: Mutex<Option<(Option<String>, Option<String>)>> = Mutex::new(None);

pub struct TabMenuTargetIvars {
    picked: RefCell<Option<i64>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WbTabContextMenuTarget"]
    #[ivars = TabMenuTargetIvars]
    pub struct WbTabContextMenuTarget;

    impl WbTabContextMenuTarget {
        #[unsafe(method(wbPickTabMenuItem:))]
        unsafe fn wb_pick_tab_menu_item(&self, sender: *mut AnyObject) {
            if !sender.is_null() {
                let tag: isize = msg_send![sender, tag];
                *self.ivars().picked.borrow_mut() = Some(tag as i64);
            }
        }
    }
);

impl WbTabContextMenuTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TabMenuTargetIvars {
            picked: RefCell::new(None),
        });
        unsafe { msg_send![super(this), init] }
    }
}

pub fn register_context_menu_download_handler<
    F: Fn(ContextDownloadKind, Option<String>, Option<String>) + Send + Sync + 'static,
>(
    cb: F,
) {
    *CONTEXT_MENU_DOWNLOAD_CB.lock().unwrap() = Some(Arc::new(cb));
}

pub fn register_context_menu_action_handler<
    F: Fn(ContextMenuAction, Option<String>, Option<String>) + Send + Sync + 'static,
>(
    cb: F,
) {
    *CONTEXT_MENU_ACTION_CB.lock().unwrap() = Some(Arc::new(cb));
}

pub fn register_context_menu_info_provider<
    F: Fn(Option<String>, Option<String>) -> ContextMenuPageInfo + Send + Sync + 'static,
>(
    cb: F,
) {
    *CONTEXT_MENU_INFO_PROVIDER.lock().unwrap() = Some(Arc::new(cb));
}

pub fn copy_text_to_clipboard_native(text: &str) {
    if text.is_empty() {
        return;
    }
    unsafe {
        let Some(pb_cls) = AnyClass::get(c"NSPasteboard") else {
            return;
        };
        let pb: Option<Retained<AnyObject>> = msg_send![pb_cls, generalPasteboard];
        let Some(pb) = pb else {
            return;
        };
        let _: isize = msg_send![&*pb, clearContents];
        let ns_text = NSString::from_str(text);
        let pb_type = NSString::from_str("public.utf8-plain-text");
        let _: Bool = msg_send![&*pb, setString: &*ns_text, forType: &*pb_type];
    }
}

fn dispatch_context_download(kind: ContextDownloadKind) {
    let cb_opt = CONTEXT_MENU_DOWNLOAD_CB.lock().unwrap().clone();
    let (label, page_url) = ACTIVE_MENU_CONTEXT
        .lock()
        .unwrap()
        .clone()
        .unwrap_or((None, None));
    if let Some(cb) = cb_opt {
        cb(kind, label, page_url);
    }
}

fn dispatch_context_action(action: ContextMenuAction) {
    let cb_opt = CONTEXT_MENU_ACTION_CB.lock().unwrap().clone();
    let (label, page_url) = ACTIVE_MENU_CONTEXT
        .lock()
        .unwrap()
        .clone()
        .unwrap_or((None, None));
    if let Some(cb) = cb_opt {
        cb(action, label, page_url);
    }
}

struct WbContextMenuHandlerIvars;

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = WbContextMenuHandlerIvars]
    struct WbContextMenuHandler;

    unsafe impl NSObjectProtocol for WbContextMenuHandler {}

    #[allow(non_snake_case)]
    impl WbContextMenuHandler {
        #[unsafe(method(validateMenuItem:))]
        unsafe fn validateMenuItem(&self, item: *mut AnyObject) -> Bool {
            if item.is_null() {
                return Bool::YES;
            }
            let tag: isize = msg_send![item, tag];
            Bool::new(tag >= 0)
        }

        #[unsafe(method(wbDownloadImage:))]
        unsafe fn wbDownloadImage(&self, _sender: *mut AnyObject) {
            dispatch_context_download(ContextDownloadKind::Image);
        }

        #[unsafe(method(wbDownloadLinkedFile:))]
        unsafe fn wbDownloadLinkedFile(&self, _sender: *mut AnyObject) {
            dispatch_context_download(ContextDownloadKind::Link);
        }

        #[unsafe(method(wbDownloadMedia:))]
        unsafe fn wbDownloadMedia(&self, _sender: *mut AnyObject) {
            dispatch_context_download(ContextDownloadKind::Media);
        }

        #[unsafe(method(wbGoBack:))]
        unsafe fn wbGoBack(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::Back);
        }

        #[unsafe(method(wbGoForward:))]
        unsafe fn wbGoForward(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::Forward);
        }

        #[unsafe(method(wbReload:))]
        unsafe fn wbReload(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::Reload);
        }

        #[unsafe(method(wbOpenLinkNewTab:))]
        unsafe fn wbOpenLinkNewTab(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::OpenLinkInNewTab);
        }

        #[unsafe(method(wbOpenLinkInSplitView:))]
        unsafe fn wbOpenLinkInSplitView(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::OpenLinkInSplitView);
        }

        #[unsafe(method(wbOpenLinkNewWindow:))]
        unsafe fn wbOpenLinkNewWindow(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::OpenLinkInNewWindow);
        }

        #[unsafe(method(wbOpenLinkPrivateWindow:))]
        unsafe fn wbOpenLinkPrivateWindow(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::OpenLinkInPrivateWindow);
        }

        #[unsafe(method(wbCopyLinkAddress:))]
        unsafe fn wbCopyLinkAddress(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::CopyLinkAddress);
        }

        #[unsafe(method(wbShareLink:))]
        unsafe fn wbShareLink(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::ShareLink);
        }

        #[unsafe(method(wbSharePage:))]
        unsafe fn wbSharePage(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::SharePage);
        }

        #[unsafe(method(wbOpenImageNewTab:))]
        unsafe fn wbOpenImageNewTab(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::OpenImageInNewTab);
        }

        #[unsafe(method(wbCopyImageAddress:))]
        unsafe fn wbCopyImageAddress(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::CopyImageAddress);
        }

        #[unsafe(method(wbSearchSelection:))]
        unsafe fn wbSearchSelection(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::SearchSelection);
        }

        #[unsafe(method(wbToggleBookmark:))]
        unsafe fn wbToggleBookmark(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::ToggleBookmark);
        }

        #[unsafe(method(wbToggleReaderMode:))]
        unsafe fn wbToggleReaderMode(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::ToggleReaderMode);
        }

        #[unsafe(method(wbCopyPageUrl:))]
        unsafe fn wbCopyPageUrl(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::CopyPageUrl);
        }

        #[unsafe(method(wbTranslatePage:))]
        unsafe fn wbTranslatePage(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::TranslatePage);
        }

        #[unsafe(method(wbTranslateSelection:))]
        unsafe fn wbTranslateSelection(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::TranslateSelection);
        }

        #[unsafe(method(wbFindInPage:))]
        unsafe fn wbFindInPage(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::FindInPage);
        }

        #[unsafe(method(wbPrintPage:))]
        unsafe fn wbPrintPage(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::PrintPage);
        }

        #[unsafe(method(wbViewPageSource:))]
        unsafe fn wbViewPageSource(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::ViewPageSource);
        }

        #[unsafe(method(wbTogglePictureInPicture:))]
        unsafe fn wbTogglePictureInPicture(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::TogglePictureInPicture);
        }

        #[unsafe(method(wbCaptureFullPage:))]
        unsafe fn wbCaptureFullPage(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::CaptureFullPage);
        }

        #[unsafe(method(wbCaptureSelection:))]
        unsafe fn wbCaptureSelection(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::CaptureSelection);
        }

        #[unsafe(method(wbSwapSplitLeft:))]
        unsafe fn wbSwapSplitLeft(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::SwapSplitLeft);
        }

        #[unsafe(method(wbSwapSplitRight:))]
        unsafe fn wbSwapSplitRight(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::SwapSplitRight);
        }

        #[unsafe(method(wbEqualizeSplitWidths:))]
        unsafe fn wbEqualizeSplitWidths(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::EqualizeSplitWidths);
        }

        #[unsafe(method(wbNewSplitTab:))]
        unsafe fn wbNewSplitTab(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::NewSplitTab);
        }

        #[unsafe(method(wbRemoveFromSplit:))]
        unsafe fn wbRemoveFromSplit(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::RemoveFromSplit);
        }

        #[unsafe(method(wbUnsplitAll:))]
        unsafe fn wbUnsplitAll(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::UnsplitAll);
        }
    }
);

impl WbContextMenuHandler {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let alloc = mtm
            .alloc::<WbContextMenuHandler>()
            .set_ivars(WbContextMenuHandlerIvars);
        unsafe { msg_send![super(alloc), init] }
    }
}

unsafe fn sf_symbol_image(name: &str) -> Option<Retained<AnyObject>> {
    let img_cls = AnyClass::get(c"NSImage")?;
    let ns_name = NSString::from_str(name);
    let img: Option<Retained<AnyObject>> = msg_send![
        img_cls,
        imageWithSystemSymbolName: &*ns_name,
        accessibilityDescription: std::ptr::null::<NSString>()
    ];
    img
}

unsafe fn make_menu_item(
    title: &str,
    action: Sel,
    target: *const AnyObject,
    key_equiv: &str,
    mod_mask: usize,
    enabled: bool,
    symbol: Option<&str>,
) -> Option<Retained<AnyObject>> {
    let mi_cls = AnyClass::get(c"NSMenuItem")?;
    let alloc: *mut AnyObject = msg_send![mi_cls, alloc];
    let title_ns = NSString::from_str(title);
    let key_ns = NSString::from_str(key_equiv);
    let ptr: *mut AnyObject = msg_send![
        alloc,
        initWithTitle: &*title_ns,
        action: action,
        keyEquivalent: &*key_ns
    ];
    let item = Retained::from_raw(ptr)?;
    let _: () = msg_send![&*item, setTarget: target];
    if !key_equiv.is_empty() && mod_mask != 0 {
        let _: () = msg_send![&*item, setKeyEquivalentModifierMask: mod_mask];
    }
    let _: () = msg_send![&*item, setTag: if enabled { 0isize } else { -1isize }];
    let _: () = msg_send![&*item, setEnabled: Bool::new(enabled)];
    if let Some(sym) = symbol {
        if let Some(img) = sf_symbol_image(sym) {
            let _: () = msg_send![&*item, setImage: &*img];
        }
    }
    Some(item)
}

unsafe fn make_separator_item() -> Option<Retained<AnyObject>> {
    let mi_cls = AnyClass::get(c"NSMenuItem")?;
    msg_send![mi_cls, separatorItem]
}

unsafe fn normalize_menu_separators(menu: *mut AnyObject) {
    if menu.is_null() {
        return;
    }
    loop {
        let count: isize = msg_send![menu, numberOfItems];
        if count <= 0 {
            break;
        }
        let first: *mut AnyObject = msg_send![menu, itemAtIndex: 0isize];
        let first_sep: bool = !first.is_null() && msg_send![first, isSeparatorItem];
        if first_sep {
            let _: () = msg_send![menu, removeItemAtIndex: 0isize];
            continue;
        }
        let last: *mut AnyObject = msg_send![menu, itemAtIndex: count - 1];
        let last_sep: bool = !last.is_null() && msg_send![last, isSeparatorItem];
        if last_sep {
            let _: () = msg_send![menu, removeItemAtIndex: count - 1];
            continue;
        }
        let mut removed_dup = false;
        let mut prev_sep = false;
        for i in 0..count {
            let item: *mut AnyObject = msg_send![menu, itemAtIndex: i];
            let is_sep: bool = !item.is_null() && msg_send![item, isSeparatorItem];
            if is_sep && prev_sep {
                let _: () = msg_send![menu, removeItemAtIndex: i];
                removed_dup = true;
                break;
            }
            prev_sep = is_sep;
        }
        if !removed_dup {
            break;
        }
    }
}

unsafe fn find_inspect_or_autofill_index(menu: *mut AnyObject) -> isize {
    let count: isize = msg_send![menu, numberOfItems];
    for i in 0..count {
        let item: *mut AnyObject = msg_send![menu, itemAtIndex: i];
        if item.is_null() {
            continue;
        }
        let ident: Option<Retained<NSString>> = msg_send![item, identifier];
        let title: Option<Retained<NSString>> = msg_send![item, title];
        let id_s = ident.map(|s| s.to_string()).unwrap_or_default();
        let t_s = title
            .map(|s| s.to_string().trim().to_ascii_lowercase())
            .unwrap_or_default();
        if id_s.contains("InspectElement")
            || t_s == "inspect element"
            || t_s == "autofill"
        {
            return i;
        }
    }
    count
}

unsafe fn build_browser_context_menu(
    wk: *mut AnyObject,
    menu: *mut AnyObject,
    handler_ptr: *const AnyObject,
    label: Option<&str>,
    page_url: Option<&str>,
) {
    let is_web_tab = label.is_some_and(|l| l.starts_with("tab-"));
    if !is_web_tab || menu.is_null() || wk.is_null() {
        return;
    }

    let info = CONTEXT_MENU_INFO_PROVIDER
        .lock()
        .unwrap()
        .clone()
        .map(|cb| cb(label.map(|s| s.to_string()), page_url.map(|s| s.to_string())))
        .unwrap_or_default();

    let can_go_back: bool = msg_send![wk, canGoBack];
    let can_go_forward: bool = msg_send![wk, canGoForward];

    let mut existing_titles: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    let mut reload_indices: Vec<isize> = Vec::new();
    let initial_count: isize = msg_send![menu, numberOfItems];
    for i in 0..initial_count {
        let item: *mut AnyObject = msg_send![menu, itemAtIndex: i];
        if item.is_null() {
            continue;
        }
        let ident: Option<Retained<NSString>> = msg_send![item, identifier];
        let title: Option<Retained<NSString>> = msg_send![item, title];
        let id_s = ident.map(|s| s.to_string()).unwrap_or_default();
        let t_low = title
            .map(|s| s.to_string().trim().to_ascii_lowercase())
            .unwrap_or_default();
        if !info.is_editable && (id_s.contains("Reload") || t_low == "reload") {
            reload_indices.push(i);
        } else if !t_low.is_empty() {
            existing_titles.insert(t_low);
        }
    }
    for idx in reload_indices.into_iter().rev() {
        let _: () = msg_send![menu, removeItemAtIndex: idx];
    }

    const CMD_MASK: usize = 1 << 20;
    const SHIFT_CMD_MASK: usize = (1 << 17) | (1 << 20);
    const OPT_CMD_MASK: usize = (1 << 19) | (1 << 20);
    let mut top_items: Vec<Retained<AnyObject>> = Vec::new();

    // 1. Selected text quick search
    if let Some(ref sel) = info.selected_text {
        let clean: String = sel.split_whitespace().collect::<Vec<_>>().join(" ");
        if !clean.is_empty() {
            let snippet = if clean.chars().count() > 28 {
                let s: String = clean.chars().take(27).collect();
                format!("{s}…")
            } else {
                clean
            };
            let engine = if info.search_engine_name.trim().is_empty() {
                "Web"
            } else {
                info.search_engine_name.trim()
            };
            if let Some(it) = make_menu_item(
                &format!("Search {engine} for “{snippet}”"),
                sel!(wbSearchSelection:),
                handler_ptr,
                "",
                0,
                true,
                Some("magnifyingglass"),
            ) {
                top_items.push(it);
            }
            if let Some(it) = make_menu_item(
                &format!("Translate “{snippet}”"),
                sel!(wbTranslateSelection:),
                handler_ptr,
                "",
                0,
                true,
                Some("translate"),
            ) {
                top_items.push(it);
            }
            if let Some(it) = make_menu_item(
                "Capture Selection",
                sel!(wbCaptureSelection:),
                handler_ptr,
                "",
                0,
                true,
                Some("crop"),
            ) {
                top_items.push(it);
            }
            if let Some(sep) = make_separator_item() {
                top_items.push(sep);
            }
        }
    }

    // 2. Link context actions
    if !info.is_editable && info.link_url.is_some() {
        if !existing_titles.contains("open link in new tab") {
            if let Some(it) = make_menu_item(
                "Open Link in New Tab",
                sel!(wbOpenLinkNewTab:),
                handler_ptr,
                "",
                0,
                true,
                Some("plus.square.on.square"),
            ) {
                top_items.push(it);
            }
        }
        if !existing_titles.contains("open link in split view") {
            if let Some(it) = make_menu_item(
                "Open Link in Split View",
                sel!(wbOpenLinkInSplitView:),
                handler_ptr,
                "",
                0,
                true,
                Some("rectangle.split.2x1"),
            ) {
                top_items.push(it);
            }
        }
        if !existing_titles.contains("open link in new window") {
            if let Some(it) = make_menu_item(
                "Open Link in New Window",
                sel!(wbOpenLinkNewWindow:),
                handler_ptr,
                "",
                0,
                true,
                Some("macwindow.badge.plus"),
            ) {
                top_items.push(it);
            }
        }
        if !existing_titles.contains("open link in private window") {
            if let Some(it) = make_menu_item(
                "Open Link in Private Window",
                sel!(wbOpenLinkPrivateWindow:),
                handler_ptr,
                "",
                0,
                true,
                Some("eye.slash"),
            ) {
                top_items.push(it);
            }
        }
        if !existing_titles.contains("copy link") && !existing_titles.contains("copy link address")
        {
            if let Some(it) = make_menu_item(
                "Copy Link Address",
                sel!(wbCopyLinkAddress:),
                handler_ptr,
                "",
                0,
                true,
                Some("link"),
            ) {
                top_items.push(it);
            }
        }
        if let Some(it) = make_menu_item(
            "Share Link…",
            sel!(wbShareLink:),
            handler_ptr,
            "",
            0,
            true,
            Some("square.and.arrow.up"),
        ) {
            top_items.push(it);
        }
        if let Some(sep) = make_separator_item() {
            top_items.push(sep);
        }
    }

    // 3. Image context actions
    if !info.is_editable && info.image_url.is_some() {
        if !existing_titles.contains("open image in new tab") {
            if let Some(it) = make_menu_item(
                "Open Image in New Tab",
                sel!(wbOpenImageNewTab:),
                handler_ptr,
                "",
                0,
                true,
                Some("photo"),
            ) {
                top_items.push(it);
            }
        }
        if !existing_titles.contains("copy image address") {
            if let Some(it) = make_menu_item(
                "Copy Image Address",
                sel!(wbCopyImageAddress:),
                handler_ptr,
                "",
                0,
                true,
                Some("link"),
            ) {
                top_items.push(it);
            }
        }
        if let Some(sep) = make_separator_item() {
            top_items.push(sep);
        }
    }

    // 3b. Native Picture-in-Picture action whenever the tab has an eligible or active PiP video
    let pip_active: bool = {
        let can_query: bool = msg_send![wk, respondsToSelector: sel!(_isPictureInPictureActive)];
        if can_query {
            msg_send![wk, _isPictureInPictureActive]
        } else {
            false
        }
    };
    let can_pip: bool = {
        let can_query: bool = msg_send![wk, respondsToSelector: sel!(_canTogglePictureInPicture)];
        if can_query {
            msg_send![wk, _canTogglePictureInPicture]
        } else {
            false
        }
    };
    let already_has_pip_item = existing_titles.contains("enter picture in picture")
        || existing_titles.contains("exit picture in picture");
    if !info.is_editable && (pip_active || can_pip) && !already_has_pip_item {
        let (pip_title, pip_sym) = if pip_active {
            ("Exit Picture in Picture", "pip.exit")
        } else {
            ("Enter Picture in Picture", "pip.enter")
        };
        if let Some(it) = make_menu_item(
            pip_title,
            sel!(wbTogglePictureInPicture:),
            handler_ptr,
            "",
            0,
            true,
            Some(pip_sym),
        ) {
            top_items.push(it);
            if let Some(sep) = make_separator_item() {
                top_items.push(sep);
            }
        }
    }

    // 4. Standard browser navigation & page tools
    if !info.is_editable {
        if let Some(it) = make_menu_item(
            "Back",
            sel!(wbGoBack:),
            handler_ptr,
            "[",
            CMD_MASK,
            can_go_back,
            Some("chevron.left"),
        ) {
            top_items.push(it);
        }
        if let Some(it) = make_menu_item(
            "Forward",
            sel!(wbGoForward:),
            handler_ptr,
            "]",
            CMD_MASK,
            can_go_forward,
            Some("chevron.right"),
        ) {
            top_items.push(it);
        }
        if let Some(it) = make_menu_item(
            "Reload",
            sel!(wbReload:),
            handler_ptr,
            "r",
            CMD_MASK,
            true,
            Some("arrow.clockwise"),
        ) {
            top_items.push(it);
        }
        if let Some(sep) = make_separator_item() {
            top_items.push(sep);
        }

        // Split View quick actions when the current pane is in a Split View
        if info.in_split {
            if let (Some(menu_cls), Some(item_cls)) =
                (AnyClass::get(c"NSMenu"), AnyClass::get(c"NSMenuItem"))
            {
                let sub_alloc: *mut AnyObject = msg_send![menu_cls, alloc];
                let sub_title = NSString::from_str("Split View");
                let sub_ptr: *mut AnyObject = msg_send![sub_alloc, initWithTitle: &*sub_title];
                if let Some(sub) = Retained::from_raw(sub_ptr) {
                    let _: () = msg_send![&*sub, setAutoenablesItems: Bool::NO];
                    if info.split_count == 2 {
                        let swap_sel = if info.can_move_split_left {
                            sel!(wbSwapSplitLeft:)
                        } else {
                            sel!(wbSwapSplitRight:)
                        };
                        if let Some(it) = make_menu_item(
                            "Swap Tabs",
                            swap_sel,
                            handler_ptr,
                            "",
                            0,
                            true,
                            Some("arrow.left.arrow.right"),
                        ) {
                            let _: () = msg_send![&*sub, addItem: &*it];
                        }
                    } else {
                        if info.can_move_split_left {
                            if let Some(it) = make_menu_item(
                                "Move Pane Left",
                                sel!(wbSwapSplitLeft:),
                                handler_ptr,
                                "",
                                0,
                                true,
                                Some("arrow.left.square"),
                            ) {
                                let _: () = msg_send![&*sub, addItem: &*it];
                            }
                        }
                        if info.can_move_split_right {
                            if let Some(it) = make_menu_item(
                                "Move Pane Right",
                                sel!(wbSwapSplitRight:),
                                handler_ptr,
                                "",
                                0,
                                true,
                                Some("arrow.right.square"),
                            ) {
                                let _: () = msg_send![&*sub, addItem: &*it];
                            }
                        }
                    }
                    if let Some(it) = make_menu_item(
                        "Equalize Widths",
                        sel!(wbEqualizeSplitWidths:),
                        handler_ptr,
                        "",
                        0,
                        info.can_equalize_split,
                        Some(if info.split_count > 2 {
                            "rectangle.split.3x1"
                        } else {
                            "rectangle.split.2x1"
                        }),
                    ) {
                        let _: () = msg_send![&*sub, addItem: &*it];
                    }
                    if info.can_add_split_tab {
                        if let Some(it) = make_menu_item(
                            "New Split Tab",
                            sel!(wbNewSplitTab:),
                            handler_ptr,
                            "",
                            0,
                            true,
                            Some("plus.square.on.square"),
                        ) {
                            let _: () = msg_send![&*sub, addItem: &*it];
                        }
                    }
                    if let Some(sep) = make_separator_item() {
                        let _: () = msg_send![&*sub, addItem: &*sep];
                    }
                    if info.split_count > 2 {
                        if let Some(it) = make_menu_item(
                            "Remove from Split View",
                            sel!(wbRemoveFromSplit:),
                            handler_ptr,
                            "",
                            0,
                            true,
                            Some("rectangle.portrait.and.arrow.right"),
                        ) {
                            let _: () = msg_send![&*sub, addItem: &*it];
                        }
                    }
                    if let Some(it) = make_menu_item(
                        "Exit Split View",
                        sel!(wbUnsplitAll:),
                        handler_ptr,
                        "",
                        0,
                        true,
                        Some("rectangle.arrowtriangle.2.outward"),
                    ) {
                        let _: () = msg_send![&*sub, addItem: &*it];
                    }

                    let root_alloc: *mut AnyObject = msg_send![item_cls, alloc];
                    let empty_k = NSString::from_str("");
                    let root_ptr: *mut AnyObject = msg_send![
                        root_alloc,
                        initWithTitle: &*sub_title,
                        action: Option::<Sel>::None,
                        keyEquivalent: &*empty_k
                    ];
                    if let Some(root_item) = Retained::from_raw(root_ptr) {
                        if let Some(img) = sf_symbol_image(if info.split_count > 2 {
                            "rectangle.split.3x1"
                        } else {
                            "rectangle.split.2x1"
                        }) {
                            let _: () = msg_send![&*root_item, setImage: &*img];
                        }
                        let _: () = msg_send![&*root_item, setSubmenu: &*sub];
                        top_items.push(root_item);
                        if let Some(sep) = make_separator_item() {
                            top_items.push(sep);
                        }
                    }
                }
            }
        }

        let bm_title = if info.is_bookmarked {
            "Remove Bookmark"
        } else {
            "Bookmark This Page"
        };
        let bm_sym = if info.is_bookmarked {
            "bookmark.fill"
        } else {
            "bookmark"
        };
        if let Some(it) = make_menu_item(
            bm_title,
            sel!(wbToggleBookmark:),
            handler_ptr,
            "d",
            CMD_MASK,
            page_url.is_some(),
            Some(bm_sym),
        ) {
            top_items.push(it);
        }
        if let Some(it) = make_menu_item(
            "Copy Page URL",
            sel!(wbCopyPageUrl:),
            handler_ptr,
            "",
            0,
            page_url.is_some(),
            Some("doc.on.doc"),
        ) {
            top_items.push(it);
        }
        let reader_title = if info.is_reader_mode {
            "Exit Reader Mode"
        } else {
            "Enter Reader Mode"
        };
        let reader_sym = if info.is_reader_mode {
            "doc.plaintext.fill"
        } else {
            "doc.plaintext"
        };
        if let Some(it) = make_menu_item(
            reader_title,
            sel!(wbToggleReaderMode:),
            handler_ptr,
            "r",
            SHIFT_CMD_MASK,
            page_url.is_some(),
            Some(reader_sym),
        ) {
            top_items.push(it);
        }
        if let Some(it) = make_menu_item(
            "Translate Page to English",
            sel!(wbTranslatePage:),
            handler_ptr,
            "",
            0,
            page_url.is_some(),
            Some("translate"),
        ) {
            top_items.push(it);
        }
        if let Some(it) = make_menu_item(
            "Find in Page…",
            sel!(wbFindInPage:),
            handler_ptr,
            "f",
            CMD_MASK,
            true,
            Some("magnifyingglass"),
        ) {
            top_items.push(it);
        }
        if let Some(it) = make_menu_item(
            "Capture Full Page",
            sel!(wbCaptureFullPage:),
            handler_ptr,
            "",
            0,
            page_url.is_some(),
            Some("camera.viewfinder"),
        ) {
            top_items.push(it);
        }
        if let Some(it) = make_menu_item(
            "Print…",
            sel!(wbPrintPage:),
            handler_ptr,
            "p",
            CMD_MASK,
            true,
            Some("printer"),
        ) {
            top_items.push(it);
        }
        if let Some(it) = make_menu_item(
            "View Page Source",
            sel!(wbViewPageSource:),
            handler_ptr,
            "u",
            OPT_CMD_MASK,
            page_url.is_some(),
            Some("chevron.left.forwardslash.chevron.right"),
        ) {
            top_items.push(it);
        }
        if let Some(sep) = make_separator_item() {
            top_items.push(sep);
        }
    }

    for (idx, item) in top_items.into_iter().enumerate() {
        let _: () = msg_send![menu, insertItem: &*item, atIndex: idx as isize];
    }

    // 5. Group all extension actions (both WebKit-injected `chrome.contextMenus` items
    // and manifest command shortcuts) under a single compact `Extensions` submenu so the
    // page context menu stays short and clean.
    let (ext_groups, loaded_ext_names) =
        crate::webext::collect_extension_context_menu_groups_on_main(&existing_titles, label);

    let loaded_name_set: std::collections::HashSet<String> =
        loaded_ext_names.into_iter().collect();

    // Pull any WebKit-injected top-level extension item/submenu (e.g. "Bitwarden >")
    // out of the root menu so we can merge it cleanly into the `Extensions` submenu.
    let mut webkit_ext_items: Vec<(String, Retained<AnyObject>)> = Vec::new();
    if !loaded_name_set.is_empty() {
        let mut to_remove: Vec<isize> = Vec::new();
        let cur_count: isize = msg_send![menu, numberOfItems];
        for i in 0..cur_count {
            let item: Option<Retained<AnyObject>> = msg_send![menu, itemAtIndex: i];
            let Some(item) = item else { continue };
            let is_sep: bool = msg_send![&*item, isSeparatorItem];
            if is_sep {
                continue;
            }
            let title_opt: Option<Retained<NSString>> = msg_send![&*item, title];
            let t_low = title_opt
                .map(|s| s.to_string().trim().to_ascii_lowercase())
                .unwrap_or_default();
            if !t_low.is_empty() && loaded_name_set.contains(&t_low) {
                webkit_ext_items.push((t_low, item));
                to_remove.push(i);
            }
        }
        for idx in to_remove.into_iter().rev() {
            let _: () = msg_send![menu, removeItemAtIndex: idx];
        }
    }

    if !ext_groups.is_empty() || !webkit_ext_items.is_empty() {
        if let (Some(menu_cls), Some(item_cls)) =
            (AnyClass::get(c"NSMenu"), AnyClass::get(c"NSMenuItem"))
        {
            let ext_menu_alloc: *mut AnyObject = msg_send![menu_cls, alloc];
            let ext_menu_title = NSString::from_str("Extensions");
            let ext_menu_ptr: *mut AnyObject =
                msg_send![ext_menu_alloc, initWithTitle: &*ext_menu_title];
            if let Some(ext_submenu) = Retained::from_raw(ext_menu_ptr) {
                let mut merged_webkit_indices: std::collections::HashSet<usize> =
                    std::collections::HashSet::new();

                for group in ext_groups {
                    let group_key = group.name.trim().to_ascii_lowercase();
                    // Check if WebKit already created a top-level item/submenu for this extension.
                    let matched_wk = webkit_ext_items
                        .iter()
                        .enumerate()
                        .find(|(idx, (k, _))| {
                            !merged_webkit_indices.contains(idx)
                                && (*k == group_key
                                    || k.starts_with(&group_key)
                                    || group_key.starts_with(k.as_str()))
                        })
                        .map(|(idx, _)| idx);

                    if let Some(wk_idx) = matched_wk {
                        merged_webkit_indices.insert(wk_idx);
                        let wk_item = &webkit_ext_items[wk_idx].1;
                        if let Some(ref icon) = group.icon {
                            let existing_img: *mut AnyObject = msg_send![&**wk_item, image];
                            if existing_img.is_null() {
                                let _: () = msg_send![&**wk_item, setImage: &**icon];
                            }
                        }
                        let existing_sub: *mut AnyObject = msg_send![&**wk_item, submenu];
                        if !existing_sub.is_null() {
                            if let Some(sep) = make_separator_item() {
                                let _: () = msg_send![existing_sub, addItem: &*sep];
                            }
                            for cmd_item in group.items {
                                let _: () = msg_send![existing_sub, addItem: &*cmd_item];
                            }
                            let _: () = msg_send![&*ext_submenu, addItem: &**wk_item];
                        } else {
                            // Wrap the single WebKit item + command items under a per-extension submenu.
                            let sub_alloc: *mut AnyObject = msg_send![menu_cls, alloc];
                            let ns_name = NSString::from_str(&group.name);
                            let sub_ptr: *mut AnyObject =
                                msg_send![sub_alloc, initWithTitle: &*ns_name];
                            if let Some(sub) = Retained::from_raw(sub_ptr) {
                                let _: () = msg_send![&*sub, addItem: &**wk_item];
                                if let Some(sep) = make_separator_item() {
                                    let _: () = msg_send![&*sub, addItem: &*sep];
                                }
                                for cmd_item in group.items {
                                    let _: () = msg_send![&*sub, addItem: &*cmd_item];
                                }
                                let parent_alloc: *mut AnyObject = msg_send![item_cls, alloc];
                                let empty_k = NSString::from_str("");
                                let parent_ptr: *mut AnyObject = msg_send![
                                    parent_alloc,
                                    initWithTitle: &*ns_name,
                                    action: Option::<Sel>::None,
                                    keyEquivalent: &*empty_k
                                ];
                                if let Some(parent_item) = Retained::from_raw(parent_ptr) {
                                    if let Some(ref icon) = group.icon {
                                        let _: () = msg_send![&*parent_item, setImage: &**icon];
                                    }
                                    let _: () = msg_send![&*parent_item, setSubmenu: &*sub];
                                    let _: () = msg_send![&*ext_submenu, addItem: &*parent_item];
                                }
                            }
                        }
                    } else {
                        // Create a clean per-extension submenu (e.g. "uBlock Origin Lite >").
                        let sub_alloc: *mut AnyObject = msg_send![menu_cls, alloc];
                        let ns_name = NSString::from_str(&group.name);
                        let sub_ptr: *mut AnyObject =
                            msg_send![sub_alloc, initWithTitle: &*ns_name];
                        if let Some(sub) = Retained::from_raw(sub_ptr) {
                            for cmd_item in group.items {
                                let _: () = msg_send![&*sub, addItem: &*cmd_item];
                            }
                            let parent_alloc: *mut AnyObject = msg_send![item_cls, alloc];
                            let empty_k = NSString::from_str("");
                            let parent_ptr: *mut AnyObject = msg_send![
                                parent_alloc,
                                initWithTitle: &*ns_name,
                                action: Option::<Sel>::None,
                                keyEquivalent: &*empty_k
                            ];
                            if let Some(parent_item) = Retained::from_raw(parent_ptr) {
                                if let Some(ref icon) = group.icon {
                                    let _: () = msg_send![&*parent_item, setImage: &**icon];
                                }
                                let _: () = msg_send![&*parent_item, setSubmenu: &*sub];
                                let _: () = msg_send![&*ext_submenu, addItem: &*parent_item];
                            }
                        }
                    }
                }

                // Append any remaining WebKit-injected extension items that had no manifest commands.
                for (idx, (_, wk_item)) in webkit_ext_items.into_iter().enumerate() {
                    if !merged_webkit_indices.contains(&idx) {
                        let _: () = msg_send![&*ext_submenu, addItem: &*wk_item];
                    }
                }

                let sub_count: isize = msg_send![&*ext_submenu, numberOfItems];
                if sub_count > 0 {
                    let root_alloc: *mut AnyObject = msg_send![item_cls, alloc];
                    let empty_k = NSString::from_str("");
                    let root_ptr: *mut AnyObject = msg_send![
                        root_alloc,
                        initWithTitle: &*ext_menu_title,
                        action: Option::<Sel>::None,
                        keyEquivalent: &*empty_k
                    ];
                    if let Some(root_item) = Retained::from_raw(root_ptr) {
                        if let Some(img_cls) = AnyClass::get(c"NSImage") {
                            let sym = NSString::from_str("puzzlepiece.extension");
                            let img: *mut AnyObject = msg_send![
                                img_cls,
                                imageWithSystemSymbolName: &*sym,
                                accessibilityDescription: std::ptr::null::<NSString>()
                            ];
                            if !img.is_null() {
                                let _: () = msg_send![&*root_item, setImage: img];
                            }
                        }
                        let _: () = msg_send![&*root_item, setSubmenu: &*ext_submenu];

                        let mut ext_section: Vec<Retained<AnyObject>> = Vec::new();
                        if let Some(sep) = make_separator_item() {
                            ext_section.push(sep);
                        }
                        ext_section.push(root_item);
                        if let Some(sep) = make_separator_item() {
                            ext_section.push(sep);
                        }
                        let insert_at = find_inspect_or_autofill_index(menu);
                        for (offset, item) in ext_section.into_iter().enumerate() {
                            let _: () = msg_send![
                                menu,
                                insertItem: &*item,
                                atIndex: insert_at + (offset as isize)
                            ];
                        }
                    }
                }
            }
        }
    }

    normalize_menu_separators(menu);
}

fn classify_download_menu_selector(ident: &str, title: &str) -> Option<Sel> {
    let title_lower = title.trim().to_ascii_lowercase();
    if ident.contains("DownloadImage") || title_lower == "download image" {
        Some(sel!(wbDownloadImage:))
    } else if ident.contains("DownloadLinkedFile") || title_lower == "download linked file" {
        Some(sel!(wbDownloadLinkedFile:))
    } else if ident.contains("DownloadMedia")
        || ident.contains("DownloadVideo")
        || ident.contains("DownloadAudio")
        || matches!(
            title_lower.as_str(),
            "download video" | "download audio" | "download media"
        )
    {
        Some(sel!(wbDownloadMedia:))
    } else {
        None
    }
}

unsafe fn rewrite_download_menu_items(menu: *mut AnyObject, handler_ptr: *const AnyObject) {
    if menu.is_null() || handler_ptr.is_null() {
        return;
    }
    let count: isize = msg_send![menu, numberOfItems];
    for i in 0..count {
        let item: *mut AnyObject = msg_send![menu, itemAtIndex: i];
        if item.is_null() {
            continue;
        }
        let ident: Option<Retained<NSString>> = msg_send![item, identifier];
        let title: Option<Retained<NSString>> = msg_send![item, title];
        let ident_str = ident.as_ref().map(|s| s.to_string()).unwrap_or_default();
        let title_str = title.as_ref().map(|s| s.to_string()).unwrap_or_default();

        if let Some(action_sel) = classify_download_menu_selector(&ident_str, &title_str) {
            let _: () = msg_send![item, setTarget: handler_ptr];
            let _: () = msg_send![item, setAction: action_sel];
            let _: () = msg_send![item, setEnabled: Bool::YES];
        }

        let sub: *mut AnyObject = msg_send![item, submenu];
        if !sub.is_null() {
            rewrite_download_menu_items(sub, handler_ptr);
        }
    }
}

unsafe extern "C-unwind" fn wb_will_open_menu(
    this: *mut AnyObject,
    cmd: Sel,
    menu: *mut AnyObject,
    event: *mut AnyObject,
) {
    if !this.is_null() {
        let cls = objc2::ffi::object_getClass(this.cast()) as usize;
        let orig_addr = HOOKED_MENU_CLASSES
            .get()
            .and_then(|m| m.lock().unwrap().get(&cls).copied());
        if let Some(addr) = orig_addr {
            if addr != 0 {
                type OrigFn =
                    unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject);
                let orig: OrigFn = std::mem::transmute(addr);
                orig(this, cmd, menu, event);
            }
        }
    }

    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if this.is_null() || menu.is_null() {
            return;
        }
        let label = WK_LABELS
            .get()
            .and_then(|m| m.lock().unwrap().get(&(this as usize)).cloned());
        let cur_url: Option<Retained<NSURL>> = msg_send![this, URL];
        let page_url = cur_url
            .and_then(|u| u.absoluteString())
            .map(|s| s.to_string());
        *ACTIVE_MENU_CONTEXT.lock().unwrap() = Some((label.clone(), page_url.clone()));

        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        CONTEXT_MENU_HANDLER.with(|cell| {
            let mut guard = cell.borrow_mut();
            let handler = guard.get_or_insert_with(|| WbContextMenuHandler::new(mtm));
            let handler_ptr: *const AnyObject = (&**handler as *const WbContextMenuHandler).cast();
            rewrite_download_menu_items(menu, handler_ptr);
            build_browser_context_menu(
                this,
                menu,
                handler_ptr,
                label.as_deref(),
                page_url.as_deref(),
            );
        });
    }));
}

pub unsafe fn install_context_menu_hook_on_wk(wk: &WKWebView, label: &str) {
    WK_LABELS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap()
        .insert(wk as *const WKWebView as usize, label.to_string());

    let obj_ptr = (wk as *const WKWebView as *mut WKWebView).cast();
    let cls = objc2::ffi::object_getClass(obj_ptr);
    if cls.is_null() {
        return;
    }
    let cls_key = cls as usize;
    let hooked = HOOKED_MENU_CLASSES.get_or_init(|| Mutex::new(HashMap::new()));
    if hooked.lock().unwrap().contains_key(&cls_key) {
        return;
    }

    let menu_sel = sel!(willOpenMenu:withEvent:);
    let method = objc2::ffi::class_getInstanceMethod(cls.cast(), menu_sel);
    if method.is_null() {
        return;
    }
    let orig_imp = objc2::ffi::method_getImplementation(method);
    let types = objc2::ffi::method_getTypeEncoding(method);
    let new_imp: Imp = std::mem::transmute(
        wb_will_open_menu
            as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject),
    );
    let added = objc2::ffi::class_addMethod(
        cls as *mut AnyClass as *mut _,
        menu_sel,
        new_imp,
        types,
    );
    let stored_imp = if added.as_bool() {
        orig_imp
    } else {
        objc2::ffi::method_setImplementation(method as *mut _, new_imp)
    };
    let orig_addr = stored_imp.map(|f| f as usize).unwrap_or(0);
    hooked.lock().unwrap().insert(cls_key, orig_addr);
}


pub fn show_tab_context_menu_native(
    webview: &tauri::Webview,
    is_pinned: bool,
    is_muted: bool,
    is_web: bool,
    can_sleep: bool,
    can_close_others: bool,
    can_close_right: bool,
    selected_count: usize,
    split_ctx: TabSplitMenuInfo,
) -> tokio::sync::oneshot::Receiver<Option<TabContextMenuAction>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = webview.with_webview(move |pv| unsafe {
        let mut result: Option<TabContextMenuAction> = None;
        if let Some(mtm) = MainThreadMarker::new() {
            let ns_view = pv.inner() as *const NSView;
            if !ns_view.is_null() {
                let view_ref = &*ns_view;
                if let Some(window) = view_ref.window() {
                    let Some(menu_cls) = AnyClass::get(c"NSMenu") else {
                        if let Some(s) = tx_cell.lock().unwrap().take() {
                            let _ = s.send(None);
                        }
                        return;
                    };
                    let Some(item_cls) = AnyClass::get(c"NSMenuItem") else {
                        if let Some(s) = tx_cell.lock().unwrap().take() {
                            let _ = s.send(None);
                        }
                        return;
                    };

                    let target = WbTabContextMenuTarget::new(mtm);
                    let menu: *mut AnyObject = msg_send![menu_cls, alloc];
                    let title_empty = NSString::from_str("");
                    let menu: *mut AnyObject = msg_send![menu, initWithTitle: &*title_empty];
                    let _: () = msg_send![menu, setAutoenablesItems: Bool::NO];

                    let add_item = |title: &str, tag: isize, enabled: bool, symbol: &str| {
                        let item: *mut AnyObject = msg_send![item_cls, alloc];
                        let ns_t = NSString::from_str(title);
                        let ns_k = NSString::from_str("");
                        let item: *mut AnyObject = msg_send![
                            item,
                            initWithTitle: &*ns_t,
                            action: sel!(wbPickTabMenuItem:),
                            keyEquivalent: &*ns_k
                        ];
                        let _: () = msg_send![item, setTarget: &*target];
                        let _: () = msg_send![item, setTag: tag];
                        let _: () = msg_send![item, setEnabled: Bool::new(enabled)];
                        if let Some(img_cls) = AnyClass::get(c"NSImage") {
                            let ns_sym = NSString::from_str(symbol);
                            let img: *mut AnyObject = msg_send![
                                img_cls,
                                imageWithSystemSymbolName: &*ns_sym,
                                accessibilityDescription: std::ptr::null::<NSString>()
                            ];
                            if !img.is_null() {
                                let _: () = msg_send![item, setImage: img];
                            }
                        }
                        let _: () = msg_send![menu, addItem: item];
                        let _: () = msg_send![item, release];
                    };

                    if selected_count > 1 {
                        if split_ctx.can_split_selected && (selected_count == 2 || selected_count == 3) {
                            add_item(
                                &format!("Open {selected_count} Tabs in Split View"),
                                15,
                                true,
                                "rectangle.split.2x1",
                            );
                            let sep_sp: *mut AnyObject = msg_send![item_cls, separatorItem];
                            let _: () = msg_send![menu, addItem: sep_sp];
                        }
                        let pin_label = if is_pinned {
                            format!("Unpin {selected_count} Tabs")
                        } else {
                            format!("Pin {selected_count} Tabs")
                        };
                        let mute_label = if is_muted {
                            format!("Unmute {selected_count} Tabs")
                        } else {
                            format!("Mute {selected_count} Tabs")
                        };
                        add_item(
                            &pin_label,
                            1,
                            true,
                            if is_pinned { "pin.slash" } else { "pin" },
                        );
                        add_item(
                            &format!("Duplicate {selected_count} Tabs"),
                            2,
                            true,
                            "plus.square.on.square",
                        );
                        add_item(
                            &format!("Reload {selected_count} Tabs"),
                            3,
                            true,
                            "arrow.clockwise",
                        );
                        add_item(
                            &mute_label,
                            4,
                            true,
                            if is_muted { "speaker.wave.2" } else { "speaker.slash" },
                        );
                        let sep: *mut AnyObject = msg_send![item_cls, separatorItem];
                        let _: () = msg_send![menu, addItem: sep];
                        add_item(&format!("Close {selected_count} Tabs"), 5, true, "xmark");
                    } else {
                        let mut added_split = false;
                        if !split_ctx.is_active && split_ctx.can_add_to_active_split {
                            add_item("Add to Split View", 9, true, "rectangle.split.2x1");
                            added_split = true;
                        } else if split_ctx.is_active && split_ctx.can_split_with_new {
                            add_item("New Split Tab", 10, true, "rectangle.split.2x1");
                            added_split = true;
                        }
                        if split_ctx.in_split {
                            if split_ctx.split_count == 2 {
                                let swap_tag = if split_ctx.can_move_left { 12 } else { 13 };
                                add_item("Swap Tabs", swap_tag, true, "arrow.left.arrow.right");
                            } else {
                                if split_ctx.can_move_left {
                                    add_item("Move Pane Left", 12, true, "arrow.left.square");
                                }
                                if split_ctx.can_move_right {
                                    add_item("Move Pane Right", 13, true, "arrow.right.square");
                                }
                            }
                            add_item(
                                "Equalize Widths",
                                16,
                                split_ctx.can_equalize,
                                if split_ctx.split_count > 2 {
                                    "rectangle.split.3x1"
                                } else {
                                    "rectangle.split.2x1"
                                },
                            );
                            add_item(
                                if split_ctx.split_count == 2 {
                                    "Exit Split View"
                                } else {
                                    "Remove from Split View"
                                },
                                11,
                                true,
                                "rectangle.arrowtriangle.2.outward",
                            );
                            if split_ctx.split_count > 2 {
                                add_item("Exit Split View", 14, true, "rectangle");
                            }
                            added_split = true;
                        }
                        if added_split {
                            let sep_sp: *mut AnyObject = msg_send![item_cls, separatorItem];
                            let _: () = msg_send![menu, addItem: sep_sp];
                        }

                        add_item(
                            if is_pinned { "Unpin Tab" } else { "Pin Tab" },
                            1,
                            true,
                            if is_pinned { "pin.slash" } else { "pin" },
                        );
                        add_item("Duplicate Tab", 2, true, "plus.square.on.square");
                        add_item("Reload Tab", 3, is_web, "arrow.clockwise");
                        add_item(
                            if is_muted { "Unmute Tab" } else { "Mute Tab" },
                            4,
                            is_web,
                            if is_muted { "speaker.wave.2" } else { "speaker.slash" },
                        );
                        add_item("Put Tab to Sleep", 8, can_sleep, "moon.zzz");

                        let sep: *mut AnyObject = msg_send![item_cls, separatorItem];
                        let _: () = msg_send![menu, addItem: sep];

                        add_item("Close Tab", 5, true, "xmark");
                        add_item("Close Other Tabs", 6, can_close_others, "xmark.square");
                        add_item("Close Tabs to the Right", 7, can_close_right, "arrow.right.to.line");
                    }

                    let win_pt = window.mouseLocationOutsideOfEventStream();
                    let local_pt = view_ref.convertPoint_fromView(win_pt, None);
                    let _: Bool = msg_send![
                        menu,
                        popUpMenuPositioningItem: std::ptr::null::<AnyObject>(),
                        atLocation: local_pt,
                        inView: view_ref
                    ];
                    let _: () = msg_send![menu, release];

                    result = match *target.ivars().picked.borrow() {
                        Some(1) => Some(TabContextMenuAction::TogglePin),
                        Some(2) => Some(TabContextMenuAction::Duplicate),
                        Some(3) => Some(TabContextMenuAction::Reload),
                        Some(4) => Some(TabContextMenuAction::ToggleMute),
                        Some(5) => Some(TabContextMenuAction::Close),
                        Some(6) => Some(TabContextMenuAction::CloseOthers),
                        Some(7) => Some(TabContextMenuAction::CloseToRight),
                        Some(8) => Some(TabContextMenuAction::PutToSleep),
                        Some(9) => Some(TabContextMenuAction::SplitWithActive),
                        Some(10) => Some(TabContextMenuAction::NewSplitTab),
                        Some(11) => Some(TabContextMenuAction::RemoveFromSplit),
                        Some(12) => Some(TabContextMenuAction::SwapSplitLeft),
                        Some(13) => Some(TabContextMenuAction::SwapSplitRight),
                        Some(14) => Some(TabContextMenuAction::UnsplitAll),
                        Some(15) => Some(TabContextMenuAction::SplitSelectedTabs),
                        Some(16) => Some(TabContextMenuAction::EqualizeSplitWidths),
                        _ => None,
                    };
                }
            }
        }
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(result);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(None);
        }
    }
    rx
}

pub fn show_back_forward_menu_native(webview: &tauri::Webview, is_back: bool) {
    let label = webview.label().to_string();
    let _ = webview.with_webview(move |pv| unsafe {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let wk = pv.inner() as *const WKWebView;
        let ns_view = pv.inner() as *const NSView;
        if wk.is_null() || ns_view.is_null() {
            return;
        }
        let wk_ref = &*wk;
        let view_ref = &*ns_view;
        let Some(window) = view_ref.window() else {
            return;
        };
        let bf_list: *mut AnyObject = msg_send![wk_ref, backForwardList];
        if bf_list.is_null() {
            return;
        }
        let list_arr: *mut AnyObject = if is_back {
            msg_send![bf_list, backList]
        } else {
            msg_send![bf_list, forwardList]
        };
        if list_arr.is_null() {
            return;
        }
        let count: usize = msg_send![list_arr, count];
        if count == 0 {
            return;
        }
        let Some(menu_cls) = AnyClass::get(c"NSMenu") else {
            return;
        };
        let Some(item_cls) = AnyClass::get(c"NSMenuItem") else {
            return;
        };

        let indices: Vec<usize> = if is_back {
            (0..count).rev().take(15).collect()
        } else {
            (0..count).take(15).collect()
        };

        let mut retained_items: Vec<Retained<AnyObject>> = Vec::with_capacity(indices.len());
        let target = WbTabContextMenuTarget::new(mtm);
        let menu: *mut AnyObject = msg_send![menu_cls, alloc];
        let title_empty = NSString::from_str("");
        let menu: *mut AnyObject = msg_send![menu, initWithTitle: &*title_empty];
        let _: () = msg_send![menu, setAutoenablesItems: Bool::NO];

        for (pos, &orig_idx) in indices.iter().enumerate() {
            let bf_item: Option<Retained<AnyObject>> = msg_send![list_arr, objectAtIndex: orig_idx];
            let Some(bf_item) = bf_item else {
                continue;
            };
            let title_opt: Option<Retained<NSString>> = msg_send![&*bf_item, title];
            let url_opt: Option<Retained<NSURL>> = msg_send![&*bf_item, URL];
            let url_str = url_opt
                .and_then(|u| u.absoluteString())
                .map(|s| s.to_string())
                .unwrap_or_default();
            let raw_title = title_opt
                .map(|s| s.to_string())
                .unwrap_or_default();
            let display = if !raw_title.trim().is_empty() {
                raw_title.trim().to_string()
            } else if !url_str.is_empty() {
                url_str.clone()
            } else {
                "Untitled".to_string()
            };
            let truncated = if display.chars().count() > 64 {
                let mut s: String = display.chars().take(63).collect();
                s.push('…');
                s
            } else {
                display
            };
            retained_items.push(bf_item);

            let menu_item: *mut AnyObject = msg_send![item_cls, alloc];
            let ns_t = NSString::from_str(&truncated);
            let ns_k = NSString::from_str("");
            let menu_item: *mut AnyObject = msg_send![
                menu_item,
                initWithTitle: &*ns_t,
                action: sel!(wbPickTabMenuItem:),
                keyEquivalent: &*ns_k
            ];
            let _: () = msg_send![menu_item, setTarget: &*target];
            let _: () = msg_send![menu_item, setTag: (pos as isize) + 1];
            let _: () = msg_send![menu_item, setEnabled: Bool::YES];
            if !url_str.is_empty() {
                let ns_tip = NSString::from_str(&url_str);
                let _: () = msg_send![menu_item, setToolTip: &*ns_tip];
            }
            let _: () = msg_send![menu, addItem: menu_item];
            let _: () = msg_send![menu_item, release];
        }

        if retained_items.is_empty() {
            let _: () = msg_send![menu, release];
            return;
        }

        let content_view = window.contentView();
        let popup_view: &NSView = content_view.as_deref().unwrap_or(view_ref);
        let win_pt = window.mouseLocationOutsideOfEventStream();
        let local_pt = popup_view.convertPoint_fromView(win_pt, None);
        let _: Bool = msg_send![
            menu,
            popUpMenuPositioningItem: std::ptr::null::<AnyObject>(),
            atLocation: local_pt,
            inView: popup_view
        ];
        let _: () = msg_send![menu, release];

        let picked_tag = *target.ivars().picked.borrow();
        if let Some(tag) = picked_tag {
            if tag >= 1 {
                let idx = (tag - 1) as usize;
                if let Some(picked_bf) = retained_items.get(idx) {
                    if wk_ref.isLoading() {
                        wk_ref.stopLoading();
                    }
                    let _: *mut AnyObject =
                        msg_send![wk_ref, goToBackForwardListItem: &**picked_bf];
                    notify_nav_history_state(&label, wk_ref.canGoBack(), wk_ref.canGoForward());
                }
            }
        }
    });
}

pub fn show_closed_tabs_menu_native(
    webview: &tauri::Webview,
    entries: Vec<ClosedTabMenuEntry>,
) -> tokio::sync::oneshot::Receiver<Option<ClosedTabMenuAction>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = webview.with_webview(move |pv| unsafe {
        let mut result: Option<ClosedTabMenuAction> = None;
        if let Some(mtm) = MainThreadMarker::new() {
            let ns_view = pv.inner() as *const NSView;
            if !ns_view.is_null() {
                let view_ref = &*ns_view;
                if let Some(window) = view_ref.window() {
                    if let (Some(menu_cls), Some(item_cls)) =
                        (AnyClass::get(c"NSMenu"), AnyClass::get(c"NSMenuItem"))
                    {
                        let target = WbTabContextMenuTarget::new(mtm);
                        let menu: *mut AnyObject = msg_send![menu_cls, alloc];
                        let title_empty = NSString::from_str("");
                        let menu: *mut AnyObject = msg_send![menu, initWithTitle: &*title_empty];
                        let _: () = msg_send![menu, setAutoenablesItems: Bool::NO];

                        const SHIFT_CMD_MASK: usize = (1 << 17) | (1 << 20);
                        let add_item = |title: &str,
                                        tag: isize,
                                        enabled: bool,
                                        key_equiv: &str,
                                        mask: usize,
                                        symbol: Option<&str>,
                                        tooltip: Option<&str>| {
                            let item: *mut AnyObject = msg_send![item_cls, alloc];
                            let ns_t = NSString::from_str(title);
                            let ns_k = NSString::from_str(key_equiv);
                            let item: *mut AnyObject = msg_send![
                                item,
                                initWithTitle: &*ns_t,
                                action: sel!(wbPickTabMenuItem:),
                                keyEquivalent: &*ns_k
                            ];
                            if mask != 0 {
                                let _: () = msg_send![item, setKeyEquivalentModifierMask: mask];
                            }
                            let _: () = msg_send![item, setTarget: &*target];
                            let _: () = msg_send![item, setTag: tag];
                            let _: () = msg_send![item, setEnabled: Bool::new(enabled)];
                            if let Some(sym_name) = symbol {
                                if let Some(img_cls) = AnyClass::get(c"NSImage") {
                                    let ns_sym = NSString::from_str(sym_name);
                                    let img: *mut AnyObject = msg_send![
                                        img_cls,
                                        imageWithSystemSymbolName: &*ns_sym,
                                        accessibilityDescription: std::ptr::null::<NSString>()
                                    ];
                                    if !img.is_null() {
                                        let _: () = msg_send![item, setImage: img];
                                    }
                                }
                            }
                            if let Some(tip) = tooltip {
                                if !tip.is_empty() {
                                    let ns_tip = NSString::from_str(tip);
                                    let _: () = msg_send![item, setToolTip: &*ns_tip];
                                }
                            }
                            let _: () = msg_send![menu, addItem: item];
                            let _: () = msg_send![item, release];
                        };

                        if entries.is_empty() {
                            add_item(
                                "No Recently Closed Tabs",
                                0,
                                false,
                                "",
                                0,
                                Some("clock.arrow.circlepath"),
                                None,
                            );
                        } else {
                            add_item(
                                "Reopen Last Closed Tab",
                                -1,
                                true,
                                "t",
                                SHIFT_CMD_MASK,
                                Some("arrow.uturn.backward"),
                                None,
                            );
                            let sep1: *mut AnyObject = msg_send![item_cls, separatorItem];
                            let _: () = msg_send![menu, addItem: sep1];

                            for (pos, entry) in entries.iter().take(10).enumerate() {
                                let raw = if !entry.title.trim().is_empty() {
                                    entry.title.trim()
                                } else {
                                    entry.url.trim()
                                };
                                let truncated = if raw.chars().count() > 56 {
                                    let mut s: String = raw.chars().take(55).collect();
                                    s.push('…');
                                    s
                                } else {
                                    raw.to_string()
                                };
                                add_item(
                                    &truncated,
                                    (pos as isize) + 1,
                                    true,
                                    "",
                                    0,
                                    Some("globe"),
                                    Some(&entry.url),
                                );
                            }

                            let sep2: *mut AnyObject = msg_send![item_cls, separatorItem];
                            let _: () = msg_send![menu, addItem: sep2];
                            add_item(
                                "Clear Recently Closed",
                                -2,
                                true,
                                "",
                                0,
                                Some("trash"),
                                None,
                            );
                        }

                        let win_pt = window.mouseLocationOutsideOfEventStream();
                        let local_pt = view_ref.convertPoint_fromView(win_pt, None);
                        let _: Bool = msg_send![
                            menu,
                            popUpMenuPositioningItem: std::ptr::null::<AnyObject>(),
                            atLocation: local_pt,
                            inView: view_ref
                        ];
                        let _: () = msg_send![menu, release];

                        let picked_tag = *target.ivars().picked.borrow();
                        result = match picked_tag {
                            Some(-1) => Some(ClosedTabMenuAction::ReopenLast),
                            Some(-2) => Some(ClosedTabMenuAction::ClearAll),
                            Some(tag) if tag >= 1 => entries
                                .get((tag - 1) as usize)
                                .map(|e| ClosedTabMenuAction::Reopen(e.closed_index)),
                            _ => None,
                        };
                    }
                }
            }
        }
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(result);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(None);
        }
    }
    rx
}

/// Show a native macOS dropdown NSMenu for a Bookmarks Bar folder (with recursive nested
/// subfolders and "Open All in Tabs") anchored directly under the clicked folder pill.
pub fn show_bookmark_folder_menu_native(
    bar_webview: &tauri::Webview,
    root_folder: String,
    entries: Vec<BookmarkFolderMenuItem>,
    all_folders: Vec<String>,
    anchor_x: Option<f64>,
) -> tokio::sync::oneshot::Receiver<Option<BookmarkFolderMenuAction>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = bar_webview.with_webview(move |pv| unsafe {
        let mut result: Option<BookmarkFolderMenuAction> = None;
        let ns_view = pv.inner() as *const NSView;
        if !ns_view.is_null() {
            let view_ref = &*ns_view;
            if let Some(window) = view_ref.window() {
                if let Some(mtm) = MainThreadMarker::new() {
                    if let (Some(menu_cls), Some(item_cls)) =
                        (AnyClass::get(c"NSMenu"), AnyClass::get(c"NSMenuItem"))
                    {
                        let target = WbTabContextMenuTarget::new(mtm);
                        let target_ptr: *const AnyObject =
                            (&*target) as *const WbTabContextMenuTarget as *const AnyObject;
                        let img_cls = AnyClass::get(c"NSImage");
                        let mut tag_actions: Vec<BookmarkFolderMenuAction> = Vec::new();

                        fn populate_folder_menu(
                            menu: *mut AnyObject,
                            menu_cls: &AnyClass,
                            item_cls: &AnyClass,
                            img_cls: Option<&AnyClass>,
                            target_ptr: *const AnyObject,
                            folder_path: &str,
                            entries: &[BookmarkFolderMenuItem],
                            all_folders: &[String],
                            tag_actions: &mut Vec<BookmarkFolderMenuAction>,
                        ) {
                            unsafe {
                                let prefix = format!("{folder_path}/");
                                let mut direct_children: Vec<String> = all_folders
                                    .iter()
                                    .filter_map(|f| {
                                        let rest = f.strip_prefix(&prefix)?;
                                        let first = rest.split('/').next()?.trim();
                                        if first.is_empty() {
                                            None
                                        } else {
                                            Some(format!("{folder_path}/{first}"))
                                        }
                                    })
                                    .collect();
                                direct_children.sort();
                                direct_children.dedup();

                                let direct_entries: Vec<&BookmarkFolderMenuItem> = entries
                                    .iter()
                                    .filter(|e| e.folder == folder_path)
                                    .collect();

                                let add_leaf = |target_menu: *mut AnyObject,
                                                title: &str,
                                                action: Option<BookmarkFolderMenuAction>,
                                                symbol: Option<&str>,
                                                tooltip: Option<&str>,
                                                actions: &mut Vec<BookmarkFolderMenuAction>| {
                                    let ns_t = NSString::from_str(title);
                                    let ns_k = NSString::from_str("");
                                    let item: *mut AnyObject = msg_send![item_cls, alloc];
                                    let sel_opt = if action.is_some() {
                                        Some(sel!(wbPickTabMenuItem:))
                                    } else {
                                        None
                                    };
                                    let item: *mut AnyObject = msg_send![
                                        item,
                                        initWithTitle: &*ns_t,
                                        action: sel_opt,
                                        keyEquivalent: &*ns_k
                                    ];
                                    if let Some(act) = action {
                                        actions.push(act);
                                        let tag = actions.len() as isize;
                                        let _: () = msg_send![item, setTarget: target_ptr];
                                        let _: () = msg_send![item, setTag: tag];
                                        let _: () = msg_send![item, setEnabled: Bool::YES];
                                    } else {
                                        let _: () = msg_send![item, setEnabled: Bool::NO];
                                    }
                                    if let (Some(cls), Some(sym)) = (img_cls, symbol) {
                                        let ns_sym = NSString::from_str(sym);
                                        let img: *mut AnyObject = msg_send![
                                            cls,
                                            imageWithSystemSymbolName: &*ns_sym,
                                            accessibilityDescription: std::ptr::null::<NSString>()
                                        ];
                                        if !img.is_null() {
                                            let _: () = msg_send![item, setImage: img];
                                        }
                                    }
                                    if let Some(tip) = tooltip {
                                        if !tip.is_empty() {
                                            let ns_tip = NSString::from_str(tip);
                                            let _: () = msg_send![item, setToolTip: &*ns_tip];
                                        }
                                    }
                                    let _: () = msg_send![target_menu, addItem: item];
                                    let _: () = msg_send![item, release];
                                };

                                for child_path in &direct_children {
                                    let label = child_path
                                        .rsplit('/')
                                        .next()
                                        .unwrap_or(child_path.as_str());
                                    let ns_t = NSString::from_str(label);
                                    let ns_k = NSString::from_str("");
                                    let item: *mut AnyObject = msg_send![item_cls, alloc];
                                    let item: *mut AnyObject = msg_send![
                                        item,
                                        initWithTitle: &*ns_t,
                                        action: Option::<Sel>::None,
                                        keyEquivalent: &*ns_k
                                    ];
                                    if let Some(cls) = img_cls {
                                        let ns_sym = NSString::from_str("folder");
                                        let img: *mut AnyObject = msg_send![
                                            cls,
                                            imageWithSystemSymbolName: &*ns_sym,
                                            accessibilityDescription: std::ptr::null::<NSString>()
                                        ];
                                        if !img.is_null() {
                                            let _: () = msg_send![item, setImage: img];
                                        }
                                    }
                                    let sub: *mut AnyObject = msg_send![menu_cls, alloc];
                                    let sub: *mut AnyObject = msg_send![sub, initWithTitle: &*ns_t];
                                    let _: () = msg_send![sub, setAutoenablesItems: Bool::NO];
                                    populate_folder_menu(
                                        sub,
                                        menu_cls,
                                        item_cls,
                                        img_cls,
                                        target_ptr,
                                        child_path,
                                        entries,
                                        all_folders,
                                        tag_actions,
                                    );
                                    let _: () = msg_send![item, setSubmenu: sub];
                                    let _: () = msg_send![sub, release];
                                    let _: () = msg_send![menu, addItem: item];
                                    let _: () = msg_send![item, release];
                                }

                                if !direct_children.is_empty() && !direct_entries.is_empty() {
                                    let sep: *mut AnyObject = msg_send![item_cls, separatorItem];
                                    let _: () = msg_send![menu, addItem: sep];
                                }

                                for entry in &direct_entries {
                                    let raw = if !entry.title.trim().is_empty() {
                                        entry.title.trim()
                                    } else {
                                        entry.url.trim()
                                    };
                                    let truncated = if raw.chars().count() > 52 {
                                        let mut s: String = raw.chars().take(51).collect();
                                        s.push('…');
                                        s
                                    } else {
                                        raw.to_string()
                                    };
                                    add_leaf(
                                        menu,
                                        &truncated,
                                        Some(BookmarkFolderMenuAction::OpenUrl {
                                            url: entry.url.clone(),
                                            new_tab: false,
                                        }),
                                        Some("globe"),
                                        Some(&entry.url),
                                        tag_actions,
                                    );
                                }

                                let total_in_subtree = entries
                                    .iter()
                                    .filter(|e| {
                                        e.folder == folder_path || e.folder.starts_with(&prefix)
                                    })
                                    .count();

                                if direct_children.is_empty() && direct_entries.is_empty() {
                                    add_leaf(
                                        menu,
                                        "Empty Folder",
                                        None,
                                        Some("folder"),
                                        None,
                                        tag_actions,
                                    );
                                } else if total_in_subtree > 0 {
                                    let sep: *mut AnyObject = msg_send![item_cls, separatorItem];
                                    let _: () = msg_send![menu, addItem: sep];
                                    let open_all_label = if total_in_subtree == 1 {
                                        "Open in New Tab".to_string()
                                    } else {
                                        format!("Open All ({total_in_subtree}) in Tabs")
                                    };
                                    add_leaf(
                                        menu,
                                        &open_all_label,
                                        Some(BookmarkFolderMenuAction::OpenAllInFolder(
                                            folder_path.to_string(),
                                        )),
                                        Some("square.on.square"),
                                        None,
                                        tag_actions,
                                    );
                                }
                            }
                        }

                        let ns_title = NSString::from_str(&root_folder);
                        let menu: *mut AnyObject = msg_send![menu_cls, alloc];
                        let menu: *mut AnyObject = msg_send![menu, initWithTitle: &*ns_title];
                        let _: () = msg_send![menu, setAutoenablesItems: Bool::NO];

                        populate_folder_menu(
                            menu,
                            menu_cls,
                            item_cls,
                            img_cls,
                            target_ptr,
                            &root_folder,
                            &entries,
                            &all_folders,
                            &mut tag_actions,
                        );

                        let local_pt = if let Some(ax) = anchor_x {
                            let bounds = view_ref.bounds();
                            let y = if view_ref.isFlipped() {
                                bounds.size.height
                            } else {
                                0.0
                            };
                            objc2_foundation::NSPoint::new(ax.max(4.0), y)
                        } else {
                            let win_pt = window.mouseLocationOutsideOfEventStream();
                            view_ref.convertPoint_fromView(win_pt, None)
                        };
                        let _: Bool = msg_send![
                            menu,
                            popUpMenuPositioningItem: std::ptr::null::<AnyObject>(),
                            atLocation: local_pt,
                            inView: view_ref
                        ];
                        let _: () = msg_send![menu, release];

                        let picked_tag = *target.ivars().picked.borrow();
                        if let Some(tag) = picked_tag {
                            if tag >= 1 {
                                let idx = (tag - 1) as usize;
                                if let Some(mut act) = tag_actions.get(idx).cloned() {
                                    // Honor Cmd/Middle click to open bookmark in a new tab
                                    if let BookmarkFolderMenuAction::OpenUrl {
                                        ref mut new_tab, ..
                                    } = act
                                    {
                                        if let Some(ev_cls) = AnyClass::get(c"NSEvent") {
                                            let mods: usize = msg_send![ev_cls, modifierFlags];
                                            if (mods & (1usize << 20)) != 0 {
                                                *new_tab = true;
                                            }
                                        }
                                    }
                                    result = Some(act);
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(result);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(None);
        }
    }
    rx
}

/// Show a quick native macOS folder picker menu when right-clicking the Bookmark Star button
/// so users can save or move the active page directly into any bookmark folder.
pub fn show_bookmark_folder_picker_native(
    bar_webview: &tauri::Webview,
    current_folder: Option<String>,
    folders: Vec<String>,
    is_bookmarked: bool,
) -> tokio::sync::oneshot::Receiver<Option<BookmarkPickerAction>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = bar_webview.with_webview(move |pv| unsafe {
        let mut result: Option<BookmarkPickerAction> = None;
        let ns_view = pv.inner() as *const NSView;
        if !ns_view.is_null() {
            let view_ref = &*ns_view;
            if let Some(window) = view_ref.window() {
                if let Some(mtm) = MainThreadMarker::new() {
                    if let (Some(menu_cls), Some(item_cls)) =
                        (AnyClass::get(c"NSMenu"), AnyClass::get(c"NSMenuItem"))
                    {
                        let target = WbTabContextMenuTarget::new(mtm);
                        let target_ptr: *const AnyObject =
                            (&*target) as *const WbTabContextMenuTarget as *const AnyObject;
                        let img_cls = AnyClass::get(c"NSImage");
                        let ns_title = NSString::from_str("Bookmark Folder");
                        let menu: *mut AnyObject = msg_send![menu_cls, alloc];
                        let menu: *mut AnyObject = msg_send![menu, initWithTitle: &*ns_title];
                        let _: () = msg_send![menu, setAutoenablesItems: Bool::NO];

                        let add_item = |title: &str,
                                        tag: isize,
                                        enabled: bool,
                                        checked: bool,
                                        symbol: Option<&str>| {
                            let ns_t = NSString::from_str(title);
                            let ns_k = NSString::from_str("");
                            let item: *mut AnyObject = msg_send![item_cls, alloc];
                            let sel_opt = if enabled {
                                Some(sel!(wbPickTabMenuItem:))
                            } else {
                                None
                            };
                            let item: *mut AnyObject = msg_send![
                                item,
                                initWithTitle: &*ns_t,
                                action: sel_opt,
                                keyEquivalent: &*ns_k
                            ];
                            if enabled {
                                let _: () = msg_send![item, setTarget: target_ptr];
                                let _: () = msg_send![item, setTag: tag];
                            }
                            let _: () = msg_send![item, setEnabled: Bool::new(enabled)];
                            if checked {
                                let _: () = msg_send![item, setState: 1isize];
                            }
                            if let (Some(cls), Some(sym)) = (img_cls, symbol) {
                                let ns_sym = NSString::from_str(sym);
                                let img: *mut AnyObject = msg_send![
                                    cls,
                                    imageWithSystemSymbolName: &*ns_sym,
                                    accessibilityDescription: std::ptr::null::<NSString>()
                                ];
                                if !img.is_null() {
                                    let _: () = msg_send![item, setImage: img];
                                }
                            }
                            let _: () = msg_send![menu, addItem: item];
                            let _: () = msg_send![item, release];
                        };

                        add_item(
                            if is_bookmarked {
                                "Move Bookmark to Folder"
                            } else {
                                "Save Bookmark to Folder"
                            },
                            0,
                            false,
                            false,
                            None,
                        );
                        for (idx, folder) in folders.iter().enumerate() {
                            let is_cur = current_folder.as_deref() == Some(folder.as_str());
                            let label = folder.replace('/', " / ");
                            add_item(
                                &label,
                                (idx as isize) + 1,
                                true,
                                is_cur,
                                Some("folder"),
                            );
                        }
                        let sep: *mut AnyObject = msg_send![item_cls, separatorItem];
                        let _: () = msg_send![menu, addItem: sep];
                        if is_bookmarked {
                            add_item("Remove Bookmark", -1, true, false, Some("trash"));
                        }
                        add_item(
                            "Manage Bookmarks & Folders…",
                            -2,
                            true,
                            false,
                            Some("book"),
                        );

                        let win_pt = window.mouseLocationOutsideOfEventStream();
                        let local_pt = view_ref.convertPoint_fromView(win_pt, None);
                        let _: Bool = msg_send![
                            menu,
                            popUpMenuPositioningItem: std::ptr::null::<AnyObject>(),
                            atLocation: local_pt,
                            inView: view_ref
                        ];
                        let _: () = msg_send![menu, release];

                        result = match *target.ivars().picked.borrow() {
                            Some(-1) => Some(BookmarkPickerAction::RemoveBookmark),
                            Some(-2) => Some(BookmarkPickerAction::ManageBookmarks),
                            Some(tag) if tag >= 1 => folders
                                .get((tag - 1) as usize)
                                .cloned()
                                .map(BookmarkPickerAction::SaveToFolder),
                            _ => None,
                        };
                    }
                }
            }
        }
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(result);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(None);
        }
    }
    rx
}

