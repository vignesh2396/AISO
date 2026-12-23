//! Deterministic telemetry source for tests and simulations.

use crate::{Snapshot, TelemetryError, TelemetrySource};

/// Replays a fixed list of snapshots, then reports the backend as exhausted.
///
/// Tests use this to exercise the full pipeline without touching real
/// hardware counters.
#[derive(Debug, Clone)]
pub struct MockSource {
    snapshots: std::vec::IntoIter<Snapshot>,
}

impl MockSource {
    /// Creates a source that yields `snapshots` in order.
    pub fn new(snapshots: Vec<Snapshot>) -> Self {
        Self {
            snapshots: snapshots.into_iter(),
        }
    }
}

impl TelemetrySource for MockSource {
    fn sample(&mut self) -> Result<Snapshot, TelemetryError> {
        self.snapshots
            .next()
            .ok_or_else(|| TelemetryError::Unavailable("mock source exhausted".to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yields_snapshots_in_order_then_fails() {
        let first = Snapshot {
            captured_at_ms: 1,
            ..Snapshot::default()
        };
        let second = Snapshot {
            captured_at_ms: 2,
            ..Snapshot::default()
        };
        let mut source = MockSource::new(vec![first.clone(), second.clone()]);

        assert_eq!(source.sample().expect("first"), first);
        assert_eq!(source.sample().expect("second"), second);
        assert!(source.sample().is_err());
    }
}
