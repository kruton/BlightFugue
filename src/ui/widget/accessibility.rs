use super::{Focus, Model, Picker};
use crate::{
    session::Session,
    ui::{command::handle_input, input::Input},
};
use molerat::Molerat;
use std::sync::Arc;

pub(super) struct Bridge {
    tree: Molerat<Input>,
}

impl Bridge {
    pub fn new() -> Self {
        Self {
            tree: Molerat::new_atspi("Blightmud"),
        }
    }

    pub fn publish(&mut self, model: &Model) {
        self.tree.publish(|ui| {
            if let Some(list) = &model.picker {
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
            ui.status("worlds", &model.worlds);
            for (label, gauge) in &model.gauges {
                ui.progress(
                    format!("progress-{label}"),
                    label,
                    gauge.value.into(),
                    0.,
                    gauge.maximum.into(),
                );
            }
            for (i, line) in model.status.iter().enumerate() {
                if let Some(line) = line {
                    ui.text(format!("status-{i}"), super::render::plain(line));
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
