//! A flow while it is being recorded: turns what a person did into steps worth keeping.
use crate::spec::{Case, Dims, Spec};
use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Draft {
    /// Steps as `{do, arg}`. The first one opens the start page and always stays.
    pub steps: Vec<Value>,
}

impl Draft {
    pub fn new(start: &str) -> Self {
        Self { steps: vec![json!({ "do": "open", "arg": start })] }
    }

    fn last(&self) -> (&str, &Value) {
        let step = self.steps.last().expect("the first step always stays");
        (step["do"].as_str().unwrap_or_default(), &step["arg"])
    }

    /// Add what the page reported. Typing arrives letter by letter and becomes one step.
    pub fn add(&mut self, step: &Value) {
        let (action, arg) = (step["do"].as_str().unwrap_or_default(), &step["arg"]);
        let field = arg.as_object().and_then(|map| map.keys().next()).map(String::as_str);
        if action == "fill" {
            // Return typed a line break here, so the text already holds it.
            if step["newline"] == true && self.last() == ("press", &json!("Enter")) {
                self.steps.pop();
            }
            while self.last() == ("press", &json!("Tab")) {
                self.steps.pop();
            }
            let same_field = match self.last() {
                ("click", before) => before.as_str() == field,
                ("fill", before) => before.as_object().and_then(|m| m.keys().next()).map(String::as_str) == field,
                _ => false,
            };
            if same_field {
                self.steps.pop();
            }
        } else if action == "click" {
            while self.last() == ("press", &json!("Tab")) {
                self.steps.pop();
            }
        } else if action == "select" && self.last() == ("select", arg) {
            return;
        }
        self.steps.push(json!({ "do": action, "arg": arg }));
    }

    pub fn remove(&mut self, index: usize) {
        if index > 0 && index < self.steps.len() {
            self.steps.remove(index);
        }
    }

    /// The flow as a file holds it. `only` keeps it to one combination.
    fn yaml(&self, name: &str, only: Option<&Dims>) -> Result<String> {
        let mut flow = Map::new();
        flow.insert("flow".into(), json!(name));
        if let Some(dims) = only.filter(|dims| !dims.is_empty()) {
            let when: Map<_, _> = dims.iter().map(|(k, v)| (k.clone(), json!([v]))).collect();
            flow.insert("when".into(), Value::Object(when));
        }
        let steps = self.steps.iter().map(|step| {
            let action = step["do"].as_str().unwrap_or_default().to_owned();
            Value::Object(Map::from_iter([(action, step["arg"].clone())]))
        });
        flow.insert("steps".into(), steps.collect());
        Ok(serde_yaml_ng::to_string(&[Value::Object(flow)])?)
    }

    /// Write the flow into the project's `flows` folder. Never touches an existing file.
    pub fn save(&self, spec: &Spec, name: &str, only: Option<&Dims>) -> Result<PathBuf> {
        let name = name.trim();
        if name.is_empty() {
            bail!("Give the flow a name first");
        }
        if name.contains(" [") {
            bail!("A flow name cannot contain \" [\"");
        }
        if spec.cases.iter().any(|case| case.flow().eq_ignore_ascii_case(name)) {
            bail!("There is already a flow named \"{name}\"");
        }
        let letters: String =
            name.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
        let slug = letters.split('-').filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-");
        let slug = if slug.is_empty() { "flow".into() } else { slug };
        let folder = spec.dir.join("flows");
        let path = (1..)
            .map(|n| folder.join(if n == 1 { format!("{slug}.yaml") } else { format!("{slug}-{n}.yaml") }))
            .find(|path| !path.exists())
            .expect("some number is free");
        std::fs::write(&path, self.yaml(name, only)?).with_context(|| path.display().to_string())?;
        Ok(path)
    }

    /// The case that is being recorded.
    pub fn case(spec: &Spec, dims: &Dims, start: &str) -> Case {
        let id = dims.values().map(String::as_str).collect::<Vec<_>>().join(" ");
        Case {
            serial: 0,
            id: format!("new flow [{id}]"),
            dims: dims.clone(),
            faults: Default::default(),
            start: start.to_owned(),
            screen: spec.screen(dims),
            steps: vec![],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(steps: &[Value]) -> Vec<String> {
        let mut draft = Draft::new("/");
        for step in steps {
            draft.add(step);
        }
        draft.steps[1..].iter().map(|s| format!("{} {}", s["do"].as_str().unwrap(), s["arg"])).collect()
    }

    fn fill(field: &str, text: &str) -> Value {
        json!({ "do": "fill", "arg": { field: text } })
    }

    #[test]
    fn typing_becomes_one_step_per_field() {
        let steps = draft(&[
            json!({ "do": "click", "arg": "field \"Name\"" }),
            fill("field \"Name\"", "A"),
            fill("field \"Name\"", "Al"),
            json!({ "do": "press", "arg": "Tab" }),
            fill("field \"City\"", "C"),
            json!({ "do": "press", "arg": "Enter" }),
        ]);
        assert_eq!(steps, [r#"fill {"field \"Name\"":"Al"}"#, r#"fill {"field \"City\"":"C"}"#, r#"press "Enter""#]);
    }

    #[test]
    fn return_in_a_text_area_is_part_of_the_text() {
        let enter = json!({ "do": "press", "arg": "Enter" });
        let broken = json!({ "do": "fill", "arg": { "field \"Note\"": "a\n" }, "newline": true });
        assert_eq!(draft(&[fill("field \"Note\"", "a"), enter, broken]), [r#"fill {"field \"Note\"":"a\n"}"#]);
    }

    #[test]
    fn a_saved_flow_reads_back_the_same() {
        let mut draft = Draft::new("/a?b=1");
        draft.add(&json!({ "do": "see", "arg": "text \"Total: 5 # not a comment\"" }));
        draft.add(&fill("field \"Zip: code\"", "0123"));
        let dims = Dims::from([("plan".to_owned(), "yes".to_owned())]);
        let text = draft.yaml("a: b", Some(&dims)).unwrap();
        let read: Value = serde_yaml_ng::from_str(&text).unwrap();
        assert_eq!(read, json!([{
            "flow": "a: b", "when": { "plan": ["yes"] },
            "steps": [{ "open": "/a?b=1" }, { "see": "text \"Total: 5 # not a comment\"" }, { "fill": { "field \"Zip: code\"": "0123" } }],
        }]));
    }
}
