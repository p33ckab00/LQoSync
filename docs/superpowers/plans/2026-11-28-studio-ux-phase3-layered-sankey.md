# Studio UX Phase 3 (layered Sankey) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The Topology Studio Sankey shows the six columns of mockup artboard 4 — Core → WAN → LibreQoS → Distro → Profile → Service — with the routers inside the flow, no column headers, service-colored ribbons into Profile and Service cards, and a live bridge total on the LibreQoS card.

**Architecture:** The service adds the bridge total (`GetCurrentThroughput`) to the LibreQoS cache it already polls, and the gateway passes it on. The Sankey model gets one pure step, `layered()`, that adds synthetic cards (`core:<router_id>`, `lqos`, `distro:<router_id>`) to the existing input and re-routes the existing segments through them. Live values move with the segments; no new live join. The canvas renders the synthetic cards, drops the stacked router cards and the column headers, and colors ribbons by service.

**Tech Stack:** Rust (service, gateway, contract), Leptos 0.8 / Wasm web UI, Playwright browser checks.

**Spec:** `docs/superpowers/specs/2026-11-25-topology-studio-ux-consolidation-design.md` section 7.3 and 9 step 3 (approved 2026-11-28); `docs/superpowers/specs/2026-11-28-sankey-libreqos-tree-mirror-design.md` (live-rate sources); mockup artboard 4.

## Global Constraints

- No registry, edit, or placement change. Core, LibreQoS, and Distro are display cards derived from the summary; they are not registry nodes.
- Show no value that the service did not send. No CPU value on the LibreQoS card (open item in the spec).
- Ribbon width stays the configured capacity; the live band stays the bright inner band (owner decision 2026-11-24).
- Each live source keeps its own freshness (live-rate spec). A stale bridge total shows no live value, never 0.
- Accessibility: each card is a real button with an accessible name; colors that tell services apart also differ in lightness; 44 px targets.
- The canvas is Wasm-only: check compile with `cargo build -p web-ui --target wasm32-unknown-unknown`; native `cargo build` does not compile it.
- Shared worktree: stage explicit paths only.

## Column rules (exact)

| Column | Card ID | Which | Value | Live |
|---|---|---|---|---|
| 0 Core | `core:<router_id>` | the router of each WAN node's source (`Source.kind == "wan"`, `router_id`) | sum of its WAN capacities | its `card_live` (MikroTik, existing) |
| 1 WAN | existing WAN cards | unchanged | unchanged | unchanged |
| 2 LibreQoS | `lqos` | one card, when at least one WAN card has an outgoing segment | sum of the WAN → next segments | bridge total (Task 1), else the sum of its incoming live |
| 3 Distro | an existing intermediate router card, else `distro:<router_id>` | the router of the group's source (`Source.router_id`), for each group card whose parent card is not already a router card | sum of its outgoing group segments | sum of its incoming live |
| 4 Profile | existing group cards | unchanged | unchanged | unchanged |
| 5 Service | existing `tier:<access>` cards | unchanged; kind label `Service` | unchanged | unchanged |

Segments keep their WAN stream (`wan`): `WAN → X` becomes `WAN → lqos` plus `lqos → X` for the same WAN; `lqos → group` becomes `lqos → distro` plus `distro → group`. Values and live values add up per `(from, to, wan)`. A WAN without a source router has no Core card. A group without a source router goes straight from `lqos` to the group.

## Card copy (exact)

- Core: kind `Core`, name = router name from the router list (else the router ID), line `<n> WANs`, button name `Configure <name>` (opens its router card).
- LibreQoS: kind `LibreQoS`, name `LibreQoS`, line = output target or `Not detected`, live `<x> Mbps live · LibreQoS` when fresh; button name `LibreQoS settings` (opens the LibreQoS step panel).
- Distro: kind `Distro`, name = router name, line = `services_line()` (Phase 2), button name `Configure <name>`.
- Service: kind `Service` (was `Service tier`).

---

### Task 1: Bridge total from the lqosd bus

**Files:**
- Modify: `src/libreqos_circuits.rs` (`Report`, `parse`, `Poller::tick`)
- Modify: `crates/web-contract/src/topology.rs` (`TopologyThroughput`)
- Modify: `crates/web-gateway/src/throughput.rs` (`Telemetry`, `compute`)
- Test: in those files

