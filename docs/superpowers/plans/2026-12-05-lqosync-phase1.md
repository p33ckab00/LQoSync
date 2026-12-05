# lqosync Phase 1 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A root-only Rust service and CLI `lqosync` that reads clients from MikroTik, writes `network.json` and `ShapedDevices.csv` for LibreQoS v3, requests the import, and proves that the control plane and the dataplane applied the files.

**Architecture:** One binary crate in `/opt/lqosync`. A cycle reads each router (`routeros`), turns rows into clients (`collect`), builds the file pair with stable IDs (`build`), writes and requests the import (`apply`), then checks the import and the bridge (`proof`). `lqosync run` loops the cycle and writes `status.json`; the other CLI commands read files and the live system. Parts are ported from `/home/pi/LQoSync3.0/src` in a simpler form; that repo is read-only for this work.

**Tech Stack:** Rust 1.99 (edition 2024), tokio, mikrotik-rs 0.9.0, rustls 0.23 / tokio-rustls 0.26, serde, serde_json, toml 0.9, csv, regex, ciborium, anyhow. Dev: tempfile.

**Spec:** `/opt/lqosync/docs/superpowers/specs/2026-12-05-lqosync-design.md` (Phase 2, spec §10, is not in this plan).

## Global Constraints

- Dependency versions are the same as in `/home/pi/LQoSync3.0/Cargo.toml`. Add no other runtime crate.
- Every command stops when `euid != 0` with the text `lqosync: run with sudo`.
- `settings.toml` must be owner root and mode `0600` or narrower; else stop with a message that names the path and the mode.
- All settings structs use `#[serde(deny_unknown_fields)]`.
- `network.json`: one level, each group node top-level, `type = "site"`, `children = {}`. Node rates not below 0.2.
- CSV header (exact, 15 columns): `Circuit ID,Circuit Name,Device ID,Device Name,Parent Node,Parent Node ID,Anchor Node ID,MAC,IPv4,IPv6,Download Min Mbps,Upload Min Mbps,Download Max Mbps,Upload Max Mbps,Comment`.
- Circuit max not below 0.2; min not below 0.1 and not above max.
- Node ID = `lq3-` + 16 lowercase hex of FNV-1a 64 of `kind|router|key` (kinds `ppp_plan`, `dhcp_site`, `hotspot`).
- State files go in `/var/lib/lqosync/`; LibreQoS paths come from `[libreqos]`.
- Each file write: temp file in the same directory, then `rename`.
- Persisted text (comments, docs, commits) uses ASD-STE100. Commit trailer: `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Every `shortcut:` comment states its limit and when to upgrade.

## Review Focus

1. A router that does not answer for one cycle: its clients must stay (grace), not vanish and come back with new IDs. → Task 5 test `offline_router_keeps_rows_within_grace`.
2. A RouterOS name with a comma, quote or non-ASCII text (host names like `Juan's iPhone`): the CSV must stay valid and LibreQoS must import it. → Task 5 test `csv_quotes_names_with_commas_and_quotes`.
3. A comment with a speed of zero (`0M/0M`) or garbage: the next speed source applies, not a zero rate. → Task 2 test `zero_comment_falls_through`.
4. A DHCP lease that is not `bound`, or that has no address: it is not a client. → Task 4 test `unbound_and_addressless_leases_are_skipped`.
5. The bridge in `observe` mode: `status` must show a large warning even when both proofs pass. → Task 9 test `observe_mode_is_a_warning`.

---

### Task 1: Project, settings and root checks

**Files:**
- Create: `Cargo.toml`, `src/main.rs`, `src/lib.rs`, `src/settings.rs`, `settings.example.toml`
- Test: `src/settings.rs` (unit tests)

