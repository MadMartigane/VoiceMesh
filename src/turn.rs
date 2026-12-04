//! Local turn-taking: Silero VAD and Pipecat Smart Turn v3, run in the page
//! (pure-Rust ONNX inference with `tract`, compiled to WebAssembly).
//!
//! As in Pipecat's reference pipeline (`record_and_predict.py` of
//! `pipecat-ai/smart-turn`, and Pipecat's `SmartTurnParams`): the VAD looks at
//! every 32 ms frame; once the user has spoken and then been silent for a short
//! moment, Smart Turn looks at the last 8 s of the turn and says whether the
//! turn is complete. If it is not, the page keeps listening; after a longer
//! silence the turn ends anyway. Speech that starts while a reply is in
//! flight interrupts it (barge-in).
//!
//! [`TurnDetector`] is the state machine (tested without models);
//! [`TurnModels`] runs the two networks.

use std::collections::VecDeque;

use tract_onnx::prelude::*;

use crate::mel::{self, MelExtractor};

/// Samples per VAD frame at 16 kHz (Silero's window).
pub const FRAME_SAMPLES: usize = 512;

/// Samples of past audio Silero sees before each frame.
const VAD_CONTEXT: usize = 64;

/// Silero's state is reset every 5 s, as in Smart Turn's reference script.
const VAD_RESET_FRAMES: usize = 5 * 16_000 / FRAME_SAMPLES;

/// Tuning of the turn-taking, in 32 ms frames.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TurnParams {
    /// Speech probability above which a frame counts as speech.
    pub speech_threshold: f32,
    /// Speech frames in a row that start a turn (and trigger a barge-in).
    pub start_frames: usize,
    /// Silent frames after speech before Smart Turn is asked.
    pub pause_frames: usize,
    /// Silent frames after which the turn ends even if Smart Turn said "not yet".
    pub max_silence_frames: usize,
    /// Smart Turn probability above which the turn is complete.
    pub complete_threshold: f32,
    /// Frames kept before the start of speech.
    pub pre_speech_frames: usize,
}

impl Default for TurnParams {
    /// Pipecat's defaults with Smart Turn: VAD confidence 0.7, start 0.2 s,
    /// stop 0.2 s; Smart Turn fallback after 3 s of silence; 0.5 decision
    /// threshold; 0.2 s of pre-speech audio as in the reference script.
    fn default() -> Self {
        Self {
            speech_threshold: 0.7,
            start_frames: 6,
            pause_frames: 6,
            max_silence_frames: 94,
            complete_threshold: 0.5,
            pre_speech_frames: 7,
        }
    }
}

/// What the page should do after a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnAction {
    /// The user started speaking: interrupt a reply in flight.
    SpeechStarted,
    /// The user paused: run Smart Turn on [`TurnDetector::turn_audio`], then
    /// call [`TurnDetector::smart_turn_result`].
    CheckTurn,
    /// The turn is over: commit the segment.
    EndTurn(EndReason),
}

/// Why a turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    SmartTurn,
    Silence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Speaking,
    /// Silent after speech; `checked` once Smart Turn has answered "not yet".
    Paused {
        silent: usize,
        checked: bool,
    },
    /// Smart Turn is running.
    Checking {
        silent: usize,
    },
}

/// The turn-taking state machine.
pub struct TurnDetector {
    params: TurnParams,
    phase: Phase,
    speech_run: usize,
    pre_speech: VecDeque<Vec<f32>>,
    turn: Vec<f32>,
}

impl TurnDetector {
    pub fn new(params: TurnParams) -> Self {
        Self {
            params,
            phase: Phase::Idle,
            speech_run: 0,
            pre_speech: VecDeque::new(),
            turn: Vec::new(),
        }
    }

    /// True between the start of speech and the end of the turn.
    #[cfg(test)]
    pub fn in_turn(&self) -> bool {
        self.phase != Phase::Idle
    }

