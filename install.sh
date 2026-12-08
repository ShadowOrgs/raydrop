#!/usr/bin/env bash
set -euo pipefail

REPO="ShadowOrgs/raydrop"
VERSION="latest"
WITH_SERVICE=false
INSTALL_DIR=""
SHARE_DIR=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version)
      VERSION="${2:-latest}"
      shift 2
      ;;
    --with-service)
      WITH_SERVICE=true
      shift
      ;;
    -h|--help)
      cat <<'EOF'
Raydrop CLI / Headless Server Installer

Usage:
  curl -fsSL https://raw.githubusercontent.com/ShadowOrgs/raydrop/main/install.sh | bash
  curl -fsSL https://raw.githubusercontent.com/ShadowOrgs/raydrop/main/install.sh | bash -s -- --with-service

Options:
  --version <tag>   Install a specific release tag (e.g. v1.2.120). Default: latest
  --with-service    Install and enable systemd service (raydrop.service)
EOF
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 1
      ;;
  esac
done

OS="$(uname -s)"
ARCH_RAW="$(uname -m)"

if [[ "$OS" != "Linux" ]]; then
  echo "Error: install.sh currently targets Linux servers (detected: $OS)." >&2
  echo "For Windows/macOS, download the desktop installer from https://github.com/$REPO/releases" >&2
  exit 1
fi

case "$ARCH_RAW" in
  x86_64|amd64)
    ARCH="amd64"
    ;;
  aarch64|arm64)
    ARCH="arm64"
    ;;
  *)
    echo "Error: Unsupported Linux architecture: $ARCH_RAW" >&2
    exit 1
    ;;
esac

if [[ $EUID -eq 0 ]]; then
  SUDO=""
  INSTALL_DIR="/usr/local/bin"
  SHARE_DIR="/usr/local/share/raydrop"
elif command -v sudo >/dev/null 2>&1; then
  SUDO="sudo"
  INSTALL_DIR="/usr/local/bin"
  SHARE_DIR="/usr/local/share/raydrop"
else
  SUDO=""
  INSTALL_DIR="${HOME}/.local/bin"
  SHARE_DIR="${HOME}/.local/share/raydrop"
fi

ASSET="raydrop-cli-linux-${ARCH}.tar.gz"
if [[ "$VERSION" == "latest" ]]; then
  DOWNLOAD_URL="https://github.com/${REPO}/releases/latest/download/${ASSET}"
else
  DOWNLOAD_URL="https://github.com/${REPO}/releases/download/${VERSION}/${ASSET}"
fi

TMP_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

echo "==> Installing Raydrop CLI (${ARCH}, ${VERSION})..."
echo "    Downloading: ${DOWNLOAD_URL}"
curl -fsSL "$DOWNLOAD_URL" -o "${TMP_DIR}/${ASSET}"

tar -xzf "${TMP_DIR}/${ASSET}" -C "$TMP_DIR"

$SUDO mkdir -p "$INSTALL_DIR" "$SHARE_DIR"
$SUDO install -m 755 "${TMP_DIR}/raydrop" "${INSTALL_DIR}/raydrop"

if [[ -d "${TMP_DIR}/wa-bridge" ]]; then
  $SUDO rm -rf "${SHARE_DIR}/wa-bridge"
  $SUDO cp -r "${TMP_DIR}/wa-bridge" "${SHARE_DIR}/wa-bridge"
fi

echo "==> Installed binary to ${INSTALL_DIR}/raydrop"
echo "==> Installed assets to ${SHARE_DIR}"

if ! command -v node >/dev/null 2>&1; then
  echo ""
  echo "Note: Node.js was not found. WhatsApp Bot requires Node.js LTS (v18+/v20+)."
  echo "      Install Node.js on Ubuntu/Debian via:"
  echo "      curl -fsSL https://deb.nodesource.com/setup_20.x | sudo -E bash - && sudo apt-get install -y nodejs"
fi

if [[ "$WITH_SERVICE" == true ]]; then
  if command -v systemctl >/dev/null 2>&1; then
    SERVICE_USER="${SUDO_USER:-$(whoami)}"
    SERVICE_HOME="$(eval echo "~${SERVICE_USER}")"
    SERVICE_FILE="/etc/systemd/system/raydrop.service"
    echo "==> Setting up systemd service (${SERVICE_FILE}) for user '${SERVICE_USER}'..."
    $SUDO tee "$SERVICE_FILE" >/dev/null <<EOF
[Unit]
Description=Raydrop Headless Server (P2P, LLM Bridge, MCP, Bots, DevOps)
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=${SERVICE_USER}
Environment=HOME=${SERVICE_HOME}
Environment=RAYDROP_RESOURCE_DIR=${SHARE_DIR}
ExecStart=${INSTALL_DIR}/raydrop serve
Restart=always
RestartSec=5
LimitNOFILE=65536

[Install]
WantedBy=multi-user.target
EOF
    $SUDO systemctl daemon-reload
    $SUDO systemctl enable --now raydrop.service
    echo "==> systemd service 'raydrop' enabled and started!"
  else
    echo "Warning: systemctl not found; skipping systemd service setup."
  fi
fi

echo ""
echo "Raydrop CLI installed successfully!"
"${INSTALL_DIR}/raydrop" --version || true
echo ""
echo "Quick start:"
echo "  raydrop status             # Check identity, LLM Bridge, MCP, Bots, Monitors"
echo "  raydrop wa login           # Scan WhatsApp QR directly in terminal"
echo "  raydrop tg setup --token <TOKEN> --enable true"
echo "  raydrop serve              # Start headless server daemon"
