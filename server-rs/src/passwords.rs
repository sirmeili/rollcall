//! Hashing passwords with Argon2id. The hash holds its salt and settings, so one that the Python
//! server made, or an earlier release with other settings, still verifies.

use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::{Algorithm, Argon2, Params, Version};
use tokio::sync::Semaphore;
use tokio::task::spawn_blocking;

use crate::answers::Failure;

/// The same settings as the Python server's: 64 MiB of memory, 3 passes and 4 lanes.
const MEMORY_KIB: u32 = 64 * 1024;
const PASSES: u32 = 3;
const LANES: u32 = 4;
/// How a hash with these settings starts, and how long it is with a salt of 16 bytes and a hash
/// of 32.
const TODAYS_START: &str = "$argon2id$v=19$m=65536,t=3,p=4$";
const TODAYS_LENGTH: usize = 97;

/// Verified against when the username doesn't exist, so that takes as long as a wrong password.
/// No password has this hash.
const NOBODYS: &str = "$argon2id$v=19$m=65536,t=3,p=4$AAAAAAAAAAAAAAAAAAAAAA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

/// Each hash takes 64 MiB for about a tenth of a second, so only a few are made at a time. The
/// others wait their turn.
static TURNS: Semaphore = Semaphore::const_new(4);

pub async fn hash_password(password: &str) -> Result<String, Failure> {
    let password = password.to_owned();
    in_turn(move || {
        let params = Params::new(MEMORY_KIB, PASSES, LANES, None).map_err(not_hashed)?;
        let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
        let hash = argon2.hash_password(password.as_bytes());
        Ok(hash.map_err(not_hashed)?.to_string())
    })
    .await?
}

/// Whether this is the password that was hashed. `None` as the hash takes as long, and is never
/// right.
pub async fn is_password(password: &str, hash: Option<&str>) -> Result<bool, Failure> {
    let password = password.to_owned();
    let hash = hash.unwrap_or(NOBODYS).to_owned();
    // An unreadable hash fits no password.
    in_turn(move || {
        let verified = Argon2::default().verify_password(password.as_bytes(), hash.as_str());
        verified.is_ok()
    })
    .await
}

/// Whether the hash was made with other settings, so the password is better hashed again.
pub fn is_outdated(hash: &str) -> bool {
    !hash.starts_with(TODAYS_START) || hash.len() != TODAYS_LENGTH
}

fn not_hashed(error: impl std::fmt::Display) -> Failure {
    Failure::broken("hashing a password", error)
}

/// Run it on a thread of its own, so other requests are answered meanwhile.
async fn in_turn<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Failure> {
    let turn = TURNS.acquire().await.map_err(not_hashed)?;
    // The thread keeps the turn, because it goes on also when the client leaves.
    let work = move || {
        let _turn = turn;
        work()
    };
    spawn_blocking(work).await.map_err(not_hashed)
}
