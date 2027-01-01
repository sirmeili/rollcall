//! What a tag says.

use serde::{Serialize, Serializer};
use time::PrimitiveDateTime;
use time::macros::format_description;

/// What was read from one Bambu Lab tag. As JSON it is what an event stores beside the raw
/// blocks.
///
/// Hexadecimal values are in upper case. The fields that the public block map isn't sure of are
/// None when their bytes hold no usable value.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TagRecord {
    pub decoder_version: i64,
    pub tag_uid: String,
    /// The same on both of a spool's tags: it is the spool (ADR-0002).
    pub tray_uid: String,
    /// Every roll of a product has the same material, variant and color.
    pub material_id: String,
    pub variant_id: String,
    pub filament_type: String,
    pub detailed_filament_type: String,
    pub color_rgba: String,
    pub second_color_rgba: Option<String>,
    pub spool_weight_g: u16,
    pub filament_diameter_mm: Option<f64>,
    pub nozzle_diameter_mm: Option<f64>,
    pub spool_width_mm: Option<f64>,
    pub filament_length_m: Option<u16>,
    pub drying_temp_c: u16,
    pub drying_time_h: u16,
    pub bed_temp_type: u16,
    pub bed_temp_c: u16,
    pub max_hotend_temp_c: u16,
    pub min_hotend_temp_c: u16,
    /// In the factory's time zone, which the tag doesn't say.
    #[serde(serialize_with = "as_iso_time")]
    pub production_date: Option<PrimitiveDateTime>,
}

fn as_iso_time<S: Serializer>(
    time: &Option<PrimitiveDateTime>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let format = format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]");
    let text = time.map(|time| time.format(format));
    text.transpose()
        .map_err(serde::ser::Error::custom)?
        .serialize(serializer)
}
