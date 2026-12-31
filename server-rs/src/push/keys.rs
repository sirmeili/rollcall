//! The server's VAPID keys (RFC 8292), which sign what it sends through Web Push.
//!
//! They are made once and never changed: each phone registers with the public key, and a push
//! service takes only what is signed with that one. The private key is stored sealed. In a
//! database that was restored without its settings key it can't be opened. Then new keys are
//! made, and the phones that registered with the old one are forgotten, until they register
//! again.

use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use openssl::bn::{BigNum, BigNumContext};
use openssl::ec::{EcGroup, EcKey, EcPoint, PointConversionForm};
use openssl::error::ErrorStack;
use openssl::nid::Nid;
use openssl::pkey::Private;

use crate::answers::Failure;
use crate::database::Database;
use crate::sealed::SettingsKey;
use crate::settings::Settings;
use crate::times::Time;

/// What the private key is sealed as.
const PURPOSE: &str = "vapid_private_key";
/// The size of the private key, a number.
const PRIVATE_SIZE: i32 = 32;

/// It has no `Debug`, so the private key can't be logged by mistake.
pub struct VapidKeys {
    pub(super) private: EcKey<Private>,
    /// A point of the curve, uncompressed, in base64: what phones register with.
    pub public: String,
}

impl VapidKeys {
    /// The stored keys, or new ones. Do it before the Python server starts, which would make
    /// some too.
    pub async fn read_or_make(
        database: &Database,
        settings: &Settings,
        now: Time,
    ) -> Result<Self, Failure> {
        let settings_key = SettingsKey::of(settings)?;
        let mut database = database.write().await?;
        let stored = sqlx::query!("SELECT private_key, public_key FROM vapid_key WHERE id = 1")
            .fetch_optional(&mut *database)
            .await?;
        if let Some(stored) = &stored
            && let Some(private) = settings_key.open(PURPOSE, &stored.private_key)
        {
            return Ok(Self {
                private: private_key(&private)?,
                public: stored.public_key.clone(),
            });
        }

        let private = new_key().map_err(broken)?;
        let public = BASE64_URL_SAFE_NO_PAD.encode(public_bytes(&private).map_err(broken)?);
        let number = private.private_key().to_vec_padded(PRIVATE_SIZE);
        let number = BASE64_URL_SAFE_NO_PAD.encode(number.map_err(broken)?);
        let sealed = settings_key.seal(PURPOSE, &number)?;
        let now = now.stored();
        sqlx::query!(
            "INSERT INTO vapid_key (id, private_key, public_key, created_at) VALUES (1, ?, ?, ?)
             ON CONFLICT (id) DO UPDATE
             SET private_key = excluded.private_key, public_key = excluded.public_key",
            sealed,
            public,
            now
        )
        .execute(&mut *database)
        .await?;
        if stored.is_some() {
            sqlx::query!("DELETE FROM push_endpoint WHERE route = 'web_push'")
                .execute(&mut *database)
                .await?;
        }
        database.commit().await?;
        if stored.is_some() {
            eprintln!(
                "rollcall: the VAPID key can't be opened with this settings key, so a new one \
                 was made; every phone registers for phone notifications again"
            );
        }
        Ok(Self { private, public })
    }
}

fn broken(error: ErrorStack) -> Failure {
    Failure::broken("the VAPID key", error)
}

pub(super) fn curve() -> Result<EcGroup, ErrorStack> {
    EcGroup::from_curve_name(Nid::X9_62_PRIME256V1)
}

pub(super) fn new_key() -> Result<EcKey<Private>, ErrorStack> {
    let curve = curve()?;
    EcKey::generate(&curve)
}

/// A key's public half, as a point of the curve, uncompressed.
pub(super) fn public_bytes(key: &EcKey<Private>) -> Result<Vec<u8>, ErrorStack> {
    let (curve, mut context) = (curve()?, BigNumContext::new()?);
    let form = PointConversionForm::UNCOMPRESSED;
    key.public_key().to_bytes(&curve, form, &mut context)
}

/// The key that was stored as a number in base64.
fn private_key(stored: &str) -> Result<EcKey<Private>, Failure> {
    let number = BASE64_URL_SAFE_NO_PAD.decode(stored);
    let number = number.map_err(|_| Failure::broken("the VAPID key", "it isn't base64"))?;
    let from_number = || {
        let curve = curve()?;
        let number = BigNum::from_slice(&number)?;
        let mut public = EcPoint::new(&curve)?;
        let mut context = BigNumContext::new()?;
        public.mul_generator2(&curve, &number, &mut context)?;
        EcKey::from_private_components(&curve, &number, &public)
    };
    from_number().map_err(broken)
}
