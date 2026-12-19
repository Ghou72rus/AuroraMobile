//! URL normalisation, search-engine dispatch and display helpers.

pub const ENGINES: [(&str, &str); 4] = [
    ("google", "https://www.google.com/search?q="),
    ("duckduckgo", "https://duckduckgo.com/?q="),
    ("bing", "https://www.bing.com/search?q="),
    ("startpage", "https://www.startpage.com/sp/search?query="),
];

pub fn engine_prefix(name: &str) -> &'static str {
    for (k, v) in ENGINES.iter() {
        if *k == name {
            return v;
        }
    }
    ENGINES[0].1
}

pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for &b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

/// A reasonable slice of the public suffix list — enough to tell domains from searches.
const COMMON_TLDS: &[&str] = &[
    "com", "org", "net", "io", "dev", "app", "co", "ru", "ua", "de", "fr", "uk", "us", "info", "me",
    "tv", "cc", "sh", "ai", "to", "so", "fm", "gg", "xyz", "online", "site", "tech", "store", "blog",
    "cloud", "shop", "news", "live", "wiki", "docs", "edu", "gov", "mil", "int", "biz", "name", "mobi",
    "asia", "cn", "jp", "kr", "in", "br", "it", "es", "pt", "nl", "se", "no", "fi", "dk", "pl", "cz",
    "tr", "il", "ir", "sa", "ae", "mx", "ca", "au", "nz", "za", "ar", "cl", "by", "kz", "ge", "am",
    "ro", "hu", "gr", "bg", "hr", "sk", "si", "ee", "lv", "lt", "is", "lu", "mc", "li", "fo", "gl",
    "ly", "eg", "ng", "ke", "gh", "tz", "ug", "pk", "bd", "vn", "th", "ph", "id", "my", "sg", "hk",
    "tw", "mc", "ai", "gg", "io", "sh", "url", "link", "page", "web", "wiki", "wtf", "fun", "icu",
    "rs", "su", "tk", "ml", "ga", "cf", "pw", "ws", "nu", "im", "bm", "ky", "tc", "ms", "cv", "sn",
    "ml", "cd", "ug", "zm", "zw", "mw", "bw", "na", "sz", "ls", "mz", "ao", "ci", "cm", "sn",
];

fn is_ip(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 3 && p.chars().all(|c| c.is_ascii_digit()) && p.parse::<u16>().is_ok())
}

fn is_ipv6(host: &str) -> bool {
    host.contains(':') && host.chars().all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.')
}

/// Parse an explicit scheme (`http:`, `mailto:`, `intent:` …). Returns None for `host:port`.
fn scheme_of_input(q: &str) -> Option<&str> {
    let idx = q.find(':')?;
    if idx == 0 || idx > 16 {
        return None;
    }
    // `localhost:8080`, `example.com:443` — colon followed by digits is a port, not a scheme
    let after = &q[idx + 1..];
    if after.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let scheme = &q[..idx];
    let mut chars = scheme.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if chars.all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.') {
        Some(scheme)
    } else {
        None
    }
}

fn looks_like_host(q: &str) -> bool {
    if q.contains(' ') || q.is_empty() {
        return false;
    }
    // split off path/query/fragment
    let authority_end = q.find(['/', '?', '#']).unwrap_or(q.len());
    let authority = &q[..authority_end];
    if authority.is_empty() {
        return false;
    }
    // strip port
    let host = match authority.rfind(':') {
        Some(i) if authority[i + 1..].chars().all(|c| c.is_ascii_digit()) && i + 1 < authority.len() => {
            &authority[..i]
        }
        _ => authority,
    };
    if host.is_empty() {
        return false;
    }
    if host == "localhost" || host.starts_with("localhost.") {
        return true;
    }
    if is_ip(host) || is_ipv6(host) {
        return true;
    }
    // registered name: at least two labels, last label a plausible TLD
    match host.rfind('.') {
        Some(dot) => {
            let tld = &host[dot + 1..];
            let rest = &host[..dot];
            !rest.is_empty()
                && !tld.is_empty()
                && tld.len() >= 2
                && tld.len() <= 24
                && tld.chars().all(|c| c.is_ascii_alphanumeric())
                && (COMMON_TLDS.iter().any(|t| t.eq_ignore_ascii_case(tld)) || rest.contains('.'))
        }
        None => false,
    }
}

/// Turn raw address-bar input into a URL (or a search URL).
pub fn query_to_url(raw: &str, engine: &str) -> String {
    let q = raw.trim();
    if q.is_empty() {
        return String::new();
    }
    if scheme_of_input(q).is_some() {
        return q.to_string();
    }
    if looks_like_host(q) {
        return format!("https://{}", q);
    }
    format!("{}{}", engine_prefix(engine), percent_encode(q))
}

