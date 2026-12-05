# lqosync Phase 2 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `lqosync` keeps each online client address in the `via-` address list of one WAN on the core router, balances the clients by WAN capacity, and moves them on a WAN failure and back on recovery.

**Architecture:** The core router is the `[[router]]` with role `core`. Each cycle, after `build`, the cycle reads the core router (interfaces, netwatch, address lists), a pure planner in `src/wan.rs` decides the home WAN and the current WAN of each online client, and `src/wanlist.rs` turns the result into list writes with a removal hold. State is in `/var/lib/lqosync/wan.json`. `check` shows the plan and writes nothing. `[writer] enabled = false` plans and saves state, and writes no entry.

**Tech Stack:** same crate and crates as Phase 1 (Rust 2024, tokio, mikrotik-rs 0.9.0, serde, toml, anyhow). No new crate.

**Spec:** `/opt/lqosync/docs/superpowers/specs/2026-12-05-lqosync-design.md` §7 (`[[wan]]`, `[balance]`, `[failover]`, `[writer]`) and §10.

## Global Constraints

- All Phase 1 global constraints stay (root only, `deny_unknown_fields`, temp file + rename, ASD-STE100 for persisted text, commit trailer `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`, `shortcut:` comments state limit and upgrade point).
- `lqosync` writes only address-list entries whose comment starts with `lqosync: ` and whose list is the `list` of a `[[wan]]`. It never writes mangle rules, routes, range lists, netwatch or other lists.
- Entry comment: exactly `lqosync: <Circuit ID>`. Entry address: one IPv4 address, no prefix.
- Only online clients (the clients read in this cycle) have entries. IPv6 gets no entry.
- Failover starts in the same cycle that sees the WAN down. Failback needs `up_after_seconds` (default 120) of continuous up.
- A WAN with unknown health (core router not read, an interface or netwatch entry missing, or no probe up or down) never changes its stored health: a WAN that is up stays up, a WAN that is down stays down until a real Up after `up_after_seconds`.
- The removal hold counts only removed entries. A list change of an entry (`set list=`) is not a removal and is never held.
- `check` and `writer.enabled = false` write no entry. `check` also saves no state.
- Two WANs today: `WAN1` (`pppoe-out1`, `via-WAN1`, ranges `WAN1-CUSTOMERS`, netwatch `lqosync wan1 a`/`b`, 320M/320M) and `WAN2` (`pppoe-out2`, `via-WAN2`, `WAN2-CUSTOMERS`, `lqosync wan2 a`/`b`, 320M/320M).

## Review Focus

1. The core router does not answer: no write, no health change, no home change; status shows the error. → Task 5 test `core_offline_changes_nothing`.
2. A netwatch comment in settings that does not exist on the router: that WAN is `unknown`, not `down`; no mass move. → Task 3 test `missing_probe_is_unknown_not_down`.
3. Two online clients with the same IPv4 (stale lease): exactly one entry for that address. → Task 3 test `one_entry_per_address`.
4. An `lqosync:` entry that is in the wrong `via-` list or has an old address: it is corrected with `set`, not removed and added. → Task 4 test `wrong_list_is_set_not_replaced`.
5. Reconnect with a new address in the other WAN's range: the client keeps its home WAN. → Task 3 test `new_address_keeps_home`.

---

### Task 1: Phase 2 settings

**Files:**
- Modify: `src/settings.rs`, `settings.example.toml`
- Test: `src/settings.rs`

**Interfaces:**
- Produces (replace the `toml::Table` placeholders):
  - `pub struct Wan { pub name: String, pub list: String, pub ranges: String, pub interface: String, pub netwatch: Vec<String>, pub capacity: String }`
  - `pub struct Balance { pub tolerance_pct: f64 /*10*/, pub max_moves_per_cycle: usize /*5*/ }`
  - `pub struct Failover { pub up_after_seconds: u64 /*120*/ }`
  - `pub struct Writer { pub enabled: bool /*false*/, pub max_removed: usize /*50*/, pub max_removed_percent: f64 /*20*/ }`
  - `Settings { wan: Vec<Wan>, balance: Balance, failover: Failover, writer: Writer, .. }` with `#[serde(default)]` on the three structs.
  - `impl Settings { pub fn core(&self) -> Option<&Router> }` (the router with role `core`).
