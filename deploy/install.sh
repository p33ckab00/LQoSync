#!/usr/bin/env bash
# Install lqosync. Run as root from /opt/lqosync after "cargo build --release".
# This script does not enable, start or stop any service.
set -euo pipefail

if [ "$(id -u)" -ne 0 ]; then
    echo "install.sh: run with sudo" >&2
    exit 1
fi

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bin="$repo/target/release/lqosync"
if [ ! -x "$bin" ]; then
    echo "install.sh: $bin not found. Run 'cargo build --release' as the normal user first." >&2
    exit 1
fi

install -m 0755 "$bin" /usr/local/bin/lqosync
install -m 0644 "$repo/deploy/lqosync.service" /etc/systemd/system/lqosync.service

if [ ! -e /opt/lqosync/settings.toml ] && [ ! -L /opt/lqosync/settings.toml ]; then
    install -m 0600 -o root -g root "$repo/settings.example.toml" /opt/lqosync/settings.toml
    echo "Created /opt/lqosync/settings.toml from the example."
else
    echo "Kept the existing /opt/lqosync/settings.toml."
fi

systemctl daemon-reload

cat <<'T'
Installed. The service is not enabled and not started.
Next steps:
  1. Edit /opt/lqosync/settings.toml.
  2. sudo lqosync validate
  3. sudo lqosync check
T
