# Router card settings: C2 plan

**Goal:** Configure Connection, Access, and Sources in the router card.

**Approach:** Reuse the Studio draft, preview, save, and recovery controllers.
Keep a scoped router context. Retain the dialog entry until C6 removes it.
Show all registered routers. Keep unsupported reads and enabled policy writes blocked.

**Spec:** `docs/superpowers/specs/2026-11-24-topology-studio-canvas-cards-design.md`, sections 7.4 B and C.

- [x] Add failing source-toggle and v1-limit tests, plus a browser check for save order.
- [x] Add an inline Studio view and connect it to router cards.
- [x] Add read-source selection and table chips. Keep complete policy sets.
- [x] Preserve connection drafts, secret cleanup, and busy guards across zoom and close.
- [x] Run native tests, Clippy, affected browser checks, and screenshot review.
- [x] Capture results and commit C2 with explicit paths.

C3–C7 and backend Phase 2 remain outside C2. No production change forms part of this task.
