# Architecture

RustRaven is a local-first Windows monitoring, detection and investigation workbench. This document describes how it is built and why.

## Layers

```text
desktop (React)                       rustraven-cli
      │ Tauri command                       │ direct call
      └──────────────────┬──────────────────┘
          rustraven-ipc       Request / Response / IpcError
          rustraven-runtime   lifecycle, pipeline, request handling, logging
   ┌─────────────────────┼────────────────────────────┐
 sources               analysis                    storage
 eventlog, etw,        detection, correlation,     rustraven-storage
 process, files,       forensics, intelligence
 registry, services
   └── rustraven-telemetry (supervises sources), rustraven-platform (Win32)
                   rustraven-core   domain types, configuration
```

Dependencies only point downwards. The desktop crate contains no business logic: it forwards a `Request` to the runtime and returns the `Response`.

| Crate | Owns |
|---|---|
| `rustraven-core` | Timestamps, severity, process identity, events, configuration, data paths |
| `rustraven-platform` | All Win32 calls: OS version, privileges, capability probes, processes, hardware, network, version information |
| `rustraven-telemetry` | Starting, stopping and restarting collectors, each on its own, with bookmarks and health |
| `rustraven-eventlog`, `rustraven-etw` | Windows event logs; Event Tracing for processes, images, DNS and TCP |
| `rustraven-files` | Read-only file inspection: headers, imports, exports, entropy, signature, SHA-256; watching folders |
| `rustraven-registry`, `rustraven-services` | Watching chosen registry keys; services and drivers |
| `rustraven-detection` | Rule language, validation, evaluation, built-in rules |
| `rustraven-correlation` | Relationships between entities, and which alerts belong together |
| `rustraven-forensics` | Evidence, timeline, report and its manifest |
| `rustraven-intelligence` | Reading and matching indicator lists |
| `rustraven-traffic` | The HTTP proxy with its rules and certificate authority; packet capture, decoding and pcapng files |
| `rustraven-cli` | The Terminal panel's commands for scripts |
| `rustraven-process` | Process snapshots, verified parents, start and end events, connections |
| `rustraven-storage` | Schema, migrations, bounded event writer, queries, retention, workspaces |
| `rustraven-ipc` | The request/response contract and the TypeScript generated from it |
| `rustraven-runtime` | Startup, shutdown, logging, dispatching requests, search, console commands |
| `desktop/src-tauri` | The window, and one command: `ipc_request` |

### Differences from the suggested layout

- **`rustraven-common` is not created.** Its described contents are the same as `rustraven-core`.
- **`rustraven-runtime` is added.** The desktop app, CLI and service must share one implementation, and none of the suggested crates owned it.
- **`rustraven-service` is not created.** A privileged Windows service with a pipe would be permanently installed and a target of its own. RustRaven can restart itself as administrator instead, which needs Windows' consent every time and leaves nothing behind. The price: privileged sources record only while such a window is open.
- **`rustraven-network` is part of `rustraven-process`,** because a connection is only useful together with its process.

## Decisions

### Process identity is PID plus creation time
Windows reuses PIDs. `ProcessKey` pairs the PID with the raw creation `FILETIME`, so a child is never attached to an unrelated process that later took its parent's PID.

### Timestamps are UTC microseconds
They fit exactly in a JavaScript number until the year 2255. Sources with finer resolution keep the original value in the raw record.

### Raw and normalized data are stored side by side
`events.normalized` is RustRaven's interpretation. `events.raw` is what the provider delivered. Interpretation can be corrected later without losing the source.

### One writer, many readers
SQLite permits one writer. The database has a single write connection and a separate read-only pool in WAL mode, so UI queries do not wait for collection.

### Lost events are recorded
The event queue is bounded. Collectors that can wait get backpressure (`submit`). Collectors that cannot, such as ETW callbacks, use `try_submit`; if the queue is full the event is counted, and the writer stores a `collection_gaps` row saying which source lost how many events and when. A gap must be visible in an investigation, not just in a log.

### A failed write is retried, not dropped
The writer keeps its batch and retries. The queue then fills, which applies backpressure and, for non-waiting sources, records gaps.

### Retention is recorded
Every deletion adds a `retention_runs` row. Events of an alert are kept, and evidence is a copy inside its investigation.

### Configuration is a file, telemetry is a database
`config.toml` can be read and repaired by hand when the database will not open. An invalid file is never overwritten: RustRaven runs on defaults, reports the problem, and refuses to save settings until the file is fixed. Retention pauses meanwhile, because the default period may be shorter than the one the user chose. A repaired file is picked up at the next request.

### TypeScript types are generated
`cargo test` regenerates `desktop/src/ipc/bindings` from the Rust types with `ts-rs`. The two sides cannot drift without a compile error.

### SQLx queries are checked by tests, not at compile time
Compile-time checking needs a live database or a committed cache during builds. Every query is covered by a test against a real migrated database instead.

### oxlint instead of ESLint
`typescript-eslint` does not support TypeScript 7 yet.

### Parent processes are verified
Windows records only the parent's PID and never updates it. A parent is linked only if a process with that PID is running and is older than the child. Otherwise it is shown as ended, with its PID and nothing more.

### The process list uses a partly documented structure
`NtQuerySystemInformation` reports the creation time of every process without opening it, which matters because a standard user cannot open many of them. The SDK marks some of its fields as reserved, so a test compares them with `GetProcessTimes`.

### A hardware value is real or absent
Values that a computer does not provide are `None` and shown as not available. A part that cannot be read at all is a `Reading::Failed` with the reason, so one broken source does not hide the others.

