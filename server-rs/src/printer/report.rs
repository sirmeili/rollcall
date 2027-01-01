//! What is in a printer's AMS, read from the reports it sends.
//!
//! P1 printers send a full report only when asked; otherwise each report has just what changed.
//! `AmsView` puts them together into what every slot holds now. Reports come from the network, so
//! what makes no sense in one is skipped and is never an error.
//!
//! The AMS part of a report:
//!
//! ```json
//! {"print": {"ams": {"ams": [{"id": "0", "tray": [{"id": "0", "tray_uuid": "...",
//!   "tray_info_idx": "GFA00", "tray_type": "PLA", "tray_sub_brands": "PLA Basic",
//!   "tray_color": "000000FF", "remain": 85}, {"id": "1"}]}], "tray_exist_bits": "1"}}}
//! ```
//!
//! A tray with only an `id` is an empty slot.

use std::collections::BTreeMap;
use std::fmt::{self, Display};

use serde_json::{Map, Value};

/// Units 0 to 3 have four slots each.
const AMS_UNITS: i64 = 4;
const SLOTS: i64 = 4;
/// An AMS HT has one slot. The first is unit 128.
const FIRST_HT: i64 = 128;
const HT_UNITS: i64 = 8;

/// The parts of a tray that are read.
const TRAY_FIELDS: [&str; 6] = [
    "tray_uuid",
    "tray_info_idx",
    "tray_type",
    "tray_sub_brands",
    "tray_color",
    "remain",
];

/// A slot of an AMS unit, both counted from 0 as in the report.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Slot {
    pub unit: i64,
    pub tray: i64,
}

impl Slot {
    fn is_ht(self) -> bool {
        self.unit >= FIRST_HT
    }

    /// Its bit in `tray_exist_bits`: four for each AMS, then one for each AMS HT.
    fn bit(self) -> i64 {
        if self.is_ht() {
            AMS_UNITS * SLOTS + self.unit - FIRST_HT
        } else {
            self.unit * SLOTS + self.tray
        }
    }
}

/// `AMS 1, slot 2`, or `AMS HT 1` for its only slot.
impl Display for Slot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_ht() {
            write!(formatter, "AMS HT {}", self.unit - FIRST_HT + 1)
        } else {
            write!(formatter, "AMS {}, slot {}", self.unit + 1, self.tray + 1)
        }
    }
}

/// What a slot holds, as last reported. Any of it may be unknown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tray {
    pub tray_uuid: Option<String>,
    pub material_id: Option<String>,
    pub filament_type: Option<String>,
    pub sub_brand: Option<String>,
    pub color_rgba: Option<String>,
    pub remaining_pct: Option<i64>,
}

impl Tray {
    pub fn is_loaded(&self) -> bool {
        self.tray_uuid.is_some() || self.filament_type.is_some()
    }

    fn read(fields: &Map<String, Value>) -> Self {
        let field = |name| fields.get(name);
        Self {
            tray_uuid: field("tray_uuid").and_then(uuid),
            material_id: field("tray_info_idx").and_then(|value| text(value, 16)),
            filament_type: field("tray_type").and_then(|value| text(value, 32)),
            sub_brand: field("tray_sub_brands").and_then(|value| text(value, 64)),
            color_rgba: field("tray_color").and_then(color),
            // -1 means that the AMS doesn't know, as for a spool without a Bambu tag.
            remaining_pct: field("remain")
                .and_then(whole_number)
                .filter(|percent| (0..=100).contains(percent)),
        }
    }
}

/// Every slot of one printer's AMS units.
#[derive(Default)]
pub struct AmsView {
    slots: BTreeMap<Slot, Map<String, Value>>,
}

impl AmsView {
    /// Add a report to what is known. False if it says nothing about the AMS.
    pub fn apply(&mut self, report: &Value) -> bool {
        let Some(ams) = report["print"]["ams"].as_object() else {
            return false;
        };
        if let Some(units) = ams.get("ams").and_then(Value::as_array) {
            self.apply_units(units);
        }
        if let Some(bits) = ams.get("tray_exist_bits").and_then(exist_bits) {
            for (slot, fields) in &mut self.slots {
                if bits >> slot.bit() & 1 == 0 {
                    fields.clear();
                }
            }
        }
        true
    }

