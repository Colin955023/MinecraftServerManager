use std::collections::BTreeMap;

use msm_core::{PropertiesDocumentCodec, ServerPropertiesValidator};

#[test]
fn parses_and_serializes_properties_spec() {
    let input = "\
# comment
! another comment
motd = \\u4F60\\u597D\\ 世界 \\
    # still value  
server-port: 25565
key\\ with\\ space = value=1
";
    let parsed = PropertiesDocumentCodec::parse(input);
    assert_eq!(
        parsed.get("motd").map(String::as_str),
        Some("你好 世界 # still value  ")
    );
    assert_eq!(parsed.get("server-port").map(String::as_str), Some("25565"));
    assert_eq!(
        parsed.get("key with space").map(String::as_str),
        Some("value=1")
    );

    let mut map = BTreeMap::new();
    map.insert("#sharp".to_owned(), " leading ".to_owned());
    map.insert("multi".to_owned(), "a\nb".to_owned());
    let serialized = PropertiesDocumentCodec::serialize(&map, Some("line1\nline2"));
    assert!(serialized.starts_with("# line1\n# line2\n"));
    let round_trip = PropertiesDocumentCodec::parse(&serialized);
    assert_eq!(round_trip, map);
}

#[test]
fn validates_server_properties_rules() {
    assert!(ServerPropertiesValidator::validate_property("server-port", "25565", None).is_ok());
    assert!(ServerPropertiesValidator::validate_property("server-port", "0", None).is_err());
    assert!(ServerPropertiesValidator::validate_property("server-port", "65535", None).is_err());

    assert!(ServerPropertiesValidator::validate_property("server-ip", "", None).is_ok());
    assert!(ServerPropertiesValidator::validate_property("server-ip", "127.0.0.1", None).is_ok());
    assert!(ServerPropertiesValidator::validate_property("server-ip", "::1", None).is_ok());
    assert!(ServerPropertiesValidator::validate_property("server-ip", "localhost", None).is_ok());
    assert!(ServerPropertiesValidator::validate_property("server-ip", "127.1", None).is_err());
    assert!(
        ServerPropertiesValidator::validate_property("server-ip", "01.02.03.04", None).is_err()
    );

    assert!(ServerPropertiesValidator::validate_property("view-distance", "10", None).is_ok());
    assert!(ServerPropertiesValidator::validate_property("view-distance", "1", None).is_err());
    assert!(ServerPropertiesValidator::validate_property("gamemode", "survival", None).is_ok());
    assert!(ServerPropertiesValidator::validate_property("gamemode", "god", None).is_err());
    assert!(ServerPropertiesValidator::validate_property("online-mode", "true", None).is_ok());
    assert!(ServerPropertiesValidator::validate_property("online-mode", "yes", None).is_err());
}
