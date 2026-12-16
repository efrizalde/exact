//! A first-party page and its explicitly selected siblings (LLP 1231.000 D30).
use super::*;
use std::{collections::BTreeMap, path::Path};

pub(super) struct Bundle {
    pub(super) entry: String,
    files: BTreeMap<String, (Vec<u8>, &'static str)>,
}

impl Bundle {
    fn read(
        plan: &exact_plan::Plan,
        root: &Path,
        names: &[&str],
    ) -> Result<(Vec<usize>, Self), String> {
        use std::fs;
        use std::io::Read;
        let (sites, entry) = exact_core_link::reader::bundled_entry(plan)?;
        if root
            .join("delivery.json")
            .try_exists()
            .map_err(|e| e.to_string())?
        {
            return Err("A bundled page must ship with its plan. Remove delivery.json.".into());
        }
        let valid = |name: &str| {
            !name.is_empty()
                && !name.starts_with('.')
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        };
        let (folder, index) = entry
            .strip_prefix('/')
            .and_then(|s| s.split_once('/'))
            .filter(|(dir, name)| valid(dir) && valid(name) && name.ends_with(".html"))
            .ok_or("Use a literal /folder/page.html source for a bundled page.")?;
        let directory = root.join(folder);
        let kind = |path: &Path| {
            fs::symlink_metadata(path)
                .map(|m| m.file_type())
                .map_err(|e| format!("{}: {e}", path.display()))
        };
        if !kind(&directory)?.is_dir() || names.len() > 64 {
            return Err("Select up to 64 files in the page directory.".into());
        }
        let mut files = BTreeMap::new();
        let mut remaining = 4 * 1024 * 1024u64;
        for &path in names {
            let (dir, name) = path
                .split_once('/')
                .ok_or("Name each file as folder/file.")?;
            if dir != folder || !valid(name) || !kind(&directory.join(name))?.is_file() {
                return Err(format!("Expected a regular file in {folder}/ at {path:?}."));
            }
            let mime = match name.rsplit_once('.').map(|(_, ext)| ext) {
                Some("html") if name == index => "text/html",
                Some("js" | "mjs") => "text/javascript",
                Some("css") => "text/css",
                Some("json") => "application/json",
                _ => return Err(format!("Unsupported page asset {path:?}.")),
            };
            let mut bytes = Vec::new();
            fs::File::open(directory.join(name))
                .and_then(|file| file.take(remaining + 1).read_to_end(&mut bytes))
                .map_err(|e| format!("{path}: {e}"))?;
            remaining = remaining
                .checked_sub(bytes.len() as u64)
                .ok_or("Bundled pages are limited to 4 MiB.")?;
            if bytes.contains(&0)
                || std::str::from_utf8(&bytes).is_err()
                || files.insert(format!("/{path}"), (bytes, mime)).is_some()
            {
                return Err(format!("Expected one UTF-8 asset per path at {path:?}."));
            }
        }
        if !files.contains_key(entry) {
            return Err("Include the HTML entry in the selected files.".into());
        }
        Ok((
            sites,
            Self {
                entry: entry.into(),
                files,
            },
        ))
    }
}

impl Documents {
    pub fn bundled(plan: &exact_plan::Plan, root: &Path, names: &[&str]) -> Result<Self, String> {
        let (sites, page) = Bundle::read(plan, root, names)?;
        let page = Page::Bundle(Arc::new(page));
        Self::checked(sites.into_iter().map(|site| (site, page.clone())).collect())
    }
}

const POLICY: &str = "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-src 'none'; base-uri 'none'; form-action 'none'; object-src 'none'; worker-src 'none'";
const SCHEME: &str = "exactpage";

impl Bundle {
    pub(super) async fn open(self: Arc<Self>, owner: &Weak<Load>) -> Option<()> {
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).ok()?;
        let host = u128::from_be_bytes(random);
        let origin = format!("{SCHEME}://v{host:032x}");
        let url = format!("{origin}{}", self.entry);
        let context = web::WebContext::new();
        let security = context.security_manager()?;
        security.register_uri_scheme_as_secure(SCHEME);
        security.register_uri_scheme_as_cors_enabled(SCHEME);
        let prefix = origin.clone();
        context.register_uri_scheme(SCHEME, move |request| self.serve(&prefix, request));

        let rules = format!(
            r#"[{{"trigger":{{"url-filter":".*"}},"action":{{"type":"block"}}}},{{"trigger":{{"url-filter":"^{origin}/"}},"action":{{"type":"ignore-previous-rules"}}}}]"#
        );
        let view = prepare(
            owner,
            glib::Bytes::from_owned(rules.into_bytes()),
            POLICY,
            Some(&context),
        )
        .await?;
        listen(&view.user_content_manager()?, owner.clone(), &origin)?;
        navigation(&view, owner.clone(), url.clone());
        let current = owner.clone();
        view.connect_close(move |_| refuse(&current));
        view.load_uri(&url);
        Some(())
    }

