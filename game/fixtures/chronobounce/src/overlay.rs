//! `exact-gpu-painter` Slice 2 + `exact-game-os-text` native GPU overlay for ChronoBounce.
//!
//! Renders the live deterministic ricochet puzzle onto the mounted `picture` texture:
//! - Deep midnight arena grid + glowing boundary frame
//! - Aim trajectory vector line from `(0, -4)` along `AimState.angle_rad`
//! - Three glowing bumpers with render-only hit-pulse decay on `bumper_hits` increments
//! - Five crystal chimes (bright cyan rings when unhit, golden halo rings when struck)
//! - Neon orb + bounded 24-point render-only trail history (cleared on reset/rewind)
//! - Upper-mid frosted GPU two-pass separable Gaussian blur pill (`PaintList::blur_rect`)
//!   positioned cleanly clear of the top and bottom Contract HUD bars
//! - Live `EXGL` v3 OS-shaped typography + OS color emoji (`encode_exgl_v3` -> `decode_exgl`
//!   -> `PaintList::glyph_doc`) via `OsGlyphEngine` (CoreText on Apple, `ExactWorldGlyphs`
//!   JNI bridge on Android, deterministic fallback elsewhere)
//!
//! All shader selection keys come strictly from the baked `EXGSKEY1` bundle; when `on_shaders`
//! receives `keys: None` (headless / `NullDevice` mounts), the overlay succeeds cleanly as a
//! no-op without failing.
#![forbid(unsafe_code)]

use crate::{
    AimState, Bumper, Chime, Orb, ScoreV2, ARENA_HALF, BALL_RADIUS, BUMPER_RADIUS, CHIME_RADIUS,
};
use exact_game_core::math::{sin_cos, Vec2};
use exact_game_core::Sim;
use exact_game_host::{Format, Frame, Handle, OsTextBridge, Refusal, Reply, Texture};
use exact_game_hosted::FrameOverlay;
use exact_game_os_text::OsGlyphEngine;
use exact_game_render_core::{Selection, ShaderKeys};
use exact_gpu_device::{self as d, Command, ShaderKey, SubmissionId, TextureView, VertexLayout};
use exact_gpu_painter::{
    decode_exgl, encode_exgl_v3, vertex_layout as painter_vertex_layout, Color, CompositeOp,
    FillRule, LineCap, LineJoin, OverlayReadback, PaintList, Painter, PainterCommand, Path, Replay,
    StrokeStyle, Transform, EXGL_DECO_UNDERLINE,
};
use std::collections::VecDeque;

/// Disjoint handle base well above `exact-game-render-core::HANDLE_BASE` (`1 << 20`).
const OVERLAY_HANDLE_BASE: u32 = 0x2200_0000;
/// Disjoint handle base for `exact-gpu-painter`.
const PAINTER_HANDLE_BASE: u32 = 0x3200_0000;
/// Disjoint readback tag base for `Painter`'s 1-texel completion readback.
const PAINTER_FIRST_TAG: u64 = 0x1200_0000;
/// Maximum bounded render-only orb trail points.
const MAX_TRAIL_POINTS: usize = 24;

pub fn painter_selection() -> Selection {
    Selection {
        name: "chronobounce.painter".into(),
        words: vec![1],
    }
}

pub fn glyph_selection() -> Selection {
    Selection {
        name: "chronobounce.glyph".into(),
        words: vec![1],
    }
}

pub fn blur_selection() -> Selection {
    Selection {
        name: "chronobounce.blur".into(),
        words: vec![1],
    }
}

/// Vertex layout shared by `exact-gpu-painter`'s `PAINTER_WGSL` and `GLYPH_WGSL`.
pub fn painter_layout() -> VertexLayout {
    painter_vertex_layout()
}

/// Resolved baked shader keys for the three `exact-gpu-painter` Slice 2 modules.
#[derive(Clone, Copy, Debug)]
pub struct ChronoShaderKeys {
    pub painter: ShaderKey,
    pub glyph: ShaderKey,
    pub blur: ShaderKey,
}

