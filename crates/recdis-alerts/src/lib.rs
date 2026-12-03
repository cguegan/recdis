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

/// One alert in the list.
#[derive(Debug, Clone, PartialEq)]
pub struct Alert {
    /// Identifier of the condition, for example `off-track`.
    pub id: String,
    /// Alarm, warning or caution.
    pub priority: Priority,
    /// What it is, in words; updated while the condition holds.
    pub text: String,
    /// Where it is in its cycle.
    pub state: State,
    /// When it was last raised, seconds on the caller's clock.
    pub raised_at: f64,
}

/// The alert list: modules report their conditions every cycle with
/// [`AlertManager::set`]; the mariner silences and acknowledges.
#[derive(Debug, Clone, Default)]
pub struct AlertManager {
    alerts: Vec<Alert>,
}

impl AlertManager {
    /// Reports whether a condition holds now. A condition that becomes
    /// true raises its alert; one that becomes false rectifies it.
    pub fn set(&mut self, id: &str, active: bool, priority: Priority, text: &str, now: f64) {
        let i = match self.alerts.iter().position(|a| a.id == id) {
            Some(i) => i,
            None if active => {
                self.alerts.push(Alert {
                    id: id.to_string(),
                    priority,
                    text: String::new(),
                    state: State::Normal,
                    raised_at: now,
                });
                self.alerts.len() - 1
            }
            None => return,
        };
        let a = &mut self.alerts[i];
        let was_active = matches!(
            a.state,
            State::ActiveUnacknowledged | State::ActiveSilenced | State::ActiveAcknowledged
        );
        if active && !was_active {
            a.state = a.state.next(Event::Raised);
            a.raised_at = now;
        } else if !active && was_active {
            a.state = a.state.next(Event::Rectified);
        }
        if active {
            a.priority = priority;
            a.text = text.to_string();
        }
        self.alerts.retain(|a| a.state != State::Normal);
    }

    /// The mariner acknowledges an alert.
    pub fn acknowledge(&mut self, id: &str) {
        for a in self.alerts.iter_mut().filter(|a| a.id == id) {
            a.state = a.state.next(Event::Acknowledged);
        }
        self.alerts.retain(|a| a.state != State::Normal);
    }

    /// The mariner silences every audible alert for now.
    pub fn silence(&mut self) {
        for a in &mut self.alerts {
            a.state = a.state.next(Event::Silenced);
        }
    }

    /// The alerts to show: active ones before those already rectified,
    /// then the highest priority, then the newest.
    pub fn list(&self) -> Vec<&Alert> {
        let mut v: Vec<&Alert> = self.alerts.iter().collect();
        v.sort_by(|a, b| {
            let gone = |x: &Alert| x.state == State::RectifiedUnacknowledged;
            gone(a)
                .cmp(&gone(b))
                .then(a.priority.cmp(&b.priority))
                .then(b.raised_at.total_cmp(&a.raised_at))
        });
        v
    }

    /// Whether an alarm or warning is active, unacknowledged and not
    /// silenced: the audible signal sounds.
    pub fn sounding(&self) -> bool {
        self.alerts
            .iter()
            .any(|a| a.state == State::ActiveUnacknowledged && a.priority != Priority::Caution)
    }
}

#[cfg(test)]
mod tests {
    use super::{AlertManager, Event::*, Priority, State::*};

    #[test]
    fn manager_cycle() {
        let mut m = AlertManager::default();
        m.set("x", false, Priority::Warning, "X", 0.0);
        assert!(m.list().is_empty());
        m.set("x", true, Priority::Warning, "X 1", 1.0);
        m.set("y", true, Priority::Caution, "Y", 2.0);
        m.set("z", true, Priority::Alarm, "Z", 3.0);
        let ids: Vec<&str> = m.list().iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["z", "x", "y"]);
        assert!(m.sounding());
        m.silence();
        assert!(!m.sounding());
        m.set("x", true, Priority::Warning, "X 2", 4.0);
        assert_eq!(m.list()[1].text, "X 2");
        // Rectified but not acknowledged: stays listed, after the
        // active alerts.
        m.set("x", false, Priority::Warning, "", 5.0);
        assert_eq!(m.list()[2].state, RectifiedUnacknowledged);
        m.acknowledge("x");
        assert_eq!(m.list().len(), 2);
        // Acknowledged while active: leaves when rectified.
        m.acknowledge("z");
        m.set("z", false, Priority::Alarm, "", 6.0);
        assert_eq!(m.list().len(), 1);
    }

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
