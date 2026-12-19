//! Session-owned layout interfaces (LLP 1186).
#![cfg_attr(exact_core_no_std, no_std)]
#![forbid(unsafe_code)]
extern crate alloc;

#[cfg(exact_core_no_std)]
pub(crate) mod no_std_prelude {
    pub use alloc::{
        borrow::ToOwned,
        boxed::Box,
        format,
        string::{String, ToString},
        vec,
        vec::Vec,
    };
}

#[doc(hidden)]
pub mod no_std_collections {
    pub use hashbrown::{HashMap, HashSet};

    #[derive(Clone, Debug)]
    pub struct DefaultHasher(u64);

    impl DefaultHasher {
        pub fn new() -> Self {
            Self(0xcbf29ce484222325)
        }
        #[inline(always)]
        fn mix(&mut self, v: u64) {
            self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }

    impl Default for DefaultHasher {
        fn default() -> Self {
            Self::new()
        }
    }

    macro_rules! mix_int {
        ($($f:ident : $t:ty => $e:expr),* $(,)?) => {
            $(#[inline] fn $f(&mut self, i: $t) { self.mix(($e)(i)); })*
        };
    }

    impl core::hash::Hasher for DefaultHasher {
        #[inline(always)]
        fn finish(&self) -> u64 {
            self.0 ^ (self.0 >> 32)
        }
        #[inline]
        fn write(&mut self, bytes: &[u8]) {
            let mut chunks = bytes.chunks_exact(8);
            for chunk in &mut chunks {
                self.mix(u64::from_ne_bytes(chunk.try_into().unwrap()));
            }
            let rem = chunks.remainder();
            if !rem.is_empty() {
                let mut buf = [0u8; 8];
                buf[..rem.len()].copy_from_slice(rem);
                self.mix(u64::from_ne_bytes(buf) ^ ((rem.len() as u64) << 56));
            }
        }
        mix_int!(
            write_u8: u8 => u64::from,
            write_i32: i32 => |v| u64::from(v as u32),
            write_u32: u32 => u64::from,
            write_u64: u64 => |v| v,
            write_usize: usize => |v| v as u64,
        );
    }
}
mod calculation;
mod canonical;
mod canonical_bytes;
pub mod child_list;
pub mod fragment;
mod host;
pub use host::{HostAxis, HostBlock};
pub mod incremental;
pub mod interim;
pub mod job;
mod job_tree;
pub use job_tree::TreeMutations;
pub mod lanes;
pub mod leaf;
mod lines;
mod natural;
mod pages;
pub use pages::{NodeMarks, PageKey, Pages};
mod retirement;
pub use lines::*;
pub use natural::*;
pub use retirement::{LayoutReleases, LayoutSession, LiveJob};
mod paint;
pub use paint::{PaintFragment, PaintStyle};
mod percentage;
mod positioned;
mod ratio;
pub mod receipt;
mod scroll;
pub mod shaper;
pub mod space;
mod sticky;
mod style_forms;
pub use style_forms::*;
pub mod style;
pub mod types;
pub use calculation::{CalcComparison, CalcFunction, CalcOperator, CalcValue};
pub use canonical::*;
pub use child_list::*;
pub use exact_layout_unit::*;
pub use fragment::*;
pub use incremental::*;
pub use interim::*;
pub use job::*;
pub use lanes::{
    LaneCheckpoint, LaneItemList, LaneItemRecord, LanesRecord, LANE_CHECKPOINT_STRIDE,
    LANE_CHUNK_SIZE,
};
pub use leaf::*;
pub use percentage::*;
pub use positioned::*;
pub use ratio::*;
pub use receipt::*;
pub use scroll::*;
pub use shaper::*;
pub use space::*;
pub use sticky::*;
pub use style::*;
pub use types::*;
