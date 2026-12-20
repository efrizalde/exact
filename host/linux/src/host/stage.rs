//! Presentation and retired frame storage for one session (LLP 1231).
use super::*;

impl<
        C: Calls,
        H: Http,
        const DATA: bool,
        const EDITS: bool,
        const ROUTES: bool,
        const SELECT: u32,
    > Host<C, H, DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    /// Register this session with the app before opening its URL.
    pub fn boot_window(
        app: &Arc<ExactApp>,
        id: u64,
        url: &str,
        backends: (C, H),
        size: (u32, u32),
        links: Links,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::boot_window_measured(
            app,
            (id, url),
            backends,
            size,
            links,
            wake,
            Box::new(font::Measurer),
        )
    }

    pub fn boot_window_measured(
        app: &Arc<ExactApp>,
        (id, url): (u64, &str),
        backends: (C, H),
        size: (u32, u32),
        links: Links,
        wake: impl Fn() + Send + Sync + 'static,
        platform: Box<dyn exact_scene::text::StyledPlatform>,
    ) -> Result<Self, String> {
        let mut host = Self::start_measured(
            app.plan(),
            (id, url, |engine| {
                engine.attach_app(app.clone(), id == 1, wake)
            }),
            backends.0,
            backends.1,
            size,
            links,
            platform,
        )?;
        host.settle()?;
        Ok(host)
    }

    pub(super) fn painted_focus(&self) -> (Option<u32>, Option<u32>) {
        let field = self.focus.filter(|&focus| self.editable(focus));
        let ring = self.focus.filter(|_| self.ring).or(field);
        (ring, field.filter(|_| self.keys == Keys::Keyboard))
    }

    /// Paint the session as it stands. The frame takes input once it is presented. The
    /// focus is shown where a key put it; where a pointer put it, only a field shows it.
    pub fn stage(&self) -> Painted {
        self.stage_with(|_, _, _| false)
    }

    pub fn root_string(&self, name: &str) -> Option<&str> {
        self.engine.slot_by_name(name)?.as_str()
    }

    /// An action can retire a control while its last frame still awaits presentation.
    pub fn live_generation(&self, node: u32) -> Option<u32> {
        self.engine.node_generation(node)
    }

    /// A platform that returns true for a node draws its face over the frame.
    pub fn stage_with(&self, native: impl FnMut(u32, Kind, Rect) -> bool) -> Painted {
        self.stage_in(Vec::new(), native)
    }

    /// Paint into retired storage. The displayed pixels and input targets stay live.
    pub fn stage_in(
        &self,
        pixels: Vec<u32>,
        mut native: impl FnMut(u32, Kind, Rect) -> bool,
    ) -> Painted {
        self.stage_native(pixels, &mut native, |_| Effect::default())
    }

    pub fn stage_native(
        &self,
        pixels: Vec<u32>,
        native: &mut impl crate::paint::Native,
        effect: impl Fn(u32) -> Effect,
    ) -> Painted {
        self.stage_native_layers::<false>(pixels, native, None, effect)
    }

    pub fn stage_native_layers<const HARDWARE: bool>(
        &self,
        pixels: Vec<u32>,
        native: &mut impl crate::paint::Native,
        batch: Option<&mut Vec<crate::paint::Quad>>,
        effect: impl Fn(u32) -> Effect,
    ) -> Painted {
        paint_with::<HARDWARE>(
            &self.view(),
            &self.navigation,
            Default::default(),
            None,
            pixels,
            native,
            batch,
            &effect,
            None,
        )
    }

    /// The presenter must draw the returned batch over the base frame, including on expose.
    pub fn stage_quads(&self, pixels: Vec<u32>, quads: &mut Vec<crate::paint::Quad>) -> Painted {
        self.stage_effects(pixels, quads, |_| Effect::default())
    }

    /// Only for a presenter that samples the offsets on every committed turn.
    pub fn project_positions(&mut self) -> Option<()> {
        self.engine.project_positions()
    }

    pub fn presentation_offsets(&self) -> Option<(u64, &[(u32, i16, i16)])> {
        self.engine.presentation_offsets()
    }

    /// Paint a sample of this snapshot, including its input targets, without a layout edit.
    pub fn stage_effects(
        &self,
        pixels: Vec<u32>,
        quads: &mut Vec<crate::paint::Quad>,
        effect: impl Fn(u32) -> Effect,
    ) -> Painted {
        self.stage_layers::<false>(pixels, quads, effect)
    }

    /// Draw without native controls or per-frame effects. Only a presented
    /// frame of this revision can supply offscreen input targets.
    pub fn stage_static_layers<const HARDWARE: bool>(
        &self,
        pixels: Vec<u32>,
        quads: &mut Vec<crate::paint::Quad>,
    ) -> Painted {
        let previous = self.presented.as_ref().filter(|_| self.unshown.is_none());
        crate::paint::paint_static::<HARDWARE>(
            &self.view(),
            &self.navigation,
            pixels,
            quads,
            previous,
        )
    }

    /// With a hardware clear, a nonempty batch carries only the dimensions
    /// of its base. An empty batch always carries the complete CPU image.
    pub fn stage_layers<const HARDWARE: bool>(
        &self,
        pixels: Vec<u32>,
        quads: &mut Vec<crate::paint::Quad>,
        effect: impl Fn(u32) -> Effect,
    ) -> Painted {
        self.stage_native_layers::<HARDWARE>(pixels, &mut |_, _, _| false, Some(quads), effect)
    }

    /// Hold the applied snapshot while a display owns the staged frame.
    /// Timers and deliveries can still run, even when a hidden window stops drawing.
    pub fn hold_presentation(&mut self) {
        self.awaiting_display = true;
        self.stale = false;
    }

    /// A guarded reset can retire a hidden frame that GTK will never paint.
    #[cfg(all(target_os = "linux", feature = "commands"))]
    pub(crate) fn revoke_presentation(&mut self) -> Result<(), String> {
        self.cancel_height()?;
        self.presented = None;
        self.editor = None;
        self.blur = None;
        self.scroll.clear();
        self.typed.clear();
        self.menus.dismiss(0);
        self.focus = None;
        // An applied revision may still be waiting for its first staging.
        // Refuse that revision too. Its controls refer to the previous visit.
        self.awaiting_display = false;
        if let Some(revision) = self.unshown.take() {
            if self.engine.refuse(self.acknowledgement(revision)) != Verdict::Accepted {
                return Err("Unable to retire the guarded window revision".into());
            }
        }
        self.settle()?;
        Ok(())
    }

    pub(crate) fn view(&self) -> View<'_> {
        let (focus, caret) = self.painted_focus();
        View {
            snapshot: &self.snapshot,
            companion: &self.companion,
            menus: Some(&self.menus),
            scroll: &self.scroll,
            focus,
            caret,
            typed: &self.typed,
            pictures: &self.given,
            vectors: &self.given_vectors,
            caret_at: caret
                .and_then(|node| self.selection.get(&node).map(|&[_, end]| end as usize)),
            selection: caret
                .and_then(|node| self.selection(node))
                .map(|[start, end]| (start as usize, end as usize)),
            composition: caret.and_then(|node| self.composition(node)),
            size: self.size,
        }
    }

    /// `painted` has been handed to the display: input is aimed at it from now on. The
    /// revision it shows is acknowledged, and what the session changed while the frame
    /// was on its way is applied, for the next frame.
    pub fn present(&mut self, painted: Painted) -> Result<(), String> {
        self.present_recycling(painted).map(drop)
    }

    /// Present and give the caller the pixels of the frame this one replaced.
    pub fn present_recycling(&mut self, painted: Painted) -> Result<Vec<u32>, String> {
        let previous = self.presented.replace(painted);
        let held = std::mem::take(&mut self.awaiting_display);
        self.stale &= held;
        let revision = self.unshown.take();
        if let Some(revision) = revision {
            self.engine.acknowledge(self.acknowledgement(revision));
        }
        if held || revision.is_some() {
            self.settle()?;
        }
        Ok(previous.map(|old| old.frame.pixels).unwrap_or_default())
    }

    /// Paint and present in one step, where nothing is between the two: a test, or a
    /// frame written to a file.
    pub fn frame(&mut self) -> Result<&Frame, String> {
        let staged = self.stage();
        self.present(staged)?;
        Ok(&self
            .presented
            .as_ref()
            .expect("a frame was just presented")
            .frame)
    }
}

