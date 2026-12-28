use super::{contents, load_files};
use std::collections::BTreeMap;

pub(super) fn resolve(name: &str) -> &str {
    let name = name.strip_prefix('/').unwrap_or(name);
    match name {
        "aliases" => "alias",
        "triggers" => "trigger",
        "scripte_example" => "script_example",
        "clock" => "status#Commands",
        "world" | "fg" | "bg" | "switch" | "console" | "listsockets" | "send" | "connect"
        | "disconnect" | "dc" | "reconnect" | "rc" => "worlds#Choosing a world",
        "addworld" | "listworlds" | "unworld" | "add_server" | "remove_server" | "list_servers"
        | "ls" => "servers",
        "vsplit" | "hsplit" | "pane" | "panes" => "worlds#World panes",
        "restore_output" | "backlog" => "logging#Restore previous output",
        "session" => "worlds#Session snapshots",
        "context" => "worlds#Which world does Lua use?",
        "reader" | "reader_mode" => "worlds#Reader mode",
        "recall" => "widgets#Output recall",
        "completion" | "suggestions" => "widgets#Command suggestions",
        "words" => "widgets#Recent word completion",
        "activity" => "widgets#Activity",
        "edit" | "editor" => "widgets#Multiline editing",
        "stack" | "draft" => "widgets#Input stack",
        "trigger_builder" => "widgets#Trigger builder",
        "jobs" | "repeat" | "quote" | "ps" | "kill" => "widgets#Background jobs",
        "watch" | "unwatch" => "widgets#Watch list",
        "keys" | "keymap" => "widgets#Keyboard presets",
        "paste" => "widgets#Paste review",
        "moo" => "widgets#MOO code",
        "inspect" => "widgets#MOO inspector",
        "mcp" | "simpleedit" => "widgets#MCP SimpleEdit",
        "mouse" | "clipboard" => "widgets#Mouse",
        "accessibility" => "widgets#Accessibility and motion",
        "dialogs" | "dialog" => "widgets#Lua dialogs",
        "lists" => "widgets#Lua lists",
        "progress" => "widgets#Lua progress bars",
        "set" => "settings",
        "start_log" | "stop_log" => "logging",
        "lua" | "load" => "scripting",
        "s" => "search",
        "plugins" | "add_plugin" | "load_plugin" | "remove_plugin" | "enable_plugin"
        | "disable_plugin" | "update_plugins" => "plugin",
        "tts_rate" | "tts_keypresses" | "no_tts" => "tts",
        "test" => "trigger",
        "quit" | "q" => "help",
        _ => name,
    }
}

fn headings(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut offset = 0;
    let mut fence = None;
    text.split_inclusive('\n').filter_map(move |line| {
        let start = offset;
        offset += line.len();
        let trimmed = line.trim();
        for mark in ["```", "~~~"] {
            if trimmed.starts_with(mark) {
                if fence == Some(mark) {
                    fence = None;
                } else if fence.is_none() {
                    fence = Some(mark);
                }
                return None;
            }
        }
        if fence.is_some() {
            return None;
        }
        Some((start, trimmed.strip_prefix("## ")?.trim()))
    })
}

pub(super) fn section<'a>(text: &'a str, heading: &str) -> Option<&'a str> {
    let mut iter = headings(text);
    let (start, _) = iter.find(|(_, h)| h.eq_ignore_ascii_case(heading))?;
    Some(&text[start..iter.next().map_or(text.len(), |(end, _)| end)])
}

type Vector = BTreeMap<String, f32>;

fn tokens(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .map(|word| word.trim_matches('-').to_lowercase())
        .filter(|w| {
            !matches!(
                w.as_str(),
                "" | "a"
                    | "an"
                    | "the"
                    | "is"
                    | "are"
                    | "to"
                    | "of"
                    | "in"
                    | "on"
                    | "for"
                    | "with"
                    | "it"
                    | "or"
                    | "and"
                    | "my"
                    | "how"
                    | "can"
                    | "i"
                    | "do"
                    | "this"
                    | "that"
                    | "you"
                    | "your"
                    | "from"
                    | "will"
            )
        })
}

fn dot(a: &Vector, b: &Vector) -> f32 {
    a.iter()
        .map(|(word, v)| v * b.get(word).copied().unwrap_or_default())
        .sum()
}

pub(crate) struct HelpIndex {
    entries: BTreeMap<String, Vector>,
    idf: Vector,
}

impl HelpIndex {
    pub(crate) fn load() -> Self {
        let mut pages = BTreeMap::new();
        for (key, source) in load_files() {
            pages.insert(key.to_owned(), contents(source).into_owned());
        }
        if let Ok(entries) = std::fs::read_dir(crate::DATA_DIR.join("plugins")) {
            for entry in entries.flatten() {
                if let (Ok(name), Ok(text)) = (
                    entry.file_name().into_string(),
                    std::fs::read_to_string(entry.path().join("README.md")),
                ) {
                    pages.insert(name, text);
                }
            }
        }
        Self::new(pages.iter().map(|(k, v)| (k.as_str(), v.as_str())))
    }

