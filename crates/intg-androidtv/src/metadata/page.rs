//! The Google Play page of an app: the address the driver asks, and the reading of the answer
//! (design D4 and D5 of the change app-metadata). Pure: the body is passed in as it arrives.
//!
//! The page is not an interface. The driver reads its structured data, the first
//! `<script type="application/ld+json">` element whose JSON is a schema.org
//! `SoftwareApplication`, and takes its `name` and `image`. Whatever else the page holds is not
//! read. A page without such an element is [`Reason::NotUnderstood`]: Google may change the page
//! without notice (D-AM-1).
//!
//! :copyright: (c) 2026 by Unfolded Circle ApS.
//! :license: MPL-2.0, see LICENSE for more details.

use std::fmt;

use serde_json::Value;

use super::policy::Found;

/// The Google Play store, without a path.
pub const STORE: &str = "https://play.google.com";

/// The start of every icon address the driver accepts: Google's image server.
pub const IMAGE_SERVER: &str = "https://play-lh.googleusercontent.com/";

/// The most bytes of a page that are read.
pub const MAX_BODY: usize = 4 * 1024 * 1024;

/// The most bytes of the structured data of a page.
pub const MAX_ELEMENT: usize = 64 * 1024;

/// The most characters of a name; a longer one is cut.
pub const MAX_NAME: usize = 100;

/// The longest icon address that is accepted.
const MAX_ICON: usize = 2048;

/// What the store said about an app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The page names the app; with its icon if the page has one on Google's image server.
    Found(Found),
    /// The store does not know the app: 404 or 410.
    NotInStore,
    /// The lookup failed.
    Failed(Reason),
}

/// Why a lookup failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// No connection, a failed TLS handshake, a redirect away from the store.
    Network,
    /// The page did not arrive within the time of a lookup.
    Timeout,
    /// The store answered with this status.
    Status(u16),
    /// The page is larger than [`MAX_BODY`].
    TooLarge,
    /// The page has no structured data of an app with a name, or it is larger than
    /// [`MAX_ELEMENT`].
    NotUnderstood,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network => f.write_str("the store cannot be reached"),
            Self::Timeout => f.write_str("the store did not answer in time"),
            Self::Status(code) => write!(f, "the store answered {code}"),
            Self::TooLarge => f.write_str("the page is too large"),
            Self::NotUnderstood => f.write_str("the page was not understood"),
        }
    }
}

/// The address of the page of `package` in the store at `base` (such as [`STORE`]): in English
/// and from the US store, as the Python driver asked. The package is escaped, though only
/// package names are ever looked up.
#[must_use]
pub fn url(base: &str, package: &str) -> String {
    let base = base.trim_end_matches('/');
    format!(
        "{base}/store/apps/details?id={}&hl=en&gl=US",
        escape(package)
    )
}

/// `text` with every byte but letters, digits, `-`, `.`, `_` and `~` percent-encoded.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            escaped.push(char::from(byte));
        } else {
            escaped.push_str(&format!("%{byte:02X}"));
        }
    }
    escaped
}

/// What an answer's status means before its body is read: `None` for a success, whose body is
/// the page.
#[must_use]
pub fn status(code: u16) -> Option<Outcome> {
    match code {
        200..=299 => None,
        404 | 410 => Some(Outcome::NotInStore),
        code => Some(Outcome::Failed(Reason::Status(code))),
    }
}

/// Where the reader is in the page.
#[derive(Debug, Clone, Copy)]
enum At {
    /// Looking for the next `<script` from this byte.
    Outside { from: usize },
    /// Inside a script element whose content starts at `content`, looking for its end from
    /// `from`; `data` for structured data.
    Inside {
        content: usize,
        from: usize,
        data: bool,
    },
}

/// Reads a page as it arrives: [`push`](Self::push) each piece of the body, and stop as soon as
/// it returns an outcome; [`finish`](Self::finish) at the end of the body.
#[derive(Debug)]
pub struct Reader {
    icons: String,
    body: Vec<u8>,
    at: At,
}

impl Reader {
    /// A reader that accepts icons whose address starts with `icons` (such as [`IMAGE_SERVER`]).
    #[must_use]
    pub fn new(icons: impl Into<String>) -> Self {
        Self {
            icons: icons.into(),
            body: Vec::new(),
            at: At::Outside { from: 0 },
        }
    }

