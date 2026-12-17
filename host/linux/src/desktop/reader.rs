//! The local document reader qualification trial (LLP 1231.000 D20).
use super::{backend::Surface, Action};
use exact_core_engine::CoreEngine;
use futures_channel::oneshot;
use gtk4::{glib, prelude::*, Label, Overlay, Widget};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
        Arc,
    },
};
use webkit6::{self as web, prelude::*};
#[cfg(feature = "guest-trial")]
mod bundle;
#[cfg(feature = "guest-trial")]
pub(super) use bundle::Message;

#[derive(Clone)]
enum Page {
    Passive(Arc<str>),
    #[cfg(feature = "guest-trial")]
    Bundle(Arc<bundle::Bundle>),
}

/// Only admission can add bundled documents. A computed source has no file key.
#[cfg_attr(test, derive(Default))]
pub struct Documents(Vec<(usize, Page)>);

impl crate::Http for Documents {
    fn documents(&self) -> Option<&Documents> {
        Some(self)
    }
}

impl Documents {
    pub fn read(plan: &exact_plan::Plan, root: &std::path::Path) -> Result<Self, String> {
        let files = exact_core_link::reader::documents(plan, root, false, "Linux", false)?;
        Self::checked(
            files
                .into_iter()
                .map(|(key, body)| (key, Page::Passive(body.into())))
                .collect(),
        )
    }

    fn checked(files: Vec<(usize, Page)>) -> Result<Self, String> {
        // WebKit aborts during process creation when the OS denies
        // bubblewrap a user namespace. Check before opening the window.
        if std::env::var_os("WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS").is_some()
            || !std::process::Command::new("/usr/bin/bwrap")
                .args([
                    "--unshare-user",
                    "--ro-bind",
                    "/usr",
                    "/usr",
                    "--symlink",
                    "usr/lib",
                    "lib",
                    "--symlink",
                    "usr/lib64",
                    "lib64",
                    "--",
                    "/usr/bin/true",
                ])
                .status()
                .is_ok_and(|status| status.success())
        {
            return Err(
                "The Linux reader requires a working WebKit process sandbox on this system.".into(),
            );
        }
        Ok(Self(files))
    }

    pub(super) fn packet(
        &self,
        host: &Surface<'_>,
        visit: u64,
        node: u32,
        pixels: i32,
    ) -> Option<Box<Packet>> {
        let scene = host.view.snapshot;
        let width = scene.item(node)?.node.width;
        if pixels <= 0 || width <= 0. {
            return None;
        }
        let (target, resource, source) = host.engine.webview_grant(node)?;
        let body = self
            .0
            .iter()
            .find(|(key, _)| *key == resource as usize)
            .map(|(_, body)| body.clone())
            .or_else(|| inline(&source).map(|text| Page::Passive(text.into())))
            .filter(|page| match page {
                Page::Passive(body) => !body.contains('\0'),
                #[cfg(feature = "guest-trial")]
                Page::Bundle(bundle) => bundle.0.entry == *source,
            });
        let grant = Grant {
            visit,
            session: scene.header.session,
            target,
            resource,
            source,
        };
        Some(Box::new(Packet {
            grant,
            size: Size { width, pixels },
            body,
        }))
    }
}

fn inline(url: &str) -> Option<String> {
    let (header, payload) = url.split_once(',')?;
    if payload.contains('\0') {
        return None;
    }
    let header = header.to_ascii_lowercase();
    let mime = header.strip_suffix(";base64").unwrap_or(&header);
    if !matches!(mime, "data:text/html" | "data:text/html;charset=utf-8") {
        return None;
    }
    let bytes = glib::Uri::unescape_bytes(payload, None).ok()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    if text.contains('\0') {
        return None;
    }
    if header == mime {
        return Some(text.to_owned());
    }
    let decoded = glib::base64_decode(text);
    if decoded.contains(&0) || glib::base64_encode(&decoded) != text {
        return None;
    }
    String::from_utf8(decoded).ok()
}

