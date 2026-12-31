mod snapshot;
use crate::io::FSEvent;
use crate::lua::ConnectionInfo;
use crate::net::spawn_connect_thread;
use crate::{audio::SourceOptions, model::Regex};
use crate::{
    model::{Connection, Line, PromptMask, TagMask},
    net::{spawn_network_thread, WakingSender},
    session::Session,
    tabs::{TabOpts, MAIN_TAB},
    tts::TTSEvent,
    ui::{TopRowOpts, TopRowSelector, UserInterface},
};
use libmudtelnet::{bytes::Bytes, events::TelnetEvents};
use log::debug;
use std::thread::JoinHandle;
use std::{
    error::Error,
    sync::mpsc::{channel, Receiver, Sender},
    thread, time,
};

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum QuitMethod {
    CtrlC,
    Script,
    System,
    Error(String),
}

/// Inner enum for [`Event::TabCommand`] — keeps the tabs API surface from
/// fanning out into many top-level Event variants.
#[derive(Debug, PartialEq, Clone)]
pub enum TabCommand {
    /// Create a new named tab with the supplied label / gag-main settings.
    Create { name: String, opts: TabOpts },
    /// Switch the active tab. Triggers a swap of the screen's History.
    Switch { name: String },
    /// Append a regex-string filter to a tab. Lines that match this regex
    /// (against the line's clean / ANSI-stripped form) are routed into the
    /// tab in addition to main.
    AddFilter { name: String, pattern: String },
    /// Append a regex-string *exclude* to a tab. Any candidate line that
    /// matches this regex is NOT routed to the tab, even when one of its
    /// `AddFilter` patterns also matches. Used as a blocklist hole inside
    /// a broad include rule (e.g. include `^\w+ says\b` but exclude
    /// `^(He|She|Smuggler) says\b`).
    AddExclude { name: String, pattern: String },
    /// Update a tab's display label (for the tab indicator row).
    SetLabel { name: String, label: String },
    /// Update a tab's display-only keyboard-shortcut hint (e.g. `Some("F2")`
    /// shows the tab as `[F2 - chat]` in the indicator). `None` clears it.
    /// Does NOT bind the key — use `blight.bind` for the actual binding.
    SetShortcut {
        name: String,
        shortcut: Option<String>,
    },
    /// Send a line directly into a specific tab, bypassing the filter
    /// machinery. Used by `blight.output_to(name, ...)`.
    OutputTo { name: String, line: Line },
    /// Remove a tab. `main` cannot be removed. Removing the active tab
    /// switches back to `main` first, then drops it (its scrollback is
    /// discarded). Used by `blight.remove_tab(name)`.
    Remove { name: String },
}

#[derive(Debug, PartialEq, Clone)]
#[allow(clippy::enum_variant_names)]
pub enum Event {
    Scoped(String, Box<Event>),
    Owned(String, u64, u64, Box<Event>),
    Network(String, u64, Box<Event>),
    ReloadWorld(String),
    RetryConnect(String, u64, u64),
    RetryBlocked(String),
    NextActivity,
    UiCommand(crate::lua::UiEvent),
    AddTag(String),
    SwitchWorld(String),
    CycleWorld(bool),
    AddTimedEvent(chrono::Duration, Option<u32>, u32, bool),
    ClearTags,
    ClearTimers,
    Connect(Connection),
    ConnectBackground(Connection),
    Connected(String, u64),
    ConnectionFailed(String, u64, String),
    WorldInfo(String, u64, String),
    Disconnected(String, u64),
    CloseWorld(Option<String>),
    DisableProto(u8),
    Disconnect(Option<String>),
    DropTimedEvent(u32),
    EnableProto(u8),
    Error(String),
    FindBackward(Regex),
    FindForward(Regex),
    Info(String),
    LoadScript(String),
    EvalScript(String),
    MudOutput(String, Line),
    Output(Line),
    PlayMusic(String, SourceOptions),
    PlaySFX(String, SourceOptions),
    Prompt(String, Line),
    ProtoDisabled(String, u8),
    ProtoEnabled(String, u8),
    ProtoSubnegRecv(String, u8, Bytes),
    ProtoSubnegSend(Option<String>, u8, Bytes),
    Quit(QuitMethod),
    QuitConfirmTimeout,
    Reconnect(Option<String>),
    Redraw,
    RemoveTag(String),
    RemoveTimer(u32),
    ResetScript,
    ScrollBottom,
    Recall(String, u64),
    CopyText(String),
    Inspect(String, String),
    Snapshot(String),
    Pane(String, String),
    MouseSelection(crossterm::event::MouseEvent),
    ScrollDown,
    ScrollLock(bool),
    ScrollTop,
    ScrollUp,
    ServerInput(Option<String>, Line),
    ServerSend(Option<String>, Bytes),
    SettingChanged(String, bool),
    ShowHelp(String, bool),
    ShowTags(bool),
    Speak(String, bool),
    SpeakStop,
    StartLogging(String, bool),
    RestoreOutput(usize),
    StopLogging,
    StopMusic,
    StopSFX,
    TopLine(Option<String>),
    /// Mutate fields on an existing top row (built-in or Lua-added).
    SetTopRow(TopRowSelector, TopRowOpts),
    /// Reset a built-in row's body to its dynamic default (host_tags /
    /// tab_indicator). Lua-added rows are unaffected.
    ResetTopRow(TopRowSelector),
    /// Append a new top row. Auto-generates a name when `opts.name` is
    /// unset.
    AddTopRow(TopRowOpts),
    /// Remove a Lua-added top row. Built-ins refuse removal.
    RemoveTopRow(TopRowSelector),
    TTSEnabled(bool),
    TTSEvent(TTSEvent),
    TimedEvent(u32),
    TimerTick(u128),
    SetPromptInput(String),
    SetPromptCursorPos(usize),
    SetPromptMask(PromptMask),
    ClearPromptMask,
    SetTagMask(TagMask),
    SetHistoryCapacity(usize),
    /// Tabs control messages from Lua (`blight.create_tab`,
    /// `blight.switch_tab`, etc.). See [`TabCommand`].
    TabCommand(TabCommand),
    UserInputBuffer(String, usize),
    RefreshInput,
    StatusChanged,
    WidgetProgress(String, Option<crate::ui::widget::Gauge>),
    UserInputCursor(usize),
    FSEvent(FSEvent),
    FSMonitor(String),
    LuaError(String),
}
use anyhow::Result as AResult;
type Result = AResult<()>;

pub struct EventHandler {
    session: Session,
}

impl From<&Session> for EventHandler {
    fn from(session: &Session) -> Self {
        Self {
            session: session.clone(),
        }
    }
}

pub struct BadEventRoutingError;

impl std::fmt::Debug for BadEventRoutingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Bad Event routing")
    }
}
impl std::fmt::Display for BadEventRoutingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Bad Event routing")
    }
}

impl Error for BadEventRoutingError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        // Generic error, underlying cause isn't tracked.
        None
    }
}

impl EventHandler {
    /// Route an output line through the session's TabSet and only render
    /// it via the screen if the active tab received it. This is the
    /// integration point for the tabs feature: lines that match a
    /// non-active tab's filter are appended to that tab's history (for
    /// future scroll-back), and `gag_main=true` tabs suppress the line
    /// from main entirely.
    pub(crate) fn route_and_print(
        &self,
        world_name: &str,
        line: &Line,
        screen: &mut Box<dyn UserInterface>,
    ) -> bool {
        if !self.session.current_line(line) {
            return false;
        }
        let world_name = line.world.as_deref().unwrap_or(world_name);
        let (is_active_world, tab_set_arc) = {
            let mut worlds = self.session.world_manager.lock().unwrap();
            let is_active = world_name.is_empty() || worlds.active_world == world_name;
            let target = if is_active {
                &worlds.active_world
            } else {
                world_name
            };
            let target = target.to_owned();
            let tab_set = worlds.worlds.get_mut(&target).map(|w| {
                w.remember(line);
                w.tab_set.clone()
            });
            (is_active, tab_set)
        };

        if let Some(tab_set_arc) = tab_set_arc {
            if is_active_world {
                let (render, indicator_snapshot) = if let Ok(mut tab_set) = tab_set_arc.lock() {
                    let r = tab_set.route(line);
                    let snap = if r.indicator_dirty {
                        Some(tab_set.list())
                    } else {
                        None
                    };
                    (r.render_to_screen, snap)
                } else {
                    (true, None)
                };
                if render {
                    screen.print_output(line);
                }
                if let Some(snap) = indicator_snapshot {
                    let _ = screen.set_tab_indicator(snap);
                }
                render
            } else {
                if let Ok(mut tab_set) = tab_set_arc.lock() {
                    let first = tab_set.activity.lock().unwrap().unread() == 0;
                    tab_set.route_background(line);
                    drop(tab_set);
                    if !line.flags.gag {
                        let policy = self
                            .session
                            .world_manager
                            .lock()
                            .unwrap()
                            .worlds
                            .get(world_name)
                            .map(|w| w.options.notifications.clone())
                            .unwrap_or_default();
                        if policy == "speech" {
                            self.session.tts_ctrl.lock().unwrap().speak_line(line);
                        } else if policy == "first-activity" && first {
                            let _ = self.session.main_writer.send(Event::Scoped(
                                crate::session::CONSOLE.into(),
                                Box::new(Event::Info(format!("Activity in {world_name}"))),
                            ));
                        }
                    }
                }
                false
            }
        } else {
            false
        }
    }

    fn display_info(&self, world: &str, message: &str, screen: &mut Box<dyn UserInterface>) {
        let mut line = Line::from(format!("[**] {message}"));
        line.world = Some(world.to_string());
        let is_active_world = self.session.active_world_name() == world;
        if !self.route_and_print(world, &line, screen) && is_active_world {
            // Connection lifecycle messages must remain visible even when the
            // active tab's filters do not match them. route_and_print still
            // stores the line in the main tab's history.
            screen.print_output(&line);
        }
    }

    fn world_info(&self, world: &str, message: &str, screen: &mut Box<dyn UserInterface>) {
        let _ = self
            .session
            .world_logger(world)
            .lock()
            .unwrap()
            .log_str(&format!("[**] {message}"));
        self.display_info(world, message, screen);
    }

    pub fn restore_output(
        &self,
        limit: usize,
        screen: &mut Box<dyn UserInterface>,
    ) -> anyhow::Result<()> {
        let name = self.session.context_world_name();
        if name == crate::session::CONSOLE {
            return Ok(());
        }
        let (logger, tabs) = {
            let wm = self.session.world_manager.lock().unwrap();
            let Some(world) = wm.worlds.get(&name) else {
                return Ok(());
            };
            if world.restored_output {
                return Ok(());
            }
            (world.logger.clone(), world.tab_set.clone())
        };
        let (time, output) = logger.lock().unwrap().previous_output(&name, limit)?;
        let lines: Vec<_> = output.into_iter().map(Line::from).collect();
        let mut wm = self.session.world_manager.lock().unwrap();
        let active = wm.active_world == name;
        let world = wm.worlds.get_mut(&name).unwrap();
        world.restored_output = true;
        if lines.is_empty() {
            return Ok(());
        }
        for line in lines.iter().rev() {
            world.recent.push_front(crate::session::RecentLine {
                id: line.id,
                time,
                text: line.clean_line().to_owned(),
            });
        }
        while world.recent.len() > 2000 {
            world.recent.pop_front();
        }
        drop(wm);
        if let Some(history) = tabs.lock().unwrap().stored_main_history() {
            history.prepend(&lines);
        } else if active {
            screen.prepend_output(&lines)?;
        }
        Ok(())
    }

    fn current_connection(&self, name: &str, id: u64) -> bool {
        self.session
            .world_manager
            .lock()
            .unwrap()
            .worlds
            .get(name)
            .map(|w| w.connection.lock().unwrap().id == id)
            .unwrap_or(false)
    }