#[test]
fn seeded_image_result_must_match_the_mounted_source() {
    let plan = contract::compile(
        r#"component App:
  state status = "waiting"
  action loaded:
    status = "ready"
  action failed(reason: string):
    status = reason
  view:
    column:
      image "assets/current.png" width=40 height=20 load=loaded error=failed
      text status testId="status"
"#,
    )
    .unwrap();
    let mut host: Host = Host::boot_product(
        plan,
        "/",
        (),
        (),
        (360, 240),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    host.frame().unwrap();
    let row = host.engine.image_and_vector_rows().unwrap().0.remove(0);
    assert!(row.observes_result);
    let generation = host.engine.node_generation(row.node).unwrap();
    let mut stale = row.clone();
    stale.source = "assets/old.png".into();
    host.engine
        .terminal_image_result(&stale, generation, true)
        .unwrap();
    host.engine
        .terminal_image_result(&row, generation.wrapping_add(1), false)
        .unwrap();
    host.settle().unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("status").as_deref(), Some("waiting"));
    host.engine
        .terminal_image_result(&row, generation, false)
        .unwrap();
    host.settle().unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("status").as_deref(), Some("error"));
}

// A field posts its whole value on each edit, even before the next frame.
#[test]
fn edits_keep_only_the_last_turn_while_a_frame_waits() {
    use exact_engine_api::Engine;
    let source = r#"component App
  state name = ""
  action rename(v: string)
    name = v
  view
    column
      input value=name input=rename testId="name" aria-label="Name"
      text name testId="shown"
"#;
    let mut host = Host::boot(contract::compile(source).unwrap(), "/", (), (), (250, 200)).unwrap();
    host.frame().unwrap();
    let field = host.find("name").unwrap();
    for text in ["A", "A🦊", "A🦊B", "A🦊"] {
        let before = host.engine.next_turn_index();
        host.enter(field, text.into()).unwrap();
        assert!(host.engine.next_turn_index() > before);
        assert_eq!(host.engine.turns(0).len(), 1);
        assert_eq!(host.field_text(field), text);
    }
    assert_eq!(host.text("shown").as_deref(), Some("A"));
    host.frame().unwrap();
    assert_eq!(host.text("shown").as_deref(), Some("A🦊"));
}
