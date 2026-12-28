use std::collections::BTreeSet;

use super::{LinkKind, Relocation, parse_links, resolve, rewrite};

fn notes(paths: &[&str]) -> BTreeSet<String> {
    paths.iter().map(|path| (*path).to_owned()).collect()
}

fn targets(text: &str) -> Vec<(LinkKind, String)> {
    parse_links(text)
        .into_iter()
        .map(|link| (link.kind, link.target))
        .collect()
}

#[test]
fn wiki_and_relative_markdown_links_are_read_but_not_code_or_urls() {
    let text = "[[A]] ![[b#Part|label]] [x](sub/c%20d.md#top) [y](<e f.md> \"t\")\n\
                `[[no]]` [w](https://example.org) [h](#here) [[ -f x ]]\n\
                ```\n[[fenced]]\n```\n![img](attachments/p.png)\n";
    assert_eq!(
        targets(text),
        [
            (LinkKind::Wiki, "A".into()),
            (LinkKind::Wiki, "b".into()),
            (LinkKind::Markdown, "sub/c d.md".into()),
            (LinkKind::Markdown, "e f.md".into()),
            (LinkKind::Markdown, "attachments/p.png".into()),
        ]
    );
}

#[test]
fn a_wiki_name_prefers_the_same_folder_then_the_shortest_path() {
    let all = notes(&["a/x.md", "x.md", "a/y.md", "b/deep/x.md"]);
    let link = &parse_links("[[X]]")[0];
    assert_eq!(resolve(link, "a/y.md", &all).as_deref(), Some("a/x.md"));
    assert_eq!(resolve(link, "c/y.md", &all).as_deref(), Some("x.md"));
    let nested = &parse_links("[[deep/x]]")[0];
    assert_eq!(
        resolve(nested, "a/y.md", &all).as_deref(),
        Some("b/deep/x.md")
    );
}

#[test]
fn markdown_links_cannot_leave_the_notes_folder() {
    let all = notes(&["x.md"]);
    let link = &parse_links("[x](../x.md)")[0];
    assert_eq!(resolve(link, "y.md", &all), None);
    assert_eq!(resolve(link, "a/y.md", &all).as_deref(), Some("x.md"));
}

#[test]
fn renaming_rewrites_both_link_styles_and_keeps_labels_and_fragments() {
    let all = notes(&["old.md", "sub/from.md"]);
    let change = Relocation {
        from: "old.md",
        to: "new name.md",
        before: &all,
    };
    let (text, lines) = rewrite(
        "[[old#Part|here]] and [o](../old.md#top)\nplain\n![[OLD.md]]\n",
        "sub/from.md",
        &change,
    )
    .unwrap();
    assert_eq!(
        text,
        "[[new name#Part|here]] and [o](../new%20name.md#top)\nplain\n![[new name.md]]\n"
    );
    assert_eq!(lines.iter().map(|l| l.line).collect::<Vec<_>>(), [0, 2]);
}

#[test]
fn moving_a_note_adjusts_its_own_relative_links_and_leaves_bare_wiki_names() {
    let all = notes(&["a.md", "b.md"]);
    let change = Relocation {
        from: "a.md",
        to: "sub/a.md",
        before: &all,
    };
    let (moved, _) = rewrite(
        "[b](b.md) ![p](attachments/p.png) [[b]] [me](a.md) [out](../x.md)",
        "a.md",
        &change,
    )
    .unwrap();
    assert_eq!(
        moved,
        "[b](../b.md) ![p](../attachments/p.png) [[b]] [me](a.md) [out](../x.md)"
    );
    assert_eq!(rewrite("[[a]] [[b]]", "b.md", &change), None);
    assert_eq!(
        rewrite("[a](a.md)", "b.md", &change).unwrap().0,
        "[a](sub/a.md)"
    );
}

#[test]
fn a_new_name_that_would_resolve_elsewhere_is_written_with_its_folder() {
    let all = notes(&["x.md", "other/y.md", "other/s.md"]);
    let change = Relocation {
        from: "x.md",
        to: "y.md",
        before: &all,
    };
    // `other/y.md` sits next to the source and would win over the bare name.
    assert_eq!(rewrite("[[x]]", "other/s.md", &change).unwrap().0, "[[/y]]");
    let link = &parse_links("[[/y]]")[0];
    let after = notes(&["y.md", "other/y.md"]);
    assert_eq!(resolve(link, "other/s.md", &after).as_deref(), Some("y.md"));
}

fn moved(text: &str, source: &str, from: &str, to: &str, before: &[&str]) -> Option<String> {
    let before = notes(before);
    let change = Relocation {
        from,
        to,
        before: &before,
    };
    rewrite(text, source, &change).map(|(text, _)| text)
}

#[test]
fn a_rename_keeps_unrelated_links_on_the_note_they_pointed_at() {
    // The new name takes precedence over the old target of `[[target]]`.
    assert_eq!(
        moved(
            "[[target]]\n",
            "sub/s.md",
            "sub/other.md",
            "sub/target.md",
            &["sub/s.md", "sub/other.md", "target.md"],
        )
        .as_deref(),
        Some("[[/target]]\n")
    );
    assert_eq!(
        moved(
            "[x](Note.md)\n",
            "s.md",
            "other.md",
            "Note.md",
            &["s.md", "other.md", "note.md"],
        )
        .as_deref(),
        Some("[x](note.md)\n")
    );
}

#[test]
fn a_moved_note_keeps_its_own_links_on_the_same_notes() {
    assert_eq!(
        moved(
            "[[x]]\n",
            "a/s.md",
            "a/s.md",
            "b/s.md",
            &["a/s.md", "a/x.md", "b/x.md"],
        )
        .as_deref(),
        Some("[[a/x]]\n")
    );
}

#[test]
fn fences_follow_their_length_and_info_string() {
    let text = "````md\n```\n[[in]]\n```` not a close\n[[in2]]\n`````\n[[out]]\n\
                ``` a`b\n[[out2]]\n~~~ a`b\n[[in3]]\n~~~\n";
    assert_eq!(
        targets(text),
        [
            (LinkKind::Wiki, "out".into()),
            (LinkKind::Wiki, "out2".into()),
        ]
    );
}

#[test]
fn indented_code_is_skipped_but_list_and_paragraph_continuations_are_not() {
    let text = "    [[code]]\n\n\t[[code2]]\n\ntext\n    [[paragraph]]\n\n- item\n\n    [[list]]\n\n\
                \u{20}       [[code3]]\n\nend\n\n    [[code4]]\n# H\n    [[code5]]\n";
    assert_eq!(
        targets(text),
        [
            (LinkKind::Wiki, "paragraph".into()),
            (LinkKind::Wiki, "list".into()),
        ]
    );
}

#[test]
fn a_byte_order_mark_does_not_hide_a_fence_or_shift_links() {
    assert!(targets("\u{feff}```\n[[in]]\n```\n").is_empty());
    let text = "\u{feff}[[a]]\n";
    assert_eq!(&text[parse_links(text)[0].span.clone()], "a");
}