    /// The audio of the current turn (at most the last 8 s).
    pub fn turn_audio(&self) -> &[f32] {
        &self.turn
    }

    fn keep(&mut self, frame: &[f32]) {
        self.turn.extend_from_slice(frame);
        if self.turn.len() > mel::SAMPLES {
            let excess = self.turn.len() - mel::SAMPLES;
            self.turn.drain(..excess);
        }
    }

    fn end(&mut self, reason: EndReason) -> Option<TurnAction> {
        self.phase = Phase::Idle;
        self.speech_run = 0;
        self.turn.clear();
        self.pre_speech.clear();
        Some(TurnAction::EndTurn(reason))
    }

    /// Feeds one frame and its speech probability.
    pub fn push(&mut self, frame: &[f32], probability: f32) -> Option<TurnAction> {
        let speech = probability >= self.params.speech_threshold;
        self.speech_run = if speech { self.speech_run + 1 } else { 0 };
        match self.phase {
            Phase::Idle => {
                self.pre_speech.push_back(frame.to_vec());
                while self.pre_speech.len()
                    > self.params.pre_speech_frames + self.params.start_frames
                {
                    self.pre_speech.pop_front();
                }
                if self.speech_run >= self.params.start_frames {
                    self.phase = Phase::Speaking;
                    self.turn.clear();
                    let frames: Vec<Vec<f32>> = self.pre_speech.drain(..).collect();
                    for kept in frames {
                        self.keep(&kept);
                    }
                    return Some(TurnAction::SpeechStarted);
                }
                None
            }
            Phase::Speaking => {
                self.keep(frame);
                if !speech {
                    self.phase = Phase::Paused {
                        silent: 1,
                        checked: false,
                    };
                    return self.after_silence(1, false);
                }
                None
            }
            Phase::Paused { silent, checked } => {
                self.keep(frame);
                if speech {
                    // Speech again: the same turn goes on.
                    self.phase = Phase::Speaking;
                    return None;
                }
                let silent = silent + 1;
                self.phase = Phase::Paused { silent, checked };
                self.after_silence(silent, checked)
            }
            Phase::Checking { silent } => {
                self.keep(frame);
                if speech {
                    self.phase = Phase::Speaking;
                    return None;
                }
                let silent = silent + 1;
                self.phase = Phase::Checking { silent };
                if silent >= self.params.max_silence_frames {
                    return self.end(EndReason::Silence);
                }
                None
            }
        }
    }

    fn after_silence(&mut self, silent: usize, checked: bool) -> Option<TurnAction> {
        if silent >= self.params.max_silence_frames {
            return self.end(EndReason::Silence);
        }
        if !checked && silent >= self.params.pause_frames {
            self.phase = Phase::Checking { silent };
            return Some(TurnAction::CheckTurn);
        }
        None
    }

    /// The answer of Smart Turn to the last [`TurnAction::CheckTurn`].
    pub fn smart_turn_result(&mut self, probability: f32) -> Option<TurnAction> {
        let Phase::Checking { silent } = self.phase else {
            // The user spoke again meanwhile: the answer is stale.
            return None;
        };
        if probability >= self.params.complete_threshold {
            return self.end(EndReason::SmartTurn);
        }
        self.phase = Phase::Paused {
            silent,
            checked: true,
        };
        None
    }

    /// Forgets the current turn (Stop, or a turn committed by other means).
    pub fn reset(&mut self) {
        self.phase = Phase::Idle;
        self.speech_run = 0;
        self.turn.clear();
        self.pre_speech.clear();
    }
}

type Model = Arc<TypedRunnableModel>;

/// Silero VAD (`silero_vad_16k_op15.onnx`, 16 kHz only, no `If` operator).
pub struct SileroVad {
    model: Model,
    state: Tensor,
    context: Vec<f32>,
    frames: usize,
}

/// Pipecat Smart Turn v3 and its feature extractor.
pub struct SmartTurn {
    model: Model,
    mel: MelExtractor,
}