**Interfaces:**
- Produces:
  - `pub struct Settings { runtime: Runtime, libreqos: Libreqos, speed: SpeedCfg, capacity: Capacity, exclude: Exclude, telegram: Telegram, router: Vec<Router>, wan: Vec<toml::Table>, balance: Option<toml::Table>, failover: Option<toml::Table>, writer: Option<toml::Table> }` (Phase 2 sections are parsed and not used).
  - Field names and defaults exactly as in spec §7. `Router { name, role: Role, address, port, tls: bool, tls_ca_file: Option<String>, username, password, pppoe: Option<bool>, dhcp: Option<bool>, hotspot: Option<bool> }`; `enum Role { Distribution, AccessConcentrator, Core }` (snake_case).
  - `pub struct Sources { pub pppoe: bool, pub dhcp: bool, pub hotspot: bool }`; `impl Router { pub fn sources(&self) -> Sources }` (role table in spec §7, then the switches override).
  - `pub fn load(path: &Path) -> anyhow::Result<Settings>` (mode check, parse, validate).
  - `pub fn check_mode(meta_uid: u32, mode: u32, path: &Path) -> anyhow::Result<()>`.
  - `pub fn require_root() -> anyhow::Result<()>` (uses `libc::geteuid`).
  - `pub const SETTINGS_PATH: &str = "/opt/lqosync/settings.toml"; pub const STATE_DIR: &str = "/var/lib/lqosync";`

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn example_parses() { let s: Settings = toml::from_str(include_str!("../settings.example.toml")).unwrap(); validate(&s).unwrap(); }
#[test] fn unknown_key_is_an_error() { assert!(toml::from_str::<Settings>(&(EX.to_owned() + "\n[runtime]\nbogus=1")).is_err()); }
#[test] fn role_defaults_and_switch() {
    let r = router(Role::Distribution, Some(false)); // hotspot = false
    assert_eq!((r.sources().pppoe, r.sources().dhcp, r.sources().hotspot), (true, true, false));
    let c = router(Role::Core, None);
    assert_eq!((c.sources().pppoe, c.sources().dhcp, c.sources().hotspot), (false, false, false));
}
#[test] fn two_core_routers_are_an_error() { /* validate() error text contains "only one router can have the role core" */ }
#[test] fn wide_mode_is_refused() {
    assert!(check_mode(0, 0o100600, Path::new("/x")).is_ok());
    assert!(check_mode(0, 0o100644, Path::new("/x")).unwrap_err().to_string().contains("0644"));
    assert!(check_mode(1000, 0o100600, Path::new("/x")).is_err());
}
```

- [ ] **Step 2: Run `cargo test settings` and expect FAIL (no crate items yet).**

- [ ] **Step 3: Implement.** `Cargo.toml` with package `lqosync`, edition 2024, the Tech Stack crates at the `lqosync3` versions, `[profile.release] lto = true, strip = true`. `settings.example.toml` = spec §7 example with the `FSEHub-Distro` and `FSE-CORE` routers, passwords `"CHANGE-ME"`. `validate` checks: router names unique and non-empty; at most one `core`; rates in `pppoe_default`, `dhcp_default`, `hotspot_default`, and non-empty caps parse with `speed::parse_rate` (Task 2 adds it; until then validate only names and roles, and Task 2 adds the rate check with its own test `bad_default_rate_is_an_error`). `main.rs` only calls `require_root()` and prints usage for now.

- [ ] **Step 4: Run `cargo test settings` and expect PASS.**

- [ ] **Step 5: Commit** `feat: add settings and root checks`.

### Task 2: Speed parser and source chains

**Files:**
- Create: `src/speed.rs` (port of `LQoSync3.0/src/speed.rs`)
- Test: `src/speed.rs` (unit tests; port the relevant `lqosync3` tests too)

**Interfaces:**
- Consumes: `SpeedCfg` (Task 1).
- Produces:
  - `pub struct Rate { pub down: f64, pub up: f64 }`
  - `pub fn parse_rate(s: &str) -> Option<Rate>` (`"15M/15M"`, `"512k/1M"`; number without unit = Mbps)
  - `pub struct SpeedParser`; `SpeedParser::new(cfg: &SpeedCfg) -> anyhow::Result<Self>`; `.comment(&str) -> Option<Rate>`; `.rate_limit(&str) -> Option<Rate>` (uses `rate_limit_order`); `.profile_name(&str) -> Option<Rate>`
  - `pub struct CircuitRates { down_min, up_min, down_max, up_max: f64 }`; `pub fn circuit_rates(max: Rate, min_pct: f64) -> CircuitRates`
  - `pub fn fmt_rate(x: f64) -> String` (max 3 decimals, no trailing zeros)
  - `pub fn first_rate<T: Copy>(sources: &[T], read: impl Fn(T) -> Option<Rate>) -> Option<(Rate, usize)>` returns the rate and the index of the source that gave it.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn comment_forms() { let p = parser();
    assert_eq!(p.comment("Juan |15M/5M"), Some(r(15.0, 5.0)));
    assert_eq!(p.comment("20M/10M"), Some(r(20.0, 10.0)));
    assert_eq!(p.comment("25M"), Some(r(25.0, 25.0)));
    assert_eq!(p.comment("no speed"), None); }
#[test] fn zero_comment_falls_through() { let p = parser();
    assert_eq!(p.comment("0M/0M"), None);
    let got = first_rate(&[0, 1], |i| if i == 0 { p.comment("0M/0M") } else { parse_rate("10M/10M") });
    assert_eq!(got, Some((r(10.0, 10.0), 1))); }
#[test] fn routeros_rate_limit_is_rx_tx() { assert_eq!(parser().rate_limit("5M/15M"), Some(r(15.0, 5.0))); } // rx = upload of the client
#[test] fn profile_name_regex() { assert_eq!(parser().profile_name("Tier-15M-WAN1"), Some(r(15.0, 15.0))); }
#[test] fn circuit_rate_floors() { let c = circuit_rates(r(0.1, 50.0), 0.10);
    assert_eq!((c.down_max, c.down_min, c.up_max, c.up_min), (0.2, 0.1, 50.0, 5.0)); }
#[test] fn fmt() { assert_eq!(fmt_rate(50.0), "50"); assert_eq!(fmt_rate(157.5), "157.5"); }
```

