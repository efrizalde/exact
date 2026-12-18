//! Mount the engine's pane groups in native GTK splitters. Only the bound
//! ranges can change authored widths (LLP 1231.000 D25).
use super::*;
use api::workspace::Layout;
use exact_core_engine::forms::{ControlEdit, FormState};
use gtk4::Paned;

const EDITOR: i32 = 420;

// A narrow window borrows from the pane next to the editor first.
fn fit(widths: &mut [i32], minima: &[i32], available: i32) {
    let mut deficit = widths.iter().sum::<i32>() + EDITOR - available;
    for (width, min) in widths.iter_mut().zip(minima).rev() {
        let reduce = deficit.clamp(0, *width - min);
        *width -= reduce;
        deficit -= reduce;
    }
}

#[derive(Clone, Copy)]
struct Binding {
    target: Target,
    value: i32,
    min: i32,
    max: i32,
    enabled: bool,
}

impl Binding {
    fn read(control: &Control) -> Result<Self, String> {
        let Some(FormState::Range {
            value, min, max, ..
        }) = control.form.as_deref()
        else {
            return Err("Missing Linux divider range".into());
        };
        if !(1.0..=16384.0).contains(min)
            || !(*min..=16384.0).contains(max)
            || [value, min, max].iter().any(|n| n.fract() != 0.)
        {
            return Err("Workspace pane widths must be positive whole pixels".into());
        }
        Ok(Self {
            target: control.target,
            value: *value as i32,
            min: *min as i32,
            max: *max as i32,
            enabled: control.enabled && !control.hidden,
        })
    }
}

struct Widths {
    available: i32,
    bindings: Vec<Binding>,
    preferred: Vec<i32>,
    defaults: Vec<i32>,
    input: Sender<Action>,
}

impl Widths {
    fn adjust(&self, i: usize, width: i32) {
        let binding = self.bindings[i];
        if binding.enabled && width != binding.value {
            let _ = self.input.send(Action::Control(
                binding.target,
                ControlEdit::Adjust {
                    value: f64::from(width),
                    commit: true,
                },
            ));
        }
    }

    fn moved(&mut self, i: usize, proposal: i32) -> i32 {
        let range = self.bindings[i];
        if !range.enabled {
            return range.value;
        }
        let others = self.bindings.iter().map(|b| b.value).sum::<i32>() - range.value;
        let limit = (self.available - others - EDITOR).clamp(range.min, range.max);
        let width = proposal.clamp(range.min, limit);
        self.preferred[i] = width;
        self.adjust(i, width);
        width
    }

    fn display(&mut self, bindings: Vec<Binding>, width: i32) {
        let first = self.preferred.is_empty();
        if first {
            self.defaults = bindings.iter().map(|b| b.value).collect();
            self.preferred.clone_from(&self.defaults);
        }
        let returning = self.bindings.is_empty();
        let enabled = self
            .bindings
            .iter()
            .zip(&bindings)
            .any(|(old, new)| !old.enabled && new.enabled);
        self.bindings = bindings;
        if returning || enabled || self.available != width {
            self.available = width;
            self.apply();
        }
    }

    fn apply(&self) {
        let mut fitted: Vec<_> = self
            .preferred
            .iter()
            .zip(&self.bindings)
            .map(|(w, b)| (*w).clamp(b.min, b.max))
            .collect();
        let minima: Vec<_> = self.bindings.iter().map(|b| b.min).collect();
        fit(&mut fitted, &minima, self.available);
        for (i, value) in fitted.into_iter().enumerate() {
            self.adjust(i, value);
        }
    }
}

#[derive(Clone)]
pub(super) struct Actions {
    editor: Rc<glib::WeakRef<Widget>>,
    widths: Rc<RefCell<Widths>>,
}

impl Actions {
    pub fn focus(&self) -> bool {
        self.editor.upgrade().is_some_and(|w| w.grab_focus())
    }

    pub fn available(&self) -> bool {
        self.editor.upgrade().is_some_and(|w| w.is_sensitive())
    }

    pub fn active(&self) -> bool {
        !self.widths.borrow().bindings.is_empty()
    }

    pub fn reset(&self) {
        let mut state = self.widths.borrow_mut();
        state.preferred = state.defaults.clone();
        state.apply();
    }
}

pub(super) struct Workspace {
    spec: Layout,
    columns: Vec<Fixed>,
    splits: Vec<Paned>,
    pub actions: Actions,
    targets: Vec<Target>,
}

impl Workspace {
    pub fn new(
        window: &Window,
        root: &Fixed,
        input: Sender<Action>,
        settings: &api::workspace::Workspace,
    ) -> Self {
        let size = &settings.window;
        window.set_default_size(size.width, size.height);
        window.set_size_request(size.min_width, size.min_height);
        let spec = settings.layout.clone();
        let columns: Vec<_> = spec
            .panes
            .iter()
            .map(|_| {
                let group = Fixed::new();
                group.set_overflow(gtk4::Overflow::Hidden);
                group
            })
            .collect();
        let widths = Rc::new(RefCell::new(Widths {
            available: 0,
            bindings: Vec::new(),
            preferred: Vec::new(),
            defaults: Vec::new(),
            input,
        }));
        let mut splits = Vec::new();
        let mut next: Widget = columns.last().unwrap().clone().upcast();
        for i in (0..spec.dividers.len()).rev() {
            let split = Paned::builder()
                .orientation(gtk4::Orientation::Horizontal)
                .accessible_role(gtk4::AccessibleRole::Group)
                .start_child(&columns[i])
                .end_child(&next)
                .resize_start_child(false)
                .resize_end_child(true)
                .shrink_start_child(true)
                .shrink_end_child(true)
                .build();
            let model = widths.clone();
            // The default one-pixel separator occupies the last pixel of the pane.
            split.connect_position_notify(move |paned| {
                let Ok(mut state) = model.try_borrow_mut() else {
                    return;
                };
                if state.bindings.is_empty() || !paned.is_mapped() {
                    return;
                }
                let width = state.moved(i, paned.position() + 1);
                if paned.position() != width - 1 {
                    paned.set_position(width - 1);
                }
            });
            next = split.clone().upcast();
            splits.push(split);
        }
        splits.reverse();
        root.put(&next, 0., 0.);
        Self {
            spec,
            columns,
            splits,
            actions: Actions {
                widths,
                editor: Rc::default(),
            },
            targets: Vec::new(),
        }
    }

