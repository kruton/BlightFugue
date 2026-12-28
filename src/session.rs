use crate::io::SaveData;
use anyhow::Result;
use encoding_rs::Encoding;
use libmudtelnet::{
    compatibility::CompatibilityTable, telnet::op_command as cmd, telnet::op_option as opt, Parser,
};
use std::sync::{atomic::AtomicBool, mpsc::Sender, Arc, Mutex};

use crate::{
    event::QuitMethod,
    io::{LogWriter, Logger},
    lua::{LuaScript, LuaScriptBuilder},
    net::MudConnection,
    net::BUFFER_SIZE,
    net::{OutputBuffer, TelnetMode},
    tabs::TabSet,
    timer::TimerEvent,
    tts::TTSController,
    ui::CommandBuffer,
    Event,
};

use std::collections::{HashMap, HashSet};

pub const CONSOLE: &str = "\0console";

static NEXT_WORLD_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[derive(Clone)]
pub struct WorldDisplay {
    pub tag_mask: crate::model::TagMask,
    pub show_tags: bool,
    pub history_capacity: usize,
}

impl Default for WorldDisplay {
    fn default() -> Self {
        Self {
            tag_mask: Default::default(),
            show_tags: false,
            history_capacity: 32 * 1024,
        }
    }
}

pub struct RecentLine {
    pub id: u64,
    pub text: String,
    pub time: i64,
}

pub struct World {
    pub restored_output: bool,
    pub recent: std::collections::VecDeque<RecentLine>,
    pub display: WorldDisplay,
    #[allow(dead_code)]
    pub name: String,
    pub id: u64,
    pub options: crate::model::connection::WorldOptions,
    pub definition: Option<crate::model::Connection>,
    pub script_loaded: bool,
    pub scope_epoch: u64,
    pub retry_delay: u64,
    pub retry_epoch: u64,
    pub retry_pending: bool,
    pub retry_blocked: bool,
    pub logger: Arc<Mutex<dyn LogWriter + Send>>,
    pub draft: Option<CommandBuffer>,
    pub tags: HashSet<String>,
    pub top_area: crate::ui::top_area::TopArea,
    pub connection: Arc<Mutex<MudConnection>>,
    pub telnet_parser: Arc<Mutex<Parser>>,
    pub output_buffer: Arc<Mutex<OutputBuffer>>,
    pub tab_set: Arc<Mutex<TabSet>>,
    pub transmit_writer: Option<crate::net::WakingSender>,
    pub prompt: crate::model::Line,
    pub connecting: bool,
    pub close_requested: bool,
    pub unread_prompt: bool,
    pub dialog: Option<Arc<crate::ui::widget::Picker>>,
    pub gauges: std::collections::BTreeMap<String, crate::ui::widget::Gauge>,
    pub status: crate::ui::status::State,
}

impl World {
    pub fn remember(&mut self, line: &crate::model::Line) {
        if line.flags.screen_clear {
            self.recent.clear();
        }
        if line.flags.gag || line.flags.skip_log || line.clean_line().trim().is_empty() {
            return;
        }
        if self.recent.len() >= 2000 {
            self.recent.pop_front();
        }
        self.recent.push_back(RecentLine {
            id: line.id,
            text: line.clean_line().chars().take(4096).collect(),
            time: chrono::Local::now().timestamp(),
        });
    }
    pub fn new(name: &str, codec: Option<&'static encoding_rs::Encoding>, is_active: bool) -> Self {
        let mut tab_set = TabSet::new();
        if !is_active {
            tab_set.stash_active_history(crate::ui::History::new());
        }
        Self {
            name: name.to_string(),
            display: WorldDisplay::default(),
            id: NEXT_WORLD_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            options: Default::default(),
            definition: None,
            script_loaded: false,
            scope_epoch: 0,
            retry_delay: 1,
            retry_epoch: 0,
            retry_pending: false,
            retry_blocked: false,
            logger: Arc::new(Mutex::new(Logger::new(false))),
            draft: None,
            tags: HashSet::new(),
            top_area: crate::ui::top_area::TopArea::new_default(),
            connection: Arc::new(Mutex::new(MudConnection::new())),
            telnet_parser: Arc::new(Mutex::new(Parser::with_support_and_capacity(
                BUFFER_SIZE,
                build_compatibility_table(),
            ))),
            output_buffer: Arc::new(Mutex::new(OutputBuffer::new(
                &TelnetMode::UnterminatedPrompt,
                codec,
            ))),
            tab_set: Arc::new(Mutex::new(tab_set)),
            transmit_writer: None,
            prompt: crate::model::Line::from(""),
            connecting: false,
            close_requested: false,
            unread_prompt: false,
            restored_output: false,
            recent: Default::default(),
            dialog: None,
            gauges: Default::default(),
            status: Default::default(),
        }
    }
}

