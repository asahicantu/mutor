//! Forward and reverse transport state machine. Holds no audio, performs no I/O.

use crate::command::{Direction, LoopRegion, PlayState};

/// Why a loop region was rejected.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LoopError {
    /// The region is empty once clamped to the track length.
    Empty,
}

/// Tracks play state and position (in frames) over a track of fixed length.
#[derive(Debug)]
pub(crate) struct Transport {
    length: u64,
    position: u64,
    state: PlayState,
    direction: Direction,
    loop_region: Option<LoopRegion>,
    /// True once the loop has wrapped, so only then does its leading edge fade in.
    wrapped: bool,
}

impl Transport {
    /// Creates a stopped, forward transport at frame 0 for a track of `length` frames.
    pub fn new(length: u64) -> Self {
        Self {
            length,
            position: 0,
            state: PlayState::Stopped,
            direction: Direction::Forward,
            loop_region: None,
            wrapped: false,
        }
    }

    /// Sets the playback direction; a switch on a loop edge is moved to the far edge so playback stays in the loop.
    pub fn set_direction(&mut self, direction: Direction) {
        if direction != self.direction
            && let Some(region) = self.loop_region
        {
            // Without this, the next read would fall outside the loop, past the edge the wrap just set.
            if direction == Direction::Forward && self.position == region.end {
                self.position = region.start;
            } else if direction == Direction::Reverse && self.position == region.start {
                self.position = region.end;
            }
        }
        self.direction = direction;
    }

    /// Returns the current playback direction.
    pub fn direction(&self) -> Direction {
        self.direction
    }

    /// Sets or clears (`None`) the loop. `end` is clamped to the track length;
    /// an empty result is rejected and leaves the current loop unchanged.
    pub fn set_loop(&mut self, region: Option<LoopRegion>) -> Result<(), LoopError> {
        let Some(region) = region else {
            self.wrapped = false;
            self.loop_region = None;
            return Ok(());
        };
        let end = region.end.min(self.length);
        if region.start >= end {
            return Err(LoopError::Empty);
        }
        self.wrapped = false;
        self.loop_region = Some(LoopRegion {
            start: region.start,
            end,
        });
        Ok(())
    }

