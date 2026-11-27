# Sankey live rates (LibreQoS Tree mirror) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The Topology Studio Sankey shows the LibreQoS Tree page rates for circuits, groups, and services, and the MikroTik interface rates for WAN and Core cards.

**Architecture:** The `lqosync3` service reads the lqosd bus (`GetAllCircuits`) each 2 s and writes `libreqos-circuits.json`. The WAN monitor adds the interface byte counters to its existing `/interface/print` read and writes `wan-rates.json` each probe. The web gateway joins both caches to the topology view (it reads caches only). The Sankey uses each source with its own freshness.

**Tech Stack:** Rust 2024, tokio (`net`, `io-util`), `ciborium` 0.2.2 (already a dependency), serde, Leptos/Wasm web UI.

**Spec:** `docs/superpowers/specs/2026-11-28-sankey-libreqos-tree-mirror-design.md` (approved 2026-11-28).

## Global Constraints

- All reads are read-only. No write to a router or to lqosd.
- No new runtime dependency. Use `ciborium` for CBOR.
- The web gateway reads service caches only. It does not open the bus or a router session.
- Bus socket default: `/run/lqos/bus`. Config key `libreqos.v3_bus_socket`.
- Bus framing (verified on LibreQoS 3.0.7.202611272107): client sends `LREQ`, server replies `LREP`; then u64 LE `0`, u64 LE total body length, u32 LE first-chunk length, CBOR body. A reply body over 8192 bytes comes in chunks; each next chunk has a u32 LE length prefix. Request body `{"requests":[...]}` (no `persist`). Reply body `{"responses":[...]}`. Floats are CBOR f16.
- Rate conversion: `bytes_per_second × 8 / 1e6` = Mbps; `rtt_current_p50_nanos / 1e6` = ms. A missing value stays `None`, never 0.
- Bus poll: each 2 s. LibreQoS source is stale after 10 s.
- WAN rate: counter delta × 8 ÷ seconds between two reads. `rx` = download, `tx` = upload. WAN rates are stale after 3 × `wan_monitor.interval_secs` (30 s at the default 10 s).
- A stale source shows "stale" or no value, never 0, and does not hide the other source.
- Source names in the contract: `"libreqos"` and `"mikrotik"`. Tooltip text: "LibreQoS" and "MikroTik interface counter".
- Do not remove the DPDK host sample (`subscriber-telemetry.json`); the TUI uses it.
- Shared worktree: stage explicit paths only (`git add <path>`), never `git add -A`.

## Deviation from the spec (builder call)

The spec puts the WAN rate into the WAN snapshot and the topology view. The service writes
`topology.json` only once in each runner cycle (minutes), so a 10 s rate there is old when
the gateway reads it. This plan writes the WAN rates to their own cache, `wan-rates.json`,
from the probe task after each probe. The gateway reads it next to `topology.json`. The
placement snapshot (`WanSnapshot`) stays unchanged, so rates cannot trigger a placement
change.

## Review Focus

1. lqosd restarts, or the socket is missing: the reader marks the cache stale with a reason, retries each 2 s, logs one warning (not one each 2 s), and never panics. Test in Task 2.
2. A reply with a body length larger than 4 MiB: the client rejects it before it allocates. Test in Task 1.
3. A router reboot resets the byte counters, or the session reconnects: no negative or huge rate for that interval. Test in Task 3.
4. A circuit with an IPv6 address or with several addresses: each address is one row; an address shape that the parser does not know is skipped and counted, not fatal. Test in Task 2.
5. The wall clock goes back (`now < updated`): both sources show stale, not a future age. Test in Task 4.

---

### Task 1: lqosd bus client

**Files:**
- Create: `src/lqos_bus.rs`
- Modify: `src/lib.rs` (add `mod lqos_bus;` next to `mod subscriber_stats;`)
- Test: in `src/lqos_bus.rs` (`#[cfg(test)] mod tests`)

**Interfaces:**
- Produces: `pub(crate) async fn request(path: &Path, requests: Vec<ciborium::Value>, limit: Duration) -> anyhow::Result<Vec<ciborium::Value>>` — one connection, one session, returns the `responses` array in order.
- Produces: `pub(crate) const MAX_BODY: u64 = 4 * 1024 * 1024;`

- [ ] **Step 1: Write the failing tests**

Each test starts a `tokio::net::UnixListener` in a `tempfile::tempdir()` that plays the server side of the framing in Global Constraints.

