# LibreQoS network source

LibreQoS v3 has two file sources for the topology and the subscribers. `lqosync` writes the files of the two sources in each write cycle. LibreQoS reads only the files of its active source.

| LibreQoS source | Files that LibreQoS reads | Who applies a change |
|---|---|---|
| `shaped_devices` (Shaped devices) | `network.json` and `ShapedDevices.csv` | The LibreQoS scheduler, after the import request of `lqosync` |
| `libreqos_network` (LibreQoS network) | `libreqos_network.json` | A file watcher in `lqosd`, when the file changes |

All files are in `/opt/libreqos/src`. LibreQoS does not read the MikroTik routers. `lqosync` reads the routers and writes the files for the two sources.

## How `lqosync` finds the source

In each cycle, `lqosync` reads `[topology] source` from `/etc/libreqos/lqos.conf`. The key `lqos_conf` in `[libreqos]` gives the path of this file. It does not change this file. `lqosync status` and `lqosync check` show the source:

```
Control plane
  LibreQoS source: shaped_devices
  ok
```

| Value in status | Meaning |
|---|---|
| `shaped_devices` | LibreQoS reads `network.json` and `ShapedDevices.csv`. |
| `libreqos_network` | LibreQoS reads `libreqos_network.json`. |
| `other: <name>` | A CRM integration (for example `uisp`) is the source. LibreQoS reads no `lqosync` file. Each cycle gives a warning. |
| `unknown: <reason>` | `lqosync` cannot read the source. Each cycle gives a warning. The cycle continues. |

You do not restart `lqosync` after a source change. The next cycle reads the new source.

## The `libreqos_network.json` file

`lqosync` makes the file from the same data as `ShapedDevices.csv`. The form is the same as the form that `sudo lqos_setup migrate-classic-topology --dry-run` makes from the classic files.

- Each group node is a site. The site rate is the node rate. The site has the coordinates of its router, if `latitude` and `longitude` are in `[[router]]`.
- Each client is a circuit with one device. `Download Min Mbps` and `Upload Min Mbps` become the commit rates. `Download Max Mbps` and `Upload Max Mbps` become the ceiling rates.
- The match mode is `ip`. Each circuit has its IPv4 address as a `/32` prefix.
- A device without a MAC address or without a comment has no `mac` key or no `comment` key.
- A client without an IPv4 address is not in the file. LibreQoS rejects all of the file for one device without an address. The client stays in `ShapedDevices.csv`. Each cycle gives a warning for that client.

To compare the file with the LibreQoS form, run:

```
/opt/libreqos/src/bin/lqos_setup migrate-classic-topology --dry-run
```

The command writes nothing. The command reads the classic files, which `lqosync` writes in each write cycle.

## Change the source to LibreQoS network

CAUTION: DO NOT KEEP THE SOURCE `libreqos_network` BEFORE THE `lqosync` CONTROL-PLANE CHECK SUPPORTS IT. THE CHECK THEN STAYS `waiting`, AND TELEGRAM SENDS AN `apply_failed` MESSAGE.

NOTE: The control-plane check for the source `libreqos_network` is not complete yet. Use this procedure only in a test window. The section "Probe results" gives the state of this work.

1. Make sure that `sudo lqosync status` shows `ok` for the control plane and the dataplane.
2. Make a copy of the LibreQoS configuration with a unique name:

   ```
   sudo cp /etc/libreqos/lqos.conf /etc/libreqos/lqos.conf.before-libreqos-network-$(date +%Y%m%d%H%M)
   ```

3. In the LibreQoS web UI, open Configuration, then Integration, then Topology Source.
4. Select "LibreQoS network". Save.
5. Wait for one `lqosync` cycle (120 s or less).
6. Run `sudo lqosync status`. The control plane section shows `LibreQoS source: libreqos_network`.

## Go back to Shaped devices

1. In the LibreQoS web UI, open Configuration, then Integration, then Topology Source.
2. Select "Shaped devices". Save.
3. Wait for one `lqosync` cycle.
4. Run `sudo lqosync status`. The control plane section shows `LibreQoS source: shaped_devices` and `ok`.

You do not restore a file. `lqosync` keeps `network.json` and `ShapedDevices.csv` current in each write cycle.

## Do not do these actions

WARNING: DO NOT RUN `lqos_setup migrate-classic-topology` WITHOUT `--dry-run`. `lqosync` WRITES `libreqos_network.json`. THE TOOL REFUSES TO REPLACE THE FILE. WITH `--force`, IT REPLACES THE FILE UNTIL THE NEXT CHANGE OF `lqosync`.

CAUTION: DO NOT EDIT SITES OR CIRCUITS ON THE LIBREQOS NETWORK PAGE OF THE WEB UI. THE NEXT WRITE OF `lqosync` REPLACES YOUR CHANGE.

## Probe results

The probe examines how LibreQoS applies `libreqos_network.json`. It answers these questions:

- Does a source change in the web UI need a restart of `libreqos-lqosd` and `libreqos-scheduler`?
- Which import file does LibreQoS write for the source `libreqos_network`? The `lqosync` control-plane check reads this file.
- Does the `lqosd` file watcher apply each write of `lqosync` without an import request?

Status: not done yet.
