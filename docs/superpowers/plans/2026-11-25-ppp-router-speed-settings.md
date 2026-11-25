# PPP speed settings per router and per profile — Implementation Plan

> **Status: ON HOLD (owner, 2026-11-25).** Do not start a task. The owner resumes this plan next week
> (week of 2026-11-30), after the Topology Studio UI/UX research. Read the latest `brain/HANDOFF.md` entry first.
> No code from this plan exists. Base when written: `lqosync3` `d076f1a`.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A router has its own PPP rate order and capacity factors, and a PPP profile can have its own factors. The Topology Studio edits them from the group card.

**Architecture:** The router config stays the single source of truth, as for DHCP servers today (`[[routers.dhcp.servers]] speed_sources`, `download_factor`, `upload_factor`). New optional `[routers.pppoe]` keys feed the legacy writer, preflight parity, the policy draft, and the Studio evaluator. The Studio save writes these keys with the router edit that it already sends before `router.sources_set`. A config without the new keys behaves exactly as today.

**Tech Stack:** Rust (service, `toml_edit` config draft), web-contract serde types, Leptos/Wasm UI, Playwright browser checks.

**Spec:** `docs/superpowers/specs/2026-11-25-studio-phase2-v1-gaps.md` (gaps 2 and 3, owner decisions 2026-11-25: gap 2 option B, gap 3 full per-profile capacity).

## Global Constraints

- The legacy writer is the active writer on the host. Legacy output and topology output must stay equal for the same config.
- A config without the new keys gives byte-identical `network.json` and `ShapedDevices.csv` (regression tests on current fixtures).
- Factor bounds and messages follow the DHCP server factors (`router_edit.rs` "check the numbers"; finite, `<= 100_000.0`, and `> 0` for a factor).
- Rate source names (config): `secret_comment`, `active_comment`, `profile_comment`, `profile_rate_limit`, `profile_name`, `default` (existing `PppSource`). Each name at most once; the list is not empty.
- Per-profile factors need `per_plan_node = true` (one node per profile). Config validation refuses them otherwise.
- Contract version stays 1. New contract fields are optional (`serde(default)`, omitted when empty or absent).
- No deploy, no push, no production config change. Plan binding (gap 4) is out of scope.

## Review Focus

1. An existing config without the new keys after an upgrade: output must not change. Task 2 pins it.
2. The router edit saves but the policy save fails: the config holds the new order, the registry the old one. Expect `router.sources_set` to succeed on retry and the status to show the `SourcePriority` parity issue until then. Task 5 pins the refusal-and-retry.
3. A profile factor names a profile that the router no longer has: ignore it in the writers, no panic, no node. Task 2 and Task 3 pin it.
4. Two PPP profile policies name the same profile: a blocker, never a silent choice. Task 5 pins it.
5. Bad numbers (`0`, negative, NaN, `1e9`) or duplicate rate sources: refused by config validation and by the router edit with the DHCP-style message. Task 1 and Task 4 pin them.

---

### Task 1: PPP speed keys in the router config

**Files:**
- Modify: `src/config.rs` (`PppoeCfg` at line 437, validation near the DHCP server checks at line 959 and the factor list at line 1037)
- Test: `src/config.rs` tests module

**Interfaces:**
- Produces:
  - `PppoeCfg { enabled, per_plan_node, speed_sources: Option<Vec<PppSource>>, download_factor: Option<f64>, upload_factor: Option<f64>, profiles: Vec<PppProfileCfg> }` (all new fields `#[serde(default)]`)
  - `pub struct PppProfileCfg { pub name: String, pub download_factor: f64, pub upload_factor: f64 }`
  - `impl PppoeCfg { pub fn sources(&self, speed: &Speed) -> Vec<PppSource>; pub fn factors(&self, bd: &BandwidthDefaults, profile: Option<&str>) -> (f64, f64) }`. `factors` order: the matching profile entry, then the router keys, then `bd.pppoe_aggregate_factor` for both directions.

- [ ] **Step 1: Write the failing tests** `ppp_speed_keys_default_to_the_global_settings`, `ppp_profile_factors_need_per_plan_nodes`, `ppp_speed_keys_refuse_bad_values`:
  - no keys → `sources == speed.pppoe_sources`, `factors(bd, Some("Gold")) == (agg, agg)`;
  - `speed_sources = ["profile_rate_limit","default"]`, `download_factor = 0.8`, a profile `Gold` 0.9/0.7 → `sources` is that list, `factors(bd, None) == (0.8, agg)`, `factors(bd, Some("Gold")) == (0.9, 0.7)`, `factors(bd, Some("Silver")) == (0.8, agg)`;
  - errors: empty `speed_sources`, a duplicate source, factor `0`, `-1`, `nan`, `1e9`, duplicate profile name, empty profile name, profiles with `per_plan_node = false`.
