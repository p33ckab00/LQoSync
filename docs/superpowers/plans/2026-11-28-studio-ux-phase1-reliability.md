# Studio UX Phase 1 (reliability) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The Topology Studio canvas shows the last good topology after a service restart, and one status chip tells what is saved, what is applied, and what is live.

**Architecture:** The service keeps the last good preview (`state: "ok"`) in memory and in `topology-manager/preview.json`, and loads it once after a restart. The web view uses it for display only, marked `restored`, until a new preview replaces it; edits, pins, and plans keep using only the live `last_preview`. The view also names the LibreQoS output target. The web UI derives three status parts (Configuration, Output, Runtime) from the summary in a pure model function and shows one chip with a details popover in place of the "Saved rev", "Applied rev / Not applied", and live chips.

**Tech Stack:** Rust 2024, serde, Leptos/Wasm web UI, the existing runner test environment.

**Spec:** `docs/superpowers/specs/2026-11-25-topology-studio-ux-consolidation-design.md` (approved 2026-11-28), sections 2 (goals 2 and 3), 4 (anti-goals), 7.4, 8 (rows 1, 2, 6), and 9 step 1.

## Global Constraints

- Keep the current controllers, contracts, and edit queue. Move views, not logic. New contract fields are `#[serde(default)]` so an older cache still parses.
- Show no value that the service did not send.
- The chip never hides a partial failure (spec 7.4).
- The status shows "Not publishing" while the legacy writer is active (anti-goal: never "Applied" while the Studio publishes nothing).
- A restored preview is for display only. It never feeds `api_edit`, pins, plans, or the routing balance.
- Only a preview with `state: "ok"` becomes the last good preview. A conflict preview still shows while it is the live preview, as today.
- Cache writes use `crate::files::write_private` (mode 0600), like `wan-discovery.json`.
- Text in the UI: Mbps/Gbps, no internal text ("Version 1 reads…" stays out).
- Shared worktree: stage explicit paths only.

## Chip rules (exact copy; first match wins, spec 7.4)

| # | Condition | Chip text | `data-state` |
|---|---|---|---|
| 1 | `publication.failed`, or `publication.phase` in `write_failed`, `apply_failed`, `verify_timeout`, `interrupted`; or `wan_lists.state == "failed"` | `Failed · shaping write` or `Failed · routing lists` (both: `Failed · shaping write and routing lists`) | `bad` |
| 2 | `writer != "topology"` | `Not publishing · legacy writer` (writer `unknown`: `Not publishing · writer unknown`) | `warn` |
| 2b | `writer == "topology"` and `mode != "apply"` | `Not publishing · <mode> mode` | `warn` |
| 3 | `publication.phase` in `intent`, `pending`, `import_confirmed` | `Applying · rev <policy_revision>` | `warn` |
| 4 | Configuration is `Draft`, `Saving`, or `Invalid` | `Draft changes`, `Saving…`, or `Not saved` | `warn` (`Invalid`: `bad`) |
| 5 | `publication.phase == "applied"` | `Applied · rev <policy_revision> · <output_target> · <age>` | `ok` |
| 6 | Rule 5 and Runtime is not `Healthy` | Rule 5 text + ` · <runtime warning>` | `warn` |
| — | none of the above | `No write yet` | `muted` |

`<age>`: `now - publication.updated` as `12s ago`, `4 min ago`, `3 h ago`. `<output_target>` is omitted when `None`.

Parts (shown in the popover, one line each):

- **Configuration:** `Invalid` (the last save was refused) > `Saving` (the edit queue drains) > `Draft` (an inline card editor is open) > `Committed` (writer topology, mode apply, and `registry_revision` differs from the applied `policy_revision`) > `Clean`.
- **Output:** `Failed` (rule 1) > `Not publishing (legacy writer)` / `Not publishing (<mode> mode)` > `Applying` > `Queued` (writer topology, mode apply, saved revision not yet applied) > `Applied` > `No write yet`.
- **Runtime:** `Stale` (`now > updated + fresh_for`) > `Degraded` (a WAN node `wan_health.state` is `unavailable` or `degraded`, or a `collection` router is not `ok`) > `Unknown` (`observed` is `None`) > `Healthy`. The runtime warning for rule 6: `<WAN name> down` for the first unavailable WAN (`<n> WANs down` for more), else `router read failed`, else `view stale`.

---

### Task 1: Contract fields

**Files:**
- Modify: `crates/web-contract/src/topology.rs` (`Observed`, `TopologyView`, `TopologySummary`)
- Modify: `crates/web-gateway/src/topology.rs:98` (`summary` copies the new field)
- Test: in `crates/web-contract/src/topology.rs` tests (create a `#[cfg(test)] mod tests` if none) and `crates/web-gateway/src/topology.rs` tests

