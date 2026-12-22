const CANDIDATES = [
  "video/mp4;codecs=avc1.640034",
  "video/mp4;codecs=avc1.640033",
  "video/mp4;codecs=avc1.640028",
  "video/mp4;codecs=avc1",
  "video/mp4",
  "video/webm;codecs=vp9",
  "video/webm;codecs=vp8",
  "video/webm",
];

export type RecordingResult = {
  name: string;
  mimeType: string;
  bytes: number;
  frames: number;
  seconds: number;
  width: number;
  height: number;
  bitsPerSecond: number;
  saved: string;
};

export function recordingType(): string {
  if (typeof MediaRecorder === "undefined") {
    throw new Error("this browser has no MediaRecorder");
  }
  const type = CANDIDATES.find((candidate) => MediaRecorder.isTypeSupported(candidate));
  if (type === undefined) {
    throw new Error(`MediaRecorder supports none of ${CANDIDATES.join(", ")}`);
  }
  return type;
}

function captureTrack(stream: MediaStream): CanvasCaptureMediaStreamTrack | null {
  const track = stream.getVideoTracks()[0];
  if (typeof CanvasCaptureMediaStreamTrack !== "undefined" && track instanceof CanvasCaptureMediaStreamTrack) {
    return track;
  }
  return null;
}

export class Recorder {
  private readonly composite: HTMLCanvasElement;
  private readonly context: CanvasRenderingContext2D;
  private readonly recorder: MediaRecorder;
  private readonly track: CanvasCaptureMediaStreamTrack | null;
  private readonly chunks: Blob[] = [];
  private readonly stopped: Promise<void>;
  private started = 0;
  private frames = 0;
  readonly mimeType: string;
  readonly bitsPerSecond: number;

  constructor(
    private readonly source: HTMLCanvasElement,
    private readonly overlay: HTMLCanvasElement | null,
    bitsPerSecond: number,
  ) {
    this.composite = document.createElement("canvas");
    this.composite.width = source.width;
    this.composite.height = source.height;
    const context = this.composite.getContext("2d", { alpha: false });
    if (context === null) {
      throw new Error("the recording canvas has no 2D context");
    }
    this.context = context;
    this.mimeType = recordingType();
    this.bitsPerSecond = bitsPerSecond;
    const stream = this.composite.captureStream(0);
    const track = captureTrack(stream);
    this.track = track;
    const recordStream = track === null ? this.composite.captureStream(60) : stream;
    this.recorder = new MediaRecorder(recordStream, {
      mimeType: this.mimeType,
      videoBitsPerSecond: bitsPerSecond,
    });
    this.recorder.addEventListener("dataavailable", (event) => {
      if (event.data.size > 0) {
        this.chunks.push(event.data);
      }
    });
    this.stopped = new Promise((done, fail) => {
      this.recorder.addEventListener("stop", () => done());
      this.recorder.addEventListener("error", (event) => fail(new Error(`MediaRecorder failed: ${event.type}`)));
    });
  }

  get width(): number {
    return this.composite.width;
  }

  get height(): number {
    return this.composite.height;
  }

  start(now: number): void {
    this.started = now;
    this.recorder.start(1000);
  }

  capture(): void {
    const { width, height } = this.composite;
    if (this.source.width !== width || this.source.height !== height) {
      throw new Error(
        `the render canvas changed from ${width}x${height} to ${this.source.width}x${this.source.height} while recording`,
      );
    }
    this.context.drawImage(this.source, 0, 0, width, height);
    if (this.overlay !== null) {
      this.context.drawImage(this.overlay, 0, 0, width, height);
    }
    this.track?.requestFrame();
    this.frames += 1;
  }

  async finish(name: string, now: number): Promise<RecordingResult> {
    this.recorder.stop();
    await this.stopped;
    const blob = new Blob(this.chunks, { type: this.mimeType });
    const response = await fetch(`/video?name=${encodeURIComponent(name)}`, {
      method: "POST",
      headers: { "content-type": this.mimeType },
      body: blob,
    });
    const text = await response.text();
    if (!response.ok) {
      throw new Error(`POST /video answered ${response.status}: ${text}`);
    }
    const saved: unknown = JSON.parse(text);
    return {
      name,
      mimeType: this.mimeType,
      bytes: blob.size,
      frames: this.frames,
      seconds: (now - this.started) / 1000,
      width: this.composite.width,
      height: this.composite.height,
      bitsPerSecond: this.bitsPerSecond,
      saved: typeof saved === "object" && saved !== null && "saved" in saved ? String(saved.saved) : text,
    };
  }
}
