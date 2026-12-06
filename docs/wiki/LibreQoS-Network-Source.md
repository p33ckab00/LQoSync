# LibreQoS network source

LibreQoS v3 has two file sources for the topology and the subscribers. LibreQoS reads only the files of its active source. `lqosync` writes the files that each source needs.

| LibreQoS source | Files that LibreQoS reads | Who applies a change |
|---|---|---|
| `shaped_devices` (Shaped devices) | `network.json` and `ShapedDevices.csv` in `/opt/libreqos/src` | The LibreQoS scheduler, after the import request of `lqosync` |
| `libreqos_network` (LibreQoS network) | `libreqos_network.json` in `/opt/libreqos/src` | A file watcher in `lqosd`, when the file changes |

LibreQoS does not read the MikroTik routers. `lqosync` reads the routers and writes the files.

The FSE shaper uses the source `libreqos_network` since 2026-12-06.

## Where `lqosync` writes the files

| LibreQoS source | `libreqos_network.json` | `network.json` and `ShapedDevices.csv` |
|---|---|---|
| `libreqos_network` | `/opt/libreqos/src` | `/var/lib/lqosync/classic` |
| All other values | `/opt/libreqos/src` | `/opt/libreqos/src` |

With the source `libreqos_network`, LibreQoS moves `network.json` and `ShapedDevices.csv` from `/opt/libreqos/src` to `/opt/libreqos/state/quarantine/legacy/` at each scheduler reload. Thus `lqosync` keeps these two files in its own folder. `lqosync nodes`, `lqosync devices`, the `Files` section of `lqosync status` and the first-run ID seed read the folder of the current source.

## How `lqosync` finds the source

In each cycle, `lqosync` reads `[topology] source` from `/etc/libreqos/lqos.conf`. The key `lqos_conf` in `[libreqos]` gives the path of this file. `lqosync` does not change this file. `lqosync status` and `lqosync check` show the source:

```
Control plane
  LibreQoS source: libreqos_network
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

NOTE: LibreQoS does not keep the device comment of `libreqos_network.json`. The imported devices have an empty comment. The control-plane check of `lqosync` does not compare the comment for this source.

## The control-plane check for each source

The check reads `/opt/libreqos/state/topology/topology_import.json`.

- If the import source is `legacy/manual` (Shaped devices), the check compares the nodes and all device columns.
- If the import source is `libreqos_network`, the check compares the devices without the comment. In this mode, the import has no node table.

## Change the source to LibreQoS network

1. Make sure that `sudo lqosync status` shows `ok` for the control plane and the dataplane.
2. Make a copy of the LibreQoS configuration with a unique name:

   ```
   sudo cp /etc/libreqos/lqos.conf /etc/libreqos/lqos.conf.before-libreqos-network-$(date +%Y%m%d%H%M)
   ```

3. In the LibreQoS web UI, open Configuration, then Integration, then Topology Source.
4. Select "LibreQoS network". Save.
5. Restart the LibreQoS control plane and the scheduler. A save in the web UI is not enough.

   ```
   sudo systemctl restart libreqos-lqosd libreqos-scheduler
   ```

6. Wait for one `lqosync` cycle (120 s or less).
7. Run `sudo lqosync status`. The control plane section shows `LibreQoS source: libreqos_network` and `ok`.

NOTE: The save in step 4 also sets `strategy = "full"` in `[splynx_integration]` and in `[uisp_integration]` of `lqos.conf`. These sections have no effect when the source is not Splynx or UISP.

NOTE: The save in step 4 writes `/etc/libreqos/lqos.conf.topology_source_migrated` with the text `settled:libreqos_network`.

## Go back to Shaped devices

CAUTION: A RETURN TO SHAPED DEVICES IS NOT TESTED. THE TEST OF 2026-12-06 FAILED: LIBREQOS KEPT THE `libreqos_network` IMPORT AND CONTINUED TO MOVE THE CLASSIC FILES TO ITS QUARANTINE. DO NOT DO IT WITHOUT A NEW PLAN.

The test did these steps. They are not a procedure:

1. Select "Shaped devices" in the web UI, or set `source = "shaped_devices"` in `lqos.conf`.
2. Restart `libreqos-lqosd` and `libreqos-scheduler`.

Result: at the restart, `network.json` and `ShapedDevices.csv` were not in `/opt/libreqos/src`. LibreQoS kept the import with the source `libreqos_network` and the writer `watcher`. Each later write of `lqosync` went to the quarantine again. LibreQoS showed the page "Complete Setup" with `NETWORK.JSON Missing` and `SHAPEDDEVICES.CSV Missing`.

## Do not do these actions

WARNING: DO NOT RUN `lqos_setup migrate-classic-topology` WITHOUT `--dry-run`. `lqosync` WRITES `libreqos_network.json`. THE TOOL REFUSES TO REPLACE THE FILE. WITH `--force`, IT REPLACES THE FILE UNTIL THE NEXT CHANGE OF `lqosync`.

CAUTION: DO NOT EDIT SITES OR CIRCUITS ON THE LIBREQOS NETWORK PAGE OF THE WEB UI. THE NEXT WRITE OF `lqosync` REPLACES YOUR CHANGE.

## Probe results (2026-12-06, LibreQoS 3.0.11)

| Question | Result |
|---|---|
| Does a source change in the web UI need a restart? | Yes. After the save, `lqosd` and the scheduler did nothing until `systemctl restart libreqos-lqosd libreqos-scheduler`. |
| Which import does LibreQoS write for `libreqos_network`? | `topology_import.json` with `source` `libreqos_network` and `writer` `watcher`. It has all devices with the same columns as before. The comment is empty. `compatibility_network_json` is empty. |
| What happens to `network.json` and `ShapedDevices.csv`? | LibreQoS moves them to `/opt/libreqos/state/quarantine/legacy/` at each scheduler reload. |
| Does the shaping change? | No. The runtime was ready with the same 32 circuits. |
| Does the `lqosd` watcher apply a new `libreqos_network.json` without a restart? | Yes. A write of `lqosync` at 10:45:54 was in the import at 10:45:57. The control-plane and dataplane checks passed in the next cycle. |
