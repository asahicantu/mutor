//! Shared command and state types used across the engine.

/// Transport state of a track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayState {
    Stopped,
    Playing,
    Paused,
}

/// Playback direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Forward,
    Reverse,
}

/// A loop range in frames; `end` is exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopRegion {
    pub start: u64,
    pub end: u64,
}

/// Index of a track inside the engine.
pub type TrackId = usize;

/// Slowest playback speed.
pub const MIN_SPEED: f32 = 0.25;
/// Fastest playback speed.
pub const MAX_SPEED: f32 = 1.5;

/// A request sent to the renderer from outside the audio thread.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Play,
    Pause,
    Stop,
    Seek(u64),
    SetDirection(Direction),
    SetLoop(Option<LoopRegion>),
    SetSpeed(f32),
    SetGain(TrackId, f32),
    SetMute(TrackId, bool),
    SetSolo(TrackId, bool),
}
