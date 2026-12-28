<p align="center"><img src="assets/logo.svg" width="96" alt="Sanecho logo"></p>

<h1 align="center">Sanecho</h1>

<p align="center">Send, receive and log TCP, UDP and TLS traffic on Linux.</p>

<p align="center"><img src="docs/screenshots/light.png" width="820" alt="A saved session, its response and the log"></p>

Sanecho is in early development. The [plan](docs/PLAN.md) lists what is coming.

## Install

Download from the releases page.

| Distribution | Command |
| --- | --- |
| Debian, Ubuntu, Mint | `sudo apt install ./sanecho-<version>-linux-x86_64.deb` |
| Fedora, RHEL, AlmaLinux | `sudo dnf install ./sanecho-<version>-linux-x86_64.rpm` |
| Any | `chmod +x sanecho-<version>-linux-x86_64.AppImage`, then run it |
| Any | unpack the `.tar.gz` and put `sanecho` somewhere on your `PATH` |

Check downloads against `SHA256SUMS.txt`.

## Use

Choose TCP, UDP or TLS, enter a host and port, write what to send and press
**Send**. Choose how to write the request:

- **ASCII** sends one byte for each character and refuses anything that is not ASCII.
- **Text** accepts any character and sends it as UTF-8.
- **Hex** takes bytes, such as `48 65 6C 6C 6F`.

In ASCII and text, write `\r`, `\n`, `\t` or `\x1F` for special characters, and
`\\` for a backslash. Responses show them the same way.

Sanecho waits as long as you choose for the first response. A response is
complete when the other side closes the connection or sends nothing for 250 ms.
Reading stops at 4 MB or after 60 seconds.

Type a session name and press **Save** to keep the details. Choose the session
on the left to use them again. Whatever was in the form when you closed Sanecho
is there when you open it again.

In the log, amber is what you sent and teal is what came back. The line between
them grows with the time to the first response. Select a request to see its
response, the bytes that were sent, and each step of the connection.

| Key | Action |
| --- | --- |
| Ctrl+Enter | Send |
| Ctrl+S | Save the session |
| Ctrl+N | New session |
| Ctrl+F | Filter the log |
| Ctrl+L | Clear the log |

## Privacy

Sanecho connects only where you tell it to. It has no accounts, sync, telemetry
or update checks.

The log is kept in memory, up to 10,000 requests or 32 MB, and is gone when you
close the window. Sessions, including what they send, are kept unencrypted in
`~/.config/sanecho/sessions.json`, which only your user can read. Do not save
passwords in them.

## Build

With Rust and the fontconfig development package installed:

```bash
cargo build --release
```

To build every package into `dist/`, with podman installed:

```bash
bash packaging/linux/build.sh
```

## Release

Set the version in `Cargo.toml`, run `cargo build` so `Cargo.lock` follows, add
a section for it to `CHANGELOG.md`, commit, then push a matching tag such as
`v0.1.0`.

## License

See [LICENSE](LICENSE). The interface is made with [Slint](https://slint.dev).
The fixed-width font is Source Code Pro, under the
[SIL Open Font License](assets/fonts/SourceCodePro-LICENSE.txt).
