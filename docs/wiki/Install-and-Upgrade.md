# Install and upgrade

## Install for the first time

Do these steps as the user `pi` in `/opt/lqosync`.

1. Build the program:

   ```
   cargo build --release
   ```

2. Install the program and the systemd unit:

   ```
   sudo deploy/install.sh
   ```

   The script creates `settings.toml` from `settings.example.toml` only when the file does not exist. It does not enable or start the service.
3. Copy the CA certificate of the core router:

   ```
   sudo install -m 0644 -o root -g root /etc/lqosync3/secrets/FSE-CORE-ca.pem /opt/lqosync/FSE-CORE-ca.pem
   ```

4. Edit the settings. Write the router users and passwords and the Telegram values. Read [Settings reference](Settings-Reference.md) and [Security](Security.md).

   ```
   sudo nano /opt/lqosync/settings.toml
   ```

5. Check the settings and the router logins:

   ```
   sudo lqosync validate
   ```

   Each router must show `ok`.
6. Do one dry cycle. This command writes nothing:

   ```
   sudo lqosync check
   ```

7. To replace `lqosync3`, do the steps in [Cutover from lqosync3](Cutover-from-lqosync3.md).

## Install a new version

1. Get the new source code:

   ```
   cd /opt/lqosync
   git pull
   ```

2. Read the release notes in `git log`. If a commit changes `settings.example.toml`, compare it with your `settings.toml` before you continue.
3. Build the program:

   ```
   cargo build --release
   ```

4. Install the program:

   ```
   sudo deploy/install.sh
   ```

   The script does not change `settings.toml`. The service continues to run the old program until the restart.
5. Check the settings with the new program:

   ```
   sudo lqosync validate
   ```

   If `validate` shows an error, correct `settings.toml` first. Do not restart before `validate` shows `ok`.
6. Restart the service and show the status:

   ```
   sudo lqosync restart
   sudo lqosync status
   ```

CAUTION: A new version can refuse old keys in `settings.toml`. If you restart before you correct them, the service stops at each start and restarts again (a crash loop). LibreQoS then keeps the last files, but it gets no updates. Step 5 prevents this.

## Upgrade from a Phase 1 build to a Phase 2 build

The Phase 1 example had other `[[wan]]` and `[failover]` keys. The Phase 2 build refuses them. Before you install a Phase 2 build:

1. Remove each `[[wan]]` block that has `check_target` or `ether1-WAN1`.
2. Remove the old `[failover]` keys `down_after` and `up_after`. Do not comment out the `[failover]` line itself if you keep `up_after_seconds` below it.
3. Add the new `[[wan]]`, `[balance]`, `[failover]` and `[writer]` sections from `settings.example.toml`. Keep `enabled = false` in `[writer]`.
4. Then do the steps of [WAN lists (Phase 2)](WAN-Lists-Phase-2.md).
