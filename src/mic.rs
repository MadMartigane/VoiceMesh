//! Microphone capture: `getUserMedia`, an `AudioContext` and the PCM worklet.
//!
//! The worklet (`pcm-worklet.js`, the only JavaScript file) posts 100 ms buffers of
//! 16 kHz mono signed 16-bit little-endian PCM; they are handed to a callback.

use js_sys::{ArrayBuffer, Object, Promise, Reflect, Uint8Array};
use leptos::prelude::window;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AudioContext, AudioWorkletNode, GainNode, MediaStream, MediaStreamAudioSourceNode,
    MediaStreamConstraints, MediaStreamTrack, MessageEvent,
};

/// URL of the worklet module, next to `index.html` (copied by Trunk).
const WORKLET_URL: &str = "pcm-worklet.js";

/// Name the worklet registers its processor under.
const WORKLET_NAME: &str = "pcm-worklet";

/// Sample rate of the PCM produced by the worklet.
pub const SAMPLE_RATE: u32 = 16_000;

/// An open microphone. Dropping it does not release the microphone: call [`Mic::stop`].
pub struct Mic {
    context: AudioContext,
    stream: MediaStream,
    source: MediaStreamAudioSourceNode,
    node: AudioWorkletNode,
    sink: GainNode,
    _on_message: Closure<dyn FnMut(MessageEvent)>,
}

/// Turns a JavaScript exception into a readable message.
fn describe(error: JsValue) -> String {
    if let Some(text) = error.as_string() {
        return text;
    }
    let name = Reflect::get(&error, &"name".into())
        .ok()
        .and_then(|value| value.as_string());
    let message = Reflect::get(&error, &"message".into())
        .ok()
        .and_then(|value| value.as_string());
    match (name, message) {
        (Some(name), Some(message)) => format!("{name} : {message}"),
        (Some(text), None) | (None, Some(text)) => text,
        (None, None) => "erreur inconnue".to_owned(),
    }
}

/// Audio constraints: echo cancellation and noise suppression on, so that the
/// future TTS voice is less likely to be heard again by the microphone.
fn audio_constraints() -> JsValue {
    let constraints = Object::new();
    for name in ["echoCancellation", "noiseSuppression"] {
        let _ = Reflect::set(&constraints, &name.into(), &JsValue::TRUE);
    }
    constraints.into()
}

fn stop_tracks(stream: &MediaStream) {
    for track in stream.get_tracks().iter() {
        if let Ok(track) = track.dyn_into::<MediaStreamTrack>() {
            track.stop();
        }
    }
}

impl Mic {
    /// Opens the microphone and starts delivering PCM chunks to `on_chunk`.
    ///
    /// Call it from a click handler: the `AudioContext` is created before the
    /// first `await`, while the browser still counts the user gesture.
    pub async fn open(on_chunk: impl FnMut(Vec<u8>) + 'static) -> Result<Self, String> {
        let context = AudioContext::new().map_err(describe)?;
        // Ask for the context to start right now, still inside the user gesture
        // (Safari may refuse a `resume()` issued after an `await`). The result is
        // awaited later, in `wire`.
        let started = context.resume().map_err(describe)?;
        let stream = match Self::get_stream().await {
            Ok(stream) => stream,
            Err(error) => {
                let _ = context.close();
                return Err(error);
            }
        };
        match Self::wire(&context, started, &stream, on_chunk).await {
            Ok((source, node, sink, on_message)) => Ok(Self {
                context,
                stream,
                source,
                node,
                sink,
                _on_message: on_message,
            }),
            Err(error) => {
                stop_tracks(&stream);
                let _ = context.close();
                Err(error)
            }
        }
    }

    async fn get_stream() -> Result<MediaStream, String> {
        let devices = window().navigator().media_devices().map_err(describe)?;
        let constraints = MediaStreamConstraints::new();
        constraints.set_audio(&audio_constraints());
        let promise = devices
            .get_user_media_with_constraints(&constraints)
            .map_err(describe)?;
        JsFuture::from(promise)
            .await
            .map_err(describe)?
            .dyn_into::<MediaStream>()
            .map_err(|_| "flux micro inattendu".to_owned())
    }

    async fn wire(
        context: &AudioContext,
        started: Promise,
        stream: &MediaStream,
        mut on_chunk: impl FnMut(Vec<u8>) + 'static,
    ) -> Result<
        (
            MediaStreamAudioSourceNode,
            AudioWorkletNode,
            GainNode,
            Closure<dyn FnMut(MessageEvent)>,
        ),
        String,
    > {
        JsFuture::from(started).await.map_err(describe)?;
        let module = context
            .audio_worklet()
            .map_err(describe)?
            .add_module(WORKLET_URL)
            .map_err(describe)?;
        JsFuture::from(module).await.map_err(describe)?;

        let source = context
            .create_media_stream_source(stream)
            .map_err(describe)?;
        let node = AudioWorkletNode::new(context, WORKLET_NAME).map_err(describe)?;
        let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
            if let Ok(buffer) = event.data().dyn_into::<ArrayBuffer>() {
                on_chunk(Uint8Array::new(&buffer).to_vec());
            }
        });
        node.port()
            .map_err(describe)?
            .set_onmessage(Some(on_message.as_ref().unchecked_ref()));

        // Some browsers only run a worklet that reaches the destination: route it
        // through a muted gain so that nothing is played back.
        let sink = context.create_gain().map_err(describe)?;
        sink.gain().set_value(0.0);
        source.connect_with_audio_node(&node).map_err(describe)?;
        node.connect_with_audio_node(&sink).map_err(describe)?;
        sink.connect_with_audio_node(&context.destination())
            .map_err(describe)?;
        Ok((source, node, sink, on_message))
    }

    /// Releases the microphone and closes the audio context.
    pub fn stop(self) {
        if let Ok(port) = self.node.port() {
            port.set_onmessage(None);
        }
        let _ = self.source.disconnect();
        let _ = self.node.disconnect();
        let _ = self.sink.disconnect();
        stop_tracks(&self.stream);
        let _ = self.context.close();
    }
}

/// Root mean square of a PCM chunk (signed 16-bit little-endian), from 0.0
/// (silence) to 1.0 (full scale). Drives the level meter and the silence chrono.
pub fn rms_level(pcm: &[u8]) -> f32 {
    let mut sum = 0.0_f64;
    let mut count = 0_u32;
    for pair in pcm.as_chunks::<2>().0 {
        let sample = f64::from(i16::from_le_bytes(*pair)) / 32768.0;
        sum += sample * sample;
        count += 1;
    }
    if count == 0 {
        return 0.0;
    }
    #[allow(clippy::cast_possible_truncation)]
    {
        (sum / f64::from(count)).sqrt() as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_has_no_level() {
        assert_eq!(rms_level(&[0; 3200]), 0.0);
        assert_eq!(rms_level(&[]), 0.0);
    }

    #[test]
    fn full_scale_square_wave_is_near_one() {
        let mut pcm = Vec::new();
        for _ in 0..100 {
            pcm.extend_from_slice(&i16::MAX.to_le_bytes());
        }
        assert!(rms_level(&pcm) > 0.99);
    }

    #[test]
    fn ignores_a_trailing_odd_byte() {
        assert_eq!(rms_level(&[0, 0, 7]), 0.0);
    }
}
