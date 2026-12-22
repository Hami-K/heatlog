# Roadmap

What might come after the current release. Nothing here has a date, and an
idea can be dropped after a closer look. The rules in
[how-it-works.md](how-it-works.md) hold for all of it: heatlog never touches
a game's memory or files, and tweaks stay off until you turn them on.

## Ideas, not planned yet

- **Why the NVIDIA GPU slowed down.** NVIDIA's driver (NVML) reports a reason
  each time the GPU holds back: its power limit, heat, or simply having
  nothing to do. Showing that reason would separate a laptop at its power
  limit from one that is too hot.
- **Video memory.** Record how much video memory (VRAM) a game uses, and flag
  moments when it was full. A full VRAM causes stutters that look like heat
  or CPU problems but are not.
- **Fair test mode.** A recording of a fixed length, started by hand, that is
  compared only with earlier runs of the same test. Changing one thing
  between runs then shows what that change did.
- **FPS above the refresh rate.** A tip when a game runs much faster than
  the screen can show, for example 240 FPS on a 60 Hz screen. A frame cap
  then gives the same picture with less heat and fan noise.
- **Heat trend per game.** How a game's temperatures and slowdowns change
  over weeks and months. A rising trend can mean dust or a fan getting
  weaker.
- **Game load times.** How long a game takes from launch to the first
  frame, recorded for each launch.
- **External overlay.** A separate always-on-top heatlog window over the
  game, not drawn inside it. It works with borderless and windowed games.
  Exclusive fullscreen would need an Xbox Game Bar widget, which could come
  later.
