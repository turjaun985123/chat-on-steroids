//! Catalogs: plugins, skills and pets discovered from disk.
//!
//! Upstream ships all three as folder-based, user-extensible
//! content:
//! - a **plugin** is a folder with `plugin.json` (name, version,
//!   description, the MCP tool names it contributes);
//! - a **skill** is a folder with `SKILL.md` (front-matter-ish
//!   header, then instructions);
//! - a **pet** is a folder with `pet.json` (name, frame count).
//!
//! Discovery is read-only and forgiving: a broken folder is skipped,
//! never fatal, so one bad download cannot break the app.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    /// MCP tool names this plugin contributes when enabled.
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Where it was found (not part of the on-disk manifest).
    #[serde(skip)]
    pub path: PathBuf,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pet {
    pub name: String,
    #[serde(default)]
    pub frames: usize,
    pub path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct PetManifest {
    name: String,
    #[serde(default)]
    frames: usize,
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// All valid plugins under `dir` (one folder per plugin).
pub fn discover_plugins(dir: &Path) -> Vec<PluginManifest> {
    let mut plugins = Vec::new();
    for folder in subdirs(dir) {
        let manifest_path = folder.join("plugin.json");
        let Ok(text) = std::fs::read_to_string(&manifest_path) else {
            continue;
        };
        if let Ok(mut manifest) = serde_json::from_str::<PluginManifest>(&text) {
            manifest.path = folder;
            plugins.push(manifest);
        }
    }
    plugins
}

/// All skills under `dir` (one folder per skill, with `SKILL.md`).
/// The description is the `description:` line when present, else the
/// first non-heading line of the document.
pub fn discover_skills(dir: &Path) -> Vec<Skill> {
    let mut skills = Vec::new();
    for folder in subdirs(dir) {
        let Ok(text) = std::fs::read_to_string(folder.join("SKILL.md")) else {
            continue;
        };
        let name = folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut description = String::new();
        for line in text.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("description:") {
                description = rest.trim().to_string();
                break;
            }
            if !line.is_empty() && !line.starts_with('#') && !line.starts_with("---") {
                description = line.to_string();
                break;
            }
        }
        skills.push(Skill {
            name,
            description,
            path: folder,
        });
    }
    skills
}

/// All pets under `dir` (one folder per pet, with `pet.json`).
pub fn discover_pets(dir: &Path) -> Vec<Pet> {
    let mut pets = Vec::new();
    for folder in subdirs(dir) {
        let Ok(text) = std::fs::read_to_string(folder.join("pet.json")) else {
            continue;
        };
        if let Ok(manifest) = serde_json::from_str::<PetManifest>(&text) {
            pets.push(Pet {
                name: manifest.name,
                frames: manifest.frames,
                path: folder,
            });
        }
    }
    pets
}

/// The invocable body of a skill: its `SKILL.md` with the leading
/// `---` front-matter block and `description:` line removed. This is
/// the prompt text a chat receives when the skill is invoked
/// (upstream's skill-prompt flow).
pub fn skill_body(skill: &Skill) -> Option<String> {
    let text = std::fs::read_to_string(skill.path.join("SKILL.md")).ok()?;
    let mut lines: Vec<&str> = text.lines().collect();
    if lines.first().map(|l| l.trim()) == Some("---") {
        if let Some(end) = lines.iter().skip(1).position(|l| l.trim() == "---") {
            lines.drain(..=end + 1);
        }
    }
    let body: Vec<&str> = lines
        .into_iter()
        .filter(|l| !l.trim_start().starts_with("description:"))
        .collect();
    let joined = body.join("\n").trim().to_string();
    if joined.is_empty() {
        None
    } else {
        Some(joined)
    }
}

/// Which skills a piece of text invokes: a skill matches when its
/// name, or a distinctive word from its name/description, appears in
/// the text. Returns matches in discovery order.
pub fn match_skills(skills: &[Skill], text: &str) -> Vec<Skill> {
    let haystack = format!(" {} ", text.to_lowercase());
    let mut out = Vec::new();
    for skill in skills {
        let name_hit = haystack.contains(&format!(" {} ", skill.name.to_lowercase()))
            || haystack.contains(&skill.name.to_lowercase().replace('-', " "))
            || haystack.contains(&skill.name.to_lowercase().replace('_', " "));
        let desc_hit = skill
            .description
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() > 5)
            .any(|w| haystack.contains(&format!(" {} ", w.to_lowercase())));
        if name_hit || desc_hit {
            out.push(skill.clone());
        }
    }
    out
}

