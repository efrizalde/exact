//! Observe native drag motion without taking the drop from the target.
use super::*;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Hover {
    drop: Option<gdk::Drop>,
    point: (f64, f64),
    dwell: Option<Dwell<(Target, SpringLink)>>,
}

struct Dwell<T> {
    link: T,
    since: Instant,
    opening: Option<Arc<Permission>>,
}

impl<T> Drop for Dwell<T> {
    fn drop(&mut self) {
        if let Some(grant) = &self.opening {
            grant.cancel();
        }
    }
}

fn sample<T: PartialEq>(
    dwell: &mut Option<Dwell<T>>,
    hit: Option<T>,
    now: Instant,
    delay: Duration,
) -> Option<Arc<Permission>> {
    if dwell.as_ref().map(|d| &d.link) != hit.as_ref() {
        *dwell = hit.map(|link| Dwell {
            link,
            since: now,
            opening: None,
        });
        return None;
    }
    let current = dwell.as_mut()?;
    if current.opening.is_some() || now.duration_since(current.since) < delay {
        return None;
    }
    let grant = Arc::new(Permission::default());
    current.opening = Some(grant.clone());
    Some(grant)
}

impl Hover {
    pub(super) fn leave(&mut self, drop: &gdk::Drop) {
        if self.drop.as_ref() == Some(drop) {
            *self = Self::default();
        }
    }
}

fn supported(drop: &gdk::Drop) -> bool {
    let formats = drop.formats();
    formats.contains_type(String::static_type())
        || formats.contains_type(gdk::FileList::static_type())
        || formats.mime_types().iter().any(|mime| {
            matches!(
                mime.split(';').next(),
                Some(
                    "text/plain"
                        | "text/html"
                        | "text/uri-list"
                        | "image/png"
                        | "image/jpeg"
                        | "image/tiff"
                        | "application/vnd.portal.filetransfer"
                        | "application/vnd.portal.files"
                )
            )
        })
}

impl Display {
    pub(super) fn stop_spring(&self, drag: &gdk::Drag) {
        let mut hover = self.spring.borrow_mut();
        if hover.drop.as_ref().and_then(|d| d.drag()).as_ref() == Some(drag) {
            *hover = Hover::default();
        }
    }

    fn over_link(&self, root: &Widget, x: f64, y: f64) -> Option<(Target, SpringLink)> {
        let sites = self.sites.borrow();
        let (i, widget) = Self::hits(&sites, root, x, y)
            .into_iter()
            .find(|(i, _)| sites[*i].site.spring.is_some())?;
        let hit = &sites[i];
        let p = root.compute_point(&widget, &Point::new(x as f32, y as f32))?;
        if !hit.enabled
            || !widget.is_sensitive()
            || !widget.can_target()
            || !widget.contains(p.x().into(), p.y().into())
        {
            return None;
        }
        Some((hit.target, hit.site.spring.clone()?))
    }

    fn check_spring(&self, root: &Widget, drop: &gdk::Drop) {
        let mut hover = self.spring.borrow_mut();
        let (x, y) = hover.point;
        let hit = self.over_link(root, x, y);
        let ms = root.settings().gtk_long_press_time();
        let Some(open) = sample(
            &mut hover.dwell,
            hit,
            Instant::now(),
            Duration::from_millis(ms.into()),
        ) else {
            return;
        };
        let Some(dwell) = &hover.dwell else { return };
        let (target, link) = &dwell.link;
        let id = self
            .held
            .borrow()
            .as_ref()
            .filter(|h| h.pending.is_none() && drop.drag().as_ref() == Some(&h.drag))
            .map(|h| h.id);
        self.send(Event::Spring {
            id,
            frame: self.frame.get(),
            target: *target,
            link: link.clone(),
            open,
        });
    }

    pub(super) fn observe(self: &Rc<Self>, root: &gtk4::Overlay) {
        let motion = gtk4::DropControllerMotion::new();
        motion.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let ui = self.clone();
        motion.connect_motion(move |controller, x, y| {
            let (Some(drop), Some(root)) = (controller.drop(), controller.widget()) else {
                return;
            };
            let fresh = {
                let mut hover = ui.spring.borrow_mut();
                let fresh = hover.drop.as_ref() != Some(&drop);
                if fresh {
                    *hover = Hover::default();
                    if !supported(&drop) {
                        return;
                    }
                    hover.drop = Some(drop.clone());
                }
                hover.point = (x, y);
                fresh
            };
            ui.check_spring(&root, &drop);
            if fresh {
                let ui = ui.clone();
                root.add_tick_callback(move |root, _| {
                    if ui.spring.borrow().drop.as_ref() != Some(&drop) {
                        return glib::ControlFlow::Break;
                    }
                    ui.check_spring(root, &drop);
                    glib::ControlFlow::Continue
                });
            }
        });
        let ui = self.clone();
        motion.connect_leave(move |_| *ui.spring.borrow_mut() = Hover::default());
        root.add_controller(motion);

        // A child can consume the release without sending a motion leave.
        let edge = gtk4::EventControllerLegacy::new();
        edge.set_propagation_phase(gtk4::PropagationPhase::Capture);
        let ui = self.clone();
        edge.connect_event(move |_, event| {
            if event.event_type() == gdk::EventType::DropStart {
                if let Some(drop) = event.downcast_ref::<gdk::DNDEvent>().and_then(|e| e.drop()) {
                    ui.spring.borrow_mut().leave(&drop);
                }
            }
            glib::Propagation::Proceed
        });
        root.add_controller(edge);
    }
}

#[test]
fn seeded_transfer_hover_tracks_the_exact_path_and_withdraws_on_leave() {
    let start = Instant::now();
    let delay = Duration::from_millis(400);
    let mut state = None;
    let mut hit = |ms, path| sample(&mut state, path, start + Duration::from_millis(ms), delay);
    assert!(hit(0, Some("/caf\u{e9}")).is_none());
    let next = Some("/cafe\u{301}");
    assert!(hit(390, next).is_none());
    assert!(hit(400, next).is_none());
    let first = hit(790, next).unwrap();
    assert!(hit(1290, next).is_none());
    assert!(hit(1310, None).is_none());
    assert!(!first.claim());
    assert!(hit(1320, next).is_none());
    let second = hit(1720, next).unwrap();
    assert!(second.claim());
    assert!(!second.claim());
}
