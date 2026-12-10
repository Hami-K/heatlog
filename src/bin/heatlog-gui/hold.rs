//! A reading that drops out for a second or two keeps its place on screen,
//! greyed, instead of its card vanishing and the layout reflowing around
//! the gap. Only a reading gone for longer than [`HOLD`] loses its card.
//! Display only: recordings keep exactly what the sensors returned.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use heatlog::session::Sample;

pub const HOLD: Duration = Duration::from_secs(15);

/// When each reading last really arrived.
#[derive(Default)]
pub struct Seen(HashMap<&'static str, Instant>);

/// Fills readings missing from `now` with their value in `before`, when
/// they arrived within [`HOLD`]. Returns the names of the ones filled in,
/// which the screen shows greyed.
pub fn hold(
    now: &mut Sample,
    before: Option<&Sample>,
    seen: &mut Seen,
    at: Instant,
) -> HashSet<&'static str> {
    let mut stale = HashSet::new();
    let mut keep = |name: &'static str, field: &mut dyn FnMut(bool) -> bool| {
        // `field(false)` says whether the reading is there; `field(true)`
        // copies it in from `before` and says whether there was one.
        if field(false) {
            seen.0.insert(name, at);
        } else if seen.0.get(name).is_some_and(|t| at - *t < HOLD) && field(true) {
            stale.insert(name);
        }
    };
    keep("cpu_temp", &mut |copy| {
        if copy {
            now.cpu_temp_c = before.and_then(|b| b.cpu_temp_c);
        }
        now.cpu_temp_c.is_some()
    });
    keep("gpu", &mut |copy| {
        if copy {
            now.gpu = before.and_then(|b| b.gpu.clone());
        }
        now.gpu.is_some()
    });
    keep("gpu.temp", &mut |copy| {
        if copy {
            if let Some(g) = now.gpu.as_mut() {
                g.temp_c = before.and_then(|b| b.gpu.as_ref()).and_then(|g| g.temp_c);
            }
        }
        now.gpu.as_ref().is_some_and(|g| g.temp_c.is_some())
    });
    keep("gpu2", &mut |copy| {
        if copy {
            now.gpu2 = before.and_then(|b| b.gpu2.clone());
        }
        now.gpu2.is_some()
    });
    keep("fans", &mut |copy| {
        if copy {
            now.fans = before.map(|b| b.fans.clone()).unwrap_or_default();
        }
        !now.fans.is_empty()
    });
    keep("power", &mut |copy| {
        if copy {
            now.power = before.and_then(|b| b.power.clone());
        }
        now.power.is_some()
    });
    stale
}

#[cfg(test)]
mod tests {
    use super::*;
    use heatlog::sensors::cpu::CpuSample;
    use heatlog::session::GpuSample;

    fn sample(temp: Option<f32>, gpu: bool) -> Sample {
        Sample {
            t_ms: 0,
            cpu: CpuSample {
                usage_pct: 10.0,
                per_core_mhz: vec![4000],
                per_core_usage: vec![10.0],
            },
            gpu: gpu.then(|| GpuSample {
                util_pct: 40,
                temp_c: Some(60),
                ..Default::default()
            }),
            cpu_temp_c: temp,
            ram_used_mib: 1,
            gpu2: None,
            fans: Vec::new(),
            top_procs: Vec::new(),
            power: None,
            fps: None,
            front: None,
        }
    }

    #[test]
    fn a_reading_that_drops_out_briefly_keeps_its_place_then_goes() {
        let t0 = Instant::now();
        let mut seen = Seen::default();
        let mut first = sample(Some(61.0), true);
        assert!(hold(&mut first, None, &mut seen, t0).is_empty());

        // One second without the CPU temperature or the GPU: both held.
        let mut gap = sample(None, false);
        let stale = hold(
            &mut gap,
            Some(&first),
            &mut seen,
            t0 + Duration::from_secs(1),
        );
        assert_eq!(gap.cpu_temp_c, Some(61.0));
        assert_eq!(gap.gpu.as_ref().map(|g| g.util_pct), Some(40));
        assert!(stale.contains("cpu_temp") && stale.contains("gpu"));

        // Still gone after the hold: the card goes.
        let mut gone = sample(None, false);
        let late = t0 + HOLD + Duration::from_secs(1);
        assert!(hold(&mut gone, Some(&gap), &mut seen, late).is_empty());
        assert_eq!(gone.cpu_temp_c, None);
        assert!(gone.gpu.is_none());

        // A reading that never arrived is never invented.
        let mut never = Seen::default();
        let mut s = sample(None, false);
        assert!(hold(&mut s, Some(&first), &mut never, t0).is_empty());
        assert_eq!(s.cpu_temp_c, None);
    }
}
