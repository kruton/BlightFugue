use anyhow::{bail, Result};
use audio::Player;
use chrono::Local;
use lazy_static::lazy_static;
use libmudtelnet::events::TelnetEvents;
use log::{error, info};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::{env, fs, time};
pub use tools::register_panic_hook;
use ui::HelpHandler;

mod audio;
mod event;
mod io;
mod lua;
mod model;
mod net;
mod session;
mod tabs;
mod timer;
mod tools;
mod tts;
mod ui;

use crate::event::{spawn_quit_confirm_timeout_thread, Event, QuitMethod};
use crate::io::{FSMonitor, SaveData};
use crate::model::{
    Servers, ECHO_INPUT, HIDE_TOPBAR, LAST_COMMAND, LOG_TIMESTAMPS, READER_MODE, SCROLL_SPLIT,
    TAB_INDICATOR_BRAND, TAB_INDICATOR_INLINE, TAB_INDICATOR_VISIBLE,
};
use crate::session::{Session, SessionBuilder};
use crate::timer::{spawn_timer_thread, TimerEvent};
use crate::tools::patch::migrate_v2_settings_and_servers;
use crate::tools::util::expand_tilde;
use crate::ui::{spawn_input_thread, UiWrapper, UserInterface};
use event::EventHandler;
use getopts::Matches;
use model::{Connection, Settings, CONFIRM_QUIT, LOGGING_ENABLED, SAVE_HISTORY};
use net::check_latest_version;

pub const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), env!("GIT_DESCRIBE"));
pub const PROJECT_NAME: &str = env!("CARGO_PKG_NAME");

#[cfg(all(not(test), not(debug_assertions)))]
const XDG_DATA_DIR: &str = "~/.local/share/blightmud";

#[cfg(all(not(test), not(debug_assertions)))]
const XDG_CONFIG_DIR: &str = "~/.config/blightmud";

#[cfg(all(not(test), debug_assertions))]
fn debug_dir() -> PathBuf {
    std::env::var_os("BLIGHTMUD_DEBUG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".run"))
}

lazy_static! {
    pub static ref DATA_DIR: PathBuf = {
        #[cfg(all(not(test), not(debug_assertions)))]
        {
            let data_dir = if cfg!(target_os = "macos") && MACOS_DEPRECATED_DIR.exists() {
                MACOS_DEPRECATED_DIR.to_path_buf()
            } else {
                PathBuf::from(expand_tilde(XDG_DATA_DIR).as_ref())
            };

            let _ = std::fs::create_dir_all(&data_dir);
            data_dir
        }

        #[cfg(test)]
        {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".run/test/data")
        }

        #[cfg(all(not(test), debug_assertions))]
        debug_dir().join("data")
    };
    pub static ref CONFIG_DIR: PathBuf = {
        #[cfg(all(not(test), not(debug_assertions)))]
        {
            let config_dir = if cfg!(target_os = "macos") && MACOS_DEPRECATED_DIR.exists() {
                MACOS_DEPRECATED_DIR.to_path_buf()
            } else {
                PathBuf::from(expand_tilde(XDG_CONFIG_DIR).as_ref())
            };

            let _ = std::fs::create_dir_all(&config_dir);
            config_dir
        }

        #[cfg(test)]
        {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".run/test/config")
        }

        #[cfg(all(not(test), debug_assertions))]
        debug_dir().join("config")
    };
    pub static ref MACOS_DEPRECATED_DIR: PathBuf =
        PathBuf::from(expand_tilde("~/Library/Application Support/blightmud").as_ref());
}

fn start_logging(log_level: log::LevelFilter, verbose: bool) -> std::io::Result<()> {
    let log_level = if cfg!(debug_assertions) {
        log::LevelFilter::Debug
    } else {
        log_level
    };

    let logpath = DATA_DIR.clone().join("logs");
    std::fs::create_dir_all(&logpath)?;

    let logfile = if verbose {
        logpath.join(format!(
            "log.{}.txt",
            Local::now().format("%Y%m%d.%H:%M:%S")
        ))
    } else {
        logpath.join("log.txt")
    };

    simple_logging::log_to_file(logfile.to_str().unwrap(), log_level)?;

    Ok(())
}

