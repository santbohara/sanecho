# Sanecho: plan

A small, secure desktop tool for Linux that sends TCP, UDP and TLS requests and
logs the responses. Written in Rust.

## Scope

| Version | Contents |
| --- | --- |
| **0.1** | TCP, UDP and TLS requests as ASCII, text, hex or ISO 8583. Responses, a log and saved sessions. `.deb`, `.rpm`, `.AppImage`, `.tar.gz` for x86_64 |
| **0.2** | TLS options, open connections, a simple listener, log export and fuzz tests |
| **0.3** | Command line (`sanecho send`, `sanecho listen`), export to Wireshark (`.pcapng`), ARM64 packages |
| **Later, if wanted** | UDP multicast, DTLS, HTTP requests, Wake-on-LAN, subnet calculator |
| **Left out, to stay small** | Repeated sending, placeholders, loading content from a file, choosing the local port, UDP broadcast, ALPN, reply rules, a log file, folders for sessions, a system-call filter |
| **Never** | Cloud, accounts, sync, telemetry, update checks, donation or social links |

## Code rules

- Simple and clean. Every feature is visible in the interface and in this document; nothing runs in the background that is not listed here.
- Comments only where the code cannot say it.
- Commit messages and documents describe the application and nothing else.

## Budgets

CI measures the sizes and fails a build that exceeds them.

| | Target | Measured |
| --- | --- | --- |
| Executable | 16 MB or less | 15.94 MB |
| Each package | 8 MB or less | 5.9 to 7.9 MB |
| Memory with an empty log | 45 MB or less | 29 MB |
| Memory with a full log | 90 MB or less | not measured yet |
| CPU while idle | about 0% | 0% |

## Features in 0.1

**Send**

- Protocol, host and port.
- Payload as strict ASCII, UTF-8 text (both with `\n`, `\r`, `\t`, `\x1F`) or hex. Changing the format rewrites what was typed.
- Wait for a response for as long as you choose, or not at all.

**Sessions**

- Save the details of a request by name, then open, change, rename, duplicate or delete them from the list on the left.
- The details that were in the form when the window closed come back at the next start.
- Unsaved changes are never lost silently: opening another session asks first. A deleted session leaves nothing behind in the form.
- Two open windows do not undo each other's saved sessions, and a damaged file is reported, not overwritten.

**ISO 8583 messages**

- Another way to write a request, beside ASCII, text and hex: a message type and a list of numbered fields, each with its name.
- Sanecho calculates the bitmaps and the length in front of the message: none, 4 ASCII digits or 2 bytes.
- Fields are ASCII, as in ISO 8583:1987. Each value is checked against the length and type its field allows before sending. The length of a field can be changed for one session, for sending and for reading.
- Date, time, trace number and reference fields can fill themselves in from the local clock at the moment of sending.
- A complete ASCII message can be pasted in and is split into fields.
- Responses are split into the same named fields, with the meaning of the response code. How their length is written is recognised, not assumed. A damaged message is shown up to the point where it stops making sense.
- Card number, track data, PIN block and chip data are masked in the window and in anything copied from it until you choose to show them. They are only saved in a session after asking.

**TLS**

- TLS 1.2 and 1.3, using the system's trusted certificates. The check can be turned off for a request, and the log then says so.
- Shows the negotiated version and cipher, and explains failures in plain words.

**Request and response log**

- Every request gets a number. Its response is stored with it, so the two are never guessed from the order of lines.
- Each record keeps the start time in milliseconds, protocol, local and remote address, the exact bytes sent and received, their sizes, the time to the first response, the total time, and the result: answered, no response, or failed with the reason.
- Connection events belong to their record: connected, TLS version and cipher, sent, received, closed.
- Filter by content, address and protocol. Newest first. Clear.
- Request and response side by side, as ASCII, text, a hex dump or ISO 8583. Copy either, or put the request back in the form.
- Kept in memory, up to 10,000 records or 32 MB, oldest dropped first.

## Features in 0.2

In this order, the most useful first:

1. **TLS options.** A CA file, a client certificate and key, and the server name (SNI). Private keys are read from the path you give and never copied or logged.
2. **Open connections.** Send several requests over one connection, for hosts that expect a sign-on first.
3. **A simple listener.** TCP, UDP or TLS, replying with nothing, an echo or a fixed payload. Off at start, on `127.0.0.1` by default, and clearly marked when it is open to the network. Its TLS key is generated and stays in memory.
4. **Export.** The log to one file format, with request and response together and card data masked unless it is shown.
5. **Fuzz tests** for everything that reads outside data, starting with ISO 8583 responses.

## Interface

