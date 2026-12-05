# lqosync

`lqosync` reads the subscribers from MikroTik routers and keeps LibreQoS and the core router up to date.

- **Phase 1:** it writes `network.json` and `ShapedDevices.csv` for LibreQoS v3 and checks that the control plane and the DPDK dataplane applied them.
- **Phase 2:** it writes the `via-` address lists on the core router: one WAN for each client, balance by capacity, failover and failback.

It runs as one systemd service. It has one CLI. All commands need root. It replaces `lqosync3`.

## Documentation

The documentation is a wiki in [docs/wiki](docs/wiki/Home.md):

- [Home](docs/wiki/Home.md) and [How it works](docs/wiki/How-It-Works.md)
- [Install and upgrade](docs/wiki/Install-and-Upgrade.md), [Settings reference](docs/wiki/Settings-Reference.md), [Security](docs/wiki/Security.md)
- [Cutover from lqosync3](docs/wiki/Cutover-from-lqosync3.md), [WAN lists (Phase 2)](docs/wiki/WAN-Lists-Phase-2.md)
- [Daily operation](docs/wiki/Daily-Operation.md), [Common changes](docs/wiki/Common-Changes.md), [Backup and recovery](docs/wiki/Backup-and-Recovery.md)
- [CLI reference](docs/wiki/CLI-Reference.md), [Troubleshooting](docs/wiki/Troubleshooting.md)

## Quick start

```
cargo build --release
sudo deploy/install.sh
sudo nano /opt/lqosync/settings.toml
sudo lqosync validate
sudo lqosync check
```

## Cutover from lqosync3 (short form)

`lqosync` refers to step 2 of this list in one of its messages. The full procedure is in [Cutover from lqosync3](docs/wiki/Cutover-from-lqosync3.md).

1. Make sure that `sudo lqosync check` agrees with the live files and that all routers are online.
2. Stop the old services: `sudo systemctl disable --now lqosync3.service lqosync3-web.service lqosync3-web-broker.service`.
3. Start the new service: `sudo lqosync enable`.
4. Run `sudo lqosync status` until the control plane and dataplane checks show `ok` or `not needed`.

## Design

- Specification: [docs/superpowers/specs/2026-12-05-lqosync-design.md](docs/superpowers/specs/2026-12-05-lqosync-design.md)
- Plans: [Phase 1](docs/superpowers/plans/2026-12-05-lqosync-phase1.md), [Phase 2](docs/superpowers/plans/2026-12-05-lqosync-phase2.md)
