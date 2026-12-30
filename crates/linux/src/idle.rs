//! Pure, bounded idle behavior planner for the existing Monsti sprite.
//!
//! The UI supplies only consecutive eligible *active* time and an optional
//! music-playing Boolean. This module owns no timer, media connection, window,
//! background worker or persisted state. Cancel on any user interaction or
//! ineligible base animation; run a frame timer only during a returned plan.

pub const MIN_IDLE_MS: u64 = 3 * 60 * 1000;
pub const MAX_IDLE_MS: u64 = 7 * 60 * 1000;
/// Existing frontend tick cadence is one second. A larger gap must not turn
/// sleep/resume or a paused event loop into elapsed idle attention.
pub const MAX_ACTIVE_TICK_MS: u64 = 3000;
const MIN_TRAVEL: i32 = 24;
const MAX_TRAVEL: i32 = 48;
const MAX_HOP_HEIGHT: i32 = 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// Valid top-left sprite coordinates relative to one output. Construction
/// succeeds only when the complete sprite fits that output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    max_x: i32,
    max_y: i32,
}
impl Bounds {
    pub fn for_output(width: i32, height: i32, sprite_width: i32, sprite_height: i32) -> Option<Self> {
        if sprite_width <= 0 || sprite_height <= 0 || width < sprite_width || height < sprite_height {
            return None;
        }
        Some(Self { max_x: width - sprite_width, max_y: height - sprite_height })
    }