impl ChronoShaderKeys {
    pub fn from_table(keys: &ShaderKeys) -> Result<Self, Refusal> {
        let get = |sel: Selection| -> Result<ShaderKey, Refusal> {
            keys.0.get(&sel).map(|row| row.key).ok_or_else(|| {
                Refusal(format!(
                    "chronobounce shader bundle missing selection `{}` {:?}",
                    sel.name, sel.words
                ))
            })
        };
        Ok(Self {
            painter: get(painter_selection())?,
            glyph: get(glyph_selection())?,
            blur: get(blur_selection())?,
        })
    }
}

struct ArenaSnapshot {
    score: ScoreV2,
    aim: AimState,
    orb: Orb,
    bumpers: Vec<Bumper>,
    chimes: Vec<Chime>,
}

impl ArenaSnapshot {
    fn from_sim(sim: &Sim) -> Self {
        let r = sim.world();
        let score = *r.resource::<ScoreV2>();
        let aim = *r.resource::<AimState>();
        let orb = r
            .query::<&Orb>()
            .iter()
            .next()
            .map(|(_, o)| *o)
            .unwrap_or_default();
        let bumpers = r.query::<&Bumper>().iter().map(|(_, b)| *b).collect();
        let chimes = r.query::<&Chime>().iter().map(|(_, c)| *c).collect();
        Self {
            score,
            aim,
            orb,
            bumpers,
            chimes,
        }
    }
}

/// Native GPU vector, frosted blur, and OS-glyph overlay for ChronoBounce.
pub struct ChronoOverlay {
    painter: Option<Painter>,
    readback: Option<Box<OverlayReadback>>,
    picture_view: Option<(Handle<Texture>, Handle<TextureView>)>,
    next_view_index: u32,
    glyphs: OsGlyphEngine,
    // Render-only animation state (never touches deterministic Sim).
    trail: VecDeque<Vec2>,
    last_orb_ticks: u16,
    last_bumper_hits: u32,
    last_shards: u16,
    bumper_pulse: f32,
    frames_encoded: u64,
}

impl Default for ChronoOverlay {
    fn default() -> Self {
        Self::new()
    }
}

impl ChronoOverlay {
    pub fn new() -> Self {
        Self {
            painter: None,
            readback: None,
            picture_view: None,
            next_view_index: OVERLAY_HANDLE_BASE + 16,
            glyphs: OsGlyphEngine::new(),
            trail: VecDeque::with_capacity(MAX_TRAIL_POINTS),
            last_orb_ticks: 0,
            last_bumper_hits: 0,
            last_shards: 0,
            bumper_pulse: 0.0,
            frames_encoded: 0,
        }
    }

    /// The host drains each replay before reading pixels or advancing time.
    pub fn for_readback() -> Self {
        Self {
            readback: Some(Box::default()),
            ..Self::new()
        }
    }

