//! One page in the engine, over the DevTools protocol: what is asked of it and what it
//! says. No process and no pipe in here ([`crate::engine`]), so all of it can be tested.
//!
//! Only the domains that are needed are switched on. `Network` in particular stays off: it
//! reports every request, and the device would spend its time reading the reports.

use serde_json::{json, Value};
use std::collections::HashMap;

/// Tells when a text field gets or loses the focus, for the on-screen keyboard. It runs in
/// a world of its own, where pages do not see it.
const WATCH_FIELDS: &str = r#"(() => {
  const plain = /^(button|checkbox|color|file|hidden|image|radio|range|reset|submit)$/;
  const typed = e => !!e && !e.readOnly && !e.disabled && (e.isContentEditable ||
    e.localName === 'textarea' || (e.localName === 'input' && !plain.test(e.type)));
  let last = false;
  const tell = on => { if (on !== last) { last = on; erosField(on ? '1' : '0'); } };
  addEventListener('focusin', e => tell(typed(e.composedPath()[0])), true);
  addEventListener('focusout', e => { if (!typed(e.relatedTarget)) tell(false); }, true);
  addEventListener('pagehide', () => tell(false), true);
})()"#;
const WORLD: &str = "eros";

/// What an answer is for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Want {
    Target,
    Attach,
    Window,
    Navigate,
    History,
    Place,
    Nothing,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dialog {
    /// `alert`, `confirm`, `prompt` or `beforeunload`.
    pub kind: String,
    pub text: String,
    pub default: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Download {
    id: String,
    pub name: String,
    pub per_cent: Option<u8>,
    /// Set when it is there.
    pub path: Option<String>,
    pub failed: bool,
}

/// What changed, for the screen around the page.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Changed {
    pub bars: bool,
    pub field: bool,
    pub dialog: bool,
}

#[derive(Default)]
pub struct Page {
    next: u64,
    wants: HashMap<u64, Want>,
    out: Vec<String>,
    session: Option<String>,
    target: Option<String>,
    window: Option<i64>,
    main_frame: Option<String>,
    /// Asked for before the engine was ready.
    waiting: Option<String>,
    size: (u32, u32),
    downloads: String,
    user_agent: Value,

    pub url: String,
    pub title: String,
    pub loading: bool,
    /// Why the page is not there.
    pub error: Option<String>,
    pub crashed: bool,
    history: Vec<i64>,
    at: usize,
    pub editing: bool,
    pub dialog: Option<Dialog>,
    pub download: Option<Download>,
    /// Top of the view, height of the view, height of the page, in CSS pixels.
    pub place: Option<(f64, f64, f64)>,
}

impl Page {
    /// `size`: the view in CSS pixels. `downloads`: the folder files are saved to.
    pub fn new(size: (u32, u32), downloads: &str, version: &str) -> Page {
        let mut p = Page {
            size,
            downloads: downloads.into(),
            user_agent: user_agent(version),
            ..Page::default()
        };
        p.ask(
            Want::Nothing,
            "Target.setDiscoverTargets",
            json!({"discover": true}),
        );
        p.ask(
            Want::Target,
            "Target.createTarget",
            json!({"url": "about:blank", "width": size.0, "height": size.1}),
        );
        p
    }

    /// What is to be sent to the engine now.
    pub fn take_out(&mut self) -> Vec<String> {
        std::mem::take(&mut self.out)
    }

    fn ask(&mut self, want: Want, method: &str, params: Value) {
        self.next += 1;
        let mut m = json!({"id": self.next, "method": method, "params": params});
        if !method.starts_with("Target.") && !method.starts_with("Browser.") {
            let Some(s) = &self.session else { return };
            m["sessionId"] = json!(s);
        }
        self.wants.insert(self.next, want);
        self.out.push(m.to_string());
    }

    fn tell(&mut self, method: &str, params: Value) {
        self.ask(Want::Nothing, method, params);
    }

