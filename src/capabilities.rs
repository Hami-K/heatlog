//! What this heatlog can use, worked out in one place: whether it runs as
//! administrator, whether the driver-safety check cleared PawnIO, and
//! whether PresentMon is downloaded. Worked out once at start-up and passed
//! to whatever needs it; worked out again only when one of them can have
//! changed (the safety check finishing, PresentMon arriving, settings
//! saved). Elevation never changes within one run: restarting as
//! administrator starts a new process.

use crate::config::Config;
use crate::driver_safety::{self, Status};
use crate::sensors::presentmon;

#[derive(Debug, Clone, Default)]
pub struct Capabilities {
    pub elevated: bool,
    /// The driver-safety verdict on the installed PawnIO.
    pub pawnio: Status,
    /// PresentMon is on disk and passed its checksum.
    pub presentmon_downloaded: bool,
}

impl Capabilities {
    pub fn detect(cfg: &Config) -> Self {
        Self {
            elevated: crate::elevate::is_elevated(),
            pawnio: driver_safety::status(cfg),
            presentmon_downloaded: presentmon::is_downloaded(),
        }
    }

    /// PawnIO can be opened: the safety check cleared it and this run is
    /// administrator, which its device requires. Without the second half a
    /// heatlog that is not elevated kept trying to switch to PawnIO.
    pub fn pawnio_usable(&self) -> bool {
        self.elevated && self.pawnio.usable
    }

    /// PresentMon can run: it needs administrator and its download.
    pub fn presentmon_usable(&self) -> bool {
        self.elevated && self.presentmon_downloaded
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pawnio_and_presentmon_need_administrator_as_well_as_their_own_check() {
        let cleared = Status {
            usable: true,
            ..Status::default()
        };
        let caps = |elevated, pawnio: &Status, presentmon_downloaded| Capabilities {
            elevated,
            pawnio: pawnio.clone(),
            presentmon_downloaded,
        };
        assert!(caps(true, &cleared, true).pawnio_usable());
        assert!(caps(true, &cleared, true).presentmon_usable());
        assert!(!caps(false, &cleared, true).pawnio_usable());
        assert!(!caps(false, &cleared, true).presentmon_usable());
        assert!(!caps(true, &Status::default(), false).pawnio_usable());
        assert!(!caps(true, &cleared, false).presentmon_usable());
    }
}