    pub fn loop_region(&self) -> Option<LoopRegion> {
        self.loop_region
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

    /// Stops and rewinds to the loop start, or to frame 0 without a loop.
    pub fn stop(&mut self) {
        self.state = PlayState::Stopped;
        self.wrapped = false;
        self.position = self.loop_region.map_or(0, |region| region.start);
    }

    /// Moves the position to `frame`, clamped to the track length.
    pub fn seek(&mut self, frame: u64) {
        self.position = frame.min(self.length);
        self.wrapped = false;
    }

    pub fn wrapped(&self) -> bool {
        self.wrapped
    }

    /// Returns the frame to read now and advances by one, or `None` unless playing.
    pub fn next_frame(&mut self) -> Option<u64> {
        if self.state != PlayState::Playing {
            return None;
        }
        match self.direction {
            Direction::Forward => self.next_forward(),
            Direction::Reverse => self.next_reverse(),
        }
    }

    fn next_forward(&mut self) -> Option<u64> {
        // Guards against an empty track, where no frame can be read.
        if self.position >= self.length {
            self.stop();
            return None;
        }
        let frame = self.position;
        self.position += 1;
        // Wrap only when the frame just read ends the loop; a seek outside it plays on.
        if let Some(region) = self.loop_region
            && frame >= region.start
            && self.position == region.end
        {
            self.position = region.start;
            self.wrapped = true;
            return Some(frame);
        }
        if self.position == self.length {
            self.stop();
        }
        Some(frame)
    }

    fn next_reverse(&mut self) -> Option<u64> {
        if self.position == 0 {
            self.stop();
            return None;
        }
        self.position -= 1;
        let frame = self.position;
        // Reading the loop start jumps back to the loop end, so playback runs down through the loop.
        if let Some(region) = self.loop_region
            && frame == region.start
        {
            self.position = region.end;
            self.wrapped = true;
            return Some(frame);
        }
        if frame == 0 {
            self.state = PlayState::Stopped;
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

/// Length of every anti-click fade (loop edges, declick, gain ramps), in milliseconds.
pub(crate) const LOOP_FADE_MS: u32 = 5;

/// Fade length in frames at `sample_rate`, at least 1.
pub(crate) fn fade_frames(sample_rate: u32) -> u32 {
    (sample_rate * LOOP_FADE_MS / 1000).max(1)
}

/// Gain in `0.0..=1.0` for `frame`, ramping up after the loop start (if `rise`) and down
/// before its end (if `fall`). Frames outside the region, or a zero fade, get 1.0.
pub(crate) fn loop_edge_gain(
    frame: u64,
    region: LoopRegion,
    fade_frames: u64,
    rise: bool,
    fall: bool,
) -> f32 {
    let len = region.end.saturating_sub(region.start);
    let fade = fade_frames.min(len / 2);
    if fade == 0 || frame < region.start || frame >= region.end {
        return 1.0;
    }
    let up = if rise {
        (frame - region.start) as f32 / fade as f32
    } else {
        1.0
    };
    let down = if fall {
        (region.end - frame) as f32 / fade as f32
    } else {
        1.0
    };
    up.min(down).min(1.0)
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

    #[test]
    fn empty_track_play_yields_nothing() {
        let mut t = Transport::new(0);
        t.play();
        assert_eq!(t.next_frame(), None);
        assert_eq!(t.state(), PlayState::Stopped);
    }

    #[test]
    fn play_at_end_yields_nothing() {
        let mut t = Transport::new(100);
        t.seek(100);
        t.play();
        assert_eq!(t.next_frame(), None);
        assert_eq!(t.state(), PlayState::Stopped);
        assert_eq!(t.position(), 0);
    }

    #[test]
    fn forward_loop_wraps() {
        let mut t = Transport::new(100);
        t.set_loop(Some(LoopRegion { start: 10, end: 20 })).unwrap();
        t.seek(18);
        t.play();
        assert_eq!(t.next_frame(), Some(18));
        assert_eq!(t.next_frame(), Some(19));
        assert_eq!(t.next_frame(), Some(10));
        assert_eq!(t.next_frame(), Some(11));
    }

    #[test]
    fn seek_outside_loop_plays_until_end() {
        let mut t = Transport::new(100);
        t.set_loop(Some(LoopRegion { start: 10, end: 20 })).unwrap();
        t.seek(30);
        t.play();
        for frame in 30..100 {
            assert_eq!(t.next_frame(), Some(frame));
        }
        assert_eq!(t.next_frame(), None);
    }

    #[test]
    fn set_loop_clamps_and_rejects_empty() {
        let mut t = Transport::new(100);
        assert_eq!(
            t.set_loop(Some(LoopRegion {
                start: 90,
                end: 500
            })),
            Ok(())
        );
        assert_eq!(
            t.loop_region(),
            Some(LoopRegion {
                start: 90,
                end: 100
            })
        );
        assert_eq!(
            t.set_loop(Some(LoopRegion {
                start: 100,
                end: 500
            })),
            Err(LoopError::Empty)
        );
        assert_eq!(
            t.set_loop(Some(LoopRegion { start: 5, end: 5 })),
            Err(LoopError::Empty)
        );
        assert_eq!(
            t.loop_region(),
            Some(LoopRegion {
                start: 90,
                end: 100
            })
        );
    }

    #[test]
    fn clear_loop() {
        let mut t = Transport::new(100);
        t.set_loop(Some(LoopRegion { start: 10, end: 20 })).unwrap();
        assert_eq!(t.set_loop(None), Ok(()));
        assert_eq!(t.loop_region(), None);
    }

    #[test]
    fn stop_returns_to_loop_start() {
        let mut t = Transport::new(100);
        t.set_loop(Some(LoopRegion { start: 10, end: 20 })).unwrap();
        t.seek(15);
        t.play();
        t.stop();
        assert_eq!(t.position(), 10);
    }

    #[test]
    fn forward_loop_ending_at_length_wraps() {
        let mut t = Transport::new(100);
        t.set_loop(Some(LoopRegion {
            start: 90,
            end: 100,
        }))
        .unwrap();
        t.seek(98);
        t.play();
        assert_eq!(t.next_frame(), Some(98));
        assert_eq!(t.next_frame(), Some(99));
        assert_eq!(t.next_frame(), Some(90));
    }

    #[test]
    fn direction_defaults_forward() {
        assert_eq!(Transport::new(100).direction(), Direction::Forward);
    }

    #[test]
    fn reverse_reads_backwards() {
        let mut t = Transport::new(100);
        t.seek(5);
        t.set_direction(Direction::Reverse);
        t.play();
        assert_eq!(t.next_frame(), Some(4));
        assert_eq!(t.next_frame(), Some(3));
        assert_eq!(t.next_frame(), Some(2));
    }

    #[test]
    fn reverse_loop_wraps() {
        let mut t = Transport::new(100);
        t.set_loop(Some(LoopRegion { start: 10, end: 20 })).unwrap();
        t.seek(11);
        t.set_direction(Direction::Reverse);
        t.play();
        assert_eq!(t.next_frame(), Some(10));
        assert_eq!(t.next_frame(), Some(19));
        assert_eq!(t.next_frame(), Some(18));
    }

    #[test]
    fn reverse_at_zero_stops() {
        let mut t = Transport::new(100);
        t.seek(1);
        t.set_direction(Direction::Reverse);
        t.play();
        assert_eq!(t.next_frame(), Some(0));
        assert_eq!(t.next_frame(), None);
        assert_eq!(t.state(), PlayState::Stopped);
    }

    #[test]
    fn reverse_from_zero_yields_nothing() {
        let mut t = Transport::new(100);
        t.seek(0);
        t.set_direction(Direction::Reverse);
        t.play();
        assert_eq!(t.next_frame(), None);
        assert_eq!(t.state(), PlayState::Stopped);
        assert_eq!(t.position(), 0);
    }

    #[test]
    fn reverse_loop_starting_at_zero_wraps() {
        let mut t = Transport::new(100);
        t.set_loop(Some(LoopRegion { start: 0, end: 10 })).unwrap();
        t.seek(1);
        t.set_direction(Direction::Reverse);
        t.play();
        assert_eq!(t.next_frame(), Some(0));
        assert_eq!(t.next_frame(), Some(9));
    }

    #[test]
    fn switch_to_forward_after_reverse_wrap_stays_in_loop() {
        let mut t = Transport::new(100);
        t.set_loop(Some(LoopRegion { start: 10, end: 20 })).unwrap();
        t.seek(11);
        t.set_direction(Direction::Reverse);
        t.play();
        assert_eq!(t.next_frame(), Some(10));
        t.set_direction(Direction::Forward);
        assert_eq!(t.next_frame(), Some(10));
    }

    #[test]
    fn switch_to_reverse_after_forward_wrap_stays_in_loop() {
        let mut t = Transport::new(100);
        t.set_loop(Some(LoopRegion { start: 10, end: 20 })).unwrap();
        t.seek(19);
        t.play();
        assert_eq!(t.next_frame(), Some(19));
        t.set_direction(Direction::Reverse);
        assert_eq!(t.next_frame(), Some(19));
    }

    #[test]
    fn loop_edge_gain_fades_at_edges() {
        let region = LoopRegion {
            start: 100,
            end: 200,
        };
        assert_eq!(loop_edge_gain(100, region, 10, true, true), 0.0);
        assert_eq!(loop_edge_gain(105, region, 10, true, true), 0.5);
        assert_eq!(loop_edge_gain(110, region, 10, true, true), 1.0);
        assert_eq!(loop_edge_gain(195, region, 10, true, true), 0.5);
        assert_eq!(loop_edge_gain(150, region, 10, true, true), 1.0);
    }

    #[test]
    fn loop_edge_gain_can_skip_an_edge() {
        let region = LoopRegion {
            start: 100,
            end: 200,
        };
        assert_eq!(loop_edge_gain(100, region, 10, false, true), 1.0);
        assert_eq!(loop_edge_gain(195, region, 10, false, true), 0.5);
        assert_eq!(loop_edge_gain(195, region, 10, true, false), 1.0);
    }

    #[test]
    fn wrapped_is_set_by_a_wrap_and_cleared_by_seek() {
        let mut t = Transport::new(100);
        t.set_loop(Some(LoopRegion { start: 10, end: 20 })).unwrap();
        t.seek(18);
        t.play();
        t.next_frame();
        assert!(!t.wrapped());
        t.next_frame();
        assert!(t.wrapped());
        t.seek(18);
        assert!(!t.wrapped());
    }

    #[test]
    fn loop_edge_gain_short_region() {
        let region = LoopRegion {
            start: 100,
            end: 110,
        };
        assert_eq!(loop_edge_gain(105, region, 10, true, true), 1.0);
        assert_eq!(loop_edge_gain(100, region, 10, true, true), 0.0);
    }

    #[test]
    fn loop_edge_gain_outside_is_one() {
        let region = LoopRegion {
            start: 100,
            end: 200,
        };
        assert_eq!(loop_edge_gain(50, region, 10, true, true), 1.0);
        assert_eq!(loop_edge_gain(200, region, 10, true, true), 1.0);
    }

    #[test]
    fn loop_edge_gain_zero_fade_is_one() {
        let region = LoopRegion {
            start: 100,
            end: 200,
        };
        assert_eq!(loop_edge_gain(100, region, 0, true, true), 1.0);
    }
}
