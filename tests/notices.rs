//! The notice file that ships with the program is the one the current dependencies call for.

#[path = "../examples/notices.rs"]
mod notices;

#[test]
fn the_notice_file_lists_the_current_dependencies_and_their_licences() {
    let expected = notices::generate().expect("notices");
    assert!(
        expected == include_str!("../THIRD-PARTY-NOTICES.md"),
        "THIRD-PARTY-NOTICES.md is out of date: run `cargo run --example notices`"
    );
}