#[derive(Default)]
pub struct RuntimeConfig {
    pub reader_mode: bool,
    pub headless_mode: bool,
    pub verbose: bool,
    pub world: Option<String>,
    pub use_tts: bool,
    pub tls: bool,
    pub no_verify: bool,
    pub connect: Option<String>,
    pub script: Option<String>,
    pub eval: Option<String>,
    pub integration_test: bool,
    pub no_update_check: bool,
    pub codec: Option<&'static encoding_rs::Encoding>,
}

impl From<Matches> for RuntimeConfig {
    fn from(matches: Matches) -> Self {
        let world = matches.opt_get::<String>("world").ok().unwrap();
        let connect = matches.opt_get::<String>("connect").ok().unwrap();
        let script = matches.opt_get::<String>("script").ok().unwrap();
        let codec = matches.opt_get::<String>("codec").ok().unwrap();

        let codec = if let Some(codec) = codec {
            encoding_rs::Encoding::for_label(codec.as_bytes())
        } else {
            None
        };

        Self {
            reader_mode: matches.opt_present("reader-mode"),
            headless_mode: false,
            verbose: matches.opt_present("verbose"),
            world,
            use_tts: matches.opt_defined("tts") && matches.opt_present("tts"),
            tls: matches.opt_present("tls"),
            no_verify: matches.opt_present("no-verify"),
            connect,
            script,
            eval: None,
            integration_test: false,
            no_update_check: matches.opt_present("no-update-check"),
            codec,
        }
    }
}

pub fn start(rt: RuntimeConfig) -> Result<()> {
    let log_level = if rt.verbose {
        log::LevelFilter::Debug
    } else {
        log::LevelFilter::Info
    };

    if let Err(e) = start_logging(log_level, rt.verbose) {
        panic!("[!!] Logging failed to start: {e:?}");
    }

    info!("Starting application");

    let (main_writer, main_thread_read): (Sender<Event>, Receiver<Event>) = channel();
    let timer_writer = spawn_timer_thread(main_writer.clone());

    let mut settings = Settings::try_load().expect("Error loading settings.ron");
    if rt.reader_mode {
        settings.set(READER_MODE, true).unwrap();
        settings.save();
    }
    let reader_mode = settings.get(READER_MODE).unwrap_or(rt.reader_mode);

    let dimensions = crossterm::terminal::size().unwrap_or((100, 100));
    let session = SessionBuilder::new()
        .main_writer(main_writer)
        .timer_writer(timer_writer)
        .screen_dimensions(dimensions)
        .tts_enabled(rt.use_tts)
        .reader_mode(reader_mode)
        .headless(rt.headless_mode)
        .save_history(settings.get(SAVE_HISTORY).unwrap())
        .echo_input(settings.get(ECHO_INPUT).unwrap())
        .last_command(settings.get(LAST_COMMAND).unwrap())
        .log_timestamps(settings.get(LOG_TIMESTAMPS).unwrap())
        .codec(rt.codec)
        .build();

    if let Err(error) = run(main_thread_read, session, rt) {
        error!("Panic: {}", error);
        Err(error)
    } else {
        info!("Shutting down");
        Ok(())
    }
}

fn load_global_scripts(writer: &Sender<Event>, rt: &RuntimeConfig) -> Result<()> {
    if let Some(path) = &rt.script {
        writer.send(Event::LoadScript(path.clone()))?;
    } else {
        for entry in fs::read_dir(CONFIG_DIR.as_path())? {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "lua") {
                if let Some(path) = path.to_str() {
                    writer.send(Event::LoadScript(path.to_owned()))?;
                }
            }
        }
    }
    Ok(())
}

fn handle_config(main_writer: &Sender<Event>, rt: &RuntimeConfig) {
    if let Some(script) = &rt.eval {
        main_writer.send(Event::EvalScript(script.clone())).ok();
    }
    if let Some(connect) = &rt.connect {
        let split: Vec<&str> = connect.split(':').collect();
        let host = split[0];
        let port: u16 = split[1].parse().unwrap();
        let tls = rt.tls;
        let no_verify = rt.no_verify;
        main_writer
            .send(Event::Connect(Connection::new(host, port, tls, !no_verify)))
            .unwrap();
    } else if let Some(world) = &rt.world {
        let servers = Servers::try_load().expect("Error loading servers.ron");
        if let Some(saved) = servers.get(world) {
            let mut connection = saved.clone();
            connection.name = Some(world.clone());
            main_writer.send(Event::Connect(connection)).unwrap();
        }
    } else {
        main_writer
            .send(Event::ShowHelp("welcome".to_string(), false))
            .unwrap();
    }
}

