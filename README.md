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

Everything can be done with a keyboard, a controller or a mouse alone. F1, a press of the right stick,
or *Keys and buttons* in the settings shows this list in the app.

| | Keyboard | Controller |
| --- | --- | --- |
| Move, open, back | arrows, Enter, Esc | D-pad or left stick, A, B |
| Back, forward | Alt + left, Alt + right | |
| Menu of a title | Menu key or Shift+F10 | X |
| Search | `/` or Ctrl+F | Y |
| Settings | Ctrl+, | |
| The place before or after in the rail | | LB, RB |
| Move faster | | right stick |
| Refresh | F5 | |
| Full screen | F11 anywhere, `F` in the player | View |

| In the player | Keyboard | Controller |
| --- | --- | --- |
| Play or pause | Space or `K` | Menu |
| Back or forward | `J`, `L`, or left and right | LT, RT, or right stick |
| To the start, to a tenth | Home, `0` to `9` | |
| Chapter back, on; with live TV, channel | Page Up, Page Down | LB, RB |
| Volume, mute | `+`, `-`, `M` | right stick, press the left one |
| Next audio track, next subtitles | `A`, `S` | Y, X |
| Subtitles earlier, later | `G`, `H` | |
| Skip the intro, next, previous | `I`, `N`, `P` | |
| Slower, faster | `<`, `>` | |
| Queue, watch together | `Q`, `T` | |
| Picture shape, playback details | `Z`, `D` | |

| With photos and books | Keyboard | Controller |
| --- | --- | --- |
| Next, previous | arrows, Page Up, Page Down | D-pad |
| Larger, smaller | `+`, `-` | RT, LT |
| Slideshow (photos) | Space | Menu |
| Move an enlarged picture, scroll a book | arrows | right stick |
| Next, previous chapter | `N`, `P` | RB, LB |

What has no button of its own is among the controls on screen: arrow or D-pad down, then pick. While
an intro or the credits play, Enter or A takes the offer to skip them. A on a text field opens a
keyboard on screen.

With a mouse, the right button opens a title's menu, the side buttons go back and forward, and the
arrows above a row move along it, as does Shift with the wheel. In the player, a click pauses, a
double click fills the screen and the wheel changes the volume. The button beside a text field opens the
keyboard on screen.

## What is in it

Films, series, music, live television and recordings, photos, and books, with collections, playlists,
watching together, and controlling other devices.

Books in EPUB, PDF and CBZ open in the app. CBR, CB7, MOBI and AZW do not. Reading needs an account
that may have files, which is a setting of the server.

Accounts that run the server have a dashboard: what is going on, users, libraries, tasks, plugins,
devices, keys, the server's settings, and its logs. Settings of a plugin that are more than a switch, a
number or a line of text are changed on the server's own page in a browser.

The interface is in English, and ready for other languages: each is one file, and
[`crates/jellyvision-ui/lang`](crates/jellyvision-ui/lang/README.md) says how to add it. The setting for
it shows up with the first one.

## How it is put together

| Crate | What it does |
| --- | --- |
| `jellyvision-api` | Typed client for the parts of the Jellyfin API in use |
| `jellyvision-cache` | SQLite store with full-text search, changes-only sync, artwork on disk |
| `jellyvision-books` | Reads EPUB, CBZ and PDF files |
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
