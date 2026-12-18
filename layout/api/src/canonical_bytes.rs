//! Little-endian encoding of the canonical tables. Collection lengths are u64.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;

trait Encode {
    fn encode(&self, out: &mut Vec<u8>);
}
macro_rules! integers {
    ($($ty:ty),*) => {$(
        impl Encode for $ty {
            fn encode(&self,out:&mut Vec<u8>){out.extend(self.to_le_bytes())}
        }
    )*};
}
integers!(u8, i32, u32, u64);
impl Encode for bool {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(u8::from(*self))
    }
}
impl Encode for LayoutUnit {
    fn encode(&self, out: &mut Vec<u8>) {
        self.raw().encode(out)
    }
}
macro_rules! ids {
    ($($ty:ty),*) => {$(
        impl Encode for $ty {
            fn encode(&self,out:&mut Vec<u8>){self.0.encode(out)}
        }
    )*};
}
ids!(
    SpaceId,
    FragmentId,
    ExclusionSpaceId,
    LinesId,
    BreakTokenId,
    EstimateRevision,
    Epoch,
    EnvRevision,
    Definite,
    BreakRules
);
impl<T: Encode> Encode for Option<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        self.is_some().encode(out);
        if let Some(v) = self {
            v.encode(out)
        }
    }
}
impl<T: Encode> Encode for alloc::boxed::Box<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        (**self).encode(out)
    }
}
impl<A: Encode, B: Encode> Encode for (A, B) {
    fn encode(&self, out: &mut Vec<u8>) {
        self.0.encode(out);
        self.1.encode(out)
    }
}
impl<T: Encode> Encode for [T] {
    fn encode(&self, out: &mut Vec<u8>) {
        (self.len() as u64).encode(out);
        for v in self {
            v.encode(out)
        }
    }
}
impl<T: Encode> Encode for Vec<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        self.as_slice().encode(out)
    }
}

macro_rules! record {
    ($name:ident {$($field:ident),+}) => {
        impl Encode for $name {
            fn encode(&self,out:&mut Vec<u8>){
                let Self{$($field),+}=self;
                $($field.encode(out);)+
            }
        }
    };
}
record!(NodeKey { index, generation });
record!(Writing { mode, direction });
record!(LayoutPoint { x, y });
record!(LayoutSize { width, height });
record!(LayoutRect {
    x,
    y,
    width,
    height
});
record!(LayoutSides {
    top,
    right,
    bottom,
    left
});
record!(MarginStrut { positive, negative });
record!(Fragmentainer {
    available_block,
    break_rules
});
record!(Baselines { first, last });
record!(ScrollGeometry { port, overflow });
record!(OutOfFlow {
    node,
    static_position,
    static_writing,
    static_rect,
    containing_block
});
record!(StaticPositionRect { size, align });
record!(PositioningContainer {
    padding_box,
    writing
});
record!(ExclusionRect { rect, side });
record!(ExclusionSpace { rects });
record!(PlacedChild { offset, fragment });
record!(ConstraintSpace {
    available,
    stretch_fit,
    orthogonal_flow,
    auto_inline,
    fixed,
    percent_basis,
    ignore_own_size,
    ignore_own_bounds,
    layout_root,
    new_formatting_context,
    margin_strut,
    bfc_offset,
    clearance_floor,
    exclusions,
    fragmentainer,
    incoming_break,
    writing,
    env
});
record!(Fragment {
    node,
    index,
    key,
    size,
    children,
    lines,
    overflow,
    scroll,
    baselines,
    padding,
    border,
    bfc_block_offset,
    self_collapsing,
    end_margin_strut,
    exclusions_out,
    break_token,
    out_of_flow,
    proof,
    provisional
});
record!(CanonicalTree {
    root,
    fragments,
    spaces,
    exclusions,
    lines,
    breaks
});

