use super::*;
use std::fs::{read_to_string, write};

#[test]
fn a_new_home_links_the_guide_to_soul_memory_and_skills() {
    let root = tempfile::tempdir().expect("root");
    prepare(root.path(), "Ada").expect("prepare");

    let guide = read_to_string(root.path().join("AGENTS.md")).expect("guide");
    assert!(
        guide.contains("You are Ada") && guide.contains("SOUL.md") && guide.contains("MEMORY.md")
    );
    assert_eq!(
        read_to_string(root.path().join("CLAUDE.md")).expect("claude"),
        CLAUDE
    );
    assert!(root.path().join("memory").is_dir());
    #[cfg(unix)]
    {
        write(root.path().join("skills/probe"), "x").expect("skill");
        for runtime in [".agents", ".claude"] {
            assert!(root.path().join(runtime).join("skills/probe").is_file());
        }
    }
}

#[test]
fn preparing_again_keeps_soul_and_memory_and_refreshes_only_our_guide() {
    let root = tempfile::tempdir().expect("root");
    prepare(root.path(), "Ada").expect("first");
    for file in ["SOUL.md", "MEMORY.md", "CLAUDE.md"] {
        write(root.path().join(file), "mine").expect("edit");
    }
    let guide = root.path().join("AGENTS.md");
    write(&guide, format!("old text\n{MARKER}\n")).expect("old guide");
    prepare(root.path(), "Ada").expect("again");
    for file in ["SOUL.md", "MEMORY.md", "CLAUDE.md"] {
        assert_eq!(
            read_to_string(root.path().join(file)).expect("kept"),
            "mine"
        );
    }
    assert_eq!(read_to_string(&guide).expect("refreshed"), agents("Ada"));

    write(&guide, "the user's own guide").expect("own guide");
    prepare(root.path(), "Ada").expect("own guide kept");
    assert_eq!(
        read_to_string(&guide).expect("kept"),
        "the user's own guide"
    );
}
