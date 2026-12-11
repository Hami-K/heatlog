<div align="center">
  <h1>
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="docs/logo-dark.svg">
      <img src="docs/logo-light.svg" alt="heatlog" height="64">
    </picture>
  </h1>

  <p><strong>heatlog records your PC's temperatures, speeds and FPS while you
  game, then tells you in plain words why it slowed down.</strong></p>

  <p>
    <a href="https://github.com/Hami-K/heatlog/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/Hami-K/heatlog"></a>
    <a href="https://github.com/Hami-K/heatlog/releases"><img alt="Downloads" src="https://img.shields.io/github/downloads/Hami-K/heatlog/total"></a>
    <a href="https://github.com/Hami-K/heatlog/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Hami-K/heatlog/actions/workflows/ci.yml/badge.svg"></a>
    <img alt="Windows 10 and 11" src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D4">
    <a href="LICENSE"><img alt="MIT licence" src="https://img.shields.io/github/license/Hami-K/heatlog"></a>
  </p>
  <p><a href="https://hami-k.github.io/heatlog/">hami-k.github.io/heatlog</a></p>
</div>

![heatlog's Overview: the CPU at 46 °C with 51 °C of headroom before it slows
down at 97 °C, the GPU at 38 °C with 53 °C of headroom before 91 °C, and cards
for CPU and GPU usage, speed, memory and GPU power](docs/overview-dark.png)

- **Watches while you play**: CPU and GPU temperatures, clocks, power, fans,
  memory and frame rate, on NVIDIA, Intel and AMD, laptop or desktop.
- **Explains every slowdown in plain words**: the GPU hit its heat limit, the
  fans were already flat out, the laptop was on battery, Windows Update was
  busy - and what the frame rate did meanwhile.
- **Stays out of the game**: designed to stay out of anti-cheat's way. It
  reads sensors and Windows' own frame events, never touches the game's
  process and draws no overlay.
- **Knows your games**: the Library finds what Steam, Epic, Xbox and other
  launchers installed, and gives each game a page with its recordings.
- **Optimise, with a way back**: Windows settings that can help games, each
  off until you turn it on, and each put back exactly when you turn it off.

## Download

