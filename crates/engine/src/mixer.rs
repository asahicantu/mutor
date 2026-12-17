//! Sums the tracks into one stereo signal, applying per-track gain, mute and solo.

use std::sync::Arc;

use crate::buffer::AudioBuffer;
use crate::command::TrackId;

/// Largest gain a track can be set to.
const MAX_GAIN: f32 = 2.0;

/// Per-track mixing state. `begin_block` moves `current_gain` to the previous
/// `target_gain` and recomputes `target_gain`; frames ramp between the two.
struct TrackState {
    gain: f32,
    muted: bool,
    soloed: bool,
    current_gain: f32,
    target_gain: f32,
}

/// Mixes a fixed set of tracks. All storage is allocated in `new`.
pub struct Mixer {
    tracks: Vec<Arc<AudioBuffer>>,
    states: Vec<TrackState>,
    block_frames: usize,
}

impl Mixer {
    pub fn new(tracks: Vec<Arc<AudioBuffer>>) -> Self {
        let states = tracks
            .iter()
            .map(|_| TrackState {
                gain: 1.0,
                muted: false,
                soloed: false,
                current_gain: 1.0,
                target_gain: 1.0,
            })
            .collect();
        Self {
            tracks,
            states,
            block_frames: 0,
        }
    }

    /// Ignores NaN so a bad value can never reach the mix.
    pub fn set_gain(&mut self, id: TrackId, gain: f32) {
        if gain.is_nan() {
            return;
        }
        if let Some(state) = self.states.get_mut(id) {
            state.gain = gain.clamp(0.0, MAX_GAIN);
        }
    }

    pub fn set_mute(&mut self, id: TrackId, muted: bool) {
        if let Some(state) = self.states.get_mut(id) {
            state.muted = muted;
        }
    }

    pub fn set_solo(&mut self, id: TrackId, soloed: bool) {
        if let Some(state) = self.states.get_mut(id) {
            state.soloed = soloed;
        }
    }

    /// Starts a block of `frames`: each track ramps from its last target to its new one.
    pub fn begin_block(&mut self, frames: usize) {
        self.block_frames = frames;
        let any_solo = self.states.iter().any(|s| s.soloed);
        for state in &mut self.states {
            state.current_gain = state.target_gain;
            state.target_gain = effective_gain(state.gain, state.muted, state.soloed, any_solo);
        }
    }

    /// Mixed stereo sample at `source_frame`. Past a track's end it contributes silence.
    pub fn frame(&self, index_in_block: usize, source_frame: u64) -> (f32, f32) {
        let Ok(index) = usize::try_from(source_frame) else {
            return (0.0, 0.0);
        };
        self.tracks
            .iter()
            .zip(&self.states)
            .fold((0.0, 0.0), |(l, r), (track, state)| {
                let gain = ramp(
                    state.current_gain,
                    state.target_gain,
                    index_in_block,
                    self.block_frames,
                );
                let left = track.left.get(index).copied().unwrap_or(0.0);
                let right = track.right.get(index).copied().unwrap_or(0.0);
                (l + left * gain, r + right * gain)
            })
    }

    /// Frame count of the longest track.
    pub fn length(&self) -> u64 {
        self.tracks.iter().map(|t| t.frames()).max().unwrap_or(0)
    }
}

/// Linear ramp from `current` to `target`, reaching `target` on the block's last frame.
fn ramp(current: f32, target: f32, index_in_block: usize, frames: usize) -> f32 {
    if frames == 0 {
        return target;
    }
    current + (target - current) * (index_in_block + 1) as f32 / frames as f32
}

