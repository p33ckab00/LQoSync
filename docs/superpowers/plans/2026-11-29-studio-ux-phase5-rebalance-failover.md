# Studio UX Phase 5: rebalance and WAN failover Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Automatic WAN failover in which shaping and routing move together (also for a card with one WAN link and for pinned subscribers), one Rebalance icon, a disabled down-WAN card, status and history lines, the WAN probe in legacy mode, the Sankey cosmetics, and the fix pass.

**Architecture:** The resolver stays the one decision for each placed subscriber. When none of the targets of a subscriber is below a WAN that is up, the resolver uses a temporary branch: a copy of the nodes below the down WAN, placed below a WAN that is up, in an evaluation catalog that is never saved. The aggregate step, the export, the preview, and the routing balance read that evaluation catalog, so the `via-` list follows the shaping. The WAN monitor saves its state, so a restart does not flap.

**Tech Stack:** Rust 2024 (lqosync3 service, web-gateway, web-contract), Leptos 0.8 / Wasm (web-ui), Playwright browser checks (`tools/frontend/*.cjs`).

**Spec:** `docs/superpowers/specs/2026-11-29-studio-ux-phase5-rebalance-failover-design.md` (approved 2026-11-29, commit ff3053ab).

## Global Constraints

- Moves of outputs happen only with `writer = "topology"` and `mode = "apply"`. With the legacy writer nothing moves; the status says "not moved (legacy writer)".
- The registry never contains a temporary node. A failover makes no registry revision. A saved assignment and a pin stay in the registry during a failover.
- Nobody moves only when no WAN is up (global rule). The failback hold time (`failback_secs`) and `auto_failback` keep their current meaning.
- Group, profile, and service of a subscriber never change by failover or Rebalance.
- With the WAN writer on, a temporary branch goes only below a WAN that has a `via-` list (`catalog.wan_list` is `Some`). With the WAN writer off, any WAN that is up.
- Distribution over the WANs that are up uses the allocation setting (count, capacity, quality), never random.
- Minimum commitments below a WAN that receives failover placements are scaled down to fit its ceiling; elsewhere a minimum conflict stays a conflict.
- UI copy, exact: "Down since 10:42" (card), "WAN1 down since 10:42 · 37 subscribers moved", "2 WANs down · 52 subscribers moved", "WAN1 down since 10:42 · not moved (legacy writer)", "Move 12 subscribers?", "Balanced", "Rebalanced · 12 subscribers WAN1 → WAN2", history "WAN1 down · 37 subscribers to WAN2", "WAN1 back · 37 subscribers returned".
- Persisted text (comments, docs, commits) in ASD-STE100 English. Commits end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Stage explicit paths only.
- Gate: `PLAYWRIGHT_MODULE=$HOME/.cache/lqosync-web-tools/node_modules/playwright CHROMIUM_PATH=$(ls -d $HOME/.cache/ms-playwright/chromium-1248/chrome-linux*/chrome|head -1) TRUNK=$HOME/.cache/lqosync-web-tools/bin/trunk BROWSER_TEST_PASSWORD=browser-test-pass-0001 STAGES="rust browser" tools/frontend/check-all.sh` (pulse-check SKIP is known).

## Review Focus

1. A WAN that comes back while subscribers sit in a temporary branch: after the hold time they return to their home, and the temporary nodes leave `network.json` in the same cycle (no orphan node with zero members).
2. Three WANs, one down: the moved subscribers split over the two that are up by the allocation setting, and each `via-` entry equals the WAN above its temporary or real node (no subscriber shaped under WAN2 and routed through WAN3).
3. A new subscriber that first appears while its only WAN is down: it is placed in the temporary branch, but the registry gets no assignment to a temporary ID.
4. A service restart during an outage: the down WAN stays excluded from the first cycle after the restart, before any probe sample arrives.
5. The manual Rebalance while one WAN is down: it never moves a subscriber onto the down WAN, and it does not release a WAN that is still down.

