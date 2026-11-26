# Run locally

From the repo root. Folder layout and where to change code: [architecture](architecture.md).

## Daemon

Config resolution (first hit wins):

1. `TRUEID_CONFIG=/path/to/config.yaml`
2. `/etc/trueid/config.yaml`
3. Only with `TRUEID_DEV=1`: bundled `crates/trueid-daemon/config/config.yaml`, then `./config/config.yaml`

Socket path: `TRUEID_SOCKET` overrides `ipc.socket_path`.

Mock camera + mock face embedder (no ONNX file) — **must** set `TRUEID_ALLOW_MOCKS=1` or the daemon exits:

```yaml
camera:
  mock: true
development:
  mock_embedder: true
  mock_detector: true
```

```bash
TRUEID_DEV=1 TRUEID_ALLOW_MOCKS=1 \
  TRUEID_CONFIG=crates/trueid-daemon/config/config.yaml \
  cargo run -p trueid-daemon
```

For a local socket without systemd:

```bash
TRUEID_SOCKET=/tmp/trueid.sock TRUEID_DEV=1 TRUEID_ALLOW_MOCKS=1 \
  TRUEID_CONFIG=crates/trueid-daemon/config/config.yaml \
  cargo run -p trueid-daemon
```

Real camera: set the face method's `models.face_embedding` and `models.face_detector` to your ONNX paths (defaults under `/var/lib/trueid/models/`). Do **not** set `TRUEID_ALLOW_MOCKS` in production.

`paths.debug_v4l_frames`: decoded frames as PNGs under `rgb/…` or `ir/…` per streaming session.

`verification.capture` on a face method: `warmup_discard` frames are discarded, then at most `max_frames` frames are pulled per enroll, verify, and append.

## CLI

Another terminal (same `TRUEID_SOCKET` if overridden):

```bash
TRUEID_SOCKET=/tmp/trueid.sock cargo run -p trueid-ctl -- ping
TRUEID_SOCKET=/tmp/trueid.sock cargo run -p trueid-ctl -- enroll
TRUEID_SOCKET=/tmp/trueid.sock cargo run -p trueid-ctl -- verify
```

IPC protocol v4 streams `progress` lines before the final result. Errors carry a stable `code` (`busy`, `no_enrollment`, `sample_rejected`, …).

## Logging

`logging.level` sets the default `tracing` filter; override with `RUST_LOG` if needed.
