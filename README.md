# trueid

Linux facial authentication system written in Rust.

A Windows Hello–like experience for Linux. You run **either** an RGB **or** an IR camera. enrollment and verification use the same modality.

Project is still a work in progress and open to contributions :)

## How it works (current behavior)

- **trueid-daemon** opens a **streaming session** on the configured camera (`VideoSource::open_session`), pulls frames with `next_frame`, and runs detect → align → liveness → embed per frame until limits in config are reached.
- **Templates** are stored as a single list of embeddings per user (JSON on disk under `paths.templates`).
- **Verify** compares probe embeddings against enrolled templates (quorum-style matching over the stream). There is **no** separate RGB/IR fusion; use one stream type per deployment.

## Features I want to add next

- Better liveness detector. Currently anything passes liveness; streaming gives more room to improve this later.

- Extend the CLI tool: delete templates, edit config, etc.

- Storing embeddings as encrypted files rather than raw JSON.

- Maybe notifications, a small UI—still undecided.

## Components

Hexagonal layout: [architecture](docs/architecture.md).

| Component | Role | Responsibilities |
| --------- | ---- | ---------------- |
| **trueid-core** | Hexagon interior | Domain types, outbound ports, `TrueIdApp` (enroll / verify / add-template) |
| **trueid-daemon** | Composition + adapters | Wires outbound impls, serves inbound Unix IPC |
| **trueid-ctl** | Inbound adapter | CLI: enroll, verify, add-template, `get-models`, ping |
| **trueid-pam** | Inbound adapter | PAM login / `sudo` |
| **trueid-ipc** | Protocol | JSON-lines DTOs shared by CLI, PAM, and the daemon |

* [Architecture](docs/architecture.md) — hexagonal layout, folder map, where to add code
* [Run / config](docs/developing.md)
* [Models](docs/models.md)

## Installation

### Ubuntu / Debian

```bash
wget https://github.com/adilsaid64/trueid/releases/latest/download/trueid-*-ubuntu.deb
sudo dpkg -i trueid-*-ubuntu.deb
```

### Fedora

```bash
wget https://github.com/adilsaid64/trueid/releases/latest/download/trueid-*-fedora.rpm
sudo dnf install ./trueid-*-fedora.rpm
```

### Build from source

From the repo root:

```bash
git clone https://github.com/adilsaid64/trueid
cd trueid
make build
```

To **produce installable packages** the same way releases are built:

| Target | Output |
| ------ | ------ |
| `make deb` | `target/debian/trueid-*-ubuntu.deb` (installs `cargo-deb` on first use) |
| `make rpm` | `target/generate-rpm/trueid-*-fedora.rpm` (installs `cargo-generate-rpm` on first use) |

Optional: set `VERSION` when naming artifacts, e.g. `make deb VERSION=v1.0.0` or `make rpm VERSION=v1.0.0`.

## Camera: RGB or IR

Configure **exactly one** of `camera.enable_rgb` or `camera.enable_ir`. Set `rgb_index` or `ir_index` to match `/dev/video*`.

If you use a Windows Hello–style device, you may need the IR emitter enabled with [linux-enable-ir-emitter](https://github.com/EmixamPP/linux-enable-ir-emitter).

Quick checks:

```bash
ls /dev/video*
ffplay /dev/video2   # example: inspect a given index
```

## Usage

After installation:

### 1. Download ML models

```bash
sudo trueid-ctl get-models
```

### 2. Edit config

```bash
sudo vim /etc/trueid/config.yaml
```

Important keys:

- **Camera:** `enable_rgb` / `enable_ir` (one true), `rgb_index` / `ir_index`, resolution. `mock` (and other `development.*` flags) require `TRUEID_ALLOW_MOCKS=1` or the daemon refuses to start.
- **IPC:** `ipc.socket_path` (overridable with `TRUEID_SOCKET`), `ipc.socket_mode` (default `0660`). Clients are authorized via `SO_PEERCRED` (root → any uid; others → self only).
- **Paths:** `paths.templates` and `paths.runtime_dir` (instance lock + socket parent).
- **Verification:** `verification.match_threshold`, and `verification.capture` with `warmup_discard` plus **`max_frames`** per operation (enroll vs verify). Legacy YAML may still use `frame_count`; it is accepted as an alias for `max_frames`.

Enroll/verify can take **tens of seconds** (camera + models). The CLI waits up to the IPC read timeout (see `trueid_ipc::IPC_READ_TIMEOUT`) and prints progress lines.

Then restart the service, e.g. `sudo systemctl restart trueid`.

### 3. Enroll

Use your Linux uid (`id -u`):

```bash
sudo trueid-ctl enroll --uid 1000
```

### 4. Test verify

```bash
sudo trueid-ctl verify --uid 1000
```

### 5. Add more templates

```bash
sudo trueid-ctl add-template --uid 1000
```

## PAM integration

Add this line to the PAM service you want to enable trueid for:

```
auth    sufficient    pam_trueid.so
```
