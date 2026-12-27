use crate::session::{WorldManager, CONSOLE};
use ansi_to_tui::IntoText;
use anyhow::{ensure, Result};
use chrono::{Local, Timelike};
use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashMap, time::Duration};

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Layout {
    pub rows: Vec<Vec<Value>>,
    #[serde(default)]
    pub hidden: bool,
}
#[derive(Default)]
pub struct State {
    pub layout: Option<Layout>,
    pub values: HashMap<String, Value>,
    pub more: usize,
}

pub fn defaults() -> Layout {
    Layout {
        rows: vec![vec![
            serde_json::json!({"field":"more","padding":1,"fg":"#ffce85","bg":"#483424","bold":true}),
            serde_json::json!({"field":"world","compact":true,"padding":1,"fg":"#58deca","bg":"#183e48","bold":true}),
            serde_json::json!({"field":"tab","fg":"#ceddee"}),
            serde_json::json!({"field":"read","align":"right"}),
            serde_json::json!({"field":"active","align":"right","fg":"#ffce85","bold":true}),
            serde_json::json!({"field":"log","align":"right","fg":"#83e6aa"}),
            serde_json::json!({"field":"mail","align":"right"}),
            serde_json::json!({"field":"insert","align":"right"}),
            serde_json::json!({"field":"kbnum","align":"right"}),
            serde_json::json!({"field":"clock","align":"right","fg":"#bdc1ff","bold":true}),
        ]],
        hidden: false,
    }
}

