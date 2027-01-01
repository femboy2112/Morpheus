use super::*;
use crate::fixture;

fn open() -> (Vec<u8>, Project) {
    let wav = fixture().unwrap();
    let project = Project::new(
        &wav,
        "source.wav".into(),
        Some(include_bytes!("../../examples/cut.json")),
    )
    .unwrap();
    (wav, project)
}

fn generate(project: &Project, wav: &[u8], seed: &str) -> Project {
    project
        .apply(
            Command::Generate {
                parent: None,
                seed: seed.into(),
            },
            Some(wav),
        )
        .unwrap()
}

#[test]
fn two_generations_replay_after_restart() {
    let (wav, project) = open();
    let project = generate(&project, &wav, "2112");
    let first = project.groups[0].children;
    let project = project
        .apply(Command::Choose { revision: first[2] }, None)
        .unwrap();
    let project = generate(&project, &wav, "2113");
    let later = project.groups[1].children[4];
    assert_eq!(project.groups[1].parent, first[2]);
    let project = project
        .apply(Command::Choose { revision: later }, None)
        .unwrap();

    let selected = project.render(&wav, None).unwrap();
    let alternative = project.render(&wav, Some(first[1])).unwrap();
    assert_ne!(selected.wav, alternative.wav);
    let saved = project.write().unwrap();
    let reopened = Project::read(&saved).unwrap();
    assert_eq!(reopened.head, later);
    assert_eq!(reopened.render(&wav, None).unwrap().wav, selected.wav);
    let reopened = reopened
        .apply(Command::Checkout { revision: first[1] }, None)
        .unwrap();
    assert_eq!(reopened.render(&wav, None).unwrap().wav, alternative.wav);
    assert_eq!(reopened.groups.len(), 2);
    assert_eq!(reopened.revisions.len(), 13);
    assert_eq!(
        reopened.annotations[first[2] as usize - 1].decision,
        Decision::Accepted
    );
    assert_eq!(
        reopened.annotations[first[1] as usize - 1].decision,
        Decision::Unreviewed
    );
}

#[test]
fn relink_accepts_a_new_name_for_the_same_bytes_only() {
    let (wav, project) = open();
    let mut different = wav.clone();
    different[44] ^= 1;
    assert!(wav::decode(&different).is_ok());
    assert!(crate::render(&different, include_bytes!("../../examples/cut.json")).is_ok());
    assert!(project
        .verify_source(&different)
        .unwrap_err()
        .contains("digest"));
    assert!(project.render(&different, None).is_err());
    let relink = |display_name: &str| Command::Relink {
        display_name: display_name.into(),
    };
    assert!(project
        .apply(relink("source.wav"), Some(&different))
        .is_err());
    assert!(project.apply(relink("source.wav"), None).is_err());
    let renamed = project.apply(relink("new name.wav"), Some(&wav)).unwrap();
    assert_eq!(renamed.source.display_name, "new name.wav");
    assert_eq!(renamed.source.sha256, project.source.sha256);
    assert_eq!(renamed.revisions[0].sha256, project.revisions[0].sha256);
}

#[test]
fn audition_undo_redo_and_divergence_preserve_immutable_results() {
    let (wav, project) = open();
    let project = generate(&project, &wav, "2112");
    let children = project.groups[0].children;
    let audition = |p: &Project, revision| p.apply(Command::Checkout { revision }, None).unwrap();
    let project = audition(&audition(&project, children[1]), children[2]);
    assert_eq!(project.undo, [1]);
    let undone = project.apply(Command::Undo {}, None).unwrap();
    assert_eq!(undone.head, 1);
    assert_eq!(
        undone.apply(Command::Redo {}, None).unwrap().head,
        children[2]
    );
    let fork = undone
        .apply(
            Command::Fork {
                revision: children[5],
            },
            None,
        )
        .unwrap();
    assert_eq!(fork.revisions.last().unwrap().parent, Some(children[5]));
    assert!(fork.redo.is_empty());
    assert_eq!(
        fork.revisions[children[2] as usize - 1].sha256,
        project.revisions[children[2] as usize - 1].sha256
    );
    assert_eq!(
        fork.render(&wav, None).unwrap().wav,
        project.render(&wav, Some(children[5])).unwrap().wav
    );
    assert!(fork.apply(Command::Redo {}, None).is_err());
    let renamed = fork
        .apply(
            Command::Rename {
                revision: children[1],
                label: "Bridge".into(),
            },
            None,
        )
        .unwrap();
    assert_eq!(
        renamed.annotations[children[1] as usize - 1].label,
        "Bridge"
    );
    assert_eq!(
        renamed.revisions[children[1] as usize - 1].sha256,
        project.revisions[children[1] as usize - 1].sha256
    );
}