```rust
#[tokio::test]
async fn a_ping_round_trips_through_the_framing() {
    // Server: expects b"LREQ", sends b"LREP", reads header (0, n, n) + CBOR body
    // {"requests":["Ping"]}, replies with header + CBOR {"responses":["Ack"]}.
    let r = request(&sock, vec![Value::Text("Ping".into())], Duration::from_secs(2)).await.unwrap();
    assert_eq!(r, vec![Value::Text("Ack".into())]);
    // The server asserts the request body has no "persist" key.
}

#[tokio::test]
async fn a_reply_in_several_chunks_is_joined() {
    // Server replies with a 10_246-byte body: header (0, 10_246, 8_192), 8_192 bytes,
    // then u32 LE 2_054 and the remaining 2_054 bytes.
    let r = request(&sock, vec![Value::Text("GetAllCircuits".into())], secs(2)).await.unwrap();
    assert_eq!(r.len(), 1); // decodes to the full CBOR value
}

#[tokio::test]
async fn half_precision_floats_decode() {
    // Reply body holds f16 0x5060 (35.0) and 0x60b0 (600.0).
    assert_eq!(float_at(&r, ..), 35.0);
    assert_eq!(float_at(&r, ..), 600.0);
}

#[tokio::test]
async fn a_wrong_magic_is_an_error() {
    // Server answers b"NOPE" instead of b"LREP".
    assert!(request(..).await.unwrap_err().to_string().contains("magic"));
}

#[tokio::test]
async fn a_body_over_the_limit_is_rejected_before_reading() {
    // Server header announces MAX_BODY + 1 and sends nothing more.
    assert!(request(..).await.unwrap_err().to_string().contains("too large"));
}

#[tokio::test]
async fn a_silent_server_times_out() {
    // Server accepts and never answers; limit 200 ms.
    assert!(request(.., Duration::from_millis(200)).await.is_err());
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --lib lqos_bus`
Expected: FAIL (module or `request` not defined).

- [ ] **Step 3: Implement `request` in `src/lqos_bus.rs`**

Wrap the whole exchange in `tokio::time::timeout(limit, ..)`. Encode `{"requests": requests}` with `ciborium::into_writer`. Read the 20-byte reply header, check `total <= MAX_BODY`, read the first chunk (`first` bytes), then read `(u32 LE len, bytes)` chunks until `total` bytes. Decode with `ciborium::from_reader` into `Value`, take the `"responses"` array, else error `"bus reply has no responses"`. Module doc line: the bus is an internal LibreQoS interface; the framing was verified on 3.0.7.202611272107.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --lib lqos_bus`
Expected: 6 passed.

- [ ] **Step 5: Commit**

```bash
git add src/lqos_bus.rs src/lib.rs
git commit -m "feat(libreqos): read the lqosd bus"
```

---

### Task 2: LibreQoS circuit cache

**Files:**
- Create: `src/libreqos_circuits.rs`
- Modify: `src/lib.rs` (`mod libreqos_circuits;`)
- Modify: `src/config.rs:126-140` (add `pub v3_bus_socket: String` to `Libreqos`)
- Modify: `config/defaults.toml:40` (add `v3_bus_socket = "/run/lqos/bus"   # read-only lqosd bus: circuit rates for the Sankey`)
- Modify: `src/worker_util.rs:317-345` (`Settings`: add `bus_socket: String`, `dpkg_status: String`; fill from `cfg.libreqos.v3_bus_socket` and `cfg.libreqos.dpkg_status`)
- Modify: `src/worker_util.rs:464-590` (start the task next to `subscriber_task`; abort it in the same place)
- Test: in `src/libreqos_circuits.rs`

**Interfaces:**
- Consumes: `crate::lqos_bus::request` (Task 1); `crate::files::write_private(path, bytes)`; `crate::detect::package_version(status, "libreqos")`.
- Produces: `pub const CACHE: &str = "libreqos-circuits.json";` `pub const MAX_AGE: u64 = 10;` `pub const POLL_SECS: u64 = 2;`
- Produces (JSON shape that Task 4 reads; field names fixed):

```rust
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Report {
    pub version: u32,                 // 1
    pub updated: u64,                 // unix seconds of the last good read, 0 = none
    pub stale: bool,
    pub reason: Option<String>,
    pub libreqos_version: Option<String>,
    pub unparsed: u64,                // circuit rows with an address shape we do not know
    pub hosts: BTreeMap<String, BTreeMap<IpAddr, Rate>>, // one key: "libreqos"
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Rate { pub down_mbps: Option<f64>, pub up_mbps: Option<f64>, pub rtt_ms: Option<f64> }
```

