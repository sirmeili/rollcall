//! The settings in the environment are checked when the server starts. One that is wrong stops it,
//! and the log names the setting, but not the value, which may be a secret.

mod support;

use rstest::rstest;
use support::program::Program;

const ANY_PORT: [&str; 2] = ["--listen", "127.0.0.1:0"];

#[rstest]
#[case::networks("TRUSTED_NETWORKS", "10.0.0.0/8,at-home")]
#[case::proxies("FORWARDED_ALLOW_IPS", "a-proxy")]
#[case::too_few_days("SESSION_DAYS", "0")]
#[case::too_many_days("SESSION_DAYS", "366")]
#[case::no_days("SESSION_DAYS", "")]
#[case::time_zone("TZ", "Mars/Olympus")]
#[case::sync("CATALOG_SYNC", "hourly")]
#[case::no_sync("CATALOG_SYNC", "")]
#[case::sync_with_spaces("CATALOG_SYNC", " weekly ")]
#[case::low_cutoff("SIMILARITY_CUTOFF", "0.4")]
#[case::high_cutoff("SIMILARITY_CUTOFF", "50.1")]
#[case::cutoff_that_is_no_number("SIMILARITY_CUTOFF", "nan")]
#[case::cutoff_in_words("SIMILARITY_CUTOFF", "a dozen")]
#[case::store("STORE_ADDRESS", "https://eu.store.bambulab.com/search")]
#[case::no_store("STORE_ADDRESS", "")]
#[case::currency("CURRENCY", "pounds")]
#[case::no_currency("CURRENCY", "")]
#[case::cookies("COOKIE_SECURE", "perhaps")]
#[case::salt_that_is_not_hex("BAMBU_KDF_SALT", "xyz123")]
#[case::half_a_byte_of_salt("BAMBU_KDF_SALT", "abc")]
#[case::broker("MQTT_URL", "http://a-broker")]
#[case::password_in_the_broker("MQTT_URL", "mqtt://someone:secret@a-broker")]
#[case::discovery_prefix("HA_DISCOVERY_PREFIX", "a b")]
#[case::no_discovery_prefix("HA_DISCOVERY_PREFIX", "")]
#[case::discovery_prefix_with_spaces("HA_DISCOVERY_PREFIX", " prefix ")]
#[case::home_assistant("HA_URL", "homeassistant.local")]
#[case::mail_server("SMTP_HOST", "smtp://mail")]
#[case::mail_port("SMTP_PORT", "65536")]
#[case::no_mail_port("SMTP_PORT", "")]
#[case::mail_security("SMTP_SECURITY", "ssl")]
#[case::mail_security_in_capitals("SMTP_SECURITY", "TLS")]
#[case::sender("SMTP_FROM", "nobody")]
#[case::public_address("PUBLIC_URL", "http://rollcall.example.com")]
fn a_wrong_setting_stops_the_program(#[case] name: &str, #[case] value: &str) {
    let mut program = Program::start_with(&ANY_PORT, &[(name, value)]);

    assert_eq!(program.wait_for_exit().code(), Some(1), "{}", program.log());
    let log = program.log();
    assert!(log.to_uppercase().contains(name), "{log}");
    assert!(value.trim().is_empty() || !log.contains(value), "{log}");
}

/// What is unusual, but taken: spaces, other forms of numbers, and empty settings that turn
/// something off.
#[rstest]
#[case::spaces_and_numbers(&[
    ("TRUSTED_NETWORKS", " 10.1.0.0/16 , 192.168.1.7 "),
    ("SESSION_DAYS", " 30 "),
    ("SMTP_PORT", "465.0"),
    ("SIMILARITY_CUTOFF", " 2.5 "),
    ("TZ", " America/New_York "),
    ("CURRENCY", " gbp "),
    ("STORE_ADDRESS", " https://eu.store.bambulab.com/ "),
    ("BAMBU_KDF_SALT", " 00ff "),
    ("SMTP_HOST", " smtp.example.com "),
    ("SMTP_FROM", " RollCall <rollcall@example.com> "),
    ("PUBLIC_URL", " https://rollcall.example.com/ "),
])]
#[case::empty(&[
    ("TZ", ""),
    ("TRUSTED_NETWORKS", ""),
    ("FORWARDED_ALLOW_IPS", ""),
    ("BAMBU_KDF_SALT", ""),
    ("MQTT_URL", ""),
    ("HA_URL", " "),
    ("SMTP_HOST", ""),
    ("SMTP_FROM", ""),
    ("PUBLIC_URL", ""),
    ("SETTINGS_KEY", ""),
    ("FIREBASE_SERVICE_ACCOUNT", ""),
])]
/// These are only checked when they are saved in the app.
#[case::not_checked_here(&[
    ("CF_ACCESS_CLIENT_ID", "an id"),
    ("CF_ACCESS_CLIENT_SECRET", "a secret"),
    ("FIREBASE_PROJECT_ID", "A Project"),
    ("FIREBASE_APP_ID", "an app"),
    ("FIREBASE_API_KEY", "a key"),
    ("FIREBASE_SENDER_ID", "a sender"),
    ("FIREBASE_SERVICE_ACCOUNT", "not a key file"),
])]
fn an_unusual_setting_is_taken(#[case] settings: &[(&str, &str)]) {
    let program = Program::start_with(&ANY_PORT, settings);

    program.wait_until_ready();
}
