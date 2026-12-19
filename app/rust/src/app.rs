//! Browser logic: routes messages into actions, keeps state consistent.

use crate::json;
use crate::model::{State, NEWTAB};
use crate::urlutil;

/// What the platform layer (Java/JNI) should do. Executed after the state lock is released.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// Create a webview for a tab that already exists in state (restore). arg "id|url"
    CreateTab(u32, String),
    /// Create a brand-new tab; platform returns the id. arg "0|url"
    NewTab(String, bool),
    Open(u32, String),
    Back(u32),
    Forward(u32),
    Reload(u32),
    Stop(u32),
    Select(u32),
    Close(u32),
    /// Chrome overlay mode: 0 hidden, 1 bar, 2 fullscreen. arg "0|1|2"
    Chrome(i32),
    /// JS into the chrome UI. arg "0|js"
    EvalChrome(String),
    /// JS into the active content webview (only safe for our newtab page).
    #[allow(dead_code)]
    EvalContent(String),
    /// Fire an Android intent for non-web schemes.
    Intent(String),
    Toast(String),
    /// Apply desktop/mobile user agent everywhere.
    Ua(bool),
    /// Incognito cookie policy.
    Cookies(bool),
    ClearData,
    Finish,
    /// Ask the platform for tab screenshots, then feed them to `AURORA.thumb`.
    PushThumbs,
    /// Recolour the system status bar to match the active theme.
    StatusBar(String),
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// JSON describing the whole UI state for `AURORA.setState`.
pub fn render_state(state: &State) -> String {
    let tabs: Vec<String> = state
        .tabs
        .iter()
        .map(|t| {
            json::obj(vec![
                ("id", json::quote(&t.id.to_string())),
                ("title", json::quote(&t.display())),
                ("url", json::quote(&urlutil::display_url(&t.url))),
                ("inc", if t.incognito { "true".into() } else { "false".into() }),
                ("loading", if t.loading { "true".into() } else { "false".into() }),
            ])
        })
        .collect();
    let active = state.active_tab();
    let host = active.map(|t| urlutil::host_of(&t.url)).unwrap_or_default();
    let secure = active
        .map(|t| t.url.starts_with("https://"))
        .unwrap_or(false);
    let newtab = active.map(|t| urlutil::is_newtab(&t.url)).unwrap_or(true);
    let can_back = active.map(|t| t.can_back).unwrap_or(false);
    let loading = active.map(|t| t.loading).unwrap_or(false);
    json::obj(vec![
        ("active", state.active.to_string()),
        ("theme", json::quote(&state.settings.theme)),
        ("engine", json::quote(&state.settings.engine)),
        ("homepage", json::quote(&state.settings.homepage)),
        ("desktop", bool_lit(state.settings.desktop)),
        ("incognitoPref", bool_lit(state.incognito_pref)),
        ("host", json::quote(&host)),
        ("secure", bool_lit(secure)),
        ("newtab", bool_lit(newtab)),
        ("canBack", bool_lit(can_back)),
        ("loading", bool_lit(loading)),
        ("tabs", format!("[{}]", tabs.join(","))),
    ])
}

fn bool_lit(b: bool) -> String {
    if b {
        "true".into()
    } else {
        "false".into()
    }
}

pub fn render_history(state: &State, limit: usize) -> String {
    let items: Vec<String> = state
        .history
        .iter()
        .take(limit)
        .map(|h| {
            json::obj(vec![
                ("u", json::quote(&h.url)),
                ("t", json::quote(&h.title)),
                ("ts", h.ts.to_string()),
            ])
        })
        .collect();
    json::obj(vec![
        ("c", json::quote("history")),
        ("items", format!("[{}]", items.join(","))),
    ])
}

