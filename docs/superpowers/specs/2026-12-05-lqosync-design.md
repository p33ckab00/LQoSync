# lqosync: design

Date: 2026-12-05. Status: draft for owner approval.

## 1. Intent

`lqosync` is a small Rust service and CLI. It replaces `lqosync3` on the production shaper.

- It reads clients from the MikroTik routers (PPPoE, DHCP, Hotspot).
- It writes `network.json` and `ShapedDevices.csv` for LibreQoS v3.
- It makes sure that LibreQoS applies the files (control plane and dataplane).
- On the core router, it puts each client address in one WAN address list. It balances the clients over the WANs by capacity and moves them when a WAN fails.

Why: `lqosync3` became too large (web UI, TUI, Topology Studio; `runner.rs` alone is 237 KB). The owner operates a small network alone. The owner wants a tool that has the simplicity of `updatecsv.py`, in Rust, with all configuration in one `settings.toml`.

## 2. Goals, non-goals, anti-goals

Goals:
- One binary, one settings file, one systemd service.
- The same shaping result as `lqosync3` for the same routers (same node names, same node IDs, same circuit IDs at cutover).
- A change on the router shows in the LibreQoS dataplane in less than one minute, and `lqosync status` shows the proof.

Non-goals:
- No web UI, no TUI, no Topology Studio, no canvas.
- No WAN level in `network.json`. Group nodes are top-level roots.
- No per-router speed order, no `speed_sources_off`, no DHCP per-plan mode, no template language for node names.
- No IPv6 entries in the WAN address lists.

Anti-goals (failure even if the code works):
- Two writers on `network.json` and `ShapedDevices.csv` at the same time.
- A client moves WAN without a reason (each move drops its open connections).
- A mass removal of address-list entries because of one bad router read.
- Files that are correct, but the bridge does not shape (for example `observe` mode), and the tool reports "OK".

## 3. Constraints

- Host: production LibreQoS v3 shaper. Services: `libreqos-lqosd`, `libreqos-scheduler`, `libreqos-bridge` (DPDK, engine `pci`).
- LibreQoS directory: `/opt/libreqos/src`. LibreQoS state: `/opt/libreqos/state`.
- LibreQoS rejects all of `network.json` if a node name is not unique (`LibreQoS.py`, "Non-unique Node name").
- `ShapedDevices.csv` uses the v3 format: 15 columns, with `Parent Node ID` and `Anchor Node ID`.
- In v3, `LibreQoS.py --updateonly` does nothing. The scheduler imports the file pair.
- Root only. The settings file has router and Telegram passwords in plain text.
- Routers today (from `/etc/lqosync3/lqosync3.toml`):
  - `FSEHub-Distro`, 10.200.1.2:8728, plain API, user `libreqos`. PPPoE on (per-plan nodes), DHCP on (`require_bound`), Hotspot off.
  - `FSE-CORE`, 10.200.1.1:8729, API-SSL with CA file, user `lqosync` (read). No subscriber sources.

## 4. Approaches

| Approach | Trade-off | Result |
|---|---|---|
| A. New project. Port the tested parts of `lqosync3` into a simpler form. | Some copied code. `lqosync3` stops, so the copies do not drift. | **Selected by the owner.** |
| B. Use `lqosync3` as a library (path dependency). | Almost no copy, but the build pulls all of `lqosync3` (ratatui, web crates, 237 KB runner) and ties the new tool to a retired project. | Rejected. |
| C. Port `updatecsv.py` line by line. | Known flow, but it has no v3 apply, no dataplane check and no WAN writer. We would write again the parts that already work in Rust. | Rejected. |

The owner said: "own project, not related to lqosync3, but port those lqosync3 parts into the simplest form."

## 5. Phases

- **Phase 1:** sync, files, apply and proof, CLI, status with DPDK, Telegram, exclusions. Cutover from `lqosync3` at the end of Phase 1.
- **Phase 2:** core router writer: WAN address lists, balance by capacity, failover and failback.

Phase 1 must run stable on production before Phase 2 goes live. A writer error can cut client internet.

## 6. Layout and access

| Item | Path |
|---|---|
| Source (git repo) | `/opt/lqosync` |
| Settings | `/opt/lqosync/settings.toml`, `root:root 0600`. In `.gitignore`. The repo has `settings.example.toml` without secrets. |
| Binary | `/usr/local/bin/lqosync` |
| Service | `/etc/systemd/system/lqosync.service`, runs `lqosync run` as root |
| State | `/var/lib/lqosync/` (circuit IDs, last seen, home WANs, last status, backups) |

