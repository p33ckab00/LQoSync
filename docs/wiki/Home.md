# lqosync wiki

`lqosync` is a service and a CLI on the LibreQoS shaper. It reads the clients from the MikroTik routers and keeps LibreQoS and the core router up to date.

- **Phase 1 (shaping):** it writes `network.json`, `ShapedDevices.csv` and `libreqos_network.json`, asks LibreQoS to import them, and checks that the DPDK bridge applied them. LibreQoS reads the files of its topology source.
- **Phase 2 (WAN lists):** it writes one `via-` address-list entry for each online client on the core router. The entry sets the WAN of the client. It balances the clients over the WANs and moves them when a WAN fails.

All commands need root: put `sudo` before each `lqosync` command.

## Pages

| Page | Read it when you want to |
|---|---|
| [How it works](How-It-Works.md) | Understand the cycle, the checks and the files |
| [Install and upgrade](Install-and-Upgrade.md) | Install `lqosync` or install a new version |
| [Settings reference](Settings-Reference.md) | Change a value in `settings.toml` |
| [Cutover from lqosync3](Cutover-from-lqosync3.md) | Replace the old `lqosync3` service |
| [Daily operation](Daily-Operation.md) | Read `status` and `check`, find a client |
| [Common changes](Common-Changes.md) | Change a speed, a node rate, an exclusion, a router |
| [WAN lists (Phase 2)](WAN-Lists-Phase-2.md) | Configure, check or roll back the core router writer |
| [LibreQoS network source](LibreQoS-Network-Source.md) | Understand `libreqos_network.json` or change the LibreQoS topology source |
| [Security](Security.md) | Set the users, the passwords and the file modes correctly |
| [Backup and recovery](Backup-and-Recovery.md) | Restore the LibreQoS files or the state files |
| [CLI reference](CLI-Reference.md) | Find a command, its options and its exit codes |
| [Troubleshooting](Troubleshooting.md) | Find a message or a symptom, its cause and its fix |

## Current setup (FSE)

| Item | Value |
|---|---|
| LibreQoS host | `192.168.88.254`, LibreQoS v3 with the DPDK bridge |
| Distribution router | `FSEHub-Distro` (`10.200.1.2:8728`), PPPoE and DHCP |
| Core router | `FSE-CORE` (`10.200.1.1:8729`, API-SSL), WAN1 = `pppoe-out1`, WAN2 = `pppoe-out2`, 320M each |
| Core write user | `lqosync-writer` in group `lqosync-write` (`read,write,api`), address `192.168.88.254/32` |
| Source code | `/opt/lqosync` (GitHub `p33ckab00/LQoSync`, branch `master`) |

## Design documents

- Specification: [docs/superpowers/specs/2026-12-05-lqosync-design.md](../superpowers/specs/2026-12-05-lqosync-design.md)
- Plans: [Phase 1](../superpowers/plans/2026-12-05-lqosync-phase1.md), [Phase 2](../superpowers/plans/2026-12-05-lqosync-phase2.md)