/// Should this input be treated as a URL rather than a search?
pub fn is_url_like(raw: &str) -> bool {
    let q = raw.trim();
    scheme_of_input(q).is_some() || looks_like_host(q)
}

pub fn display_url(url: &str) -> String {
    let mut s = url.to_string();
    if let Some(rest) = s.strip_prefix("https://") {
        s = rest.to_string();
    } else if let Some(rest) = s.strip_prefix("http://") {
        s = rest.to_string();
    }
    if let Some(rest) = s.strip_prefix("www.") {
        s = rest.to_string();
    }
    if s.ends_with('/') {
        s.pop();
    }
    if s.chars().count() > 64 {
        let truncated: String = s.chars().take(64).collect();
        s = truncated;
        s.push('…');
    }
    s
}

pub fn host_of(url: &str) -> String {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let host = match authority.rfind(':') {
        Some(i) if !authority[i + 1..].is_empty() && authority[i + 1..].chars().all(|c| c.is_ascii_digit()) => {
            &authority[..i]
        }
        _ => authority,
    };
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

pub fn scheme_of(url: &str) -> &str {
    match url.find(':') {
        Some(i) if i <= 16 => &url[..i],
        _ => "",
    }
}

pub fn is_web_url(url: &str) -> bool {
    matches!(scheme_of(url), "http" | "https")
}

pub fn is_newtab(url: &str) -> bool {
    url.starts_with("file:///android_asset/newtab")
}

pub fn is_app_asset(url: &str) -> bool {
    url.starts_with("file:///android_asset/")
}

/// First letter for the top-site avatar tile.
pub fn initials(url: &str) -> String {
    let h = host_of(url);
    let c = h.chars().next().unwrap_or('?');
    c.to_ascii_uppercase().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_search() {
        let u = query_to_url("rust lang", "google");
        assert_eq!(u, "https://www.google.com/search?q=rust+lang");
    }

    #[test]
    fn ddg_search() {
        let u = query_to_url("hello world", "duckduckgo");
        assert_eq!(u, "https://duckduckgo.com/?q=hello+world");
    }

    #[test]
    fn domain_becomes_url() {
        assert_eq!(query_to_url("example.com", "google"), "https://example.com");
        assert_eq!(query_to_url("example.com/page?a=1", "google"), "https://example.com/page?a=1");
        assert_eq!(query_to_url("sub.site.co.uk/x", "google"), "https://sub.site.co.uk/x");
        assert_eq!(query_to_url("localhost:8080", "google"), "https://localhost:8080");
        assert_eq!(query_to_url("192.168.1.1/admin", "google"), "https://192.168.1.1/admin");
        assert_eq!(query_to_url("rust-lang.org", "google"), "https://rust-lang.org");
        assert_eq!(query_to_url("docs.rs/serde", "google"), "https://docs.rs/serde");
    }

    #[test]
    fn explicit_scheme_kept() {
        assert_eq!(query_to_url("http://a.io", "google"), "http://a.io");
        assert_eq!(query_to_url("mailto:x@y.z", "google"), "mailto:x@y.z");
        assert_eq!(query_to_url("market://details?id=x", "google"), "market://details?id=x");
        assert_eq!(query_to_url("file:///android_asset/newtab.html", "google"), "file:///android_asset/newtab.html");
    }

    #[test]
    fn search_not_url() {
        assert!(!is_url_like("what is rust"));
        assert!(!is_url_like("rust lang"));
        assert!(!is_url_like("e.g."));
        // `rs` is a real ccTLD, so — like Chrome — we navigate rather than search
        assert!(is_url_like("main.rs"));
        assert!(is_url_like("rust-lang.org"));
        assert!(is_url_like("https://x.dev"));
        assert!(is_url_like("sub.domain.io/path"));
    }

    #[test]
    fn display() {
        assert_eq!(display_url("https://www.example.com/"), "example.com");
        assert_eq!(host_of("https://www.Example.com/a/b"), "Example.com");
        assert_eq!(host_of("https://example.com:8443/x"), "example.com");
    }

    #[test]
    fn empty_query() {
        assert_eq!(query_to_url("   ", "google"), "");
    }

    #[test]
    fn query_with_cyrillic() {
        let u = query_to_url("привет", "google");
        assert!(u.ends_with("%D0%BF%D1%80%D0%B8%D0%B2%D0%B5%D1%82"), "got {}", u);
    }
}
