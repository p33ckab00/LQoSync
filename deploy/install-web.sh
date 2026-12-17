#!/usr/bin/env bash
# Install and start the Live page. Run as root after the build (docs/wiki/Live-Page.md).
# It does not change lqosync, Traefik or Cloudflare.
set -euo pipefail

if [ "$(id -u)" -ne 0 ]; then
    echo "install-web.sh: run with sudo" >&2
    exit 1
fi

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
bin="$repo/web/target/release/lqosync-web"
if [ ! -x "$bin" ]; then
    echo "install-web.sh: $bin not found. Build it first as the normal user." >&2
    exit 1
fi

env=/etc/default/lqosync-web
if [ ! -f "$env" ]; then
    echo "install-web.sh: $env not found. Make it first (docs/wiki/Live-Page.md)." >&2
    exit 1
fi

install -m 0755 "$bin" /usr/local/bin/lqosync-web
install -m 0644 "$repo/deploy/lqosync-web.service" /etc/systemd/system/lqosync-web.service
systemctl daemon-reload
systemctl enable lqosync-web.service
systemctl restart lqosync-web.service
sleep 2
systemctl --no-pager --lines=5 status lqosync-web.service