pub struct WorldManager {
    pub panes: crate::ui::panes::Layout,
    pub status: crate::ui::status::State,
    new_draft: Option<Box<dyn Fn() -> CommandBuffer + Send>>,
    pub worlds: HashMap<String, World>,
    pub active_world: String,
    pub supported_protocols: HashSet<u8>,
    pub order: Vec<String>,
    pub previous: Vec<String>,
    pub shutting_down: bool,
    pub event_world: Option<String>,
}

impl WorldManager {
    pub fn new(codec: Option<&'static encoding_rs::Encoding>) -> Self {
        let mut worlds = HashMap::new();
        let default_world = World::new(crate::session::CONSOLE, codec, true);
        worlds.insert(crate::session::CONSOLE.to_string(), default_world);
        Self {
            new_draft: None,
            panes: Default::default(),
            status: Default::default(),
            worlds,
            active_world: crate::session::CONSOLE.to_string(),
            supported_protocols: HashSet::new(),
            order: vec![crate::session::CONSOLE.into()],
            previous: Vec::new(),
            shutting_down: false,
            event_world: None,
        }
    }

    pub fn get_active_world(&self) -> &World {
        self.worlds.get(&self.active_world).unwrap()
    }

    #[allow(dead_code)]
    pub fn get_active_world_mut(&mut self) -> &mut World {
        self.worlds.get_mut(&self.active_world).unwrap()
    }

    pub fn resolve_world(&self, selector: &str) -> Option<String> {
        if self.worlds.contains_key(selector) {
            return Some(selector.into());
        }
        let id = selector.parse::<u64>().ok()?;
        self.worlds
            .iter()
            .find(|(_, world)| world.id == id)
            .map(|(key, _)| key.clone())
    }

    pub fn adjacent_world(&self, forward: bool) -> Option<String> {
        let names: Vec<_> = self
            .order
            .iter()
            .filter(|n| self.worlds.contains_key(*n))
            .collect();
        let current = names.iter().position(|name| **name == self.active_world)?;
        let next = if forward {
            (current + 1) % names.len()
        } else {
            (current + names.len() - 1) % names.len()
        };
        Some(names[next].to_string())
    }

    pub fn ensure_world(
        &mut self,
        world_name: &str,
        codec: Option<&'static encoding_rs::Encoding>,
    ) {
        if self.worlds.contains_key(world_name) {
            return;
        }

        let mut world = World::new(world_name, codec, false);
        world.draft = self.new_draft.as_ref().map(|create| create());
        world.tab_set = Arc::new(Mutex::new(
            self.worlds[crate::session::CONSOLE]
                .tab_set
                .lock()
                .unwrap()
                .copy_configuration(),
        ));
        world.display = self.worlds[crate::session::CONSOLE].display.clone();
        world.top_area = self.worlds[crate::session::CONSOLE].top_area.clone();
        self.order.push(world_name.to_string());
        if let Ok(mut parser) = world.telnet_parser.lock() {
            for &proto in &self.supported_protocols {
                parser.options.support(proto);
            }
        }
        self.worlds.insert(world_name.to_string(), world);
    }
}