- The binary stops at once if `euid != 0`: `lqosync: run with sudo`.
- The binary stops at once if `settings.toml` has a mode wider than `0600` or an owner other than root.

## 7. Settings file

All configuration is in `settings.toml`. Unknown keys are an error (`deny_unknown_fields`). Example:

```toml
[runtime]
scan_interval_active = 20      # seconds, after a cycle with changes
scan_interval_idle   = 120     # seconds, after a cycle without changes
grace_seconds        = 600     # a client that goes offline stays this long (keeps its ID on a reconnect)
keep_backups         = 20

[libreqos]
directory = "/opt/libreqos/src"
state_directory = "/opt/libreqos/state"
analytics_socket = "/dev/shm/libreqos-analytics.sock"
bridge_env = "/etc/libreqos/bridge.env"

[speed]
pppoe_sources   = ["secret_comment", "active_comment", "profile_comment",
                   "profile_rate_limit", "profile_name", "default"]
dhcp_sources    = ["lease_comment", "server_comment", "default"]
hotspot_sources = ["user_comment", "user_profile_rate_limit", "default"]
pppoe_default   = "10M/10M"
dhcp_default    = "50M/50M"
hotspot_default = "10M/10M"
min_pct         = 0.10         # Download/Upload Min = Max × min_pct
rate_limit_order = "routeros_rx_tx"
profile_name_regex = '(\d+(?:\.\d+)?)M'

[capacity]                      # node = (sum of client max speeds) × factor, then the cap
pppoe_factor   = 0.215
dhcp_factor    = 1.0
hotspot_factor = 1.0
pppoe_cap   = "620M/620M"       # optional
dhcp_cap    = "250M/250M"       # optional
hotspot_cap = ""                # empty = no cap

[exclude]
dhcp_servers     = []
ppp_profiles     = []
hotspot_profiles = []
names = []                      # client or device name, * wildcard
ips   = []                      # address or CIDR
macs  = []                      # * wildcard

[telegram]
enabled   = true
bot_token = "..."
chat_id   = "..."
notify    = ["start", "changes", "errors", "apply_failed", "wan"]

[[router]]
name     = "FSEHub-Distro"
role     = "distribution"       # distribution | access_concentrator | core
address  = "10.200.1.2"
port     = 8728
tls      = false
username = "libreqos"
password = "..."
hotspot  = false                # Hotspot is off on this router today; the role default is on
latitude  = 12.236199459585354   # optional: site map position of the nodes of this router
longitude = 122.02419129509887

[[router]]
name     = "FSE-CORE"
role     = "core"
address  = "10.200.1.1"
port     = 8729
tls      = true
tls_ca_file = "/opt/lqosync/FSE-CORE-ca.pem"
username = "lqosync-writer"
password = "..."

# Phase 2
[[wan]]
name      = "WAN1"
list      = "via-WAN1"                          # lqosync writes this list
ranges    = "WAN1-CUSTOMERS"                    # owner range list: first home WAN
interface = "pppoe-out1"                        # down when this interface is not running
netwatch  = ["lqosync wan1 a", "lqosync wan1 b"] # netwatch comments of the probes
capacity  = "320M/320M"

[[wan]]
name      = "WAN2"
list      = "via-WAN2"
ranges    = "WAN2-CUSTOMERS"
interface = "pppoe-out2"
netwatch  = ["lqosync wan2 a", "lqosync wan2 b"]
capacity  = "320M/320M"

[balance]
tolerance_pct = 10
max_moves_per_cycle = 5

[failover]
up_after_seconds = 120          # a WAN must stay up this long before failback

[writer]
enabled = false                 # Phase 2 switch
max_removed = 50
max_removed_percent = 20
```

Role defaults:

| Role | PPPoE | DHCP | Hotspot | Address-list writer |
|---|---|---|---|---|
| `distribution` | on | on | on | no |
| `access_concentrator` | on | off | on | no |
| `core` | off | off | off | yes (Phase 2) |

A router switch (`pppoe`, `dhcp`, `hotspot`) overrides the role default. Only one router can have the role `core`.

## 8. Phase 1 behavior

### 8.1 Read

