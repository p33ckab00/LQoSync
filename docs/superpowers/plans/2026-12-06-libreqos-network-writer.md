# lqosync libreqos_network.json Writer Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `lqosync` always writes `libreqos_network.json` together with `network.json` and `ShapedDevices.csv`, reads the LibreQoS topology source from `lqos.conf` each cycle, and proves the import of the active source.

**Architecture:** A pure renderer in `src/lqnet.rs` turns the existing build output (`Output.network` and `Output.rows`) into the schema 2 document. `cycle` writes the three files every time the world changes, so the file of each source is always current and a source switch in either direction is safe at any time. Each cycle reads `[topology] source` from `/etc/libreqos/lqos.conf`; the result goes to status, gives a warning when LibreQoS does not read lqosync files, and selects the import request. The control-plane proof branches on the `source` of the LibreQoS import artifact. The owner selects the source (LibreQoS web UI, Topology Source); `lqosync` never changes it.

**Tech Stack:** same crate and crates as Phase 1 and 2 (Rust 2024, serde, serde_json, toml, anyhow). No new crate.

**Spec:** no separate spec. Owner decisions of 2026-12-06: lqosync follows the LibreQoS source automatically (no lqosync setting to select the format), and it writes both formats always. The LibreQoS facts below come from the LibreQoS 3.0.11 package (`3.0.11.202612052011`), checked on 2026-12-06 on the production host.

## LibreQoS facts (3.0.11)

- `[topology] source` in `/etc/libreqos/lqos.conf` selects one producer: `uisp`, `splynx`, `netzur`, `visp`, `sonar`, `powercode`, `wispgate`, `shaped_devices` or `libreqos_network`. The web UI page Configuration → Integration → Topology Source sets it.
- With `libreqos_network`, the scheduler does not produce topology ("hands topology to the watcher"). A file watcher in `lqosd` reads `<lqos_directory>/libreqos_network.json` on change. With another source, the watcher is off.
- The watcher refuses a symlink or a file that is not regular. It validates the whole file. A bad file is rejected and the last good topology stays ("libreqos_network.json rejected; last-good topology retained").
- A source conflict comes from other enabled integrations, not from file presence. Both formats can stay in the directory.
- `lqos_setup migrate-classic-topology --dry-run` prints the schema 2 document that LibreQoS itself makes from a classic pair. It honours `LQOS_CONFIG`, so it can run on a fixture directory as a non-root user.
- Document form (from the dry-run): top level `schema_version: 2`, `match: {mode: "ip", steering_vlans: []}`, `topology[]`, `circuits[]`.
  - Site: `id`, `type: "site"`, `name`, optional `latitude`/`longitude` (no keys when the node has none), `rate` with `commit_down_mbps = ceil_down_mbps = downloadBandwidthMbps` and `commit_up_mbps = ceil_up_mbps = uploadBandwidthMbps`.
  - Circuit: `id`, `parent` (node ID), `display_name`, `plan` (`commit_*` = Min, `ceil_*` = Max), `devices[]`, `match: {prefixes, vni: null, vlan: null, label: null}`.
  - Device: `id`, `name`, `mac` (key absent when the CSV MAC is empty), `ipv4: ["a.b.c.d/32"]`, `ipv6: []`, `comment`.
  - A device without IPs makes the whole migration fail: `circuit 'C2' device 'D2' has no IPs`.
- Current import artifact (`<state>/topology/topology_import.json`, source `legacy/manual`): top keys `schema_version, source, compile_mode, ingress_identity, imported`; `imported` keys `source, ingress_identity, native_canonical, compatibility_network_json, shaped_devices, circuit_anchors, ethernet_advisories, circuit_matches`. The form for source `libreqos_network` is not known yet (Task 4).

## Global Constraints

