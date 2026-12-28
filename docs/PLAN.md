# Sanecho: plan

A small, secure desktop tool for Linux that sends, receives and logs TCP, UDP
and TLS traffic. Written in Rust.

## Scope

| Version | Contents |
| --- | --- |
| **0.1** | TCP, UDP and TLS, sending and listening. Saved requests, live connections, auto-reply, traffic log, export. `.deb`, `.rpm`, `.AppImage`, `.tar.gz` for x86_64 |
| **0.2** | Command line (`sanecho send`, `sanecho listen`), export to Wireshark (`.pcapng`), ARM64 packages |
| **Later, if wanted** | UDP multicast, DTLS, HTTP requests, Wake-on-LAN, subnet calculator |
| **Never** | Cloud, accounts, sync, telemetry, update checks, donation or social links |

## Code rules

- Simple and clean. Every feature is visible in the interface and in this document; nothing runs in the background that is not listed here.
- Comments only where the code cannot say it.
- Commit messages and documents describe the application and nothing else.

## Budgets

CI measures the sizes and fails a build that exceeds them.

| | Target | Measured |
| --- | --- | --- |
| Executable | 16 MB or less | 15.99 MB |
| Each package | 8 MB or less | 5.8 to 7.8 MB |
| Memory with an empty log | 45 MB or less | 29 MB |
| Memory with a full log | 90 MB or less | not measured yet |
| CPU while idle | about 0% | 0% |

## Features in 0.1

**Send**

- Protocol, host, port, and optional local port.
- Payload as strict ASCII, UTF-8 text (both with `\n`, `\r`, `\t`, `\x1F`) or hex, kept in step. Load from a file.
- Send once, or repeat with an interval and a count.
- Wait for a reply with a timeout, or keep the connection open and continue the conversation.
- Placeholders filled in when sending: `{{date}}`, `{{time}}`, `{{unixtime}}`, `{{random}}`, `{{uuid}}`, `{{counter}}`.

**Sessions**

- Save the details of a request by name, then open, change, rename, duplicate or delete them from the list on the left.
- The details that were in the form when the window closed come back at the next start.
- Unsaved changes are never lost silently: opening another session asks first. A deleted session leaves nothing behind in the form.
- Two open windows do not undo each other's saved sessions, and a damaged file is reported, not overwritten.
- Search and folders for longer lists.

**ISO 8583 messages**

- Another way to write a request, beside ASCII, text and hex: a message type and a list of numbered fields, each with its name.
- Sanecho calculates the bitmaps and the length in front of the message: none, 4 ASCII digits or 2 bytes.
- Fields are ASCII, as in ISO 8583:1987. Each value is checked against the length and type its field allows before sending. The length of a field can be changed for one session, for sending and for reading.
- Date, time, trace number and reference fields can fill themselves in from the local clock at the moment of sending.
- A complete ASCII message can be pasted in and is split into fields.
- Responses are split into the same named fields, with the meaning of the response code. How their length is written is recognised, not assumed. A damaged message is shown up to the point where it stops making sense.
- Card number, track data, PIN block and chip data are masked in the window and in anything copied or exported until you choose to show them. They are only saved in a session after asking.

**TLS**

- TLS 1.2 and 1.3, using the system's trusted certificates or a CA file you choose.
- Client certificate and key, server name (SNI) and ALPN.
- Shows the negotiated version, cipher and certificate chain, and explains failures in plain words.

**Listen**

- Several TCP, UDP and TLS listeners at once, each started and stopped on its own.
- Reply with nothing, an echo, a fixed payload, or the first matching rule (contains, equals, starts with; ASCII, text or hex).
- See connected clients, send to one, or disconnect it.

**Request and response log**

- Every request gets a number. Its responses are stored with it, so the two are never guessed from the order of lines.
- Each record keeps the start time in milliseconds, protocol, local and remote address, the exact bytes sent and received, their sizes, the time to the first response, the total time, and the result: answered, no response, or failed with the reason.
- Listeners are logged the same way: what arrived, from whom, and the reply that was sent.
- Connection events belong to their record: name lookup, connected, TLS version and cipher, closed.
- Filter by text, protocol, result and address. Pause, clear, follow the newest.
- Details pane with request and response side by side, as ASCII, text or a hex dump; copy either, or send the request again.
- Kept in memory, up to 10,000 records or 32 MB, oldest dropped first.
- Optional log file: one JSON record per line, readable only by you, with a size limit and rotation. Off until you turn it on.

**Export**