#[derive(Clone)]
pub struct Session {
    pub world_manager: Arc<Mutex<WorldManager>>,
    pub main_writer: Sender<Event>,
    pub timer_writer: Sender<TimerEvent>,
    pub prompt_input: Arc<Mutex<String>>,
    pub lua_script: Arc<Mutex<LuaScript>>,
    pub logger: Arc<Mutex<dyn LogWriter + Send>>,
    pub tts_ctrl: Arc<Mutex<TTSController>>,
    pub command_buffer: Arc<Mutex<CommandBuffer>>,
    pub echo_input: Arc<AtomicBool>,
    pub _codec: Option<&'static encoding_rs::Encoding>,
}

impl Session {
    pub fn current_line(&self, line: &crate::model::Line) -> bool {
        let Some((id, epoch)) = line.owner else {
            return true;
        };
        let worlds = self.world_manager.lock().unwrap();
        worlds
            .worlds
            .get(line.world.as_ref().unwrap_or(&worlds.active_world))
            .is_some_and(|world| world.id == id && world.scope_epoch == epoch)
    }
    pub fn unwrap_event(&self, mut event: Event) -> Option<(Event, Option<String>)> {
        let mut origin = None;
        loop {
            match event {
                Event::Owned(world, id, epoch, inner) => {
                    let valid = self
                        .world_manager
                        .lock()
                        .unwrap()
                        .worlds
                        .get(&world)
                        .map(|w| w.id == id && w.scope_epoch == epoch)
                        .unwrap_or(false);
                    if !valid {
                        return None;
                    }
                    origin = Some(world);
                    event = *inner;
                }
                Event::Scoped(world, inner) => {
                    if !self
                        .world_manager
                        .lock()
                        .unwrap()
                        .worlds
                        .contains_key(&world)
                    {
                        return None;
                    }
                    origin = Some(world);
                    event = *inner;
                }
                Event::Network(world, attempt, inner) => {
                    let valid = self
                        .world_manager
                        .lock()
                        .unwrap()
                        .worlds
                        .get(&world)
                        .map(|w| w.connection.lock().unwrap().id == attempt)
                        .unwrap_or(false);
                    if !valid {
                        return None;
                    }
                    origin = Some(world);
                    event = *inner;
                }
                event => return Some((event, origin)),
            }
        }
    }

    /// Perform DNS/TCP work on a private connection without holding UI locks.
    pub fn connect(&mut self, world_name: &str, mut connection: MudConnection) {
        let id = connection.id;
        let host = connection.host.clone();
        let port = connection.port;
        let result = connection.connect_with_progress(
            &host,
            port,
            connection.tls,
            connection.tls_validation,
            |message| {
                let worlds = self.world_manager.lock().unwrap();
                let current = worlds
                    .worlds
                    .get(world_name)
                    .map(|w| w.connecting && w.connection.lock().unwrap().id == id)
                    .unwrap_or(false);
                anyhow::ensure!(current, "Connection attempt cancelled");
                self.main_writer
                    .send(Event::WorldInfo(world_name.to_string(), id, message))?;
                Ok(())
            },
        );
        let mut worlds = self.world_manager.lock().unwrap();
        let Some(world) = worlds.worlds.get_mut(world_name) else {
            return;
        };
        if !world.connecting || world.connection.lock().unwrap().id != id {
            return;
        }
        match result {
            Ok(()) => {
                *world.connection.lock().unwrap() = connection;
                self.main_writer
                    .send(Event::Scoped(
                        world_name.to_string(),
                        Box::new(Event::StartLogging(world_name.to_string(), false)),
                    ))
                    .unwrap();
                self.main_writer
                    .send(Event::Connected(world_name.to_string(), id))
                    .unwrap();
            }
            Err(err) => {
                self.main_writer
                    .send(Event::ConnectionFailed(
                        world_name.to_string(),
                        id,
                        err.to_string(),
                    ))
                    .unwrap();
            }
        }
    }

    pub fn disconnect(&mut self, world_name: Option<&str>) {
        let name = world_name
            .map(str::to_string)
            .unwrap_or_else(|| self.context_world_name());
        {
            let worlds = self.world_manager.lock().unwrap();
            if let Some(world) = worlds.worlds.get(&name) {
                let _ = world.connection.lock().unwrap().disconnect();
                world.output_buffer.lock().unwrap().clear();
                world.telnet_parser.lock().unwrap().options.reset_states();
            }
        }
        let _ = self.world_logger(&name).lock().unwrap().stop_logging();
    }

