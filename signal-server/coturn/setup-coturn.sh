#!/usr/bin/env bash
set -euo pipefail

# One-command Coturn TURN/STUN setup for Raydrop VPS (stun.raydrop.web.id)
# Runs on port 3479 (UDP/TCP) so signal-server on 3478 stays untouched.

echo "[1/4] Installing coturn..."
sudo apt-get update -y
sudo apt-get install -y coturn

echo "[2/4] Detecting public IPv4..."
PUBLIC_IP="$(curl -fsSL https://api.ipify.org || echo '129.226.209.37')"
echo "Detected IP: $PUBLIC_IP"

echo "[3/4] Writing /etc/turnserver.conf and enabling service..."
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
sudo cp "$SCRIPT_DIR/turnserver.conf" /etc/turnserver.conf
sudo sed -i "s/^external-ip=.*/external-ip=${PUBLIC_IP}/" /etc/turnserver.conf

if [ -f /etc/default/coturn ]; then
  sudo sed -i 's/^#*TURNSERVER_ENABLED=.*/TURNSERVER_ENABLED=1/' /etc/default/coturn
fi

if command -v ufw >/dev/null 2>&1; then
  echo "[4/4] Opening UFW firewall ports 3479/tcp, 3479/udp, 5349/tcp, 49152:65535/udp..."
  sudo ufw allow 3479/tcp || true
  sudo ufw allow 3479/udp || true
  sudo ufw allow 5349/tcp || true
  sudo ufw allow 49152:65535/udp || true
fi

sudo systemctl enable coturn
sudo systemctl restart coturn
sudo systemctl status coturn --no-pager -l
echo "Done! Coturn TURN/STUN is active on ${PUBLIC_IP}:3479."