- CSV, JSON and plain text, for all records, the filtered ones or a selection. Request and response stay together.
- Payloads as text, hex or Base64, so binary data survives.
- CSV cells that a spreadsheet could run as a formula are made safe.

## Interface

![The main window](screenshots/light.png)

- Amber always means sent and teal always means received: in the log, the panels and the numbers.
- Each log row draws the exchange as a line from the request to its echo. The slower the response, the further away it is.
- Light, dark or system theme. Monospace payloads. Panes can be resized or hidden.
- Direction and status use a word or icon as well as colour.
- Everything works from the keyboard: `Ctrl+Enter` send, `Ctrl+S` save, `Ctrl+F` filter, `Ctrl+L` clear, `Ctrl+E` export.
- Screen reader support through Slint's accessibility layer.

## Security

**Network**

- The only connections are the ones you start. There is no other network code.
- Listeners are off at start, are not restarted automatically, and use `127.0.0.1` by default. One that is open to the network says so in the status bar.
- Limits on connections, message size and buffers, so a hostile peer cannot fill memory.
- UDP broadcast needs a confirmation.

**Data**

- Sessions are kept unencrypted in a file only you can read (`0600`, in a folder with `0700`).
- Card data in ISO 8583 fields is left out of that file unless you agree to save it. This includes the details kept for the next start.
- Traffic stays in memory unless you export it or turn on the log file.
- Private keys are read from the path you give and never copied or logged. The generated listener key stays in memory for that run.
- Received data is treated as hostile: control and text-direction characters are shown as symbols, never acted on.

**Process**

- Never needs root, and warns if run as root. Packages set no special permissions.
- A system-call filter (seccomp) blocks starting other programs, debugging other processes and loading kernel code. Sanecho never starts another program.
- Payloads are kept out of core dumps.
- Drawing is done in software, so no graphics driver is loaded.
- `unsafe` code is forbidden in the library, which handles network data and files.
- It talks to the desktop only for its window, clipboard, file dialogs and accessibility.

**Supply chain**

- `Cargo.lock` is enforced, and `cargo-deny` checks known vulnerabilities, licences and sources on every push and weekly.
- GitHub Actions are pinned to exact commits, and packaging tools to versions with checksums.
- Releases have `SHA256SUMS.txt` and GitHub build attestations, so anyone can check where a file was built.

## Architecture

One package with two parts:

| Part | Contents |
| --- | --- |
| Library (`src/lib.rs`) | Connections, listeners, TLS, payload conversion, placeholders, rules, log, export, sessions. No interface code, so all of it can be tested alone |
| Program (`src/main.rs`, `ui/`) | Slint window, and the link between it and the library |

- Each request runs on its own short-lived thread, so the window never freezes. There is no async runtime.
- The log is the only thing the threads share.

| Need | Choice | Why |
| --- | --- | --- |
| Interface | Slint 1.19, software renderer | Low memory, same look on every distribution, works on Wayland and X11 |
| TLS | rustls with aws-lc-rs | Memory-safe TLS. Its other backend, ring, is now marked deprecated |
| Trusted certificates | rustls-native-certs | Uses what your system trusts |
| Listener certificate | rcgen | Generated locally |
| File dialogs | Desktop portal | Uses your desktop's own dialog |
| System-call filter | seccompiler | Small, from the Firecracker project |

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
4. **More for requests.** Repeat, load from a file, conversations over an open connection, and TLS options: CA file, client certificate, server name and ALPN.
5. **Listen, log file and export.**
6. **Hardening and 0.1.0.** System-call filter, fuzz tests for everything that reads outside data, security review, licence notices of the included libraries, README, release.

## Known limits

- **ISO 8583:** only ASCII messages with hex bitmaps. Binary, BCD and EBCDIC fields are not supported.
- **Clock values:** trace and reference numbers come from the time, so two requests in the same second share them.
- **Card data:** it is recognised by field number. In a request written as ASCII, text or hex, and in a response that is not ISO 8583, it is not hidden.
- **Old TLS:** rustls does not support TLS 1.0 or 1.1, so very old devices cannot be tested. Adding it would mean linking OpenSSL.
- **Low ports:** Linux does not normally let a user program listen below port 1024.
- **File access:** Sanecho can read and write what your user can, because exports can be saved anywhere.
- **Slint credit:** its free licence requires a "Made with Slint" credit, in the About window or on the download page.

## Licence

"All rights reserved". The repository is public, so people can read the code
but have no right to reuse it.
