# Backup and recovery

## Restore the LibreQoS files from a backup

Each folder in `/var/lib/lqosync/backups/` has the name of a Unix time. It has the two files before that change.

1. Stop the service:

   ```
   sudo lqosync stop
   ```

2. Find the backup:

   ```
   sudo ls /var/lib/lqosync/backups/
   ```

3. Copy the two files:

   ```
   sudo cp /var/lib/lqosync/backups/<folder>/network.json /opt/libreqos/src/network.json
   sudo cp /var/lib/lqosync/backups/<folder>/ShapedDevices.csv /opt/libreqos/src/ShapedDevices.csv
   ```

4. Reload LibreQoS from the LibreQoS web UI.

NOTE: When the service starts again, it writes new files from the routers.

## Recover a corrupt `ids.json`

`ids.json` keeps the circuit IDs. If it is corrupt, the service stops each cycle, so that it does not change all the circuit IDs.

1. Run `sudo lqosync stop`.
2. Run `sudo mv /var/lib/lqosync/ids.json /var/lib/lqosync/ids.json.bad`.
3. Make sure that all routers are online. The first run stops when a router is offline.
4. Run `sudo lqosync start`.

The first run takes the IDs from the live `ShapedDevices.csv` again. A client that is offline at that time gets new IDs when it comes back.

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
