//! Redirect policy for the http(s) image fetch: where one hop
//! may go, decided purely so the caps are testable without a
//! server. `super::fetch` dials; this module only judges.

/// Redirect hops one http(s) image fetch follows before the box
/// stays empty (CDN chains are short; a loop is not a picture).
pub(super) const MAX_REDIRECTS: usize = 5;
/// A `Location` longer than this is refused, not resolved.
const MAX_LOCATION: usize = 8 * 1024;

/// Where one redirect hop may go, or `None` to stop and leave the
/// box empty. The policy, whole:
///
/// - only 301/302/303/307/308 with a `Location`, and at most
///   [`MAX_REDIRECTS`] hops (`followed` counts the hops already
///   taken, so a loop stops instead of spinning);
/// - http(s) targets only — a `file:`/`data:`/other-scheme
///   `Location` is refused, never handed to another reader;
/// - https never downgrades to http (the picture was asked for
///   over TLS; a hop must not silently drop that), while http
///   may upgrade;
/// - no userinfo in the target authority: nothing
///   credential-shaped rides to a new origin;
/// - relative `Location`s resolve against the current URL
///   (scheme-relative, absolute-path, relative-path with
///   dot-segment removal, query-only), and the fragment is
///   dropped, as fragments are never sent.
pub(super) fn redirect_target(
    current: &str,
    status: u16,
    location: Option<&str>,
    followed: usize,
) -> Option<String> {
    if followed >= MAX_REDIRECTS || !matches!(status, 301 | 302 | 303 | 307 | 308) {
        return None;
    }
    let location = location?.trim();
    if location.is_empty()
        || location.len() > MAX_LOCATION
        || location
            .bytes()
            .any(|b| b <= b' ' || b == 0x7f || b == b'\\')
    {
        return None;
    }
    // A fragment names a place inside a document, not a fetch.
    let location = location.split('#').next().unwrap_or_default();
    if location.is_empty() {
        return None;
    }
    let (scheme, authority, path, _) = split_url(current)?;
    let (target_scheme, target_authority, target_path, target_query) =
        if let Some((named, rest)) = split_scheme(location) {
            // An absolute URI: http(s) with an authority, or stop.
            let named = named.to_ascii_lowercase();
            if named != "http" && named != "https" {
                return None;
            }
            let rest = rest.strip_prefix("//")?;
            let (authority, path, query) = split_authority(rest);
            (named, authority.to_owned(), path.to_owned(), query)
        } else if let Some(rest) = location.strip_prefix("//") {
            let (authority, path, query) = split_authority(rest);
            (
                scheme.to_owned(),
                authority.to_owned(),
                path.to_owned(),
                query,
            )
        } else if location.starts_with('/') {
            let (path, query) = split_query(location);
            (
                scheme.to_owned(),
                authority.to_owned(),
                remove_dot_segments(path),
                query,
            )
        } else if let Some(query) = location.strip_prefix('?') {
            (
                scheme.to_owned(),
                authority.to_owned(),
                path.to_owned(),
                Some(query.to_owned()),
            )
        } else {
            let (relative, query) = split_query(location);
            let base = match path.rfind('/') {
                Some(cut) => &path[..=cut],
                None => "/",
            };
            (
                scheme.to_owned(),
                authority.to_owned(),
                remove_dot_segments(&format!("{base}{relative}")),
                query,
            )
        };
    if scheme == "https" && target_scheme == "http" {
        return None;
    }
    valid_authority(&target_authority)?;
    let mut target = format!("{target_scheme}://{target_authority}{target_path}");
    if let Some(query) = target_query {
        target.push('?');
        target.push_str(&query);
    }
    Some(target)
}

/// An absolute http(s) URL as (scheme, authority, path, query);
/// the path may be empty. Anything else is not a fetch URL here.
fn split_url(url: &str) -> Option<(&str, &str, &str, Option<String>)> {
    let (scheme, rest) = url.split_once("://")?;
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let (authority, path, query) = split_authority(rest);
    Some((scheme, authority, path, query))
}

/// `authority/path?query` (no scheme, no fragment) split apart.
fn split_authority(rest: &str) -> (&str, &str, Option<String>) {
    let cut = rest.find(['/', '?']).unwrap_or(rest.len());
    let (path, query) = split_query(&rest[cut..]);
    (&rest[..cut], path, query)
}

fn split_query(text: &str) -> (&str, Option<String>) {
    match text.split_once('?') {
        Some((path, query)) => (path, Some(query.to_owned())),
        None => (text, None),
    }
}

/// The scheme of an absolute URI and what follows its colon, when
/// `location` carries one: a colon before any `/` or `?`, behind
/// scheme characters. A colon later (a port in a relative path's
/// first segment is still a scheme by RFC 3986, and refused as
/// one unless it is http(s)) does not count.
fn split_scheme(location: &str) -> Option<(&str, &str)> {
    let colon = location.find(':')?;
    let scheme = &location[..colon];
    let mut chars = scheme.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return None;
    }
    Some((scheme, &location[colon + 1..]))
}

/// An authority the fetch may dial: a host, an optional numeric
/// port, and no userinfo.
fn valid_authority(authority: &str) -> Option<()> {
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let port = if let Some(rest) = authority.strip_prefix('[') {
        // An IPv6 literal: `[host]` or `[host]:port`.
        let (host, after) = rest.split_once(']')?;
        if host.is_empty() {
            return None;
        }
        match after {
            "" => None,
            _ => Some(after.strip_prefix(':')?),
        }
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => {
                if host.is_empty() || host.contains(':') {
                    return None;
                }
                Some(port)
            }
            None => None,
        }
    };
    match port {
        Some(port) if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) => None,
        _ => Some(()),
    }
}

