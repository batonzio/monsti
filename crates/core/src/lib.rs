//! Monsti's deterministic, platform-independent plant care game.
//!
//! The caller advances only elapsed **active** runtime, never wall-clock time.
//! No model, network, GUI, platform process, or user profile is required.

mod persistence;
pub use persistence::{default_state_path, StateError};

use serde::{Deserialize, Serialize};

pub const CARE_PERIOD_SECS: u64 = 15 * 60;
pub const NEED_DECAY_PERIOD_SECS: u64 = 60;
pub const MAX_TICK_SECS: u64 = 24 * 60 * 60;
pub const MAX_STAGE: u8 = 5;
pub const YELLOW_AT: u8 = 5;
pub const SHED_AT: u8 = 9;
pub const UNFOLD_ACTIONS: u8 = 3;
pub const RECOVERY_ACTIONS: u8 = 2;
pub const CELEBRATION_STREAK: u8 = 25;
const STATE_VERSION: u8 = 1;
const GROWTH_TARGETS: [u8; 4] = [5, 10, 15, 20];

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct Needs {
    pub moisture: u8,
    /// Exposure level, not a fullness score. The comfortable band is 45–80.
    pub light: u8,
    pub energy: u8,
    pub mood: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Exposure { Shade, Sun }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action { Water, Sun, Shade, Mist, Pet, Play, Sleep, Inspect, Restart }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reaction {
    Watered, Sunbathed, Shaded, Misted, Petted, Played, Slept, Inspected,
    NoNeed, Unfolding, Grew, Recovered, Celebration, Yellowed, Shed, GameOver, Restarted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Visual { Healthy, Yellow, Unfolding, GameOver, Celebration }

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActionOutcome {
    pub qualifying: bool,
    pub changed: bool,
    pub reaction: Reaction,
    pub message: &'static str,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TickOutcome {
    /// A minute of need decay or a completed opportunity changed the state.
    /// Fractional active elapsed time still advances even when false.
    pub changed: bool,
    pub processed_windows: u32,
    pub missed_windows: u32,
    /// Latest milestone reached during this tick, if any.
    pub reaction: Option<Reaction>,
    pub message: Option<&'static str>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PetState {
    version: u8,
    stage: u8,
    needs: Needs,
    exposure: Exposure,
    missed: u8,
    care_streak: u8,
    yellow: bool,
    recovery: u8,
    unfold_progress: Option<u8>,
    celebrated: bool,
    game_over: bool,
    window_cared: bool,
    window_elapsed_secs: u64,
    decay_elapsed_secs: u64,
}

impl Default for PetState {
    fn default() -> Self { Self::new() }
}

impl PetState {
    pub fn new() -> Self {
        Self {
            version: STATE_VERSION, stage: 1,
            needs: Needs { moisture: 45, light: 40, energy: 55, mood: 55 },
            exposure: Exposure::Shade, missed: 0, care_streak: 0, yellow: false,
            recovery: 0, unfold_progress: None, celebrated: false, game_over: false,
            window_cared: false, window_elapsed_secs: 0, decay_elapsed_secs: 0,
        }
    }

    pub fn needs(&self) -> Needs { self.needs }
    /// Stage stays at one when terminal; `leaf_count` and `visual` show loss.
    pub fn stage(&self) -> u8 { self.stage }
    pub fn leaf_count(&self) -> u8 { if self.game_over { 0 } else { self.stage } }
    pub fn missed(&self) -> u8 { self.missed }
    pub fn care_streak(&self) -> u8 { self.care_streak }
    /// Persistent visual phases 0 (new bud), 1 (opening), 2 (partially
    /// unfolded); these are care progress, not playback positions. Stage
    /// advances on the next qualifying action after phase 2. That action
    /// returns Grew exactly once; reloading the saved state emits no event.
    pub fn unfold_progress(&self) -> Option<u8> { self.unfold_progress }
    pub fn is_yellow(&self) -> bool { self.yellow }
    pub fn is_game_over(&self) -> bool { self.game_over }
    pub fn celebrated(&self) -> bool { self.celebrated }
    pub fn seconds_until_opportunity(&self) -> u64 { CARE_PERIOD_SECS - self.window_elapsed_secs }
    pub fn growth_target(&self) -> u8 {
        if self.stage == MAX_STAGE { CELEBRATION_STREAK } else { GROWTH_TARGETS[(self.stage - 1) as usize] }
    }
    pub fn visual(&self) -> Visual {
        if self.game_over { Visual::GameOver }
        else if self.yellow { Visual::Yellow }
        else if self.unfold_progress.is_some() { Visual::Unfolding }
        else if self.celebrated { Visual::Celebration }
        else { Visual::Healthy }
    }

    /// Qualified care is defined by a real currently unmet need. Repeating an
    /// already satisfied action does not change needs, recovery or progression.
    pub fn perform(&mut self, action: Action) -> ActionOutcome {
        use Action::*;
        use Reaction as R;
        let unchanged = |reaction, message| ActionOutcome { qualifying: false, changed: false, reaction, message };
        if action == Restart {
            if !self.game_over { return unchanged(R::NoNeed, "Restart is available after game over."); }
            *self = Self::new();
            return ActionOutcome { qualifying: false, changed: true, reaction: R::Restarted, message: "A new leaf begins a new story." };
        }
        if action == Inspect {
            return unchanged(R::Inspected, if self.game_over { "The last leaf has fallen. Start a new plant when you are ready." } else { "Check Monsti's needs before caring for it." });
        }
        if self.game_over { return unchanged(R::GameOver, "The last leaf has fallen. Restart to grow again."); }
        let (mut reaction, mut message) = match action {
            Water if self.needs.moisture <= 60 => {
                self.needs.moisture = add(self.needs.moisture, 35);
                (R::Watered, "A refreshing drink!")
            }
            Sun if self.needs.light <= 45 => {
                self.needs.light = add(self.needs.light, 25);
                self.exposure = Exposure::Sun;
                (R::Sunbathed, "A little sunshine feels wonderful.")
            }
            Shade if self.needs.light >= 80 => {
                self.needs.light = self.needs.light.saturating_sub(25);
                self.exposure = Exposure::Shade;
                (R::Shaded, "A cool, shady spot is just right.")
            }
            Mist if self.needs.moisture <= 50 || self.needs.mood <= 60 => {
                // Only boost a deficient meter. A content, wet plant does not
                // acquire artificial thirst from repeated sprays.
                if self.needs.moisture <= 50 { self.needs.moisture = add(self.needs.moisture, 20); }
                if self.needs.mood <= 60 { self.needs.mood = add(self.needs.mood, 18); }
                (R::Misted, "A soft mist settles on the leaves.")
            }
            Pet if self.needs.mood <= 65 => {
                self.needs.mood = add(self.needs.mood, 25);
                (R::Petted, "Monsti enjoys the gentle touch.")
            }
            Play if self.needs.mood <= 65 && self.needs.energy >= 40 => {
                self.needs.mood = add(self.needs.mood, 30);
                self.needs.energy = self.needs.energy.saturating_sub(15);
                (R::Played, "Monsti had fun! It may need a little rest.")
            }
            Sleep if self.needs.energy <= 60 => {
                self.needs.energy = add(self.needs.energy, 35);
                (R::Slept, "A restful nap restored some energy.")
            }
            _ => return unchanged(R::NoNeed, match action {
                Water => "The soil is moist enough. Water again when it dries.",
                Sun => "There is already enough light.",
                Shade => "There is no need for shade yet.",
                Mist => "Monsti is comfortable without more mist.",
                Pet => "Monsti is content. Try again when it needs attention.",
                Play if self.needs.energy < 40 => "Monsti needs to rest before playing.",
                Play => "Monsti is already in a good mood.",
                Sleep => "Monsti is well rested.",
                _ => "Nothing changed.",
            }),
        };
        self.window_cared = true;
        self.missed = 0;
        if self.yellow {
            self.recovery += 1;
            if self.recovery == RECOVERY_ACTIONS {
                self.yellow = false;
                self.recovery = 0;
                reaction = R::Recovered;
                message = "The yellow leaf is healthy again!";
            }
        }
        if self.stage == MAX_STAGE {
            if self.care_streak < CELEBRATION_STREAK {
                self.care_streak += 1;
                if self.care_streak == CELEBRATION_STREAK {
                    self.celebrated = true;
                    reaction = R::Celebration;
                    message = "Five beautiful leaves! Monsti is thriving.";
                }
            }
        } else if let Some(progress) = self.unfold_progress {
            if progress + 1 == UNFOLD_ACTIONS {
                self.stage += 1;
                self.unfold_progress = None;
                self.care_streak = 0;
                reaction = R::Grew;
                message = "A new leaf has unfolded!";
            } else {
                self.unfold_progress = Some(progress + 1);
                reaction = R::Unfolding;
                message = "The new leaf is unfolding.";
            }
        } else {
            self.care_streak += 1;
            if self.care_streak == self.growth_target() {
                self.unfold_progress = Some(0);
                reaction = R::Unfolding;
                message = "A new leaf is forming. Keep caring for Monsti!";
            }
        }
        ActionOutcome { qualifying: true, changed: true, reaction, message }
    }

    /// Consume explicit active seconds. The caller must not include time spent
    /// suspended, shut down or with the pet inactive. A 24-hour upper bound
    /// makes corrupted elapsed input finite; no wall timestamps are consulted.
    pub fn tick(&mut self, active_seconds: u64) -> TickOutcome {
        let mut out = TickOutcome::default();
        let mut left = active_seconds.min(MAX_TICK_SECS);
        while left > 0 && !self.game_over {
            let step = left.min(CARE_PERIOD_SECS - self.window_elapsed_secs)
                .min(NEED_DECAY_PERIOD_SECS - self.decay_elapsed_secs);
            self.window_elapsed_secs += step;
            self.decay_elapsed_secs += step;
            left -= step;
            if self.decay_elapsed_secs == NEED_DECAY_PERIOD_SECS {
                self.decay_elapsed_secs = 0;
                self.decay_needs();
                out.changed = true;
            }
            if self.window_elapsed_secs == CARE_PERIOD_SECS {
                self.window_elapsed_secs = 0;
                out.changed = true;
                out.processed_windows += 1;
                if !std::mem::take(&mut self.window_cared) {
                    out.missed_windows += 1;
                    self.miss_window(&mut out);
                }
            }
        }
        out
    }

    fn decay_needs(&mut self) {
        self.needs.moisture = self.needs.moisture.saturating_sub(2);
        self.needs.energy = self.needs.energy.saturating_sub(1);
        self.needs.mood = self.needs.mood.saturating_sub(2);
        self.needs.light = match self.exposure {
            Exposure::Shade => self.needs.light.saturating_sub(2),
            Exposure::Sun => add(self.needs.light, 2),
        };
    }

    fn miss_window(&mut self, out: &mut TickOutcome) {
        self.missed += 1;
        self.care_streak = 0;
        self.unfold_progress = None;
        self.celebrated = false;
        self.recovery = 0;
        if self.missed == YELLOW_AT {
            self.yellow = true;
            out.reaction = Some(Reaction::Yellowed);
            out.message = Some("A leaf is turning yellow. Two helpful care actions can revive it.");
        }
        if self.missed == SHED_AT {
            self.yellow = false;
            if self.stage == 1 {
                self.game_over = true;
                out.reaction = Some(Reaction::GameOver);
                out.message = Some("The last leaf has fallen. Restart when you are ready.");
            } else {
                self.stage -= 1;
                self.missed = 0;
                out.reaction = Some(Reaction::Shed);
                out.message = Some("Monsti lost a leaf. It can grow again with steady care.");
            }
        }
    }

    fn validate(&self) -> Result<(), StateError> {
        let invalid = |reason| Err(StateError::Invalid(reason));
        if self.version != STATE_VERSION { return Err(StateError::UnsupportedVersion(self.version)); }
        if !(1..=MAX_STAGE).contains(&self.stage) { return invalid("Stage out of range."); }
        if [self.needs.moisture, self.needs.light, self.needs.energy, self.needs.mood].iter().any(|n| *n > 100) { return invalid("Need out of range."); }
        if self.window_elapsed_secs >= CARE_PERIOD_SECS || self.decay_elapsed_secs >= NEED_DECAY_PERIOD_SECS { return invalid("Active elapsed time out of range."); }
        if self.missed > SHED_AT || (!self.game_over && self.missed == SHED_AT) || (self.window_cared && self.missed != 0) { return invalid("Missed care streak out of range."); }
        if self.recovery >= RECOVERY_ACTIONS || (!self.yellow && self.recovery != 0) || (self.missed >= YELLOW_AT && self.missed < SHED_AT && !self.yellow) { return invalid("Invalid yellow recovery."); }
        if self.missed != 0 && (self.care_streak != 0 || self.unfold_progress.is_some() || self.recovery != 0 || self.celebrated) { return invalid("Missed care must interrupt progression."); }
        if self.yellow && self.missed == 0 && self.recovery == 0 { return invalid("Yellow without a current recovery or miss streak."); }
        if self.game_over && (self.stage != 1 || self.missed != SHED_AT || self.yellow || self.window_cared || self.care_streak != 0) { return invalid("Invalid terminal state."); }
        if self.stage == MAX_STAGE {
            if self.unfold_progress.is_some() || self.care_streak > CELEBRATION_STREAK || self.celebrated != (self.care_streak == CELEBRATION_STREAK) { return invalid("Invalid stage-five milestone."); }
        } else {
            let target = self.growth_target();
            if self.celebrated || match self.unfold_progress {
                Some(n) => n >= UNFOLD_ACTIONS || self.care_streak != target,
                None => self.care_streak >= target,
            } { return invalid("Invalid growth sequence."); }
        }
        Ok(())
    }
}
fn add(value: u8, amount: u8) -> u8 { value.saturating_add(amount).min(100) }

#[cfg(test)]
mod tests {
    use super::*;

    // Exercise genuine care availability and actual elapsed time, not direct
    // writes to progression counters. Steady attention prevents missed windows.
    fn care_once(state: &mut PetState) -> ActionOutcome {
        let actions = [Action::Water, Action::Sun, Action::Shade, Action::Mist, Action::Pet, Action::Play, Action::Sleep];
        for _ in 0..=20 {
            for action in actions {
                let result = state.perform(action);
                if result.qualifying { assert_eq!(state.missed(), 0); return result; }
            }
            state.tick(NEED_DECAY_PERIOD_SECS);
            assert_eq!(state.missed(), 0, "genuine care available before next missed opportunity");
        }
        panic!("No need became eligible despite active decay");
    }
    fn grow_once(state: &mut PetState) {
        let stage = state.stage();
        let target = state.growth_target();
        for n in 1..=target {
            let outcome = care_once(state);
            assert_eq!(state.stage(), stage);
            assert_eq!(state.care_streak(), n);
            assert_eq!(state.unfold_progress(), if n == target { Some(0) } else { None });
            if n == target { assert_eq!(outcome.reaction, Reaction::Unfolding); }
        }
        for n in 1..=UNFOLD_ACTIONS {
            let outcome = care_once(state);
            if n < UNFOLD_ACTIONS { assert_eq!(state.unfold_progress(), Some(n)); assert_eq!(state.stage(), stage); }
            else { assert_eq!(outcome.reaction, Reaction::Grew); }
        }
        assert_eq!(state.stage(), stage + 1);
        assert_eq!(state.care_streak(), 0);
        assert_eq!(state.unfold_progress(), None);
        assert!(state.validate().is_ok());
    }

    #[test]
    fn initial_and_spam_never_count_artificial_care() {
        let mut state = PetState::new();
        assert_eq!(state.stage(), 1);
        assert_eq!(state.leaf_count(), 1);
        assert_eq!(state.visual(), Visual::Healthy);
        let initial = state.clone();
        assert!(!state.perform(Action::Inspect).qualifying);
        assert!(!state.perform(Action::Restart).changed);
        assert_eq!(state, initial);
        assert!(state.perform(Action::Water).qualifying);
        let watered = state.clone();
        for _ in 0..100 { assert!(!state.perform(Action::Water).qualifying); }
        assert_eq!(state, watered);
        assert_eq!(state.care_streak(), 1);
        assert!(state.perform(Action::Sun).qualifying);
        for _ in 0..100 { assert!(!state.perform(Action::Sun).qualifying); assert!(!state.perform(Action::Shade).qualifying); }
        assert_eq!(state.care_streak(), 2);
    }

    #[test]
    fn active_care_opportunities_exact_yellow_shed_terminal_and_restart() {
        let mut state = PetState::new();
        let result = state.tick(4 * CARE_PERIOD_SECS);
        assert_eq!(result.missed_windows, 4);
        assert_eq!(state.missed(), 4);
        assert!(!state.is_yellow());
        let result = state.tick(CARE_PERIOD_SECS - 1);
        assert_eq!(result.missed_windows, 0);
        assert_eq!(state.seconds_until_opportunity(), 1);
        assert_eq!(state.tick(1).reaction, Some(Reaction::Yellowed));
        assert_eq!(state.missed(), 5);
        assert!(state.is_yellow());
        assert_eq!(state.visual(), Visual::Yellow);
        assert_eq!(state.tick(3 * CARE_PERIOD_SECS).missed_windows, 3);
        assert_eq!(state.missed(), 8);
        assert_eq!(state.leaf_count(), 1);
        assert_eq!(state.tick(CARE_PERIOD_SECS).reaction, Some(Reaction::GameOver));
        assert_eq!(state.missed(), 9);
        assert_eq!(state.leaf_count(), 0);
        assert_eq!(state.visual(), Visual::GameOver);
        let terminal = state.clone();
        assert!(!state.tick(u64::MAX).changed);
        assert!(!state.perform(Action::Water).qualifying);
        assert!(!state.perform(Action::Inspect).changed);
        assert_eq!(state, terminal);
        assert!(state.validate().is_ok());
        assert_eq!(state.perform(Action::Restart).reaction, Reaction::Restarted);
        assert_eq!(state, PetState::new());
    }

    #[test]
    fn recovery_needs_two_genuine_actions_and_breaks_miss_streak() {
        let mut state = PetState::new();
        state.tick(5 * CARE_PERIOD_SECS);
        assert!(state.is_yellow());
        assert!(!state.perform(Action::Inspect).qualifying);
        assert_eq!(state.missed(), 5);
        assert!(state.perform(Action::Water).qualifying);
        assert_eq!(state.missed(), 0);
        assert!(state.is_yellow());
        assert_eq!(state.perform(Action::Sun).reaction, Reaction::Recovered);
        assert!(!state.is_yellow());
        assert_eq!(state.care_streak(), 2);
        let current = state.tick(CARE_PERIOD_SECS);
        assert_eq!(current.missed_windows, 0);
        assert_eq!(state.care_streak(), 2);
        assert_eq!(state.tick(CARE_PERIOD_SECS).missed_windows, 1);
        assert_eq!(state.care_streak(), 0);
        assert!(state.validate().is_ok());
    }

    #[test]
    fn a_missed_window_interrupts_partial_yellow_recovery() {
        let mut state = PetState::new();
        state.tick(5 * CARE_PERIOD_SECS);
        assert!(state.perform(Action::Water).qualifying);
        assert!(state.is_yellow());
        state.tick(CARE_PERIOD_SECS); // satisfied current window
        state.tick(CARE_PERIOD_SECS); // new missed window
        assert!(state.is_yellow());
        assert_eq!(state.missed(), 1);
        assert!(state.perform(Action::Sun).qualifying);
        assert!(state.is_yellow(), "prior help did not survive a fresh missed opportunity");
        assert_eq!(state.perform(Action::Sleep).reaction, Reaction::Recovered);
        assert!(!state.is_yellow());
        assert!(state.validate().is_ok());
    }

    #[test]
    fn growth_requires_each_stage_target_and_three_extra_care_actions() {
        let mut state = PetState::new();
        for target in GROWTH_TARGETS { assert_eq!(state.growth_target(), target); grow_once(&mut state); }
        assert_eq!(state.stage(), 5);
        assert_eq!(state.leaf_count(), 5);
        for n in 1..=CELEBRATION_STREAK {
            let outcome = care_once(&mut state);
            assert_eq!(state.stage(), 5);
            assert_eq!(state.care_streak(), n);
            assert_eq!(state.celebrated(), n == CELEBRATION_STREAK);
            if n == CELEBRATION_STREAK { assert_eq!(outcome.reaction, Reaction::Celebration); }
        }
        for _ in 0..10 { care_once(&mut state); }
        assert_eq!(state.stage(), 5);
        assert_eq!(state.care_streak(), 25);
        assert_eq!(state.visual(), Visual::Celebration);
        assert!(state.validate().is_ok());
    }

    #[test]
    fn restored_partial_leaf_is_stable_until_final_qualifying_action() {
        let mut state=PetState::new();
        for _ in 0..5 {care_once(&mut state);}
        assert_eq!(state.unfold_progress(),Some(0));
        for phase in 1..=2 {
            assert_eq!(care_once(&mut state).reaction,Reaction::Unfolding);
            assert_eq!(state.unfold_progress(),Some(phase));
        }
        let bytes=serde_json::to_vec(&state).unwrap();
        let mut restored:PetState=serde_json::from_slice(&bytes).unwrap();
        assert_eq!(restored,state);
        assert!(restored.validate().is_ok());
        assert_eq!(restored.stage(),1);
        assert_eq!(restored.care_streak(),5);
        assert!(!restored.perform(Action::Inspect).qualifying);
        assert_eq!(restored.unfold_progress(),Some(2));
        let result=care_once(&mut restored);
        assert_eq!(result.reaction,Reaction::Grew);
        assert_eq!(restored.stage(),2);
        assert_eq!(restored.unfold_progress(),None);
        assert_ne!(restored.perform(Action::Inspect).reaction,Reaction::Grew);
        assert_ne!(care_once(&mut restored).reaction,Reaction::Grew);
    }

    #[test]
    fn missed_opportunity_cancels_unfinished_growth_and_can_regress_stage() {
        let mut state = PetState::new();
        for _ in 0..5 { care_once(&mut state); }
        assert_eq!(state.unfold_progress(), Some(0));
        care_once(&mut state);
        assert_eq!(state.unfold_progress(), Some(1));
        state.tick(state.seconds_until_opportunity()); // already-cared current window
        state.tick(CARE_PERIOD_SECS); // missed following window
        assert_eq!(state.unfold_progress(), None);
        assert_eq!(state.care_streak(), 0);
        // Clear the miss streak by genuine care and grow.
        grow_once(&mut state);
        assert_eq!(state.stage(), 2);
        state.tick(state.seconds_until_opportunity());
        assert_eq!(state.tick(9 * CARE_PERIOD_SECS).reaction, Some(Reaction::Shed));
        assert_eq!(state.stage(), 1);
        assert!(!state.is_game_over());
        assert_eq!(state.missed(), 0);
        assert_eq!(state.visual(), Visual::Healthy);
        assert!(state.validate().is_ok());
        assert_eq!(state.tick(9 * CARE_PERIOD_SECS).reaction, Some(Reaction::GameOver));
    }

    #[test]
    fn tick_is_deterministic_under_partitioning_and_light_can_need_shade() {
        let mut a = PetState::new();
        assert!(a.perform(Action::Sun).qualifying);
        let mut b = a.clone();
        a.tick(10 * NEED_DECAY_PERIOD_SECS + 17);
        for _ in 0..10 { b.tick(NEED_DECAY_PERIOD_SECS); }
        b.tick(17);
        assert_eq!(a,b);
        assert!(a.needs().light >= 80);
        assert_eq!(a.perform(Action::Shade).reaction, Reaction::Shaded);
        let shaded = a.clone();
        assert!(!a.perform(Action::Shade).qualifying);
        assert_eq!(a,shaded);
    }
}
