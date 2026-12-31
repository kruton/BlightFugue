use super::{Focus, Model, Picker};
use crate::{
    session::Session,
    ui::{command::handle_input, input::Input},
};
use molerat::Molerat;
use std::sync::Arc;

pub(super) struct Bridge {
    tree: Molerat<Input>,
    alerts: crate::ui::status::Announcements,
}

impl Bridge {
    pub fn new() -> Self {
        Self {
            alerts: Default::default(),
            tree: Molerat::new_atspi("BlightFugue"),
        }
    }

    pub fn publish(&mut self, model: &Model) {
        self.tree.publish(|ui| {
            if let Some(list) = &model.picker {
                if let Some(controls) = &list.controls {
                    ui.text("dialog-title", &list.title);
                    for (i, c) in controls.iter().enumerate() {
                        let key = format!("control-{i}");
                        let item = list.items.get(i).unwrap_or(&c.label);
                        let node = match c.kind.as_str() {
                            "input" | "password" | "textarea" => {
                                ui.text_input(key, &c.label, &c.value)
                            }
                            "checkbox" => ui.checkbox(key, &c.label, c.value == "true"),
                            "button" => ui.button(key, &c.label),
                            _ if c.enabled => ui.button(key, item),
                            _ => {
                                ui.text(key, item);
                                continue;
                            }
                        };
                        let focus = list.clone();
                        let click = list.clone();
                        node.disabled(!c.enabled)
                            .focused(list.selected == Some(i))
                            .on_focus(move || action(&focus, i, false))
                            .on_click(move || action(&click, i, true));
                    }
                    return;
                }
                ui.text_input("filter", "Filter", list.query.clone())
                    .focused(model.focus() == Focus::Filter);
                ui.list_box("picker", format!("{} {}", list.title, list.scope), |ui| {
                    for (index, label) in list.items.iter().enumerate() {
                        let focus = Arc::clone(list);
                        let click = Arc::clone(list);
                        ui.list_box_option(format!("option-{index}"), label)
                            .selected(list.selected == Some(index))
                            .focused(model.focus() == Focus::Option(index))
                            .on_focus(move || action(&focus, index, false))
                            .on_click(move || action(&click, index, true));
                    }
                })
                .description(list.help.clone());
                if list.items.is_empty() {
                    ui.status("empty", "No match");
                }
                return;
            }

            if model.panes.len() > 1 {
                for pane in &model.panes {
                    let state = if pane.focused {
                        "Focused pane"
                    } else {
                        "Background pane"
                    };
                    let prompt = super::render::plain(&pane.prompt);
                    ui.text(
                        format!("pane-{}", pane.view.id),
                        format!("{state} {}. {}. Prompt {prompt}", pane.label, pane.latest),
                    );
                }
            }
            for (label, gauge) in &model.gauges {
                ui.progress(
                    format!("progress-{label}"),
                    label,
                    gauge.value.into(),
                    0.,
                    gauge.maximum.into(),
                );
            }
            use molerat::accesskit::Role;

            for (r, row) in model.status.rows.iter().enumerate() {
                for item in row.iter().filter(|i| !i.key.is_empty()) {
                    let key = format!("status-{r}-{}", item.key);
                    let a = &item.accessibility;
                    let role = match a["role"].as_str() {
                        Some("meter") => Role::Meter,
                        Some("progress") => Role::ProgressIndicator,
                        Some("alert") => Role::Alert,
                        Some("status") => Role::Status,
                        _ => Role::Label,
                    };
                    let mut desc = a["description"].as_str().unwrap_or("").to_string();
                    if item.severity != "normal" {
                        desc = format!("{} {}", item.severity, desc)
                    }
                    let node = ui
                        .node(key.clone(), role)
                        .label(item.label.clone())
                        .value(item.value.clone())
                        .description(desc);
                    if let (Some(value), Some(max)) = (a["value"].as_f64(), a["maximum"].as_f64()) {
                        node.numeric_range(a["minimum"].as_f64().unwrap_or(0.), max)
                            .numeric_value(value);
                    }
                }
            }
            for (key, text, urgent) in self.alerts.changes(&model.status) {
                if urgent {
                    ui.alert(format!("announce-{key}"), text);
                } else {
                    ui.status(format!("announce-{key}"), text);
                }
            }
            if !model.history.is_empty() {
                let index = if model.scroll.active {
                    model.scroll.pos.min(model.history.len() - 1)
                } else {
                    model.history.len() - 1
                };
                ui.status("output", model.history.get(index).clean_line());
            }
            ui.text("prompt", model.prompt.clean_line());
            ui.text_input("command", "Command", super::render::plain(&model.input.0))
                .focused(true);
        });
    }

    pub fn dispatch(&mut self, session: &Session) -> anyhow::Result<()> {
        for action in self.tree.messages() {
            handle_input(session, action)?;
        }
        Ok(())
    }
}

fn action(picker: &Arc<Picker>, index: usize, activate: bool) -> Input {
    Input::PickerAction {
        picker: Arc::clone(picker),
        index,
        activate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use molerat::accesskit::{Action, ActionRequest, Role, TreeId};

    #[test]
    fn selected_option_has_focus_and_dispatches_click() {
        let mut bridge = Bridge {
            alerts: Default::default(),
            tree: Molerat::new("test"),
        };
        let mut model = Model::new(crate::ui::History::for_tab(1), Default::default());
        model.picker = Some(super::super::tests::sample());
        bridge.publish(&model);
        let update = bridge.tree.last_update().unwrap();
        let id = update.focus;
        let (_, node) = update.nodes.iter().find(|(key, _)| *key == id).unwrap();
        assert_eq!(node.role(), Role::ListBoxOption);
        assert_eq!(node.label(), Some("cancel"));
        assert_eq!(node.is_selected(), Some(true));
        assert!(bridge.tree.handle_action(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node: id,
            data: None
        }));
        assert!(matches!(
            bridge.tree.messages().next(),
            Some(Input::PickerAction {
                index: 1,
                activate: true,
                ..
            })
        ));
        model.picker = None;
        bridge.publish(&model);
        let update = bridge.tree.last_update().unwrap();
        assert!(update
            .nodes
            .iter()
            .any(|(id, node)| *id == update.focus && node.role() == Role::TextInput));
    }
}
