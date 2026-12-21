//! Opening a Markdown link the reader clicked (fork slice,
//! koko-windows-host). Transcript text is model output, so a
//! target opens only where its scheme is one a reader means:
//! `http`, `https`, or `mailto`. Everything else — `file:`,
//! `javascript:`, an app protocol, a bare path — stays paint.

/// Whether `url` may open: an allowed scheme, a non-empty
/// destination, and no whitespace, control, quote, or backslash
/// for the shell to reinterpret.
pub(crate) fn openable(url: &str) -> bool {
    if url.is_empty()
        || url
            .chars()
            .any(|ch| ch <= ' ' || ch == '\u{7f}' || ch == '"' || ch == '\\')
    {
        return false;
    }
    let Some((scheme, rest)) = url.split_once(':') else {
        return false;
    };
    if scheme.eq_ignore_ascii_case("mailto") {
        // An address, optionally with headers: something stands
        // before any `?`.
        return !rest.split('?').next().unwrap_or("").is_empty();
    }
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) {
        return false;
    }
    // `scheme://host…`: the host is what stands before the first
    // path, query, or fragment mark, and it must stand.
    let Some(authority) = rest.strip_prefix("//") else {
        return false;
    };
    let host = authority
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("");
    !host.is_empty()
}

/// Hand an openable URL to the shell's registered handler: the
/// browser for http(s), the mail client for mailto. The scheme
/// is checked again here, so no caller can skip it. False where
/// the shell refuses or no handler stands.
#[cfg(windows)]
pub(crate) fn open(url: &str) -> bool {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    if !openable(url) {
        return false;
    }
    let wide: Vec<u16> = url.encode_utf16().chain([0]).collect();
    let verb: Vec<u16> = "open".encode_utf16().chain([0]).collect();
    // ShellExecuteW reports success as an instance handle above
    // 32; at or below is an error code.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            wide.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    result as isize > 32
}

#[cfg(not(windows))]
pub(crate) fn open(url: &str) -> bool {
    // No shell to hand to off Windows; the check still runs so
    // tests and callers see the same refusal.
    let _ = openable(url);
    false
}

#[cfg(test)]
mod tests {
    use super::openable;

    #[test]
    fn only_reader_schemes_open() {
        for url in [
            "https://example.test/path?q=1#part",
            "http://example.test",
            "HTTPS://EXAMPLE.TEST/Path",
            "mailto:someone@example.test",
            "mailto:someone@example.test?subject=hi",
        ] {
            assert!(openable(url), "{url} should open");
        }
        for url in [
            "",
            "example.test/path",
            "/absolute/path",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,hi",
            "ms-settings:privacy",
            "https:example.test",
            "https:///path-only",
            "https://",
            "mailto:",
            "mailto:?subject=hi",
            "https://exa mple.test/",
            "https://example.test/\"quoted\"",
            "https:\\\\example.test",
            " https://example.test/",
        ] {
            assert!(!openable(url), "{url:?} should not open");
        }
    }
}
