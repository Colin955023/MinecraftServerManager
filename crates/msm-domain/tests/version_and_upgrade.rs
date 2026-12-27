use std::cmp::Ordering;

use msm_domain::{
    FlexVersion, LoaderKind, MinecraftVersion, ServerUpgradePolicy, compare_mod_versions,
    compare_numeric_segments, normalize_mod_version, trim_leading_zeros,
};

#[test]
fn numeric_segments_compare_without_overflow() {
    assert_eq!(trim_leading_zeros("000"), "0");
    assert_eq!(trim_leading_zeros("0012"), "12");
    assert_eq!(
        compare_numeric_segments(
            trim_leading_zeros("9999999999999999999999999999999"),
            trim_leading_zeros("10000000000000000000000000000000")
        ),
        Ordering::Less
    );
    assert_eq!(
        compare_numeric_segments(trim_leading_zeros("00042"), trim_leading_zeros("42")),
        Ordering::Equal
    );
}

#[test]
fn flex_version_normalizes_and_orders_correctly() {
    assert_eq!(normalize_mod_version("v1.2.3"), "1.2.3");
    assert_eq!(normalize_mod_version("mc1.21.1-0.15.2"), "0.15.2");
    assert_eq!(normalize_mod_version("1.21-15.1.4"), "15.1.4");
    assert_eq!(normalize_mod_version("26.1-2.0.0"), "2.0.0");

    assert_eq!(
        compare_mod_versions("1.2.0", "1.2.0-beta.1"),
        Ordering::Greater
    );
    assert_eq!(
        compare_mod_versions("1.2.0+build.1", "1.2.0+build.99"),
        Ordering::Equal
    );
    assert!(FlexVersion::new("mc1.21.4-2.10.0") > FlexVersion::new("v2.2.0"));
}

#[test]
fn upgrade_policy_enforces_loader_and_direction() {
    let mc20 = MinecraftVersion::parse("1.20.4").expect("版本合法");
    let mc21 = MinecraftVersion::parse("1.21.4").expect("版本合法");

    assert!(
        ServerUpgradePolicy::validate_upgrade(LoaderKind::Vanilla, &mc20, "", &mc21, "").is_err()
    );
    assert!(
        ServerUpgradePolicy::validate_upgrade(LoaderKind::Unknown, &mc20, "", &mc21, "").is_err()
    );
    assert!(
        ServerUpgradePolicy::validate_upgrade(LoaderKind::Fabric, &mc20, "0.15.0", &mc21, "0.16.0")
            .is_ok()
    );
    assert!(
        ServerUpgradePolicy::validate_upgrade(LoaderKind::Fabric, &mc21, "0.15.0", &mc20, "0.16.0")
            .is_err()
    );
    assert!(
        ServerUpgradePolicy::validate_upgrade(LoaderKind::Fabric, &mc21, "0.15.0", &mc21, "0.16.0")
            .is_ok()
    );
    assert!(
        ServerUpgradePolicy::validate_upgrade(LoaderKind::Fabric, &mc21, "0.16.0", &mc21, "0.16.0")
            .is_err()
    );
    assert!(
        ServerUpgradePolicy::validate_upgrade(LoaderKind::Fabric, &mc21, "0.16.0", &mc21, "0.15.0")
            .is_err()
    );
    assert!(
        ServerUpgradePolicy::validate_upgrade(LoaderKind::Fabric, &mc21, "0.16.0", &mc21, "")
            .is_err()
    );
}
