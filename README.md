<div align="center">

<img src="docs/images/banner.png" alt="RustRaven" width="100%" />

<br />
<br />

<img src="docs/images/icon.svg" alt="RustRaven icon" width="84" />

# RustRaven

**Windows monitoring, detection and forensics in one local app, built in Rust.**

![Version](https://img.shields.io/badge/VERSION-0.1.0-00d66b?style=for-the-badge&labelColor=2b313a)
![Platform](https://img.shields.io/badge/PLATFORM-WINDOWS%20X64-2563eb?style=for-the-badge&labelColor=2b313a)
![Data](https://img.shields.io/badge/DATA-STAYS%20LOCAL-64748b?style=for-the-badge&labelColor=2b313a)
[![License](https://img.shields.io/badge/LICENSE-MIT-64748b?style=for-the-badge&labelColor=2b313a)](LICENSE)

![Rust](https://img.shields.io/badge/Rust-2024-b7410e?style=flat-square&logo=rust&logoColor=white&labelColor=1c2026)
![Tauri](https://img.shields.io/badge/Tauri-2-24C8D8?style=flat-square&logo=tauri&logoColor=24C8D8&labelColor=1c2026)
![React](https://img.shields.io/badge/React-19-087ea4?style=flat-square&logo=react&logoColor=61DAFB&labelColor=1c2026)
![TypeScript](https://img.shields.io/badge/TypeScript-7-3178C6?style=flat-square&logo=typescript&logoColor=white&labelColor=1c2026)
![SQLite](https://img.shields.io/badge/SQLite-WAL-003B57?style=flat-square&logo=sqlite&logoColor=white&labelColor=1c2026)

[Install](#install) • [Screenshots](#screenshots) • [Features](#features) • [Build](#build-from-source) • [Privacy](#privacy) • [Docs](#docs)

</div>

---

## Install

1. Download `RustRaven_x64-setup.exe` from [Releases](https://github.com/cryptypus/RustRaven/releases).
2. Run it.

No administrator rights needed. The installer is not signed yet, so Windows may show a warning.

---

## Screenshots

<p align="center">
  <img src="docs/images/http-inspector.png" alt="HTTP inspector" width="100%" />
</p>
<p align="center"><strong>HTTP inspector</strong>: every request, and exactly what your rules changed</p>

<table>
  <tr>
    <td width="50%">
      <img src="docs/images/http-rules.png" alt="HTTP rules" width="100%" />
      <p align="center"><strong>HTTP rules</strong>: highlight, hold, block, change or answer</p>
    </td>
    <td width="50%">
      <img src="docs/images/rule-editor.png" alt="Detection rule editor" width="100%" />
      <p align="center"><strong>Detection rules</strong>: write in YAML, test on recorded events</p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <img src="docs/images/alert.png" alt="Alert" width="100%" />
      <p align="center"><strong>Alerts</strong>: why it was raised, and what is connected</p>
    </td>
    <td width="50%">
      <img src="docs/images/investigation.png" alt="Investigation" width="100%" />
      <p align="center"><strong>Investigations</strong>: evidence, timeline and notes</p>
    </td>
  </tr>
</table>

<p align="center">
  <img src="docs/images/overview.png" alt="System overview" width="100%" />
</p>
<p align="center"><strong>Overview</strong>: hardware and live usage</p>

<sub>Computer name, user name and network addresses are masked.</sub>

---

## Features

| | |
| --- | --- |
| **System** | Processes with history, files, signatures, connections, services, drivers and usage charts |
| **Events** | Program starts, Windows event logs, DNS, network, registry, service and folder changes |
| **Detection** | More than 60 built-in rules, your own in YAML, and lists of bad addresses, domains and hashes |
| **HTTP inspector** | Fiddler-style capture with breakpoints, composer, rules and optional HTTPS decryption |
| **Packet capture** | Windows' own capture driver, protocol details, Wireshark-compatible files |
| **Investigations** | Evidence with checksums, relationship map and exportable reports |

RustRaven watches and never interferes. Only the HTTP inspector can change traffic, and only by your rules. The Security log, exact tracing and packet capture need administrator rights.

---

## Build from source

Needs Windows 10 or 11 (x64), Rust 1.94+ (MSVC), Node 24, `pnpm` and WebView2. Tested on Windows 11.

```powershell
git clone https://github.com/cryptypus/RustRaven.git
cd RustRaven\desktop
pnpm install
pnpm tauri build
```

The installer is written to `target\release\bundle\nsis`.

<details>
<summary><strong>Development and command line</strong></summary>

```powershell
# In desktop: run the app with live reload
pnpm tauri dev

# In the project folder: tests and the command line tool
cargo test --workspace
cargo run --release -p rustraven-cli -- alerts
```

</details>

---

## Privacy

No account, no telemetry, no crash reports. Everything is stored in `%LOCALAPPDATA%\RustRaven`. HTTP recordings can contain passwords and cookies, so treat exported files with care.

## Docs

[Guide](docs/GUIDE.md) · [Traffic](docs/TRAFFIC.md) · [Detection rules](docs/RULES.md) · [Extensions](docs/EXTENSIONS.md) · [Architecture](docs/ARCHITECTURE.md) · [Database](docs/DATABASE.md) · [IPC](docs/IPC.md) · [Release](docs/RELEASE.md)

## License

[MIT](LICENSE)
