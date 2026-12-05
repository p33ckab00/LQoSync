# Cutover from lqosync3

CAUTION: Do not run two services that write the same files. LibreQoS imports the files again and again. `lqosync run` stops if `lqosync3.service` is active.

The owner did the cutover on 2026-12-05. Keep this page for a new install.

## Before the cutover

1. Put the speed of each DHCP server in its comment on the distribution router. Example: `/ip dhcp-server set Wifi5Soft comment="100M/100M"`.
2. Run `sudo lqosync check` while `lqosync3` runs. Compare it with the live files:

   ```
   sudo lqosync nodes
   sudo lqosync devices
   ```

   The node names, the node IDs, the rates and the circuit IDs must agree. `changed: yes` with zero changed circuits is correct when only keys such as `latitude` differ.

## Cutover steps

1. Make sure that all routers are online. The first run stops if a router is offline, so that no client loses its circuit ID.
2. Stop the old services:

   ```
   sudo systemctl disable --now lqosync3.service lqosync3-web.service lqosync3-web-broker.service
   ```

3. Start the new service:

   ```
   sudo lqosync enable
   ```

4. Show the status. Do this again after one minute:

   ```
   sudo lqosync status
   ```

   `Control plane` and the `cycle check` of `Dataplane` must show `ok` or `not needed`.

## Rollback

1. Stop the new service:

   ```
   sudo lqosync disable
   ```

2. Start the old services:

   ```
   sudo systemctl enable --now lqosync3.service lqosync3-web.service lqosync3-web-broker.service
   ```