    fn disconnect_world(&mut self, name: &str, screen: &mut Box<dyn UserInterface>) -> Result {
        let (was_open, partial) = {
            let mut worlds = self.session.world_manager.lock().unwrap();
            let Some(world) = worlds.worlds.get_mut(name) else {
                return Ok(());
            };
            let was_open = world.connecting || world.connection.lock().unwrap().connected();
            world.connecting = false;
            world.retry_pending = false;
            world.retry_epoch += 1;
            world.close_requested = false;
            let mut buffer = world.output_buffer.lock().unwrap();
            let partial = if buffer.has_new_data() && buffer.len() > 0 {
                Some(buffer.buffer_to_prompt(true))
            } else {
                None
            };
            (was_open, partial)
        };
        if let Some(line) = partial {
            self.route_and_print(name, &line, screen);
        }
        if was_open {
            let _ = self
                .session
                .world_logger(name)
                .lock()
                .unwrap()
                .log_str(&format!("[**] Disconnected from {name}"));
        }
        self.session.disconnect(Some(name));
        {
            let mut worlds = self.session.world_manager.lock().unwrap();
            if let Some(world) = worlds.worlds.get_mut(name) {
                if let Some(writer) = world.transmit_writer.take() {
                    let _ = writer.send(None);
                }
                if world.unread_prompt {
                    let prompt = world.prompt.clone();
                    world.tab_set.lock().unwrap().route_background(&prompt);
                    world.unread_prompt = false;
                }
                world.prompt = Line::from("");
                if was_open {
                    world.connection.lock().unwrap().id = crate::net::MudConnection::new().id;
                }
            }
        }
        if was_open {
            self.world_info(
                name,
                &format!(
                    "Disconnected from {}",
                    if name == crate::session::CONSOLE {
                        "console"
                    } else {
                        name
                    }
                ),
                screen,
            );
            if let Ok(mut script) = self.session.lua_script.lock() {
                script.set_event_world(Some(name));
                script.on_disconnect();
                for line in script.get_output_lines() {
                    self.route_and_print(name, &line, screen);
                }
            }
            if self.session.active_world_name() == name {
                screen.set_host("", 0)?;
                screen.clear_tags()?;
                screen.print_prompt(&Line::from(""));
            }
        }
        Ok(())
    }

    pub fn activity_summary(&self) -> String {
        let worlds = self.session.world_manager.lock().unwrap();
        worlds
            .order
            .iter()
            .filter_map(|name| {
                worlds.worlds.get(name).map(|world| {
                    let state = if name == crate::session::CONSOLE {
                        ""
                    } else if world.connecting {
                        "connecting"
                    } else if world.retry_pending {
                        "retrying"
                    } else if world.connection.lock().unwrap().connected() {
                        "connected"
                    } else {
                        "disconnected"
                    };
                    let unread = world
                        .tab_set
                        .lock()
                        .unwrap()
                        .activity
                        .lock()
                        .unwrap()
                        .unread();
                    let label = if name == crate::session::CONSOLE {
                        "console"
                    } else {
                        name
                    };
                    let label = if unread > 0 {
                        format!("{label} {state} +{unread}")
                    } else {
                        format!("{label} {state}").trim().to_string()
                    };
                    if *name == worlds.active_world {
                        format!("[{label}]")
                    } else {
                        label
                    }
                })
            })
            .collect::<Vec<_>>()
            .join(" | ")
    }

    pub fn next_activity(&self, screen: &mut Box<dyn UserInterface>) -> Result {
        let target = {
            let worlds = self.session.world_manager.lock().unwrap();
            worlds
                .order
                .iter()
                .filter(|n| **n != worlds.active_world)
                .filter_map(|name| {
                    worlds.worlds.get(name).and_then(|w| {
                        w.tab_set
                            .lock()
                            .unwrap()
                            .activity
                            .lock()
                            .unwrap()
                            .first()
                            .map(|first| (first, name.clone()))
                    })
                })
                .min_by_key(|(first, _)| *first)
                .map(|(_, name)| name)
                .or_else(|| worlds.previous.last().cloned())
                .unwrap_or_else(|| worlds.active_world.clone())
        };
        self.switch_to_world(&target, screen)
    }

    pub fn reload_world(&mut self, name: &str, screen: &mut Box<dyn UserInterface>) -> Result {
        if self.session.active_world_name() == name {
            let mut buffer = self.session.command_buffer.lock().unwrap();
            buffer.cancel_preview();
            let (input, pos) = buffer.display_input();
            screen.print_prompt_input(&input, pos);
        }
        let path = {
            let worlds = self.session.world_manager.lock().unwrap();
            worlds
                .worlds
                .get(name)
                .and_then(|w| w.options.script.clone())
        };
        let mut script = self.session.lua_script.lock().unwrap();
        script.cleanup_world(name)?;
        if let Some(path) = path {
            script.set_event_world(Some(name));
            if let Err(error) = script.load_script(&path) {
                script.cleanup_world(name)?;
                script.discard_world_output(name);
                self.world_info(name, &format!("Script load failed: {error}"), screen);
                return Err(error);
            }
        }
        for line in script.get_output_lines() {
            self.route_and_print(name, &line, screen);
        }
        Ok(())
    }

    fn schedule_retry(&self, name: &str) {
        let scheduled = {
            let mut worlds = self.session.world_manager.lock().unwrap();
            if worlds.shutting_down {
                return;
            }
            let Some(world) = worlds.worlds.get_mut(name) else {
                return;
            };
            if !world.options.reconnect || world.retry_blocked || world.close_requested {
                return;
            }
            world.retry_pending = true;
            world.retry_epoch += 1;
            let scheduled = (world.id, world.retry_epoch, world.retry_delay);
            world.retry_delay = (world.retry_delay * 2).min(60);
            scheduled
        };
        let writer = self.session.main_writer.clone();
        let name = name.to_string();
        thread::spawn(move || {
            thread::sleep(std::time::Duration::from_secs(scheduled.2));
            let _ = writer.send(Event::RetryConnect(name, scheduled.0, scheduled.1));
        });
    }

    pub fn retry_world(
        &mut self,
        name: &str,
        id: u64,
        epoch: u64,
        screen: &mut Box<dyn UserInterface>,
    ) -> Result {
        let definition = {
            let mut worlds = self.session.world_manager.lock().unwrap();
            if worlds.shutting_down {
                return Ok(());
            }
            let Some(world) = worlds.worlds.get_mut(name) else {
                return Ok(());
            };
            if world.id != id || !world.retry_pending || world.retry_epoch != epoch {
                return Ok(());
            }
            world.retry_pending = false;
            world.definition.clone()
        };
        if let Some(definition) = definition {
            self.begin_connect(definition, false, screen)?;
        }
        Ok(())
    }

    pub fn pane(&mut self, op: &str, arg: &str, screen: &mut Box<dyn UserInterface>) -> Result {
        use crate::io::SaveData;
        let manager = self.session.world_manager.clone();
        let mut wm = manager.lock().unwrap();
        let active = wm.active_world.clone();
        let area = wm.panes.area;
        if area.is_empty() {
            screen.print_error("World panes require widget mode");
            return Ok(());
        }
        wm.panes.drag = None;
        let mut connect = None;
        let target = match op {
            "vsplit" | "hsplit" => {
                let name = if arg == "console" {
                    crate::session::CONSOLE.into()
                } else if let Some(key) = wm.resolve_world(arg) {
                    key
                } else {
                    let Some(mut definition) = crate::model::Servers::load().remove(arg) else {
                        screen.print_error("No such open or saved world");
                        return Ok(());
                    };
                    definition.name = Some(arg.into());
                    connect = Some(definition);
                    arg.to_string()
                };
                if let Err(msg) = wm.panes.split(&active, &name, op == "vsplit", area) {
                    screen.print_error(msg);
                    return Ok(());
                }
                Some(name)
            }
            "close" => wm.panes.remove(&active),
            "only" => {
                wm.panes.only(&active);
                None
            }
            "balance" => {
                wm.panes.balance();
                None
            }
            "resize" => {
                if let Ok(p @ 1..=99) = arg.parse::<u16>() {
                    wm.panes.resize(&active, p)
                } else {
                    screen.print_error("Expected percentage 1-99")
                }
                None
            }
            "focus" => wm.panes.neighbor(&active, arg, area),
            _ => {
                screen.print_error("Unknown pane action");
                None
            }
        };
        drop(wm);
        if let Some(def) = connect {
            self.begin_connect(def, false, screen)?;
        }
        if let Some(name) = target {
            self.switch_to_world(&name, screen)?;
        }
        Ok(())
    }

    fn begin_connect(
        &mut self,
        connection: Connection,
        select: bool,
        screen: &mut Box<dyn UserInterface>,
    ) -> Result {
        let world_name = connection.name.clone().unwrap_or_else(|| {
            if connection.host.contains(':') {
                format!("[{}]:{}", connection.host, connection.port)
            } else {
                format!("{}:{}", connection.host, connection.port)
            }
        });
        let display_name = world_name.clone();
        let world_name = {
            let worlds = self.session.world_manager.lock().unwrap();
            let existing = worlds
                .order
                .iter()
                .find(|key| {
                    worlds
                        .worlds
                        .get(*key)
                        .and_then(|w| w.definition.as_ref())
                        .is_some_and(|definition| {
                            if connection.name.is_some() {
                                definition.name == connection.name
                            } else {
                                definition.name.is_none()
                                    && definition.host == connection.host
                                    && definition.port == connection.port
                            }
                        })
                })
                .cloned();
            if let Some(key) = existing {
                key
            } else {
                let mut key = world_name.clone();
                let mut suffix = 2;
                while worlds.worlds.contains_key(&key) {
                    key = format!("{world_name}#{suffix}");
                    suffix += 1;
                }
                key
            }
        };
        let (already_open, load_script) = {
            let mut worlds = self.session.world_manager.lock().unwrap();
            worlds.ensure_world(&world_name, self.session._codec);
            let world = worlds.worlds.get_mut(&world_name).unwrap();
            world.name = display_name;
            let open = world.connecting
                || world.retry_pending
                || world.connection.lock().unwrap().connected();
            if !open {
                world.definition = Some(connection.clone());
                world.options = connection.options.clone();
            }
            (open, !world.script_loaded)
        };
        if select {
            self.switch_to_world(&world_name, screen)?;
        }
        if already_open {
            return Ok(());
        }
        if load_script {
            if self.reload_world(&world_name, screen).is_err() {
                return Ok(());
            }
            self.session
                .world_manager
                .lock()
                .unwrap()
                .worlds
                .get_mut(&world_name)
                .unwrap()
                .script_loaded = true;
        }
        let mut pending = crate::net::MudConnection::new();
        pending.host = connection.host.clone();
        pending.port = connection.port;
        pending.tls = connection.tls;
        pending.tls_validation = connection.verify_cert.into();
        pending.name = connection.name.clone();
        pending.keepalive = connection
            .options
            .settings
            .get("keepalive_enabled")
            .copied();
        {
            let mut worlds = self.session.world_manager.lock().unwrap();
            let defaults = worlds.supported_protocols.clone();
            let world = worlds.worlds.get_mut(&world_name).unwrap();
            *world.connection.lock().unwrap() = crate::net::MudConnection::new();
            {
                let mut conn = world.connection.lock().unwrap();
                conn.id = pending.id;
                conn.host = pending.host.clone();
                conn.port = pending.port;
                conn.tls = pending.tls;
                conn.tls_validation = pending.tls_validation;
                conn.name = pending.name.clone();
            }
            world.connecting = true;
            world.close_requested = false;
            world.retry_pending = false;
            world.retry_blocked = false;
            let mut parser = world.telnet_parser.lock().unwrap();
            *parser = libmudtelnet::Parser::with_support_and_capacity(
                crate::net::BUFFER_SIZE,
                crate::session::build_compatibility_table(),
            );
            for proto in connection
                .options
                .protocols
                .clone()
                .unwrap_or_else(|| defaults.into_iter().collect())
            {
                parser.options.support(proto);
            }
            let codec = connection
                .options
                .codec
                .as_ref()
                .and_then(|c| encoding_rs::Encoding::for_label(c.as_bytes()))
                .or(self.session._codec);
            *world.output_buffer.lock().unwrap() =
                crate::net::OutputBuffer::new(&crate::net::TelnetMode::UnterminatedPrompt, codec);
        }
        if self.session.active_world_name() == world_name {
            screen.set_host(&connection.host, connection.port)?;
        }
        spawn_connect_thread(self.session.clone(), world_name, pending);
        Ok(())
    }

