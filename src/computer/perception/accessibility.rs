// SPDX-License-Identifier: MIT
// Copyright (c) 2025-2026 SenWeaver
// Licensed under the MIT License.

use std::time::Duration;

use super::element::{ElementDescriptor, PixelRect, ScreenElement, WindowInfo};

const SNAPSHOT_TIMEOUT_MS: u64 = 3_000;
const POINT_TIMEOUT_MS: u64 = 400;
const FOCUS_TIMEOUT_MS: u64 = 300;
const WINDOWS_TIMEOUT_MS: u64 = 800;

#[derive(Debug, Clone, Default)]
pub struct AccessibilitySnapshot {
    pub window: Option<WindowInfo>,
    pub elements: Vec<ScreenElement>,
}

#[derive(Debug, Clone)]
pub struct FocusedElement {
    pub descriptor: ElementDescriptor,
    pub value: Option<String>,
}

#[cfg(windows)]
pub async fn snapshot_foreground(limit: usize) -> AccessibilitySnapshot {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if !imp::submit(imp::Job::Snapshot { limit, reply: tx }) {
        return AccessibilitySnapshot::default();
    }
    match tokio::time::timeout(Duration::from_millis(SNAPSHOT_TIMEOUT_MS), rx).await {
        Ok(Ok(snapshot)) => snapshot,
        _ => AccessibilitySnapshot::default(),
    }
}

#[cfg(not(windows))]
pub async fn snapshot_foreground(_limit: usize) -> AccessibilitySnapshot {
    AccessibilitySnapshot::default()
}

#[cfg(windows)]
pub async fn element_at(x: i32, y: i32) -> Option<ElementDescriptor> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if !imp::submit(imp::Job::ElementAt { x, y, reply: tx }) {
        return None;
    }
    match tokio::time::timeout(Duration::from_millis(POINT_TIMEOUT_MS), rx).await {
        Ok(Ok(found)) => found,
        _ => None,
    }
}

#[cfg(not(windows))]
pub async fn element_at(_x: i32, _y: i32) -> Option<ElementDescriptor> {
    None
}

#[cfg(windows)]
pub async fn focused_element() -> Option<FocusedElement> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if !imp::submit(imp::Job::Focused { reply: tx }) {
        return None;
    }
    match tokio::time::timeout(Duration::from_millis(FOCUS_TIMEOUT_MS), rx).await {
        Ok(Ok(found)) => found,
        _ => None,
    }
}

#[cfg(not(windows))]
pub async fn focused_element() -> Option<FocusedElement> {
    None
}

#[cfg(windows)]
pub async fn switchable_windows(limit: usize) -> Vec<WindowInfo> {
    let handle = tokio::task::spawn_blocking(move || imp::switchable_windows(limit));
    match tokio::time::timeout(Duration::from_millis(WINDOWS_TIMEOUT_MS), handle).await {
        Ok(Ok(windows)) => windows,
        _ => Vec::new(),
    }
}

#[cfg(not(windows))]
pub async fn switchable_windows(_limit: usize) -> Vec<WindowInfo> {
    Vec::new()
}

#[cfg(windows)]
pub async fn own_window_rects() -> Vec<PixelRect> {
    let handle = tokio::task::spawn_blocking(imp::own_window_rects);
    match tokio::time::timeout(Duration::from_millis(WINDOWS_TIMEOUT_MS), handle).await {
        Ok(Ok(rects)) => rects,
        _ => Vec::new(),
    }
}

#[cfg(not(windows))]
pub async fn own_window_rects() -> Vec<PixelRect> {
    Vec::new()
}

#[cfg(windows)]
pub async fn activate_window(handle: isize) -> bool {
    tokio::task::spawn_blocking(move || imp::activate_window(handle))
        .await
        .unwrap_or(false)
}

#[cfg(not(windows))]
pub async fn activate_window(_handle: isize) -> bool {
    false
}

#[cfg(windows)]
pub async fn probe_available() -> bool {
    let _ = focused_element().await;
    imp::worker_ready()
}

#[cfg(not(windows))]
pub async fn probe_available() -> bool {
    false
}

