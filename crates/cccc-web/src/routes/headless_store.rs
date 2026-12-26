use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Kept per actor, so busy members never push another one's turn out.
pub const REPLAY_ACTOR_LIMIT: usize = 400;
const REVERSE_READ_CHUNK_BYTES: usize = 64 * 1024;
const MAX_REPLAY_BYTES: u64 = 8 * 1024 * 1024;
const MAX_INCREMENTAL_READ_BYTES: usize = 1024 * 1024;
const MAX_EVENT_LINE_BYTES: usize = 8 * 1024 * 1024;

const REPLAY_START_TYPES: &[&str] = &[
    "headless.turn.started",
    "headless.control.queued",
    "headless.control.started",
    "headless.control.requeued",
];
const REPLAY_END_TYPES: &[&str] = &[
    "headless.turn.completed",
    "headless.turn.failed",
    "headless.turn.cancelled",
    "headless.control.completed",
    "headless.control.failed",
];

pub struct HeadlessEventTail {
    path: PathBuf,
    offset: u64,
    pending: Vec<u8>,
    dropping_oversized_line: bool,
}

impl HeadlessEventTail {
    pub fn open(path: PathBuf, replay: bool) -> io::Result<(Self, Vec<Value>)> {
        let mut file = match File::open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok((
                    Self {
                        path,
                        offset: 0,
                        pending: Vec::new(),
                        dropping_oversized_line: false,
                    },
                    Vec::new(),
                ));
            }
            Err(error) => return Err(error),
        };
        let offset = file.metadata()?.len();
        let (pending, dropping_oversized_line) = unfinished_tail(&mut file, offset)?;
        let replay_end = offset.saturating_sub(pending.len() as u64);
        let events = if replay {
            replay_events_from_file(&mut file, replay_end)?
        } else {
            Vec::new()
        };
        Ok((
            Self {
                path,
                offset,
                pending,
                dropping_oversized_line,
            },
            events,
        ))
    }

    pub fn read_new(&mut self) -> io::Result<Vec<Value>> {
        let mut file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let len = file.metadata()?.len();
        if len < self.offset {
            self.offset = 0;
            self.pending.clear();
            self.dropping_oversized_line = false;
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let remaining = len.saturating_sub(self.offset);
        let read_len = remaining.min(MAX_INCREMENTAL_READ_BYTES as u64) as usize;
        let mut appended = vec![0; read_len];
        file.read_exact(&mut appended)?;
        self.offset += appended.len() as u64;
        if appended.is_empty() {
            return Ok(Vec::new());
        }

        if self.dropping_oversized_line {
            if let Some(newline) = appended.iter().position(|byte| *byte == b'\n') {
                self.dropping_oversized_line = false;
                self.pending.extend_from_slice(&appended[newline + 1..]);
            }
        } else {
            self.pending.extend_from_slice(&appended);
        }
        if self.pending.len() > MAX_EVENT_LINE_BYTES && !self.pending.contains(&b'\n') {
            self.pending.clear();
            self.dropping_oversized_line = true;
            return Ok(Vec::new());
        }
        let complete_len = self
            .pending
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |index| index + 1);
        if complete_len == 0 {
            return Ok(Vec::new());
        }
        let complete = self.pending.drain(..complete_len).collect::<Vec<_>>();
        Ok(parse_json_lines(&complete))
    }
}

// A writer can be between its JSON and newline writes when a subscriber opens.
// Keep that unfinished record for the live tail instead of losing its prefix.
fn unfinished_tail(file: &mut File, end: u64) -> io::Result<(Vec<u8>, bool)> {
    let mut position = end;
    let mut chunks = Vec::new();
    let mut length = 0;
    while position > 0 {
        let size = position.min(REVERSE_READ_CHUNK_BYTES as u64) as usize;
        position -= size as u64;
        file.seek(SeekFrom::Start(position))?;
        let mut chunk = vec![0; size];
        file.read_exact(&mut chunk)?;
        let newline = chunk.iter().rposition(|byte| *byte == b'\n');
        if let Some(index) = newline {
            chunk.drain(..=index);
        }
        length += chunk.len();
        if length > MAX_EVENT_LINE_BYTES {
            return Ok((Vec::new(), true));
        }
        chunks.push(chunk);
        if newline.is_some() {
            break;
        }
    }
    chunks.reverse();
    Ok((chunks.concat(), false))
}

