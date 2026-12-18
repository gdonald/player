// Runs the pitch shifter from crates/pitch on the audio thread. A worklet
// cannot fetch, so the page compiles pitch.wasm and passes the module in.
const BLOCK = 128;
const CHANNELS = 2;

class PitchShifter extends AudioWorkletProcessor {
  static get parameterDescriptors() {
    return [{ name: "speed", defaultValue: 1, minValue: 0.5, maxValue: 2, automationRate: "k-rate" }];
  }

  constructor(options) {
    super();

    this.shifter = new WebAssembly.Instance(options.processorOptions.module, {}).exports;
    this.buffers = [];
    for (let channel = 0; channel < CHANNELS; channel += 1) {
      const address = this.shifter.shifter_buffer(channel);
      this.buffers.push(new Float32Array(this.shifter.memory.buffer, address, BLOCK));
    }
  }

  process(inputs, outputs, parameters) {
    const input = inputs[0];
    const output = outputs[0];
    const frames = output[0].length;

    for (let channel = 0; channel < CHANNELS; channel += 1) {
      if (input.length > 0) {
        this.buffers[channel].set(input[channel]);
      } else {
        this.buffers[channel].fill(0);
      }
    }

    this.shifter.shifter_process(frames, parameters.speed[0]);

    for (let channel = 0; channel < CHANNELS; channel += 1) {
      output[channel].set(this.buffers[channel].subarray(0, frames));
    }

    return true;
  }
}

registerProcessor("pitch-shifter", PitchShifter);
