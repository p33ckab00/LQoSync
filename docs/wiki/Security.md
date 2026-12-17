# Security

## Rules

1. Run `lqosync` as root only. Each command stops with `lqosync: run with sudo` for other users.
2. Keep `/opt/lqosync/settings.toml` with owner `root` and mode `0600`. `lqosync` stops if the mode is wider.
3. Give each router its own user with the smallest policy set:

   | Router | Group | Policies | Address limit |
   |---|---|---|---|
   | Distribution router | `lqosync-read` | `read,api` | `192.168.88.254/32` |
   | Core router | `lqosync-write` | `read,write,api` | `192.168.88.254/32` |

4. Never put an admin user (for example `FSE`) in `settings.toml`.
5. Never commit `settings.toml`, a `*.pem` file or a state file. `.gitignore` blocks `settings.toml` and `*.pem`. The GitHub repository is public.
6. Keep the Live page behind Cloudflare Access. `lqosync-web` refuses each request without a good Access token, also on the LAN (see [Live page](Live-Page.md)).

WARNING: DO NOT PUT AN ADMIN USER IN `settings.toml`. A PERSON WHO CAN READ THE FILE OR A HOST BACKUP GETS FULL CONTROL OF THE ROUTER.

## Make sure that no admin user is in the settings

1. Show the user names. The command hides the passwords:

   ```
   sudo grep -n "username\|password" /opt/lqosync/settings.toml | sed 's/password.*/password = <hidden>/'
   ```

   The core router block must show `lqosync-writer`. The distribution router block must show its read user.
2. On the core router, examine who wrote the entries:

   ```
   /log print where message~"address list entry"
   ```

   Each line shows `by api:<user>@<address>`. The user must be `lqosync-writer`.
3. If an admin password was in `settings.toml` at any time, change that password on the router:

   ```
   /user set FSE password="<new strong password>"
   ```

## Change a router password

1. Set the new password on the router: `/user set lqosync-writer password="<new password>"`.
2. Write the new password in `settings.toml`.
3. Run `sudo lqosync validate` and `sudo lqosync restart`.

## Telegram

The bot token is in `settings.toml`. `lqosync` removes the token from all error messages. If the token leaks, make a new token with BotFather and write it in `settings.toml`.

## Management address

Recommended: exclude the management address of the LibreQoS host (`[exclude] ips = ["192.168.88.254"]`). Then `lqosync` does not put its own host in a `via-` list.