fn replay_events_from_file(file: &mut File, end: u64) -> io::Result<Vec<Value>> {
    if end == 0 {
        return Ok(Vec::new());
    }
    let position = end.saturating_sub(MAX_REPLAY_BYTES);
    file.seek(SeekFrom::Start(position))?;
    let mut bytes = vec![0; (end - position) as usize];
    file.read_exact(&mut bytes)?;
    // The first line of a cut read may have lost its beginning.
    let whole = if position == 0 {
        0
    } else {
        bytes
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(bytes.len(), |index| index + 1)
    };
    Ok(project_replay_events(parse_json_lines(&bytes[whole..])))
}

fn parse_json_lines(bytes: &[u8]) -> Vec<Value> {
    bytes
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.iter().all(u8::is_ascii_whitespace))
        .filter(|line| line.len() <= MAX_EVENT_LINE_BYTES)
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect()
}

/// Each actor's latest turn: its start and its newest events.
fn project_replay_events(events: Vec<Value>) -> Vec<Value> {
    let mut active_start = BTreeMap::<String, usize>::new();
    let mut latest_completed_start = BTreeMap::<String, usize>::new();
    let mut latest_seen_start = BTreeMap::<String, usize>::new();
    let mut first_seen = BTreeMap::<String, usize>::new();

    for (index, event) in events.iter().enumerate() {
        let Some(actor_id) = event
            .get("actor_id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        else {
            continue;
        };
        let Some(event_type) = event
            .get("type")
            .and_then(Value::as_str)
            .filter(|kind| !kind.is_empty())
        else {
            continue;
        };
        first_seen.entry(actor_id.to_owned()).or_insert(index);
        if REPLAY_START_TYPES.contains(&event_type) {
            active_start.insert(actor_id.to_owned(), index);
            latest_seen_start.insert(actor_id.to_owned(), index);
        } else if REPLAY_END_TYPES.contains(&event_type) {
            let start = active_start
                .remove(actor_id)
                .or_else(|| latest_seen_start.get(actor_id).copied())
                .or_else(|| first_seen.get(actor_id).copied())
                .unwrap_or(index);
            latest_completed_start.insert(actor_id.to_owned(), start);
        }
    }

    let mut replay_start = latest_completed_start;
    replay_start.extend(active_start);
    if replay_start.is_empty() {
        return Vec::new();
    }
    let mut kept = BTreeMap::<&str, usize>::new();
    let mut keep = vec![false; events.len()];
    for (index, event) in events.iter().enumerate().rev() {
        let Some((actor_id, start)) = event
            .get("actor_id")
            .and_then(Value::as_str)
            .and_then(|actor_id| Some((actor_id, *replay_start.get(actor_id)?)))
        else {
            continue;
        };
        let count = kept.entry(actor_id).or_default();
        // The start always stays: without it the turn is not shown at all.
        if index == start || (index > start && *count + 1 < REPLAY_ACTOR_LIMIT) {
            *count += 1;
            keep[index] = true;
        }
    }
    events
        .into_iter()
        .zip(keep)
        .filter_map(|(event, keep)| keep.then_some(event))
        .collect()
}

pub fn read_replay_events(path: &Path) -> io::Result<Vec<Value>> {
    HeadlessEventTail::open(path.to_path_buf(), true).map(|(_, events)| events)
}

#[cfg(test)]
mod tests {
    use super::{HeadlessEventTail, read_replay_events};
    use serde_json::{Value, json};
    use std::fs::OpenOptions;
    use std::io::Write;