/// Gain a track contributes: mute wins over solo, and solo silences unsoloed tracks.
fn effective_gain(gain: f32, muted: bool, soloed: bool, any_solo: bool) -> f32 {
    if muted || (any_solo && !soloed) {
        0.0
    } else {
        gain
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(value: f32, frames: usize) -> Arc<AudioBuffer> {
        Arc::new(AudioBuffer {
            sample_rate: 48_000,
            left: vec![value; frames],
            right: vec![value; frames],
        })
    }

    fn two_tracks() -> Mixer {
        Mixer::new(vec![track(0.1, 1000), track(0.2, 1000)])
    }

    fn assert_close(actual: (f32, f32), expected: (f32, f32)) {
        assert!(
            (actual.0 - expected.0).abs() < 1e-6,
            "left {actual:?} != {expected:?}"
        );
        assert!(
            (actual.1 - expected.1).abs() < 1e-6,
            "right {actual:?} != {expected:?}"
        );
    }

    #[test]
    fn mixes_tracks_by_sum() {
        let mut mixer = two_tracks();
        mixer.begin_block(64);
        mixer.begin_block(64);
        assert_close(mixer.frame(0, 0), (0.3, 0.3));
    }

    #[test]
    fn mute_silences_track() {
        let mut mixer = two_tracks();
        mixer.set_mute(1, true);
        mixer.begin_block(64);
        mixer.begin_block(64);
        assert_close(mixer.frame(0, 0), (0.1, 0.1));
    }

    #[test]
    fn solo_plays_only_soloed_tracks() {
        let mut mixer = two_tracks();
        mixer.set_solo(1, true);
        mixer.begin_block(64);
        mixer.begin_block(64);
        assert_close(mixer.frame(0, 0), (0.2, 0.2));
    }

    #[test]
    fn mute_beats_solo() {
        let mut mixer = two_tracks();
        mixer.set_solo(1, true);
        mixer.set_mute(1, true);
        mixer.begin_block(64);
        mixer.begin_block(64);
        assert_close(mixer.frame(0, 0), (0.0, 0.0));
    }

    #[test]
    fn gain_scales_track() {
        let mut mixer = two_tracks();
        mixer.set_gain(0, 2.0);
        mixer.begin_block(64);
        mixer.begin_block(64);
        assert_close(mixer.frame(0, 0), (0.4, 0.4));

        mixer.set_gain(0, 9.0);
        mixer.begin_block(64);
        mixer.begin_block(64);
        assert_close(mixer.frame(0, 0), (2.0 * 0.1 + 0.2, 2.0 * 0.1 + 0.2));
    }

    #[test]
    fn shorter_track_reads_as_silence() {
        let mut mixer = Mixer::new(vec![track(0.1, 10), track(0.2, 5)]);
        mixer.begin_block(64);
        mixer.begin_block(64);
        assert_close(mixer.frame(0, 7), (0.1, 0.1));
        assert_eq!(mixer.length(), 10);
    }

    #[test]
    fn unknown_track_id_is_ignored() {
        let mut mixer = two_tracks();
        mixer.set_gain(99, 0.0);
        mixer.set_mute(99, true);
        mixer.set_solo(99, true);
        mixer.begin_block(64);
        mixer.begin_block(64);
        assert_close(mixer.frame(0, 0), (0.3, 0.3));
    }

    /// Left-channel gain of a track whose samples are all 1.0.
    fn gain_at(mixer: &Mixer, index: usize) -> f32 {
        mixer.frame(index, 0).0
    }

    fn assert_near(actual: f32, expected: f32) {
        assert!((actual - expected).abs() < 1e-5, "{actual} != {expected}");
    }

    #[test]
    fn gain_change_ramps_over_one_block() {
        let mut mixer = Mixer::new(vec![track(1.0, 1000)]);
        mixer.begin_block(100);
        mixer.set_gain(0, 0.0);
        mixer.begin_block(100);
        assert_near(gain_at(&mixer, 0), 0.99);
        assert_near(gain_at(&mixer, 49), 0.5);
        assert_near(gain_at(&mixer, 99), 0.0);

        mixer.begin_block(100);
        for index in 0..100 {
            assert_near(gain_at(&mixer, index), 0.0);
        }
    }

    #[test]
    fn mute_ramps_too() {
        let mut mixer = Mixer::new(vec![track(1.0, 1000)]);
        mixer.begin_block(100);
        mixer.set_mute(0, true);
        mixer.begin_block(100);
        assert_near(gain_at(&mixer, 49), 0.5);
        assert_near(gain_at(&mixer, 99), 0.0);
    }

    #[test]
    fn nan_gain_is_ignored() {
        let mut mixer = two_tracks();
        mixer.set_gain(0, f32::NAN);
        mixer.begin_block(64);
        mixer.begin_block(64);
        assert_close(mixer.frame(0, 0), (0.3, 0.3));
    }
}
