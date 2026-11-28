# Studio UX Phase 4B: Speed Source and WAN Reason Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The service records why each subscriber has its speed (the speed steps) and why it is on its routing WAN (the WAN reason); the subscriber table and card show both.

**Architecture:** The speed read records one step for each source it tries; the steps ride on each account policy into the preview and the view (`topology.json`, approach A). The routing state file keeps one reason for each subscriber, set at the two places that save the routing state. The web view adds a reason only when the saved WAN is the view WAN. The gateway passes both into the subscriber rows; the UI formats them.

**Tech Stack:** Rust (lqosync3 service, web-contract, web-gateway), Leptos 0.8 / Wasm (web-ui), Playwright browser checks.

**Spec:** `docs/superpowers/specs/2026-11-29-studio-ux-phase4b-subscriber-explain-design.md` (approved 2026-11-29).

## Global Constraints

- The explanation never changes a rate, a placement, or a routing WAN. Preflight parity with the legacy writer stays as it is.
- Old files stay readable: new fields use `#[serde(default)]` and `skip_serializing_if` when empty. An old `topology.json` gives "—"; an old `routing-balance.json` (no reasons) loads.
- Source text is at most 64 characters (characters, not bytes); longer text ends with "…".
- Show no value that the service did not send: no explanation gives "—".
- Persisted text is ASD-STE100 English. Commits end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Stage explicit paths only.

## Review Focus

1. Two accounts of one subscriber with the same rate but different speed steps: the resolver must not report `ConflictingPlans` (the steps take no part in policy equality). Test in Task 1.
2. Source text with multi-byte characters longer than 64 characters: no panic, cut at 64 characters. Test in Task 1.
3. An old `routing-balance.json` without reasons: it loads; kept subscribers get `allocation` at the time of the first balance; the next save writes the reasons once. Test in Task 3.
4. The view WAN differs from the saved WAN (the sticky balance ran ahead): no `wan_reason` in the view. Test in Task 4.
5. A subscriber with no explanation in an old view: the Speed source cell and the card show "—" and no step list. Test in Task 5 (gateway) and Task 6 (browser).

---

### Task 1: Speed steps in the speed read

**Files:**
- Create: `src/topology_manager/speed_explain.rs` (types and text cut)
- Modify: `src/topology_manager/mod.rs` (module), `src/topology_manager/legacy_rate.rs` (`CompiledPriority::read_explained`), `src/topology_manager/observation.rs` (`ObservedPolicy.speed`), `src/topology_manager/source_policy.rs` (`observe` fills `speed`), and the 13 `ObservedPolicy { .. }` literals (add `speed: Default::default()`)
- Test: `src/topology_manager/legacy_rate_tests.rs`, `src/topology_manager/source_policy.rs` tests or `resolver_tests.rs`

**Interfaces:**
- Produces:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepSource { AccountComment, ActiveComment, ProfileComment, ProfileRateLimit, ProfileName,
    ServerComment, Settings, SystemFallback, LocalPlan, DhcpOverride, ProfileBindingRate,
    RouterRateLimit, DefaultPlan, SpeedRules }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepResult { Used, Empty, NoValidRate, NotRead, Changed }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeedStep { pub source: StepSource, pub text: String, pub result: StepResult,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub mbps: Option<[f64; 2]> }
