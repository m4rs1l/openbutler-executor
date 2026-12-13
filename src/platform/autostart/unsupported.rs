//! Platforms without a standard per-user sign-in entry:
//! registration refuses honestly.

use std::path::Path;

use super::Platform;

pub(super) struct Unsupported;

impl Platform for Unsupported {
    fn register(_exe: &Path) -> Result<(), String> {
        Err("start-at-sign-in registration is not supported on this platform".to_owned())
    }

    fn is_registered(_exe: &Path) -> bool {
        false
    }

    fn unregister(_exe: &Path) -> Result<(), String> {
        Err("start-at-sign-in registration is not supported on this platform".to_owned())
    }
}
