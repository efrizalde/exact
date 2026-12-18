//! Preferences for named Apple apps (LLP 1172.009 E3, E4).
use core_foundation::{base::TCFType, propertylist::CFPropertyList, string::CFString};
use core_foundation_sys::{
    bundle::{CFBundleGetIdentifier, CFBundleGetMainBundle},
    preferences::{
        kCFPreferencesCurrentApplication, CFPreferencesCopyAppValue, CFPreferencesSetAppValue,
    },
};
use exact_core_plan::RootSettings;
use exact_plan::{Plan, SlotsId, Value};
use exact_plan_observe::{decode, encode, PERSIST_LIMIT};
use std::sync::Arc;

#[cfg(all(exact_host_appkit, exact_root_settings))]
mod probe;

pub(super) fn install(engine: &mut crate::CoreEngine) {
    // SAFETY: Get returns a borrowed reference. Retain it only for conversion.
    let bundle = unsafe {
        let main = CFBundleGetMainBundle();
        if main.is_null() {
            return;
        }
        let id = CFBundleGetIdentifier(main);
        if id.is_null() {
            return;
        }
        CFString::wrap_under_get_rule(id).to_string()
    };
    let preferences = Preferences { bundle };
    #[cfg(all(exact_host_appkit, exact_root_settings))]
    if let Some(directory) = probe::directory() {
        engine.set_root_settings(Arc::new(probe::Probe(preferences, directory)));
        return;
    }
    engine.set_root_settings(Arc::new(preferences));
}

struct Preferences {
    bundle: String,
}

impl Preferences {
    // Standalone installs retain existing keys. A shared host keeps each named
    // app in its own namespace within the host's preferences domain.
    fn key(&self, plan: &Plan, id: SlotsId) -> Option<CFString> {
        let name = plan.str(plan.slot(id).name);
        let app = &plan.app_id;
        if app.is_empty() {
            return None;
        }
        Some(CFString::new(&if app == &self.bundle {
            format!("exact.state.{name}")
        } else {
            format!("exact.app.{app}.state.{name}")
        }))
    }
}

impl RootSettings for Preferences {
    fn load(&self, plan: &Plan, id: SlotsId) -> Option<Value> {
        let key = self.key(plan, id)?;
        // SAFETY: The key is alive for the call. Copy transfers one owned
        // reference of an unknown property-list type, or null for an absent key.
        let value = unsafe {
            let raw = CFPreferencesCopyAppValue(
                key.as_concrete_TypeRef(),
                kCFPreferencesCurrentApplication,
            );
            if raw.is_null() {
                return None;
            }
            CFPropertyList::wrap_under_create_rule(raw)
        };
        let string = value.downcast_into::<CFString>()?;
        if string.char_len() as usize > PERSIST_LIMIT {
            return None;
        }
        let text = string.to_string();
        if text.len() > PERSIST_LIMIT {
            return None;
        }
        decode(plan, plan.slot(id).ty, text.as_bytes())
    }

    fn save(&self, plan: &Plan, id: SlotsId, value: &Value) {
        let Some(key) = self.key(plan, id) else {
            return;
        };
        let mut text = String::new();
        encode(value, &mut text);
        if text.len() > PERSIST_LIMIT {
            return;
        }
        let value = CFString::new(&text);
        // SAFETY: Both immutable strings live through Set. Preferences schedules
        // the disk write so a UI turn never forces a synchronous flush.
        unsafe {
            CFPreferencesSetAppValue(
                key.as_concrete_TypeRef(),
                value.as_CFTypeRef(),
                kCFPreferencesCurrentApplication,
            );
        }
    }
}

#[cfg(test)]
mod tests;
