use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::agents::{Agent, Like};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub model: String,
    pub effort: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Model {
    slug: String,
    display_name: String,
    visibility: String,
    #[serde(default)]
    supported_reasoning_levels: Vec<Level>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Level {
    effort: String,
}

#[derive(Deserialize)]
struct Listed {
    #[serde(default)]
    variants: serde_json::Map<String, serde_json::Value>,
}

#[derive(Deserialize, Default)]
struct Offered {
    data: Vec<OfferedModel>,
}

#[derive(Deserialize)]
struct OfferedModel {
    id: String,
    #[serde(rename = "providerID")]
    provider: String,
    enabled: bool,
    capabilities: Capabilities,
    #[serde(default)]
    variants: Vec<Variant>,
}

#[derive(Deserialize)]
struct Capabilities {
    tools: bool,
}

#[derive(Deserialize)]
struct Variant {
    id: String,
}

#[derive(Clone, Debug, Deserialize, Default, PartialEq)]
pub struct Catalog {
    models: Vec<Model>,
}

const EFFORTS: &[(&str, &str)] = &[("low", "Low"), ("medium", "Medium"), ("high", "High"), ("xhigh", "Extra high"), ("max", "Max"), ("ultra", "Ultra"), ("persistent", "Persistent")];
const VARIANTS: &[(&str, &str)] = &[("none", "None"), ("minimal", "Minimal"), ("low", "Low"), ("medium", "Medium"), ("high", "High"), ("xhigh", "Extra high"), ("max", "Max")];
const CLAUDE: &[(&str, &str)] = &[("sonnet", "Sonnet"), ("opus", "Opus"), ("haiku", "Haiku"), ("fable", "Fable")];

fn valid_model(id: &str) -> bool {
    id.starts_with(|c: char| c.is_ascii_alphanumeric()) && id.len() <= 256 && id.bytes().all(|c| c.is_ascii_alphanumeric() || b"-._:/@".contains(&c))
}

fn valid_variant(id: &str) -> bool {
    !id.starts_with('-') && !id.is_empty() && id.len() <= 64 && id.bytes().all(|c| c.is_ascii_alphanumeric() || b"-._".contains(&c))
}

fn valid_slug(id: &str) -> bool {
    id.starts_with(|c: char| c.is_ascii_alphanumeric()) && id.len() <= 128 && id.bytes().all(|c| c.is_ascii_alphanumeric() || b"-._".contains(&c))
}

impl Catalog {
    pub(super) fn cli(output: &str) -> Self {
        let models = output.lines().filter_map(|line| {
            let line = line.trim();
            let (id, name) = if let Some((id, name)) = line.split_once('\t') {
                (id, name)
            } else {
                let id = line.strip_prefix("* ").or_else(|| line.strip_prefix("- "))?.split_whitespace().next()?;
                (id, id)
            };
            valid_model(id).then(|| (id.to_owned(), name.to_owned()))
        }).collect();
        Self::offered(models, &[])
    }

    pub fn listed(output: &str) -> Self {
        if output.starts_with('{') {
            return Self::listed_2(output);
        }
        let mut models = Vec::new();
        let mut slug = None;
        let mut object = String::new();
        for line in output.lines() {
            if object.is_empty() && line != "{" {
                slug = Some(line.trim()).filter(|line| valid_model(line));
                continue;
            }
            object.push_str(line);
            object.push('\n');
            if line == "}" {
                if let (Some(slug), Ok(model)) = (slug.take(), serde_json::from_str::<Listed>(&object)) {
                    models.push(Model { slug: slug.to_owned(), display_name: slug.to_owned(), visibility: "list".to_owned(), supported_reasoning_levels: model.variants.into_iter().map(|(effort, _)| Level { effort }).collect() });
                }
                object.clear();
            }
        }
        models.sort_by_key(|model| model.slug.starts_with("opencode/"));
        Catalog { models }
    }

    fn listed_2(output: &str) -> Self {
        let offered = serde_json::from_str::<Offered>(output).unwrap_or_default().data;
        let mut models: Vec<Model> = offered
            .into_iter()
            .filter(|model| model.enabled && model.capabilities.tools)
            .map(|model| (format!("{}/{}", model.provider, model.id), model.variants))
            .filter(|(slug, _)| valid_model(slug))
            .map(|(slug, variants)| Model { display_name: slug.clone(), slug, visibility: "list".to_owned(), supported_reasoning_levels: variants.into_iter().map(|variant| Level { effort: variant.id }).collect() })
            .collect();
        models.sort_by(|a, b| (a.slug.starts_with("opencode/"), &a.slug).cmp(&(b.slug.starts_with("opencode/"), &b.slug)));
        Catalog { models }
    }

    pub(super) fn offered(models: Vec<(String, String)>, efforts: &[String]) -> Self {
        let levels: Vec<Level> = efforts.iter().map(|effort| Level { effort: effort.clone() }).collect();
        Catalog { models: models.into_iter().map(|(slug, display_name)| Model { slug, display_name, visibility: "list".to_owned(), supported_reasoning_levels: levels.clone() }).collect() }
    }

    pub fn read(agent: &Agent) -> Self {
        if agent.like != Like::Codex {
            return Self::default();
        }
        let dir = agent.env.iter().find(|(k, _)| k == "CODEX_HOME").map(|(_, v)| PathBuf::from(v))
            .or_else(|| std::env::var_os("CODEX_HOME").map(PathBuf::from))
            .or_else(|| std::env::home_dir().map(|dir| dir.join(".codex")));
        dir.and_then(|dir| std::fs::read(dir.join("models_cache.json")).ok()).and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default()
    }

    pub fn names(&self, like: Like) -> Vec<(&str, &str)> {
        match like {
            Like::Claude => CLAUDE.to_vec(),
            Like::Codex => self.models.iter().filter(|m| m.visibility == "list" && valid_slug(&m.slug)).map(|m| (m.slug.as_str(), m.display_name.as_str())).collect(),
            Like::Droid => Vec::new(),
            Like::OpenCode | Like::Acp => self.models.iter().map(|m| (m.slug.as_str(), m.display_name.as_str())).collect(),
        }
    }

    pub fn efforts(&self, like: Like, model: &str) -> Vec<(&'static str, &'static str)> {
        if matches!(like, Like::OpenCode | Like::Acp) {
            let selected = self.models.iter().find(|m| m.slug == model);
            return VARIANTS.iter().copied().filter(|(id, _)| selected.is_some_and(|model| model.supported_reasoning_levels.iter().any(|l| l.effort == *id))).collect();
        }
        if like == Like::Codex && let Some(selected) = self.models.iter().find(|m| m.slug == model) {
            return EFFORTS.iter().copied().filter(|(id, _)| selected.supported_reasoning_levels.iter().any(|l| l.effort == *id)).collect();
        }
        EFFORTS[..if like == Like::Claude { 5 } else { 3 }].to_vec()
    }
}

impl Choice {
    pub(super) fn append(&self, like: Like, args: &mut Vec<String>) {
        if matches!(like, Like::Droid | Like::Acp) {
            return;
        }
        if like == Like::OpenCode {
            if valid_model(&self.model) {
                args.extend(["-m".into(), self.model.clone()]);
            }
            if valid_variant(&self.effort) {
                args.extend(["--variant".into(), self.effort.clone()]);
            }
            return;
        }
        if valid_slug(&self.model) {
            args.extend(["--model".into(), self.model.clone()]);
        }
        if EFFORTS.iter().any(|(id, _)| *id == self.effort) {
            match like {
                Like::Codex => args.extend(["-c".into(), format!("model_reasoning_effort=\"{}\"", self.effort)]),
                Like::Claude => args.extend(["--effort".into(), self.effort.clone()]),
                Like::Droid | Like::OpenCode | Like::Acp => {}
            }
        }
    }

    pub fn effort_title(&self) -> String {
        EFFORTS.iter().chain(VARIANTS).find(|(id, _)| *id == self.effort).map_or("Default", |(_, label)| label).to_string()
    }

    pub fn model_title(&self) -> String {
        match self.model.as_str() {
            "" => "Default".into(),
            id if id.contains('/') => id.rsplit('/').next().unwrap_or(id).to_owned(),
            id => CLAUDE.iter().find(|(key, _)| *key == id).map_or_else(|| id.replacen("gpt-", "GPT-", 1), |(_, name)| name.to_string()),
        }
    }
}