**Interfaces:**
- Produces: `Observed.restored: bool` (`#[serde(default)]`; doc: "The preview is from before the last service restart. Display only."), `TopologyView.output_target: Option<String>` and `TopologySummary.output_target: Option<String>` (`#[serde(default)]`; doc: "`v2_pair`, `v3_pair`, or `v3_network`. `None`: not detected.").

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn an_older_view_without_the_new_fields_still_parses() {
    // A TopologyView JSON written before this change (no "restored", no "output_target").
    let v: TopologyView = serde_json::from_value(old_view_json()).unwrap();
    assert_eq!(v.output_target, None);
    assert!(!v.observed.unwrap().restored);
}
```

```rust
#[test]
fn the_summary_names_the_output_target() {
    let mut v = view();             // the existing gateway test fixture
    v.output_target = Some("v3_pair".into());
    assert_eq!(summary(&v).output_target.as_deref(), Some("v3_pair"));
}
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p web-contract && cargo test -p web-gateway topology`
Expected: FAIL (no field `output_target` / `restored`).

- [ ] **Step 3: Add the fields and the copy in `summary`**

Fix every struct literal of `Observed`, `TopologyView`, and `TopologySummary` that the compiler names (`restored: false`, `output_target: None`).

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p web-contract -p web-gateway && cargo test -p web-ui --no-run`
Expected: all passed; web-ui compiles.

- [ ] **Step 5: Commit**

```bash
git add crates/web-contract/src/topology.rs crates/web-gateway/src/topology.rs <other files the compiler named>
git commit -m "feat(web): add restored preview and output target to the topology view"
```

---

### Task 2: Durable last good preview and the output target

**Files:**
- Modify: `src/runner.rs:120-130` (Runner fields), `:295-300` (init), `:726-780` (`publish_web_view`), `:1763-1831` (`api_preview_refresh`)
- Modify: `src/runner/topology_cycle.rs:510` (the cycle preview)
- Modify: `src/topology_manager/web_view.rs:17-80` (`Input`, `project`)
- Modify: `src/topology_manager/web_view_tests.rs:179-200` (`input` helper) and `src/topology_manager/source_studio/evaluate.rs:938` (`Input` literal)
- Test: `src/runner/tests/api.rs` (module `preview`), `src/topology_manager/web_view_tests.rs`

**Interfaces:**
- Consumes: Task 1 fields.
- Produces (runner, private to `runner` and its tests):
  - `const PREVIEW_FILE: &str = "topology-manager/preview.json";`
  - field `last_good_preview: Option<serde_json::Value>`, field `last_good_restored: bool`, field `last_good_loaded: bool`
  - `fn remember_preview(&mut self, value: &serde_json::Value)` — when `value["state"] == "ok"`: set `last_good_preview`, `last_good_restored = false`, write the file (one `eprintln!` warning on failure, the cycle continues).
  - `fn load_last_good_preview(&mut self)` — once per process (`last_good_loaded`): read and parse the file; a missing or invalid file leaves `None`; a loaded preview sets `last_good_restored = true`.
- Produces (web view): `Input.preview_restored: bool` (true when `preview` is the restored one), `Input.output_target: Option<&'a str>`.

- [ ] **Step 1: Write the failing tests** (in `src/runner/tests/api.rs`, module `preview`, using `shadow_with_policy` and `web_view`)

