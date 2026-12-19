//! Persistent browser state: tabs, history, settings.

use crate::json::{self, J};
use crate::urlutil;
use std::fs;
use std::path::PathBuf;

pub const MAX_HISTORY: usize = 500;
pub const NEWTAB: &str = "file:///android_asset/newtab.html";

#[derive(Debug, Clone, PartialEq)]
pub struct Tab {
    pub id: u32,
    pub url: String,
    pub title: String,
    pub incognito: bool,
    pub can_back: bool,
    pub loading: bool,
}

impl Tab {
    pub fn new(id: u32, url: &str, incognito: bool) -> Tab {
        Tab {
            id,
            url: url.to_string(),
            title: String::new(),
            incognito,
            can_back: false,
            loading: false,
        }
    }
    pub fn display(&self) -> String {
        if self.title.is_empty() {
            urlutil::display_url(&self.url)
        } else {
            self.title.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    pub ts: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub theme: String,
    pub engine: String,
    pub homepage: String,
    pub desktop: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            theme: "aurora".to_string(),
            engine: "google".to_string(),
            homepage: NEWTAB.to_string(),
            desktop: false,
        }
    }
}

#[derive(Debug)]
pub struct State {
    pub tabs: Vec<Tab>,
    pub active: u32,
    pub next_id: u32,
    pub history: Vec<HistoryEntry>,
    pub settings: Settings,
    pub incognito_pref: bool,
    pub data_dir: PathBuf,
    /// Overlay mode of the chrome UI: 0 hidden, 1 bar, 2 fullscreen (session-only).
    pub chrome_mode: i32,
}

impl State {
    pub fn new(data_dir: PathBuf) -> State {
        State {
            tabs: Vec::new(),
            active: 0,
            next_id: 1,
            history: Vec::new(),
            settings: Settings::default(),
            incognito_pref: false,
            data_dir,
            chrome_mode: 1,
        }
    }

    fn settings_path(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }
    fn history_path(&self) -> PathBuf {
        self.data_dir.join("history.json")
    }
    fn tabs_path(&self) -> PathBuf {
        self.data_dir.join("tabs.json")
    }

    fn write_json(&self, path: &PathBuf, value: &J) {
        let tmp = path.with_extension("tmp");
        if fs::write(&tmp, json::dump(value)).is_ok() {
            let _ = fs::rename(&tmp, path);
        }
    }

    fn read_json(&self, path: &PathBuf) -> Option<J> {
        let text = fs::read_to_string(path).ok()?;
        json::parse(&text)
    }

    pub fn load(&mut self) {
        if let Some(v) = self.read_json(&self.settings_path()) {
            if let Some(t) = v.s("theme") {
                self.settings.theme = t.to_string();
            }
            if let Some(e) = v.s("engine") {
                self.settings.engine = e.to_string();
            }
            if let Some(h) = v.s("homepage") {
                self.settings.homepage = h.to_string();
            }
            self.settings.desktop = v.is_truthy("desktop");
        }
        if let Some(v) = self.read_json(&self.history_path()) {
            if let Some(J::Arr(items)) = v.get("items").cloned() {
                for it in items.iter().take(MAX_HISTORY) {
                    if let Some(u) = it.s("url") {
                        self.history.push(HistoryEntry {
                            url: u.to_string(),
                            title: it.s("title").unwrap_or("").to_string(),
                            ts: it.f("ts").unwrap_or(0.0) as u64,
                        });
                    }
                }
            }
        }
        if let Some(v) = self.read_json(&self.tabs_path()) {
            if let Some(J::Arr(items)) = v.get("items").cloned() {
                let mut max_id = 0u32;
                for it in items.iter() {
                    if let Some(u) = it.s("url") {
                        let id = it.i("id").unwrap_or(0) as u32;
                        if id == 0 {
                            continue;
                        }
                        max_id = max_id.max(id);
                        self.tabs.push(Tab {
                            id,
                            url: u.to_string(),
                            title: it.s("title").unwrap_or("").to_string(),
                            incognito: it.is_truthy("incognito"),
                            can_back: false,
                            loading: false,
                        });
                    }
                }
                self.next_id = max_id + 1;
                self.active = self.tabs.first().map(|t| t.id).unwrap_or(0);
                if let Some(a) = v.i("active") {
                    let a = a as u32;
                    if self.tabs.iter().any(|t| t.id == a) {
                        self.active = a;
                    }
                }
            }
        }
    }