/// The steps of one account. Equal to every other `SpeedSteps`: the steps explain a rate and
/// never decide whether two policies agree.
#[derive(Debug, Clone, Default)]
pub struct SpeedSteps(pub Vec<SpeedStep>);   // impl PartialEq (always true) and Eq
pub fn cut(text: &str) -> String;            // at most 64 chars, "…" when cut
```

  - `CompiledPriority::read_explained(&self, account, profile, services) -> anyhow::Result<(Option<RateBps>, Vec<SpeedStep>)>`; `read` returns `read_explained(..)?.0` (callers unchanged).
  - `ObservedPolicy { profile, plan, speed: SpeedSteps }`.

- [ ] **Step 1: Write the failing tests**
  - `legacy_rate_tests.rs` `read_explained_records_each_source_until_a_rate`: PPP order `[active_comment, profile_comment, profile_name]`, active comment empty, profile comment `"VIP gold"`, profile name `"PPP-50M"` → steps `[(ActiveComment, "", Empty), (ProfileComment, "VIP gold", NoValidRate), (ProfileName, "PPP-50M", Used, mbps Some([50.0, 25.0]))]` (use the parser format of the existing tests; adjust the name to one it parses).
  - `read_explained_ends_with_the_system_fallback`: no source has a rate → last step `(SystemFallback, "", Used, mbps = the fallback)`.
  - `a_source_without_input_is_not_read`: no profile → `ProfileComment` and `ProfileName` steps are `NotRead`.
  - `speed_explain` `cut_counts_characters`: 70 × `"é"` → 64 characters, ends with `"…"`; `"short"` unchanged.
  - `two_accounts_with_other_steps_still_agree` (resolver tests, Review Focus 1): two accounts with the same `plan` and different `speed` place without `ConflictingPlans`.
  - `observe_records_the_authority_step`: an unbound profile with a router rate-limit (`CompiledPolicy::unknown`) gives one `RouterRateLimit` `Used` step; a DHCP override gives one `DhcpOverride` step; a `ProfileBinding` rate gives one `ProfileBindingRate` step.
- [ ] **Step 2: Run** `cargo test --lib topology_manager::legacy_rate topology_manager::speed_explain topology_manager::resolver topology_manager::source_policy` → FAIL (missing items).
- [ ] **Step 3: Implement.** `read_explained` walks the same loop as `read`; each source pushes one step (text cut by `cut`), the first valid rate is `Used` with `mbps`; `Settings` is a `Used` step with the settings rate; the fallback is a `SystemFallback` step. With several sessions, keep the steps of the first session. `observe` sets `speed` from `read_explained` when the legacy priority runs, else one authority step.
- [ ] **Step 4: Run** the same command → PASS; then `cargo test --lib topology_manager` → PASS.
- [ ] **Step 5: Commit** `feat(topology): record the speed steps of each account`.

---

### Task 2: Speed explanation in the preview and the view

**Files:**
- Modify: `src/topology_manager/preview.rs` (`SubscriberView.speed`), `src/topology_manager/web_view.rs` (`Active.speed`), `crates/web-contract/src/topology.rs` (`Active.speed`, contract types)
- Test: `preview.rs` / `web_view.rs` tests, `crates/web-contract` round trip

**Interfaces:**
- Consumes: `SpeedStep`, `ObservedPolicy.speed` (Task 1); `Placement.base`, `Placement.rates.max`, catalog `BaseRateAuthority` and `fallback.default_plan`.
- Produces (contract, serialized as in spec 7.3):

```rust
pub struct SpeedStepView { pub source: String, pub text: String, pub result: String,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub mbps: Option<[f64; 2]> }
pub struct SpeedExplain { pub source: String, pub steps: Vec<SpeedStepView> }
// Active: #[serde(default, skip_serializing_if = "Option::is_none")] pub speed: Option<SpeedExplain>
```

  - Steps of the preview row, in this order of authority: profile `Local` → one `LocalPlan` step; fallback node without a local profile and without an account plan → one `DefaultPlan` step; else the steps of the first account in identity order. Then, when `placement.rates.max != placement.base`, one `SpeedRules` `Changed` step with the final `max` in Mbps. `source` is the `source` of the `Used` step.
- [ ] **Step 1: Failing tests:** `preview_row_carries_the_steps_of_the_first_account`; `a_local_plan_is_one_step`; `the_speed_rules_add_a_changed_step` (base 50/25, max 40/20 → last step `speed_rules`, `changed`, `[40.0, 20.0]`); `an_old_view_without_speed_parses` (Review Focus 5, contract JSON without `speed` → `None`); the view of `web_view` copies `speed` into `Active`.
- [ ] **Step 2: Run** `cargo test --lib topology_manager::preview topology_manager::web_view` and `cargo test -p web-contract` → FAIL.
- [ ] **Step 3: Implement** as in the Interfaces block. `web_view` reads `s["speed"]` from the preview JSON with `serde_json::from_value(..).ok()`.
- [ ] **Step 4: Run** → PASS, then `cargo test --lib` → PASS.
- [ ] **Step 5: Commit** `feat(topology): carry the speed explanation into the view`.

---

### Task 3: WAN reason in the routing state

**Files:**
- Modify: `src/topology_manager/routing_balance.rs` (`RoutingState.reasons`, `explain`), `src/runner.rs` (`route` and `routing_rebalance` call `explain`)
- Test: `routing_balance.rs` tests

**Interfaces:**
- Produces:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasonKind { Allocation, Pin, Failover, Failback, Rebalance, Placement }
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WanReason { pub kind: ReasonKind,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub from: Option<String>, pub at: u64 }
// RoutingState: #[serde(default, skip_serializing_if = "BTreeMap::is_empty")] pub reasons: BTreeMap<String, WanReason>
/// Set `next.reasons` from `previous`. `pins`: subscriber → pinned WAN node. `down`: WAN nodes
/// that are not up. `rebalance`: the routing rebalance made `next`.
pub fn explain(previous: &RoutingState, next: &mut RoutingState, pins: &BTreeMap<String, String>,
    down: &BTreeSet<String>, rebalance: bool, now: u64);
```

  - Rules for each subscriber in `next.assigned`, first match: same WAN as `previous` → keep the previous reason, else `Allocation` at `now`; no previous WAN → `Allocation`; new WAN is its pin → `Pin`; previous reason `Failover` and new WAN is its `from` → `Failback`; previous WAN in `down` → `Failover`; `rebalance` → `Rebalance`; else `Placement`. `from` is the previous WAN (none for `Allocation`). Subscribers not in `next.assigned` lose their reason.
  - `route()` calls `explain(previous, &mut next, pins, down, false, now)` before it compares and saves; `routing_rebalance(apply: true)` calls it with `rebalance: true` before it saves. `pins` come from the registry subscriber policies; `down` from `candidates(..)` with `up == false`.
