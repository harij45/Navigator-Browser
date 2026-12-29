use super::super::super::{
    BookmarkFolderMenuAction, BookmarkFolderMenuItem, BookmarkPickerAction,
    ClosedTabMenuAction, ClosedTabMenuEntry, TabContextMenuAction, TabSplitMenuInfo,
};
use super::super::{notify_nav_history_state};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject, Sel};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::NSView;
use objc2_foundation::{NSString, NSURL};
use objc2_web_kit::WKWebView;
use std::cell::RefCell;
use std::sync::{Arc, Mutex};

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