Each cycle, for each router with a source on:
- PPPoE: `/ppp/secret`, `/ppp/active`, `/ppp/profile`.
- DHCP: `/ip/dhcp-server/lease` (bound leases only), `/ip/dhcp-server`.
- Hotspot: `/ip/hotspot/active`, `/ip/hotspot/user`, `/ip/hotspot/user/profile`.

A router that does not answer: keep its clients from the last good read (the grace rule applies). Report the router as offline. Do not remove its clients in that cycle.

### 8.2 Speed

Each client gets a rate from the first source in its list that gives a usable rate (both values above zero). The last source `default` always gives a rate. Port `speed.rs` from `lqosync3` (comment formats `|15M/15M`, `15M/15M`, `15M`; rate-limit order; profile-name regex; units k, M, G).

Max = the rate. Min = Max × `min_pct`. LibreQoS rejects a max below 0.2 and a min below 0.1: clamp to these values.

### 8.3 Exclusions

A client is not written if one of these matches: its DHCP server, PPP profile, Hotspot profile, name (circuit or device), IP (address or CIDR), or MAC (`*` wildcard). The status shows the count of excluded clients for each rule.

### 8.4 Groups and `network.json`

The node hierarchy is fixed in code. There is one level. Each group node is a top-level root with `children: {}`.

| Source | Node name | Node ID |
|---|---|---|
| PPPoE | `<ppp profile>-<router>` | `node_id("ppp_plan", router, profile)` |
| DHCP | `DHCP-<server>-<router>` | `node_id("dhcp_site", router, server)` |
| Hotspot | `HS-<router>` | `node_id("hotspot", router, "")` |

- `node_id` is the `lqosync3` scheme: `lq3-` + FNV-1a 64 of `kind|router|key`, 16 hex digits. Thus the IDs stay the same at cutover.
- The DHCP nodes come from the leases. Settings do not list DHCP servers.
- A group with no written client has no node.
- Node rate: (sum of the Max rates of its clients) × factor of its source, then the cap. Not below 0.2.
- `type = "site"`.
- Two groups with the same name (for example a PPP profile `DHCP-LAN`): the cycle stops, writes nothing, and reports the collision.
- `lqosync` owns all of `network.json`.
- Each node gets `latitude` and `longitude` from the optional keys of its `[[router]]` block (owner decision, 2026-12-05). The LibreQoS site map uses them. A router without coordinates gives nodes without coordinates. `validate` requires both keys or none, latitude from -90 to 90, longitude from -180 to 180.

### 8.5 `ShapedDevices.csv`

One row for each client. Columns: `Circuit ID, Circuit Name, Device ID, Device Name, Parent Node, Parent Node ID, Anchor Node ID, MAC, IPv4, IPv6, Download Min Mbps, Upload Min Mbps, Download Max Mbps, Upload Max Mbps, Comment`.

- Client key: PPPoE = user name, DHCP = MAC, Hotspot = user name (else MAC).
- Circuit ID and Device ID: 8 random characters `[0-9A-Z]`, kept in `/var/lib/lqosync/ids.json` for each client key.
- First run: read the current `ShapedDevices.csv` and keep the existing IDs of the clients that match (by circuit name, then MAC, then IP). Thus LibreQoS history stays connected.
- Circuit name: PPPoE = user name, DHCP = `DHCP-<host name or MAC>`, Hotspot = `HS-<user>`. (Same as `lqosync3` today.)
- Two clients with the same IP: the first router in `settings.toml` wins; the other row is not written and the status shows a warning.
- A client that goes offline stays for `grace_seconds`, then its row goes away.

### 8.6 Write and apply

When the rendered files differ from the files on disk:
1. Copy the current files to `/var/lib/lqosync/backups/<unix seconds>/`. Keep `keep_backups` folders.
2. Write `network.json`, then `ShapedDevices.csv`. Each write is a temporary file plus `rename` (atomic).
3. Write `<state_directory>/scheduler/reload_request.json` with `{"requested_at", "nonce", "requested_by":"lqosync"}`. The scheduler imports the pair in about 1 second (the same request as the LibreQoS UI reload button).

### 8.7 Proof that the change took effect