    pub fn connected(&self, world_name: Option<&str>) -> bool {
        let worlds = self.world_manager.lock().unwrap();
        let target = world_name.unwrap_or(&worlds.active_world);
        if let Some(w) = worlds.worlds.get(target) {
            w.connection.lock().unwrap().connected()
        } else {
            false
        }
    }

    pub fn active_world_tab_set(&self) -> Arc<Mutex<TabSet>> {
        let worlds = self.world_manager.lock().unwrap();
        worlds
            .worlds
            .get(worlds.event_world.as_ref().unwrap_or(&worlds.active_world))
            .unwrap_or_else(|| worlds.get_active_world())
            .tab_set
            .clone()
    }

    #[allow(dead_code)]
    pub fn active_world_output_buffer(&self) -> Arc<Mutex<OutputBuffer>> {
        let worlds = self.world_manager.lock().unwrap();
        worlds
            .worlds
            .get(worlds.event_world.as_ref().unwrap_or(&worlds.active_world))
            .unwrap_or_else(|| worlds.get_active_world())
            .output_buffer
            .clone()
    }

    pub fn context_world_name(&self) -> String {
        let worlds = self.world_manager.lock().unwrap();
        worlds
            .event_world
            .clone()
            .unwrap_or_else(|| worlds.active_world.clone())
    }
    pub fn world_logger(&self, name: &str) -> Arc<Mutex<dyn LogWriter + Send>> {
        if name == crate::session::CONSOLE {
            return self.logger.clone();
        }
        self.world_manager
            .lock()
            .unwrap()
            .worlds
            .get(name)
            .map(|w| w.logger.clone())
            .unwrap_or_else(|| self.logger.clone())
    }
    pub fn setting(&self, name: &str, world: &str) -> bool {
        self.world_manager
            .lock()
            .unwrap()
            .worlds
            .get(world)
            .and_then(|w| w.options.settings.get(name).copied())
            .unwrap_or_else(|| crate::model::Settings::load().get(name).unwrap_or(false))
    }
    pub fn active_world_name(&self) -> String {
        self.world_manager.lock().unwrap().active_world.clone()
    }

    #[cfg(test)]
    pub fn start_logging(&self, host: &str) {
        if let Ok(mut logger) = self.logger.lock() {
            self.main_writer
                .send(Event::Info(format!("Started logging for: {host}")))
                .unwrap();
            logger.start_logging(host).ok();
        }
    }

    #[cfg(test)]
    pub fn stop_logging(&self) {
        if let Ok(mut logger) = self.logger.lock() {
            self.main_writer
                .send(Event::Info("Logging stopped".to_string()))
                .unwrap();
            logger.stop_logging().ok();
        }
    }

    #[cfg(test)]
    pub fn send_event(&mut self, event: Event) {
        self.main_writer.send(event).unwrap();
    }

    pub fn shutdown_worlds(&mut self) {
        let mut worlds = self.world_manager.lock().unwrap();
        worlds.shutting_down = true;
        for world in worlds.worlds.values_mut() {
            world.connecting = false;
            world.retry_pending = false;
            world.retry_epoch += 1;
            if let Some(writer) = world.transmit_writer.take() {
                let _ = writer.send(None);
            }
            let _ = world.connection.lock().unwrap().disconnect();
            let _ = world.logger.lock().unwrap().stop_logging();
        }
    }
    pub fn close(&mut self) -> Result<()> {
        self.shutdown_worlds();
        self.main_writer.send(Event::Quit(QuitMethod::System))?;
        self.timer_writer.send(TimerEvent::Quit)?;
        self.tts_ctrl.lock().unwrap().shutdown();
        Ok(())
    }
}

