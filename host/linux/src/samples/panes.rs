//! Select local controls from the application registry. Untrusted data carries no factory.
use super::*;
use exact_core_plan::remote::{Content, Site};
use exact_linux::desktop::regions::{Pane, Projection, Registry};
use exact_sdui_server::assistant;
use gtk4::{accessible::Property, Entry, Widget};
use std::{cell::RefCell, rc::Rc};

impl Registry for service::Service {
    fn sites(&self) -> &[Site] {
        &self.sites
    }

    fn projection(&self, site: usize, content: Content<'_>) -> Projection {
        let dir = self.dir.clone();
        let data = self.receipts.lock().unwrap();
        match (site, content) {
            (0, Content::Screen { handle }) => Projection {
                create: Box::new(Feed::open),
                frame: data.lookup(handle),
            },
            (1, Content::Widget { row }) => Projection {
                create: Box::new(move || Loan::open(dir.clone())),
                frame: data.loan.clone().filter(|_| row == Some("calculator")),
            },
            _ => unreachable!("resolved registry and live site disagree"),
        }
    }
}

pub(super) fn pane(region: &Region) -> Widget {
    let edge = &region.root;
    edge.set_margin_start(12);
    edge.set_margin_end(12);
    edge.set_margin_top(6);
    edge.set_margin_bottom(6);
    gtk4::ScrolledWindow::builder()
        .child(&region.root)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .build()
        .upcast()
}

struct Feed {
    host: WidgetHost,
    screen: RemoteRegion,
    view: Region,
    root: Widget,
    editor: Option<Entry>,
}

fn assistant_region() -> RemoteRegion {
    let manifest = assistant::manifest();
    RemoteRegion::new(
        SubArenaId(1),
        manifest.envelope_digest(),
        manifest.components.into_iter().map(|c| c.name),
        manifest.server_actions,
    )
}

impl Feed {
    fn open() -> Box<dyn Pane> {
        let screen = assistant_region();
        let view = Region::new();
        Box::new(Self {
            host: WidgetHost::new(1),
            screen,
            editor: None,
            root: pane(&view),
            view,
        })
    }
}

impl Pane for Feed {
    fn widget(&self) -> Widget {
        self.root.clone()
    }

    fn present(&mut self, revision: u64, data: &[u8]) -> bool {
        let old = &self.screen.projected.nodes;
        let structure = |nodes: &[exact_sdui_host::ProjectedNode]| {
            nodes
                .iter()
                .map(|n| (n.node_idx, n.parent_idx, n.semantic_tag, n.island.clone()))
                .collect::<Vec<_>>()
        };
        let before = structure(old);
        if self
            .host
            .feed_screen(&mut self.screen, revision, data)
            .is_err()
            || self.host.acknowledge_committed_revision().is_none()
        {
            return false;
        }
        let scene = &self.screen.projected;
        if before == structure(&scene.nodes) {
            return self.view.update(scene, None).is_ok();
        }
        let mut previous = self.editor.take();
        let restore = previous.as_ref().and_then(|field| {
            let focus = field.root()?.focus()?;
            (focus.is_ancestor(field) || focus == *field)
                .then(|| (field.position(), field.selection_bounds()))
        });
        self.view.mount_controls(
            scene,
            |component, key| {
                if (component, key) != ("NoteComposer", "header") {
                    return region::Island::Button("Unavailable".into());
                }
                let field = previous.take().unwrap_or_else(|| {
                    let field = Entry::builder().placeholder_text("Write a note").build();
                    field.update_property(&[Property::Label("Note draft")]);
                    field
                });
                self.editor = Some(field.clone());
                region::Island::Editor(field)
            },
            |_| {},
        );
        if let (Some((caret, bounds)), Some(field)) = (restore, &self.editor) {
            field.grab_focus();
            let anchor = bounds.map_or(caret, |(a, b)| if a == caret { b } else { a });
            field.select_region(anchor, caret);
        }
        true
    }
}

pub(super) struct Loan {
    dir: std::path::PathBuf,
    view: Rc<RefCell<Region>>,
    root: Widget,
}
impl Loan {
    pub(super) fn open(dir: std::path::PathBuf) -> Box<dyn Pane> {
        let view = Region::new();
        Box::new(Self {
            root: pane(&view),
            dir,
            view: Rc::new(RefCell::new(view)),
        })
    }
}

fn redraw(loan: &WidgetRegion, view: &Region) -> Result<(), String> {
    let chart = loan
        .lower_charts(drawing::WIDTH, drawing::HEIGHT)
        .map_err(error)?
        .into_iter()
        .next();
    view.update(&loan.projected, chart)
}

impl Pane for Loan {
    fn widget(&self) -> Widget {
        self.root.clone()
    }

    fn present(&mut self, _revision: u64, data: &[u8]) -> bool {
        let path = self.dir.join("widget-ledger");
        let mut host = WidgetHost::with_quarantine_path(2, path);
        let Ok(loan) = mounted(&mut host, 2, data) else {
            return false;
        };
        if !matches!(loan.state, WidgetRenderState::Mounted { .. }) {
            return false;
        }
        let weak = Rc::downgrade(&self.view);
        let state = Rc::new(RefCell::new((host, loan)));
        let model = state.clone();
        self.view.borrow_mut().mount(
            &model.borrow().1.projected,
            |_, _| String::new(),
            move |event| {
                let Input::Slide(cell, value) = event else {
                    return;
                };
                let Some(view) = weak.upgrade() else { return };
                let (host, loan) = &mut *state.borrow_mut();
                if loan
                    .set_cell(host, cell, ScalarValue::Number(value))
                    .is_ok()
                {
                    host.acknowledge_committed_revision();
                    let _ = redraw(loan, &view.borrow());
                }
            },
        );
        let ready = redraw(&model.borrow().1, &self.view.borrow()).is_ok();
        ready
    }
}

#[test]
fn seeded_assistant_refuses_another_registry_and_a_partial_refresh() {
    let mut host = WidgetHost::new(1);
    let mut feed = assistant_region();
    let initial = assistant::stream("Recent", 1);
    host.feed_screen(&mut feed, 1, &initial).unwrap();
    host.acknowledge_committed_revision().unwrap();
    let accepted = feed.projected.clone();
    let next = assistant::stream("Recent", 2);
    let other = exact_sdui_server::demo::build_screen_x3rs_stream("overview", 2, 0, false, None, 2);
    for (revision, rejected) in [(2, &other[..]), (3, &next[..next.len() - 1])] {
        assert!(host.feed_screen(&mut feed, revision, rejected).is_err());
        assert_eq!(feed.projected, accepted);
        assert!(host.acknowledge_committed_revision().is_none());
    }
    host.feed_screen(&mut feed, 4, &next).unwrap();
    assert_ne!(feed.projected, accepted);
}
