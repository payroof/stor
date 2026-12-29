//! Time as the rest of Stor uses it: Unix seconds.
pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
pub fn rfc(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0)
        .unwrap_or_default()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}
/// A wall clock's time as written, with no time zone: `2026-12-31T19:30`.
pub fn wall(t: i64) -> String {
    chrono::DateTime::from_timestamp(t, 0)
        .map(|t| t.format("%Y-%m-%dT%H:%M").to_string())
        .unwrap_or_default()
}
