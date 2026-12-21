// Debug-only AudioWorklet. One bounded recording per node, transferred after Stop.
class PcmTap extends AudioWorkletProcessor {
  constructor() {
    super();
    this.samples = new Float32Array(2 * 48 * sampleRate);
    this.start = -1;
    this.frames = 0;
    this.lost = 0;
    this.port.onmessage = ({ data }) => {
      if (data !== "stop" || !this.samples) return;
      const buffer = this.samples.buffer;
      this.samples = null;
      this.port.postMessage({ buffer, first: this.start, frames: this.frames, lost: this.lost, rate: sampleRate }, [buffer]);
    };
  }
  process(inputs, outputs) {
    const input = inputs[0], out = outputs[0], n = out[0].length;
    if (this.start < 0) this.start = currentFrame;
    if (this.samples && (this.start + this.frames !== currentFrame ||
        (input.length !== 0 && input.length !== 2))) this.lost++;
    const room = this.samples && 2 * (this.frames + n) <= this.samples.length;
    if (this.samples && !room) this.lost++;
    for (let i = 0; i < n; i++) {
      const l = input[0] ? input[0][i] : 0;
      const r = input[1] ? input[1][i] : 0;
      out[0][i] = l;
      out[1][i] = r;
      if (room) {
        this.samples[2 * (this.frames + i)] = l;
        this.samples[2 * (this.frames + i) + 1] = r;
      }
    }
    if (room) this.frames += n;
    return true;
  }
}
registerProcessor("tomada-pcm-tap", PcmTap);
