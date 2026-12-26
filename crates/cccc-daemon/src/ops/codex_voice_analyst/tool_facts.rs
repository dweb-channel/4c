//! What a tool call works on and what came of it, in the words the activity
//! journal uses, whichever provider ran it. Nothing here is safe to show yet:
//! the journal's writer knows the private values, and redacts and shortens.
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How much of an output travels to the journal's writer, which shows far less.
/// A longer output is cut here, so what redaction could no longer recognize at
/// the cut stays far behind the part that is shown.
pub(crate) const RAW_OUTPUT_CHARS: usize = 64 * 1024;
const MAX_PATHS: usize = 6;
/// Beyond this many line pairs a change counts as replacing every line.
const MAX_DIFF_CELLS: usize = 1_000_000;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ToolFacts {
    /// `read`, `search`, `patch`, `command`, `web` or `tool`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) kind: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) file_paths: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) query: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) output: Option<String>,
    /// Lines added and removed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) diff: Option<(u32, u32)>,
}

impl ToolFacts {
    /// What a call's name and arguments tell.
    pub(super) fn of_call(tool: &str, input: &Value) -> Self {
        let mut facts = Self {
            kind: Some(kind_of_tool(tool).to_owned()),
            command: words(argument(input, &["command", "cmd", "commandline"])),
            query: words(argument(input, &["query", "pattern", "q", "url"])),
            ..Self::default()
        };
        for key in [
            "path",
            "filepath",
            "absolutepath",
            "targetfile",
            "notebookpath",
            "directorypath",
            "paths",
        ] {
            match argument(input, &[key]) {
                Value::Array(paths) => paths
                    .iter()
                    .filter_map(Value::as_str)
                    .for_each(|path| facts.add_path(path)),
                path => facts.add_path(path.as_str().unwrap_or_default()),
            }
        }
        facts
    }

    pub(super) fn set_kind(&mut self, kind: &str) {
        self.kind = Some(kind.to_owned());
    }

    pub(super) fn add_path(&mut self, path: &str) {
        let path = path.trim();
        if !path.is_empty()
            && self.file_paths.len() < MAX_PATHS
            && !self.file_paths.iter().any(|known| known == path)
        {
            self.file_paths.push(path.to_owned());
        }
    }

    pub(super) fn add_change(&mut self, change: Change) {
        let (added, removed) = self.diff.unwrap_or_default();
        self.diff = Some((
            added.saturating_add(change.added),
            removed.saturating_add(change.removed),
        ));
        let mut output = self.output.take().unwrap_or_default();
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        output.push_str(&change.text);
        self.output = excerpt(&output);
    }

    /// The call ended with this text. A file's own content and the receipt of
    /// a change say nothing the path and the diff do not, so they stay out.
    pub(super) fn finish(&mut self, output: &str, failed: bool) {
        if failed || !matches!(self.kind.as_deref(), Some("read" | "patch")) {
            self.output = excerpt(output).or(self.output.take());
        }
    }
}

pub(super) struct Change {
    added: u32,
    removed: u32,
    text: String,
}

