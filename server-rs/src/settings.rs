//! The settings (docs/configuration.md): read from the environment, then from a `.env` file in the
//! folder the program runs in.
//!
//! A mistake stops the program; it never falls back to a default. The message names the setting
//! and never repeats its value, which may be a secret.

use std::path::{Path, PathBuf};

use percent_encoding::percent_decode_str;

use crate::app_settings::Starting;
use crate::fields::yes_or_no;
use crate::hash::{Hash, hash};
use crate::networks::Network;
use crate::numbers::whole_number;
use crate::printer::connection::{Printer, printers_in};
use crate::sealed::KeySetting;
use crate::spaces::without_spaces;
use crate::variables::Variables;
use crate::version::version;

pub const DATABASE_URL: &str = "sqlite:///./data/rollcall.db";
/// The private address ranges.
const TRUSTED_NETWORKS: &str =
    "10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,127.0.0.0/8,::1/128,fc00::/7,fe80::/10";
const SESSION_DAYS: &str = "30";
const COOKIE_SECURE: &str = "true";
const CURRENCY: &str = "USD";
/// The proxies that are believed when FORWARDED_ALLOW_IPS isn't in the environment.
const LOCAL_PROXIES: &str = "127.0.0.1,::1";
/// `web/build` in the source checkout that the program was compiled in. The image sets its own.
const WEB_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/build");
/// Google's push service (FCM), up to the path, and its OAuth token endpoint.
const FCM_URL: &str = "https://fcm.googleapis.com";
const OAUTH_URL: &str = "https://oauth2.googleapis.com/token";
/// The Open Filament Database's export, and BambuStudio's list of color codes.
const OFDB_URL: &str = "https://api.openfilamentdatabase.org/json/all.json.gz";
const BAMBUSTUDIO_URL: &str = "https://raw.githubusercontent.com/bambulab/BambuStudio/master/\
     resources/profiles/BBL/filament/filaments_color_codes.json";

#[derive(Clone, Debug)]
pub struct Settings {
    /// The SQLite database's file.
    pub database: PathBuf,
    /// The hash of ADMIN_TOKEN, which acts as an Admin. None: no such token is accepted.
    pub admin_token: Option<Hash>,
    /// The LAN: bearer tokens are accepted only from here.
    pub trusted_networks: Vec<Network>,
    pub proxies: Proxies,
    /// How long a sign-in lasts, unless a number of days is saved in the app.
    pub session_days: i64,
    pub cookie_secure: bool,
    /// The key for the secrets saved in the app. None: it is in a file (sealed.rs).
    pub settings_key: Option<KeySetting>,
    /// These count unless they are saved in the app. None: not set.
    pub time_zone: Option<String>,
    pub currency: String,
    pub smtp_host: Option<String>,
    /// Every setting that can be saved in the app, the four around this one included.
    pub starting: Starting,
    /// Whether BAMBU_KDF_SALT is set.
    pub has_tag_key_constant: bool,
    /// Where the nightly backups go. None: none are taken.
    pub backup_dir: Option<PathBuf>,
    /// The folder with the built web app.
    pub web_dir: PathBuf,
    /// Where FCM messages go, and where their access tokens come from. TEST_FCM_URL and
    /// TEST_OAUTH_URL replace them with a fake. Those two are for tests only, and so left out of
    /// docs/configuration.md.
    pub fcm_url: String,
    pub oauth_url: String,
    /// Where the catalog's two files are. TEST_OFDB_URL and TEST_BAMBUSTUDIO_URL are for tests in
    /// the same way.
    pub ofdb_url: String,
    pub bambustudio_url: String,
    /// The release this server is.
    pub version: String,
    /// The printers in PRINTERS, which are added to the app once each (`printer/seed.rs`).
    pub printers: Seeds,
}

/// The printers in PRINTERS. They have no `Debug`, so their access codes can't be logged.
#[derive(Clone, Default)]
pub struct Seeds(pub Vec<Printer>);

impl std::fmt::Debug for Seeds {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} printers", self.0.len())
    }
}

/// Whose `X-Forwarded-For` is believed, which is decided twice (client.rs).
#[derive(Clone, Debug)]
pub struct Proxies {
    /// uvicorn's rule: FORWARDED_ALLOW_IPS from the environment only, without the networks that
    /// have a part of an address after the slash, or this machine if it isn't set.
    pub uvicorn: Vec<Network>,
    /// RollCall's rule: FORWARDED_ALLOW_IPS, or none if it isn't set.
    pub rollcall: Vec<Network>,
}