    fn append(path: &std::path::Path, value: &Value) {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .expect("open headless event fixture");
        writeln!(
            file,
            "{}",
            serde_json::to_string(value).expect("serialize headless event fixture")
        )
        .expect("append headless event fixture");
    }

    #[test]
    fn replay_keeps_only_the_latest_turn_per_actor_from_a_bounded_tail() {
        let dir = tempfile::tempdir().expect("create temporary group");
        let path = dir.path().join("events.jsonl");
        append(
            &path,
            &json!({"actor_id":"a","type":"headless.turn.started","data":{"turn":1}}),
        );
        append(
            &path,
            &json!({"actor_id":"a","type":"headless.message.delta","data":{"text":"old"}}),
        );
        append(
            &path,
            &json!({"actor_id":"a","type":"headless.turn.completed","data":{}}),
        );
        append(
            &path,
            &json!({"actor_id":"b","type":"headless.turn.started","data":{}}),
        );
        append(
            &path,
            &json!({"actor_id":"a","type":"headless.turn.started","data":{"turn":2}}),
        );
        append(
            &path,
            &json!({"actor_id":"a","type":"headless.message.delta","data":{"text":"new"}}),
        );

        let events = read_replay_events(&path).expect("read replay events");
        assert_eq!(events.len(), 3);
        assert_eq!(events[0]["actor_id"], "b");
        assert_eq!(events[1]["data"]["turn"], 2);
        assert_eq!(events[2]["data"]["text"], "new");
    }

    #[test]
    fn replay_keeps_a_quiet_turn_while_another_member_is_busy() {
        let dir = tempfile::tempdir().expect("temporary group");
        let path = dir.path().join("events.jsonl");
        for kind in ["headless.turn.started", "headless.activity.started"] {
            append(&path, &json!({"actor_id":"quiet","type":kind,"data":{}}));
        }
        append(
            &path,
            &json!({"actor_id":"busy","type":"headless.turn.started","data":{}}),
        );
        for index in 0..900 {
            append(
                &path,
                &json!({"actor_id":"busy","type":"headless.message.delta","data":{"index":index}}),
            );
        }

        let events = read_replay_events(&path).expect("read replay events");
        let of = |actor: &str| events.iter().filter(|e| e["actor_id"] == actor).count();
        assert_eq!(of("quiet"), 2);
        assert_eq!(of("busy"), super::REPLAY_ACTOR_LIMIT);
    }

    #[test]
    fn replay_keeps_the_start_and_newest_events_of_a_long_cancelled_turn() {
        let dir = tempfile::tempdir().expect("temporary group");
        let path = dir.path().join("events.jsonl");
        append(
            &path,
            &json!({"actor_id":"a","type":"headless.turn.started","data":{"stream_id":"generation:turn"}}),
        );
        for index in 0..405 {
            append(
                &path,
                &json!({"actor_id":"a","type":"headless.message.delta","data":{"stream_id":"generation:turn","index":index,"delta":"partial"}}),
            );
        }
        append(
            &path,
            &json!({"actor_id":"a","type":"headless.turn.cancelled","data":{"stream_id":"generation:turn","status":"cancelled"}}),
        );

        let (mut tail, snapshot) =
            HeadlessEventTail::open(path, true).expect("open cancelled turn replay");
        assert_eq!(snapshot.len(), super::REPLAY_ACTOR_LIMIT);
        assert!(snapshot.iter().all(|event| event["actor_id"] == "a"));
        assert_eq!(snapshot[0]["type"], "headless.turn.started");
        assert_eq!(snapshot[1]["data"]["index"], 7);
        assert_eq!(
            snapshot.last().expect("cancelled turn")["type"],
            "headless.turn.cancelled"
        );
        assert!(
            tail.read_new()
                .expect("no duplicate live events")
                .is_empty()
        );
    }
}
