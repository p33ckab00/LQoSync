<h1 align="center">lqosync</h1>

<p align="center">
  <strong>MikroTik subscriber sync for LibreQoS v3, with WAN list balance and failover.</strong>
</p>

<p align="center">
  <img alt="Rust 2024" src="https://img.shields.io/badge/Rust-2024_edition-b7410e?logo=rust&logoColor=white">
  <img alt="LibreQoS v3" src="https://img.shields.io/badge/LibreQoS-v3_DPDK-2b6cb0">
  <img alt="RouterOS 7" src="https://img.shields.io/badge/RouterOS-7.x-293239?logo=mikrotik&logoColor=white">
  <img alt="Tests" src="https://img.shields.io/badge/tests-199_passed-2f855a">
  <img alt="Status" src="https://img.shields.io/badge/status-production-2f855a">
</p>

<p align="center">
  <a href="docs/wiki/Home.md">Wiki</a> ·
  <a href="docs/wiki/Install-and-Upgrade.md">Install</a> ·
  <a href="docs/wiki/CLI-Reference.md">CLI</a> ·
  <a href="docs/wiki/Troubleshooting.md">Troubleshooting</a>
</p>

---

## Overview

`lqosync` is one Rust service and one CLI on the LibreQoS shaper. It reads the subscribers from the MikroTik routers. It keeps the LibreQoS shaping files and the WAN routing lists of the core router up to date. It replaces `lqosync3` with a smaller design that has one settings file.

| Phase | What `lqosync` does | State |
|---|---|---|
| **1. Shaping** | Writes `network.json`, `ShapedDevices.csv` and `libreqos_network.json`, requests the LibreQoS import, and proves the control plane and the DPDK dataplane apply | Live |
| **2. WAN lists** | Writes one `via-` address-list entry for each online client on the core router: one WAN for each client, balance by capacity, failover and failback | Live |

## Features

- **Client sources:** PPPoE, DHCP and Hotspot, with speed sources in a set order (comments, profile `rate-limit`, profile name, defaults).
- **Stable IDs:** circuit IDs stay the same over restarts and short outages. The first run takes them from the live `ShapedDevices.csv`.
- **Two LibreQoS sources:** `lqosync` writes the files for the topology sources `shaped_devices` and `libreqos_network` in each write cycle. It reads the active source from `/etc/libreqos/lqos.conf`.
- **Proof of apply:** `lqosync` checks each write in the LibreQoS import file and in the DPDK bridge.
- **WAN control:** each client has a home WAN, and the WANs stay in balance by capacity. Failover uses the PPPoE state and the netwatch probes. Failback waits for a stable period. A removal hold stops mass removals.
- **Safe changes:** atomic file writes, backups, a dry run (`lqosync check`), and a writer switch for the core router.
- **Operations:** a detailed `status` with DPDK facts, an activity journal, and Telegram messages.
- **Security:** root only, a settings file with mode `0600`, and a dedicated router user with the smallest policy set.

## How it works

```
                    read (API)                         write + import request
 MikroTik routers ─────────────► lqosync ─────────────────────────────► LibreQoS ──► lqosd ──► DPDK bridge
   FSEHub-Distro                    │  ▲                                                          │
                                    │  └──────────── check: import file (control plane) ◄─────────┤
                                    │                       bridge generation (dataplane) ◄───────┘
                                    │
                                    └── via-WAN1 / via-WAN2 entries ──► FSE-CORE ──► mangle ──► WAN1 / WAN2
```

Read [How it works](docs/wiki/How-It-Works.md) for the cycle, the checks and the WAN rules.

## Requirements

| Item | Version |
|---|---|
| LibreQoS | v3 with the DPDK bridge |
| MikroTik RouterOS | 7.x with the API service (`8728`) or API-SSL (`8729`) |
| Rust toolchain | Edition 2024 (to build) |
| Host | Linux with systemd, root access |

## Quick start

```bash
cd /opt/lqosync
cargo build --release
sudo deploy/install.sh                  # installs the binary and the unit, does not start the service
sudo nano /opt/lqosync/settings.toml    # routers, users, WANs, Telegram
sudo lqosync validate                   # settings and router logins
sudo lqosync check                      # one dry cycle, writes nothing
sudo lqosync enable                     # start the service
sudo lqosync status
```

