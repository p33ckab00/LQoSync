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
| Show the log | `journalctl -u lqosync -n 100 --no-pager` |
| Follow the log | `journalctl -u lqosync -f` |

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
- **Control plane.** `ok` means that LibreQoS imported the files that `lqosync` wrote.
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
  not needed

Dataplane
  cycle check: not needed
  runtime: ready yes, shaping generation 263687472cee
  bridge: generation 263687472cee, 36 circuits, capacity 64
```

NOTE: The bridge can show more circuits than `ShapedDevices.csv` has devices. The extra circuits are dynamic circuits of LibreQoS for unknown IP addresses.

NOTE: `ShapedDevices.csv` can have more devices than the WAN lists have clients. An offline client keeps its row for `grace_seconds`, but it loses its `via-` entry at once.

## Read `lqosync check`

The output has these parts:

- **Router table.** The same as in `status`.
- **`changed: yes` or `changed: no`.** `yes` means that the next cycle writes new files.
- **Nodes.** Each group node with its ID, rates and client count.
- **Added, Updated, Removed.** The circuits that change. An `Updated` line names the changed columns. A rate column shows the old and the new value, for example `Download Max Mbps 15 -> 25`.
- **WAN list changes (N).** The `via-` entries that the next cycle adds, moves, changes or removes, then the `balance moves:` and `writer:` lines.
