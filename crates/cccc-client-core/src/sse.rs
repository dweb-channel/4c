//! The part of server-sent events the Host uses: `event`, `data` and comments.

const MAX_FRAME_BYTES: usize = 1024 * 1024;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Frame {
    pub event: String,
    pub data: String,
}

#[derive(Default)]
pub(crate) struct Decoder {
    line: Vec<u8>,
    frame: Frame,
}

impl Decoder {
    /// Returns the frames completed by `bytes`, or `None` if a frame is too big.
    pub fn push(&mut self, bytes: &[u8]) -> Option<Vec<Frame>> {
        let mut frames = Vec::new();
        for byte in bytes {
            if *byte != b'\n' {
                self.line.push(*byte);
                if self.line.len() + self.frame.data.len() > MAX_FRAME_BYTES {
                    return None;
                }
                continue;
            }
            let line = std::mem::take(&mut self.line);
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches('\r');
            if line.is_empty() {
                let frame = std::mem::take(&mut self.frame);
                if !frame.data.is_empty() {
                    frames.push(frame);
                }
                continue;
            }
            let (field, value) = line.split_once(':').unwrap_or((line, ""));
            let value = value.strip_prefix(' ').unwrap_or(value);
            match field {
                "event" => self.frame.event = value.to_owned(),
                "data" => {
                    if !self.frame.data.is_empty() {
                        self.frame.data.push('\n');
                    }
                    self.frame.data.push_str(value);
                }
                _ => {}
            }
        }
        Some(frames)
    }
}
