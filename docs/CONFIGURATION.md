# Configuration

The tool reads one TOML file. The default path is `/etc/lqosync3/lqosync3.toml`.
Use `--config <path>` to read a different file.

## Default settings

All default values are in [`config/defaults.toml`](../config/defaults.toml). The binary embeds this file, and the code has no other default values.
Your `/etc/lqosync3/lqosync3.toml` holds only the keys that you change, plus `[[routers]]`. The tool puts your keys on top of the defaults.

- `[router_defaults]` holds the defaults of each `[[routers]]` entry (port, TLS, sources, DHCP discovery, exclusions). Set a key in your `[router_defaults]` to change it for all routers. A `[[routers]]` entry changes only the keys that it sets.
- A list in a `[[routers]]` entry replaces the same list of `[router_defaults]`. Example: `routers.exclude.ips` replaces `router_defaults.exclude.ips`. The global `[exclude]` lists are different: the tool adds them to the router lists.
- `[router_defaults]` must not have `name`, `address`, `username`, or `password_file`. Set these keys in each `[[routers]]` entry.
- A key that is not in `config/defaults.toml` is an error.

## Rules

- The loader rejects an unknown key or a wrong value type. The error shows the key path, for example `runtime.scan_interval_active` or `routers[1].pppoe`.
- `circuits.comment_pppoe`, `comment_hotspot`, and `comment_dhcp` set the Comment column of each source. They must not be the same as `runtime.static_comment`.
- Do not put a password or a token in the TOML file. Use a `*_file` key or a `*_env` key.
- Each secret file must have mode `0600` and owner `root`. If not, the tool does not start.
- Rates are in Mbps. Intervals and timeouts are in seconds.
- The loader rejects a value out of range. Examples: `min_rate_percentage` above `1.0`, a factor below `0`, a timeout of `0`, `safe_min_mbps` below `0.1`, `max_floor_mbps` below `0.2`.
- Run `lqosync3 check` after each change.

## Policy in TOML, formats in code

All policy and tuning values are in TOML. These items are fixed in the code, because LibreQoS or RouterOS defines them:

- The RouterOS API paths, for example `/ppp/active`.
- The 13 columns of `ShapedDevices.csv` and their order.
- The file names `ShapedDevices.csv`, `network.json`, and `libreqos_network.json`.
- The `libreqos_network.json` schema.

## Differences from `updatecsv.py`

lqosync3 is a new design. `updatecsv.py` is a guide for the domain rules only. Refer to [ADR-0007](../brain/20-decisions/ADR-0007-fresh-design-not-a-port.md).
Before the cutover, `lqosync3 diff` shows each difference against the live files.

| Item | lqosync3 | `updatecsv.py` |
|------|----------|----------------|
| `rate-limit` order and units | RouterOS: `rx/tx`, a number with no unit is bit/s | First value is download, no unit is Mbps |
| DHCP `per_site` speed | Server comment, then settings | Settings only |
| Profile name speed | A number with a unit (`Tier-15M-WAN1` gives 15) | The last number (gives 1) |
| Comment speed | Units `k`, `M`, `G` in a pair. A unit must end the word (`5Main` is not a speed). | `M` only, no word end |
| Router failure | Keep the last good rows | Remove the rows if a different router succeeds |
| Mass removal | Hold the write (`[safety]`) | Remove at once |
| Rate floor | max >= `max_floor_mbps` (0.2) | `safe_min_mbps` (0.128) |
| Node `id`, `Parent Node ID` | Written ([ADR-0005](../brain/20-decisions/ADR-0005-topology-follows-v3.md)) | Not written |
| `flat_promotion` Parent Node | The circuit's own `client` node | Empty |
| Rate text | `50`, `157.5` | `50.0`, `157.5` |
| File write | Temporary file, `fsync`, rename | Write in place |

## Example

