# Codex: Topology Studio canvas cards handoff

Status: ready for Codex. Phase 1 only.
Written by: Claude Code, 2026-11-24 (Asia/Manila). Baseline: `lqosync3` `007a30c`.
Project: `/home/pi/LQoSync3.0`. Owner: the LQoSync operator.

## Read first

1. `docs/superpowers/specs/2026-11-24-topology-studio-canvas-cards-design.md` (the design).
2. `docs/frontend/prototypes/topology-studio-v3/` (the reference images).
3. `docs/handoffs/2026-11-23-codex-topology-frontend.md` (frontend requirements).
4. `docs/superpowers/specs/2026-11-24-topology-sankey-canvas-design.md` (canvas rules).
5. The latest `brain/HANDOFF.md` entry.

## Owner decision

The owner wants one canvas workspace with a router card–driven workflow. Codex builds it.
This change gives Codex the canvas for this work. It supersedes the 2026-11-24 note
"the Codex lane does not change the canvas" for this change only.

## Your scope (phase 1)

Build sections 7.1 to 7.9 of the design. Use only the "Supported" rows of section 8.

Owned files (expected):

- `crates/web-ui/src/topology_canvas.rs` (card hosting, camera moves, event guards)
- `crates/web-ui/src/topology_studio.rs`, `topology_studio_preview.rs`,
  `topology_studio_save.rs`, `topology_source_editor.rs`, `topology_inventory.rs`
- `crates/web-ui/src/router_form.rs` (reuse of the form parts)
- New card components in `crates/web-ui/src/` (names are your call)
- `crates/web-ui/style.css`
- `tools/frontend/*-check.cjs` for the changed screens

Not your scope: `crates/web-contract`, gateway, broker, core service, fixtures. If a
contract field is missing, record the exact need in the return packet. Do not invent it.

## Tasks

Each task ends with its checks green and one commit. Stage explicit paths only.

| ID | Task | Done when |
| --- | --- | --- |
| C0 | Card host in world space: an expanded card in `canvas-layer`, camera move to a card, pan/zoom guards for form targets, 60 % zoom rule, Escape and focus return | Unit test for the event guard. Browser check: typing in a card field does not pan. |
| C1 | Empty canvas and Add router card: inline `NewRouter` fields, draft test stages, "Add router" save, card becomes a router card | Browser check on an empty fixture: add, test, save, router card shows. No dialog opens. |
| C2 | Router card and its settings: Connection, Access, Sources sections; read sources and write grants (WAN address lists only) | Browser check: a read profile and a write profile with different usernames save in the right order. |
| C3 | Discover and tray: collect, table read states, recovery, WAN rows with pin / ignore icons (`wan.candidate_set`) | Browser check: pin two WANs, both show as dashed draft WAN cards. Ignore hides a row. A partial table shows "partial". |
| C4 | WAN card settings inline: name, capacity, factor, latitude, longitude. A draft WAN card saves with `wan.create`. Unpin confirmation with child count. | Browser check: a pinned WAN with capacity becomes a solid WAN card. A capacity edit saves through the current node edit. Unpin of a WAN with children asks first. |
| C5 | Source group cards (profile-first): rate order, plan binding, capacity, parent; "Own rules for this profile" filtered policy | Model unit tests for the policy split and the 32-policy limit. Browser check: preview shows the candidate on the canvas. |
| C6 | Floating action bar and removal of old dialogs: Studio dialog, Add router dialog, Router inventory dialog, Card settings for WAN and group cards | `check-all.sh` green. No `data-panel="studio"`, `studio-add`, or inventory dialog remains. |
| C7 | Evidence and review: screenshots in `docs/frontend/evidence/topology-studio-canvas-cards/`, desktop and narrow width, dark and light | Owner review of the screenshots. |

## Rules

- Keep the current controllers (`preview`, `save`, `StudioMemory`). Move views, not logic.
- Keep secrets in `credentials` only. Clear them when a card closes.
- Show no value that the service did not send. Read section 4 of the design.
- Every icon has a tooltip and an accessible name. Status uses word + icon + color.
- Reserve fixture port `19581` before browser checks. Check with `ss -ltnp`.
- Do not run the full check script at the same time as another lane.
- Production deploy is not part of this work. The owner starts it.

## Return packet (after each task)

Record: task ID, base and head commits, branch, worktree, owned files, check results
(exact command and PASS/FAIL), screenshots, remaining gaps, the next backend need, and an
absolute timestamp with time zone.

