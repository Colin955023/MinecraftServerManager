use std::collections::BTreeMap;

use msm_core::{PropertiesDocumentCodec, ServerPropertiesValidator};

#[test]
fn parses_and_serializes_properties_spec() {
    let input = concat!(
        "# comment\n",
        "! another comment\n",
        "motd = \\u4F60\\u597D\\ 世界 \\\n",
        "    # still value  \n",
        "server-port: 25565\n",
        "key\\ with\\ space = value=1\n",
    );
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
    assert!(
        ServerPropertiesValidator::validate_property_for_language(
            "server-port",
            "25565",
            None,
            false
        )
        .is_ok()
    );
    assert!(
        ServerPropertiesValidator::validate_property_for_language("server-port", "0", None, false)
            .is_err()
    );
    assert!(
        ServerPropertiesValidator::validate_property_for_language(
            "server-port",
            "65535",
            None,
            false
        )
        .is_err()
    );

    assert!(
        ServerPropertiesValidator::validate_property_for_language("server-ip", "", None, false)
            .is_ok()
    );
    assert!(
        ServerPropertiesValidator::validate_property_for_language(
            "server-ip",
            "127.0.0.1",
            None,
            false
        )
        .is_ok()
    );
    assert!(
        ServerPropertiesValidator::validate_property_for_language("server-ip", "::1", None, false)
            .is_ok()
    );
    assert!(
        ServerPropertiesValidator::validate_property_for_language(
            "server-ip",
            "localhost",
            None,
            false
        )
        .is_ok()
    );
    assert!(
        ServerPropertiesValidator::validate_property_for_language(
            "server-ip",
            "127.1",
            None,
            false
        )
        .is_err()
    );
    assert!(
        ServerPropertiesValidator::validate_property_for_language(
            "server-ip",
            "01.02.03.04",
            None,
            false
        )
        .is_err()
    );

    assert!(
        ServerPropertiesValidator::validate_property_for_language(
            "view-distance",
            "10",
            None,
            false
        )
        .is_ok()
    );
    assert!(
        ServerPropertiesValidator::validate_property_for_language(
            "view-distance",
            "1",
            None,
            false
        )
        .is_err()
    );
    assert!(
        ServerPropertiesValidator::validate_property_for_language(
            "gamemode", "survival", None, false
        )
        .is_ok()
    );
    assert!(
        ServerPropertiesValidator::validate_property_for_language("gamemode", "god", None, false)
            .is_err()
    );
    assert!(
        ServerPropertiesValidator::validate_property_for_language(
            "online-mode",
            "true",
            None,
            false
        )
        .is_ok()
    );
    assert!(
        ServerPropertiesValidator::validate_property_for_language(
            "online-mode",
            "yes",
            None,
            false
        )
        .is_err()
    );
}

#[test]
fn validates_server_properties_for_language_returns_localized_messages() {
    let en_port_err =
        ServerPropertiesValidator::validate_property_for_language("server-port", "0", None, true)
            .expect_err("port 0 should fail in English");
    assert!(
        en_port_err.contains("Port server-port must be between 1 and 65534"),
        "unexpected English port error: {en_port_err}"
    );
    assert!(
        !en_port_err
            .chars()
            .any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)),
        "English validation message should not contain CJK: {en_port_err}"
    );

    let zh_port_err =
        ServerPropertiesValidator::validate_property_for_language("server-port", "0", None, false)
            .expect_err("port 0 should fail in Zh-TW");
    assert!(
        zh_port_err.contains("通訊埠 server-port"),
        "unexpected Zh-TW port error: {zh_port_err}"
    );

    let en_ip_err =
        ServerPropertiesValidator::validate_property_for_language("server-ip", "127.1", None, true)
            .expect_err("invalid IP should fail in English");
    assert!(en_ip_err.contains("valid IP address"));
}