Read [Install and upgrade](docs/wiki/Install-and-Upgrade.md) before the first install and before each upgrade.

## Common commands

| Command | Purpose |
|---|---|
| `sudo lqosync status` | Health of the service, routers, WANs, files, control plane and dataplane |
| `sudo lqosync check` | Show what the next cycle changes, write nothing |
| `sudo lqosync devices <text>` | Find a client by name, IP address or MAC |
| `sudo lqosync journal -f` | Follow the activity journal |
| `sudo lqosync restart` | Load a changed `settings.toml` |

All commands and options are in the [CLI reference](docs/wiki/CLI-Reference.md).

## Documentation

The documentation is a wiki in [`docs/wiki`](docs/wiki/Home.md). A copy is on the [GitHub Wiki](https://github.com/p33ckab00/LQoSync/wiki).

| Set up | Operate | Fix |
|---|---|---|
| [Install and upgrade](docs/wiki/Install-and-Upgrade.md) | [Daily operation](docs/wiki/Daily-Operation.md) | [Troubleshooting](docs/wiki/Troubleshooting.md) |
| [Settings reference](docs/wiki/Settings-Reference.md) | [Common changes](docs/wiki/Common-Changes.md) | [Backup and recovery](docs/wiki/Backup-and-Recovery.md) |
| [Cutover from lqosync3](docs/wiki/Cutover-from-lqosync3.md) | [CLI reference](docs/wiki/CLI-Reference.md) | |
| [WAN lists (Phase 2)](docs/wiki/WAN-Lists-Phase-2.md) | [How it works](docs/wiki/How-It-Works.md) | [Live page](docs/wiki/Live-Page.md) |
| [Security](docs/wiki/Security.md) | | |

## Cutover from lqosync3 (short form)

`lqosync` refers to step 2 of this list in one of its messages. The full procedure is in [Cutover from lqosync3](docs/wiki/Cutover-from-lqosync3.md).

1. Make sure that `sudo lqosync check` agrees with the live files and that all routers are online.
2. Stop the old services: `sudo systemctl disable --now lqosync3.service lqosync3-web.service lqosync3-web-broker.service`.
3. Start the new service: `sudo lqosync enable`.
4. Run `sudo lqosync status` until the control plane and dataplane checks show `ok` or `not needed`.

## Repository layout

```
src/
  main.rs, cli.rs, table.rs     CLI commands and output
  settings.rs                   settings.toml model and validation
  routeros.rs, mikrotik.rs      RouterOS API sessions
  collect.rs, speed.rs          clients, groups and speeds
  build.rs, memory.rs           network.json, ShapedDevices.csv and stable IDs
  lqnet.rs                      libreqos_network.json and the LibreQoS source
  apply.rs, proof.rs            atomic writes, import request, control plane and dataplane checks
  cycle.rs, status.rs           service loop and status.json
  corerouter.rs, wan.rs         core router reads, WAN planner (Phase 2)
  wanlist.rs, wanstep.rs        address-list writes and the WAN step (Phase 2)
  telegram.rs, journal.rs       Telegram messages and journal lines
  dpdk.rs                       DPDK facts for status
deploy/                         install.sh and the systemd unit
docs/wiki/                      user documentation (wiki)
docs/superpowers/               design specification and implementation plans
settings.example.toml           all settings with comments
```

## Development

```bash
cargo test                                   # unit tests
cargo test -- --ignored live_import          # compare the live LibreQoS import with the live files
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

Design: [specification](docs/superpowers/specs/2026-12-05-lqosync-design.md), [Phase 1 plan](docs/superpowers/plans/2026-12-05-lqosync-phase1.md), [Phase 2 plan](docs/superpowers/plans/2026-12-05-lqosync-phase2.md).

## Security

Never commit `settings.toml` or a `*.pem` file. This repository is public. Use a dedicated router user for `lqosync` and never an admin user. Read [Security](docs/wiki/Security.md).
