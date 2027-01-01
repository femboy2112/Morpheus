mod project_cli;
mod project_store;

use morpheus::{
    analyze, clock, digest, fixture, render, synthesis, variation, wav, Recipe, MAX_RECIPE_BYTES,
};
use serde_json::json;
use std::{
    env,
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    process::ExitCode,
};

const USAGE: &str = "Morpheus • spectral editor
  morpheus fixture OUTPUT.wav
  morpheus analyze SOURCE.wav OUTPUT.pgm
  morpheus render SOURCE.wav RECIPE.json OUTPUT.wav
  morpheus suggest SOURCE.wav RECIPE.json SEED
  morpheus vary SOURCE.wav RECIPE.json SEED NEW_DIRECTORY
  morpheus project --help
  morpheus schedule CLOCK.json
  morpheus synth PATCH.json NEW_WAV [STEREO_SOURCE.wav]
Use 16-bit PCM WAV, mono or stereo, 8–96 kHz, at most 30 seconds.
Output paths must be new. Render statistics are written to stdout.";

fn read(path: &str, limit: usize) -> Result<Vec<u8>, String> {
    if !fs::metadata(path)
        .map_err(|e| format!("{path}: {e}"))?
        .is_file()
    {
        return Err(format!("{path}: expected a regular file"));
    }
    let file = File::open(path).map_err(|e| format!("{path}: {e}"))?;
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err(format!("{path}: expected a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{path}: {e}"))?;
    if bytes.len() > limit {
        return Err(format!("{path} exceeds {limit} bytes"));
    }
    Ok(bytes)
}

fn write(path: impl AsRef<Path>, bytes: &[u8]) -> Result<(), String> {
    let path = path.as_ref();
    let mut file = File::options()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    file.write_all(bytes)
        .and_then(|_| file.flush())
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn vary(input: &str, recipe: &str, seed: &str, dest: Option<&str>) -> Result<(), String> {
    let seed = seed
        .parse::<u64>()
        .map_err(|_| "Expected an unsigned 64-bit integer seed")?;
    let bytes = read(input, wav::MAX_BYTES)?;
    let original = read(recipe, MAX_RECIPE_BYTES)?;
    let clip = wav::decode(&bytes)?;
    let parent = Recipe::read(&original, &clip)?;
    let children = variation::children(&clip, &parent, seed)?;
    let Some(dest) = dest else {
        println!(
            "{}",
            serde_json::to_string(&children).map_err(|e| e.to_string())?
        );
        return Ok(());
    };
    drop(clip);
    let dir = Path::new(dest);
    fs::create_dir(dir).map_err(|e| format!("{dest}: {e}"))?;
    write(dir.join("parent.json"), &original)?;
    let mut renderer = variation::FamilyRenderer::new(&bytes)?;
    let mut entries = Vec::new();
    for (index, child) in children.iter().enumerate() {
        let name = format!("take-{:02}", index + 1);
        let (child_bytes, output) = renderer.render(child)?;
        write(dir.join(format!("{name}.json")), &child_bytes)?;
        write(dir.join(format!("{name}.wav")), &output.wav)?;
        entries.push(json!({"name":name,"render":output.report}));
    }
    let manifest = json!({"version":1, "algorithm":"bright-cuts-v1","seed":seed.to_string(),
        "source_sha256":digest(&bytes), "parent_sha256":digest(&original), "children":entries});
    // The manifest is the completion marker. Preserve partial files on I/O error.
    write(dir.join("manifest.json"), manifest.to_string().as_bytes())?;
    println!("{manifest}");
    Ok(())
}

fn synthesize(patch: &str, dest: &str, source: Option<&str>) -> Result<(), String> {
    let patch_bytes = read(patch, synthesis::MAX_PATCH_BYTES)?;
    let patch = synthesis::Patch::read(&patch_bytes)?;
    let source = source.map(|path| read(path, wav::MAX_BYTES)).transpose()?;
    let clip = if let Some(bytes) = &source {
        patch.render_over(&wav::decode(bytes)?)?
    } else {
        patch.render()?
    };
    let encoding = wav::encode(&clip)?;
    write(dest, &encoding.bytes)?;
    println!(
        "{}",
        json!({
            "operator": synthesis::OPERATOR,
            "patch_sha256": digest(&patch_bytes),
            "source_sha256": source.as_deref().map(digest),
            "output_sha256": digest(&encoding.bytes),
            "sample_rate": clip.rate,
            "channels": clip.planes.len(),
            "frames": clip.planes[0].len(),
            "peak": encoding.peak,
            "clipped_samples": encoding.clipped_samples,
        })
    );
    Ok(())
}

fn run() -> Result<(), String> {
    let args = env::args_os()
        .skip(1)
        .map(|s| s.into_string().map_err(|_| "Use UTF-8 paths"))
        .collect::<Result<Vec<_>, _>>()?;
    match args.as_slice() {
        [cmd] if cmd == "--help" || cmd == "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        [cmd] if cmd == "--version" => {
            println!("morpheus {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        [cmd, dest] if cmd == "fixture" => write(dest, &fixture()?),
        [cmd, input, dest] if cmd == "analyze" => {
            write(dest, &analyze(&read(input, wav::MAX_BYTES)?)?)
        }
        [cmd, input, recipe, dest] if cmd == "render" => {
            let output = render(
                &read(input, wav::MAX_BYTES)?,
                &read(recipe, MAX_RECIPE_BYTES)?,
            )?;
            write(dest, &output.wav)?;
            println!(
                "{}",
                serde_json::to_string(&output.report).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        [cmd, input, recipe, seed] if cmd == "suggest" => vary(input, recipe, seed, None),
        [cmd, input, recipe, seed, dest] if cmd == "vary" => vary(input, recipe, seed, Some(dest)),
        [cmd, rest @ ..] if cmd == "project" => project_cli::run(rest),
        [cmd, path] if cmd == "schedule" => {
            let report = clock::schedule(&read(path, clock::MAX_CLOCK_BYTES)?)?;
            println!(
                "{}",
                serde_json::to_string(&report).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        [cmd, patch, dest, rest @ ..] if cmd == "synth" && rest.len() <= 1 => {
            synthesize(patch, dest, rest.first().map(String::as_str))
        }
        _ => Err(USAGE.into()),
    }
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("morpheus: {e}");
            ExitCode::FAILURE
        }
    }
}