#[cfg(windows)]
mod imp {
    use once_cell::sync::Lazy;
    use parking_lot::Mutex;
    use std::sync::mpsc;
    use tokio::sync::oneshot;
    use windows::core::Interface;
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationCacheRequest,
        IUIAutomationCondition, IUIAutomationElement, IUIAutomationTreeWalker,
        IUIAutomationValuePattern, TreeScope_Descendants, UIA_AutomationIdPropertyId,
        UIA_BoundingRectanglePropertyId, UIA_ClassNamePropertyId, UIA_ControlTypePropertyId,
        UIA_HasKeyboardFocusPropertyId, UIA_IsEnabledPropertyId, UIA_IsKeyboardFocusablePropertyId,
        UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId, UIA_NamePropertyId,
        UIA_ValueIsReadOnlyPropertyId, UIA_ValuePatternId, UIA_ValueValuePropertyId,
    };
    use windows_sys::Win32::Foundation::{CloseHandle, RECT as SysRect};
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_KEYBOARD, KEYEVENTF_KEYUP, VK_MENU,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetAncestor, GetClassNameW, GetForegroundWindow, GetTopWindow, GetWindow,
        GetWindowLongPtrW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, SetForegroundWindow, ShowWindow, WindowFromPoint, GA_ROOT, GWL_EXSTYLE,
        GWL_STYLE, GW_HWNDNEXT, SW_RESTORE, WS_EX_TOOLWINDOW, WS_POPUP,
    };

    use super::super::element::{ElementDescriptor, ElementSource, PixelRect, ScreenElement, WindowInfo};
    use super::{AccessibilitySnapshot, FocusedElement};

    const MAX_SCANNED: i32 = 1_500;
    const MAX_CLIMB: usize = 4;
    const MIN_SIDE_PX: i32 = 4;
    const MAX_NAME_CHARS: usize = 200;
    const CONNECTION_TIMEOUT_MS: u32 = 1_500;
    const TRANSACTION_TIMEOUT_MS: u32 = 2_000;
    const MAX_POPUPS: usize = 4;
    const MIN_POPUP_SIDE_PX: i32 = 8;
    const MAX_Z_ORDER_SCAN: usize = 2_048;
    const MENU_CLASS: &str = "#32768";
    const SHELL_CLASSES: &[&str] = &[
        "Shell_TrayWnd",
        "Shell_SecondaryTrayWnd",
        "NotifyIconOverflowWindow",
        "Progman",
        "WorkerW",
        "tooltips_class32",
    ];

    const CT_BUTTON: i32 = 50000;
    const CT_CALENDAR: i32 = 50001;
    const CT_CHECKBOX: i32 = 50002;
    const CT_COMBOBOX: i32 = 50003;
    const CT_EDIT: i32 = 50004;
    const CT_HYPERLINK: i32 = 50005;
    const CT_IMAGE: i32 = 50006;
    const CT_LISTITEM: i32 = 50007;
    const CT_LIST: i32 = 50008;
    const CT_MENU: i32 = 50009;
    const CT_MENUBAR: i32 = 50010;
    const CT_MENUITEM: i32 = 50011;
    const CT_PROGRESSBAR: i32 = 50012;
    const CT_RADIOBUTTON: i32 = 50013;
    const CT_SCROLLBAR: i32 = 50014;
    const CT_SLIDER: i32 = 50015;
    const CT_SPINNER: i32 = 50016;
    const CT_STATUSBAR: i32 = 50017;
    const CT_TAB: i32 = 50018;
    const CT_TABITEM: i32 = 50019;
    const CT_TEXT: i32 = 50020;
    const CT_TOOLBAR: i32 = 50021;
    const CT_TOOLTIP: i32 = 50022;
    const CT_TREE: i32 = 50023;
    const CT_TREEITEM: i32 = 50024;
    const CT_CUSTOM: i32 = 50025;
    const CT_GROUP: i32 = 50026;
    const CT_THUMB: i32 = 50027;
    const CT_DATAGRID: i32 = 50028;
    const CT_DATAITEM: i32 = 50029;
    const CT_DOCUMENT: i32 = 50030;
    const CT_SPLITBUTTON: i32 = 50031;
    const CT_WINDOW: i32 = 50032;
    const CT_PANE: i32 = 50033;
    const CT_HEADER: i32 = 50034;
    const CT_HEADERITEM: i32 = 50035;
    const CT_TABLE: i32 = 50036;
    const CT_TITLEBAR: i32 = 50037;
    const CT_SEPARATOR: i32 = 50038;

    pub enum Job {
        Snapshot {
            limit: usize,
            reply: oneshot::Sender<AccessibilitySnapshot>,
        },
        ElementAt {
            x: i32,
            y: i32,
            reply: oneshot::Sender<Option<ElementDescriptor>>,
        },
        Focused {
            reply: oneshot::Sender<Option<FocusedElement>>,
        },
    }

    struct Worker {
        sender: Mutex<mpsc::Sender<Job>>,
        ready: std::sync::Arc<std::sync::atomic::AtomicBool>,
    }

    static WORKER: Lazy<Option<Worker>> = Lazy::new(spawn_worker);

    fn spawn_worker() -> Option<Worker> {
        let (tx, rx) = mpsc::channel::<Job>();
        let ready = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ready_flag = std::sync::Arc::clone(&ready);
        std::thread::Builder::new()
            .name("sen-accessibility".to_string())
            .spawn(move || worker_main(rx, ready_flag))
            .ok()?;
        Some(Worker {
            sender: Mutex::new(tx),
            ready,
        })
    }

    pub fn submit(job: Job) -> bool {
        match WORKER.as_ref() {
            Some(worker) => worker.sender.lock().send(job).is_ok(),
            None => false,
        }
    }

    pub fn worker_ready() -> bool {
        WORKER
            .as_ref()
            .is_some_and(|w| w.ready.load(std::sync::atomic::Ordering::Acquire))
    }

    fn worker_main(rx: mpsc::Receiver<Job>, ready: std::sync::Arc<std::sync::atomic::AtomicBool>) {
        crate::computer::dpi::ensure_dpi_awareness();
        let session = unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            Session::create()
        };
        ready.store(session.is_some(), std::sync::atomic::Ordering::Release);
        while let Ok(job) = rx.recv() {
            match job {
                Job::Snapshot { limit, reply } => {
                    let snapshot = session
                        .as_ref()
                        .map(|s| unsafe { s.snapshot(limit) })
                        .unwrap_or_default();
                    let _ = reply.send(snapshot);
                }
                Job::ElementAt { x, y, reply } => {
                    let found = session.as_ref().and_then(|s| unsafe { s.element_at(x, y) });
                    let _ = reply.send(found);
                }
                Job::Focused { reply } => {
                    let found = session.as_ref().and_then(|s| unsafe { s.focused() });
                    let _ = reply.send(found);
                }
            }
        }
    }

    struct Session {
        automation: IUIAutomation,
        cache: IUIAutomationCacheRequest,
        condition: IUIAutomationCondition,
        walker: IUIAutomationTreeWalker,
        own_pid: u32,
    }

    impl Session {
        unsafe fn create() -> Option<Self> {
            unsafe {
                let second: windows::core::Result<IUIAutomation2> =
                    CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER);
                let automation: IUIAutomation = match second {
                    Ok(second) => {
                        let _ = second.SetConnectionTimeout(CONNECTION_TIMEOUT_MS);
                        let _ = second.SetTransactionTimeout(TRANSACTION_TIMEOUT_MS);
                        second.cast().ok()?
                    }
                    Err(_) => CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?,
                };
                let cache = automation.CreateCacheRequest().ok()?;
                for property in [
                    UIA_NamePropertyId,
                    UIA_ControlTypePropertyId,
                    UIA_BoundingRectanglePropertyId,
                    UIA_IsEnabledPropertyId,
                    UIA_IsOffscreenPropertyId,
                    UIA_AutomationIdPropertyId,
                    UIA_ClassNamePropertyId,
                    UIA_HasKeyboardFocusPropertyId,
                    UIA_IsKeyboardFocusablePropertyId,
                    UIA_IsPasswordPropertyId,
                    UIA_ValueValuePropertyId,
                    UIA_ValueIsReadOnlyPropertyId,
                ] {
                    let _ = cache.AddProperty(property);
                }
                let _ = cache.AddPattern(UIA_ValuePatternId);
                let condition = automation.ControlViewCondition().ok()?;
                let walker = automation.ControlViewWalker().ok()?;
                Some(Self {
                    automation,
                    cache,
                    condition,
                    walker,
                    own_pid: GetCurrentProcessId(),
                })
            }
        }

        unsafe fn collect(&self, hwnd: isize, bounds: Option<PixelRect>) -> Vec<ScreenElement> {
            unsafe {
                let Ok(root) = self.automation.ElementFromHandle(HWND(hwnd as *mut _)) else {
                    return Vec::new();
                };
                let Ok(found) =
                    root.FindAllBuildCache(TreeScope_Descendants, &self.condition, &self.cache)
                else {
                    return Vec::new();
                };
                let count = found.Length().unwrap_or(0).clamp(0, MAX_SCANNED);
                let mut elements: Vec<ScreenElement> = Vec::new();
                for index in 0..count {
                    let Ok(element) = found.GetElement(index) else {
                        continue;
                    };
                    if let Some(item) = cached_element(&element, bounds) {
                        elements.push(item);
                    }
                }
                elements
            }
        }

        unsafe fn snapshot(&self, limit: usize) -> AccessibilitySnapshot {
            unsafe {
                let Some(hwnd) = target_window(self.own_pid) else {
                    return AccessibilitySnapshot::default();
                };
                let window = window_info(hwnd);
                let mut layered: Vec<ScreenElement> = Vec::new();
                let mut covered: Vec<PixelRect> = Vec::new();
                for popup in popup_windows(hwnd, self.own_pid) {
                    let rect = window_rect(popup);
                    let mut items = self.collect(popup, Some(rect));
                    items.retain(|e| !is_covered(e, &covered));
                    layered.extend(items);
                    covered.push(rect);
                }
                let mut base = self.collect(hwnd, window.as_ref().map(|w| w.rect));
                base.retain(|e| !is_covered(e, &covered));
                AccessibilitySnapshot {
                    window,
                    elements: merge_layers(layered, base, limit),
                }
            }
        }

        unsafe fn element_at(&self, x: i32, y: i32) -> Option<ElementDescriptor> {
            unsafe {
                let element = self.automation.ElementFromPoint(POINT { x, y }).ok()?;
                let pid = element.CurrentProcessId().ok().map(|p| p as u32)?;
                if pid == self.own_pid {
                    return None;
                }
                let target = self.climb(element);
                let mut descriptor = current_descriptor(&target)?;
                let root = root_window_at(x, y);
                if let Some(root) = root {
                    if let Some(info) = window_info(root) {
                        descriptor.window_title = Some(info.title).filter(|t| !t.is_empty());
                        descriptor.process = Some(info.process).filter(|p| !p.is_empty());
                    }
                }
                if descriptor.process.is_none() {
                    descriptor.process = process_path(pid);
                }
                Some(descriptor)
            }
        }

        unsafe fn focused(&self) -> Option<FocusedElement> {
            unsafe {
                let element = self.automation.GetFocusedElement().ok()?;
                let pid = element.CurrentProcessId().ok().map(|p| p as u32)?;
                if pid == self.own_pid {
                    return None;
                }
                let mut descriptor = current_descriptor(&element)?;
                descriptor.process = process_path(pid);
                let password = element
                    .CurrentIsPassword()
                    .map(|b| b.as_bool())
                    .unwrap_or(false);
                let value = if password {
                    None
                } else {
                    element
                        .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                        .ok()
                        .and_then(|p| p.CurrentValue().ok())
                        .map(|v| v.to_string())
                        .filter(|v| !v.is_empty())
                };
                Some(FocusedElement { descriptor, value })
            }
        }

        unsafe fn climb(&self, element: IUIAutomationElement) -> IUIAutomationElement {
            unsafe {
                let mut current = element;
                for _ in 0..MAX_CLIMB {
                    let control_type = current.CurrentControlType().map(|c| c.0).unwrap_or(0);
                    if is_actionable(control_type) {
                        return current;
                    }
                    let Ok(parent) = self.walker.GetParentElement(&current) else {
                        return current;
                    };
                    let parent_type = parent.CurrentControlType().map(|c| c.0).unwrap_or(0);
                    if parent_type == CT_WINDOW || parent_type == 0 {
                        return current;
                    }
                    if is_actionable(parent_type) {
                        return parent;
                    }
                    current = parent;
                }
                current
            }
        }
    }

    fn is_actionable(control_type: i32) -> bool {
        matches!(
            control_type,
            CT_BUTTON
                | CT_CHECKBOX
                | CT_COMBOBOX
                | CT_EDIT
                | CT_HYPERLINK
                | CT_LISTITEM
                | CT_MENUITEM
                | CT_RADIOBUTTON
                | CT_SLIDER
                | CT_SPINNER
                | CT_TABITEM
                | CT_TREEITEM
                | CT_DATAITEM
                | CT_DOCUMENT
                | CT_SPLITBUTTON
                | CT_HEADERITEM
        )
    }

    fn is_structural(control_type: i32) -> bool {
        matches!(
            control_type,
            CT_LIST
                | CT_MENU
                | CT_MENUBAR
                | CT_PROGRESSBAR
                | CT_SCROLLBAR
                | CT_STATUSBAR
                | CT_TAB
                | CT_TOOLBAR
                | CT_TOOLTIP
                | CT_TREE
                | CT_THUMB
                | CT_DATAGRID
                | CT_WINDOW
                | CT_HEADER
                | CT_TABLE
                | CT_TITLEBAR
                | CT_SEPARATOR
        )
    }

    fn role_name(control_type: i32) -> &'static str {
        match control_type {
            CT_BUTTON => "button",
            CT_CALENDAR => "calendar",
            CT_CHECKBOX => "check box",
            CT_COMBOBOX => "combo box",
            CT_EDIT => "edit",
            CT_HYPERLINK => "link",
            CT_IMAGE => "image",
            CT_LISTITEM => "list item",
            CT_LIST => "list",
            CT_MENU => "menu",
            CT_MENUBAR => "menu bar",
            CT_MENUITEM => "menu item",
            CT_PROGRESSBAR => "progress bar",
            CT_RADIOBUTTON => "radio button",
            CT_SCROLLBAR => "scroll bar",
            CT_SLIDER => "slider",
            CT_SPINNER => "spinner",
            CT_STATUSBAR => "status bar",
            CT_TAB => "tab list",
            CT_TABITEM => "tab",
            CT_TEXT => "text",
            CT_TOOLBAR => "toolbar",
            CT_TOOLTIP => "tooltip",
            CT_TREE => "tree",
            CT_TREEITEM => "tree item",
            CT_CUSTOM => "control",
            CT_GROUP => "group",
            CT_THUMB => "thumb",
            CT_DATAGRID => "grid",
            CT_DATAITEM => "grid cell",
            CT_DOCUMENT => "document",
            CT_SPLITBUTTON => "split button",
            CT_WINDOW => "window",
            CT_PANE => "pane",
            CT_HEADER => "header",
            CT_HEADERITEM => "column header",
            CT_TABLE => "table",
            CT_TITLEBAR => "title bar",
            CT_SEPARATOR => "separator",
            _ => "element",
        }
    }

    fn element_priority(element: &ScreenElement) -> i32 {
        let mut score = 0;
        if element.editable {
            score += 4;
        }
        if element.focused {
            score += 3;
        }
        if !element.name.is_empty() {
            score += 2;
        }
        if element.enabled {
            score += 1;
        }
        if matches!(element.role.as_str(), "text" | "image" | "group" | "control" | "pane") {
            score -= 1;
        }
        score
    }

    fn is_covered(element: &ScreenElement, covered: &[PixelRect]) -> bool {
        let (cx, cy) = element.rect.center();
        covered.iter().any(|r| r.contains(cx, cy))
    }

    fn keep_best(elements: &mut Vec<ScreenElement>, room: usize) {
        if elements.len() > room {
            elements.sort_by_key(|e| std::cmp::Reverse(element_priority(e)));
            elements.truncate(room);
        }
    }

    fn merge_layers(
        mut top: Vec<ScreenElement>,
        mut base: Vec<ScreenElement>,
        limit: usize,
    ) -> Vec<ScreenElement> {
        keep_best(&mut top, limit);
        keep_best(&mut base, limit - top.len());
        top.extend(base);
        top.sort_by_key(|e| (e.rect.top / 8, e.rect.left));
        top
    }

    fn clip_name(text: &str) -> String {
        let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
        collapsed.chars().take(MAX_NAME_CHARS).collect()
    }

    fn rect_of(rect: windows::Win32::Foundation::RECT) -> PixelRect {
        PixelRect::new(rect.left, rect.top, rect.right, rect.bottom)
    }

    unsafe fn cached_element(
        element: &IUIAutomationElement,
        bounds: Option<PixelRect>,
    ) -> Option<ScreenElement> {
        unsafe {
            let control_type = element.CachedControlType().map(|c| c.0).unwrap_or(0);
            if is_structural(control_type) {
                return None;
            }
            let offscreen = element
                .CachedIsOffscreen()
                .map(|b| b.as_bool())
                .unwrap_or(false);
            if offscreen {
                return None;
            }
            let rect = rect_of(element.CachedBoundingRectangle().ok()?);
            if rect.width() < MIN_SIDE_PX || rect.height() < MIN_SIDE_PX {
                return None;
            }
            if let Some(bounds) = bounds {
                if !bounds.is_empty() && rect.intersection(&bounds).is_empty() {
                    return None;
                }
            }
            let name = clip_name(
                &element
                    .CachedName()
                    .map(|b| b.to_string())
                    .unwrap_or_default(),
            );
            let enabled = element
                .CachedIsEnabled()
                .map(|b| b.as_bool())
                .unwrap_or(true);
            let focused = element
                .CachedHasKeyboardFocus()
                .map(|b| b.as_bool())
                .unwrap_or(false);
            let focusable = element
                .CachedIsKeyboardFocusable()
                .map(|b| b.as_bool())
                .unwrap_or(false);
            let password = element
                .CachedIsPassword()
                .map(|b| b.as_bool())
                .unwrap_or(false);
            let value_pattern = element
                .GetCachedPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .ok();
            let read_only = value_pattern
                .as_ref()
                .and_then(|p| p.CachedIsReadOnly().ok())
                .map(|b| b.as_bool())
                .unwrap_or(true);
            let value = if password {
                None
            } else {
                value_pattern
                    .as_ref()
                    .and_then(|p| p.CachedValue().ok())
                    .map(|v| clip_name(&v.to_string()))
                    .filter(|v| !v.is_empty())
            };
            let editable = (matches!(control_type, CT_EDIT | CT_COMBOBOX | CT_DOCUMENT)
                && value_pattern.is_some()
                && !read_only)
                || (control_type == CT_EDIT && value_pattern.is_none() && focusable);
            let actionable = is_actionable(control_type);
            let named = !name.is_empty();
            let keep = (actionable && (named || editable || focusable))
                || (focusable && named)
                || (named
                    && matches!(control_type, CT_TEXT | CT_IMAGE | CT_CUSTOM | CT_GROUP | CT_PANE)
                    && name.chars().count() <= 80);
            if !keep {
                return None;
            }
            let automation_id = element
                .CachedAutomationId()
                .map(|b| b.to_string())
                .ok()
                .filter(|s| !s.trim().is_empty());
            let class_name = element
                .CachedClassName()
                .map(|b| b.to_string())
                .ok()
                .filter(|s| !s.trim().is_empty());
            Some(ScreenElement {
                role: role_name(control_type).to_string(),
                name,
                value,
                automation_id,
                class_name,
                rect,
                enabled,
                focused,
                editable,
                source: ElementSource::Accessibility,
                evidence: Vec::new(),
            })
        }
    }

    unsafe fn current_descriptor(element: &IUIAutomationElement) -> Option<ElementDescriptor> {
        unsafe {
            let control_type = element.CurrentControlType().map(|c| c.0).unwrap_or(0);
            let rect = rect_of(element.CurrentBoundingRectangle().ok()?);
            let name = clip_name(
                &element
                    .CurrentName()
                    .map(|b| b.to_string())
                    .unwrap_or_default(),
            );
            let automation_id = element
                .CurrentAutomationId()
                .map(|b| b.to_string())
                .ok()
                .filter(|s| !s.trim().is_empty());
            let class_name = element
                .CurrentClassName()
                .map(|b| b.to_string())
                .ok()
                .filter(|s| !s.trim().is_empty());
            let editable = matches!(control_type, CT_EDIT | CT_COMBOBOX | CT_DOCUMENT)
                && element
                    .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                    .ok()
                    .and_then(|p| p.CurrentIsReadOnly().ok())
                    .map(|b| !b.as_bool())
                    .unwrap_or(control_type == CT_EDIT);
            Some(ElementDescriptor {
                role: role_name(control_type).to_string(),
                name,
                automation_id,
                class_name,
                rect,
                editable,
                window_title: None,
                process: None,
            })
        }
    }

    fn window_title(hwnd: isize) -> String {
        let mut buf = [0u16; 512];
        let len = unsafe { GetWindowTextW(hwnd as _, buf.as_mut_ptr(), buf.len() as i32) };
        if len <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize])
    }

    fn class_name(hwnd: isize) -> String {
        let mut buf = [0u16; 256];
        let len = unsafe { GetClassNameW(hwnd as _, buf.as_mut_ptr(), buf.len() as i32) };
        if len <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize])
    }

    fn window_pid(hwnd: isize) -> u32 {
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd as _, &raw mut pid) };
        pid
    }

    fn process_path(pid: u32) -> Option<String> {
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return None;
            }
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &raw mut len);
            CloseHandle(handle);
            if ok == 0 || len == 0 {
                return None;
            }
            Some(String::from_utf16_lossy(&buf[..len as usize]))
        }
    }

    fn window_rect(hwnd: isize) -> PixelRect {
        let mut rect = SysRect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if unsafe { GetWindowRect(hwnd as _, &raw mut rect) } == 0 {
            return PixelRect::default();
        }
        PixelRect::new(rect.left, rect.top, rect.right, rect.bottom)
    }

    fn is_cloaked(hwnd: isize) -> bool {
        let mut cloaked: u32 = 0;
        let hr = unsafe {
            DwmGetWindowAttribute(
                hwnd as _,
                DWMWA_CLOAKED as _,
                (&raw mut cloaked).cast::<core::ffi::c_void>(),
                std::mem::size_of::<u32>() as u32,
            )
        };
        hr == 0 && cloaked != 0
    }

    fn is_candidate_window(hwnd: isize, own_pid: u32, allow_minimized: bool) -> bool {
        let minimized = unsafe {
            if hwnd == 0 || IsWindowVisible(hwnd as _) == 0 {
                return false;
            }
            let ex_style = GetWindowLongPtrW(hwnd as _, GWL_EXSTYLE) as u32;
            if ex_style & WS_EX_TOOLWINDOW != 0 {
                return false;
            }
            IsIconic(hwnd as _) != 0
        };
        if minimized && !allow_minimized {
            return false;
        }
        if is_cloaked(hwnd) {
            return false;
        }
        let pid = window_pid(hwnd);
        if pid == 0 || pid == own_pid {
            return false;
        }
        if window_title(hwnd).trim().is_empty() {
            return false;
        }
        let class = class_name(hwnd);
        if SHELL_CLASSES.iter().any(|c| class.eq_ignore_ascii_case(c)) {
            return false;
        }
        if minimized {
            return true;
        }
        let rect = window_rect(hwnd);
        rect.width() > 40 && rect.height() > 30
    }

    fn is_popup_window(hwnd: isize, foreground_pid: u32, own_pid: u32) -> bool {
        unsafe {
            if IsWindowVisible(hwnd as _) == 0 || IsIconic(hwnd as _) != 0 {
                return false;
            }
        }
        if is_cloaked(hwnd) {
            return false;
        }
        let pid = window_pid(hwnd);
        if pid == 0 || pid == own_pid {
            return false;
        }
        let class = class_name(hwnd);
        if class.starts_with("SysShadow")
            || SHELL_CLASSES.iter().any(|c| class.eq_ignore_ascii_case(c))
        {
            return false;
        }
        if class != MENU_CLASS {
            let style = unsafe { GetWindowLongPtrW(hwnd as _, GWL_STYLE) } as u32;
            if pid != foreground_pid || style & WS_POPUP == 0 {
                return false;
            }
        }
        let rect = window_rect(hwnd);
        rect.width() >= MIN_POPUP_SIDE_PX && rect.height() >= MIN_POPUP_SIDE_PX
    }

    fn popup_windows(foreground: isize, own_pid: u32) -> Vec<isize> {
        let foreground_pid = window_pid(foreground);
        let mut out = Vec::new();
        let mut current = unsafe { GetTopWindow(std::ptr::null_mut()) } as isize;
        let mut visited = 0usize;
        while current != 0
            && current != foreground
            && out.len() < MAX_POPUPS
            && visited < MAX_Z_ORDER_SCAN
        {
            visited += 1;
            if is_popup_window(current, foreground_pid, own_pid) {
                out.push(current);
            }
            current = unsafe { GetWindow(current as _, GW_HWNDNEXT) } as isize;
        }
        out
    }

    fn window_info(hwnd: isize) -> Option<WindowInfo> {
        if hwnd == 0 {
            return None;
        }
        let pid = window_pid(hwnd);
        Some(WindowInfo {
            handle: hwnd,
            pid,
            title: window_title(hwnd),
            process: process_path(pid).unwrap_or_default(),
            rect: window_rect(hwnd),
            minimized: unsafe { IsIconic(hwnd as _) != 0 },
        })
    }

    fn target_window(own_pid: u32) -> Option<isize> {
        let foreground = unsafe { GetForegroundWindow() } as isize;
        if foreground != 0 {
            let pid = window_pid(foreground);
            if pid != 0 && pid != own_pid {
                return Some(foreground);
            }
        }
        z_order_windows(own_pid, 1, false).into_iter().next()
    }

    fn z_order_windows(own_pid: u32, limit: usize, allow_minimized: bool) -> Vec<isize> {
        let mut out = Vec::new();
        let mut current = unsafe { GetTopWindow(std::ptr::null_mut()) } as isize;
        let mut visited = 0usize;
        while current != 0 && out.len() < limit && visited < MAX_Z_ORDER_SCAN {
            visited += 1;
            if is_candidate_window(current, own_pid, allow_minimized) {
                out.push(current);
            }
            current = unsafe { GetWindow(current as _, GW_HWNDNEXT) } as isize;
        }
        out
    }

    fn root_window_at(x: i32, y: i32) -> Option<isize> {
        unsafe {
            let hwnd = WindowFromPoint(windows_sys::Win32::Foundation::POINT { x, y });
            if hwnd.is_null() {
                return None;
            }
            let root = GetAncestor(hwnd, GA_ROOT);
            let chosen = if root.is_null() { hwnd } else { root };
            Some(chosen as isize)
        }
    }

    pub fn switchable_windows(limit: usize) -> Vec<WindowInfo> {
        crate::computer::dpi::ensure_dpi_awareness();
        let own_pid = unsafe { GetCurrentProcessId() };
        z_order_windows(own_pid, limit, true)
            .into_iter()
            .filter_map(window_info)
            .collect()
    }

    pub fn own_window_rects() -> Vec<PixelRect> {
        crate::computer::dpi::ensure_dpi_awareness();
        let own_pid = unsafe { GetCurrentProcessId() };
        let mut out = Vec::new();
        let mut current = unsafe { GetTopWindow(std::ptr::null_mut()) } as isize;
        let mut visited = 0usize;
        while current != 0 && visited < MAX_Z_ORDER_SCAN {
            visited += 1;
            let shown = unsafe { IsWindowVisible(current as _) != 0 && IsIconic(current as _) == 0 };
            if shown && window_pid(current) == own_pid && !is_cloaked(current) {
                let rect = window_rect(current);
                if !rect.is_empty() {
                    out.push(rect);
                }
            }
            current = unsafe { GetWindow(current as _, GW_HWNDNEXT) } as isize;
        }
        out
    }

    fn tap_alt() {
        let mut inputs: [INPUT; 2] = unsafe { std::mem::zeroed() };
        inputs[0].r#type = INPUT_KEYBOARD;
        inputs[0].Anonymous.ki.wVk = VK_MENU;
        inputs[1].r#type = INPUT_KEYBOARD;
        inputs[1].Anonymous.ki.wVk = VK_MENU;
        inputs[1].Anonymous.ki.dwFlags = KEYEVENTF_KEYUP;
        unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            );
        }
    }

    pub fn activate_window(handle: isize) -> bool {
        if handle == 0 {
            return false;
        }
        unsafe {
            if IsIconic(handle as _) != 0 {
                ShowWindow(handle as _, SW_RESTORE);
            }
            if SetForegroundWindow(handle as _) != 0 {
                return true;
            }
            tap_alt();
            SetForegroundWindow(handle as _) != 0
        }
    }
}