- `validate` adds: when `wan` is not empty: a core router exists; at least two WANs; names unique; each `list` starts with `via-` and is unique; `ranges`, `interface` non-empty; `netwatch` non-empty; `capacity` parses with `parse_rate` and is above zero; `tolerance_pct` in 0..=100; `max_removed_percent` in 0..=100.
- `settings.example.toml`: the two WAN blocks of the Global Constraints, `[failover] up_after_seconds = 120`, `[writer] enabled = false`.

- [ ] **Step 1: Write the failing tests:** `example_wans_parse` (two WANs, `core()` is FSE-CORE), `wan_needs_core_router`, `wan_list_must_start_with_via`, `wan_names_and_lists_unique`, `wan_capacity_must_parse`, `old_wan_keys_are_an_error` (`check_target` is unknown).
- [ ] **Step 2: Run `cargo test settings` and expect FAIL.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run `cargo test` and expect PASS; `cargo clippy --all-targets -- -D warnings` clean.**
- [ ] **Step 5: Commit** `feat: Phase 2 settings`.

### Task 2: Core router reads and list commands

**Files:**
- Modify: `src/routeros.rs`, `src/mikrotik.rs`
- Create: `src/core.rs`
- Test: `src/routeros.rs`, `src/core.rs`

**Interfaces:**
- `RouterSession` gains `fn command(&mut self, path: &str, attrs: &[(&str, &str)]) -> impl Future<Output = Result<Vec<RosRow>, ReadError>> + Send;` (one RouterOS command with `=key=value` words; `print` stays). `MikrotikSession` implements it with the same timeout and trap mapping as `print`. Existing test fakes implement it (record the call, return `Ok(vec![])`).
- `core.rs` produces:
  - `pub struct Owned { pub id: String, pub list: String, pub address: Ipv4Addr, pub circuit: String }`
  - `pub struct CoreSnapshot { pub running: BTreeMap<String, bool> /*interface → running*/, pub netwatch: BTreeMap<String, String> /*comment → status*/, pub ranges: BTreeMap<String, Vec<(u32, u32)>> /*range list name → inclusive u32 ranges*/, pub owned: Vec<Owned> }`
  - `pub async fn read_core<S: RouterSession>(s: &mut S, wans: &[Wan]) -> Result<CoreSnapshot, ReadError>`: prints `/interface` (`name,running`), `/tool/netwatch` (`comment,status`), `/ip/firewall/address-list` (`.id,list,address,comment,disabled`). Keep only: interfaces named in `wans`; netwatch rows whose comment is in a `netwatch` list; address-list rows whose list is a `ranges` list (not disabled) or a `via-` `list` of `wans` with comment starting `lqosync: `.
  - `pub fn parse_range(s: &str) -> Option<(u32, u32)>`: `a.b.c.d`, `a.b.c.d/n`, `a.b.c.d-e.f.g.h`.
  - `pub async fn add<S: RouterSession>(s: &mut S, list: &str, address: Ipv4Addr, comment: &str) -> Result<(), ReadError>`, `pub async fn remove<S: RouterSession>(s: &mut S, id: &str) -> Result<(), ReadError>`, `pub async fn set<S: RouterSession>(s: &mut S, id: &str, list: Option<&str>, address: Option<Ipv4Addr>) -> Result<(), ReadError>` — commands `/ip/firewall/address-list/add`, `/remove` (`numbers=<id>`), `/set` (`numbers=<id>`, `list=`, `address=`).
- The core router read uses the session of the core `[[router]]` (its user must have `read,write,api`).

- [ ] **Step 1: Write the failing tests:** `parse_range_forms` (`10.17.0.0/24` → (10.17.0.0, 10.17.0.255); `10.0.100.222-10.0.100.232`; single address; `/0`, `/32`; bad text → None), `read_core_keeps_only_relevant_rows` (fake rows: other lists, a `via-` entry without the comment, a disabled range entry, an unrelated netwatch → all dropped), `list_commands_send_exact_words` (fake records `("/ip/firewall/address-list/set", [("numbers","*1"),("list","via-WAN2")])`).
- [ ] **Step 2: Run `cargo test core routeros` and expect FAIL.**
- [ ] **Step 3: Implement.** Port the RouterOS word format from `/home/pi/LQoSync3.0/src/mikrotik.rs` (`ListWriter` impl) and `/home/pi/LQoSync3.0/src/wan_writer.rs` (`read_owned`).
- [ ] **Step 4: Run `cargo test`; clippy clean.**
- [ ] **Step 5: Commit** `feat: read the core router and write list entries`.

