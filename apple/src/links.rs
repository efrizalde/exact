//! Link selection flags for Apple C ABI session constructors.
use std::ffi::c_void;

#[cfg(not(exact_core_product))]
include!("../link_table.rs");

/// Selection record passed across the Apple C ABI before session construction.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Registry {
    pub open_at_creation: bool,
    pub accessible: bool,
    pub requests: bool,
    pub account_requests: bool,
    pub lists: bool,
    pub list_seek: bool,
    pub router: bool,
    pub transport: bool,
    #[cfg(not(target_os = "android"))]
    pub border_grid: Option<exact_core::style_ir::BorderGrid>,
    #[cfg(all(target_vendor = "apple", not(exact_core_no_std)))]
    pub settings: Option<fn(&mut crate::CoreEngine)>,
    /// Opt-in row-pair matcher callback populated only by list registration (`LLP 1251.000`, P9).
    #[cfg(not(target_os = "android"))]
    pub row_pairs: Option<exact_core_engine::RowPairConfig>,
}

pub type FixedRegistry = Registry;

impl Registry {
    pub fn core() -> Self {
        Self {
            open_at_creation: true,
            ..Self::default()
        }
    }

    pub fn into_raw(self) -> *mut c_void {
        Box::into_raw(Box::new(self)).cast()
    }

    /// # Safety
    /// The pointer owns a live registry and transfers once (or is null for defaults).
    pub unsafe fn take(raw: *mut c_void) -> Self {
        if raw.is_null() {
            Self::core()
        } else {
            *Box::from_raw(raw.cast())
        }
    }

    pub fn select_requests(&mut self) {
        self.requests = true;
    }

    pub fn select_account_requests(&mut self) {
        self.requests = true;
        self.account_requests = true;
    }

    /// Apply selected links before the first open. Image companions handle
    /// row pairing themselves and still need the display grid and settings.
    #[cfg(not(target_os = "android"))]
    pub fn configure<const PAIR: bool>(&self, engine: &mut crate::CoreEngine) {
        if let Some(grid) = self.border_grid {
            engine.set_border_grid(grid);
        }
        if PAIR {
            engine.set_row_pairs(self.row_pairs);
        }
        #[cfg(all(target_vendor = "apple", not(exact_core_no_std)))]
        if let Some(install) = self.settings {
            install(engine);
        }
    }

    pub fn select_lists(&mut self) {
        self.lists = true;
        self.list_seek = false;
        #[cfg(not(target_os = "android"))]
        {
            self.row_pairs = Some(crate::default_row_pairs());
        }
    }

    pub fn select_seek(&mut self) {
        self.select_lists();
        self.list_seek = true;
    }

    /// Check that the selected session links satisfy an ordinary plan's list-seek requirement.
    #[cfg(not(exact_core_no_std))]
    pub fn check_session_bytes(&self, bytes: &[u8]) -> Result<(), String> {
        if self.list_seek {
            return Ok(());
        }
        use crate::core_product::LINKS;
        const TABLES: u128 = LINKS.admitted_tables_mask();
        let plan = exact_plan::Plan::decode_product::<TABLES, { LINKS.paged_code() }>(bytes)
            .map_err(|e| e.to_string())?;
        if exact_core_plan::list_seek_required(&plan) {
            return Err("missing links: seek; supply these capability links".into());
        }
        Ok(())
    }

    /// Check that the selected product links satisfy an admitted origin plan.
    #[cfg(not(exact_core_no_std))]
    pub fn check_origin_plan(
        &self,
        plan: &exact_plan::Plan,
        needs_account_classification: impl FnOnce() -> bool,
    ) -> Result<(), String> {
        let mut missing = Vec::new();
        let needs_lists = plan
            .nodes
            .iter()
            .any(|node| node.node_type == exact_schema::NodeType::List as u8);
        if needs_lists && !self.lists {
            missing.push("lists");
        }
        let answered = |name| plan.str(name) == "exactTime";
        let needs_requests = !plan.fetches.is_empty()
            || !plan.mutations.is_empty()
            || plan.sources.iter().any(|source| !answered(source.name))
            || plan
                .resources
                .iter()
                .any(|resource| !answered(resource.source));
        if needs_requests && !self.requests {
            missing.push("requests");
        }
        if plan.router.is_some() && !self.router {
            missing.push("router");
        }
        if !missing.is_empty() {
            return Err(format!(
                "missing links: {}; supply these capability links",
                missing.join(", ")
            ));
        }
        if self.requests
            && !self.account_requests
            && !plan.resources.is_empty()
            && needs_account_classification()
        {
            return Err(
                "missing links: account resource classification; regenerate the product links for this plan"
                    .into(),
            );
        }
        Ok(())
    }
}