    /// Adds the next piece of the body; the outcome once the page decided it.
    pub fn push(&mut self, piece: &[u8]) -> Option<Outcome> {
        if self.body.len() + piece.len() > MAX_BODY {
            return Some(Outcome::Failed(Reason::TooLarge));
        }
        self.body.extend_from_slice(piece);
        loop {
            match self.at {
                At::Outside { from } => {
                    let Some(start) = find(&self.body, b"<script", from) else {
                        self.at = At::Outside {
                            from: resume(self.body.len(), b"<script", from),
                        };
                        return None;
                    };
                    let Some(end) = find(&self.body, b">", start) else {
                        self.at = At::Outside { from: start };
                        return None;
                    };
                    let tag = &self.body[start..end];
                    let data = find(tag, b"application/ld+json", 0).is_some();
                    self.at = At::Inside {
                        content: end + 1,
                        from: end + 1,
                        data,
                    };
                }
                At::Inside {
                    content,
                    from,
                    data,
                } => {
                    let Some(end) = find(&self.body, b"</script", from) else {
                        if data && self.body.len() - content > MAX_ELEMENT {
                            return Some(Outcome::Failed(Reason::NotUnderstood));
                        }
                        self.at = At::Inside {
                            content,
                            from: resume(self.body.len(), b"</script", from),
                            data,
                        };
                        return None;
                    };
                    if data {
                        if end - content > MAX_ELEMENT {
                            return Some(Outcome::Failed(Reason::NotUnderstood));
                        }
                        if let Some(outcome) = self.application(&self.body[content..end]) {
                            return Some(outcome);
                        }
                    }
                    self.at = At::Outside { from: end };
                }
            }
        }
    }

    /// The outcome at the end of the body: the page had no structured data of an app.
    #[must_use]
    pub fn finish(self) -> Outcome {
        Outcome::Failed(Reason::NotUnderstood)
    }

    /// The outcome of one element of structured data; `None` if it is not that of an app.
    fn application(&self, json: &[u8]) -> Option<Outcome> {
        let value: Value = serde_json::from_slice(json).ok()?;
        let application = match &value["@type"] {
            Value::String(kind) => kind == "SoftwareApplication",
            Value::Array(kinds) => kinds.iter().any(|kind| kind == "SoftwareApplication"),
            _ => false,
        };
        if !application {
            return None;
        }
        let Some(name) = value["name"].as_str().and_then(name) else {
            return Some(Outcome::Failed(Reason::NotUnderstood));
        };
        let icon = value["image"]
            .as_str()
            .filter(|icon| self.accepts(icon))
            .map(str::to_owned);
        Some(Outcome::Found(Found { name, icon }))
    }

    /// Whether `icon` is an address on the image server, without anything that is not a
    /// printable character.
    fn accepts(&self, icon: &str) -> bool {
        icon.len() > self.icons.len()
            && icon.len() <= MAX_ICON
            && icon.starts_with(&self.icons)
            && icon
                .bytes()
                .all(|byte| byte.is_ascii_graphic() && byte != b'\\')
    }
}

/// Reads a whole page; for tests and for a body that is already there.
#[must_use]
pub fn read(icons: &str, body: &[u8]) -> Outcome {
    let mut reader = Reader::new(icons);
    match reader.push(body) {
        Some(outcome) => outcome,
        None => reader.finish(),
    }
}

/// The name of an app as the page gives it: without control characters, trimmed, at most
/// [`MAX_NAME`] characters; `None` if nothing is left.
fn name(text: &str) -> Option<String> {
    let cleaned: String = text.chars().filter(|c| !c.is_control()).collect();
    let cut: String = cleaned.trim().chars().take(MAX_NAME).collect();
    let name = cut.trim_end();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The first position of `needle` in `haystack` from `from`, without regard to the case of
/// ASCII letters.
fn find(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from >= haystack.len() {
        return None;
    }
    haystack[from..]
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle))
        .map(|position| from + position)
}

