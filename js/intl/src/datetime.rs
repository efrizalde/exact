use crate::{DateTimeOptions, FormatPart, StyleLength};
use icu_datetime::fieldsets::builder::{DateFields, FieldSetBuilder, ZoneStyle};
use icu_datetime::fieldsets::enums::CompositeFieldSet;
use icu_datetime::options::{Alignment, Length, TimePrecision, YearStyle};
use icu_datetime::provider::names::{MonthNames, WeekdayNames};
use icu_datetime::provider::semantic_skeletons::marker_attrs;
use icu_provider::prelude::*;
use std::any::TypeId;
use std::fmt;
use writeable::adapters::CoreWriteAsPartsWrite;
use writeable::{Part, PartsWrite};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Width {
    Numeric,
    TwoDigit,
    Long,
    Short,
    Narrow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DateComponents {
    weekday: Option<Width>,
    year: Option<Width>,
    month: Option<Width>,
    day: Option<Width>,
}

impl DateTimeOptions {
    pub fn validate_styles(&self) -> Result<(), &'static str> {
        if self.components != DateComponents::default()
            && (self.date_style.is_some() || self.time_style.is_some())
        {
            return Err("DateTimeFormat cannot combine date fields with styles");
        }
        Ok(())
    }

    pub(crate) fn fieldset(&self) -> Result<CompositeFieldSet, String> {
        self.validate_styles()?;
        let mut fields = FieldSetBuilder::new();
        if self.date_style.is_none() && self.time_style.is_none() {
            self.components.apply(&mut fields);
        } else {
            if let Some(date) = self.date_style {
                fields.date_fields = Some(if date == StyleLength::Full {
                    DateFields::YMDE
                } else {
                    DateFields::YMD
                });
                fields.length = Some(match date {
                    StyleLength::Full | StyleLength::Long => Length::Long,
                    StyleLength::Medium => Length::Medium,
                    StyleLength::Short => Length::Short,
                });
            }
            if let Some(time) = self.time_style {
                fields.time_precision = Some(if time == StyleLength::Short {
                    TimePrecision::Minute
                } else {
                    TimePrecision::Second
                });
                if self.time_zone.is_some() {
                    fields.zone_style = Some(ZoneStyle::SpecificShort);
                }
            }
        }
        fields.build_composite().map_err(|e| e.to_string())
    }
}

impl DateComponents {
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        let field = match key {
            "weekday" => &mut self.weekday,
            "year" => &mut self.year,
            "month" => &mut self.month,
            "day" => &mut self.day,
            _ => return Err(format!("unknown DateTimeFormat field: {key}")),
        };
        *field = Some(match (key, value) {
            ("year" | "month" | "day", "numeric") => Width::Numeric,
            ("year" | "month" | "day", "2-digit") => Width::TwoDigit,
            ("month" | "weekday", "short") => Width::Short,
            ("month" | "weekday", "long") => Width::Long,
            ("month" | "weekday", "narrow") => Width::Narrow,
            _ => return Err(format!("invalid DateTimeFormat {key}: {value}")),
        });
        Ok(())
    }

    fn apply(mut self, fields: &mut FieldSetBuilder) {
        if self == Self::default() {
            self.year = Some(Width::Numeric);
            self.month = Some(Width::Numeric);
            self.day = Some(Width::Numeric);
        }
        // ICU uses the closest available field set for sparse combinations.
        fields.date_fields = Some(match (self.year, self.month, self.day, self.weekday) {
            (Some(_), _, _, Some(_)) => DateFields::YMDE,
            (_, Some(_), _, Some(_)) => DateFields::MDE,
            (_, _, Some(_), Some(_)) => DateFields::DE,
            (_, _, _, Some(_)) => DateFields::E,
            (Some(_), _, Some(_), _) => DateFields::YMD,
            (Some(_), Some(_), _, _) => DateFields::YM,
            (Some(_), _, _, _) => DateFields::Y,
            (_, Some(_), Some(_), _) => DateFields::MD,
            (_, Some(_), _, _) => DateFields::M,
            _ => DateFields::D,
        });
        fields.length = Some(match (self.month, self.weekday) {
            (Some(Width::Long | Width::Short | Width::Narrow), _) | (None, Some(Width::Long)) => {
                Length::Long
            }
            (None, Some(_)) => Length::Medium,
            _ => Length::Short,
        });
        if self.year == Some(Width::Numeric) {
            fields.year_style = Some(YearStyle::Full);
        }
        if self.day == Some(Width::TwoDigit) || self.month == Some(Width::TwoDigit) {
            fields.alignment = Some(Alignment::Column);
        }
    }
}

// ICU selects a single pattern length. Resolve the two name widths independently
// when loading that pattern's data, preserving its grammatical context.
pub(crate) struct DateProvider<P> {
    pub(crate) data: P,
    pub(crate) components: DateComponents,
}

impl<M: DataMarker, P: DataProvider<M>> DataProvider<M> for DateProvider<P> {
    fn load(&self, mut request: DataRequest) -> Result<DataResponse<M>, DataError> {
        let kind = TypeId::of::<M::DataStruct>();
        let width = if kind == TypeId::of::<WeekdayNames>() {
            self.components.weekday
        } else if kind == TypeId::of::<MonthNames>() {
            self.components.month
        } else {
            None
        };
        let length = match width {
            Some(Width::Long) => marker_attrs::Length::Wide,
            Some(Width::Short) => marker_attrs::Length::Abbr,
            Some(Width::Narrow) => marker_attrs::Length::Narrow,
            _ => return self.data.load(request),
        };
        if let Some((context, original)) =
            marker_attrs::name_marker_attr_info(request.id.marker_attributes)
        {
            // Numeric patterns can supply the month suffix as a separate literal.
            if original != marker_attrs::Length::Numeric {
                request.id.marker_attributes = marker_attrs::name_attr_for(context, length);
            }
        }
        self.data.load(request)
    }
}

#[derive(Default)]
pub(crate) struct DateParts(pub(crate) Vec<FormatPart>);

impl fmt::Write for DateParts {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        if text.is_empty() {
            return Ok(());
        }
        if let Some(last) = self.0.last_mut().filter(|p| p.part_type == "literal") {
            last.value.push_str(text);
        } else {
            self.0.push(FormatPart {
                part_type: "literal",
                value: text.to_owned(),
            });
        }
        Ok(())
    }
}

impl PartsWrite for DateParts {
    // Nested number annotations belong to the enclosing calendar field.
    type SubPartsWrite = CoreWriteAsPartsWrite<String>;

    fn with_part(
        &mut self,
        part: Part,
        mut write: impl FnMut(&mut Self::SubPartsWrite) -> fmt::Result,
    ) -> fmt::Result {
        let mut text = CoreWriteAsPartsWrite(String::new());
        write(&mut text)?;
        self.0.push(FormatPart {
            part_type: part.value,
            value: text.0,
        });
        Ok(())
    }
}