pub(super) struct Packet {
    grant: Grant,
    body: Option<Page>,
    size: Size,
}

#[derive(Clone)]
pub(super) struct Grant {
    visit: u64,
    session: u64,
    target: exact_scene::Target,
    resource: u32,
    source: Arc<str>,
}

#[derive(Clone, Copy, PartialEq)]
struct Size {
    width: f32,
    pixels: i32,
}

impl Grant {
    // A sibling can advance the scene revision without replacing the document.
    fn same(&self, next: &Self) -> bool {
        self.visit == next.visit
            && self.session == next.session
            && self.target.node == next.target.node
            && self.target.generation == next.target.generation
            && self.resource == next.resource
            && self.source == next.source
    }

    pub(super) fn current(&self, host: &Surface<'_>, visit: u64) -> bool {
        let scene = host.view.snapshot;
        self.visit == visit
            && self.session == scene.header.session
            && host.engine.webview_policy(self.session, self.target) == Some(self.resource)
            && host
                .engine
                .webview_source_matches(self.session, self.target, &self.source)
    }
}

pub(crate) struct Measurement {
    pub(super) grant: Grant,
    delivered: std::sync::Weak<AtomicBool>,
    width: f32,
    height: f32,
}
impl Measurement {
    pub(crate) fn apply(self, engine: &mut CoreEngine) -> Result<bool, String> {
        let Some(delivered) = self.delivered.upgrade() else {
            return Ok(false);
        };
        let g = self.grant;
        let accepted = engine.webview_size_for_source(
            g.session,
            g.target,
            g.resource,
            &g.source,
            self.width,
            self.height,
        );
        if accepted && !delivered.swap(true, Ordering::Relaxed) {
            engine.webview_loaded(g.session, g.target, g.resource, &g.source)?;
        }
        Ok(accepted)
    }
}

