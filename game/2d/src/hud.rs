//! Opt-in camera-independent 2D screen-space HUD producer (`LLP 1232.005`).
//!
//! Draws positioned [`HudRect`], [`HudSprite`], [`HudText`], and [`HudNumber`] looks
//! in the post-tonemap, depth-free `"post.hud"` pass using logical-point coordinates
//! `(0, 0)` top-left to `(logical_w, logical_h)` bottom-right.

use crate::encode::{encode_payload, uv, PAYLOAD, QUAD};
use crate::{font, Alignment, Atlas, Number, Region, Sprites};
use exact_game_core::math::{Vec2, Vec3};
use exact_game_core::{components, Insets, Owner, Size, ViewId};
use exact_game_render_core::{
    Batch, Blend as CoreBlend, Changes, ClipId, Draw, Filter, GeometryId, Pass, Pipeline,
    PipelineId, Placed, Producer, Records, Registrar, Reported, Role, VertexFormat, ViewMath,
};

const HUD_KIND_RECT: u32 = 0;
const HUD_KIND_SPRITE: u32 = 1;
const HUD_KIND_GLYPH: u32 = 2;

const SLOT_RECT: u8 = 0;
const SLOT_SPRITE: u8 = 1;
const SLOT_TEXT: u8 = 2;
const SLOT_NUMBER: u8 = 3;

const LABELS: [&str; 4] = if exact_game_core::data::shown("names").is_empty() {
    ["HUD rectangle", "HUD sprite", "HUD text", "HUD number"]
} else {
    ["HudRect", "HudSprite", "HudText", "HudNumber"]
};

const PART_RECT: u32 = 0;
const PART_SPRITE: u32 = 1;
const PART_TEXT_BASE: u32 = 16;
const PART_NUMBER_BASE: u32 = 300;
const MAX_HUD_TEXT_GLYPHS: usize = 256;

/// Pure arithmetic screen anchor over `(view_size, safe_area)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HudAnchor {
    TopLeft,
    TopCenter,
    TopRight,
    CenterLeft,
    Center,
    CenterRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl HudAnchor {
    /// Computes the top-left logical-point coordinate of a `box_size` rectangle
    /// placed inside `safe_area` of `view_size`, displaced by `offset`.
    pub fn place(self, view_size: Size, safe_area: Insets, box_size: Vec2, offset: Vec2) -> Vec2 {
        let left = safe_area.left;
        let right = (view_size.width - safe_area.right).max(left);
        let top = safe_area.top;
        let bottom = (view_size.height - safe_area.bottom).max(top);
        let x = match self {
            Self::TopLeft | Self::CenterLeft | Self::BottomLeft => left,
            Self::TopCenter | Self::Center | Self::BottomCenter => {
                left + (right - left - box_size.x) * 0.5
            }
            Self::TopRight | Self::CenterRight | Self::BottomRight => right - box_size.x,
        };
        let y = match self {
            Self::TopLeft | Self::TopCenter | Self::TopRight => top,
            Self::CenterLeft | Self::Center | Self::CenterRight => {
                top + (bottom - top - box_size.y) * 0.5
            }
            Self::BottomLeft | Self::BottomCenter | Self::BottomRight => bottom - box_size.y,
        };
        Vec2::new(x + offset.x, y + offset.y)
    }
}

/// A solid or translucent screen-space rectangle in logical points.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct HudRect {
    pub position: Vec2,
    pub size: Vec2,
    pub color: [u8; 4],
    pub layer: i16,
    pub order: i32,
    pub clip: Option<[f32; 4]>,
}

impl HudRect {
    pub fn new(position: Vec2, size: Vec2, color: [u8; 4]) -> Self {
        Self {
            position,
            size,
            color,
            layer: 0,
            order: 0,
            clip: None,
        }
    }

    pub fn clip(mut self, rect: [f32; 4]) -> Self {
        self.clip = Some(rect);
        self
    }
}
setters!(HudRect, position: Vec2, size: Vec2, color: [u8; 4], layer: i16, order: i32);

