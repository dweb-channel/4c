import {
  FRAME_CHUNK,
  FRAME_WINDOW,
  FrameKind,
  creditPayload,
  decodeFrame,
  encodeFrame,
  jsonPayload,
  parsePayload,
  type Frame,
} from "./frame";
import { LanSocket } from "./lanSocket";

/** The part of RTCDataChannel this uses. */
export type LinkChannel = Pick<
  RTCDataChannel,
  "send" | "close" | "bufferedAmount" | "bufferedAmountLowThreshold" | "binaryType" | "readyState"
> &
  EventTarget;

/** The route ended before the host's answer was complete. */
export class LanRouteLostError extends TypeError {
  constructor() {
    super("The LAN route was lost");
  }
}

/** Bytes waiting in the browser before a body waits too, so small requests stay quick. */
const SEND_BUFFER = 512 * 1024;
/** Return room in steps, not once per frame. */
const CREDIT_STEP = FRAME_WINDOW / 8;
const HEARTBEAT_MS = 2000;
/**
 * Beats without a word from the host. Beats are counted rather than time, because a page in
 * the background or a sleeping device runs no timers and is not a lost route.
 */
const SILENT_BEATS = 3;
const PROBE_MS = 2000;
/** A page that was busy reads the answer, if it is there, before giving up. */
const PROBE_GRACE_MS = 100;

type Handler = { frame: (frame: Frame) => void; lost: () => void };
type ResponseHead = { status: number; headers: [string, string][] };

/** One open data channel, carrying many requests and sockets. */
export class LanLink {
  private readonly handlers = new Map<number, Handler>();
  private nextStream = 1;
  private closed = false;
  private silent = 0;
  private readonly beat: ReturnType<typeof setInterval>;
  private probeTimer: ReturnType<typeof setTimeout> | null = null;
  private queued = 0;
  private beatFlushed = 0;
  private readonly drained = new Set<() => void>();

  constructor(
    private readonly channel: LinkChannel,
    private readonly onLost: () => void,
  ) {
    channel.binaryType = "arraybuffer";
    channel.bufferedAmountLowThreshold = SEND_BUFFER / 2;
    channel.addEventListener("message", (event) =>
      this.receive((event as MessageEvent<ArrayBuffer>).data),
    );
    channel.addEventListener("close", () => this.close());
    channel.addEventListener("error", () => this.close());
    channel.addEventListener("bufferedamountlow", () => {
      const waiting = [...this.drained];
      this.drained.clear();
      for (const resume of waiting) resume();
    });
    this.beat = setInterval(() => {
      const flushed = this.flushed();
      if (this.backlogged() && flushed > this.beatFlushed) this.silent = 0;
      this.beatFlushed = flushed;
      if (this.silent >= SILENT_BEATS) {
        this.close();
        return;
      }
      this.silent += 1;
      this.send(0, FrameKind.ping);
    }, HEARTBEAT_MS);
  }

  get open(): boolean {
    return !this.closed && this.channel.readyState === "open";
  }

  /**
   * Ask for an answer now: someone is waiting for a request, or the page is shown again after
   * an unknown time.
   */
  probe() {
    if (this.closed || this.probeTimer) return;
    const behind = this.backlogged();
    this.send(0, FrameKind.ping);
    this.awaitAnswer(behind, this.queued);
  }

  /** `behind`: the ping, which ends at byte `end`, still waits behind other data. */
  private awaitAnswer(behind: boolean, end: number) {
    const before = this.flushed();
    this.probeTimer = setTimeout(() => {
      this.probeTimer = setTimeout(() => {
        const flushed = this.flushed();
        // No answer is due yet while a slow network is still taking what comes first.
        if (behind && flushed > before) this.awaitAnswer(flushed < end, end);
        else this.close();
      }, PROBE_GRACE_MS);
    }, PROBE_MS);
  }

  /**
   * Enough waits that the network takes more only as the host confirms what came before. With
   * less, a lost route takes bytes just as well, so progress says nothing.
   */
  private backlogged(): boolean {
    return this.channel.bufferedAmount > FRAME_CHUNK;
  }

  /** Bytes the network has taken so far. What waits is no measure: an upload keeps refilling it. */
  private flushed(): number {
    return this.queued - this.channel.bufferedAmount;
  }

  close() {
    if (this.closed) return;
    this.closed = true;
    clearInterval(this.beat);
    if (this.probeTimer) clearTimeout(this.probeTimer);
    this.channel.close();
    const handlers = [...this.handlers.values()];
    this.handlers.clear();
    // First, so whatever the streams do next already takes the public route.
    this.onLost();
    for (const handler of handlers) handler.lost();
  }

  private receive(data: ArrayBuffer) {
    if (this.closed) return;
    this.silent = 0;
    if (this.probeTimer) clearTimeout(this.probeTimer);
    this.probeTimer = null;
    const frame = decodeFrame(data);
    // The host ends the route itself, as when it restarts or this browser signed out.
    if (frame?.stream === 0 && frame.kind === FrameKind.cancel) this.close();
    else if (frame) this.handlers.get(frame.stream)?.frame(frame);
  }

