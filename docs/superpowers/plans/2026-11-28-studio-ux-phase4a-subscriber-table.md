# Studio UX Phase 4A: Subscriber Table, Search, Card, Path, Exceptions Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** From a Service card or the canvas search, open a table of subscribers. Select a subscriber to see its card and its continuous path on the Sankey. Show the exceptions as one group in the status details.

**Architecture:** The gateway adds one paged read, `GET /api/v1/topology/subscribers`. It reads the existing subscriber rows of `topology.json` and joins the live rate from `libreqos-circuits.json` by IP address. The service does not change. The Web UI adds a side panel with the table and the subscriber card. The card uses the existing `ChangeDialog` for Pin, Release, and Change plan. The Sankey draws the subscriber path from the card graph it already has.

**Tech Stack:** Rust, axum (web-gateway), Leptos 0.8 / Wasm (web-ui), Playwright browser checks on the browser fixture.

**Spec:** `docs/superpowers/specs/2026-11-25-topology-studio-ux-consolidation-design.md`: sections 7.3 (last bullet), 7.4, 7.7, 7.8, and 9 item 4.

## Scope split (Phase 4A and 4B)

Phase 4 of the spec is split into two plans:

- **4A (this plan):** the subscriber table, the search, the subscriber card, the selected subscriber path, and the grouped exceptions. They use data that the service already writes.
- **4B (later):** the speed source, each rejected source with its reason, and the WAN reason (allocation, rebalance, failover, or pin). The service does not record these values today. `CompiledPriority::read` (`src/topology_manager/legacy_rate.rs`) returns only the rate, and `RoutingState` (`src/topology_manager/routing_balance.rs`) keeps only the assigned WAN. Both are engine changes that touch the PPP speed plan (`2026-11-25-ppp-router-speed-settings.md`, on hold until the week of 2026-11-30). Spec section 5 says: "Show no value that the service did not send." Thus 4A shows no speed source column and no WAN reason.
- **Scheduler design:** the "Manage profiles" link and the "Schedule profiles" panel come with the scheduler design. 4A shows the Schedule column with "—" only (spec 7.7).

## Global Constraints

- Show no value that the service did not send. A missing value shows "—". A stale live rate shows "stale", never 0.
- Use Mbps and Gbps in the UI. The contract keeps bps for live rates and Mbps for speeds (as `Active.max_mbps`).
- The gateway reads caches only. A read starts no router I/O.
- Browser input is bounded: each query field is at most 128 bytes (`Read::valid`).
- One page stays under `BUDGET` (60 KiB) and at most `MAX_PAGE` rows, as the Assignments read.
- Each icon has a visible label or a tooltip and an accessible name. No internal text in the UI (spec 7.8).
- Keep List view as the keyboard and screen-reader alternative to the canvas.
- Persisted text (code comments, docs, commits) is ASD-STE100 English. Every commit ends with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Stage explicit paths only. Never `git add -A`.

## Review Focus

1. A search with no match: the table says `No subscriber matches "<text>".`; it is never an empty box. Test in Task 2 (browser).
2. Live telemetry stale or absent: the Live column shows "stale" or "—", never "0 Mbps". Test in Task 1 (`live_bps` is `None` when stale) and Task 2 (cell text).
3. An offline subscriber (no `active`): IP, Profile, WAN, and Live show "—"; the card says "Offline. No path on the canvas."; no path is drawn. Test in Task 2 (cells), Task 3 (card), and Task 4 (`route` gives `None`).
4. The cursor expires after a new snapshot (`TopologyReply::Expired`): the table loads the first page again and says "The list changed. Showing the first page again." Test in Task 2 (browser, route a 410/Expired reply).
5. A subscriber with a PPP and a DHCP identity: the `kind=ppp` and the `kind=dhcp` filters both list it, once each; the name comes from its first linked observation. Test in Task 1.

---

### Task 1: Subscriber rows read in the gateway