/// Both networks, loaded from the bytes of their ONNX files.
pub struct TurnModels {
    pub vad: SileroVad,
    pub smart_turn: SmartTurn,
}

fn optimise(bytes: &[u8]) -> TractResult<Model> {
    tract_onnx::onnx()
        .model_for_read(&mut std::io::Cursor::new(bytes))?
        .into_optimized()?
        .into_runnable()
}

impl SileroVad {
    pub fn load(bytes: &[u8]) -> TractResult<Self> {
        Ok(Self {
            model: optimise(bytes)?,
            state: Tensor::zero::<f32>(&[2, 1, 128])?,
            context: vec![0.0; VAD_CONTEXT],
            frames: 0,
        })
    }

    fn reset(&mut self) -> TractResult<()> {
        self.state = Tensor::zero::<f32>(&[2, 1, 128])?;
        self.context = vec![0.0; VAD_CONTEXT];
        self.frames = 0;
        Ok(())
    }

    /// Speech probability of one frame of [`FRAME_SAMPLES`] samples.
    pub fn probability(&mut self, frame: &[f32]) -> TractResult<f32> {
        let mut input = Vec::with_capacity(VAD_CONTEXT + frame.len());
        input.extend_from_slice(&self.context);
        input.extend_from_slice(frame);
        let length = input.len();
        self.context = input[length - VAD_CONTEXT..].to_vec();
        let input = Tensor::from_shape(&[1, length], &input)?;
        let rate = Tensor::from(16_000_i64);
        let outputs =
            self.model
                .run(tvec!(input.into(), self.state.clone().into(), rate.into()))?;
        let probability = outputs[0]
            .to_plain_array_view::<f32>()?
            .iter()
            .next()
            .copied();
        self.state = outputs[1].clone().into_tensor();
        self.frames += 1;
        if self.frames >= VAD_RESET_FRAMES {
            self.reset()?;
        }
        Ok(probability.unwrap_or(0.0))
    }
}

impl SmartTurn {
    pub fn load(bytes: &[u8]) -> TractResult<Self> {
        Ok(Self {
            model: optimise(bytes)?,
            mel: MelExtractor::new(),
        })
    }

    /// Probability that the turn in `audio` (16 kHz) is complete.
    pub fn probability(&self, audio: &[f32]) -> TractResult<f32> {
        let features = self.mel.features(audio);
        let input = Tensor::from_shape(&[1, mel::N_MELS, mel::FRAMES], &features)?;
        let outputs = self.model.run(tvec!(input.into()))?;
        Ok(outputs[0]
            .to_plain_array_view::<f32>()?
            .iter()
            .next()
            .copied()
            .unwrap_or(0.0))
    }
}