```toml
# /etc/lqosync3/lqosync3.toml

[runtime]
mode = "shadow"                 # shadow | apply
scan_interval_active = 25       # seconds, after a change
scan_interval_idle = 120        # seconds, when there is no change
error_retry_interval = 30       # seconds, after a cycle error
id_length = 8                   # length of new circuit IDs and device IDs
remove_inactive_entries = true
static_comment = "static"       # a row with this Comment is never removed (case is ignored)
subscriber_grace = 0            # seconds that a missing subscriber stays before removal
log_level = "info"              # error | warn | info | debug
state_dir = "/var/lib/lqosync3"

[router_access]
connect_timeout = 5             # seconds, for the TCP connection and the login
api_timeout = 10                # seconds, for each RouterOS API call
read_retries = 2                # more attempts for a failed read in the same cycle
retry_delay = 3                 # seconds between two attempts
offline_after = 300             # seconds (300 = 5 minutes) without a connection, then the router is offline
offline_action = "remove"       # remove | keep

[libreqos]
target = "auto"                 # auto | v2_pair | v3_pair | v3_network
directory = "/opt/libreqos/src" # LibreQoS lqos_directory
state_directory = "/opt/libreqos/state"   # LibreQoS state; no shaping/ShapedDevices.lastLoaded.csv = no full run yet
v3_config = "/etc/libreqos/lqos.conf"
v3_analytics_socket = "/dev/shm/libreqos-analytics.sock" # read-only worker telemetry
v3_bus_socket = "/run/lqos/bus"  # read-only lqosd bus: LibreQoS circuit rates for the Sankey
dpkg_status = "/var/lib/dpkg/status"   # the target "auto" reads the libreqos version here
v3_network_file = "libreqos_network.json"   # v3_network: the file in directory
v2_command = "/opt/libreqos/src/LibreQoS.py"
v2_args = ["--updateonly"]
v2_first_args = []              # the reload before the first full run of LibreQoS: a full run of LibreQoS.py
v2_timeout = 300                # seconds
v3_status_timeout = 60          # reserved: no effect yet (needs a v3 shaper test)

[network]
mode = "root_promotion"         # refer to ARCHITECTURE.md, "Network modes"
preserve_network_config = false
root_name = "LibreQoS-Network"  # root name for flat_global_root
root_type = "site"
root_download_mbps = 640
root_upload_mbps = 640

[nodes]                         # names of the nodes that the tool makes; "type" is optional
ppp = { name = "PPP-{router}" }
ppp_plan = { name = "{profile}-{router}" }
hotspot = { name = "HS-{router}" }
dhcp_site = { name = "DHCP-{server}-{router}" }
dhcp_plan = { name = "PLAN-DHCP-{plan}-{router}" }
client = { type = "client" }    # flat_promotion only

[circuits]                      # Circuit Name of each source
pppoe = "{user}"
hotspot = "HS-{key}"            # key = MAC without colons, or the user name
dhcp = "DHCP-{key}"             # key = client name, host name, or MAC without colons

[speed]
rate_limit_order = "routeros_rx_tx"    # routeros_rx_tx | download_upload
unitless_unit = "bps"                  # bps | mbps
profile_name_regex = '(\d+(?:\.\d+)?)\s*([kKmMgG])'
pppoe_sources = ["secret_comment", "active_comment", "profile_comment", "profile_rate_limit", "profile_name", "default"]

[safety]
enabled = true                  # hold a write that removes too many rows
max_removed_percent = 20        # percent of the circuits in one cycle
max_removed_count = 50          # rows in one cycle

[bandwidth_defaults]
min_rate_percentage = 0.50
safe_min_mbps = 0.128           # floor of the min rate, 0.1 or more
max_floor_mbps = 0.2            # floor of the max rate, 0.2 or more (LibreQoS rule)
pppoe_default_profile = "default"
pppoe_default_rate = "10M/10M"
pppoe_aggregate_factor = 0.50
dhcp_default_per_client_mbps = 15
dhcp_download_factor = 0.5
dhcp_upload_factor = 0.5
hotspot_default_per_client_mbps = 10
hotspot_download_factor = 1.0
hotspot_upload_factor = 1.0

[backstop_caps.pppoe]
enabled = false
download_mbps = 600
upload_mbps = 600
multiplier = 1.0

[backstop_caps.dhcp]
enabled = false
download_mbps = 250
upload_mbps = 250
multiplier = 1.0

[backstop_caps.hotspot]
enabled = false
download_mbps = 100
upload_mbps = 100
multiplier = 1.0

[telegram]
enabled = false
bot_token_file = "/etc/lqosync3/secrets/telegram.token"
chat_id = ""
api_host = "api.telegram.org"   # Telegram Bot API server (HTTPS)
api_port = 443
timeout = 10                    # seconds, for each send
max_message_chars = 3900        # the tool splits a longer message
notify_on_changes = true
notify_on_error = true
notify_on_preflight_warning = true   # no effect; kept so that old config files load
include_added = true
include_updated = true
include_removed = true
include_telemetry = true
max_list_items = 15

[tui]                           # used by lqosync3 tui only; the service checks them at start and at reload
refresh_ms = 1000               # milliseconds between two reads of the status, the files, and the process
journal_lines = 2000            # lines that the Journal tab keeps
graph_samples = 120             # samples that the Dashboard chart keeps, one at each refresh_ms; restart the TUI after apply
max_file_mb = 50                # a larger ShapedDevices.csv or network.json is not loaded
osc52 = true                    # y copies with OSC 52; false: select with the terminal (s)
apply_verify_timeout = 120      # seconds to wait for a result in status.json, plus libreqos.v2_timeout (a running cycle)
preview_max_age = 300           # seconds; an older snapshot.json gives a warning in the settings preview
service_unit = "lqosync3.service"
lqosd_units = ["lqosd.service", "libreqos-lqosd.service"]   # the first unit that exists gives the lqosd state

[exclude]                       # subscribers that the tool does not shape, for all routers
dhcp_servers = []               # DHCP server names; "*" is a wildcard, case is ignored. Example: ["Mgt*"]
ppp_profiles = []               # PPP profile names; "*" is a wildcard. Example: ["default-encryption"]
ips = []                        # IPv4 addresses or CIDR blocks. Example: ["100.64.9.0/24", "10.0.0.1"]

[[routers]]
name = "Router-1"
address = "192.0.2.1"
port = 8729                     # 8729 = API over TLS, 8728 = plain API
tls = true
username = "lqosync-read"
password_file = "/etc/lqosync3/secrets/Router-1.password"

[routers.pppoe]
enabled = true
per_plan_node = true

[routers.hotspot]
enabled = false
include_mac = true
download_limit_mbps = 10
upload_limit_mbps = 10
download_factor = 1.0
upload_factor = 1.0

[routers.dhcp]
enabled = true
require_bound = false           # true = use only leases with status "bound"
discover = true                 # read all DHCP servers from the router, as for PPP

[routers.exclude]               # more exclusions for this router only (joined with [exclude])
dhcp_servers = []
ppp_profiles = []
ips = []

[[routers.dhcp.servers]]        # optional: settings for one server; other servers use the defaults
name = "LAN"
mode = "per_site"               # per_site | per_plan
speed_sources = ["server_comment", "settings"]
default_plan_down_mbps = 50
default_plan_up_mbps = 50
download_factor = 1.0
upload_factor = 1.0
```

