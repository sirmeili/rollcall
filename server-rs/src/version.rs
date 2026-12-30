//! Which release this server is (ADR-0025).

const SHORT_COMMIT: usize = 7;

/// The release version, such as `1.4.0` or `1.4.0-rc.1`; `dev (<short commit>)` for a build with
/// only a commit; `dev` for one with neither. The image is built with both (docs/configuration.md,
/// Build arguments).
pub fn version(version: &str, commit: &str) -> String {
    let (version, commit) = (version.trim(), commit.trim());
    if !version.is_empty() {
        return version.to_owned();
    }
    if commit.is_empty() {
        return "dev".to_owned();
    }
    let short: String = commit.chars().take(SHORT_COMMIT).collect();
    format!("dev ({short})")
}