/// Actions for the very first frame.
pub fn init_actions(state: &mut State) -> Vec<Act> {
    let mut acts = Vec::new();
    if state.tabs.is_empty() {
        acts.push(Act::NewTab(NEWTAB.to_string(), state.incognito_pref));
    } else {
        for t in state.tabs.clone() {
            acts.push(Act::CreateTab(t.id, t.url.clone()));
        }
        if state.tabs.iter().any(|t| t.id == state.active) {
            acts.push(Act::Select(state.active));
        } else {
            state.active = state.tabs[0].id;
            acts.push(Act::Select(state.active));
        }
    }
    acts.push(Act::Chrome(1));
    acts.push(Act::StatusBar(status_color(&state.settings.theme).to_string()));
    if state.settings.desktop {
        acts.push(Act::Ua(true));
    }
    if state.incognito_pref {
        acts.push(Act::Cookies(false));
    }
    acts
}

/// Main router for UI commands (from the chrome page) and page events (from Java).
pub fn handle(state: &mut State, msg: &str, now: u64) -> Vec<Act> {
    let v = match json::parse(msg) {
        Some(v) => v,
        None => return Vec::new(),
    };

    // ---- events pushed by the Java layer ----
    if let Some(t) = v.s("t") {
        return match t {
            "page" => handle_page(state, &v, now),
            "ext" => {
                let url = v.s("u").unwrap_or("");
                if !url.is_empty() {
                    vec![Act::Intent(url.to_string())]
                } else {
                    vec![]
                }
            }
            _ => vec![],
        };
    }

    // ---- commands from the chrome UI ----
    let cmd = match v.s("c") {
        Some(c) => c,
        None => return Vec::new(),
    };

    match cmd {
        "ready" => {
            let mut acts = vec![
                Act::EvalChrome(format!("AURORA.setState({})", render_state(state))),
                Act::EvalChrome(format!("AURORA.setHistory({})", render_history(state, 200))),
            ];
            acts.extend(thumb_actions(state));
            acts
        }
        "overlay" => {
            if v.is_truthy("on") {
                state.chrome_mode = 2;
                vec![Act::Chrome(2)]
            } else if state.chrome_mode == 2 {
                state.chrome_mode = 1;
                vec![Act::Chrome(1)]
            } else {
                vec![]
            }
        }
        "navigate" => {
            let q = v.s("q").unwrap_or("");
            let url = urlutil::query_to_url(q, &state.settings.engine);
            if url.is_empty() {
                return vec![];
            }
            let mut acts = match state.active_tab() {
                Some(_) => vec![Act::Open(state.active, url)],
                None => vec![Act::NewTab(url, state.incognito_pref)],
            };
            acts.extend(exit_overlay(state));
            acts
        }
        "home" => {
            let mut acts = match state.active_tab() {
                Some(_) => vec![Act::Open(state.active, state.settings.homepage.clone())],
                None => vec![Act::NewTab(state.settings.homepage.clone(), state.incognito_pref)],
            };
            acts.extend(exit_overlay(state));
            acts
        }
        "newtab" => {
            let inc = v.is_truthy("inc") || state.incognito_pref;
            vec![Act::NewTab(NEWTAB.to_string(), inc)]
        }
        "closetab" => {
            let id = v.i("id").unwrap_or(0) as u32;
            if state.tab(id).is_none() {
                return vec![];
            }
            let was_active = state.active == id;
            let mut acts = vec![Act::Close(id)];
            state.close_tab(id);
            if state.tabs.is_empty() {
                acts.push(Act::NewTab(NEWTAB.to_string(), state.incognito_pref));
            } else if was_active {
                if state.tab(state.active).is_none() {
                    state.active = state.tabs[0].id;
                }
                acts.push(Act::Select(state.active));
            }
            acts.push(Act::EvalChrome(format!("AURORA.setState({})", render_state(state))));
            acts
        }
        "select" => {
            let id = v.i("id").unwrap_or(0) as u32;
            if state.tab(id).is_none() || state.active == id {
                return vec![];
            }
            state.active = id;
            let mut acts = vec![Act::Select(id)];
            acts.extend(exit_overlay(state));
            acts.push(Act::EvalChrome(format!("AURORA.setState({})", render_state(state))));
            acts
        }
        "switcher" => {
            state.chrome_mode = 2;
            let mut acts = vec![Act::Chrome(2)];
            acts.extend(thumb_actions(state));
            acts
        }
        "closeSwitcher" => {
            state.chrome_mode = 1;
            vec![Act::Chrome(1)]
        }
        "chrome" => set_chrome_mode(state, v.i("m").unwrap_or(1) as i32),
        "panel" => {
            // panels live inside the chrome UI; just hand over data when asked
            match v.s("name") {
                Some("history") => {
                    vec![Act::EvalChrome(format!(
                        "AURORA.setHistory({})",
                        render_history(state, 200)
                    ))]
                }
                _ => vec![],
            }
        }
        "back" => single_active(state, |id| Act::Back(id)),
        "forward" => single_active(state, |id| Act::Forward(id)),
        "reload" => single_active(state, |id| Act::Reload(id)),
        "stop" => single_active(state, |id| Act::Stop(id)),
        "theme" => {
            let name = v.s("name").unwrap_or("aurora").to_string();
            state.settings.theme = name;
            state.save_settings();
            vec![
                Act::StatusBar(status_color(&state.settings.theme).to_string()),
                Act::EvalChrome(format!("AURORA.setState({})", render_state(state))),
            ]
        }
        "engine" => {
            let name = v.s("name").unwrap_or("google").to_string();
            state.settings.engine = name;
            state.save_settings();
            vec![]
        }
        "homepage" => {
            let url = v.s("url").unwrap_or("").to_string();
            state.settings.homepage = if url.is_empty() {
                NEWTAB.to_string()
            } else {
                urlutil::query_to_url(&url, &state.settings.engine)
            };
            state.save_settings();
            vec![]
        }
        "incognitoPref" => {
            state.incognito_pref = v.is_truthy("on");
            vec![
                Act::Cookies(!state.incognito_pref),
                Act::EvalChrome(format!("AURORA.setState({})", render_state(state))),
            ]
        }
        "desktop" => {
            state.settings.desktop = v.is_truthy("on");
            state.save_settings();
            vec![
                Act::Ua(state.settings.desktop),
                Act::EvalChrome(format!("AURORA.setState({})", render_state(state))),
            ]
        }
        "clearhistory" => {
            state.history.clear();
            state.save_history();
            vec![Act::EvalChrome(format!(
                "AURORA.setHistory({})",
                render_history(state, 200)
            ))]
        }
        "clearcookies" => vec![Act::ClearData, Act::Toast("Browsing data cleared".into())],
        "openhist" => {
            let url = v.s("u").unwrap_or("").to_string();
            if url.is_empty() {
                return vec![];
            }
            let mut acts = match state.active_tab() {
                Some(_) => vec![Act::Open(state.active, url)],
                None => vec![Act::NewTab(url, state.incognito_pref)],
            };
            acts.extend(exit_overlay(state));
            acts
        }
        "toast" => vec![Act::Toast(v.s("m").unwrap_or("").to_string())],
        "quit" => vec![Act::Finish],
        _ => vec![],
    }
}

