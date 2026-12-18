//! @ref LLP 1060 — Resolve fixed messages at build time and bake the
//! remaining lookups after lowering every body.

use super::*;
use crate::expr::compile;
use contract_types::strings::Strings;
use exact_plan::strings::{fill, MAX_STRING};
use exact_plan::Stdlib;

fn default_catalog_only(strings: &Strings) -> bool {
    strings.base == "en" && strings.tables.len() == 1
}

impl<'a> Lowerer<'a> {
    /// A runtime `t` takes the locale slot, key and placeholder name/value pairs.
    pub(crate) fn text_call(
        &mut self,
        asm: &mut Asm,
        args: &[Expr],
        span: Span,
        scope: &Scope,
        locals: &mut u16,
    ) -> Result<Ty, LowerError> {
        let (Some(Expr::Str(key, _)), Some(strings)) = (args.first(), &self.types.shapes.strings)
        else {
            return err(
                "lower-strings",
                "`t` needs its key and the app's tables",
                span,
            );
        };
        if args.len() == 1 && default_catalog_only(strings) {
            // The checker matched every placeholder. Only message escapes remain.
            let Some(text) = fill(&strings.base_table()[key], |_| None, MAX_STRING) else {
                return err(
                    "lower-strings",
                    format!("shorten `{key}` in strings/en.json to at most {MAX_STRING} bytes"),
                    span,
                );
            };
            asm.str(self.b.str(&text));
            return Ok(Ty::String);
        }
        let slot = self.locale_slot()?;
        self.texts_used.insert(key.clone());
        asm.load_slot(slot).str(self.b.str(key));
        for arg in &args[1..] {
            let Expr::NamedArg(name, value, _) = arg else {
                return err(
                    "lower-strings",
                    "a placeholder is filled by name",
                    arg.span(),
                );
            };
            asm.str(self.b.str(name));
            if !compile(self, asm, value, scope, locals)?.is_string() {
                asm.call(Stdlib::ToString);
            }
        }
        asm.list(crate::expr::members(2 * (args.len() - 1), span)?);
        asm.call(Stdlib::T);
        if let Some(sites) = self.sites.as_mut().and_then(|s| s.translations.as_mut()) {
            sites.insert(span);
        }
        Ok(Ty::String)
    }

    fn locale_slot(&mut self) -> Result<exact_plan::SlotsId, LowerError> {
        if let Some(slot) = self.locale {
            return Ok(slot);
        }
        let ty = self.ty_id(&Ty::String)?;
        let base = &self.types.shapes.strings.as_ref().expect("strings").base;
        let init = self.b.constant(&Value::str(base));
        let slot = self.b.slot("#locale", ty, init);
        self.locale = Some(slot);
        Ok(slot)
    }

    /// The tables' names, base first and the rest in name order.
    fn table_names(&self) -> Vec<&'a str> {
        let Some(strings) = &self.types.shapes.strings else {
            return Vec::new();
        };
        let base = strings.base.as_str();
        let names = strings.tables.keys().map(String::as_str);
        let others = names.filter(|s| *s != base);
        std::iter::once(base).chain(others).collect()
    }

    /// Pass a format slot when a table differs from en-US, or the empty
    /// string for default formatting (LLP 1054.000.003 D6).
    pub(crate) fn push_format_locale(&mut self, asm: &mut Asm) -> Result<(), LowerError> {
        if self.format.is_none() {
            let names = self.table_names();
            self.format = Some(None);
            if crate::formats::records(names.iter().copied()).is_some() {
                let ty = self.ty_id(&Ty::String)?;
                let init = self.b.constant(&Value::str(names[0]));
                self.format = Some(Some(self.b.slot("#format", ty, init)));
            }
        }
        if let Some(slot) = self.format.flatten() {
            asm.load_slot(slot);
        } else {
            asm.str(self.b.str(""));
        }
        Ok(())
    }

    /// Keep data-only tables for locale selection, direction and exactTime.
    pub(super) fn bake_texts(&mut self) -> Result<(), LowerError> {
        let Some(strings) = &self.types.shapes.strings else {
            return Ok(());
        };
        if default_catalog_only(strings)
            && self.locale.is_none()
            && self.format.is_none()
            && !self.sets_locale
        {
            let plan = self.b.plan();
            let projects_locale = plan.resources.iter().any(|row| {
                plan.str(row.source) == "exactTime"
                    && plan.field_index(row.ty, "resolvedLocale").is_some()
            });
            if !projects_locale {
                return Ok(());
            }
        }
        let names = self.table_names();
        let slot = self.locale_slot()?;
        let formats = self.format.flatten();
        let records = formats.and_then(|_| crate::formats::records(names.iter().copied()));
        let direction = icu_locale::LocaleDirectionality::new_extended();
        for (i, locale) in names.into_iter().enumerate() {
            let table = &strings.tables[locale];
            let texts: Vec<(&str, &str)> = self
                .texts_used
                .iter()
                .filter_map(|key| Some((key.as_str(), table.get(key)?.as_str())))
                .collect();
            let rtl = locale
                .parse::<icu_locale::Locale>()
                .ok()
                .is_some_and(|locale| direction.is_right_to_left(&locale.id));
            let format = records.as_ref().map_or("", |r| r[i].as_str());
            self.b.locale(locale, rtl, format, &texts);
        }
        self.b.set_locale(slot);
        if let Some(format) = formats {
            self.b.set_format(format);
        }
        Ok(())
    }
}
