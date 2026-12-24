/** `crates/cccc-web/src/lan_route/frame.rs` is the other end and explains the format. */
export const FrameKind = {
  head: 1,
  data: 2,
  end: 3,
  cancel: 4,
  credit: 5,
  socket: 6,
  text: 7,
  textPart: 8,
  binary: 9,
  binaryPart: 10,
  close: 11,
  ping: 12,
  pong: 13,
} as const;

export const FRAME_CHUNK = 16 * 1024;
export const FRAME_WINDOW = 1024 * 1024;

export type Frame = { stream: number; kind: number; payload: Uint8Array<ArrayBuffer> };

export function encodeFrame(
  stream: number,
  kind: number,
  payload: Uint8Array = new Uint8Array(),
): Uint8Array<ArrayBuffer> {
  const frame = new Uint8Array(5 + payload.length);
  new DataView(frame.buffer).setUint32(0, stream);
  frame[4] = kind;
  frame.set(payload, 5);
  return frame;
}

export function decodeFrame(buffer: ArrayBuffer): Frame | null {
  if (buffer.byteLength < 5) return null;
  const view = new DataView(buffer);
  return { stream: view.getUint32(0), kind: view.getUint8(4), payload: new Uint8Array(buffer, 5) };
}

export function jsonPayload(value: unknown): Uint8Array {
  return new TextEncoder().encode(JSON.stringify(value));
}

export function parsePayload<T>(payload: Uint8Array): T {
  return JSON.parse(new TextDecoder().decode(payload)) as T;
}

export function creditPayload(bytes: number): Uint8Array {
  const payload = new Uint8Array(4);
  new DataView(payload.buffer).setUint32(0, bytes);
  return payload;
}