#[derive(Clone)]
pub struct SessionBuilder {
    main_writer: Option<Sender<Event>>,
    timer_writer: Option<Sender<TimerEvent>>,
    screen_dimensions: Option<(u16, u16)>,
    tts_enabled: bool,
    reader_mode: bool,
    save_history: bool,
    headless: bool,
    echo_input: bool,
    last_command: bool,
    log_timestamps: bool,
    codec: Option<&'static encoding_rs::Encoding>,
}

impl SessionBuilder {
    pub fn new() -> Self {
        Self {
            main_writer: None,
            timer_writer: None,
            screen_dimensions: None,
            tts_enabled: false,
            reader_mode: false,
            save_history: false,
            headless: false,
            echo_input: true,
            last_command: crate::model::DEFAULT_LAST_COMMAND,
            log_timestamps: false,
            codec: None,
        }
    }

    pub fn main_writer(mut self, main_writer: Sender<Event>) -> Self {
        self.main_writer = Some(main_writer);
        self
    }

    pub fn timer_writer(mut self, timer_writer: Sender<TimerEvent>) -> Self {
        self.timer_writer = Some(timer_writer);
        self
    }

    pub fn screen_dimensions(mut self, dimensions: (u16, u16)) -> Self {
        self.screen_dimensions = Some(dimensions);
        self
    }

    pub fn tts_enabled(mut self, enabled: bool) -> Self {
        self.tts_enabled = enabled;
        self
    }

    pub fn save_history(mut self, enabled: bool) -> Self {
        self.save_history = enabled;
        self
    }

    pub fn headless(mut self, headless: bool) -> Self {
        self.headless = headless;
        self
    }

    pub fn reader_mode(mut self, reader_mode: bool) -> Self {
        self.reader_mode = reader_mode;
        self
    }

    pub fn echo_input(mut self, echo_input: bool) -> Self {
        self.echo_input = echo_input;
        self
    }

    pub fn last_command(mut self, last_command: bool) -> Self {
        self.last_command = last_command;
        self
    }

    pub fn log_timestamps(mut self, log_timestamps: bool) -> Self {
        self.log_timestamps = log_timestamps;
        self
    }

    pub fn codec(mut self, codec: Option<&'static Encoding>) -> Self {
        self.codec = codec;
        self
    }

    pub fn build(self) -> Session {
        let main_writer = self.main_writer.unwrap();
        let timer_writer = self.timer_writer.unwrap();
        let dimensions = self.screen_dimensions.unwrap();
        let tts_enabled = self.tts_enabled;
        let reader_mode = self.reader_mode;
        let headless = self.headless;
        let tts_ctrl = Arc::new(Mutex::new(TTSController::new(tts_enabled, headless)));
        let echo_input = self.echo_input;
        let last_command_enabled = self.last_command;
        let log_timestamps = self.log_timestamps;

        let world_manager = Arc::new(Mutex::new(WorldManager::new(self.codec)));

        let tab_set = world_manager
            .lock()
            .unwrap()
            .get_active_world()
            .tab_set
            .clone();

        let lua_builder = LuaScriptBuilder::new(main_writer.clone())
            .dimensions(dimensions)
            .tts_enabled(tts_enabled)
            .reader_mode(reader_mode)
            .world_manager(world_manager.clone())
            .tab_set(tab_set.clone());

        let lua_script = Arc::new(Mutex::new(lua_builder.build()));
        let script = Arc::downgrade(&lua_script);
        let tts = tts_ctrl.clone();
        world_manager.lock().unwrap().new_draft = Some(Box::new(move || {
            CommandBuffer::with_script(tts.clone(), script.clone(), last_command_enabled)
        }));

        Session {
            world_manager,
            main_writer,
            timer_writer,
            prompt_input: Arc::new(Mutex::new(String::new())),
            lua_script: lua_script.clone(),
            logger: Arc::new(Mutex::new(Logger::new(log_timestamps))),
            tts_ctrl: tts_ctrl.clone(),
            command_buffer: Arc::new(Mutex::new(CommandBuffer::new(
                tts_ctrl,
                lua_script,
                last_command_enabled,
            ))),
            echo_input: Arc::new(AtomicBool::new(echo_input)),
            _codec: self.codec,
        }
    }
}