Each line has its test in the owning task (Tasks 1, 2, 3, 6).

---

### Task 1: WAN monitor: down time, saved state, safe release

**Files:**
- Modify: `src/topology_manager/wan_health.rs` (state machine, tests)
- Modify: `src/wan_monitor.rs` (`Handle`: save and load, `WanView`)

**Interfaces:**
- Produces: `WanStatus { state, quality, down_since: Option<u64> }` (`down_since`: Unix seconds when the WAN became `Unavailable`; kept through `Recovering` and `WaitingForRebalance`; `None` when available).
- Produces: `WanHealth::release_manual(&mut self)` — releases only a WAN in `waiting`. The automatic failback path in `observe` keeps its own release.
- Produces: `WanHealth::saved(&self) -> Option<SavedWan>` and `WanHealth::restore(&mut self, s: SavedWan)`; `SavedWan { down_since: u64, waiting: bool }` (serde).
- Produces: `wan_monitor::STATE_FILE: &str = "wan-state.json"`; `Handle::save_state(&self)` after each probe tick, `Handle::load_state(&self)` in `Handle::new` callers (`main.rs` after `new`).
- Produces: `WanView.down_since: Option<u64>`.

- [ ] **Step 1: Write the failing tests** in `wan_health.rs` tests:
  - `down_since_is_the_time_the_wan_became_unavailable`: samples bad from t=0, move delay passes at t=move_after+1 → `status(now).down_since == Some(move_after + 1)`; a good sample (Recovering) keeps the same `down_since`; after release → `None`.
  - `a_manual_release_keeps_a_wan_that_is_still_down`: auto_failback on, WAN unavailable with bad samples, `release_manual()` → state stays `Unavailable`.
  - `a_manual_release_frees_a_waiting_wan`: auto_failback off, recovered for failback time → `WaitingForRebalance`; `release_manual()` → `Up`.
  - `a_restored_down_wan_stays_unavailable_before_the_first_sample`: `restore(SavedWan{down_since:5, waiting:false})`, no samples → `status(10).state == Unavailable`, `down_since == Some(5)`.
  - `a_restored_down_wan_needs_the_hold_time`: after restore, good samples for less than `failback` → `Recovering`; after `failback` with auto on → `Up`.
  - In `wan_monitor.rs` tests: `the_state_file_survives_a_new_handle` (save, new Handle on the same state dir, load → snapshot has `Unavailable` with the same `down_since`).
- [ ] **Step 2: Run** `cargo test -p lqosync3 --lib wan_` — Expected: FAIL (no `down_since`, no `release_manual`, no `restore`).
- [ ] **Step 3: Implement.** Add `down_since: Option<u64>` and `restored: bool` to `WanHealth`. Set `down_since` when `unavailable` becomes true; clear it in the release. `status()`: when `restored` and the samples are not fresh, return `Unavailable` (or `WaitingForRebalance` when `waiting`) with `quality: None`; the first sample clears `restored`. `release_manual` releases only when `waiting`. `release_waiting` in `Handle` calls `release_manual`. Save with `crate::files::write_private`; a missing or damaged file loads as empty (no error). Fill `WanView.down_since`.
- [ ] **Step 4: Run** `cargo test -p lqosync3 --lib wan_` — Expected: PASS.
- [ ] **Step 5: Commit** `src/topology_manager/wan_health.rs src/wan_monitor.rs src/main.rs` — `feat(wan): keep the down time and the WAN state over a restart`.

### Task 2: Resolver: temporary branch and the global failover rule

**Files:**
- Create: `src/topology_manager/failover.rs` (evaluation catalog builder)
- Modify: `src/topology_manager/resolver.rs` (`resolve`, `Index::prepare` failover set, pins)
- Modify: `src/topology_manager/mod.rs`
- Test: `src/topology_manager/resolver_tests.rs`, `src/topology_manager/failover.rs` (unit tests)

