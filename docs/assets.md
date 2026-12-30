# Monsti runtime artwork

All artwork is the owner-approved, AI-generated Monsti plant character and action icons created for this project. The three original asset packs are identified by their SHA-256 digests in `assets/manifest.json`; this repository contains derivative runtime art only. No unrelated artwork, external service, original previews, application source, Russian source labels, or private metadata are included. Designer/owner-approved visual provenance is recorded here; the repository owner controls the release licence.

## Runtime paths

Assets are relative to the project root. Every sprite uses a consistent 176 × 176 transparent canvas, preserving the original plant positioning and relative growth size. The eight action icons are transparent 64 × 64 RGBA PNGs. GIF is deliberately used for animation so native GdkPixbuf works without a WebP animation dependency. GIF transparency is one-bit; alpha is thresholded after resizing. PNG preserves RGBA, and the encoding strips source metadata.

| Asset | Path |
| --- | --- |
| Mood loop/reaction | `assets/moods/stage-{1..5}/{id}.gif` |
| Health | `assets/health/stage-{1..5}/{yellow,severe,shed,recover}.gif` |
| Growing leaf | `assets/growth/growth-{n}-to-{n+1}/`, n = 1..4: persistent `step-{0..2}.png`, final one-shot `step-3.gif`, optional original short `transition.gif` |
| Directional wind | `assets/drag/{stage-or-saved-phase}/{left,right,up,down}.gif` |
| Leafless game over | `assets/game-over.png` |
| Action icon | `assets/actions/{id}.png` |

Mood IDs: `annoyed`, `celebrate`, `curious`, `happy`, `idle`, `love`, `play`, `proud`, `rest`, `revived`, `satisfied`, `shy`, `sleep`, `sleepy`, `surprised`, `thirsty`.

Action IDs: `inspect`, `mist`, `pet`, `play`, `shade`, `sleep`, `sun`, `water`.

All animation files have a GIF loop extension, allowing the UI to reuse the current animation object. `manifest.json` distinguishes ongoing `cycle` and one-shot `reaction` semantics; a one-shot reaction is timed by its actual `duration_ms` and then replaced by the appropriate persistent state. Growth phases 0/1/2 follow saved core progress and display single approved PNG frames, without an animation timer or replay on restart. Only the qualifying care action that advances the leaf stage emits the final one-shot step-3 GIF; it returns to the new healthy idle pose. Only the displayed clip needs to be decoded; avoid preloading the complete gallery. During actual movement, locally derived six-frame wind loops bend the leaves opposite to pointer movement; the pot is fixed below the detected hinge. Healthy clips use the approved happy expression; intermediate phases use their own exact saved artwork. Yellow/dead states keep their base clip. No care or growth state changes. The four original transition GIFs are optional fallback art, not additional growth stages.

## Rebuild or validate

Pillow 11.1.0 is a **build-time** tool only. No Python or external asset service is needed to decode native runtime art. From the project root, provide the exact three owner-supplied ZIPs and rebuild to a fresh destination:

```sh
python3 assets/build_assets.py --moods PATH/Monsti-Complete-Pack.zip \
  --health PATH/Monsti-Growth-Health.zip --actions PATH/Monsti-Actions.zip \
  --output /tmp/monsti-runtime-art
```

The converter checks archive identity, safe member paths and CRC; the health and actions packs also have internal SHA256SUMS verification. It reads only exact allowlisted sprite members, resizes and repalettizes them, and checks every saved GIF's dimensions, transparency on all decoded frames, frame count and duration (within 5 ms of source, due to GIF's 10 ms time unit). The generated manifest contains actual emitted dimensions, frame count, duration, SHA-256, byte length, source image digest, path and semantic category. Derived wind artwork also links its parent runtime asset digest and exact path. It excludes all original README/manifest/preview/contact sheets. The source packs may be retained privately by the owner; they are not required to run the application.

Expected set: 68 derived directional clips (five healthy poses and twelve saved phase poses, four directions each), 80 mood clips (16 moods × 5 stages), 20 health clips, 12 static unfolding phase PNGs, four final one-shot unfolding GIFs, four optional original transition clips, eight icons, and one game-over sprite. There is no sixth healthy stage in the approved assets.
