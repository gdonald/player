import { Page } from "@playwright/test";
import { expect, test } from "./fixtures";
import { logIn, mp3Row, queueTitles, resetData, storedSetting, waitUntilPlaying } from "./helpers";

test.beforeEach(async ({ page, request }) => {
  await resetData(request);
  await logIn(page);
});

const SAMPLE_RATE = 48_000;

type Rendered = { frequency: number; peak: number };

/// Renders one second through the pitch shifter at `speed`, offline, with a
/// tone playing into it or nothing. Returns the output's frequency, from its
/// rising zero crossings after the shifter has settled, and its loudest sample.
function shifted(page: Page, toneFrequency: number | null, speed: number): Promise<Rendered> {
  return page.evaluate(
    async ({ toneFrequency, speed, sampleRate }) => {
      const context = new OfflineAudioContext(2, sampleRate, sampleRate);
      await context.audioWorklet.addModule("/pitch-worklet.js");
      const module = await WebAssembly.compile(await (await fetch("/pitch.wasm")).arrayBuffer());

      const shifter = new AudioWorkletNode(context, "pitch-shifter", {
        processorOptions: { module },
        channelCount: 2,
        channelCountMode: "explicit",
        outputChannelCount: [2],
      });
      shifter.parameters.get("speed")!.value = speed;
      shifter.connect(context.destination);

      if (toneFrequency !== null) {
        const tone = new OscillatorNode(context, { frequency: toneFrequency });
        tone.connect(shifter);
        tone.start();
      }

      const samples = (await context.startRendering()).getChannelData(0).subarray(sampleRate / 4);
      let rising = 0;
      let peak = 0;
      for (let index = 1; index < samples.length; index += 1) {
        if (samples[index - 1] < 0 && samples[index] >= 0) {
          rising += 1;
        }
        peak = Math.max(peak, Math.abs(samples[index]));
      }
      return { frequency: (rising * sampleRate) / samples.length, peak };
    },
    { toneFrequency, speed, sampleRate: SAMPLE_RATE },
  );
}

test("the pitch shifter moves a tone played at double speed down an octave", async ({ page }) => {
  expect((await shifted(page, 880, 2)).frequency).toBeCloseTo(440, -1);
});

test("the pitch shifter moves a tone played at three-quarter speed up by its inverse", async ({ page }) => {
  expect((await shifted(page, 300, 0.75)).frequency).toBeCloseTo(400, -1);
});

test("the pitch shifter passes a tone at normal speed through unchanged", async ({ page }) => {
  expect((await shifted(page, 880, 1)).frequency).toBeCloseTo(880, -1);
});

test("the pitch shifter is silent with nothing playing into it", async ({ page }) => {
  expect((await shifted(page, null, 1.5)).peak).toBe(0);
});

/// Keeps every worklet node the page makes. The engine makes one, the pitch
/// shifter.
async function captureShifter(page: Page) {
  await page.addInitScript(() => {
    const Original = AudioWorkletNode;
    window.AudioWorkletNode = class extends Original {
      constructor(...args: ConstructorParameters<typeof AudioWorkletNode>) {
        super(...args);
        const keeper = window as unknown as { shifters?: AudioWorkletNode[] };
        (keeper.shifters ??= []).push(this);
      }
    };
  });
  await page.reload();
}

function shifterSpeed(page: Page) {
  return page.evaluate(() => {
    const shifters = (window as unknown as { shifters?: AudioWorkletNode[] }).shifters ?? [];
    return shifters[0]?.parameters.get("speed")!.value;
  });
}

async function play(page: Page, title: string) {
  await mp3Row(page, title).locator(".play-mp3").click();
  await expect.poll(() => queueTitles(page)).toEqual([title]);
  await waitUntilPlaying(page);
}

test("the player's pitch shifter follows the speed control", async ({ page }) => {
  await captureShifter(page);
  await play(page, "Encore");
  await expect.poll(() => shifterSpeed(page)).toBe(1);

  await page.locator("#player-speed").fill("1.5");

  await expect.poll(() => shifterSpeed(page)).toBe(1.5);

  await page.click("#player-speed-reset");

  await expect.poll(() => shifterSpeed(page)).toBe(1);
});

test("the player's pitch shifter starts at the saved speed", async ({ page }) => {
  await page.locator("#player-speed").fill("0.75");
  await expect.poll(() => storedSetting("speed")).toBe("0.75");

  await captureShifter(page);

  await expect.poll(() => shifterSpeed(page)).toBe(0.75);
});

test("without the pitch shifter, songs still play and the failure is logged", async ({ page }) => {
  const errors: string[] = [];
  page.on("console", (message) => errors.push(message.text()));
  await page.route("**/pitch.wasm", (route) => route.abort());
  await page.reload();

  await play(page, "Encore");

  await expect.poll(() => errors.some((text) => text.includes("pitch correction is unavailable"))).toBe(true);
});