    pub fn glyph_backend_name(&self) -> &'static str {
        self.glyphs.backend_name()
    }

    fn ensure_picture_view(
        &mut self,
        picture: Handle<Texture>,
        frame: &mut Frame,
    ) -> Handle<TextureView> {
        if let Some((prev_tex, prev_view)) = self.picture_view {
            if prev_tex == picture {
                return prev_view;
            }
            if prev_tex.generation == picture.generation {
                frame.commands.push(Command::Destroy(
                    d::Kind::TextureView,
                    Handle::new(prev_view.index, prev_view.generation),
                ));
            }
        }
        let view = Handle::new(self.next_view_index, picture.generation);
        self.next_view_index = self.next_view_index.saturating_add(1);
        frame
            .commands
            .push(Command::CreateTextureView(view, picture));
        self.picture_view = Some((picture, view));
        view
    }

    fn update_render_state(&mut self, snap: &ArenaSnapshot) {
        // Detect reset or rewind (counter drop, shard jump, or orb recalled to rest).
        let rewound_or_reset = !snap.orb.active
            || snap.orb.ticks_flying < self.last_orb_ticks
            || snap.aim.bumper_hits < self.last_bumper_hits
            || snap.score.shards_carried != self.last_shards;
        if rewound_or_reset {
            self.trail.clear();
        }
        if snap.orb.active {
            let push_point = self.trail.back().is_none_or(|prev| {
                let dx = prev.x - snap.orb.pos.x;
                let dy = prev.y - snap.orb.pos.y;
                dx * dx + dy * dy >= 0.0025
            });
            if push_point {
                if self.trail.len() >= MAX_TRAIL_POINTS {
                    self.trail.pop_front();
                }
                self.trail.push_back(snap.orb.pos);
            }
        }
        if snap.aim.bumper_hits > self.last_bumper_hits {
            self.bumper_pulse = 1.0;
        } else {
            self.bumper_pulse = (self.bumper_pulse - 0.08).max(0.0);
        }
        self.last_orb_ticks = snap.orb.ticks_flying;
        self.last_bumper_hits = snap.aim.bumper_hits;
        self.last_shards = snap.score.shards_carried;
    }

    fn build_paint_list(&mut self, snap: &ArenaSnapshot, pixels: [u32; 2]) -> PaintList {
        let w = pixels[0].max(1) as f32;
        let h = pixels[1].max(1) as f32;
        let is_hidpi = pixels[0] >= 900 || pixels[1] > 1400;

        // Reserve top/bottom clearance for `apps/chronobounce/app.contract` HUD bars.
        let top_hud_clear = (h * 0.14).max(if is_hidpi { 180.0 } else { 66.0 });
        let bottom_hud_clear = (h * 0.14).max(if is_hidpi { 170.0 } else { 64.0 });
        let side_margin = (w * 0.06).max(16.0);

        // Upper-mid frosted status pill positioned safely below the top Contract HUD bar.
        let (head_px, sub_px, line_gap, pad_x, pad_y) = if is_hidpi {
            (24.0f32, 18.0f32, 6.0f32, 18u32, 12u32)
        } else {
            (15.0f32, 12.0f32, 4.0f32, 10u32, 8u32)
        };
        let remaining = snap.chimes.iter().filter(|c| !c.hit).count();
        let headline = format!(
            "⚡ COMBO x{} · SCORE {}",
            snap.score.combo, snap.score.points
        );
        let subline = format!(
            "⏪ SHARDS {} · CHIMES {}/5",
            snap.score.shards_carried, remaining
        );
        let doc = self.glyphs.shape_banner_doc(
            &[
                (&headline, head_px, true, 0xFFD8_7AFF, EXGL_DECO_UNDERLINE),
                (&subline, sub_px, false, 0x8CE8_FFFF, 0),
            ],
            line_gap,
        );
        let max_text_w = doc
            .lines
            .iter()
            .map(|l| l.used)
            .fold(0.0f32, f32::max)
            .ceil() as u32;
        let text_h = doc
            .lines
            .last()
            .map(|l| (l.origin_y + l.height).ceil() as u32)
            .unwrap_or(44);

        let pill_w = max_text_w
            .saturating_add(pad_x * 2 + 8)
            .clamp(
                if is_hidpi { 380 } else { 196 },
                if is_hidpi { 880 } else { 380 },
            )
            .min(pixels[0].saturating_sub(24).max(16));
        let pill_h = text_h
            .saturating_add(pad_y * 2)
            .clamp(
                if is_hidpi { 82 } else { 54 },
                if is_hidpi { 128 } else { 88 },
            )
            .min(pixels[1].saturating_sub(32).max(16));
        let pill_x = pixels[0].saturating_sub(pill_w) / 2;
        let pill_y = (top_hud_clear as u32).min(pixels[1].saturating_sub(pill_h + 8));

        // Center the square ricochet arena cleanly below the frosted pill and above bottom buttons.
        let arena_top = (pill_y + pill_h) as f32 + (h * 0.025).max(10.0);
        let arena_bottom = (h - bottom_hud_clear).max(arena_top + 64.0);
        let avail_w = (w - side_margin * 2.0).max(64.0);
        let avail_h = (arena_bottom - arena_top).max(64.0);
        let arena_px = avail_w.min(avail_h);
        let arena_left = (w - arena_px) * 0.5;
        let arena_cy = arena_top + avail_h * 0.5;
        let arena_top_sq = arena_cy - arena_px * 0.5;
        let scale = arena_px / (ARENA_HALF * 2.0);
        let to_px = |p: Vec2| -> (f32, f32) {
            (
                arena_left + (p.x + ARENA_HALF) * scale,
                arena_top_sq + (ARENA_HALF - p.y) * scale,
            )
        };

        let mut list = PaintList::default();
        let push_fill = |list: &mut PaintList, path: Path, color: Color| {
            list.0.push(PainterCommand::Fill {
                path,
                rule: FillRule::NonZero,
                transform: Transform::identity(),
                color,
                alpha: 1.0,
                op: CompositeOp::SourceOver,
            });
        };
        let push_stroke = |list: &mut PaintList, path: Path, width: f32, color: Color| {
            list.0.push(PainterCommand::Stroke {
                path,
                style: StrokeStyle {
                    width,
                    cap: LineCap::Round,
                    join: LineJoin::Round,
                    miter_limit: 4.0,
                },
                transform: Transform::identity(),
                color,
                alpha: 1.0,
                op: CompositeOp::SourceOver,
            });
        };

        // 1. Deep midnight arena field fill + subtle coordinate grid + glowing outer frame.
        push_fill(
            &mut list,
            Path::round_rect(arena_left, arena_top_sq, arena_px, arena_px, [14.0; 4]),
            Color {
                r: 10,
                g: 17,
                b: 34,
                a: 240,
            },
        );
        let grid_color = Color {
            r: 45,
            g: 86,
            b: 145,
            a: 80,
        };
        let mut grid_path = Path::new();
        for step in 1..10 {
            let offset = (step as f32 / 10.0) * arena_px;
            grid_path.move_to(arena_left + offset, arena_top_sq + 4.0);
            grid_path.line_to(arena_left + offset, arena_top_sq + arena_px - 4.0);
            grid_path.move_to(arena_left + 4.0, arena_top_sq + offset);
            grid_path.line_to(arena_left + arena_px - 4.0, arena_top_sq + offset);
        }
        push_stroke(&mut list, grid_path, 1.0, grid_color);

        // Soft outer glow halo + crisp midnight-cyan boundary frame.
        let frame_rect = Path::round_rect(arena_left, arena_top_sq, arena_px, arena_px, [14.0; 4]);
        push_stroke(
            &mut list,
            frame_rect.clone(),
            (arena_px * 0.018).clamp(4.0, 10.0),
            Color {
                r: 56,
                g: 168,
                b: 255,
                a: 70,
            },
        );
        push_stroke(
            &mut list,
            frame_rect,
            (arena_px * 0.007).clamp(2.0, 4.0),
            Color {
                r: 92,
                g: 196,
                b: 255,
                a: 235,
            },
        );

        // 2. Aim trajectory vector line from launcher (0, -4) along AimState.angle_rad.
        let launch_origin = Vec2::new(0.0, -4.0);
        let (sin_a, cos_a) = sin_cos(snap.aim.angle_rad);
        let aim_dir = Vec2::new(sin_a, cos_a);
        let aim_end = launch_origin + aim_dir * 3.8;
        let (lx, ly) = to_px(launch_origin);
        let (ax, ay) = to_px(aim_end);
        let mut aim_path = Path::new();
        aim_path.move_to(lx, ly);
        aim_path.line_to(ax, ay);
        push_stroke(
            &mut list,
            aim_path,
            (arena_px * 0.008).clamp(2.0, 4.5),
            Color {
                r: 255,
                g: 214,
                b: 102,
                a: if snap.orb.active { 110 } else { 225 },
            },
        );
        // Launcher anchor ring.
        push_stroke(
            &mut list,
            circle_path(lx, ly, (BALL_RADIUS * 1.45 * scale).max(6.0)),
            2.0,
            Color {
                r: 120,
                g: 210,
                b: 255,
                a: 180,
            },
        );

        // 3. Three glowing bumpers with render-only hit-pulse expansion.
        let pulse = self.bumper_pulse;
        let bumper_r_px = (BUMPER_RADIUS * scale).max(8.0);
        for b in &snap.bumpers {
            let (bx, by) = to_px(b.pos);
            let halo_r = bumper_r_px * (1.28 + 0.35 * pulse);
            push_fill(
                &mut list,
                circle_path(bx, by, halo_r),
                Color {
                    r: 255,
                    g: 80,
                    b: 205,
                    a: (70.0 + 115.0 * pulse) as u8,
                },
            );
            push_fill(
                &mut list,
                circle_path(bx, by, bumper_r_px),
                Color {
                    r: 176,
                    g: 58,
                    b: 224,
                    a: 245,
                },
            );
            push_stroke(
                &mut list,
                circle_path(bx, by, bumper_r_px),
                (arena_px * 0.008).clamp(2.0, 4.5),
                Color {
                    r: 255,
                    g: (160.0 + 95.0 * pulse) as u8,
                    b: 245,
                    a: 255,
                },
            );
        }

        // 4. Five crystal chimes (bright cyan rings when unhit, golden halo when struck).
        let chime_r_px = (CHIME_RADIUS * scale).max(7.0);
        for c in &snap.chimes {
            let (cx, cy) = to_px(c.pos);
            if c.hit {
                push_fill(
                    &mut list,
                    circle_path(cx, cy, chime_r_px * 1.38),
                    Color {
                        r: 255,
                        g: 209,
                        b: 102,
                        a: 85,
                    },
                );
                push_fill(
                    &mut list,
                    circle_path(cx, cy, chime_r_px * 0.72),
                    Color {
                        r: 255,
                        g: 220,
                        b: 120,
                        a: 245,
                    },
                );
                push_stroke(
                    &mut list,
                    circle_path(cx, cy, chime_r_px * 1.05),
                    (arena_px * 0.008).clamp(2.0, 4.0),
                    Color {
                        r: 255,
                        g: 242,
                        b: 180,
                        a: 255,
                    },
                );
            } else {
                push_fill(
                    &mut list,
                    circle_path(cx, cy, chime_r_px * 0.85),
                    Color {
                        r: 32,
                        g: 185,
                        b: 245,
                        a: 72,
                    },
                );
                push_stroke(
                    &mut list,
                    circle_path(cx, cy, chime_r_px),
                    (arena_px * 0.009).clamp(2.2, 4.5),
                    Color {
                        r: 72,
                        g: 238,
                        b: 255,
                        a: 245,
                    },
                );
                push_fill(
                    &mut list,
                    diamond_path(cx, cy, chime_r_px * 0.42),
                    Color {
                        r: 210,
                        g: 252,
                        b: 255,
                        a: 240,
                    },
                );
            }
        }

        // 5. Bounded 24-point render-only orb trail + glowing neon orb.
        if self.trail.len() >= 2 {
            let total = self.trail.len() as f32;
            for idx in 1..self.trail.len() {
                let (x0, y0) = to_px(self.trail[idx - 1]);
                let (x1, y1) = to_px(self.trail[idx]);
                let frac = idx as f32 / total;
                let mut seg = Path::new();
                seg.move_to(x0, y0);
                seg.line_to(x1, y1);
                push_stroke(
                    &mut list,
                    seg,
                    ((BALL_RADIUS * 1.15 * scale) * frac).max(2.0),
                    Color {
                        r: 90,
                        g: 235,
                        b: 255,
                        a: (frac * 200.0) as u8,
                    },
                );
            }
        }
        let (ox, oy) = to_px(snap.orb.pos);
        let orb_r_px = (BALL_RADIUS * scale).max(6.0);
        push_fill(
            &mut list,
            circle_path(ox, oy, orb_r_px * 1.65),
            Color {
                r: 72,
                g: 225,
                b: 255,
                a: 95,
            },
        );
        push_fill(
            &mut list,
            circle_path(ox, oy, orb_r_px),
            Color {
                r: 125,
                g: 245,
                b: 255,
                a: 255,
            },
        );
        push_fill(
            &mut list,
            circle_path(ox, oy, orb_r_px * 0.48),
            Color {
                r: 255,
                g: 255,
                b: 255,
                a: 255,
            },
        );

        // 6. Frosted GPU two-pass separable Gaussian blur pill + EXGL v3 OS-shaped glyphs.
        if pill_w >= 64 && pill_h >= 32 {
            list.blur_rect(
                pill_x,
                pill_y,
                pill_w,
                pill_h,
                5.0,
                Some(Color {
                    r: 12,
                    g: 22,
                    b: 48,
                    a: 155,
                }),
            );
        } else {
            push_fill(
                &mut list,
                Path::rect(pill_x as f32, pill_y as f32, pill_w as f32, pill_h as f32),
                Color {
                    r: 12,
                    g: 22,
                    b: 48,
                    a: 215,
                },
            );
        }
        push_stroke(
            &mut list,
            Path::round_rect(
                pill_x as f32,
                pill_y as f32,
                pill_w as f32,
                pill_h as f32,
                [12.0; 4],
            ),
            2.0,
            Color {
                r: 112,
                g: 210,
                b: 255,
                a: 225,
            },
        );
        let wire = encode_exgl_v3(&doc);
        if let Ok(decoded) = decode_exgl(&wire) {
            list.glyph_doc(
                [(pill_x + pad_x) as f32, (pill_y + pad_y) as f32],
                decoded,
                Color {
                    r: 238,
                    g: 248,
                    b: 255,
                    a: 255,
                },
            );
        }
        list
    }
}