## Access profiles

An access profile is one more router account for Topology Studio source reads.
The router credential (`username` and `password_file`) is the implicit profile `default`.

```toml
[[routers.access_profiles]]
id = "reader"                   # 1 to 32 of a-z, 0-9, or -; not "default"
label = "Read-only account"
username = "lqosync-ro"
password_file = "/etc/lqosync3/secrets/Router-1.reader.password"
supported_writes = []           # optional: ["wan_address_lists"]
```

- A router has at most 7 extra profiles (8 with `default`).
- `supported_writes` describes the account only. It enables no write. The WAN address-list writer uses `writer_username` and `writer_password_file`.
- Set access profiles in each `[[routers]]` entry. `[router_defaults]` cannot have them.
- `lqosync3 check` reads each profile password file, as it does for the router credential.
- The web router edit saves a profile secret in `secrets/<router>.<id>.password`. A new secret needs the operator password again.

## DHCP servers

The tool reads all DHCP servers from `/ip/dhcp-server` on each router, as it reads all PPP secrets. A server needs no entry in the TOML file.

- A server that is disabled on the router is skipped.
- A server without a `[[routers.dhcp.servers]]` entry uses the defaults: `routers.dhcp.server_mode` (default `per_site`), the speed sources of `per_site`, `dhcp_default_per_client_mbps`, and the DHCP factors of `[bandwidth_defaults]`.
- Add a `[[routers.dhcp.servers]]` entry only to change one server, for example its rate or `mode = "per_plan"`.
- Set `discover = false` to use only the listed servers.