fn single_active(state: &State, f: impl Fn(u32) -> Act) -> Vec<Act> {
    match state.active_tab() {
        Some(_) => vec![f(state.active)],
        None => vec![],
    }
}

/// System status bar colour per theme (must stay readable with light icons).
pub fn status_color(theme: &str) -> &'static str {
    match theme {
        "light" => "#E8ECF6",
        "oled" => "#000000",
        "sunset" => "#1C0F1A",
        "forest" => "#071410",
        "cyber" => "#08060F",
        "incognito" => "#14101F",
        _ => "#0B1020",
    }
}

/// Close any fullscreen overlay (omnibox focus, sheet, panels, switcher).
fn exit_overlay(state: &mut State) -> Vec<Act> {
    if state.chrome_mode == 2 {
        state.chrome_mode = 1;
        vec![Act::Chrome(1), Act::EvalChrome("AURORA.leftPanel()".into())]
    } else {
        vec![]
    }
}

fn thumb_actions(_state: &State) -> Vec<Act> {
    // Screenshots are pulled synchronously by the executor right after this.
    vec![Act::PushThumbs]
}

fn handle_page(state: &mut State, v: &json::J, now: u64) -> Vec<Act> {
    let id = v.i("tab").unwrap_or(0) as u32;
    let event = v.s("e").unwrap_or("");
    let tab_exists = state.tab(id).is_some();
    if !tab_exists {
        return vec![];
    }

    match event {
        "started" => {
            let url = v.s("u").unwrap_or("").to_string();
            if let Some(t) = state.tab_mut(id) {
                t.url = url;
                t.title.clear();
                t.loading = true;
                t.can_back = false;
            }
            let mut acts = vec![];
            if id == state.active {
                acts.push(Act::EvalChrome(format!("AURORA.setState({})", render_state(state))));
            }
            acts
        }
        "finished" => {
            let url = v.s("u").unwrap_or("").to_string();
            let title = v.s("v").unwrap_or("").to_string();
            let mut incognito = false;
            if let Some(t) = state.tab_mut(id) {
                t.url = url.clone();
                if !title.is_empty() {
                    t.title = title.clone();
                }
                t.loading = false;
                t.can_back = v.is_truthy("can");
                incognito = t.incognito;
            }
            // history
            if !incognito && urlutil::is_web_url(&url) {
                let title_for_hist = if title.is_empty() {
                    urlutil::display_url(&url)
                } else {
                    title.clone()
                };
                state.visit(&url, &title_for_hist, incognito, now);
                state.save_history();
            }
            state.save_tabs();
            let mut acts = vec![];
            if id == state.active {
                acts.push(Act::EvalChrome(format!("AURORA.setState({})", render_state(state))));
            }
            acts
        }
        "title" => {
            let title = v.s("v").unwrap_or("").to_string();
            let is_newtab = {
                let t = state.tab(id).unwrap();
                urlutil::is_newtab(&t.url)
            };
            if let Some(t) = state.tab_mut(id) {
                if !is_newtab {
                    t.title = title;
                }
            }
            state.save_tabs();
            let mut acts = vec![];
            if id == state.active {
                acts.push(Act::EvalChrome(format!("AURORA.setState({})", render_state(state))));
            }
            acts
        }
        "progress" => {
            let p = v.f("p").unwrap_or(0.0);
            if let Some(t) = state.tab_mut(id) {
                t.loading = p < 100.0;
            }
            if id == state.active {
                vec![Act::EvalChrome(format!("AURORA.progress({})", p / 100.0))]
            } else {
                vec![]
            }
        }
        "backstate" => {
            let can = v.is_truthy("can");
            if let Some(t) = state.tab_mut(id) {
                t.can_back = can;
            }
            if id == state.active {
                vec![Act::EvalChrome(format!("AURORA.setState({})", render_state(state)))]
            } else {
                vec![]
            }
        }
        _ => vec![],
    }
}