impl Change {
    /// From the lines of a unified diff, with or without its headers.
    pub(super) fn from_unified<'a>(lines: impl Iterator<Item = &'a str>) -> Self {
        let mut change = Self {
            added: 0,
            removed: 0,
            text: String::new(),
        };
        // Inside a hunk `--- x` is a removed line `-- x`, not a header.
        let mut in_hunk = false;
        for line in lines {
            if line.starts_with("@@") {
                in_hunk = true;
            } else if !in_hunk && (line.starts_with("--- ") || line.starts_with("+++ ")) {
                continue;
            }
            change.added += u32::from(line.starts_with('+'));
            change.removed += u32::from(line.starts_with('-'));
            change.text.push_str(line);
            change.text.push('\n');
        }
        change
    }

    pub(super) fn between(old: &str, new: &str) -> Self {
        let (old, new) = (
            old.lines().collect::<Vec<_>>(),
            new.lines().collect::<Vec<_>>(),
        );
        let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let end = old[start..]
            .iter()
            .rev()
            .zip(new[start..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let (old, new) = (&old[start..old.len() - end], &new[start..new.len() - end]);
        let mut change = Self {
            added: 0,
            removed: 0,
            text: String::new(),
        };
        let width = new.len() + 1;
        // The longest common run of lines from each pair of positions on.
        let common = (old.len().saturating_mul(new.len()) <= MAX_DIFF_CELLS).then(|| {
            let mut table = vec![0u32; (old.len() + 1) * width];
            for i in (0..old.len()).rev() {
                for j in (0..new.len()).rev() {
                    table[i * width + j] = if old[i] == new[j] {
                        table[(i + 1) * width + j + 1] + 1
                    } else {
                        table[(i + 1) * width + j].max(table[i * width + j + 1])
                    };
                }
            }
            table
        });
        let (mut i, mut j) = (0, 0);
        while i < old.len() || j < new.len() {
            if let Some(table) = &common
                && i < old.len()
                && j < new.len()
            {
                if old[i] == new[j] {
                    (i, j) = (i + 1, j + 1);
                    continue;
                }
                if table[(i + 1) * width + j] < table[i * width + j + 1] {
                    change.push('+', new[j]);
                    j += 1;
                    continue;
                }
            }
            if i < old.len() {
                change.push('-', old[i]);
                i += 1;
            } else {
                change.push('+', new[j]);
                j += 1;
            }
        }
        change
    }

    fn push(&mut self, sign: char, line: &str) {
        if sign == '+' {
            self.added += 1;
        } else {
            self.removed += 1;
        }
        self.text.push(sign);
        self.text.push_str(line);
        self.text.push('\n');
    }
}

/// A tool by its name, for providers that do not say what kind it is.
fn kind_of_tool(tool: &str) -> &'static str {
    match plain(tool).as_str() {
        "read" | "readfile" | "view" | "viewfile" | "cat" | "ls" | "list" | "listdir"
        | "listfiles" | "listdirectory" => "read",
        "grep" | "glob" | "search" | "find" | "grepsearch" | "findbyname" | "codebasesearch"
        | "searchfiles" => "search",
        "edit"
        | "write"
        | "multiedit"
        | "notebookedit"
        | "patch"
        | "applypatch"
        | "writefile"
        | "editfile"
        | "writetofile"
        | "replacefilecontent"
        | "multireplacefilecontent"
        | "deletefile" => "patch",
        "bash" | "shell" | "exec" | "execute" | "terminal" | "runcommand" | "runterminalcmd" => {
            "command"
        }
        "webfetch" | "websearch" | "searchweb" | "fetch" | "readurlcontent" => "web",
        _ => "tool",
    }
}

/// Providers spell one argument `file_path`, `filePath` or `FilePath`.
fn plain(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn argument<'a>(input: &'a Value, names: &[&str]) -> &'a Value {
    let fields = input.as_object();
    names
        .iter()
        .find_map(|name| {
            fields?
                .iter()
                .find(|(key, value)| !value.is_null() && plain(key) == *name)
        })
        .map_or(&Value::Null, |(_, value)| value)
}

/// A command comes as one string or as its words.
fn words(value: &Value) -> Option<String> {
    let text = match value {
        Value::Array(words) => words
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(" "),
        value => value.as_str().unwrap_or_default().to_owned(),
    };
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn excerpt(text: &str) -> Option<String> {
    let text = text.trim_matches(['\r', '\n']);
    (!text.trim().is_empty()).then(|| text.chars().take(RAW_OUTPUT_CHARS).collect())
}

/// The text of a tool result: a string, or a list of content blocks.
pub(super) fn result_text(content: &Value) -> String {
    match content {
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        content => content.as_str().unwrap_or_default().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_counts_only_the_lines_that_differ() {
        let change = Change::between("a\nb\nc\nd\n", "a\nx\nc\nd\ne\n");
        assert_eq!((change.added, change.removed), (2, 1));
        assert_eq!(change.text, "-b\n+x\n+e\n");
        let change = Change::from_unified(
            "--- a/q.sql\n+++ b/q.sql\n@@ -1,2 +1,1 @@\n--- old note\n select 1".lines(),
        );
        assert_eq!((change.added, change.removed), (0, 1));
    }
}
