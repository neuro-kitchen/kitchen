use kitchen_scene::ids::Uuid7;
use kitchen_scene::{EntityId, EntityPath};

#[test]
fn paths_are_normalized_and_checked() {
    let p = EntityPath::parse("session/cam0/keypoints/").unwrap();
    assert_eq!(p.as_str(), "/session/cam0/keypoints");
    assert_eq!(p.name(), "keypoints");
    assert_eq!(p.parent().unwrap().as_str(), "/session/cam0");
    assert_eq!(EntityPath::parse("/a").unwrap().parent(), Some(EntityPath::root()));
    assert_eq!(EntityPath::root().parent(), None);
    assert!(p.is_within(&EntityPath::parse("/session").unwrap()));
    assert!(!EntityPath::parse("/sessionx").unwrap().is_within(&EntityPath::parse("/session").unwrap()));
    assert!(EntityPath::parse("/a/b c").is_err());
    assert!(EntityPath::parse("/a/../b").is_err());
}

#[test]
fn patterns_match_one_or_many_parts() {
    let p = EntityPath::parse("/session/cam0/keypoints").unwrap();
    assert!(p.matches("/session/*/keypoints"));
    assert!(p.matches("/session/**"));
    assert!(p.matches("/**/keypoints"));
    assert!(!p.matches("/session/*"));
    assert!(!p.matches("/other/**"));
}

#[test]
fn ids_are_uuid7_sorted_by_time_and_read_back() {
    let a = Uuid7::from_parts(1_700_000_000_000, [0xff; 10]);
    let text = a.to_string();
    assert_eq!(&text[14..15], "7", "version 7");
    assert!(matches!(&text[19..20], "8" | "9" | "a" | "b"), "variant 10");
    assert_eq!(Uuid7::parse(&text).unwrap(), a);
    assert_eq!(a.millis(), 1_700_000_000_000);
    assert!(Uuid7::from_parts(1, [0xff; 10]) < Uuid7::from_parts(2, [0; 10]));
    let (x, y) = (EntityId::new(), EntityId::new());
    assert_ne!(x, y);
    let json = serde_json::to_string(&x).unwrap();
    assert_eq!(serde_json::from_str::<EntityId>(&json).unwrap(), x);
    assert!(serde_json::from_str::<EntityId>("\"not-an-id\"").is_err());
}