    pub fn pane(&self, target: Target) -> Option<&Fixed> {
        self.targets
            .iter()
            .position(|t| *t == target)
            .map(|i| &self.columns[i])
    }

    pub fn observe(&self, c: &Control, widget: &Widget) {
        if !self.targets.is_empty()
            && c.meta.test_id.as_ref() == Some(&self.spec.document_field)
            && c.enabled
            && !c.hidden
        {
            let text: Widget =
                native::editor(widget).map_or_else(|| widget.clone(), |e| e.upcast());
            self.actions.editor.set(Some(&text));
        }
    }

    pub fn arrange(
        &mut self,
        mut controls: Vec<Control>,
        (width, height): (u32, u32),
        modal: bool,
    ) -> Result<Vec<Control>, String> {
        let find = |name: &str| {
            controls
                .iter()
                .find(|c| c.meta.test_id.as_deref() == Some(name))
                .ok_or_else(|| format!("The workspace is missing {name:?}"))
        };
        self.actions.editor.set(None);
        self.targets.clear();
        // A login page can replace the entire workspace. A partial set of
        // panes or dividers still has to fail the binding checks below.
        if !controls.iter().any(|c| {
            c.meta
                .test_id
                .as_ref()
                .is_some_and(|id| self.spec.panes.contains(id) || self.spec.dividers.contains(id))
        }) {
            self.actions.widths.borrow_mut().bindings.clear();
            self.splits[0].set_visible(false);
            return Ok(controls);
        }
        for name in &self.spec.panes {
            let pane = find(name)?;
            if pane.parent.is_some() || !pane.group {
                return Err("Workspace panes must be top-level columns".into());
            }
            self.targets.push(pane.target);
        }
        let mut bindings = Vec::new();
        for (id, split) in self.spec.dividers.iter().zip(&self.splits) {
            let control = find(id)?;
            let mut binding = Binding::read(control)?;
            binding.enabled &= !modal;
            bindings.push(binding);
            split.update_property(&[
                Property::Label(&control.name),
                Property::KeyShortcuts("F8"),
                Property::ValueNow(f64::from(binding.value)),
                Property::ValueMin(f64::from(binding.min)),
                Property::ValueMax(f64::from(binding.max)),
                Property::ValueText(&format!("{} px", binding.value)),
            ]);
        }
        let mut state = self.actions.widths.borrow_mut();
        state.display(bindings, width as i32);
        self.splits[0].set_visible(true);
        self.splits[0].set_size_request(width as i32, height as i32);
        for (split, range) in self.splits.iter().zip(&state.bindings) {
            if split.position() != range.value - 1 {
                split.set_position(range.value - 1);
            }
        }
        controls.retain(|c| {
            !self.targets.contains(&c.target)
                && !state.bindings.iter().any(|b| b.target == c.target)
        });
        Ok(controls)
    }
}

#[test]
fn seeded_small_windows_keep_editor_space_without_overwriting_user_widths() {
    let preferred = [320, 410];
    let mut current = preferred;
    fit(&mut current, &[184, 214], 1000);
    assert_eq!(current, [320, 260]);
    fit(&mut current, &[184, 214], 820);
    assert_eq!(current, [186, 214]);
    fit(&mut current, &[184, 214], 792);
    assert_eq!(current, [184, 214]);
    let mut restored = preferred;
    fit(&mut restored, &[184, 214], 1160);
    assert_eq!(restored, preferred);
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_guarded_workspace_leaves_a_signed_out_screen_without_dividers() {
    let settings = serde_json::from_value(serde_json::json!({
        "window": {"width":900,"height":720,"minWidth":820,"minHeight":540},
        "layout": {"panes":["left","right"],"dividers":["divider"],
                   "documentField":"body","documentTitle":"title","rows":"rows"}
    }))
    .unwrap();
    let mut workspace = Workspace::new(
        &new_window("Workspace"),
        &Fixed::new(),
        mpsc::channel().0,
        &settings,
    );
    let mut widths = workspace.actions.widths.borrow_mut();
    widths.display(
        vec![Binding {
            target: Target {
                visit: 1,
                node: 1,
                generation: 1,
            },
            value: 240,
            min: 140,
            max: 360,
            enabled: true,
        }],
        900,
    );
    drop(widths);
    workspace.arrange(Vec::new(), (900, 720), false).unwrap();
    assert!(!workspace.splits[0].is_visible());
    assert!(workspace.actions.widths.borrow().bindings.is_empty());
}