macro_rules! tags {
    ($ty:ident {$($variant:ident=$tag:literal),+}) => {
        impl Encode for $ty {
            fn encode(&self,out:&mut Vec<u8>){out.push(match self{$(Self::$variant=>$tag),+})}
        }
    };
}
tags!(WritingMode{HorizontalTb=0,VerticalRl=1,VerticalLr=2,SidewaysRl=3,SidewaysLr=4});
tags!(Direction{Ltr=0,Rtl=1});
tags!(StaticAlignment{Near=0,Far=1,Center=2,SafeCenterNear=3,SafeCenterFar=4,SafeFar=5,SafeNear=6,SpaceCenter=7,SpaceEnd=8,SafeSpaceCenter=9,SafeSpaceEnd=10,SafeSpaceStart=11});
tags!(FloatSide{None=0,Left=1,Right=2,InlineStart=3,InlineEnd=4});
tags!(AutoInline{Normal=0,FitContent=1,Stretch=2});
tags!(HeightProof{Definite=0,Measured=1,Unproved=2});
impl Encode for Available {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Available::Definite(v) => {
                out.push(0);
                v.encode(out)
            }
            Available::MinContent => out.push(1),
            Available::MaxContent => out.push(2),
        }
    }
}
impl Encode for ChildList {
    fn encode(&self, out: &mut Vec<u8>) {
        (self.len() as u64).encode(out);
        for v in self.iter() {
            v.encode(out)
        }
    }
}
impl Encode for core::ops::Range<usize> {
    fn encode(&self, out: &mut Vec<u8>) {
        (self.start as u64).encode(out);
        (self.end as u64).encode(out);
    }
}
impl Encode for LineGlyph {
    fn encode(&self, out: &mut Vec<u8>) {
        for word in self.words() {
            word.encode(out);
        }
        self.source.encode(out);
        self.position.encode(out);
    }
}
record!(LineAtomic {
    node,
    source,
    bounds
});
impl LineRecord {
    /// Append this record in the canonical little-endian fragment format.
    pub fn encode_into(&self, out: &mut Vec<u8>) {
        self.bytes.encode(out);
        self.source.encode(out);
        self.origin.encode(out);
        self.height.encode(out);
        self.baseline.encode(out);
        self.used.encode(out);
        let ranges = !self.text_ranges.is_empty();
        out.push(
            u8::from(self.forced)
                | (u8::from(ranges) << 1)
                | (u8::from(self.selection_extension.is_some()) << 2),
        );
        self.glyphs.encode(out);
        for edge in self.inline_extent {
            edge.encode(out);
        }
        self.atomics.encode(out);
        if let Some(extent) = &self.selection_extension {
            extent.source.encode(out);
            extent.advance.encode(out);
        }
        if ranges {
            (self.text_ranges.len() as u64).encode(out);
            for range in &self.text_ranges {
                u32::from(range.character).encode(out);
                range.source.encode(out);
                range.position.encode(out);
                range.width.encode(out);
            }
        }
    }
}
impl Encode for alloc::rc::Rc<Vec<LineRecord>> {
    fn encode(&self, out: &mut Vec<u8>) {
        let at = out.len();
        0u64.encode(out);
        for line in self.iter() {
            line.encode_into(out);
        }
        let size = (out.len() - at - 8) as u64;
        out[at..at + 8].copy_from_slice(&size.to_le_bytes());
    }
}
impl CanonicalTree {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode(&mut out);
        out
    }
}

impl Encode for usize {
    fn encode(&self, out: &mut Vec<u8>) {
        (*self as u64).encode(out)
    }
}
record!(Geometry {
    size,
    overflow,
    scroll,
    padding,
    border,
    lines,
    baselines
});
record!(Placement {
    parent,
    offset,
    ordinal
});
record!(SceneRecord {
    geometry,
    placement
});
impl Encode for ReceiptOp {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            Self::Insert { key, record } => {
                out.push(0);
                key.encode(out);
                record.encode(out);
            }
            Self::Update { key, geometry } => {
                out.push(1);
                key.encode(out);
                geometry.encode(out);
            }
            Self::Replace {
                key,
                parent,
                offset,
            } => {
                out.push(2);
                key.encode(out);
                parent.encode(out);
                offset.encode(out);
            }
            Self::Remove { key } => {
                out.push(3);
                key.encode(out);
            }
            Self::Reorder { key, ordinal } => {
                out.push(4);
                key.encode(out);
                ordinal.encode(out);
            }
        }
    }
}
record!(LayoutReceipt {
    base_root,
    new_root,
    ops
});
impl LayoutReceipt {
    /// Encode both roots and every operation in delivery order.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        self.encode(&mut bytes);
        bytes
    }
}
