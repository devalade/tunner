//! Test spec: flows written once, expanded over every combination of the matrix.
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};

pub type Dims = BTreeMap<String, String>;

/// `{role: [owner, admin], plan: [free]}`: every listed dimension must match.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Match(BTreeMap<String, Vec<String>>);

impl Match {
    pub fn matches(&self, dims: &Dims) -> bool {
        self.0.iter().all(|(k, allowed)| dims.get(k).is_some_and(|v| allowed.contains(v)))
    }

    fn check(&self, matrix: &BTreeMap<String, Vec<String>>) -> Result<()> {
        for (k, values) in &self.0 {
            let known = matrix.get(k).ok_or_else(|| anyhow!("unknown dimension `{k}`"))?;
            if let Some(v) = values.iter().find(|v| !known.contains(v)) {
                bail!("`{v}` is not a value of `{k}`");
            }
        }
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppConfig {
    pub dist: PathBuf,
    /// Database for apps that use the emulated API. Leave both out for apps that do not.
    schema: Option<PathBuf>,
    #[serde(default)]
    datasets: BTreeMap<String, PathBuf>,
    /// What the page's clock says when a flow starts, such as `2026-11-28T18:00:00Z`.
    pub now: Option<String>,
    /// Page sizes for the `screen` dimension, such as `phone: [390, 844]`.
    #[serde(default)]
    pub screens: BTreeMap<String, [u32; 2]>,
    pub matrix: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    rules: BTreeMap<String, Match>,
    #[serde(default)]
    pub tables: HashMap<String, Table>,
    pub chat: Option<Chat>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Table {
    #[serde(default)]
    pub allow: HashMap<String, Match>,
    #[serde(default)]
    pub limit: Vec<Limit>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limit {
    pub when: Match,
    pub max: u64,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chat {
    pub path: String,
    pub default: String,
    pub replies: Vec<Reply>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub contains: String,
    pub reply: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Flow {
    flow: String,
    when: Option<Value>,
    #[serde(default)]
    faults: HashMap<String, u16>,
    steps: Vec<Value>,
}

/// One flow in one combination of the matrix.
#[derive(Clone, Serialize, Deserialize)]
pub struct Case {
    pub serial: usize,
    pub id: String,
    pub dims: Dims,
    pub faults: HashMap<String, u16>,
    pub start: String,
    #[serde(default = "default_screen")]
    pub screen: [u32; 2],
    pub steps: Vec<Value>,
}

/// The world a case runs in, without the app under test.
#[derive(Clone, Serialize, Deserialize)]
pub struct Source {
    app: AppConfig,
    schema: String,
    datasets: BTreeMap<String, String>,
}

impl Case {
    /// The flow's name, without the combination.
    pub fn flow(&self) -> &str {
        self.id.rsplit_once(" [").map_or(&self.id, |(flow, _)| flow)
    }

    /// The step at `index` as a person would say it.
    pub fn describe(&self, index: usize) -> String {
        self.steps.get(index).map(describe).unwrap_or_default()
    }
}

pub fn describe(step: &Value) -> String {
    let action = step["do"].as_str().unwrap_or_default().replace('_', " ");
    let plain = |v: &Value| v.as_str().map_or_else(|| v.to_string(), str::to_owned);
    let arg = match &step["arg"] {
        Value::Array(all) => all.iter().map(plain).collect::<Vec<_>>().join(", "),
        Value::Object(map) => {
            let pairs = map.iter().map(|(k, v)| format!("{k} = {}", plain(v)));
            pairs.collect::<Vec<_>>().join(", ")
        }
        other => plain(other),
    };
    format!("{action} {arg}")
}

pub struct Spec {
    pub dir: PathBuf,
    pub app: AppConfig,
    pub schema: String,
    pub datasets: BTreeMap<String, String>,
    pub flows: usize,
    pub cases: Vec<Case>,
}

const ACTIONS: [&str; 9] =
    ["open", "click", "fill", "select", "press", "see", "not_see", "value", "db"];

impl Spec {
    pub fn screen(&self, dims: &Dims) -> [u32; 2] {
        screen(&self.app, dims)
    }

    pub fn source_for(&self, case: &Case) -> Source {
        let used = case.dims.get("data").map_or("default", String::as_str);
        let datasets = self.datasets.iter().filter(|(name, _)| *name == used);
        Source {
            app: self.app.clone(),
            schema: self.schema.clone(),
            datasets: datasets.map(|(k, v)| (k.clone(), v.clone())).collect(),
        }
    }

    /// The same project with someone else's data and rules, to replay what they saw.
    pub fn with_source(&self, source: &Source) -> Self {
        let app = AppConfig { dist: self.app.dist.clone(), ..source.app.clone() };
        Self {
            dir: self.dir.clone(),
            app,
            schema: source.schema.clone(),
            datasets: source.datasets.clone(),
            flows: 0,
            cases: vec![],
        }
    }

    pub fn load(dir: &Path) -> Result<Self> {
        let read = |p: &Path| {
            std::fs::read_to_string(dir.join(p)).with_context(|| dir.join(p).display().to_string())
        };
        let app: AppConfig =
            serde_yaml_ng::from_str(&read(Path::new("tunner.yaml"))?).context("tunner.yaml")?;
        for (name, rule) in &app.rules {
            rule.check(&app.matrix).with_context(|| format!("rule {name}"))?;
        }
        for (name, table) in &app.tables {
            let limits = table.limit.iter().map(|l| &l.when);
            for m in table.allow.values().chain(limits) {
                m.check(&app.matrix).with_context(|| format!("table {name}"))?;
            }
        }
        for name in app.matrix.get("screen").into_iter().flatten() {
            if !app.screens.contains_key(name) {
                bail!("`{name}` is in the matrix, but `screens` does not give its size");
            }
        }
        let schema = app.schema.as_deref().map(read).transpose()?.unwrap_or_default();
        let mut datasets = app
            .datasets
            .iter()
            .map(|(name, path)| Ok((name.clone(), read(path)?)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        if datasets.is_empty() {
            datasets.insert("default".into(), String::new());
        }

        let mut paths: Vec<_> = std::fs::read_dir(dir.join("flows"))?
            .map(|entry| Ok(entry?.path()))
            .collect::<Result<Vec<_>>>()?;
        paths.retain(|p| p.extension().is_some_and(|e| e == "yaml"));
        paths.sort();
        let combos = combinations(&app.matrix);
        let (mut cases, mut flows) = (vec![], 0);
        let mut names = std::collections::HashSet::new();
        for path in paths {
            let text = std::fs::read_to_string(&path)?;
            let list: Vec<Flow> =
                serde_yaml_ng::from_str(&text).with_context(|| path.display().to_string())?;
            for flow in list {
                if !names.insert(flow.flow.clone()) {
                    bail!("two flows are named `{}`", flow.flow);
                }
                flows += 1;
                let before = cases.len();
                for dims in &combos {
                    if let Some(case) = expand(&flow, dims, &app, cases.len())
                        .with_context(|| format!("flow `{}`", flow.flow))?
                    {
                        cases.push(case);
                    }
                }
                if cases.len() == before {
                    bail!("flow `{}` matches no combination, so it would never run", flow.flow);
                }
            }
        }
        Ok(Self { dir: dir.to_owned(), app, schema, datasets, flows, cases })
    }
}

fn screen(app: &AppConfig, dims: &Dims) -> [u32; 2] {
    dims.get("screen").and_then(|s| app.screens.get(s)).copied().unwrap_or_else(default_screen)
}

fn default_screen() -> [u32; 2] {
    [1280, 800]
}

fn combinations(matrix: &BTreeMap<String, Vec<String>>) -> Vec<Dims> {
    let mut out = vec![Dims::new()];
    for (name, values) in matrix {
        out = out
            .iter()
            .flat_map(|dims| {
                values.iter().map(move |v| {
                    let mut dims = dims.clone();
                    dims.insert(name.clone(), v.clone());
                    dims
                })
            })
            .collect();
    }
    out
}

/// A condition is a rule name, `not <rule>`, a `{dimension: [values]}` map, or a list (all of).
fn holds(condition: &Value, dims: &Dims, app: &AppConfig) -> Result<bool> {
    match condition {
        Value::String(name) => {
            let (negated, name) =
                name.strip_prefix("not ").map_or((false, name.as_str()), |rest| (true, rest));
            let rule = app.rules.get(name).ok_or_else(|| anyhow!("unknown rule `{name}`"))?;
            Ok(rule.matches(dims) != negated)
        }
        Value::Array(all) => {
            let results = all.iter().map(|c| holds(c, dims, app)).collect::<Result<Vec<_>>>()?;
            Ok(results.into_iter().all(|r| r))
        }
        map => {
            let rule: Match = serde_json::from_value(map.clone()).context("bad condition")?;
            rule.check(&app.matrix)?;
            Ok(rule.matches(dims))
        }
    }
}

fn expand(flow: &Flow, dims: &Dims, app: &AppConfig, serial: usize) -> Result<Option<Case>> {
    // Every condition is evaluated even when the flow is skipped, so typos always surface.
    let runs = flow.when.as_ref().map_or(Ok(true), |c| holds(c, dims, app))?;
    let mut steps = vec![];
    for (i, step) in flow.steps.iter().enumerate() {
        let mut step = step.as_object().cloned().ok_or_else(|| anyhow!("step {} is not a map", i + 1))?;
        let keep = step.remove("when").map_or(Ok(true), |c| holds(&c, dims, app))?;
        if step.len() != 1 {
            bail!("step {} must have exactly one action", i + 1);
        }
        let (action, arg) = step.into_iter().next().expect("length checked");
        if !ACTIONS.contains(&action.as_str()) {
            bail!("step {}: unknown action `{action}`", i + 1);
        }
        if keep {
            steps.push(json!({ "do": action, "arg": arg, "line": i + 1 }));
        }
    }
    let first = steps.first().filter(|s| s["do"] == "open");
    let Some(start) = first.and_then(|s| s["arg"].as_str()).map(str::to_owned) else {
        bail!("the first step must be `open: /path`");
    };
    let tags: Vec<_> = dims.values().map(String::as_str).collect();
    Ok(runs.then(|| Case {
        serial,
        id: format!("{} [{}]", flow.flow, tags.join(" ")),
        dims: dims.clone(),
        faults: flow.faults.clone(),
        start,
        screen: screen(app, dims),
        steps,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> AppConfig {
        serde_yaml_ng::from_str(
            "{dist: d, schema: s, datasets: {}, matrix: {role: [owner, viewer], plan: [free, pro]}, rules: {edit: {role: [owner]}}}",
        )
        .unwrap()
    }

    #[test]
    fn matrix_expands_to_every_combination() {
        assert_eq!(combinations(&app().matrix).len(), 4);
    }

    #[test]
    fn conditions_select_steps_and_reject_typos() {
        let app = app();
        let dims = &combinations(&app.matrix)[0];
        let flow = |when: &str| -> Flow {
            serde_yaml_ng::from_str(&format!(
                "{{flow: f, steps: [{{open: /}}, {{see: text \"x\", when: {when}}}]}}"
            ))
            .unwrap()
        };
        let kept = |when: &str| expand(&flow(when), dims, &app, 0).map(|c| c.unwrap().steps.len());
        assert_eq!(kept("edit").unwrap(), 2);
        assert_eq!(kept("not edit").unwrap(), 1);
        assert!(kept("edti").is_err());
        assert!(kept("{role: [onwer]}").is_err());
    }
}