fn color(v: &Value) -> Result<Color> {
    if let Some(n) = v.as_u64() {
        return Ok(Color::Indexed(n.try_into()?));
    }
    let s = v.as_str().unwrap_or("");
    ensure!(s.is_ascii(), "expected ASCII color name or hex");
    s.parse()
        .map_err(|_| anyhow::anyhow!("invalid status color {s}"))
}
fn style(v: &Value) -> Result<Style> {
    let mut style = Style::default();
    if let Some(c) = v.get("fg") {
        style = style.fg(color(c)?)
    }
    if let Some(c) = v.get("bg") {
        style = style.bg(color(c)?)
    }
    for (key, m) in [
        ("bold", Modifier::BOLD),
        ("dim", Modifier::DIM),
        ("italic", Modifier::ITALIC),
        ("underline", Modifier::UNDERLINED),
        ("reverse", Modifier::REVERSED),
        ("crossed_out", Modifier::CROSSED_OUT),
    ] {
        if v[key] == true {
            style = style.add_modifier(m)
        }
    }
    Ok(style)
}
pub fn validate(v: &Value) -> Result<()> {
    ensure!(v.is_object(), "expected a status field");
    style(v)?;
    for k in ["width", "padding"] {
        if let Some(n) = v.get(k) {
            ensure!(n.as_u64().is_some_and(|n| n <= 4096), "invalid {k}")
        }
    }
    if let Some(a) = v.get("align") {
        ensure!(a == "left" || a == "right", "expected left or right")
    }
    if let Some(f) = v.get("format") {
        let f = f
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("expected clock format"))?;
        use std::fmt::Write;
        ensure!(
            write!(String::new(), "{}", Local::now().format(f)).is_ok(),
            "invalid clock format"
        );
    }
    if let Some(spans) = v.get("spans") {
        for span in spans
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("expected spans array"))?
        {
            ensure!(span["text"].is_string(), "span requires text");
            style(span)?;
        }
    }
    if let Some(sev) = v.get("severity") {
        ensure!(
            matches!(
                sev.as_str(),
                Some("normal" | "success" | "informational" | "warning" | "critical")
            ),
            "unknown severity"
        )
    }
    if let Some(a) = v.get("accessibility") {
        ensure!(a.is_object(), "expected accessibility metadata");
        ensure!(
            matches!(
                a["announce"].as_str(),
                None | Some("off" | "polite" | "assertive")
            ),
            "unknown announcement policy"
        );
        ensure!(
            matches!(
                a["role"].as_str(),
                None | Some("text" | "status" | "alert" | "meter" | "progress")
            ),
            "unknown role"
        );
        if matches!(a["role"].as_str(), Some("meter" | "progress")) {
            let lo = a["minimum"].as_f64().unwrap_or(0.);
            ensure!(
                a["maximum"]
                    .as_f64()
                    .zip(a["value"].as_f64())
                    .is_some_and(|(hi, x)| lo < hi && (lo..=hi).contains(&x)),
                "invalid status range"
            );
        }
    }
    Ok(())
}
impl Layout {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1..=5).contains(&self.rows.len()),
            "expected one to five rows"
        );
        for row in &self.rows {
            let mut names = std::collections::HashSet::new();
            for field in row.iter().filter_map(|v| v["field"].as_str()) {
                ensure!(names.insert(field), "duplicate field {field} in row");
            }
        }
        for v in self.rows.iter().flatten() {
            ensure!(
                v["field"].as_str().is_some_and(|s| !s.is_empty()) || v["text"].is_string(),
                "expected field or literal text"
            );
            validate(v)?;
        }
        Ok(())
    }
    pub fn height(&self) -> usize {
        if self.hidden {
            0
        } else {
            self.rows.len()
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Item {
    pub key: String,
    pub label: String,
    pub value: String,
    pub severity: String,
    pub accessibility: Value,
    spans: Vec<Span<'static>>,
    width: Option<usize>,
    right: bool,
}
impl Item {
    pub fn spoken(&self) -> String {
        let mut s = format!("{} {}", self.label, self.value);
        if let Some(max) = self.accessibility["maximum"].as_f64() {
            s.push_str(&format!(" of {max}"))
        }
        if self.severity != "normal" {
            s.push_str(&format!(", {}", self.severity))
        }
        s
    }
    fn from(field: &Value, data: &Value) -> Option<Self> {
        let key = field["field"].as_str().unwrap_or("");
        let severity = data["severity"]
            .as_str()
            .or(field["severity"].as_str())
            .unwrap_or("normal");
        let base = match severity {
            "critical" => Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
            "warning" => Style::new().fg(Color::Yellow),
            "success" => Style::new().fg(Color::Green),
            "informational" => Style::new().fg(Color::Cyan),
            _ => Style::default(),
        }
        .patch(style(field).ok()?)
        .patch(style(data).ok()?);
        let mut spans = Vec::new();
        let parts = data["spans"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(std::slice::from_ref(data));
        for part in parts {
            let raw = part.as_str().or(part["text"].as_str()).unwrap_or("");
            let style = base.patch(style(part).ok()?);
            for line in raw.as_bytes().into_text().ok()?.lines {
                for span in line.spans {
                    spans.push(Span::styled(
                        span.content.replace(char::is_control, " "),
                        style.patch(span.style),
                    ));
                }
            }
        }
        let text: String = spans.iter().map(|s| s.content.as_ref()).collect();
        if text.is_empty() {
            return None;
        }
        if matches!(severity, "warning" | "critical") {
            spans.insert(
                0,
                Span::styled(if severity == "critical" { "!! " } else { "! " }, base),
            );
        }
        let padding = field["padding"].as_u64().unwrap_or(0) as usize;
        if padding > 0 {
            spans.insert(0, Span::styled(" ".repeat(padding), base));
            spans.push(Span::styled(" ".repeat(padding), base))
        }
        let a = data
            .get("accessibility")
            .unwrap_or(&field["accessibility"])
            .clone();
        let value = match &a["value"] {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => text,
        };
        Some(Self {
            key: key.into(),
            label: a["label"].as_str().unwrap_or(key).into(),
            value,
            severity: severity.into(),
            accessibility: a,
            spans,
            width: field["width"].as_u64().map(|n| n as usize),
            right: field["align"] == "right",
        })
    }
    fn size(&self) -> usize {
        self.width
            .unwrap_or_else(|| self.spans.iter().map(Span::width).sum())
    }
    fn append(&self, out: &mut Vec<Span<'static>>, width: usize, contrast: bool) {
        let mut left = width;
        for span in &self.spans {
            let mut s = String::new();
            for c in span.content.chars() {
                let w = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
                if w > left {
                    break;
                }
                left -= w;
                s.push(c);
            }
            let clipped = s.len() != span.content.len();
            out.push(Span::styled(
                s,
                if contrast {
                    Style::new().fg(Color::White).bg(Color::Black).add_modifier(
                        span.style.add_modifier
                            & (Modifier::BOLD | Modifier::UNDERLINED | Modifier::REVERSED),
                    )
                } else {
                    span.style
                },
            ));
            if clipped || left == 0 {
                break;
            }
        }
        if left > 0 {
            out.push(Span::raw(" ".repeat(left)))
        }
    }
}

#[derive(Default, Clone, Debug)]
pub struct Bar {
    pub rows: Vec<Vec<Item>>,
    pub deadline: Option<std::time::Instant>,
}
#[derive(Default)]
pub struct Announcements(HashMap<String, String>);

impl Announcements {
    pub fn changes(&mut self, bar: &Bar) -> Vec<(String, String, bool)> {
        let mut next = HashMap::new();
        let mut messages = Vec::new();
        for (row, items) in bar.rows.iter().enumerate() {
            for item in items {
                if item.key.is_empty() || item.key == "clock" {
                    continue;
                }
                let urgent = match item.accessibility["announce"].as_str() {
                    Some("polite") => false,
                    Some("assertive") => true,
                    _ => continue,
                };
                let key = format!("{row}-{}", item.key);
                let spoken = item.spoken();
                let token = if matches!(item.severity.as_str(), "critical" | "warning") {
                    item.severity.clone()
                } else {
                    spoken.clone()
                };
                if self.0.get(&key) != Some(&token) {
                    messages.push((key.clone(), spoken, urgent))
                }
                next.insert(key, token);
            }
        }
        self.0 = next;
        messages
    }
}

impl Bar {
    pub fn delay(&self) -> Option<Duration> {
        self.deadline
            .map(|d| d.saturating_duration_since(std::time::Instant::now()))
    }
    pub fn line(&self, index: usize, width: u16, contrast: bool) -> Line<'static> {
        let mut items: Vec<_> = self.rows[index].iter().collect();
        let width = width as usize;
        let total = |items: &[&Item]| {
            items.iter().map(|i| i.size()).sum::<usize>() + items.len().saturating_sub(1) * 2
        };
        while items.len() > 1 && total(&items) > width {
            let Some(i) = items
                .iter()
                .rposition(|i| i.key != "world" && i.key != "clock")
                .or_else(|| items.iter().rposition(|i| i.key != "world"))
            else {
                break;
            };
            items.remove(i);
        }
        let gap = width.saturating_sub(total(&items));
        items.sort_by_key(|i| i.right);
        let mut right = false;
        let mut spans = vec![];
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                spans.push(Span::raw("  "))
            }
            if !right && item.right {
                right = true;
                spans.push(Span::raw(" ".repeat(gap)))
            }
            item.append(&mut spans, item.size().min(width), contrast);
        }
        Line::from(spans)
    }
}