impl FrameOverlay for ChronoOverlay {
    fn on_shaders(
        &mut self,
        format: Format,
        generation: u32,
        keys: Option<&ShaderKeys>,
    ) -> Result<(), Refusal> {
        if let Some((prev_tex, _)) = self.picture_view {
            if prev_tex.generation != generation {
                self.picture_view = None;
            }
        }
        if let Some(table) = keys {
            let resolved = ChronoShaderKeys::from_table(table)?;
            let painter = Painter::new(
                resolved.painter,
                PAINTER_HANDLE_BASE,
                SubmissionId(PAINTER_FIRST_TAG),
            )
            .with_target_format(format)
            .with_glyph_shader(resolved.glyph)
            .with_blur_shader(resolved.blur);
            self.painter = Some(painter);
        } else if let Some(painter) = self.painter.as_mut() {
            painter.reset_for_generation();
        }
        Ok(())
    }

    fn on_frame(
        &mut self,
        sim: &Sim,
        picture: Handle<Texture>,
        pixels: [u32; 2],
        generation: u32,
        _format: Format,
        frame: &mut Frame,
    ) -> Result<(), Refusal> {
        if self
            .readback
            .as_deref()
            .is_some_and(OverlayReadback::pending)
        {
            return Err(Refusal("finish the pending overlay first".into()));
        }
        let snap = ArenaSnapshot::from_sim(sim);
        self.update_render_state(&snap);

        if self.painter.is_some() {
            let picture_view = self.ensure_picture_view(picture, frame);
            let list = self.build_paint_list(&snap, pixels);
            if let Some(readback) = &mut self.readback {
                readback
                    .begin(picture, picture_view, pixels, &list, &mut self.glyphs)
                    .map_err(Refusal)?;
                self.continue_frame(generation, frame)?;
            } else if let Some(painter) = self.painter.as_mut().filter(|p| p.can_encode()) {
                let mut replay = Replay::new_with_rasterizer(
                    picture,
                    picture_view,
                    pixels[0],
                    pixels[1],
                    &list,
                    &mut self.glyphs,
                );
                painter
                    .encode_step(generation, &mut replay, frame)
                    .map_err(|e| Refusal(format!("chronobounce painter encode failed: {e}")))?;
            }
        }
        self.frames_encoded = self.frames_encoded.saturating_add(1);
        Ok(())
    }

