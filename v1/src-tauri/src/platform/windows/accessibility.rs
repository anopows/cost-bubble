//! UI Automation objects stay on a dedicated COM multithreaded apartment.
use super::super::routes::{fallback_route, parse_url_route};
use super::{Provider, Target};
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread;
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Accessibility::*;

#[derive(Default)]
pub(super) struct Inspection {
    pub route: Option<String>,
    pub sidebar_right: Option<i32>,
}

#[derive(Default)]
struct Controls {
    links: HashMap<String, IUIAutomationElement>,
    picker: Option<IUIAutomationElement>,
    choices: Vec<(String, IUIAutomationElement)>,
}

pub(super) enum Action {
    Link(String),
    Picker,
    Choice(String),
}
enum Request {
    Inspect(Target),
    Invoke(Target, Action, Instant, SyncSender<bool>),
}

pub(super) struct Worker {
    tx: Sender<Request>,
    pub results: Receiver<(Target, Inspection)>,
}

impl Worker {
    pub fn new() -> Self {
        let (tx, requests) = mpsc::channel();
        let (results, rx) = mpsc::channel();
        thread::spawn(move || unsafe {
            if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                return;
            }
            worker(requests, results);
            CoUninitialize();
        });
        Self { tx, results: rx }
    }

    pub fn inspect(&self, target: Target) -> bool {
        self.tx.send(Request::Inspect(target)).is_ok()
    }

    pub fn invoke(&self, target: &Target, action: Action) -> bool {
        let (tx, rx) = mpsc::sync_channel(1);
        let timeout = Duration::from_millis(350);
        self.tx
            .send(Request::Invoke(
                target.clone(),
                action,
                Instant::now() + timeout,
                tx,
            ))
            .is_ok()
            && rx.recv_timeout(timeout).unwrap_or(false)
    }
}

unsafe fn worker(requests: Receiver<Request>, results: Sender<(Target, Inspection)>) {
    let automation: Option<IUIAutomation> =
        CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok();
    if let Some(settings) = automation
        .as_ref()
        .and_then(|a| a.cast::<IUIAutomation2>().ok())
    {
        let _ = settings.SetConnectionTimeout(250);
        let _ = settings.SetTransactionTimeout(250);
    }
    let mut cached = None;
    let mut controls = Controls::default();
    for req in requests {
        match req {
            Request::Inspect(target) => {
                controls = Controls::default();
                let mut inspection = Inspection::default();
                if target.foreground() {
                    let saw_url = automation
                        .as_ref()
                        .is_some_and(|a| inspect(a, &target, &mut inspection, &mut controls));
                    if !saw_url {
                        inspection.route = fallback_route(target.provider, &target.title);
                    }
                }
                cached = Some(target.clone());
                if results.send((target, inspection)).is_err() {
                    break;
                }
            }
            Request::Invoke(target, action, deadline, reply) => {
                let ok = cached.as_ref() == Some(&target)
                    && target.provider == Provider::Antigravity
                    && target.foreground()
                    && Instant::now() < deadline
                    && {
                        let element = match action {
                            Action::Link(id) => controls.links.get(&id).filter(|e| {
                                url_value(e)
                                    .and_then(|v| parse_url_route(target.provider, &v))
                                    .as_ref()
                                    == Some(&id)
                            }),
                            Action::Picker => controls.picker.as_ref(),
                            Action::Choice(name) => {
                                let mut items =
                                    controls.choices.iter().filter(|(label, _)| label == &name);
                                let first = items.next();
                                first.filter(|_| items.next().is_none()).map(|(_, e)| e)
                            }
                        };
                        element.is_some_and(|e| {
                            let pattern = e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(
                                UIA_InvokePatternId,
                            );
                            target.foreground()
                                && Instant::now() < deadline
                                && pattern.is_ok_and(|p| p.Invoke().is_ok())
                        })
                    };
                let _ = reply.send(ok);
            }
        }
    }
}

unsafe fn url_value(el: &IUIAutomationElement) -> Option<String> {
    // Chromium exposes document and link URLs through LegacyIAccessible in some versions.
    let value = el
        .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
        .and_then(|p| p.CurrentValue())
        .ok()
        .map(|v| v.to_string());
    value.filter(|v| !v.is_empty()).or_else(|| {
        el.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
            UIA_LegacyIAccessiblePatternId,
        )
        .and_then(|p| p.CurrentValue())
        .ok()
        .map(|v| v.to_string())
        .filter(|v| !v.is_empty())
    })
}