- [ ] **Step 1: Failing tests:** `a_new_subscriber_is_an_allocation`; `a_kept_wan_keeps_its_reason_and_time`; `a_move_off_a_down_wan_is_a_failover`; `the_way_back_after_a_failover_is_a_failback`; `a_pin_wins`; `a_rebalance_move`; `any_other_move_is_placement`; `an_old_state_without_reasons_loads` (Review Focus 3: JSON `{"assigned":{"s0":"w1"}}` loads; `explain` with the same assignment gives `Allocation` at `now`).
- [ ] **Step 2: Run** `cargo test --lib topology_manager::routing_balance` → FAIL.
- [ ] **Step 3: Implement** `explain` and the two calls.
- [ ] **Step 4: Run** → PASS, then `cargo test --lib` → PASS.
- [ ] **Step 5: Commit** `feat(topology): keep a reason for each routing WAN`.

---

### Task 4: WAN reason in the view

**Files:**
- Modify: `src/topology_manager/web_view.rs` (input `saved: Option<&RoutingState>`, `Active.wan_reason`), `src/runner.rs` (pass `self.routing` as `saved`), `crates/web-contract/src/topology.rs` (`WanReasonView`, `Active.wan_reason`)
- Test: `web_view.rs` tests

**Interfaces:**
- Produces: `pub struct WanReasonView { pub kind: String, pub from: Option<String>, pub at: u64 }`; `Active.wan_reason: Option<WanReasonView>` (`serde(default, skip_serializing_if)`). Set only when `saved.assigned[id] == Active.wan`.
- [ ] **Step 1: Failing tests:** `the_view_shows_the_saved_reason_of_the_same_wan`; `no_reason_when_the_view_wan_ran_ahead` (Review Focus 4: saved `w1` with a reason, sticky `w2` → `wan_reason == None`).
- [ ] **Step 2: Run** `cargo test --lib topology_manager::web_view` → FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** → PASS, then `cargo test --lib` → PASS.
- [ ] **Step 5: Commit** `feat(topology): show the saved WAN reason in the view`.

---

### Task 5: Gateway rows

**Files:**
- Modify: `crates/web-contract/src/topology.rs` (`SubscriberRow.speed`, `SubscriberRow.wan_reason`), `crates/web-gateway/src/topology.rs` (`row`)
- Test: `crates/web-gateway/src/topology.rs` `subscriber_row_tests`

