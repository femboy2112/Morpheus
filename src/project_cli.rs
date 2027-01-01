use crate::{project_store, read, write};
use morpheus::{
    analyze, digest,
    project::{Command, Project, MAX_COMMAND_BYTES, MAX_PROJECT_BYTES},
    wav, MAX_RECIPE_BYTES,
};
use serde::Serialize;
use serde_json::json;
use std::{fs, path::Path};

pub const USAGE: &str = "Project commands
  morpheus project init SOURCE PROJECT LABEL [RECIPE]
  morpheus project inspect PROJECT
  morpheus project verify PROJECT [SOURCE]
  morpheus project apply PROJECT COMMAND_JSON NEW_PROJECT [SOURCE]
  morpheus project checkout PROJECT REVISION NEW_PROJECT
  morpheus project relink PROJECT SOURCE LABEL NEW_PROJECT
  morpheus project recipe PROJECT NEW_RECIPE [REVISION]
  morpheus project render PROJECT SOURCE NEW_WAV [REVISION]
  morpheus project preview PROJECT SOURCE NEW_WAV NEW_PGM
  morpheus project save PROJECT DESTINATION [EXPECTED_FILE_SHA256]
  morpheus project recover DESTINATION NEW_PROJECT
  morpheus project pack PROJECT SOURCE NEW_DIRECTORY";

fn read_project(path: &str) -> Result<Project, String> {
    Project::read(&read(path, MAX_PROJECT_BYTES)?)
}

fn print(value: impl Serialize) -> Result<(), String> {
    println!(
        "{}",
        serde_json::to_string(&value).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn status(project: &Project, bytes: &[u8]) -> serde_json::Value {
    json!({
        "head": project.head(),
        "generation": project.generation(),
        "project_sha256": digest(bytes),
        "source_sha256": &project.source().sha256,
    })
}

fn output(project: Project, dest: &str) -> Result<(), String> {
    let bytes = project.write()?;
    project_store::write_new(Path::new(dest), &bytes)?;
    print(status(&project, &bytes))
}

fn revision(text: &str) -> Result<u32, String> {
    text.parse()
        .map_err(|_| "Expected an integer revision ID".into())
}

fn init(source: &str, dest: &str, label: &str, recipe: Option<&str>) -> Result<(), String> {
    let recipe = recipe
        .map(|path| read(path, MAX_RECIPE_BYTES))
        .transpose()?;
    let project = Project::new(
        &read(source, wav::MAX_BYTES)?,
        label.into(),
        recipe.as_deref(),
    )?;
    output(project, dest)
}

fn apply(path: &str, command: Command, dest: &str, source: Option<&str>) -> Result<(), String> {
    let project = read_project(path)?;
    let source = source.map(|path| read(path, wav::MAX_BYTES)).transpose()?;
    output(project.apply(command, source.as_deref())?, dest)
}

fn verify(path: &str, source: Option<&str>) -> Result<(), String> {
    let bytes = read(path, MAX_PROJECT_BYTES)?;
    let project = Project::read(&bytes)?;
    if let Some(source) = source {
        project.verify_source(&read(source, wav::MAX_BYTES)?)?;
    }
    let mut result = status(&project, &bytes);
    result["source_status"] = json!(if source.is_some() {
        "verified"
    } else {
        "unchecked"
    });
    print(result)
}

fn render(
    project: &str,
    source: &str,
    dest: &str,
    id: Option<&str>,
    pgm: Option<&str>,
) -> Result<(), String> {
    let id = id.map(revision).transpose()?;
    let result = read_project(project)?.render(&read(source, wav::MAX_BYTES)?, id)?;
    let pixels = pgm.map(|_| analyze(&result.wav)).transpose()?;
    write(dest, &result.wav)?;
    if let Some((path, bytes)) = pgm.zip(pixels) {
        write(path, &bytes)?;
    }
    print(result.receipt)
}

fn recipe(project: &str, dest: &str, id: Option<&str>) -> Result<(), String> {
    let project = read_project(project)?;
    let id = id.map(revision).transpose()?;
    let recipe = project.recipe(id)?;
    let bytes = serde_json::to_vec_pretty(recipe).map_err(|e| e.to_string())?;
    project_store::write_new(Path::new(dest), &bytes)?;
    print(json!({"revision": id.unwrap_or(project.head()), "recipe_sha256": digest(&bytes)}))
}

fn save(project: &str, dest: &str, expected: Option<&str>) -> Result<(), String> {
    let bytes = read(project, MAX_PROJECT_BYTES)?;
    let project = Project::read(&bytes)?;
    project_store::save(Path::new(dest), &bytes, expected)?;
    print(status(&project, &bytes))
}

fn recover(path: &str, dest: &str) -> Result<(), String> {
    let bytes = project_store::recover(Path::new(path))?;
    let project = Project::read(&bytes)?;
    project_store::write_new(Path::new(dest), &bytes)?;
    print(status(&project, &bytes))
}

fn pack(path: &str, source: &str, dest: &str) -> Result<(), String> {
    let project_bytes = read(path, MAX_PROJECT_BYTES)?;
    let project = Project::read(&project_bytes)?;
    let source_bytes = read(source, wav::MAX_BYTES)?;
    project.verify_source(&source_bytes)?;
    let directory = Path::new(dest);
    fs::create_dir(directory).map_err(|e| format!("{dest}: {e}"))?;
    project_store::write_new(&directory.join("source.wav"), &source_bytes)?;
    project_store::write_new(&directory.join("project.json"), &project_bytes)?;
    print(status(&project, &project_bytes))
}

pub fn run(args: &[String]) -> Result<(), String> {
    match args {
        [cmd] if cmd == "--help" || cmd == "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        [cmd, source, dest, label] if cmd == "init" => init(source, dest, label, None),
        [cmd, source, dest, label, path] if cmd == "init" => init(source, dest, label, Some(path)),
        [cmd, path] if cmd == "inspect" => print(read_project(path)?),
        [cmd, path] if cmd == "verify" => verify(path, None),
        [cmd, path, source] if cmd == "verify" => verify(path, Some(source)),
        [cmd, path, request, dest, rest @ ..] if cmd == "apply" && rest.len() <= 1 => {
            let command = Command::read(&read(request, MAX_COMMAND_BYTES)?)?;
            apply(path, command, dest, rest.first().map(String::as_str))
        }
        [cmd, path, id, dest] if cmd == "checkout" => apply(
            path,
            Command::Checkout {
                revision: revision(id)?,
            },
            dest,
            None,
        ),
        [cmd, path, source, label, dest] if cmd == "relink" => apply(
            path,
            Command::Relink {
                display_name: label.into(),
            },
            dest,
            Some(source),
        ),
        [cmd, path, dest, rest @ ..] if cmd == "recipe" && rest.len() <= 1 => {
            recipe(path, dest, rest.first().map(String::as_str))
        }
        [cmd, path, source, dest, rest @ ..] if cmd == "render" && rest.len() <= 1 => {
            render(path, source, dest, rest.first().map(String::as_str), None)
        }
        [cmd, path, source, dest, pgm] if cmd == "preview" => {
            render(path, source, dest, None, Some(pgm))
        }
        [cmd, path, dest, rest @ ..] if cmd == "save" && rest.len() <= 1 => {
            save(path, dest, rest.first().map(String::as_str))
        }
        [cmd, path, dest] if cmd == "recover" => recover(path, dest),
        [cmd, path, source, dest] if cmd == "pack" => pack(path, source, dest),
        _ => Err(USAGE.into()),
    }
}