**Interfaces:**
- Consumes: `WanSnapshot`, `WanStatus::excluded()` (Task 1 unchanged).
- Produces: `failover::TEMP_MARK: &str = "~via~"`; `failover::temp_id(node_id: &str, wan_id: &str) -> String` = `format!("{node_id}~via~{wan_id}")`; `failover::is_temp(id: &str) -> bool`; `failover::origin_of(id: &str) -> &str` (the original node ID).
- Produces: `failover::evaluation_catalog(c: &TopologyCatalog, wan: &WanSnapshot, routable: Option<&BTreeSet<String>>) -> TopologyCatalog` — for each WAN that is excluded and each WAN that is up (and in `routable` when `Some`), a copy of every node below the excluded WAN with `temp_id` IDs, parents mapped to copies, the top copy's parent = the up WAN. Without an excluded WAN or without an up WAN, it returns `c.clone()`.
- Produces: `PlacementResolution.catalog: TopologyCatalog` — the evaluation catalog that the placements use. `Placement.temporary: bool` — true when `target_id` is a temporary node.
- Produces: `Reconciliation.routable_wans: Option<BTreeSet<String>>` (set by the runner in Task 3; `None` in tests = every up WAN).

- [ ] **Step 1: Write the failing tests** in `resolver_tests.rs`:
  - `one_wan_link_and_that_wan_down_uses_a_temporary_branch`: a group with one instance below `wan1`, `wan1` Unavailable, `wan2` Up → `placements[0].target_id == Some(temp_id(group, "wan2"))`, `temporary == true`, `home == Some(group)`; candidate assignment stays `group`; `candidate.catalog` has no node with `is_temp`.
  - `a_real_instance_on_an_up_wan_wins_over_a_temporary_one`: group with instances below wan1 and wan2, wan1 down → target is the wan2 instance, `temporary == false` (today's behavior kept).
  - `three_wans_one_down_splits_by_count`: 4 subscribers below wan1 only, wan1 down, wan2 and wan3 up, count mode → 2 on `temp_id(g,"wan2")`, 2 on `temp_id(g,"wan3")`.
  - `nobody_moves_only_when_no_wan_is_up`: all WANs Unavailable → target stays the home node, `temporary == false`.
  - `a_pinned_subscriber_leaves_a_down_wan`: pin to a node below wan1, wan1 down → target is `temp_id(pin, "wan2")`; registry pin unchanged.
  - `a_new_subscriber_on_a_down_wan_gets_no_saved_temporary_assignment` (Review Focus 3): no saved assignment, only WAN down → placed on a temporary node; candidate assignment is `None` or a real node ID, never `is_temp`.
  - `a_router_set_below_a_down_wan_moves_as_a_branch`: an automatic router set (router node + child) below wan1, wan1 down → target is the copy of the child, and the copy's parent is the copy of the router node below wan2.
  - `the_wan_coming_back_returns_the_home` (Review Focus 1, resolver part): after the WAN is Up, the target is the home, `temporary == false`, and no placement uses a temporary ID.
  - `routable_wans_limit_the_temporary_branch`: `routable_wans = Some({"wan3"})`, wan1 down → only `temp_id(g,"wan3")` is used.
- [ ] **Step 2: Run** `cargo test -p lqosync3 --lib resolver_tests` — Expected: FAIL (no `failover` module, no `temporary`).
- [ ] **Step 3: Implement.** `resolve` builds `failover::evaluation_catalog(registry catalog, &collection.wan, collection.routable_wans.as_ref())` and builds the `Index` on it. In `prepare`, a temporary target is eligible only when no real eligible target is available; a pin to an excluded node maps to its temporary copies (strict pin rule otherwise unchanged). A temporary placement never writes its ID into the candidate assignment: keep the saved assignment (`home`), or no assignment for a new subscriber. Replace the per-subscriber "nobody moves" with: if no WAN is up, the excluded set is empty.
- [ ] **Step 4: Run** `cargo test -p lqosync3 --lib resolver` — Expected: PASS, and the existing resolver tests still pass.
- [ ] **Step 5: Commit** `src/topology_manager/failover.rs src/topology_manager/resolver.rs src/topology_manager/resolver_tests.rs src/topology_manager/mod.rs` (plus every struct literal that gains a field) — `feat(topology): move a subscriber off a down WAN through a temporary branch`.

### Task 3: Evaluation catalog through aggregate, export, preview, and routing; minimum scaling

**Files:**
- Modify: `src/topology_manager/aggregate.rs`, `src/topology_manager/publication.rs`, `src/topology_manager/preview.rs`, `src/topology_manager/routing_balance.rs` (callers), `src/runner.rs` (`wanted_lists`, `reconcile` input `routable_wans`)
- Test: `src/topology_manager/publication_tests.rs`, `src/topology_manager/aggregate` tests, `src/runner/tests/canvas_shadow.rs`

**Interfaces:**
- Consumes: `PlacementResolution.catalog`, `Placement.temporary`, `failover::is_temp`, `failover::origin_of` (Task 2).
- Produces: `AggregateResolution.catalog: TopologyCatalog` (the evaluation catalog); `PreparedPair::catalog()` returns it. `PreparedPair::candidate()` stays the registry candidate.
- Produces: in `aggregate::evaluate`, nodes below a WAN that has at least one `temporary` placement or one placement with `home` get scaled minimums (each minimum × ceiling ÷ required sum, rounded down to whole bps) instead of `MinimumBelowDescendants` / `MinimumExceedsCeiling`.
- Produces: the aggregate check "placement equals candidate assignment" accepts `temporary` placements with `assignment == home`.
- Produces: the runner sets `Reconciliation.routable_wans` to the WAN nodes with a `via-` list when `[wan_writer] enabled`, else `None`.

- [ ] **Step 1: Write the failing tests:**
  - `publication_tests::a_temporary_branch_is_exported_below_the_up_wan`: wan1 down, one-link group → `network.json` has the group copy below WAN2 with the moved circuits, and `ShapedDevices.csv` `Parent Node` is the copy's label; the label contains the group name and the WAN name and is unique.
  - `publication_tests::no_temporary_node_after_the_failback` (Review Focus 1): the WAN back up → no label of a copy in `network.json`.
  - `aggregate` test `failover_scales_minimums_to_fit_the_up_wan`: minimums that sum above wan2's ceiling, with temporary placements below wan2 → no conflict, sum of exported minimums ≤ ceiling; `the_same_minimums_without_a_failover_are_a_conflict`.
  - `canvas_shadow::routing_follows_a_temporary_branch` (Review Focus 2): three WANs, wan1 down, WAN writer on → each moved subscriber's `via-` entry equals the WAN above its placement.
- [ ] **Step 2: Run** `cargo test -p lqosync3 --lib -- publication_tests aggregate canvas_shadow` — Expected: FAIL.
- [ ] **Step 3: Implement.** Thread the evaluation catalog: `aggregate::evaluate` reads `input.catalog` (not `candidate.catalog`); `publication::prepare_with_static` and `preview` read the pair catalog; `wanted_lists` passes `pair.catalog()` (already) — now it has the copies, so `demands` finds the linked WAN. The node label of a copy: `"{original label} via {WAN name}"`.
- [ ] **Step 4: Run** `cargo test -p lqosync3 --lib` — Expected: PASS (full suite).
- [ ] **Step 5: Commit** the touched files — `feat(topology): export and route the temporary branch, scale minimums on failover`.

### Task 4: WAN probe in legacy mode

**Files:**
- Modify: `src/runner.rs` (`publish_web_view` or the legacy cycle path)
- Test: `src/runner/tests/canvas_shadow.rs`

**Interfaces:**
- Consumes: `wan_monitor::probes_of`, `Handle::set_wans`.
- Produces: with `writer = "legacy"`, each cycle gives the WAN monitor the WAN nodes of the registry; placement does not change.

- [ ] **Step 1: Write the failing test** `legacy_writer_gives_the_wan_monitor_its_wans`: legacy writer, registry with two WAN nodes, one cycle → the monitor `view(now)` has both WAN IDs; the published legacy files are unchanged.
- [ ] **Step 2: Run** `cargo test -p lqosync3 --lib legacy_writer_gives` — Expected: FAIL.
- [ ] **Step 3: Implement** the `set_wans` call on the legacy path, read-only on the registry (`api_document`), once per cycle.
- [ ] **Step 4: Run** — Expected: PASS.
- [ ] **Step 5: Commit** — `feat(wan): probe the WANs also with the legacy writer`.

### Task 5: View: down time, moved count, events in the history

**Files:**
- Modify: `crates/web-contract/src/topology.rs` (`WanHealthView.down_since`, `WanHealthView.moved`)
- Create: `src/topology_manager/wan_events.rs`
- Modify: `src/topology_manager/web_view.rs`, `src/runner.rs` (`route`, `routing_rebalance`)
- Test: `src/topology_manager/web_view_tests.rs`, `src/topology_manager/wan_events.rs`

**Interfaces:**
- Consumes: `WanView.down_since` (Task 1); `RoutingState.reasons` (Phase 4B).
- Produces: `WanHealthView { state, quality_percent, error, down_since: Option<u64>, moved: u64 }` (serde default for both new fields). `moved` = subscribers whose saved WAN reason is `failover` with `from` = this WAN.
- Produces: `wan_events::FILE = "wan-events.json"`, `wan_events::MAX = 100`; `pub struct WanEvent { at: u64, text: String }`; `wan_events::record(dir, events: &[WanEvent])` (append, keep the last 100); `wan_events::load(dir) -> Vec<WanEvent>`; `wan_events::from_reasons(previous: &RoutingState, next: &RoutingState, name: &dyn Fn(&str) -> String, now: u64) -> Vec<WanEvent>` — one event per (kind, from, to) group: failover "WAN1 down · 37 subscribers to WAN2", failback "WAN1 back · 37 subscribers returned", rebalance "Rebalanced · 12 subscribers WAN1 → WAN2".
- Produces: the view history lists these events as `WebChange { actor: "service", state: "saved", change: text, .. }`, newest first, merged with the edit records.

- [ ] **Step 1: Write the failing tests:** `wan_events::events_group_moves_by_wan_pair` (37 failovers wan1→wan2 → one text "WAN1 down · 37 subscribers to WAN2"); `wan_events::the_file_keeps_the_last_100`; `web_view_tests::a_down_wan_shows_its_time_and_moved_count`; `web_view_tests::service_events_join_the_history`.
- [ ] **Step 2: Run** `cargo test -p lqosync3 --lib -- wan_events web_view` — Expected: FAIL.
- [ ] **Step 3: Implement.** `route()` and `routing_rebalance(apply = true)` call `from_reasons` and `record` when the reasons change. `web_view` fills `down_since` and `moved`, and merges the events.
- [ ] **Step 4: Run** — Expected: PASS.
- [ ] **Step 5: Commit** — `feat(topology): show the WAN down time, the moved count, and service events`.

### Task 6: One Rebalance action

**Files:**
- Modify: `crates/web-contract/src/topology.rs` (`BuilderEdit::WanRebalance { apply: bool }`, serde `"wan.rebalance"`)
- Modify: `src/topology_manager/edits.rs` (`Edit::WanRebalance`), `src/runner.rs` (`api_edit_apply`)
- Test: `src/runner/tests/canvas_shadow.rs`

**Interfaces:**
- Consumes: `Handle::release_waiting` → `release_manual` (Task 1).
- Produces: `wan.rebalance` with `apply: false` returns `{"moves": N, "pairs": [["wan1","wan2",12], …]}` and changes nothing; with `apply: true` it runs the group rebalance (`Edit::Rebalance { source_id: None }` when at least one group has two instances; else skipped, no error), `routing_rebalance(apply: true)`, and `release_waiting`, then returns the same shape with the moves done.

- [ ] **Step 1: Write the failing tests:** `wan_rebalance_dry_run_counts_and_changes_nothing`; `wan_rebalance_moves_groups_and_routing_in_one_call`; `wan_rebalance_never_moves_onto_a_down_wan` (Review Focus 5); `wan_rebalance_keeps_a_down_wan_down` (Review Focus 5); `wan_rebalance_with_single_instance_groups_does_not_fail`.
- [ ] **Step 2: Run** `cargo test -p lqosync3 --lib wan_rebalance` — Expected: FAIL.
- [ ] **Step 3: Implement** in `api_edit_apply`, like `RoutingRebalance` today. The group rebalance proposal uses the current WAN snapshot (check that `reconcile_for` passes it; if not, pass it).
- [ ] **Step 4: Run** — Expected: PASS.
- [ ] **Step 5: Commit** — `feat(topology): one Rebalance action for groups, routing, and waiting WANs`.

### Task 7: Canvas: Rebalance icon, disabled down WAN, status line

**Files:**
- Modify: `crates/web-ui/src/topology_canvas.rs` (toolbar icon; remove "Rebalance all sources", "Rebalance <group>", "Rebalance routing", "Return subscribers to recovered WANs" and their help text), `crates/web-ui/src/topology_canvas_model.rs` (`status_parts` warning text), `crates/web-ui/src/sankey.rs` (down WAN card has no outgoing ribbon), `crates/web-ui/style.css`
- Modify: `crates/web-gateway/examples/browser_fixture.rs` (one WAN `unavailable` with `down_since` and `moved`, events in history)
- Modify: `tools/frontend/` checks that used the removed buttons; Create: `tools/frontend/studio-failover-check.cjs` (and add it to `check-all.sh`)

**Interfaces:**
- Consumes: `WanHealthView.down_since`, `.moved` (Task 5); `BuilderEdit::WanRebalance` (Task 6).
- Produces: `topology_canvas_model::down_line(s: &TopologySummary, clock: &dyn Fn(u64) -> String) -> Option<String>` with the exact copy of the Global Constraints ("· not moved (legacy writer)" when `writer == "legacy"`).

- [ ] **Step 1: Write the failing tests:** model unit tests `down_line_one_wan`, `down_line_two_wans`, `down_line_legacy_writer`; browser `studio-failover-check.cjs`: the down WAN card has `data-state="unavailable"`, class `wan-down`, text "Down since HH:MM", and no ribbon with `data-from` = that card; the status says "WAN North down since HH:MM · N subscribers moved"; the Rebalance icon (`aria-label="Rebalance"`) first click shows "Move N subscribers?", second click sends `wan.rebalance` `apply: true` (route intercept) and the status then shows "Rebalanced · 12 subscribers WAN North → WAN South" from the reply; with 0 moves it is disabled with title "Balanced"; the four old buttons are absent; the history lists "WAN North down · …".
- [ ] **Step 2: Run** the model tests and the browser check — Expected: FAIL.
- [ ] **Step 3: Implement.** Disabled look: dotted 2px border, transparent fill, opacity 0.55, in both themes; text equivalent `aria-label` includes the state and the moved count. Recovering and waiting WANs use the same look with "Recovering" / "Waiting for Rebalance".
- [ ] **Step 4: Run** the gate — Expected: all PASS except the known pulse-check SKIP.
- [ ] **Step 5: Commit** — `feat(web-ui): one Rebalance icon and a disabled down WAN card`.

### Task 8: Sankey cosmetics

**Files:**
- Modify: `crates/web-ui/src/sankey.rs` (`layout`: centered live band; new `lit(i: &Input, s: &Sankey, card: &str) -> HashSet<usize>`), `crates/web-ui/src/topology_canvas.rs` (`active` uses `lit`)
- Test: `crates/web-ui/src/sankey.rs` tests, `tools/frontend/topology-canvas-check.cjs` (or the Sankey check that covers selection)

**Interfaces:**
- Produces: `Ribbon.d_live` drawn with a top offset `(h - live_h) / 2` (the shape closure gets an offset parameter).
- Produces: `sankey::lit(o: &Sankey, card: &str) -> HashSet<usize>` — indexes into `o.ribbons`: every ribbon on a path up to a Core/WAN card and down to a Service card through `card`, limited to the WAN streams (`Ribbon.wan`) that enter or leave `card`.

- [ ] **Step 1: Write the failing tests:** `live_band_is_centered_in_its_ribbon` (the live path's first point y = ribbon top + (h − live_h)/2); `a_selected_middle_card_lights_up_and_down` (select a Distro card → the WAN→LibreQoS, LibreQoS→Distro, Distro→Profile, Profile→Service ribbons of its WAN are in `lit`; a ribbon of another distro is not); `a_selected_wan_lights_only_its_streams`. Browser: select the Distro card → ribbons up to the WAN and down to the Service cards have class `active`.
- [ ] **Step 2: Run** `cargo test -p web-ui sankey` — Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the tests and the gate — Expected: PASS.
- [ ] **Step 5: Commit** — `feat(web-ui): center the live band and light the whole path of a card`.

### Task 9: Overlay fix pass

**Files:** `crates/web-ui/src/topology_canvas.rs`, `crates/web-ui/src/topology_cards.rs` or the file that renders the card head and the step panels (find by the class names), `crates/web-ui/style.css`; browser checks in `tools/frontend/`.

Fixes (spec section 9, items 1–5): WAN card head badges and cog no longer cover the name (the name keeps at least 8 characters visible at the default zoom); at 1280×720 the toolbar does not cover the Revision pill; the LibreQoS step panel has one close button; the stream details popover does not cover the next group card (it opens beside the stream, inside the canvas); the Core card editor keeps the Core card in view.

- [ ] **Step 1: Write the failing browser assertions** (one per fix) in the check that already opens each element: bounding boxes of name vs badge/cog do not overlap; toolbar box vs Revision pill box do not overlap at 1280×720; `getByRole('button',{name:'Close'})` count is 1 in the LibreQoS panel; popover box vs next group card box do not overlap; after opening the Core editor, the Core card box is inside the viewport.
- [ ] **Step 2: Run** the gate with `CHECKS=` set to those checks — Expected: FAIL.
- [ ] **Step 3: Implement** the CSS and layout fixes.
- [ ] **Step 4: Run** the gate — Expected: PASS.
- [ ] **Step 5: Commit** — `fix(web-ui): the overlay fix pass`.

### Task 10: Open minors of Phases 1 and 2, and the release fix check

**Files:** per item (spec section 9, items 6–10): `crates/web-ui/src/topology_canvas.rs` (status details close on a click outside), `src/topology_manager/topology_cycle.rs` (~415-521, restored preview stale flag), `src/runner.rs` (`load_last_good_preview`: match the snapshot by revision and registry identity), `crates/web-ui/src/` router card Discover ("Show" moves to the card; empty text for a known router that is not collected: "This router is not collected yet. Refresh observations.").

- [ ] **Step 1: Write the failing tests:** Rust `a_restored_preview_after_a_later_publish_is_not_stale`; `a_recreated_registry_at_the_same_revision_does_not_match_the_snapshot`; browser: click outside the status details closes them; "Show" in a router card Discover section focuses the card; the empty text for a known router.
- [ ] **Step 2: Run** — Expected: FAIL.
- [ ] **Step 3: Implement.** For the registry identity, use a value the registry already has (for example its creation data or an export ownership ID); if none exists, rule in the ledger and use the registry file's first revision time.
- [ ] **Step 4: Run** the full gate — Expected: PASS.
- [ ] **Step 5: Commit** — `fix: close the open Phase 1 and 2 minors`.