/// # Safety
/// The caller owns the ordinary registry exclusively until session creation.
#[cfg(not(any(exact_core_product, target_os = "android")))]
#[no_mangle]
pub unsafe extern "C" fn exact_links_border_grid(raw: *mut c_void, scale: f32) {
    (*raw.cast::<FixedRegistry>()).border_grid = exact_core::style_ir::BorderGrid::new(scale);
}

/// # Safety
/// Transfer the returned link selection once to exact_session_create.
#[cfg(not(exact_core_product))]
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_links_create() -> *mut c_void {
    FixedRegistry::core().into_raw()
}

/// # Safety
/// Transfer the returned registry once to the session constructor and open its URL.
#[cfg(not(exact_core_product))]
#[cfg_attr(any(not(feature = "captured-archive"), exact_apple_canvas), no_mangle)]
pub unsafe extern "C" fn exact_links_create_deferred() -> *mut c_void {
    let mut links = FixedRegistry::core();
    links.open_at_creation = false;
    links.into_raw()
}

#[cfg(not(exact_core_product))]
macro_rules! exports {
    (@one request requests => requests) => {
        #[cfg(test)]
        pub mod requests {
            use super::*;
            pub unsafe fn select(raw: *mut c_void) {
                (*raw.cast::<FixedRegistry>()).select_requests();
            }
        }
    };
    (@one request requests_account => requests) => {
        #[cfg(test)]
        pub mod requests_account {
            use super::*;
            pub unsafe fn select(raw: *mut c_void) {
                (*raw.cast::<FixedRegistry>()).select_account_requests();
            }
        }
    };
    (@one request $name:ident => $field:ident) => {
        #[cfg(test)]
        pub mod $name {
            use super::*;
            pub unsafe fn select(raw: *mut c_void) {
                (*raw.cast::<FixedRegistry>()).transport = true;
            }
        }
    };
    (@one core lists => lists) => { exports!(@list lists select_lists); };
    (@one core list_seek => lists) => { exports!(@list list_seek select_seek); };
    (@list $name:ident $select:ident) => {
        pub mod $name {
            use super::*;
            /// # Safety
            /// Selection belongs to the fixed archive and is live and exclusive.
            #[cfg_attr(
                any(not(feature = "captured-archive"), exact_apple_canvas),
                export_name = concat!("exact_links_", stringify!($name))
            )]
            pub unsafe extern "C" fn select(raw: *mut c_void) {
                (*raw.cast::<FixedRegistry>()).$select();
            }
        }
    };
    (@one core $name:ident => $field:ident) => {
        pub mod $name {
            use super::*;
            /// # Safety
            /// Selection is live and exclusive, before transfer to create.
            #[export_name = concat!("exact_links_", stringify!($name))]
            pub unsafe extern "C" fn select(raw: *mut c_void) {
                let selection = &mut *raw.cast::<FixedRegistry>();
                if stringify!($name) == "router" {
                    selection.router = true;
                }
                #[cfg(all(target_vendor = "apple", not(exact_core_no_std)))]
                if stringify!($name) == "settings" {
                    selection.settings = Some(crate::settings::install);
                }
            }
        }
    };
    ($($name:ident => $field:ident [$catalogue:ident $(if $requires:ident)?]),*) => {
        $(exports!(@one $catalogue $name => $field);)*
    };
}
#[cfg(not(exact_core_product))]
apple_links!(exports);

#[cfg(all(test, not(any(exact_apple_canvas, exact_core_product))))]
mod tests {
    use super::*;

    #[test]
    fn the_c_constructor_opens_root_by_default() {
        let create: unsafe extern "C" fn() -> *mut c_void = exact_links_create;
        let links = unsafe { FixedRegistry::take(create()) };
        assert!(links.open_at_creation);
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn border_grid_belongs_only_to_its_selected_session() {
        unsafe {
            let selected = exact_links_create_deferred();
            let plain = exact_links_create();
            exact_links_border_grid(selected, 3.);
            let links = FixedRegistry::take(selected);
            assert!(!links.open_at_creation);
            assert!(links.border_grid.is_some());
            assert!(FixedRegistry::take(plain).border_grid.is_none());
        }
    }

    #[test]
    fn list_and_request_rows_record_selection_flags() {
        let raw = FixedRegistry::core().into_raw();
        unsafe {
            lists::select(raw);
            list_seek::select(raw);
            requests::select(raw);
            let registry = FixedRegistry::take(raw);
            assert!(registry.lists);
            assert!(registry.list_seek);
            assert!(registry.requests);
        }
    }
}
