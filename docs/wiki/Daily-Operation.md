# Daily operation

## Tasks

| Task | Command |
|---|---|
| Show the health of the service, the routers, the WANs, the files and the dataplane | `sudo lqosync status` |
| Show what the next cycle will change (writes nothing) | `sudo lqosync check` |
| Show the group nodes | `sudo lqosync nodes` |
| Show all devices | `sudo lqosync devices` |
| Find a client by part of its name, IP or MAC | `sudo lqosync devices juan` |
| Show only the DHCP clients | `sudo lqosync devices --type dhcp` |
| Show the clients of one node | `sudo lqosync devices --node DHCP-LAN-FSEHub-Distro` |
| Show the journal (last 100 lines) | `sudo lqosync journal` |
| Follow the journal | `sudo lqosync journal -f` |
| Show only the warnings and errors of today | `sudo lqosync journal --errors --since today` |

All commands are in the [CLI reference](CLI-Reference.md).

## Read `lqosync status`

The sections come in this order:

- **WARNINGS.** This section shows only when there is a warning. Read it first.
- **Service.** The systemd state, the time of the last cycle and the time of the next cycle.
- **Routers.** The state of each router and its client counts. A `core` router shows `not read`, because it has no client source.
- **WANs.** One line for each WAN: state, capacity, target share, actual share and client count.
  - `balance moves:` shows the clients that the last cycle moved to balance the WANs.
  - `writer:` shows `off`, `written N`, `held: N removals (other changes written)` or `error: ...`.
  - Below are the WAN events of the last cycle. If the writer did not write the change, an event ends with `(writer <state>)`.
- **Files.** The node count, the device count and the time of the last change.
- **Exclusions.** The number of clients that each `[exclude]` rule removed.
- **Control plane.** The first line shows the LibreQoS topology source (`LibreQoS source: shaped_devices`). Read [LibreQoS network source](LibreQoS-Network-Source.md). `ok` means that LibreQoS imported the files that `lqosync` wrote.
- **Dataplane.** `cycle check` is the result of the dataplane check. `runtime` shows if LibreQoS is ready and its generation. `bridge` shows the generation that the bridge applied, its circuit count and its capacity. The `DPDK` line shows the engine, the queue mode and the hugepages. One line shows each NIC and its driver.
- **Last error.** The error of the last cycle, if there is one.

A check shows one of these values:

| Value | Meaning |
|---|---|
| `ok` | The check passed for the last write |
| `not needed` | No import waits for a check |
| `waiting since ...` | The import or the apply is not complete yet |
| `failed: ...` | The check cannot pass. Read [Troubleshooting](Troubleshooting.md). |

Example of a healthy status:

```
WANs
WAN   State  Capacity  Target %  Actual %  Clients
WAN1  up     320       50.0      42.8      13
WAN2  up     320       50.0      57.2      16
balance moves: 0
writer: written 1

Control plane
  LibreQoS source: shaped_devices
  not needed

Dataplane
  cycle check: not needed
  runtime: ready yes, shaping generation 263687472cee
  bridge: generation 263687472cee, 36 circuits, capacity 64
```

NOTE: The bridge can show more circuits than `ShapedDevices.csv` has devices. The extra circuits are dynamic circuits of LibreQoS for unknown IP addresses.

NOTE: `ShapedDevices.csv` can have more devices than the WAN lists have clients. An offline client keeps its row for `grace_seconds`, but it loses its `via-` entry at once.

## Read the journal

The service writes one line for each event. With `log_every_cycle = true` (the default), it also writes one `cycle:` line for each cycle. Then you can see that the service runs.

| Line | Meaning | Level |
|---|---|---|
| `start: 2 routers, 2 WANs, writer on, telegram on, every cycle logged` | The service started | info |
| `cycle: FSEHub-Distro online (PPP 23, DHCP 6, HS 0), FSE-CORE not read, 29 devices, 4 nodes, no change, next in 120 s` | One cycle | info |
| `router Tower2: timeout: ...` | A router did not answer | warning |
| `events of FSEHub-Distro: on` | The router sends its events. A new address starts a cycle after 2 s. | info |
| `warning: events of FSEHub-Distro stopped (...); the timer still reads the router` | The event session ended. `lqosync` connects again without help. | warning |
| `warning: events of FSEHub-Distro /ip/hotspot/active refused: ...` | The router refused the events of one table. The timer still reads this table. | warning |
| `changes: added 1 (DHCP-phone2), updated 0, removed 0` | Circuits that changed. The first 5 names show. | info |
| `client added: DHCP-phone2, 10.0.0.2, AA:BB:CC:DD:EE:01, WAN1` | One line for each added or removed circuit: name, IPv4, MAC and WAN. `-` shows a value that is not known. The WAN comes from the `via-` lists of the core router. | info |
| `client: 3 more not shown` | A cycle shows the first 50 `client` lines only. | info |
| `write: network.json, ShapedDevices.csv and libreqos_network.json, import requested` | The files changed and LibreQoS got the import request | info |
| `proof: control plane ok, dataplane waiting` | The result of the two checks | info, error if `failed` |
| `wan: add 10.17.0.20 via-WAN2 (C1)` | A `via-` entry that `lqosync` wrote | info |
| `wan writer: written 1` | The result of the list write | info, warning if `held`, error if `error` |
| `wan event: WAN1 down: 13 clients moved to WAN2` | A failover or a failback | warning |
| `warning: 2 clients use the default speed` | A warning. It shows again only after it went away for one cycle. | warning |
| `lqosync: cycle error: ...` | The cycle stopped with an error | error |

To get fewer lines, set `log_every_cycle = false` in `[runtime]` and run `sudo lqosync restart`. Then the journal gets only the cycles with an event.

NOTE: With the writer off, the planned `via-` changes do not show in the journal, because they repeat each cycle. Use `sudo lqosync check` to see them.

## Read `lqosync check`

The output has these parts:

- **Router table.** The same as in `status`.
- **`changed: yes` or `changed: no`.** `yes` means that the next cycle writes new files.
- **`LibreQoS source:`** The LibreQoS topology source in `/etc/libreqos/lqos.conf`.
- **Nodes.** Each group node with its ID, rates and client count.
- **Added, Updated, Removed.** The circuits that change. An `Updated` line names the changed columns. A rate column shows the old and the new value, for example `Download Max Mbps 15 -> 25`.
- **WAN list changes (N).** The `via-` entries that the next cycle adds, moves, changes or removes, then the `balance moves:` and `writer:` lines.
