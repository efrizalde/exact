#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use exact_plan::Plan;
include!(concat!(env!("OUT_DIR"), "/catalog.rs"));

/// A schema row and its enum value form one admission key.
#[inline(never)]
pub(super) fn qualified(prefix: &str, value: &str) -> String {
    let mut name = String::with_capacity(prefix.len() + value.len());
    name.push_str(prefix);
    name.push_str(value);
    name
}

pub fn name(rows: &[(u16, &'static str)], id: u16) -> Option<&'static str> {
    rows.binary_search_by_key(&id, |row| row.0)
        .ok()
        .map(|i| rows[i].1)
}

/// The presenter whose admission rules the tool or session is checking.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AdmissionHost {
    Portable,
    Gtk,
    UIKit,
    AppKit,
    AndroidCanvas,
    Windows,
}

impl AdmissionHost {
    pub(crate) fn supports_clipboard(self) -> bool {
        matches!(
            self,
            Self::UIKit | Self::AppKit | Self::AndroidCanvas | Self::Gtk | Self::Windows
        )
    }

    // UIKit shares web metrics. A portable host can request iOS layout in a test.
    pub(crate) fn uikit_viewport(self, column: Option<crate::StyleColumn>) -> bool {
        self == Self::UIKit || (self == Self::Portable && column == Some(crate::StyleColumn::Ios))
    }

    pub const CURRENT: Self = if cfg!(exact_host_appkit) {
        Self::AppKit
    } else if cfg!(exact_android_canvas) {
        Self::AndroidCanvas
    } else if cfg!(target_os = "ios") {
        Self::UIKit
    } else if cfg!(target_os = "windows") {
        Self::Windows
    } else {
        Self::Portable
    };
}
