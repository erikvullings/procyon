use super::*;

#[test]
fn writes_to_different_files_do_not_conflict() {
    assert!(!Footprint::writing("a.md").conflicts_with(&Footprint::writing("b.md")));
    assert!(!Footprint::writing("a.md").conflicts_with(&Footprint::writing("a.md.bak")));
}

#[test]
fn a_write_conflicts_with_the_same_path_and_with_paths_under_it() {
    assert!(Footprint::writing("a.md").conflicts_with(&Footprint::writing("a.md")));
    assert!(Footprint::writing("docs").conflicts_with(&Footprint::reading("docs/a.md")));
    assert!(Footprint::reading("docs/a.md").conflicts_with(&Footprint::writing("docs")));
    assert!(Footprint::writing("docs/a.md").conflicts_with(&Footprint::reading("")));
}

#[test]
fn reads_never_conflict_with_reads() {
    assert!(!Footprint::reading("a").conflicts_with(&Footprint::reading("a")));
    assert!(!Footprint::read_anything().conflicts_with(&Footprint::read_anything()));
}

#[test]
fn anything_conflicts_with_everything_that_changes_or_is_read() {
    assert!(Footprint::anything().conflicts_with(&Footprint::reading("a")));
    assert!(Footprint::anything().conflicts_with(&Footprint::anything()));
    assert!(Footprint::writing("a").conflicts_with(&Footprint::read_anything()));
}

#[test]
fn paths_are_normalised_inside_the_working_folder() {
    assert_eq!(
        normalize_footprint_path("./a//b/../c.md").as_deref(),
        Ok("a/c.md")
    );
    assert_eq!(normalize_footprint_path(".").as_deref(), Ok(""));
    assert_eq!(normalize_footprint_path("a\\b").as_deref(), Ok("a/b"));
}

#[test]
fn paths_outside_or_secret_are_refused() {
    for path in [
        "../x",
        "a/../../x",
        "/etc/passwd",
        "C:\\x",
        ".env",
        "a/id_rsa",
        ".ssh/config",
    ] {
        assert!(normalize_footprint_path(path).is_err(), "{path}");
    }
}
