use crate::downloads::{effective_download_dir, DownloadManager, DownloadsSnapshot};
use crate::media_remux::MediaRemuxServer;
use crate::settings::{load_browser_settings, BrowserSettings};
use crate::storage::{
    load_session, mark_session_started, AutofillStore, BookmarkStore, HistoryStore,
    PdfViewPrefsStore, SavedSession, SitePermissionStore, SiteZoomStore,
};
use crate::suggestions::SuggestionManager;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::{Mutex, RwLock};
use std::time::Instant;
use tokio::sync::oneshot;
use url::Url;

pub const INTERNAL_HISTORY_URL: &str = "navigator://history";
pub const INTERNAL_BOOKMARKS_URL: &str = "navigator://bookmarks";
pub const INTERNAL_PASSWORDS_URL: &str = "navigator://passwords";
pub const INTERNAL_EXTENSIONS_URL: &str = "navigator://extensions";
pub const INTERNAL_SETTINGS_URL: &str = "navigator://settings";
pub const INTERNAL_ABOUT_URL: &str = "navigator://about";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InternalPage {
    History,
    Bookmarks,
    Passwords,
    Extensions,
    Settings,
    About,
}

impl InternalPage {
    pub fn from_url(raw: &str) -> Option<Self> {
        let clean = raw.trim().trim_end_matches('/').to_ascii_lowercase();
        match clean.as_str() {
            "navigator://history" => Some(Self::History),
            "navigator://bookmarks" => Some(Self::Bookmarks),
            "navigator://passwords" => Some(Self::Passwords),
            "navigator://extensions" => Some(Self::Extensions),
            "navigator://settings" => Some(Self::Settings),
            "navigator://about" => Some(Self::About),
            _ => None,
        }
    }

    pub fn url(self) -> &'static str {
        match self {
            Self::History => INTERNAL_HISTORY_URL,
            Self::Bookmarks => INTERNAL_BOOKMARKS_URL,
            Self::Passwords => INTERNAL_PASSWORDS_URL,
            Self::Extensions => INTERNAL_EXTENSIONS_URL,
            Self::Settings => INTERNAL_SETTINGS_URL,
            Self::About => INTERNAL_ABOUT_URL,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::History => "History",
            Self::Bookmarks => "Bookmarks",
            Self::Passwords => "Passwords",
            Self::Extensions => "Extensions",
            Self::Settings => "Settings",
            Self::About => "About Navigator",
        }
    }

    pub fn webview_label(self) -> &'static str {
        match self {
            Self::History => "browser-history",
            Self::Bookmarks => "browser-bookmarks",
            Self::Passwords => "browser-passwords",
            Self::Extensions => "browser-extensions",
            Self::Settings => "browser-settings",
            Self::About => "browser-about",
        }
    }

    pub fn html_path(self) -> &'static str {
        match self {
            Self::History => "history.html",
            Self::Bookmarks => "bookmarks.html",
            Self::Passwords => "passwords.html",
            Self::Extensions => "extensions.html",
            Self::Settings => "settings.html",
            Self::About => "about.html",
        }
    }

    pub const ALL: [Self; 6] = [
        Self::History,
        Self::Bookmarks,
        Self::Passwords,
        Self::Extensions,
        Self::Settings,
        Self::About,
    ];
}

pub fn default_title_for_url(raw_url: &str) -> String {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return "New Tab".to_string();
    }
    if let Some(page) = InternalPage::from_url(trimmed) {
        return page.title().to_string();
    }
    if let Ok(parsed) = Url::parse(trimmed) {
        if parsed.scheme() == "navigator" && parsed.host_str() == Some("view-source") {
            return "Page Source".to_string();
        }
        if parsed.scheme() == "navigator" && parsed.host_str() == Some("image") {
            if let Some((_, p)) = parsed.query_pairs().find(|(k, _)| k == "path") {
                if let Some(name) = std::path::Path::new(p.as_ref())
                    .file_name()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.is_empty())
                {
                    return name.to_string();
                }
            }
            return "Image Viewer".to_string();
        }
        if parsed.scheme() == "file" {
            if let Ok(fp) = parsed.to_file_path() {
                if let Some(name) = fp
                    .file_name()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.is_empty())
                {
                    return name.to_string();
                }
            }
        }
        if let Some(host) = parsed.host_str() {
            let clean = host.strip_prefix("www.").unwrap_or(host);
            if !clean.is_empty() {
                return clean.to_string();
            }
        }
    }
    trimmed.to_string()
}

fn default_tab_zoom() -> f64 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserTab {
    pub id: String,
    pub url: String,
    pub title: String,
    pub favicon: Option<String>,
    pub audible: bool,
    pub muted: bool,
    pub loading: bool,
    #[serde(default)]
    pub progress: f64,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default = "default_tab_zoom")]
    pub zoom: f64,
    #[serde(default)]
    pub reader_mode: bool,
    #[serde(default)]
    pub sleeping: bool,
    #[serde(default)]
    pub screen_sharing: bool,
    #[serde(default)]
    pub can_go_back: bool,
    #[serde(default)]
    pub can_go_forward: bool,
    #[serde(skip)]
    pub last_active_at: Option<Instant>,
}

impl BrowserTab {
    pub fn new_home(id: String) -> Self {
        Self {
            id,
            url: String::new(),
            title: "New Tab".to_string(),
            favicon: None,
            audible: false,
            muted: false,
            loading: false,
            progress: 0.0,
            pinned: false,
            zoom: 1.0,
            reader_mode: false,
            sleeping: false,
            screen_sharing: false,
            can_go_back: false,
            can_go_forward: false,
            last_active_at: Some(Instant::now()),
        }
    }

    pub fn for_internal(id: String, page: InternalPage) -> Self {
        Self {
            id,
            url: page.url().to_string(),
            title: page.title().to_string(),
            favicon: None,
            audible: false,
            muted: false,
            loading: false,
            progress: 0.0,
            pinned: false,
            zoom: 1.0,
            reader_mode: false,
            sleeping: false,
            screen_sharing: false,
            can_go_back: false,
            can_go_forward: false,
            last_active_at: Some(Instant::now()),
        }
    }

    pub fn for_url(id: String, url: &str) -> Self {
        let clean = url.trim().to_string();
        if let Some(page) = InternalPage::from_url(&clean) {
            return Self::for_internal(id, page);
        }
        let title = default_title_for_url(&clean);
        Self {
            id,
            url: clean,
            title,
            favicon: None,
            audible: false,
            muted: false,
            loading: true,
            progress: 0.08,
            pinned: false,
            zoom: 1.0,
            reader_mode: false,
            sleeping: false,
            screen_sharing: false,
            can_go_back: false,
            can_go_forward: false,
            last_active_at: Some(Instant::now()),
        }
    }

    pub fn is_home(&self) -> bool {
        self.url.trim().is_empty()
    }

    pub fn internal_page(&self) -> Option<InternalPage> {
        InternalPage::from_url(&self.url)
    }

    pub fn is_internal(&self) -> bool {
        self.internal_page().is_some()
    }