**Files:**
- Modify: `crates/web-contract/src/topology.rs` (add `SubscriberRow`; add `TopologyReply::Subscribers(Page<SubscriberRow>)`)
- Modify: `crates/web-gateway/src/topology.rs` (add `Read::Subscribers(PageQuery)`, `subscriber_rows`, extend `Read::valid`)
- Modify: `crates/web-gateway/src/broker.rs` (`Request::Topology` passes the telemetry for this read)
- Modify: `crates/web-gateway/src/http.rs` (route `GET /api/v1/topology/subscribers`)
- Test: `crates/web-gateway/src/topology.rs` tests

**Interfaces:**
- Produces:

```rust
/// One row of the subscriber table. The browser shows it; it calculates nothing from it.
pub struct SubscriberRow {
    pub id: String,
    /// The name of the first linked observation, else the last `/` part of the first account reference.
    pub name: String,
    /// `ppp`, `dhcp`, or `hotspot`: the kind of the first identity.
    pub kind: String,
    pub router_id: Option<String>,
    pub ips: Vec<String>,
    /// Non-empty MAC addresses of the linked observations, without duplicates.
    pub macs: Vec<String>,
    /// The profile (group) node: `Active.node`.
    pub node: Option<String>,
    pub wan: Option<String>,
    pub pin: Option<String>,
    pub plan_id: Option<String>,
    pub max_mbps: Option<[f64; 2]>,
    /// `online` when active in the preview, else `offline`.
    pub state: String,
    pub fallback: bool,
    /// Sum of the LibreQoS host rates of `ips`, bits/s down and up. `None`: stale, absent, or no host.
    pub live_bps: Option<[u64; 2]>,
}
```

  - `pub fn subscriber_rows(view: &TopologyView, telemetry: Option<&crate::throughput::Telemetry>, q: &PageQuery, now: u64) -> TopologyReply` (in `crates/web-gateway/src/topology.rs`).
  - `GET /api/v1/topology/subscribers?kind=&state=&q=&cursor=` returns `Page<SubscriberRow>`; an expired cursor gives the same reply as the Assignments read.

- [ ] **Step 1: Write the failing tests** in `crates/web-gateway/src/topology.rs` tests, on a view with the four fixture subscribers (copy the rows of `browser_fixture.rs` lines 709–712 and their observations):
  - `subscriber_rows_filter_by_kind_and_list_two_identities_once`: `kind=ppp` gives ids `[02, 03, 04]`; `kind=dhcp` gives `[02, 06]`; row 02 has `name == "account-02"`.
  - `subscriber_rows_find_by_ip_and_mac`: `q="192.0.2.16"` gives `[06]`; `q="02:00:00:00:00:06"` gives `[06]` (MAC from the observation `client-06`, set its `mac` in the test view); `q="ACCOUNT-03"` gives `[03]`.
  - `subscriber_rows_state_filter`: `state=offline` gives `[04]`; `state=fallback` gives `[]` (no fixture row has `fallback`), and one row with `fallback: true` gives that row.
  - `subscriber_rows_join_live_rates_only_when_fresh`: telemetry with host `192.0.2.12` at 40 Mbps down and 5 Mbps up gives row 02 `live_bps == Some([40_000_000, 5_000_000])`; row 04 (offline) has `None`; the same telemetry with `stale: true`, or `updated` older than the throughput stale limit, gives `None` for all rows.
  - `subscriber_read_input_is_bounded`: `Read::Subscribers(PageQuery { q: Some("x".repeat(129)), ..Default::default() }).valid() == false`.

- [ ] **Step 2: Run the tests.** Run: `cargo test -p web-gateway subscriber_r` Expected: FAIL (no `SubscriberRow`, no `Read::Subscribers`).

