//! Deterministic, bounded mutation checks for the two archival inputs.
use morpheus::{project::Project, wav};

const PROJECT: &str = include_str!("../examples/project-v1.json");

fn source() -> Vec<u8> {
    wav::encode(&wav::Clip {
        rate: 8_000,
        planes: vec![vec![0.0, 0.5, -0.5, 32767.0 / 32768.0]],
    })
    .unwrap()
    .bytes
}

#[test]
fn project_prefixes_and_single_byte_mutations() {
    let source = source();
    let bytes = PROJECT.trim_end().as_bytes();
    let control = Project::read(bytes).unwrap();
    control.verify_source(&source).unwrap();
    assert_eq!(control.head(), 3);

    for end in 0..bytes.len() {
        assert!(
            Project::read(&bytes[..end]).is_err(),
            "accepted project truncation at {end}"
        );
    }
    let mut mutated = bytes.to_vec();
    let mut rejected = 0;
    for (index, &byte) in bytes.iter().enumerate() {
        mutated[index] = byte ^ (1 << (index % 8));
        match Project::read(&mutated) {
            Ok(project) => {
                // Harmless changes to whitespace or mutable labels may pass.
                assert!(Project::read(&project.write().unwrap()).is_ok());
                project.verify_source(&source).unwrap();
            }
            Err(_) => rejected += 1,
        }
        mutated[index] = byte;
    }
    assert!(
        rejected > bytes.len() * 3 / 4,
        "{rejected} mutations rejected"
    );
}

#[test]
fn project_rejects_duplicate_keys_ids_and_excessive_counts() {
    let duplicated_key = PROJECT.replacen(r#""version": 1"#, r#""version": 1, "version": 1"#, 1);
    assert_ne!(duplicated_key, PROJECT);
    assert!(Project::read(duplicated_key.as_bytes()).is_err());

    let original: serde_json::Value = serde_json::from_str(PROJECT).unwrap();
    let mut duplicate_id = original.clone();
    duplicate_id["revisions"][1]["id"] = serde_json::json!(1);
    let mut oversized = original.clone();
    let revisions = oversized["revisions"].as_array_mut().unwrap();
    revisions.resize(1025, original["revisions"][0].clone());
    let mut missing_parent = original;
    missing_parent["revisions"][2]["parent"] = serde_json::json!(999);
    for input in [duplicate_id, oversized, missing_parent] {
        let bytes = serde_json::to_vec(&input).unwrap();
        assert!(Project::read(&bytes).is_err());
    }
}

#[test]
fn wav_truncations_and_single_byte_mutations_preserve_binding() {
    let wav = source();
    let project = Project::read(PROJECT.as_bytes()).unwrap();
    let control = project.verify_source(&wav).unwrap();
    assert_eq!(control.rate, 8000);
    assert_eq!(control.planes[0], [0.0, 0.5, -0.5, 32767.0 / 32768.0]);

    for end in 0..wav.len() {
        assert!(
            wav::decode(&wav[..end]).is_err(),
            "accepted WAV truncation at {end}"
        );
        // Exercise chunk bounds independently of the top-level RIFF length.
        if end >= 12 {
            let mut shortened = wav[..end].to_vec();
            shortened[4..8].copy_from_slice(&((end - 8) as u32).to_le_bytes());
            assert!(
                wav::decode(&shortened).is_err(),
                "accepted incomplete chunks at {end}"
            );
        }
    }

    let mut accepted = 0;
    for index in 0..wav.len() {
        let mut mutated = wav.clone();
        mutated[index] ^= 1 << (index % 8);
        assert!(
            project.verify_source(&mutated).is_err(),
            "source accepted change at {index}"
        );
        if let Ok(clip) = wav::decode(&mutated) {
            accepted += 1;
            assert!(wav::decode(&wav::encode(&clip).unwrap().bytes).is_ok());
        }
    }
    assert!(
        accepted >= 8 && accepted < wav.len(),
        "{accepted} valid WAV mutations"
    );
}

#[test]
fn wav_rejects_duplicate_chunks_and_impossible_lengths() {
    let original = source();
    for chunk in [12..36, 36..52] {
        let mut duplicate = original.clone();
        duplicate.extend_from_slice(&original[chunk]);
        let len = (duplicate.len() - 8) as u32;
        duplicate[4..8].copy_from_slice(&len.to_le_bytes());
        assert!(wav::decode(&duplicate).unwrap_err().contains("Duplicate"));
    }
    for at in [4, 16, 40] {
        let mut huge = original.clone();
        huge[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(
            wav::decode(&huge).is_err(),
            "accepted impossible chunk length at {at}"
        );
    }
}