    fn serve(&self, origin: &str, request: &web::URISchemeRequest) {
        use web::{gio, soup};
        let file = request
            .uri()
            .as_deref()
            .filter(|_| request.http_method().as_deref() == Some("GET"))
            .and_then(|url| url.strip_prefix(origin))
            .and_then(|path| self.files.get(path));
        let Some((body, mime)) = file else {
            request.finish_error(&mut glib::Error::new(
                gio::IOErrorEnum::NotFound,
                "Unknown page asset",
            ));
            return;
        };
        let data = gio::MemoryInputStream::from_bytes(&glib::Bytes::from(body));
        let response = web::URISchemeResponse::new(&data, body.len() as i64);
        let headers = soup::MessageHeaders::new(soup::MessageHeadersType::Response);
        // Strict stylesheet loading checks the HTTP header as well as the response type.
        headers.append("Content-Type", mime);
        headers.append("Cache-Control", "no-store");
        headers.append("X-Content-Type-Options", "nosniff");
        if *mime == "text/html" {
            headers.append(
                "Content-Security-Policy",
                &format!("sandbox allow-scripts allow-same-origin; {POLICY}"),
            );
        }
        response.set_http_headers(headers);
        response.set_content_type(mime);
        response.set_status(200, Some("OK"));
        request.finish_with_response(&response);
    }
}

const LISTENER: &str = r#"
(() => {
    if (!isSecureContext || location.origin !== 'ORIGIN') return;
    const channel = window.webkit.messageHandlers.page;
    const encoder = new TextEncoder();
    let start = performance.now(), count = 0;
    addEventListener('message', event => {
        if (!event.isTrusted || event.source !== window || event.origin !== 'ORIGIN'
            || typeof event.data !== 'string' || event.data.length > 4096
            || encoder.encode(event.data).length > 4096) return;
        const now = performance.now();
        if (now - start >= 1000) { start = now; count = 0; }
        if (++count <= 64) channel.postMessage(event.data);
    });
})();
"#;

fn listen(manager: &web::UserContentManager, owner: Weak<Load>, origin: &str) -> Option<()> {
    // Only GTK allocates slots. Dropping a queued action on any worker path
    // returns its slot, including discarded actions from a previous visit.
    let slots = Arc::new(());
    manager.connect_script_message_received(Some("page"), move |_, value| {
        let Some(load) = owner.upgrade().filter(|load| !load.failed.get()) else {
            return;
        };
        if !value.is_string() || Arc::strong_count(&slots) > 64 {
            return;
        }
        let Some(bytes) = value.to_string_as_bytes().filter(|s| s.len() <= 4096) else {
            return;
        };
        if let Ok(text) = std::str::from_utf8(&bytes) {
            let _ = load.tx.send(Action::Message(Box::new(Message {
                grant: load.grant.clone(),
                active: Arc::downgrade(&load.delivered.borrow()),
                text: text.into(),
                _slot: slots.clone(),
            })));
        }
    });
    let world = "exact.page";
    manager
        .register_script_message_handler("page", Some(world))
        .then_some(())?;
    manager.add_script(&web::UserScript::for_world(
        &LISTENER.replace("ORIGIN", origin),
        web::UserContentInjectedFrames::TopFrame,
        web::UserScriptInjectionTime::Start,
        world,
        &[],
        &[],
    ));
    Some(())
}

pub(in crate::desktop) struct Message {
    grant: Grant,
    active: std::sync::Weak<AtomicBool>,
    text: String,
    _slot: Arc<()>,
}

impl Message {
    pub(in crate::desktop) fn current(&self, surface: &Surface<'_>, visit: u64) -> bool {
        self.grant.current(surface, visit)
    }

    pub(in crate::desktop) fn apply(self, engine: &mut CoreEngine) -> Result<(), String> {
        let Some(_mount) = self.active.upgrade() else {
            return Ok(());
        };
        let g = self.grant;
        engine.webview_message(g.session, g.target, g.resource, &g.source, &self.text)
    }
}

#[test]
fn seeded_bundle_includes_only_declared_siblings_at_the_original_site() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("deck")).unwrap();
    fs::write(root.join("deck/index.html"), "Hello").unwrap();
    fs::write(root.join("deck/app.mjs"), "export default 1").unwrap();
    fs::write(root.join("deck/details.json"), "{}").unwrap();
    let source = r#"component App:
  state label = ""
  action received(payload):
    label = payload
  view:
    column:
      text label
      iframe src="/deck/index.html" sandbox="allow-scripts allow-same-origin" message=received
"#;
    let plan = contract::compile(source).unwrap();
    let paths = ["deck/index.html", "deck/app.mjs"];
    let read = |plan: &exact_plan::Plan, names: &[&str]| Bundle::read(plan, root, names);
    let (sites, bundle) = read(&plan, &paths).unwrap();
    assert_eq!(sites, [3]);
    assert_eq!(bundle.entry, "/deck/index.html");
    assert_eq!(bundle.files.len(), 2);
    assert!(!bundle.files.contains_key("/deck/details.json"));
    fs::write(root.join(paths[1]), "changed").unwrap();
    assert_eq!(bundle.files["/deck/app.mjs"].0, b"export default 1");
    assert!(read(&plan, &paths[1..]).is_err());
    for other in [
        paths[0],
        "deck/../app.mjs",
        "deck/app.mjs#",
        "app.json",
        "lib/app.mjs",
    ] {
        assert!(read(&plan, &[paths[0], other]).is_err(), "{other}");
    }
    std::os::unix::fs::symlink(root.join(paths[1]), root.join("deck/link.js")).unwrap();
    assert!(read(&plan, &[paths[0], "deck/link.js"]).is_err());
    for changed in [
        source.replace("allow-scripts ", ""),
        source.replace(" allow-same-origin", ""),
        source.replace("allow-scripts", "allow-scripts allow-forms"),
        source.replace("\"/deck/index.html\"", "label"),
    ] {
        assert!(read(&contract::compile(&changed).unwrap(), &paths).is_err());
    }
    fs::write(root.join("delivery.json"), "{}").unwrap();
    assert!(read(&plan, &paths).is_err());
}