    fn close_world(&mut self, name: &str, screen: &mut Box<dyn UserInterface>) -> Result {
        if name == crate::session::CONSOLE {
            return Ok(());
        }
        {
            let mut worlds = self.session.world_manager.lock().unwrap();
            if let Some(world) = worlds.worlds.get_mut(name) {
                world.retry_pending = false;
                world.retry_epoch += 1;
            }
        }
        {
            let mut worlds = self.session.world_manager.lock().unwrap();
            let Some(world) = worlds.worlds.get_mut(name) else {
                return Ok(());
            };
            if let Some(writer) = &world.transmit_writer {
                world.close_requested = true;
                writer.send(None)?;
                return Ok(());
            }
        }
        let was_open = {
            let worlds = self.session.world_manager.lock().unwrap();
            let Some(world) = worlds.worlds.get(name) else {
                return Ok(());
            };
            world.connecting || world.connection.lock().unwrap().connected()
        };
        self.disconnect_world(name, screen)?;
        let unread = {
            let worlds = self.session.world_manager.lock().unwrap();
            let world = worlds.worlds.get(name).unwrap();
            let unread = world
                .tab_set
                .lock()
                .unwrap()
                .activity
                .lock()
                .unwrap()
                .unread()
                > 0;
            unread
        };
        if was_open && unread {
            return Ok(());
        }
        let sibling = self
            .session
            .world_manager
            .lock()
            .unwrap()
            .panes
            .remove(name);
        if self.session.active_world_name() == name {
            let next = {
                let worlds = self.session.world_manager.lock().unwrap();
                sibling.or_else(|| worlds.adjacent_world(true)).unwrap()
            };
            self.switch_to_world(&next, screen)?;
        }
        self.session.lua_script.lock().unwrap().forget_world(name)?;
        let mut worlds = self.session.world_manager.lock().unwrap();
        worlds.worlds.remove(name);
        worlds.order.retain(|n| n != name);
        worlds.previous.retain(|n| n != name);
        Ok(())
    }

    /// Push a fresh tabs snapshot to the screen indicator. Called after
    /// any TabCommand mutation (Create / Switch / SetLabel / OutputTo)
    /// that changes user-visible state.
    fn refresh_tab_indicator(&self, screen: &mut Box<dyn UserInterface>) {
        if self.session.context_world_name() != self.session.active_world_name() {
            return;
        }
        let tab_set_arc = self.session.active_world_tab_set();
        if let Ok(tab_set) = tab_set_arc.lock() {
            let _ = screen.set_tab_indicator(tab_set.list());
        };
    }

    pub fn switch_to_world(
        &self,
        target_world_name: &str,
        screen: &mut Box<dyn UserInterface>,
    ) -> Result {
        let worlds = self.session.world_manager.lock().unwrap();
        let resolved = worlds
            .resolve_world(target_world_name)
            .unwrap_or_else(|| target_world_name.to_string());
        let target_world_name = resolved.as_str();
        if worlds.active_world == target_world_name {
            return Ok(());
        }
        if !worlds.worlds.contains_key(target_world_name) {
            screen.print_error(&format!("No such world: {target_world_name}"));
            return Ok(());
        }

        // 1. Stash current screen history into the current active world's TabSet
        let active = worlds.active_world.clone();
        let old_tab_set = worlds.worlds.get(&active).map(|w| w.tab_set.clone());
        drop(worlds);

        if let Some(old_tab_set) = old_tab_set {
            let old_history = screen.swap_history(crate::ui::History::for_tab(1024))?;
            old_tab_set
                .lock()
                .unwrap()
                .stash_active_history(old_history);
        }
        let mut buffer = self.session.command_buffer.lock().unwrap();
        let mut worlds = self.session.world_manager.lock().unwrap();
        let next = worlds
            .worlds
            .get_mut(target_world_name)
            .unwrap()
            .draft
            .take()
            .unwrap_or_else(|| {
                crate::ui::CommandBuffer::new(
                    self.session.tts_ctrl.clone(),
                    self.session.lua_script.clone(),
                    crate::model::DEFAULT_LAST_COMMAND,
                )
            });
        buffer.cancel_preview();
        let old = std::mem::replace(&mut *buffer, next);
        worlds.worlds.get_mut(&active).unwrap().draft = Some(old);
        *self.session.prompt_input.lock().unwrap() = buffer.get_masked_buffer();
        worlds.previous.retain(|name| name != target_world_name);
        worlds.panes.replace(&active, target_world_name);
        worlds.previous.push(active);
        worlds.active_world = target_world_name.to_string();
        drop(buffer);
        let new_world = worlds.worlds.get_mut(target_world_name).unwrap();
        let unread_prompt = std::mem::take(&mut new_world.unread_prompt);
        let new_tab_set = new_world.tab_set.clone();
        let history_capacity = new_world.display.history_capacity;
        drop(worlds);

        let mut new_history = new_tab_set.lock().unwrap().take_active_history();
        new_history.set_capacity(history_capacity);
        let prompt = crate::ui::UiWrapper::apply_world_display(screen.as_mut(), &self.session)?;
        let mut buffer = self.session.command_buffer.lock().unwrap();
        buffer.enable_last_command(self.session.setting("last_command", target_world_name));
        {
            let mut script = self.session.lua_script.lock().unwrap();
            script.set_prompt_content(buffer.get_buffer(), buffer.get_pos());
            script.set_prompt_mask_content(buffer.get_mask());
        }

        screen.restore_world(target_world_name, new_history, &prompt, unread_prompt)?;
        screen.print_prompt_input(&buffer.get_masked_buffer(), buffer.get_masked_pos());

        Ok(())
    }

    pub fn handle_server_events(
        &mut self,
        event: Event,
        screen: &mut Box<dyn UserInterface>,
    ) -> Result {
        let event = {
            let worlds = self.session.world_manager.lock().unwrap();
            let resolve =
                |name: Option<String>| name.map(|n| worlds.resolve_world(&n).unwrap_or(n));
            match event {
                Event::ServerSend(world, data) => Event::ServerSend(resolve(world), data),
                Event::ServerInput(world, line) => Event::ServerInput(resolve(world), line),
                Event::Disconnect(world) => Event::Disconnect(resolve(world)),
                Event::CloseWorld(world) => Event::CloseWorld(resolve(world)),
                Event::Reconnect(world) => Event::Reconnect(resolve(world)),
                event => event,
            }
        };
        match event {
            Event::ServerSend(world_name, data) => {
                debug!("Sending: {:?}", data);
                let writer = {
                    let worlds = self.session.world_manager.lock().unwrap();
                    let target_world = world_name.clone().unwrap_or_else(|| {
                        worlds
                            .event_world
                            .clone()
                            .unwrap_or_else(|| worlds.active_world.clone())
                    });
                    worlds
                        .worlds
                        .get(&target_world)
                        .and_then(|w| w.transmit_writer.clone())
                };
                if let Some(writer) = writer {
                    let _ = writer.send(Some(data));
                } else {
                    self.world_info(
                        &world_name.unwrap_or_else(|| self.session.context_world_name()),
                        "Cannot send: this world is disconnected or still connecting",
                        screen,
                    );
                }
                Ok(())
            }
            Event::ServerInput(world_name, mut line) => {
                let (target_world, output_buffer, telnet_parser, attempt) = {
                    let worlds = self.session.world_manager.lock().unwrap();
                    let target = world_name.clone().unwrap_or_else(|| {
                        worlds
                            .event_world
                            .clone()
                            .unwrap_or_else(|| worlds.active_world.clone())
                    });
                    if let Some(world) = worlds.worlds.get(&target) {
                        (
                            target,
                            world.output_buffer.clone(),
                            world.telnet_parser.clone(),
                            world.connection.lock().unwrap().id,
                        )
                    } else {
                        return Ok(());
                    }
                };

                line.world = Some(target_world.clone());
                if let Ok(script) = self.session.lua_script.lock() {
                    {
                        let mut out_buf = output_buffer.lock().unwrap();
                        out_buf.input_sent();
                    }
                    script.on_mud_input(&mut line);
                    if self.session.setting("echo_input", &target_world) {
                        if self.session.active_world_name() == target_world {
                            screen.print_send(&line);
                        }
                    }
                    if let Ok(mut logger) = self.session.world_logger(&target_world).lock() {
                        logger.log_line("> ", &line)?;
                    }
                    if !line.flags.matched {
                        if !self.session.connected(Some(&target_world)) {
                            self.world_info(
                                &target_world,
                                "Cannot send: this world is disconnected or still connecting",
                                screen,
                            );
                            if line.flags.source.as_deref() == Some("user") {
                                if self.session.active_world_name() == target_world {
                                    let mut draft = self.session.command_buffer.lock().unwrap();
                                    draft.restore_submission(line.line());
                                    self.session.main_writer.send(Event::Scoped(
                                        target_world.clone(),
                                        Box::new(Event::UserInputBuffer(
                                            draft.get_masked_buffer(),
                                            draft.get_masked_pos(),
                                        )),
                                    ))?;
                                } else {
                                    let mut worlds = self.session.world_manager.lock().unwrap();
                                    if let Some(world) = worlds.worlds.get_mut(&target_world) {
                                        let draft = world.draft.get_or_insert_with(|| {
                                            crate::ui::CommandBuffer::new(
                                                self.session.tts_ctrl.clone(),
                                                self.session.lua_script.clone(),
                                                crate::model::DEFAULT_LAST_COMMAND,
                                            )
                                        });
                                        draft.restore_submission(line.line());
                                    }
                                }
                            }
                            return Ok(());
                        }
                        if !line.flags.mcp
                            && (line.line().starts_with("#$#") || line.line().starts_with("#$\""))
                            && script.mcp_active(&target_world)
                        {
                            line.set_content(&format!("#$\"{}", line.line()));
                        }
                        if let Ok(mut parser) = telnet_parser.lock() {
                            if let TelnetEvents::DataSend(buffer) = parser.send_text(line.line()) {
                                let codec = self
                                    .session
                                    .world_manager
                                    .lock()
                                    .unwrap()
                                    .worlds
                                    .get(&target_world)
                                    .and_then(|w| {
                                        w.options.codec.as_ref().and_then(|c| {
                                            encoding_rs::Encoding::for_label(c.as_bytes())
                                        })
                                    })
                                    .or(self.session._codec);
                                let data = if let Some(codec) = codec {
                                    let text = std::str::from_utf8(&buffer).unwrap_or_default();
                                    let (encoded, _, _) = codec.encode(text);
                                    Bytes::copy_from_slice(&encoded)
                                } else {
                                    buffer
                                };
                                self.session.main_writer.send(Event::Network(
                                    target_world.clone(),
                                    attempt,
                                    Box::new(Event::ServerSend(Some(target_world.clone()), data)),
                                ))?;
                            }
                        }
                    }
                    script.get_output_lines().iter().for_each(|l| {
                        self.route_and_print(
                            l.world.as_deref().unwrap_or(&target_world),
                            l,
                            screen,
                        );
                    });
                }
                Ok(())
            }
            Event::ConnectBackground(connection) => self.begin_connect(connection, false, screen),
            Event::Connect(connection) => self.begin_connect(connection, true, screen),
            Event::Connected(world_name, id) => {
                if !self.current_connection(&world_name, id) {
                    return Ok(());
                }
                {
                    let mut worlds = self.session.world_manager.lock().unwrap();
                    let world = worlds.worlds.get_mut(&world_name).unwrap();
                    if !world.connecting {
                        return Ok(());
                    }
                    world.connecting = false;
                    world.retry_delay = 1;
                }
                let (writer, reader): (Sender<Option<Bytes>>, Receiver<Option<Bytes>>) = channel();
                let (waking_sender_tx, waking_sender_rx): (
                    Sender<WakingSender>,
                    Receiver<WakingSender>,
                ) = channel();

                // Get connection info and take the stream for the event loop
                let (stream, host, port, tls, tls_validation, name) = {
                    let mut worlds = self.session.world_manager.lock().unwrap();
                    let world = worlds.worlds.get_mut(&world_name).unwrap();
                    let mut conn = world.connection.lock().unwrap();
                    let stream = conn.take_stream();
                    (
                        stream,
                        conn.host.clone(),
                        conn.port,
                        conn.tls,
                        conn.tls_validation,
                        conn.name.clone(),
                    )
                };

                let verify_cert = tls_validation == crate::net::CertificateValidation::Enabled;

                if let Some(stream) = stream {
                    // Spawn the single network event loop thread
                    spawn_network_thread(
                        world_name.clone(),
                        id,
                        self.session.clone(),
                        stream,
                        tls,
                        &host,
                        tls_validation,
                        writer,
                        reader,
                        waking_sender_tx,
                    );
                    // Wait for the WakingSender from the event loop thread
                    match waking_sender_rx.recv() {
                        Ok(waking_sender) => {
                            let mut worlds = self.session.world_manager.lock().unwrap();
                            if let Some(world) = worlds.worlds.get_mut(&world_name) {
                                world.transmit_writer.replace(waking_sender);
                            }
                        }
                        Err(_) => {
                            self.world_info(
                                &world_name,
                                "Failed to initialize network connection",
                                screen,
                            );
                            return Ok(());
                        }
                    }
                } else {
                    self.world_info(&world_name, "Failed to get connection stream", screen);
                    return Ok(());
                }

                debug!("Connected to {}:{}", host, port);
                if self.session.active_world_name() == world_name {
                    screen.set_host(&host, port)?;
                }
                self.world_info(&world_name, &format!("Connected to {world_name}"), screen);
                if let Ok(mut script) = self.session.lua_script.lock() {
                    let info = ConnectionInfo {
                        host: host.clone(),
                        port,
                        tls,
                        verify_cert,
                        name,
                        id,
                    };
                    script.set_event_world(Some(&world_name));
                    script.on_connect(info);
                    for line in script.get_output_lines() {
                        self.route_and_print(&world_name, &line, screen);
                    }
                }
                Ok(())
            }
            Event::ConnectionFailed(world_name, id, error) => {
                if !self.current_connection(&world_name, id) {
                    return Ok(());
                }
                {
                    let mut worlds = self.session.world_manager.lock().unwrap();
                    let world = worlds.worlds.get_mut(&world_name).unwrap();
                    if !world.connecting {
                        return Ok(());
                    }
                    world.connecting = false;
                }
                self.world_info(
                    &world_name,
                    &format!("Failed to connect to {world_name}: {error}"),
                    screen,
                );
                if let Ok(mut script) = self.session.lua_script.lock() {
                    script.set_event_world(Some(&world_name));
                    script.on_connection_failed();
                    for line in script.get_output_lines() {
                        self.route_and_print(&world_name, &line, screen);
                    }
                }
                if !error.to_ascii_lowercase().contains("certificate")
                    && !error.to_ascii_lowercase().contains("tls")
                {
                    self.schedule_retry(&world_name);
                }
                Ok(())
            }
            Event::Disconnected(world_name, id) => {
                if self.current_connection(&world_name, id) {
                    let close = {
                        let mut worlds = self.session.world_manager.lock().unwrap();
                        let world = worlds.worlds.get_mut(&world_name).unwrap();
                        world.transmit_writer.take();
                        world.close_requested
                    };
                    if close {
                        self.close_world(&world_name, screen)?;
                    } else {
                        self.disconnect_world(&world_name, screen)?;
                        self.schedule_retry(&world_name);
                    }
                }
                Ok(())
            }
            Event::Disconnect(world_name) => {
                let name = world_name.unwrap_or_else(|| self.session.context_world_name());
                self.disconnect_world(&name, screen)
            }
            Event::CloseWorld(world_name) => {
                let name = world_name.unwrap_or_else(|| self.session.context_world_name());
                self.close_world(&name, screen)
            }
            Event::Reconnect(world_name) => {
                let name = world_name.unwrap_or_else(|| self.session.context_world_name());
                let definition = self
                    .session
                    .world_manager
                    .lock()
                    .unwrap()
                    .worlds
                    .get(&name)
                    .and_then(|w| w.definition.clone());
                if let Some(definition) = definition {
                    self.disconnect_world(&name, screen)?;
                    self.begin_connect(definition, false, screen)?;
                } else {
                    self.world_info(&name, "Reconnect to what?", screen);
                }
                Ok(())
            }
            _ => Err(BadEventRoutingError.into()),
        }
    }

