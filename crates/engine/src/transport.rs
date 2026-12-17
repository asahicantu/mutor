//! Forward-only transport state machine. Holds no audio, performs no I/O.

use crate::command::PlayState;

/// Tracks play state and position (in frames) over a track of fixed length.
#[derive(Debug)]
pub struct Transport {
    length: u64,
    position: u64,
    state: PlayState,
}

impl Transport {
    /// Creates a stopped transport at frame 0 for a track of `length` frames.
    pub fn new(length: u64) -> Self {
        Self {
            length,
            position: 0,
            state: PlayState::Stopped,
        }
    }

    pub fn play(&mut self) {
        self.state = PlayState::Playing;
    }

    /// Pauses only a playing transport; a stopped one stays stopped.
    pub fn pause(&mut self) {
        if self.state == PlayState::Playing {
            self.state = PlayState::Paused;
        }
    }

    pub fn stop(&mut self) {
        self.state = PlayState::Stopped;
        self.position = 0;
    }

    /// Moves the position to `frame`, clamped to the track length.
    pub fn seek(&mut self, frame: u64) {
        self.position = frame.min(self.length);
    }

    /// Returns the frame to read now and advances by one, or `None` unless playing.
    pub fn next_frame(&mut self) -> Option<u64> {
        if self.state != PlayState::Playing {
            return None;
        }
        // Guards against an empty track, where no frame can be read.
        if self.position >= self.length {
            self.stop();
            return None;
        }
        let frame = self.position;
        self.position += 1;
        if self.position == self.length {
            self.stop();
        }
        Some(frame)
    }

    pub fn position(&self) -> u64 {
        self.position
    }

    pub fn state(&self) -> PlayState {
        self.state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopped_yields_nothing() {
        assert_eq!(Transport::new(100).next_frame(), None);
    }

    #[test]
    fn forward_reads_consecutive_frames() {
        let mut t = Transport::new(100);
        t.play();
        assert_eq!(t.next_frame(), Some(0));
        assert_eq!(t.next_frame(), Some(1));
        assert_eq!(t.next_frame(), Some(2));
        assert_eq!(t.position(), 3);
    }

    #[test]
    fn forward_end_stops() {
        let mut t = Transport::new(100);
        t.seek(99);
        t.play();
        assert_eq!(t.next_frame(), Some(99));
        assert_eq!(t.next_frame(), None);
        assert_eq!(t.state(), PlayState::Stopped);
        assert_eq!(t.position(), 0);
    }

    #[test]
    fn seek_clamps_to_length() {
        let mut t = Transport::new(100);
        t.seek(1_000);
        assert_eq!(t.position(), 100);
    }

    #[test]
    fn pause_keeps_position() {
        let mut t = Transport::new(100);
        t.play();
        t.next_frame();
        t.next_frame();
        t.next_frame();
        t.pause();
        assert_eq!(t.position(), 3);
        assert_eq!(t.next_frame(), None);
        assert_eq!(t.state(), PlayState::Paused);
    }

    #[test]
    fn stop_resets_to_zero() {
        let mut t = Transport::new(100);
        t.play();
        t.next_frame();
        t.next_frame();
        t.next_frame();
        t.stop();
        assert_eq!(t.position(), 0);
        assert_eq!(t.state(), PlayState::Stopped);
    }
}
