<p align="center"><img src="assets/logo.svg" width="96" alt="Sanecho logo"></p>

<h1 align="center">Sanecho</h1>

<p align="center">Send TCP, UDP and TLS requests on Linux, and log the responses.</p>

<p align="center"><img src="docs/screenshots/light.png" width="820" alt="A saved session, its response and the log"></p>

Sanecho is in early development. The [plan](docs/PLAN.md) lists what is coming.

> [!WARNING]
> **Use at your own risk.** This is a personal project. I do not guarantee the
> security or correctness of anything you send or receive with it, and I am not
> responsible for any loss or damage. Do not rely on it to protect sensitive or
> real card data.

## Install

Download from the releases page.

| Distribution | Command |
| --- | --- |
| Debian, Ubuntu, Mint | `sudo apt install ./sanecho-<version>-linux-x86_64.deb` |
| Fedora, RHEL, AlmaLinux | `sudo dnf install ./sanecho-<version>-linux-x86_64.rpm` |
| Any | `chmod +x sanecho-<version>-linux-x86_64.AppImage`, then run it |
| Any | unpack the `.tar.gz` and put `sanecho` somewhere on your `PATH` |

Check downloads against `SHA256SUMS.txt`.

The AppImage and the `.tar.gz` do not install anything, so your desktop does not
know their logo. To add it, open **About Sanecho** and choose **Add to the
applications menu**. The same button removes the entry again.

## Use

Choose TCP, UDP or TLS, enter a host and port, write what to send and press
**Send**. Choose how to write the request:

- **ASCII** sends one byte for each character and refuses anything that is not ASCII.
- **Text** accepts any character and sends it as UTF-8.
- **Hex** takes bytes, such as `48 65 6C 6C 6F`.
- **ISO 8583** takes a message type and a list of fields.

In ASCII and text, write `\r`, `\n`, `\t` or `\x1F` for special characters, and
`\\` for a backslash. Responses show them the same way.

### ISO 8583

<p align="center"><img src="docs/screenshots/iso8583.png" width="820" alt="A withdrawal request split into fields, and its response"></p>

Messages follow ISO 8583:1987 in ASCII, with the bitmaps written as hex digits.
A new message is an echo test. Add fields by number, from 2 to 128; Sanecho
checks each value and works out the bitmaps (fields 1 and 65) and the length in
front.

- The pencil beside a field changes its length: **Fixed**, or **LLVAR** or
  **LLLVAR** with 2 or 3 digits in front. Such a field takes any characters. Your
  lengths are saved with the session and are used to read its responses too.
- **Auto** fills fields 7, 11, 12, 13 and 37 from the local clock when you send.
  Fields 11 and 37 repeat if you send twice within a second.
- To use a message you already have, paste it as ASCII and choose **ISO 8583**.
- The length in front of a response is recognised by itself: none, 4 digits or
  2 bytes.
- Card numbers, track data, PIN blocks and chip data are hidden. The eye beside a
  field shows that one, and **Show card data** shows all of them. Sanecho asks
  before saving them in a session.
- Content written as ASCII, text or hex is always shown and saved as it is, even
  if it contains card data.

### Responses, sessions and the log

Sanecho waits as long as you choose for the first response. A response is
complete when the other side closes the connection or sends nothing for 250 ms.
Reading stops at 4 MB or after 60 seconds.

Type a session name and press **Save** to keep the details. Choose the session
on the left to use them again, or point at it to rename, duplicate or delete it.
Whatever was in the form when you closed Sanecho is there when you open it again.

In the log, amber is what you sent and teal is what came back. The line between
them grows with the time to the first response. Select a request to see its
response, the bytes that were sent, and each step of the connection. The button
at the end of a row shows the request and the response beside each other.

Drag the handle between the request and the response to resize them, or
double-click it to make them equal. The buttons in the corner of the log minimize
and maximize it.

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

Every package has the licences of the software it includes, in
`THIRD-PARTY-LICENSES.txt`. The `.deb` installs it in `/usr/share/doc/sanecho`
and the `.rpm` in `/usr/share/licenses/sanecho`. To take it out of the AppImage,
run it with `--appimage-extract` and look in `squashfs-root/usr/share/doc/sanecho`.