- [ ] **Step 3: Implement.** `SubscriberRow` derives `Clone, Debug, PartialEq, Serialize, Deserialize`. In `subscriber_rows`, filter before the page cut and reuse `page()` and `text()`. For freshness, use the same rule as `throughput::compute` (extract it into `pub(crate) fn fresh(t: &Telemetry, now: u64) -> bool` in `throughput.rs` if it is inline). A host rate is in Mbps in the cache; convert to bits/s with `(mbps * 1_000_000.0).round() as u64`. The broker loads `TELEMETRY` with `crate::overview::read` only for `Read::Subscribers`.

- [ ] **Step 4: Run the tests.** Run: `cargo test -p web-gateway` Expected: PASS, with the earlier tests unchanged.

- [ ] **Step 5: Commit.** `git add crates/web-contract/src/topology.rs crates/web-gateway/src/topology.rs crates/web-gateway/src/broker.rs crates/web-gateway/src/http.rs crates/web-gateway/src/throughput.rs` then `git commit -m "feat(web-gateway): read subscriber rows with live rates"`

---

### Task 2: Subscriber table panel, Open subscribers, and search

**Files:**
- Create: `crates/web-ui/src/subscriber_table.rs` (component `SubscriberTable`)
- Create: `crates/web-ui/src/subscriber_table_model.rs` (pure cell text; gated like `topology_setup_model`)
- Modify: `crates/web-ui/src/main.rs` (modules)
- Modify: `crates/web-ui/src/topology_canvas.rs` (signals, Service card popover button, header search field, mount the panel)
- Modify: `crates/web-ui/style.css` (`.subscriber-side`, table)
- Create: `tools/frontend/studio-subscriber-table-check.cjs`; Modify: `tools/frontend/check-all.sh` (add the check)
- Test: `subscriber_table_model.rs` tests and the new browser check

**Interfaces:**
- Consumes: `GET /api/v1/topology/subscribers` and `SubscriberRow` (Task 1).
- Produces:

```rust
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TableQuery { pub kind: Option<String>, pub q: String,
    /// `online`, `offline`, or `fallback`; passed to the read as `state`.
    pub state: Option<String> }

pub(crate) struct Cells { pub name: String, pub ip: String, pub profile: String, pub distro: String,
    pub wan: String, pub speed: String, pub live: String, pub state: String, pub schedule: String }

pub(crate) fn cells(row: &SubscriberRow, node_name: &dyn Fn(&str) -> Option<String>,
    router_name: &dyn Fn(&str) -> Option<String>) -> Cells;

#[component] pub(crate) fn SubscriberTable(session: RwSignal<Option<Principal>>,
    query: RwSignal<Option<TableQuery>>, picked: RwSignal<Option<SubscriberRow>>,
    node_name: Callback<String, Option<String>>, router_name: Callback<String, Option<String>>,
    /// The canvas hosts the change dialog (Task 3).
    action: RwSignal<Option<Change>>) -> impl IntoView;
```

  - The canvas owns `table_query: RwSignal<Option<TableQuery>>` (`None`: the panel is closed) and `picked: RwSignal<Option<SubscriberRow>>`.

- [ ] **Step 1: Write the failing model tests** in `subscriber_table_model.rs`:
  - `cells_of_an_online_subscriber`: row 02 with `max_mbps [100, 50]`, `live_bps [12_300_000, 1_000_000]`, node `tm-node-ppp-north` named "PPPoE access", router named "Access-01", wan named "WAN North", `pin: None` → `speed == "100 / 50 Mbps"`, `live == "12.3 Mbps"`, `state == "Online"`, `profile == "PPPoE access"`, `distro == "Access-01"`, `wan == "WAN North"`, `schedule == "—"`.
  - `cells_of_an_offline_subscriber`: no node, no wan, no ips, no live → `ip`, `profile`, `wan`, `live` are all `"—"`; `state == "Offline"`.
  - `a_pinned_wan_says_so`: `pin == wan` → `wan == "WAN South · pinned"`.
  - `speeds_above_1000_mbps_use_gbps`: `max_mbps [2500, 1000]` → `"2.5 / 1 Gbps"`.

- [ ] **Step 2: Run the tests.** Run: `cargo test -p web-ui subscriber_table` Expected: FAIL.

