# JellyVision

A native [Jellyfin](https://jellyfin.org) client in Rust, drawn on the GPU with
[Rune](https://github.com/anomalyco/rune) and playing through libmpv. No web view.

What you have opened once is stored on your computer, so pages appear at once and the server is
only asked for what changed.

## Running it

You need a current stable Rust, and libmpv 2 (mpv 0.35 or newer) for playback. Everything else
works without it.

```
cargo run --release -p jellyvision
```

libmpv is looked for in this order:

1. the file named by `JELLYVISION_LIBMPV`
2. next to the program (`libmpv-2.dll`, `libmpv.2.dylib`, `libmpv.so.2`)
3. on Windows, in the folders of mpv and Jellyfin Media Player; elsewhere, where the system keeps libraries

`JELLYVISION_DATA` names a folder to keep settings and cache in, in place of the system's usual ones.
The sign-in token is never in either: it lives in Windows Credential Manager, the macOS keychain or
the Secret Service.

## Getting around

| | Keyboard | Controller |
| --- | --- | --- |
| Move, open, back | arrows, Enter, Esc | D-pad or left stick, A, B |
| Search | `/` or Ctrl+F | Y |
| Play or pause | Space or `K` | Start |
| Back or forward | `J`, `L`, or left and right | LT, RT |
| Chapter back, on; with live TV, channel | Page Up, Page Down | LB, RB |
| Volume, mute | `+`, `-`, `M` | |
| Next audio track, next subtitles | `A`, `S` | |
| Subtitles earlier, later | `G`, `H` | |
| Skip the intro, next, previous | `I`, `N`, `P` | |
| Full screen | `F` in the player, F11 anywhere | |

## How it is put together

| Crate | What it does |
| --- | --- |
| `jellyvision-api` | Typed client for the parts of the Jellyfin API in use |
| `jellyvision-cache` | SQLite store with full-text search, changes-only sync, artwork on disk |
| `jellyvision-core` | Settings and the background engine: the interface sends it `Command`s and picks up `Event`s |
| `jellyvision-player` | The `Player` trait, and libmpv behind it |
| `jellyvision-ui` | Pages, themes, navigation |
| `jellyvision` | The program: folders, credential store, controllers |
| `jellyvision-testserver` | A made-up Jellyfin server for tests and previews |

- **The interface thread never waits.** Network, database and picture decoding run elsewhere, and
  leaving a page cancels what it had asked for.
- **Media goes through a relay on this computer** (`jellyvision-core/src/relay.rs`). It adds the
  token and checks the server's certificate and host name, so libmpv never sees the token and
  addresses never contain it.
- **One line to the server stays open** for news, orders from other devices, and groups watching
  together. In a group the server only says who should do what at which moment; keeping to it is up
  to each device (`jellyvision-ui/src/together.rs`).
- **On Windows video stays on the graphics card.** On macOS and Linux it is copied through memory
  for now, which costs more at 4K.

## Working on it

```
cargo test --workspace
cargo clippy --workspace --all-targets
```

The player's tests need libmpv, and play without sound or a window. One test needs the internet:
`cargo test -p jellyvision-core -- --ignored`.

To try the program without a Jellyfin server, start the made-up one and sign in to
`http://127.0.0.1:8097` as `demo` with the password `demo`:

```
cargo run -p jellyvision-testserver
```

To look at a page without opening a window:

```
cargo run -p jellyvision-ui --example preview -- --realtime --snap home.png --at 4
```

Rune is pinned to one revision in `Cargo.toml`. It is still changing, so run the tests after
moving it.