### Task 3: WAN planner (pure)

**Files:**
- Create: `src/wan.rs`
- Test: `src/wan.rs`

**Interfaces:**
- Consumes: `Settings` (`wan`, `balance`, `failover`, `runtime.grace_seconds`), `CoreSnapshot`, `parse_rate`.
- Produces:
  - `pub struct WanClient { pub key: String /*memory key*/, pub circuit: String, pub ip: Ipv4Addr, pub down: f64 /*Max download Mbps*/ }`
  - `#[derive(Serialize, Deserialize, Default)] pub struct WanState { pub home: BTreeMap<String, Home>, pub health: BTreeMap<String, Health> }`, `pub struct Home { pub wan: String, pub last_seen: u64 }`, `pub struct Health { pub down: bool, pub up_since: Option<u64> }`
  - `pub enum Event { Down { wan: String, moved: usize, to: Vec<String> }, Up { wan: String, moved: usize }, AllDown }`
  - `pub struct WanLine { pub name: String, pub state: String /*up|down|unknown: <why>*/, pub capacity: f64, pub target_pct: f64, pub actual_pct: f64, pub clients: usize }`
  - `pub struct Planned { pub entries: BTreeMap<Ipv4Addr, (String /*list*/, String /*circuit*/)>, pub events: Vec<Event>, pub lines: Vec<WanLine>, pub moves: usize, pub warnings: Vec<String> }`
  - `pub fn plan(s: &Settings, core: &CoreSnapshot, clients: &[WanClient], st: &mut WanState, now: u64) -> Planned`
- Algorithm (spec §10.2–10.4), in this order:
  1. **Health** for each WAN: `unknown` if its interface or any of its netwatch comments is not in `core` (warning names it; state unchanged). Else raw up = `running && any netwatch status == "up"`. Raw down → `down = true`, `up_since = None`; if it was up, push `Down`. Raw up while `down` → set `up_since` if None; when `now - up_since >= up_after_seconds` → `down = false`, push `Up`.
  2. **One entry per address:** for clients with the same `ip`, keep the first in input order; warn for the others.
  3. **Home:** keep `st.home[key]` and set `last_seen = now`. New key: the WAN of an owned entry with `circuit` == client circuit; else the first WAN in settings order whose `ranges` hold the ip; else the up (or unknown) WAN with the largest gap below its target. Remove homes with `now - last_seen > grace_seconds`.
  4. **Balance** among WANs that are not down: sums of `down` by home; target share = capacity / sum of capacities. While some WAN is above target by more than `tolerance_pct` points and `moves < max_moves_per_cycle`: move the client with the smallest `down` from the most-over to the most-under WAN (change its home). Skip balance in a cycle with any `Down`/`Up` event.
  5. **Current WAN:** the home if not down; else the not-down WAN with the largest gap (fill by `down`, largest client first); if all WANs are down → home, push `AllDown` once while all stay down.
  6. `entries[ip] = (wan.list, circuit)`. `Down.moved`/`Up.moved` count clients whose current WAN changed because of the event.
- [ ] **Step 1: Write the failing tests** (two WANs of 320 unless stated):
  - `first_run_adopts_range_wan` (ip in `WAN2-CUSTOMERS` range → home WAN2; no moves)
  - `owned_entry_beats_range` (owned entry in `via-WAN1` for the circuit, ip in WAN2 range → WAN1)
  - `new_address_keeps_home` (home WAN1, new ip in WAN2 range → entry in `via-WAN1`)
  - `balance_moves_smallest_first_and_respects_limit` (all 10 clients on WAN2 → 5 moves max, smallest first)
  - `within_tolerance_no_moves`
  - `down_moves_all_at_once_and_keeps_home` (WAN1 not running → all to WAN2, homes unchanged, one `Down` event with count)
  - `failback_waits_up_after_seconds` (up at t, not back at t+119, back at t+120 with `Up`)
  - `flap_resets_up_since`
  - `all_down_moves_nobody` (one `AllDown`, entries = homes)
  - `missing_probe_is_unknown_not_down`
  - `one_entry_per_address`
  - `grace_prunes_old_homes`