#[test]
fn structure_integrity_and_budgets_are_checked_before_render() {
    let (wav, project) = open();
    let project = generate(&project, &wav, "2112");
    let mut duplicate = project.clone();
    duplicate.revisions[1].id = 1;
    assert!(duplicate.validate().is_err());
    let mut cyclic = project.clone();
    cyclic.revisions[1].parent = Some(2);
    assert!(cyclic.validate().is_err());
    let mut missing = project.clone();
    missing.revisions[2].parent = Some(0);
    assert!(missing.validate().is_err());
    let mut orphan = project.clone();
    orphan.groups.clear();
    assert!(orphan.validate().is_err());
    let mut unknown = project.clone();
    unknown.groups[0].operator = "bright-cuts-v999".into();
    assert!(unknown.validate().is_err());
    let mut changed = project.clone();
    changed.groups[0].seed = "2113".into();
    assert!(changed.validate().is_err());
    let mut changed = project.clone();
    changed.revisions[0].recipe.brushes[0].gain_db += 1.;
    assert!(changed.validate().is_err());
    let mut malformed: serde_json::Value =
        serde_json::from_slice(&project.write().unwrap()).unwrap();
    malformed["revisions"][0]["recipe"]["brushes"][0] =
        serde_json::json!([0., 1., 100., 200., -12.]);
    assert!(Project::read(&serde_json::to_vec(&malformed).unwrap()).is_err());
    let mut excessive = project.clone();
    excessive
        .revisions
        .resize(MAX_REVISIONS + 1, project.revisions[0].clone());
    assert!(excessive.validate().is_err());
    assert!(Project::read(&vec![b' '; MAX_PROJECT_BYTES + 1]).is_err());
    assert!(Command::read(br#"{"op":"undo","unexpected":42}"#).is_err());
    assert!(Command::read(br#"{"op":"redo","unexpected":42}"#).is_err());
    assert!(Command::read(br#"{"op":"undo"}"#).is_ok());
    assert!(Command::read(br#"{"op":"redo"}"#).is_ok());
    assert!(Command::read(br#"{"op":"checkout","revision":1,"revision":2}"#).is_err());
    assert!(Command::read(br#"{"op":"checkout","revision":1,"source":"./private.wav"}"#).is_err());
}

#[test]
fn typed_edits_keep_parent_recipes_and_reject_bad_indices() {
    let (_wav, project) = open();
    let brush = project.recipe(None).unwrap().brushes[0].clone();
    let added = project
        .apply(
            Command::AddBrush {
                brush: brush.clone(),
            },
            None,
        )
        .unwrap();
    let mut replacement = brush;
    replacement.gain_db += 1.;
    let edited = added
        .apply(
            Command::EditBrush {
                index: 1,
                brush: replacement.clone(),
            },
            None,
        )
        .unwrap();
    let removed = edited
        .apply(Command::DeleteBrush { index: 0 }, None)
        .unwrap();
    assert_eq!(removed.recipe(None).unwrap().brushes, [replacement]);
    assert_eq!(removed.recipe(Some(2)).unwrap().brushes.len(), 2);
    assert_eq!(
        removed.recipe(Some(1)).unwrap().brushes,
        project.recipe(None).unwrap().brushes
    );
    assert!(removed
        .apply(Command::DeleteBrush { index: 1 }, None)
        .is_err());
    assert_eq!(removed.head, 4);
}

#[test]
fn revision_limit_rejects_commands_without_changing_state() {
    let (wav, mut project) = open();
    let recipe = project.recipe(None).unwrap().clone();
    for _ in 1..MAX_REVISIONS {
        let parent = Some(project.revisions.len() as u32);
        project.append(
            parent,
            RevisionKind::Fork,
            recipe.clone(),
            None,
            "Fork".into(),
        );
    }
    let at_limit = project.write().unwrap();
    assert!(project
        .apply(Command::Fork { revision: 1 }, None)
        .unwrap_err()
        .contains("budget"));
    assert!(project
        .apply(
            Command::Generate {
                parent: None,
                seed: "1".into()
            },
            Some(&wav)
        )
        .unwrap_err()
        .contains("budget"));
    assert_eq!(project.write().unwrap(), at_limit);
    assert!(project
        .apply(
            Command::Checkout {
                revision: MAX_REVISIONS as u32
            },
            None
        )
        .is_ok());
}

#[test]
fn conformance_fixture_pins_digest_independent_of_json_spelling() {
    let bytes = include_bytes!("../../examples/project-v1.json");
    let project = Project::read(bytes).unwrap();
    let clip = wav::Clip {
        rate: 8000,
        planes: vec![vec![0., 0.5, -0.5, 32767. / 32768.]],
    };
    let source = wav::encode(&clip).unwrap().bytes;
    let initial = project.render(&source, None).unwrap();
    let reformatted = std::str::from_utf8(bytes)
        .unwrap()
        .replace("\"t0\": 0.0", "\"t0\": -0.0")
        .replace("\"high_hz\": 4000.0", "\"high_hz\": 4000");
    let reopened = Project::read(reformatted.as_bytes()).unwrap();
    let output = reopened.render(&source, None).unwrap();
    assert_eq!(output.receipt.revision, 3);
    assert_eq!(
        output.receipt.revision_sha256,
        initial.receipt.revision_sha256
    );
    assert_eq!(output.wav, initial.wav);
}
