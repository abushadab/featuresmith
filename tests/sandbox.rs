//! The sandboxes the other tests run in: where they may lie and what they leave behind.

mod support;

use std::fs;

use featuresmith::fsx;
use support::{Folder, Sandbox};

#[test]
fn a_temp_folder_inside_a_project_is_refused_before_anything_is_created() {
    let outer = Sandbox::new("sandbox-guard");
    outer.write_config("");
    let temp = outer.project.join("target/tmp");
    fs::create_dir_all(&temp).expect("folder");
    let before = fsx::walk(&outer.project);

    let refused = std::panic::catch_unwind(|| Folder::new_in(&temp, "refused"));
    let message = *refused
        .err()
        .expect("refused")
        .downcast::<String>()
        .expect("message");
    let project = format!(
        "inside the Featuresmith project {} (",
        outer.project.display()
    );
    assert!(
        message.contains(&project) && message.contains("Set TMPDIR"),
        "{message}"
    );
    assert_eq!(fsx::walk(&outer.project), before);
}

#[test]
fn sandboxes_of_one_name_are_apart_and_leave_nothing() {
    let first = Sandbox::new("sandbox-twice");
    let second = Sandbox::new("sandbox-twice");
    let (gone, kept) = (first.root.clone(), second.root.clone());
    assert_ne!(gone, kept);
    drop(first);
    assert!(!gone.parent().expect("folder").exists());
    assert!(kept.is_dir());
    drop(second);
    assert!(!kept.parent().expect("folder").exists());
}
