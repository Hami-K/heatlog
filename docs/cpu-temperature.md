# CPU temperature and fans

[Back to the README](../README.md)

Windows has no unprivileged API for CPU temperature or fan speed. heatlog
can read the temperature from the CPU itself through the PawnIO driver, or
borrow it from a monitoring app that already ships a signed driver. It looks
for these in order, and keeps working without any of them:

1. **PawnIO** (recommended), which reads the temperature the CPU reports
   about itself - no other program has to be running. Install it from the
   app's setup page or with `winget install --id namazso.PawnIO -e`; Windows
   asks for admin permission once, because it installs a driver.

   **heatlog has to be running as administrator to use it.** PawnIO's device
   is open to administrators alone - that is set in PawnIO's own installer,
   deliberately, because the driver can read any machine register - so an
   ordinary heatlog run cannot reach it. heatlog never elevates on its own -
   you can choose to restart it as administrator from Settings - and never
   installs a privileged helper of its own: start it normally and
   it uses one of the apps below; right-click it and choose **Run as
   administrator** and it reads the CPU directly. Nothing is ever written:
   heatlog loads PawnIO's own signed Intel and AMD modules and reads
   temperature registers, and no module that can write anything is loaded.
   Fan speeds still come from the apps below, since PawnIO's official
   modules have nothing for laptop fans.

   On Intel, PawnIO also tells heatlog where the CPU starts slowing itself
   down: TjMax, less any lower limit set on this PC (the TCC offset, which
   tools such as Lenovo Legion Toolkit can change; heatlog re-reads it every
   15 seconds). When no lower limit is set in the CPU, heatlog says "about"
   TjMax, because a laptop's firmware can enforce a limit of its own that no
   register shows. Without PawnIO it assumes 90 °C, typical for laptops, and
   says so.
2. **LibreHardwareMonitor** through its web server
   (`winget install LibreHardwareMonitor.LibreHardwareMonitor`, then
   Options > Remote Web Server > Run). The package is portable: it adds no
   Start menu entry and must run as administrator, so heatlog finds it and
   offers to start it for you.
3. **HWiNFO** through its shared-memory interface. Install it with
   `winget install --id REALiX.HWiNFO -e`, or from
   [hwinfo.com](https://www.hwinfo.com/download/) if winget's download
   fails; start it in sensors-only mode, tick **Shared Memory Support** in
   its settings, and leave it running. The free version switches that option
   off again after 12 hours; heatlog says so when it happens.

Temperature and fan speed are sourced separately, because the two apps see
different things. LibreHardwareMonitor reads fans off a Super I/O chip,
which most laptops do not have, so on a laptop it often reports a CPU
temperature and no fans at all; HWiNFO asks the embedded controller and
usually does report them. heatlog takes the temperature from the first
source that has one and the fan speeds from whichever source has those,
even if that is the other app. When neither does, the CPU page says so
instead of showing nothing.

Settings has an **Administrator rights** section for this: a button to
restart heatlog elevated now, and a switch to always start it that way.
With the switch on, heatlog asks Windows for administrator rights each time
it starts - from any shortcut, and when it starts with Windows too - and
Windows shows its permission prompt. Say no and heatlog carries on without.
Leave it off and heatlog behaves exactly as before. (Before 0.5.2 this was
a compatibility flag on the exe, which Windows ignores for programs that
start at sign-in; heatlog moves an existing flag over to the setting.)

Right after Windows starts, a source can be there but not answering yet:
PawnIO's driver still loading, LibreHardwareMonitor open but its web server
not up, or HWiNFO open but its shared memory not ready. heatlog says
"Starting… waiting for" that source, on the start-up screen, the Overview's
Sources row and in Settings, and looks again every 3 seconds. When the
source answers, heatlog switches to it with no restart. If it still has not
answered after 45 seconds, heatlog shows what is actually wrong instead.

You can pin one source in Settings (or `temp_source` in the config file):
`auto` uses the best one available, or name `pawnio`,
`librehardwaremonitor` or `hwinfo` and heatlog uses only that one.

The app's Settings page has an **Open setup** button that detects which of
these is installed or running, installs PawnIO or HWiNFO through winget,
offers to start LibreHardwareMonitor, and re-checks - by itself, every few
seconds, while that page is open, so nothing ever needs a restart. heatlog never
changes another app's settings for you. If Windows Firewall asks about
LibreHardwareMonitor's network access, blocking it is fine: heatlog only
reads from this PC.

An NVIDIA GPU needs none of this: NVIDIA's own library reports its
temperature directly. Intel and AMD GPUs usually report none at all - see
above.

## Fans and cooling limits

When a monitoring app reports fan speeds, heatlog records them too, charts
them, and uses them to tell two situations apart: the fans were already at
full speed while the hardware throttled, which means the machine is cooling
as hard as it can, or the hardware throttled while the fans still had room,
which points at a fan curve or power plan and the laptop maker's own
utility. heatlog never controls fans.