- Produces: `pub fn parse(responses: &[ciborium::Value]) -> anyhow::Result<(BTreeMap<IpAddr, Rate>, u64)>`; `pub struct Tracker { pub report: Report }` with `pub fn record(&mut self, result: anyhow::Result<(BTreeMap<IpAddr, Rate>, u64)>, now: u64, libreqos_version: Option<String>)`; `pub(crate) fn start(changes: watch::Receiver<Settings>) -> JoinHandle<()>`.

- [ ] **Step 1: Write the failing tests**

Build the CBOR input from the live probe shape: `{"CircuitData": [{"ip": {"V4": [10,0,100,248]}, "bytes_per_second": {"down": 833003, "up": 75313}, "rtt_current_p50_nanos": {"down": 12000000, "up": null}, "circuit_id": "TX9XXZ31", ...}]}`.

```rust
#[test]
fn circuit_rates_convert_to_mbps_and_ms() {
    let (hosts, unparsed) = parse(&[circuit_data(..)]).unwrap();
    let r = &hosts[&"10.0.100.248".parse::<IpAddr>().unwrap()];
    assert_eq!(r.down_mbps, Some(6.664024));
    assert_eq!(r.up_mbps, Some(0.602504));
    assert_eq!(r.rtt_ms, Some(12.0)); // down p50; None when both are null
    assert_eq!(unparsed, 0);
}

#[test]
fn an_unknown_address_shape_is_counted_not_fatal() {
    // one row with {"ip": {"V9": [1]}} and one good V4 row
    let (hosts, unparsed) = parse(&[..]).unwrap();
    assert_eq!((hosts.len(), unparsed), (1, 1));
}

#[test]
fn an_ipv6_row_and_several_addresses_each_give_a_row() {
    // V6 as 16 bytes and as 8 u16 segments both parse; two rows of one circuit_id give two hosts
}

#[test]
fn a_reply_that_is_not_circuit_data_is_an_error() {
    assert!(parse(&[Value::Text("Fail".into())]).is_err());
}

#[test]
fn a_failed_read_keeps_the_last_rates_and_marks_stale() {
    let mut t = Tracker::default();
    t.record(Ok((one_host(), 0)), 100, Some("3.0.7.202611272107".into()));
    t.record(Err(anyhow!("connection refused")), 102, None);
    assert!(t.report.stale);
    assert_eq!(t.report.updated, 100);
    assert_eq!(t.report.hosts["libreqos"].len(), 1);
    assert_eq!(t.report.reason.as_deref(), Some("LibreQoS bus unavailable"));
    assert_eq!(t.report.libreqos_version.as_deref(), Some("3.0.7.202611272107"));
}

#[test]
fn a_decode_failure_names_the_format() {
    t.record(Err(FormatError.into()), 102, None);
    assert_eq!(t.report.reason.as_deref(), Some("LibreQoS bus format not recognized"));
}

#[tokio::test]
async fn the_task_writes_the_cache_and_warns_once_when_the_socket_is_missing() {
    // Settings with bus_socket = <tempdir>/missing, state = <tempdir>; advance time 3 polls.
    // The cache exists, stale == true, reason == "LibreQoS bus unavailable".
    // The task did not panic; the warning flag is set once (test the flag, not stderr).
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --lib libreqos_circuits`
Expected: FAIL (module not defined).

- [ ] **Step 3: Implement the module**