- [ ] **Step 2: Run `cargo test speed` and expect FAIL.**
- [ ] **Step 3: Port the parser from `lqosync3` `speed.rs`; keep its regexes and `to_mbps` units. Check the `rate_limit` direction against `lqosync3` `speed.rs` tests before you change the test above. Add `bad_default_rate_is_an_error` to Task 1 `validate`.**
- [ ] **Step 4: Run `cargo test` and expect PASS.**
- [ ] **Step 5: Commit** `feat: add speed parser`.

### Task 3: Router reads

**Files:**
- Create: `src/routeros.rs` (port of `routeros.rs` read part), `src/mikrotik.rs` (port of `mikrotik.rs` connect + print, with `tls_ca_file` support)
- Test: `src/routeros.rs` (fake session)

**Interfaces:**
- Consumes: `Router`, `Sources` (Task 1).
- Produces:
  - `pub type RosRow = BTreeMap<String, String>;`
  - `pub enum ReadError { Unreachable(String), Login(String), Tls(String), Timeout(String), Trap(String), Protocol(String) }` with `Display`
  - `pub trait RouterSession: Send { fn print(&mut self, path: &str, proplist: &str) -> impl Future<Output = Result<Vec<RosRow>, ReadError>> + Send; }`
  - `pub trait Connector: Send + Sync { type Session: RouterSession; fn connect(&self, r: &Router) -> impl Future<Output = Result<Self::Session, ReadError>> + Send; }`
  - `#[derive(Default, Clone, Serialize, Deserialize)] pub struct Snapshot { ppp_secret, ppp_active, ppp_profile, dhcp_server, dhcp_lease, hotspot_active, hotspot_user, hotspot_profile: Vec<RosRow> }`
  - `pub async fn read_snapshot<S: RouterSession>(s: &mut S, src: Sources, timeout: Duration) -> Result<Snapshot, ReadError>`
  - `pub async fn read_router<C: Connector>(c: &C, session: &mut Option<C::Session>, r: &Router) -> Result<Snapshot, ReadError>` (2 attempts, 2 s apart; no retry on `Login`; drops the session on error)
  - `pub struct MikrotikConnector;` implements `Connector`.
- Tables and proplists:
  - `/ppp/secret` `name,profile,comment,disabled`
  - `/ppp/active` `name,address,caller-id,comment`
  - `/ppp/profile` `name,comment,rate-limit`
  - `/ip/dhcp-server` `name,comment,disabled`
  - `/ip/dhcp-server/lease` `server,address,active-address,mac-address,host-name,comment,status`
  - `/ip/hotspot/active` `user,address,mac-address`
  - `/ip/hotspot/user` `name,profile,comment,disabled`
  - `/ip/hotspot/user/profile` `name,rate-limit`

- [ ] **Step 1: Write the failing tests** with a `FakeSession` that records the printed paths:

```rust
#[tokio::test] async fn reads_only_enabled_tables() {
    let mut s = FakeSession::default();
    read_snapshot(&mut s, Sources { pppoe: false, dhcp: true, hotspot: false }, SEC).await.unwrap();
    assert_eq!(s.paths, ["/ip/dhcp-server", "/ip/dhcp-server/lease"]); }
#[tokio::test] async fn login_error_is_not_retried() { /* FakeConnector returns Login: connect count == 1 */ }
#[tokio::test] async fn timeout_is_reported() { /* print never resolves; Err(ReadError::Timeout(_)) */ }
```