    pub fn is_web(&self) -> bool {
        !self.is_home() && !self.is_internal()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosedTab {
    pub url: String,
    pub title: String,
    pub favicon: Option<String>,
    pub index: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosedWindow {
    pub id: String,
    pub tabs: Vec<ClosedTab>,
    pub closed_at: String,
}

pub fn win_wv_label(win_id: &str, base: &str) -> String {
    if win_id == "main" {
        base.to_string()
    } else {
        format!("{base}__{win_id}")
    }
}

pub const MAX_SPLIT_PANES: usize = 3;
pub const MIN_SPLIT_RATIO: f64 = 0.18;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SplitGroup {
    pub id: String,
    pub tab_ids: Vec<String>,
    pub ratios: Vec<f64>,
}

fn normalize_ratios(len: usize, raw: &[f64]) -> Vec<f64> {
    if len == 0 {
        return Vec::new();
    }
    let min_r = MIN_SPLIT_RATIO.min(1.0 / (len as f64));
    let mut vals: Vec<f64> = if raw.len() == len {
        raw.iter()
            .map(|&v| if v.is_finite() && v > 0.0 { v } else { 1.0 / (len as f64) })
            .collect()
    } else {
        vec![1.0 / (len as f64); len]
    };
    let sum: f64 = vals.iter().sum();
    if sum <= 0.0 || !sum.is_finite() {
        return vec![1.0 / (len as f64); len];
    }
    for v in &mut vals {
        *v /= sum;
    }
    // Enforce minimum share per pane while keeping sum == 1.0.
    let mut clamped = vec![false; len];
    let mut remaining = 1.0;
    loop {
        let mut changed = false;
        let mut free_sum = 0.0;
        for i in 0..len {
            if !clamped[i] {
                if vals[i] < min_r {
                    vals[i] = min_r;
                    clamped[i] = true;
                    remaining -= min_r;
                    changed = true;
                } else {
                    free_sum += vals[i];
                }
            }
        }
        if !changed {
            if free_sum > 0.0 {
                for i in 0..len {
                    if !clamped[i] {
                        vals[i] = vals[i] / free_sum * remaining.max(0.0);
                    }
                }
            }
            break;
        }
    }
    vals
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChromeStateSnapshot {
    pub window_id: String,
    pub tabs: Vec<BrowserTab>,
    pub active_tab_id: Option<String>,
    pub active_tab: Option<BrowserTab>,
    pub active_tab_bookmarked: bool,
    pub active_tab_is_pdf: bool,
    pub can_reopen_closed_tab: bool,
    pub is_private: bool,
    pub window_focused: bool,
    pub show_bookmarks_bar: bool,
    pub split_groups: Vec<SplitGroup>,
    pub state_seq: u64,
}

pub struct WindowTabState {
    pub id: String,
    pub is_private: bool,
    pub persist_session: bool,
    pub tabs: Vec<BrowserTab>,
    pub active_tab_id: Option<String>,
    pub split_groups: Vec<SplitGroup>,
    pub created_tab_webviews: HashSet<String>,
    pub tab_lru: Vec<String>,
    pub closed_tabs: Vec<ClosedTab>,
    pub window_focused: bool,
}

impl WindowTabState {
    pub fn active_tab(&self) -> Option<&BrowserTab> {
        if let Some(id) = self.active_tab_id.as_deref() {
            if let Some(tab) = self.tabs.iter().find(|t| t.id == id) {
                return Some(tab);
            }
        }
        self.tabs.first()
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut BrowserTab> {
        let active_id = self.active_tab_id.clone();
        if let Some(id) = active_id {
            if let Some(pos) = self.tabs.iter().position(|t| t.id == id) {
                return self.tabs.get_mut(pos);
            }
        }
        self.tabs.first_mut()
    }

    pub fn tab_by_id(&self, tab_id: &str) -> Option<&BrowserTab> {
        self.tabs.iter().find(|t| t.id == tab_id)
    }

    pub fn tab_by_id_mut(&mut self, tab_id: &str) -> Option<&mut BrowserTab> {
        self.tabs.iter_mut().find(|t| t.id == tab_id)
    }

    /// Count open tabs showing real websites (excludes blank homepage and internal `navigator://` tabs).
    pub fn web_tab_count(&self) -> usize {
        self.tabs.iter().filter(|t| t.is_web()).count()
    }

    pub fn touch_tab_lru(&mut self, tab_id: &str) {
        self.tab_lru.retain(|id| id != tab_id);
        self.tab_lru.push(tab_id.to_string());
    }

    pub fn push_closed_tab(&mut self, tab: &BrowserTab, index: usize) {
        if self.is_private || tab.is_home() {
            return;
        }
        self.closed_tabs.push(ClosedTab {
            url: tab.url.clone(),
            title: tab.title.clone(),
            favicon: tab.favicon.clone(),
            index,
        });
        if self.closed_tabs.len() > 25 {
            self.closed_tabs.remove(0);
        }
    }

    pub fn move_tab(&mut self, tab_id: &str, to_index: usize) -> bool {
        let Some(from_idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return false;
        };
        if self.tabs.len() <= 1 {
            return false;
        }
        let is_pinned = self.tabs[from_idx].pinned;
        let pinned_count = self.tabs.iter().filter(|t| t.pinned).count();

        // Dragging any tab inside a split group moves the entire split group together
        // as one cohesive unit without breaking it apart.
        if !is_pinned {
            if let Some(group_ids) = self
                .split_group_for_tab(tab_id)
                .map(|g| g.tab_ids.clone())
            {
                let member_set: HashSet<&str> = group_ids.iter().map(|s| s.as_str()).collect();
                let before_order: Vec<String> = self.tabs.iter().map(|t| t.id.clone()).collect();
                let old_group_start = self
                    .tabs
                    .iter()
                    .position(|t| member_set.contains(t.id.as_str()))
                    .unwrap_or(from_idx);

                let mut members_by_id: HashMap<String, BrowserTab> = HashMap::new();
                let mut remaining: Vec<BrowserTab> = Vec::with_capacity(self.tabs.len());
                for t in self.tabs.drain(..) {
                    if member_set.contains(t.id.as_str()) {
                        members_by_id.insert(t.id.clone(), t);
                    } else {
                        remaining.push(t);
                    }
                }
                let mut insert_pos = to_index.clamp(pinned_count, remaining.len());
                let moving_right = insert_pos > old_group_start;
                for other in &self.split_groups {
                    if other.tab_ids.iter().any(|id| id == tab_id) {
                        continue;
                    }
                    let other_set: HashSet<&str> =
                        other.tab_ids.iter().map(|s| s.as_str()).collect();
                    let positions: Vec<usize> = remaining
                        .iter()
                        .enumerate()
                        .filter(|(_, t)| other_set.contains(t.id.as_str()))
                        .map(|(i, _)| i)
                        .collect();
                    if let (Some(&first), Some(&last)) = (positions.first(), positions.last()) {
                        if insert_pos > first && insert_pos <= last {
                            insert_pos = if moving_right { last + 1 } else { first };
                        }
                    }
                }
                let block: Vec<BrowserTab> = group_ids
                    .iter()
                    .filter_map(|id| members_by_id.remove(id))
                    .collect();
                for (offset, tab) in block.into_iter().enumerate() {
                    remaining.insert(insert_pos + offset, tab);
                }
                self.tabs = remaining;
                self.normalize_split_groups();
                let after_order: Vec<String> = self.tabs.iter().map(|t| t.id.clone()).collect();
                return before_order != after_order;
            }
        }

        let (min_idx, max_idx) = if is_pinned {
            (0, pinned_count.saturating_sub(1))
        } else {
            (pinned_count, self.tabs.len().saturating_sub(1))
        };
        let mut target_idx = to_index.clamp(min_idx, max_idx);
        if from_idx == target_idx {
            return false;
        }
        let moving_right = target_idx > from_idx;
        let tab = self.tabs.remove(from_idx);
        if !is_pinned {
            for g in &self.split_groups {
                let member_set: HashSet<&str> = g.tab_ids.iter().map(|s| s.as_str()).collect();
                let positions: Vec<usize> = self
                    .tabs
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| member_set.contains(t.id.as_str()))
                    .map(|(i, _)| i)
                    .collect();
                if let (Some(&first), Some(&last)) = (positions.first(), positions.last()) {
                    if target_idx > first && target_idx <= last {
                        target_idx = if moving_right { last + 1 } else { first };
                    }
                }
            }
        }
        let insert_idx = target_idx.min(self.tabs.len());
        self.tabs.insert(insert_idx, tab);
        self.normalize_split_groups();
        true
    }

    pub fn set_tab_pinned(&mut self, tab_id: &str, pinned: bool) -> bool {
        let Some(from_idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return false;
        };
        if self.tabs[from_idx].pinned == pinned {
            return false;
        }
        if pinned {
            self.remove_tab_from_split(tab_id);
        }
        let Some(from_idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return false;
        };
        let mut tab = self.tabs.remove(from_idx);
        tab.pinned = pinned;
        let pinned_count = self.tabs.iter().filter(|t| t.pinned).count();
        self.tabs.insert(pinned_count, tab);
        self.normalize_split_groups();
        true
    }

    pub fn split_group_for_tab(&self, tab_id: &str) -> Option<&SplitGroup> {
        self.split_groups
            .iter()
            .find(|g| g.tab_ids.iter().any(|id| id == tab_id))
    }

    pub fn active_split_group(&self) -> Option<&SplitGroup> {
        let aid = self.active_tab().map(|t| t.id.as_str())?;
        self.split_group_for_tab(aid)
    }

    pub fn visible_tab_ids(&self) -> Vec<String> {
        if let Some(group) = self.active_split_group() {
            return group.tab_ids.clone();
        }
        if let Some(active) = self.active_tab() {
            vec![active.id.clone()]
        } else {
            Vec::new()
        }
    }

    /// Returns true when a web tab is either explicitly put to sleep or currently
    /// unloaded in memory (no native WebView created yet and not visible).
    pub fn is_tab_effectively_sleeping(&self, tab: &BrowserTab) -> bool {
        if !tab.is_web() {
            return false;
        }
        if self.visible_tab_ids().iter().any(|id| id == &tab.id) {
            return false;
        }
        if tab.sleeping {
            return true;
        }
        !tab.loading && !self.created_tab_webviews.contains(&tab.id)
    }

    pub fn normalize_split_groups(&mut self) {
        let valid_unpinned: HashSet<String> = self
            .tabs
            .iter()
            .filter(|t| !t.pinned)
            .map(|t| t.id.clone())
            .collect();
        let mut seen = HashSet::new();
        let mut kept = Vec::new();
        for mut g in self.split_groups.drain(..) {
            let mut clean_ids = Vec::new();
            let mut clean_ratios = Vec::new();
            for (i, id) in g.tab_ids.into_iter().enumerate() {
                if !valid_unpinned.contains(&id) || !seen.insert(id.clone()) {
                    continue;
                }
                if clean_ids.len() >= MAX_SPLIT_PANES {
                    seen.remove(&id);
                    break;
                }
                let r = g.ratios.get(i).copied().unwrap_or(1.0);
                clean_ids.push(id);
                clean_ratios.push(r);
            }
            if clean_ids.len() >= 2 {
                g.ratios = normalize_ratios(clean_ids.len(), &clean_ratios);
                g.tab_ids = clean_ids;
                kept.push(g);
            } else {
                for id in clean_ids {
                    seen.remove(&id);
                }
            }
        }
        self.split_groups = kept;

        // Reorder `self.tabs` so each split group stays contiguous in exact `tab_ids` order,
        // anchored at the earliest index occupied by any member of that group.
        for g in &self.split_groups {
            let member_set: HashSet<&str> = g.tab_ids.iter().map(|s| s.as_str()).collect();
            let Some(anchor_idx) = self.tabs.iter().position(|t| member_set.contains(t.id.as_str()))
            else {
                continue;
            };
            let pinned_count = self.tabs.iter().filter(|t| t.pinned).count();
            let insert_at = anchor_idx.max(pinned_count);
            let mut members_by_id: HashMap<String, BrowserTab> = HashMap::new();
            let mut kept_tabs = Vec::with_capacity(self.tabs.len());
            let mut removed_before = 0usize;
            for (idx, t) in self.tabs.drain(..).enumerate() {
                if member_set.contains(t.id.as_str()) {
                    if idx < insert_at {
                        removed_before += 1;
                    }
                    members_by_id.insert(t.id.clone(), t);
                } else {
                    kept_tabs.push(t);
                }
            }
            let pos = insert_at.saturating_sub(removed_before).min(kept_tabs.len());
            let ordered: Vec<BrowserTab> = g
                .tab_ids
                .iter()
                .filter_map(|id| members_by_id.remove(id))
                .collect();
            for (offset, tab) in ordered.into_iter().enumerate() {
                kept_tabs.insert(pos + offset, tab);
            }
            self.tabs = kept_tabs;
        }
    }

    pub fn add_tab_to_split(
        &mut self,
        anchor_tab_id: &str,
        target_tab_id: &str,
    ) -> Result<String, String> {
        if anchor_tab_id == target_tab_id {
            return Err("Choose a different tab to split with.".to_string());
        }
        let anchor_tab = self
            .tab_by_id(anchor_tab_id)
            .ok_or_else(|| "Active tab not found.".to_string())?;
        let target_tab = self
            .tab_by_id(target_tab_id)
            .ok_or_else(|| "Tab not found.".to_string())?;
        if anchor_tab.pinned || target_tab.pinned {
            return Err("Unpin the tab before adding it to Split View.".to_string());
        }
        if let Some(existing) = self.split_group_for_tab(anchor_tab_id) {
            if existing.tab_ids.iter().any(|id| id == target_tab_id) {
                return Ok(existing.id.clone());
            }
            if existing.tab_ids.len() >= MAX_SPLIT_PANES {
                return Err("Split View supports up to 3 panes.".to_string());
            }
        }
        // Detach target from any other split group before joining anchor's group.
        self.remove_tab_from_split(target_tab_id);
        let group_id = if let Some(group) = self
            .split_groups
            .iter_mut()
            .find(|g| g.tab_ids.iter().any(|id| id == anchor_tab_id))
        {
            if group.tab_ids.len() >= MAX_SPLIT_PANES {
                return Err("Split View supports up to 3 panes.".to_string());
            }
            group.tab_ids.push(target_tab_id.to_string());
            let n = group.tab_ids.len();
            group.ratios = vec![1.0 / (n as f64); n];
            group.id.clone()
        } else {
            let gid = format!("split-{}", uuid::Uuid::new_v4().simple());
            self.split_groups.push(SplitGroup {
                id: gid.clone(),
                tab_ids: vec![anchor_tab_id.to_string(), target_tab_id.to_string()],
                ratios: vec![0.5, 0.5],
            });
            gid
        };
        self.normalize_split_groups();
        Ok(group_id)
    }

    pub fn split_selected_tabs(&mut self, tab_ids: &[String]) -> Result<String, String> {
        let mut unique = Vec::new();
        for id in tab_ids {
            if !unique.iter().any(|x: &String| x == id) {
                let Some(tab) = self.tab_by_id(id) else {
                    return Err("One of the selected tabs no longer exists.".to_string());
                };
                if tab.pinned {
                    return Err("Unpin selected tabs before opening them in Split View.".to_string());
                }
                unique.push(id.clone());
            }
        }
        if unique.len() < 2 {
            return Err("Select at least 2 tabs to open in Split View.".to_string());
        }
        if unique.len() > MAX_SPLIT_PANES {
            return Err("Split View supports up to 3 panes.".to_string());
        }
        for id in &unique {
            self.remove_tab_from_split(id);
        }
        let gid = format!("split-{}", uuid::Uuid::new_v4().simple());
        let n = unique.len();
        self.split_groups.push(SplitGroup {
            id: gid.clone(),
            tab_ids: unique,
            ratios: vec![1.0 / (n as f64); n],
        });
        self.normalize_split_groups();
        Ok(gid)
    }

    pub fn remove_tab_from_split(&mut self, tab_id: &str) -> bool {
        let Some(pos) = self
            .split_groups
            .iter()
            .position(|g| g.tab_ids.iter().any(|id| id == tab_id))
        else {
            return false;
        };
        let mut dissolved = false;
        {
            let g = &mut self.split_groups[pos];
            if let Some(i) = g.tab_ids.iter().position(|id| id == tab_id) {
                g.tab_ids.remove(i);
                if i < g.ratios.len() {
                    g.ratios.remove(i);
                }
            }
            if g.tab_ids.len() < 2 {
                dissolved = true;
            } else {
                g.ratios = normalize_ratios(g.tab_ids.len(), &g.ratios);
            }
        }
        if dissolved {
            self.split_groups.remove(pos);
        }
        self.normalize_split_groups();
        true
    }

    pub fn unsplit_group_for_tab(&mut self, tab_id: &str) -> bool {
        let before = self.split_groups.len();
        self.split_groups
            .retain(|g| !g.tab_ids.iter().any(|id| id == tab_id));
        self.split_groups.len() != before
    }

    pub fn move_split_pane(&mut self, tab_id: &str, delta: i32) -> bool {
        if delta == 0 {
            return false;
        }
        let changed = {
            let Some(g) = self
                .split_groups
                .iter_mut()
                .find(|g| g.tab_ids.iter().any(|id| id == tab_id))
            else {
                return false;
            };
            let Some(idx) = g.tab_ids.iter().position(|id| id == tab_id) else {
                return false;
            };
            let target = if delta < 0 {
                idx.checked_sub(1)
            } else if idx + 1 < g.tab_ids.len() {
                Some(idx + 1)
            } else {
                None
            };
            if let Some(t) = target {
                g.tab_ids.swap(idx, t);
                if g.ratios.len() == g.tab_ids.len() {
                    g.ratios.swap(idx, t);
                }
                true
            } else {
                false
            }
        };
        if changed {
            self.normalize_split_groups();
        }
        changed
    }

    pub fn adjust_split_divider(
        &mut self,
        group_id: &str,
        divider_index: usize,
        new_left_edge_fraction: f64,
    ) -> bool {
        let Some(g) = self.split_groups.iter_mut().find(|g| g.id == group_id) else {
            return false;
        };
        if divider_index + 1 >= g.tab_ids.len() {
            return false;
        }
        if g.ratios.len() != g.tab_ids.len() {
            g.ratios = normalize_ratios(g.tab_ids.len(), &g.ratios);
        }
        let prefix: f64 = g.ratios[..divider_index].iter().sum();
        let pair_sum = g.ratios[divider_index] + g.ratios[divider_index + 1];
        let min_r = MIN_SPLIT_RATIO.min(pair_sum * 0.49);
        let left_r = (new_left_edge_fraction - prefix).clamp(min_r, (pair_sum - min_r).max(min_r));
        g.ratios[divider_index] = left_r;
        g.ratios[divider_index + 1] = pair_sum - left_r;
        g.ratios = normalize_ratios(g.tab_ids.len(), &g.ratios);
        true
    }

    pub fn reset_split_ratios(&mut self, group_id: &str) -> bool {
        let Some(g) = self.split_groups.iter_mut().find(|g| g.id == group_id) else {
            return false;
        };
        let n = g.tab_ids.len();
        if n < 2 {
            return false;
        }
        g.ratios = vec![1.0 / (n as f64); n];
        true
    }
}

pub struct InnerState {
    pub browser_settings: BrowserSettings,
    pub windows: HashMap<String, WindowTabState>,
    pub window_order: Vec<String>,
    pub focused_window_id: String,
    pub next_tab_seq: u64,
    pub next_window_seq: u64,
    pub closed_windows: Vec<ClosedWindow>,
}

impl InnerState {
    pub fn allocate_tab_id(&mut self) -> String {
        self.next_tab_seq = self.next_tab_seq.saturating_add(1);
        format!("tab-{}", self.next_tab_seq)
    }

    pub fn allocate_window_id(&mut self) -> String {
        if !self.windows.contains_key("main") && self.next_window_seq == 0 {
            self.next_window_seq = 1;
            return "main".to_string();
        }
        self.next_window_seq = self.next_window_seq.saturating_add(1).max(2);
        format!("win-{}", self.next_window_seq)
    }

    pub fn focused_window_id(&self) -> String {
        if self.windows.contains_key(&self.focused_window_id) {
            return self.focused_window_id.clone();
        }
        self.window_order
            .first()
            .cloned()
            .unwrap_or_else(|| "main".to_string())
    }

    pub fn window(&self, win_id: &str) -> Option<&WindowTabState> {
        self.windows.get(win_id)
    }

    pub fn window_mut(&mut self, win_id: &str) -> Option<&mut WindowTabState> {
        self.windows.get_mut(win_id)
    }

    pub fn focused_window(&self) -> Option<&WindowTabState> {
        let id = self.focused_window_id();
        self.windows.get(&id)
    }

    pub fn window_id_for_tab(&self, tab_id: &str) -> Option<String> {
        for wid in &self.window_order {
            if let Some(w) = self.windows.get(wid) {
                if w.tabs.iter().any(|t| t.id == tab_id) {
                    return Some(wid.clone());
                }
            }
        }
        None
    }

    pub fn tab_by_id(&self, tab_id: &str) -> Option<&BrowserTab> {
        for w in self.windows.values() {
            if let Some(t) = w.tab_by_id(tab_id) {
                return Some(t);
            }
        }
        None
    }

    pub fn tab_by_id_mut(&mut self, tab_id: &str) -> Option<&mut BrowserTab> {
        for w in self.windows.values_mut() {
            if let Some(t) = w.tab_by_id_mut(tab_id) {
                return Some(t);
            }
        }
        None
    }

    pub fn ensure_at_least_one_tab_in(&mut self, win_id: &str) -> Option<String> {
        let needs_new = self
            .windows
            .get(win_id)
            .map(|w| w.tabs.is_empty())
            .unwrap_or(false);
        if needs_new {
            let id = self.allocate_tab_id();
            if let Some(w) = self.windows.get_mut(win_id) {
                w.tabs.push(BrowserTab::new_home(id.clone()));
                w.active_tab_id = Some(id.clone());
                return Some(id);
            }
            return None;
        }
        let w = self.windows.get_mut(win_id)?;
        if let Some(id) = w.active_tab_id.clone() {
            if w.tabs.iter().any(|t| t.id == id) {
                return Some(id);
            }
        }
        let first_id = w.tabs.first()?.id.clone();
        w.active_tab_id = Some(first_id.clone());
        Some(first_id)
    }

    pub fn touch_tab_lru_in(&mut self, win_id: &str, tab_id: &str) {
        if let Some(w) = self.windows.get_mut(win_id) {
            w.touch_tab_lru(tab_id);
        }
    }

    pub fn insert_window(&mut self, win: WindowTabState) {
        let id = win.id.clone();
        self.windows.insert(id.clone(), win);
        if !self.window_order.contains(&id) {
            self.window_order.push(id.clone());
        }
        self.focused_window_id = id;
    }

    pub fn remove_window(&mut self, win_id: &str) -> Option<WindowTabState> {
        let removed = self.windows.remove(win_id);
        self.window_order.retain(|id| id != win_id);
        if let Some(ref rem) = removed {
            if rem.persist_session && !rem.is_private {
                if let Some(next_norm) = self
                    .window_order
                    .iter()
                    .find(|id| self.windows.get(*id).is_some_and(|w| !w.is_private))
                    .cloned()
                {
                    if let Some(w) = self.windows.get_mut(&next_norm) {
                        w.persist_session = true;
                    }
                }
            }
        }
        if self.focused_window_id == win_id {
            self.focused_window_id = self
                .window_order
                .last()
                .cloned()
                .unwrap_or_else(|| "main".to_string());
        }
        removed
    }

    pub fn has_any_private_window(&self) -> bool {
        self.windows.values().any(|w| w.is_private)
    }

    pub fn first_normal_window_id(&self) -> Option<String> {
        if self
            .windows
            .get(&self.focused_window_id)
            .is_some_and(|w| !w.is_private)
        {
            return Some(self.focused_window_id.clone());
        }
        self.window_order
            .iter()
            .find(|id| self.windows.get(*id).is_some_and(|w| !w.is_private))
            .cloned()
    }

    pub fn compatible_window_count(&self, is_private: bool) -> usize {
        self.windows
            .values()
            .filter(|w| w.is_private == is_private)
            .count()
    }
}

#[derive(Debug, Clone)]
pub struct ContextMenuTarget {
    pub webview_label: String,
    pub image_url: Option<String>,
    pub media_url: Option<String>,
    pub link_url: Option<String>,
    pub download_attr: Option<String>,
    pub page_url: Option<String>,
    pub selected_text: Option<String>,
    pub is_editable: bool,
    pub captured_at: Instant,
}

pub struct AppState {
    /// Per-tab-webview bridge tokens, keyed by webview label. A token is only
    /// valid for the tab it was issued to, so one compromised tab cannot act
    /// as another.
    pub tab_bridge_tokens: Mutex<HashMap<String, String>>,
    pub data_dir: PathBuf,
    pub download_client: reqwest::Client,
    pub media_remux: std::sync::Arc<MediaRemuxServer>,
    pub downloads: DownloadManager,
    pub history: HistoryStore,
    pub bookmarks: BookmarkStore,
    pub site_permissions: SitePermissionStore,
    pub private_site_permissions: SitePermissionStore,
    pub site_zoom: SiteZoomStore,
    pub pdf_prefs: PdfViewPrefsStore,
    pub autofill: AutofillStore,
    pub suggestions: SuggestionManager,
    pub inner: RwLock<InnerState>,
    pub pending_callbacks: Mutex<HashMap<String, oneshot::Sender<serde_json::Value>>>,
    pub chrome_state_seq: AtomicU64,
    pub last_context_menu_target: Mutex<Option<ContextMenuTarget>>,
    pub view_source_entries: Mutex<HashMap<String, (String, String)>>,
    pub pending_crash_recovery: Mutex<Option<SavedSession>>,
    pub blocked_counts: Mutex<HashMap<String, u32>>,
    pub extension_updates: Mutex<HashMap<String, crate::webext::ExtensionUpdateCandidate>>,
    pub updater: crate::updater::UpdaterState,
}

fn generate_bridge_token() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

impl AppState {
    pub fn new(data_dir: PathBuf) -> Self {
        Self::new_with_options(data_dir, false, false, None)
    }

    pub fn new_with_options(
        data_dir: PathBuf,
        is_private_window: bool,
        skip_session_restore: bool,
        initial_url: Option<&str>,
    ) -> Self {
        let browser_settings = load_browser_settings(&data_dir);
        let history = HistoryStore::new(&data_dir);
        let bookmarks = BookmarkStore::new(&data_dir);
        let site_permissions =
            SitePermissionStore::new_with_persistence(&data_dir, !is_private_window);
        let private_site_permissions = SitePermissionStore::new_with_persistence(&data_dir, false);
        let site_zoom = SiteZoomStore::new(&data_dir);
        let pdf_prefs = PdfViewPrefsStore::new(&data_dir);
        let autofill = AutofillStore::new(&data_dir);

        let initial_target = initial_url
            .map(str::trim)
            .filter(|u| {
                InternalPage::from_url(u).is_some()
                    || Url::parse(u)
                        .map(|parsed| matches!(parsed.scheme(), "http" | "https"))
                        .unwrap_or(false)
            })
            .map(str::to_string);

        let mut pending_crash_recovery: Option<SavedSession> = None;
        let should_check_crash =
            !is_private_window && !skip_session_restore && initial_target.is_none();
        let previous_unclean_exit = if should_check_crash {
            mark_session_started(&data_dir)
        } else {
            false
        };

        let (tabs, active_tab_id, split_groups, next_tab_seq) = if let Some(url) = initial_target {
            let initial_id = "tab-1".to_string();
            (
                vec![BrowserTab::for_url(initial_id.clone(), &url)],
                Some(initial_id),
                Vec::new(),
                1,
            )
        } else if !is_private_window && !skip_session_restore && browser_settings.restore_session {
            if let Some(saved) = load_session(&data_dir) {
                if previous_unclean_exit {
                    // Defer restoring potentially crashing pages until the user confirms.
                    pending_crash_recovery = Some(saved);
                    let initial_id = "tab-1".to_string();
                    (
                        vec![BrowserTab::new_home(initial_id.clone())],
                        Some(initial_id),
                        Vec::new(),
                        1,
                    )
                } else {
                let mut restored = Vec::with_capacity(saved.tabs.len());
                let mut seq: u64 = 0;
                for st in saved.tabs {
                    seq += 1;
                    let id = format!("tab-{seq}");
                    let url = st.url.trim();
                    let mut tab = if url.is_empty() {
                        BrowserTab::new_home(id)
                    } else if let Some(page) = InternalPage::from_url(url) {
                        BrowserTab::for_internal(id, page)
                    } else if Url::parse(url)
                        .map(|u| matches!(u.scheme(), "http" | "https"))
                        .unwrap_or(false)
                    {
                        let mut t = BrowserTab::for_url(id, url);
                        if !st.title.trim().is_empty() {
                            t.title = st.title;
                        }
                        t.favicon = st.favicon;
                        t.pinned = st.pinned;
                        t.zoom = site_zoom
                            .get_for_url(url)
                            .unwrap_or(browser_settings.default_zoom);
                        t.loading = false;
                        t.progress = 0.0;
                        t
                    } else {
                        BrowserTab::new_home(id)
                    };
                    tab.loading = false;
                    tab.progress = 0.0;
                    restored.push(tab);
                }
                if restored.is_empty() {
                    let initial_id = "tab-1".to_string();
                    (
                        vec![BrowserTab::new_home(initial_id.clone())],
                        Some(initial_id),
                        Vec::new(),
                        1,
                    )
                } else {
                    let idx = saved.active_index.min(restored.len() - 1);
                    let active_id = restored[idx].id.clone();
                    let restored_splits: Vec<SplitGroup> = saved
                        .split_groups
                        .into_iter()
                        .filter_map(|sg| {
                            let tab_ids: Vec<String> = sg
                                .tab_indices
                                .into_iter()
                                .filter_map(|i| restored.get(i).map(|t| t.id.clone()))
                                .collect();
                            if tab_ids.len() < 2 {
                                return None;
                            }
                            Some(SplitGroup {
                                id: format!("split-{}", uuid::Uuid::new_v4().simple()),
                                ratios: normalize_ratios(tab_ids.len(), &sg.ratios),
                                tab_ids,
                            })
                        })
                        .collect();
                    (restored, Some(active_id), restored_splits, seq)
                }
                }
            } else {
                let initial_id = "tab-1".to_string();
                (
                    vec![BrowserTab::new_home(initial_id.clone())],
                    Some(initial_id),
                    Vec::new(),
                    1,
                )
            }
        } else {
            let initial_id = "tab-1".to_string();
            (
                vec![BrowserTab::new_home(initial_id.clone())],
                Some(initial_id),
                Vec::new(),
                1,
            )
        };

        let download_client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(20))
            .tcp_nodelay(true)
            .pool_max_idle_per_host(8)
            .pool_idle_timeout(std::time::Duration::from_secs(90))
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .build()
            .expect("failed to build reqwest download client");

        let media_remux = MediaRemuxServer::new(download_client.clone());
        let downloads = DownloadManager::new_with_persistence(&data_dir, !is_private_window);

        let mut initial_window = WindowTabState {
            id: "main".to_string(),
            is_private: is_private_window,
            persist_session: !is_private_window && !skip_session_restore,
            tabs,
            active_tab_id,
            split_groups,
            created_tab_webviews: HashSet::new(),
            tab_lru: Vec::new(),
            closed_tabs: Vec::new(),
            window_focused: true,
        };
        initial_window.normalize_split_groups();
        let mut windows = HashMap::new();
        windows.insert("main".to_string(), initial_window);

        let updater = crate::updater::UpdaterState::new(
            env!("CARGO_PKG_VERSION").to_string(),
            browser_settings.update_repo.clone(),
            data_dir.clone(),
        );

        Self {
            tab_bridge_tokens: Mutex::new(HashMap::new()),
            data_dir,
            download_client,
            media_remux,
            downloads,
            history,
            bookmarks,
            site_permissions,
            private_site_permissions,
            site_zoom,
            pdf_prefs,
            autofill,
            suggestions: SuggestionManager::new(),
            inner: RwLock::new(InnerState {
                browser_settings,
                windows,
                window_order: vec!["main".to_string()],
                focused_window_id: "main".to_string(),
                next_tab_seq,
                next_window_seq: 1,
                closed_windows: Vec::new(),
            }),
            pending_callbacks: Mutex::new(HashMap::new()),
            chrome_state_seq: AtomicU64::new(0),
            last_context_menu_target: Mutex::new(None),
            view_source_entries: Mutex::new(HashMap::new()),
            pending_crash_recovery: Mutex::new(pending_crash_recovery),
            blocked_counts: Mutex::new(HashMap::new()),
            extension_updates: Mutex::new(HashMap::new()),
            updater,
        }
    }

    pub fn all_window_ids(&self) -> Vec<String> {
        self.inner.read().unwrap().window_order.clone()
    }

    /// Issues a fresh bridge token for a tab webview. Any previous token for
    /// this label (and tokens for tabs that no longer have webviews) is dropped.
    pub fn issue_tab_bridge_token(&self, tab_id: &str) -> String {
        let alive: HashSet<String> = self
            .inner
            .read()
            .unwrap()
            .windows
            .values()
            .flat_map(|w| w.created_tab_webviews.iter().cloned())
            .collect();
        let token = generate_bridge_token();
        let mut map = self.tab_bridge_tokens.lock().unwrap();
        map.retain(|id, _| id == tab_id || alive.contains(id));
        map.insert(tab_id.to_string(), token.clone());
        token
    }

    pub fn tab_bridge_token_for(&self, tab_id: &str) -> Option<String> {
        self.tab_bridge_tokens.lock().unwrap().get(tab_id).cloned()
    }

    /// Returns true only when `candidate` is the current token for `tab_id`.
    pub fn tab_bridge_token_matches(&self, tab_id: &str, candidate: &str) -> bool {
        let map = self.tab_bridge_tokens.lock().unwrap();
        map.get(tab_id)
            .is_some_and(|expected| constant_time_eq(expected, candidate))
    }

    pub fn remove_tab_bridge_token(&self, tab_id: &str) {
        self.tab_bridge_tokens.lock().unwrap().remove(tab_id);
    }

    pub fn effective_zoom_for_url(&self, url: &str) -> f64 {
        let default_zoom = self.inner.read().unwrap().browser_settings.default_zoom;
        self.site_zoom
            .get_for_url(url)
            .unwrap_or(default_zoom)
            .clamp(0.50, 3.00)
    }

    pub fn focused_window_id(&self) -> String {
        self.inner.read().unwrap().focused_window_id()
    }

    pub fn is_window_private(&self, win_id: &str) -> bool {
        self.inner
            .read()
            .unwrap()
            .window(win_id)
            .map(|w| w.is_private)
            .unwrap_or(false)
    }

    pub fn is_tab_private(&self, tab_id: &str) -> bool {
        let guard = self.inner.read().unwrap();
        guard
            .window_id_for_tab(tab_id)
            .and_then(|wid| guard.window(&wid))
            .map(|w| w.is_private)
            .unwrap_or(false)
    }

    pub fn get_site_permission(&self, win_id: &str, origin: &str, perm: &str) -> Option<String> {
        if self.is_window_private(win_id) {
            self.private_site_permissions.get(origin, perm)
        } else {
            self.site_permissions.get(origin, perm)
        }
    }

    pub fn set_site_permission(&self, win_id: &str, origin: &str, perm: &str, decision: &str) {
        if self.is_window_private(win_id) {
            self.private_site_permissions.set(origin, perm, decision);
        } else {
            self.site_permissions.set(origin, perm, decision);
        }
    }

    pub fn remove_site_permission(&self, win_id: &str, origin: &str, perm: &str) -> bool {
        if self.is_window_private(win_id) {
            self.private_site_permissions.remove(origin, perm)
        } else {
            self.site_permissions.remove(origin, perm)
        }
    }

    /// Computes the live effective W3C Permissions API state (`"granted" | "prompt" | "denied"`)
    /// for a given window, origin, and permission (`camera`, `microphone`, `location`/`geolocation`,
    /// `notifications`). Per-site overrides always take precedence over global defaults.
    pub fn effective_site_permission_state(
        &self,
        win_id: &str,
        origin: &str,
        perm: &str,
    ) -> &'static str {
        let norm_perm = match perm.trim().to_ascii_lowercase().as_str() {
            "camera" => "camera",
            "microphone" => "microphone",
            "location" | "geolocation" => "location",
            "notifications" | "notification" => "notifications",
            "autoplay" => "autoplay",
            "popups" | "popup" => "popups",
            "clipboard" => "clipboard",
            "screen_capture" | "screencapture" | "display" => "screen_capture",
            _ => return "denied",
        };
        if let Some(saved) = self.get_site_permission(win_id, origin, norm_perm) {
            if saved == "allow" {
                return "granted";
            }
            if saved == "mute" && norm_perm == "autoplay" {
                return "mute";
            }
            if saved == "deny" {
                return "denied";
            }
        }
        if crate::native::is_session_permission_allowed(origin, norm_perm) {
            return "granted";
        }
        let guard = self.inner.read().expect("inner lock poisoned");
        let p = &guard.browser_settings.permissions;
        match norm_perm {
            "autoplay" => match p.autoplay.as_str() {
                "mute" => "mute",
                "block" => "denied",
                _ => "granted",
            },
            "popups" => {
                if p.popups == "allow" {
                    "granted"
                } else {
                    "denied"
                }
            }
            "camera" => if p.camera == "ask" { "prompt" } else { "denied" },
            "microphone" => if p.microphone == "ask" { "prompt" } else { "denied" },
            "location" => if p.location == "ask" { "prompt" } else { "denied" },
            "notifications" => if p.notifications == "ask" { "prompt" } else { "denied" },
            "clipboard" => if p.clipboard == "ask" { "prompt" } else { "denied" },
            "screen_capture" => if p.screen_capture == "ask" { "prompt" } else { "denied" },
            _ => "denied",
        }
    }

    pub fn downloads_snapshot(&self) -> DownloadsSnapshot {
        let (dir_cfg, auto_hide) = {
            let guard = self.inner.read().expect("inner lock poisoned");
            (
                guard.browser_settings.downloads.download_dir.clone(),
                guard.browser_settings.downloads.toast_auto_hide_secs,
            )
        };
        let dir = effective_download_dir(&dir_cfg).to_string_lossy().to_string();
        self.downloads.snapshot(dir, auto_hide)
    }

    pub fn snapshot_for_window(&self, win_id: &str) -> ChromeStateSnapshot {
        let guard = self.inner.read().expect("inner lock poisoned");
        let seq = self
            .chrome_state_seq
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        let show_bookmarks_bar = guard.browser_settings.show_bookmarks_bar;
        let Some(win) = guard.window(win_id) else {
            return ChromeStateSnapshot {
                window_id: win_id.to_string(),
                tabs: Vec::new(),
                active_tab_id: None,
                active_tab: None,
                active_tab_bookmarked: false,
                active_tab_is_pdf: false,
                can_reopen_closed_tab: false,
                is_private: false,
                window_focused: false,
                show_bookmarks_bar,
                split_groups: Vec::new(),
                state_seq: seq,
            };
        };
        let active_tab = win.active_tab().cloned();
        let active_tab_id = active_tab.as_ref().map(|t| t.id.clone());
        let active_tab_bookmarked = active_tab
            .as_ref()
            .filter(|t| t.is_web())
            .map(|t| self.bookmarks.is_bookmarked(&t.url))
            .unwrap_or(false);
        let active_tab_is_pdf = active_tab
            .as_ref()
            .filter(|t| t.is_web())
            .map(|t| {
                let u = t.url.to_ascii_lowercase();
                let path_pdf = url::Url::parse(&t.url)
                    .ok()
                    .map(|p| p.path().to_ascii_lowercase().ends_with(".pdf"))
                    .unwrap_or(false);
                path_pdf
                    || u.ends_with(".pdf")
                    || crate::native::is_tab_pdf_mime_native(&t.id)
            })
            .unwrap_or(false);
        let can_reopen_closed_tab = !win.is_private && !win.closed_tabs.is_empty();
        let snapshot_tabs: Vec<BrowserTab> = win
            .tabs
            .iter()
            .map(|t| {
                let mut cloned = t.clone();
                cloned.sleeping = win.is_tab_effectively_sleeping(t);
                cloned
            })
            .collect();
        ChromeStateSnapshot {
            window_id: win.id.clone(),
            tabs: snapshot_tabs,
            active_tab_id,
            active_tab,
            active_tab_bookmarked,
            active_tab_is_pdf,
            can_reopen_closed_tab,
            is_private: win.is_private,
            window_focused: win.window_focused,
            show_bookmarks_bar,
            split_groups: win.split_groups.clone(),
            state_seq: seq,
        }
    }

    pub fn snapshot(&self) -> ChromeStateSnapshot {
        let wid = self.focused_window_id();
        self.snapshot_for_window(&wid)
    }

    pub fn record_history_visit_for_tab(
        &self,
        win_id: &str,
        tab_id: Option<&str>,
        raw_url: &str,
        title: &str,
        favicon: Option<String>,
    ) -> bool {
        if self.is_window_private(win_id) {
            return false;
        }
        self.history
            .record_visit_for_tab(tab_id, raw_url, title, favicon)
    }

    pub fn record_history_visit_for_window(
        &self,
        win_id: &str,
        raw_url: &str,
        title: &str,
        favicon: Option<String>,
    ) -> bool {
        self.record_history_visit_for_tab(win_id, None, raw_url, title, favicon)
    }

    pub fn record_history_visit(
        &self,
        raw_url: &str,
        title: &str,
        favicon: Option<String>,
    ) -> bool {
        let wid = self.focused_window_id();
        self.record_history_visit_for_window(&wid, raw_url, title, favicon)
    }

    pub fn persist_session_for_window(&self, win_id: &str) {
        let to_save = {
            let guard = self.inner.read().expect("inner lock poisoned");
            if !guard.browser_settings.restore_session {
                None
            } else {
                guard
                    .window(win_id)
                    .filter(|w| !w.is_private && w.persist_session)
                    .map(|w| (w.tabs.clone(), w.active_tab_id.clone(), w.split_groups.clone()))
            }
        };
        if let Some((tabs, active_id, splits)) = to_save {
            crate::storage::schedule_save_session(self.data_dir.clone(), tabs, active_id, splits);
        }
    }

    pub fn persist_session(&self) {
        let to_save = {
            let guard = self.inner.read().expect("inner lock poisoned");
            if !guard.browser_settings.restore_session {
                None
            } else {
                guard
                    .windows
                    .values()
                    .find(|w| !w.is_private && w.persist_session)
                    .map(|w| (w.tabs.clone(), w.active_tab_id.clone(), w.split_groups.clone()))
            }
        };
        if let Some((tabs, active_id, splits)) = to_save {
            crate::storage::schedule_save_session(self.data_dir.clone(), tabs, active_id, splits);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_defaults_include_initial_home_tab() {
        let dir = std::env::temp_dir().join(format!("wb-state-test-{}", uuid::Uuid::new_v4()));
        let state = AppState::new(dir.clone());
        let snap = state.snapshot();
        assert_eq!(snap.window_id, "main");
        assert_eq!(snap.tabs.len(), 1);
        assert_eq!(snap.active_tab_id.as_deref(), Some("tab-1"));
        assert!(snap.active_tab.as_ref().unwrap().is_home());
        assert!(!snap.active_tab_bookmarked);
        assert!(!snap.can_reopen_closed_tab);
        assert!(snap.window_focused);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bridge_tokens_are_scoped_to_each_tab() {
        let dir = std::env::temp_dir().join(format!("wb-token-test-{}", uuid::Uuid::new_v4()));
        let state = AppState::new(dir.clone());
        {
            let mut guard = state.inner.write().unwrap();
            let win = guard.window_mut("main").unwrap();
            win.created_tab_webviews.insert("tab-1".to_string());
            win.created_tab_webviews.insert("tab-2".to_string());
        }
        let t1 = state.issue_tab_bridge_token("tab-1");
        let t2 = state.issue_tab_bridge_token("tab-2");
        assert_ne!(t1, t2);
        assert!(state.tab_bridge_token_matches("tab-1", &t1));
        assert!(state.tab_bridge_token_matches("tab-2", &t2));
        assert!(!state.tab_bridge_token_matches("tab-2", &t1));
        assert!(!state.tab_bridge_token_matches("tab-1", &t2));
        assert!(!state.tab_bridge_token_matches("tab-3", &t1));

        // Re-issuing rotates the token and invalidates the old one.
        let t1b = state.issue_tab_bridge_token("tab-1");
        assert_ne!(t1, t1b);
        assert!(!state.tab_bridge_token_matches("tab-1", &t1));
        assert!(state.tab_bridge_token_matches("tab-1", &t1b));

        // Removing a token revokes access.
        state.remove_tab_bridge_token("tab-2");
        assert!(!state.tab_bridge_token_matches("tab-2", &t2));

        let fresh = generate_bridge_token();
        assert_eq!(fresh.len(), 64);
        assert!(fresh.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(constant_time_eq(&fresh, &fresh));
        assert!(!constant_time_eq(&fresh, "short"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_title_for_url_extracts_clean_host_and_internal_pages() {
        assert_eq!(default_title_for_url(""), "New Tab");
        assert_eq!(default_title_for_url("navigator://history"), "History");
        assert_eq!(default_title_for_url("navigator://bookmarks"), "Bookmarks");
        assert_eq!(default_title_for_url("navigator://extensions"), "Extensions");
        assert_eq!(default_title_for_url("navigator://settings"), "Settings");
        assert_eq!(
            default_title_for_url("https://example.com/articles"),
            "example.com"
        );
        assert_eq!(
            default_title_for_url("https://www.github.com/tauri-apps/tauri"),
            "github.com"
        );
    }

    #[test]
    fn private_window_does_not_persist_history_session_downloads_or_permissions() {
        let dir = std::env::temp_dir().join(format!("wb-priv-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        // Seed a normal saved session and normal site permission on disk.
        crate::storage::save_session(
            &dir,
            &[BrowserTab::for_url("tab-1".to_string(), "https://normal.example")],
            Some("tab-1"),
            &[],
        );
        let normal_perms = SitePermissionStore::new(&dir);
        normal_perms.set("https://normal.example", "camera", "allow");

        let priv_state = AppState::new_with_options(dir.clone(), true, true, None);
        assert!(priv_state.is_window_private("main"));
        let snap = priv_state.snapshot();
        assert!(snap.is_private);
        // Must NOT restore normal saved tabs
        assert_eq!(snap.tabs.len(), 1);
        assert!(snap.tabs[0].is_home());

        // History recording is a no-op in private mode
        assert!(!priv_state.record_history_visit("https://secret.example", "Secret", None));
        assert!(!dir.join("history.json").exists());

        // Site permissions start isolated and do not persist to disk
        assert!(priv_state.get_site_permission("main", "https://normal.example", "camera").is_none());
        priv_state.set_site_permission("main", "https://secret.example", "location", "allow");
        assert_eq!(
            priv_state.get_site_permission("main", "https://secret.example", "location").as_deref(),
            Some("allow")
        );
        let reloaded_perms = SitePermissionStore::new(&dir);
        assert!(reloaded_perms.get("https://secret.example", "location").is_none());

        // Downloads stay in-memory and do not write downloads-history.json
        priv_state.downloads.insert_item(crate::downloads::DownloadItem {
            id: "dl-1".to_string(),
            is_private: true,
            url: "https://secret.example/file.zip".to_string(),
            filename: "file.zip".to_string(),
            path: "/tmp/file.zip".to_string(),
            host: "secret.example".to_string(),
            total_bytes: Some(128),
            downloaded_bytes: 128,
            speed_bps: 0.0,
            eta_seconds: None,
            state: crate::downloads::DownloadState::Completed,
            error: None,
            started_at: chrono::Utc::now().to_rfc3339(),
            finished_at: None,
            accepts_ranges: false,
            part_path: None,
        });
        assert!(!dir.join("downloads-history.json").exists());

        // Session persistence must NOT overwrite the normal window's saved session
        priv_state.persist_session();
        let saved_after = crate::storage::load_session(&dir).unwrap();
        assert_eq!(saved_after.tabs[0].url, "https://normal.example");

        // Opening a private window with an initial URL opens directly to it
        let priv_with_url = AppState::new_with_options(
            dir.clone(),
            true,
            true,
            Some("https://example.org/private"),
        );
        let snap2 = priv_with_url.snapshot();
        assert!(snap2.is_private);
        assert_eq!(snap2.tabs[0].url, "https://example.org/private");

        // Multi-window: add a second normal window + private window in the same AppState
        let multi = AppState::new(dir.clone());
        {
            let mut guard = multi.inner.write().unwrap();
            let w2_id = guard.allocate_window_id();
            assert_eq!(w2_id, "win-2");
            let t2 = guard.allocate_tab_id();
            guard.insert_window(WindowTabState {
                id: w2_id.clone(),
                is_private: true,
                persist_session: false,
                tabs: vec![BrowserTab::for_url(t2.clone(), "https://priv.example")],
                active_tab_id: Some(t2.clone()),
                split_groups: Vec::new(),
                created_tab_webviews: HashSet::new(),
                tab_lru: Vec::new(),
                closed_tabs: Vec::new(),
                window_focused: true,
            });
            assert!(guard.has_any_private_window());
            assert_eq!(guard.window_id_for_tab(&t2).as_deref(), Some("win-2"));
        }
        assert!(!multi.is_window_private("main"));
        assert!(multi.is_window_private("win-2"));
        assert!(!multi.record_history_visit_for_window("win-2", "https://priv.example", "P", None));

        // Moving tabs inside a window reorders cleanly
        {
            let mut guard = multi.inner.write().unwrap();
            let t3 = guard.allocate_tab_id();
            let t4 = guard.allocate_tab_id();
            let main_win = guard.window_mut("main").unwrap();
            main_win.tabs.push(BrowserTab::for_url(t3.clone(), "https://two.example"));
            main_win.tabs.push(BrowserTab::for_url(t4.clone(), "https://three.example"));
            let first_id = main_win.tabs[0].id.clone();
            assert!(main_win.move_tab(&first_id, 2));
            assert_eq!(
                main_win.tabs.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
                vec![t3.as_str(), t4.as_str(), first_id.as_str()]
            );
            assert!(main_win.move_tab(&t4, 0));
            assert_eq!(main_win.tabs[0].id, t4);
            assert!(!main_win.move_tab(&t4, 0));
            assert!(!main_win.move_tab("missing", 1));
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn split_groups_enforce_three_panes_ratios_and_cleanup() {
        let dir = std::env::temp_dir().join(format!("wb-split-test-{}", uuid::Uuid::new_v4()));
        let state = AppState::new(dir.clone());
        let (t1, t2, t3, t4) = {
            let mut guard = state.inner.write().unwrap();
            let t2 = guard.allocate_tab_id();
            let t3 = guard.allocate_tab_id();
            let t4 = guard.allocate_tab_id();
            let win = guard.window_mut("main").unwrap();
            let t1 = win.tabs[0].id.clone();
            win.tabs.push(BrowserTab::for_url(t2.clone(), "https://two.example"));
            win.tabs.push(BrowserTab::for_url(t3.clone(), "https://three.example"));
            win.tabs.push(BrowserTab::for_url(t4.clone(), "https://four.example"));
            (t1, t2, t3, t4)
        };

        {
            let mut guard = state.inner.write().unwrap();
            let win = guard.window_mut("main").unwrap();
            let gid = win.add_tab_to_split(&t1, &t2).unwrap();
            assert_eq!(win.visible_tab_ids(), vec![t1.clone(), t2.clone()]);
            assert_eq!(win.split_groups[0].ratios, vec![0.5, 0.5]);

            // Add third pane cleanly
            assert_eq!(win.add_tab_to_split(&t1, &t3).unwrap(), gid);
            assert_eq!(win.visible_tab_ids().len(), 3);

            // Reject fourth pane
            assert!(win.add_tab_to_split(&t1, &t4).is_err());

            // Clamp divider ratios and reset
            assert!(win.adjust_split_divider(&gid, 0, 0.01));
            assert!(win.split_groups[0].ratios[0] >= MIN_SPLIT_RATIO - 1e-6);
            let sum: f64 = win.split_groups[0].ratios.iter().sum();
            assert!((sum - 1.0).abs() < 1e-6);
            assert!(win.reset_split_ratios(&gid));
            assert!((win.split_groups[0].ratios[0] - (1.0 / 3.0)).abs() < 1e-6);

            // Swap pane right
            assert!(win.move_split_pane(&t1, 1));
            assert_eq!(win.split_groups[0].tab_ids, vec![t2.clone(), t1.clone(), t3.clone()]);

            // Pinning removes tab from split and preserves remaining 2 panes
            assert!(win.set_tab_pinned(&t2, true));
            assert_eq!(win.split_groups.len(), 1);
            assert_eq!(win.split_groups[0].tab_ids, vec![t1.clone(), t3.clone()]);

            // Removing one of 2 dissolves the split group
            assert!(win.remove_tab_from_split(&t1));
            assert!(win.split_groups.is_empty());

            // Multi-select split works for 3 unpinned tabs
            let _ = win.set_tab_pinned(&t2, false);
            assert!(win.split_selected_tabs(&[t1.clone(), t3.clone(), t4.clone()]).is_ok());
            assert_eq!(win.split_groups[0].tab_ids.len(), 3);

            // Breaking the middle tab of a 3-pane split keeps the remaining 2 split tabs contiguous
            assert!(win.remove_tab_from_split(&t3));
            assert_eq!(win.split_groups.len(), 1);
            assert_eq!(win.split_groups[0].tab_ids, vec![t1.clone(), t4.clone()]);
            let i1 = win.tabs.iter().position(|t| t.id == t1).unwrap();
            let i4 = win.tabs.iter().position(|t| t.id == t4).unwrap();
            assert_eq!(i4, i1 + 1, "remaining split tabs must stay adjacent after unsplitting middle tab");

            // Dragging a tab in a split group moves the entire split group together
            assert!(win.move_tab(&t1, 0));
            assert_eq!(win.split_groups.len(), 1);
            assert_eq!(win.split_groups[0].tab_ids, vec![t1.clone(), t4.clone()]);
            assert_eq!(win.tabs[0].id, t1);
            assert_eq!(win.tabs[1].id, t4);

            // Dragging a normal tab across a split group hops cleanly over it without breaking the split
            let outside_id = win.tabs[2].id.clone();
            assert!(win.move_tab(&outside_id, 1));
            assert_eq!(win.split_groups.len(), 1);
            assert_eq!(win.tabs[0].id, outside_id);
            assert_eq!(win.tabs[1].id, t1);
            assert_eq!(win.tabs[2].id, t4);

            // Restore 3-pane split for the session round-trip assertion below
            assert!(win.add_tab_to_split(&t1, &t3).is_ok());
            assert_eq!(win.split_groups[0].tab_ids.len(), 3);
        }

        // Session round-trip restores split group
        {
            let guard = state.inner.read().unwrap();
            let win = guard.window("main").unwrap();
            crate::storage::save_session(&dir, &win.tabs, win.active_tab_id.as_deref(), &win.split_groups);
        }
        crate::storage::mark_session_clean_shutdown(&dir);
        let reloaded = AppState::new_with_options(dir.clone(), false, false, None);
        let rsnap = reloaded.snapshot();
        assert_eq!(rsnap.split_groups.len(), 1);
        assert_eq!(rsnap.split_groups[0].tab_ids.len(), 3);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn web_tab_count_excludes_homepage_and_internal_pages() {
        let win = WindowTabState {
            id: "main".to_string(),
            is_private: false,
            persist_session: true,
            tabs: vec![
                BrowserTab::new_home("tab-1".to_string()),
                BrowserTab::for_url("tab-2".to_string(), "https://www.youtube.com"),
                BrowserTab::for_url("tab-3".to_string(), "navigator://settings"),
                BrowserTab::new_home("tab-4".to_string()),
            ],
            active_tab_id: Some("tab-2".to_string()),
            split_groups: Vec::new(),
            created_tab_webviews: HashSet::new(),
            tab_lru: Vec::new(),
            closed_tabs: Vec::new(),
            window_focused: true,
        };
        assert_eq!(win.web_tab_count(), 1);

        let mut win2 = win;
        win2.tabs.push(BrowserTab::for_url(
            "tab-5".to_string(),
            "https://github.com",
        ));
        assert_eq!(win2.web_tab_count(), 2);
    }

    #[test]
    fn snapshot_marks_unloaded_and_sleeping_background_web_tabs() {
        let dir = std::env::temp_dir().join(format!("wb-sleep-snap-{}", uuid::Uuid::new_v4()));
        let state = AppState::new(dir.clone());
        {
            let mut guard = state.inner.write().unwrap();
            let win = guard.window_mut("main").unwrap();
            win.tabs = vec![
                BrowserTab::for_url("t-active".to_string(), "https://en.wikipedia.org/wiki/Main_Page"),
                BrowserTab::for_url("t-loaded".to_string(), "https://github.com"),
                {
                    let mut t = BrowserTab::for_url(
                        "t-unloaded".to_string(),
                        "https://www.youtube.com/watch?v=1",
                    );
                    t.loading = false;
                    t
                },
                BrowserTab::for_url("t-loading-bg".to_string(), "https://news.ycombinator.com"),
                {
                    let mut t = BrowserTab::for_url("t-sleeping".to_string(), "https://reddit.com");
                    t.loading = false;
                    t.sleeping = true;
                    t
                },
                BrowserTab::for_url("t-internal".to_string(), "navigator://settings"),
                BrowserTab::new_home("t-home".to_string()),
            ];
            win.active_tab_id = Some("t-active".to_string());
            win.created_tab_webviews.clear();
            win.created_tab_webviews.insert("t-loaded".to_string());
        }

        let snap = state.snapshot_for_window("main");
        let is_sleeping = |id: &str| {
            snap.tabs
                .iter()
                .find(|t| t.id == id)
                .map(|t| t.sleeping)
                .unwrap()
        };
        assert!(!is_sleeping("t-active"), "active web tab should not appear sleeping");
        assert!(!is_sleeping("t-loaded"), "loaded background web tab should not appear sleeping");
        assert!(is_sleeping("t-unloaded"), "unloaded background web tab should appear sleeping");
        assert!(!is_sleeping("t-loading-bg"), "actively loading background tab should not appear sleeping");
        assert!(is_sleeping("t-sleeping"), "explicitly sleeping tab should appear sleeping");
        assert!(!is_sleeping("t-internal"), "internal page should not appear sleeping");
        assert!(!is_sleeping("t-home"), "home tab should not appear sleeping");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn effective_site_permission_overrides_global_deny_for_all_permissions() {
        let dir = std::env::temp_dir().join(format!("wb-perm-eff-{}", uuid::Uuid::new_v4()));
        let state = AppState::new(dir.clone());
        let origin = "https://filtrcam.com";

        // Global defaults are Ask ("prompt") for all four permissions.
        for perm in ["camera", "microphone", "location", "geolocation", "notifications"] {
            assert_eq!(
                state.effective_site_permission_state("main", origin, perm),
                "prompt",
                "default should be prompt (Ask) for {perm}"
            );
        }

        // Switching global defaults to Deny makes unset origins return "denied".
        {
            let mut guard = state.inner.write().unwrap();
            guard.browser_settings.permissions.camera = "deny".to_string();
            guard.browser_settings.permissions.microphone = "deny".to_string();
            guard.browser_settings.permissions.location = "deny".to_string();
            guard.browser_settings.permissions.notifications = "deny".to_string();
        }
        for perm in ["camera", "microphone", "location", "geolocation", "notifications"] {
            assert_eq!(
                state.effective_site_permission_state("main", origin, perm),
                "denied",
                "global deny should return denied for {perm}"
            );
        }

        // Per-site Allow must override global Deny for every permission.
        for (store_perm, query_perm) in [
            ("camera", "camera"),
            ("microphone", "microphone"),
            ("location", "geolocation"),
            ("notifications", "notifications"),
        ] {
            state.set_site_permission("main", origin, store_perm, "allow");
            assert_eq!(
                state.effective_site_permission_state("main", origin, query_perm),
                "granted",
                "per-site allow must override global deny for {store_perm}"
            );
        }

        // Switching global default to Ask makes cleared rules return "prompt", while explicit "deny" stays "denied".
        {
            let mut guard = state.inner.write().unwrap();
            guard.browser_settings.permissions.camera = "ask".to_string();
            guard.browser_settings.permissions.location = "ask".to_string();
        }
        assert!(state.remove_site_permission("main", origin, "camera"));
        assert_eq!(
            state.effective_site_permission_state("main", origin, "camera"),
            "prompt"
        );
        state.set_site_permission("main", origin, "location", "deny");
        assert_eq!(
            state.effective_site_permission_state("main", origin, "geolocation"),
            "denied"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