## Backend lane (Claude Code) items from this design

Phase 2 waits for an owner go for each item:

- Router information from the test: RouterOS version, board, serial, uptime.
- Write scopes for PPP profile, PPP secret, DHCP lease, and queue.
- The unpin rule when a WAN has topology children (confirm or add).
- WAN ribbon color and description.
- Subscriber data mapping, naming templates, per-subscriber limits, DHCP VLAN association.

## C0 return packet

Status: C0 complete. C1–C7 remain unfinished.
Timestamp: 2026-11-24T23:05:20+08:00 (Asia/Manila). Last agent: Codex.
Branch: `lqosync3`. Worktree: `/home/pi/LQoSync3.0`.
Base: `fcc6ab5`. Head: the C0 commit that adds this return packet.
Resolve its hash with `git log --format=%H --grep='host topology editors on the canvas' -1`.

The current node editor opens in `canvas-layer`. Its form, edit queue, and validation stay.
Opening a card sets zoom to 100 percent. Closing it restores the previous camera and focus.
Fields do not render below 60 percent zoom. The draft stays in the existing form state.
A resize keeps the card in view. List view returns after the editor closes.

Form targets do not pan or zoom the camera. The card body supports wheel and touch scroll.
The background still supports pointer capture and pinch. It cannot start native text selection.
The minimap shows the expanded editor. Narrow screens hide tools that would cover the card.
Short screens also hide the bottom controls until the editor closes.

Owned files:

- `crates/web-ui/src/topology_canvas.rs` and `topology_canvas_model.rs`.
- `crates/web-ui/style.css` and `crates/web-ui/Cargo.toml` (the `web-sys` NodeList feature).
- `tools/frontend/studio-card-host-check.cjs`, `topology-canvas-check.cjs`,
  `studio-shell-check.cjs`, and `studio-shell-edge-check.cjs`.
- The C0 plan, evidence, and project notes.

### Checks

- PASS: `cargo test --locked -p web-ui`: 108 passed, zero failed.
- PASS: `cargo clippy --locked -p web-ui --all-targets -- -D warnings`.
- PASS: `cargo clippy --locked -p web-ui --target wasm32-unknown-unknown -- -D warnings`.
- PASS: `cargo fmt --all --check` and `git diff --check`.
- PASS: `CHECKS='studio-card-host-check topology-canvas-check studio-shell-edge-check studio-shell-check' STAGES=browser tools/frontend/check-all.sh`: both builds and all four checks.

The initial native and browser tests failed before the host existed.
A short-canvas test failed before the camera fix.
A browser test failed before camera restoration on close.
The pointer trace showed native `dragstart` and `pointercancel` on the new background.
Disabling background text selection restored the full drag distance in the same test.

Evidence destination: `docs/frontend/evidence/topology-studio-canvas-cards/`.
Final browser logs: `/tmp/lqosync-checks.S8mWdV/`.
Native and Clippy logs: `/tmp/lqosync-c0-{native,clippy,wasm}-final.log`.
The optional design inspector is unavailable. Playwright supplies rendered checks.
The full workspace suite and real service integration did not run for C0.
No backend, fixture, production service, or router changed. No push or deploy occurred.

### Remaining work

C1–C7 remain. Next: C1, inline Add router with the current draft-test and save controllers.
C0 needs no backend change. For C2, v1 reads use the default profile only.
Enabled policy writes remain blocked. Separate credential metadata does not enable writes.
For C4, clearing a discovery decision does not delete a WAN node or check its children.
Keep these limits in the frontend until the backend lane supplies a contract change.

## C1 return packet

Status: C1 complete. C2–C7 remain unfinished.
Timestamp: 2026-11-25T00:14:31+08:00 (Asia/Manila). Last agent: Codex.
Branch: `lqosync3`. Worktree: `/home/pi/LQoSync3.0`. Base: `a9897c0`.
Head: the C1 commit that adds this packet.
Resolve it with `git log --format=%H --grep='add routers from inline canvas cards' -1`.

The canvas shows an Add router launcher and saved routers without a mapped Sankey node.
These cards use the free space below the current graph. Mapped node cards stay.
The inline registration form reuses `NewRouter`, its fields, draft test, and save transport.
It saves no source policy and creates a disabled router.
The saved card shows service metadata and the current Connection controls.
Enable, registered test, and edit keep their current shared behavior.

