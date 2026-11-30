//! Alert manager modelled on IEC 62923 (Bridge Alert Management).
//!
//! Every module raises conditions here; nothing else owns sound or the alert
//! list. Phase 0 defines the vocabulary and the state transitions.

/// Alert priority, highest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    /// Immediate attention and action required.
    Alarm,
    /// Not immediately hazardous, but may become so.
    Warning,
    /// Awareness of a condition, not an alarm or warning.
    Caution,
}

/// Alert category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    /// Information to decide is shown on the task station where the alert is.
    A,
    /// No extra information needed beyond the alert itself.
    B,
}

/// State of one alert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum State {
    /// Condition present, not acknowledged.
    ActiveUnacknowledged,
    /// Condition present, audible signal silenced, not acknowledged.
    ActiveSilenced,
    /// Condition present and acknowledged.
    ActiveAcknowledged,
    /// Condition gone, but never acknowledged.
    RectifiedUnacknowledged,
    /// No alert.
    Normal,
}

/// Something that happens to an alert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Event {
    /// The monitored condition became true.
    Raised,
    /// The mariner silenced the audible signal.
    Silenced,
    /// The mariner acknowledged the alert.
    Acknowledged,
    /// The monitored condition became false.
    Rectified,
}

impl State {
    /// Applies an event and returns the next state.
    ///
    /// Category A alarms cannot be acknowledged remotely; that rule lives in
    /// the manager, not here.
    pub fn next(self, event: Event) -> State {
        use Event::*;
        use State::*;
        match (self, event) {
            (Normal, Raised) => ActiveUnacknowledged,
            (RectifiedUnacknowledged, Raised) => ActiveUnacknowledged,
            (ActiveUnacknowledged, Silenced) => ActiveSilenced,
            (ActiveUnacknowledged | ActiveSilenced, Acknowledged) => ActiveAcknowledged,
            (ActiveUnacknowledged | ActiveSilenced, Rectified) => RectifiedUnacknowledged,
            (ActiveAcknowledged, Rectified) => Normal,
            (RectifiedUnacknowledged, Acknowledged) => Normal,
            (s, _) => s,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Event::*, State::*};

    #[test]
    fn full_cycle() {
        let s = Normal
            .next(Raised)
            .next(Silenced)
            .next(Acknowledged)
            .next(Rectified);
        assert_eq!(s, Normal);
    }

    #[test]
    fn rectified_alert_still_needs_acknowledging() {
        let s = Normal.next(Raised).next(Rectified);
        assert_eq!(s, RectifiedUnacknowledged);
        assert_eq!(s.next(Raised), ActiveUnacknowledged);
        assert_eq!(s.next(Acknowledged), Normal);
    }

    #[test]
    fn silence_does_not_acknowledge() {
        assert_eq!(Normal.next(Raised).next(Silenced), ActiveSilenced);
    }
}