    fn log_line(&self, prefix: &str, line: &Line) -> Result {
        if let Ok(mut logger) = self
            .session
            .world_logger(&self.session.context_world_name())
            .lock()
        {
            logger.log_line(prefix, line)?;
        }
        Ok(())
    }

    fn log_str(&self, prefix: &str, line: &str) -> Result {
        if let Ok(mut logger) = self
            .session
            .world_logger(&self.session.context_world_name())
            .lock()
        {
            logger.log_str(&format!("{prefix}{line}"))?;
        }
        Ok(())
    }

    fn handle_logging(&self, event: Event) -> Result {
        match event {
            Event::MudOutput(world, line) => {
                self.session
                    .world_logger(&world)
                    .lock()
                    .unwrap()
                    .log_line("", &line)?;
                Ok(())
            }
            Event::Output(line) => {
                let world = line
                    .world
                    .as_deref()
                    .map(str::to_string)
                    .unwrap_or_else(|| self.session.context_world_name());
                self.session
                    .world_logger(&world)
                    .lock()
                    .unwrap()
                    .log_line("", &line)?;
                Ok(())
            }
            Event::Error(line) => self.log_str("[!!] ", &line),
            Event::Info(line) => self.log_str("[**] ", &line),
            Event::Prompt(_, prompt) => {
                self.log_line("", &prompt)?;
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub fn handle_ui_event(
        &self,
        event: &Event,
        screen: &mut Box<dyn UserInterface>,
    ) -> AResult<bool> {
        let name = self
            .session
            .world_manager
            .lock()
            .unwrap()
            .event_world
            .clone()
            .unwrap_or_else(|| crate::session::CONSOLE.into());
        let mut worlds = self.session.world_manager.lock().unwrap();
        let Some(world) = worlds.worlds.get_mut(&name) else {
            return Ok(false);
        };
        match event {
            Event::ShowTags(show) => world.display.show_tags = *show,
            Event::SetTagMask(mask) => {
                world.display.tag_mask = mask.clone();
                world
                    .tab_set
                    .lock()
                    .unwrap()
                    .update_histories(Some(mask.clone()), None);
            }
            Event::SetHistoryCapacity(capacity) => {
                world.display.history_capacity = *capacity;
                world
                    .tab_set
                    .lock()
                    .unwrap()
                    .update_histories(None, Some(*capacity));
            }
            Event::TopLine(text) => {
                if let Some(index) = world.top_area.find("host_status") {
                    if let Some(text) = text {
                        world.top_area.apply_opts(
                            index,
                            crate::ui::TopRowOpts {
                                body: Some(crate::ui::TopRowBody::Text(text.clone())),
                                ..Default::default()
                            },
                        );
                    } else {
                        world.top_area.reset_body(index);
                    }
                }
            }
            Event::SetTopRow(selector, options) => {
                if let Some(index) = world.top_area.resolve(selector) {
                    world.top_area.apply_opts(index, options.clone());
                }
            }
            Event::ResetTopRow(selector) => {
                if let Some(index) = world.top_area.resolve(selector) {
                    world.top_area.reset_body(index);
                }
            }
            Event::AddTopRow(options) => {
                world.top_area.add_row(options.clone());
            }
            Event::RemoveTopRow(selector) => {
                if let Some(index) = world.top_area.resolve(selector) {
                    world.top_area.remove_row(index);
                }
            }
            _ => return Ok(false),
        }
        let active = worlds.active_world == name;
        drop(worlds);
        if active {
            match event {
                Event::ShowTags(show) => screen.set_show_tags(*show)?,
                Event::SetTagMask(mask) => screen.set_tag_mask(mask.clone()),
                Event::SetHistoryCapacity(capacity) => screen.set_history_capacity(*capacity),
                Event::TopLine(text) => screen.set_top_line(text.clone())?,
                Event::SetTopRow(selector, options) => {
                    screen.set_top_row(selector.clone(), options.clone())?
                }
                Event::ResetTopRow(selector) => screen.reset_top_row(selector.clone())?,
                Event::AddTopRow(options) => {
                    screen.add_top_row(options.clone())?;
                }
                Event::RemoveTopRow(selector) => screen.remove_top_row(selector.clone())?,
                _ => {}
            }
        }
        Ok(true)
    }

    pub fn handle_output_events(
        &self,
        mut event: Event,
        screen: &mut Box<dyn UserInterface>,
    ) -> Result {
        let context = self.session.context_world_name();
        if context != self.session.active_world_name() {
            match &event {
                Event::SetPromptMask(_) | Event::ClearPromptMask => {
                    let mut worlds = self.session.world_manager.lock().unwrap();
                    if let Some(world) = worlds.worlds.get_mut(&context) {
                        let draft = world.draft.get_or_insert_with(|| {
                            crate::ui::CommandBuffer::new(
                                self.session.tts_ctrl.clone(),
                                self.session.lua_script.clone(),
                                crate::model::DEFAULT_LAST_COMMAND,
                            )
                        });
                        if let Event::SetPromptMask(mask) = event {
                            draft.set_mask(mask);
                        } else {
                            draft.clear_mask();
                        }
                    }
                    return Ok(());
                }
                Event::RefreshInput | Event::UserInputBuffer(_, _) | Event::UserInputCursor(_) => {
                    return Ok(())
                }
                _ => {}
            }
        }
        if let Event::Output(line) = &event {
            if !self.session.current_line(line) {
                return Ok(());
            }
        }
        if let Event::MudOutput(world, line) = &mut event {
            if line.line().starts_with("#$#") {
                let script = self.session.lua_script.lock().unwrap();
                if script.handle_mcp(world, line.line()) {
                    let output = script.get_output_lines();
                    drop(script);
                    for extra in output {
                        self.route_and_print(world, &extra, screen);
                    }
                    return Ok(());
                }
            } else if let Some(text) = line.line().strip_prefix("#$\"") {
                if self.session.lua_script.lock().unwrap().mcp_active(world) {
                    let unquoted = text.to_owned();
                    line.set_content(&unquoted);
                }
            }
        }
        self.handle_logging(event.clone())?;
        match event {
            Event::MudOutput(ref world_name, mut line) => {
                line.world = Some(world_name.clone());
                if let Ok(script) = self.session.lua_script.lock() {
                    script.on_mud_output(&mut line);
                    self.route_and_print(world_name, &line, screen);
                    let extra_lines = script.get_output_lines();
                    drop(script);
                    extra_lines.iter().for_each(|l| {
                        self.route_and_print(world_name, l, screen);
                    });
                }
                Ok(())
            }
            Event::Output(line) => {
                let active = line
                    .world
                    .clone()
                    .unwrap_or_else(|| self.session.context_world_name());
                self.route_and_print(&active, &line, screen);
                Ok(())
            }
            Event::Prompt(world_name, mut prompt) => {
                prompt.world = Some(world_name.clone());
                if let Ok(script) = self.session.lua_script.lock() {
                    script.on_mud_output(&mut prompt);
                    let extra_lines = script.get_output_lines();
                    drop(script);
                    for line in extra_lines {
                        self.route_and_print(&world_name, &line, screen);
                    }
                }
                let is_active = {
                    let mut worlds = self.session.world_manager.lock().unwrap();
                    let is_active = worlds.active_world == world_name;
                    if let Some(world) = worlds.worlds.get_mut(&world_name) {
                        world.prompt = prompt.clone();
                        world.unread_prompt = !is_active;
                    }
                    is_active
                };
                if is_active {
                    screen.print_prompt(&prompt);
                }
                Ok(())
            }
            Event::SetPromptMask(mask) => {
                if let Ok(mut command_buffer) = self.session.command_buffer.lock() {
                    let mut lua_ctx = self.session.lua_script.lock().unwrap();
                    let updated_mask_table = command_buffer.set_mask(mask);
                    lua_ctx.set_prompt_mask_content(updated_mask_table);
                    let mut prompt_input = self.session.prompt_input.lock().unwrap();
                    *prompt_input = command_buffer.get_masked_buffer();
                    screen.print_prompt_input(&prompt_input, command_buffer.get_masked_pos());
                }
                Ok(())
            }
            Event::ClearPromptMask => {
                if let Ok(mut command_buffer) = self.session.command_buffer.lock() {
                    command_buffer.clear_mask();
                    if let Ok(mut luascript) = self.session.lua_script.lock() {
                        luascript.set_prompt_mask_content(command_buffer.get_mask());
                    }
                    let mut prompt_input = self.session.prompt_input.lock().unwrap();
                    *prompt_input = command_buffer.get_masked_buffer();
                    screen.print_prompt_input(&prompt_input, command_buffer.get_masked_pos());
                }
                Ok(())
            }
            Event::RefreshInput => {
                let (text, pos) = self.session.command_buffer.lock().unwrap().display_input();
                self.session.tts_ctrl.lock().unwrap().speak_input(&text);
                screen.print_prompt_input(&text, pos);
                Ok(())
            }
            Event::UserInputBuffer(input_buffer, pos) => {
                if let Ok(script) = self.session.lua_script.lock() {
                    script.on_prompt_update(&input_buffer);
                }
                let mut prompt_input = self.session.prompt_input.lock().unwrap();
                *prompt_input = input_buffer;
                screen.print_prompt_input(&prompt_input, pos);
                Ok(())
            }
            Event::UserInputCursor(pos) => {
                let prompt_input = self.session.prompt_input.lock().unwrap();
                screen.print_prompt_input(&prompt_input, pos);
                Ok(())
            }
            Event::Error(msg) => {
                if self.session.context_world_name() == crate::session::CONSOLE
                    && self.session.active_world_name() != crate::session::CONSOLE
                {
                    screen.print_error("Client error; see /console for details");
                }
                self.display_info(
                    &self.session.context_world_name(),
                    &format!("Error: {msg}"),
                    screen,
                );
                Ok(())
            }
            Event::RetryBlocked(error) => {
                let name = self.session.context_world_name();
                if let Some(world) = self
                    .session
                    .world_manager
                    .lock()
                    .unwrap()
                    .worlds
                    .get_mut(&name)
                {
                    world.retry_blocked = true;
                    world.retry_pending = false;
                    world.retry_epoch += 1;
                }
                self.world_info(&name, &error, screen);
                Ok(())
            }
            Event::WorldInfo(world, id, message) => {
                if self.current_connection(&world, id) {
                    self.world_info(&world, &message, screen);
                }
                Ok(())
            }
            Event::Info(msg) => {
                self.display_info(&self.session.context_world_name(), &msg, screen);
                Ok(())
            }
            Event::ClearTags | Event::AddTag(_) | Event::RemoveTag(_) => {
                let name = self.session.context_world_name();
                {
                    let mut worlds = self.session.world_manager.lock().unwrap();
                    if let Some(world) = worlds.worlds.get_mut(&name) {
                        match &event {
                            Event::ClearTags => world.tags.clear(),
                            Event::AddTag(tag) => {
                                world.tags.insert(tag.clone());
                            }
                            Event::RemoveTag(tag) => {
                                world.tags.remove(tag);
                            }
                            _ => {}
                        }
                    }
                }
                if name == self.session.active_world_name() {
                    match event {
                        Event::ClearTags => screen.clear_tags()?,
                        Event::AddTag(tag) => screen.add_tag(&tag)?,
                        Event::RemoveTag(tag) => screen.remove_tag(&tag)?,
                        _ => {}
                    }
                }
                Ok(())
            }
            Event::SwitchWorld(target_world_name) => {
                self.switch_to_world(&target_world_name, screen)
            }
            Event::CycleWorld(forward) => {
                let target = {
                    let worlds = self.session.world_manager.lock().unwrap();
                    worlds.adjacent_world(forward)
                };
                if let Some(target) = target {
                    self.switch_to_world(&target, screen)?;
                }
                Ok(())
            }
            Event::TabCommand(cmd) => self.handle_tab_command(cmd, screen),
            _ => Err(BadEventRoutingError.into()),
        }
    }

    /// Apply a tabs control message — see [`TabCommand`].
    pub fn handle_tab_command(
        &self,
        cmd: TabCommand,
        screen: &mut Box<dyn UserInterface>,
    ) -> Result {
        let tab_set_arc = self.session.active_world_tab_set();
        let target = self.session.context_world_name();
        let background = target != self.session.active_world_name();
        if background {
            match &cmd {
                TabCommand::Switch { name } => {
                    tab_set_arc.lock().unwrap().switch_background(name)?;
                    return Ok(());
                }
                TabCommand::OutputTo { name, line } => {
                    tab_set_arc.lock().unwrap().output_to(name, line)?;
                    return Ok(());
                }
                TabCommand::Remove { name } => {
                    let mut tabs = tab_set_arc.lock().unwrap();
                    if tabs.active_name() == name {
                        tabs.switch_background(MAIN_TAB)?;
                    }
                    tabs.remove(name)?;
                    return Ok(());
                }
                _ => {}
            }
        }
        match cmd {
            TabCommand::Create { name, opts } => {
                if let Ok(mut tab_set) = tab_set_arc.lock() {
                    if let Err(err) = tab_set.create(&name, opts) {
                        screen.print_error(&format!("create_tab({name}): {err}"));
                        return Ok(());
                    }
                }
                self.refresh_tab_indicator(screen);
                Ok(())
            }
            TabCommand::AddFilter { name, pattern } => {
                if let Ok(mut tab_set) = tab_set_arc.lock() {
                    if let Err(err) = tab_set.add_filter(&name, &pattern) {
                        screen.print_error(&format!("add_tab_filter({name}): {err}"));
                    }
                }
                // Visual state unchanged — no indicator refresh needed.
                Ok(())
            }
            TabCommand::AddExclude { name, pattern } => {
                if let Ok(mut tab_set) = tab_set_arc.lock() {
                    if let Err(err) = tab_set.add_exclude(&name, &pattern) {
                        screen.print_error(&format!("add_tab_exclude_filter({name}): {err}"));
                    }
                }
                // Visual state unchanged — no indicator refresh needed.
                Ok(())
            }
            TabCommand::SetLabel { name, label } => {
                if let Ok(mut tab_set) = tab_set_arc.lock() {
                    if let Err(err) = tab_set.set_label(&name, &label) {
                        screen.print_error(&format!("set_tab_label({name}): {err}"));
                        return Ok(());
                    }
                }
                self.refresh_tab_indicator(screen);
                Ok(())
            }
            TabCommand::SetShortcut { name, shortcut } => {
                if let Ok(mut tab_set) = tab_set_arc.lock() {
                    if let Err(err) = tab_set.set_shortcut(&name, shortcut) {
                        screen.print_error(&format!("set_tab_shortcut({name}): {err}"));
                        return Ok(());
                    }
                }
                self.refresh_tab_indicator(screen);
                Ok(())
            }
            TabCommand::Switch { name } => {
                // Two-phase swap: take destination, hand to screen, return old.
                let dest_history = match tab_set_arc.lock() {
                    Ok(mut tab_set) => match tab_set.take_for_switch(&name) {
                        Ok(Some(h)) => h,
                        Ok(None) => return Ok(()), // no-op: already active
                        Err(err) => {
                            screen.print_error(&format!("switch_tab({name}): {err}"));
                            return Ok(());
                        }
                    },
                    Err(_) => return Ok(()),
                };
                let old_history = match screen.swap_history(dest_history) {
                    Ok(h) => h,
                    Err(err) => {
                        screen.print_error(&format!("switch_tab({name}): swap failed: {err}"));
                        return Ok(());
                    }
                };
                if let Ok(mut tab_set) = tab_set_arc.lock() {
                    if let Err(err) = tab_set.complete_switch(old_history) {
                        screen.print_error(&format!("switch_tab({name}): complete failed: {err}"));
                        return Ok(());
                    }
                }
                self.refresh_tab_indicator(screen);
                Ok(())
            }
            TabCommand::OutputTo { name, line } => {
                let (render_to_screen, indicator_dirty) = match tab_set_arc.lock() {
                    Ok(mut tab_set) => match tab_set.output_to(&name, &line) {
                        Ok(active) => (active, !active),
                        Err(err) => {
                            screen.print_error(&format!("output_to({name}): {err}"));
                            return Ok(());
                        }
                    },
                    Err(_) => return Ok(()),
                };
                if render_to_screen {
                    screen.print_output(&line);
                }
                if indicator_dirty {
                    self.refresh_tab_indicator(screen);
                }
                Ok(())
            }
            TabCommand::Remove { name } => {
                // If removing the active tab, switch back to `main` first so the
                // tab's History returns from the screen into the set, where
                // `remove` can drop it. Reuses the switch protocol.
                let is_active = match tab_set_arc.lock() {
                    Ok(tab_set) => name == tab_set.active_name(),
                    Err(_) => return Ok(()),
                };
                if is_active {
                    let dest_history = match tab_set_arc.lock() {
                        Ok(mut tab_set) => match tab_set.take_for_switch(MAIN_TAB) {
                            Ok(history) => history,
                            Err(err) => {
                                screen.print_error(&format!("remove_tab({name}): {err}"));
                                return Ok(());
                            }
                        },
                        Err(_) => return Ok(()),
                    };
                    if let Some(dest_history) = dest_history {
                        let old_history = match screen.swap_history(dest_history) {
                            Ok(h) => h,
                            Err(err) => {
                                screen.print_error(&format!(
                                    "remove_tab({name}): swap failed: {err}"
                                ));
                                return Ok(());
                            }
                        };
                        if let Ok(mut tab_set) = tab_set_arc.lock() {
                            if let Err(err) = tab_set.complete_switch(old_history) {
                                screen.print_error(&format!("remove_tab({name}): {err}"));
                                return Ok(());
                            }
                        }
                    }
                }
                if let Ok(mut tab_set) = tab_set_arc.lock() {
                    if let Err(err) = tab_set.remove(&name) {
                        screen.print_error(&format!("remove_tab({name}): {err}"));
                        return Ok(());
                    }
                }
                self.refresh_tab_indicator(screen);
                Ok(())
            }
        }
    }

    pub fn handle_scroll_events(
        &self,
        event: Event,
        screen: &mut Box<dyn UserInterface>,
    ) -> Result {
        let name = self.session.context_world_name();
        if name != self.session.active_world_name() {
            let tabs = self.session.active_world_tab_set();
            let mut tabs = tabs.lock().unwrap();
            let mut history = tabs.take_active_history();
            let mut scroll = history
                .saved_scroll
                .take()
                .unwrap_or_else(crate::ui::scroll_data::ScrollData::new);
            let bottom = history.len().saturating_sub(1);
            scroll.pos = scroll.pos.min(bottom);
            match event {
                Event::ScrollLock(lock) => scroll.lock(lock)?,
                Event::ScrollBottom => scroll.reset(&history)?,
                Event::ScrollTop => {
                    scroll.active = true;
                    scroll.pos = 0;
                }
                Event::ScrollUp => {
                    if !scroll.active {
                        scroll.pos = bottom;
                    }
                    scroll.active = true;
                    scroll.pos = scroll.pos.saturating_sub(5);
                }
                Event::ScrollDown => {
                    scroll.active = true;
                    scroll.pos = (scroll.pos + 5).min(bottom);
                }
                Event::FindForward(pattern) => {
                    if let Some(pos) = history.find_forward(&pattern, scroll.pos) {
                        scroll.active = true;
                        scroll.pos = pos;
                        scroll.hilite = Some(pattern);
                    }
                }
                Event::FindBackward(pattern) => {
                    if let Some(pos) = history.find_backward(&pattern, scroll.pos) {
                        scroll.active = true;
                        scroll.pos = pos;
                        scroll.hilite = Some(pattern);
                    }
                }
                _ => {
                    history.saved_scroll = Some(scroll);
                    tabs.stash_active_history(history);
                    return Err(BadEventRoutingError.into());
                }
            }
            history.saved_scroll = Some(scroll);
            tabs.stash_active_history(history);
            return Ok(());
        }
        match event {
            Event::ScrollLock(enabled) => {
                screen.scroll_lock(enabled)?;
                Ok(())
            }
            Event::ScrollUp => {
                screen.scroll_up()?;
                Ok(())
            }
            Event::ScrollDown => {
                screen.scroll_down()?;
                Ok(())
            }
            Event::ScrollTop => {
                screen.scroll_top()?;
                Ok(())
            }
            Event::ScrollBottom => {
                screen.reset_scroll()?;
                Ok(())
            }
            Event::FindForward(pattern) => {
                screen.find_down(&pattern)?;
                Ok(())
            }
            Event::FindBackward(pattern) => {
                screen.find_up(&pattern)?;
                Ok(())
            }
            _ => Err(BadEventRoutingError.into()),
        }
    }
}

pub(crate) fn spawn_quit_confirm_timeout_thread(
    writer: Sender<Event>,
    timeout: time::Duration,
) -> std::io::Result<JoinHandle<()>> {
    thread::Builder::new()
        .name("quit-confirm-timeout-thread".to_string())
        .spawn(move || {
            thread::sleep(timeout);
            writer.send(Event::QuitConfirmTimeout).unwrap();
        })
}

#[cfg(test)]
mod event_test {

    use std::sync::{Arc, Mutex};

    use mockall::predicate::eq;

    use crate::{model::Regex, session::SessionBuilder, timer::TimerEvent};

    use crate::io::MockLogWriter;
    use crate::ui::MockUserInterface;

    use super::*;

    fn build_session() -> (Session, Receiver<Event>, Receiver<TimerEvent>) {
        let (writer, reader): (Sender<Event>, Receiver<Event>) = channel();
        let (timer_writer, timer_reader): (Sender<TimerEvent>, Receiver<TimerEvent>) = channel();
        let session = SessionBuilder::new()
            .main_writer(writer)
            .timer_writer(timer_writer)
            .screen_dimensions((80, 80))
            .build();

        loop {
            if reader.try_recv().is_err() {
                break;
            }
        }

        (session, reader, timer_reader)
    }

    #[test]
    fn test_event_logging() {
        let (mut session, _reader, _timer_reader) = build_session();
        let mut logger = MockLogWriter::new();
        logger
            .expect_log_str()
            .with(eq("prefix test line"))
            .returning(|_| Ok(()));
        logger
            .expect_log_line()
            .with(eq("prefix "), eq(Line::from("test line")))
            .returning(|_, _| Ok(()));
        session.logger = Arc::new(Mutex::new(logger));
        let handler = EventHandler::from(&session);
        let _ = handler.log_str("prefix ", "test line");
        let _ = handler.log_line("prefix ", &Line::from("test line"));
    }

    #[test]
    fn test_scrolling() {
        let (session, _reader, _timer_reader) = build_session();
        let mut screen = MockUserInterface::new();
        screen.expect_scroll_up().times(1).returning(|| Ok(()));
        screen.expect_scroll_top().times(1).returning(|| Ok(()));
        screen.expect_scroll_down().times(1).returning(|| Ok(()));
        screen.expect_reset_scroll().times(1).returning(|| Ok(()));
        screen
            .expect_scroll_lock()
            .times(1)
            .with(eq(true))
            .returning(|_| Ok(()));
        screen
            .expect_scroll_lock()
            .times(1)
            .with(eq(false))
            .returning(|_| Ok(()));
        let handler = EventHandler::from(&session);
        let mut screen: Box<dyn UserInterface> = Box::new(screen);
        assert!(handler
            .handle_scroll_events(Event::ScrollUp, &mut screen)
            .is_ok());
        assert!(handler
            .handle_scroll_events(Event::ScrollDown, &mut screen)
            .is_ok());
        assert!(handler
            .handle_scroll_events(Event::ScrollTop, &mut screen)
            .is_ok());
        assert!(handler
            .handle_scroll_events(Event::ScrollBottom, &mut screen)
            .is_ok());
        assert!(handler
            .handle_scroll_events(Event::ScrollLock(true), &mut screen)
            .is_ok());
        assert!(handler
            .handle_scroll_events(Event::ScrollLock(false), &mut screen)
            .is_ok());
    }

    #[test]
    fn test_find() {
        let (session, _reader, _timer_reader) = build_session();
        let re = Regex::new("test", None).unwrap();
        let mut screen = MockUserInterface::new();
        screen
            .expect_find_down()
            .times(1)
            .withf(|other| *other == Regex::new("test", None).unwrap())
            .returning(|_| Ok(()));
        screen
            .expect_find_up()
            .times(1)
            .withf(|other| *other == Regex::new("test", None).unwrap())
            .returning(|_| Ok(()));
        let handler = EventHandler::from(&session);
        let mut screen: Box<dyn UserInterface> = Box::new(screen);
        assert!(handler
            .handle_scroll_events(Event::FindBackward(re.clone()), &mut screen)
            .is_ok());
        assert!(handler
            .handle_scroll_events(Event::FindForward(re), &mut screen)
            .is_ok());
    }

    #[test]
    fn pending_connection_status_stays_in_its_world() {
        let (session, _reader, _timer_reader) = build_session();
        let id = {
            let mut worlds = session.world_manager.lock().unwrap();
            worlds.ensure_world("a", None);
            worlds.active_world = "a".into();
            worlds.ensure_world("b", None);
            worlds.active_world = "a".into();
            let b = worlds.worlds.get_mut("b").unwrap();
            b.connecting = true;
            let id = b.connection.lock().unwrap().id;
            id
        };
        let mut handler = EventHandler::from(&session);
        // No screen calls are permitted for background progress or failure.
        let mut screen: Box<dyn UserInterface> = Box::new(MockUserInterface::new());
        handler
            .handle_output_events(
                Event::WorldInfo("b".into(), id, "Looking up hostname example.com".into()),
                &mut screen,
            )
            .unwrap();
        handler
            .handle_server_events(
                Event::ConnectionFailed("b".into(), id, "lookup failed".into()),
                &mut screen,
            )
            .unwrap();
        let worlds = session.world_manager.lock().unwrap();
        assert_eq!(worlds.active_world, "a");
        let b = worlds.worlds.get("b").unwrap();
        assert!(!b.connecting);
        let history = b.tab_set.lock().unwrap().take_active_history();
        assert!(history
            .get(0)
            .line()
            .contains("Looking up hostname example.com"));
        assert!(history
            .get(1)
            .line()
            .contains("Failed to connect to b: lookup failed"));
    }

    #[test]
    fn remote_disconnect_is_visible_on_a_filtered_active_tab() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (session, _reader, _timer_reader) = build_session();
        let mut connection = crate::net::MudConnection::new();
        connection
            .connect_with_progress(
                "127.0.0.1",
                listener.local_addr().unwrap().port(),
                false,
                crate::net::CertificateValidation::DangerousDisabled,
                |_| Ok(()),
            )
            .unwrap();
        let id = connection.id;
        let _server = listener.accept().unwrap().0;
        let tab_set = session.active_world_tab_set();
        {
            let mut worlds = session.world_manager.lock().unwrap();
            *worlds.get_active_world_mut().connection.lock().unwrap() = connection;
        }
        {
            let mut tabs = tab_set.lock().unwrap();
            tabs.create("chat", TabOpts::default()).unwrap();
            tabs.add_filter("chat", "^chat:").unwrap();
            assert!(tabs.take_for_switch("chat").unwrap().is_some());
            tabs.complete_switch(crate::ui::History::new()).unwrap();
        }

        let mut handler = EventHandler::from(&session);
        let mut screen = MockUserInterface::new();
        screen
            .expect_print_output()
            .times(1)
            .withf(|line| {
                line.line().contains("Disconnected from console")
                    && line.world.as_deref() == Some(crate::session::CONSOLE)
            })
            .return_const(());
        screen
            .expect_set_tab_indicator()
            .times(1)
            .returning(|_| Ok(()));
        screen
            .expect_set_host()
            .with(eq(""), eq(0))
            .times(1)
            .returning(|_, _| Ok(()));
        screen.expect_clear_tags().times(1).returning(|| Ok(()));
        screen.expect_print_prompt().times(1).return_const(());
        let mut screen: Box<dyn UserInterface> = Box::new(screen);

        handler
            .handle_server_events(
                Event::Disconnected(crate::session::CONSOLE.into(), id),
                &mut screen,
            )
            .unwrap();
    }

    #[test]
    fn background_connection_completion_and_disconnect_stay_in_buffer() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (session, _reader, _timer_reader) = build_session();
        let mut connection = crate::net::MudConnection::new();
        connection
            .connect_with_progress(
                "127.0.0.1",
                listener.local_addr().unwrap().port(),
                false,
                crate::net::CertificateValidation::DangerousDisabled,
                |_| Ok(()),
            )
            .unwrap();
        let id = connection.id;
        let _server = listener.accept().unwrap().0;
        {
            let mut worlds = session.world_manager.lock().unwrap();
            worlds.ensure_world("a", None);
            worlds.active_world = "a".into();
            worlds.ensure_world("b", None);
            worlds.active_world = "a".into();
            let b = worlds.worlds.get_mut("b").unwrap();
            *b.connection.lock().unwrap() = connection;
            b.connecting = true;
        }
        let mut handler = EventHandler::from(&session);
        let mut screen: Box<dyn UserInterface> = Box::new(MockUserInterface::new());
        handler
            .handle_server_events(Event::Connected("b".into(), id), &mut screen)
            .unwrap();
        assert_eq!(session.active_world_name(), "a");
        handler
            .handle_server_events(Event::Disconnected("b".into(), id), &mut screen)
            .unwrap();
        let worlds = session.world_manager.lock().unwrap();
        assert_eq!(worlds.active_world, "a");
        let b = &worlds.worlds["b"];
        assert!(!b.connection.lock().unwrap().connected());
        let history = b.tab_set.lock().unwrap().take_active_history();
        assert!(history.get(0).line().contains("Connected to b"));
        assert!(history.get(1).line().contains("Disconnected from b"));
    }

    #[test]
    fn dc_keeps_unread_world_then_closes_disconnected_world() {
        let (session, _reader, _timer_reader) = build_session();
        let id = {
            let mut worlds = session.world_manager.lock().unwrap();
            worlds.ensure_world("a", None);
            worlds.active_world = "a".into();
            worlds.ensure_world("b", None);
            worlds.active_world = "a".into();
            let b = worlds.worlds.get_mut("b").unwrap();
            b.connecting = true;
            b.tab_set
                .lock()
                .unwrap()
                .route_background(&Line::from("unseen"));
            let id = b.connection.lock().unwrap().id;
            id
        };
        let mut handler = EventHandler::from(&session);
        let mut screen: Box<dyn UserInterface> = Box::new(MockUserInterface::new());
        handler
            .handle_server_events(Event::CloseWorld(Some("b".into())), &mut screen)
            .unwrap();
        {
            let worlds = session.world_manager.lock().unwrap();
            assert!(worlds.worlds.contains_key("b"));
            assert!(!worlds.worlds["b"].connecting);
        }
        handler
            .handle_server_events(Event::CloseWorld(Some("b".into())), &mut screen)
            .unwrap();
        assert!(!session
            .world_manager
            .lock()
            .unwrap()
            .worlds
            .contains_key("b"));
        // Late completion/failure/disconnect messages must not recreate the world.
        handler
            .handle_server_events(Event::Connected("b".into(), id), &mut screen)
            .unwrap();
        handler
            .handle_server_events(
                Event::ConnectionFailed("b".into(), id, "late".into()),
                &mut screen,
            )
            .unwrap();
        handler
            .handle_server_events(Event::Disconnected("b".into(), id), &mut screen)
            .unwrap();
        handler
            .handle_output_events(Event::WorldInfo("b".into(), id, "late".into()), &mut screen)
            .unwrap();
        assert_eq!(session.active_world_name(), "a");
    }

    #[test]
    fn dc_closes_active_pending_world_and_selects_next() {
        let (session, _reader, _timer_reader) = build_session();
        {
            let mut worlds = session.world_manager.lock().unwrap();
            worlds.ensure_world("a", None);
            worlds.active_world = "a".into();
            worlds.ensure_world("b", None);
            worlds.active_world = "a".into();
            worlds.worlds.get_mut("a").unwrap().connecting = true;
        }
        let mut handler = EventHandler::from(&session);
        let mut screen = MockUserInterface::new();
        screen.expect_replace_top_area().returning(|_| Ok(()));
        screen.expect_set_show_tags().returning(|_| Ok(()));
        screen.expect_set_tag_mask().return_const(());
        screen.expect_set_history_capacity().return_const(());
        screen.expect_print_prompt_input().return_const(());
        screen
            .expect_print_output()
            .times(1)
            .withf(|l| l.line().contains("Disconnected from a"))
            .returning({
                let tabs = session.world_manager.lock().unwrap().worlds["a"]
                    .tab_set
                    .clone();
                move |line| {
                    tabs.lock()
                        .unwrap()
                        .activity
                        .lock()
                        .unwrap()
                        .pending
                        .remove(&line.id);
                }
            });
        screen.expect_set_host().times(2).returning(|_, _| Ok(()));
        screen.expect_clear_tags().times(2).returning(|| Ok(()));
        screen.expect_print_prompt().times(1).return_const(());
        screen
            .expect_restore_world()
            .times(1)
            .returning(|_, _, _, _| Ok(()));
        screen
            .expect_swap_history()
            .times(1)
            .returning(|_| Ok(crate::ui::History::new()));
        screen
            .expect_set_tab_indicator()
            .times(1)
            .returning(|_| Ok(()));
        let mut screen: Box<dyn UserInterface> = Box::new(screen);
        handler
            .handle_server_events(Event::CloseWorld(None), &mut screen)
            .unwrap();
        let worlds = session.world_manager.lock().unwrap();
        assert_eq!(worlds.active_world, "b");
        assert!(!worlds.worlds.contains_key("a"));
    }

    #[test]
    fn dc_closes_last_disconnected_world_even_with_unread_output() {
        let (session, _reader, _timer_reader) = build_session();
        {
            let mut worlds = session.world_manager.lock().unwrap();
            worlds.ensure_world("a", None);
            worlds.active_world = "a".into();
            let world = worlds.worlds.get_mut("a").unwrap();
            let mut tabs = world.tab_set.lock().unwrap();
            tabs.create("chat", crate::tabs::TabOpts::default())
                .unwrap();
            tabs.output_to("chat", &Line::from("unread")).unwrap();
        }
        let mut handler = EventHandler::from(&session);
        let mut screen = MockUserInterface::new();
        screen.expect_clear_tags().returning(|| Ok(()));
        screen.expect_replace_top_area().returning(|_| Ok(()));
        screen.expect_set_show_tags().returning(|_| Ok(()));
        screen.expect_set_tag_mask().return_const(());
        screen.expect_set_history_capacity().return_const(());
        screen.expect_print_prompt_input().return_const(());
        screen
            .expect_restore_world()
            .times(1)
            .returning(|_, _, _, _| Ok(()));
        screen
            .expect_swap_history()
            .times(1)
            .returning(|_| Ok(crate::ui::History::new()));
        screen.expect_set_host().times(1).returning(|_, _| Ok(()));
        screen
            .expect_set_tab_indicator()
            .times(1)
            .returning(|_| Ok(()));

        let mut screen: Box<dyn UserInterface> = Box::new(screen);
        handler
            .handle_server_events(Event::CloseWorld(None), &mut screen)
            .unwrap();
        let worlds = session.world_manager.lock().unwrap();
        assert_eq!(worlds.active_world, crate::session::CONSOLE);
        assert_eq!(worlds.worlds.len(), 1);
        assert!(!worlds.worlds.contains_key("a"));
    }

    #[test]
    fn stale_disconnect_does_not_cancel_new_attempt() {
        let (session, _reader, _timer_reader) = build_session();
        let mut handler = EventHandler::from(&session);
        let old_id = {
            let mut worlds = session.world_manager.lock().unwrap();
            worlds.ensure_world("a", None);
            worlds.active_world = "a".into();
            let world = worlds.worlds.get_mut("a").unwrap();
            let old_id = world.connection.lock().unwrap().id;
            *world.connection.lock().unwrap() = crate::net::MudConnection::new();
            world.connecting = true;
            old_id
        };
        let mut screen: Box<dyn UserInterface> = Box::new(MockUserInterface::new());
        handler
            .handle_server_events(Event::Disconnected("a".into(), old_id), &mut screen)
            .unwrap();
        assert!(session.world_manager.lock().unwrap().worlds["a"].connecting);
    }

    #[test]
    fn background_prompts_are_hidden_and_restored_on_switch() {
        let (session, _reader, _timer_reader) = build_session();
        {
            let mut worlds = session.world_manager.lock().unwrap();
            worlds.ensure_world("a", None);
            worlds.active_world = "a".into();
            worlds.ensure_world("b", None);
            worlds.active_world = "a".into();
        }
        let handler = EventHandler::from(&session);
        let mut screen = MockUserInterface::new();
        screen.expect_clear_tags().returning(|| Ok(()));
        screen.expect_replace_top_area().returning(|_| Ok(()));
        screen.expect_set_show_tags().returning(|_| Ok(()));
        screen.expect_set_tag_mask().return_const(());
        screen.expect_set_history_capacity().return_const(());
        screen.expect_print_prompt_input().return_const(());
        let mut sequence = mockall::Sequence::new();
        screen
            .expect_print_prompt()
            .withf(|line| line.line() == "A>" && line.world.as_deref() == Some("a"))
            .times(1)
            .in_sequence(&mut sequence)
            .return_const(());
        for (world, text, unread) in [("b", "B>", true), ("a", "A>", false)] {
            screen
                .expect_restore_world()
                .withf(move |name, _, line, fresh| {
                    name == world
                        && line.line() == text
                        && line.world.as_deref() == Some(world)
                        && *fresh == unread
                })
                .times(1)
                .in_sequence(&mut sequence)
                .returning(|_, _, _, _| Ok(()));
        }
        screen
            .expect_swap_history()
            .times(2)
            .returning(|_| Ok(crate::ui::History::new()));
        screen.expect_set_host().times(2).returning(|_, _| Ok(()));
        screen
            .expect_set_tab_indicator()
            .times(2)
            .returning(|_| Ok(()));
        let mut screen: Box<dyn UserInterface> = Box::new(screen);
        handler
            .handle_output_events(Event::Prompt("a".into(), Line::from("A>")), &mut screen)
            .unwrap();
        handler
            .handle_output_events(Event::Prompt("b".into(), Line::from("B>")), &mut screen)
            .unwrap();
        handler
            .handle_output_events(Event::CycleWorld(true), &mut screen)
            .unwrap();
        assert_eq!(session.world_manager.lock().unwrap().active_world, "b");
        handler
            .handle_output_events(Event::CycleWorld(false), &mut screen)
            .unwrap();
        assert_eq!(session.world_manager.lock().unwrap().active_world, "a");
    }

    #[test]
    fn test_output() {
        let (mut session, _reader, _timer_reader) = build_session();
        let mut logger = MockLogWriter::new();
        logger.expect_log_line().times(3).returning(|_, _| Ok(()));
        logger.expect_log_str().times(2).returning(|_| Ok(()));
        session.logger = Arc::new(Mutex::new(logger));
        let handler = EventHandler::from(&session);

        let mut screen = MockUserInterface::new();
        let mut expected_mud_line = Line::from("Output line");
        expected_mud_line.world = Some(crate::session::CONSOLE.to_string());
        screen
            .expect_print_output()
            .with(eq(expected_mud_line))
            .times(1)
            .return_const(());
        screen
            .expect_print_output()
            .with(eq(Line::from("Output line")))
            .times(1)
            .return_const(());

        screen.expect_print_prompt().times(1).return_const(());
        screen.expect_print_prompt_input().times(1).return_const(());
        screen
            .expect_print_output()
            .withf(|line| {
                line.line().contains("info message") || line.line().contains("error message")
            })
            .times(2)
            .return_const(());

        let line = Line::from("Output line");
        let mut screen: Box<dyn UserInterface> = Box::new(screen);
        assert!(handler
            .handle_output_events(
                Event::MudOutput(crate::session::CONSOLE.to_string(), line.clone()),
                &mut screen
            )
            .is_ok());
        assert!(handler
            .handle_output_events(Event::Output(line), &mut screen)
            .is_ok());
        assert!(handler
            .handle_output_events(
                Event::Prompt(crate::session::CONSOLE.to_string(), Line::from("")),
                &mut screen
            )
            .is_ok());
        assert!(handler
            .handle_output_events(
                Event::UserInputBuffer(String::from("prompt"), 5),
                &mut screen
            )
            .is_ok());
        assert!(handler
            .handle_output_events(Event::Info("info message".to_string()), &mut screen)
            .is_ok());
        assert!(handler
            .handle_output_events(Event::Error("error message".to_string()), &mut screen)
            .is_ok());
    }

    #[test]
    fn test_spawn_quit_confirm_timeout_thread() {
        let (session, reader, _) = build_session();

        let handle = spawn_quit_confirm_timeout_thread(
            session.main_writer.clone(),
            time::Duration::from_millis(500),
        )
        .expect("unexpected err spawning quit confirm thread");

        handle
            .join()
            .expect("failed to join on quit confirm thread");
        let event = reader.recv().expect("failed to recv event");
        assert_eq!(event, Event::QuitConfirmTimeout);
    }

    #[test]
    fn test_no_echo() {
        let (mut session, _reader, _) = build_session();

        // We expect log lines to be generated twice: both with and without
        // the echo_input setting enabled.
        let mut logger = MockLogWriter::new();
        logger.expect_log_line().times(2).returning(|_, _| Ok(()));
        logger.expect_log_str().times(2).returning(|_| Ok(()));
        session.logger = Arc::new(Mutex::new(logger));

        let mut input_line = Line::from("Input line");
        input_line.world = Some(crate::session::CONSOLE.into());
        let mut screen = MockUserInterface::new();
        screen.expect_print_output().times(2).return_const(());
        // We only expect print_send() to be called on the UI only **one** time,
        // when the echo_input setting is enabled.
        screen
            .expect_print_send()
            .with(eq(input_line.clone()))
            .times(1)
            .return_const(());

        let mut handler = EventHandler::from(&session);
        let mut screen: Box<dyn UserInterface> = Box::new(screen);
        let mut send_event = || {
            assert!(handler
                .handle_server_events(Event::ServerInput(None, input_line.clone()), &mut screen,)
                .is_ok());
        };

        session
            .world_manager
            .lock()
            .unwrap()
            .worlds
            .get_mut(crate::session::CONSOLE)
            .unwrap()
            .options
            .settings
            .insert("echo_input".into(), true);
        send_event();
        session
            .world_manager
            .lock()
            .unwrap()
            .worlds
            .get_mut(crate::session::CONSOLE)
            .unwrap()
            .options
            .settings
            .insert("echo_input".into(), false);
        send_event();
    }
}

#[cfg(test)]
mod multi_world_runtime_tests {
    use super::*;
    use crate::session::{SessionBuilder, CONSOLE};
    use crate::ui::HeadlessScreen;
    use std::sync::{Arc, Mutex};