- [ ] **Step 2: Run `cargo test wan::` and expect FAIL.**
- [ ] **Step 3: Implement `plan`.**
- [ ] **Step 4: Run `cargo test`; clippy clean.**
- [ ] **Step 5: Commit** `feat: WAN planner`.

### Task 4: List write plan and apply

**Files:**
- Create: `src/wanlist.rs`
- Test: `src/wanlist.rs`

**Interfaces:**
- Consumes: `Owned`, `Planned.entries`, `core::{add, remove, set}`, `Writer`.
- Produces:
  - `pub struct ListPlan { pub add: Vec<(Ipv4Addr, String /*list*/, String /*circuit*/)>, pub set: Vec<(String /*id*/, Option<String> /*list*/, Option<Ipv4Addr>)>, pub remove: Vec<(String /*id*/, Ipv4Addr)> }`
  - `pub fn list_plan(owned: &[Owned], wanted: &BTreeMap<Ipv4Addr, (String, String)>) -> ListPlan`: match owned to wanted first by circuit (fix list/address with one `set`), then by address; duplicate owned entries for one circuit or address → the extra ones go to `remove`; wanted with no owned → `add`.
  - `pub fn held(p: &ListPlan, owned: usize, w: &Writer) -> bool`: `remove.len() > max_removed || remove.len() as f64 * 100.0 > owned as f64 * max_removed_percent` (with `owned == 0` → not held).
  - `pub async fn apply<S: RouterSession>(s: &mut S, p: &ListPlan) -> Result<usize, ReadError>`: order `set`, then `add`, then `remove` (a moved client never has zero entries); stop at the first error; return the count done.
  - `pub fn describe(p: &ListPlan) -> Vec<String>` lines for `check`: `add 10.0.0.1 via-WAN1 (C1)`, `move <ip> to via-WAN2 (C1)`, `address <old> -> <new> (C1)`, `remove 10.0.0.9`.
- [ ] **Step 1: Write the failing tests:** `wrong_list_is_set_not_replaced`, `old_address_is_set`, `missing_is_added`, `gone_is_removed`, `duplicate_owned_is_removed`, `hold_counts_only_removals` (1000 sets + 0 removes → not held; 60 removes → held), `apply_order_set_add_remove` (fake records order), `apply_stops_at_first_error`.
- [ ] **Step 2: Run `cargo test wanlist` and expect FAIL.**
- [ ] **Step 3: Implement.** Port the matching ideas of `/home/pi/LQoSync3.0/src/wan_writer.rs` (`plan`, hold) in the simpler form above.
- [ ] **Step 4: Run `cargo test`; clippy clean.**
- [ ] **Step 5: Commit** `feat: list write plan with removal hold`.

### Task 5: Wire WAN step into the cycle

**Files:**
- Create: `src/wanstep.rs` (keeps `cycle.rs` small)
- Modify: `src/cycle.rs`, `src/telegram.rs`, `src/settings.rs` (`notify` already accepts `wan`)
- Test: `src/wanstep.rs`, `src/cycle.rs`

**Interfaces:**
- Produces:
  - `#[derive(Serialize, Deserialize, Default, Clone, Debug)] pub struct WanReport { pub lines: Vec<WanLine>, pub writer: String /*off|written N|held: <why>|planned (check)|error: <text>|not configured*/, pub changes: Vec<String>, pub events: Vec<String> }` (derive serde on `WanLine` too).
  - `pub async fn wan_step<C: Connector>(s: &Settings, c: &C, sessions: &mut BTreeMap<String, Option<C::Session>>, p: &Paths, clients: &[Client], mem: &Memory, now: u64, write: bool) -> (WanReport, bool /*busy: an event or an address change*/)`
  - `CycleReport` gains `#[serde(default)] pub wans: WanReport`. The event lines are in `wans.events`.
  - `telegram::Event::Wan` (name `wan`); `run` sends one `Wan` message per cycle that has `wans.events`, text = the event lines.
