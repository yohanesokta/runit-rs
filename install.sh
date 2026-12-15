#!/usr/bin/env bash
set -euo pipefail

if [ "$(id -u)" -ne 0 ]; then
    echo "Error: jalankan script ini sebagai root (misalnya: sudo ./install.sh)"
    exit 1
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

if [ -f "${SCRIPT_DIR}/runitrs" ] && [ -f "${SCRIPT_DIR}/runitrsd" ]; then
    BIN_SRC="${SCRIPT_DIR}"
elif [ -f "${SCRIPT_DIR}/target/release/runitrs" ] && [ -f "${SCRIPT_DIR}/target/release/runitrsd" ]; then
    BIN_SRC="${SCRIPT_DIR}/target/release"
else
    echo "Error: binary 'runitrs' dan 'runitrsd' tidak ditemukan di '${SCRIPT_DIR}' maupun '${SCRIPT_DIR}/target/release'."
    echo "Build terlebih dahulu dengan 'cargo build --release' atau jalankan dari folder hasil ekstrak tar.gz."
    exit 1
fi

GROUP_NAME="runitrs"
if ! getent group "${GROUP_NAME}" >/dev/null 2>&1; then
    if command -v groupadd >/dev/null 2>&1; then
        groupadd --system "${GROUP_NAME}"
    elif command -v addgroup >/dev/null 2>&1; then
        addgroup -S "${GROUP_NAME}"
    else
        echo "Error: tidak menemukan command groupadd atau addgroup."
        exit 1
    fi
    echo "Group '${GROUP_NAME}' dibuat."
fi

echo "Menginstall binary ke /bin/..."
install -m 0750 -o root -g "${GROUP_NAME}" "${BIN_SRC}/runitrs" /bin/runitrs
install -m 0750 -o root -g "${GROUP_NAME}" "${BIN_SRC}/runitrsd" /bin/runitrsd

echo "Membuat direktori konfigurasi dan log (non-debug paths)..."
mkdir -p /etc/runitrs/services
chown -R root:"${GROUP_NAME}" /etc/runitrs
chmod 0750 /etc/runitrs /etc/runitrs/services

mkdir -p /var/log/runitrs
chown -R root:"${GROUP_NAME}" /var/log/runitrs
chmod 0750 /var/log/runitrs

echo "Instalasi selesai:"
echo "  Binary  : /bin/runitrs, /bin/runitrsd (owner root:${GROUP_NAME}, mode 0750)"
echo "  Services: /etc/runitrs/services"
echo "  Logs    : /var/log/runitrs"
echo "  Socket  : /dev/shm/runitrs.sock (dibuat otomatis oleh runitrsd)"
echo ""
echo "Tambahkan user ke group '${GROUP_NAME}' jika ingin menjalankan tanpa root:"
echo "  sudo usermod -aG ${GROUP_NAME} <username>"
