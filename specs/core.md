# Monsti core — game and state contract (v0.1)

Portable Rust/Serde, deterministic and entirely offline. `monsti-core` exposes
`PetState`, `Action`, `ActionOutcome`, `TickOutcome`, `Visual`, `Reaction` and
`Needs`. It knows no GUI, assets, model or account services. All labels and
messages are English.

## Active time and care

- Begin at stage 1 with one leaf. Moisture, light exposure, energy and mood
  have values 0–100. Light comfort is 45–80; low exposure needs sun, excessive
  exposure needs shade. Every active minute reduces moisture/energy/mood;
  exposure gradually rises in sun and declines in shade.
- An opportunity is a 15-minute window of explicitly supplied active runtime.
  One or more genuinely helpful actions satisfy it. A fully missed window
  increments the consecutive miss streak; helpful care resets it immediately.
  `tick` never reads a wall clock or file timestamp. Hosts must stop counting
  while inactive/suspended and must not feed delayed wall-clock gaps on resume.
  `tick(0)` is inert; a single call is bounded to 24 active hours.
- Water, sun, shade, mist, pet, play and sleep qualify only when their actual
  need thresholds are unmet. Already satisfied actions do not alter counters
  or any meter. Inspect is informational and never qualifies. Play consumes
  a little real energy and cannot occur with insufficient energy; it also
  requires unmet mood, preventing a play/sleep farming loop. Sun/shade cannot
  be toggled repeatedly to manufacture a need; light changes through time.
- At five consecutive missed opportunities one leaf yellows. Two helpful
  care actions reverse yellow; another missed opportunity resets that recovery.
  At nine consecutive misses the leaf falls. At stages 2–5 the stage regresses
  by one and the next miss streak begins at zero. At stage 1 this is terminal:
  the plant has zero leaves, stays at stage index 1 for visual asset mapping,
  and `Visual::GameOver` is emitted. Only explicit `Action::Restart` revives it
  as a fresh stage-one plant; no automatic recovery or hidden reset.

## Growth and visual state

- At stage 1/2/3/4, reach 5/10/15/20 consecutive helpful actions respectively
  to form a new leaf. Then three *additional* helpful actions unfold it;
  only after the third the next stage begins and its streak resets to zero.
  Any missed opportunity resets the growth streak and unfinished unfolding.
  Saved growth progress 0, 1, and 2 means new bud, opening, and partly
  unfolded leaf respectively. These phases are static visual state, not
  playback time. The third additional helpful action alone emits `Grew`,
  advances the stage, and allows one final unfolding reaction; reloading the
  persisted growth state never emits the milestone or replays animation.
- At stage 5, a 25-action streak celebrates the maximum five leaves; no sixth
  stage exists. Missing a window breaks this streak too. Recovery and growth
  use the same helpful actions. The final state is not a permanent win-lock:
  care remains available.
- `stage()` is always 1–5, `leaf_count()` returns zero at game over.
  `visual()` prioritizes GameOver > Yellow > Unfolding > Celebration > Healthy.
  `ActionOutcome.reaction` is the latest milestone or normal action feedback;
  `TickOutcome.reaction` is the latest milestone in a tick. The frontend maps
  stage and reaction into the independent bundled asset IDs.
- `TickOutcome.changed` denotes semantic minute/window changes rather than
  fractional elapsed time; persist on actions, periodic minute ticks and a
  normal frontend exit. This is intentionally not an always-writing timer.

## Persistence

`PetState::load(&Path)` returns a new plant only for a missing file. Bounded
JSON with strict version and transition validation; corrupt/unsupported files
return an error and remain untouched. `save(&Path)` writes a unique sibling
private temporary file, flushes it, atomically replaces the target and syncs
the parent directory on Unix. Reject a non-regular/symlink destination. The
normal Linux path is `$XDG_STATE_HOME/monsti/state.json`, defaulting to
`~/.local/state/monsti/state.json`. Never save into a source or asset directory.
Other platforms can inject their own path. No personally identifying or wall
clock data is stored. Loading restores fractional active elapsed progress
exactly; shutdown time itself cannot create a miss.

## Acceptance

Offline Rust tests cover all five stages, exact yellow/shedding thresholds,
recovery, anti-spam, growth/unfold interruption, terminal restart, timing
partition determinism, roundtrip and private atomic replacement, malformed or
oversized state, unsupported versions and symlink rejection on Unix.
