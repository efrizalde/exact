import { describe, expect, test } from "bun:test";
import { createAudioMediaSession, hasMovieFragment } from "./audio.mjs";
import { createCameraMediaSession } from "./camera.mjs";
import { createMediaSession } from "./media.mjs";

/** ISO base media boxes of the given types, each eight bytes of header and no payload. */
function boxes(...types) {
  const out = new Uint8Array(types.length * 8);
  types.forEach((type, i) => {
    out[i * 8 + 3] = 8;
    for (let c = 0; c < 4; c++) out[i * 8 + 4 + c] = type.charCodeAt(c);
  });
  return out;
}

function makeMediaEnv(clockRef, { delayGetUserMedia = false, delayPhoto = false, throwOnInactiveStop = false, photoBytes = new Uint8Array([0xff, 0xd8, 0xff, 0xd9]), recorded = [boxes("mdat")] } = {}) {
  const tracks = [];
  const recorders = [];
  const createdUrls = [];
  const revokedUrls = [];
  let releaseGUM = null;
  let releasePhoto = null;

  class FakeMediaRecorder {
    constructor(stream) {
      this.stream = stream;
      this.state = "inactive";
      this.started = false;
      this.stopped = false;
      recorders.push(this);
    }
    start() {
      this.started = true;
      this.state = "recording";
    }
    stop() {
      if (throwOnInactiveStop && this.state === "inactive") {
        throw new Error("InvalidStateError");
      }
      this.stopped = true;
      this.finish();
    }
    // A recorder that stops delivers its chunks, then its `stop` event, after the call.
    finish() {
      this.state = "inactive";
      setTimeout(() => {
        for (const bytes of recorded) this.ondataavailable?.({ data: new Blob([bytes]) });
        this.onstop?.();
      }, 0);
    }
  }

  class FakeImageCapture {
    constructor(track) {
      this.track = track;
    }
    async takePhoto() {
      if (delayPhoto) {
        await new Promise((r) => {
          releasePhoto = r;
        });
      }
      return new Blob([photoBytes], { type: "image/jpeg" });
    }
  }

  const fakeURL = {
    createObjectURL(blob) {
      const url = `blob:https://app.exact.example/${createdUrls.length + 1}-${blob.size}`;
      createdUrls.push(url);
      return url;
    },
    revokeObjectURL(url) {
      revokedUrls.push(url);
    },
  };

  return {
    tracks,
    recorders,
    createdUrls,
    revokedUrls,
    releaseGetUserMedia() {
      if (releaseGUM) releaseGUM();
    },
    releasePhoto() {
      if (releasePhoto) releasePhoto();
    },
    env: {
      nowMs: () => clockRef.now,
      MediaRecorder: FakeMediaRecorder,
      ImageCapture: photoBytes ? FakeImageCapture : null,
      URL: fakeURL,
      mediaDevices: {
        async getUserMedia(constraints) {
          if (delayGetUserMedia) {
            await new Promise((r) => {
              releaseGUM = r;
            });
          }
          const track = {
            kind: constraints.video ? "video" : "audio",
            stopped: false,
            stop() {
              this.stopped = true;
            },
          };
          tracks.push(track);
          return {
            getTracks() {
              return [track];
            },
            getVideoTracks() {
              return track.kind === "video" ? [track] : [];
            },
          };
        },
      },
    },
  };
}