**Interfaces:**
- Produces: `SubscriberRow.speed: Option<SpeedExplain>`, `SubscriberRow.wan_reason: Option<WanReasonView>` (copied from `Active`).
- [ ] **Step 1: Failing tests:** `subscriber_rows_carry_the_explanation` (an `active` with `speed` and `wan_reason` → the row has both); `rows_of_an_old_view_have_no_explanation` (Review Focus 5).
- [ ] **Step 2: Run** `cargo test -p web-gateway subscriber_row` → FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** → PASS.
- [ ] **Step 5: Commit** `feat(web-gateway): pass the speed steps and the WAN reason to the rows`.

---

### Task 6: Table column, card lines, fixture

**Files:**
- Modify: `crates/web-ui/src/subscriber_table_model.rs` (`source_words`, `step_line`, `wan_line`; `Cells.speed_source`), `crates/web-ui/src/subscriber_table.rs` (column after Speed; card lines), `crates/web-gateway/examples/browser_fixture.rs` (fixture subscribers get `speed` and `wan_reason`), `tools/frontend/studio-subscriber-table-check.cjs`
- Test: model unit tests and the browser check

**Interfaces:**
- Produces:

```rust
pub(crate) fn source_words(source: &str) -> &'static str;   // "profile_name" → "Profile name", "system_fallback" → "System fallback", unknown → "Other source"
pub(crate) fn step_line(step: &SpeedStepView) -> String;   // see the examples below
pub(crate) fn wan_line(wan: &str, reason: Option<&WanReasonView>, node_name: &dyn Fn(&str) -> String,
    clock: &dyn Fn(u64) -> String) -> String;           // clock gives "10:42" or "Nov 27 10:42"
```

- Copy (exact):
  - `step_line`: `Active comment: empty`, `Profile comment "VIP gold": no valid rate`, `Profile name "PPP-50M": used · 50 / 25 Mbps`, `Account comment: not read`, `Speed rules: changed · 40 / 20 Mbps`, `Local plan: used · 100 / 50 Mbps`.
  - `wan_line`: `WAN North · Failover from WAN South · since 10:42`; `WAN North · Pinned · since 11:02`; `WAN North · Allocation · since 09:15`; no reason → `WAN North`.
  - Table cell: `source_words(speed.source)`, else `—`.
- [ ] **Step 1: Failing model tests** for each copy line above and `source_words` of every `StepSource` name.
- [ ] **Step 2: Run** `cargo test -p web-ui subscriber_table` → FAIL.
- [ ] **Step 3: Implement** the model, the column (head "Speed source", after "Speed"), and the card (the step lines below the Speed line; the WAN line replaces the WAN and Pin lines of Phase 4A). The clock in the view uses `js_sys::Date` local time; more than 24 h ago adds the month and day.
- [ ] **Step 4: Fixture and browser steps:** fixture `tm-sub-…02` gets three steps (empty, no valid rate, used) and `wan_reason {"kind":"allocation","at":<now-3600>}`; `…03` gets `{"kind":"pin","from":"tm-node-wan-north"}`; `…06` gets a `local_plan` step; `…04` stays without. The check: the head list has "Speed source" after "Speed"; `account-02` cell is `Profile name`; its card lists the three step lines and `WAN North · Allocation · since HH:MM`; `account-04` shows `—` and no step list.
- [ ] **Step 5: Run** `cargo test -p web-ui` and `CHECKS="studio-subscriber-table-check topology-canvas-check" STAGES=browser tools/frontend/check-all.sh` → PASS.
- [ ] **Step 6: Commit** `feat(web-ui): show the speed source and the WAN reason`.

---

### Task 7: Checks, screenshots, owner stop

- [ ] **Step 1:** fmt, clippy (all targets and wasm), `cargo test --workspace`, and the whole browser gate (`STAGES="rust browser"`) → pass (`pulse-check` SKIP known).
- [ ] **Step 2:** Screenshots of the card with the steps and the WAN line at 1440 × 900 and dark mode.
- [ ] **Step 3:** The final whole-branch review (one fresh reviewer), the fix pass, then stop for the owner: screenshot review and a deploy window (Phase 3, 4A, and 4B deploy together).
