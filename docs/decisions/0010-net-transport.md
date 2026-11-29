# ADR-0010: Net transport: renet and renetcode over UDP, WebSocket on the web

- Status: accepted
- Date: 2026-11-29
- Issue: #144

## Context

`exitium_net` (spec: [net-server.md](../specs/net-server.md)) needs one transport story for a native client, a native or headless server and a browser client. The forces:

- **The web has no UDP.** A browser can open a WebSocket (TCP, through a proxy that terminates TLS), a WebTransport session (QUIC and HTTP/3) or a WebRTC data channel. Chrome is the only tested browser (roadmap, "Still out").
- **Stable Rust, wasm in CI.** The client half must build for `wasm32-unknown-unknown` (`cargo build --workspace --target wasm32-unknown-unknown`). The server crate may be native only.
- **No async runtime in the game.** The game process is single-main-thread with a worker pool. `tokio` is a native-tools dependency (MCP, editor, backend), not something every client links.
- **Security is a high-risk area.** A connection must be authenticated before the server spends memory on it, and a stolen packet must not replay. We do not want to write our own handshake and cipher framing.
- **Readable by a basic-level Rust reviewer**, a small dependency tree, permissive licences only ([ADR-0003](0003-mit-license.md)).
- **Stateless, horizontally scalable servers.** A matchmaker hands out an address and a short-lived token. The server keeps no durable state.

Facts, checked on 2026-11-29 on crates.io (licence, newest version, direct dependencies) and by building a scratch crate for `wasm32-unknown-unknown`:

| Crate | Version | Licence | Direct dependencies (normal) | Notes |
|---|---|---|---|---|
| `renet` | 2.0.1 | MIT OR Apache-2.0 | `bytes`, `log`, `octets` (BSD-2-Clause) | Channels (unreliable, reliable ordered, reliable unordered), slicing of large messages on both unreliable and reliable channels, RTT and loss stats, ack handling. **No sockets, no `Instant`**: `update(Duration)`, `process_packet_from(bytes, client)`, `get_packets_to_send(client)`, so any transport can drive it. Updated 2026-10-30. |
| `renetcode` | 2.0.0 | MIT OR Apache-2.0 | `chacha20poly1305` 0.10, `log` | The netcode.io protocol: connect tokens, ChaCha20-Poly1305 per packet, replay protection. Its docs list the attacks it covers: zombie clients, man in the middle, DDoS amplification and packet replay. Packets are at most 1400 bytes (`NETCODE_MAX_PACKET_BYTES`). `NetcodeServer` and `NetcodeClient` are state machines over `(SocketAddr, &mut [u8])`. |
| `renet_netcode` | 2.0.1 | MIT OR Apache-2.0 | `renet`, `renetcode`, `log` | About 300 lines gluing the two to `std::net::UdpSocket`. |
| `quinn` | 0.11.12 | MIT OR Apache-2.0 | `tokio` or another runtime, `rustls`, a crypto provider | QUIC. Needs an async runtime and TLS certificates. |
| `wtransport` | 0.7.2 | MIT OR Apache-2.0 | `tokio`, `quinn`-family, `rustls` | WebTransport server and native client. No wasm client: the browser side is `web_sys::WebTransport`. |
| `tungstenite` | 0.30.0 | MIT OR Apache-2.0 | `bytes`, `log`, `rand`, `thiserror`; with `handshake`: `data-encoding`, `http`, `httparse`, `sha1` | Synchronous WebSocket protocol over any `Read + Write`. Needs a socket, so it is native only. The browser side is `web_sys::WebSocket`. |
| `renet2` | 1.0.1 | MIT OR Apache-2.0 | | A fork of renet with WebTransport and WebSocket transports. One maintainer, 27k downloads, last release 2026-11-15. |

Probe result: `renet` plus `renetcode` build for `wasm32-unknown-unknown` **only** when `getrandom` 0.2 has its `js` feature. `chacha20poly1305` 0.10 enables `getrandom` through its default features, and `getrandom` 0.2 refuses the target without `js`. With the feature on, `cargo check` passes.

## Decision