    // ---------------------------------------------------------------- asked by the person

    pub fn open(&mut self, url: &str) {
        self.error = None;
        self.crashed = false;
        self.place = None;
        self.url = url.to_string();
        self.title.clear();
        self.loading = true;
        if self.session.is_some() {
            self.ask(Want::Navigate, "Page.navigate", json!({"url": url}));
        } else {
            self.waiting = Some(url.to_string());
        }
    }

    pub fn reload(&mut self) {
        if self.error.is_some() || self.crashed {
            let url = self.url.clone();
            return self.open(&url);
        }
        self.loading = true;
        self.tell("Page.reload", json!({}));
    }

    pub fn stop(&mut self) {
        self.loading = false;
        self.tell("Page.stopLoading", json!({}));
    }

    pub fn can_go(&self, by: i32) -> bool {
        let to = self.at as i64 + by as i64;
        to >= 0 && (to as usize) < self.history.len()
    }

    pub fn go(&mut self, by: i32) {
        if !self.can_go(by) {
            return;
        }
        let id = self.history[(self.at as i64 + by as i64) as usize];
        self.error = None;
        self.crashed = false;
        self.loading = true;
        self.tell("Page.navigateToHistoryEntry", json!({"entryId": id}));
    }

    /// A finger at (x, y), CSS pixels.
    pub fn tap(&mut self, x: f64, y: f64) {
        for kind in ["mouseMoved", "mousePressed", "mouseReleased"] {
            let (button, count) = if kind == "mouseMoved" {
                ("none", 0)
            } else {
                ("left", 1)
            };
            self.tell(
                "Input.dispatchMouseEvent",
                json!({"type": kind, "x": x, "y": y, "button": button, "clickCount": count}),
            );
        }
    }

    /// Move whatever is in the middle of the view by (dx, dy) CSS pixels, as a wheel does:
    /// pages that scroll a part of themselves move too.
    pub fn scroll(&mut self, dx: f64, dy: f64) {
        let (x, y) = (self.size.0 as f64 / 2.0, self.size.1 as f64 / 2.0);
        self.tell(
            "Input.dispatchMouseEvent",
            json!({"type": "mouseWheel", "x": x, "y": y, "deltaX": dx, "deltaY": dy}),
        );
    }

    pub fn ask_place(&mut self) {
        self.ask(Want::Place, "Page.getLayoutMetrics", json!({}));
    }

    pub fn type_text(&mut self, text: &str) {
        self.tell("Input.insertText", json!({"text": text}));
    }

    /// Press a key by its DOM name.
    pub fn press(&mut self, key: &str) {
        let (code, text) = match key {
            "Backspace" => (8, ""),
            "Tab" => (9, ""),
            "Enter" => (13, "\r"),
            "Escape" => (27, ""),
            "End" => (35, ""),
            "Home" => (36, ""),
            "ArrowLeft" => (37, ""),
            "ArrowUp" => (38, ""),
            "ArrowRight" => (39, ""),
            "ArrowDown" => (40, ""),
            "Delete" => (46, ""),
            _ => return,
        };
        let mut down = json!({"type": if text.is_empty() { "rawKeyDown" } else { "keyDown" }, "key": key, "code": key,
            "windowsVirtualKeyCode": code, "nativeVirtualKeyCode": code});
        if !text.is_empty() {
            down["text"] = json!(text);
        }
        self.tell("Input.dispatchKeyEvent", down);
        self.tell(
            "Input.dispatchKeyEvent",
            json!({"type": "keyUp", "key": key, "code": key, "windowsVirtualKeyCode": code}),
        );
    }

    /// Take the focus from the field (the keyboard was put away).
    pub fn leave_field(&mut self) {
        self.editing = false;
        self.tell(
            "Runtime.evaluate",
            json!({"expression": "document.activeElement && document.activeElement.blur()"}),
        );
    }