/// Hardware back button. Returns (actions, handled?).
pub fn back(state: &mut State) -> (Vec<Act>, bool) {
    // 1. fullscreen chrome panel -> back to bar
    // handled by chrome mode which lives in Java; we approximate via a query action:
    // Java tells us the mode through `chromeMode` on state? Keep mode in state.
    if state.chrome_mode == 2 {
        state.chrome_mode = 1;
        return (
            vec![Act::Chrome(1), Act::EvalChrome("AURORA.leftPanel()".into())],
            true,
        );
    }
    // 2. content can go back -> navigate back
    if let Some(t) = state.active_tab() {
        if t.can_back && !urlutil::is_newtab(&t.url) {
            return (vec![Act::Back(t.id)], true);
        }
        // 3. toolbar hidden -> show it
        if state.chrome_mode == 0 {
            state.chrome_mode = 1;
            return (vec![Act::Chrome(1)], true);
        }
        // 4. extra tabs -> close the current one
        if state.tabs.len() > 1 {
            let id = t.id;
            let mut acts = vec![Act::Close(id)];
            state.close_tab(id);
            if state.tab(state.active).is_none() && !state.tabs.is_empty() {
                state.active = state.tabs[0].id;
                acts.push(Act::Select(state.active));
            }
            acts.push(Act::EvalChrome(format!("AURORA.setState({})", render_state(state))));
            return (acts, true);
        }
    }
    (vec![], false)
}

