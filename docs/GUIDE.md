# Guide

Details that do not fit in the [README](../README.md).

## Finding your way

| Keys | Action |
|---|---|
| Ctrl+P | Go to a process by name or ID, or to a view |
| Ctrl+Shift+P | All commands |
| Ctrl+Shift+F | Search processes, connections, events and alerts. Narrow it with `process:`, `path:`, `pid:`, `ip:`, `port:`, `event:` (a kind), `id:`, `source:`, `severity:` and `rule:` |
| Ctrl+Shift+L | Live events |
| Ctrl+Shift+D | Detection rules |
| Ctrl+Shift+N | New investigation |
| Ctrl+, | Settings, including the database, shortcuts and file locations. Also the gear at the bottom left |
| Ctrl+\ | Split the editor. Dragging a tab to an edge does the same |
| Ctrl+B, Ctrl+J | Hide or show the sidebar and bottom panel |
| F6 | Move between areas of the window |

Right-click almost anything for what can be done with it.

Saved things can be deleted several at once: HTTP sessions and requests, packet captures, HTTP rules, investigations, workspaces and saved searches. Select them with Ctrl, Shift or Ctrl+A and press Delete. One question covers all of them, and one workspace always stays. Recorded events and single pieces of evidence cannot be deleted this way.

Every command and its shortcut is listed in Settings under Keyboard shortcuts, where you can change them. If a shortcut does nothing, another program may have claimed it for the whole of Windows.

A workspace remembers its tabs, splits and panels.

## What it cannot see

- **Without administrator rights**, the Security log and exact tracing of processes and connections are not available. RustRaven then looks at the process and connection lists every two seconds, so a program that runs for less than that is missed. Click "Standard user" in the status bar to restart it as administrator. Settings, Collection says what each source currently does.
- **While RustRaven is closed**, nothing is recorded except what Windows keeps in its event logs, which are read at the next start.
- **UDP traffic and packet contents** are not among the events. Packet capture shows them while you run it.
- **Windows does not say which program** changed a file or registry key.
- **A valid signature** shows who signed a file. It does not make the file harmless. Whether its certificate was withdrawn is not checked, because that would need a network request.
- **Someone with administrator rights** on this computer can change RustRaven's data. The checksums of evidence show accidental and careless changes, not a determined forger.
- **An x64 build** has been tested on one computer with Windows 11. ARM64 and Windows 10 have not been tested.

- **GPU temperature and CUDA cores** come from NVIDIA's driver. Other makers offer no way to read the temperature without administrator rights, so it is shown as not available.
- **Disk health** is Windows' own judgement. It is not a full SMART report.
- **Usage of a virtual display** is not shown, because it only presents a copy of the real GPU.

## Check it

| Command | Where | Checks |
|---|---|---|
| `cargo fmt --all --check` | root | Formatting |
| `cargo clippy --workspace --all-targets -- -D warnings` | root | Rust lints |
| `cargo test --workspace` | root | Rust tests; also regenerates the TypeScript bindings |
| `cargo test -p rustraven-runtime --test live -- --ignored --nocapture` | root | Every source on this computer for ten seconds. Run it as administrator as well |
| `cargo test -p rustraven-runtime --test live_packets -- --ignored --nocapture` | root | A real packet capture. Needs administrator rights and loads example.com |
| `pnpm typecheck` | `desktop` | TypeScript |
| `pnpm lint` | `desktop` | Frontend lints |
| `pnpm test` | `desktop` | UI tests against a simulated backend |
| `pnpm tauri build --debug --no-bundle`, then `pnpm test:e2e` | `desktop` | The real app, driven through WebView2 |
| `pnpm test:keys`, after the same build | `desktop` | Shortcuts with real Windows key presses. Leave the keyboard and mouse alone for a few seconds. Replaces what is on the clipboard |

End-to-end tests open real windows and use a temporary data folder, never yours.

## Where data is stored

`%LOCALAPPDATA%\RustRaven`:

| Path | Content |
|---|---|
| `config.toml` | Settings and changed shortcuts. Created the first time a setting is changed |
| `rustraven.db` | Events, alerts, rules, investigations and workspaces |
| `rustraven.db.before-update` | Copy from before the latest version changed the database |
| `extensions\` | Extensions you added |
| `captures\` | Packet captures, which other tools can open |
| `inspection\` | The certificate for decrypting HTTPS, if you created one |
| `logs\` | JSON log lines, one file per day, 14 files kept |

Set `RUSTRAVEN_DATA_DIR` to an absolute path to use another folder.

## Privacy

RustRaven has no account and sends no telemetry or crash reports. The only network request it makes by itself is the download of an indicator list, when you ask for it. The HTTP proxy passes on what your programs request. Looking up the name of a user from a company domain can make Windows ask the domain controller.

The database contains command lines, user names and addresses, which can be sensitive. So does an exported report. Events are deleted after the time set in Settings, except those that belong to an alert or investigation.

The interface's content security policy blocks remote connections. WebView2 is a Microsoft component with its own behaviour, which RustRaven does not control.

## If something goes wrong

- **"Settings are locked"**: `config.toml` has an error. The Problems section shows the line. Fix it and return to the window; no restart is needed. While the file is broken, defaults are used and no events are deleted.
- **"RustRaven could not start"**: the message names the file. If the database came from a newer version, install that version.
- **"Needs Administrator or Event Log Readers"**: Windows restricts the Security log. RustRaven works without it.
- **A collector says "unavailable"**: the reason is next to it in Settings, Collection. The others continue.
- **"Another running RustRaven already uses the tracing session"**: close the other window.
- **No internet after RustRaven ended unexpectedly while capturing HTTP**: open RustRaven once, or turn the proxy off in Windows' settings under Network & internet, Proxy.
- **RustRaven crashed**: the reason is in the newest file in `logs`. It is not sent anywhere.
- **Going back to an older version**: see [docs/RELEASE.md](RELEASE.md).