![The main window](screenshots/light.png)

- Amber always means sent and teal always means received: in the log, the panels and the numbers.
- Each log row draws the exchange as a line from the request to its echo. The slower the response, the further away it is.
- Light, dark or system theme. Monospace payloads. The request and the response can be resized, and the log minimized or maximized.
- Direction and status use a word or icon as well as colour.
- Everything works from the keyboard: `Ctrl+Enter` send, `Ctrl+S` save, `Ctrl+N` new, `Ctrl+F` filter, `Ctrl+L` clear.
- Screen reader support through Slint's accessibility layer.

## Security

**Network**

- The only connections are the ones you start. There is no other network code.
- Limits on the size of a response and the time spent reading it, so a hostile peer cannot fill memory.

**Data**

- Sessions are kept unencrypted in a file only you can read (`0600`, in a folder with `0700`).
- Card data in ISO 8583 fields is left out of that file unless you agree to save it. This includes the details kept for the next start.
- Traffic stays in memory and is gone when the window closes.
- Received data is treated as hostile: control and text-direction characters are shown as symbols, never acted on.

**Process**

- Does not need root. Packages set no special permissions.
- Starts no other program, except your browser if you click the Slint logo in the About window.
- Drawing is done in software, so no graphics driver is loaded.
- `unsafe` code is forbidden in the library, which handles network data and files.
- It talks to the desktop only for its window, clipboard and accessibility.

**Supply chain**

- `Cargo.lock` is enforced, and `cargo-deny` checks known vulnerabilities, licences and sources on every push and weekly.
- GitHub Actions are pinned to exact commits, and packaging tools to versions with checksums.
- The licences of the included libraries are collected when packages are built. The build fails if one is missing.
- Releases have `SHA256SUMS.txt` and GitHub build attestations, so anyone can check where a file was built.

## Architecture

One package with two parts:

| Part | Contents |
| --- | --- |
| Library (`src/lib.rs`) | Connections, TLS, payload conversion, ISO 8583, log, sessions, menu entry. No interface code, so all of it can be tested alone |
| Program (`src/main.rs`, `ui/`) | Slint window, and the link between it and the library |

- Each request runs on its own short-lived thread, so the window never freezes. There is no async runtime.
- The log is the only thing the threads share.

| Need | Choice | Why |
| --- | --- | --- |
| Interface | Slint 1.19, software renderer | Low memory, same look on every distribution, works on Wayland and X11 |
| TLS | rustls with aws-lc-rs | Memory-safe TLS. Its other backend, ring, is now marked deprecated |
| Trusted certificates | rustls-native-certs | Uses what your system trusts |

## Packages and CI

`ci.yml` checks every push. `release.yml` publishes a release for every `v*`
tag, with notes from `CHANGELOG.md`. Both use the scripts in `packaging/linux`,
which also run locally.

| Choice | Why |
| --- | --- |
| Built inside an AlmaLinux 8 container | Its old glibc keeps one build working on older and newer distributions. A fully static build is not possible, because the interface loads the Wayland and X11 libraries while running |
| Actions pinned to commits, tools to versions and checksums | A moved tag cannot change the build |
| `.deb` and `.rpm` installed in clean containers, and the window opened on a virtual display | Finds missing libraries before users do |
| Checksums and build attestations | Proof of origin |

Tested on Ubuntu 22.04, Debian 13, AlmaLinux 8 and Fedora 45.

## Milestones

1. **Done: foundations.** Project, CI and all four packages.
2. **Done: sending.** TCP, UDP and TLS requests, the request and response log, sessions and the main window.
3. **Done: ISO 8583 messages.** Fields, clock values, decoded responses and hidden card data.
4. **0.1.0.** Licence notices of the included libraries, README, release.
5. **0.2.** The features above, in their order. The size budget needs a new look first, as little of it is left.

## Known limits

- **ISO 8583:** only ASCII messages with hex bitmaps. Binary, BCD and EBCDIC fields are not supported.
- **Clock values:** trace and reference numbers come from the time, so two requests in the same second share them.
- **Card data:** it is recognised by field number. In a request written as ASCII, text or hex, and in a response that is not ISO 8583, it is not hidden.
- **Old TLS:** rustls does not support TLS 1.0 or 1.1, so very old devices cannot be tested. Adding it would mean linking OpenSSL.
- **Crashes:** if Sanecho crashes, the system may keep a copy of its memory (a core dump), including what was sent and received.
- **Slint credit:** its free licence requires a "Made with Slint" credit, in the About window or on the download page.

## Licence

"All rights reserved". The repository is public, so people can read the code
but have no right to reuse it.
