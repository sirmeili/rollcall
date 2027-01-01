//! User accounts: signing in, a user's own account, first-start setup, and managing users and
//! machine tokens.

mod email;
pub mod machine_tokens;
pub mod me;
pub mod notifications;
pub mod rules;
pub mod setup;
pub mod sign_in;
mod throttle;
pub mod users;

pub use email::is_address;
pub use setup::Setup;
pub use throttle::Throttle;
