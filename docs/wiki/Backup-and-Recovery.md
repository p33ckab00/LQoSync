# Backup and recovery

## Restore the LibreQoS files from a backup

Each folder in `/var/lib/lqosync/backups/` has the name of a Unix time. It has the files before that change: `network.json`, `ShapedDevices.csv` and, from version `94b8592`, `libreqos_network.json`.

1. Stop the service:

   ```
   sudo lqosync stop
   ```

2. Find the backup:

   ```
   sudo ls /var/lib/lqosync/backups/
   ```

3. Copy the files of the LibreQoS topology source. `sudo lqosync status` shows the source.

   If the source is `shaped_devices`, copy the two files:

   ```
   sudo cp /var/lib/lqosync/backups/<folder>/network.json /opt/libreqos/src/network.json
   sudo cp /var/lib/lqosync/backups/<folder>/ShapedDevices.csv /opt/libreqos/src/ShapedDevices.csv
   ```

   If the source is `libreqos_network`, copy one file. The `lqosd` file watcher applies it. Do not copy `network.json` or `ShapedDevices.csv` to `/opt/libreqos/src`: LibreQoS moves them to its quarantine.

   ```
   sudo cp /var/lib/lqosync/backups/<folder>/libreqos_network.json /opt/libreqos/src/libreqos_network.json
   ```

4. If the source is `shaped_devices`, reload LibreQoS from the LibreQoS web UI.

NOTE: When the service starts again, it writes new files from the routers.

## Recover a corrupt `ids.json`

`ids.json` keeps the circuit IDs. If it is corrupt, the service stops each cycle, so that it does not change all the circuit IDs.

1. Run `sudo lqosync stop`.
2. Run `sudo mv /var/lib/lqosync/ids.json /var/lib/lqosync/ids.json.bad`.
3. Make sure that all routers are online. The first run stops when a router is offline.
4. Run `sudo lqosync start`.

The first run takes the IDs from the live `ShapedDevices.csv` again. With the LibreQoS source `libreqos_network`, this file is `/var/lib/lqosync/classic/ShapedDevices.csv`. If that file does not exist (for example, all of `/var/lib/lqosync` is lost), the first run takes the IDs from `/opt/libreqos/src/libreqos_network.json`.

## Recover a corrupt `wan.json`

The service replaces a corrupt `wan.json` and shows a warning. The home WAN of each client then comes again from its `via-` entry or from the range lists. No action is necessary.

## Recover a corrupt `pending.json`

The service removes a corrupt `pending.json` and shows a warning. The next change starts a new check. No action is necessary.

## Go back to lqosync3

```
sudo lqosync disable
sudo systemctl enable --now lqosync3.service lqosync3-web.service lqosync3-web-broker.service
```

Before you do this, disable the `via-` rules on the core router. Read the rollback in [WAN lists (Phase 2)](WAN-Lists-Phase-2.md).
