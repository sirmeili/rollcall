//! What a caller may do with print requests (ADR-0017, ADR-0023).
//!
//! Editors and Admins see every request. Anyone else sees their own, also when they are no
//! Requester any more. A request that a caller may not see is not found, so they don't learn
//! that it is there.
//!
//! A machine token moves requests and changes holds as its role may (ADR-0028). ADMIN_TOKEN moves
//! requests as an Admin. What else belongs to printing is only for people who signed in, because
//! the history names them.

use super::pipeline::Movers;
use super::request::PrintRequest;
use super::status::Status;
use crate::callers::Caller;

pub fn sees_every_request(caller: &Caller) -> bool {
    caller.is_editor()
}

pub fn may_see(caller: &Caller, requester: i64) -> bool {
    sees_every_request(caller) || caller.user_id() == Some(requester)
}

/// They run the printing: a signed-in Editor or Admin.
pub fn runs_printing(caller: &Caller) -> bool {
    matches!(caller, Caller::User(_)) && caller.is_editor()
}

/// The same, or a machine token of such a role.
pub fn acts_for_staff(caller: &Caller) -> bool {
    !matches!(caller, Caller::AdminToken) && caller.is_editor()
}

/// As whom the caller moves this request.
pub fn movers(caller: &Caller, request: &PrintRequest) -> Movers {
    Movers {
        admin: caller.is_admin(),
        staff: acts_for_staff(caller),
        requester: caller.user_id() == Some(request.requester_id),
    }
}

/// Whether the caller changes the request's holds as it is now. While it is Approved, they are
/// part of what the Admin decides.
pub fn may_change_holds(caller: &Caller, status: Status) -> bool {
    let for_editors = matches!(status, Status::WaitingOnFilament | Status::Queued);
    acts_for_staff(caller) && (for_editors || (caller.is_admin() && status == Status::Approved))
}

/// Whether the caller has collections: a Requester, Editor or Admin who signed in. No token has
/// any.
pub fn collects(caller: &Caller) -> bool {
    match caller {
        Caller::User(user) => user.requester || caller.is_editor(),
        _ => false,
    }
}

/// Whether the caller puts this request in a collection (ADR-0031). No token does.
pub fn may_collect(caller: &Caller, request: &PrintRequest) -> bool {
    let Caller::User(user) = caller else {
        return false;
    };
    runs_printing(caller) || (user.requester && user.id == request.requester_id)
}

/// Whether the caller sees all of a collection of this owner.
pub fn may_see_collection(caller: &Caller, owner: Option<i64>) -> bool {
    runs_printing(caller) || (owner.is_some() && caller.user_id() == owner)
}
