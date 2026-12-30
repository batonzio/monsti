# Product contract v0.1

## Experience

A clean transparent plant companion with no chat, no assistant, no model provider, no connection to other apps. Hold left mouse to drag and release to commit the position. Prefer one surface and absolute screen-coordinate IPC during an active LMB grab where explicitly supported; other Wayland implementations keep the interactive grab surface stationary while a transient non-input visual follows the pointer. Never show two artworks or leave a permanent second surface. While actual movement occurs, happy leaves sway opposite to the travel direction, with the pot nearly stationary relative to the sprite. Preserve the exact saved phase and avoid changing health or care; a running final unfolding is never interrupted by drag. Right click opens an anchored icon grid: water, sun, shade, mist, pet, play, sleep, inspect. Tooltips and accessibility names are English; use graphics and need meters rather than long labels. Keyboard focus remains with the active desktop application. Hide/quit and a deliberate restart are available. Save and restore pet state and position locally.

## Care and growth

Four needs: moisture, light, energy and mood. Only a genuinely helpful care action counts as progress. Missing five consecutive scheduled care opportunities yellows one leaf; four additional missed opportunities (nine total) sheds one leaf. Losing the only leaf ends the game, requiring deliberate restart. At higher stages, shedding reduces the stage by one. Two consecutive qualifying care actions restore a yellow leaf before shedding. Successful care breaks the miss streak; a missed opportunity breaks the growth streak. Avoid punishing power-off/suspend; advance only active elapsed time and do not replay arbitrary downtime.

Growth thresholds at stages 1–4: 5, 10, 15, and 20 consecutive qualifying care actions. Reaching a threshold exposes a tightly rolled new leaf; the first two additional qualifying actions display the saved opening phases as stable sprites. The third additional action advances the stage and plays one final unfolding animation, never replayed on startup. At mature stage 5 the 25-action streak is a celebration, not an unauthorized sixth leaf. All core behavior is deterministic/testable. Durations and UX are tunable; no background network services.

## Visuals and performance

Five stages × sixteen moods; health warnings, shedding, recovery, game-over poster and four growth transitions, each with three persistent static phases and one final one-shot animated clip. Use the exact state IDs from the asset manifest. Short responses play once and return to current persistent state, ongoing moods loop. Decode only the active clip, with capped frame rate and pause when hidden. Preserve alpha and avoid rectangular input capture outside the character.

Rare autonomous idle reactions are limited to one to three short hops, a nearby
wander or a brief dance after 3–7 minutes of consecutive eligible active idle.
Use one existing sprite, bounded to 60 logical pixels, with no background
motion timer outside the reaction. Care, menu, manual movement, hidden, growth,
negative or terminal state cancels the reaction; a new pointer grab freezes the
currently visible anchor. A dance requires a fresh read-only local playback-status
"Playing" hint, never a new sound, track metadata, audio capture or global
input monitoring. Autonomous movement does not change needs or progress.

## Release gates

- Save/load robustness, no destructive recovery on corrupt data, restart intentional, tests for five/nine misses, four growth transitions, mature cap and anti-spam.
- Verify all required asset paths decode with alpha and valid durations.
- Build with pinned standard public dependencies; no absolute user paths, private files, credentials, state DB or build artifacts in Git.
- Test real pointer drag/menu and at least one care action on supported Wayland. Document unsupported desktops; no false universal-Linux claim. macOS is future work.