### Speed of one DHCP client

Most clients of a server get the speed of the server comment. To give one client its own speed, add an override to its router. The tool finds the client by its MAC address. The router does not change.

```text
[[routers.dhcp.clients]]
mac = "AA:BB:CC:DD:EE:FF"       # any case, with : or -
download_mbps = 50              # the max rate; the min rate comes from min_rate_percentage
upload_mbps = 20
name = "Juan"                   # optional: a note for the operator
```

- The override replaces only the rate. A lease that the tool skips (an excluded IP, a lease that is not bound, a disabled or excluded server) stays skipped.
- In `per_site`, the client stays in the node of its server, and the node rate does not change. In `per_plan`, the client goes to the plan node of its new rate.
- The override is for the router, not for one server. Two overrides with the same MAC on one router are an error. `router_defaults.dhcp.clients` is not allowed.
- In the TUI, push `Enter` on a lease to set its speed (Settings tab, the server group of the router).

### Leases with no server

A static lease can have `server = all` or no server. The tool does not shape such a lease, and the report has one warning line for each router. Set `routers.dhcp.shape_unassigned = true` to shape them in a group named `unassigned`: the rate is the lease comment, else `dhcp_default_per_client_mbps`.

## Exclusions

`[exclude]` applies to all routers. `[routers.exclude]` adds more rules for one router. The tool uses both lists.

| Key | Matches | Effect |
|-----|---------|--------|
| `dhcp_servers` | DHCP server names. `*` is a wildcard. Case is ignored. | The tool does not read the leases of the server. |
| `ppp_profiles` | PPP profile names of the secret. `*` is a wildcard. Case is ignored. | The tool skips the PPP users of the profile. |
| `ips` | IPv4 addresses or CIDR blocks. | The tool skips each PPP, Hotspot, or DHCP subscriber with an address in the list. |

An excluded subscriber is not in the files. If it was in the files before, the tool removes it as a subscriber that is not present. The removal guard applies.

## Removal guard

A bad router reply can make many subscribers disappear in one cycle. The guard stops this.

1. If one cycle removes more than `max_removed_count` rows, or more than `max_removed_percent` of the circuits, the tool holds the removal. It writes all other changes and sends an alert.
2. If the next cycle removes the same rows, the tool applies the removal.
3. "Sync now" in the TUI or `lqosync3 once --force` applies the removal at once.

## Router state

The tool keeps a state for each router. The state controls what happens to the subscribers of that router.