In the next cycles, until both checks pass:
- **Control plane:** `<state_directory>/topology/topology_import.json` matches the written files (nodes, circuits, addresses, all four rates). Port `import_evidence.rs`.
- **Dataplane:** start this check after the control plane check passes. Read `<state_directory>/topology/topology_runtime_status.json`. The runtime must have `schema_version` 1 and `ready` true. Take its `shaping_generation` (64 hex characters). Then ask the bridge analytics socket for its applied state. The check passes when the applied generation is equal to `shaping_generation` and the applied circuit IDs include all the written circuit IDs. The bridge can have more circuits: `dynamic_circuits` in `lqos.conf` adds circuits for unknown IPs (fix 2026-12-06). Generations are content hashes: a write that keeps the same world keeps the same generation, and this check passes for it. While the bridge has no report, the check waits. Port `worker_util::ipc::request_with_peer` and `Applied::from_report`, and the runtime check of `apply_evidence/verify.rs`. Do not port the per-field compare of `take_effect.rs`.

If a check does not pass in 3 cycles: Telegram `apply_failed`, and the status shows which check waits. At this notice only, lqosync sends the import request again with a new nonce. After the notice, lqosync does not send more requests. It waits at the idle interval until both checks pass or a new write replaces the pending proof.

### 8.8 Telegram

Send with the Bot API (HTTPS). Events: `start`, `changes` (added, updated, removed counts and up to 15 names), `errors`, `apply_failed`, `wan` (Phase 2). A send failure goes to the log only; it never stops a cycle.

## 9. CLI

All commands need root.

| Command | Action |
|---|---|
| `lqosync run` | The service loop. systemd runs it. |
| `lqosync enable` / `disable` | `systemctl enable --now` / `disable --now lqosync.service` |
| `lqosync start` / `stop` / `restart` | Same, for the running service |
| `lqosync status` | Detailed status (below) |
| `lqosync check` | One read and render. Shows `changed: yes` or `no`, the node table, and the changes. For each updated circuit, it shows the changed columns (old -> new for rates). Writes nothing. |
| `lqosync validate` | Checks `settings.toml`, file mode, router logins, and one read of `/system/identity` on each router (a user without read rights fails) |
| `lqosync nodes` | Table of `network.json`: node, ID, type, down, up, client count |
| `lqosync journal [-f] [-n N] [--since TIME] [--errors]` | The service journal through `journalctl -u lqosync.service`. The service writes one line for each event (start, cycle, changes, write, proof, WAN, warning, error) with a systemd priority prefix. `[runtime] log_every_cycle` (default `true`) adds one `cycle:` line for each cycle (owner decision, 2026-12-06). |
| `lqosync devices [TEXT] [--type ppp\|dhcp\|hotspot] [--node NAME]` | Table of `ShapedDevices.csv`. TEXT matches part of the name, IP or MAC. |

`lqosync status` sections:
- Service: state, uptime, last cycle, next cycle.
- Routers: online or offline, role, PPPoE / DHCP / Hotspot counts.
- Files: node count, device count, last change time.
- Exclusions and warnings: counts for each rule; duplicate IPs; clients on the `default` speed.
- Control plane: import matches (yes / waiting since).
- Dataplane / DPDK: `libreqos-bridge` state and uptime; engine and queue mode from `bridge.env` (a large warning for `observe`: no shaping); hugepages total and free (`/proc/meminfo`); DPDK-bound NICs (PCI address and driver, from sysfs); runtime ready (yes / no) and `shaping_generation` (first 12 characters); applied generation (first 12 characters); applied circuits / expected / capacity.
- WANs (Phase 2): up or down, capacity, target %, actual %, clients.
- Last error.

`run` writes the status to `/var/lib/lqosync/status.json` after each cycle. `status` reads this file and the live system items (systemd, sysfs, `/proc/meminfo`, `bridge.env`).

## 10. Phase 2: core writer

Updated 2026-12-05 after a read of `FSE-CORE` (RouterOS 7.25, RB5009). The text marks each owner decision.

### 10.0 Core router today

| Item | Value |
|---|---|
| WANs | WAN1 = `pppoe-out1`, WAN2 = `pppoe-out2`. Both 320M/320M, two accounts of the same upstream ISP (owner). |
| Routing tables | `wan1-rt`, `wan2-rt`. Each has a default route on its own PPPoE (`distance=1`) and a fallback on the other PPPoE (`distance=2`, `check-gateway=ping`). `main` is the same, WAN1 first. |
| PBR | Mangle `prerouting`, `passthrough=no`: rule 0 accepts `dst LOCAL-NETS`. Rule 5 marks `src WAN2-CUSTOMERS` to `wan2-rt`. Rule 6 marks `src WAN1-CUSTOMERS` to `wan1-rt`. Both have `in-interface-list=DOWNSTREAM`, `dst-address-type=!local`. Rule 5 comes first, so WAN2 wins for an address in both lists. |
| Range lists | Static split by range. WAN2: AccessLAN `10.17.0.0/24`, Wifi5Soft `10.0.22.0/24`, PPPoE pool `.222-.232` and `.244-.254`. WAN1: IPoE `10.15.0.0/24`, Pastdues `10.100.100.0/24`, PPPoE pool `.211-.221` and `.233-.243`. |
| Probes | Netwatch `lqosync wan1 a/b`, `lqosync wan2 a/b` (ICMP, 10 s). A `/32` route without fallback pins each probe host to its WAN. |
| Users | Group `lqosync-read` (`read,test,api`). No write group yet. |
| NAT | Masquerade on each PPPoE. |

