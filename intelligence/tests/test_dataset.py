from __future__ import annotations

import numpy as np

from aiso_intelligence.dataset import generate, feature_names
from aiso_intelligence.features import CATEGORIES, FEATURE_NAMES


def test_dataset_shape_and_labels() -> None:
    features, labels = generate(samples_per_class=10)
    assert features.shape == (len(CATEGORIES) * 10, len(FEATURE_NAMES))
    assert set(labels) == set(CATEGORIES)
    assert feature_names() == FEATURE_NAMES


def test_dataset_is_deterministic_per_seed() -> None:
    first_x, first_y = generate(seed=3, samples_per_class=5)
    second_x, second_y = generate(seed=3, samples_per_class=5)
    other_x, _ = generate(seed=4, samples_per_class=5)

    np.testing.assert_array_equal(first_x, second_x)
    np.testing.assert_array_equal(first_y, second_y)
    assert not np.array_equal(first_x, other_x)


def test_features_are_normalized() -> None:
    features, _ = generate(samples_per_class=50)
    assert features.min() >= 0.0
    assert features.max() <= 1.0