- [ ] **Step 2: Run** `cargo test --locked --lib config::tests::ppp_` — expect FAIL (unknown fields).
- [ ] **Step 3: Implement** the fields, `PppProfileCfg`, both methods, and the validation messages: `config: router "{name}": pppoe.speed_sources is empty`, `... lists {source} twice`, `... pppoe profile "{p}" is listed twice`, `... pppoe.profiles need per_plan_node = true`. Factor checks reuse the existing factor validation helper.
- [ ] **Step 4: Run** the three tests and `cargo test --locked --lib config::` — expect PASS.
- [ ] **Step 5: Commit** `feat(config): add PPP speed settings per router and profile`.

### Task 2: The legacy writer uses the router PPP settings

**Files:**
- Modify: `src/sources.rs:190` and `src/sources.rs:219` (use `router.pppoe.sources(&cfg.speed)`), `src/topology.rs:123-127` (`group_rate`: PPP factors from `rcfg.pppoe.factors(bd, profile)`, where `profile` is `Some(name)` for `GroupKey::PppPlan(name)`)
- Test: `src/sources.rs` tests, `src/topology.rs` tests (next to the Gold/Silver case at line 482)

**Interfaces:**
- Consumes: Task 1 `PppoeCfg::sources`, `PppoeCfg::factors`.

- [ ] **Step 1: Write the failing tests**
  - `router_ppp_order_overrides_the_global_order` (sources.rs): global order `["default"]`, router order `["profile_rate_limit","default"]`, a profile with `rate-limit=10M/20M` → the base rate is the profile rate, not the default.
  - `ppp_plan_node_uses_its_profile_factors` (topology.rs): the Gold/Silver fixture with `[[routers.pppoe.profiles]] name="Gold" download_factor=0.5 upload_factor=0.5` → Gold node = half its plan sum; Silver unchanged.
  - `unknown_profile_factor_changes_nothing`: a profile entry `Bronze` not on the router → output equal to the fixture without it.
  - `configs_without_ppp_keys_keep_their_output`: run the existing `topology.rs` and `cycle.rs` golden fixtures unchanged (they must still pass byte-for-byte).
- [ ] **Step 2: Run** `cargo test --locked --lib sources:: topology::` — expect the new tests to FAIL.
- [ ] **Step 3: Implement** the two call sites and `group_rate`. The hotspot and DHCP branches stay as they are.
- [ ] **Step 4: Run** `cargo test --locked --lib` — expect PASS (all, including the golden fixtures).
- [ ] **Step 5: Commit** `feat(cycle): read PPP speed settings per router`.

### Task 3: Engine parity — priority, preflight, policy draft