fn run(main_thread_read: Receiver<Event>, mut session: Session, rt: RuntimeConfig) -> Result<()> {
    let help_handler = HelpHandler::new(session.main_writer.clone());
    let mut event_handler = EventHandler::from(&session);

    let mut player: Option<Player> = None;
    let audio_disabled = rt.integration_test;

    let _terminal = (!rt.headless_mode).then(ui::Terminal::enter).transpose()?;
    let mut screen: Box<dyn UserInterface> = if !rt.headless_mode {
        Box::new(UiWrapper::new(&session)?)
    } else {
        Box::new(UiWrapper::headless(&session)?)
    };

    let mut fs_monitor = FSMonitor::new(session.main_writer.clone())?;

    screen.setup()?;

    if !rt.headless_mode {
        spawn_input_thread(session.clone());
    }

    load_global_scripts(&session.main_writer, &rt)?;

    if !rt.no_update_check {
        check_latest_version(session.main_writer.clone());
    } else {
        info!("Skipping update check");
    }

    if cfg!(not(debug_assertions)) {
        migrate_v2_settings_and_servers(session.main_writer.clone());
    }

    #[cfg(all(not(debug_assertions), target_os = "macos"))]
    {
        if MACOS_DEPRECATED_DIR.exists() {
            let msg = r#"~/Library/Application Support/blightmud will be removed in a future release.
Please move your Lua scripts to ~/.config/blightmud
Please move your data/config/log dirs to ~/.local/share/blightmud
For more info: https://github.com/LiquidityC/Blightmud/issues/173"#;
            for line in msg.lines() {
                session
                    .main_writer
                    .send(Event::Error(line.to_string()))
                    .unwrap();
            }
        }
    }

    handle_config(&session.main_writer, &rt);

    let mut last_activity = String::new();
    let mut quit_pending = false;
    let mut quit_error: Option<String> = None;
    loop {
        let event = if let Some(delay) = screen.wake_after() {
            match main_thread_read.recv_timeout(delay) {
                Ok(event) => event,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    screen.tick(&session)?;
                    continue;
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else if let Ok(event) = main_thread_read.recv() {
            event
        } else {
            break;
        };
        let Some((event, mut origin)) = session.unwrap_event(event) else {
            continue;
        };
        if origin.is_none() {
            origin = match &event {
                Event::Connected(w, _)
                | Event::ConnectionFailed(w, _, _)
                | Event::Disconnected(w, _)
                | Event::MudOutput(w, _)
                | Event::Prompt(w, _)
                | Event::ProtoEnabled(w, _)
                | Event::ProtoDisabled(w, _)
                | Event::ProtoSubnegRecv(w, _, _) => Some(w.clone()),
                Event::ServerInput(w, _) | Event::ServerSend(w, _) => w.clone(),
                Event::Output(line) => Some(
                    line.world
                        .clone()
                        .unwrap_or_else(|| crate::session::CONSOLE.into()),
                ),
                Event::Info(_) | Event::Error(_) => Some(crate::session::CONSOLE.into()),
                _ => None,
            };
        }
        session.world_manager.lock().unwrap().event_world = origin.clone();
        session
            .lua_script
            .lock()
            .unwrap()
            .set_event_world(origin.as_deref());
        if origin
            .as_ref()
            .is_some_and(|w| *w != session.active_world_name())
        {
            if matches!(
                event,
                Event::SetPromptInput(_) | Event::SetPromptCursorPos(_)
            ) {
                let mut worlds = session.world_manager.lock().unwrap();
                if let Some(world) = worlds.worlds.get_mut(origin.as_ref().unwrap()) {
                    let draft = world.draft.get_or_insert_with(|| {
                        ui::CommandBuffer::new(
                            session.tts_ctrl.clone(),
                            session.lua_script.clone(),
                            crate::model::DEFAULT_LAST_COMMAND,
                        )
                    });
                    match event {
                        Event::SetPromptInput(line) => draft.set(line),
                        Event::SetPromptCursorPos(pos) => draft.set_pos(pos),
                        _ => {}
                    }
                }
                continue;
            }
        }
        if event_handler.handle_ui_event(&event, &mut screen)? {
            if matches!(
                event,
                Event::TopLine(_)
                    | Event::SetTopRow(..)
                    | Event::AddTopRow(_)
                    | Event::ResetTopRow(_)
                    | Event::RemoveTopRow(_)
            ) {
                session.lua_script.lock().unwrap().refresh_naws();
            }
            screen.prepare_frame(&session);
            screen.refresh(&session)?;
            continue;
        }
        match event {
            Event::Scoped(_, _) | Event::Owned(_, _, _, _) | Event::Network(_, _, _) => {
                unreachable!()
            }
            Event::UiCommand(command) => {
                use crate::lua::UiEvent;
                let scroll = match command {
                    UiEvent::ScrollUp => Some(Event::ScrollUp),
                    UiEvent::ScrollDown => Some(Event::ScrollDown),
                    UiEvent::ScrollTop => Some(Event::ScrollTop),
                    UiEvent::ScrollBottom => Some(Event::ScrollBottom),
                    _ => None,
                };
                if let Some(event) = scroll {
                    event_handler.handle_scroll_events(event, &mut screen)?;
                } else if origin
                    .as_ref()
                    .is_none_or(|w| *w == session.active_world_name())
                {
                    let mut buffer = session.command_buffer.lock().unwrap();
                    buffer.apply_ui_event(command, origin.as_deref());
                    session
                        .lua_script
                        .lock()
                        .unwrap()
                        .set_prompt_content(buffer.get_buffer(), buffer.get_pos());
                    let (text, pos) = buffer.display_input();
                    screen.print_prompt_input(&text, pos);
                } else {
                    let name = origin.as_ref().unwrap();
                    let draft = session
                        .world_manager
                        .lock()
                        .unwrap()
                        .worlds
                        .get_mut(name)
                        .and_then(|w| w.draft.take());
                    if let Some(mut draft) = draft {
                        draft.apply_ui_event(command, Some(name));
                        if let Some(world) =
                            session.world_manager.lock().unwrap().worlds.get_mut(name)
                        {
                            world.draft = Some(draft);
                        }
                    }
                }
            }
            Event::StatusChanged => {}
            Event::WidgetProgress(label, gauge) => {
                let mut worlds = session.world_manager.lock().unwrap();
                let name = origin.as_ref().unwrap_or(&worlds.active_world).clone();
                if let Some(world) = worlds.worlds.get_mut(&name) {
                    let previous = world.gauges.len();
                    if let Some(gauge) = gauge {
                        world.gauges.insert(label, gauge);
                    } else {
                        world.gauges.remove(&label);
                    }
                    if world.gauges.len() != previous {
                        drop(worlds);
                        session.lua_script.lock().unwrap().refresh_naws();
                    }
                }
            }
            Event::NextActivity => {
                event_handler.next_activity(&mut screen)?;
            }
            Event::ReloadWorld(world) => {
                let _ = event_handler.reload_world(&world, &mut screen);
            }
            Event::RetryConnect(world, id, epoch) => {
                event_handler.retry_world(&world, id, epoch, &mut screen)?;
            }
            Event::SetPromptInput(line) => {
                if let Ok(mut buffer) = session.command_buffer.lock() {
                    buffer.clear();
                    buffer.set(line);
                    session
                        .main_writer
                        .send(Event::UserInputBuffer(
                            buffer.get_buffer(),
                            buffer.get_pos(),
                        ))
                        .unwrap();
                }
            }
            Event::SetPromptCursorPos(pos) => {
                if let Ok(mut buffer) = session.command_buffer.lock() {
                    buffer.set_pos(pos);
                    if let Ok(mut script) = session.lua_script.lock() {
                        script.set_prompt_content(buffer.get_buffer(), buffer.get_pos());
                    }
                    session
                        .main_writer
                        .send(Event::UserInputCursor(buffer.get_pos()))
                        .unwrap();
                }
            }
            Event::ServerSend(_, _)
            | Event::ServerInput(_, _)
            | Event::Connect(_)
            | Event::ConnectBackground(_)
            | Event::Connected(_, _)
            | Event::ConnectionFailed(_, _, _)
            | Event::Disconnected(_, _)
            | Event::CloseWorld(_)
            | Event::Reconnect(_)
            | Event::Disconnect(_) => {
                event_handler.handle_server_events(event.clone(), &mut screen)?;
            }
            Event::MudOutput(_, _)
            | Event::Output(_)
            | Event::Prompt(_, _)
            | Event::Error(_)
            | Event::Info(_)
            | Event::WorldInfo(_, _, _)
            | Event::RetryBlocked(_)
            | Event::AddTag(_)
            | Event::RemoveTag(_)
            | Event::ClearTags
            | Event::TabCommand(_)
            | Event::RefreshInput
            | Event::UserInputBuffer(_, _)
            | Event::UserInputCursor(_)
            | Event::SetPromptMask(_)
            | Event::ClearPromptMask
            | Event::SwitchWorld(_)
            | Event::CycleWorld(_) => {
                //tts_ctrl.handle_events(event.clone());
                event_handler.handle_output_events(event, &mut screen)?;
            }
            Event::PlayMusic(_, _) | Event::StopMusic | Event::PlaySFX(_, _) | Event::StopSFX => {
                if player.is_none() && !audio_disabled {
                    player = Some(Player::new());
                }
                if let Some(ref mut p) = player {
                    if let Err(err) = audio::handle_audio_event(event, p) {
                        screen.print_error(&err.to_string())
                    }
                }
            }
            Event::TTSEnabled(enabled) => {
                if let Ok(mut lua) = session.lua_script.lock() {
                    lua.set_tts_enabled(enabled);
                }
                session.tts_ctrl.lock().unwrap().enabled(enabled);
            }
            Event::Speak(msg, interupt) => session.tts_ctrl.lock().unwrap().speak(&msg, interupt),
            Event::SpeakStop => session.tts_ctrl.lock().unwrap().flush(),
            Event::TTSEvent(event) => session.tts_ctrl.lock().unwrap().handle(event),
            Event::SettingChanged(name, value) => match name.as_str() {
                model::MOUSE_ENABLED if !rt.headless_mode => {
                    ui::Terminal::mouse_capture(value && !Settings::try_load()?.get(READER_MODE)?)?;
                }
                model::WIDGET_MODE | READER_MODE if !rt.headless_mode => {
                    let reader_mode = Settings::try_load()?.get(READER_MODE)?;
                    if name == model::WIDGET_MODE && reader_mode {
                        continue;
                    }
                    if let Ok(mut lua) = session.lua_script.lock() {
                        lua.set_reader_mode(reader_mode);
                    }
                    screen = Box::new(UiWrapper::new_from(screen, &session)?);
                    screen.prepare_frame(&session);
                    session.lua_script.lock().unwrap().refresh_naws();
                    last_activity.clear();
                }
                model::ANIMATIONS
                | model::REDUCE_MOTION
                | model::HIGH_CONTRAST
                | model::ACCESSIBILITY => {
                    if name == model::ACCESSIBILITY
                        && value
                        && !cfg!(all(feature = "accessibility", target_os = "linux"))
                    {
                        screen.print_info(
                            "AT-SPI requires a Linux build with --features accessibility",
                        );
                    }
                    if name == model::ANIMATIONS && value && !cfg!(feature = "animations") {
                        screen.print_info("Effects require a build with --features animations");
                    }
                    if !rt.headless_mode
                        && (name == model::HIGH_CONTRAST
                            || Settings::try_load()?.get(model::WIDGET_MODE)?)
                        && !Settings::try_load()?.get(READER_MODE)?
                    {
                        screen.setup()?;
                    }
                }
                HIDE_TOPBAR
                | SCROLL_SPLIT
                | TAB_INDICATOR_VISIBLE
                | TAB_INDICATOR_BRAND
                | TAB_INDICATOR_INLINE => {
                    screen.setup()?;
                    session.lua_script.lock().unwrap().refresh_naws();
                }
                ECHO_INPUT => session.echo_input.store(value, Ordering::Relaxed),
                LAST_COMMAND => {
                    if let Ok(mut buffer) = session.command_buffer.lock() {
                        buffer.enable_last_command(value);
                    }
                }
                LOG_TIMESTAMPS => {
                    if let Ok(mut logger) = session.logger.lock() {
                        logger.set_timestamps(value);
                    }
                }
                _ => {}
            },
            Event::RestoreOutput(limit) => {
                if let Err(err) = event_handler.restore_output(limit, &mut screen) {
                    screen.print_error(&err.to_string());
                }
            }
            Event::StartLogging(filename, force) => {
                let world = session.context_world_name();
                if force || session.setting(LOGGING_ENABLED, &world) {
                    let timestamps = session.setting(LOG_TIMESTAMPS, &world);
                    let logger = session.world_logger(&world);
                    let mut logger = logger.lock().unwrap();
                    logger.set_timestamps(timestamps);
                    logger.start_logging(&filename)?;
                }
            }
            Event::StopLogging => {
                session
                    .world_logger(&session.context_world_name())
                    .lock()
                    .unwrap()
                    .stop_logging()?;
            }
            Event::EnableProto(proto) | Event::DisableProto(proto) => {
                let enable = matches!(event, Event::EnableProto(_));
                let targets = {
                    let mut worlds = session.world_manager.lock().unwrap();
                    if origin.is_none() {
                        if enable {
                            worlds.supported_protocols.insert(proto);
                        } else {
                            worlds.supported_protocols.remove(&proto);
                        }
                        worlds.order.clone()
                    } else {
                        vec![origin.clone().unwrap()]
                    }
                };
                for target in targets {
                    let parser = {
                        let worlds = session.world_manager.lock().unwrap();
                        worlds.worlds.get(&target).map(|w| w.telnet_parser.clone())
                    };
                    if let Some(parser) = parser {
                        let mut parser = parser.lock().unwrap();
                        if enable {
                            parser.options.support(proto);
                        } else {
                            let mut option = parser.options.get_option(proto);
                            option.local = false;
                            option.remote = false;
                            parser.options.set_option(proto, option);
                        }
                        if session.connected(Some(&target)) {
                            let response = if enable {
                                parser._do(proto)
                            } else {
                                parser._dont(proto)
                            };
                            if let Some(TelnetEvents::DataSend(data)) = response {
                                session
                                    .main_writer
                                    .send(Event::ServerSend(Some(target), data))?;
                            }
                        }
                    }
                }
            }
            Event::ProtoDisabled(world, proto) => {
                if let Ok(mut lua) = session.lua_script.lock() {
                    lua.proto_disabled(&world, proto);
                    lua.get_output_lines().iter().for_each(|l| {
                        let _ = session.main_writer.send(Event::Output(l.clone()));
                    });
                }
            }
            Event::ProtoEnabled(world, proto) => {
                if let Ok(mut lua) = session.lua_script.lock() {
                    lua.proto_enabled(&world, proto);
                    lua.get_output_lines().iter().for_each(|l| {
                        let _ = session.main_writer.send(Event::Output(l.clone()));
                    });
                }
            }
            Event::ProtoSubnegRecv(world, proto, data) => {
                if let Ok(mut script) = session.lua_script.lock() {
                    script.proto_subneg(&world, proto, &data);
                    script.get_output_lines().iter().for_each(|l| {
                        let _ = session.main_writer.send(Event::Output(l.clone()));
                    });
                }
            }
            Event::ProtoSubnegSend(world, proto, data) => {
                let (world_name, parser_arc) = {
                    let worlds = session.world_manager.lock().unwrap();
                    let target = world.unwrap_or_else(|| {
                        worlds
                            .event_world
                            .clone()
                            .unwrap_or_else(|| worlds.active_world.clone())
                    });
                    let Some(world) = worlds.worlds.get(&target) else {
                        continue;
                    };
                    (target, world.telnet_parser.clone())
                };
                if let Ok(mut parser) = parser_arc.lock() {
                    if let Some(TelnetEvents::DataSend(data)) = parser.subnegotiation(proto, data) {
                        session
                            .main_writer
                            .send(Event::ServerSend(Some(world_name), data))
                            .unwrap();
                    }
                };
            }
            Event::Inspect(world, reference) => {
                event_handler.switch_to_world(&world, &mut screen)?;
                if session.active_world_name() == world {
                    session
                        .lua_script
                        .lock()
                        .unwrap()
                        .inspect_object(&world, &reference);
                }
            }
            Event::Snapshot(op) => {
                if let Err(e) = event_handler.snapshot(&op, &mut screen) {
                    screen.print_error(&e.to_string());
                }
            }
            Event::Recall(world, id) => {
                event_handler.switch_to_world(&world, &mut screen)?;
                if session.active_world_name() == world {
                    screen.prepare_frame(&session);
                    if let Some(index) = screen.line_index(id) {
                        screen.scroll_to(index)?;
                    } else {
                        screen.print_info("Line unavailable in the current tab or transcript");
                    }
                }
            }
            Event::CopyText(text) => {
                use crossterm::{clipboard::CopyToClipboard, ExecutableCommand};
                if !rt.headless_mode {
                    if let Err(e) =
                        std::io::stdout().execute(CopyToClipboard::to_clipboard_from(text))
                    {
                        screen.print_error(&e.to_string());
                    }
                }
            }
            Event::Pane(op, arg) => event_handler.pane(&op, &arg, &mut screen)?,
            Event::MouseSelection(mouse) => {
                if origin
                    .as_ref()
                    .is_none_or(|name| name == &session.active_world_name())
                {
                    screen.select_text(mouse)?;
                }
            }
            Event::ScrollLock(_)
            | Event::ScrollUp
            | Event::ScrollDown
            | Event::ScrollTop
            | Event::ScrollBottom
            | Event::FindForward(_)
            | Event::FindBackward(_) => {
                event_handler.handle_scroll_events(event, &mut screen)?;
            }
            Event::ShowTags(show) => screen.set_show_tags(show)?,
            Event::SetTagMask(mask) => screen.set_tag_mask(mask),
            Event::SetHistoryCapacity(capacity) => screen.set_history_capacity(capacity),
            Event::TopLine(info) => screen.set_top_line(info)?,
            Event::SetTopRow(sel, opts) => screen.set_top_row(sel, opts)?,
            Event::ResetTopRow(sel) => screen.reset_top_row(sel)?,
            Event::AddTopRow(opts) => screen.add_top_row(opts)?,
            Event::RemoveTopRow(sel) => screen.remove_top_row(sel)?,
            Event::LoadScript(path) => {
                info!("Loading script: {}", path);
                let mut lua = session.lua_script.lock().unwrap();
                if let Err(err) = lua.load_script(&path) {
                    session.main_writer.send(Event::LuaError(err.to_string()))?;
                    session.main_writer.send(Event::Scoped(
                        origin
                            .clone()
                            .unwrap_or_else(|| crate::session::CONSOLE.into()),
                        Box::new(Event::Error(format!("Failed to load file: {err}"))),
                    ))?;
                } else {
                    session.main_writer.send(Event::Scoped(
                        origin
                            .clone()
                            .unwrap_or_else(|| crate::session::CONSOLE.into()),
                        Box::new(Event::Info(format!("Loaded script: {path}"))),
                    ))?;
                    lua.get_output_lines().iter().for_each(|l| {
                        let _ = session.main_writer.send(Event::Output(l.clone()));
                    });
                }
            }
            Event::EvalScript(script) => {
                let mut lua = session.lua_script.lock().unwrap();
                if let Err(err) = lua.eval(&script) {
                    session.main_writer.send(Event::Scoped(
                        origin
                            .clone()
                            .unwrap_or_else(|| crate::session::CONSOLE.into()),
                        Box::new(Event::Error(format!("Script eval failed: {err}"))),
                    ))?;
                } else {
                    session.main_writer.send(Event::Scoped(
                        origin
                            .clone()
                            .unwrap_or_else(|| crate::session::CONSOLE.into()),
                        Box::new(Event::Info("Evaluated script".into())),
                    ))?;
                    lua.get_output_lines().iter().for_each(|l| {
                        let _ = session.main_writer.send(Event::Output(l.clone()));
                    });
                }
            }
            Event::LuaError(error) => {
                if rt.integration_test {
                    session
                        .main_writer
                        .send(Event::Quit(QuitMethod::Error(error)))
                        .unwrap();
                }
            }
            Event::ResetScript => {
                session.command_buffer.lock().unwrap().cancel_preview();
                session.lua_script.lock().unwrap().set_event_world(None);
                {
                    let mut worlds = session.world_manager.lock().unwrap();
                    worlds.status = Default::default();
                    for world in worlds.worlds.values_mut() {
                        world.status = Default::default();
                        world.scope_epoch += 1;
                        world.gauges.clear();
                    }
                }
                info!("Clearing scripts");
                if let Ok(mut script) = session.lua_script.lock() {
                    script.on_reset();
                    script.get_output_lines().iter().for_each(|l| {
                        let _ = session.main_writer.send(Event::Output(l.clone()));
                    });
                    screen.print_info("Clearing scripts...");
                    script.reset((screen.width(), screen.height()))?;
                    screen.print_info("Done");
                }
                session.timer_writer.send(TimerEvent::Clear(true))?;
                {
                    let buffer = session.command_buffer.lock().unwrap();
                    let mut script = session.lua_script.lock().unwrap();
                    script.set_prompt_content(buffer.get_buffer(), buffer.get_pos());
                    script.set_prompt_mask_content(buffer.get_mask());
                }
                load_global_scripts(&session.main_writer, &rt)?;
                let worlds = session.world_manager.lock().unwrap().order.clone();
                for world in worlds {
                    if world != crate::session::CONSOLE {
                        session.main_writer.send(Event::ReloadWorld(world))?;
                    }
                }
            }
            Event::ShowHelp(hfile, lock) => {
                let mut topic = hfile.as_str();
                let mut opened = false;
                if topic.is_empty() || topic.starts_with('?') {
                    let query = topic.trim_start_matches('?').trim();
                    let world = session.active_world_name();
                    if !rt.headless_mode
                        && session.setting(model::WIDGET_MODE, &world)
                        && !session.setting(READER_MODE, &world)
                    {
                        match session.lua_script.lock().unwrap().browse_help(query) {
                            Ok(()) => opened = true,
                            Err(e) => screen.print_error(&e.to_string()),
                        }
                    }
                    topic = if query.is_empty() { "help" } else { query };
                }
                if !opened {
                    if session.active_world_name() != crate::session::CONSOLE {
                        screen.print_info("Help is available in /console");
                    }
                    session.lua_script.lock().unwrap().set_event_world(None);
                    help_handler.show_help(topic, lock)?;
                }
            }
            Event::AddTimedEvent(duration, count, id, core) => {
                session
                    .timer_writer
                    .send(TimerEvent::Create(duration, count, id, core))?;
            }
            Event::TimedEvent(id) => {
                if let Ok(mut script) = session.lua_script.lock() {
                    script.run_timed_function(id);
                    script.get_output_lines().iter().for_each(|l| {
                        let _ = session.main_writer.send(Event::Output(l.clone()));
                    });
                }
            }
            Event::TimerTick(millis) => {
                if let Ok(mut script) = session.lua_script.lock() {
                    script.tick(millis);
                    script.get_output_lines().iter().for_each(|l| {
                        let _ = session.main_writer.send(Event::Output(l.clone()));
                    });
                }
            }
            Event::DropTimedEvent(id) => {
                session.lua_script.lock().unwrap().remove_timed_function(id);
            }
            Event::ClearTimers => {
                session.timer_writer.send(TimerEvent::Clear(false))?;
            }
            Event::RemoveTimer(idx) => {
                session.timer_writer.send(TimerEvent::Remove(idx))?;
            }
            Event::FSMonitor(path) => {
                if let Err(err) = fs_monitor.watch(
                    PathBuf::from(expand_tilde(&path).as_ref())
                        .as_path()
                        .as_ref(),
                ) {
                    screen.print_error(&format!("Failed to monitor `{path}`: {err}"));
                }
            }
            Event::FSEvent(e) => {
                if let Ok(script) = session.lua_script.lock() {
                    script.handle_fs_event(e)?;
                    script.get_output_lines().iter().for_each(|l| {
                        let _ = session.main_writer.send(Event::Output(l.clone()));
                    });
                }
            }
            Event::Redraw => {
                screen.setup()?;
                if let Ok(mut script) = session.lua_script.lock() {
                    script.set_dimensions((screen.width(), screen.height()));
                }
                let buffer = session.command_buffer.lock().unwrap();
                let (text, pos) = buffer.display_input();
                screen.print_prompt_input(&text, pos);
            }
            Event::Quit(method) => {
                if Settings::load().get(CONFIRM_QUIT)?
                    && method == QuitMethod::CtrlC
                    && !quit_pending
                {
                    screen.print_info("Confirm quit with ctrl-c");
                    screen.prepare_frame(&session);
                    screen.refresh(&session)?;
                    quit_pending = true;
                    spawn_quit_confirm_timeout_thread(
                        session.main_writer.clone(),
                        time::Duration::from_secs(5),
                    )?;
                    continue;
                } else if let QuitMethod::Error(error) = method {
                    quit_error = Some(error);
                }
                session.shutdown_worlds();
                break;
            }
            Event::QuitConfirmTimeout => {
                info!("ctrl-c quit confirmation timed out");
                quit_pending = false;
            }
        };
        screen.prepare_frame(&session);
        let activity = event_handler.activity_summary();
        if activity != last_activity {
            screen.set_world_indicator(activity.clone())?;
            last_activity = activity;
        }
        screen.refresh(&session)?;
    }
    if let Ok(lua) = session.lua_script.lock() {
        lua.on_quit();
        lua.get_output_lines().iter().for_each(|l| {
            screen.print_output(l);
        });
        drop(lua);
        screen.prepare_frame(&session);
        screen.refresh(&session)?;
    }
    screen.reset()?;
    session.close()?;
    match quit_error {
        Some(error) => {
            bail!("{}", error)
        }
        None => Ok(()),
    }
}
