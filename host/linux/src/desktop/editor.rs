//! Run a presentation in the window that admitted the call (LLP 1231.000 D29).
use super::views::Bindings;
use crate::providers::{Fields, Json, Notice, Presentation, Services};
use exact_module_schema::local::LinuxAccess;
#[cfg(feature = "clipboard")]
use exact_pkg_clipboard::writer::{ClipboardWriter, Target};
use futures_channel::mpsc::{unbounded, UnboundedReceiver};
use futures_util::{
    future::{select, Either},
    StreamExt,
};
use gtk4::{prelude::*, Widget, Window};
use std::{
    collections::BTreeMap,
    panic::{catch_unwind, AssertUnwindSafe},
    rc::Rc,
    sync::{atomic::Ordering, Arc},
};

pub type Factory = fn(&str, &str, &Fields) -> Result<Action, String>;

#[cfg(feature = "camera")]
pub use super::camera::RequestCamera;

pub enum Action {
    #[cfg(feature = "camera")]
    Camera(Box<dyn FnOnce(bool) -> Json>),
    Editor(Editor<Json>),
    WriteText(String),
}

pub struct WriteText(pub String);

impl WriteText {
    pub fn encode(self) -> Action {
        Action::WriteText(self.0)
    }
}

/// The host owns dismissal. The package supplies the typed outcome for each button.
pub struct Editor<T> {
    pub title: String,
    pub content: Widget,
    pub finish: Box<dyn FnOnce(bool) -> T>,
}

impl<T: Into<Json> + 'static> Editor<T> {
    pub fn encode(self) -> Action {
        Action::Editor(Editor {
            title: self.title,
            content: self.content,
            finish: Box::new(move |accepted| (self.finish)(accepted).into()),
        })
    }
}

pub(super) struct Inbox {
    #[cfg(feature = "camera")]
    cameras: BTreeMap<String, super::camera::Device>,
    session: Rc<str>,
    factories: BTreeMap<&'static str, Factory>,
    requests: UnboundedReceiver<Notice>,
    foreground: Arc<crate::providers::Foreground>,
    #[cfg(feature = "clipboard")]
    writer: ClipboardWriter,
}

impl Inbox {
    pub fn connect(
        calls: &mut Services,
        bindings: &[Bindings],
        registry: &super::views::Registry,
    ) -> Result<Option<Self>, String> {
        let factories: BTreeMap<_, _> = bindings
            .iter()
            .filter_map(|b| Some((b.package, b.present?)))
            .collect();
        if factories.is_empty() && !cfg!(feature = "clipboard") {
            return Ok(None);
        }
        let (tx, requests) = unbounded();
        calls.connect(Box::new(move |notice| tx.unbounded_send(notice).is_ok()));
        Ok(Some(Self {
            session: registry.session.clone(),
            #[cfg(feature = "camera")]
            cameras: registry.cameras.clone(),
            factories,
            requests,
            foreground: calls.foreground.clone(),
            #[cfg(feature = "clipboard")]
            writer: ClipboardWriter::open(1, 1, Target::Linux, true)
                .ok_or("Linux clipboard writer could not start")?,
        }))
    }

    // An unrelated text write cannot displace a pending presentation.
    fn interruption(
        requests: &mut UnboundedReceiver<Notice>,
    ) -> impl std::future::Future<Output = Option<Notice>> + Unpin + '_ {
        Box::pin(async {
            loop {
                match requests.next().await {
                    #[cfg(feature = "clipboard")]
                    Some(Notice::Write(..)) => continue,
                    other => return other,
                }
            }
        })
    }

    async fn show(
        &mut self,
        parent: &Window,
        card: &super::native::DialogSlot,
        request: &Presentation,
    ) -> Result<Json, String> {
        let factory = self
            .factories
            .get(request.package.as_str())
            .ok_or("missing GTK editor")?;
        let eligible =
            || request.live() && parent.is_mapped() && parent.is_active() && !card.is_open();
        if !eligible() {
            return Err("presentation requires the active window".into());
        }
        let action = guarded(request, || {
            factory(&self.session, &request.operation, &request.arguments)
        })??;
        if !eligible() {
            return Err("presentation is no longer active".into());
        }
        let editor = match (request.access, action) {
            #[cfg(feature = "camera")]
            (LinuxAccess::Camera, Action::Camera(reply)) => {
                let device = self.cameras.get(&request.package).ok_or("no camera view")?;
                // A system prompt can temporarily take keyboard focus from the parent.
                let live = || request.live() && parent.is_mapped() && !card.is_open();
                let access = Box::pin(device.authorize(eligible, live));
                return match select(access, Self::interruption(&mut self.requests)).await {
                    Either::Left((granted, _)) if live() => guarded(request, || reply(granted)),
                    _ => Err("camera request retired".into()),
                };
            }
            (LinuxAccess::ClipboardWrite, Action::WriteText(text)) => {
                return write_text(parent, &text).map(Json::Bool);
            }
            (LinuxAccess::Plain, Action::Editor(editor)) if editor.content.parent().is_none() => {
                editor
            }
            _ => return Err("invalid Linux presentation".into()),
        };
        let dialog = Dialog::new(parent, &editor);
        let choice = dialog.choose();
        let answer = match select(Box::pin(choice), Self::interruption(&mut self.requests)).await {
            Either::Left((accepted, _)) => Some(accepted),
            Either::Right((notice, _)) => {
                debug_assert!(
                    matches!(notice, None)
                        || matches!(notice, Some(Notice::Cancel(id)) if id == request.key)
                );
                None
            }
        };
        drop(dialog);
        match answer {
            Some(accepted) if request.live() => guarded(request, || (editor.finish)(accepted)),
            _ => Err("editor retired".into()),
        }
    }
}