| Value | Source |
|---|---|
| Processor use, cores | `GetSystemTimes`, `GetLogicalProcessorInformationEx` |
| GPU model and memory size | DXGI |
| GPU use and memory use | Windows performance counters, for every vendor |
| GPU temperature, CUDA cores | NVIDIA's `nvml.dll`, loaded from the system folder if present |
| Disks and health | `MSFT_PhysicalDisk` through WMI, at most once a minute |
| Board and BIOS | Registry values that Windows copies from the firmware |
| Adapters, connections | IP Helper |

Virtual displays present copies of the real GPU. Only adapters that Windows counts usage for are listed.

### Files are only read
`rustraven-files` never runs, loads or changes a file, and refuses device paths. Hashes are calculated only when asked for.

### The console is not a shell
The Terminal panel sends text to `rustraven-runtime`, which matches it against a fixed list of commands. Nothing is passed to Windows. The command line tool uses the same code.

### Detection reads the database, not the stream
Events are stored first. The pipeline then reads them in order by id, evaluates them, and saves its position. A crash therefore neither skips nor repeats an evaluation, and testing a rule on recorded events uses the same code.

### Two sources can see one process start
Tracing reports it at once, the process list up to two seconds later with more details. Both use the same key, made of PID and creation time, so it is stored once.

### Relationships say whether they were seen or concluded
"Process A started process B" is an observation. "This alert is about that file" is a conclusion. The map draws conclusions dashed, and each line names its events.

### Rules cannot stall
There are no regular expressions, only `*` and `?`. Rules, values and open sequences have limits. A rule text is at most 64 KB and is read by a parser that refuses YAML's aliases.

### Extensions are data
They add rules and lists, never code, and are off until the user allows their exact content.

### The two traffic modes share no code path
The proxy sits between a program and a server, so it can change things, but it only sees programs that use it. Packet capture sees every program, but has no way to change anything. They are separate modules, pages and requests, so neither can gain the abilities of the other by mistake.

### The Windows proxy is borrowed, not taken
Before changing the setting, the old one is written to `inspection\windows-proxy.json`. It is put back when capturing stops, when RustRaven closes, by a second process that waits for RustRaven to end in any other way, and at the next start. If someone changed the setting meanwhile, their choice stays. An earlier proxy is used as the next hop.

### Certificates are always checked
The proxy connects to servers with the verification of Windows. There is no setting to skip it, and a server that fails is refused, as a browser would. The certificate authority for decryption is made on the computer, limited to websites, valid for a year, and its key is encrypted for the current user by Windows. Decryption also needs the host to be on the user's list.

### Packets come from Windows' own driver
Packet Monitor is part of Windows 10 and 11, so nothing has to be installed. Microsoft documents the interface but ships no header. The layout of its structures is therefore checked at run time, and an unknown one is refused.

## Interface

```text
desktop/src/
  layout/      Editor groups, splits and saved workspaces, as pure functions
  stores/      State, one store per concern
  commands/    Every action, its shortcut, and key handling
  components/  The workbench frame
  views/       Sidebar contents
  system/      The overview and its cards
  processes/   The Processes page, process details and history
  events/ alerts/ rules/ investigations/ network/ services/   One folder per page
  settings/    The settings page, one file per section
  editors/     Other tab contents
  menus/       Context menus, one file per kind of item
  panels/      Bottom panel contents
```

- **Every action is a command.** The palette, shortcuts, menus and buttons refer to the same list, so they cannot disagree.
- **Each thing has one place.** Settings, the database and shortcuts are sections of one page. The process list and tree are two modes of one page. Layouts saved before these were merged still load.
- **Context menus are built from the item.** An action that does not apply is left out, never disabled, and each one reports success or failure.
- **The layout is plain data.** Changes are functions from one layout to the next, tested without a browser. A saved layout is checked in full when loaded; if any part is invalid the default is used and the user is told.
- **Workspaces are saved 250 ms after a change**, and when the window's close button is used.
- **Lists are virtualized.** Only visible rows exist, and an unchanged process keeps its object between refreshes so its row does not render again.
- **Processes, hardware and connections refresh every two seconds**, only while something shows them and the window is visible.
- **WebView2's own shortcuts are off** (`browserAcceleratorKeys`). Otherwise Ctrl+J opens its downloads window and F5 reloads the page.
- **RustRaven draws its own title bar**, so the window has permission to move, minimize, maximize and close itself, and nothing else.

## Failure behaviour

| Failure | Result |
|---|---|
| Invalid `config.toml` | Runs on defaults, problem shown, file untouched, saving refused, retention paused |
| Database cannot open | Window opens and shows the reason and the path |
| Database from a newer RustRaven | Refuses to open; no migration is applied |
| A collector fails | It is restarted with growing pauses; the others continue; its state and last error are in Settings |
| A change to the database fails | The transaction is undone, and a copy from before the update exists |
| The proxy or a capture cannot save | What was recorded stays readable until RustRaven closes; the capture stops and says why |
| A thread crashes | The reason is written to the local log |
| Capability missing | Reported with its requirement; everything else continues |

## Security model

- The UI has exactly one command of its own, control over its window frame, and Windows' dialog for choosing a file or folder. It has no filesystem, shell or HTTP permission. The content security policy blocks remote content.
- The desktop process runs with the user's rights. "Restart as administrator" asks Windows, which asks the user. Everything then runs elevated, including the interface, so use it only when the additional sources are needed.
- The rule editor (Monaco) runs in the same page, without its network features.
- `unsafe` is denied in every crate except `rustraven-platform`, `rustraven-eventlog` and `rustraven-etw`.
- The proxy passes on what programs send it. RustRaven's own and only network request is the download of an indicator list that the user asked for: HTTPS, at most 32 MB, from the address shown.