**Interfaces:**
- Produces: `Report.bridge: Option<[u64; 2]>` (`#[serde(default)]`, bits/s down, up); `pub fn parse_bridge(v: &ciborium::Value) -> Option<[u64; 2]>` reading `{"CurrentThroughput": {"bits_per_second": {"down", "up"}}}`; the tick sends `["GetAllCircuits", "GetCurrentThroughput"]` in one session and uses `responses[0]` and `responses[1]`.
- Produces: `TopologyThroughput.bridge_bps: Option<[u64; 2]>` (`#[serde(default)]`), set only when the LibreQoS cache is fresh.

- [ ] **Step 1: Failing tests**

```rust
#[test] fn the_bridge_total_reads_bits_per_second() {
    // {"CurrentThroughput":{"bits_per_second":{"down":11588072,"up":2449288}, ...}} → Some([11588072, 2449288])
}
#[test] fn a_missing_bridge_total_is_none_not_zero() { /* Value::Text("Fail") → None */ }
#[test] fn the_bridge_total_follows_the_cache_freshness() {
    // gateway: fresh cache with bridge Some → t.bridge_bps Some; cache 11 s old → None
}
```
Live probe (2026-11-28): `GetCurrentThroughput` answered `bits_per_second {down: 11588072, up: 2449288}`.

- [ ] **Step 2:** `cargo test --lib libreqos_circuits && cargo test -p web-gateway throughput` → FAIL.
- [ ] **Step 3:** Implement. A missing or malformed second response leaves `bridge: None` and does not fail the circuit read.
- [ ] **Step 4:** Same commands → PASS; the `#[ignore]` live test `reads_the_live_bus` also prints the bridge total when run by hand.
- [ ] **Step 5:** Commit `feat(libreqos): cache the bridge total from the bus`.

---

### Task 2: `layered()` in the Sankey model

**Files:**
- Modify: `crates/web-ui/src/sankey.rs` (new function and tests)

**Interfaces:**
- Consumes: `Input` from `input()`, the `TopologySummary`.
- Produces: `pub fn layered(input: Input, summary: &TopologySummary) -> Input` — called at the end of `input()`. `pub const LQOS: &str = "lqos";` `pub fn core_id(router: &str) -> String` (`core:<id>`), `pub fn distro_id(router: &str) -> String` (`distro:<id>`).

- [ ] **Step 1: Failing tests** (fixtures like `capacity_summary()`, plus WAN sources with a router):

```rust
#[test] fn six_columns_in_order() {
    // core:r0 → wan-1 → lqos → distro:r1 → source:g → tier:ppp: layout() columns 0..=5 in that order.
}
#[test] fn streams_keep_their_wan_through_the_new_cards() {
    // two WANs into one group: lqos→distro has one segment per WAN; values add up; live adds up.
}
#[test] fn an_existing_router_card_is_the_distro_column() {
    // a group whose parent is an intermediate router card: no distro:<id> card is added.
}
#[test] fn a_wan_without_a_source_router_has_no_core_card() {}
#[test] fn a_group_without_a_source_router_goes_straight_from_libreqos() {}
#[test] fn without_wan_cards_there_is_no_libreqos_card() {}
#[test] fn in_equals_out_for_the_new_cards() {
    // for core, lqos, and distro cards: the sum of incoming segment values == the sum of outgoing ones.
}
```

- [ ] **Step 2:** `cargo test -p web-ui -- sankey` → FAIL.
- [ ] **Step 3:** Implement by the Column rules. Keep the existing `tier:*` logic; add `edges` for the new cards so `layout()` puts them in their columns.
- [ ] **Step 4:** Same command → PASS, including every existing `sankey` test (update only expectations that the new columns change, and record each in the ledger).
- [ ] **Step 5:** Commit `feat(web): add Core, LibreQoS, and Distro columns to the Sankey model`.

---

### Task 3: Render the six columns