describe("@exact/media web adapters (P9 slices + combined)", () => {
  test("fragmentedMp4 is true only when the recorded bytes hold a moof box", async () => {
    const recordedAs = async (recorded, mimeType) => {
      const clock = { now: 0 };
      const harness = makeMediaEnv(clock, { recorded });
      class Typed extends harness.env.MediaRecorder {
        mimeType = mimeType;
      }
      const audio = createAudioMediaSession({ ...harness.env, MediaRecorder: Typed });
      await audio.startAudioRecording();
      clock.now = 100;
      const out = await audio.stopAudioRecording();
      audio.destroy();
      return out.fragmentedMp4;
    };
    expect(await recordedAs([boxes("ftyp", "moov", "mdat")], "audio/mp4")).toBe(false);
    expect(await recordedAs([boxes("ftyp", "mdat", "moov")], "audio/mp4")).toBe(false);
    expect(await recordedAs([boxes("ftyp", "moov", "moof", "mdat")], "audio/mp4")).toBe(true);
    // A box header split across two chunks.
    const fragmented = boxes("ftyp", "moov", "moof", "mdat");
    expect(await recordedAs([fragmented.slice(0, 19), fragmented.slice(19)], "audio/mp4")).toBe(true);
    // WebM's EBML header is not box framing, whatever type the recorder names.
    expect(await recordedAs([new Uint8Array([0x1a, 0x45, 0xdf, 0xa3, 0x9f, 0x42, 0x86, 0x81, 1])], "audio/mp4")).toBe(false);
    await expect(recordedAs([], "audio/mp4")).rejects.toMatchObject({ code: "RecordingFailed" });
    expect(await hasMovieFragment(new Blob())).toBe(false);
    // A 64-bit box size is read.
    const large = new Uint8Array(32);
    large.set([0, 0, 0, 1, 0x66, 0x72, 0x65, 0x65, 0, 0, 0, 0, 0, 0, 0, 16]);
    large.set(boxes("moof"), 16);
    expect(await hasMovieFragment(new Blob([large]))).toBe(true);
    // A box that claims more bytes than were written ends the walk.
    const truncated = boxes("ftyp", "moof");
    truncated[3] = 64;
    expect(await hasMovieFragment(new Blob([truncated]))).toBe(false);
  });

  test("audio slice prevents getUserMedia TOCTOU race, guards inactive stop(), and always stops tracks", async () => {
    const clock = { now: 1_000 };
    const harness = makeMediaEnv(clock, { delayGetUserMedia: true, throwOnInactiveStop: true });
    const audio = createAudioMediaSession(harness.env);

    // Fire two concurrent startAudioRecording() calls BEFORE getUserMedia resolves:
    // second MUST immediately reject with AlreadyRecording!
    const first = audio.startAudioRecording();
    await expect(audio.startAudioRecording()).rejects.toMatchObject({ code: "AlreadyRecording" });
    harness.releaseGetUserMedia();
    await first;

    expect(harness.recorders.length).toBe(1);
    expect(harness.recorders[0].started).toBe(true);

    // Simulate recorder already stopped (state === "inactive"): stopAudioRecording MUST NOT throw InvalidStateError and MUST stop tracks.
    harness.recorders[0].finish();
    clock.now = 2_750;
    const output = await audio.stopAudioRecording();
    expect(output).toEqual({ durationMs: 1_750, fragmentedMp4: false });
    expect(harness.tracks[0].stopped).toBe(true);

    audio.destroy();
    await expect(audio.startAudioRecording()).rejects.toMatchObject({ code: "SESSION_DESTROYED" });
  });

  test("stopAudioRecording() or destroy() during pending getUserMedia stops the late stream and builds no MediaRecorder", async () => {
    const clock = { now: 1_000 };
    const harness = makeMediaEnv(clock, { delayGetUserMedia: true });
    const audio = createAudioMediaSession(harness.env);

    const pending = audio.startAudioRecording();
    const stopped = await audio.stopAudioRecording();
    expect(stopped).toEqual({ durationMs: 0, fragmentedMp4: false, cancelled: true });
    harness.releaseGetUserMedia();
    await expect(pending).rejects.toMatchObject({ code: "Cancelled" });
    expect(harness.recorders.length).toBe(0);
    expect(harness.tracks.length).toBe(1);
    expect(harness.tracks[0].stopped).toBe(true);
    await expect(audio.stopAudioRecording()).rejects.toMatchObject({ code: "NotRecording" });

    // A fresh start after the cancelled one records normally.
    const again = audio.startAudioRecording();
    harness.releaseGetUserMedia();
    await again;
    expect(harness.recorders.length).toBe(1);
    expect(harness.recorders[0].started).toBe(true);
    await audio.stopAudioRecording();
    expect(harness.tracks[1].stopped).toBe(true);

    // destroy() while getUserMedia is pending: same guarantee.
    const late = audio.startAudioRecording();
    audio.destroy();
    harness.releaseGetUserMedia();
    await expect(late).rejects.toMatchObject({ code: "SESSION_DESTROYED" });
    expect(harness.recorders.length).toBe(1);
    expect(harness.tracks[2].stopped).toBe(true);
  });

  test("camera destroy() during pending takePhoto capture stops the capture stream's tracks at once", async () => {
    const clock = { now: 1_000 };
    const harness = makeMediaEnv(clock, { delayPhoto: true });
    const camera = createCameraMediaSession(harness.env);

    const pending = camera.takePhoto({ foreground: true });
    // Let getUserMedia resolve so the capture is awaiting the frame.
    await new Promise((r) => setTimeout(r, 0));
    expect(harness.tracks.length).toBe(1);
    expect(harness.tracks[0].stopped).toBe(false);

    camera.destroy();
    expect(harness.tracks[0].stopped).toBe(true);

    harness.releasePhoto();
    await expect(pending).rejects.toMatchObject({ code: "SESSION_DESTROYED" });
    expect(harness.createdUrls.length).toBe(0);
    expect(camera.trackedObjectUrlCount()).toBe(0);
  });

  test("camera slice captures real Blob object URL, revokes it in destroy(), and refuses when no capture API exists", async () => {
    const clock = { now: 1_000 };
    const harness = makeMediaEnv(clock);
    const camera = createCameraMediaSession(harness.env);

    const url = await camera.takePhoto({ foreground: true });
    expect(url.startsWith("blob:")).toBe(true);
    expect(url.startsWith("doc:/")).toBe(false);
    expect(harness.tracks[0].stopped).toBe(true);
    expect(camera.trackedObjectUrlCount()).toBe(1);

    camera.destroy();
    expect(harness.revokedUrls).toEqual([url]);
    expect(camera.trackedObjectUrlCount()).toBe(0);
    await expect(camera.takePhoto({ foreground: true })).rejects.toMatchObject({
      code: "SESSION_DESTROYED",
    });

    // When neither ImageCapture nor canvas is available, MUST refuse honestly (never fabricate "doc:/1/photo-...").
    const noCap = makeMediaEnv(clock, { photoBytes: null });
    const honestCamera = createCameraMediaSession({ ...noCap.env, document: null });
    await expect(honestCamera.takePhoto({ foreground: true })).rejects.toMatchObject({
      code: "CameraUnavailable",
    });
    expect(noCap.tracks[0].stopped).toBe(true);
    honestCamera.destroy();
  });

  test("combined session enforces duration cap, background refusal, mid-flight destroy, and two-session isolation", async () => {
    const clockA = { now: 0 };
    const clockB = { now: 0 };
    const a = makeMediaEnv(clockA);
    const b = makeMediaEnv(clockB);
    const sA = createMediaSession({ ...a.env, maxRecordingDurationMs: 500 });
    const sB = createMediaSession(b.env);

    await expect(sA.takePhoto({ foreground: false })).rejects.toMatchObject({
      code: "FOREGROUND_REQUIRED",
    });

    await sA.startAudioRecording();
    await sB.startAudioRecording();
    clockA.now = 900;
    await expect(sA.stopAudioRecording()).rejects.toMatchObject({ code: "DurationExceeded" });

    sA.destroy();
    clockB.now = 250;
    expect(await sB.stopAudioRecording()).toEqual({ durationMs: 250, fragmentedMp4: false });
    sB.destroy();
  });

  test("destroy while reading the last recorded bytes rejects the stop", async () => {
    const { env } = makeMediaEnv({ now: 0 }, { recorded: [boxes("moof")] });
    class ClosingBlob extends Blob {
      slice(...args) {
        session.destroy();
        return super.slice(...args);
      }
    }
    const session = createAudioMediaSession({ ...env, Blob: ClosingBlob });
    await session.startAudioRecording();
    await expect(session.stopAudioRecording()).rejects.toMatchObject({ code: "SESSION_DESTROYED" });
  });

  test("final dataavailable chunk on stop enforces maxCaptureBytes per recorder", async () => {
    const clock = { now: 0 };
    const { env } = makeMediaEnv(clock);
    class FinalChunkRecorder {
      constructor() {
        this.state = "inactive";
      }
      start() {
        this.state = "recording";
      }
      stop() {
        this.state = "inactive";
        queueMicrotask(() => {
          this.ondataavailable?.({ data: new Blob([new Uint8Array(256)]) });
          this.onstop?.();
        });
      }
    }
    const session = createAudioMediaSession({
      ...env,
      MediaRecorder: FinalChunkRecorder,
      maxCaptureBytes: 128,
    });
    await session.startAudioRecording();
    await expect(session.stopAudioRecording()).rejects.toMatchObject({
      code: "PayloadTooLarge",
    });
    session.destroy();
  });

  test("regression: destroy mid-stop, synchronous recorder.stop() throw, and onerror settle without hanging", async () => {
    const clock = { now: 0 };
    const { env } = makeMediaEnv(clock);

    // 1. destroy() while stopAudioRecording() is awaiting onstop rejects with SESSION_DESTROYED.
    class HungStopRecorder {
      constructor() {
        this.state = "inactive";
      }
      start() {
        this.state = "recording";
      }
      stop() {
        this.state = "inactive";
        // Never calls onstop.
      }
    }
    const s1 = createAudioMediaSession({ ...env, MediaRecorder: HungStopRecorder });
    await s1.startAudioRecording();
    const firstStop = s1.stopAudioRecording().then(() => null, (error) => error.code);
    await s1.startAudioRecording();
    const nextStop = s1.stopAudioRecording();
    s1.destroy();
    await expect(nextStop).rejects.toMatchObject({ code: "SESSION_DESTROYED" });
    expect(await Promise.race([firstStop, Promise.resolve("still pending")])).toBe("SESSION_DESTROYED");

    // 2. Synchronous throw from recorder.stop() settles without hanging.
    class ThrowingStopRecorder {
      constructor() {
        this.state = "inactive";
      }
      start() {
        this.state = "recording";
      }
      stop() {
        throw new Error("boom on stop");
      }
    }
    const s2 = createAudioMediaSession({ ...env, MediaRecorder: ThrowingStopRecorder });
    await s2.startAudioRecording();
    clock.now = 50;
    await expect(s2.stopAudioRecording()).rejects.toMatchObject({ code: "RecordingFailed" });
    s2.destroy();

    // 3. Recorder firing onerror instead of onstop settles without hanging.
    let errRec = null;
    class ErrorRecorder {
      constructor() {
        this.state = "inactive";
        errRec = this;
      }
      start() {
        this.state = "recording";
      }
      stop() {
        this.state = "inactive";
        queueMicrotask(() => this.onerror?.(new Error("codec error")));
      }
    }
    const s3 = createAudioMediaSession({ ...env, MediaRecorder: ErrorRecorder });
    await s3.startAudioRecording();
    await expect(s3.stopAudioRecording()).rejects.toMatchObject({ code: "RecordingFailed" });
    expect(errRec).not.toBeNull();
    s3.destroy();
  });
});