    fn setup() -> (
        Session,
        EventHandler,
        Box<dyn UserInterface>,
        Receiver<Event>,
    ) {
        let (tx, rx) = channel();
        let (timer, _) = channel();
        let session = SessionBuilder::new()
            .main_writer(tx)
            .timer_writer(timer)
            .screen_dimensions((80, 24))
            .build();
        {
            let mut worlds = session.world_manager.lock().unwrap();
            worlds.ensure_world("a", None);
            worlds.ensure_world("b", None);
        }
        rx.try_iter().for_each(drop);
        let history = session
            .active_world_tab_set()
            .lock()
            .unwrap()
            .take_active_history();
        let screen: Box<dyn UserInterface> = Box::new(HeadlessScreen::new(history));
        (session.clone(), EventHandler::from(&session), screen, rx)
    }

    #[test]
    fn new_world_completes_client_commands() {
        let (session, handler, mut screen, _rx) = setup();
        handler.switch_to_world("a", &mut screen).unwrap();
        let mut draft = session.command_buffer.lock().unwrap();
        draft.set("/listso".into());
        draft.tab_complete();
        assert_eq!(draft.get_buffer(), "/listsockets");
    }

    #[test]
    fn editor_draft_cursor_and_mask_return_to_their_world() {
        let (session, handler, mut screen, _rx) = setup();
        handler.switch_to_world("a", &mut screen).unwrap();
        {
            let mut draft = session.command_buffer.lock().unwrap();
            draft.set("alpha".into());
            draft.set_pos(2);
            let mut mask = crate::model::PromptMask::new();
            mask.insert(0, "*".into());
            draft.set_mask(mask);
        }
        handler.switch_to_world("b", &mut screen).unwrap();
        assert_eq!(session.command_buffer.lock().unwrap().get_buffer(), "");
        session.command_buffer.lock().unwrap().set("beta".into());
        handler.switch_to_world("a", &mut screen).unwrap();
        let draft = session.command_buffer.lock().unwrap();
        assert_eq!(draft.get_buffer(), "alpha");
        assert_eq!(draft.get_pos(), 2);
        assert!(!draft.get_mask().is_empty());
    }

