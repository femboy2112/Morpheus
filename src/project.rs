//! The source-bound project reducer. Audio, filesystem paths, and view state
//! are supplied by callers and never stored in the genealogy.
use crate::{digest, dsp::SpectralBrush, json, render_recipe, variation, wav, Recipe, Report};
use serde::{Deserialize, Serialize};

pub const VERSION: u32 = 1;
pub const MAX_PROJECT_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_COMMAND_BYTES: usize = 128 * 1024;
pub const MAX_REVISIONS: usize = 1024;
pub const MAX_LABEL_BYTES: usize = 256;
pub const RENDER_OPERATOR: &str = "spectral-mask-v1";
pub const VARIATION_OPERATOR: &str = "bright-cuts-v1";
const TAKES: usize = 6;
const MAX_GENERATION: u64 = (1 << 53) - 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceRef {
    pub sha256: String,
    pub sample_rate: u32,
    pub channels: usize,
    pub frames: usize,
    pub display_name: String,
}

impl SourceRef {
    fn validate(&self) -> Result<(), String> {
        let sha256 = self.sha256.as_bytes();
        if sha256.len() != 64
            || !sha256
                .iter()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
        {
            return Err("Expected a lowercase SHA-256 source digest".into());
        }
        if !(8_000..=96_000).contains(&self.sample_rate)
            || !(1..=2).contains(&self.channels)
            || !(1..=30 * self.sample_rate as usize).contains(&self.frames)
        {
            return Err("Invalid project source geometry".into());
        }
        validate_label(&self.display_name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RevisionKind {
    Import,
    Edit,
    Variation,
    Fork,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revision {
    pub id: u32,
    pub parent: Option<u32>,
    pub kind: RevisionKind,
    #[serde(deserialize_with = "json::named")]
    pub recipe: Recipe,
    pub sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub parent: u32,
    pub operator: String,
    pub seed: String,
    pub children: [u32; TAKES],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Unreviewed,
    Accepted,
    Rejected,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Annotation {
    pub revision: u32,
    pub label: String,
    pub decision: Decision,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    version: u32,
    render_operator: String,
    #[serde(deserialize_with = "json::named")]
    source: SourceRef,
    head: u32,
    generation: u64,
    #[serde(deserialize_with = "json::named_vec")]
    revisions: Vec<Revision>,
    #[serde(deserialize_with = "json::named_vec")]
    groups: Vec<Group>,
    undo: Vec<u32>,
    redo: Vec<u32>,
    #[serde(deserialize_with = "json::named_vec")]
    annotations: Vec<Annotation>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Edit {
        #[serde(deserialize_with = "json::named")]
        recipe: Recipe,
    },
    AddBrush {
        #[serde(deserialize_with = "json::named")]
        brush: SpectralBrush,
    },
    EditBrush {
        index: usize,
        #[serde(deserialize_with = "json::named")]
        brush: SpectralBrush,
    },
    DeleteBrush {
        index: usize,
    },
    Generate {
        parent: Option<u32>,
        seed: String,
    },
    Checkout {
        revision: u32,
    },
    Choose {
        revision: u32,
    },
    Undo {},
    Redo {},
    Rename {
        revision: u32,
        label: String,
    },
    Decision {
        revision: u32,
        decision: Decision,
    },
    Fork {
        revision: u32,
    },
    Relink {
        display_name: String,
    },
}

impl Command {
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_COMMAND_BYTES {
            return Err("Project command exceeds 128 KiB".into());
        }
        json::read_named(bytes).map_err(|e| format!("Invalid project command: {e}"))
    }
}

#[derive(Serialize)]
pub struct RenderReceipt {
    #[serde(flatten)]
    pub report: Report,
    pub project_version: u32,
    pub revision: u32,
    pub revision_sha256: String,
    pub render_operator: &'static str,
    pub variation_operator: Option<&'static str>,
    pub variation_seed: Option<String>,
}

pub struct ProjectRender {
    pub wav: Vec<u8>,
    pub receipt: RenderReceipt,
}

// The versioned encoding binds the exact authored floating-point values to
// the source, revision, parent and generator, independently of JSON spelling.
fn revision_digest(
    source: &SourceRef,
    revision: &Revision,
    parent_sha: Option<&str>,
    group: Option<(&Group, usize)>,
) -> String {
    let mut bytes = b"morpheus-revision-v1\0".to_vec();
    bytes.extend(source.sha256.as_bytes());
    bytes.extend(source.sample_rate.to_le_bytes());
    bytes.extend((source.channels as u32).to_le_bytes());
    bytes.extend((source.frames as u32).to_le_bytes());
    bytes.extend(revision.id.to_le_bytes());
    bytes.extend(revision.parent.unwrap_or(0).to_le_bytes());
    if let Some(parent_sha) = parent_sha {
        bytes.extend(parent_sha.as_bytes());
    }
    bytes.push(match revision.kind {
        RevisionKind::Import => 0,
        RevisionKind::Edit => 1,
        RevisionKind::Variation => 2,
        RevisionKind::Fork => 3,
    });
    if let Some((group, take)) = group {
        bytes.extend(group.operator.as_bytes());
        bytes.push(0);
        bytes.extend(group.seed.as_bytes());
        bytes.push(0);
        bytes.push(take as u8);
    }
    bytes.extend(revision.recipe.version.to_le_bytes());
    bytes.extend((revision.recipe.brushes.len() as u32).to_le_bytes());
    for brush in &revision.recipe.brushes {
        for value in [
            brush.t0,
            brush.t1,
            brush.low_hz,
            brush.high_hz,
            brush.gain_db,
        ] {
            bytes.extend((if value == 0. { 0. } else { value }).to_le_bytes());
        }
    }
    digest(&bytes)
}

fn validate_label(label: &str) -> Result<(), String> {
    if label.len() > MAX_LABEL_BYTES
        || label.trim().is_empty()
        || label.chars().any(char::is_control)
    {
        return Err(
            "Use a nonblank name of up to 256 UTF-8 bytes without control characters".into(),
        );
    }
    Ok(())
}

fn parse_seed(seed: &str) -> Result<u64, String> {
    let value = seed
        .parse::<u64>()
        .map_err(|_| "Expected a decimal u64 seed")?;
    if value.to_string() != seed {
        return Err("Use canonical decimal notation for the seed".into());
    }
    Ok(value)
}

impl Project {
    pub fn source(&self) -> &SourceRef {
        &self.source
    }

    pub fn head(&self) -> u32 {
        self.head
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn revisions(&self) -> &[Revision] {
        &self.revisions
    }

    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    pub fn annotations(&self) -> &[Annotation] {
        &self.annotations
    }

    pub fn undo_history(&self) -> &[u32] {
        &self.undo
    }

    pub fn redo_history(&self) -> &[u32] {
        &self.redo
    }

    pub fn new(
        source_bytes: &[u8],
        display_name: String,
        recipe_bytes: Option<&[u8]>,
    ) -> Result<Self, String> {
        validate_label(&display_name)?;
        let clip = wav::decode(source_bytes)?;
        let recipe = match recipe_bytes {
            Some(bytes) => Recipe::read(bytes, &clip)?,
            None => Recipe {
                version: 1,
                brushes: Vec::new(),
            },
        };
        let mut project = Self {
            version: VERSION,
            render_operator: RENDER_OPERATOR.into(),
            source: SourceRef {
                sha256: digest(source_bytes),
                sample_rate: clip.rate,
                channels: clip.planes.len(),
                frames: clip.planes[0].len(),
                display_name,
            },
            head: 1,
            generation: 0,
            revisions: Vec::new(),
            groups: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            annotations: Vec::new(),
        };
        project.append(None, RevisionKind::Import, recipe, None, "Import".into());
        Ok(project)
    }

    /// Validate the complete graph without opening or needing the source.
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_PROJECT_BYTES {
            return Err("Project exceeds 8 MiB".into());
        }
        let project: Self = json::read_named(bytes).map_err(|e| format!("Invalid project: {e}"))?;
        project.validate()?;
        Ok(project)
    }

    /// Compact JSON and no source or render bytes.
    pub fn write(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        self.serialize_bounded()
    }

    fn serialize_bounded(&self) -> Result<Vec<u8>, String> {
        let bytes = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_PROJECT_BYTES {
            return Err("Project exceeds 8 MiB".into());
        }
        Ok(bytes)
    }

    pub fn revision(&self, id: u32) -> Result<&Revision, String> {
        let index = id.checked_sub(1).ok_or("Revision IDs start at 1")? as usize;
        self.revisions
            .get(index)
            .filter(|revision| revision.id == id)
            .ok_or_else(|| format!("Unknown revision {id}"))
    }

    pub fn recipe(&self, revision: Option<u32>) -> Result<&Recipe, String> {
        Ok(&self.revision(revision.unwrap_or(self.head))?.recipe)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != VERSION || self.render_operator != RENDER_OPERATOR {
            return Err("Unsupported project version or render operator".into());
        }
        self.source.validate()?;
        if self.revisions.is_empty()
            || self.revisions.len() > MAX_REVISIONS
            || self.groups.len() > MAX_REVISIONS / TAKES
            || self.annotations.len() != self.revisions.len()
            || self.undo.len() + self.redo.len() > MAX_REVISIONS
            || self.generation > MAX_GENERATION
        {
            return Err("Invalid project counts or exhausted history budget".into());
        }
        self.revision(self.head)?;
        for &id in self.undo.iter().chain(&self.redo) {
            self.revision(id)?;
        }
        for (index, (revision, annotation)) in
            self.revisions.iter().zip(&self.annotations).enumerate()
        {
            if revision.id as usize != index + 1 || annotation.revision != revision.id {
                return Err("Revisions and annotations need unique sequential IDs".into());
            }
            match (revision.kind, revision.parent) {
                (RevisionKind::Import, None) if revision.id == 1 => (),
                (RevisionKind::Import, _) | (_, None) => {
                    return Err(
                        "A project needs one import root and parents for every child".into(),
                    )
                }
                (_, Some(parent)) if parent > 0 && parent < revision.id => (),
                _ => {
                    return Err(format!(
                        "Revision {} has an invalid parent edge",
                        revision.id
                    ))
                }
            }
            validate_label(&annotation.label)?;
            revision
                .recipe
                .validate_geometry(self.source.sample_rate, self.source.frames)
                .map_err(|e| format!("Revision {}: {e}", revision.id))?;
            if revision.kind == RevisionKind::Fork
                && revision.recipe != *self.recipe(revision.parent)?
            {
                return Err(format!(
                    "Fork {} must carry its parent's recipe",
                    revision.id
                ));
            }
        }

        let mut memberships = vec![None; self.revisions.len()];
        let mut last = 0;
        for group in &self.groups {
            if group.operator != VARIATION_OPERATOR {
                return Err("Unknown variation operator".into());
            }
            parse_seed(&group.seed)?;
            let parent = self.revision(group.parent)?;
            let start = group.children[0];
            if start <= last || start <= group.parent {
                return Err("Variation groups must be ordered and follow their parent".into());
            }
            for (take, &id) in group.children.iter().enumerate() {
                let child = self.revision(id)?;
                if start.checked_add(take as u32) != Some(id)
                    || child.kind != RevisionKind::Variation
                    || child.parent != Some(group.parent)
                    || !is_bright_cut(&child.recipe, &parent.recipe)
                {
                    return Err(format!("Invalid variation child {id}"));
                }
                memberships[(id - 1) as usize] = Some((group, take));
            }
            last = group.children[TAKES - 1];
        }

        for (revision, membership) in self.revisions.iter().zip(memberships) {
            if (revision.kind == RevisionKind::Variation) != membership.is_some() {
                return Err(format!(
                    "Revision {} has missing variation provenance",
                    revision.id
                ));
            }
            let parent = revision
                .parent
                .map(|id| self.revisions[(id - 1) as usize].sha256.as_str());
            if revision.sha256 != revision_digest(&self.source, revision, parent, membership) {
                return Err(format!(
                    "Revision {} integrity digest does not match",
                    revision.id
                ));
            }
        }
        Ok(())
    }

    pub fn verify_source(&self, bytes: &[u8]) -> Result<wav::Clip, String> {
        if bytes.is_empty() {
            return Err("Original source is unavailable".into());
        }
        if bytes.len() > wav::MAX_BYTES {
            return Err("Original source exceeds 12 MiB".into());
        }
        if digest(bytes) != self.source.sha256 {
            return Err(
                "Source digest mismatch. Relink the exact original WAV or start a new project"
                    .into(),
            );
        }
        let clip = wav::decode(bytes)?;
        if clip.rate != self.source.sample_rate
            || clip.planes.len() != self.source.channels
            || clip.planes[0].len() != self.source.frames
        {
            return Err("Project geometry differs from the original WAV".into());
        }
        Ok(clip)
    }

    pub fn render(&self, bytes: &[u8], revision: Option<u32>) -> Result<ProjectRender, String> {
        self.validate()?;
        let revision = self.revision(revision.unwrap_or(self.head))?;
        let clip = self.verify_source(bytes)?;
        let recipe = serde_json::to_vec(&revision.recipe).map_err(|e| e.to_string())?;
        let output = render_recipe(
            &clip,
            &revision.recipe,
            self.source.sha256.clone(),
            digest(&recipe),
        )?;
        let mut ancestor = revision;
        let variation = loop {
            if let Some(group) = self.group_for(ancestor.id) {
                break Some(group);
            }
            match ancestor.parent {
                Some(id) => ancestor = self.revision(id)?,
                None => break None,
            }
        };
        Ok(ProjectRender {
            wav: output.wav,
            receipt: RenderReceipt {
                report: output.report,
                project_version: VERSION,
                revision: revision.id,
                revision_sha256: revision.sha256.clone(),
                render_operator: RENDER_OPERATOR,
                variation_operator: variation.map(|_| VARIATION_OPERATOR),
                variation_seed: variation.map(|group| group.seed.clone()),
            },
        })
    }

    /// Apply a command to a new value. All errors leave the input untouched.
    pub fn apply(&self, command: Command, source: Option<&[u8]>) -> Result<Self, String> {
        self.validate()?;
        if self.generation == MAX_GENERATION {
            return Err("Project generation counter is exhausted".into());
        }
        let mut next = self.clone();
        match command {
            Command::Edit { recipe } => next.edit(recipe)?,
            Command::AddBrush { brush } => {
                let mut recipe = self.recipe(None)?.clone();
                recipe.brushes.push(brush);
                next.edit(recipe)?;
            }
            Command::EditBrush { index, brush } => {
                let mut recipe = self.recipe(None)?.clone();
                *recipe.brushes.get_mut(index).ok_or("Unknown brush index")? = brush;
                next.edit(recipe)?;
            }
            Command::DeleteBrush { index } => {
                let mut recipe = self.recipe(None)?.clone();
                recipe.brushes.get(index).ok_or("Unknown brush index")?;
                recipe.brushes.remove(index);
                next.edit(recipe)?;
            }
            Command::Generate { parent, seed } => {
                next.generate(parent.unwrap_or(self.head), seed, source)?;
            }
            Command::Checkout { revision } => next.checkout(revision)?,
            Command::Choose { revision } => {
                next.checkout(revision)?;
                next.annotations[(revision - 1) as usize].decision = Decision::Accepted;
            }
            Command::Undo {} => {
                next.head = next.undo.pop().ok_or("Nothing to undo")?;
                next.redo.push(self.head);
            }
            Command::Redo {} => {
                next.head = next.redo.pop().ok_or("Nothing to redo")?;
                next.undo.push(self.head);
            }
            Command::Rename { revision, label } => {
                self.revision(revision)?;
                validate_label(&label)?;
                next.annotations[(revision - 1) as usize].label = label;
            }
            Command::Decision { revision, decision } => {
                self.revision(revision)?;
                next.annotations[(revision - 1) as usize].decision = decision;
            }
            Command::Fork { revision } => {
                next.room_for(1)?;
                let recipe = self.recipe(Some(revision))?.clone();
                let id = next.append(
                    Some(revision),
                    RevisionKind::Fork,
                    recipe,
                    None,
                    "Fork".into(),
                );
                next.move_head(id);
            }
            Command::Relink { display_name } => {
                self.verify_source(source.ok_or("Original source is unavailable")?)?;
                validate_label(&display_name)?;
                next.source.display_name = display_name;
            }
        }
        next.generation += 1;
        next.serialize_bounded()?;
        Ok(next)
    }

    fn room_for(&self, count: usize) -> Result<(), String> {
        if self.revisions.len() + count > MAX_REVISIONS {
            return Err("Project revision budget is exhausted".into());
        }
        Ok(())
    }

    fn edit(&mut self, recipe: Recipe) -> Result<(), String> {
        recipe.validate_geometry(self.source.sample_rate, self.source.frames)?;
        if self.recipe(None)? != &recipe {
            self.room_for(1)?;
            let id = self.append(
                Some(self.head),
                RevisionKind::Edit,
                recipe,
                None,
                "Edit".into(),
            );
            self.move_head(id);
        }
        Ok(())
    }

    fn generate(&mut self, parent: u32, seed: String, source: Option<&[u8]>) -> Result<(), String> {
        self.room_for(TAKES)?;
        let value = parse_seed(&seed)?;
        let recipe = self.recipe(Some(parent))?;
        let clip = self.verify_source(source.ok_or("Original source is unavailable")?)?;
        let candidates = variation::children(&clip, recipe, value)?;
        if candidates.len() != TAKES {
            return Err("Unexpected number of variation candidates".into());
        }
        let start = self.revisions.len() as u32 + 1;
        let group = Group {
            parent,
            operator: VARIATION_OPERATOR.into(),
            seed,
            children: std::array::from_fn(|i| start + i as u32),
        };
        for (take, recipe) in candidates.into_iter().enumerate() {
            self.append(
                Some(parent),
                RevisionKind::Variation,
                recipe,
                Some((&group, take)),
                format!("Take {:02}", take + 1),
            );
        }
        self.groups.push(group);
        Ok(())
    }

    fn append(
        &mut self,
        parent: Option<u32>,
        kind: RevisionKind,
        recipe: Recipe,
        group: Option<(&Group, usize)>,
        label: String,
    ) -> u32 {
        let id = self.revisions.len() as u32 + 1;
        let mut revision = Revision {
            id,
            parent,
            kind,
            recipe,
            sha256: String::new(),
        };
        let parent_sha = parent.map(|id| self.revisions[(id - 1) as usize].sha256.as_str());
        revision.sha256 = revision_digest(&self.source, &revision, parent_sha, group);
        self.revisions.push(revision);
        self.annotations.push(Annotation {
            revision: id,
            label,
            decision: Decision::Unreviewed,
        });
        id
    }

    fn group_for(&self, revision: u32) -> Option<&Group> {
        let index = self
            .groups
            .partition_point(|group| group.children[0] <= revision);
        self.groups
            .get(index.checked_sub(1)?)
            .filter(|group| group.children[TAKES - 1] >= revision)
    }

    fn checkout(&mut self, revision: u32) -> Result<(), String> {
        self.revision(revision)?;
        if revision != self.head {
            let sibling = self
                .group_for(revision)
                .is_some_and(|group| group.children.contains(&self.head));
            if sibling {
                self.head = revision;
                self.redo.clear();
            } else {
                self.move_head(revision);
            }
        }
        Ok(())
    }

    fn move_head(&mut self, revision: u32) {
        self.undo.push(self.head);
        self.redo.clear();
        self.head = revision;
        if self.undo.len() > MAX_REVISIONS {
            self.undo.remove(0);
        }
    }
}

fn is_bright_cut(child: &Recipe, parent: &Recipe) -> bool {
    child
        .brushes
        .split_last()
        .is_some_and(|(brush, inherited)| {
            inherited == parent.brushes && (-37. ..=-9.).contains(&brush.gain_db)
        })
}

#[cfg(test)]
mod tests;
