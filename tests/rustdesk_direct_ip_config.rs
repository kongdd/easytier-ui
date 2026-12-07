use super::parse_config;

#[test]
fn reads_the_persisted_direct_ip_setting() {
    assert!(parse_config("[options]\ndirect-server = 'Y'\n").unwrap());
    for config in ["[options]\ndirect-server = 'N'", "[options]\ndirect-server = ''", "[options]"] {
        assert!(!parse_config(config).unwrap());
    }
    assert!(!parse_config("direct-server = 'Y'").unwrap());
}

#[test]
fn does_not_treat_invalid_settings_as_disabled() {
    for config in [
        "",
        "[options",
        "options = false",
        "[options]\ndirect-server = true",
        "[options]\ndirect-server = 'unknown'",
    ] {
        assert!(parse_config(config).is_err());
    }
}