    fn new<'a>(pages: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut entries = BTreeMap::new();
        let mut idf = Vector::new();
        for (name, text) in pages {
            let mut parts = headings(text).peekable();
            let mut start = 0;
            let mut key = name.to_string();
            loop {
                let end = parts.peek().map_or(text.len(), |(offset, _)| *offset);
                let mut vector = Vector::new();
                for word in tokens(&text[start..end]) {
                    *vector.entry(word).or_default() += 1.;
                }
                for word in tokens(&key) {
                    *vector.entry(word).or_default() += 6.;
                }
                entries.insert(key, vector);
                let Some((offset, title)) = parts.next() else {
                    break;
                };
                start = offset;
                key = format!("{name}#{title}");
            }
        }
        for doc in entries.values() {
            for word in doc.keys() {
                *idf.entry(word.clone()).or_default() += 1.;
            }
        }
        for df in idf.values_mut() {
            *df = 1. + (entries.len() as f32 / *df).ln();
        }
        for doc in entries.values_mut() {
            for (word, tf) in doc.iter_mut() {
                *tf = (1. + tf.ln()) * idf[word];
            }
            let norm = dot(doc, doc).sqrt();
            for weight in doc.values_mut() {
                *weight /= norm;
            }
        }
        Self { entries, idf }
    }

    #[cfg(test)]
    pub(crate) fn has_topic(&self, query: &str) -> bool {
        self.entries.contains_key(resolve(query))
    }

    pub(crate) fn search(&self, query: &str) -> Vec<&str> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return self
                .entries
                .keys()
                .filter(|k| !k.contains('#'))
                .map(String::as_str)
                .collect();
        }
        let exact = resolve(&query);
        let mut terms = Vector::new();
        for token in tokens(&query).take(32) {
            if let Some(&weight) = self.idf.get(&token) {
                terms.insert(token, weight);
            } else if token.len() >= 2 {
                for (word, weight) in self
                    .idf
                    .range(token.clone()..)
                    .take_while(|(w, _)| w.starts_with(&token))
                    .take(64)
                {
                    terms.insert(word.clone(), weight * 0.5);
                }
            }
        }

        let magnitude = dot(&terms, &terms).sqrt().max(1.);
        for value in terms.values_mut() {
            *value /= magnitude;
        }
        // Embed words in help-section space. Project the query back through
        // shared sections so related terms contribute even without a literal match.
        let mut related = Vector::new();
        let mut scores = Vec::new();
        for (key, doc) in &self.entries {
            let score = dot(&terms, doc);
            if score > 0. {
                for (word, w) in doc {
                    *related.entry(word.clone()).or_default() += score * w;
                }
            }
            scores.push((key.as_str(), doc, score));
        }
        let norm = dot(&related, &related).sqrt().max(1.);
        let mut ranked = Vec::new();
        for (key, doc, direct) in scores {
            let semantic = dot(doc, &related) / norm;
            let title = key.to_lowercase().contains(&query);
            if key == exact || title || direct > 0. || semantic > 0.12 {
                let boost = if key == exact {
                    100.
                } else if title {
                    2.
                } else {
                    0.
                };
                let coverage = terms.keys().filter(|w| doc.contains_key(*w)).count() as f32;
                ranked.push((key, boost + coverage + direct + 0.35 * semantic));
            }
        }
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
        ranked.into_iter().map(|(key, _)| key).collect()
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_understands_commands_and_related_terms() {
        let index = HelpIndex::load();
        for (query, first) in [
            ("/vsplit", "worlds#World panes"),
            ("copy previous output", "widgets#Output recall"),
            ("store draft", "widgets#Input stack"),
            ("Ctrl-R", "history#Search with Ctrl-R"),
            ("simpleedit", "widgets#MCP SimpleEdit"),
        ] {
            assert_eq!(index.search(query)[0], first, "{query}");
        }
        assert!(index.search("qqqnomatches").is_empty());
        let topics = index.search("");
        assert!(topics.contains(&"widgets"));
        assert!(topics.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn related_sections_share_context_without_literal_overlap() {
        let index = HelpIndex::new([
            ("a", "stash draft buffer"),
            ("b", "restore draft buffer"),
            ("c", "login password"),
        ]);
        assert_eq!(index.search("stash"), ["a", "b"]);
    }

    #[test]
    fn headings_in_examples_are_not_topics() {
        let text = "# Hi\n## One\n```\n## Fake\n```\n## Two\nmore";
        assert_eq!(section(text, "One"), Some("## One\n```\n## Fake\n```\n"));
        assert_eq!(section(text, "Fake"), None);
    }
}