/// An atlas-textured screen-space sprite in logical points.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct HudSprite {
    pub region: Region,
    pub position: Vec2,
    pub size: Vec2,
    pub tint: [u8; 4],
    pub flip: [bool; 2],
    pub layer: i16,
    pub order: i32,
    pub clip: Option<[f32; 4]>,
}

impl HudSprite {
    pub fn cell(cell: u16, position: Vec2, size: Vec2) -> Self {
        Self {
            region: Region::Cell(cell),
            position,
            size,
            tint: [255; 4],
            flip: [false, false],
            layer: 0,
            order: 0,
            clip: None,
        }
    }

    pub fn rect(x: u32, y: u32, width: u32, height: u32, position: Vec2, size: Vec2) -> Self {
        Self {
            region: Region::Rect {
                x,
                y,
                width,
                height,
            },
            ..Self::cell(0, position, size)
        }
    }

    pub fn clip(mut self, rect: [f32; 4]) -> Self {
        self.clip = Some(rect);
        self
    }
}
setters!(HudSprite, region: Region, position: Vec2, size: Vec2, tint: [u8; 4], flip: [bool; 2], layer: i16, order: i32);

/// Built-in 5x7 printable-ASCII text drawn in screen-space logical points.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct HudText {
    pub text: String,
    pub position: Vec2,
    pub size: f32,
    pub color: [u8; 4],
    pub alignment: Alignment,
    pub layer: i16,
    pub order: i32,
    pub clip: Option<[f32; 4]>,
}

impl HudText {
    pub fn new(text: impl Into<String>, position: Vec2, size: f32, color: [u8; 4]) -> Self {
        Self {
            text: text.into(),
            position,
            size,
            color,
            alignment: Alignment::Start,
            layer: 0,
            order: 0,
            clip: None,
        }
    }

    pub fn clip(mut self, rect: [f32; 4]) -> Self {
        self.clip = Some(rect);
        self
    }
}
setters!(HudText, position: Vec2, size: f32, color: [u8; 4], alignment: Alignment, layer: i16, order: i32);

/// Formatted bitmap numeric readout drawn in screen-space logical points.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct HudNumber {
    pub value: i64,
    pub position: Vec2,
    pub size: f32,
    pub color: [u8; 4],
    pub digits: u8,
    pub zero_pad: bool,
    pub decimals: u8,
    pub minutes_seconds: bool,
    pub percent: bool,
    pub alignment: Alignment,
    pub layer: i16,
    pub order: i32,
    pub clip: Option<[f32; 4]>,
}

impl HudNumber {
    pub fn new(value: i64, position: Vec2, size: f32, color: [u8; 4]) -> Self {
        Self {
            value,
            position,
            size,
            color,
            digits: 1,
            zero_pad: false,
            decimals: 0,
            minutes_seconds: false,
            percent: false,
            alignment: Alignment::Start,
            layer: 0,
            order: 0,
            clip: None,
        }
    }

    pub fn clip(mut self, rect: [f32; 4]) -> Self {
        self.clip = Some(rect);
        self
    }
}
setters!(
    HudNumber,
    value: i64,
    position: Vec2,
    size: f32,
    color: [u8; 4],
    digits: u8,
    zero_pad: bool,
    decimals: u8,
    minutes_seconds: bool,
    percent: bool,
    alignment: Alignment,
    layer: i16,
    order: i32
);

components! { looks: [HudRect, HudSprite, HudText, HudNumber], }

#[cfg(not(exact_baked_shaders))]
const HUD_WGSL: &str = r#"struct HudPayload {
    pos_size: vec4f,
    uv: vec4f,
    c: vec2f,
    aux: u32,
    extra: u32,
}
@group(1) @binding(0) var<storage, read> hud_payloads: array<HudPayload>;
@group(1) @binding(1) var hud_atlas: texture_2d<f32>;
@group(1) @binding(2) var hud_sampler: sampler;
@group(1) @binding(3) var hud_font: texture_2d<f32>;