    #[test]
    fn unavailable_user_send_preserves_draft_in_its_destination() {
        let (session, mut handler, mut screen, rx) = setup();
        handler.switch_to_world("a", &mut screen).unwrap();
        let mut line = Line::from("north");
        line.flags.source = Some("user".into());
        handler
            .handle_server_events(Event::ServerInput(Some("a".into()), line), &mut screen)
            .unwrap();
        assert_eq!(session.command_buffer.lock().unwrap().get_buffer(), "north");
        assert!(!rx
            .try_iter()
            .any(|event| matches!(event, Event::ServerSend(_, _))));
    }

    #[test]
    fn repeat_pending_connect_selects_without_changing_attempt() {
        let (session, mut handler, mut screen, _rx) = setup();
        let definition = Connection::with_name("localhost", 7777, false, false, Some("a".into()));
        let id = {
            let mut worlds = session.world_manager.lock().unwrap();
            let world = worlds.worlds.get_mut("a").unwrap();
            world.definition = Some(definition.clone());
            world.connecting = true;
            let id = world.connection.lock().unwrap().id;
            id
        };
        handler
            .handle_server_events(Event::Connect(definition), &mut screen)
            .unwrap();
        assert_eq!(session.active_world_name(), "a");
        assert!(handler.current_connection("a", id));
    }