- [ ] **Step 2: Run `cargo test routeros` and expect FAIL.**
- [ ] **Step 3: Implement.** Port `MikrotikSession::print` and the TLS setup. With `tls_ca_file`, verify the router certificate against that CA (read with `rustls-pemfile`); with `tls = true` and no CA file, use `webpki-roots`. Password comes from `Router.password`.
- [ ] **Step 4: Run `cargo test routeros` and expect PASS.**
- [ ] **Step 5: Commit** `feat: add router reads`.

### Task 4: Clients, groups and exclusions

**Files:**
- Create: `src/collect.rs` (port of the PPP/DHCP rate parts of `sources.rs`, plus Hotspot)
- Test: `src/collect.rs`

**Interfaces:**
- Consumes: `Settings`, `Router`, `Snapshot`, `SpeedParser`, `Rate`, `first_rate`.
- Produces:
  - `#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)] pub enum Kind { Ppp, Dhcp, Hotspot }`
  - `#[derive(Clone, Debug, PartialEq)] pub struct Client { pub key: String, pub kind: Kind, pub router: String, pub circuit_name: String, pub device_name: String, pub mac: String, pub ipv4: String, pub comment: String, pub node: String, pub node_id: String, pub max: Rate, pub defaulted: bool }`
  - `pub struct Collected { pub clients: Vec<Client>, pub excluded: BTreeMap<String, usize>, pub warnings: Vec<String> }`
  - `pub fn collect(s: &Settings, r: &Router, snap: &Snapshot, p: &SpeedParser) -> Collected`
  - `pub fn node_id(kind: &str, router: &str, key: &str) -> String`
- Rules (spec §8.2–8.5):
  - PPP: one client per `/ppp/active` row whose secret is not disabled. Key `ppp:<name>`. Node `<profile>-<router>`, ID `node_id("ppp_plan", router, profile)`. Sources in `speed.pppoe_sources` order.
  - DHCP: one client per lease with `status = bound` and a non-empty `active-address` (else `address`). Key `dhcp:<MAC upper, no colons>`. Node `DHCP-<server>-<router>`, ID `node_id("dhcp_site", router, server)`. Circuit name `DHCP-<host-name or MAC key>`, device name = host name or MAC key.
  - Hotspot: one client per `/ip/hotspot/active` row. Key `hs:<user>`, else `hs:<MAC>`. Node `HS-<router>`, ID `node_id("hotspot", router, "")`. Circuit name `HS-<user>`.
  - Source names to reads: `secret_comment` = `/ppp/secret` comment; `active_comment` = `/ppp/active` comment; `profile_comment` = `/ppp/profile` comment; `profile_rate_limit` = profile `rate-limit`; `profile_name` = profile name regex; `lease_comment` = lease comment; `server_comment` = `/ip/dhcp-server` comment of the lease server; `user_comment` = `/ip/hotspot/user` comment; `user_profile_rate_limit` = `rate-limit` of that user's `/ip/hotspot/user/profile`; `default` = `<kind>_default`.
  - Exclusion keys in `excluded`: `dhcp_server`, `ppp_profile`, `hotspot_profile`, `name`, `ip`, `mac`. `*` wildcard for names and MACs (case-insensitive); CIDR for IPs (IPv4 only).
  - `defaulted = true` when the `default` source gave the rate.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn node_id_matches_lqosync3() { assert_eq!(node_id("dhcp_site", "FSEHub-Distro", "LAN"), "lq3-ad596f3fef4a18ec"); } // value from the live network.json
