//! `stream: u32be, kind: u8, payload`, one frame per binary data channel message. Every
//! request or WebSocket is one stream, numbered by the page; stream 0 is the route itself.
//! `web/src/services/lan/frame.ts` is the other end.

/// Small enough that one large body cannot hold up other streams for long.
pub(super) const CHUNK: usize = 16 * 1024;
/// The most a frame may carry; only a request's head is larger than a chunk.
const MAX_PAYLOAD: usize = 64 * 1024;
/// Body bytes a sender may have unread at the other end, per stream.
pub(super) const WINDOW: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Kind {
    /// Page: JSON `{method, path, headers, body}`. Host: JSON `{status, headers}`.
    Head = 1,
    Data = 2,
    End = 3,
    /// Either side gives the stream up. The host's payload is a reason for logs.
    Cancel = 4,
    /// Payload: u32be more body bytes the receiver has room for.
    Credit = 5,
    /// Page: JSON `{path}`. Host: the socket is open.
    Socket = 6,
    /// One WebSocket message. `TextPart` and `BinaryPart` precede its last frame.
    Text = 7,
    TextPart = 8,
    Binary = 9,
    BinaryPart = 10,
    /// JSON `{code, reason}`.
    Close = 11,
    Ping = 12,
    Pong = 13,
}

impl Kind {
    fn from_byte(byte: u8) -> Option<Self> {
        Some(match byte {
            1 => Self::Head,
            2 => Self::Data,
            3 => Self::End,
            4 => Self::Cancel,
            5 => Self::Credit,
            6 => Self::Socket,
            7 => Self::Text,
            8 => Self::TextPart,
            9 => Self::Binary,
            10 => Self::BinaryPart,
            11 => Self::Close,
            12 => Self::Ping,
            13 => Self::Pong,
            _ => return None,
        })
    }
}

pub(super) fn encode(stream: u32, kind: Kind, payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(5 + payload.len());
    frame.extend_from_slice(&stream.to_be_bytes());
    frame.push(kind as u8);
    frame.extend_from_slice(payload);
    frame
}

pub(super) fn decode(frame: &[u8]) -> Option<(u32, Kind, &[u8])> {
    let (stream, rest) = frame.split_first_chunk::<4>()?;
    let (kind, payload) = rest.split_first()?;
    let kind = Kind::from_byte(*kind)?;
    let most = match kind {
        Kind::Head | Kind::Socket => MAX_PAYLOAD,
        Kind::Ping => 16,
        _ => CHUNK,
    };
    (payload.len() <= most).then_some((u32::from_be_bytes(*stream), kind, payload))
}

/// The frames of one WebSocket message.
pub(super) fn message(stream: u32, text: bool, bytes: &[u8]) -> Vec<Vec<u8>> {
    let (last, part) = if text {
        (Kind::Text, Kind::TextPart)
    } else {
        (Kind::Binary, Kind::BinaryPart)
    };
    if bytes.is_empty() {
        return vec![encode(stream, last, bytes)];
    }
    let count = bytes.len().div_ceil(CHUNK);
    bytes
        .chunks(CHUNK)
        .enumerate()
        .map(|(index, chunk)| encode(stream, if index + 1 == count { last } else { part }, chunk))
        .collect()
}