/// RFC 3986 dot-segment removal over an absolute path; `..` at
/// the root stays at the root.
fn remove_dot_segments(path: &str) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut trailing_slash = false;
    for segment in path.split('/') {
        match segment {
            "." => trailing_slash = true,
            ".." => {
                if kept.len() > 1 || kept.first().is_some_and(|first| !first.is_empty()) {
                    kept.pop();
                }
                trailing_slash = true;
            }
            _ => {
                kept.push(segment);
                trailing_slash = segment.is_empty();
            }
        }
    }
    let mut out = kept.join("/");
    if trailing_slash && !out.ends_with('/') {
        out.push('/');
    }
    if out.is_empty() {
        out.push('/');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The redirect policy, whole: which hops a fetch may take
    /// and where each `Location` lands. Refusals are the point —
    /// a downgrade, another scheme, userinfo, or a sixth hop
    /// leaves the box empty rather than following.
    #[test]
    fn redirect_targets_follow_the_policy() {
        let at = "https://cdn.example.com/a/b/pic.png?old=1";
        let go = |status, location, followed| redirect_target(at, status, location, followed);
        // Absolute and scheme-relative targets.
        assert_eq!(
            go(302, Some("https://other.example.com/x.png"), 0).as_deref(),
            Some("https://other.example.com/x.png")
        );
        assert_eq!(
            go(301, Some("HTTPS://Other.example.com/x.png"), 0).as_deref(),
            Some("https://Other.example.com/x.png"),
            "scheme case normalizes, the rest is verbatim"
        );
        assert_eq!(
            go(307, Some("//mirror.example.com:8443/x.png"), 0).as_deref(),
            Some("https://mirror.example.com:8443/x.png")
        );
        assert_eq!(
            go(308, Some("https://[::1]:8080/x.png"), 0).as_deref(),
            Some("https://[::1]:8080/x.png")
        );
        // Relative resolution against the current URL.
        for (location, want) in [
            ("/root.png", "https://cdn.example.com/root.png"),
            ("next.png", "https://cdn.example.com/a/b/next.png"),
            ("./next.png", "https://cdn.example.com/a/b/next.png"),
            ("../up.png", "https://cdn.example.com/a/up.png"),
            ("../../up.png", "https://cdn.example.com/up.png"),
            ("../../../up.png", "https://cdn.example.com/up.png"),
            ("/a/./b/../c.png", "https://cdn.example.com/a/c.png"),
            ("?fresh=2", "https://cdn.example.com/a/b/pic.png?fresh=2"),
            (
                "next.png?v=3#frag",
                "https://cdn.example.com/a/b/next.png?v=3",
            ),
            ("/dir/", "https://cdn.example.com/dir/"),
        ] {
            assert_eq!(
                go(303, Some(location), 0).as_deref(),
                Some(want),
                "Location {location}"
            );
        }
        // Refusals.
        for (status, location, followed, why) in [
            (
                302,
                Some("http://cdn.example.com/x.png"),
                0,
                "https downgrade",
            ),
            (302, Some("file:///etc/passwd"), 0, "file scheme"),
            (302, Some("data:image/png;base64,AAAA"), 0, "data scheme"),
            (302, Some("ftp://cdn.example.com/x.png"), 0, "ftp scheme"),
            (302, Some("javascript:alert(1)"), 0, "javascript scheme"),
            (
                302,
                Some("https:user@cdn.example.com/x.png"),
                0,
                "no authority",
            ),
            (
                302,
                Some("https://user:pass@cdn.example.com/x.png"),
                0,
                "userinfo",
            ),
            (
                302,
                Some("//user@cdn.example.com/x.png"),
                0,
                "userinfo, relative",
            ),
            (302, Some("https:///x.png"), 0, "empty host"),
            (
                302,
                Some("https://cdn.example.com:port/x.png"),
                0,
                "named port",
            ),
            (302, Some("\\\\evil.example.com\\x.png"), 0, "backslashes"),
            (302, Some("/x y.png"), 0, "space in Location"),
            (302, Some(""), 0, "empty Location"),
            (302, Some("#frag"), 0, "fragment only"),
            (302, None, 0, "no Location"),
            (200, Some("/x.png"), 0, "not a redirect"),
            (300, Some("/x.png"), 0, "multiple choices is not followed"),
            (304, Some("/x.png"), 0, "not modified is not followed"),
            (302, Some("/x.png"), MAX_REDIRECTS, "hop cap reached"),
        ] {
            assert_eq!(go(status, location, followed), None, "refused: {why}");
        }
        assert!(
            go(302, Some("/x.png"), MAX_REDIRECTS - 1).is_some(),
            "the last allowed hop still goes"
        );
        let long = format!("/{}", "a".repeat(MAX_LOCATION));
        assert_eq!(go(302, Some(&long), 0), None, "oversized Location");
        // http may upgrade, and stays http when told to.
        let plain = "http://cdn.example.com/pic.png";
        assert_eq!(
            redirect_target(plain, 302, Some("https://cdn.example.com/pic.png"), 0).as_deref(),
            Some("https://cdn.example.com/pic.png")
        );
        assert_eq!(
            redirect_target(plain, 302, Some("/pic.png"), 0).as_deref(),
            Some("http://cdn.example.com/pic.png")
        );
    }
}