#[test] fn ppp_client_uses_profile_node_and_chain() { /* secret comment empty, profile rate-limit "5M/15M" → max (15,5); node "Tier-15M-WAN1-FSEHub-Distro" */ }
#[test] fn dhcp_server_comment_gives_the_rate() { /* server LAN comment "50M/50M", lease comment "" → max (50,50), defaulted false */ }
#[test] fn unbound_and_addressless_leases_are_skipped() { /* status "waiting" and bound-without-address → 0 clients */ }
#[test] fn exclusions_count_by_rule() { /* ips ["10.0.5.0/24"], macs ["AA:BB:*"] → excluded {"ip":1,"mac":1} */ }
#[test] fn disabled_secret_is_skipped() {}
```

- [ ] **Step 2: Run `cargo test collect` and expect FAIL.**
- [ ] **Step 3: Implement** `collect`; port FNV-1a 64 from `lqosync3` `topology.rs`.
- [ ] **Step 4: Run `cargo test collect` and expect PASS.**
- [ ] **Step 5: Commit** `feat: collect clients and groups`.

### Task 5: Build the file pair with stable IDs

**Files:**
- Create: `src/build.rs`, `src/memory.rs`
- Test: `src/build.rs`, `src/memory.rs`

**Interfaces:**
- Consumes: `Client`, `Kind`, `circuit_rates`, `fmt_rate`, `Settings`.
- Produces:
  - `#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)] pub struct Row` — the 15 CSV columns as `String` fields, serde-renamed to the exact header names, plus `#[serde(skip)] pub kind: Option<Kind>`.
  - `pub struct Memory { pub entries: BTreeMap<String, Entry> }`; `pub struct Entry { pub circuit_id: String, pub device_id: String, pub last_seen: u64, pub row: Option<Row>, pub max: Rate, pub node: String, pub node_id: String, pub kind: Kind }`; `Memory::load(path) -> anyhow::Result<Memory>` (missing file = empty), `Memory::save(&self, path) -> anyhow::Result<()>`.
  - `pub fn seed_from_csv(mem: &mut Memory, csv_text: &str, clients: &[Client])` — only when `mem` is empty: take IDs from rows that match by circuit name, then MAC, then IPv4.
  - `pub struct Output { pub network: serde_json::Value, pub rows: Vec<Row>, pub warnings: Vec<String> }`
  - `pub fn build(s: &Settings, clients: &[Client], offline_routers: &[String], mem: &mut Memory, now: u64) -> anyhow::Result<Output>`
  - `pub fn render_network(v: &serde_json::Value) -> String` (pretty, 4 spaces, sorted keys, final newline)
  - `pub fn render_csv(rows: &[Row]) -> String` (csv crate, header first, `\n` line ends)