```rust
#[tokio::test]
async fn a_restart_keeps_the_last_good_preview_in_the_view() {
    let e = env();
    let mut r = shadow_with_policy(&e).await;
    let v = r.api_preview_refresh().await.unwrap();
    assert!(e.state.join("topology-manager/preview.json").exists());
    let mut again = runner(&e, r.cfg.clone());
    again.lock().unwrap();
    again.publish_web_view(v["collected_at"].as_u64().unwrap() + 60);
    let view = web_view(&e);
    let observed = view.observed.expect("a restored preview");
    assert!(observed.restored);
    assert_eq!(view.nodes.len(), 4);
    assert!(view.nodes.iter().any(|n| n.calculated_mbps.is_some()));
    // Display only: edits, pins, and plans still see no preview.
    assert_eq!(again.api_preview_get().unwrap(), Value::Null);
    // A new preview replaces the restored one.
    again.api_preview_refresh().await.unwrap();
    assert!(!web_view(&e).observed.unwrap().restored);
}

#[tokio::test]
async fn a_garbage_preview_file_is_ignored() {
    let e = env();
    let r = shadow_with_policy(&e).await;
    std::fs::write(e.state.join("topology-manager/preview.json"), b"{not json").unwrap();
    let mut again = runner(&e, r.cfg.clone());
    again.lock().unwrap();
    again.publish_web_view(1_000);
    assert!(web_view(&e).observed.is_none());
}

#[tokio::test]
async fn a_restored_preview_of_an_older_registry_is_stale() {
    // Refresh (revision 1), commit a new policy revision, restart, publish:
    // observed.restored && observed.stale; the view nodes are the registry nodes.
}

#[tokio::test]
async fn a_conflict_preview_does_not_replace_the_last_good_one() {
    // Refresh ok (file written), then make a duplicate MAC (as in
    // preview_with_a_duplicate_mac_is_a_conflict_state) and refresh again:
    // the file still holds state "ok"; a restart shows the ok preview, restored.
}

#[tokio::test]
async fn the_view_names_the_output_target() {
    let e = env();
    let mut r = shadow_with_policy(&e).await;
    r.publish_web_view(1_000);
    let want = crate::detect::resolve(&r.cfg.libreqos).ok().map(|d| d.target);
    assert_eq!(web_view(&e).output_target.is_some(), want.is_some());
}
```

In `web_view_tests.rs`:

```rust
#[test]
fn a_restored_preview_is_marked() {
    let mut i = input(..);             // the existing helper with a preview
    i.preview_restored = true;
    assert!(project(&i).observed.unwrap().restored);
}
#[test]
fn the_output_target_is_copied() {
    let mut i = input(..);
    i.output_target = Some("v3_network");
    assert_eq!(project(&i).output_target.as_deref(), Some("v3_network"));
}
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test --lib -- runner::tests::api::preview web_view`
Expected: FAIL (fields and functions missing).

- [ ] **Step 3: Implement**

- Call `remember_preview(&value)` right after each `self.last_preview = Some(..)` (`api_preview_refresh`, and the cycle in `topology_cycle.rs`).
- `publish_web_view` calls `self.load_last_good_preview()` first, then passes `preview: self.last_preview.as_ref().or(self.last_good_preview.as_ref())` and `preview_restored: self.last_preview.is_none() && self.last_good_restored`.
- `output_target`: `crate::detect::resolve(&self.cfg.libreqos).ok().map(|d| ..)` with `V2Pair → "v2_pair"`, `V3Pair → "v3_pair"`, `V3Network → "v3_network"`, `Auto → None`. shortcut: `resolve` reads the dpkg status on each publish; cache it on the runner if publish runs more than once a cycle.
- `project` sets `Observed.restored` from `input.preview_restored` and copies `output_target`.
- Do not change `api_preview_get`, `api_edit`, `api_tree`, `rebalanced`, or `api_subscriber_plan`: they keep reading `last_preview` only.

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test --lib -- runner topology_manager`
Expected: all passed.

- [ ] **Step 5: Commit**

```bash
git add src/runner.rs src/runner/topology_cycle.rs src/runner/tests/api.rs src/topology_manager/web_view.rs src/topology_manager/web_view_tests.rs src/topology_manager/source_studio/evaluate.rs
git commit -m "feat(topology): keep the last good preview across a restart"
```

---

### Task 3: Status model

**Files:**
- Modify: `crates/web-ui/src/topology_canvas_model.rs` (new functions and tests)

**Interfaces:**
- Consumes: `TopologySummary` with the Task 1 fields.
- Produces:

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConfigState { Clean, Draft, Saving, Invalid }

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StatusParts {
    pub configuration: &'static str, // "Clean" | "Draft" | "Saving" | "Invalid" | "Committed"
    pub output: String,              // see "Chip rules": Output
    pub runtime: &'static str,       // "Healthy" | "Degraded" | "Stale" | "Unknown"
    pub runtime_warning: Option<String>,
}

pub(crate) fn status_parts(s: &TopologySummary, config: ConfigState, now: u64) -> StatusParts;
/// (text, data-state) by the chip rules table.
pub(crate) fn status_chip(s: &TopologySummary, parts: &StatusParts, now: u64) -> (String, &'static str);
pub(crate) fn age_text(seconds: u64) -> String; // "12s ago", "4 min ago", "3 h ago"
pub(crate) fn observed_notice(s: &TopologySummary, now: u64) -> Option<String>;
```

`observed_notice` text: restored → `Last observed <age>, before the service restart. Refresh observations for current data.`; `observed.stale` → `The saved configuration is newer than this snapshot. Refresh observations to see it.`; both → the two sentences joined by a space; else `None`.