    pub fn answer(&mut self, yes: bool, text: &str) {
        self.dialog = None;
        self.tell(
            "Page.handleJavaScriptDialog",
            json!({"accept": yes, "promptText": text}),
        );
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if self.size == (w, h) {
            return;
        }
        self.size = (w, h);
        if let Some(id) = self.window {
            self.tell(
                "Browser.setWindowBounds",
                json!({"windowId": id, "bounds": {"width": w, "height": h}}),
            );
            if self.editing {
                // The field that is typed into must not be under the keyboard.
                self.tell("Runtime.evaluate", json!({"expression":
                    "requestAnimationFrame(() => document.activeElement && document.activeElement.scrollIntoViewIfNeeded(true))"}));
            }
        }
    }

    // ---------------------------------------------------------------- said by the engine

    pub fn heard(&mut self, m: &Value) -> Changed {
        if let Some(id) = m["id"].as_u64() {
            let Some(want) = self.wants.remove(&id) else {
                return Changed::default();
            };
            return self.answered(want, m);
        }
        let (Some(method), p) = (m["method"].as_str(), &m["params"]) else {
            return Changed::default();
        };
        let bars = Changed {
            bars: true,
            ..Changed::default()
        };
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        match method {
            "Target.targetCreated" | "Target.targetInfoChanged" => {
                return self.target(&p["targetInfo"])
            }
            "Browser.downloadWillBegin" => {
                self.loading = false;
                self.download = Some(Download {
                    id: text(&p["guid"]),
                    name: text(&p["suggestedFilename"]),
                    ..Download::default()
                });
                return bars;
            }
            "Browser.downloadProgress" => return self.progress(p),
            _ => {}
        }
        if m["sessionId"].as_str() != self.session.as_deref() {
            return Changed::default();
        }
        match method {
            "Page.frameStartedLoading" | "Page.frameStoppedLoading"
                if self.is_main(&p["frameId"]) =>
            {
                let was =
                    std::mem::replace(&mut self.loading, method == "Page.frameStartedLoading");
                if was && !self.loading {
                    self.ask_place();
                    // Asked at the start of a page it may still be that of the one before.
                    self.ask(Want::History, "Page.getNavigationHistory", json!({}));
                }
                Changed {
                    bars: was != self.loading,
                    ..Changed::default()
                }
            }
            "Page.frameNavigated" if p["frame"]["parentId"].is_null() => {
                self.main_frame = Some(text(&p["frame"]["id"]));
                self.crashed = false;
                if p["frame"]["unreachableUrl"].is_null() {
                    self.error = None;
                    self.url =
                        text(&p["frame"]["url"]) + p["frame"]["urlFragment"].as_str().unwrap_or("");
                }
                self.place = None;
                let field = std::mem::take(&mut self.editing);
                self.ask(Want::History, "Page.getNavigationHistory", json!({}));
                Changed {
                    bars: true,
                    field,
                    dialog: false,
                }
            }
            "Page.navigatedWithinDocument" if self.is_main(&p["frameId"]) => {
                self.url = text(&p["url"]);
                self.ask(Want::History, "Page.getNavigationHistory", json!({}));
                bars
            }
            "Page.javascriptDialogOpening" => {
                self.dialog = Some(Dialog {
                    kind: text(&p["type"]),
                    text: text(&p["message"]),
                    default: text(&p["defaultPrompt"]),
                });
                if self
                    .dialog
                    .as_ref()
                    .is_some_and(|d| d.kind == "beforeunload")
                {
                    // "Leave this page?" Yes: that is what was tapped.
                    self.answer(true, "");
                    return Changed::default();
                }
                Changed {
                    dialog: true,
                    ..Changed::default()
                }
            }
            "Page.javascriptDialogClosed" if self.dialog.take().is_some() => Changed {
                dialog: true,
                ..Changed::default()
            },
            "Runtime.bindingCalled" if p["name"] == "erosField" => {
                let on = p["payload"] == "1";
                let field = std::mem::replace(&mut self.editing, on) != on;
                Changed {
                    field,
                    ..Changed::default()
                }
            }
            "Inspector.targetCrashed" => {
                self.crashed = true;
                self.loading = false;
                let field = std::mem::take(&mut self.editing);
                Changed {
                    bars: true,
                    field,
                    dialog: self.dialog.take().is_some(),
                }
            }
            _ => Changed::default(),
        }
    }

