"""Train the workload classifier and export it for the Rust runtime.

Usage:  python -m aiso_intelligence.train_workload
Writes: models/workload_logistic.json and models/workload_metrics.md
"""

from __future__ import annotations

import json
from datetime import UTC, datetime
from pathlib import Path

import numpy as np
from sklearn.linear_model import LogisticRegression
from sklearn.metrics import accuracy_score, confusion_matrix
from sklearn.model_selection import train_test_split

from .dataset import generate
from .features import FEATURE_NAMES

SCHEMA_VERSION = 1
MODELS_DIR = Path(__file__).resolve().parents[2] / "models"


def train(seed: int = 7) -> dict:
    features, labels = generate(seed=42)
    x_train, x_test, y_train, y_test = train_test_split(
        features, labels, test_size=0.3, random_state=seed, stratify=labels
    )

    model = LogisticRegression(max_iter=2000, random_state=seed)
    model.fit(x_train, y_train)

    predicted = model.predict(x_test)
    accuracy = float(accuracy_score(y_test, predicted))
    matrix = confusion_matrix(y_test, predicted, labels=list(model.classes_))
    classes = [str(label) for label in model.classes_]

    export = {
        "schema_version": SCHEMA_VERSION,
        "trained_at": datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "training_data": "synthetic",
        "feature_names": FEATURE_NAMES,
        "classes": classes,
        "weights": model.coef_.tolist(),
        "bias": model.intercept_.tolist(),
        "metrics": {
            "accuracy": round(accuracy, 4),
            "train_samples": int(len(x_train)),
            "test_samples": int(len(x_test)),
        },
    }
    report = {
        "export": export,
        "confusion_matrix": matrix.tolist(),
        "classes": classes,
    }
    return report


def render_metrics(report: dict) -> str:
    export = report["export"]
    lines = [
        "# Workload classifier metrics",
        "",
        "**Synthetic evaluation only.** The dataset is generated from",
        "hand-written distributions; these numbers validate the pipeline, not",
        "real-world accuracy.",
        "",
        f"- accuracy: {export['metrics']['accuracy']}",
        f"- train samples: {export['metrics']['train_samples']}",
        f"- test samples: {export['metrics']['test_samples']}",
        "",
        "## Confusion matrix (rows = true, columns = predicted)",
        "",
        "| true \\ pred | " + " | ".join(report["classes"]) + " |",
        "|---|" + "---|" * len(report["classes"]),
    ]
    for label, row in zip(report["classes"], report["confusion_matrix"], strict=True):
        lines.append(f"| {label} | " + " | ".join(str(value) for value in row) + " |")
    lines.append("")
    return "\n".join(lines)


def main() -> int:
    report = train()
    MODELS_DIR.mkdir(parents=True, exist_ok=True)
    (MODELS_DIR / "workload_logistic.json").write_text(
        json.dumps(report["export"], indent=2) + "\n", encoding="utf-8"
    )
    (MODELS_DIR / "workload_metrics.md").write_text(
        render_metrics(report), encoding="utf-8"
    )
    print(f"accuracy={report['export']['metrics']['accuracy']}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
