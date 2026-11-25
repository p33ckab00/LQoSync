# Router discovery and tray: C3 plan

Goal: collect evidence from the router card, inspect table states, and classify WAN interfaces.
Reuse the Studio collect/recovery controller and typed edit transport. Keep the current theme and compact card layout.
The graph query lacks the current Studio modules. Use targeted source reads for those modules.

- [x] Add failing native tests for selected collection sources, table states, and draft WAN selection.
- [x] Add a failing browser check for two pins, ignore, partial reads, and read recovery.
- [x] Add Discover and the resource tray to Sources. Refresh cached WAN evidence after collection.
- [x] Save pin/ignore/clear with revision and digest guards. Keep policy drafts and secrets separate.
- [x] Show pinned, uncreated WANs as dashed world cards. Keep WAN creation for C4.
- [x] Run native and browser checks. Review desktop and narrow screenshots.
- [x] Capture evidence, update handoff, and commit C3 with explicit paths.

No backend, contract, fixture source, production service, or router change forms part of C3.
C4–C7 and Phase 2 remain separate work.