**Files:**
- Modify: `crates/web-ui/src/topology_canvas.rs` (card rendering, `headers`, router stack, add-router card, `live_of`, `tier_card`)
- Modify: `crates/web-ui/src/topology_canvas_model.rs` (`tier_name` kind text if needed)
- Modify: `crates/web-ui/style.css`
- Test: `tools/frontend/topology-canvas-check.cjs` (and every check that uses the stacked router cards or `Add router` on the canvas)

- [ ] **Step 1: Failing browser assertions:** the canvas has cards `Configure Core-01` (column 0), `LibreQoS settings` (column 2), `Configure Access-01` (column 3); `data-column` of `tm-node-wan-north` is 1 and of `tier:ppp` is 5; no `.sankey-column-head`; no `.canvas-router-card`; the `Core router` step panel lists `Spare-01` under `Other routers` with `Configure Spare-01`; Enter on the LibreQoS card opens the `LibreQoS` dialog; a card's text is at least 12 px at the default fit on 1440 × 900 (`getComputedStyle` × the layer scale).
- [ ] **Step 2:** Run the canvas check → FAIL.
- [ ] **Step 3:** Implement the card copy above. Core and Distro cards open `CanvasEditor::Router(id)`; the LibreQoS card opens `Panel::Step(Step::Libreqos)`. Remove the column headers, the stacked `canvas-router-card`s, and the canvas `Add router` card (Add router stays in the setup control and the Core and Distro panels). Add `Other routers` (enabled or not, without a Core or Distro role) to the Core step panel. `live_of("lqos")` uses `bridge_bps[0]` when present.
- [ ] **Step 4:** Move every browser check that used the stacked router cards or the canvas `Add router` card to the new cards or the step panels; keep their assertions. Run the whole browser gate → all PASS except the known `pulse-check` SKIP.
- [ ] **Step 5:** Commit `feat(web): draw the six Sankey columns with routers in the flow`.

---

### Task 4: Service colors

**Files:**
- Modify: `crates/web-ui/src/sankey.rs` (`Ribbon.service: Option<String>`), `crates/web-ui/src/topology_canvas.rs` (ribbon `data-service`, legend), `crates/web-ui/style.css`
- Test: `sankey.rs` tests and `topology-canvas-check.cjs`

- [ ] **Step 1: Failing tests:** `ribbons_into_profile_and_service_cards_carry_their_service` (a ribbon whose `to` is a group card of access `ppp` or `tier:ppp` has `service == Some("ppp")`; WAN → LibreQoS ribbons have `None`); browser: `path.sankey-ribbon[data-service="ppp"]` exists and the legend has `PPPoE`, `DHCP / IPoE`, `Hotspot` entries for the services present.
- [ ] **Step 2:** Run → FAIL.
- [ ] **Step 3:** Implement: service colors PPPoE `#2563eb`, DHCP `#7c3aed`, Hotspot `#d97706` at the ribbon opacity, with distinct lightness in both themes; WAN ribbons keep their WAN tone.
- [ ] **Step 4:** Run → PASS.
- [ ] **Step 5:** Commit `feat(web): color Profile and Service ribbons by service`.

---

### Task 5: Checks, screenshots, owner stop

- [ ] **Step 1:** `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` and the whole browser gate → all pass.
- [ ] **Step 2:** Screenshots on the browser fixture at 1440 × 900, 1280 × 720, and dark mode (the script in the session scratchpad `shots.cjs`); compare with artboard 4; list any difference in the ledger.
- [ ] **Step 3:** Stop for the owner: screenshot review, then a deploy window.

## Review Focus

1. A WAN whose source router is not in the router list (removed router): the Core card shows the router ID, and Configure opens nothing broken (a "router not found" state). Test in Task 3.
2. Two WANs on two different core routers: two Core cards, each with only its WANs. Test in Task 2.
3. A stale bridge total: the LibreQoS card shows its incoming WAN live sum or no live value, never 0 and never a stale bridge value. Test in Task 1 (`bridge_bps` None when stale) and Task 3.
4. A projection (preview overlay) active: the new cards are inert like the other saved cards (they sit in the same saved layer). Test in Task 3.
5. Subscriber metric (no capacity data): the six columns still appear with subscriber-count ribbons. Test in Task 2 (`without_capacity_the_six_columns_count_subscribers`).
