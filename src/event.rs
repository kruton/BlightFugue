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
use std::sync::atomic::Ordering;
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
    AddTag(String),
    SwitchWorld(String),
    CycleWorld(bool),
    AddTimedEvent(chrono::Duration, Option<u32>, u32, bool),
    ClearTags,
    ClearTimers,
    Connect(Connection),
    Connected(String, u16),
    ConnectionFailed(String, u16, String),
    WorldInfo(String, u16, String),
    Disconnected(String, u16),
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
    StatusAreaHeight(u16),
    StatusLine(usize, String),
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
    fn route_and_print(
        &self,
        world_name: &str,
        line: &Line,
        screen: &mut Box<dyn UserInterface>,
    ) -> bool {
        let (is_active_world, tab_set_arc) = {
            let worlds = self.session.world_manager.lock().unwrap();
            let is_active = world_name.is_empty() || worlds.active_world == world_name;
            let target = if is_active {
                &worlds.active_world
            } else {
                world_name
            };
            let tab_set = worlds.worlds.get(target).map(|w| w.tab_set.clone());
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
                    tab_set.route_background(line);
                }
                false
            }
        } else {
            false
        }
    }

    fn world_info(&self, world: &str, message: &str, screen: &mut Box<dyn UserInterface>) {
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

    fn current_connection(&self, name: &str, id: u16) -> bool {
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
            self.world_info(name, &format!("Disconnected from {name}"), screen);
            if let Ok(mut script) = self.session.lua_script.lock() {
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

    fn close_world(&mut self, name: &str, screen: &mut Box<dyn UserInterface>) -> Result {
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
                .list()
                .iter()
                .any(|t| t.unread > 0);
            unread
        };
        if was_open && unread {
            return Ok(());
        }
        // Switch before removal so the UI's history belongs to the right world.
        if self.session.active_world_name() == name {
            let next = {
                let mut worlds = self.session.world_manager.lock().unwrap();
                if worlds.worlds.len() == 1 {
                    if name == "default" {
                        // Keep an empty offline buffer when the final world closes.
                        worlds.worlds.insert(
                            "default".into(),
                            crate::session::World::new("default", self.session._codec, true),
                        );
                        drop(worlds);
                        screen.swap_history(crate::ui::History::new())?;
                        screen.set_host("", 0)?;
                        screen.clear_tags()?;
                        screen.print_prompt(&Line::from(""));
                        self.refresh_tab_indicator(screen);
                        return Ok(());
                    }
                    worlds.worlds.insert(
                        "default".into(),
                        crate::session::World::new("default", self.session._codec, false),
                    );
                }
                worlds.adjacent_world(true).unwrap()
            };
            self.switch_to_world(&next, screen)?;
        }
        self.session
            .world_manager
            .lock()
            .unwrap()
            .worlds
            .remove(name);
        Ok(())
    }

    /// Push a fresh tabs snapshot to the screen indicator. Called after
    /// any TabCommand mutation (Create / Switch / SetLabel / OutputTo)
    /// that changes user-visible state.
    fn refresh_tab_indicator(&self, screen: &mut Box<dyn UserInterface>) {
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
            let old_history = screen.swap_history(crate::ui::History::new())?;
            old_tab_set
                .lock()
                .unwrap()
                .stash_active_history(old_history);
        }
        let old_status_lines = screen.swap_status_lines(Vec::new())?;
        if let Some(old_world) = self
            .session
            .world_manager
            .lock()
            .unwrap()
            .worlds
            .get_mut(&active)
        {
            old_world.status_lines = old_status_lines;
        }

        // 2. Set active_world
        let mut worlds = self.session.world_manager.lock().unwrap();
        worlds.active_world = target_world_name.to_string();
        let new_world = worlds.worlds.get_mut(target_world_name).unwrap();
        new_world.unread_prompt = false;
        let new_tab_set = new_world.tab_set.clone();
        let status_lines = new_world.status_lines.clone();
        let prompt = new_world.prompt.clone();
        let conn = new_world.connection.lock().unwrap();
        let host = conn.host.clone();
        let port = conn.port;
        drop(conn);
        drop(worlds);

        // 3. Take active history from new world's TabSet and install in screen
        let new_history = new_tab_set.lock().unwrap().take_active_history();
        screen.swap_history(new_history)?;
        screen.swap_status_lines(status_lines)?;

        // 4. Update host/port & tab indicator
        screen.set_host(&host, port)?;
        let tab_list = new_tab_set.lock().unwrap().list();
        screen.set_tab_indicator(tab_list)?;
        screen.print_prompt(&prompt);

        Ok(())
    }

    pub fn handle_server_events(
        &mut self,
        event: Event,
        screen: &mut Box<dyn UserInterface>,
    ) -> Result {
        match event {
            Event::ServerSend(world_name, data) => {
                debug!("Sending: {:?}", data);
                let writer = {
                    let worlds = self.session.world_manager.lock().unwrap();
                    let target_world = world_name
                        .clone()
                        .unwrap_or_else(|| worlds.active_world.clone());
                    worlds
                        .worlds
                        .get(&target_world)
                        .and_then(|w| w.transmit_writer.clone())
                };
                if let Some(writer) = writer {
                    let _ = writer.send(Some(data));
                } else {
                    screen.print_error("No active session. Use '/connect <host> <port>' to connect. '/help' for more commands.");
                }
                Ok(())
            }
            Event::ServerInput(world_name, mut line) => {
                let (target_world, output_buffer, telnet_parser) = {
                    let worlds = self.session.world_manager.lock().unwrap();
                    let target = world_name
                        .clone()
                        .unwrap_or_else(|| worlds.active_world.clone());
                    if let Some(world) = worlds.worlds.get(&target) {
                        (
                            target,
                            world.output_buffer.clone(),
                            world.telnet_parser.clone(),
                        )
                    } else {
                        return Ok(());
                    }
                };

                if let Ok(script) = self.session.lua_script.lock() {
                    {
                        let mut out_buf = output_buffer.lock().unwrap();
                        out_buf.input_sent();
                    }
                    script.on_mud_input(&mut line);
                    if self.session.echo_input.load(Ordering::Relaxed) {
                        screen.print_send(&line);
                    }
                    if let Ok(mut logger) = self.session.logger.lock() {
                        logger.log_line("> ", &line)?;
                    }
                    if !line.flags.matched {
                        if let Ok(mut parser) = telnet_parser.lock() {
                            if let TelnetEvents::DataSend(buffer) = parser.send_text(line.line()) {
                                let data = if let Some(codec) = self.session._codec {
                                    let text = std::str::from_utf8(&buffer).unwrap_or_default();
                                    let (encoded, _, _) = codec.encode(text);
                                    Bytes::copy_from_slice(&encoded)
                                } else {
                                    buffer
                                };
                                self.session
                                    .main_writer
                                    .send(Event::ServerSend(Some(target_world), data))?;
                            }
                        }
                    }
                    script.get_output_lines().iter().for_each(|l| {
                        screen.print_output(l);
                    });
                }
                Ok(())
            }
            Event::Connect(connection) => {
                let world_name = connection
                    .name
                    .clone()
                    .unwrap_or_else(|| connection.host.clone());
                self.disconnect_world(&world_name, screen)?;
                let mut pending = crate::net::MudConnection::new();
                pending.host = connection.host.clone();
                pending.port = connection.port;
                pending.tls = connection.tls;
                pending.tls_validation = connection.verify_cert.into();
                pending.name = connection.name.clone();
                {
                    let mut worlds = self.session.world_manager.lock().unwrap();
                    worlds.ensure_world(&world_name, self.session._codec);
                    let world = worlds.worlds.get_mut(&world_name).unwrap();
                    let mut conn = world.connection.lock().unwrap();
                    conn.id = pending.id;
                    conn.host = pending.host.clone();
                    conn.port = pending.port;
                    conn.tls = pending.tls;
                    conn.tls_validation = pending.tls_validation;
                    conn.name = pending.name.clone();
                    world.connecting = true;
                    world.close_requested = false;
                }
                self.switch_to_world(&world_name, screen)?;
                screen.set_host(&connection.host, connection.port)?;
                spawn_connect_thread(self.session.clone(), world_name, pending);
                Ok(())
            }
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
                    script.on_connection_failed();
                    for line in script.get_output_lines() {
                        self.route_and_print(&world_name, &line, screen);
                    }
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
                    }
                }
                Ok(())
            }
            Event::Disconnect(world_name) => {
                let name = world_name.unwrap_or_else(|| self.session.active_world_name());
                self.disconnect_world(&name, screen)
            }
            Event::CloseWorld(world_name) => {
                let name = world_name.unwrap_or_else(|| self.session.active_world_name());
                self.close_world(&name, screen)
            }
            Event::Reconnect(world_name) => {
                let host = self.session.host(world_name.as_deref());
                let port = self.session.port(world_name.as_deref());
                let tls = self.session.tls(world_name.as_deref());
                let verify = self.session.verify_cert(world_name.as_deref());
                let wname = world_name.unwrap_or_else(|| {
                    self.session
                        .world_manager
                        .lock()
                        .unwrap()
                        .active_world
                        .clone()
                });
                if !host.is_empty() {
                    self.disconnect_world(&wname, screen)?;
                    let mut conn = Connection::new(&host, port, tls, verify);
                    conn.name = Some(wname);
                    self.session.main_writer.send(Event::Connect(conn))?;
                } else {
                    screen.print_error("Reconnect to what?");
                }
                Ok(())
            }
            _ => Err(BadEventRoutingError.into()),
        }
    }

    fn log_line(&self, prefix: &str, line: &Line) -> Result {
        if let Ok(mut logger) = self.session.logger.lock() {
            logger.log_line(prefix, line)?;
        }
        Ok(())
    }

    fn log_str(&self, prefix: &str, line: &str) -> Result {
        if let Ok(mut logger) = self.session.logger.lock() {
            logger.log_str(&format!("{prefix}{line}"))?;
        }
        Ok(())
    }

    fn handle_logging(&self, event: Event) -> Result {
        match event {
            Event::MudOutput(_, line) | Event::Output(line) => self.log_line("", &line),
            Event::Error(line) => self.log_str("[!!] ", &line),
            Event::Info(line) => self.log_str("[**] ", &line),
            Event::Prompt(_, prompt) => {
                self.log_line("", &prompt)?;
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub fn handle_output_events(
        &self,
        event: Event,
        screen: &mut Box<dyn UserInterface>,
    ) -> Result {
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
                let active = self.session.active_world_name();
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
                    screen.print_prompt_input(&prompt_input, command_buffer.get_pos());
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
                    screen.print_prompt_input(&prompt_input, command_buffer.get_pos());
                }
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
                screen.print_error(&msg);
                Ok(())
            }
            Event::WorldInfo(world, id, message) => {
                if self.current_connection(&world, id) {
                    self.world_info(&world, &message, screen);
                }
                Ok(())
            }
            Event::Info(msg) => {
                screen.print_info(&msg);
                Ok(())
            }
            Event::ClearTags => {
                screen.clear_tags()?;
                Ok(())
            }
            Event::AddTag(tag) => screen.add_tag(&tag),
            Event::RemoveTag(tag) => screen.remove_tag(&tag),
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
            worlds.ensure_world("b", None);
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
                line.line().contains("Disconnected from default")
                    && line.world.as_deref() == Some("default")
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
            .handle_server_events(Event::Disconnected("default".into(), id), &mut screen)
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
            worlds.ensure_world("b", None);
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
            worlds.ensure_world("b", None);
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
            worlds.ensure_world("b", None);
            worlds.worlds.get_mut("a").unwrap().connecting = true;
        }
        let mut handler = EventHandler::from(&session);
        let mut screen = MockUserInterface::new();
        screen
            .expect_print_output()
            .times(1)
            .withf(|l| l.line().contains("Disconnected from a"))
            .return_const(());
        screen.expect_set_host().times(2).returning(|_, _| Ok(()));
        screen.expect_clear_tags().times(1).returning(|| Ok(()));
        screen.expect_print_prompt().times(2).return_const(());
        screen
            .expect_swap_history()
            .times(2)
            .returning(|_| Ok(crate::ui::History::new()));
        screen
            .expect_swap_status_lines()
            .times(2)
            .returning(|_| Ok(Vec::new()));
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
            let world = worlds.worlds.get_mut("a").unwrap();
            let mut tabs = world.tab_set.lock().unwrap();
            tabs.create("chat", crate::tabs::TabOpts::default())
                .unwrap();
            tabs.output_to("chat", &Line::from("unread")).unwrap();
        }
        let mut handler = EventHandler::from(&session);
        let mut screen = MockUserInterface::new();
        screen
            .expect_swap_history()
            .times(2)
            .returning(|_| Ok(crate::ui::History::new()));
        screen
            .expect_swap_status_lines()
            .times(2)
            .returning(|_| Ok(Vec::new()));
        screen.expect_set_host().times(1).returning(|_, _| Ok(()));
        screen
            .expect_set_tab_indicator()
            .times(1)
            .returning(|_| Ok(()));
        screen.expect_print_prompt().times(1).return_const(());
        let mut screen: Box<dyn UserInterface> = Box::new(screen);
        handler
            .handle_server_events(Event::CloseWorld(None), &mut screen)
            .unwrap();
        let worlds = session.world_manager.lock().unwrap();
        assert_eq!(worlds.active_world, "default");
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
            worlds.ensure_world("b", None);
        }
        let handler = EventHandler::from(&session);
        let mut screen = MockUserInterface::new();
        let mut sequence = mockall::Sequence::new();
        for (world, text) in [("a", "A>"), ("b", "B>"), ("a", "A>")] {
            screen
                .expect_print_prompt()
                .withf(move |line| line.line() == text && line.world.as_deref() == Some(world))
                .times(1)
                .in_sequence(&mut sequence)
                .return_const(());
        }
        screen
            .expect_swap_history()
            .times(4)
            .returning(|_| Ok(crate::ui::History::new()));
        screen
            .expect_swap_status_lines()
            .times(4)
            .returning(|_| Ok(Vec::new()));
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
    fn custom_status_lines_are_restored_with_their_world() {
        let (session, _reader, _timer_reader) = build_session();
        {
            let mut worlds = session.world_manager.lock().unwrap();
            worlds.ensure_world("a", None);
            worlds.ensure_world("b", None);
            worlds.worlds.get_mut("b").unwrap().status_lines = vec![Some("world b".to_string())];
        }

        let handler = EventHandler::from(&session);
        let mut screen = MockUserInterface::new();
        screen
            .expect_swap_history()
            .times(2)
            .returning(|_| Ok(crate::ui::History::new()));
        let mut sequence = mockall::Sequence::new();
        screen
            .expect_swap_status_lines()
            .withf(|lines| lines.is_empty())
            .times(1)
            .in_sequence(&mut sequence)
            .returning(|_| Ok(vec![Some("world a".to_string())]));
        screen
            .expect_swap_status_lines()
            .withf(|lines| lines == &[Some("world b".to_string())])
            .times(1)
            .in_sequence(&mut sequence)
            .returning(|_| Ok(Vec::new()));
        screen.expect_set_host().times(1).returning(|_, _| Ok(()));
        screen
            .expect_set_tab_indicator()
            .times(1)
            .returning(|_| Ok(()));
        screen.expect_print_prompt().times(1).return_const(());
        let mut screen: Box<dyn UserInterface> = Box::new(screen);

        handler.switch_to_world("b", &mut screen).unwrap();

        let worlds = session.world_manager.lock().unwrap();
        assert_eq!(worlds.active_world, "b");
        assert_eq!(
            worlds.worlds["a"].status_lines,
            vec![Some("world a".to_string())]
        );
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
        expected_mud_line.world = Some("default".to_string());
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
        screen.expect_print_error().times(1).return_const(());
        screen.expect_print_info().times(1).return_const(());

        let line = Line::from("Output line");
        let mut screen: Box<dyn UserInterface> = Box::new(screen);
        assert!(handler
            .handle_output_events(
                Event::MudOutput("default".to_string(), line.clone()),
                &mut screen
            )
            .is_ok());
        assert!(handler
            .handle_output_events(Event::Output(line), &mut screen)
            .is_ok());
        assert!(handler
            .handle_output_events(
                Event::Prompt("default".to_string(), Line::from("")),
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
        session.logger = Arc::new(Mutex::new(logger));

        let input_line = Line::from("Input line");
        let mut screen = MockUserInterface::new();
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

        session.echo_input.store(true, Ordering::Relaxed);
        send_event();
        session.echo_input.store(false, Ordering::Relaxed);
        send_event();
    }
}