- Rules: new client gets random `[0-9A-Z]{8}` circuit and device IDs. Seen client: `last_seen = now`. Not seen: keep its stored row while `now - last_seen <= grace_seconds`; for a client of an offline router, keep it the same way. Duplicate IPv4: the client of the router that is first in `s.router` wins, the other goes to `warnings`. Node rate = sum of `max` of the kept clients of the node × factor of its kind, then `min` with the cap, then not below 0.2. Two nodes with the same name and different IDs: `Err` with text `node name collision: <name>`. Rows sorted by node, then circuit name.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn node_rate_is_sum_times_factor_then_cap() { /* 3 PPP clients 15M, factor 0.215, cap 620 → 9.675 */ }
#[test] fn ids_are_stable_across_cycles() {}
#[test] fn seed_keeps_existing_csv_ids() { /* csv row "HS28WN55,DHCP-CA9706C7885C,CX7DI63B,..." keeps both IDs */ }
#[test] fn offline_router_keeps_rows_within_grace() { /* now+599 kept, now+601 gone */ }
#[test] fn duplicate_ip_first_router_wins() {}
#[test] fn node_collision_is_an_error() {}
#[test] fn empty_group_has_no_node() {}
#[test] fn csv_quotes_names_with_commas_and_quotes() { /* device name `Juan's, "iPhone"` round-trips through csv::Reader */ }
#[test] fn header_is_exact() { assert!(render_csv(&[]).starts_with("Circuit ID,Circuit Name,Device ID,Device Name,Parent Node,Parent Node ID,Anchor Node ID,MAC,IPv4,IPv6,Download Min Mbps,Upload Min Mbps,Download Max Mbps,Upload Max Mbps,Comment\n")); }
```

- [ ] **Step 2: Run `cargo test build memory` and expect FAIL.**
- [ ] **Step 3: Implement.** Use `rand`-free IDs: read 8 bytes from `/dev/urandom` per ID (no new crate).
- [ ] **Step 4: Run `cargo test` and expect PASS.**
- [ ] **Step 5: Commit** `feat: build network.json and ShapedDevices.csv`.

### Task 6: Write, backup and import request

**Files:**
- Create: `src/apply.rs` (port of `files.rs` `write_if_changed`, `backup`, `request_v3_import`)
- Test: `src/apply.rs` (tempdir)

**Interfaces:**
- Produces:
  - `pub fn write_if_changed(path: &Path, bytes: &[u8]) -> anyhow::Result<bool>` (temp file + rename; false if same bytes)
  - `pub fn backup(dir: &Path, files: &[&Path], stamp: u64, keep: usize) -> anyhow::Result<()>` (folder name = 12-digit zero-padded Unix seconds; removes only 12-digit folders)
  - `pub fn write_pair(lqos_dir: &Path, network: &str, csv: &str, backups: &Path, keep: usize, now: u64) -> anyhow::Result<bool>` (backup when changed, then `network.json`, then `ShapedDevices.csv`)
  - `pub fn request_import(lqos_state: &Path, now: u64, nonce: &str) -> anyhow::Result<()>` writes `scheduler/reload_request.json` = `{"requested_at":now,"nonce":nonce,"requested_by":"lqosync"}`

- [ ] **Step 1: Write the failing tests:** `unchanged_pair_writes_nothing_and_makes_no_backup`, `changed_pair_backs_up_old_files_first`, `backup_keeps_n_newest`, `import_request_has_exact_fields`.
- [ ] **Step 2: Run `cargo test apply` and expect FAIL.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run `cargo test apply` and expect PASS.**
- [ ] **Step 5: Commit** `feat: write files and request import`.

### Task 7: Control plane and dataplane proof

**Files:**
- Create: `src/proof.rs` (port of `import_evidence.rs`, `worker_util::ipc::request_with_peer`, `apply_evidence::Applied::from_report`, and the `leaf_ops` circuit key from `apply_evidence/take_effect.rs`)
- Test: `src/proof.rs` (fixtures in `tests/fixtures/`)

**Interfaces:**
- Consumes: `Row`.
- Produces:
  - `pub fn control_plane_ok(lqos_state: &Path, network: &str, rows: &[Row]) -> bool` (reads `topology/topology_import.json`; compares nodes, circuits, addresses and the four rates)
  - `pub struct Dataplane { pub generation: String, pub circuits: BTreeSet<String>, pub capacity: Option<u32> }`
  - `pub async fn read_dataplane(socket: &Path) -> anyhow::Result<Dataplane>` (request kind `state`, `{"kind":"state","limit":1}`, 2 s limit)
  - `pub fn dataplane_ok(d: &Dataplane, before: Option<&str>, rows: &[Row]) -> bool` (generation differs from `before`, and `d.circuits` == circuit IDs of `rows`)
  - `pub struct Pending { pub since: u64, pub cycles: u32, pub generation_before: Option<String>, pub nonce: String }` (serde; kept in `/var/lib/lqosync/pending.json`)

- [ ] **Step 1: Copy fixtures.** From `lqosync3` tests, take one `topology_import.json` sample and one applied report (CBOR transaction). Put them in `tests/fixtures/` and name their source in a fixture README line.
- [ ] **Step 2: Write the failing tests:** `import_matches_written_pair`, `import_with_other_rate_does_not_match`, `dataplane_needs_new_generation`, `dataplane_needs_same_circuit_set`, `bad_report_schema_is_an_error`.
- [ ] **Step 3: Run `cargo test proof` and expect FAIL.**
- [ ] **Step 4: Implement.** If the `lqosync3` IPC frame format is not clear from `ipc.rs`, read its tests; do not guess the frame.
- [ ] **Step 5: Run `cargo test proof` and expect PASS.**
- [ ] **Step 6: Commit** `feat: prove import and dataplane apply`.

### Task 8: Telegram

**Files:**
- Create: `src/telegram.rs` (port of `notify.rs` `esc`, `split`, `post_json`, `send`)
- Test: `src/telegram.rs`

**Interfaces:**
- Consumes: `Telegram` settings.
- Produces:
  - `pub enum Event { Start, Changes, Errors, ApplyFailed }` (snake_case names match `notify` in settings; `wan` is accepted and unused until Phase 2)
  - `pub struct Summary { pub added: Vec<String>, pub updated: Vec<String>, pub removed: Vec<String>, pub errors: Vec<String>, pub waiting: Option<String> }`
  - `pub fn message(ev: Event, s: &Summary) -> String` (HTML; at most 15 names per list, then `… and N more`)
  - `pub async fn send(t: &Telegram, text: &str) -> Result<(), String>` (HTTPS POST `sendMessage`; 10 s limit)

- [ ] **Step 1: Write the failing tests:** `changes_message_lists_at_most_15`, `names_are_html_escaped`, `event_off_in_settings_sends_nothing` (a `should_send(&Telegram, Event) -> bool`).
- [ ] **Step 2: Run `cargo test telegram` and expect FAIL.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run `cargo test telegram` and expect PASS.**
- [ ] **Step 5: Commit** `feat: add telegram notices`.

### Task 9: Cycle, run loop, status and DPDK

**Files:**
- Create: `src/cycle.rs`, `src/status.rs`, `src/dpdk.rs`
- Test: `src/cycle.rs` (fake connector, tempdirs), `src/dpdk.rs`

**Interfaces:**
- Consumes: all earlier tasks.
- Produces:
  - `pub struct Paths { pub state: PathBuf, pub lqos_dir: PathBuf, pub lqos_state: PathBuf, pub socket: PathBuf }`
  - `pub struct CycleReport { pub routers: Vec<RouterReport>, pub nodes: usize, pub devices: usize, pub excluded: BTreeMap<String, usize>, pub warnings: Vec<String>, pub changed: bool, pub summary: Summary, pub control_plane: Check, pub dataplane: Check, pub error: Option<String> }`; `pub struct RouterReport { pub name, pub role, pub online: bool, pub ppp: usize, pub dhcp: usize, pub hotspot: usize, pub error: Option<String> }`; `pub enum Check { Ok, Waiting { since: u64 }, Failed(String), NotNeeded }`
  - `pub async fn run_cycle<C: Connector>(s: &Settings, c: &C, sessions: &mut BTreeMap<String, Option<C::Session>>, p: &Paths, now: u64, write: bool) -> CycleReport` (`write = false` is `lqosync check`)
  - `pub async fn run(s: Settings, p: Paths) -> anyhow::Result<()>` (loop; sleep `scan_interval_active` after a change or a waiting check, else `scan_interval_idle`; stop on SIGTERM after the current cycle; Telegram per Task 8; `ApplyFailed` after 3 cycles of waiting)
  - `#[derive(Serialize, Deserialize)] pub struct Status { pub pid: u32, pub started: u64, pub last_cycle: u64, pub next_cycle: u64, pub report: CycleReport }` written to `status.json` each cycle
  - `pub struct Dpdk { pub engine: String, pub queue_mode: String, pub huge_total: u64, pub huge_free: u64, pub huge_size_kb: u64, pub nics: Vec<(String, String)> }`
  - `pub fn read_dpdk(bridge_env: &Path, env_d: &Path, meminfo: &Path, pci_root: &Path) -> Dpdk` (a later `bridge.env.d/*.conf` value wins; NIC = PCI device whose `driver` link ends in `vfio-pci`, `uio_pci_generic` or `igb_uio`)
  - `pub fn dpdk_warnings(d: &Dpdk) -> Vec<String>` (`queue_mode == "observe"` → `BRIDGE IN OBSERVE MODE: NO SHAPING`)
