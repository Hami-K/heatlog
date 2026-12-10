# Overhead
<!-- summary: How much processor, memory and disk heatlog itself uses. -->

[Back to the README](../README.md)

Measured while monitoring at one sample per second, on a release build
running on a 20-thread laptop CPU under Windows 11:

| | CPU | Memory |
|---|---|---|
| `heatlog record` (command line) | 0.60% of one core | 19 MB |
| the same, also recording which programs are busy | 0.94% of one core | 20 MB |
| app in the background, which is where it sits while you game | 2.0% of one core | 145 MB |
| app in the foreground with the window visible | 3.4% of one core | 145 MB |

The app draws once a second, when a new sample arrives. It only redraws
faster while the window has focus (to let numbers glide), and not at all
while it is minimised. Resting the mouse pointer on a chart costs about 7%
of a core while it sits there, because the readout follows the pointer.

Moving the pointer across the window redraws it, and the frame rate is
capped at 60 per second: measured at about 25% of an integrated GPU while
the cursor keeps moving, and nothing once it stops. Before the cap the
window drew one frame per mouse event, with no upper bound, which reached
70-80% of the same GPU.

Recording which programs are busy is the one expensive thing heatlog can
do: asking Windows about every process costs around 4% of a core each time,
so heatlog does it every few seconds rather than every second, which is
plenty for explaining a slow stretch. Turning it off in Settings returns the
recorder to the first row.

Reading a GPU through Windows' performance counters is most of that first
row: it was 0.28% of a core before that path existed, on a machine where the
only GPU is an integrated one. An NVIDIA GPU is cheaper to read, because NVML
answers directly rather than through a counter query.

Those rows were measured with no CPU temperature source set up. Reading the
temperature costs something whichever way it is read, and reading it from
the CPU is the cheaper way: measured on the same laptop at one sample a
second, the recorder spent 2.1% of a core through PawnIO and 2.5% through
LibreHardwareMonitor's web server. An HTTP request per sample is simply more
work than a register read. Both figures include reading each core's own
register every second; the shipped build does that once every ten samples
instead, because only the package reading is recorded, so its cost sits
below the 2.1% measured here.

Reading the power source and Windows power mode costs nothing measurable:
measured against the previous release on the same machine, back to back, the
difference was smaller than the variation between repeated runs.

All of these figures were measured plugged in. The same work on battery is a
larger share of one core, because the processor itself is running slower.

The WMI provider process that serves the performance-counter queries
(WmiPrvSE) showed no measurable CPU increase.

## v0.5.2: start-up, and the app at rest

Measured back to back against the v0.5.1 code on the same laptop
(i7-13700HX, 24 threads, plugged in), with no CPU temperature source
running, one minute per row:

| | v0.5.1 | v0.5.2 |
|---|---|---|
| start to the first reading on screen (median of 5) | 8.4 s | 3.1 s |
| app idle, focused | 0.62% of one core | 0.62% |
| app idle, in the background | 1.90% | 0.62% |
| app idle, minimised | 1.48% | 0.57% |
| app recording, in the background | 0.49% | 0.55% |
| app hidden in the notification area | - | 0.26%, 112 MB |
| private memory | 138 MB | 142-146 MB |
| heatlog-gui.exe | 9.82 MB | 9.91 MB |

Start-up was slow because of LibreHardwareMonitor not running. On Windows a
connection to a closed local port is retried for about two seconds before
it fails, and heatlog asked three times before its first reading. The same
wait, twice over, came back every 15 seconds while heatlog looked for a
better temperature source, and froze the window for 4-5 seconds each time.
A local address now gives up after 250 ms; a local server that is running
answers in well under a millisecond.

The start-up screen costs nothing measurable: 3.11 s to the first reading
with it, 3.07 s without. It is on screen while the sensors start, which
takes that long either way.

Small differences in the rows above, such as 0.49% against 0.55% while
recording, are inside the variation between repeated runs.

The v0.5.0 redesign was measured against v0.4.2 back to back on the same
laptop, on battery, with the Overview open and focused for a minute: 5.0%
and 5.3% of a core for v0.4.2, 5.7% and 5.4% for v0.5.0, with private memory
up from 62 MB to 67 MB. The gap between versions is about the size of the
gap between repeated runs. The app still only
redraws when a sample arrives or a value is gliding.