impl Settings {
    pub fn read(variables: &Variables) -> Result<Self, String> {
        let proxies = Proxies {
            uvicorn: uvicorns_proxies(variables.in_environment("FORWARDED_ALLOW_IPS")),
            rollcall: networks(variables, "FORWARDED_ALLOW_IPS", "")?,
        };
        Ok(Self {
            database: database_file(&variables.get_or("DATABASE_URL", DATABASE_URL))?,
            admin_token: variables
                .get("ADMIN_TOKEN")
                .filter(|token| !token.is_empty())
                .map(|token| hash(&token)),
            trusted_networks: networks(variables, "TRUSTED_NETWORKS", TRUSTED_NETWORKS)?,
            proxies,
            session_days: session_days(&variables.get_or("SESSION_DAYS", SESSION_DAYS))?,
            cookie_secure: yes_or_no(&variables.get_or("COOKIE_SECURE", COOKIE_SECURE))
                .ok_or("COOKIE_SECURE must be true or false")?,
            settings_key: given(variables, "SETTINGS_KEY").map(KeySetting),
            // Empty, it is set too: to UTC.
            time_zone: variables
                .get("TZ")
                .map(|_| given(variables, "TZ").unwrap_or("UTC".to_owned())),
            currency: variables.get_or("CURRENCY", CURRENCY).trim().to_uppercase(),
            smtp_host: given(variables, "SMTP_HOST"),
            starting: Starting::read(variables)?,
            has_tag_key_constant: given(variables, "BAMBU_KDF_SALT").is_some(),
            // Empty, it is this folder.
            backup_dir: variables
                .get("BACKUP_DIR")
                .map(|folder| Path::new(".").join(folder)),
            web_dir: PathBuf::from(variables.get_or("WEB_DIR", WEB_DIR)),
            fcm_url: unless_empty(variables, "TEST_FCM_URL", FCM_URL),
            oauth_url: unless_empty(variables, "TEST_OAUTH_URL", OAUTH_URL),
            ofdb_url: unless_empty(variables, "TEST_OFDB_URL", OFDB_URL),
            bambustudio_url: unless_empty(variables, "TEST_BAMBUSTUDIO_URL", BAMBUSTUDIO_URL),
            version: version(
                &variables
                    .in_environment("ROLLCALL_VERSION")
                    .unwrap_or_default(),
                &variables
                    .in_environment("ROLLCALL_COMMIT")
                    .unwrap_or_default(),
            ),
            printers: Seeds(printers_in(&variables.get_or("PRINTERS", "[]"))?),
        })
    }
}

/// The value without the spaces around it, unless nothing is left.
fn given(variables: &Variables, name: &str) -> Option<String> {
    let value = without_spaces(&variables.get(name)?).to_owned();
    (!value.is_empty()).then_some(value)
}

fn unless_empty(variables: &Variables, name: &str, default: &str) -> String {
    let set = variables.get(name).filter(|value| !value.is_empty());
    set.unwrap_or(default.to_owned())
}

fn networks(variables: &Variables, name: &str, default: &str) -> Result<Vec<Network>, String> {
    variables
        .get_or(name, default)
        .split(',')
        .map(str::trim)
        .filter(|network| !network.is_empty())
        .map(|network| {
            Network::parse(network).ok_or(format!(
                "{name}: use networks such as 192.168.1.0/24, with commas between them"
            ))
        })
        .collect()
}

fn uvicorns_proxies(setting: Option<String>) -> Vec<Network> {
    setting
        .unwrap_or(LOCAL_PROXIES.to_owned())
        .split(',')
        .filter_map(|network| Network::parse_exact(network.trim()))
        .collect()
}

/// The file in a URL such as `sqlite:////data/rollcall.db`: what follows the third slash.
pub fn database_file(url: &str) -> Result<PathBuf, String> {
    let file = url
        .strip_prefix("sqlite:///")
        .or(url.strip_prefix("sqlite+pysqlite:///"))
        .map(|rest| rest.split('?').next().unwrap_or(rest))
        .map(|file| percent_decode_str(file).decode_utf8_lossy().into_owned())
        .unwrap_or_default();
    // Each connection would have its own database in memory.
    if file.is_empty() || file == ":memory:" || file.starts_with("file:") {
        return Err(
            "DATABASE_URL must be a SQLite file, such as sqlite:////data/rollcall.db".into(),
        );
    }
    Ok(PathBuf::from(file))
}

