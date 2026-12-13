# Settings reference

All settings are in `/opt/lqosync/settings.toml`. The file must have owner `root` and mode `0600`, because it has passwords.

- `lqosync` stops if the file has an unknown key. Compare your file with `settings.example.toml`.
- The service reads the file only when it starts. After a change, run `sudo lqosync validate`, `sudo lqosync check` and `sudo lqosync restart`.

## `[runtime]`

| Key | Default | Meaning |
|---|---|---|
| `scan_interval_active` | `20` | Seconds to the next cycle after a cycle with a change. Also the shortest time between two cycles when the router sends events. |
| `scan_interval_idle` | `120` | Seconds to the next cycle after a cycle without a change. A router event starts the cycle earlier. |
| `grace_seconds` | `600` | An offline client keeps its row and its circuit ID for this time |
| `keep_backups` | `20` | Number of backup folders to keep |
| `log_every_cycle` | `true` | `true`: the journal gets a `cycle:` line for each cycle. `false`: the journal gets only the cycles with an event. |

## `[libreqos]`

| Key | Default |
|---|---|
| `directory` | `/opt/libreqos/src` |
| `state_directory` | `/opt/libreqos/state` |
| `analytics_socket` | `/dev/shm/libreqos-analytics.sock` |
| `bridge_env` | `/etc/libreqos/bridge.env` |
| `lqos_conf` | `/etc/libreqos/lqos.conf` |

lqosync reads `[topology] source` from `lqos_conf` in each cycle. It shows the source in `lqosync status` and `lqosync check`. It never changes this file. If the source is not `shaped_devices` or `libreqos_network`, or if lqosync cannot read the file, each cycle gives a warning. The cycle continues.

## `[speed]`

Each client gets its speed from the first source in its list that has a speed. The last entry must be `default`.

| Key | Sources (in order) |
|---|---|
| `pppoe_sources` | `secret_comment`, `active_comment`, `profile_comment`, `profile_rate_limit`, `profile_name`, `default` |
| `dhcp_sources` | `lease_comment`, `server_comment`, `default` |
| `hotspot_sources` | `user_comment`, `user_profile_rate_limit`, `default` |

| Key | Example | Meaning |
|---|---|---|
| `pppoe_default`, `dhcp_default`, `hotspot_default` | `"10M/10M"` | The `default` speed (download/upload) |
| `min_pct` | `0.10` | Minimum rate = maximum rate × `min_pct` |
| `rate_limit_order` | `"routeros_rx_tx"` | A RouterOS `rate-limit` is `rx/tx` for the router: `5M/15M` gives 15 Mbps download |
| `profile_name_regex` | `'(\d+(?:\.\d+)?)M'` | Reads the speed from a PPP profile name. It must have one capture group. |

Comment forms: `Juan |15M/5M`, `20M/10M`, `25M`. The units are `k`, `M` and `G`. A `rate-limit` without a unit is in bits per second.

## `[capacity]`

The rate of a node = (sum of the maximum speeds of its clients) × factor. The cap is the upper limit. An empty cap means no cap.

| Key | Example |
|---|---|
| `pppoe_factor`, `dhcp_factor`, `hotspot_factor` | `0.215`, `1.0`, `1.0` |
| `pppoe_cap`, `dhcp_cap`, `hotspot_cap` | `"620M/620M"`, `"250M/250M"`, `""` |

## `[exclude]`

A client that agrees with a rule is not shaped and gets no `via-` entry.

| Key | Example | Match |
|---|---|---|
| `dhcp_servers` | `["Test-VLAN"]` | DHCP server name |
| `ppp_profiles` | `["disabled"]` | PPP profile name |
| `hotspot_profiles` | `[]` | Hotspot user profile |
| `names` | `["printer-*"]` | Circuit or device name, `*` matches any text |
| `ips` | `["10.0.5.0/24", "192.168.88.254"]` | One IPv4 address or one IPv4 subnet |
| `macs` | `["AA:BB:CC:*"]` | MAC address, `*` matches any text |

## `[telegram]`

| Key | Meaning |
|---|---|
| `enabled` | `true` to send messages |
| `bot_token`, `chat_id` | The bot and the chat |
| `notify` | Events to send: `start`, `changes`, `errors`, `apply_failed`, `wan`. `changes` goes only when a circuit is added, updated or removed. A file change without a client change (for example a node rate) sends no message. |

## `[[router]]`

One block for each MikroTik router. Each name must be unique.

| Key | Example | Meaning |
|---|---|---|
| `name` | `"FSEHub-Distro"` | Also part of the node names |
| `role` | `"distribution"` | `distribution`, `access_concentrator` or `core` |
| `address`, `port` | `"10.200.1.2"`, `8728` | `8728` = API, `8729` = API-SSL |
| `tls`, `tls_ca_file` | `true`, `"/opt/lqosync/FSE-CORE-ca.pem"` | TLS for port `8729` |
| `username`, `password` | | The router user. Read [Security](Security.md). |
| `pppoe`, `dhcp`, `hotspot` | `false` | Optional. Overrides the source of the role. |
| `latitude`, `longitude` | `12.236199`, `122.024191` | Optional. Position of the nodes of this router on the LibreQoS site map. Write both or none. |

| Role | PPPoE | DHCP | Hotspot | Writes `via-` lists |
|---|---|---|---|---|
| `distribution` | on | on | on | no |
| `access_concentrator` | on | off | on | no |
| `core` | off | off | off | yes (Phase 2) |

Only one router can have the role `core`.

## `[[wan]]` (Phase 2)

One block for each WAN of the core router. At least two blocks.

| Key | Example | Meaning |
|---|---|---|
| `name` | `"WAN1"` | WAN name in status and Telegram |
| `list` | `"via-WAN1"` | The list that `lqosync` writes. It must start with `via-`. |
| `ranges` | `"WAN1-CUSTOMERS"` | The owner range list. It gives the first home WAN. |
| `interface` | `"pppoe-out1"` | The WAN is down when this interface is not running |
| `netwatch` | `["lqosync wan1 a", "lqosync wan1 b"]` | Comments of the netwatch probes of this WAN |
| `capacity` | `"320M/320M"` | Weight for the balance |

## `[balance]`, `[failover]`, `[writer]` (Phase 2)

| Key | Default | Meaning |
|---|---|---|
| `balance.tolerance_pct` | `10` | Allowed distance from the target share, in percent points |
| `balance.max_moves_per_cycle` | `5` | Maximum balance moves in one cycle |
| `failover.up_after_seconds` | `120` | A WAN must stay up this long before its clients move back |
| `writer.enabled` | `false` | `true` lets `lqosync` write the `via-` lists |
| `writer.max_removed` | `50` | More removals than this in one cycle are held |
| `writer.max_removed_percent` | `20` | More removals than this share of the entries are held |
