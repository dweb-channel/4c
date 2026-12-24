import { FRAME_CHUNK, FrameKind, jsonPayload, parsePayload, type Frame } from "./frame";

type Port = {
  send: (kind: number, payload?: Uint8Array) => boolean;
  done: () => void;
  buffered: () => number;
};

/** What the page uses of a WebSocket, carried by the LAN route. */
export class LanSocket extends EventTarget {
  readyState: number = WebSocket.CONNECTING;
  binaryType: BinaryType = "blob";
  onopen: ((event: Event) => void) | null = null;
  onmessage: ((event: MessageEvent) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  onclose: ((event: CloseEvent) => void) | null = null;
  private parts: Uint8Array<ArrayBuffer>[] = [];

  constructor(private readonly port: Port) {
    super();
  }

  get bufferedAmount(): number {
    return this.port.buffered();
  }

  send(data: string | ArrayBuffer | ArrayBufferView) {
    if (this.readyState === WebSocket.CONNECTING)
      throw new DOMException("Still in CONNECTING state", "InvalidStateError");
    if (this.readyState !== WebSocket.OPEN) return;
    const text = typeof data === "string";
    const bytes = text
      ? new TextEncoder().encode(data)
      : ArrayBuffer.isView(data)
        ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength)
        : new Uint8Array(data);
    let offset = 0;
    for (; bytes.length - offset > FRAME_CHUNK; offset += FRAME_CHUNK)
      this.port.send(
        text ? FrameKind.textPart : FrameKind.binaryPart,
        bytes.subarray(offset, offset + FRAME_CHUNK),
      );
    this.port.send(text ? FrameKind.text : FrameKind.binary, bytes.subarray(offset));
  }

  close(code = 1000, reason = "") {
    if (this.readyState >= WebSocket.CLOSING) return;
    const opened = this.readyState === WebSocket.OPEN;
    this.readyState = WebSocket.CLOSING;
    this.port.send(
      opened ? FrameKind.close : FrameKind.cancel,
      opened ? jsonPayload({ code, reason }) : undefined,
    );
    // The host's own close only confirms this one; a page never waits for it.
    queueMicrotask(() => this.end(opened ? code : 1006, reason));
  }

  lost() {
    this.end(1006);
  }

  receive({ kind, payload }: Frame) {
    if (kind === FrameKind.socket) {
      if (this.readyState !== WebSocket.CONNECTING) return;
      this.readyState = WebSocket.OPEN;
      this.emit(new Event("open"), this.onopen);
    } else if (kind === FrameKind.close) {
      const { code, reason } = parsePayload<{ code: number; reason: string }>(payload);
      this.end(code, reason);
    } else if (kind === FrameKind.cancel) {
      this.emit(new Event("error"), this.onerror);
      this.end(1006);
    } else if (this.readyState === WebSocket.OPEN) {
      this.parts.push(payload);
      if (kind === FrameKind.textPart || kind === FrameKind.binaryPart) return;
      const bytes = join(this.parts);
      this.parts = [];
      const data =
        kind === FrameKind.text
          ? new TextDecoder().decode(bytes)
          : this.binaryType === "blob"
            ? new Blob([bytes])
            : bytes.buffer;
      this.emit(new MessageEvent("message", { data }), this.onmessage);
    }
  }

  private end(code: number, reason = "") {
    if (this.readyState === WebSocket.CLOSED) return;
    this.readyState = WebSocket.CLOSED;
    this.port.done();
    this.emit(new CloseEvent("close", { code, reason, wasClean: code !== 1006 }), this.onclose);
  }

  private emit<E extends Event>(event: E, handler: ((event: E) => void) | null) {
    handler?.call(this, event);
    this.dispatchEvent(event);
  }
}

function join(parts: Uint8Array<ArrayBuffer>[]): Uint8Array<ArrayBuffer> {
  const bytes = new Uint8Array(parts.reduce((length, part) => length + part.length, 0));
  let offset = 0;
  for (const part of parts) {
    bytes.set(part, offset);
    offset += part.length;
  }
  return bytes;
}