// Traverse adjacent document and scroll controls in the displayed
// container. Keep GTK's usual key handling elsewhere.
pub(super) fn traversal(window: &gtk4::Window) {
    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    keys.connect_key_pressed(|controller, key, _, modifiers| {
        use gtk4::gdk::{Key, ModifierType};
        if !matches!(key, Key::Tab | Key::ISO_Left_Tab)
            || modifiers.intersects(
                ModifierType::ALT_MASK | ModifierType::CONTROL_MASK | ModifierType::SUPER_MASK,
            )
        {
            return glib::Propagation::Proceed;
        }
        let backwards = key == Key::ISO_Left_Tab || modifiers.contains(ModifierType::SHIFT_MASK);
        let Some(focus) = controller
            .widget()
            .and_downcast::<gtk4::Window>()
            .and_then(|w| gtk4::prelude::GtkWindowExt::focus(&w))
        else {
            return glib::Propagation::Proceed;
        };
        let Some(parent) = focus.parent().and_downcast::<gtk4::Fixed>() else {
            return glib::Propagation::Proceed;
        };
        let mut stops = Vec::new();
        let mut sibling = parent.first_child();
        while let Some(child) = sibling {
            sibling = child.next_sibling();
            if child.is_visible()
                && child.is_sensitive()
                && (child.is_focusable() || child.is::<gtk4::ScrolledWindow>())
            {
                stops.push(child);
            }
        }
        stops.sort_by_key(|w| {
            let (x, y) = parent.child_position(w);
            (y.round() as i32, x.round() as i32)
        });
        if let Some(i) = stops.iter().position(|w| w == &focus) {
            let next = if backwards {
                i + stops.len() - 1
            } else {
                i + 1
            };
            let dest = &stops[next % stops.len()];
            if stops.iter().any(|w| w.has_css_class("exact-reader")) {
                if dest.is::<gtk4::ScrolledWindow>() {
                    dest.set_focusable(true);
                }
                if dest.grab_focus() {
                    return glib::Propagation::Stop;
                }
            }
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);
}

pub(super) struct Mount {
    root: Overlay,
    tx: Sender<Action>,
    load: Option<Rc<Load>>,
}

impl Mount {
    pub(super) fn new(tx: Sender<Action>) -> Self {
        let root = Overlay::new();
        root.set_overflow(gtk4::Overflow::Hidden);
        root.set_focusable(true);
        root.add_css_class("exact-reader");
        Self {
            root,
            tx,
            load: None,
        }
    }
    pub(super) fn widget(&self) -> Widget {
        self.root.clone().upcast()
    }

    pub(super) fn present(&mut self, packet: Option<&Packet>) {
        if let (Some(load), Some(p)) = (&self.load, packet) {
            if load.grant.same(&p.grant) {
                load.resize(p.size);
                return;
            }
        }
        self.load = None;
        if let Some(child) = self.root.first_child() {
            self.root.remove_overlay(&child);
        }
        let Some(packet) = packet else {
            return;
        };
        let load = Rc::new(Load {
            root: self.root.clone(),
            tx: self.tx.clone(),
            grant: packet.grant.clone(),
            size: Cell::new(packet.size),
            serial: Cell::new(0),
            ready: Cell::new(false),
            delivered: RefCell::default(),
            failed: Cell::new(false),
        });
        if let Some(body) = packet.body.clone() {
            let weak = Rc::downgrade(&load);
            glib::spawn_future_local(async move {
                if start(&weak, body).await.is_none() {
                    refuse(&weak);
                }
            });
        } else {
            load.refuse();
        }
        self.load = Some(load);
    }
}

// Replacement drops the last strong reference. Resizing keeps focus
// and selection in the guest and cancels only the old measurement.
struct Load {
    root: Overlay,
    tx: Sender<Action>,
    grant: Grant,
    size: Cell<Size>,
    serial: Cell<u64>,
    ready: Cell<bool>,
    // Only the mount owns this receipt. A queued report cannot outlive the
    // document, even if its replacement has the same source and generation.
    delivered: RefCell<Arc<AtomicBool>>,
    failed: Cell<bool>,
}
impl Load {
    fn resize(self: &Rc<Self>, size: Size) {
        if self.size.replace(size) == size {
            return;
        }
        if let Some(child) = self.root.first_child() {
            if let Some(label) = child.downcast_ref::<Label>() {
                self.measure_label(label);
            } else if self.ready.get() {
                if let Some(view) = child.downcast_ref::<web::WebView>() {
                    measure(view, self);
                }
            }
        }
    }

    fn report(&self, height: i32) {
        let _ = self.tx.send(Action::Measured(Box::new(Measurement {
            grant: self.grant.clone(),
            delivered: Arc::downgrade(&self.delivered.borrow()),
            width: self.size.get().width,
            height: height.max(1) as f32,
        })));
    }

    fn refuse(&self) {
        if self.failed.replace(true) {
            return;
        }
        // Cancel pending body measurements. A refusal label only reports size.
        self.delivered.replace(Arc::new(AtomicBool::new(true)));
        if let Some(child) = self.root.first_child() {
            self.root.remove_overlay(&child);
        }
        let label = Label::new(Some(
            "This document is unavailable. Use a bundled HTML file or an HTML data URL.",
        ));
        label.set_wrap(true);
        label.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
        label.set_xalign(0.);
        self.root.add_overlay(&label);
        self.measure_label(&label);
    }

    fn measure_label(&self, label: &Label) {
        self.report(
            label
                .measure(gtk4::Orientation::Vertical, self.size.get().pixels)
                .1,
        );
    }
}

fn refuse(owner: &Weak<Load>) {
    if let Some(load) = owner.upgrade() {
        load.refuse();
    }
}

const RULE: &[u8] = br#"[{"trigger":{"url-filter":".*"},"action":{"type":"block"}}]"#;
const POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; script-src 'none'; form-action 'none'; object-src 'none'; base-uri 'none'; frame-src 'none'; connect-src 'none'";

async fn start(owner: &Weak<Load>, page: Page) -> Option<()> {
    match page {
        Page::Passive(body) => {
            let view = prepare(owner, glib::Bytes::from_static(RULE), POLICY, None).await?;
            navigation(&view, owner.clone(), "about:blank".into());
            // The read-only document is one tab stop. WebKit's hidden text input
            // otherwise traps Tab even on a page with no interactive elements.
            view.set_can_focus(false);
            // Standards mode keeps body metrics independent of the old viewport.
            let html = format!(
                r#"<!doctype html><meta http-equiv="Content-Security-Policy" content="{POLICY}">{body}"#
            );
            view.load_html(&html, None);
            Some(())
        }
        #[cfg(feature = "guest-trial")]
        Page::Bundle(bundle) => bundle.open(owner).await,
    }
}

/// Start a blank guest before launching a worker or displaying the page edition.
/// No application page or message channel exists during this check.
#[cfg(feature = "page-activities")]
pub(super) fn check_process() -> Result<(), String> {
    gtk4::init().map_err(|e| e.to_string())?;
    let probe = async {
        let context = web::WebContext::new();
        let view = filtered_view(glib::Bytes::from_static(RULE), POLICY, Some(&context)).await?;
        let answer = view
            .evaluate_javascript_future("1", None, None)
            .await
            .ok()?;
        (answer.to_int32() == 1).then_some(())
    };
    glib::MainContext::default()
        .block_on(glib::future_with_timeout(
            std::time::Duration::from_secs(30),
            probe,
        ))
        .ok()
        .flatten()
        .ok_or_else(|| {
            "Cannot start WebKit. Check the Linux browser installation and relaunch.".into()
        })
}

async fn filtered_view(
    rules: glib::Bytes,
    policy: &str,
    context: Option<&web::WebContext>,
) -> Option<web::WebView> {
    let dir = tempfile::tempdir().ok()?;
    let store = web::UserContentFilterStore::new(dir.path().to_str()?);
    let rule = store.save_future("offline", &rules).await.ok()?;
    let manager = web::UserContentManager::new();
    manager.add_filter(&rule);
    let session = web::NetworkSession::new_ephemeral();
    if !session.is_ephemeral() {
        return None;
    }
    let settings = web::Settings::builder()
        .enable_javascript_markup(context.is_some())
        .enable_webrtc(false)
        .enable_media_stream(false)
        .allow_file_access_from_file_urls(false)
        .allow_universal_access_from_file_urls(false)
        .allow_modal_dialogs(false)
        .enable_media(false)
        .enable_page_cache(false)
        .enable_html5_local_storage(false)
        .enable_webgl(false)
        .javascript_can_open_windows_automatically(false)
        .build();
    session.connect_download_started(|_, download| download.cancel());
    let mut builder = web::WebView::builder();
    if let Some(context) = context {
        builder = builder.web_context(context);
    }
    let view = builder
        .network_session(&session)
        .user_content_manager(&manager)
        .default_content_security_policy(policy)
        .settings(&settings)
        .build();
    view.connect_permission_request(|_, r| {
        r.deny();
        true
    });
    view.connect_context_menu(|_, _, _| true);
    view.connect_run_file_chooser(|_, r| {
        r.cancel();
        true
    });
    view.connect_authenticate(|_, r| {
        r.cancel();
        true
    });
    Some(view)
}

async fn prepare(
    owner: &Weak<Load>,
    rules: glib::Bytes,
    policy: &str,
    context: Option<&web::WebContext>,
) -> Option<web::WebView> {
    let view = filtered_view(rules, policy, context).await?;
    let load = owner.upgrade()?;
    let process = owner.clone();
    view.connect_web_process_terminated(move |_, _| refuse(&process));
    let failed = owner.clone();
    view.connect_load_failed(move |_, _, _, _| {
        refuse(&failed);
        true
    });
    view.connect_script_dialog(|_, _| true);
    view.connect_enter_fullscreen(|_| true);
    let ready = owner.clone();
    view.connect_load_changed(move |view, event| {
        if event == web::LoadEvent::Finished {
            if let Some(load) = ready
                .upgrade()
                .filter(|load| !load.failed.get() && !load.ready.replace(true))
            {
                measure(view, &load);
            }
        }
    });
    load.root.add_overlay(&view);
    Some(view)
}

fn navigation(view: &web::WebView, owner: Weak<Load>, expected: String) {
    let first = Cell::new(true);
    view.connect_decide_policy(move |_, decision, kind| {
        #[cfg(feature = "guest-trial")]
        if kind == web::PolicyDecisionType::Response && expected != "about:blank" {
            let allowed = decision
                .downcast_ref::<web::ResponsePolicyDecision>()
                .is_some_and(|d| {
                    d.is_main_frame_main_resource()
                        && d.is_mime_type_supported()
                        && d.request().and_then(|r| r.uri()).as_deref() == Some(expected.as_str())
                });
            if allowed {
                decision.use_();
            } else {
                decision.ignore();
            }
            return true;
        }
        let nav = decision
            .downcast_ref::<web::NavigationPolicyDecision>()
            .and_then(|d| d.navigation_action())
            .filter(|a| {
                let mut a = a.clone();
                !a.is_redirect() && !a.is_user_gesture()
            })
            .and_then(|mut a| a.request())
            .and_then(|r| r.uri());
        if kind != web::PolicyDecisionType::NavigationAction
            || nav.as_deref() != Some(expected.as_str())
            || !first.replace(false)
        {
            decision.ignore();
            return true;
        }
        let (answer, result) = oneshot::channel();
        let sent = owner.upgrade().is_some_and(|load| {
            load.tx
                .send(Action::Approve(Box::new(load.grant.clone()), answer))
                .is_ok()
        });
        if !sent {
            decision.ignore();
            return true;
        }
        let current = owner.clone();
        let permission = decision.clone();
        glib::spawn_future_local(async move {
            if result.await.unwrap_or(false)
                && current.upgrade().is_some_and(|load| !load.failed.get())
            {
                permission.use_();
            } else {
                permission.ignore();
                refuse(&current);
            }
        });
        true
    });
}

fn measure(view: &web::WebView, load: &Rc<Load>) {
    let serial = load.serial.get() + 1;
    load.serial.set(serial);
    let owner = Rc::downgrade(load);
    let active = move |load: &Rc<Load>| !load.failed.get() && load.serial.get() == serial;
    view.add_tick_callback(move |view, _| {
        let Some(load) = owner.upgrade().filter(active) else {
            return glib::ControlFlow::Break;
        };
        if view.width() != load.size.get().pixels {
            return glib::ControlFlow::Continue;
        }
        let current = owner.clone();
        let script = view.evaluate_javascript_future(
            r#"(() => {
                if (!innerWidth || !Number.isFinite(devicePixelRatio)) return NaN;
                const body = document.body;
                if (!body) return 1 / innerWidth;
                const bottom = parseFloat(getComputedStyle(body).marginBottom) || 0;
                const height = body.getBoundingClientRect().top + scrollY
                    + Math.max(body.scrollHeight, body.offsetHeight) + bottom;
                return Math.max(1, Math.ceil(height)) / innerWidth;
            })()"#,
            Some("exact.measure"),
            None,
        );
        glib::spawn_future_local(async move {
            let value = script.await;
            if let Some(load) = current.upgrade().filter(active) {
                let observed = value
                    .ok()
                    .filter(|x| x.is_number())
                    .and_then(|x| height(x.to_double(), load.size.get().pixels));
                match observed {
                    Some(h) => load.report(h),
                    None => load.refuse(),
                }
            }
        });
        glib::ControlFlow::Break
    });
}