The new card uses a scoped `Provider` for its router `Ctx`.
The older Studio context must not supply the inline form's digest or credentials.
The form and test controller stay mounted at low zoom, while their fields do not render.
Pending operations block close. Close clears registration secrets.
Cached metadata refreshes when a router editor opens. Old reads cannot replace newer replies.
Fit keeps the first row clear of fixed navigation when minimum zoom limits the fit.
The legacy initialization action moved to Topology settings.

Owned files: `topology_router_cards.rs`, `topology_canvas.rs`, `topology_canvas_model.rs`,
`router_form.rs`, `main.rs`, and `style.css` under `crates/web-ui/`.
Browser changes: `studio-add-card-check.cjs`, `topology-canvas-check.cjs`,
and `topology-initialization-check.cjs` under `tools/frontend/`.
The C1 plan, evidence, and project notes accompany them.

### Checks

- PASS: `cargo test --locked -p web-ui`: 110 passed, zero failed.
- PASS: `cargo clippy --locked -p web-ui --all-targets -- -D warnings`.
- PASS: `cargo clippy --locked -p web-ui --target wasm32-unknown-unknown -- -D warnings`.
- PASS: `cargo fmt --all --check` and `git diff --check`.
- PASS: both builds and all eight selected browser checks. See the evidence README for the exact command.

The new native and browser tests failed before implementation.
The first implementation run found context shadowing and a short-viewport overlap.
The scoped provider and Fit limit corrected these failures. The final regressions passed.
The minimap check now counts router and launcher cards too.

Evidence: `docs/frontend/evidence/topology-studio-canvas-cards/c1/` (eight screenshots and hashes).
Logs: `/tmp/lqosync-checks.XoCxlb/` and `/tmp/lqosync-c1-{native,clippy,wasm}-final.log`.
The full workspace suite, optional inspector, and real service integration did not run.
No backend, contract, fixture source, router, or production service changed.
No push or deploy occurred. Private settings and credentials remain outside Git.

Next: C2, the router card's Connection, Access, and Sources sections.
Keep v1 reads on the default profile. Enabled policy writes remain blocked.
C1 needs no backend change. Phase 2 gaps remain with the backend lane.

## C2 return packet

Status: C2 complete. C3–C7 remain unfinished.
Timestamp: 2026-11-25T00:58:39+08:00 (Asia/Manila). Last agent: Codex.
Branch: `lqosync3`. Worktree: `/home/pi/LQoSync3.0`.
Base: `7d99ae7`. Head: the C2 commit that adds this packet.
Resolve its hash with `git log --format=%H --grep='configure routers from canvas cards' -1`.

Registered router cards contain Connection, Access, and Sources.
They reuse the Studio draft, preview, save, and recovery controllers.
Source switches keep the complete policy set. Table chips name source tables.
The browser proves different read/write usernames and access-before-policy save order.
Version 1 uses default read credentials. Enabled policy writes stay blocked.
An explicit profile can store WAN address-list write scope.

The connection draft survives zoom. Pending work blocks close. Close clears credential input.
Preview retains hidden card controllers and places controls in the canvas frame.
Edit source draft and Load saved topology both pass.

Owned files:

- `crates/web-ui/src/router_form.rs`, `topology_canvas.rs`, and `topology_canvas_model.rs`.
- `crates/web-ui/src/topology_router_cards.rs`, `topology_source_editor.rs`,
  `topology_studio.rs`, and `topology_studio_model.rs`.
- `crates/web-ui/style.css`.
- `tools/frontend/studio-router-card-check.cjs` and `studio-preview-check.cjs`.
- The C2 plan, evidence, this packet, and project notes.

Checks:

- PASS: `cargo test --locked -p web-ui`: 113 passed, zero failed.
- PASS: `cargo clippy --locked -p web-ui --all-targets -- -D warnings`.
- PASS: `cargo clippy --locked -p web-ui --target wasm32-unknown-unknown -- -D warnings`.
- PASS: `cargo fmt --all --check` and `git diff --check`.
- PASS across the gate and focused reruns: `CHECKS='studio-router-card-check studio-preview-check studio-add-card-check studio-card-host-check topology-canvas-check studio-shell-check studio-shell-edge-check studio-router-check routers-check topology-initialization-check studio-apply-check studio-apply-edge-check studio-apply-review-check' STAGES=browser tools/frontend/check-all.sh`.
- Both builds passed. Twelve checks passed in `/tmp/lqosync-checks.2sODUu/`.
  The corrected preview check passed in `/tmp/lqosync-checks.74fqE8/`.
  The final C2 layout/evidence check passed in `/tmp/lqosync-checks.nG0hKQ/`.