- [ ] **Step 1: Write the failing tests** — one test per chip rule row (1, 2, 2b, 3, 4 ×3, 5, 6, none), using a summary builder `fn summary_with(writer, mode, phase: Option<&str>, policy_revision: Option<&str>) -> TopologySummary`:

```rust
#[test]
fn a_failure_wins_over_every_other_state() {
    let mut s = summary_with("topology", "apply", Some("write_failed"), Some("52"));
    s.wan_lists = Some(wan_lists("failed"));
    let p = status_parts(&s, ConfigState::Draft, 100);
    assert_eq!(status_chip(&s, &p, 100), ("Failed · shaping write and routing lists".into(), "bad"));
}
#[test]
fn the_legacy_writer_never_shows_applied() {
    let s = summary_with("legacy", "apply", Some("applied"), Some("52"));
    let p = status_parts(&s, ConfigState::Clean, 100);
    assert_eq!(status_chip(&s, &p, 100), ("Not publishing · legacy writer".into(), "warn"));
    assert_eq!(p.output, "Not publishing (legacy writer)");
}
#[test]
fn shadow_mode_is_not_publishing() { /* writer topology, mode shadow → "Not publishing · shadow mode" */ }
#[test]
fn a_running_write_is_applying() { /* phase pending, rev 53 → "Applying · rev 53" */ }
#[test]
fn draft_saving_and_refused_edits_show_before_applied() {
    // phase applied rev 52: Draft → ("Draft changes","warn"), Saving → ("Saving…","warn"),
    // Invalid → ("Not saved","bad").
}
#[test]
fn applied_names_revision_target_and_age() {
    let mut s = summary_with("topology", "apply", Some("applied"), Some("52"));
    s.output_target = Some("v3_pair".into());
    s.publication.as_mut().unwrap().updated = 100 - 240;
    let p = status_parts(&s, ConfigState::Clean, 100);
    assert_eq!(status_chip(&s, &p, 100), ("Applied · rev 52 · v3_pair · 4 min ago".into(), "ok"));
}
#[test]
fn a_down_wan_adds_a_runtime_warning() {
    // one WAN node "WAN1" with wan_health.state "unavailable":
    // ("Applied · rev 52 · v3_pair · 4 min ago · WAN1 down", "warn"); p.runtime == "Degraded".
}
#[test]
fn a_stale_view_is_stale_runtime() { /* updated 0, fresh_for 60, now 100 → runtime "Stale" */ }
#[test]
fn a_saved_revision_waiting_for_the_writer_is_committed_and_queued() {
    // writer topology, apply, registry_revision "53", applied policy_revision "52":
    // configuration "Committed", output "Queued".
}
#[test]
fn no_publication_is_no_write_yet() { /* topology/apply, publication None → ("No write yet","muted") */ }
#[test]
fn a_failed_routing_list_write_is_not_applied() {
    // phase applied rev 52, wan_lists.state "failed" → ("Failed · routing lists", "bad").
}
#[test]
fn a_clock_that_goes_back_shows_zero_age() {
    // publication.updated = 200, now = 100 → chip text ends with "· 0s ago".
}
#[test]
fn age_text_uses_seconds_minutes_and_hours() {
    assert_eq!((age_text(12), age_text(240), age_text(3 * 3600)), ("12s ago".into(), "4 min ago".into(), "3 h ago".into()));
}
#[test]
fn the_observed_notice_explains_a_restored_or_older_snapshot() {
    // restored, collected 720 s ago → "Last observed 12 min ago, before the service restart. Refresh observations for current data."
    // stale only → "The saved configuration is newer than this snapshot. Refresh observations to see it."
    // fresh live preview → None
}
```

- [ ] **Step 2: Run to verify they fail**

Run: `cargo test -p web-ui -- topology_canvas_model`
Expected: FAIL (functions not defined).

- [ ] **Step 3: Implement the four functions** by the Chip rules table. No browser types; pure Rust.

- [ ] **Step 4: Run to verify they pass**

Run: `cargo test -p web-ui -- topology_canvas_model`
Expected: all passed.

- [ ] **Step 5: Commit**

```bash
git add crates/web-ui/src/topology_canvas_model.rs
git commit -m "feat(web): derive the three-part Studio status"
```

---

### Task 4: One status chip and the observed notice on the canvas

**Files:**
- Modify: `crates/web-ui/src/topology_canvas.rs:1307-1340` (canvas bar and `sankey-chips`), `:450-530` (edit queue: Saving / Invalid state), the inline editor open/close (Draft state)
- Modify: the canvas stylesheet that holds `.sankey-chip` (find with `grep -rn "sankey-chip" crates/web-ui`), for the popover
- Test: the browser gate