struct HudVertexOut {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) colour: vec4f,
    @location(2) @interpolate(flat) kind: u32,
}

@vertex
fn hud_vertex(@location(0) corner: vec2f, @builtin(instance_index) instance: u32) -> HudVertexOut {
    let record = exact_record(instance);
    let p = hud_payloads[record.payload];
    let unit = vec2f(corner.x + 0.5, corner.y + 0.5);
    let pt = p.pos_size.xy + unit * p.pos_size.zw;
    var out: HudVertexOut;
    out.position = exact_clip(vec3f(pt, 0.0));
    out.uv = mix(p.uv.xy, p.uv.zw, unit);
    out.colour = unpack4x8unorm(record.word0);
    out.kind = record.word1 & 0xfu;
    return out;
}

@fragment
fn hud_fragment(in: HudVertexOut) -> @location(0) vec4f {
    if (in.kind == 0u) {
        return in.colour;
    }
    if (in.kind == 1u) {
        return textureSampleLevel(hud_atlas, hud_sampler, in.uv, 0.0) * in.colour;
    }
    let a = textureSampleLevel(hud_font, hud_sampler, in.uv, 0.0).a;
    if (a < 0.5) {
        discard;
    }
    return in.colour;
}
"#;

type ClipKey = [u32; 4];
type SingleHud = ([f32; 4], [f32; 4], u32, [u8; 4], i16, i32, Option<[f32; 4]>);

struct HeldSlot {
    scope: Option<ViewId>,
    owner: Owner,
    slot: u8,
    parts: u32,
    clip: Option<ClipKey>,
}

/// Opt-in screen-space HUD producer constructed via [`Sprites::screen_hud`].
pub struct ScreenHud {
    atlas: Atlas,
    drawn: Option<(PipelineId, GeometryId)>,
    clips: Vec<(ClipKey, ClipId, u32)>,
    pending_views: Vec<ViewId>,
    held: Vec<HeldSlot>,
}

impl Sprites {
    /// Creates an opt-in screen-space 2D HUD producer drawing [`HudRect`],
    /// [`HudSprite`], [`HudText`], and [`HudNumber`] in `"post.hud"`.
    pub fn screen_hud() -> ScreenHud {
        ScreenHud::new()
    }
}

impl ScreenHud {
    fn new() -> Self {
        Self {
            atlas: Atlas::flat(1, 1, &[[255; 4]]),
            drawn: None,
            clips: Vec::new(),
            pending_views: Vec::new(),
            held: Vec::new(),
        }
    }

    /// Supplies the texture atlas sampled by [`HudSprite`] looks.
    pub fn atlas(mut self, atlas: Atlas) -> Self {
        self.atlas = atlas;
        self
    }

    fn sort_key(layer: i16, order: i32) -> u64 {
        let l = layer.wrapping_sub(i16::MIN) as u16;
        let o = order.wrapping_sub(i32::MIN) as u32;
        (u64::from(l) << 32) | u64::from(o)
    }

    fn words(kind: u32, color: [u8; 4], layer: i16) -> [u32; 2] {
        [
            u32::from_le_bytes(color),
            (kind & 0xf) | ((layer as u16 as u32) << 16),
        ]
    }

    fn find_held(&self, scope: Option<ViewId>, owner: &Owner, slot: u8) -> Option<usize> {
        self.held
            .iter()
            .position(|h| h.scope == scope && h.slot == slot && &h.owner == owner)
    }