- [ ] **Step 3: Implement the model, the component, and the entry points.**
  - The panel is a non-modal side panel on the right of the canvas: `<section class="subscriber-side" role="region" aria-label="Subscribers · <service name or search>">`, with a Close button (`aria-label="Close subscribers"`) and Escape to close. The canvas stays visible (the path of Task 4 shows next to it).
  - Table head, in this order: Name, IP address, Profile, Distro, WAN, Speed, Live, State, Schedule. A row is a `<tr>` with a button in the Name cell (`aria-label="Select <name>"`); a click or Enter sets `picked`.
  - Above the table: a filter field (`aria-label="Filter subscribers"`) that loads page 1 on input, a count `"<total> subscribers"`, and "Load more" while `next_cursor` is `Some`.
  - Empty result: `No subscriber matches "<q>".` when `q` is not empty, else `No subscribers for this service.`
  - Expired cursor: load page 1 again and show `The list changed. Showing the first page again.`
  - Service card entry: the tier card details popover (`details` closure, tier branch) gets a button "Open subscribers" that sets `table_query` to `Some(TableQuery { kind: Some(<ppp|dhcp|hotspot>), ..Default::default() })`.
  - Search entry: a search field in the Sankey toolbar row (`<input type="search" aria-label="Find subscriber" placeholder="Name, IP, or MAC">`). Enter with text sets `table_query` to `Some(TableQuery { q, ..Default::default() })`.
  - Node and router names: `node_name` reads the canvas `nodes` signal; `router_name` reads `router_workspace.ctx.inventory`.

- [ ] **Step 4: Write the browser check** `tools/frontend/studio-subscriber-table-check.cjs` (copy the login and canvas wait of `topology-canvas-check.cjs`):
  - The PPPoE Service card → Enter → "Open subscribers" → the region `Subscribers · PPPoE` lists 3 rows; the row `account-02` shows `PPPoE access`, `Access-01`, `WAN North`, `100 / 50 Mbps`, a `Mbps` live value, `Online`, `—`.
  - The row `account-04` shows `Offline` and `—` for IP, Profile, WAN, and Live.
  - Filter `account-03` → 1 row; filter `nomatch` → text `No subscriber matches "nomatch".`
  - Header search `192.0.2.16` + Enter → the region lists `client-06` only.
  - Route `**/api/v1/topology/throughput` and `**/api/v1/topology/subscribers*` to set every `live_bps` to `null` → the Live cells show `—`, never `0 Mbps`.
  - Route the next page request to answer as the gateway answers an expired cursor → the notice `The list changed. Showing the first page again.` shows.
  - Escape closes the panel and returns focus to the element that opened it.
  - No sideways page scroll at 1440, 768, and 390 px with the panel open.

- [ ] **Step 5: Run the checks.** Run: `cargo test -p web-ui subscriber_table` and `CHECKS="studio-subscriber-table-check topology-canvas-check" STAGES=browser tools/frontend/check-all.sh` (with the browser gate environment). Expected: PASS.

- [ ] **Step 6: Commit.** `git add` the files of this task, then `git commit -m "feat(web-ui): open a subscriber table from a Service card or the search"`

---

### Task 3: Subscriber card with Pin, Release, and Change plan

**Files:**
- Modify: `crates/web-ui/src/subscriber_table.rs` (the card below the table)
- Modify: `crates/web-ui/src/topology_canvas.rs` (mount `crate::topology_forms::ChangeDialog` once for the canvas `action` signal; reload the table after a save)
- Test: `tools/frontend/studio-subscriber-table-check.cjs`

**Interfaces:**
- Consumes: `picked` and `action` (Task 2); `Change::SubscriberPin(String, Option<String>)` and `Change::SubscriberPlan(String, Option<String>)` (existing, `topology_model.rs`); `ChangeDialog { session, data, action, reload }` (existing, `topology_forms.rs`).