fn write_text(parent: &Window, text: &str) -> Result<bool, String> {
    if text.contains('\0') {
        return Err("clipboard text contains a null character".into());
    }
    let data = gtk4::gdk::ContentProvider::for_value(&text.to_value());
    Ok(parent.clipboard().set_content(Some(&data)).is_ok())
}

fn guarded<T>(request: &Presentation, run: impl FnOnce() -> T) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(run)).map_err(|_| {
        request.retired.store(true, Ordering::Release);
        "Linux editor panicked".into()
    })
}

pub(super) async fn serve(
    inbox: Option<Inbox>,
    parent: &Window,
    card: Rc<super::native::DialogSlot>,
) {
    let Some(mut inbox) = inbox else {
        return std::future::pending().await;
    };
    let foreground = inbox.foreground.clone();
    let update = move |window: &Window| {
        foreground.set(window.is_active() && window.is_mapped());
    };
    update(parent);
    parent.connect_is_active_notify(update.clone());
    parent.connect_map(update.clone());
    parent.connect_unmap(update);
    while let Some(notice) = inbox.requests.next().await {
        match notice {
            #[cfg(feature = "clipboard")]
            Notice::Write(owner, text) => {
                let active = owner.upgrade().is_some()
                    && parent.is_mapped()
                    && parent.is_active()
                    && !card.is_open();
                if let Some(request) = inbox.writer.begin(&text, active) {
                    let written = write_text(parent, &text).unwrap_or(false);
                    inbox.writer.finish(request, written);
                }
            }
            Notice::Open(request) => {
                let result = inbox.show(parent, &card, &request).await;
                request.finish(result);
            }
            Notice::Cancel(_) => {}
        }
    }
    std::future::pending().await
}

struct Dialog(Window);

impl Dialog {
    fn new(parent: &Window, editor: &Editor<Json>) -> Self {
        let window = Window::builder()
            .title(&editor.title)
            .modal(true)
            .transient_for(parent)
            .destroy_with_parent(true)
            .default_width(480)
            .default_height(540)
            .child(&editor.content)
            .build();
        Self(window)
    }

    async fn choose(&self) -> bool {
        let bar = gtk4::HeaderBar::builder().show_title_buttons(false).build();
        let cancel = gtk4::Button::with_label("Cancel");
        let done = gtk4::Button::with_label("Done");
        done.add_css_class("suggested-action");
        bar.pack_start(&cancel);
        bar.pack_end(&done);
        self.0.set_titlebar(Some(&bar));

        let (sender, receive) = futures_channel::oneshot::channel();
        let reply = Rc::new(std::cell::Cell::new(Some(sender)));
        let send = move |accepted| {
            if let Some(sender) = reply.take() {
                let _ = sender.send(accepted);
            }
        };
        for (button, accepted) in [(done, true), (cancel, false)] {
            let send = send.clone();
            button.connect_clicked(move |_| {
                send(accepted);
            });
        }
        let keys = gtk4::EventControllerKey::new();
        let escape = send.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gtk4::gdk::Key::Escape {
                escape(false);
                return gtk4::glib::Propagation::Stop;
            }
            gtk4::glib::Propagation::Proceed
        });
        self.0.add_controller(keys);
        self.0.connect_close_request(move |_| {
            send(false);
            gtk4::glib::Propagation::Stop
        });
        self.0.present();
        receive.await == Ok(true)
    }
}

impl Drop for Dialog {
    fn drop(&mut self) {
        self.0.destroy();
    }
}
