# Architecture

Hexagonal (ports and adapters). The folder tree is the pattern.

```
crates/
  trueid-core/src/                 hexagon interior
    domain/                        users, frames, faces, embeddings
    application/                   TrueIdApp + face strategy
    ports/                         BiometricAuthenticator, EnrollmentStore, …

  trueid-daemon/src/
    main.rs                        load config, build app, serve IPC
    composition.rs                 wires outbound adapters → TrueIdApp
    config.rs                      YAML (core does not read this)
    adapters/
      inbound/ipc.rs               Unix socket → TrueIdApp
      outbound/<port>/             impls of core ports (V4L, ONNX, disk, …)

  trueid-ctl/                      inbound adapter (CLI)
  trueid-pam/                      inbound adapter (PAM)
  trueid-ipc/                      JSON-lines protocol used by inbound adapters
```

Driving adapters call `TrueIdApp` methods. They never construct V4L or ONNX types. Outbound adapters implement `trueid_core::ports`. Core has no camera, ONNX, filesystem, or YAML dependencies.

## Runtime contracts

- **Single instance:** flock on `$runtime_dir/daemon.lock`.
- **Socket:** path from `TRUEID_SOCKET` or `ipc.socket_path`; mode from `ipc.socket_mode` (default `0660`).
- **AuthZ:** `SO_PEERCRED` — root may act for any uid; other peers only for their own uid. Ping is open to anyone who can connect.
- **Concurrency:** one thread per IPC connection; camera sessions return `busy` when exclusive.
- **Mocks:** any `development.*` / `camera.mock` flag requires `TRUEID_ALLOW_MOCKS=1`.
- **IPC v4:** progress lines, then a final response. Application errors use a stable `code`. A method-specific failure is `sample_rejected` with the method code in `detail`.
- **Pipeline token:** each enrollment stores the method's pipeline id (embedder id includes a content hash of the ONNX weights). A model or sensor change that changes the token refuses verify until that method is enrolled again.
- **Fail-fast boot:** config validation, model file presence, embedder probe inference, and one camera smoke frame happen before the socket is bound.

## Where to add something

| I want to… | Go here |
| --- | --- |
| Change match / enroll / verify rules | `trueid-core/src/application/` |
| Add a domain type | `trueid-core/src/domain/` |
| Add a capability the app needs from the outside | new trait in `trueid-core/src/ports/` **and** an impl under `trueid-daemon/src/adapters/outbound/` |
| Swap YuNet, V4L, disk, matcher | `trueid-daemon/src/adapters/outbound/<port>/` |
| Change the Unix protocol | `trueid-ipc` **and** `trueid-daemon/src/adapters/inbound/ipc.rs` |
| Change CLI or PAM | `trueid-ctl` / `trueid-pam` |
| Wire a different impl | `trueid-daemon/src/composition.rs` |
| Change config keys | `trueid-daemon/src/config.rs` + `config/config.yaml` |

## Verify flow

1. Resolve method (request or daemon default).
2. Load that method's `EnrollmentRecord` and check the pipeline token.
3. Call `BiometricAuthenticator::verify`. Face runs detect → align → pose → liveness → embed, then quorum match.
4. Return accepted / rejected.

```mermaid
sequenceDiagram
    Client->>IPC: verify
    IPC->>App: verify_with(method)
    App->>Store: load EnrollmentRecord
    App->>Method: verify(record)
    Method-->>App: accepted
    App-->>IPC: result
```
