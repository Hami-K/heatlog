# Security

[Back to the README](../README.md)

heatlog has no server, no account and no open port. Nothing on the network
can reach it. What remains is the things it reads, downloads and starts,
some of them as administrator. This page lists what heatlog trusts, what
was tested before 0.5.2, and what it cannot protect against.

## What heatlog takes in from outside

| Input | From | How it is handled |
|---|---|---|
| Update list and downloads | GitHub, over HTTPS | Only this project's release files, by fixed name; each checked against the release's `SHA256SUMS.txt`; only newer versions |
| PresentMon | Intel's GitHub release | Checked against a checksum fixed in heatlog's code, again right before every start, while held so nothing can swap it |
| PawnIO modules | PawnIO's GitHub release | The bundle and each module checked against checksums fixed in heatlog's code, every time a module is loaded |
| Driver advisories | heatlog's own list on GitHub | Read as data; a list that cannot be read stops PawnIO rather than being ignored |
| LibreHardwareMonitor's reply | `localhost:8085` | Treated as untrusted, since any program could be listening there: size and time are capped, and it is parsed, never run |
| HWiNFO's shared memory | Any program could create it | Copied out, then every read is bounds-checked |
| Session files | Anyone: people share them | Impossible values are refused when read; every name is escaped in the HTML report |
| `config.toml` | The user | Parsed, never run; a file that cannot be parsed leaves the app on its defaults |

heatlog never runs a command through `cmd` or PowerShell. Files and links
are opened with Windows' own `ShellExecuteEx`, and Windows' tools (`reg`,
`tar`, `winget`) are started by their full path, so nothing downloaded next
to heatlog can stand in for them.

## Administrator rights

heatlog asks for administrator rights only when you ask it to, and Windows
always shows its permission prompt. It never uses a scheduled task "with
highest privileges" to skip that prompt at sign-in: heatlog lives in a
folder your own account can write to, so such a task would give
administrator rights, unasked, to any program that replaced heatlog's exe.

While elevated, heatlog starts PresentMon and loads PawnIO's modules from
`%APPDATA%`. Both are checked against fixed checksums each time, so a
program running as you cannot swap them for its own. A file that fails the
check is refused and left where it is. Deleting it would be worse: an
elevated program deleting files in a folder that others can redirect can
be made to delete anything.

## Tested for 0.5.2

- Every `unsafe` block was reviewed (Windows APIs, shared memory, the
  PawnIO driver calls): buffers match their lengths, and outside data is
  bounds-checked.
- A session naming its game, CPU and GPU `<img src=x onerror=alert(1)>`
  exports a report with the markup shown as text.
- Sessions with no samples, one sample, a zero or enormous interval,
  reversed or extreme timestamps and NaN temperatures give a report or an
  error, never a crash.
- A checked PresentMon cannot be written, renamed or deleted until it has
  started, and Windows can still start it.
- A sensor reply that never ends, or trickles in, is given up on within
  seconds.
- `cargo audit` checks every dependency against the RustSec advisory
  database on every push. The one exception, a crate only the Linux build
  would contain, is listed with its reason in `.cargo/audit.toml`.

## What heatlog cannot protect against

- **A program already running as you.** heatlog installs per-user, without
  administrator rights, so its own exe is in a folder your account can
  write to. Such a program could replace heatlog and wait for you to accept
  the permission prompt. That is true of every app installed this way.
- **heatlog's GitHub account being taken over.** Updates are checked against
  checksums published in the same release, which catches a damaged download
  but not a malicious release. heatlog's exe is not code-signed yet.
- **Files an elevated heatlog writes in `%APPDATA%`** (recordings, the
  first download of PresentMon or the modules) are written to paths a
  program running as you could redirect. The names and contents are
  heatlog's own, not chosen by that program.

## Reporting a problem

Open an issue saying you have found a security problem, without the
details, and a private way to send them will be arranged.
