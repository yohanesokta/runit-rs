 <div align="center">

# runitrs

**A small service manager written in Rust.**

An experimental, systemd-inspired service manager built from scratch to explore process management, Unix sockets, and system-level programming with Rust.

[![Rust](https://img.shields.io/badge/language-Rust-orange?logo=rust)](https://www.rust-lang.org/)
[![Status](https://img.shields.io/badge/status-experimental-yellow)](#)
[![Purpose](https://img.shields.io/badge/purpose-learning-blue)](#)

</div>

---

## About

Tidak semua yang pernah berjalan bisa terus dipertahankan. `keep alive` itu yang di handle oleh runitrs. Setidaknya, kali ini ada sesuatu yang masih bisa dibangun, dipahami, dan dimulai kembali.
Membangun sesuatu yang sudah ada mungkin terdengar sia-sia, tetapi terkadang proses memahami jauh lebih berharga daripada hasil akhirnya.

## Sekerinsot

![runitrs Preview](https://github.com/user-attachments/assets/3155f9c2-342c-4b5f-844b-738727b00f33)

## CLI Commands

The main executable is `runitrs`.

| Command | Description |
|---|---|
| `runitrs start <units...>` | Start one or more services. |
| `runitrs stop <units...>` | Stop one or more services. |
| `runitrs restart <units...>` | Restart one or more services. |
| `runitrs status <units...>` | Check the status of one or more services. |
| `runitrs list` | List all available services. |
| `runitrs --help` | Display available commands and options. |

## Service Configuration (`service.yaml`)

Service definitions use `.yaml` or `.yml` files. Fields `user` and `group` under `process` are optional (for backwards compatibility) and accept either a username/group name or a numeric UID/GID:

```yaml
version: 1

service:
  name: myapp
  startup: true
  after: []

process:
  command: ./myapp
  args: []
  working_directory: .
  environment: []
  user: www-data   # optional (username or UID)
  group: www-data  # optional (group name or GID)

restart:
  policy: on-failure
  delay: 3s
  max_retries: 5
```

If `user` is specified without `group`, the process uses that user's primary group.

## Service Directories & Subfolders

`runitrsd` recursively scans service directories (including subfolders and symlinks) for `.yaml`/`.yml` files (excluding `example.yaml`). Services can be referenced by `service.name` or relative subpath (e.g., `web/nginx`).

You can override the search directories with the colon-separated `RUNITRS_SERVICE_DIRS` environment variable:

```bash
RUNITRS_SERVICE_DIRS=/etc/runitrs/services:/opt/my-services runitrsd
```

Default search directories when `RUNITRS_SERVICE_DIRS` is not set:
- **Debug builds:** `./services`, `./services.d`
- **Release builds:** `/etc/runitrs/services`, `/etc/runitrs/services.d`, `/usr/local/etc/runitrs/services`, and `$XDG_CONFIG_HOME/runitrs/services` (or `$HOME/.config/runitrs/services`)


## Disclaimer

This project is an independent implementation created solely for educational purposes.

It is not affiliated with, endorsed by, or intended to be a replacement for systemd or runit.

All implementation and source code in this repository are written by **Yohanes Oktanio**.

---

A personal experiment in Rust, Unix internals, and the joy of reinventing things that already work.

