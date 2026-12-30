//! The names of the time zones, such as `America/New_York`.

/// Whether there is a time zone with exactly this name, in the same case.
pub fn is_time_zone(name: &str) -> bool {
    jiff_tzdb::available().any(|known| known == name)
}