`parse` reads `responses[0]["CircuitData"]` as an array; for each row reads `ip`, `bytes_per_second.down/up`, `rtt_current_p50_nanos.down` (fallback `.up`). A connection or I/O error maps to reason `"LibreQoS bus unavailable"`; a CBOR or shape error (a distinct `FormatError` type) maps to `"LibreQoS bus format not recognized"`. `record` on success sets `stale: false`, `reason: None`, `updated: now`, replaces `hosts["libreqos"]`; on failure keeps `hosts` and `updated`. The task: `tokio::time::interval(POLL_SECS)` with `MissedTickBehavior::Skip`; skip while `!settings.v3`; read the package version from `settings.dpkg_status` at start and after each failed read; write with `write_private(state.join(CACHE), ..)`; a write or read error prints one `eprintln!` until the next success (same pattern as `subscriber_stats::start`). Request timeout: 2 s.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --lib libreqos_circuits && cargo test --lib worker_util`
Expected: all passed; existing `worker_util` tests unchanged.

- [ ] **Step 5: Commit**

```bash
git add src/libreqos_circuits.rs src/lib.rs src/config.rs config/defaults.toml src/worker_util.rs
git commit -m "feat(libreqos): cache LibreQoS circuit rates from the bus"
```

---

### Task 3: WAN interface rates

**Files:**
- Modify: `src/wan_monitor.rs:358-397` (`probe_router`: proplist `"name,disabled,running,rx-byte,tx-byte"`; return the counters with each sample)
- Modify: `src/wan_monitor.rs:60-140` (`Shared`: add `counters: HashMap<String, Counter>`)
- Modify: `src/wan_monitor.rs:262-299` (`probe_once`: record counters; after all routers, write the cache)
- Modify: the `Fake` session in `src/wan_monitor.rs` tests (return `rx-byte`/`tx-byte` from a settable value)
- Test: in `src/wan_monitor.rs` tests

**Interfaces:**
- Produces: `pub const RATES_CACHE: &str = "wan-rates.json";`
- Produces (JSON shape that Task 4 reads; field names fixed):

```rust
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct WanRates {
    pub version: u32,              // 1
    pub interval: u64,             // wan_monitor.interval_secs
    pub wans: BTreeMap<String, WanRate>, // WAN node ID -> last good rate
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct WanRate { pub down_bps: u64, pub up_bps: u64, pub at: u64 }
```

- Produces: `fn rate(prev: (u64, u64, u64, &str), next: (u64, u64, u64, &str)) -> Option<(u64, u64)>` — `(at, rx, tx, interface)`; `None` when `next.at <= prev.at`, a counter decreased, or the interface name changed.

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn a_counter_delta_gives_bits_per_second() {
    assert_eq!(rate((100, 0, 0, "ether1"), (110, 12_500_000, 1_250_000, "ether1")),
               Some((10_000_000, 1_000_000)));
}
#[test]
fn a_counter_reset_or_rename_gives_no_rate() {
    assert_eq!(rate((100, 9_000, 9_000, "ether1"), (110, 10, 10, "ether1")), None);
    assert_eq!(rate((100, 0, 0, "ether1"), (110, 10, 10, "ether2")), None);
    assert_eq!(rate((110, 0, 0, "ether1"), (110, 10, 10, "ether1")), None);
}
#[tokio::test]
async fn two_probes_write_the_wan_rate_cache() {
    // Fake rx-byte 0 then 12_500_000 at now = 100 and 110; state_dir = tempdir.
    // wan-rates.json has wans["wan-1"] == WanRate { down_bps: 10_000_000, up_bps: .., at: 110 }
    // and interval == cfg.wan_monitor.interval_secs.
}
#[tokio::test]
async fn a_probe_error_keeps_the_old_rate_and_its_time() {
    // After one good rate at 110, an unreachable router at 120: wans["wan-1"].at stays 110.
}
#[tokio::test]
async fn a_missing_counter_field_still_probes_health() {
    // Fake without rx-byte: the Sample is unchanged (Reply), no rate entry is written.
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test --lib wan_monitor`
Expected: FAIL (`rate` and `RATES_CACHE` not defined).

- [ ] **Step 3: Implement**

`probe_router` returns `Vec<(Sample, Option<(u64, u64)>)>`, the counters parsed from the same row as the interface name. `probe_once` keeps the previous counters per WAN node in `Shared.counters`, stores `WanRate` on `Some`, removes counters and rates of WANs that left `set_wans`, and writes `WanRates` with `crate::files::write_private(Path::new(&cfg.runtime.state_dir).join(RATES_CACHE), ..)` once per `probe_once`. A write error prints one warning until the next success. `WanSnapshot`, `WanHealth`, and `view()` do not change.

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test --lib wan_monitor`
Expected: all passed, including the existing tests `each_wan_is_probed_through_its_own_interface` and `a_not_running_interface_is_degraded_without_a_ping`.

- [ ] **Step 5: Commit**

```bash
git add src/wan_monitor.rs
git commit -m "feat(wan): measure WAN interface rates from byte counters"
```

---

### Task 4: Gateway joins both sources

**Files:**
- Modify: `crates/web-contract/src/topology.rs:83-125` (`TopologyThroughput`, `NodeThroughput`, `FlowThroughput`)
- Modify: `crates/web-gateway/src/throughput.rs` (whole join; tests in the same file)

**Interfaces:**
- Consumes: the JSON shapes of `libreqos-circuits.json` (Task 2) and `wan-rates.json` (Task 3). The gateway declares its own `Deserialize` structs with the same field names; it does not depend on the service crate.
- Produces (contract, all new fields `#[serde(default)]`):
  - `pub const SOURCE_LIBREQOS: &str = "libreqos"; pub const SOURCE_MIKROTIK: &str = "mikrotik";`
  - `NodeThroughput.source: String`, `FlowThroughput.source: String`
  - `TopologyThroughput.wan_updated: u64` (newest `at` of the WAN rates, 0 = none), `TopologyThroughput.wan_stale: bool`
- Produces: `pub fn compute(view: &TopologyView, circuits: Option<&Telemetry>, wan: Option<&WanRates>, now: u64) -> TopologyThroughput`

- [ ] **Step 1: Write the failing tests** (extend the existing `view()` fixture with a `core` node of kind `intermediate` as parent of `wan-1`, and keep `wan-2` as a root)

```rust
#[test]
fn circuit_rates_sum_by_placement_from_the_new_cache() {
    // libreqos-circuits.json with the two subscriber IPs; result node "ppp-1" down_bps == sum,
    // source == SOURCE_LIBREQOS, stale == false.
}
#[test]
fn the_512_row_limit_no_longer_marks_the_result_partial() {
    // 600 placed hosts, all mapped: complete == true.
}
#[test]
fn libreqos_rates_are_stale_after_ten_seconds() {
    // updated = 100, now = 111: stale == true, reason == the cache reason or "the LibreQoS sample is old".
}
#[test]
fn a_wan_card_and_its_core_show_the_mikrotik_rate() {
    // wan-rates: wan-1 down 50_000_000 at 105; circuits under wan-1 sum to 30_000_000; now 110.
    // node "wan-1": down_bps 50_000_000, source SOURCE_MIKROTIK.
    // node "core": down_bps 50_000_000 (sum of its WAN children), source SOURCE_MIKROTIK.
    // flow (card_of(core), card_of(wan-1), Some("wan-1")): down_bps 50_000_000, source mikrotik.
    // flows below wan-1 keep the circuit sums, source libreqos.
}
#[test]
fn a_root_wan_gets_a_mikrotik_node_rate_without_a_flow() {
    // wan-2 has no parent: node "wan-2" source mikrotik; no flow into it is added.
}
#[test]
fn each_source_keeps_its_own_freshness() {
    // circuits stale, WAN fresh: wan nodes present with mikrotik, stale == true, wan_stale == false.
    // circuits fresh, WAN at = now - 31 with interval 10: wan_stale == true, no mikrotik nodes or flows.
}
#[test]
fn a_clock_that_goes_back_makes_both_sources_stale() {
    // updated = 200 and WAN at = 200, now = 150: stale == true and wan_stale == true.
}
```

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p web-gateway throughput`
Expected: FAIL (new signature and fields not defined).

- [ ] **Step 3: Implement**

`TELEMETRY` becomes `"libreqos-circuits.json"` and `MAX_AGE` becomes `10`; delete `SAMPLE_LIMIT` and its `sampled < SAMPLE_LIMIT` term. Keep the current host join for the LibreQoS part, with `source: SOURCE_LIBREQOS` on each node and flow. Then, when the WAN rates are fresh (`now >= at && now - at <= 3 * interval`): for each WAN node with a rate, replace or insert its `NodeThroughput` (source mikrotik); for a WAN whose parent is not a WAN, replace or insert the flow `(card_of(parent), card_of(wan), Some(wan))` and add the rate to the parent's node (source mikrotik). `load` reads `wan-rates.json` with `crate::overview::read`. Return the WAN part even when the circuit cache is absent or stale (the current early return goes away).

- [ ] **Step 4: Run the tests to verify they pass**

Run: `cargo test -p web-gateway && cargo test -p web-contract`
Expected: all passed.

- [ ] **Step 5: Commit**

```bash
git add crates/web-contract/src/topology.rs crates/web-gateway/src/throughput.rs
git commit -m "feat(web): join LibreQoS circuit and MikroTik WAN rates"
```

---

### Task 5: Sankey uses each source

**Files:**
- Modify: `crates/web-ui/src/sankey.rs:122-286` (`input`; tests in the same file)
- Modify: `crates/web-ui/src/topology_canvas.rs:341-352` (`live_of`)
- Modify: `crates/web-ui/src/topology_canvas_model.rs:490-525` (`live_text`, `live_chip`; tests in the same file)

**Interfaces:**
- Consumes: the contract fields of Task 4.
- Produces: `Input.card_live: Vec<(String, f64)>` — card ID and live Mbps from mikrotik nodes, only when `!t.wan_stale`.
- Produces: `pub(crate) fn live_text(live: Option<f64>, source: Option<&str>) -> Option<String>` and `pub(crate) fn source_text(source: &str) -> &'static str` (`"libreqos"` → `"LibreQoS"`, `"mikrotik"` → `"MikroTik interface counter"`).

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn live_flows_follow_their_own_source_freshness() {
    // t.stale = true, t.wan_stale = false: the core→wan-1 segment has live Some(50.0),
    // the libreqos segments have live None.
}
#[test]
fn a_wan_card_takes_its_mikrotik_rate() {
    // t.nodes has wan-2 (root) source mikrotik 40 Mbps: input.card_live contains ("wan-2", 40.0).
}
#[test]
fn live_text_names_its_source() {
    assert_eq!(live_text(Some(50.4), Some("mikrotik")).unwrap(), "50 Mbps live · MikroTik interface counter");
    assert_eq!(live_text(Some(12.0), Some("libreqos")).unwrap(), "12 Mbps live · LibreQoS");
    assert_eq!(live_text(None, Some("libreqos")), None);
}
#[test]
fn the_live_chip_says_which_source_is_stale() {
    // stale circuits, fresh WAN: text "WAN live only", state "warn",
    // tooltip starts with "LibreQoS rates are stale:" and has the reason.
}
```

Update the existing `the_live_chip_names_live_partial_and_subscriber_states` test: the live tooltip becomes "Inner band: live download from LibreQoS. WAN and Core cards: MikroTik interface counters."

- [ ] **Step 2: Run the tests to verify they fail**

Run: `cargo test -p web-ui -- sankey topology_canvas_model`
Expected: FAIL.

- [ ] **Step 3: Implement**

In `input`, replace the single `!t.stale` filter with a per-flow filter: a `libreqos` flow needs `!t.stale`, a `mikrotik` flow needs `!t.wan_stale`. Fill `card_live` from `t.nodes` with source `mikrotik`, keyed by the card of the node. In `live_of`, return the `card_live` value first when the card has one. Show the card live text with its source (`mikrotik` when the value came from `card_live`, else `libreqos`).

- [ ] **Step 4: Run the tests and the Wasm build**

Run: `cargo test -p web-ui && TRUNK=/home/pi/.cache/lqosync-web-tools/bin/trunk tools/frontend/build.sh`
Expected: all tests passed; the frontend build finishes without errors (`docs/operations/UPDATE.md:32`).

- [ ] **Step 5: Commit**

```bash
git add crates/web-ui/src/sankey.rs crates/web-ui/src/topology_canvas.rs crates/web-ui/src/topology_canvas_model.rs
git commit -m "feat(web): show Sankey live rates by source"
```

---

### Task 6: Whole-workspace check and live comparison

**Files:** none changed, unless a check fails.

- [ ] **Step 1: Run the workspace checks**

Run: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
Expected: no format diff, no clippy warning, all tests passed.

- [ ] **Step 2: Stop for the owner**

Deploying the service and the web gateway changes the live system. Ask the owner for a deploy window. Do not restart `lqosync3.service` or the web services without the owner's go.

- [ ] **Step 3: Live comparison, read-only (after the owner's deploy)**

1. `sudo jq '{updated, stale, reason, libreqos_version, n: (.hosts.libreqos | length)}' /var/lib/lqosync3/libreqos-circuits.json` — expected: `stale: false`, `n` = the active circuit address count (28 on 2026-11-28), version = the installed package.
2. Open the LibreQoS Tree page and the Studio Sankey side by side. For each site and for 3 circuits, the Sankey value agrees with the Tree page within the 2 s poll difference.
3. `sudo jq . /var/lib/lqosync3/wan-rates.json` — each WAN has a rate with `at` less than 30 s old. Compare with `/interface/monitor-traffic <wan> once` in WinBox or the terminal: within the normal 10 s average difference.
4. `sudo systemctl stop libreqos-lqosd` is **not** allowed for this check. To test the stale path live, use the unit test of Task 2; the owner decides on a live lqosd stop.

- [ ] **Step 4: Record the result**

Add the observed values (time, circuit count, one site comparison, one WAN comparison) to the "Verification" section of the spec, and commit it with `git add docs/superpowers/specs/2026-11-28-sankey-libreqos-tree-mirror-design.md`.
