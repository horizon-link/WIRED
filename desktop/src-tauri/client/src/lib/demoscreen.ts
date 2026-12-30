/** For the demo only: draws a moving picture and compresses it like the app does. */
export function demoScreen(frames: (message: ArrayBuffer) => void): () => void {
  const canvas = document.createElement("canvas");
  canvas.width = 1280;
  canvas.height = 720;
  const g = canvas.getContext("2d")!;
  let n = 0;
  const encoder = new VideoEncoder({
    output: (chunk) => {
      const message = new Uint8Array(9 + chunk.byteLength);
      message[0] = chunk.type === "key" ? 1 : 0;
      new DataView(message.buffer).setBigUint64(1, BigInt(chunk.timestamp), true);
      chunk.copyTo(message.subarray(9));
      frames(message.buffer);
    },
    error: (e) => console.warn("demo screen", e),
  });
  encoder.configure({ codec: "avc1.42E01F", width: 1280, height: 720, bitrate: 3_000_000, framerate: 30, avc: { format: "annexb" } });
  const timer = setInterval(() => {
    g.fillStyle = "#16202b";
    g.fillRect(0, 0, 1280, 720);
    for (let i = 0; i < 24; i++) {
      g.fillStyle = `hsl(${(i * 15 + n) % 360} 60% 55%)`;
      const h = 120 + 90 * Math.sin((n + i * 9) / 14);
      g.fillRect(40 + i * 50, 420 - h, 34, h);
    }
    g.fillStyle = "#e8f1f2";
    g.font = "40px sans-serif";
    g.fillText("A shared screen", 40, 90);
    const frame = new VideoFrame(canvas, { timestamp: n * 33_333 });
    encoder.encode(frame, { keyFrame: n % 60 === 0 });
    frame.close();
    n += 1;
  }, 33);
  return () => {
    clearInterval(timer);
    if (encoder.state !== "closed") encoder.close();
  };
}