- [ ] **Step 1: Add the failing browser steps** to the check:
  - Select `account-03` → the region `Subscriber account-03` shows `Download 100 Mbps · Upload 50 Mbps`, `WAN North`, `Pinned to WAN South`, `PPPoE access`, `Access-01`, `Access 100`, and the buttons "Change or release pin" and "Change plan".
  - Select `account-02` (no pin) → the button is "Pin to WAN"; it opens the dialog of `Change::SubscriberPin`; a choice of `WAN South` sends the edit `{kind:'subscriber.pin', subscriber_id:'tm-sub-0000000000000002', wan_node_id:'tm-node-wan-south'}` (capture it as `topology-canvas-check` captures edits).
  - Select `account-04` (offline) → the card says `Offline. No path on the canvas.`
  - With the topology lock active (route `writer` to `unknown` as `studio-shell-check` does), the action buttons are disabled.

- [ ] **Step 2: Run the check.** Expected: FAIL.

- [ ] **Step 3: Implement the card.** `<section role="region" aria-label="Subscriber <name>">` below the table, shown while `picked` is `Some`. Lines: speed (`Download <d> · Upload <u>` with the Mbps/Gbps rule of Task 2), live, WAN (`<wan name>`, then `Pinned to <pin name>` when `pin` is `Some`), profile, distro, local plan (plan name from `summary.plans`, else `Source rate (no local plan)`). Buttons: "Pin to WAN" when `pin` is `None`, else "Change or release pin" (the existing dialog has the "No pin" choice), and "Change plan". Disable them with `crate::topology_forms::blocked(data).is_some()`. After the dialog saves, load the current page again and keep `picked` on the same id.

- [ ] **Step 4: Run the check.** Expected: PASS.

- [ ] **Step 5: Commit.** `git commit -m "feat(web-ui): add the subscriber card with pin and plan actions"`

---

### Task 4: The path of the selected subscriber on the Sankey

**Files:**
- Modify: `crates/web-ui/src/sankey.rs` (`route`, `thread`)
- Modify: `crates/web-ui/src/topology_canvas.rs` (draw the path, dim the ribbons)
- Modify: `crates/web-ui/style.css` (`.sankey-path`)
- Test: `sankey.rs` tests and `studio-subscriber-table-check.cjs`

**Interfaces:**
- Consumes: `picked` (Task 2); `Input.edges`, `Input.segments`, `Sankey.cards` (existing).
- Produces:

```rust
/// The card IDs from `from` to `to` along the structure and the streams, both ends included.
/// `None` when no such path exists. The shortest path wins; ties keep the input order.
pub fn route(i: &Input, from: &str, to: &str) -> Option<Vec<String>>;
/// One SVG path through the cards: from the right middle of each card to the left middle of the next.
pub fn thread(s: &Sankey, ids: &[String]) -> Option<String>;
```

- [ ] **Step 1: Write the failing tests** in `sankey.rs`:
  - `a_subscriber_route_passes_libreqos_and_its_distro`: on `layered_summary(&[("wan-1","wan-1",Some("r0"),1000.0)], &[("g1","wan-1","source:g",Some("r1"),300.0)])`, `route(&input(&s, None), "wan-1", "source:g") == Some(vec!["wan-1", LQOS, &distro_id("r1"), "source:g"])` (as owned strings).
  - `no_route_without_a_path`: `route(.., "source:g", "wan-1") == None`, and `route(.., "wan-1", "missing") == None`.
  - `the_thread_is_one_path_through_the_cards`: `thread(&layout(..), &ids)` starts with `M` at the right middle of `wan-1` and has one `C` command for each card pair (3); a missing card ID gives `None`.

- [ ] **Step 2: Run the tests.** Run: `cargo test -p web-ui route thread` Expected: FAIL.