    fn is_main(&self, frame: &Value) -> bool {
        self.main_frame.is_none() || self.main_frame.as_deref() == frame.as_str()
    }

    fn answered(&mut self, want: Want, m: &Value) -> Changed {
        let r = &m["result"];
        let bars = Changed {
            bars: true,
            ..Changed::default()
        };
        if let Some(e) = m["error"]["message"].as_str() {
            eprintln!("chromium: {want:?}: {e}");
            if matches!(want, Want::Target | Want::Attach | Want::Navigate) {
                self.loading = false;
                self.error = Some(e.to_string());
                return bars;
            }
            return Changed::default();
        }
        match want {
            Want::Target => {
                let id = r["targetId"].as_str().unwrap_or_default().to_string();
                self.ask(
                    Want::Attach,
                    "Target.attachToTarget",
                    json!({"targetId": id, "flatten": true}),
                );
                self.ask(
                    Want::Window,
                    "Browser.getWindowForTarget",
                    json!({"targetId": id}),
                );
                self.target = Some(id);
            }
            Want::Attach => {
                self.session = r["sessionId"].as_str().map(str::to_string);
                self.set_up();
            }
            Want::Window => {
                self.window = r["windowId"].as_i64();
                let (w, h) = std::mem::take(&mut self.size);
                self.resize(w, h);
            }
            Want::Navigate => {
                if let Some(e) = r["errorText"].as_str() {
                    self.loading = false;
                    // A download ends the navigation it came from; that is not a mistake.
                    if e != "net::ERR_ABORTED" {
                        self.error = Some(e.to_string());
                    }
                    return bars;
                }
            }
            Want::History => {
                let could = (self.can_go(-1), self.can_go(1));
                let mut list = r["entries"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                let mut at = r["currentIndex"].as_u64().unwrap_or(0) as usize;
                // The empty page the engine starts with, unless the first one took its place.
                if let ([first, rest @ ..], 1..) = (list, at) {
                    if first["url"] == "about:blank" {
                        list = rest;
                        at -= 1;
                    }
                }
                self.at = at;
                self.history = list.iter().filter_map(|e| e["id"].as_i64()).collect();
                // Often the only place that says the title: a page has it after its target
                // was announced.
                let title = list.get(at).and_then(|e| e["title"].as_str()).unwrap_or("");
                let named = !title.is_empty() && title != self.title;
                if named {
                    self.title = title.to_string();
                }
                return Changed {
                    bars: named || could != (self.can_go(-1), self.can_go(1)),
                    ..Changed::default()
                };
            }
            Want::Place => {
                let n = |v: &Value| v.as_f64().unwrap_or(0.0);
                let view = &r["cssVisualViewport"];
                let place = Some((
                    n(&view["pageY"]),
                    n(&view["clientHeight"]),
                    n(&r["cssContentSize"]["height"]),
                ));
                let bars = place != self.place;
                self.place = place;
                return Changed {
                    bars,
                    ..Changed::default()
                };
            }
            Want::Nothing => {}
        }
        Changed::default()
    }

    fn set_up(&mut self) {
        self.tell("Page.enable", json!({}));
        self.tell("Inspector.enable", json!({}));
        self.tell("Runtime.enable", json!({}));
        self.tell(
            "Runtime.addBinding",
            json!({"name": "erosField", "executionContextName": WORLD}),
        );
        self.tell(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({"source": WATCH_FIELDS, "worldName": WORLD}),
        );
        let ua = self.user_agent.clone();
        self.tell("Emulation.setUserAgentOverride", ua);
        // What the engine calls "focused" though no window manager says so: carets, focus events.
        self.tell(
            "Emulation.setFocusEmulationEnabled",
            json!({"enabled": true}),
        );
        let downloads = self.downloads.clone();
        self.tell(
            "Browser.setDownloadBehavior",
            json!({"behavior": "allow", "downloadPath": downloads, "eventsEnabled": true}),
        );
        if let Some(url) = self.waiting.take() {
            self.ask(Want::Navigate, "Page.navigate", json!({"url": url}));
        }
    }

    /// There is one page. What wants to open in a new window opens in it instead.
    fn target(&mut self, t: &Value) -> Changed {
        let id = t["targetId"].as_str();
        if t["type"] != "page" || self.target.is_none() || id.is_none() {
            return Changed::default();
        }
        let url = t["url"].as_str().unwrap_or_default();
        if id == self.target.as_deref() {
            let title = t["title"].as_str().unwrap_or_default();
            // Before a page says its title, the engine gives its address.
            let title = if url.trim_end_matches('/').ends_with(title) {
                ""
            } else {
                title
            };
            let bars = self.title != title;
            self.title = title.to_string();
            return Changed {
                bars,
                ..Changed::default()
            };
        }
        if t["openerId"].as_str() != self.target.as_deref()
            || url.is_empty()
            || url == "about:blank"
        {
            return Changed::default();
        }
        let (id, url) = (id.unwrap_or_default().to_string(), url.to_string());
        self.tell("Target.closeTarget", json!({"targetId": id}));
        self.open(&url);
        Changed {
            bars: true,
            ..Changed::default()
        }
    }

    fn progress(&mut self, p: &Value) -> Changed {
        let folder = self.downloads.clone();
        let Some(d) = self
            .download
            .as_mut()
            .filter(|d| p["guid"] == d.id.as_str())
        else {
            return Changed::default();
        };
        let was = d.clone();
        match p["state"].as_str() {
            Some("completed") => {
                d.per_cent = Some(100);
                d.path = Some(
                    p["filePath"]
                        .as_str()
                        .map_or_else(|| format!("{folder}/{}", d.name), str::to_string),
                );
            }
            Some("canceled") => d.failed = true,
            _ => {
                let (got, all) = (
                    p["receivedBytes"].as_f64().unwrap_or(0.0),
                    p["totalBytes"].as_f64().unwrap_or(0.0),
                );
                // In steps: every number shown is an update of the panel.
                d.per_cent = (all > 0.0).then(|| ((got / all * 10.0) as u8).min(10) * 10);
            }
        }
        Changed {
            bars: *d != was,
            ..Changed::default()
        }
    }
}

/// The user agent, also for the engine's command line: what a page asks for before the
/// override below is there goes out with that one.
pub fn agent(version: &str) -> String {
    let major = version.split('.').next().unwrap_or("0");
    format!("Mozilla/5.0 (X11; Linux armv7l) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.0.0 Mobile Safari/537.36")
}

/// Chromium by its own name. The engine would call itself "HeadlessChrome", which many
/// sites turn away as a robot; somebody is reading here.
fn user_agent(version: &str) -> Value {
    let major = version.split('.').next().unwrap_or("0");
    let brands = |v: &str| json!([{"brand": "Chromium", "version": v}, {"brand": "Not=A?Brand", "version": "24"}]);
    json!({
        "userAgent": agent(version),
        "userAgentMetadata": {
            "brands": brands(major), "fullVersionList": brands(version), "platform": "Linux", "platformVersion": "",
            "architecture": "arm", "model": "", "mobile": true, "bitness": "32", "wow64": false
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(p: &mut Page) -> Vec<Value> {
        p.take_out()
            .iter()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect()
    }
    fn find<'a>(v: &'a [Value], method: &str) -> &'a Value {
        v.iter()
            .find(|m| m["method"] == method)
            .unwrap_or_else(|| panic!("no {method} in {v:#?}"))
    }
    fn event(method: &str, params: Value) -> Value {
        json!({"method": method, "params": params, "sessionId": "S"})
    }

    /// A page whose engine has started, with `url` open in it.
    fn ready(url: &str) -> Page {
        let mut p = Page::new((550, 693), "/books/Downloads", "159.0.8154.112");
        p.open(url);
        let out = sent(&mut p);
        assert!(
            out.iter().all(|m| m["method"] != "Page.navigate"),
            "nothing to navigate yet"
        );
        p.heard(
            &json!({"id": find(&out, "Target.createTarget")["id"], "result": {"targetId": "T"}}),
        );
        let out = sent(&mut p);
        p.heard(
            &json!({"id": find(&out, "Target.attachToTarget")["id"], "result": {"sessionId": "S"}}),
        );
        p.heard(&json!({"id": find(&out, "Browser.getWindowForTarget")["id"], "result": {"windowId": 7}}));
        let out = sent(&mut p);
        let nav = find(&out, "Page.navigate");
        assert_eq!(
            (&nav["params"]["url"], &nav["sessionId"]),
            (&json!(url), &json!("S"))
        );
        assert_eq!(
            find(&out, "Browser.setWindowBounds")["params"]["bounds"]["height"],
            693
        );
        assert!(
            find(&out, "Emulation.setUserAgentOverride")["params"]["userAgent"]
                .as_str()
                .unwrap()
                .contains("Chrome/159.0.0.0")
        );
        assert!(!format!("{out:?}").contains("Headless"));
        p.heard(&event(
            "Page.frameNavigated",
            json!({"frame": {"id": "F", "url": url}}),
        ));
        p
    }

    #[test]
    fn starts_and_opens_what_was_asked_for_meanwhile() {
        let mut p = ready("https://a.test/");
        assert!(p.loading);
        let c = p.heard(&event("Page.frameStoppedLoading", json!({"frameId": "F"})));
        assert!(c.bars && !p.loading);
        // A frame inside the page is not the page.
        p.heard(&event("Page.frameStartedLoading", json!({"frameId": "G"})));
        assert!(!p.loading);
        // Another session's news is not ours.
        p.heard(&json!({"method": "Page.frameStartedLoading", "params": {"frameId": "F"}, "sessionId": "X"}));
        assert!(!p.loading);
    }

    #[test]
    fn history_leaves_out_the_empty_first_page() {
        let mut p = ready("https://a.test/");
        let ask = |p: &mut Page| find(&sent(p), "Page.getNavigationHistory")["id"].clone();
        let id = ask(&mut p);
        p.heard(
            &json!({"id": id, "result": {"currentIndex": 1, "entries": [{"id": 1, "url": "about:blank"}, {"id": 2}]}}),
        );
        assert!(!p.can_go(-1) && !p.can_go(1));
        p.heard(&event(
            "Page.navigatedWithinDocument",
            json!({"frameId": "F", "url": "https://a.test/#b"}),
        ));
        let id = ask(&mut p);
        assert!(p.heard(&json!({"id": id, "result": {"currentIndex": 2, "entries": [{"id": 1, "url": "about:blank"}, {"id": 2}, {"id": 9}]}})).bars);
        assert!(p.can_go(-1) && !p.can_go(1));
        p.go(-1);
        assert_eq!(
            find(&sent(&mut p), "Page.navigateToHistoryEntry")["params"]["entryId"],
            2
        );
        // Or there is no empty one: the first page took its place.
        p.ask(Want::History, "Page.getNavigationHistory", json!({}));
        let id = ask(&mut p);
        p.heard(&json!({"id": id, "result": {"currentIndex": 1, "entries": [{"id": 2, "url": "https://a.test/"}, {"id": 9, "title": "Nine"}]}}));
        assert!(p.can_go(-1) && !p.can_go(1));
        assert_eq!(p.title, "Nine");
    }

    #[test]
    fn a_new_window_opens_in_the_page() {
        let mut p = ready("https://a.test/");
        sent(&mut p);
        let info = |url: &str| {
            json!({"method": "Target.targetInfoChanged", "params": {"targetInfo":
            {"targetId": "U", "type": "page", "url": url, "openerId": "T", "title": ""}}})
        };
        p.heard(&info(""));
        assert!(sent(&mut p).is_empty(), "not known yet where it goes");
        p.heard(&info("https://b.test/"));
        let out = sent(&mut p);
        assert_eq!(find(&out, "Target.closeTarget")["params"]["targetId"], "U");
        assert_eq!(
            find(&out, "Page.navigate")["params"]["url"],
            "https://b.test/"
        );
    }

    #[test]
    fn errors_crashes_and_downloads() {
        let mut p = ready("https://a.test/");
        sent(&mut p);
        p.open("https://gone.test/");
        let id = find(&sent(&mut p), "Page.navigate")["id"].clone();
        assert!(
            p.heard(&json!({"id": id, "result": {"errorText": "net::ERR_NAME_NOT_RESOLVED"}}))
                .bars
        );
        assert_eq!(p.error.as_deref(), Some("net::ERR_NAME_NOT_RESOLVED"));
        p.reload();
        assert_eq!(
            find(&sent(&mut p), "Page.navigate")["params"]["url"],
            "https://gone.test/"
        );

        p.heard(&event("Inspector.targetCrashed", json!({})));
        assert!(p.crashed && !p.loading);

        p.open("https://a.test/book.epub");
        let id = find(&sent(&mut p), "Page.navigate")["id"].clone();
        p.heard(&json!({"method": "Browser.downloadWillBegin", "params": {"guid": "g", "suggestedFilename": "book.epub"}}));
        p.heard(&json!({"id": id, "result": {"errorText": "net::ERR_ABORTED"}}));
        assert_eq!(p.error, None);
        let go = |p: &mut Page, state, got| {
            p.heard(&json!({"method": "Browser.downloadProgress", "params":
            {"guid": "g", "state": state, "receivedBytes": got, "totalBytes": 100}}))
        };
        assert!(go(&mut p, "inProgress", 42).bars);
        assert!(
            !go(&mut p, "inProgress", 44).bars,
            "not worth an update of the panel"
        );
        go(&mut p, "completed", 100);
        assert_eq!(
            p.download.unwrap().path.as_deref(),
            Some("/books/Downloads/book.epub")
        );
    }

    #[test]
    fn fields_and_dialogs() {
        let mut p = ready("https://a.test/");
        let field = |p: &mut Page, on| {
            p.heard(&event(
                "Runtime.bindingCalled",
                json!({"name": "erosField", "payload": on}),
            ))
        };
        assert!(field(&mut p, "1").field && p.editing);
        assert!(!field(&mut p, "1").field);
        // A new page has no field with the focus.
        assert!(
            p.heard(&event(
                "Page.frameNavigated",
                json!({"frame": {"id": "F", "url": "https://b.test/"}})
            ))
            .field
        );
        assert!(!p.editing);

        assert!(
            p.heard(&event(
                "Page.javascriptDialogOpening",
                json!({"type": "confirm", "message": "Sure?"})
            ))
            .dialog
        );
        sent(&mut p);
        p.answer(false, "");
        assert_eq!(
            find(&sent(&mut p), "Page.handleJavaScriptDialog")["params"]["accept"],
            false
        );
        p.heard(&event(
            "Page.javascriptDialogOpening",
            json!({"type": "beforeunload", "message": ""}),
        ));
        assert_eq!(p.dialog, None);
        assert_eq!(
            find(&sent(&mut p), "Page.handleJavaScriptDialog")["params"]["accept"],
            true
        );
    }
}
