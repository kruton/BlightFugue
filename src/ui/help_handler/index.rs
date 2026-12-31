use super::{contents, load_files};
use std::collections::BTreeMap;

struct Metadata {
    description: &'static str,
    keywords: &'static str,
    aliases: &'static str,
}

static CATALOG: std::sync::LazyLock<BTreeMap<&str, Metadata>> = std::sync::LazyLock::new(|| {
    let mut catalog = BTreeMap::new();
    for row in include_str!("../../../resources/help/catalog.tsv")
        .lines()
        .skip(1)
    {
        let mut fields = row.split('\t');
        let key = fields.next().unwrap();
        let entry = Metadata {
            description: fields.next().expect("missing help description"),
            keywords: fields.next().expect("missing help keywords"),
            aliases: fields.next().filter(|s| *s != "-").unwrap_or_default(),
        };
        let previous = catalog.insert(key, entry);
        assert!(
            fields.next().is_none() && previous.is_none(),
            "Invalid help row {key}"
        );
    }
    catalog
});

pub(super) fn resolve(name: &str) -> &str {
    let name = name.strip_prefix('/').unwrap_or(name);
    CATALOG
        .iter()
        .find_map(|(&key, meta)| {
            meta.aliases
                .split_whitespace()
                .any(|alias| alias == name)
                .then_some(key)
        })
        .unwrap_or(name)
}

fn plugin_summary(body: &str) -> String {
    let mut fenced = false;
    for line in body.lines().map(str::trim) {
        if line.starts_with("```") || line.starts_with("~~~") {
            fenced = !fenced;
        } else if !fenced && !line.is_empty() && !line.starts_with(['#', '<', '!', '[']) {
            return line.trim_matches(['*', '`']).chars().take(96).collect();
        }
    }
    "Plugin documentation".into()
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
    descriptions: BTreeMap<String, String>,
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
        let mut descriptions = BTreeMap::new();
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
                let description = if let Some(meta) = CATALOG.get(key.as_str()) {
                    for field in [meta.description, meta.keywords, meta.aliases] {
                        for word in tokens(field) {
                            *vector.entry(word).or_default() += 4.;
                        }
                    }
                    meta.description.to_owned()
                } else {
                    plugin_summary(&text[start..end])
                };
                descriptions.insert(key.clone(), description);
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
        Self {
            entries,
            idf,
            descriptions,
        }
    }

    pub(crate) fn description(&self, key: &str) -> &str {
        &self.descriptions[key]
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
    fn manual_has_search_metadata_for_every_page_and_section() {
        let mut topics = std::collections::BTreeSet::new();
        for (name, source) in load_files() {
            topics.insert(name.to_string());
            for (_, heading) in headings(&contents(source)) {
                topics.insert(format!("{name}#{heading}"));
            }
        }
        for (_, heading) in headings(include_str!("../../../resources/help/tts.md")) {
            topics.insert(format!("tts#{heading}"));
        }
        for key in &topics {
            let entry = &CATALOG[key.as_str()];
            assert!(
                !entry.description.is_empty() && !entry.keywords.is_empty(),
                "{key}"
            );
            for alias in entry.aliases.split_whitespace() {
                assert_eq!(resolve(alias), key);
            }
        }
        for key in CATALOG.keys() {
            assert!(topics.contains(*key), "{key}");
        }
    }

    #[test]
    fn plugin_sections_can_supply_their_own_summary() {
        let index = HelpIndex::new([(
            "demo",
            "# Example\n\nFind hidden doors.\n## Route\nFollow a trail.",
        )]);
        assert_eq!(index.description("demo"), "Find hidden doors.");
        assert_eq!(index.description("demo#Route"), "Follow a trail.");
    }

    #[test]
    fn search_understands_commands_and_related_terms() {
        let index = HelpIndex::load();
        for (query, first) in [
            ("split screen vertically", "worlds#World panes"),
            ("stash unfinished command", "widgets#Input stack"),
            ("old chat logs", "logging#Restore previous output"),
            ("player names", "widgets#Recent word completion"),
            ("reverse search", "history#Search with Ctrl-R"),
            (
                "mute movement animations",
                "widgets#Accessibility and motion",
            ),
            ("notify mentions", "widgets#Watch list"),
            ("restore_output", "logging#Restore previous output"),
            ("/vsplit", "worlds#World panes"),
            ("copy previous output", "widgets#Output recall"),
            ("store draft", "widgets#Input stack"),
            ("Ctrl-R", "history#Search with Ctrl-R"),
            ("simpleedit", "widgets#MCP SimpleEdit"),
            ("mcp", "mcp"),
            ("mcp.register", "mcp"),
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