The router chooses the route of each packet by its source address. A client that changes WAN loses all its open connections.

### 10.1 Address lists

- `lqosync` writes one `/32` entry for each online client IPv4 address in the `list` of its current WAN (`via-WAN1`, `via-WAN2`).
- Each entry has the comment `lqosync: <circuit id>`. `lqosync` changes only entries with this comment, and only in the lists of `[[wan]]`. Operations: add, remove, change address.
- Only online clients have an entry. When a client goes offline, its entry goes away. Thus the next owner of the address does not get the WAN of the old client.
- `lqosync` never changes mangle rules, routes, the range lists or other lists.
- Safety hold: if one write would remove more than `max_removed` entries or more than `max_removed_percent` of the owned entries, `lqosync` writes nothing. The status shows "held". The next cycle tries again. A WAN failover is not held.
- The owner adds the mangle rules one time, before rule 5 (one rule for each WAN):

  ```
  /ip firewall mangle add chain=prerouting action=mark-routing new-routing-mark=wan1-rt passthrough=no \
      src-address-list=via-WAN1 dst-address-list=!LOCAL-NETS dst-address-type=!local \
      in-interface-list=DOWNSTREAM comment="PBR: via-WAN1 -> wan1-rt (lqosync)" place-before=5
  ```

- The range lists and rules 5 and 6 stay. They are the safety net for an address without a `via-` entry. Examples: a new address before the next cycle, an excluded client, a stopped `lqosync`.
- The owner adds a write user, limited to the LibreQoS host address: group policies `read,write,api`. The `[[router]]` block of the core router uses this user.

### 10.2 Home WAN

- The home WAN belongs to the client key (PPP user name, DHCP MAC, Hotspot user), not to its address. `/var/lib/lqosync/wan.json` keeps it.
- First home WAN of a client, in this order:
  1. The `via-` entry with the `lqosync: ` comment for its circuit, if there is one.
  2. The WAN whose `ranges` list holds the client address (range `a-b` or CIDR).
  3. The up WAN with the largest gap below its target share.
- Thus the first run keeps the WAN that each client uses today. No connection drops at the start of Phase 2.
- Owner decision: when the address of a client changes (for example a PPPoE reconnect), the client stays on its home WAN. `lqosync` changes the address of its entry. Until the next cycle, the new address follows the range lists. If the range gives the other WAN, the client changes WAN two times and loses those new connections. A cycle with an address change counts as active (`scan_interval_active`) to keep this time short.
- A client that is offline for more than `grace_seconds` loses its home WAN.

### 10.3 Balance

- Basis: the sum of the Max download rates of the online clients on each WAN, against the WAN capacity. The node of a client does not matter. With two WANs of 320M, the target is 50/50.
- A new client goes to the up WAN with the largest gap below its target share.
- A client stays on its home WAN while each WAN is within `tolerance_pct` of its target. Outside the tolerance, move up to `max_moves_per_cycle` clients each cycle, smallest plan first. A move changes the home WAN.
- Owner decision: balance moves are allowed at any time of day.
- Owner decision: a client that reconnects goes back to its home WAN in the next cycle, unless that WAN is down. Then it goes to an up WAN, and it returns at failback.

### 10.4 Failover and failback

