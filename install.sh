#!/usr/bin/env bash
set -euo pipefail

REPO="yohanesokta/runit-rs"
GROUP_NAME="runitrs"

if [ "$(id -u)" -ne 0 ]; then
    echo "Error: jalankan script ini sebagai root"
    exit 1
fi

if [ -n "${BASH_SOURCE[0]:-}" ] && [ -f "${BASH_SOURCE[0]}" ]; then
    SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
else
    SCRIPT_DIR="$(pwd)"
fi

TMP_DIR=""
cleanup() {
    if [ -n "${TMP_DIR}" ] && [ -d "${TMP_DIR}" ]; then
        rm -rf "${TMP_DIR}"
    fi
}
trap cleanup EXIT

detect_target() {
    if [ -n "${RUNITRS_TARGET:-}" ]; then
        echo "${RUNITRS_TARGET}"
        return
    fi

    local arch
    arch="$(uname -m)"
    case "${arch}" in
        x86_64|amd64)
            if ldd --version 2>&1 | grep -qi musl; then
                echo "x86_64-unknown-linux-musl"
            else
                echo "x86_64-unknown-linux-gnu"
            fi
            ;;
        aarch64|arm64)
            echo "aarch64-unknown-linux-gnu"
            ;;
        armv7l|armv7*|armhf)
            echo "armv7-unknown-linux-gnueabihf"
            ;;
        *)
            echo "Error: arsitektur tidak didukung: ${arch}" >&2
            exit 1
            ;;
    esac
}

get_latest_tag() {
    if [ -n "${RUNITRS_VERSION:-}" ]; then
        echo "${RUNITRS_VERSION}"
        return
    fi

    local effective_url tag
    effective_url="$(curl -fsSL -o /dev/null -w '%{url_effective}' "https://github.com/${REPO}/releases/latest")"
    tag="${effective_url##*/}"
    if [ -z "${tag}" ] || [ "${tag}" = "latest" ]; then
        echo "Error: gagal mendapatkan versi release terbaru dari GitHub." >&2
        exit 1
    fi
    echo "${tag}"
}

if [ -f "${SCRIPT_DIR}/runitrs" ] && [ -f "${SCRIPT_DIR}/runitrsd" ]; then
    BIN_SRC="${SCRIPT_DIR}"
elif [ -f "${SCRIPT_DIR}/target/release/runitrs" ] && [ -f "${SCRIPT_DIR}/target/release/runitrsd" ]; then
    BIN_SRC="${SCRIPT_DIR}/target/release"
else
    for cmd in curl tar; do
        if ! command -v "${cmd}" >/dev/null 2>&1; then
            echo "Error: '${cmd}' dibutuhkan untuk mengunduh release."
            exit 1
        fi
    done

    TARGET="$(detect_target)"
    TAG="$(get_latest_tag)"
    ARCHIVE_NAME="runitrs-${TAG}-${TARGET}"
    DOWNLOAD_URL="https://github.com/${REPO}/releases/download/${TAG}/${ARCHIVE_NAME}.tar.gz"

    TMP_DIR="$(mktemp -d)"
    echo "Mengunduh ${DOWNLOAD_URL}..."
    curl -fsSL "${DOWNLOAD_URL}" -o "${TMP_DIR}/${ARCHIVE_NAME}.tar.gz"
    tar -xzf "${TMP_DIR}/${ARCHIVE_NAME}.tar.gz" -C "${TMP_DIR}"

    BIN_SRC="${TMP_DIR}/${ARCHIVE_NAME}"
    if [ ! -f "${BIN_SRC}/runitrs" ] || [ ! -f "${BIN_SRC}/runitrsd" ]; then
        echo "Error: binary tidak ditemukan di dalam arsip ${ARCHIVE_NAME}.tar.gz."
        exit 1
    fi
fi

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

echo "Menginstall script helper ke /bin/..."
cat <<'EOF' > /bin/runitrsd-start
#!/usr/bin/sh
set -eu

if pgrep -x runitrsd >/dev/null 2>&1; then
    echo "runitrsd sudah berjalan."
    exit 0
fi

mkdir -p /var/log/runitrs
setsid /bin/runitrsd >> /var/log/runitrs/runit-rs.log 2>&1 < /dev/null &
echo "runitrsd dijalankan (log: /var/log/runitrs/runit-rs.log)."
EOF

cat <<'EOF' > /bin/runitrs-update
#!/usr/bin/sh
set -eu

if [ "$(id -u)" -ne 0 ]; then
    echo "Error: jalankan sebagai root (contoh: sudo runitrs-update)" >&2
    exit 1
fi

if ! command -v curl >/dev/null 2>&1; then
    echo "Error: 'curl' dibutuhkan untuk update." >&2
    exit 1
fi

echo "Mengunduh dan menjalankan installer terbaru..."
curl -fsSL https://raw.githubusercontent.com/yohanesokta/runit-rs/main/install.sh | bash

if pgrep -x runitrsd >/dev/null 2>&1; then
    echo "Catatan: runitrsd masih berjalan dengan versi lama. Restart runitrsd agar memakai binary terbaru."
fi
EOF

cat <<'EOF' > /bin/runitrs-uninstall
#!/usr/bin/sh
set -eu

if [ "$(id -u)" -ne 0 ]; then
    echo "Error: jalankan sebagai root (contoh: sudo runitrs-uninstall)" >&2
    exit 1
fi

if pgrep -x runitrsd >/dev/null 2>&1; then
    echo "Menghentikan runitrsd..."
    pkill -x runitrsd || true
fi

rm -f /dev/shm/runitrs.sock
rm -f /bin/runitrs /bin/runitrsd /bin/runitrsd-start /bin/runitrs-update /bin/runitrs-uninstall
rm -rf /var/log/runitrs

echo "runitrs berhasil di-uninstall."
echo "Service file di /etc/runitrs/services tetap dipertahankan."
EOF

chown root:"${GROUP_NAME}" /bin/runitrsd-start /bin/runitrs-update /bin/runitrs-uninstall
chmod 0750 /bin/runitrsd-start /bin/runitrs-update /bin/runitrs-uninstall

echo "Membuat direktori konfigurasi dan log (non-debug paths)..."
mkdir -p /etc/runitrs/services
chown -R root:"${GROUP_NAME}" /etc/runitrs
chmod 0750 /etc/runitrs /etc/runitrs/services

mkdir -p /var/log/runitrs
chown -R root:"${GROUP_NAME}" /var/log/runitrs
chmod 0750 /var/log/runitrs

echo "Instalasi selesai:"
echo "  Binary  : /bin/runitrs, /bin/runitrsd (owner root:${GROUP_NAME}, mode 0750)"
echo "  Scripts : /bin/runitrsd-start, /bin/runitrs-update, /bin/runitrs-uninstall"
echo "  Services: /etc/runitrs/services"
echo "  Logs    : /var/log/runitrs"
echo "  Socket  : /dev/shm/runitrs.sock"
echo ""
echo "Tambahkan user ke group '${GROUP_NAME}' jika ingin menjalankan tanpa root:"
echo "  sudo usermod -aG ${GROUP_NAME} <username>"