    fn acquire_clip(
        &mut self,
        out: &mut Records<'_>,
        old_key: Option<ClipKey>,
        new_rect: Option<[f32; 4]>,
    ) -> (Option<ClipId>, Option<ClipKey>, Option<ClipKey>) {
        let new_key = new_rect.map(|r| r.map(f32::to_bits));
        if new_key == old_key {
            let id = new_key.and_then(|k| {
                self.clips
                    .iter()
                    .find(|(key, _, _)| *key == k)
                    .map(|(_, id, _)| *id)
            });
            return (id, new_key, None);
        }
        if let (Some(ok), Some(rect), Some(nk)) = (old_key, new_rect, new_key) {
            let new_exists = self.clips.iter().any(|(k, _, _)| *k == nk);
            if !new_exists {
                if let Some(pos) = self
                    .clips
                    .iter()
                    .position(|(k, _, count)| *k == ok && *count == 1)
                {
                    let id = self.clips[pos].1;
                    out.update_clip(id, rect);
                    self.clips[pos].0 = nk;
                    return (Some(id), Some(nk), None);
                }
            }
        }
        let id = match (new_rect, new_key) {
            (Some(rect), Some(nk)) => {
                if let Some(entry) = self.clips.iter_mut().find(|(k, _, _)| *k == nk) {
                    entry.2 += 1;
                    Some(entry.1)
                } else {
                    let id = out.alloc_clip(rect);
                    self.clips.push((nk, id, 1));
                    Some(id)
                }
            }
            _ => None,
        };
        (id, new_key, old_key)
    }

    fn release_clip(&mut self, out: &mut Records<'_>, old_key: Option<ClipKey>) {
        let Some(ok) = old_key else {
            return;
        };
        let Some(pos) = self.clips.iter().position(|(k, _, _)| *k == ok) else {
            return;
        };
        if self.clips[pos].2 > 1 {
            self.clips[pos].2 -= 1;
        } else {
            let (_, id, _) = self.clips.remove(pos);
            out.free_clip(id);
        }
    }

    fn upsert_record(
        out: &mut Records<'_>,
        owner: &Owner,
        part: u32,
        sort: u64,
        words: [u32; 2],
        bytes: &[u8; PAYLOAD],
        clip: Option<ClipId>,
    ) {
        let payload = match out.record(owner, part).and_then(|r| r.payload) {
            Some(id) => {
                out.update_payload(id, bytes);
                id
            }
            None => out.payload(bytes),
        };
        let mut draw = Draw::new(sort).payload(payload).words(words);
        if let Some(clip) = clip {
            draw = draw.clip_id(clip);
        }
        out.set(owner, part, draw);
    }

    fn remove_parts(out: &mut Records<'_>, owner: &Owner, base: u32, start: u32, end: u32) {
        for offset in start..end {
            if let Some(id) = out.remove(owner, base + offset).and_then(|r| r.payload) {
                out.free_payload(id);
            }
        }
    }

    fn update_held(
        &mut self,
        scope: Option<ViewId>,
        owner: &Owner,
        slot: u8,
        parts: u32,
        clip: Option<ClipKey>,
    ) {
        if let Some(pos) = self.find_held(scope, owner, slot) {
            if parts == 0 && clip.is_none() {
                self.held.remove(pos);
            } else {
                self.held[pos].parts = parts;
                self.held[pos].clip = clip;
            }
        } else if parts > 0 || clip.is_some() {
            self.held.push(HeldSlot {
                scope,
                owner: owner.clone(),
                slot,
                parts,
                clip,
            });
        }
    }

    fn validate_rect(name: &str, position: Vec2, size: Vec2) {
        assert!(
            position.x.is_finite()
                && position.y.is_finite()
                && size.x.is_finite()
                && size.y.is_finite()
                && size.x >= 0.0
                && size.y >= 0.0,
            "{name} requires finite position and finite non-negative size"
        );
    }

    fn validate_text_look(name: &str, position: Vec2, size: f32, invalid: fn(f32) -> !) {
        assert!(
            position.x.is_finite() && position.y.is_finite(),
            "{name} requires finite position"
        );
        if !(size.is_finite() && size > 0.0) {
            invalid(size);
        }
    }

