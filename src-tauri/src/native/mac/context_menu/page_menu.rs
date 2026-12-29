use super::{
    dispatch_context_action, dispatch_context_download, ACTIVE_MENU_CONTEXT,
    CONTEXT_MENU_INFO_PROVIDER, HOOKED_MENU_CLASSES,
};
use super::super::super::{ContextDownloadKind, ContextMenuAction};
use super::super::WK_LABELS;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, NSObject, Sel};
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSObjectProtocol, NSString, NSURL};
use objc2_web_kit::WKWebView;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;

thread_local! {
    static CONTEXT_MENU_HANDLER: RefCell<Option<Retained<WbContextMenuHandler>>> = const { RefCell::new(None) };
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

        #[unsafe(method(wbCopyCleanLink:))]
        unsafe fn wbCopyCleanLink(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::CopyCleanLink);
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

        #[unsafe(method(wbCopyCleanPageUrl:))]
        unsafe fn wbCopyCleanPageUrl(&self, _sender: *mut AnyObject) {
            dispatch_context_action(ContextMenuAction::CopyCleanPageUrl);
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
        if info
            .link_url
            .as_deref()
            .and_then(crate::url_clean::strip_tracking_params)
            .is_some()
        {
            if let Some(it) = make_menu_item(
                "Copy Clean Link",
                sel!(wbCopyCleanLink:),
                handler_ptr,
                "",
                0,
                true,
                Some("sparkles"),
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
        if page_url
            .as_deref()
            .and_then(crate::url_clean::strip_tracking_params)
            .is_some()
        {
            if let Some(it) = make_menu_item(
                "Copy Clean Page URL",
                sel!(wbCopyCleanPageUrl:),
                handler_ptr,
                "",
                0,
                true,
                Some("sparkles"),
            ) {
                top_items.push(it);
            }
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