| State | Cause | Subscribers of the router |
|-------|-------|---------------------------|
| `online` | All reads in the cycle passed. | The tool uses the new data. |
| `failed` | The tool connected, but a read failed after `read_retries` more attempts. A login error is also `failed`. | The tool keeps the last good rows. The next cycle tries again. |
| `unreachable` | The tool cannot connect. The time is less than `offline_after`. | The tool keeps the last good rows. |
| `offline` | The tool cannot connect for `offline_after` seconds or more. | `offline_action = "remove"`: the tool removes the rows. `"keep"`: the tool keeps them. |

A timeout of an API call is a read failure. The tool closes the session, opens a new session, and tries the read again.
Set `offline_after = 0` to remove the subscribers at the first failed connection.

> [!caution]
> "Offline" means that the shaper cannot connect to the router API. If only the management path is down, the router can still send subscriber traffic.
> In that case, `offline_action = "remove"` removes the shaping of these subscribers. Make `offline_after` longer than a usual network problem.

## Subscriber presence

The tool removes a subscriber row when the subscriber is not present for `subscriber_grace` seconds. With `subscriber_grace = 0`, the tool removes the row in the first cycle without the subscriber, as `updatecsv.py` does.

| Source | Present when | Not present when |
|--------|--------------|------------------|
| PPPoE | The name is in `/ppp/active` and in `/ppp/secret`. The secret is not disabled. | The session closed, or the secret is deleted or disabled. |
| Hotspot | The user is in `/ip/hotspot/active`. | The session closed. |
| DHCP | The lease has a MAC and an address. With `require_bound = true`, the lease status must also be `bound`. | The lease is deleted, or (with `require_bound = true`) the status is not `bound`. |

The tool does these checks only for a router in the `online` state.

## Speed rules

The tool finds a speed for each subscriber. It tries the sources in the list order. The first source that gives a speed wins.

### PPPoE: `speed.pppoe_sources`

| Source | Reads |
|--------|-------|
| `secret_comment` | The comment of the PPP secret |
| `active_comment` | The comment of the PPP active session |
| `profile_comment` | The comment of the PPP profile |
| `profile_rate_limit` | The first rate pair in the profile `rate-limit` |
| `profile_name` | The profile name, with `speed.profile_name_regex` |
| `default` | `bandwidth_defaults.pppoe_default_rate` |

### DHCP: `routers.dhcp.servers[].speed_sources`

| Source | Reads |
|--------|-------|
| `server_comment` | The comment of the DHCP server in `/ip/dhcp-server` |
| `lease_comment` | The comment of the lease. The text before `|` is the client name. |
| `settings` | `default_plan_down_mbps` and `default_plan_up_mbps` of the server |

The default list depends on `mode`. It comes from `[speed]`:

- `per_site`: `speed.dhcp_per_site_sources` (default `["server_comment", "settings"]`).
- `per_plan`: `speed.dhcp_per_plan_sources` (default `["lease_comment"]`).

With `per_site`, the loader rejects `lease_comment`. The site node rate is the lease count multiplied by one server rate, so all leases of the server must have the same rate.

If no source gives a speed, the tool skips the lease and writes a log line.

### Hotspot

The tool uses `routers.hotspot.download_limit_mbps` and `upload_limit_mbps` for each user.

### Comment format

A comment gives a speed in one of these forms. The first form found wins.

1. `Name|25M/5M`: download 25 Mbps, upload 5 Mbps.
2. `25M/5M`: download 25 Mbps, upload 5 Mbps.
3. `25M`: 25 Mbps for download and upload.

Forms 1 and 2 accept the units `k`, `M`, and `G`. Form 3 accepts only `M`, because a name like `Wifi 5G` is not a speed. The unit must end the word: `5Main` is not a speed. Comments always use the download/upload order.

A speed with a zero value, for example `10M/0M`, is not used. The tool writes a warning line in the cycle report, and the next speed source applies.

### Rate direction and units

