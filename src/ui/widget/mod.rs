use super::{history::History, scroll_data::ScrollData, top_area::TopArea};
use crate::model::{Line, Settings};
use crate::tabs::TabInfo;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

mod document;
pub(crate) use document::Document;
mod render;
mod screen;
mod selection;
pub(super) use render::{tail_start, MouseTargets, PopupKind};
pub use screen::WidgetScreen;
#[cfg(all(feature = "accessibility", target_os = "linux"))]
mod accessibility;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Control {
    pub(crate) document: Option<Document>,
    pub moo: bool,
    pub kind: String,
    pub join: bool,
    pub label: String,
    pub value: String,
    pub cursor: Option<usize>,
    pub enabled: bool,
}
impl mlua::FromLua for Control {
    fn from_lua(value: mlua::Value, lua: &mlua::Lua) -> mlua::Result<Self> {
        let t = mlua::Table::from_lua(value, lua)?;
        Ok(Self {
            document: t
                .get::<Option<mlua::AnyUserData>>("document")?
                .map(|ud| ud.borrow::<Document>().map(|d| d.clone()))
                .transpose()?,
            moo: t.get::<Option<bool>>("moo")?.unwrap_or_default(),
            kind: t.get("kind")?,
            join: t.get("join")?,
            label: t.get("label")?,
            value: t.get("value")?,
            cursor: t.get("cursor")?,
            enabled: t.get("enabled")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picker {
    pub controls: Option<Vec<Control>>,
    pub width: Option<u16>,
    pub title: String,
    pub scope: String,
    pub query: String,
    pub items: Vec<String>,
    pub selected: Option<usize>,
    pub help: String,
}

impl mlua::FromLua for Picker {
    fn from_lua(value: mlua::Value, lua: &mlua::Lua) -> mlua::Result<Self> {
        let table = mlua::Table::from_lua(value, lua)?;
        let items: Vec<String> = table.get("items")?;
        let selected = table
            .get::<usize>("selected")?
            .checked_sub(1)
            .filter(|&i| i < items.len());
        Ok(Self {
            controls: table.get("controls")?,
            width: table.get("width")?,
            title: table.get("title")?,
            query: table.get("query")?,
            scope: table.get("scope")?,
            help: table.get("help")?,
            items,
            selected,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gauge {
    pub value: u32,
    pub maximum: u32,
}

#[derive(Debug, PartialEq, Eq)]
enum Focus {
    Command,
    Filter,
    Option(usize),
}

#[derive(Clone, Default)]
struct Options {
    animations: bool,
    reduce_motion: bool,
    high_contrast: bool,
    hide_topbar: bool,
    #[cfg(all(feature = "accessibility", target_os = "linux"))]
    accessibility: bool,
}
impl Options {
    fn read(settings: &Settings) -> anyhow::Result<Self> {
        use crate::model::*;
        Ok(Self {
            animations: settings.get(ANIMATIONS)?,
            reduce_motion: settings.get(REDUCE_MOTION)?,
            high_contrast: settings.get(HIGH_CONTRAST)?,
            hide_topbar: settings.get(HIDE_TOPBAR)?,
            #[cfg(all(feature = "accessibility", target_os = "linux"))]
            accessibility: settings.get(ACCESSIBILITY)?,
        })
    }
    fn motion(&self) -> bool {
        cfg!(feature = "animations")
            && self.animations
            && !self.reduce_motion
            && !self.high_contrast
    }
}

#[derive(Default)]
pub(crate) struct Suggestion {
    pub text: String,
    pub highlights: Vec<usize>,
}

struct Pane {
    view: crate::ui::panes::View,
    label: String,
    prompt: String,
    focused: bool,
    #[cfg(all(feature = "accessibility", target_os = "linux"))]
    latest: String,
    page: Vec<render::PageLine>,
}

struct Model {
    panes: Vec<Pane>,
    dividers: Vec<crate::ui::panes::Divider>,
    options: Options,
    history: History,
    scroll: ScrollData,
    input: (String, usize),
    suggestions: Arc<[Suggestion]>,
    selected_suggestion: Option<usize>,
    prompt: Line,
    picker: Option<Arc<Picker>>,
    gauges: BTreeMap<String, Gauge>,
    worlds: String,
    host: String,
    tags: BTreeSet<String>,
    show_tags: bool,
    tabs: Vec<TabInfo>,
    top: TopArea,
    status: super::status::Bar,
}

impl Model {
    fn new(history: History, options: Options) -> Self {
        Self {
            panes: vec![],
            dividers: vec![],
            options,
            history,
            scroll: ScrollData::new(),
            input: Default::default(),
            suggestions: Arc::default(),
            selected_suggestion: None,
            prompt: Line::from(""),
            picker: None,
            gauges: BTreeMap::new(),
            worlds: String::new(),
            host: String::new(),
            tags: BTreeSet::new(),
            show_tags: false,
            tabs: Vec::new(),
            top: TopArea::new_default(),
            status: crate::ui::status::Bar {
                rows: vec![vec![]],
                ..Default::default()
            },
        }
    }

    fn focus(&self) -> Focus {
        match &self.picker {
            None => Focus::Command,
            Some(picker) => picker.selected.map_or(Focus::Filter, Focus::Option),
        }
    }
}