- [ ] **Step 3: Implement.** `route` is a breadth-first search over `edges` and the `from → to` pairs of `segments`. In the canvas, a `Memo` gives the path IDs: the WAN card and the profile card are the `card_id` (else the node ID) of `picked.wan` and `picked.node` in the canvas nodes; the IDs are `route(wan_card, profile_card)` plus `tier:<picked.kind>`. Draw `<path class="sankey-path" d=…/>` in the ribbon SVG, above the ribbons. While a path shows, every ribbon gets `dim`. No path for an offline subscriber or a missing route.

- [ ] **Step 4: Add the browser steps:** select `account-02` → one `path.sankey-path` exists and every `path.sankey-ribbon` has the class `dim`; select `account-04` → no `path.sankey-path`; close the panel → no path and no dimmed ribbon.

- [ ] **Step 5: Run the tests and the check.** Expected: PASS.

- [ ] **Step 6: Commit.** `git commit -m "feat(web-ui): draw the path of the selected subscriber"`

---

### Task 5: Grouped exceptions in the status details

**Files:**
- Modify: `crates/web-contract/src/topology.rs` (`TopologySummary.subscribers_fallback: u64`, `#[serde(default)]`)
- Modify: `crates/web-gateway/src/topology.rs` (`summary()` counts `active.fallback`)
- Modify: `crates/web-ui/src/topology_canvas_model.rs` (`exceptions`)
- Modify: `crates/web-ui/src/topology_canvas.rs` (the "Needs attention" group in the status details)
- Test: gateway and model unit tests, `topology-canvas-check.cjs`

**Interfaces:**
- Produces:

```rust
pub(crate) enum Exception {
    WanDown(Vec<String>),          // WAN names with wan_health.state == "unavailable"
    ReadFailed(Vec<String>),       // collection routers with state "failed" or "unreachable"
    Fallback(u64),                 // subscribers in the fallback node
}
pub(crate) fn exceptions(s: &TopologySummary) -> Vec<Exception>;
```

- [ ] **Step 1: Write the failing tests:**
  - gateway: `summary_counts_fallback_subscribers`: two rows with `active.fallback == true` give `subscribers_fallback == 2`.
  - model: `exceptions_group_wan_down_read_failures_and_fallback`: a summary with one WAN `unavailable`, one router `unreachable`, and `subscribers_fallback: 3` gives the three entries in that order; a clean summary gives an empty list.

- [ ] **Step 2: Run the tests.** Expected: FAIL.

- [ ] **Step 3: Implement.** In the status details popover, a group "Needs attention" lists one line for each entry: `WAN down: <names>`, `Router read failed: <names>`, and `<n> subscribers in the fallback node` with a button "Show" that sets `table_query` to `Some(TableQuery { state: Some("fallback".into()), ..Default::default() })`. No group when the list is empty.

- [ ] **Step 4: Add the browser steps** to `topology-canvas-check.cjs`: route `**/api/v1/topology` to set the state of the collection router `Access-01` to `unreachable` and `subscribers_fallback: 2` → the status details show `Router read failed: Access-01` and `2 subscribers in the fallback node`; "Show" opens the subscriber region. Without the route (all fixture routers `online`, no fallback), the group "Needs attention" is absent.

- [ ] **Step 5: Run the tests and the checks.** Expected: PASS.

- [ ] **Step 6: Commit.** `git commit -m "feat(web): group the exceptions in the status details"`

---

### Task 6: Checks, screenshots, owner stop

- [ ] **Step 1:** `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo clippy -p web-ui --target wasm32-unknown-unknown -- -D warnings && cargo test --workspace` and the whole browser gate (`STAGES="rust browser"`) → all pass (`pulse-check` SKIP is known).
- [ ] **Step 2:** Screenshots on the browser fixture at 1440 × 900, 1280 × 720, 390 × 844, and dark mode: the table open from PPPoE, a selected subscriber with its path, the card, and the status details with "Needs attention". Record the differences from spec 7.7 in the ledger.
- [ ] **Step 3:** The final whole-branch review (one fresh reviewer), fix its findings, then stop for the owner: screenshot review and a deploy window.