fn session_days(text: &str) -> Result<i64, String> {
    whole_number(text)
        .filter(|days| (1..=365).contains(days))
        .ok_or("SESSION_DAYS must be a whole number from 1 to 365".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(environment: &[(&str, &str)]) -> Result<Settings, String> {
        Settings::read(&Variables::new(environment, ""))
    }

    #[test]
    fn nothing_has_to_be_set() {
        let settings = read(&[]).unwrap();

        assert_eq!(settings.database, PathBuf::from("./data/rollcall.db"));
        assert_eq!(settings.admin_token, None);
        assert_eq!(settings.trusted_networks.len(), 7);
        assert_eq!(settings.proxies.uvicorn.len(), 2);
        assert!(settings.proxies.rollcall.is_empty());
        assert_eq!(settings.session_days, 30);
        assert!(settings.cookie_secure);
        assert_eq!(settings.time_zone, None);
        assert_eq!(settings.fcm_url, "https://fcm.googleapis.com");
        assert_eq!(settings.oauth_url, "https://oauth2.googleapis.com/token");
        assert_eq!(
            settings.ofdb_url,
            "https://api.openfilamentdatabase.org/json/all.json.gz"
        );
        assert_eq!(settings.bambustudio_url, BAMBUSTUDIO_URL);
        assert_eq!(settings.version, "dev");
    }

    #[test]
    fn the_web_app_is_the_checkout_s_unless_set() {
        let checkout = read(&[]).unwrap().web_dir;
        assert!(checkout.ends_with("web/build"), "{checkout:?}");
        let web = checkout.parent().unwrap();
        assert!(web.join("package.json").is_file(), "{checkout:?}");

        let set = read(&[("WEB_DIR", "/app/web")]).unwrap();
        assert_eq!(set.web_dir, PathBuf::from("/app/web"));
    }

    #[test]
    fn a_test_can_replace_googles_addresses() {
        let settings = read(&[
            ("TEST_FCM_URL", "http://127.0.0.1:9"),
            ("TEST_OAUTH_URL", "http://127.0.0.1:9/token"),
        ])
        .unwrap();
        assert_eq!(settings.fcm_url, "http://127.0.0.1:9");
        assert_eq!(settings.oauth_url, "http://127.0.0.1:9/token");

        let empty = read(&[("TEST_FCM_URL", ""), ("TEST_OAUTH_URL", "")]).unwrap();
        assert_eq!(empty.fcm_url, FCM_URL);
        assert_eq!(empty.oauth_url, OAUTH_URL);
    }

    #[test]
    fn the_database_is_a_file() {
        for (url, file) in [
            ("sqlite:////data/rollcall.db", "/data/rollcall.db"),
            ("sqlite+pysqlite:///a%20b.db?timeout=5", "a b.db"),
        ] {
            let settings = read(&[("DATABASE_URL", url)]).unwrap();
            assert_eq!(settings.database, PathBuf::from(file));
        }
        for url in ["", "sqlite://", "sqlite:///:memory:", "postgresql://a/b"] {
            let mistake = read(&[("DATABASE_URL", url)]).unwrap_err();
            assert!(mistake.contains("must be a SQLite file"), "{url}");
        }
    }

    #[test]
    fn a_mistake_is_refused() {
        for (name, value) in [
            ("TRUSTED_NETWORKS", "10.0.0.0/8, home"),
            ("FORWARDED_ALLOW_IPS", "*"),
            ("SESSION_DAYS", "0"),
            ("SESSION_DAYS", "366"),
            ("SESSION_DAYS", ""),
            ("COOKIE_SECURE", "maybe"),
            ("COOKIE_SECURE", ""),
        ] {
            let mistake = read(&[(name, value)]).unwrap_err();
            assert!(mistake.contains(name), "{name}={value}: {mistake}");
        }
    }

    #[test]
    fn printers_come_from_a_json_list() {
        let printers = r#"[{"name": "P1S", "host": "192.168.1.40", "serial": "01P00A1",
                             "access_code": "12345678"},
                            {"name": "Via proxy", "host": "proxy.lan", "port": 18883,
                             "serial": "garage", "access_code": "abc"}]"#;

        let settings = read(&[("PRINTERS", printers)]).unwrap();

        let found: Vec<_> = (settings.printers.0.iter())
            .map(|p| (p.name.as_str(), p.host.as_str(), p.port, p.serial.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("P1S", "192.168.1.40", 8883, "01P00A1"),
                ("Via proxy", "proxy.lan", 18883, "garage")
            ]
        );
        assert_eq!(settings.printers.0[0].access_code, "12345678");
        assert!(!format!("{settings:?}").contains("12345678"));
        assert!(read(&[]).unwrap().printers.0.is_empty());
    }

    #[test]
    fn printers_that_cant_be_used_are_refused() {
        for printers in [
            r#"[{"name": "P1S", "host": "h", "serial": "bad serial!", "access_code": "x"}]"#,
            r#"[{"name": "P1S", "host": "h", "serial": "s", "access_code": ""}]"#,
            r#"[{"name": "P1S", "host": "h", "port": 70000, "serial": "s", "access_code": "x"}]"#,
            r#"[{"name": "P1S", "host": "h", "serial": "s", "access_code": "x", "extra": 1}]"#,
            r#"[{"name": "A", "host": "h", "serial": "s", "access_code": "x"},
                {"name": "B", "host": "h", "serial": "s", "access_code": "y"}]"#,
            "not json",
        ] {
            let mistake = read(&[("PRINTERS", printers)]).unwrap_err();
            assert!(mistake.contains("PRINTERS"), "{printers}: {mistake}");
        }
        let secret = r#"[{"name": "P1S", "host": "h", "serial": "bad serial!",
                          "access_code": "secret-access-code"}]"#;
        let mistake = read(&[("PRINTERS", secret)]).unwrap_err();
        assert!(!mistake.contains("secret-access-code"), "{mistake}");
    }
}
