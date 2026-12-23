"""Synthetic workload dataset for pipeline validation.

The labels come from hand-written distributions, not from real users or real
applications. Accuracy measured on this data proves that the training,
evaluation and export pipeline works. It is NOT evidence about real-world
classification quality; that requires labeled real telemetry collected with
consent, which this project does not have yet.
"""

from __future__ import annotations

import numpy as np

from .features import CATEGORIES, FEATURE_NAMES

# Mean feature values per workload, in FEATURE_NAMES order.
#   cpu, memory, processes, top-process cpu, disk, on_battery, battery, thermal
_PROFILES: dict[str, list[float]] = {
    "idle": [0.03, 0.30, 0.45, 0.05, 0.05, 0.0, 0.90, 0.35],
    "browsing": [0.25, 0.55, 0.60, 0.35, 0.15, 0.0, 0.90, 0.45],
    "development": [0.55, 0.60, 0.65, 0.55, 0.45, 0.0, 0.90, 0.55],
    "office": [0.15, 0.45, 0.55, 0.20, 0.20, 0.0, 0.90, 0.40],
    "meeting": [0.35, 0.55, 0.70, 0.25, 0.10, 0.0, 0.90, 0.45],
    "gaming": [0.80, 0.70, 0.50, 0.85, 0.25, 0.0, 0.90, 0.75],
    "media": [0.30, 0.50, 0.50, 0.40, 0.30, 0.0, 0.90, 0.50],
    "background": [0.20, 0.45, 0.55, 0.30, 0.60, 0.0, 0.90, 0.45],
    "mixed": [0.45, 0.55, 0.65, 0.45, 0.35, 0.0, 0.90, 0.50],
}

# Feature noise (standard deviation) per column.
_STD = np.array([0.10, 0.10, 0.10, 0.12, 0.12, 0.0, 0.05, 0.10])


def generate(
    seed: int = 42, samples_per_class: int = 300
) -> tuple[np.ndarray, np.ndarray]:
    """Returns ``(features, labels)`` with labels as category strings."""
    rng = np.random.default_rng(seed)
    rows: list[np.ndarray] = []
    labels: list[str] = []

    for category in CATEGORIES:
        mean = np.array(_PROFILES[category], dtype=float)
        samples = rng.normal(mean, _STD, size=(samples_per_class, len(mean)))
        # Battery state is contextual noise, not a workload signal: half the
        # samples are on battery with a lower charge, half on AC.
        on_battery = rng.random(samples_per_class) < 0.3
        samples[:, 5] = on_battery.astype(float)
        samples[:, 6] = np.where(
            on_battery,
            np.clip(rng.normal(0.45, 0.20, samples_per_class), 0.0, 1.0),
            np.clip(rng.normal(0.90, 0.05, samples_per_class), 0.0, 1.0),
        )
        samples = np.clip(samples, 0.0, 1.0)
        rows.append(samples)
        labels.extend([category] * samples_per_class)

    return np.vstack(rows), np.array(labels)


def feature_names() -> list[str]:
    """Feature order of every generated row."""
    return list(FEATURE_NAMES)
