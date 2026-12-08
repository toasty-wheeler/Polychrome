//! Devices that keep their lighting in their own memory (EEPROM or flash).
//!
//! Every lighting change on these is a write to that memory: slow, and each
//! one wears it a little. Games and animated effects can't stream to them, so
//! live colours go through a [`WriteBudget`]: a colour is written once it has
//! held for a moment (or the device has shown an old one for a while), only
//! when it differs visibly from what the device shows, and within a budget
//! that keeps a long game session to a few hundred writes at most.
//!
//! Effects the device runs itself (static, breathing, colour cycle...) are
//! written once when the user picks them and are not limited here.

use chroma_types::Rgb;
use std::time::{Duration, Instant};

/// Minimum time between writes, for the engine.
pub const MIN_INTERVAL: Duration = Duration::from_millis(1500);
/// A live colour must hold this long before it is written...
const SETTLE: Duration = Duration::from_secs(2);
/// ...unless the device has shown an old colour this long (animations never hold still).
const STALE: Duration = Duration::from_secs(15);
/// Writes allowed in a burst, then one more per `REFILL` (at most 360 an hour).
const BURST: f32 = 6.0;
const REFILL: Duration = Duration::from_secs(10);
/// A change smaller than this (|dR| + |dG| + |dB| on every LED) isn't worth a write.
const MIN_CHANGE: u32 = 48;

/// The note shown on such devices.
pub const NOTE: &str = "This device saves its lighting in its own memory, so live colours (games, animated effects) are written only when they settle, at most a few times a minute. Its built-in effects and Static run on the device itself.";

pub struct WriteBudget {
    tokens: f32,
    refilled: Instant,
    /// What the device shows (quantised), if it shows live colours.
    sent: Option<Vec<Rgb>>,
    sent_at: Option<Instant>,
    /// The colour waiting to settle, and since when.
    candidate: Option<(Vec<Rgb>, Instant)>,
    held: bool,
}

impl Default for WriteBudget {
    fn default() -> Self {
        Self::new(Instant::now())
    }
}

fn quantise(c: Rgb) -> Rgb {
    let q = |v: u8| (v / 16) * 17;
    Rgb::new(q(c.r), q(c.g), q(c.b))
}

fn differs(a: &[Rgb], b: &[Rgb]) -> bool {
    a.len() != b.len()
        || a.iter().zip(b).any(|(x, y)| {
            x.r.abs_diff(y.r) as u32 + x.g.abs_diff(y.g) as u32 + x.b.abs_diff(y.b) as u32 >= MIN_CHANGE
        })
}

impl WriteBudget {
    pub fn new(now: Instant) -> Self {
        WriteBudget { tokens: BURST, refilled: now, sent: None, sent_at: None, candidate: None, held: false }
    }

    fn refill(&mut self, now: Instant) {
        let dt = now.saturating_duration_since(self.refilled).as_secs_f32();
        self.tokens = (self.tokens + dt / REFILL.as_secs_f32()).min(BURST);
        self.refilled = now;
    }

    /// The user picked an effect the device runs itself, and it was written.
    pub fn effect_written(&mut self, now: Instant) {
        self.refill(now);
        self.tokens = (self.tokens - 1.0).max(0.0);
        self.sent = None;
        self.sent_at = Some(now);
        self.candidate = None;
        self.held = false;
    }

    /// Live colours: what to write now, if anything.
    pub fn frame(&mut self, colors: &[Rgb], now: Instant) -> Option<Vec<Rgb>> {
        let q: Vec<Rgb> = colors.iter().map(|c| quantise(*c)).collect();
        if self.sent.as_ref().is_some_and(|s| !differs(&q, s)) {
            self.candidate = None;
            self.held = false;
            return None;
        }
        let since = match &self.candidate {
            Some((c, t)) if !differs(&q, c) => *t,
            _ => {
                self.candidate = Some((q.clone(), now));
                now
            }
        };
        let settled = now.saturating_duration_since(since) >= SETTLE;
        let stale = self.sent_at.is_none_or(|t| now.saturating_duration_since(t) >= STALE);
        self.refill(now);
        if !(settled || stale) || self.tokens < 1.0 {
            self.held = true;
            return None;
        }
        self.tokens -= 1.0;
        self.sent = Some(q.clone());
        self.sent_at = Some(now);
        self.candidate = None;
        self.held = false;
        Some(q)
    }

