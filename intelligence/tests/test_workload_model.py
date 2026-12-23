from __future__ import annotations

from aiso_intelligence.features import FEATURE_NAMES
from aiso_intelligence.train_workload import SCHEMA_VERSION, train


def test_model_learns_the_synthetic_dataset() -> None:
    report = train()
    # Pipeline sanity only: synthetic data, not real-world accuracy.
    assert report["export"]["metrics"]["accuracy"] >= 0.6


def test_export_matches_runtime_schema() -> None:
    export = train()["export"]

    assert export["schema_version"] == SCHEMA_VERSION
    assert export["feature_names"] == FEATURE_NAMES
    assert len(export["classes"]) == len(export["weights"]) == len(export["bias"])
    for row in export["weights"]:
        assert len(row) == len(FEATURE_NAMES)
    assert "unknown" not in export["classes"]