1. **Native transport: UDP datagrams driven by `renet` and `renetcode`.** `exitium_net` uses `RenetServer`, `RenetClient`, `NetcodeServer` and `NetcodeClient` as transport-free state machines. It does **not** use `renet_netcode`. `exitium_net` owns a thin `DatagramIo` trait (receive one datagram with its peer, send one datagram to a peer) and one driver that connects the four state machines to any `DatagramIo`, so the glue exists once for UDP, WebSocket and the in-process loopback.
2. **Web transport: WebSocket, one binary message per netcode datagram.** The browser client is `web_sys::WebSocket` (stable web-sys API, no unstable cfg). The server side and native tests use `tungstenite` 0.30 with `default-features = false, features = ["handshake"]`. TLS is not linked: a reverse proxy terminates it and the browser connects to `wss://`. WebSocket peers are keyed in `NetcodeServer` by a synthetic IPv6 address, so they cannot collide with a UDP peer. The same connect token works on both transports.
3. **One server accepts both** and feeds one `RenetServer`, so every replication and prediction rule is the same for a native and a web client. Only the channel guarantees differ on the web (TCP: ordered and reliable, so "unreliable" snapshots can be late but not lost).
4. **Authentication is the netcode connect token.** The backend (or a dev tool) signs a token with a 32-byte private key shared with the server. An `Unsecure` mode exists behind the `unsecure` cargo feature, off by default, for local development and tests.
5. **WebTransport is the planned third `DatagramIo`**, not part of the MVP. It would remove the TCP head-of-line blocking for web clients. It needs HTTP/3 hosting and a certificate story that the MVP does not have, and `quinn`-family crates need an async runtime in the server.
6. **No `renet` or `renetcode` type appears in a public API of `exitium_net`.** The crate exposes its own `Channel`, `ClientId`, `ConnectionState` and `NetError`. Replacing the library later is then a change inside `exitium_net/src/conn/`, not a game-facing break.

## Alternatives considered

- **`quinn` on native and WebTransport (`wtransport` on the server, `web_sys::WebTransport` in the browser).** One encrypted stack, datagrams plus streams, no TCP blocking on the web. Rejected for the MVP: it needs `tokio` in every server and client, certificate management for each ephemeral game server (WebTransport needs a trusted certificate or `serverCertificateHashes`), HTTP/3 support in the hosting path (rare in game hosting and reverse proxies), and a large `rustls` and crypto-provider tree that includes C or assembly on Windows. It stays the best later web transport, behind the same `DatagramIo`.
- **`renet_netcode` as it is, WebSocket added separately.** It saves 300 lines now, but its socket glue cannot serve a WebSocket peer, so the connection logic would exist twice and drift.
- **`renet2` (a renet fork with built-in WebTransport and WebSocket).** It would cut the web work, but it is a smaller project (one maintainer, shorter history), and its web transports bring `wtransport`, `tokio` and `rustls` into the tree. `renet` is the upstream with the larger user base.
- **`laminar` or `naia`.** `laminar` has no connection security. `naia` is a full replication framework with its own entity model, which would duplicate reflection (design rule 2) and the command bus.
- **A reliability layer and handshake written by us over `std::net::UdpSocket`.** Fewer dependencies, but acknowledgements, fragmentation, congestion limits and an authenticated handshake are exactly where homegrown netcode fails. It is also a large high-risk review surface.
- **WebRTC data channels (matchbox).** Real unreliable delivery in the browser, but signalling servers, STUN and TURN make hosting and testing heavy, and there is no mature stable-Rust server side for a dedicated server.
- **`tokio-tungstenite` for the server.** It would bring `tokio` into `exitium_net`, which also builds for the web. `tungstenite` on one I/O thread fits the 64-connection MVP limit.

## Consequences

- Native clients get UDP with real unreliable delivery. Web clients get ordered, reliable delivery of everything, so a lost TCP segment delays the next snapshots (head-of-line blocking). Interpolation hides that at the default 100 ms delay on a normal link. The spec's test plan measures it under a conditioned link.
- Dependencies added at intake 3: `renet`, `renetcode`, `tungstenite` (native), `getrandom` 0.2 with `js` (wasm only), and, from the server spec, `ctrlc`. `renetcode` pins `chacha20poly1305` 0.10, so the lock may hold two RustCrypto generations if the save spec picks 0.11 (`cargo deny` reports multiple versions as a warning, `deny.toml` `multiple-versions = "warn"`). `octets` is BSD-2-Clause, already in the `deny.toml` allow list, so no exception is needed.
- The browser must reach a `wss://` endpoint with a certificate from a trusted authority (an itch.io page is `https`, and browsers block `ws://` from it). The server speaks plain WebSocket and expects a TLS-terminating proxy. The server spec documents it.
- `renet` has one main maintainer. The mitigation is decision 6 and the small surface: channels, `update`, `process_packet`, `get_packets_to_send` and the stats getters.
- Follow-ups: a WebTransport `DatagramIo`, optional in-process TLS, and a socket poller (`mio`) that replaces the WebSocket I/O thread's 1 ms idle sleep. The spec lists them as open questions.