    /// A live colour is waiting: ask again even if the frame doesn't change.
    pub fn pending(&self) -> bool {
        self.held
    }

    /// The device may have lost what it showed (sleep, reconnect).
    pub fn forget(&mut self) {
        self.sent = None;
        self.candidate = None;
    }
}

/// Polychrome's effect speed (0.1..3.0) as 0..1.
pub fn speed01(speed: f32) -> f32 {
    (speed.clamp(0.1, 3.0) - 0.1) / 2.9
}

/// Undo the brightness already applied to a colour, for devices that take
/// the brightness separately.
pub fn unscale(c: Rgb, brightness: f32) -> Rgb {
    if brightness <= 0.01 {
        return c;
    }
    let f = 1.0 / brightness;
    let s = |v: u8| (v as f32 * f).min(255.0) as u8;
    Rgb::new(s(c.r), s(c.g), s(c.b))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Rgb = Rgb::new(255, 0, 0);
    const BLUE: Rgb = Rgb::new(0, 0, 255);

    #[test]
    fn first_colour_goes_out_at_once_then_waits_to_settle() {
        let t0 = Instant::now();
        let mut b = WriteBudget::new(t0);
        assert_eq!(b.frame(&[RED], t0), Some(vec![RED]));
        // The same colour again: nothing to do.
        assert_eq!(b.frame(&[RED], t0 + Duration::from_secs(1)), None);
        assert!(!b.pending());
        // A new colour waits until it has held for SETTLE.
        assert_eq!(b.frame(&[BLUE], t0 + Duration::from_secs(2)), None);
        assert!(b.pending());
        assert_eq!(b.frame(&[BLUE], t0 + Duration::from_secs(4)), Some(vec![BLUE]));
        assert!(!b.pending());
    }

    #[test]
    fn small_changes_are_not_written() {
        let t0 = Instant::now();
        let mut b = WriteBudget::new(t0);
        b.frame(&[Rgb::new(200, 100, 50)], t0);
        assert_eq!(b.frame(&[Rgb::new(210, 110, 40)], t0 + Duration::from_secs(30)), None);
    }

    #[test]
    fn animation_that_never_settles_updates_every_stale_period() {
        let t0 = Instant::now();
        let mut b = WriteBudget::new(t0);
        let mut writes = 0;
        // A colour that changes every 1.5 s for 10 minutes.
        for i in 0..400u64 {
            let c = if i % 2 == 0 { RED } else { BLUE };
            if b.frame(&[c], t0 + Duration::from_millis(1500 * i)).is_some() {
                writes += 1;
            }
        }
        // One write every 15-16.5 s (frames come every 1.5 s), plus the first.
        assert!((35..=42).contains(&writes), "{writes} writes");
    }

    #[test]
    fn budget_caps_settled_changes() {
        let t0 = Instant::now();
        let mut b = WriteBudget::new(t0);
        let mut writes = 0;
        // A new colour that holds for 2.5 s, over and over, for an hour.
        let mut t = t0;
        for i in 0..1440u32 {
            let c = Rgb::new((i * 97 % 256) as u8, (i * 31 % 256) as u8, (i * 57 % 256) as u8);
            for k in 0..2 {
                if b.frame(&[c], t + Duration::from_millis(2100 * k)).is_some() {
                    writes += 1;
                }
            }
            t += Duration::from_millis(2500);
        }
        assert!(writes <= 6 + 360 + 1, "{writes} writes");
    }

    #[test]
    fn effect_write_makes_the_next_live_colour_count() {
        let t0 = Instant::now();
        let mut b = WriteBudget::new(t0);
        b.frame(&[RED], t0);
        b.effect_written(t0 + Duration::from_secs(1));
        // Red again after an effect: the device no longer shows it.
        assert_eq!(b.frame(&[RED], t0 + Duration::from_secs(20)), Some(vec![RED]));
    }

    #[test]
    fn speed_and_unscale() {
        assert_eq!(speed01(0.1), 0.0);
        assert_eq!(speed01(3.0), 1.0);
        assert_eq!(unscale(Rgb::new(100, 50, 0), 0.5), Rgb::new(200, 100, 0));
    }
}