    pub fn save_settings(&self) {
        let v = json::obj(vec![
            ("theme", json::quote(&self.settings.theme)),
            ("engine", json::quote(&self.settings.engine)),
            ("homepage", json::quote(&self.settings.homepage)),
            ("desktop", if self.settings.desktop { "true".into() } else { "false".into() }),
        ]);
        let _ = v;
        let val = J::Obj(vec![
            ("theme".into(), J::Str(self.settings.theme.clone())),
            ("engine".into(), J::Str(self.settings.engine.clone())),
            ("homepage".into(), J::Str(self.settings.homepage.clone())),
            ("desktop".into(), J::Bool(self.settings.desktop)),
        ]);
        self.write_json(&self.settings_path(), &val);
    }

    pub fn save_history(&self) {
        let items: Vec<J> = self
            .history
            .iter()
            .map(|h| {
                J::Obj(vec![
                    ("url".into(), J::Str(h.url.clone())),
                    ("title".into(), J::Str(h.title.clone())),
                    ("ts".into(), J::Num(h.ts as f64)),
                ])
            })
            .collect();
        let val = J::Obj(vec![("items".into(), J::Arr(items))]);
        self.write_json(&self.history_path(), &val);
    }

    pub fn save_tabs(&self) {
        let items: Vec<J> = self
            .tabs
            .iter()
            .map(|t| {
                J::Obj(vec![
                    ("id".into(), J::Num(t.id as f64)),
                    ("url".into(), J::Str(t.url.clone())),
                    ("title".into(), J::Str(t.title.clone())),
                    ("incognito".into(), J::Bool(t.incognito)),
                ])
            })
            .collect();
        let val = J::Obj(vec![
            ("items".into(), J::Arr(items)),
            ("active".into(), J::Num(self.active as f64)),
        ]);
        self.write_json(&self.tabs_path(), &val);
    }

    pub fn save_all(&self) {
        self.save_settings();
        self.save_history();
        self.save_tabs();
    }