- Focused retry commands: `CHECKS=studio-preview-check STAGES=browser tools/frontend/check-all.sh`
  and `CHECKS=studio-router-card-check STAGES=browser tools/frontend/check-all.sh`.

Evidence: `docs/frontend/evidence/topology-studio-canvas-cards/c2/`.
The seven screenshots cover Connection, Access, three Sources widths, and dark/light themes.
The evidence README records the initial test-adapter failures and their corrections.

Remaining gaps: C3–C7, owner screenshot review, and real service integration.
Next: C3, Discover and tray. No new backend contract is required for C2.
Phase 2 read-profile support, more write scopes, and the unpin rule remain separate owner decisions.
No backend, contract, fixture source, router, or production service changed.
No push or deploy occurred.

## C3 return packet

Status: C3 complete. C4–C7 remain unfinished.
Timestamp: 2026-11-25T06:37:33+08:00 (Asia/Manila). Last agent: Codex.
Branch: `lqosync3`. Worktree: `/home/pi/LQoSync3.0`.
Base: `46f8718`. Head: the C3 commit that adds this packet.
Resolve its hash with `git log --format=%H --grep='discover router resources from canvas cards' -1`.

Discover and the tray use the current collect/recovery controller.
Collection uses enabled, distinct source types and refreshes cached WAN evidence.
The tray retains partial, failed, unrequested, and stale table states.
WAN rows show route/interface facts and pin/ignore controls when both required capabilities exist.
Pin, ignore, and clear send `wan.candidate_set` with digest and registry revision guards.

The draft vault retains unknown WAN and collect/evaluate requests across card close.
Recovery queries the original operation before a possible resubmission.
Pending WAN decisions block configuration saves. Actor changes clear recovery entries.
The saved-receipt validator confirms WAN decision revisions.

Each uncreated pin has a dashed world card with its router name.
The placement rule keeps it below existing first-column cards.
Collection status stays inside an open inline card. Preview remains in the canvas frame.
C3 creates no WAN node and changes no router settings.

Owned files:

- `crates/web-ui/src/main.rs`, `topology_discovery.rs`, and `topology_discovery_model.rs`.
- `crates/web-ui/src/topology_canvas.rs`, `topology_router_cards.rs`, and `topology_studio.rs`.
- `crates/web-ui/src/topology_studio_model.rs`, `topology_studio_preview.rs`, and `topology_studio_save.rs`.
- `crates/web-ui/style.css`.
- `tools/frontend/studio-discovery-card-check.cjs` and `studio-preview-check.cjs`.
- The C3 plan, evidence, this packet, and project notes, including the recovery knowledge note.

Checks:

- PASS: `cargo test --locked -p web-ui`: 119 passed, zero failed.
- PASS: `cargo clippy --locked -p web-ui --all-targets -- -D warnings`.
- PASS: `cargo clippy --locked -p web-ui --target wasm32-unknown-unknown -- -D warnings`.
- PASS: `cargo fmt --all --check` and `git diff --check`.
- PASS: `node --check tools/frontend/studio-discovery-card-check.cjs` and `node --check tools/frontend/studio-preview-check.cjs`.
- PASS: `CHECKS='studio-discovery-card-check studio-router-card-check studio-preview-check studio-add-card-check studio-card-host-check topology-canvas-check studio-shell-check studio-shell-edge-check studio-router-check routers-check topology-initialization-check studio-apply-check studio-apply-edge-check studio-apply-review-check' STAGES=browser tools/frontend/check-all.sh`.
  Both builds and all 14 checks passed in `/tmp/lqosync-checks.7in8rT/`.
- PASS after the rendered fixes: `CHECKS='studio-discovery-card-check studio-preview-check studio-router-card-check topology-canvas-check' STAGES=browser tools/frontend/check-all.sh`.
  Both builds and all four checks passed in `/tmp/lqosync-checks.igTKal/`.

Evidence: `docs/frontend/evidence/topology-studio-canvas-cards/c3/`.
Nine screenshots cover table states, two recovery cases, three widths, dark/light themes, and draft WAN placement.
The evidence README records the initial failures and the rendered fixes.