    fn validate_clip(clip: Option<[f32; 4]>) {
        if let Some(r) = clip {
            assert!(
                r.iter().all(|v| v.is_finite()) && r[2] >= 0.0 && r[3] >= 0.0,
                "HUD clip rectangle requires finite coordinates and non-negative extents"
            );
        }
    }

    fn base_part(slot: u8) -> u32 {
        match slot {
            SLOT_RECT => PART_RECT,
            SLOT_SPRITE => PART_SPRITE,
            SLOT_TEXT => PART_TEXT_BASE,
            SLOT_NUMBER => PART_NUMBER_BASE,
            _ => 0,
        }
    }

    fn drain_forgotten_views(&mut self, out: &mut Records<'_>) {
        let Some(scope) = out.view() else {
            return;
        };
        if let Some(pos) = self.pending_views.iter().position(|&v| v == scope) {
            self.pending_views.swap_remove(pos);
            let mut i = 0;
            while i < self.held.len() {
                if self.held[i].scope == Some(scope) {
                    let removed = self.held.swap_remove(i);
                    let base = Self::base_part(removed.slot);
                    Self::remove_parts(out, &removed.owner, base, 0, removed.parts);
                    self.release_clip(out, removed.clip);
                } else {
                    i += 1;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn sync_single(
        &mut self,
        out: &mut Records<'_>,
        owner: &Owner,
        slot: u8,
        part: u32,
        item: Option<SingleHud>,
    ) {
        let scope = out.view();
        let old = self
            .find_held(scope, owner, slot)
            .map(|i| (self.held[i].parts, self.held[i].clip))
            .unwrap_or((0, None));
        let Some((pos_size, uv_rect, kind, color, layer, order, clip_rect)) = item else {
            Self::remove_parts(out, owner, part, 0, old.0);
            self.release_clip(out, old.1);
            self.update_held(scope, owner, slot, 0, None);
            return;
        };
        let (clip_id, new_key, to_release) = self.acquire_clip(out, old.1, clip_rect);
        let bytes = encode_payload(pos_size, uv_rect, [0.0, 0.0], 0, 0);
        Self::upsert_record(
            out,
            owner,
            part,
            Self::sort_key(layer, order),
            Self::words(kind, color, layer),
            &bytes,
            clip_id,
        );
        self.release_clip(out, to_release);
        self.update_held(scope, owner, slot, 1, new_key);
    }

    #[allow(clippy::too_many_arguments)]
    fn sync_glyphs(
        &mut self,
        out: &mut Records<'_>,
        owner: &Owner,
        slot: u8,
        base_part: u32,
        text: Option<&str>,
        position: Vec2,
        size: f32,
        color: [u8; 4],
        alignment: Alignment,
        layer: i16,
        order: i32,
        clip_rect: Option<[f32; 4]>,
    ) {
        let scope = out.view();
        let old = self
            .find_held(scope, owner, slot)
            .map(|i| (self.held[i].parts, self.held[i].clip))
            .unwrap_or((0, None));
        let Some(text) = text else {
            Self::remove_parts(out, owner, base_part, 0, old.0);
            self.release_clip(out, old.1);
            self.update_held(scope, owner, slot, 0, None);
            return;
        };
        let (clip_id, new_key, to_release) = self.acquire_clip(out, old.1, clip_rect);
        let unit = size / font::LINE_HEIGHT;
        let glyph_w = 5.0 * unit;
        let glyph_h = 7.0 * unit;
        let advance = 6.0 * unit;
        let sort = Self::sort_key(layer, order);
        let words = Self::words(HUD_KIND_GLYPH, color, layer);
        let mut count = 0u32;
        for (line_idx, line) in text.split('\n').enumerate() {
            let chars = line.chars().count();
            let line_w = chars as f32 * advance;
            let start_x = match alignment {
                Alignment::Start => position.x,
                Alignment::Center => position.x - line_w * 0.5,
                Alignment::End => position.x - line_w,
            };
            let y = position.y + line_idx as f32 * size;
            for (col, ch) in line.chars().enumerate() {
                if count as usize >= MAX_HUD_TEXT_GLYPHS {
                    break;
                }
                if ch == ' ' {
                    continue;
                }
                let ascii = (ch as u32)
                    .checked_sub(32)
                    .filter(|&idx| idx < 95)
                    .unwrap_or(('?' as u32) - 32);
                let x = start_x + col as f32 * advance;
                let glyph_uv = uv([ascii * 5, 0, 5, 7], font::ASCII_ATLAS_SIZE, [false, false]);
                let bytes = encode_payload([x, y, glyph_w, glyph_h], glyph_uv, [0.0, 0.0], 0, 0);
                Self::upsert_record(out, owner, base_part + count, sort, words, &bytes, clip_id);
                count += 1;
            }
        }
        if count < old.0 {
            Self::remove_parts(out, owner, base_part, count, old.0);
        }
        self.release_clip(out, to_release);
        self.update_held(scope, owner, slot, count, new_key);
    }
}

impl Producer for ScreenHud {
    fn register(&mut self, r: &mut Registrar<'_>) {
        r.name("screen_hud");
        r.passes(&["post.hud"]);
        r.clipping();
        let [rect, sprite, text, number] = LABELS;
        r.named_look::<HudRect>(rect);
        r.named_look::<HudSprite>(sprite);
        r.named_look::<HudText>(text);
        r.named_look::<HudNumber>(number);
        r.shader_part(1, &[1]);
        exact_game_render_core::shader_baked_or!(r, HUD_WGSL);
        r.payload(PAYLOAD);
        r.texture(1, self.atlas.size, std::mem::take(&mut self.atlas.rgba));
        r.sampler(2, Filter::Nearest);
        r.texture(3, font::ASCII_ATLAS_SIZE, font::ascii_atlas_rgba());
        let layout = [VertexFormat::Float32x2];
        let mut quad = Vec::with_capacity(QUAD.len() * 8);
        for [x, y] in QUAD {
            quad.extend_from_slice(&x.to_le_bytes());
            quad.extend_from_slice(&y.to_le_bytes());
        }
        let quad = r.geometry(&layout, quad, None);
        let pipeline = r.pipeline(
            Pipeline::new(Role::Color, "hud_vertex", &layout)
                .fragment("hud_fragment")
                .blend(CoreBlend::Alpha)
                .depth_write(false),
        );
        self.drawn = Some((pipeline, quad));
    }

    fn forget_view(&mut self, view: ViewId) {
        if !self.pending_views.contains(&view) {
            self.pending_views.push(view);
        }
    }

    fn sync(&mut self, changes: &Changes<'_>, out: &mut Records<'_>) {
        // Validate every incoming HUD look before mutating any records, payloads or clips.
        let [rect, sprite, text, number] = LABELS;
        for r in changes.of::<HudRect>().filter_map(|(_, v)| v) {
            Self::validate_rect(rect, r.position, r.size);
            Self::validate_clip(r.clip);
        }
        for s in changes.of::<HudSprite>().filter_map(|(_, v)| v) {
            Self::validate_rect(sprite, s.position, s.size);
            Self::validate_clip(s.clip);
        }
        for t in changes.of::<HudText>().filter_map(|(_, v)| v) {
            Self::validate_text_look(text, t.position, t.size, crate::refusal::text_size);
            Self::validate_clip(t.clip);
        }
        for n in changes.of::<HudNumber>().filter_map(|(_, v)| v) {
            Self::validate_text_look(number, n.position, n.size, crate::refusal::number);
            Self::validate_clip(n.clip);
        }
        for (owner, rect) in changes.of::<HudRect>() {
            let item = rect.map(|r| {
                (
                    [r.position.x, r.position.y, r.size.x, r.size.y],
                    [0.0, 0.0, 1.0, 1.0],
                    HUD_KIND_RECT,
                    r.color,
                    r.layer,
                    r.order,
                    r.clip,
                )
            });
            self.sync_single(out, owner, SLOT_RECT, PART_RECT, item);
        }
        for (owner, sprite) in changes.of::<HudSprite>() {
            let item = sprite.map(|s| {
                let uv_rect = uv(self.atlas.region_rect(s.region), self.atlas.size, s.flip);
                (
                    [s.position.x, s.position.y, s.size.x, s.size.y],
                    uv_rect,
                    HUD_KIND_SPRITE,
                    s.tint,
                    s.layer,
                    s.order,
                    s.clip,
                )
            });
            self.sync_single(out, owner, SLOT_SPRITE, PART_SPRITE, item);
        }
        for (owner, text) in changes.of::<HudText>() {
            match text {
                Some(t) => self.sync_glyphs(
                    out,
                    owner,
                    SLOT_TEXT,
                    PART_TEXT_BASE,
                    Some(&t.text),
                    t.position,
                    t.size,
                    t.color,
                    t.alignment,
                    t.layer,
                    t.order,
                    t.clip,
                ),
                None => self.sync_glyphs(
                    out,
                    owner,
                    SLOT_TEXT,
                    PART_TEXT_BASE,
                    None,
                    Vec2::ZERO,
                    0.0,
                    [0; 4],
                    Alignment::Start,
                    0,
                    0,
                    None,
                ),
            }
        }
        for (owner, number) in changes.of::<HudNumber>() {
            match number {
                Some(n) => {
                    let fmt = Number::new(n.value, n.size, n.color)
                        .digits(n.digits)
                        .zero_pad(n.zero_pad)
                        .decimals(n.decimals)
                        .minutes_seconds(n.minutes_seconds)
                        .percent(n.percent);
                    let glyphs = font::format_number(&fmt, false);
                    let mut formatted = String::with_capacity(glyphs.len());
                    for &(idx, _) in glyphs.iter().rev() {
                        formatted.push(font::glyph_char(idx).unwrap_or('?'));
                    }
                    self.sync_glyphs(
                        out,
                        owner,
                        SLOT_NUMBER,
                        PART_NUMBER_BASE,
                        Some(&formatted),
                        n.position,
                        n.size,
                        n.color,
                        n.alignment,
                        n.layer,
                        n.order,
                        n.clip,
                    );
                }
                None => self.sync_glyphs(
                    out,
                    owner,
                    SLOT_NUMBER,
                    PART_NUMBER_BASE,
                    None,
                    Vec2::ZERO,
                    0.0,
                    [0; 4],
                    Alignment::Start,
                    0,
                    0,
                    None,
                ),
            }
        }
        self.drain_forgotten_views(out);
    }

    fn draw(&self, _: Role, pass: &mut Pass<'_>) {
        let (pipeline, quad) = self.drawn.expect("registered screen hud");
        pass.draw(Batch::new(pipeline, quad));
    }

    fn report(&self, view: &ViewMath, out: &mut Reported<'_>) {
        out.each(|posed| {
            if posed.payload.len() < 16 {
                return None;
            }
            let f = |i: usize| f32::from_le_bytes(posed.payload[i..i + 4].try_into().unwrap());
            let (x, y, w, h) = (f(0), f(4), f(8), f(12));
            let p0 = view.project(Vec3::new(x, y, 0.0))?;
            let p1 = view.project(Vec3::new(x + w, y + h, 0.0))?;
            let rect = [
                p0[0].min(p1[0]),
                p0[1].min(p1[1]),
                p0[0].max(p1[0]),
                p0[1].max(p1[1]),
            ];
            let layer = (posed.record.words[1] >> 16) as u16 as i16;
            let tint = posed.record.words[0].to_le_bytes();
            Some(Placed::new(rect, p0[2]).layer(i32::from(layer)).tint(tint))
        });
    }
}

#[cfg(test)]
#[path = "../tests/fields/hud.rs"]
mod tests;