pub(crate) fn build_compatibility_table() -> CompatibilityTable {
    let mut telnet_compat = CompatibilityTable::default();
    telnet_compat.support(opt::MCCP2);
    telnet_compat.support(opt::EOR);
    telnet_compat.support(opt::ECHO);
    telnet_compat.support(cmd::GA);
    telnet_compat
}

#[cfg(test)]
mod session_test {

    use mockall::predicate::eq;

    use super::*;
    use crate::io::MockLogWriter;
    use crate::{event::Event, model::Line, timer::TimerEvent};
    use std::sync::mpsc::{channel, Receiver, Sender};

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
    fn world_cycle_wraps_in_opening_order_with_console() {
        let mut worlds = WorldManager::new(None);
        assert_eq!(
            worlds.adjacent_world(true).as_deref(),
            Some(crate::session::CONSOLE)
        );
        assert_eq!(
            worlds.adjacent_world(false).as_deref(),
            Some(crate::session::CONSOLE)
        );
        for name in ["c", "a", "b"] {
            worlds.ensure_world(name, None);
        }
        for (active, next, previous) in [
            (crate::session::CONSOLE, "c", "b"),
            ("c", "a", crate::session::CONSOLE),
            ("a", "b", "c"),
            ("b", crate::session::CONSOLE, "a"),
        ] {
            worlds.active_world = active.to_string();
            assert_eq!(worlds.adjacent_world(true).as_deref(), Some(next));
            assert_eq!(worlds.adjacent_world(false).as_deref(), Some(previous));
        }
        worlds.worlds.clear();
        assert_eq!(worlds.adjacent_world(true), None);
    }

    #[test]
    fn first_world_preserves_tabs_and_history() {
        let mut worlds = WorldManager::new(None);
        let tabs = worlds.get_active_world().tab_set.clone();
        {
            let mut tabs = tabs.lock().unwrap();
            tabs.create("chat", crate::tabs::TabOpts::default())
                .unwrap();
            tabs.output_to("chat", &Line::from("saved chat")).unwrap();
        }
        worlds.ensure_world("first", None);
        assert_eq!(worlds.active_world, crate::session::CONSOLE);
        assert!(worlds.worlds.contains_key(crate::session::CONSOLE));
        let world = &worlds.worlds["first"];
        assert_eq!(world.name, "first");
        assert!(!Arc::ptr_eq(&tabs, &world.tab_set));
        assert!(world
            .tab_set
            .lock()
            .unwrap()
            .take_for_switch("chat")
            .unwrap()
            .unwrap()
            .is_empty());
        let history = tabs
            .lock()
            .unwrap()
            .take_for_switch("chat")
            .unwrap()
            .unwrap();
        assert_eq!(history.get(0).line(), "saved chat");
    }

    #[test]
    fn test_session_build() {
        let _ = build_session();
    }

    #[test]
    fn test_session_send_event() {
        let (mut session, reader, _timer_reader) = build_session();
        session.send_event(Event::Output(Line::from("test test")));
        assert_eq!(reader.recv(), Ok(Event::Output(Line::from("test test"))));
    }

    #[test]
    fn test_logging() {
        let (mut session, reader, _timer_reader) = build_session();
        let mut logger = MockLogWriter::new();
        logger
            .expect_start_logging()
            .with(eq("mysteryhost"))
            .times(1)
            .returning(|_| Ok(()));
        logger.expect_stop_logging().times(1).returning(|| Ok(()));
        session.logger = Arc::new(Mutex::new(logger));

        session.start_logging("mysteryhost");
        assert_eq!(
            reader.recv(),
            Ok(Event::Info("Started logging for: mysteryhost".to_string()))
        );
        session.stop_logging();
        assert_eq!(
            reader.recv(),
            Ok(Event::Info("Logging stopped".to_string()))
        );
    }

    #[test]
    fn test_close() {
        let (mut session, reader, timer_reader) = build_session();
        session.close().unwrap();
        assert_eq!(reader.recv(), Ok(Event::Quit(QuitMethod::System)));
        assert_eq!(timer_reader.recv(), Ok(TimerEvent::Quit));
    }
}
