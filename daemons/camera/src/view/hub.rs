//! Fan-out of frames to the clients that asked for a stream. A slow client misses frames; it never holds the others up.

use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};

/// One frame as the 4800 socket sends it: stock's orientation, 16-bit words.
#[derive(Debug, PartialEq)]
pub struct Frame {
    pub width: u16,
    pub height: u16,
    pub words: Vec<u16>,
}

#[derive(Default)]
pub struct Hub {
    clients: Mutex<Vec<SyncSender<Arc<Frame>>>>,
    /// The frame last sent, for a client that asks for the current picture (`get_current_img`).
    latest: Mutex<Option<Arc<Frame>>>,
}

impl Hub {
    /// A receiver for the frames from now on; at most two are queued for it.
    pub fn subscribe(&self) -> Receiver<Arc<Frame>> {
        let (tx, rx) = sync_channel(2);
        self.clients.lock().unwrap().push(tx);
        rx
    }

    /// Sends `frame` to every client; a client whose queue is full misses it, one that has gone is dropped.
    pub fn broadcast(&self, frame: Arc<Frame>) {
        *self.latest.lock().unwrap() = Some(frame.clone());
        self.clients.lock().unwrap().retain(|tx| !matches!(tx.try_send(frame.clone()), Err(TrySendError::Disconnected(_))));
    }

    /// Drops the current picture: a stopped or failed view's last frame is not one.
    pub fn clear(&self) {
        *self.latest.lock().unwrap() = None;
    }

    /// The frame last sent, if any has been since the last `clear`.
    pub fn latest(&self) -> Option<Arc<Frame>> {
        self.latest.lock().unwrap().clone()
    }

    pub fn clients(&self) -> usize {
        self.clients.lock().unwrap().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(n: u16) -> Arc<Frame> {
        Arc::new(Frame { width: 1, height: 1, words: vec![n] })
    }

    #[test]
    fn every_subscriber_gets_the_frame_and_a_dropped_one_is_forgotten() {
        let hub = Hub::default();
        let a = hub.subscribe();
        let b = hub.subscribe();
        hub.broadcast(frame(1));
        assert_eq!(a.recv().unwrap().words, vec![1]);
        assert_eq!(b.recv().unwrap().words, vec![1]);
        drop(b);
        hub.broadcast(frame(2));
        assert_eq!(hub.clients(), 1);
    }

    #[test]
    fn a_slow_client_misses_frames_and_does_not_block() {
        let hub = Hub::default();
        let slow = hub.subscribe();
        for n in 0..10 {
            hub.broadcast(frame(n));
        }
        assert_eq!(slow.try_iter().count(), 2, "only two are queued");
        assert_eq!(hub.clients(), 1);
    }
}