- All Phase 1 and Phase 2 global constraints stay (root only, `deny_unknown_fields`, temp file + rename through `write_if_changed`, ASD-STE100 for persisted text, commit trailer `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`, `shortcut:` comments state limit and upgrade point).
- `lqosync` writes all three files in every write cycle: `network.json`, `ShapedDevices.csv`, `libreqos_network.json`. No setting turns one off.
- `lqosync` never deletes a LibreQoS file and never edits `/etc/libreqos/lqos.conf`.
- New key `[libreqos] lqos_conf`, default `"/etc/libreqos/lqos.conf"`. `lqosync` reads it each cycle (no restart needed after a source switch).
- Output path: `<[libreqos] directory>/libreqos_network.json`, mode 0644 for a new file.
- Text form: `serde_json::to_string_pretty` plus a final `\n`. Same world gives the same bytes.
- Coordinates keep full `f64` precision (LibreQoS's migration rounds to 6 decimals; lqosync does not).
- Fixtures in the repository hold no real subscriber data (names, MACs, IPs). The repository is on GitHub.
- `check` writes nothing (as today). It shows the LibreQoS source.

## Review Focus

1. A row with an empty IPv4 (router gave no address): the circuit is left out of `libreqos_network.json` with a warning; the rest of the file stays valid. Without this, LibreQoS rejects the whole file. → Task 1 test `row_without_ipv4_is_skipped_with_warning`.
2. A PPP client without a caller MAC (`mac` empty): the device has no `mac` key, as LibreQoS makes it. → Task 1 golden fixture row `PPP-nomac`.
3. The same world in the next cycle: no rewrite of `libreqos_network.json` (each rewrite triggers the lqosd watcher). → Task 2 test `unchanged_world_does_not_rewrite_libreqos_network`.
4. `lqos.conf` is missing, is not TOML, has no `[topology] source`, or names a CRM integration: the cycle still writes and proves as today (classic), and it gives one warning that names the cause. A source read error never stops a cycle. → Task 2 tests `unreadable_lqos_conf_is_a_warning_not_an_error`, `crm_source_is_a_warning`.
5. A node whose router has no coordinates: no `latitude`/`longitude` keys (not `0.0`, which puts the site at 0,0 on the map). → Task 1 golden fixture site `S-nocoord`.

---

### Task 1: Renderer `src/lqnet.rs` with a LibreQoS golden fixture

**Files:**
- Create: `src/lqnet.rs`, `tests/fixtures/lqnet/network.json`, `tests/fixtures/lqnet/ShapedDevices.csv`, `tests/fixtures/lqnet/expected.json`
- Modify: `src/lib.rs` (add `pub mod lqnet;`)
- Test: `src/lqnet.rs`

**Interfaces:**
- Consumes: `crate::build::Row`; the `network` `serde_json::Value` from `build::Output` (object: node name → `{id, type, downloadBandwidthMbps, uploadBandwidthMbps, latitude?, longitude?, children}`).
- Produces:
  - `pub const LQNET_FILE: &str = "libreqos_network.json";`
  - `pub fn render_libreqos_network(network: &serde_json::Value, rows: &[Row]) -> (String, Vec<String>)` — document text and warnings.

- [ ] **Step 1: Make the fixture pair.** Synthetic data only. `network.json`: three top-level sites in the lqosync form (`children: {}`, `type: "site"`): `S-coord` (`lq3-0000000000000001`, 100/100, latitude 12.236199459585354, longitude 122.02419129509887), `S-nocoord` (`lq3-0000000000000002`, 50/50, no coordinates), `S-small` (`lq3-0000000000000003`, 0.2/0.2). `ShapedDevices.csv` (15-column header from `build::HEADER`): `C0000001,DHCP-pc1,D0000001,pc1,S-coord,lq3-0000000000000001,,AA:BB:CC:00:00:01,10.0.0.1,,5,5,50,50,DHCP`; `C0000002,PPP-user2,D0000002,user2,S-nocoord,lq3-0000000000000002,,AA:BB:CC:00:00:02,10.0.1.2,,1.5,1.5,15,15,PPP`; `C0000003,PPP-nomac,D0000003,nomac,S-nocoord,lq3-0000000000000002,,,10.0.1.3,,0.2,0.2,2,2,PPP`; `C0000004,HS-guest,D0000004,"guest, ""x""",S-small,lq3-0000000000000003,,AA:BB:CC:00:00:04,10.0.2.4,,0.5,0.5,5,5,Hotspot`.
- [ ] **Step 2: Make `expected.json` with LibreQoS itself.**

```bash
F=$PWD/tests/fixtures/lqnet; T=$(mktemp -d)
sed -E "s#^lqos_directory = .*#lqos_directory = \"$F\"#" /etc/libreqos/lqos.conf > $T/lqos.conf
LQOS_CONFIG=$T/lqos.conf /opt/libreqos/src/bin/lqos_setup migrate-classic-topology --dry-run > $T/out.txt
sed -n '/^{/,/^}/p' $T/out.txt > $F/expected.json; rm -r $T
```
Expected: exit 0, `generated: 3 topology node(s), 4 circuit(s), 4 device(s)`, and `expected.json` parses. Check by eye: `C0000003` device has no `mac` key; `S-nocoord` has no coordinate keys.
- [ ] **Step 3: Write the failing tests** in `src/lqnet.rs`:
  - `matches_libreqos_migration_output`: read the fixture pair (rows through `csv::Reader` into `Row`), render, parse both; equal after one rule: `latitude`/`longitude` compare with tolerance `1e-6`.
  - `row_without_ipv4_is_skipped_with_warning`: two rows, one with `ipv4: ""`; one circuit out; one warning that holds the circuit name.
  - `render_is_stable_for_row_order`: rows reversed give the same text; text ends with `"}\n"`.
  - `empty_world_is_a_valid_document`: empty object and no rows → `{"schema_version":2,"match":{"mode":"ip","steering_vlans":[]},"topology":[],"circuits":[]}` (parsed compare).
- [ ] **Step 4: Run `cargo test lqnet` and expect FAIL** (function missing).
- [ ] **Step 5: Implement `render_libreqos_network`.** Build with `serde_json::json!`. Topology in node-name order (the `Value` object is already sorted). Circuits sorted by `circuit_id`. One row = one circuit with one device (lqosync makes one device per circuit; add a `shortcut:` comment that says so and that grouping by circuit ID is needed if that changes). IPv4 text: split on `,`, trim, add `/32` when there is no prefix. Rates: parse the CSV rate text to `f64`.
- [ ] **Step 6: Run `cargo test` and expect PASS; `cargo clippy --all-targets -- -D warnings` clean.**
- [ ] **Step 7: Commit** `feat: render libreqos_network.json from the build`.

### Task 2: LibreQoS source read and the three-file write

**Files:**
- Modify: `src/settings.rs` (struct `Libreqos`, default), `settings.example.toml`, `src/lqnet.rs`, `src/apply.rs`, `src/cycle.rs` (cycle and `CycleReport`), `src/cli.rs` (status and `check` print one line)
- Test: `src/lqnet.rs`, `src/apply.rs`, `src/cycle.rs`

**Interfaces:**
- Consumes: `render_libreqos_network`, `LQNET_FILE` (Task 1).
- Produces:
  - `Libreqos { pub lqos_conf: String, .. }`, default `"/etc/libreqos/lqos.conf"`.
  - In `src/lqnet.rs`: `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)] pub enum Source { Classic, Network, Other(String), Unknown(String) }` and `pub fn read_source(lqos_conf: &Path) -> Source`. `shaped_devices` → `Classic`; `libreqos_network` → `Network`; another value → `Other(value)`; a read or parse error or no `[topology] source` → `Unknown(reason)`. It never returns an error.
  - `CycleReport { pub lqos_source: Option<Source>, .. }` (serde default, so old status files still read).
  - `apply::write_pair` is replaced by `pub fn write_files(lqos_dir: &Path, files: &[(&str, &str)], backups: &Path, keep: usize, now: u64) -> Result<bool>` (file name, text; same backup and "all same → no write, no backup" rules as `write_pair`; writes in list order).

- [ ] **Step 1: Write the failing tests:**
  - `src/lqnet.rs`: `read_source_classic`, `read_source_network`, `read_source_other` (`source = "uisp"`), `read_source_missing_file_is_unknown`, `read_source_bad_toml_is_unknown`, `read_source_without_key_is_unknown`.
  - `src/apply.rs`: port the two `write_pair` tests to `write_files` with three files; add `third_file_change_alone_writes_and_backs_up`.
  - `src/settings.rs`: `lqos_conf_defaults_to_etc_libreqos`.
  - `src/cycle.rs` (use the existing fake connector env; give `Env` a temp `lqos.conf`): `first_cycle_writes_three_files` (file exists, mode 0644, `schema_version` 2, circuit count = CSV row count, `rep.lqos_source == Some(Source::Classic)`); `unchanged_world_does_not_rewrite_libreqos_network` (second cycle: same mtime, `rep.changed` false); `libreqos_network_change_alone_counts_as_change` (delete only that file between cycles → `rep.changed` true and the file is back); `unreadable_lqos_conf_is_a_warning_not_an_error` (no `lqos.conf` → cycle Ok, files written, one warning that holds the path); `crm_source_is_a_warning` (`source = "uisp"` → warning `LibreQoS topology source is uisp: LibreQoS does not read the lqosync files`); extend `check_mode_writes_nothing` (no `libreqos_network.json` made; `rep.lqos_source` set).
- [ ] **Step 2: Run `cargo test` and expect FAIL.**
- [ ] **Step 3: Implement.** In `cycle`, before the build: `rep.lqos_source = Some(read_source(..))`, and the warning for `Other`/`Unknown`. After `render_csv`: render the document, add its warnings, include it in the `rep.changed` comparison and in the `write_files` list (after the pair). `request_import` stays as it is for every source (Task 4 decides if `Network` needs it). `lqosync status` and `check` print `LibreQoS source: <shaped_devices | libreqos_network | other: x | unknown: reason>`.
- [ ] **Step 4: Run `cargo test` and expect PASS; clippy clean.**
- [ ] **Step 5: Commit** `feat: write libreqos_network.json and read the LibreQoS source`.

### Task 3: Live write with the classic source (owner gate)

The LibreQoS source stays `shaped_devices`. The lqosd watcher is off, so the new file has no effect on shaping.

**Files:** none changed.

- [ ] **Step 1: Build:** `cargo build --release`. Expect success. Give the owner one deploy message (memory rule: build first; no rollback block in the same message): install per `docs/wiki/Install-and-Upgrade.md`, restart `lqosync`. No settings change is necessary.
- [ ] **Step 2: Verify after one cycle:** `/opt/libreqos/src/libreqos_network.json` exists, owner root, mode 0644, regular file; `lqosync status` shows `LibreQoS source: shaped_devices`.
- [ ] **Step 3: Compare with LibreQoS:** run `/opt/libreqos/src/bin/lqos_setup migrate-classic-topology --dry-run` (live pair) and compare its JSON with the live `libreqos_network.json` (parsed; coordinates with tolerance `1e-6`). Expect equal. A difference stops the plan: fix Task 1 first.
- [ ] **Step 4: Confirm no change to shaping:** `lqosync status` shows control plane and dataplane `Ok`; the lqosync journal has no new warning.

### Task 4: Live probe with source `libreqos_network` (owner window)

Goal: learn the import artifact form, the apply path, and what the web UI source switch needs. During the probe the lqosync control-plane proof can fail and send one `apply_failed` notice. Keep the window short.

**Files:**
- Create: `docs/wiki/LibreQoS-Network-Source.md` (section "Probe results, <date>")
- Create: `tests/fixtures/lqnet/topology_import.json` (real key structure, synthetic values from the Task 1 fixture)

- [ ] **Step 1: Owner switch** (one message): back up `/etc/libreqos/lqos.conf` to a unique name (memory rule: unique backup target), then select "LibreQoS network" in the web UI (Configuration → Integration → Topology Source) and save.
- [ ] **Step 2: Record**, each as fact in the probe section:
  - Did the web UI change `[topology] source` in `/etc/libreqos/lqos.conf`? Did it restart a service, or is `sudo systemctl restart libreqos-lqosd libreqos-scheduler` necessary (the `lqos_setup` migration text says so)?
  - `lqosync status` shows `LibreQoS source: libreqos_network` after the next cycle, with no lqosync restart.
  - lqosd journal line: `accepted; topology outputs updated` or `rejected` with reason.
  - `topology_import.json`: value of `source` and `imported.source`; the `imported` key list; whether `imported.shaped_devices` lists the circuits, and the keys of one item; whether `compatibility_network_json` exists and its form.
  - `topology_runtime_status.json`: `ready` and a new `shaping_generation`.
  - `lqosync status`: control plane and dataplane result.
  - After the next lqosync write (a real client change): does the watcher pick up the renamed file (journal line), and does `shaping_generation` change? Is `reload_request.json` consumed?
- [ ] **Step 3: Decide**, and write the decision in the probe section: keep or remove `request_import` for `Source::Network` (remove only if a write without it is applied).
- [ ] **Step 4: Owner rollback** (separate message, only now): select "Shaped devices" in the web UI Topology Source (plus the restart, if Step 2 showed it is necessary). The classic pair is current because lqosync writes it every cycle. Verify `lqosync status` is `Ok` and shows `LibreQoS source: shaped_devices`.
- [ ] **Step 5: Make the fixture** `topology_import.json`: the probe artifact form with the Task 1 fixture values. No live data.
- [ ] **Step 6: Commit** `docs: libreqos_network source probe results`.

### Task 5: Control-plane proof and import request for source `libreqos_network`

**Gate:** this task assumes the probe shows `imported.shaped_devices` with the same item keys as today (`circuit_id`, `device_id`, `ipv4`, rates, …). If it does not, stop and update this task from the probe results before code.

**Files:**
- Modify: `src/proof.rs` (`control_plane_ok`); `src/cycle.rs` only if Task 4 Step 3 removed the import request for `Source::Network`
- Test: `src/proof.rs`, `src/cycle.rs`

**Interfaces:**
- Consumes: the probe value of the artifact `source` for `libreqos_network` (Task 4); fixture `tests/fixtures/lqnet/topology_import.json`; `Source` (Task 2).
- Produces: `control_plane_ok(lqos_state, network, rows) -> bool` keeps its signature. With the `libreqos_network` artifact source, it compares `imported.shaped_devices` with `rows` (same `Device` normalisation and `compare` rules) and does not compare `compatibility_network_json`.

- [ ] **Step 1: Write the failing tests:** `libreqos_network_import_proves_devices` (fixture artifact + fixture rows → true); `libreqos_network_import_with_other_rate_fails` (one `download_max_mbps` changed → false); `libreqos_network_import_with_missing_circuit_fails`. The existing `legacy/manual` tests stay unchanged. If Task 4 removed the import request: `network_source_write_makes_no_import_request` in `src/cycle.rs`.
- [ ] **Step 2: Run `cargo test` and expect FAIL.**
- [ ] **Step 3: Implement** the branch on `artifact["source"]` (and the import request rule, if any).
- [ ] **Step 4: Run `cargo test` and expect PASS; clippy clean.**
- [ ] **Step 5: Commit** `feat: prove a libreqos_network import`.

### Task 6: Switch runbook and docs

**Files:**
- Modify: `docs/wiki/LibreQoS-Network-Source.md` (from Task 4), `docs/wiki/Settings-Reference.md`, `docs/wiki/How-It-Works.md`, `docs/wiki/_Sidebar.md`, `README.md` (phase table: one row), `settings.example.toml` comment for `lqos_conf`

- [ ] **Step 1: Write the runbook** in `LibreQoS-Network-Source.md`, ASD-STE100:
  - Switch: select "LibreQoS network" in the web UI Topology Source (plus the Task 4 restart, if necessary); verify `lqosync status` shows the source and `Ok`.
  - Rollback: select "Shaped devices" the same way. No file restore is necessary: lqosync keeps both formats current.
  - WARNING: Do not run `lqos_setup migrate-classic-topology`. lqosync writes the file (the tool refuses, or with `--force` it replaces the lqosync file until the next change).
  - CAUTION: Edits on the LibreQoS Network web page are temporary. The next lqosync write replaces them.
- [ ] **Step 2: Settings-Reference:** `lqos_conf`, default, effect. How-It-Works: the third file and the source read in the data flow.
- [ ] **Step 3: Commit** `docs: libreqos_network source runbook`.