Remaining gaps: C4–C7, owner screenshot review, and real service integration.
Next: C4, WAN capacity and `wan.create`. Saved-WAN unpin stays disabled until its confirmation flow exists.
Final step by Claude Code (Codex stopped): old candidate tiles are replaced only for the same
classified router/interface. PASS: 120 UI tests, both Clippy runs, format, and
`studio-discovery-card-check studio-preview-check studio-router-card-check topology-canvas-check`
(both builds) in `/tmp/lqosync-checks.34ZreD/`.
No new backend contract is required for C3. The Phase 2 unpin rule remains a separate owner decision.
No backend, contract, fixture source, router, or production service changed.
No push or deploy occurred.

## C4 return packet

Status: C4 complete. C5–C7 remain unfinished.
Timestamp: 2026-11-25T08:51:19+08:00 (Asia/Manila). Last agent: Claude Code (Codex stopped after C3).
Branch: `lqosync3`. Worktree: `/home/pi/LQoSync3.0`. Base: `ab943f1`.
Head: the C4 commit that adds this packet.
Resolve its hash with `git log --format=%H --grep='create WANs from canvas cards' -1`.

A draft WAN card and an old candidate tile open an inline WAN card (`CanvasEditor::Wan`).
Fields: name, download and upload Mbps, download and upload factor percent.
The service accepts `wan.create` only for an interface of its last WAN read (`wan.discover`).
A Studio pin does not add the interface to that read. The card runs `ReadJob::Wan` for its
router when the interface is missing, then sends `wan.create` through the current edit queue.
The solid WAN card replaces the draft. The current node editor edits capacity and location.
Unpin of a saved WAN with cards below it shows the count and asks first.
The service clears only the classification. The WAN node and its children stay.

Owned files:

- `crates/web-ui/src/topology_canvas.rs`, `topology_canvas_model.rs`.
- `crates/web-ui/src/topology_discovery.rs`, `topology_discovery_model.rs`.
- `crates/web-ui/style.css`.
- `tools/frontend/studio-wan-card-check.cjs` (new) and `topology-canvas-check.cjs`.
- The C4 plan, evidence, this packet, and project notes.

Checks: see `docs/frontend/evidence/topology-studio-canvas-cards/c4/README.md`.
All PASS: 123 UI tests, both Clippy runs, format, whitespace, both builds, 15 browser checks.

Remaining gaps: C5–C7, owner screenshot review, and real service integration.
Not done in C4: a factor editor for a saved WAN (the node editor keeps the saved factor).
Phase 2 backend: none new. The unpin rule stays a separate owner decision.
No backend, contract, fixture source, router, or production service changed.
No push or deploy occurred.

## C5 return packet

Status: C5 complete. C6 and C7 remain unfinished.
Timestamp: 2026-11-25T09:17:12+08:00 (Asia/Manila). Last agent: Claude Code.
Branch: `lqosync3`. Worktree: `/home/pi/LQoSync3.0`. Base: `54dbe1b`.
Resolve the head with `git log --format=%H --grep='edit source rules from group cards' -1`.

Owner decision 2026-11-25: stay inside the service v1 limits. The v1 evaluator refuses a PPP
filter, a second enabled PPP policy, any rate order other than the configured order, and plan
bindings. So the group card does not show PPP rules for one profile, plan binding, or rate-order
edits. DHCP policies can filter on `lease.server`, so DHCP has "Own rules for this server".

Group card (`CanvasEditor::Group`, `GroupCard`, Studio `group` mode): source policy select,
read-only rate order, parent, capacity, and the DHCP split. Preview and Save use the Studio
controllers. The parent and capacity fields are shared components (`ParentField`, `CapacityFields`).

Owned files:

- `crates/web-ui/src/topology_group_model.rs` (new), `main.rs`.
- `crates/web-ui/src/topology_canvas.rs`, `topology_canvas_model.rs`, `topology_router_cards.rs`.
- `crates/web-ui/src/topology_studio.rs`, `topology_source_editor.rs`.
- `tools/frontend/studio-group-card-check.cjs` (new).
- The C5 plan, evidence, this packet, and project notes.

Checks: see `docs/frontend/evidence/topology-studio-canvas-cards/c5/README.md`. All PASS.

Phase 2 backend needs (each needs an owner go): PPP rules for one profile (filter and more
than one PPP policy), `ProfileMap` and `Fallback` in v1, rate-order edits, and DHCP server names
in the snapshot or source-config so the card can offer a list.
No backend, contract, fixture source, router, or production service changed. No push or deploy occurred.