**Interfaces:**
- Consumes: Task 3 functions; the existing `live_chip` (it moves into the popover as the "Live traffic" line).

- [ ] **Step 1: Wire the configuration state**

Add `let config_state = RwSignal::new(ConfigState::Clean);` Set `Saving` when `drain` starts an edit, `Invalid` when a save is refused (`"Not saved: …"`), `Clean` after a saved edit; derive `Draft` when `inline_card.get().is_some()` and the state is not `Saving` or `Invalid`.

- [ ] **Step 2: Replace the chips**

In `sankey-chips`, remove the `Saved rev` chip, the `Applied rev` / `Not applied` chip, and the live chip. Add one `<button type="button" class="sankey-chip" aria-expanded aria-controls="studio-status-details" data-state=…>` with the `status_chip` text. A click toggles a popover `<div id="studio-status-details" role="dialog" aria-label="Topology status">` with:
1. `Configuration: <part>`
2. `Output: <part>` and, when `publication` exists, `Last write: <phase with spaces> · <age_text>`
3. `Runtime: <part>` and the runtime warning when present
4. `Live traffic: <live_chip text>` with the `live_chip` reason as its `title`
5. The newest 5 `history` rows: `<age_text(at)> · <change> · <state>`

Escape and a second click close it and return focus to the chip. Remove `Policy revision {} · ` from the `canvas-facts` line; keep the WAN, node, and subscriber counts.

- [ ] **Step 3: Show the observed notice**

Under `canvas-facts`, show `observed_notice(..)` in a `<p class="canvas-notice" role="status">` when it is `Some`.

- [ ] **Step 4: Run the tests and the builds**

Run: `cargo test -p web-ui && TRUNK=/home/pi/.cache/lqosync-web-tools/bin/trunk tools/frontend/build.sh`
Expected: all tests passed; the frontend build finishes without errors.

- [ ] **Step 5: Run the browser gate**

Run: `PLAYWRIGHT_MODULE=~/.cache/lqosync-web-tools/node_modules/playwright CHROMIUM_PATH=$(ls -d ~/.cache/ms-playwright/chromium-1248/chrome-linux*/chrome) TRUNK=~/.cache/lqosync-web-tools/bin/trunk BROWSER_TEST_PASSWORD=x STAGES=browser tools/frontend/check-all.sh`
Expected: all browser checks pass. Then check by hand in the fixture: the chip opens and closes with the keyboard (Enter, Escape), focus returns to the chip, the popover fits a 390 px wide window, and the legacy-writer fixture shows `Not publishing · legacy writer`.

- [ ] **Step 6: Commit**

```bash
git add crates/web-ui/src/topology_canvas.rs <the stylesheet>
git commit -m "feat(web): show one Studio status chip and the observed notice"
```

---

### Task 5: Workspace checks and owner stop

- [ ] **Step 1:** Run `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`. Expected: no diff, no warning, all passed.
- [ ] **Step 2:** Stop for the owner. Deploying changes the live service and web gateway; ask for a deploy window. After the deploy: restart `lqosync3.service` once in that window and confirm the canvas is not blank before any "Refresh observations" click, and the chip shows `Not publishing · legacy writer` (the live writer is legacy).

## Review Focus

1. `preview.json` is unreadable or holds old JSON from another schema: the view shows no preview (as today), never a panic, and the next good preview overwrites it. Test in Task 2 (`load_last_good_preview` with a garbage file → `None`).
2. The registry is deleted or replaced after the snapshot was saved: the restored preview shows with `observed.stale` and the notice; a node of the old preview that the registry no longer has does not appear (the view keeps the registry nodes). Test in Task 2.
3. The publication receipt reports `applied` for a legacy writer write (`policy_revision: None`): the chip says `Not publishing · legacy writer`, never `Applied`. Test in Task 3 (`the_legacy_writer_never_shows_applied`).
4. The routing list write fails while shaping is applied: the chip shows `Failed · routing lists`, not `Applied`. Test in Task 3.
5. The clock goes back (`now < publication.updated`): `age_text` shows `0s ago`, not a huge number (saturating). Test in Task 3.

Each item has its test in the owning task: 1 `a_garbage_preview_file_is_ignored` and 2 `a_restored_preview_of_an_older_registry_is_stale` (Task 2); 3 `the_legacy_writer_never_shows_applied`, 4 `a_failed_routing_list_write_is_not_applied`, and 5 `a_clock_that_goes_back_shows_zero_age` (Task 3).
