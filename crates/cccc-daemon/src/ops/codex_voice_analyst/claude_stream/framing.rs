use serde_json::Value;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::{ChildStdin, ChildStdout};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

const FRAME_LIMIT: u64 = 16 * 1024 * 1024;

pub(super) fn spawn_reader(
    stdout: ChildStdout,
    sender: mpsc::Sender<io::Result<Value>>,
) -> io::Result<()> {
    std::thread::Builder::new()
        .name("cccc-claude-stream-out".into())
        .spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let result = read_record(&mut reader);
                let ended = result.is_err();
                if sender.blocking_send(result).is_err() || ended {
                    break;
                }
            }
        })?;
    Ok(())
}

/// The next record. A line that is no JSON object is stray output (a hook can
/// write one); a broken or cut record ends the stream instead of being guessed.
fn read_record(reader: &mut impl BufRead) -> io::Result<Value> {
    let invalid = |message| io::Error::new(io::ErrorKind::InvalidData, message);
    loop {
        let mut line = Vec::new();
        reader
            .by_ref()
            .take(FRAME_LIMIT + 1)
            .read_until(b'\n', &mut line)?;
        if line.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "Claude Code's output ended",
            ));
        }
        if line.last() != Some(&b'\n') {
            return Err(invalid("Claude Code's record was cut or too long"));
        }
        if line.trim_ascii_start().first() != Some(&b'{') {
            continue;
        }
        return serde_json::from_slice(&line)
            .map_err(|_| invalid("Claude Code's record was not valid JSON"));
    }
}

pub(super) async fn write(stdin: &Arc<Mutex<ChildStdin>>, message: Value) -> io::Result<()> {
    let stdin = Arc::clone(stdin);
    tokio::task::spawn_blocking(move || {
        let mut line = serde_json::to_vec(&message).map_err(io::Error::other)?;
        line.push(b'\n');
        let mut stdin = stdin
            .lock()
            .map_err(|_| io::Error::other("Claude Code input lock failed"))?;
        stdin.write_all(&line)?;
        stdin.flush()
    })
    .await
    .map_err(|_| io::Error::other("Claude Code input writer failed"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stray_lines_are_skipped_and_broken_records_end_the_stream() {
        let mut reader = io::Cursor::new("hook says hi\n\n{\"type\":\"system\"}\n");
        assert_eq!(read_record(&mut reader).expect("record")["type"], "system");
        assert_eq!(
            read_record(&mut reader).expect_err("end").kind(),
            io::ErrorKind::UnexpectedEof
        );
        for broken in ["{\"type\":\"result\"}", "{not json}\n"] {
            assert_eq!(
                read_record(&mut io::Cursor::new(broken))
                    .expect_err("broken")
                    .kind(),
                io::ErrorKind::InvalidData
            );
        }
    }
}
