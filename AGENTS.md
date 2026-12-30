# Monsti contributor guide

Monsti is a standalone offline desktop plant companion. Read `CONTEXT.md` and `specs/product.md`, then the scoped component context before editing. `knowledge/index.json` is the project's local documentation retrieval index; no remote indexing or LLM integration is required.

- Core owns deterministic care, growth, state and persistence. Linux UI owns presentation and Wayland integration. Assets own visual identifiers and provenance.
- Keep runtime network-free. Do not collect keyboard, screen, account or other application data. No arbitrary shell operations, background AI or global input hooks.
- The UI is visual-first with English tooltips and accessible names. Run relevant unit tests and the Linux smoke test before a release. Record limits honestly. Do not publish local state, credentials or build caches.
- Scope every change and commit; avoid unrelated projects and external runtime dependencies.