impl WorldManager {
    pub fn reserved_rows(&self, name: &str, settings: &crate::model::Settings) -> usize {
        use super::top_area::{row_names, TopRowBody};
        use crate::model::*;
        let enabled = |key| settings.get(key).unwrap_or(false);
        let w = &self.worlds[name];
        let widget = enabled(WIDGET_MODE);
        let hidden = enabled(HIDE_TOPBAR);
        let mut rows = 2 + self.layout(name).height();
        for row in w.top_area.rows() {
            if widget {
                if row.visible
                    && !(hidden && row.name == row_names::HOST_STATUS)
                    && matches!(row.body, TopRowBody::Text(_) | TopRowBody::Empty)
                {
                    rows += 1
                }
            } else if row.name == row_names::TAB_INDICATOR {
                if enabled(TAB_INDICATOR_VISIBLE)
                    && (!enabled(TAB_INDICATOR_INLINE) || hidden)
                    && w.tab_set.lock().unwrap().list().len() > 1
                {
                    rows += 1
                }
            } else if row.name == row_names::HOST_STATUS {
                rows += usize::from(!hidden)
            } else {
                rows += usize::from(row.visible)
            }
        }
        rows + if widget { w.gauges.len() } else { 1 }
    }

    pub fn layout(&self, name: &str) -> Layout {
        self.worlds[name]
            .status
            .layout
            .as_ref()
            .or(self.status.layout.as_ref())
            .cloned()
            .unwrap_or_else(defaults)
    }
    pub fn bar(&self, name: &str, more: usize) -> Bar {
        self.resolve_bar(name, more, self.layout(name))
    }