| Key | Value | Meaning |
|-----|-------|---------|
| `rate_limit_order` | `routeros_rx_tx` (default) | RouterOS order. The first rate is the router receive rate, which is the client upload rate. This is what the router enforces. |
| | `download_upload` | The first rate in `A/B` is the download rate (`updatecsv.py` behavior). |
| `unitless_unit` | `bps` (default) | `10` is 10 bit/s (RouterOS behavior). |
| | `mbps` | `10` is 10 Mbps (`updatecsv.py` behavior). |

## LibreQoS target

`libreqos.target = "auto"` selects the target at the start of each cycle (ADR-0002). Run `lqosync3 detect` to see the result.

| Installed LibreQoS | `[topology] source` in `libreqos.v3_config` | Target | Files |
|--------------------|------------------|--------|-------|
| 2.x | — | `v2_pair` | `ShapedDevices.csv` (14 columns), `network.json`, then `LibreQoS.py --updateonly` (before the first full run of LibreQoS: `LibreQoS.py` with `v2_first_args`) |
| 3.x | `shaped_devices` | `v3_pair` | `ShapedDevices.csv` (15 columns), `network.json`. No reload command. |
| 3.x | `libreqos_network` | `v3_network` | `libreqos.v3_network_file` only. No reload command. Use `compile_mode = "full"`. |
| 3.x | other or none | error | A built-in integration owns the topology. |

- The tool reads the version from `libreqos.dpkg_status`.
- A fixed target (`v2_pair`, `v3_pair`, `v3_network`) is not changed by the detector.
- A new LibreQoS can have no `ShapedDevices.csv` and no `network.json`. In `apply` mode, the tool writes both files.
- `LibreQoS.py --updateonly` needs the file `<libreqos.state_directory>/shaping/ShapedDevices.lastLoaded.csv`. A full run of LibreQoS writes it. If the file does not exist, the reload uses `libreqos.v2_first_args` (default `[]`: a full run). The tool tries a failed reload again at each cycle. When the file exists, the reload uses `v2_args`.
- A full run makes all queues again, so the traffic can stop for a short time. Make sure that `libreqos.state_directory` is correct. With a wrong path, each reload is a full run. `lqosync3 check` gives a warning if the directory does not exist.
- `v3_network`: a circuit without a parent node, without an IP address, or with an ID that v3 does not accept is not written. The cycle report has an alert for each one.
- `v3_network`: a node type must be `site`, `node`, or `ap`. `flat_promotion` makes `client` nodes, so it needs `nodes.client.type = "node"`.

## Telegram

Set `telegram.enabled = true` to send messages. Refer to the [Telegram design](superpowers/specs/2026-10-31-lqosync3-telegram-design.md).

- The token is in `telegram.bot_token_file` (mode `0600`, owner `root`). If the variable named in `bot_token_env` is set and not empty, the tool uses it.
- `chat_id` or `chat_id_env` must be set when `enabled = true`.
- The tool sends one message for each cycle with an event: files changed, a new cycle error or config error, an error cleared, a router state change, or a removal guard hold.
- The tool does not send the same error again in each cycle. After a restart, the first cycle can send a router alert again.
- In `shadow` mode, each title starts with `[shadow]`.
- A send failure gives the log line `warning: telegram: ...`. It does not change the cycle result or the files.
- `notify_on_preflight_warning` has no effect. In `updatecsv.py`, it put the list of preflight checks in each Telegram message. lqosync3 does not send that list: a preflight error stops the start, and `lqosync3 check` shows the warnings. The key stays, so that a config file with it still loads.

## Terminal view

The `[tui]` keys are for `lqosync3 tui` only. The service does not use them, but it checks them as all other keys. A bad `[tui]` key stops the start of the service, and a reload with a bad key keeps the old config. Run `lqosync3 check` after a change. Refer to OPERATIONS.md, "Terminal view".