// WebKit scales CSS pixels with the display font DPI. Convert its
// body-to-viewport ratio back into GTK logical pixels.
fn height(ratio: f64, pixels: i32) -> Option<i32> {
    let h = (ratio * f64::from(pixels)).round();
    (1.0..=f64::from(i32::MAX)).contains(&h).then_some(h as i32)
}

#[test]
fn seeded_reader_rejects_invalid_viewport_metrics() {
    assert_eq!(height(312. / 790., 790), Some(312));
    assert_eq!(height(27.5 / 400., 800), Some(55));
    for ratio in [f64::NAN, f64::INFINITY, -1., 0., f64::MAX] {
        assert_eq!(height(ratio, 530), None);
    }
}

#[test]
fn seeded_reader_sources_accept_only_inline_html() {
    for (url, text) in [
        ("data:text/html,Short%20message", "Short message"),
        ("data:text/html;charset=utf-8,Reply%20%E2%9C%93", "Reply ✓"),
        ("data:text/html;base64,UmVzZXQ=", "Reset"),
    ] {
        assert_eq!(inline(url).as_deref(), Some(text));
    }
    for url in [
        "/note.html",
        "https://example.invalid/",
        "data:text/plain,Hi",
        "data:text/html,%ff",
        "data:text/html,%00",
        "data:text/html,%",
        "data:text/html;base64,SGk=!",
    ] {
        assert!(inline(url).is_none(), "{url}");
    }
}

