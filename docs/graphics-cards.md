# Graphics cards
<!-- summary: What heatlog reads from NVIDIA, AMD and Intel graphics. -->

[Back to the README](../README.md)

heatlog reads whatever GPU the machine has, through whichever interface
reports the most about it:

- **NVIDIA** through NVML, NVIDIA's own management library — the same source
  behind `nvidia-smi`. This reports temperature, clocks, power draw and, most
  usefully, the driver's own **throttle reasons**, so heatlog can say *why*
  the GPU slowed down rather than guessing.
- **Intel and AMD, integrated or dedicated**, through Windows' own graphics
  interfaces: the performance counters behind Task Manager's GPU tab for
  utilisation and memory, and the kernel-mode thunk interface for the adapter
  itself. No driver, no admin rights.

What the second route cannot do is worth stating plainly: Windows exposes no
clock speed, no power draw and **no throttle signal** for these GPUs, and
most integrated GPUs report no temperature either. heatlog shows what it has
and says "not reported" for the rest — it never prints a zero in place of a
missing reading. Crucially, a report on such a GPU says that throttling could
not be checked, instead of claiming there was none.

On a laptop with **both** an integrated and a dedicated GPU, both are
detected. The dedicated one is the main GPU (read through NVML where it is an
NVIDIA card) and the integrated one appears beneath it on the GPU page, with
its own figures; the two are never added together, and the same GPU is never
listed twice.

**Known issue on non-NVIDIA GPUs**: the usage trend is reliable - when it
rises, the GPU is busier - but the exact percentage can differ from the one
Task Manager shows, and heatlog sometimes reads higher. It is being looked at
for a later version.

**Dedicated AMD GPUs are experimental**: that combination has never run on
real hardware, so heatlog labels it as untested in the app rather than
implying otherwise. Integrated AMD and Intel graphics are tested and part of
this release.