    #[test]
    fn manual_disconnect_cancels_retry_and_stale_retry_cannot_reopen_buffer() {
        let (session, mut handler, mut screen, _rx) = setup();
        let (id, epoch) = {
            let mut worlds = session.world_manager.lock().unwrap();
            let world = worlds.worlds.get_mut("a").unwrap();
            world.retry_pending = true;
            world.options.reconnect = true;
            (world.id, world.retry_epoch)
        };
        handler
            .handle_server_events(Event::Disconnect(Some("a".into())), &mut screen)
            .unwrap();
        handler.retry_world("a", id, epoch, &mut screen).unwrap();
        let worlds = session.world_manager.lock().unwrap();
        assert!(!worlds.worlds["a"].connecting);
        assert!(!worlds.worlds["a"].retry_pending);
    }

    #[test]
    fn stale_network_and_script_events_are_discarded_after_replacement() {
        let (session, _handler, _screen, _rx) = setup();
        let (id, epoch, attempt) = {
            let worlds = session.world_manager.lock().unwrap();
            let world = &worlds.worlds["a"];
            let attempt = world.connection.lock().unwrap().id;
            (world.id, world.scope_epoch, attempt)
        };
        {
            let mut worlds = session.world_manager.lock().unwrap();
            *worlds
                .worlds
                .get_mut("a")
                .unwrap()
                .connection
                .lock()
                .unwrap() = crate::net::MudConnection::new();
        }
        for inner in [
            Event::AddTag("STALE".into()),
            Event::ProtoEnabled("a".into(), 201),
            Event::MudOutput("a".into(), Line::from("stale")),
            Event::Prompt("a".into(), Line::from("stale")),
        ] {
            assert!(session
                .unwrap_event(Event::Network("a".into(), attempt, Box::new(inner)))
                .is_none());
        }
        {
            let mut worlds = session.world_manager.lock().unwrap();
            worlds.worlds.remove("a");
            worlds.ensure_world("a", None);
        }
        assert!(session
            .unwrap_event(Event::Owned(
                "a".into(),
                id,
                epoch,
                Box::new(Event::AddTag("STALE".into()))
            ))
            .is_none());
    }