  private send(stream: number, kind: number, payload?: Uint8Array): boolean {
    if (!this.open) return false;
    try {
      const frame = encodeFrame(stream, kind, payload);
      this.channel.send(frame);
      this.queued += frame.length;
      return true;
    } catch {
      this.close();
      return false;
    }
  }

  private start(handler: Handler): number {
    const stream = this.nextStream++;
    this.handlers.set(stream, handler);
    return stream;
  }

  socket(path: string): LanSocket {
    let stream = 0;
    const socket = new LanSocket({
      send: (kind, payload) => this.send(stream, kind, payload),
      done: () => this.handlers.delete(stream),
      buffered: () => this.channel.bufferedAmount,
    });
    stream = this.start({ frame: (frame) => socket.receive(frame), lost: () => socket.lost() });
    this.send(stream, FrameKind.socket, jsonPayload({ path }));
    return socket;
  }

  /** `path` and what `fetch` would send. Answers like `fetch`, without following redirects. */
  request(
    path: string,
    method: string,
    headers: [string, string][],
    body: Blob | null,
    signal?: AbortSignal | null,
  ): Promise<Response> {
    return new Promise((resolve, reject) => {
      if (signal?.aborted) {
        reject(signal.reason);
        return;
      }
      if (!this.open) {
        reject(new LanRouteLostError());
        return;
      }
      let answer: ReadableStreamDefaultController<Uint8Array> | null = null;
      let received: Uint8Array[] = [];
      let ended = false;
      let settled = false;
      let unread = 0;
      let wake: (() => void) | null = null;
      let room = FRAME_WINDOW;

      const finish = () => {
        settled = true;
        this.handlers.delete(stream);
        signal?.removeEventListener("abort", abort);
        wake?.();
      };
      const fail = (error: unknown) => {
        if (settled) return;
        finish();
        if (answer) answer.error(error);
        else reject(error);
      };
      const abort = () => {
        this.send(stream, FrameKind.cancel);
        fail(signal?.reason);
      };
      const consumed = (bytes: number) => {
        unread += bytes;
        if (unread < CREDIT_STEP || ended) return;
        this.send(stream, FrameKind.credit, creditPayload(unread));
        unread = 0;
      };
      let waiting = false;
      const deliver = () => {
        if (!answer || !waiting) return;
        const chunk = received.shift();
        if (chunk) {
          waiting = false;
          answer.enqueue(chunk);
          consumed(chunk.length);
        } else if (ended) {
          waiting = false;
          answer.close();
        }
      };
      const stream = this.start({
        lost: () => {
          // What already arrived whole is an answer all the same.
          if (!ended) fail(new LanRouteLostError());
        },
        frame: ({ kind, payload }) => {
          if (kind === FrameKind.credit) {
            room += new DataView(payload.buffer, payload.byteOffset).getUint32(0);
            wake?.();
          } else if (kind === FrameKind.head) {
            const head = parsePayload<ResponseHead>(payload);
            const empty = method === "HEAD" || [204, 205, 304].includes(head.status);
            const source = new ReadableStream<Uint8Array>({
              start: (controller) => {
                answer = controller;
              },
              pull: () => {
                waiting = true;
                deliver();
              },
              cancel: () => {
                received = [];
                if (settled) return;
                this.send(stream, FrameKind.cancel);
                finish();
              },
            });
            resolve(
              new Response(empty ? null : source, { status: head.status, headers: head.headers }),
            );
          } else if (kind === FrameKind.data) {
            received.push(payload);
            deliver();
          } else if (kind === FrameKind.end) {
            ended = true;
            finish();
            deliver();
          } else if (kind === FrameKind.cancel) {
            fail(new TypeError("The request was cut off"));
          }
        },
      });
      signal?.addEventListener("abort", abort, { once: true });
      this.send(
        stream,
        FrameKind.head,
        jsonPayload({ method, path, headers, body: body ? body.size : null }),
      );
      this.probe();

      const upload = async (blob: Blob) => {
        for (let offset = 0; offset < blob.size; offset += FRAME_CHUNK) {
          const chunk = new Uint8Array(
            await blob.slice(offset, offset + FRAME_CHUNK).arrayBuffer(),
          );
          while (!settled && room < chunk.length)
            await new Promise<void>((resume) => {
              wake = resume;
            });
          while (!settled && this.channel.bufferedAmount > SEND_BUFFER)
            await new Promise<void>((resume) => {
              wake = resume;
              this.drained.add(resume);
            });
          // The host may answer, as with a refusal, before it has read everything.
          if (settled) return;
          room -= chunk.length;
          this.send(stream, FrameKind.data, chunk);
        }
        this.send(stream, FrameKind.end);
      };
      if (body)
        void upload(body).catch((error: unknown) => {
          // The file changed or went away while it was read.
          this.send(stream, FrameKind.cancel);
          fail(error);
        });
    });
  }
}
