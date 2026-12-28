//! `stepstream://` links: a button on a leaderboard song that opens that song
//! and level on the wheel (docs/SPEC.md "Links that open a song").
//!
//! Any web page can make such a link, so it says as little as possible: which
//! steps ([`stepcraft_chart::ChartHashes::steps`]) and, if the page knows, who
//! is signed in there. No path, address or setting comes from it, and it never
//! starts a song.
//!
//! * [`Link`]: the link itself.
//! * [`handover`]: passing it to a game that is already running.
//! * [`register`]: telling the system that such links are for this game.
//! * [`open`]: what the game does with one.

pub mod handover;
pub mod open;
pub mod register;

/// What comes before `://`.
pub const SCHEME: &str = "stepstream";
/// No link is longer.
const LONGEST: usize = 2048;
const LONGEST_NAME: usize = 64;
const LONGEST_TITLE: usize = 200;

/// `stepstream://song/<64 hex digits>?player=<name>&title=<song>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The steps hash, `s1:` and 64 hex digits.
    pub steps: String,
    /// The public name of whoever is signed in on the website: picks the
    /// profile connected to it.
    pub player: Option<String>,
    /// The song's title, never shown: easy levels of different songs can have
    /// the very same steps, and this says which of them is meant.
    pub title: Option<String>,
}

impl Link {
    /// Reads a link. `None` unless it has exactly this shape; parameters it
    /// doesn't know are left out, for links of later versions.
    pub fn parse(url: &str) -> Option<Link> {
        if url.len() > LONGEST {
            return None;
        }
        let (scheme, rest) = url.split_once("://")?;
        if !scheme.eq_ignore_ascii_case(SCHEME) {
            return None;
        }
        let rest = rest.split('#').next()?;
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let (kind, hash) = path.split_once('/')?;
        if !kind.eq_ignore_ascii_case("song") {
            return None;
        }
        // Some browsers end it with a slash.
        let hash = hash.strip_suffix('/').unwrap_or(hash);
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let value = |name: &str, longest: usize| {
            query
                .split('&')
                .find_map(|p| p.strip_prefix(name)?.strip_prefix('='))
                .and_then(decode)
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty() && n.chars().count() <= longest)
                .filter(|n| !n.chars().any(char::is_control))
        };
        Some(Link {
            steps: format!("s1:{}", hash.to_ascii_lowercase()),
            player: value("player", LONGEST_NAME),
            title: value("title", LONGEST_TITLE),
        })
    }

    /// The hash alone, as in a link.
    pub fn hash(&self) -> &str {
        self.steps.strip_prefix("s1:").unwrap_or(&self.steps)
    }

    /// The level's page on the website at `site`.
    pub fn page(&self, site: &str) -> String {
        let title = self
            .title
            .as_deref()
            .map(|t| format!("?title={}", encode(t)));
        format!(
            "https://{site}/song/{}{}",
            self.hash(),
            title.unwrap_or_default()
        )
    }

    /// The link, written out again.
    pub fn url(&self) -> String {
        let mut s = format!("{SCHEME}://song/{}", self.hash());
        let values = [("player", &self.player), ("title", &self.title)];
        let there = values.iter().filter_map(|(k, v)| Some((k, v.as_deref()?)));
        for (i, (k, v)) in there.enumerate() {
            s.push(if i == 0 { '?' } else { '&' });
            s.push_str(k);
            s.push('=');
            s.push_str(&encode(v));
        }
        s
    }
}

/// `v` as a query value.
fn encode(v: &str) -> String {
    let mut s = String::new();
    for b in v.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            s.push(char::from(b));
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

/// `%41` and `+` in a query value.
fn decode(s: &str) -> Option<String> {
    let mut out = Vec::with_capacity(s.len());
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'+' => b' ',
            b'%' => {
                let digit = |b: Option<u8>| char::from(b?).to_digit(16);
                let (hi, lo) = (digit(bytes.next())?, digit(bytes.next())?);
                (hi * 16 + lo) as u8
            }
            b => b,
        });
    }
    String::from_utf8(out).ok()
}

/// The command line of a click: nothing may come after the link. The system
/// puts the link last, so anything behind it came out of the link itself (a
/// quote in it that a browser let through).
pub fn check_args(args: &[std::ffi::OsString]) -> Result<(), &'static str> {
    let open = |a: &std::ffi::OsString| {
        let a = a.to_string_lossy();
        a == "--open" || a.starts_with("--open=")
    };
    match args.iter().position(open) {
        Some(i) if args[i] != "--open" || i + 2 != args.len() => {
            Err("--open takes one link and has to come last")
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn reads_a_link() {
        let l = Link::parse(&format!("stepstream://song/{HASH}")).unwrap();
        assert_eq!(l.steps, format!("s1:{HASH}"));
        assert_eq!(l.player, None);
        // As browsers may rewrite it.
        let upper = HASH.to_uppercase();
        let l = Link::parse(&format!(
            "STEPSTREAM://Song/{upper}/?x=1&player=Zo%C3%AB+B&title=A%26B#top"
        ));
        let l = l.unwrap();
        assert_eq!(l.hash(), HASH);
        assert_eq!(l.player.as_deref(), Some("Zo\u{eb} B"));
        assert_eq!(l.title.as_deref(), Some("A&B"));
        assert_eq!(
            l.page("example.org"),
            format!("https://example.org/song/{HASH}?title=A%26B")
        );
        assert_eq!(Link::parse(&l.url()), Some(l));
    }

    #[test]
    fn refuses_anything_else() {
        for bad in [
            String::new(),
            "stepstream://".into(),
            format!("https://song/{HASH}"),
            format!("stepstream:song/{HASH}"),
            format!("stepstream://play/{HASH}"),
            format!("stepstream://song/{}", &HASH[1..]),
            format!("stepstream://song/{HASH}0"),
            format!("stepstream://song/../{HASH}"),
            format!("stepstream://song/{HASH}/C:/x"),
            format!("stepstream://song/{HASH}\" --config-dir x"),
            format!("stepstream://song/{HASH}?player={}", "a".repeat(2000)),
        ] {
            assert_eq!(Link::parse(&bad), None, "{bad}");
        }
        // A name that makes no sense is left out; the song still opens.
        for name in ["", "%", "%zz", "%ff", "a%0Ab", &"a".repeat(65)] {
            let l = Link::parse(&format!("stepstream://song/{HASH}?player={name}"));
            assert_eq!(l.unwrap().player, None, "{name}");
        }
    }

    #[test]
    fn nothing_comes_after_the_link() {
        let ok = |args: &[&str]| {
            let args: Vec<_> = args.iter().map(std::ffi::OsString::from).collect();
            check_args(&args).is_ok()
        };
        assert!(ok(&["game"]));
        assert!(ok(&["game", "--windowed", "--open", "x"]));
        assert!(!ok(&["game", "--open"]));
        assert!(!ok(&["game", "--open", "x", "--config-dir", "y"]));
        assert!(!ok(&["game", "--open=x"]));
    }
}
