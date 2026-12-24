//! Asking the person at the Mac to confirm who they are: Touch ID, Apple Watch or the login
//! password (task 0557).

use std::sync::mpsc;

use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_foundation::{NSError, NSString};
use objc2_local_authentication::{LAContext, LAPolicy};

const POLICY: LAPolicy = LAPolicy::DeviceOwnerAuthentication;

/// Whether this Mac can ask, which needs a login password or Touch ID.
#[must_use]
pub fn can_confirm_presence() -> bool {
    // SAFETY: a fresh context used only on this thread.
    unsafe { LAContext::new().canEvaluatePolicy_error(POLICY) }.is_ok()
}

/// Shows the system's prompt ("<app> is trying to <reason>") and blocks until it is answered.
/// `false` when the person cancelled or failed it. Never call on the main thread.
#[must_use]
pub fn confirm_presence(reason: &str) -> bool {
    let (sender, receiver) = mpsc::channel();
    let reply = RcBlock::new(move |success: Bool, _error: *mut NSError| {
        // The receiver waits for exactly one answer.
        let _ = sender.send(success.as_bool());
    });
    // SAFETY: a fresh context that lives until the reply, which the framework calls once on a
    // queue of its own; the block captures only a channel sender.
    unsafe {
        let context = LAContext::new();
        context.evaluatePolicy_localizedReason_reply(POLICY, &NSString::from_str(reason), &reply);
        receiver.recv().unwrap_or(false)
    }
}
