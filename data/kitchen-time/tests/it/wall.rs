//! Copied unchanged from dspk-ops' time/wall.rs.

use kitchen_time::wall::rfc3339_utc;


#[test]
fn dates_are_the_civil_ones() {
    assert_eq!(rfc3339_utc(0), "1970-01-01T00:00:00Z");
    assert_eq!(rfc3339_utc(1_763_377_923), "2025-11-17T11:12:03Z");
    assert_eq!(rfc3339_utc(951_782_400), "2000-02-29T00:00:00Z");
}
