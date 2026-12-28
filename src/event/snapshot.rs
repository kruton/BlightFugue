use super::*;
use crate::{io::SaveData, session::CONSOLE, ui::panes::Layout};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, fs};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshot_round_trip_preserves_drafts_output_and_layout() {
        let (tx, _reader) = channel();
        let (timer, _) = channel();
        let session = crate::session::SessionBuilder::new()
            .main_writer(tx)
            .timer_writer(timer)
            .screen_dimensions((80, 24))
            .build();
        let mut handler = EventHandler::from(&session);
        {
            let mut wm = session.world_manager.lock().unwrap();
            wm.ensure_world("away", None);
            let w = wm.worlds.get_mut("away").unwrap();
            w.definition = Some(Connection::new("localhost", 1234, false, true));
            w.draft.as_mut().unwrap().set("halfway".into());
            w.remember(&Line::from("a recent line"));
            wm.panes
                .split(
                    CONSOLE,
                    "away",
                    true,
                    ratatui::layout::Rect::new(0, 0, 80, 21),
                )
                .unwrap();
        }
        let bytes = serde_json::to_vec(&handler.capture()).unwrap();
        {
            let mut wm = session.world_manager.lock().unwrap();
            wm.worlds.remove("away");
            wm.order.retain(|w| w == CONSOLE);
        }
        let snap = serde_json::from_slice(&bytes).unwrap();
        assert!(handler.install(snap).unwrap().is_empty());
        let wm = session.world_manager.lock().unwrap();
        let w = &wm.worlds["away"];
        assert_eq!(w.draft.as_ref().unwrap().get_buffer(), "halfway");
        assert_eq!(w.recent[0].text, "a recent line");
        assert_eq!(
            wm.panes
                .geometry(ratatui::layout::Rect::new(0, 0, 80, 21), CONSOLE)
                .0
                .len(),
            2
        );
    }
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    active: String,
    layout: Layout,
    worlds: Vec<Buffer>,
}
#[derive(Serialize, Deserialize)]
struct Buffer {
    key: String,
    saved: Option<String>,
    host: String,
    port: u16,
    tls: bool,
    verify: bool,
    online: bool,
    draft: Option<(String, usize)>,
    history: Vec<(i64, String)>,
}

impl EventHandler {
    fn capture(&self) -> Snapshot {
        let active = self.session.command_buffer.lock().unwrap();
        let wm = self.session.world_manager.lock().unwrap();
        let mut worlds = vec![];
        for key in &wm.order {
            let w = &wm.worlds[key];
            let Some(def) = &w.definition else { continue };
            let draft = if key == &wm.active_world {
                Some(&*active)
            } else {
                w.draft.as_ref()
            };
            worlds.push(Buffer {
                key: key.clone(),
                saved: def.name.clone(),
                host: def.host.clone(),
                port: def.port,
                tls: def.tls,
                verify: def.verify_cert,
                online: w.connecting || w.retry_pending || w.connection.lock().unwrap().connected(),
                draft: draft
                    .filter(|d| d.get_mask().is_empty() && !d.get_buffer().is_empty())
                    .map(|d| (d.get_buffer(), d.get_pos())),
                history: w
                    .recent
                    .iter()
                    .skip(w.recent.len().saturating_sub(200))
                    .map(|l| (l.time, l.text.clone()))
                    .collect(),
            });
        }
        Snapshot {
            active: wm.active_world.clone(),
            layout: wm.panes.clone(),
            worlds,
        }
    }

    fn install(&mut self, snapshot: Snapshot) -> Result<Vec<Connection>> {
        let mut wm = self.session.world_manager.lock().unwrap();
        ensure!(
            wm.worlds.len() == 1,
            "Restore from a fresh console before opening worlds"
        );
        let saved = crate::model::Servers::load();
        let mut names = HashSet::from([CONSOLE.to_string()]);
        let mut entries = vec![];
        for b in snapshot.worlds {
            ensure!(names.insert(b.key.clone()), "Duplicate world");
            let def = if let Some(name) = &b.saved {
                let mut def = saved
                    .get(name)
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("Missing saved world {name}"))?;
                def.name = Some(name.clone());
                def
            } else {
                Connection::new(&b.host, b.port, b.tls, b.verify)
            };
            entries.push((b, def));
        }
        ensure!(
            snapshot.layout.valid(&names, &snapshot.active),
            "Invalid pane layout"
        );
        let mut connect = vec![];
        for (b, def) in entries {
            wm.ensure_world(&b.key, self.session._codec);
            let w = wm.worlds.get_mut(&b.key).unwrap();
            w.options = def.options.clone();
            w.definition = Some(def.clone());
            if let (Some(d), Some((text, pos))) = (&mut w.draft, b.draft) {
                d.set(text);
                d.set_pos(pos);
            }
            w.restored_output = !b.history.is_empty();
            for (time, text) in b.history {
                let line = Line::from(text);
                w.remember(&line);
                if let Some(last) = w.recent.back_mut() {
                    last.time = time;
                }
                if let Some(history) = w.tab_set.lock().unwrap().background_history() {
                    history.append_line(line);
                }
            }
            if b.online {
                connect.push(def);
            }
        }
        wm.panes = snapshot.layout;
        Ok(connect)
    }

    pub fn snapshot(&mut self, op: &str, screen: &mut Box<dyn UserInterface>) -> Result<()> {
        let path = crate::DATA_DIR.join("session.json");
        match op {
            "save" => {
                let data = serde_json::to_vec(&self.capture())?;
                fs::create_dir_all(&*crate::DATA_DIR)?;
                let tmp = path.with_extension("tmp");
                let mut options = fs::OpenOptions::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                }
                use std::io::Write;
                options
                    .create_new(true)
                    .write(true)
                    .open(&tmp)?
                    .write_all(&data)?;
                fs::rename(tmp, path)?;
                screen.print_info("Session saved");
            }
            "clear" => {
                if path.exists() {
                    fs::remove_file(path)?;
                }
                screen.print_info("Session cleared");
            }
            "restore" => {
                let snapshot: Snapshot = serde_json::from_slice(&fs::read(path)?)?;
                let active = snapshot.active.clone();
                let connections = self.install(snapshot)?;
                self.switch_to_world(&active, screen)?;
                for def in connections {
                    self.begin_connect(def, false, screen)?;
                }
                screen.print_info("Session restored");
            }
            _ => screen.print_info("Usage: /session save|restore|clear"),
        }
        Ok(())
    }
}