**[Download heatlog-setup.exe](https://github.com/Hami-K/heatlog/releases/latest)**
from the latest release and run it. It installs for your user account only,
with no admin prompt, and updates itself from inside the app afterwards.

Coming from v0.5.4 or older? Run v0.6.0's `heatlog-setup.exe` instead of
the update prompt: v0.6.0 renamed the app's files, and the in-app update
from v0.5.4 can leave the old `heatlog-gui.exe` behind
([why](docs/updates.md)).

Windows SmartScreen may warn that the publisher is unknown, because the
installer is not code-signed (a certificate costs money this project does not
have). Choose "More info" then "Run anyway" if you are happy to. The release
also has portable copies of the app and the command line tool, and
SHA256SUMS.txt to check any download against:

```
(Get-FileHash .\heatlog-setup.exe -Algorithm SHA256).Hash
```

## Screenshots

![The Overview in the light theme](docs/overview-light.png)

![The Recordings page: six Rainbow Six sessions with their length, peak
temperatures, frame rate, verdict and activity, under a pattern that reads "In
3 of your last 5 Rainbow Six sessions the GPU slowed down after about 20
minutes"](docs/recordings-light.png)

![A session report: the GPU slowed itself down 8 times to avoid overheating,
first after about 20 minutes, with average FPS, 1% low, stutters, peak temperatures and time slowed
down](docs/report.png)

![Two recordings compared: before, 8 slowdowns and a 91 °C GPU peak; after,
no slowdowns, the GPU 8 °C cooler and 18 fps more in the 1% low](docs/compare.png)

![The Library: Counter-Strike 2 and Rainbow Six Siege in Your games, with
their recordings, peak GPU temperature and an Auto-record switch, above the
other games installed on this PC](docs/library-dark.png)

![Rainbow Six Siege's page in the Library: six recordings averaging 185 fps,
the GPU peaking at 91 °C, its recordings in a table and its per-game
tweaks](docs/library-game.png)

![The Optimise page: presets, a restore point option, and cards such as
Power mode and Game Mode, each with its badge, impact and what it
changes](docs/optimise-dark.png)

The Recordings, report, comparison and game page screenshots use sample
Rainbow Six sessions, generated to match this laptop's real readings (an
i7-13700HX and an RTX 4060), so every feature shows at once. The Overview,
Library and Optimise pages are live.

## Quick start

1. Open heatlog. The Overview shows what it can read on this machine, and a
   **Sources** row says where each reading comes from.
2. Press **Start recording** (or Ctrl+R) before a game, or add the game to
   **Your games** in Settings and turn on **Auto-record** so it starts and
   stops by itself. Either way the recording is named after the game, and
   time you spend alt-tabbed out of it is greyed on the timeline and left
   out of the frame rate and the slowdowns. A game not in the list is
   recognised by filling the screen, and heatlog asks before adding it.
3. Open the recording under **Recordings** afterwards: the verdict, the
   timeline with each slowdown marked, and what may have caused each one.
   **Compare** puts two recordings side by side, e.g. before and after a
   cooling pad: both verdicts, the numbers with the difference, and both
   timelines on one chart. Once a game has three or more recordings of at
   least five minutes, heatlog points out what keeps happening, e.g. "In 4
   of your last 5 Siege sessions the GPU slowed down after about 20
   minutes", on the Recordings page and in that game's reports.

While recording, heatlog sends a Windows notification if the CPU or GPU
stays at its heat limit for 10 seconds (at most one every 10 minutes; off
in Settings under **Heat alerts**).

Closing the window asks whether to exit or minimise to the notification
area next to the clock, where heatlog keeps running with Open, Start/Stop
recording and Quit on its icon, and auto-record keeps watching for your
games. Tick **Remember my choice** to stop being asked; **When I close
heatlog** in Settings changes it back. Exiting while recording says first
that the recording will stop and be saved. **Start heatlog with Windows**
starts it in the notification area when you sign in, with no window; if
heatlog always starts as administrator, Windows asks for permission then.
It is off unless you turn it on. Starting heatlog
again while it runs brings up the copy that is already running.

CPU temperature and FPS need heatlog to run as administrator; Settings can
restart it that way, and heatlog never elevates on its own. Everything else
works without it. See [CPU temperature and fans](docs/cpu-temperature.md)
for the options.

The same recording and reports are available from the command line,
`heatlog-cli.exe`:

```
heatlog-cli snapshot          # read all sensors once and print them
heatlog-cli record            # record until stopped (q, Esc or Ctrl-C)
heatlog-cli record --auto     # wait for a configured game, record while it runs
heatlog-cli list              # show recorded sessions
heatlog-cli report            # summarise the most recent session
heatlog-cli report --html --open                # HTML report with charts
heatlog-cli update            # check GitHub for a newer version
```

## Known issues

- **FPS needs administrator.** Frame times come from Windows' event tracing
  through Intel's PresentMon, and Windows only lets administrators start a
  trace. heatlog downloads PresentMon (MIT licence) from Intel's GitHub the
  first time, checked against a fixed checksum. Only a game counts: one you
  added in Settings, or the fullscreen program in front, and never an
  overlay, launcher or part of Windows. FPS is shown in recordings and
  reports, not on the Overview.
- **GPU usage on non-NVIDIA GPUs** follows the right trend but can read
  higher than Task Manager.
- **Dedicated AMD GPUs and AMD CPU temperatures** have never run on real
  hardware, and are marked experimental in the app.
- Integrated GPUs do not report temperature or slowdowns to Windows; heatlog
  says so rather than guessing.

## Documentation

- [Library](docs/library.md) - how heatlog finds your games, and the
  per-game Windows settings it can change
- [Optimise](docs/optimise.md) - the Windows settings heatlog can change for
  games, how each is undone, and why antivirus may notice
- [Graphics cards](docs/graphics-cards.md) - what each GPU type reports, and how
- [CPU temperature and fans](docs/cpu-temperature.md) - PawnIO, HWiNFO, LibreHardwareMonitor
- [Is that driver still safe?](docs/driver-safety.md) - the checks before PawnIO is used
- [Possible causes, and your privacy](docs/causes-and-privacy.md)
- [Configuration and storage](docs/configuration.md)
- [Updates](docs/updates.md)
- [Security](docs/security.md) - what heatlog trusts, what was tested, and
  what is out of scope
- [Overhead](docs/overhead.md) - what monitoring costs, measured: under 1% of
  one CPU core while the app watches or records, 0.3% from the tray
- [How it works](docs/how-it-works.md), building from source, and how this was built

heatlog was written with an AI assistant (Claude) doing most of the typing,
directed, reviewed and tested by me. Every figure in these pages was measured
on real hardware, apart from the sample sessions in the screenshots above,
and anything that could not be verified says so.

## License

MIT - see [LICENSE](LICENSE).

The app bundles three fonts, each under the SIL Open Font License 1.1, with
their licences in [assets/fonts](assets/fonts): Inter, Space Grotesk and
JetBrains Mono, cut down to Latin characters. The icons, the flame in the
logo and the app icon come from [Phosphor](https://phosphoricons.com) (MIT).