#[allow(non_upper_case_globals)] // UI Automation control type IDs use Win32 spelling.
unsafe fn inspect(
    a: &IUIAutomation,
    t: &Target,
    out: &mut Inspection,
    controls: &mut Controls,
) -> bool {
    let (Ok(root), Ok(walker)) = (a.ElementFromHandle(t.hwnd()), a.ControlViewWalker()) else {
        return false;
    };
    let deadline = Instant::now() + Duration::from_millis(800);
    let mut queue = VecDeque::from([(root, false, false)]);
    let mut saw_url = false;
    for _ in 0..350 {
        let Some((e, sidebar, picker)) = queue.pop_front() else {
            break;
        };
        if Instant::now() >= deadline {
            break;
        }
        if e.CurrentIsOffscreen().is_ok_and(|v| v.as_bool()) {
            continue;
        }
        let Ok(kind) = e.CurrentControlType() else {
            continue;
        };
        let name = e.CurrentName().map(|s| s.to_string()).unwrap_or_default();
        let side = name.eq_ignore_ascii_case("sidebar") || name.eq_ignore_ascii_case("side bar")
            || (t.provider == Provider::T3Code && (name.eq_ignore_ascii_case("Threads")
                || (kind == UIA_GroupControlTypeId && name.eq_ignore_ascii_case("navigation"))));
        if out.sidebar_right.is_none()
            && (side || (t.provider == Provider::Codex && kind == UIA_GroupControlTypeId))
        {
            if let Ok(r) = e.CurrentBoundingRectangle() {
                let scale = t.dpi as f64 / 96.;
                if (r.left - t.bounds.left).abs() as f64 <= 24. * scale
                    && (r.right - r.left) as f64 >= 100. * scale
                    && r.right - r.left < (t.bounds.right - t.bounds.left) * 7 / 10
                    && r.bottom - r.top > (t.bounds.bottom - t.bounds.top) * 6 / 10
                {
                    out.sidebar_right = Some(r.right);
                }
            }
        }
        if kind == UIA_DocumentControlTypeId && out.route.is_none()
            && !(t.provider == Provider::T3Code && saw_url) {
            if let Some(value) = url_value(&e).filter(|v| t.provider == Provider::T3Code || tauri::Url::parse(v).is_ok()) {
                saw_url = true;
                out.route = parse_url_route(t.provider, &value);
            }
        }
        if t.provider == Provider::Antigravity {
            let label = name.to_ascii_lowercase();
            let picker_name = matches!(
                label.as_str(),
                "conversation picker" | "switch conversation" | "search conversations"
            );
            if picker_name && kind == UIA_ButtonControlTypeId {
                controls.picker = Some(e.clone());
            }
            if sidebar && kind == UIA_HyperlinkControlTypeId {
                if let Some(id) = url_value(&e).and_then(|v| parse_url_route(t.provider, &v)) {
                    controls.links.insert(id, e.clone());
                }
            }
            if picker
                && matches!(
                    kind,
                    UIA_ListItemControlTypeId
                        | UIA_ButtonControlTypeId
                        | UIA_HyperlinkControlTypeId
                )
            {
                controls.choices.push((name.clone(), e.clone()));
            }
        }
        if matches!(
            kind,
            UIA_TextControlTypeId
                | UIA_EditControlTypeId
                | UIA_HyperlinkControlTypeId
                | UIA_ButtonControlTypeId
        ) {
            continue;
        }
        let inside_picker = picker
            || (t.provider == Provider::Antigravity
                && matches!(
                    name.to_ascii_lowercase().as_str(),
                    "conversation picker" | "search conversations" | "switch conversation"
                ));
        let mut child = walker.GetFirstChildElement(&e);
        while let Ok(node) = child {
            if queue.len() >= 350 || Instant::now() >= deadline {
                break;
            }
            child = walker.GetNextSiblingElement(&node);
            queue.push_back((node, sidebar || side, inside_picker));
        }
    }
    saw_url
}