    pub fn trays(&self) -> Vec<(Slot, Tray)> {
        let slots = self.slots.iter();
        slots
            .map(|(slot, fields)| (*slot, Tray::read(fields)))
            .collect()
    }

    fn apply_units(&mut self, units: &[Value]) {
        let mut present = Vec::new();
        let most = usize::try_from(AMS_UNITS + HT_UNITS).unwrap_or(0);
        for unit in units.iter().take(most) {
            let (Some(number), Some(trays)) = (unit_number(&unit["id"]), unit["tray"].as_array())
            else {
                continue;
            };
            present.push(number);
            let slots = if number >= FIRST_HT { 1 } else { SLOTS };
            for tray in trays.iter().take(usize::try_from(slots).unwrap_or(0)) {
                let id = whole_number(&tray["id"]).filter(|id| (0..slots).contains(id));
                let (Some(id), Some(tray)) = (id, tray.as_object()) else {
                    continue;
                };
                let known = self
                    .slots
                    .entry(Slot {
                        unit: number,
                        tray: id,
                    })
                    .or_default();
                let mut fields = tray
                    .iter()
                    .filter(|(name, _)| TRAY_FIELDS.contains(&name.as_str()))
                    .peekable();
                if fields.peek().is_none() {
                    // Only an id: the slot is empty.
                    known.clear();
                }
                known.extend(fields.map(|(name, value)| (name.clone(), value.clone())));
            }
        }
        // A list of units is always whole, so a unit that isn't in it was removed.
        self.slots.retain(|slot, _| present.contains(&slot.unit));
    }
}

fn unit_number(id: &Value) -> Option<i64> {
    let known = |number: &i64| {
        (0..AMS_UNITS).contains(number) || (FIRST_HT..FIRST_HT + HT_UNITS).contains(number)
    };
    whole_number(id).filter(known)
}

/// A number, or text with one of up to six digits.
fn whole_number(value: &Value) -> Option<i64> {
    let Some(text) = value.as_str() else {
        return value.as_i64();
    };
    let text = text.trim();
    let digits = text.strip_prefix('-').unwrap_or(text);
    let is_number = (1..=6).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit());
    is_number.then(|| text.parse().ok()).flatten()
}