/// Where to look for `needle` again once more bytes arrived: just before the end, so that a
/// needle cut between two pieces is found.
fn resume(len: usize, needle: &[u8], from: usize) -> usize {
    len.saturating_sub(needle.len() - 1).max(from)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const ICON: &str = "https://play-lh.googleusercontent.com/AbCdEf_123";

    /// A page with the structure read on 2026-12-17: scripts before and after the structured
    /// data, which comes late in the page.
    fn page(elements: &[&str]) -> String {
        let mut page = String::from(
            "<!doctype html><html><head><script nonce=\"x\">var a = '<b>';</script>\
             <meta property=\"og:title\" content=\"Netflix - Apps on Google Play\">",
        );
        page.push_str(&"<div>filler</div>".repeat(200));
        for element in elements {
            page.push_str("<script type=\"application/ld+json\" nonce=\"n\">");
            page.push_str(element);
            page.push_str("</script>");
        }
        page.push_str("<script>AF_initDataCallback({key: 'ds:5'});</script></head></html>");
        page
    }

    fn app(name: &str, image: &str) -> String {
        serde_json::json!({
            "@context": "https://schema.org",
            "@type": "SoftwareApplication",
            "name": name,
            "url": "https://play.google.com/store/apps/details?id=com.netflix.ninja",
            "image": image,
            "operatingSystem": "ANDROID",
        })
        .to_string()
    }

    fn found(name: &str, icon: Option<&str>) -> Outcome {
        Outcome::Found(Found {
            name: name.to_owned(),
            icon: icon.map(str::to_owned),
        })
    }

    fn read_page(page: &str) -> Outcome {
        read(IMAGE_SERVER, page.as_bytes())
    }

    #[test]
    fn the_address_asks_in_english_from_the_us_store() {
        assert_eq!(
            url(STORE, "com.netflix.ninja"),
            "https://play.google.com/store/apps/details?id=com.netflix.ninja&hl=en&gl=US"
        );
        assert_eq!(
            url("http://127.0.0.1:8080/", "a.b"),
            "http://127.0.0.1:8080/store/apps/details?id=a.b&hl=en&gl=US"
        );
        assert_eq!(
            url(STORE, "com.x?y&z=1/ä"),
            "https://play.google.com/store/apps/details?id=com.x%3Fy%26z%3D1%2F%C3%A4&hl=en&gl=US"
        );
    }

    #[test]
    fn the_status_decides_before_the_body() {
        assert_eq!(status(200), None);
        assert_eq!(status(404), Some(Outcome::NotInStore));
        assert_eq!(status(410), Some(Outcome::NotInStore));
        assert_eq!(status(500), Some(Outcome::Failed(Reason::Status(500))));
        assert_eq!(status(429), Some(Outcome::Failed(Reason::Status(429))));
        assert_eq!(status(302), Some(Outcome::Failed(Reason::Status(302))));
    }

    #[test]
    fn a_page_with_the_application_gives_its_name_and_icon() {
        assert_eq!(
            read_page(&page(&[&app("Netflix", ICON)])),
            found("Netflix", Some(ICON))
        );
    }

    #[test]
    fn escaped_characters_of_the_name_are_decoded() {
        let element = r#"{"@type": "SoftwareApplication", "name": "Spotify: Music \u0026 Podcasts", "image": "https://play-lh.googleusercontent.com/x"}"#;
        assert_eq!(
            read_page(&page(&[element])),
            found(
                "Spotify: Music & Podcasts",
                Some("https://play-lh.googleusercontent.com/x")
            )
        );
    }

    #[test]
    fn the_first_element_of_an_application_counts() {
        let other = r#"{"@type": "Organization", "name": "Google"}"#;
        let second = app("YouTube for Android TV", ICON);
        let third = app("Other", ICON);
        assert_eq!(
            read_page(&page(&[other, &second, &third])),
            found("YouTube for Android TV", Some(ICON))
        );
        let listed = r#"{"@type": ["Thing", "SoftwareApplication"], "name": "Listed"}"#;
        assert_eq!(read_page(&page(&[listed])), found("Listed", None));
    }

    #[test]
    fn a_page_without_the_application_is_not_understood() {
        let not_understood = Outcome::Failed(Reason::NotUnderstood);
        let other = r#"{"@type": "Organization", "name": "Google"}"#;
        assert_eq!(read_page(&page(&[other])), not_understood);
        assert_eq!(read_page(&page(&[])), not_understood);
        assert_eq!(
            read_page(&page(&["{\"@type\": \"Software"])),
            not_understood
        );
        assert_eq!(read_page(""), not_understood);
        // An element that is not JSON is passed over.
        assert_eq!(
            read_page(&page(&["not json", &app("Netflix", ICON)])),
            found("Netflix", Some(ICON))
        );
    }

    #[test]
    fn the_name_is_cleaned_and_cut_and_an_empty_one_is_not_understood() {
        assert_eq!(
            read_page(&page(&[&app("", ICON)])),
            Outcome::Failed(Reason::NotUnderstood)
        );
        assert_eq!(
            read_page(&page(&[&app(" \u{7} \n", ICON)])),
            Outcome::Failed(Reason::NotUnderstood)
        );
        let no_name = r#"{"@type": "SoftwareApplication", "image": "https://play-lh.googleusercontent.com/x"}"#;
        assert_eq!(
            read_page(&page(&[no_name])),
            Outcome::Failed(Reason::NotUnderstood)
        );
        assert_eq!(
            read_page(&page(&[&app("  Net\u{0}flix\t ", ICON)])),
            found("Netflix", Some(ICON))
        );
        let long = "é".repeat(300);
        let Outcome::Found(Found { name, .. }) = read_page(&page(&[&app(&long, ICON)])) else {
            panic!("found");
        };
        assert_eq!(name, "é".repeat(100));
    }

    #[test]
    fn only_icons_on_googles_image_server_are_taken() {
        for icon in [
            "https://example.com/icon.png",
            "http://play-lh.googleusercontent.com/x",
            "https://user@play-lh.googleusercontent.com/x",
            "https://play-lh.googleusercontent.com.example.com/x",
            "https://play-lh.googleusercontent.com:8443/x",
            "https://play-lh.googleusercontent.com/",
            "https://play-lh.googleusercontent.com/a b",
            "data:image/png;base64,AAAA",
        ] {
            assert_eq!(
                read_page(&page(&[&app("Netflix", icon)])),
                found("Netflix", None),
                "{icon}"
            );
        }
    }

    #[test]
    fn the_icon_address_is_handed_on_unchanged() {
        let sized = "https://play-lh.googleusercontent.com/AbC=s0-br30";
        assert_eq!(
            read_page(&page(&[&app("Netflix", sized)])),
            found("Netflix", Some(sized))
        );
    }

    #[test]
    fn a_body_cut_in_the_element_is_not_understood() {
        let whole = page(&[&app("Netflix", ICON)]);
        let cut = &whole[..whole.find("Netflix\"").expect("the name") + 3];
        assert_eq!(read_page(cut), Outcome::Failed(Reason::NotUnderstood));
    }

    #[test]
    fn a_body_over_four_mib_is_too_large() {
        let mut reader = Reader::new(IMAGE_SERVER);
        let piece = vec![b'x'; 1024 * 1024];
        for _ in 0..4 {
            assert_eq!(reader.push(&piece), None);
        }
        assert_eq!(reader.push(b"x"), Some(Outcome::Failed(Reason::TooLarge)));
    }

    #[test]
    fn an_element_over_64_kib_is_not_understood() {
        let huge = app(&"n".repeat(70 * 1024), ICON);
        assert_eq!(
            read_page(&page(&[&huge])),
            Outcome::Failed(Reason::NotUnderstood)
        );
        // Also while it arrives, before its end.
        let mut reader = Reader::new(IMAGE_SERVER);
        assert_eq!(
            reader.push(b"<script type=\"application/ld+json\">{\"name\": \""),
            None
        );
        assert_eq!(
            reader.push(&vec![b'n'; MAX_ELEMENT + 1]),
            Some(Outcome::Failed(Reason::NotUnderstood))
        );
    }

    #[test]
    fn the_reader_stops_at_the_element_whatever_the_pieces() {
        let whole = page(&[&app("Netflix", ICON)]);
        let element_end = whole.find("</script><script>AF").expect("the end") + "</script>".len();
        for size in [1, 2, 7, 9, 100, 4096] {
            let mut reader = Reader::new(IMAGE_SERVER);
            let mut outcome = None;
            let mut read = 0;
            for piece in whole.as_bytes().chunks(size) {
                read += piece.len();
                outcome = reader.push(piece);
                if outcome.is_some() {
                    break;
                }
            }
            assert_eq!(outcome, Some(found("Netflix", Some(ICON))), "{size}");
            assert!(read <= element_end + size, "{size}: read {read}");
        }
    }

    proptest! {
        #[test]
        fn the_reader_never_panics(body in proptest::collection::vec(any::<u8>(), 0..2048)) {
            let _ = read(IMAGE_SERVER, &body);
        }

        #[test]
        fn names_and_icons_stay_within_their_bounds(name in ".{0,300}", image in ".{0,200}", pieces in 1usize..64) {
            let element = serde_json::json!({
                "@type": "SoftwareApplication",
                "name": name,
                "image": image,
            })
            .to_string();
            let whole = page(&[&element]);
            let mut reader = Reader::new(IMAGE_SERVER);
            let mut outcome = None;
            for piece in whole.as_bytes().chunks(pieces) {
                outcome = reader.push(piece);
                if outcome.is_some() {
                    break;
                }
            }
            let outcome = outcome.unwrap_or_else(|| reader.finish());
            if let Outcome::Found(found) = outcome {
                prop_assert!(found.name.chars().count() <= MAX_NAME);
                prop_assert!(!found.name.is_empty());
                if let Some(icon) = found.icon {
                    prop_assert!(icon.starts_with(IMAGE_SERVER));
                }
            }
        }

        #[test]
        fn icons_of_other_addresses_are_never_taken(image in "[a-z]{1,8}://[a-z.@:-]{1,40}/[a-z]{0,10}") {
            let element = app("Netflix", &image);
            if let Outcome::Found(found) = read_page(&page(&[&element])) {
                prop_assert!(found.icon.is_none() || image.starts_with(IMAGE_SERVER));
            }
        }
    }
}