/// Track chrome overlay mode changes initiated from the UI.
pub fn set_chrome_mode(state: &mut State, mode: i32) -> Vec<Act> {
    state.chrome_mode = mode;
    if mode == 2 {
        let mut acts = vec![Act::Chrome(2)];
        acts.extend(thumb_actions(state));
        acts
    } else {
        vec![Act::Chrome(mode)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{State, Tab};
    use std::fs;

    fn st() -> State {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "aurora-app-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::create_dir_all(&dir);
        State::new(dir)
    }

    #[test]
    fn ready_sends_state_and_history() {
        let mut s = st();
        let acts = handle(&mut s, r#"{"c":"ready"}"#, 1);
        assert!(acts.iter().any(|a| matches!(a, Act::EvalChrome(j) if j.contains("AURORA.setState"))));
        assert!(acts.iter().any(|a| matches!(a, Act::PushThumbs)));
        let _ = fs::remove_dir_all(&s.data_dir);
    }

    #[test]
    fn navigate_opens_active_tab() {
        let mut s = st();
        s.tabs.push(Tab::new(3, NEWTAB, false));
        s.active = 3;
        let acts = handle(&mut s, r#"{"c":"navigate","q":"example.com"}"#, 1);
        assert_eq!(acts, vec![Act::Open(3, "https://example.com".into())]);
        let _ = fs::remove_dir_all(&s.data_dir);
    }

    #[test]
    fn navigate_searches_when_not_url() {
        let mut s = st();
        s.tabs.push(Tab::new(3, NEWTAB, false));
        s.active = 3;
        s.settings.engine = "duckduckgo".into();
        let acts = handle(&mut s, r#"{"c":"navigate","q":"hello world"}"#, 1);
        assert_eq!(acts, vec![Act::Open(3, "https://duckduckgo.com/?q=hello+world".into())]);
        let _ = fs::remove_dir_all(&s.data_dir);
    }

    #[test]
    fn newtab_command_creates_tab() {
        let mut s = st();
        s.tabs.push(Tab::new(1, NEWTAB, false));
        s.active = 1;
        let acts = handle(&mut s, r#"{"c":"newtab"}"#, 1);
        assert_eq!(acts, vec![Act::NewTab(NEWTAB.to_string(), false)]);
        let _ = fs::remove_dir_all(&s.data_dir);
    }

    #[test]
    fn close_last_tab_creates_fresh() {
        let mut s = st();
        s.tabs.push(Tab::new(1, NEWTAB, false));
        s.active = 1;
        let acts = handle(&mut s, r#"{"c":"closetab","id":1}"#, 1);
        assert_eq!(acts.len(), 3);
        assert!(matches!(acts[0], Act::Close(1)));
        assert!(matches!(acts[1], Act::NewTab(_, _)));
        assert!(s.tabs.is_empty());
        let _ = fs::remove_dir_all(&s.data_dir);
    }

    #[test]
    fn close_middle_tab_keeps_rest() {
        let mut s = st();
        s.tabs.push(Tab::new(1, "a", false));
        s.tabs.push(Tab::new(2, "b", false));
        s.tabs.push(Tab::new(3, "c", false));
        s.active = 2;
        let acts = handle(&mut s, r#"{"c":"closetab","id":2}"#, 1);
        assert_eq!(acts.len(), 3);
        assert!(matches!(acts[0], Act::Close(2)));
        assert!(matches!(acts[1], Act::Select(_)));
        assert!(matches!(acts[2], Act::EvalChrome(_)));
        assert_eq!(s.tabs.len(), 2);
        assert_ne!(s.active, 2);
        let _ = fs::remove_dir_all(&s.data_dir);
    }

    #[test]
    fn page_finished_records_history() {
        let mut s = st();
        s.tabs.push(Tab::new(1, "https://x.dev", false));
        s.active = 1;
        let msg = r#"{"t":"page","e":"finished","tab":1,"u":"https://x.dev/page","v":"Hello","can":true}"#;
        let acts = handle(&mut s, msg, 99);
        assert_eq!(s.history.len(), 1);
        assert_eq!(s.history[0].title, "Hello");
        assert_eq!(s.history[0].ts, 99);
        assert!(s.tab(1).unwrap().can_back);
        assert!(!s.tab(1).unwrap().loading);
        assert!(acts.iter().any(|a| matches!(a, Act::EvalChrome(_))));
        let _ = fs::remove_dir_all(&s.data_dir);
    }

    #[test]
    fn incognito_tab_not_in_history() {
        let mut s = st();
        s.tabs.push(Tab::new(1, "https://x.dev", true));
        s.active = 1;
        let msg = r#"{"t":"page","e":"finished","tab":1,"u":"https://x.dev/","v":"S","can":false}"#;
        handle(&mut s, msg, 5);
        assert!(s.history.is_empty());
        let _ = fs::remove_dir_all(&s.data_dir);
    }

    #[test]
    fn back_closes_extra_tabs() {
        let mut s = st();
        s.tabs.push(Tab::new(1, NEWTAB, false));
        s.tabs.push(Tab::new(2, NEWTAB, false));
        s.active = 2;
        s.chrome_mode = 1;
        let (acts, handled) = back(&mut s);
        assert!(handled);
        assert!(matches!(acts[0], Act::Close(2)));
        let _ = fs::remove_dir_all(&s.data_dir);
    }

    #[test]
    fn back_on_last_tab_exits() {
        let mut s = st();
        s.tabs.push(Tab::new(1, NEWTAB, false));
        s.active = 1;
        s.chrome_mode = 1;
        let (_, handled) = back(&mut s);
        assert!(!handled);
        let _ = fs::remove_dir_all(&s.data_dir);
    }

    #[test]
    fn back_goes_webview_first() {
        let mut s = st();
        s.tabs.push(Tab::new(1, "https://a.dev", false));
        s.active = 1;
        s.tab_mut(1).unwrap().can_back = true;
        s.chrome_mode = 1;
        let (acts, handled) = back(&mut s);
        assert!(handled);
        assert_eq!(acts, vec![Act::Back(1)]);
        let _ = fs::remove_dir_all(&s.data_dir);
    }

    #[test]
    fn settings_commands_persist() {
        let mut s = st();
        handle(&mut s, r#"{"c":"theme","name":"oled"}"#, 1);
        handle(&mut s, r#"{"c":"engine","name":"bing"}"#, 1);
        handle(&mut s, r#"{"c":"desktop","on":true}"#, 1);
        assert_eq!(s.settings.theme, "oled");
        assert_eq!(s.settings.engine, "bing");
        assert!(s.settings.desktop);
        let mut s2 = State::new(s.data_dir.clone());
        s2.load();
        assert_eq!(s2.settings.theme, "oled");
        assert_eq!(s2.settings.engine, "bing");
        assert!(s2.settings.desktop);
        let _ = fs::remove_dir_all(&s.data_dir);
    }

    #[test]
    fn ext_scheme_fires_intent() {
        let mut s = st();
        let acts = handle(&mut s, r#"{"t":"ext","u":"mailto:a@b.c"}"#, 1);
        assert_eq!(acts, vec![Act::Intent("mailto:a@b.c".into())]);
        let _ = fs::remove_dir_all(&s.data_dir);
    }

    #[test]
    fn progress_updates_loading_flag() {
        let mut s = st();
        s.tabs.push(Tab::new(1, "https://a.dev", false));
        s.active = 1;
        let acts = handle(&mut s, r#"{"t":"page","e":"progress","tab":1,"p":42}"#, 1);
        assert!(s.tab(1).unwrap().loading);
        assert!(acts.iter().any(|a| matches!(a, Act::EvalChrome(j) if j.contains("AURORA.progress(0.42"))));
        let acts = handle(&mut s, r#"{"t":"page","e":"progress","tab":1,"p":100}"#, 1);
        assert!(!s.tab(1).unwrap().loading);
        assert!(acts.iter().any(|a| matches!(a, Act::EvalChrome(j) if j.contains("AURORA.progress(1)"))));
        let _ = fs::remove_dir_all(&s.data_dir);
    }

    #[test]
    fn garbage_messages_ignored() {
        let mut s = st();
        assert!(handle(&mut s, "not json at all", 1).is_empty());
        assert!(handle(&mut s, r#"{"x":1}"#, 1).is_empty());
        assert!(handle(&mut s, r#"{"t":"unknown"}"#, 1).is_empty());
        let _ = fs::remove_dir_all(&s.data_dir);
    }
}