fn is_hex(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// One to sixteen hex digits.
fn exist_bits(value: &Value) -> Option<u64> {
    let usable = |text: &&str| (1..=16).contains(&text.len()) && is_hex(text);
    let text = value.as_str().filter(usable)?;
    u64::from_str_radix(text, 16).ok()
}

fn text(value: &Value, longest: usize) -> Option<String> {
    let text = value.as_str()?.trim();
    let fits = (1..=longest).contains(&text.chars().count());
    fits.then(|| text.to_owned())
}

/// A tray's UUID. All zeros stand for none.
fn uuid(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    let usable = text.len() == 32 && is_hex(text) && text.bytes().any(|byte| byte != b'0');
    usable.then(|| text.to_uppercase())
}

/// RRGGBBAA. A color without its last part isn't transparent.
fn color(value: &Value) -> Option<String> {
    let text = value.as_str().filter(|text| is_hex(text))?;
    match text.len() {
        8 => Some(text.to_uppercase()),
        6 => Some(text.to_uppercase() + "FF"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{from_str, json};

    use super::*;

    /// A report in tests/reports.
    fn view_of(reports: &[&str]) -> AmsView {
        let mut view = AmsView::default();
        for report in reports {
            view.apply(&from_str(report).unwrap());
        }
        view
    }

    const FULL: &str = include_str!("../../tests/reports/pushall.json");
    const CHANGE: &str = include_str!("../../tests/reports/remain-delta.json");
    const NO_AMS: &str = include_str!("../../tests/reports/no-ams.json");
    const UNLOADED: &str = include_str!("../../tests/reports/unloaded.json");
    const P1S: &str = include_str!("../../tests/reports/p1s-pushall.json");

    fn one_tray(unit: &Value, tray: &Value) -> Value {
        json!({"print": {"ams": {"ams": [{"id": unit, "tray": [tray]}]}}})
    }

    fn loaded(view: &AmsView) -> Vec<bool> {
        let trays = view.trays().into_iter();
        trays.map(|(_, tray)| tray.is_loaded()).collect()
    }

    fn some(text: &str) -> Option<String> {
        Some(text.to_owned())
    }

    #[test]
    fn a_full_report_gives_every_slot() {
        let expected = [
            Tray {
                tray_uuid: some("A1B2C3D4E5F60718293A4B5C6D7E8F90"),
                material_id: some("GFA00"),
                filament_type: some("PLA"),
                sub_brand: some("PLA Basic"),
                color_rgba: some("000000FF"),
                remaining_pct: Some(85),
            },
            Tray::default(),
            Tray {
                material_id: some("GFG99"),
                filament_type: some("PETG"),
                color_rgba: some("FF6A13FF"),
                ..Tray::default()
            },
            Tray {
                tray_uuid: some("0F1E2D3C4B5A69788796A5B4C3D2E1F0"),
                material_id: some("GFG02"),
                filament_type: some("PETG"),
                sub_brand: some("PETG HF"),
                color_rgba: some("515151FF"),
                remaining_pct: Some(0),
            },
        ];
        let slots = (0..4).map(|tray| Slot { unit: 0, tray });
        let expected: Vec<(Slot, Tray)> = slots.zip(expected).collect();
        let view = view_of(&[FULL]);

        assert_eq!(view.trays(), expected);
        assert_eq!(loaded(&view), [true, false, true, true]);
    }

    #[test]
    fn a_change_is_added_to_what_is_known() {
        let trays = view_of(&[FULL, CHANGE]).trays();

        assert_eq!(trays[0].1.remaining_pct, Some(80));
        assert_eq!(
            trays[0].1.tray_uuid,
            some("A1B2C3D4E5F60718293A4B5C6D7E8F90")
        );
        assert_eq!(trays[3].1.remaining_pct, Some(0));
    }

    #[test]
    fn a_report_without_an_ams_changes_nothing() {
        let mut view = view_of(&[FULL]);

        assert!(!view.apply(&from_str(NO_AMS).unwrap()));
        assert_eq!(view.trays(), view_of(&[FULL]).trays());
    }

    #[test]
    fn a_slot_can_become_empty() {
        assert_eq!(view_of(&[FULL, UNLOADED]).trays()[3].1, Tray::default());

        let mut view = view_of(&[FULL]);
        view.apply(&json!({"print": {"ams": {"tray_exist_bits": "1"}}}));
        assert_eq!(loaded(&view), [true, false, false, false]);
    }

    #[test]
    fn the_slots_that_exist_are_one_to_sixteen_hex_digits() {
        for (bits, expected) in [
            ("0000000000000001", [true, false, false, false]),
            ("00000000000000001", [true, false, true, true]),
            (" 1", [true, false, true, true]),
            ("", [true, false, true, true]),
        ] {
            let mut view = view_of(&[FULL]);
            view.apply(&json!({"print": {"ams": {"tray_exist_bits": bits}}}));
            assert_eq!(loaded(&view), expected, "{bits:?}");
        }
    }

    #[test]
    fn a_unit_that_is_not_in_the_list_was_removed() {
        let mut view = view_of(&[FULL]);
        view.apply(&one_tray(
            &json!("1"),
            &json!({"id": "0", "tray_type": "ABS"}),
        ));

        let abs = Tray {
            filament_type: some("ABS"),
            ..Tray::default()
        };
        assert_eq!(view.trays(), [(Slot { unit: 1, tray: 0 }, abs)]);
    }

    /// Captured from a P1S with an AMS and an AMS HT, with its identifiers replaced.
    #[test]
    fn a_real_report_with_an_ams_ht_is_read() {
        let mut view = view_of(&[P1S]);
        let trays = view.trays();

        let slots: Vec<String> = trays.iter().map(|(slot, _)| slot.to_string()).collect();
        assert_eq!(
            slots,
            [
                "AMS 1, slot 1",
                "AMS 1, slot 2",
                "AMS 1, slot 3",
                "AMS 1, slot 4",
                "AMS HT 1",
            ]
        );
        let remaining: Vec<Option<i64>> =
            trays.iter().map(|(_, tray)| tray.remaining_pct).collect();
        assert_eq!(remaining, [85, 37, 83, 74, 6].map(Some));
        assert_eq!(trays[4].1.material_id, some("GFG02"));
        assert_eq!(trays[4].1.sub_brand, some("PETG HF"));
        assert!(trays.iter().all(|(_, tray)| tray.tray_uuid.is_some()));

        view.apply(&json!({"print": {"ams": {"tray_exist_bits": "f"}}}));
        assert_eq!(loaded(&view), [true, true, true, true, false]);
    }

    #[test]
    fn an_ams_ht_has_one_slot() {
        let mut view = AmsView::default();
        let trays = json!([{"id": "0", "tray_type": "PLA"}, {"id": "1", "tray_type": "PETG"}]);
        view.apply(&json!({"print": {"ams": {"ams": [{"id": "130", "tray": trays}]}}}));

        let slots: Vec<String> = view
            .trays()
            .iter()
            .map(|(slot, _)| slot.to_string())
            .collect();
        assert_eq!(slots, ["AMS HT 3"]);
    }

    #[test]
    fn what_makes_no_sense_is_skipped() {
        let units = |units: Value| json!({"print": {"ams": {"ams": units}}});
        let tray = json!({"id": "0", "tray_type": "PLA"});
        for report in [
            Value::Null,
            json!("text"),
            json!([]),
            json!({"print": null}),
            json!({"print": {"ams": "x"}}),
            units(json!("x")),
            units(json!([null, {"id": "x", "tray": []}, {"id": "0", "tray": null}])),
            units(json!([{"id": 99, "tray": []}])),
            units(json!([{"id": "0", "tray": [null, {"id": "9"}, {"id": true}]}])),
            json!({"print": {"ams": {"tray_exist_bits": "zz"}}}),
            one_tray(&json!("4"), &tray),
            one_tray(&json!("127"), &tray),
            one_tray(&json!("136"), &tray),
            one_tray(&json!("-1"), &tray),
        ] {
            let mut view = AmsView::default();
            view.apply(&report);
            assert_eq!(view.trays(), [], "{report}");
        }
    }

    #[test]
    fn the_fields_of_a_tray_are_cleaned() {
        let nothing = Tray::default;
        for (fields, expected) in [
            (
                json!({"id": 0, "tray_uuid": "not-hex", "remain": "55"}),
                Tray {
                    remaining_pct: Some(55),
                    ..nothing()
                },
            ),
            (
                json!({"id": 0, "tray_uuid": "a".repeat(32)}),
                Tray {
                    tray_uuid: Some("A".repeat(32)),
                    ..nothing()
                },
            ),
            (
                json!({"id": 0, "tray_color": "ff0000"}),
                Tray {
                    color_rgba: some("FF0000FF"),
                    ..nothing()
                },
            ),
            (
                json!({"id": 0, "tray_color": "red", "remain": 101}),
                nothing(),
            ),
            (
                json!({"id": 0, "tray_type": "  ", "remain": true}),
                nothing(),
            ),
            (
                json!({"id": 0, "tray_type": "x".repeat(33), "remain": "1.5"}),
                nothing(),
            ),
            (
                json!({"id": 0, "tray_info_idx": 7, "remain": -1}),
                nothing(),
            ),
        ] {
            let mut view = AmsView::default();
            view.apply(&one_tray(&json!(0), &fields));
            assert_eq!(
                view.trays(),
                [(Slot { unit: 0, tray: 0 }, expected)],
                "{fields}"
            );
        }
    }
}