- Cycle order: read routers → collect → (first run) seed → build → on `Err` write nothing and set `error` → `write_pair` → when changed: `request_import`, save `Pending` with the current dataplane generation → when pending: `control_plane_ok`, then `read_dataplane` + `dataplane_ok` → clear pending when both pass → save memory → write `status.json`.
- Use a lock file `state/lock` (`flock`) so `run` and `check` never write at the same time.
- `write = false` saves nothing: no files, no memory, no pending, no `status.json`.
- After 3 cycles with a check still waiting: send `ApplyFailed`, then `request_import` again with a new nonce and reset the cycle count.

- [ ] **Step 1: Write the failing tests:**

```rust
#[tokio::test] async fn first_cycle_writes_pair_and_requests_import() {}
#[tokio::test] async fn second_cycle_with_same_routers_writes_nothing() {}
#[tokio::test] async fn check_mode_writes_nothing() {}
#[tokio::test] async fn collision_error_keeps_old_files() {}
#[tokio::test] async fn pending_clears_when_both_proofs_pass() {} // fake topology_import.json + fake socket
#[test] fn env_d_overrides_bridge_env() {}
#[test] fn observe_mode_is_a_warning() { assert!(dpdk_warnings(&dpdk("observe"))[0].contains("NO SHAPING")); }
#[test] fn hugepages_from_meminfo() { /* "HugePages_Total: 3072", "HugePages_Free: 1733", "Hugepagesize: 2048 kB" */ }
```

