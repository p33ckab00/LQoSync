# Canvas router registration: C1 plan

**Goal:** Add, test, and save a router from an inline canvas card.

**Approach:** Reuse `NewRouter`, its fields, draft test, and save transport.
Keep the standalone wizard. The canvas uses one connection form and saves no source policy.
Use the loaded router inventory for saved cards and connection settings.

**Spec:** `docs/superpowers/specs/2026-11-24-topology-studio-canvas-cards-design.md`, section 7.4 A.

- [x] Add failing checks for router placement and inline registration.
- [x] Add an inline mode to the shared registration form.
- [x] Connect router metadata, the launcher, and the saved connection card to the host.
- [x] Preserve close, focus, zoom, secret cleanup, and the standalone wizard.
- [x] Run native tests, Clippy, browser checks, and screenshot review.
- [x] Record results and commit C1 with explicit paths.

C2–C7 remain separate tasks. No backend, contract, fixture source, or production change forms part of C1.