- Behavior:
  - `s.wan` empty → `writer = "not configured"`, nothing else.
  - Build `WanClient`s from the cycle's online `clients` with a non-empty IPv4: `key = mem_key(c)`, `circuit` = the circuit ID of that key in `mem`, `down = c.max.down`.
  - Read the core router via its session (`read_router`-like reconnect rules: one free reconnect, then error). On error: `writer = "error: <ReadError>"`, no plan, no state change, no write (test `core_offline_changes_nothing`).
  - Load `<state>/wan.json` (missing → default; corrupt → warning, default, and the file is replaced at the next save). Run `plan`. Build `list_plan` + `describe` → `changes`.
  - `write == false` → `writer = "planned (check)"`, save nothing.
  - `writer.enabled == false` → save `wan.json`, `writer = "off"`, no list write.
  - Else if `held` → save `wan.json`, `writer = "held: N removals"`. Else `apply`; `writer = "written N"` or `"error: ..."`; save `wan.json`.
  - `busy` = any event, or any `set` with an address change. In `run`, `busy` forces the active interval.
  - The cycle calls `wan_step` after `build` and before the `if !write` return, so `check` shows the WAN plan.
  - Order note: `wan_step` runs even when `rep.changed == false`.
- [ ] **Step 1: Write the failing tests** with the fake connector and a fake core session: `writer_off_plans_and_saves_state`, `check_saves_nothing`, `writes_when_enabled`, `held_writes_nothing`, `core_offline_changes_nothing`, `failover_event_sets_busy_and_message` (Telegram text contains `WAN1 down`), `no_wans_is_not_configured`.
- [ ] **Step 2: Run `cargo test wanstep cycle` and expect FAIL.**
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run `cargo test`; clippy clean; `cycle.rs` non-test code grows by at most ~20 lines.**
- [ ] **Step 5: Commit** `feat: run the WAN step in each cycle`.

### Task 6: CLI and docs

**Files:**
- Modify: `src/cli.rs`, `README.md`, `docs/GUIDE.md`, `docs/TROUBLESHOOTING.md`
- Test: `src/cli.rs`

**Interfaces:**
- Consumes: `CycleReport.wans`.
- `status` adds a `WANs` section after `Routers`: one table (WAN, State, Capacity, Target %, Actual %, Clients) and the line `writer: <writer>`; the event lines of the last cycle.
- `check` adds a `WAN list changes (N)` section with `wans.changes`, then `writer: planned (check)`.
- GUIDE: new section "10. Phase 2: WAN lists" with the owner steps, in this order: (1) make the write group and user on the core (`/user group add name=lqosync-write policy=read,write,api`, `/user add ... group=lqosync-write address=<LibreQoS host>/32`), (2) put that user in the core `[[router]]` block, (3) add the `[[wan]]` blocks, (4) `sudo lqosync validate` and `sudo lqosync check` (read the `WAN list changes`), (5) add the two mangle rules with `place-before` the `WAN2-CUSTOMERS` rule (exact commands from spec §10.1, one for each WAN), (6) set `[writer] enabled = true` and `sudo lqosync restart`, (7) check `/ip firewall address-list print count-only where list~"^via-"` equals the online client count. Rollback: `enabled = false`, restart, `/ip firewall mangle disable [find comment~"(lqosync)"]`, optional `/ip firewall address-list remove [find comment~"^lqosync: "]`.
- CLI reference table: update `status` and `check` rows.
- TROUBLESHOOTING: entries for `writer: held: N removals`, `writer: error: ...` (login refused → write user/policy), `WAN <name> unknown: netwatch "<comment>" not found`, `WAN1 down` events, a client on the wrong WAN (examine `via-` entries and mangle order).
- [ ] **Step 1: Write the failing tests:** `status_shows_wans_section`, `check_shows_wan_changes`.
- [ ] **Step 2: Run and expect FAIL. Step 3: implement. Step 4: `cargo test`, clippy, `cargo fmt --check`, `cargo build --release`.**
- [ ] **Step 5: STE check the docs** (`python3 ~/.claude/skills/asd-ste100/scripts/ste_check.py docs/GUIDE.md --procedural`); fix real findings.
- [ ] **Step 6: Commit** `feat: WAN status and check output, Phase 2 guide`.

The owner runs the Phase 2 owner steps (GUIDE section 10). They are not part of the tasks.