    fn continue_frame(&mut self, generation: u32, frame: &mut Frame) -> Result<bool, Refusal> {
        let Some(readback) = &mut self.readback else {
            return Ok(false);
        };
        let painter = self
            .painter
            .as_mut()
            .ok_or_else(|| Refusal("missing painter".into()))?;
        readback.step(painter, generation, frame).map_err(Refusal)
    }

    fn on_replies(&mut self, replies: &[Reply]) {
        if let Some(painter) = self.painter.as_mut() {
            let _ = painter.observe_embedded_replies(replies);
        }
    }

    fn wants_continuous_frames(&self) -> bool {
        true
    }

    fn set_os_text_bridge(&mut self, bridge: std::sync::Arc<dyn OsTextBridge>) {
        self.glyphs.set_host_bridge(bridge.backend_name(), bridge);
    }
}

fn circle_path(cx: f32, cy: f32, r: f32) -> Path {
    Path::round_rect(cx - r, cy - r, r * 2.0, r * 2.0, [r; 4])
}

fn diamond_path(cx: f32, cy: f32, r: f32) -> Path {
    let mut p = Path::new();
    p.move_to(cx, cy - r);
    p.line_to(cx + r * 0.78, cy);
    p.line_to(cx, cy + r);
    p.line_to(cx - r * 0.78, cy);
    p.close();
    p
}