/// The set of MCP tool names contributed by all enabled plugins —
/// what the MCP server may additionally expose for a profile.
pub fn enabled_plugin_tools(plugins: &[PluginManifest]) -> Vec<String> {
    let mut tools: Vec<String> = plugins
        .iter()
        .filter(|p| p.enabled)
        .flat_map(|p| p.tools.clone())
        .collect();
    tools.sort();
    tools.dedup();
    tools
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cos-catalog-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    #[test]
    fn discovers_plugins_skills_pets() {
        let root = fixture("all");
        let p = root.join("plug-a");
        fs::create_dir_all(&p).expect("mkdir p");
        fs::write(
            p.join("plugin.json"),
            r#"{"name":"Alpha","version":"1.0","tools":["alpha_run"],"enabled":true}"#,
        )
        .expect("write plugin");
        let broken = root.join("plug-broken");
        fs::create_dir_all(&broken).expect("mkdir broken");
        fs::write(broken.join("plugin.json"), "not json").expect("write broken");

        let s = root.join("skill-a");
        fs::create_dir_all(&s).expect("mkdir s");
        fs::write(
            s.join("SKILL.md"),
            "---\ndescription: Does alpha things\n---\n# Alpha\n",
        )
        .expect("write skill");

        let pet = root.join("pet-a");
        fs::create_dir_all(&pet).expect("mkdir pet");
        fs::write(pet.join("pet.json"), r#"{"name":"Byte","frames":12}"#).expect("write pet");

        let plugins = discover_plugins(&root);
        assert_eq!(plugins.len(), 1);
        assert_eq!(plugins[0].name, "Alpha");
        assert_eq!(enabled_plugin_tools(&plugins), vec!["alpha_run"]);

        let skills = discover_skills(&root);
        assert_eq!(skills.len(), 1);
        assert_eq!(skills[0].description, "Does alpha things");

        let pets = discover_pets(&root);
        assert_eq!(pets.len(), 1);
        assert_eq!(pets[0].frames, 12);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn skill_body_strips_front_matter_and_matching_works() {
        let root = fixture("skills");
        let s = root.join("weather-brief");
        fs::create_dir_all(&s).expect("mkdir");
        fs::write(
            s.join("SKILL.md"),
            "---\ndescription: Writes a morning weather briefing\n---\n# Weather Brief\n\nCompose the briefing from the forecast.\n",
        )
        .expect("write skill");
        let skills = discover_skills(&root);
        assert_eq!(skills.len(), 1);
        let body = skill_body(&skills[0]).expect("body");
        assert!(body.contains("Compose the briefing"));
        assert!(!body.contains("Writes a morning"));
        assert_eq!(match_skills(&skills, "please do a weather brief").len(), 1);
        assert_eq!(match_skills(&skills, "unrelated topic here").len(), 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn disabled_plugin_contributes_no_tools() {
        let root = fixture("disabled");
        let p = root.join("plug-off");
        fs::create_dir_all(&p).expect("mkdir");
        fs::write(
            p.join("plugin.json"),
            r#"{"name":"Off","tools":["off_run"],"enabled":false}"#,
        )
        .expect("write");
        let plugins = discover_plugins(&root);
        assert!(enabled_plugin_tools(&plugins).is_empty());
        let _ = fs::remove_dir_all(&root);
    }
}
