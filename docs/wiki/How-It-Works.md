# How it works

## The cycle

`lqosync run` (the systemd service) repeats one cycle. Each cycle does these steps:

1. Read the LibreQoS topology source from `lqos.conf`. Read the PPPoE, DHCP and Hotspot clients from each router that has a source on.
2. Calculate the speed of each client and the rate of each group node.
3. Build `network.json`, `ShapedDevices.csv` and `libreqos_network.json`. Keep the circuit ID of each client in `ids.json`.
4. Phase 2: read the core router and write the `via-` address lists. The read asks the router only for the `via-` lists and the range lists of `[[wan]]`.
5. If the files changed: make a backup, write the files, and ask the LibreQoS scheduler to import them.
6. Check that LibreQoS imported the files (control plane) and that the DPDK bridge applied them (dataplane).
7. Write `status.json`. Send the Telegram messages.

```
MikroTik routers --read--> lqosync --write--> network.json + ShapedDevices.csv + libreqos_network.json
       ^                      |                      |
       |                      |                      +--import--> LibreQoS --> lqosd --> DPDK bridge
       |                      |                                                    |
   FSE-CORE <--via- lists-----+<-------------------check (control plane, dataplane)-+
```

lqosync writes the two formats in each write cycle. LibreQoS reads only the format of its topology source: `shaped_devices` reads `network.json` and `ShapedDevices.csv`, `libreqos_network` reads `libreqos_network.json`. With the source `libreqos_network`, LibreQoS moves `network.json` and `ShapedDevices.csv` out of its folder. Thus lqosync then writes these two files to `/var/lib/lqosync/classic`. Read [LibreQoS network source](LibreQoS-Network-Source.md). A client without an IPv4 address is not in `libreqos_network.json`, because LibreQoS rejects all of the file for one device without an address. The cycle gives a warning for that client.

A cycle with a change starts the next cycle after `scan_interval_active` (20 s). A cycle without a change starts the next cycle after `scan_interval_idle` (120 s).

### Router events

`lqosync` also keeps one `listen` session to each router that it reads. The router sends a message when a client connects or gets a new address. Then the next cycle starts after 2 s, and it does not wait for the idle interval.

- An event is only a signal. The cycle always reads the full tables, so a lost or a repeated event cannot put wrong data in the files.
- Two cycles are never nearer than `scan_interval_active`. Thus many events at the same time (for example after a router restart) use few cycles.
- A disconnect does not start a cycle. The grace time handles it.
- A changed speed, comment or profile does not start a cycle. The timer finds it.
- `lqosync` examines each session every 30 s and connects again after a failure. During the failure, the timer still reads the router.

## Groups and nodes

Each group is one top-level node in `network.json`:

| Source | Node name | Example |
|---|---|---|
| PPPoE | `<PPP profile>-<router>` | `Tier-15M-WAN1-FSEHub-Distro` |
| DHCP | `DHCP-<DHCP server>-<router>` | `DHCP-LAN-FSEHub-Distro` |
| Hotspot | `HS-<router>` | `HS-FSEHub-Distro` |

The rate of a node is the sum of the maximum speeds of its clients, times the factor of its source. The cap is the upper limit. Each node gets the `latitude` and `longitude` of its router, if the router has them.

## The two checks

- **Control plane:** `topology/topology_import.json` of LibreQoS has the same nodes, circuits, addresses and rates as the files.
- **Dataplane:** LibreQoS is ready. The generation of the bridge is the same as the `shaping_generation` of LibreQoS. The bridge has every circuit that `lqosync` wrote.

NOTE: The bridge can have more circuits than `ShapedDevices.csv`. The `dynamic_circuits` feature of LibreQoS adds circuits for unknown IP addresses. This is correct.

## Phase 2: WAN lists

- Each online client has one `/32` entry in `via-WAN1` or `via-WAN2` on `FSE-CORE`. The comment is `lqosync: <circuit ID>`.
- Two mangle rules send the traffic of each list to its routing table. The range lists (`WAN1-CUSTOMERS`, `WAN2-CUSTOMERS`) stay below them as a safety net.
- The **home WAN** belongs to the client (PPP user or DHCP MAC), not to its address. At the first run, the home WAN comes from the range lists. Thus no client moves at the start.
- **Balance:** the target is 50/50 by plan speed. When a WAN is more than 10 points away from its target, up to 5 clients move in one cycle, the smallest plan first.
- **Failover:** a WAN is down when its PPPoE interface is not running, or when all its netwatch probes are `down`. Its clients move in the same cycle. They move back after 120 s of continuous up.
- **Unknown:** if the probes show `unknown` (for example after a router reboot), the stored state does not change.
- The `distance=2` fallback routes of the core router stay. They move the traffic in seconds when a PPPoE goes down, also when `lqosync` is stopped.

CAUTION: Each client that changes WAN loses its open connections.

## Files

| File | Use |
|---|---|
| `/usr/local/bin/lqosync` | The program |
| `/opt/lqosync/settings.toml` | All settings. Owner `root`, mode `0600`. |
| `/opt/lqosync/FSE-CORE-ca.pem` | The CA certificate of the core router |
| `/etc/systemd/system/lqosync.service` | The systemd unit |
| `/var/lib/lqosync/ids.json` | The circuit IDs and device IDs of each client |
| `/var/lib/lqosync/wan.json` | The home WAN of each client and the state of each WAN |
| `/var/lib/lqosync/pending.json` | The import that waits for its checks |
| `/var/lib/lqosync/status.json` | The result of the last cycle |
| `/var/lib/lqosync/backups/` | Copies of the two LibreQoS files before each change |
