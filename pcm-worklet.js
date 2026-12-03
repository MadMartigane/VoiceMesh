// The only JavaScript file of VoiceMesh: an AudioWorklet cannot be written in Rust.
// Turns the microphone (any sample rate, any channel count) into 16 kHz mono
// signed 16-bit little-endian PCM, and posts a 100 ms buffer at a time to the main thread.
const TARGET_RATE = 16000;
const CHUNK_SAMPLES = 1600;

class PcmWorklet extends AudioWorkletProcessor {
  constructor() {
    super();
    this.ratio = sampleRate / TARGET_RATE; // input samples per output sample
    this.position = 0;
    this.previous = 0;
    this.sum = 0;
    this.count = 0;
    this.chunk = new Int16Array(CHUNK_SAMPLES);
    this.filled = 0;
  }

  // Appends one output sample (float, -1..1) and posts the buffer when it is full.
  push(value) {
    const sample = Math.max(-1, Math.min(1, value));
    this.chunk[this.filled++] = sample < 0 ? sample * 32768 : sample * 32767;
    if (this.filled === CHUNK_SAMPLES) {
      this.port.postMessage(this.chunk.buffer, [this.chunk.buffer]);
      this.chunk = new Int16Array(CHUNK_SAMPLES);
      this.filled = 0;
    }
  }

  process(inputs) {
    const channels = inputs[0];
    if (!channels || channels.length === 0) return true;
    for (let i = 0; i < channels[0].length; i++) {
      let mono = 0;
      for (const channel of channels) mono += channel[i];
      mono /= channels.length;
      if (this.ratio < 1) {
        // Device below 16 kHz (for example Bluetooth HFP at 8 kHz): linear interpolation,
        // several output samples per input sample.
        while (this.position < 1) {
          this.push(this.previous + (mono - this.previous) * this.position);
          this.position += this.ratio;
        }
        this.position -= 1;
        this.previous = mono;
        continue;
      }
      this.sum += mono;
      this.count += 1;
      this.position += 1;
      if (this.position >= this.ratio) { // box filter: average the input samples of one output sample
        this.position -= this.ratio;
        this.push(this.sum / this.count);
        this.sum = 0;
        this.count = 0;
      }
    }
    return true;
  }
}

registerProcessor("pcm-worklet", PcmWorklet);