#[test]
fn seeded_reader_reports_load_once_after_the_first_accepted_measurement() {
    use super::backend::Backend as _;
    let plan = contract::compile(
        r#"component App:
  state loads = 0
  state page = "data:text/html,One"
  action loaded:
    loads = loads + 1
  action replace:
    page = "data:text/html,Two"
  view:
    column:
      button "Replace" press=replace testId="replace"
      iframe src=page sandbox="" load=loaded width=240 testId="page"
      text `Loads ${loads}` testId="count"
"#,
    )
    .unwrap();
    let mut host: crate::Host = crate::Host::boot(plan, "/", (), (), (300, 400)).unwrap();
    host.frame().unwrap();
    let page = host.find("page").unwrap();
    let count = host.find("count").unwrap();
    let (target, resource, source) = host.engine().webview_grant(page).unwrap();
    let grant = Grant {
        visit: 1,
        session: host.snapshot().header.session,
        target,
        resource,
        source,
    };
    let mount = Arc::new(AtomicBool::new(false));
    let measure = |receipt: &Arc<AtomicBool>, width| Measurement {
        delivered: Arc::downgrade(receipt),
        grant: grant.clone(),
        width,
        height: 120.,
    };
    let check = |host: &crate::Host, expected: &str| {
        let (_, value) = host.snapshot().row::<exact_scene::Text>(count).unwrap();
        assert_eq!(value, expected);
    };
    let detached = measure(&Arc::default(), 240.);
    host.size_document(detached).unwrap();
    host.size_document(measure(&mount, 180.)).unwrap();
    check(&host, "Loads 0");
    let staged = host.stage();
    host.hold_presentation();
    host.size_document(measure(&mount, 240.)).unwrap();
    assert!(grant.current(&host.surface(), 1));
    assert!(!grant.current(&host.surface(), 2));
    host.present(staged).unwrap();
    check(&host, "Loads 1");
    host.size_document(measure(&mount, 240.)).unwrap();
    check(&host, "Loads 1");
    let pending = Arc::default();
    host.press(host.find("replace").unwrap()).unwrap();
    assert!(!grant.current(&host.surface(), 1));
    host.size_document(measure(&pending, 240.)).unwrap();
    check(&host, "Loads 1");
}
