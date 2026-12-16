//! Encoded video on its way to the stream's clients and to a recording.

use super::rtp::nals;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};

/// Units queued for one subscriber (three seconds of video) before it starts to miss them.
pub const QUEUE: usize = 30;

/// One encoded picture, as Annex B; `key` units carry the parameter sets and decode on their own.
#[derive(Debug, PartialEq)]
pub struct AccessUnit {
    pub data: Vec<u8>,
    pub key: bool,
    pub pts_ms: u64,
}

struct Client {
    tx: SyncSender<Arc<AccessUnit>>,
    /// True until the next key unit: at the start, and after a unit was missed.
    waiting: bool,
}

/// The parameter sets: SPS and PPS, without start codes.
pub type Params = (Vec<u8>, Vec<u8>);

#[derive(Default)]
pub struct VideoHub {
    state: Mutex<(Vec<Client>, Option<Params>)>,
}

impl VideoHub {
    pub fn publish(&self, unit: AccessUnit) {
        let mut state = self.state.lock().unwrap();
        if unit.key {
            let parts = nals(&unit.data);
            let of = |kind: u8| parts.iter().find(|n| n.first().is_some_and(|b| b & 0x1f == kind)).map(|n| n.to_vec());
            if let (Some(sps), Some(pps)) = (of(7), of(8)) {
                state.1 = Some((sps, pps));
            }
        }
        let unit = Arc::new(unit);
        state.0.retain_mut(|c| {
            if c.waiting && !unit.key {
                return true;
            }
            match c.tx.try_send(unit.clone()) {
                Ok(()) => c.waiting = false,
                Err(TrySendError::Full(_)) => c.waiting = true,
                Err(TrySendError::Disconnected(_)) => return false,
            }
            true
        });
    }

    /// The units from the next key unit on.
    pub fn subscribe(&self) -> Receiver<Arc<AccessUnit>> {
        let (tx, rx) = sync_channel(QUEUE);
        self.state.lock().unwrap().0.push(Client { tx, waiting: true });
        rx
    }

    pub fn params(&self) -> Option<Params> {
        self.state.lock().unwrap().1.clone()
    }

    /// The stream ended (a stop, or a change of size): subscribers see a closed channel and the old parameter sets are gone.
    pub fn clear(&self) {
        let mut state = self.state.lock().unwrap();
        state.0.clear();
        state.1 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn unit(key: bool, n: u8) -> AccessUnit {
        let mut data = vec![];
        if key {
            data.extend([0, 0, 0, 1, 0x67, 0x64, 0, 0x2a, n, 0, 0, 0, 1, 0x68, 0xee, n]);
        }
        data.extend([0, 0, 1, if key { 0x65 } else { 0x41 }, n]);
        AccessUnit { data, key, pts_ms: u64::from(n) * 100 }
    }

    #[test]
    fn parameter_sets_come_from_the_last_key_unit() {
        let hub = VideoHub::default();
        assert_eq!(hub.params(), None);
        hub.publish(unit(true, 1));
        hub.publish(unit(false, 2));
        assert_eq!(hub.params(), Some((vec![0x67, 0x64, 0, 0x2a, 1], vec![0x68, 0xee, 1])));
        hub.clear();
        assert_eq!(hub.params(), None);
    }

    #[test]
    fn a_new_subscriber_starts_at_a_key_unit() {
        let hub = VideoHub::default();
        let rx = hub.subscribe();
        hub.publish(unit(false, 1));
        hub.publish(unit(true, 2));
        hub.publish(unit(false, 3));
        assert_eq!(rx.try_iter().map(|u| u.pts_ms).collect::<Vec<_>>(), vec![200, 300]);
    }

    #[test]
    fn a_slow_subscriber_resumes_at_a_key_unit() {
        let hub = VideoHub::default();
        let rx = hub.subscribe();
        hub.publish(unit(true, 0));
        for n in 1..40 {
            hub.publish(unit(false, n));
        }
        assert_eq!(rx.try_iter().count(), QUEUE, "the queue is full and the rest are dropped");
        hub.publish(unit(false, 40));
        assert_eq!(rx.try_iter().count(), 0, "a delta after a gap would not decode");
        hub.publish(unit(true, 41));
        assert_eq!(rx.try_iter().count(), 1);
    }
}
