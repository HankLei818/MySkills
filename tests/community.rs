use myskills::repository::community::Source;
#[test]
fn community_requires_an_explicit_public_source_before_any_io() {
    let url = "https://github.com/owner/repo";
    assert!(Source::new(false, url, "main").is_err());
    for wrong in [
        "http://github.com/user/repo",
        "https://ghp_1234567890123@github.com/user/repo",
        "https://github.com/user/repo?token=bad",
        "file:///tmp/repo",
        "git@github.com:user/repo",
        "https://gitlab.example.com/user/repo",
        "https://github.com/example/skills/tree/main",
        "https://github.com.example.com/name/repo",
        "https://github.com/user/../repo",
        "https://gitlab.com/user/ghp_123456789012345.git",
    ] {
        assert!(Source::new(true, wrong, "main").is_err(), "{wrong}");
    }
    for bad in [
        "",
        "-x",
        "foo/../bar",
        "HEAD:secret",
        "refs/heads//x",
        "a\\b",
        "main~2",
    ] {
        assert!(Source::new(true, url, bad).is_err(), "{bad}");
    }
    let source = Source::new(true, url, "stable/first").unwrap();
    assert_eq!(source.url(), "https://github.com/owner/repo.git");
    assert_eq!(source.branch(), "stable/first");
    assert!(Source::new(true, "https://gitlab.com/org/team/repo.git", "main").is_ok());
}