    pub fn tab(&self, id: u32) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }
    pub fn tab_mut(&mut self, id: u32) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id == id)
    }
    pub fn active_tab(&self) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == self.active)
    }

    /// Push a visited page onto the history (skip incognito, non-web, duplicates).
    pub fn visit(&mut self, url: &str, title: &str, incognito: bool, ts: u64) {
        if incognito || !urlutil::is_web_url(url) {
            return;
        }
        if self
            .history
            .first()
            .map(|h| h.url == url)
            .unwrap_or(false)
        {
            // refresh title of the latest entry instead of duplicating
            if !title.is_empty() {
                self.history[0].title = title.to_string();
                self.history[0].ts = ts;
            }
            return;
        }
        self.history.insert(
            0,
            HistoryEntry {
                url: url.to_string(),
                title: if title.is_empty() { urlutil::display_url(url) } else { title.to_string() },
                ts,
            },
        );
        if self.history.len() > MAX_HISTORY {
            self.history.truncate(MAX_HISTORY);
        }
    }

    /// Return an existing tab id that already shows this URL, if any.
    pub fn find_tab_by_url(&self, url: &str) -> Option<u32> {
        self.tabs.iter().find(|t| t.url == url).map(|t| t.id)
    }

    pub fn close_tab(&mut self, id: u32) {
        if let Some(pos) = self.tabs.iter().position(|t| t.id == id) {
            self.tabs.remove(pos);
            if self.active == id {
                self.active = self
                    .tabs
                    .get(pos.min(self.tabs.len().saturating_sub(1)))
                    .map(|t| t.id)
                    .or_else(|| self.tabs.last().map(|t| t.id))
                    .unwrap_or(0);
            }
        }
    }

    pub fn suggestions(&self, prefix: &str, limit: usize) -> Vec<(String, String)> {
        let p = prefix.trim().to_lowercase();
        let mut out: Vec<(String, String)> = Vec::new();
        if p.is_empty() {
            return out;
        }
        for h in &self.history {
            let title_l = h.title.to_lowercase();
            let url_l = h.url.to_lowercase();
            let hit = title_l.contains(&p) || url_l.contains(&p);
            if hit && !out.iter().any(|(_, u)| *u == h.url) {
                out.push((h.title.clone(), h.url.clone()));
                if out.len() >= limit {
                    break;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tmp_state() -> State {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "aurora-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::create_dir_all(&dir);
        State::new(dir)
    }

    #[test]
    fn visit_and_dedupe() {
        let mut s = tmp_state();
        s.visit("https://a.com", "A", false, 1);
        s.visit("https://a.com", "A2", false, 2);
        s.visit("https://b.com", "B", false, 3);
        assert_eq!(s.history.len(), 2);
        assert_eq!(s.history[0].url, "https://b.com");
        assert_eq!(s.history[0].title, "B");
        assert_eq!(s.history[1].title, "A2");
    }

    #[test]
    fn visit_incognito_skipped() {
        let mut s = tmp_state();
        s.visit("https://secret.com", "S", true, 1);
        s.visit("file:///android_asset/newtab.html", "N", false, 1);
        assert!(s.history.is_empty());
    }

    #[test]
    fn history_cap() {
        let mut s = tmp_state();
        for i in 0..MAX_HISTORY + 50 {
            s.visit(&format!("https://x{}.com", i), "", false, i as u64);
        }
        assert_eq!(s.history.len(), MAX_HISTORY);
    }

    #[test]
    fn persistence_roundtrip() {
        let mut s = tmp_state();
        s.settings.theme = "cyber".into();
        s.settings.engine = "bing".into();
        s.settings.desktop = true;
        s.visit("https://a.com", "A", false, 42);
        let id = s.next_id;
        s.tabs.push(Tab::new(id, NEWTAB, false));
        s.active = id;
        s.next_id += 1;
        s.save_all();

        let mut s2 = State::new(s.data_dir.clone());
        s2.load();
        assert_eq!(s2.settings.theme, "cyber");
        assert_eq!(s2.settings.engine, "bing");
        assert!(s2.settings.desktop);
        assert_eq!(s2.history.len(), 1);
        assert_eq!(s2.history[0].url, "https://a.com");
        assert_eq!(s2.tabs.len(), 1);
        assert_eq!(s2.active, id);
        assert_eq!(s2.next_id, id + 1);
        let _ = fs::remove_dir_all(&s.data_dir);
    }

    #[test]
    fn close_tab_adjusts_active() {
        let mut s = tmp_state();
        s.tabs.push(Tab::new(1, "https://a", false));
        s.tabs.push(Tab::new(2, "https://b", false));
        s.tabs.push(Tab::new(3, "https://c", false));
        s.active = 2;
        s.close_tab(2);
        assert_eq!(s.tabs.len(), 2);
        assert_ne!(s.active, 2);
        assert!(s.tab(s.active).is_some());
        s.close_tab(s.active);
        s.close_tab(s.tabs[0].id);
        assert!(s.tabs.is_empty());
        assert_eq!(s.active, 0);
    }

    #[test]
    fn suggestions_filter() {
        let mut s = tmp_state();
        s.visit("https://rust-lang.org", "Rust", false, 1);
        s.visit("https://python.org", "Python", false, 2);
        s.visit("https://rustacean.net", "Crab", false, 3);
        let got = s.suggestions("rus", 10);
        assert_eq!(got.len(), 2);
        assert!(got.iter().any(|(t, _)| t == "Rust"));
        assert!(got.iter().any(|(_, u)| u.contains("rustacean")));
        assert!(s.suggestions("", 5).is_empty());
    }

    #[test]
    fn now_works() {
        let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        assert!(t > 1_600_000_000);
    }
}
