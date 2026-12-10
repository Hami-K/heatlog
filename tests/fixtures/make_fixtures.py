"""Writes the synthetic test sessions in this folder. Run from the repo root:

    python tests/fixtures/make_fixtures.py

Four short Siege sessions: three where the GPU hits its heat limit about
three minutes in (one with Windows Defender busy during it), and one that
stays cool. Deterministic: the same files every time. desktop.jsonl beside
them is a real recording and is not written here.
"""
import json
import random
from datetime import datetime, timedelta, timezone
from pathlib import Path

HERE = Path(__file__).parent
SESSIONS = [
    # name, day, hot, Defender busy during the slowdowns
    ("siege-hot-1", 1, True, False),
    ("siege-hot-2", 2, True, True),
    ("siege-hot-3", 3, True, False),
    ("siege-cool", 4, False, False),
]
MINUTES = 6
SLOW_AT = 170  # seconds


def hist(fps, rng):
    counts = {}
    for _ in range(int(round(fps))):
        b = max(1, int(round(abs(rng.gauss(1000 / fps, 100 / fps)) * 2)))
        counts[b] = counts.get(b, 0) + 1
    return sorted(counts.items())


for name, day, hot, defender in SESSIONS:
    rng = random.Random(name)
    start = datetime(2026, 12, day, 20, 0, 0, tzinfo=timezone.utc)
    meta = {
        "started": start.isoformat(),
        "interval_secs": 1,
        "cpu_name": "Test CPU",
        "ram_total_mib": 32000,
        "gpu_name": "Test GPU",
        "vram_total_mib": 8000,
        "cpu_temp_source": "PawnIO",
        "game": "RainbowSix.exe",
    }
    stretches = [(SLOW_AT, 30), (SLOW_AT + 80, 40), (SLOW_AT + 170, 20)] if hot else []
    gpu_t, lines = 50.0, [json.dumps(meta)]
    for s in range(MINUTES * 60):
        slowing = any(a <= s < a + n for a, n in stretches)
        target = (88.0 if hot else 78.0) + (1.5 if slowing else 0.0)
        gpu_t += (target - gpu_t) * 0.03
        fps = 141.0 if slowing else 190.0
        procs = [{"name": "RainbowSix.exe", "cpu_pct": 28.0, "ram_mib": 5400}]
        if defender and slowing:
            procs.append({"name": "MsMpEng.exe", "cpu_pct": 14.0, "ram_mib": 300})
        sample = {
            "t_ms": int((start + timedelta(seconds=s)).timestamp() * 1000),
            "cpu": {
                "usage_pct": 34.0,
                "per_core_mhz": [4600 + rng.randint(-100, 100) for _ in range(8)],
                "per_core_usage": [34.0] * 8,
            },
            "gpu": {
                "temp_c": int(round(gpu_t)),
                "core_mhz": 2040 if slowing else 2460,
                "util_pct": 97,
                "power_w": 82.0 if slowing else 98.0,
                "vram_used_mib": 6200,
                "throttle": ["thermal limit (software)"] if slowing else [],
            },
            "cpu_temp_c": 80.0 + rng.random() * 6,
            "ram_used_mib": 17800,
            "top_procs": procs,
            "power": {"on_battery": False, "battery_pct": 100, "mode": "Best performance"},
            "fps": {"app": "RainbowSix.exe", "fps": fps, "frame_hist": hist(fps, rng)},
        }
        lines.append(json.dumps(sample))
    (HERE / f"{name}.jsonl").write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(name, len(lines) - 1, "samples")