- Owner decision: `lqosync` makes the failover decisions.
- Each cycle, read `/interface` (the `running` flag of each WAN `interface`) and `/tool netwatch` (`status` of the entries whose comment is in `netwatch`).
- A WAN is down when its interface has no `running` flag, or when all its netwatch entries are `down`. The move starts in the same cycle.
- A WAN is up again when its interface has the `running` flag and one or more netwatch entries are `up`, for `up_after_seconds` without a break.
- WAN down: move all clients on that WAN at once to the up WANs, by capacity. The move limit does not apply. Keep their home WAN. Telegram `wan`: `WAN1 down: N clients moved to WAN2`.
- WAN up again: move its home clients back at once. Telegram `wan`.
- All WANs down: no client moves. Telegram `wan`. (Both WANs use the same upstream ISP, so an ISP failure takes both down.)
- Owner decision: the `distance=2` fallback routes stay as a safety net. They move traffic in seconds when a PPPoE goes down, before `lqosync` acts, and also when `lqosync` is stopped. The `via-` entries keep each client on the WAN that `lqosync` chose.

### 10.5 Status and CLI

- `lqosync status` adds a `WANs` section: each WAN up or down (and why), capacity, target %, actual %, client count, and the writer state (`written`, `held`, `off`, or the error).
- `lqosync check` also shows the list changes that the next cycle would write, and writes nothing.
- `[writer] enabled = false` reads and plans, and writes no list entry. The owner turns it on after a check.

## 11. Cutover (end of Phase 1)

0. On `FSEHub-Distro`, put the speed of each DHCP server in its comment (owner decision, 2026-12-05). Today `lqosync3` sets these speeds in its settings: LAN 50M, Wifi5Soft 100M, LibreQoEMgt 25M, ipoevlan10 50M. Example: `/ip dhcp-server set Wifi5Soft comment="100M/100M"`. The `server_comment` source reads them. Without this step, the DHCP clients without a lease comment get `dhcp_default`.
1. Run `lqosync check` beside `lqosync3`. Compare the output with the current files: the node names, node IDs and circuit IDs must be the same.
2. Stop and disable `lqosync3.service`, `lqosync3-web.service`, `lqosync3-web-broker.service`. Owner gives the go.
3. `sudo lqosync enable`. `lqosync run` stops when `systemctl is-active lqosync3.service` gives exit code 0 (time limit 5 s), so two writers cannot run. Watch `lqosync status` until the control plane and the dataplane checks pass.
4. Rollback: `sudo lqosync disable`, then start `lqosync3` again. The backups are in `/var/lib/lqosync/backups/`.

## 12. Parts to port from `lqosync3`

| Part | Source |
|---|---|
| Speed parser | `src/speed.rs` |
| PPPoE / DHCP / Hotspot reads and comment rates | `src/sources.rs`, `src/mikrotik.rs`, `src/routeros.rs` |
| Node ID | `src/topology.rs` (`node_id`, `fnv1a64`) |
| CSV v3 columns | `src/model.rs` |
| Write if changed, backup | `src/files.rs` |
| Scheduler import request and import check | `src/files.rs`, `src/import_evidence.rs` |
| Bridge applied state | `src/worker_util/ipc.rs`, `src/apply_evidence.rs` |
| Telegram send | `src/notify.rs` (send only) |
| Address-list writer and hold | `src/wan_writer.rs` |
| WAN ping | `src/wan_monitor.rs` (probe only) |

Dependencies: the same versions as `lqosync3` (`mikrotik-rs = 0.9.0`, `tokio`, `serde`, `toml`, `csv`, `regex`, `rustls`, `ciborium`, `anyhow`). Add `ureq` or use `tokio` + `rustls` for Telegram, whichever `lqosync3` uses.

## 13. Calls made in this design (owner to check)

- `grace_seconds = 600`, from `lqosync3` production (`subscriber_grace`).
- Caps (`pppoe_cap 620M`, `dhcp_cap 250M`) and `pppoe_factor 0.215`, `min_pct 0.10`, from `lqosync3` production.
- Circuit IDs are kept from the current CSV at the first run.
- A router that does not answer keeps its clients (grace rule).
- Phase 2 reads the netwatch status and the PPPoE `running` flag instead of its own ping (replaces the earlier "WAN ping uses the WAN interface" call). The router probes are correct (`/32` routes) and the write user needs no `test` policy.
- Phase 2 failback waits `up_after_seconds = 120`. A WAN failover starts in the same cycle.
- Phase 2 `via-` entries exist only for online clients.
- Phase 2 first home WAN comes from the owner range lists, so the start of Phase 2 moves no client.
- Two clients with the same IP: the first router wins.
- `settings.toml` is not in git (it has passwords).
- The example sets `hotspot = false` on `FSEHub-Distro`, the same as today.

## 14. Left to the builder

- Module layout inside the crate.
- Table output format of `nodes`, `devices`, `status`.
- Retry and timeout values for router connections.