    #[test]
    fn background_ui_changes_remain_with_origin_and_numeric_selector_works() {
        let (session, handler, mut screen, _rx) = setup();
        session.world_manager.lock().unwrap().event_world = Some("a".into());
        handler
            .handle_output_events(Event::AddTag("GMCP".into()), &mut screen)
            .unwrap();
        {
            let worlds = session.world_manager.lock().unwrap();
            assert!(worlds.worlds["a"].tags.contains("GMCP"));
            assert!(worlds.worlds["b"].tags.is_empty());
        }
        let id = session.world_manager.lock().unwrap().worlds["a"].id;
        handler
            .switch_to_world(&id.to_string(), &mut screen)
            .unwrap();
        assert_eq!(session.active_world_name(), "a");
    }

    #[test]
    fn unread_is_counted_once_across_tabs_and_acknowledged_by_page() {
        let (session, handler, mut screen, _rx) = setup();
        let tabs = session.world_manager.lock().unwrap().worlds["a"]
            .tab_set
            .clone();
        {
            let mut tabs = tabs.lock().unwrap();
            tabs.create("copy", TabOpts::default()).unwrap();
            tabs.add_filter("copy", ".*").unwrap();
        }
        for n in 0..20 {
            handler
                .handle_output_events(
                    Event::Output({
                        let mut line = Line::from(format!("line {n}"));
                        line.world = Some("a".into());
                        line
                    }),
                    &mut screen,
                )
                .unwrap();
        }
        let activity = tabs.lock().unwrap().activity.clone();
        assert_eq!(activity.lock().unwrap().unread(), 20);
        let mut history = tabs.lock().unwrap().take_active_history();
        assert_eq!(history.first_unread(), Some(0));
        history.mark_read(0, 5);
        assert_eq!(activity.lock().unwrap().unread(), 15);
        assert_eq!(history.first_unread(), Some(5));
        history.set_capacity(10);
        // A mirrored tab still holds the unread lines removed from main.
        assert_eq!(activity.lock().unwrap().unread(), 15);
        assert_eq!(activity.lock().unwrap().evicted, 0);
        tabs.lock().unwrap().update_histories(None, Some(10));
        assert_eq!(activity.lock().unwrap().unread(), 10);
        assert_eq!(activity.lock().unwrap().evicted, 5);
        history.show_eviction_notice();
        assert!(history.get(0).line().contains("5 unread lines"));
    }

    #[test]
    fn gagged_output_does_not_create_activity() {
        let (session, handler, mut screen, _rx) = setup();
        let mut line = Line::from("hidden");
        line.flags.gag = true;
        line.world = Some("a".into());
        handler
            .handle_output_events(Event::Output(line), &mut screen)
            .unwrap();
        assert_eq!(
            session.world_manager.lock().unwrap().worlds["a"]
                .tab_set
                .lock()
                .unwrap()
                .activity
                .lock()
                .unwrap()
                .unread(),
            0
        );
    }

    #[test]
    fn activity_fallback_skips_closed_buffers() {
        let (session, mut handler, mut screen, _rx) = setup();
        handler.switch_to_world("a", &mut screen).unwrap();
        handler.switch_to_world("b", &mut screen).unwrap();
        handler.close_world("b", &mut screen).unwrap();
        assert_eq!(session.active_world_name(), CONSOLE);
        handler.next_activity(&mut screen).unwrap();
        assert_eq!(session.active_world_name(), "a");
    }

    #[test]
    fn activity_jump_is_fifo_and_falls_back_to_previous_buffer() {
        let (session, handler, mut screen, _rx) = setup();
        for name in ["b", "a"] {
            let mut line = Line::from(name);
            line.world = Some(name.into());
            handler
                .handle_output_events(Event::Output(line), &mut screen)
                .unwrap();
        }
        handler.next_activity(&mut screen).unwrap();
        assert_eq!(session.active_world_name(), "b");
        handler.next_activity(&mut screen).unwrap();
        assert_eq!(session.active_world_name(), "a");
        handler.next_activity(&mut screen).unwrap();
        assert_eq!(session.active_world_name(), "b");
        handler.switch_to_world(CONSOLE, &mut screen).unwrap();
        assert!(session
            .world_manager
            .lock()
            .unwrap()
            .worlds
            .contains_key(CONSOLE));
    }

    #[test]
    fn failed_associated_script_aborts_attempt_and_rolls_back_aliases() {
        let (session, mut handler, mut screen, rx) = setup();
        let id = session.world_manager.lock().unwrap().worlds["a"].id;
        let path = std::env::temp_dir().join(format!("blight-failed-world-{id}.lua"));
        std::fs::write(&path, "alias.add('^partial$', function() end); blight.output('partial output'); error('load failed')").unwrap();
        let mut definition =
            Connection::with_name("localhost", 7777, false, false, Some("a".into()));
        definition.options.script = Some(path.to_string_lossy().into());
        handler
            .handle_server_events(Event::Connect(definition), &mut screen)
            .unwrap();
        std::fs::remove_file(path).unwrap();
        let mut line = Line::from("partial");
        line.world = Some("a".into());
        session.lua_script.lock().unwrap().on_mud_input(&mut line);
        assert!(!line.flags.matched);
        assert!(!session.world_manager.lock().unwrap().worlds["a"].connecting);
        assert!(session
            .lua_script
            .lock()
            .unwrap()
            .get_output_lines()
            .is_empty());
        assert!(!rx
            .try_iter()
            .any(|event| matches!(event, Event::Connected(_, _))));
    }

    #[test]
    fn world_logs_are_independent() {
        let (session, handler, mut screen, _rx) = setup();
        for name in ["a", "b"] {
            let mut logger = crate::io::MockLogWriter::new();
            let expected = name.to_string();
            logger
                .expect_log_line()
                .times(1)
                .withf(move |_, line| line.line() == expected)
                .returning(|_, _| Ok(()));
            session
                .world_manager
                .lock()
                .unwrap()
                .worlds
                .get_mut(name)
                .unwrap()
                .logger = Arc::new(Mutex::new(logger));
        }
        for name in ["a", "b"] {
            handler
                .handle_output_events(Event::MudOutput(name.into(), Line::from(name)), &mut screen)
                .unwrap();
        }
    }

    #[test]
    fn shutdown_invalidates_pending_connections_and_retries_in_all_worlds() {
        let (mut session, _handler, _screen, _rx) = setup();
        {
            let mut worlds = session.world_manager.lock().unwrap();
            for world in worlds.worlds.values_mut() {
                world.connecting = true;
                world.retry_pending = true;
            }
        }
        session.shutdown_worlds();
        let worlds = session.world_manager.lock().unwrap();
        assert!(worlds.shutting_down);
        assert!(worlds
            .worlds
            .values()
            .all(|w| !w.connecting && !w.retry_pending));
    }
}