    pub fn describe_status(&self, name: &str) -> String {
        let mut layout = self.layout(name);
        layout.hidden = false;
        self.resolve_bar(name, self.worlds[name].status.more, layout)
            .rows
            .iter()
            .flatten()
            .filter(|i| !i.key.is_empty())
            .map(Item::spoken)
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn resolve_bar(&self, name: &str, more: usize, layout: Layout) -> Bar {
        let mut bar = Bar::default();
        if layout.hidden {
            return bar;
        }
        let w = &self.worlds[name];
        let (host, port, connected) = {
            let c = w.connection.lock().unwrap();
            (c.host.clone(), c.port, c.connected())
        };
        let state = if name == CONSOLE {
            ""
        } else if w.connecting {
            "connecting"
        } else if w.retry_pending {
            "retrying"
        } else if connected {
            "connected"
        } else {
            "disconnected"
        };
        let label = if name == CONSOLE { "console" } else { name };
        let now = Local::now();
        let tabs = w.tab_set.lock().unwrap().list();
        for row in layout.rows {
            let mut items = vec![];
            for field in row {
                let key = field["field"].as_str().unwrap_or("");
                let compact = field["compact"] == true;
                let text = match key {
                    "world" if compact && name == CONSOLE => "(no world)".into(),
                    "world" if compact && !connected => format!("!{label}"),
                    "world" if compact => label.to_owned(),
                    "" => field["text"].as_str().unwrap_or("").to_owned(),
                    "world" if matches!(state, "" | "connected") => format!("[{label}]"),
                    "world" => format!("[{label} {state}]"),
                    "connection" => state.into(),
                    "port" if port > 0 => port.to_string(),
                    "host" => host.clone(),
                    "tags" => {
                        let mut tags = w.tags.iter().cloned().collect::<Vec<_>>();
                        tags.sort();
                        tags.join(" ")
                    }
                    "tab" if tabs.len() > 1 => tabs
                        .iter()
                        .find(|t| t.active)
                        .map(|t| t.label.clone())
                        .unwrap_or_default(),
                    "tabs" => super::top_area::format_tabs_segment(&tabs).0,
                    "worlds" => self
                        .order
                        .iter()
                        .map(|s| if s == CONSOLE { "console" } else { s })
                        .collect::<Vec<_>>()
                        .join(" "),
                    "more" if more > 0 => format!("More {more}"),
                    "log" if w.logger.lock().unwrap().is_logging() => "Log".into(),
                    "active" | "unread" => {
                        let mut n = 0;
                        for (other, world) in &self.worlds {
                            let unread = world
                                .tab_set
                                .lock()
                                .unwrap()
                                .activity
                                .lock()
                                .unwrap()
                                .unread();
                            if key == "active" {
                                n += usize::from(
                                    other != name && (unread > 0 || world.unread_prompt),
                                )
                            } else {
                                n += unread
                            }
                        }
                        if n == 0 {
                            continue;
                        }
                        if key == "active" {
                            format!("Active {n}")
                        } else {
                            format!("Unread {n}")
                        }
                    }
                    "clock" => {
                        let fmt = field["format"].as_str().unwrap_or("%H:%M");
                        let seconds = if fmt.contains(['S', 's', 'T', 'r', 'X', 'c', 'f', '+']) {
                            1
                        } else {
                            60 - now.second()
                        };
                        let deadline = std::time::Instant::now()
                            + Duration::from_millis(
                                (seconds * 1000 - now.timestamp_subsec_millis()) as u64,
                            );
                        bar.deadline = Some(bar.deadline.map_or(deadline, |old| old.min(deadline)));
                        now.format(fmt).to_string()
                    }
                    "tab" | "log" | "more" | "port" => continue,
                    _ => {
                        if let Some(item) = w
                            .status
                            .values
                            .get(key)
                            .or(self.status.values.get(key))
                            .and_then(|v| Item::from(&field, v))
                        {
                            items.push(item)
                        }
                        continue;
                    }
                };
                if let Some(item) = Item::from(&field, &Value::String(text)) {
                    items.push(item)
                }
            }
            bar.rows.push(items)
        }
        bar
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn styles_and_semantics_survive_visual_truncation() {
        let data = json!({"spans":[{"text":"界","fg":"#ff8811"},{"text":"\x1b[31m80\x1b[0m"}],"severity":"critical","accessibility":{"label":"Health","role":"meter","maximum":400,"value":80}});
        validate(&data).unwrap();
        let item = Item::from(&json!({"field":"hp","width":6}), &data).unwrap();
        assert_eq!(item.spoken(), "Health 80 of 400, critical");
        let bar = Bar {
            rows: vec![vec![item]],
            deadline: None,
        };
        let line = bar.line(0, 8, false);
        assert_eq!(line.to_string(), "!! 界8");
        assert_eq!(line.spans[1].style.fg, Some(Color::Rgb(255, 136, 17)));
        assert_eq!(line.spans[2].style.fg, Some(Color::Red));
        assert_eq!(bar.line(0, 4, true).spans[0].style.fg, Some(Color::White));
    }
    #[test]
    fn clock_is_right_aligned_and_only_wakes_when_visible() {
        let mut wm = WorldManager::new(None);
        let bar = wm.bar(CONSOLE, 3);
        assert!(bar.delay().unwrap() <= Duration::from_secs(60));
        assert_eq!(bar.rows.len(), 1);
        let line = bar.line(0, 80, false);
        assert_eq!(line.width(), 80);
        assert!(line.to_string().starts_with(" More 3    (no world) "));
        assert!(line
            .to_string()
            .ends_with(&bar.rows[0].last().unwrap().value));
        assert_eq!(bar.line(0, 6, false).to_string(), " (no w");
        let idle = wm.bar(CONSOLE, 0);
        assert!(idle
            .line(0, 80, false)
            .to_string()
            .starts_with(" (no world) "));
        wm.ensure_world("other", None);
        wm.worlds.get_mut("other").unwrap().unread_prompt = true;
        let active = wm.bar(CONSOLE, 0).line(0, 80, false).to_string();
        assert!(active[60..].contains("Active 1"));
        assert!(wm
            .bar("other", 0)
            .line(0, 80, false)
            .to_string()
            .starts_with(" !other "));
        for width in 1..=120 {
            assert!(bar.line(0, width, false).width() <= width as usize);
        }
        wm.status.layout = Some(Layout {
            hidden: true,
            ..defaults()
        });
        let hidden = wm.bar(CONSOLE, 0);
        assert!(hidden.rows.is_empty() && hidden.delay().is_none());
    }
    #[test]
    fn alerts_only_repeat_after_recovery_and_clocks_stay_silent() {
        let mut a = Announcements::default();
        let mut wm = WorldManager::new(None);
        wm.status.layout = Some(Layout {
            rows: vec![vec![
                json!({"field":"hp"}),
                json!({"field":"clock","accessibility":{"announce":"polite"}}),
            ]],
            hidden: false,
        });
        for (severity, hp, expected) in [
            ("critical", "8", 1),
            ("critical", "7", 0),
            ("normal", "50", 1),
            ("critical", "9", 1),
        ] {
            wm.status.values.insert(
                "hp".into(),
                json!({"text":hp,"severity":severity,"accessibility":{"announce":"assertive"}}),
            );
            let changes = a.changes(&wm.bar(CONSOLE, 0));
            assert_eq!(changes.len(), expected);
            assert!(changes.iter().all(|(_, _, urgent)| *urgent));
        }
    }
    #[test]
    fn invalid_layouts_are_rejected() {
        assert!(Layout {
            rows: vec![vec![]; 6],
            hidden: false
        }
        .validate()
        .is_err());
        for data in [
            json!({"fg":"invalid"}),
            json!({"format":"%Q"}),
            json!({"accessibility":{"role":"meter","maximum":1,"value":2}}),
        ] {
            assert!(validate(&data).is_err());
        }
    }
}