- `refresh_ms` (100 to 60000): the time between two reads of `status.json`, the files, `systemctl`, and `/proc`.
- `journal_lines` (1 to 100000): the lines that the Journal tab keeps.
- `graph_samples` (10 to 3600): the samples that the Dashboard chart keeps. The TUI adds one sample at each `refresh_ms`. The time axis shows `graph_samples` × `refresh_ms`.
- `max_file_mb` (1 to 4096): a larger `ShapedDevices.csv`, `network.json`, or `libreqos_network.json` is not loaded. The screen keeps the last data and shows an error.
- `osc52`: `y` copies with OSC 52. With `false`, select with the terminal (`s`).
- `apply_verify_timeout` (5 to 3600 seconds): the time to wait for the result of sync now, reload, and a settings apply in `status.json`. The TUI adds `libreqos.v2_timeout`, because the service handles a signal only after the running cycle.
- `preview_max_age` (10 to 86400 seconds): a `snapshot.json` that is older gives a warning in the settings preview.
- `service_unit`: the systemd unit of the service. The TUI reads its state and MainPID, and sends the signals to that PID.
- `lqosd_units`: the TUI shows the state of the first unit in this list that exists.

## Runtime modes

| `runtime.mode` | Router reads | LibreQoS files | Reload |
|----------------|--------------|----------------|--------|
| `shadow` | Yes | No. The tool writes candidate files to `state_dir/candidate/`. | No |
| `apply` | Yes | Yes | Yes |

Use `shadow` to compare the output with the Python service before the cutover.

## Node types

Each `[nodes]` entry has `v2_type` and `v3_type`. Add `type = "..."` to use one type for both targets. The defaults are:

| Node | `v2_pair` | `v3_pair`, `v3_network` |
|------|-----------|--------------------------|
| `ppp`, `ppp_plan`, `dhcp_plan` | `plan` | `site` |
| `hotspot`, `dhcp_site` | `site` | `site` |
| `client` | `client` | `client` |

LibreQoS v3 with `compile_mode = "ap_site"` can keep only `site` and `ap` nodes. Refer to [ADR-0006](../brain/20-decisions/ADR-0006-v3-guards-and-node-types.md).
`type` in a `[nodes]` entry applies to all targets.
A node type must not be empty. This rule also applies to `network.root_type` and `nodes.client.type`.

## Node location

The LibreQoS v3 Site Map shows each `site` and `ap` node at its `latitude` and `longitude`. A node without a location goes to the "Unmapped" list.
Set the location of the nodes that the tool makes for one router in its `[[routers]]` entry:

```toml
[[routers]]
name = "R1"
latitude = 14.5995      # -90 to 90
longitude = 120.9842    # -180 to 180
```

- Set both keys or neither key. Without them, the nodes have no location.
- Each node that the tool makes for this router gets the location: its group nodes and its router root node. All these nodes show at one point.
- The tool writes the location in `network.json` (`v2_pair`, `v3_pair`) and in `libreqos_network.json` (`v3_network`).
- With `network.preserve_network_config = true`, an operator node in `network.json` keeps its own keys. The tool does not change it.
- LibreQoS has no location for a circuit. The Site Map does not show subscribers.

## LibreQoS v3 checks

- `network.mode = "no_parent"` with a v3 target: `check` fails and the cycle stops. Use `root_promotion`. v3 does not accept an empty Parent Node ID.
- `[topology] compile_mode` other than `full` in `/etc/libreqos/lqos.conf`: `check` and each cycle give a warning. With `flat`, v3 ignores the node tree.

## Name templates

`[nodes]` and `[circuits]` use these fields: `{router}`, `{profile}`, `{server}`, `{plan}`, `{user}`, and `{key}`. A `[circuits]` template can use `{router}`, for example `"{user}@{router}"`.
The tool records each node that it makes in `state_dir`. It deletes only these nodes. It does not delete a node that an operator added.

> [!caution]
> Do not change a `[circuits]` template on a live system. A new template gives new Circuit Names. Then the tool removes the old rows and adds new rows with new IDs.