impl TurnModels {
    pub fn load(vad: &[u8], smart_turn: &[u8]) -> Result<Self, String> {
        Ok(Self {
            vad: SileroVad::load(vad).map_err(|error| format!("Silero VAD : {error}"))?,
            smart_turn: SmartTurn::load(smart_turn)
                .map_err(|error| format!("Smart Turn : {error}"))?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> TurnParams {
        TurnParams {
            speech_threshold: 0.5,
            start_frames: 2,
            pause_frames: 3,
            max_silence_frames: 10,
            complete_threshold: 0.5,
            pre_speech_frames: 1,
        }
    }

    const FRAME: [f32; 4] = [0.1; 4];

    fn feed(detector: &mut TurnDetector, probabilities: &[f32]) -> Vec<TurnAction> {
        probabilities
            .iter()
            .filter_map(|p| detector.push(&FRAME, *p))
            .collect()
    }

    #[test]
    fn short_noise_does_not_start_a_turn() {
        let mut detector = TurnDetector::new(params());
        assert!(feed(&mut detector, &[0.9, 0.1, 0.9, 0.1]).is_empty());
        assert!(!detector.in_turn());
    }

    #[test]
    fn speech_then_pause_asks_smart_turn_once() {
        let mut detector = TurnDetector::new(params());
        assert_eq!(
            feed(&mut detector, &[0.1, 0.1, 0.9, 0.9]),
            [TurnAction::SpeechStarted]
        );
        assert_eq!(
            feed(&mut detector, &[0.1, 0.1, 0.1]),
            [TurnAction::CheckTurn]
        );
        // One pre-speech frame, the two speech frames and the three silent ones.
        assert_eq!(detector.turn_audio().len(), 6 * FRAME.len());
        assert_eq!(
            detector.smart_turn_result(0.9),
            Some(TurnAction::EndTurn(EndReason::SmartTurn))
        );
        assert!(!detector.in_turn());
        assert!(detector.turn_audio().is_empty());
    }

    #[test]
    fn an_incomplete_turn_waits_then_ends_on_silence() {
        let mut detector = TurnDetector::new(params());
        feed(&mut detector, &[0.9, 0.9, 0.1, 0.1, 0.1]);
        assert_eq!(detector.smart_turn_result(0.2), None);
        assert!(detector.in_turn());
        let actions = feed(&mut detector, &[0.1; 7]);
        assert_eq!(actions, [TurnAction::EndTurn(EndReason::Silence)]);
    }

    #[test]
    fn speaking_again_keeps_the_turn_and_drops_a_stale_answer() {
        let mut detector = TurnDetector::new(params());
        feed(&mut detector, &[0.9, 0.9, 0.1, 0.1, 0.1]);
        // The user goes on while Smart Turn runs.
        assert!(feed(&mut detector, &[0.9]).is_empty());
        assert_eq!(detector.smart_turn_result(0.99), None);
        assert!(detector.in_turn());
        // A new pause asks Smart Turn again.
        assert_eq!(
            feed(&mut detector, &[0.1, 0.1, 0.1]),
            [TurnAction::CheckTurn]
        );
    }

    #[test]
    fn silence_ends_the_turn_while_smart_turn_is_slow() {
        let mut detector = TurnDetector::new(params());
        feed(&mut detector, &[0.9, 0.9, 0.1, 0.1, 0.1]);
        let actions = feed(&mut detector, &[0.1; 7]);
        assert_eq!(actions, [TurnAction::EndTurn(EndReason::Silence)]);
        assert_eq!(detector.smart_turn_result(0.9), None);
    }

    #[test]
    fn turn_audio_keeps_at_most_8_seconds() {
        let mut detector = TurnDetector::new(params());
        let frame = vec![0.0; FRAME_SAMPLES];
        for _ in 0..400 {
            detector.push(&frame, 0.9);
        }
        assert_eq!(detector.turn_audio().len(), mel::SAMPLES);
    }

    /// Runs both models from `local/models/` against values computed with
    /// onnxruntime (see `DECISIONS.md`). Needs `just models`:
    /// `cargo test -- --ignored`.
    #[test]
    #[ignore = "needs the models of `just models`"]
    fn models_match_onnxruntime() {
        let read = |name: &str| {
            std::fs::read(format!(
                "{}/local/models/{name}",
                env!("CARGO_MANIFEST_DIR")
            ))
            .expect("run `just models` first")
        };
        let signal = crate::mel::tests::reference_signal();
        let smart_turn = SmartTurn::load(&read("smart-turn-v3.2-gpu.onnx")).expect("loads");
        let probability = smart_turn.probability(&signal).expect("runs");
        assert!((probability - 0.849_733_8).abs() < 1e-3, "{probability}");

        let mut vad = SileroVad::load(&read("silero_vad_16k_op15.onnx")).expect("loads");
        let first = vad.probability(&signal[..FRAME_SAMPLES]).expect("runs");
        let second = vad
            .probability(&signal[FRAME_SAMPLES..2 * FRAME_SAMPLES])
            .expect("runs");
        assert!((first - 0.136_655).abs() < 1e-3, "{first}");
        assert!((second - 0.029_75).abs() < 1e-3, "{second}");
    }
}