- [ ] **Step 2: Run `cargo test cycle dpdk` and expect FAIL.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run `cargo test` and expect PASS.**
- [ ] **Step 5: Commit** `feat: add cycle, run loop and status`.

### Task 10: CLI

**Files:**
- Create: `src/cli.rs`, `src/table.rs`
- Modify: `src/main.rs`
- Test: `src/cli.rs`, `src/table.rs`

**Interfaces:**
- Consumes: `load`, `require_root`, `run`, `run_cycle`, `Status`, `read_dpdk`, `dpdk_warnings`, `Row`, `render_*`.
- Produces: `pub enum Command { Run, Enable, Disable, Start, Stop, Restart, Status, Check, Validate, Nodes, Devices { text: Option<String>, kind: Option<Kind>, node: Option<String> } }`; `pub fn parse(args: &[String]) -> Result<Command, String>` (hand-written, no `clap`); `pub fn render_table(headers: &[&str], rows: &[Vec<String>]) -> String` (left-aligned columns, two spaces apart); `pub fn filter_rows(rows: &[Row], text: Option<&str>, kind: Option<Kind>, node: Option<&str>) -> Vec<&Row>`.
- Behavior (spec §9):
  - `enable`/`disable`/`start`/`stop`/`restart` run `systemctl <verb> [--now] lqosync.service` and print its result.
  - `status` prints the spec §9 sections from `status.json` plus live `systemctl show` (`ActiveState`, `ActiveEnterTimestamp`, `NRestarts`) for `lqosync.service` and `libreqos-bridge.service`, and `read_dpdk`. Warnings first, in upper case.
  - `check` runs one `run_cycle` with `write = false` and prints added, updated and removed rows.
  - `validate` loads settings, then logs in to each router once and prints `ok` or the `ReadError`.
  - `nodes` reads `network.json`; columns Node, Type, Down, Up, Clients (count from the CSV).
  - `devices` reads the CSV; columns Circuit, Device, Parent, IP, MAC, Down Max, Up Max. `kind` filter uses the node name prefix: `DHCP-` = dhcp, `HS-` = hotspot, else ppp. Text matches part of circuit name, device name, IP or MAC, case-insensitive.

- [ ] **Step 1: Write the failing tests:** `parse_devices_filters` (`["devices","juan","--type","dhcp"]`), `unknown_command_shows_usage`, `filter_by_kind_and_text`, `table_columns_align`.
- [ ] **Step 2: Run `cargo test cli table` and expect FAIL.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run `cargo test` and expect PASS; run `cargo clippy -- -D warnings` and expect no warnings.**
- [ ] **Step 5: Commit** `feat: add lqosync CLI`.

### Task 11: Install files and read-only live check

**Files:**
- Create: `deploy/lqosync.service`, `deploy/install.sh`, `README.md`

**Interfaces:**
- Consumes: the release binary.

- [ ] **Step 1: Write `deploy/lqosync.service`:** `Type=simple`, `ExecStart=/usr/local/bin/lqosync run`, `User=root`, `Restart=on-failure`, `RestartSec=10`, `After=network-online.target libreqos-lqosd.service`, `StateDirectory=lqosync`.
- [ ] **Step 2: Write `deploy/install.sh`:** copy the binary to `/usr/local/bin/lqosync` (0755), the unit to `/etc/systemd/system/`, `settings.example.toml` to `/opt/lqosync/settings.toml` only when it does not exist (then `chown root:root`, `chmod 0600`), and `systemctl daemon-reload`. It does not enable or start the service.
- [ ] **Step 3: Write `README.md`:** install, settings, commands, and the cutover steps of spec §11 (with step 0, DHCP server comments). ASD-STE100.
- [ ] **Step 4: Build:** `cargo build --release`. Expected: finishes with no error.
- [ ] **Step 5: Owner runs (needs sudo):** `sudo deploy/install.sh`, fills `settings.toml` from `/etc/lqosync3/lqosync3.toml` values, then `sudo lqosync validate` and `sudo lqosync check`. Expected: both routers `ok`; `check` lists the same node names and node IDs as the live `/opt/libreqos/src/network.json`, and the same circuit IDs as the live CSV. `check` writes nothing, so `lqosync3` stays the only writer.
- [ ] **Step 6: Commit** `chore: add install files and README`.

Cutover (spec §11 steps 2–4) is not in this plan. It needs the owner's go.