## Map from `config.json`

The section names stay the same. These keys change.

| `config.json` key | TOML key | Change |
|-------------------|----------|--------|
| `runtime.scan_interval_active` | `runtime.scan_interval_active` | Same |
| `runtime.log_file` | (removed) | The tool writes to the systemd journal. |
| `libreqos.enabled` | `runtime.mode` | `false` is the same as `shadow`. |
| `libreqos.command` | `libreqos.v2_command` | Arguments go in `libreqos.v2_args`. |
| `libreqos.timeout_seconds` | `libreqos.v2_timeout` | Same value |
| `libreqos.sudo` | (removed) | The service operates as `root`. |
| `libreqos.shaped_devices_csv`, `libreqos.network_json` | `libreqos.directory` | The file names are fixed by LibreQoS. |
| `telegram.bot_token` | `telegram.bot_token_file` | Put the token in a file. |
| `telegram.bot_token_env`, `telegram.chat_id_env` | Same | Optional. The environment variable has priority if it is set and not empty. |
| `telegram.include_computation` | (removed) | lqosync3 has no computation report. |
| `telegram.parse_mode` | (removed) | Always `HTML`. |
| `telegram.notify_on_start`, `telegram.notify_on_no_changes` | (removed) | `updatecsv.py` does not use them. |
| `routers[].password` | `routers[].password_file` | Put the password in a file. |
| `routers[].dhcp.servers[].download_limit_mbps` | `default_plan_down_mbps` | Same meaning. Copy the value by hand. |
| `routers[].dhcp.dhcp_server` (old list) | `[[routers.dhcp.servers]]` | Write one entry for each server by hand. |
| Root `preserve_network_config`, `flat_network`, `no_parent` | `[network]` | Set `network.mode` by hand. |
| (none) | `libreqos.target`, `routers[].tls`, `[router_access]`, `[speed]`, `[nodes]`, `[circuits]` | New |
| (none) | `runtime.static_comment`, `runtime.subscriber_grace`, `routers[].dhcp.require_bound` | New |

The tool has no import of `config.json`. Use this table, the TUI, or `lqosync3 defaults` to write the TOML file.

### TUI theme

`tui.theme` accepts `dark` (default), `light`, or `mono`.
Apply a change through the normal Settings flow, then restart the TUI.
The theme does not change sync output.

## Optional node minimums

LibreQoS v3 beta19 retains node minimums through its pair importer.
Set these optional keys to request a minimum for generated roots and groups:

```toml
[network]
root_download_min_mbps = 20
root_upload_min_mbps = 10

[nodes.ppp]
download_min_mbps = 8
upload_min_mbps = 4
```

Each group template accepts `download_min_mbps` and `upload_min_mbps`:
`nodes.ppp`, `nodes.ppp_plan`, `nodes.hotspot`, `nodes.dhcp_site`, and `nodes.dhcp_plan`.
A template applies to each group that uses it. Root keys apply to generated roots.
The keys are also available in the Settings editor. Reset an optional key to remove it.

Use whole Mbps values of at least 1. The pair writer emits integer JSON values.
An absent key adds no minimum field and keeps the previous output.
No minimums apply to generated client nodes in `flat_promotion`.
The native writer carries explicit minimums, but the native readiness guard still applies.
This feature does not change the topology source.

A minimum above its generated ceiling stops the cycle before a live write.
A group ceiling can decrease when subscribers leave, so choose minimums with this condition in mind.
LibreQoS computes the effective commit from the requested minimum and the sum of circuit minimums.
It also applies the node ceiling and parent commit limits. A request equal to its ceiling can produce a lower commit.
These values do not reserve bandwidth that the parent cannot provide.

Keep `v3_pair` on this host until isolated checks prove that the native compiler preserves node policies.
The installed `3.0.7.202611082352` native probe still reports the 1 Mbps defect.
