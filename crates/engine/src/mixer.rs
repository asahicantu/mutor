//! Sums the tracks into one stereo signal, applying per-track gain, mute and solo.

use std::sync::Arc;

use crate::buffer::AudioBuffer;
use crate::command::TrackId;
use crate::transport::fade_frames;

/// Largest gain a track can be set to.
const MAX_GAIN: f32 = 2.0;

/// Per-track mixing state. `begin_block` retargets; `advance` moves `current_gain`
/// toward `target_gain` by `step` per frame, so a ramp spans blocks.
struct TrackState {
    gain: f32,
    muted: bool,
    soloed: bool,
    current_gain: f32,
    target_gain: f32,
    step: f32,
}

/// Mixes a fixed set of tracks. All storage is allocated in `new`.
pub(crate) struct Mixer {
    tracks: Vec<Arc<AudioBuffer>>,
    states: Vec<TrackState>,
    ramp_frames: f32,
}

impl Mixer {
    pub fn new(tracks: Vec<Arc<AudioBuffer>>, sample_rate: u32) -> Self {
        let states = tracks
            .iter()
            .map(|_| TrackState {
                gain: 1.0,
                muted: false,
                soloed: false,
                current_gain: 1.0,
                target_gain: 1.0,
                step: 0.0,
            })
            .collect();
        Self {
            tracks,
            states,
            ramp_frames: fade_frames(sample_rate) as f32,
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

    /// Starts a block: a changed gain/mute/solo sets a new ramp of the fixed fade length.
    pub fn begin_block(&mut self) {
        let any_solo = self.states.iter().any(|s| s.soloed);
        for state in &mut self.states {
            let target = effective_gain(state.gain, state.muted, state.soloed, any_solo);
            if target != state.target_gain {
                state.target_gain = target;
                state.step = (target - state.current_gain) / self.ramp_frames;
            }
        }
    }

    /// Moves every ramping gain one frame toward its target; call once per output frame.
    pub fn advance(&mut self) {
        for s in &mut self.states {
            if s.current_gain == s.target_gain {
                continue;
            }
            s.current_gain += s.step;
            if (s.step > 0.0 && s.current_gain >= s.target_gain)
                || (s.step < 0.0 && s.current_gain <= s.target_gain)
            {
                s.current_gain = s.target_gain;
            }
        }
    }

    /// Mixed stereo sample at `source_frame` with the current gains. Past a track's end it contributes silence.
    pub fn frame(&self, source_frame: u64) -> (f32, f32) {
        let Ok(index) = usize::try_from(source_frame) else {
            return (0.0, 0.0);
        };
        self.tracks
            .iter()
            .zip(&self.states)
            .fold((0.0, 0.0), |(l, r), (track, state)| {
                let gain = state.current_gain;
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

    /// Runs the ramps to completion.
    fn settle(mixer: &mut Mixer) {
        mixer.begin_block();
        for _ in 0..300 {
            mixer.advance();
        }
    }

    fn two_tracks() -> Mixer {
        Mixer::new(vec![track(0.1, 1000), track(0.2, 1000)], 48_000)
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
        settle(&mut mixer);
        assert_close(mixer.frame(0), (0.3, 0.3));
    }

    #[test]
    fn mute_silences_track() {
        let mut mixer = two_tracks();
        mixer.set_mute(1, true);
        settle(&mut mixer);
        assert_close(mixer.frame(0), (0.1, 0.1));
    }

    #[test]
    fn solo_plays_only_soloed_tracks() {
        let mut mixer = two_tracks();
        mixer.set_solo(1, true);
        settle(&mut mixer);
        assert_close(mixer.frame(0), (0.2, 0.2));
    }

    #[test]
    fn mute_beats_solo() {
        let mut mixer = two_tracks();
        mixer.set_solo(1, true);
        mixer.set_mute(1, true);
        settle(&mut mixer);
        assert_close(mixer.frame(0), (0.0, 0.0));
    }

    #[test]
    fn gain_scales_track() {
        let mut mixer = two_tracks();
        mixer.set_gain(0, 2.0);
        settle(&mut mixer);
        assert_close(mixer.frame(0), (0.4, 0.4));

        mixer.set_gain(0, 9.0);
        settle(&mut mixer);
        assert_close(mixer.frame(0), (2.0 * 0.1 + 0.2, 2.0 * 0.1 + 0.2));
    }

    #[test]
    fn shorter_track_reads_as_silence() {
        let mut mixer = Mixer::new(vec![track(0.1, 10), track(0.2, 5)], 48_000);
        settle(&mut mixer);
        assert_close(mixer.frame(7), (0.1, 0.1));
        assert_eq!(mixer.length(), 10);
    }

    #[test]
    fn unknown_track_id_is_ignored() {
        let mut mixer = two_tracks();
        mixer.set_gain(99, 0.0);
        mixer.set_mute(99, true);
        mixer.set_solo(99, true);
        settle(&mut mixer);
        assert_close(mixer.frame(0), (0.3, 0.3));
    }

    fn assert_near(actual: f32, expected: f32) {
        assert!((actual - expected).abs() < 1e-4, "{actual} != {expected}");
    }

    /// Left-channel gain of a track whose samples are all 1.0.
    fn gain_now(mixer: &Mixer) -> f32 {
        mixer.frame(0).0
    }

    #[test]
    fn gain_ramp_is_fixed_5ms_across_small_blocks() {
        let mut mixer = Mixer::new(vec![track(1.0, 1000)], 48_000);
        mixer.begin_block();
        mixer.set_gain(0, 0.0);
        // 240 frames = 5 ms at 48 kHz, delivered in 64-frame blocks.
        let mut seen = Vec::new();
        for _ in 0..4 {
            mixer.begin_block();
            for _ in 0..64 {
                mixer.advance();
                seen.push(gain_now(&mixer));
            }
        }
        assert_near(seen[119], 0.5);
        assert_near(seen[239], 0.0);
        assert!(seen.windows(2).all(|w| w[1] <= w[0]));
        assert_near(seen[255], 0.0);
    }

    #[test]
    fn mute_ramps_too() {
        let mut mixer = Mixer::new(vec![track(1.0, 1000)], 48_000);
        mixer.begin_block();
        mixer.set_mute(0, true);
        mixer.begin_block();
        for _ in 0..120 {
            mixer.advance();
        }
        assert_near(gain_now(&mixer), 0.5);
    }

    #[test]
    fn nan_gain_is_ignored() {
        let mut mixer = two_tracks();
        mixer.set_gain(0, f32::NAN);
        settle(&mut mixer);
        assert_close(mixer.frame(0), (0.3, 0.3));
    }
}
