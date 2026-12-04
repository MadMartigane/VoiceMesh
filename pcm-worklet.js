// The only JavaScript file of VoiceMesh: an AudioWorklet cannot be written in Rust.
// Mixes the microphone to mono and posts it to the main thread at the device's sample
// rate, as Float32 blocks of about 20 ms. The resampling to 16 kHz, with its
// anti-aliasing filter, is done in Rust (src/resample.rs), where it is tested.
const BLOCK_SAMPLES = 1024;

class PcmWorklet extends AudioWorkletProcessor {
  constructor() {
    super();
    this.block = new Float32Array(BLOCK_SAMPLES);
    this.filled = 0;
  }

  process(inputs) {
    const channels = inputs[0];
    if (!channels || channels.length === 0) return true;
    for (let i = 0; i < channels[0].length; i++) {
      let mono = 0;
      for (const channel of channels) mono += channel[i];
      this.block[this.filled++] = mono / channels.length;
      if (this.filled === BLOCK_SAMPLES) {
        this.port.postMessage(this.block.buffer, [this.block.buffer]);
        this.block = new Float32Array(BLOCK_SAMPLES);
        this.filled = 0;
      }
    }
    return true;
  }
}

registerProcessor("pcm-worklet", PcmWorklet);