    pub fn clamp(self, point: Point) -> Point {
        Point { x: point.x.clamp(0, self.max_x), y: point.y.clamp(0, self.max_y) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleKind {
    /// A little bounce in place.
    Hop,
    /// Advance a modest distance and settle there.
    Wander,
    /// A short, return-to-origin sway while media is already playing.
    Dance,
}

/// One finite reaction; a single existing sprite can apply the returned frame
/// position. Read-only fields needed by the adapter are public, while trajectory
/// geometry remains internal and all evaluated positions are clamped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdlePlan {
    pub kind: IdleKind,
    pub origin: Point,
    pub destination: Point,
    pub hops: u8,
    pub duration_ms: u64,
    bounds: Bounds,
    hop_ms: u64,
    height: i32,
    lateral: i32,
    direction: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MotionFrame {
    pub position: Point,
    /// Logical-pixel displacement relative to the original sprite anchor.
    pub offset: Point,
    /// Signed leaf sway cue in [-1000,1000], zero on each landing.
    pub sway_milli: i32,
    pub finished: bool,
}

impl IdlePlan {
    /// Absolute monotonic elapsed milliseconds since this plan started. Calling
    /// twice with the same time returns exactly the same frame; no accumulated
    /// coordinate feedback, floating-point drift, or elapsed-wall-clock catchup.
    pub fn sample(self, elapsed_ms: u64) -> MotionFrame {
        // Defensive zero duration behavior for a modified adapter-side copy.
        if self.duration_ms == 0 || elapsed_ms >= self.duration_ms {
            return self.frame(self.destination, 0, true);
        }
        if elapsed_ms == 0 {
            return self.frame(self.origin, 0, false);
        }
        let t = elapsed_ms as i64;
        let duration = self.duration_ms as i64;
        let hop_ms = self.hop_ms.max(1) as i64;
        let hop = t / hop_ms;
        let phase = t % hop_ms;
        // Integer parabolic arc: start/landing zero, midpoint one. Bounded by
        // 1000 exactly; only 1–3 sub-second hops are ever generated.
        let arc = 4 * phase * (hop_ms - phase) * 1000 / (hop_ms * hop_ms);
        let alternating = if hop % 2 == 0 { self.direction } else { -self.direction };
        let mut x = i64::from(self.origin.x)
            + (i64::from(self.destination.x) - i64::from(self.origin.x)) * t / duration;
        if self.kind == IdleKind::Dance {
            x += i64::from(alternating) * i64::from(self.lateral) * arc / 1000;
        }
        let y = i64::from(self.origin.y) - i64::from(self.height) * arc / 1000;
        self.frame(Point {
            x: x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            y: y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        }, alternating * arc as i32, false)
    }

    fn frame(self, point: Point, sway_milli: i32, finished: bool) -> MotionFrame {
        let position = self.bounds.clamp(point);
        MotionFrame {
            position,
            offset: Point {
                x: position.x.saturating_sub(self.origin.x),
                y: position.y.saturating_sub(self.origin.y),
            },
            sway_milli,
            finished,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleEvent {
    None,
    Started(IdlePlan),
    /// Restore the original anchor immediately and remove the active timer.
    Cancelled(Point),
}

/// Small deterministic PRNG solely for motion variation, never credentials.
struct Random(u64);
impl Random {
    fn new(seed: u64) -> Self { Self(if seed == 0 { 0x9e37_79b9_7f4a_7c15 } else { seed }) }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn between(&mut self, min: u64, max: u64) -> u64 { min + self.next() % (max - min + 1) }
    fn direction(&mut self) -> i32 { if self.next() & 1 == 0 { -1 } else { 1 } }
}

pub struct IdlePlanner {
    random: Random,
    remaining_ms: u64,
    was_eligible: bool,
    active: Option<IdlePlan>,
}

impl IdlePlanner {
    pub fn new(seed: u64) -> Self {
        let mut random = Random::new(seed);
        let remaining_ms = random.between(MIN_IDLE_MS, MAX_IDLE_MS);
        Self { random, remaining_ms, was_eligible: false, active: None }
    }

    pub fn is_active(&self) -> bool { self.active.is_some() }

    /// A UI may ask for a fresh local playback hint just before a due plan.
    pub fn remaining_ms(&self) -> u64 { self.remaining_ms }

    fn reset_wait(&mut self) {
        self.remaining_ms = self.random.between(MIN_IDLE_MS, MAX_IDLE_MS);
    }

    /// Called at the existing low-rate active tick (not from the animation
    /// frame timer). Eligibility means visible, healthy ordinary idle, with no
    /// care reaction, sleep, drag, menu, growth, negative or terminal state.
    /// `music_playing` is only an optional local playback-status hint.
    pub fn poll(&mut self, elapsed_ms: u64, eligible: bool, music_playing: bool, origin: Point, bounds: Bounds) -> IdleEvent {
        if !eligible || elapsed_ms > MAX_ACTIVE_TICK_MS {
            // Re-arm once when becoming ineligible, not on every hidden tick.
            if self.was_eligible || self.active.is_some() {
                if let Some(point) = self.cancel() {
                    return IdleEvent::Cancelled(bounds.clamp(point));
                }
            }
            return IdleEvent::None;
        }
        self.was_eligible = true;
        if let Some(plan) = self.active {
            // A resized output or a music stop must not leave the old motion
            // going off-screen or dancing to silence.
            if plan.bounds != bounds || (plan.kind == IdleKind::Dance && !music_playing) {
                return IdleEvent::Cancelled(bounds.clamp(self.cancel().expect("active plan")));
            }
            return IdleEvent::None;
        }
        self.remaining_ms = self.remaining_ms.saturating_sub(elapsed_ms);
        if self.remaining_ms != 0 {
            return IdleEvent::None;
        }
        let Some(plan) = self.make_plan(music_playing, bounds.clamp(origin), bounds) else {
            // Output too constrained: no animation and a fresh full cooldown.
            self.reset_wait();
            return IdleEvent::None;
        };
        self.active = Some(plan);
        IdleEvent::Started(plan)
    }

    /// Call immediately *before* drag/care/menu/hide/negative transition, even
    /// if no motion is active. Restores the prior anchor and discards elapsed
    /// idle attention so a user interaction never awards an instant reaction.
    pub fn cancel(&mut self) -> Option<Point> {
        let origin = self.active.take().map(|plan| plan.origin);
        self.was_eligible = false;
        self.reset_wait();
        origin
    }

    /// Call once after the final sampled frame. The adapter may persist this
    /// settled anchor (wander moves; hop/dance return to origin).
    pub fn complete(&mut self) -> Option<Point> {
        let destination = self.active.take()?.destination;
        self.reset_wait();
        Some(destination)
    }

    fn make_plan(&mut self, music_playing: bool, origin: Point, bounds: Bounds) -> Option<IdlePlan> {
        let choice = self.random.between(0, 99);
        let preferred = if music_playing && choice < 50 { IdleKind::Dance }
            else if choice % 2 == 0 { IdleKind::Hop }
            else { IdleKind::Wander };
        let direction = self.random.direction();
        let distance = self.random.between(MIN_TRAVEL as u64, MAX_TRAVEL as u64) as i32;
        let travel = travel_target(origin, bounds, distance, direction);
        let can_hop = origin.y >= MIN_TRAVEL;
        let can_sway = origin.x >= MIN_TRAVEL || bounds.max_x - origin.x >= MIN_TRAVEL;
        let kind = match preferred {
            IdleKind::Dance if can_hop || can_sway => IdleKind::Dance,
            IdleKind::Wander if travel.is_some() => IdleKind::Wander,
            IdleKind::Hop if can_hop => IdleKind::Hop,
            _ if can_hop => IdleKind::Hop,
            _ if travel.is_some() => IdleKind::Wander,
            _ => return None,
        };
        let hops = if kind == IdleKind::Dance { self.random.between(2, 3) }
            else { self.random.between(1, 3) } as u8;
        let hop_ms = self.random.between(420, 600);
        let max_height = match kind {
            IdleKind::Hop => MAX_HOP_HEIGHT,
            // With travel <= 48 and height <= 36, all sampled displacement
            // fits inside a 60-logical-pixel radius from the original anchor.
            IdleKind::Wander => 36,
            IdleKind::Dance => 42,
        };
        let height = (self.random.between(MIN_TRAVEL as u64, max_height as u64) as i32).min(origin.y);
        let destination = if kind == IdleKind::Wander { travel.expect("feasible travel") } else { origin };
        let lateral = if kind == IdleKind::Dance { self.random.between(24, 28) as i32 } else { 0 };
        Some(IdlePlan { kind, origin, destination, hops, duration_ms: hop_ms * u64::from(hops),
            bounds, hop_ms, height, lateral, direction })
    }
}

fn travel_target(origin: Point, bounds: Bounds, distance: i32, direction: i32) -> Option<Point> {
    for sign in [direction, -direction] {
        let room = if sign < 0 { origin.x } else { bounds.max_x - origin.x };
        if room >= MIN_TRAVEL {
            return Some(Point { x: origin.x + sign * distance.min(room), y: origin.y });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds() -> Bounds { Bounds::for_output(1920, 1080, 176, 176).unwrap() }
    fn center() -> Point { Point { x: 800, y: 450 } }
    fn next_plan(planner: &mut IdlePlanner, music: bool, origin: Point, b: Bounds) -> (u64, IdlePlan) {
        for elapsed in (1000..=MAX_IDLE_MS + 1000).step_by(1000) {
            if let IdleEvent::Started(plan) = planner.poll(1000, true, music, origin, b) {
                return (elapsed, plan);
            }
        }
        panic!("No plan in expected active idle interval")
    }

    #[test]
    fn rare_and_repeatable() {
        let mut a = IdlePlanner::new(77);
        let mut b = IdlePlanner::new(77);
        let (elapsed, plan) = next_plan(&mut a, false, center(), bounds());
        assert!((MIN_IDLE_MS..=MAX_IDLE_MS + 1000).contains(&elapsed));
        assert_eq!((elapsed, plan), next_plan(&mut b, false, center(), bounds()));
        assert!(a.is_active());
        assert_eq!(a.poll(1000, true, false, center(), bounds()), IdleEvent::None);
        assert_eq!(a.complete(), Some(plan.destination));
        assert!(!a.is_active());
        assert_eq!(a.complete(), None);
        let (again, _) = next_plan(&mut a, false, plan.destination, bounds());
        assert!(again >= MIN_IDLE_MS);
    }

    #[test]
    fn hidden_interaction_and_suspend_discard_elapsed_idle() {
        let mut p = IdlePlanner::new(1);
        for _ in 0..170 { assert_eq!(p.poll(1000, true, false, center(), bounds()), IdleEvent::None); }
        assert_eq!(p.poll(1000, false, false, center(), bounds()), IdleEvent::None);
        let reset = p.remaining_ms;
        for _ in 0..1000 { assert_eq!(p.poll(1000, false, false, center(), bounds()), IdleEvent::None); }
        assert_eq!(p.remaining_ms, reset);
        assert_eq!(p.poll(u64::MAX, true, false, center(), bounds()), IdleEvent::None);
        assert_eq!(p.remaining_ms, reset);
        let (elapsed, _) = next_plan(&mut p, false, center(), bounds());
        assert!(elapsed >= MIN_IDLE_MS);
        assert_eq!(p.cancel(), Some(center()));
        assert!(!p.is_active());
        let (elapsed, _) = next_plan(&mut p, false, center(), bounds());
        assert!(elapsed >= MIN_IDLE_MS);
    }

    #[test]
    fn no_dance_without_music_and_music_stop_cancels() {
        let mut found = None;
        for seed in 0..128 {
            let mut off = IdlePlanner::new(seed);
            let mut on = IdlePlanner::new(seed);
            assert_ne!(next_plan(&mut off, false, center(), bounds()).1.kind, IdleKind::Dance);
            let (_, plan) = next_plan(&mut on, true, center(), bounds());
            if plan.kind == IdleKind::Dance { found = Some((on, plan)); break; }
        }
        let (mut p, plan) = found.expect("Some playing seeds yield dance");
        assert_eq!(plan.destination, plan.origin);
        assert_eq!(p.poll(1000, true, false, center(), bounds()), IdleEvent::Cancelled(plan.origin));
        assert!(!p.is_active());
    }

    #[test]
    fn every_frame_has_bounded_motion_and_lands_exactly() {
        let b = bounds();
        let points = [center(), Point { x: 0, y: 0 }, Point { x: 1744, y: 0 },
            Point { x: 0, y: 904 }, Point { x: 1744, y: 904 }, Point { x: 20, y: 10 }];
        let mut kinds = [false; 3];
        for origin in points {
            for seed in 1..100 {
                let mut planner = IdlePlanner::new(seed);
                let (_, plan) = next_plan(&mut planner, seed % 2 == 0, origin, b);
                kinds[match plan.kind { IdleKind::Hop => 0, IdleKind::Wander => 1, IdleKind::Dance => 2 }] = true;
                assert!((1..=3).contains(&plan.hops));
                assert!(plan.duration_ms <= 1800);
                assert_eq!(plan.sample(0).position, plan.origin);
                for t in (0..=plan.duration_ms).step_by(11) {
                    let frame = plan.sample(t);
                    assert_eq!(b.clamp(frame.position), frame.position);
                    let dx = i64::from(frame.offset.x); let dy = i64::from(frame.offset.y);
                    assert!(dx * dx + dy * dy <= 60 * 60, "{plan:?}, {frame:?}");
                    assert!((-1000..=1000).contains(&frame.sway_milli));
                }
                let finished = plan.sample(plan.duration_ms);
                assert!(finished.finished);
                assert_eq!(finished.position, plan.destination);
                assert_eq!(finished.sway_milli, 0);
                assert_eq!(plan.sample(u64::MAX), finished);
                if plan.kind == IdleKind::Wander {
                    assert!((24..=48).contains(&(plan.destination.x - plan.origin.x).abs()));
                }
            }
        }
        assert_eq!(kinds, [true;3]);
    }

    #[test]
    fn resize_and_ineligibility_cancel_without_offscreen_origin() {
        let mut p = IdlePlanner::new(13);
        let origin = Point { x: 1744, y: 904 };
        next_plan(&mut p, false, origin, bounds());
        let resized = Bounds::for_output(300, 240, 176, 176).unwrap();
        assert_eq!(p.poll(1000, true, false, origin, resized), IdleEvent::Cancelled(resized.clamp(origin)));
        assert!(!p.is_active());
        next_plan(&mut p, false, center(), bounds());
        assert_eq!(p.poll(0, false, false, center(), bounds()), IdleEvent::Cancelled(center()));
    }

    #[test]
    fn impossible_output_skips_without_retry_burst() {
        assert!(Bounds::for_output(100, 100, 176, 176).is_none());
        let tiny = Bounds::for_output(180, 180, 176, 176).unwrap();
        let mut p = IdlePlanner::new(9);
        for _ in 0..1000 { assert_eq!(p.poll(1000, true, true, Point { x: 0, y: 0 }, tiny), IdleEvent::None); }
        assert!(!p.is_active());
        assert!(p.remaining_ms > 0);
    }
}