**Files:**
- Modify: `src/topology_manager/legacy_rate.rs:32` (`LegacyPriority::ppp(speed, sources: &[PppSource], default)`), `src/topology_manager/preflight.rs:268-283` (PPP `Expected` from `router.pppoe`), the node factor loop in `preflight.rs` (about line 487: a `PppPlan` node of a configured profile expects that profile's factors), `src/topology_manager/policy_draft.rs:222` and its group/node capacity (lines 80 and 115, and the PPP plan node from `b.add`).
- Test: `src/topology_manager/preflight_tests.rs` (or the module's existing test file), `policy_draft` tests.

**Interfaces:**
- Consumes: Task 1.
- Produces: `LegacyPriority::ppp(speed: &Speed, sources: &[PppSource], default: &str) -> anyhow::Result<LegacyPriority>`; callers pass `router.pppoe.sources(&cfg.speed)`. A proposed PPP plan node of a configured profile has `CapacityPolicy::Automatic { factors: FactorChoice::Override(profile factors) }`; other nodes keep `Inherit`. The PPP source `group.factors` = `router.pppoe.factors(bd, None)`.

- [ ] **Step 1: Write the failing tests**
  - `a_proposal_with_router_ppp_settings_has_no_parity_issues`: propose from a config with router order, router factors, and a Gold profile factor; `legacy_issues` is empty.
  - `a_registry_with_the_old_order_reports_source_priority`: the same registry after the config order changes → one `PolicyIssueKind::SourcePriority`.
  - `a_profile_node_with_other_factors_reports_group_factors`: Gold node override 0.6 while config says 0.5 → `GroupFactors` on that node.
  - `a_profile_factor_without_its_node_is_not_an_issue`.
- [ ] **Step 2: Run** `cargo test --locked --lib topology_manager::preflight topology_manager::policy_draft` — expect FAIL.
- [ ] **Step 3: Implement.** Node-to-profile mapping: compare `node.id` with `group_node_id(&router.name, &GroupKey::PppPlan(profile.name))`.
- [ ] **Step 4: Run** `cargo test --locked --lib` — expect PASS.
- [ ] **Step 5: Commit** `feat(topology): keep PPP speed parity per router and profile`.

### Task 4: Router edit writes the PPP speed settings

**Files:**
- Modify: `crates/web-contract/src/routers.rs` (new `PppSpeedSetting`, `RouterEdit.ppp_speed`), `src/router_edit.rs` (validation and `toml_edit` writes next to the `dhcp_servers` block at line 657), `src/tui/settings/draft.rs` (`add_ppp_profile`, `remove_ppp_profile` next to `add_server` at line 384), `src/router_view.rs` (expose the current values next to line 123)
- Test: `src/router_edit.rs` tests (next to line 1381), `crates/web-gateway/tests/` router edit case if one covers `dhcp_servers`

**Interfaces:**
- Produces (contract):
  ```rust
  pub struct PppSpeedSetting {
      /// Absent: the `[speed]` list. Names as in config.
      pub speed_sources: Option<Vec<String>>,
      pub download_factor: Option<f64>,
      pub upload_factor: Option<f64>,
      pub profiles: Vec<PppProfileSetting>,
  }
  pub struct PppProfileSetting { pub name: String, pub download_factor: f64, pub upload_factor: f64 }
  // RouterEdit: #[serde(default, skip_serializing_if = "Option::is_none")] pub ppp_speed: Option<PppSpeedSetting>,
  ```
  `ppp_speed: Some(..)` replaces all four keys and the profile list; an absent `speed_sources` or factor removes that key. Router view gets the same struct as `ppp_speed: Option<PppSpeedSetting>`.

- [ ] **Step 1: Write the failing tests** `ppp_speed_edit_writes_router_keys` (round-trip: write, reload `Config`, compare `sources()` and `factors()`), `ppp_speed_edit_clears_absent_keys`, `ppp_speed_edit_refuses_bad_values` (unknown source name, duplicate, factor 0 and NaN, profile without `per_plan_node`: message from the config check), `ppp_speed_edit_on_create_is_refused` ("Add PPP speed settings after the router is saved.").
- [ ] **Step 2: Run** `cargo test --locked --lib router_edit::` — expect FAIL.
- [ ] **Step 3: Implement**, reusing the DHCP-server validation helpers (`finite`, duplicate check).
- [ ] **Step 4: Run** `cargo test --locked --workspace` — expect PASS.
- [ ] **Step 5: Commit** `feat(routers): edit PPP speed settings per router`.

### Task 5: Studio evaluator and save accept router PPP settings

**Files:**
- Modify: `src/topology_manager/source_studio/evaluate.rs` (PPP branch at line 302; `candidate()` at line 488), `src/runner.rs` (`api_sources_set`)
- Test: `src/topology_manager/source_studio/evaluate_tests.rs`, runner API tests in `src/runner/tests/api.rs`

**Interfaces:**
- Produces: `pub fn ppp_speed(policies: &[SourcePolicyDraft]) -> Result<Option<web_contract::routers::PppSpeedSetting>, ValidationIssue>` in `evaluate.rs`. Mapping: `SubscriberOverride` must be first and is not written; `AccountComment`→`secret_comment`, `ActiveComment`→`active_comment`, `ProfileComment`→`profile_comment`, `ProfileRateLimit`→`profile_rate_limit`, `ProfileName`→`profile_name`, `Settings`→`default`; any other rate source is a blocker. Router factors = the unfiltered PPP policy's `FromPlans` factors. Each profile policy adds `PppProfileSetting { name, factors }`.
- Rules (replace the v1 PPP rules):
  - One unfiltered enabled PPP policy (the base). Extra enabled PPP policies are profile policies: filter exactly `account.profile` `eq` (one name) or `in` (names), group `ByField(account.profile)`, the same members, rates, and parent as the base, `FromPlans` capacity with zero minimums. Anything else: blocker.
  - A profile named by two profile policies: blocker `profile_overlap`.
  - Profile policies need the base `per_plan` grouping: blocker otherwise.
- `candidate()`: apply `ppp_speed` to the cloned router config (`r.pppoe.speed_sources`, factors, profiles) before `propose`, so preview shows the draft order and factors.
- `api_sources_set`: refuse with `rule("config_pending: save the PPP speed settings first")` when `ppp_speed(policies)` differs from the loaded router config.

- [ ] **Step 1: Write the failing tests**
  - `a_router_order_previews_without_a_blocker` (draft order differs from `[speed]`; candidate builds; no blocker).
  - `a_profile_policy_sets_its_node_factors` (Gold policy 0.5 → Gold node override 0.5 in the candidate; Silver inherits).
  - `profile_policies_refuse_other_filters_and_overlaps` (filter on `account.comment`; two policies for Gold; different rates).
  - `a_plan_binding_stays_a_blocker` (`ProfileMap` in the rates).
  - `sources_set_waits_for_the_ppp_config` (runner API: refusal while config differs; success after the router edit reloads).
- [ ] **Step 2: Run** `cargo test --locked --lib source_studio::evaluate runner::tests::api` — expect FAIL.
- [ ] **Step 3: Implement** per the rules above. Remove the v1 messages "A PPP policy has no filter in version 1.", "A router has one enabled PPP policy in version 1.", and "The rate order must be the configured PPP rate order of the service." for PPP only (DHCP keeps its rules).
- [ ] **Step 4: Run** `cargo test --locked --workspace` — expect PASS.
- [ ] **Step 5: Commit** `feat(topology): evaluate PPP speed settings per router and profile`.

### Task 6: Studio save sends the PPP settings, PPP profile names in source-config

**Files:**
- Modify: `crates/web-contract/src/source_studio.rs` (`RouterSourceConfig.ppp_profiles: Vec<String>`, same rules as `dhcp_servers`), `src/topology_manager/source_studio/snapshots.rs` (names from `Table::PppProfiles`), `crates/web-ui/src/topology_studio_save.rs` (put `ppp_speed` into the router edit at line 297 when it differs from the saved draft), `crates/web-ui/src/topology_studio_model.rs` (a UI copy of the mapping: `pub(crate) fn ppp_speed(d: &StudioDraft) -> Option<PppSpeedSetting>`; same mapping table as Task 5)
- Test: `snapshots_tests.rs` (`the_config_view_lists_observed_ppp_profiles`), `topology_studio_model.rs` tests (`ppp_speed_follows_the_policy_draft`), `tools/frontend/studio-group-card-check.cjs`

**Interfaces:**
- Consumes: Task 4 `PppSpeedSetting`, Task 5 mapping.

- [ ] **Step 1: Write the failing tests** (service names; UI mapping: order, base factors, two profiles; `None` without a PPP policy).
- [ ] **Step 2: Run** them — expect FAIL.
- [ ] **Step 3: Implement.** The save order stays: router edit (access and `ppp_speed`), reload, then `router.sources_set`.
- [ ] **Step 4: Run** native tests and `CHECKS='studio-group-card-check studio-apply-check studio-router-card-check' STAGES=browser tools/frontend/check-all.sh` — expect PASS.
- [ ] **Step 5: Commit** `feat(web): save PPP speed settings with the source policies`.

### Task 7: Group card edits the PPP order and profile rules

**Files:**
- Modify: `crates/web-ui/src/topology_source_editor.rs` (`GroupRules`: PPP rate order with move/remove/add limited to the mapped kinds; "Own rules for this profile" with a `datalist` from `ppp_profiles`), `crates/web-ui/src/topology_group_model.rs` (`split_for_profile(d, profile, limit) -> Result<usize, &'static str>`, same rules as `split_for_server`, filter `account.profile eq`)
- Test: `topology_group_model.rs` tests, `tools/frontend/studio-group-card-check.cjs`

- [ ] **Step 1: Write the failing tests**: `own_profile_rules_copy_the_base_with_a_profile_filter` (rates and parent copied, priority one lower, 32 limit, duplicate refused); browser: move a rate source, split `Gold`, set its factor, Save → the router edit carries `ppp_speed` with the new order and the Gold factor, then `router.sources_set` carries the Gold policy.
- [ ] **Step 2: Run** — expect FAIL.
- [ ] **Step 3: Implement.** DHCP keeps its read-only order with the help text "Set the DHCP order in the router's DHCP server settings."
- [ ] **Step 4: Run** native tests and all 16 browser checks (the C5 evidence README has the list) — expect PASS.
- [ ] **Step 5: Commit** `feat(web): edit PPP rate order and profile rules from group cards`, with evidence in `docs/frontend/evidence/topology-studio-canvas-cards/phase2/` and a handoff entry.
