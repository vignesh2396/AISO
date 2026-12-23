"""AISO intelligence: offline training only.

Nothing in this package runs inside the optimizer. Models are trained here,
exported as JSON, validated by the Rust runtime, and only then used.
"""
