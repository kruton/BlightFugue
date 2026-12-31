use super::fs_event::FSEvent;
use super::{
    audio::Audio, backend::Backend, blight::*, line::Line as LuaLine, plugin, script::Script,
    socket::SocketLib, tts::Tts,
};
use super::{constants::*, core::Core, ui_event::UiEvent};
use super::{
    log::Log, mud::Mud, regex::RegexLib, settings::Settings, store::Store, timer::Timer, util::*,
};
use crate::lua::fs::Fs;
use crate::lua::prompt::Prompt;
use crate::lua::prompt_mask::PromptMask;
#[cfg(feature = "spellcheck")]
use crate::lua::spellcheck::{self, Spellchecker};
use crate::model::Completions;
use crate::tools::util::expand_tilde;
use crate::ui::widget::Suggestion;
use crate::{event::Event, lua::servers::Servers, model, model::Line};
use anyhow::Result;
use log::{debug, info};
use mlua::{AnyUserData, FromLua, Lua, Result as LuaResult, UserData, UserDataMethods, Value};
use std::io::prelude::*;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::{fs::File, sync::mpsc::Sender};

/// Connection information passed to mud.on_connect callbacks.
/// Provides access to all connection metadata.
#[derive(Clone)]
pub struct ConnectionInfo {
    pub host: String,
    pub port: u16,
    pub tls: bool,
    pub verify_cert: bool,
    pub name: Option<String>,
    pub id: u64,
}

impl UserData for ConnectionInfo {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("host", |_, this, ()| Ok(this.host.clone()));
        methods.add_method("port", |_, this, ()| Ok(this.port));
        methods.add_method("tls", |_, this, ()| Ok(this.tls));
        methods.add_method("verify_cert", |_, this, ()| Ok(this.verify_cert));
        methods.add_method("name", |_, this, ()| Ok(this.name.clone()));
        methods.add_method("id", |_, this, ()| Ok(this.id));
    }

    fn add_fields<F: mlua::UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("host", |_, this| Ok(this.host.clone()));
        fields.add_field_method_get("port", |_, this| Ok(this.port));
        fields.add_field_method_get("tls", |_, this| Ok(this.tls));
        fields.add_field_method_get("verify_cert", |_, this| Ok(this.verify_cert));
        fields.add_field_method_get("name", |_, this| Ok(this.name.clone()));
        fields.add_field_method_get("id", |_, this| Ok(this.id));
    }
}

pub struct LuaScriptBuilder {
    writer: Sender<Event>,
    dimensions: (u16, u16),
    reader_mode: bool,
    tts_enabled: bool,
    /// Optional reference to the session's TabSet — used by Blight Lua
    /// userdata to expose `blight.tabs()` / `blight.active_tab()`. None
    /// in unit tests that don't construct a full Session.
    tab_set: Option<Arc<Mutex<crate::tabs::TabSet>>>,
    world_manager: Option<Arc<Mutex<crate::session::WorldManager>>>,
}

impl LuaScriptBuilder {
    pub fn new(writer: Sender<Event>) -> Self {
        Self {
            writer,
            dimensions: (0, 0),
            reader_mode: false,
            tts_enabled: false,
            tab_set: None,
            world_manager: None,
        }
    }

    pub fn reader_mode(mut self, reader_mode: bool) -> Self {
        self.reader_mode = reader_mode;
        self
    }

    pub fn tts_enabled(mut self, tts_enabled: bool) -> Self {
        self.tts_enabled = tts_enabled;
        self
    }

    pub fn dimensions(mut self, dimensions: (u16, u16)) -> Self {
        self.dimensions = dimensions;
        self
    }

    pub fn tab_set(mut self, tab_set: Arc<Mutex<crate::tabs::TabSet>>) -> Self {
        self.tab_set = Some(tab_set);
        self
    }

    pub fn world_manager(
        mut self,
        world_manager: Arc<Mutex<crate::session::WorldManager>>,
    ) -> Self {
        self.world_manager = Some(world_manager);
        self
    }

    pub fn build(self) -> LuaScript {
        let main_writer = self.writer.clone();
        let reader_mode = self.reader_mode;
        let tts_enabled = self.tts_enabled;
        LuaScript {
            state: create_default_lua_state(self, None),
            writer: main_writer,
            tts_enabled,
            reader_mode,
        }
    }
}

pub struct LuaScript {
    state: Lua,
    writer: Sender<Event>,
    tts_enabled: bool,
    reader_mode: bool,
}

/// load the provided filenames in the lua resource directory as named chunks that get called,
/// with the resulting value stored in the globals under the file name with the .lua suffix
/// removed.
macro_rules! lua_global_resources {
    ($state: ident, $globals: ident, $($path: expr),+ $(,)?) => {{
        $(
            let name = Path::new($path).file_name().unwrap().to_string_lossy();
            let name = name.strip_suffix(".lua");
            let value = $state
                .load(include_str!(concat!("../../resources/lua/", $path)))
                .set_name(concat!("../../resources/lua/", $path))
                .call::<mlua::Value>(())?;
            $globals.set(name, value)?;
        )+
    }};
}

/// load the provided filenames in the lua resource directory as named chunks that get executed.
macro_rules! lua_resources {
    ($state: ident, $($path: expr),+ $(,)?) => {{
        $(
            $state.load(include_str!(concat!("../../resources/lua/", $path)))
                .set_name($path)
                .exec()?;
        )+
    }};
}

fn create_default_lua_state(builder: LuaScriptBuilder, store: Option<Store>) -> Lua {
    create_lua_state(builder, store, 1)
}

fn create_lua_state(builder: LuaScriptBuilder, store: Option<Store>, next_timer_id: u32) -> Lua {
    let state = unsafe { Lua::unsafe_new() };
    let mut writer: super::backend::ContextSender = builder.writer.into();
    writer.world_manager = builder.world_manager.clone();

    let backend = Backend::new(writer.clone());
    let mut blight = Blight::new(writer.clone());
    if let Some(ts) = builder.tab_set.clone() {
        blight.set_tab_set(ts);
    }
    if let Some(wm) = builder.world_manager.clone() {
        blight.set_world_manager(wm);
    }
    let store = match store {
        Some(store) => store,
        None => Store::new(),
    };
    let tts = Tts::new(builder.tts_enabled);

    blight.screen_dimensions = builder.dimensions;
    blight.core_mode(true);
    let result: LuaResult<()> = (|| {
        let globals = state.globals();

        state.set_named_registry_value(BACKEND, backend)?;
        state.set_named_registry_value(MUD_OUTPUT_LISTENER_TABLE, state.create_table()?)?;
        state.set_named_registry_value(MUD_INPUT_LISTENER_TABLE, state.create_table()?)?;
        state.set_named_registry_value(BLIGHT_ON_QUIT_LISTENER_TABLE, state.create_table()?)?;
        state.set_named_registry_value(
            BLIGHT_ON_DIMENSIONS_CHANGE_LISTENER_TABLE,
            state.create_table()?,
        )?;
        state.set_named_registry_value(TIMED_CALLBACK_TABLE, state.create_table()?)?;
        state.set_named_registry_value(TIMED_CALLBACK_TABLE_CORE, state.create_table()?)?;
        state.set_named_registry_value(TIMED_NEXT_ID, next_timer_id)?;
        state.set_named_registry_value(TIMER_TICK_CALLBACK_TABLE, state.create_table()?)?;
        state.set_named_registry_value(TIMER_TICK_CALLBACK_TABLE_CORE, state.create_table()?)?;
        state.set_named_registry_value(COMMAND_BINDING_TABLE, state.create_table()?)?;
        state.set_named_registry_value(PROTO_ENABLED_LISTENERS_TABLE, state.create_table()?)?;
        state.set_named_registry_value(PROTO_DISABLED_LISTENERS_TABLE, state.create_table()?)?;
        state.set_named_registry_value(PROTO_SUBNEG_LISTENERS_TABLE, state.create_table()?)?;
        state.set_named_registry_value(ON_CONNECTION_CALLBACK_TABLE, state.create_table()?)?;
        state.set_named_registry_value(ON_DISCONNECT_CALLBACK_TABLE, state.create_table()?)?;
        state
            .set_named_registry_value(ON_CONNECTION_FAILED_CALLBACK_TABLE, state.create_table()?)?;
        state.set_named_registry_value(COMPLETION_CALLBACK_TABLE, state.create_table()?)?;
        state.set_named_registry_value(FS_LISTENERS, state.create_table()?)?;
        state.set_named_registry_value(SCRIPT_RESET_LISTENERS, state.create_table()?)?;
        state.set_named_registry_value(PROMPT_CONTENT, String::new())?;
        state.set_named_registry_value(PROMPT_CURSOR_INDEX, 0)?;
        state.set_named_registry_value(PROMPT_INPUT_LISTENER_TABLE, state.create_table()?)?;

        globals.set("blight", blight)?;
        globals.set("core", Core::new(writer.clone()))?;
        globals.set("tts", tts)?;
        globals.set("regex", RegexLib {})?;
        globals.set("mud", Mud::new())?;
        globals.set("fs", Fs {})?;
        globals.set("log", Log::new())?;
        globals.set("timer", Timer::new())?;
        globals.set("script", Script {})?;
        globals.set(Settings::LUA_GLOBAL_NAME, Settings::new())?;
        globals.set(Store::LUA_GLOBAL_NAME, store)?;
        globals.set("plugin", plugin::Handler::new())?;
        globals.set("audio", Audio {})?;
        globals.set("socket", SocketLib {})?;
        globals.set("servers", Servers())?;
        globals.set("prompt", Prompt {})?;
        globals.set("prompt_mask", PromptMask {})?;
        #[cfg(feature = "spellcheck")]
        globals.set(spellcheck::LUA_GLOBAL_NAME, Spellchecker::new())?;

        lua_global_resources!(
            state,
            globals,
            "json.lua",
            "trigger.lua",
            "alias.lua",
            "search.lua",
            "ui.lua",
            "history.lua",
            "gmcp.lua",
            "msdp.lua",
            "tasks.lua",
            "ttype.lua",
            "mssp.lua"
        );

        lua_resources!(
            state,
            "scope.lua",
            "defaults.lua",
            "functions.lua",
            "bindings.lua",
            "lua_command.lua",
            "macros.lua",
            "plugins.lua",
            "telnet_charset.lua",
            "status.lua",
            "panes.lua",
            "dialogs.lua",
            "play.lua",
        );
        lua_global_resources!(state, globals, "mcp.lua");
        lua_resources!(state, "mcp-negotiate.lua", "simpleedit.lua", "naws.lua",);

        {
            let blight_aud: AnyUserData = globals.get("blight")?;
            let mut blight = blight_aud.borrow_mut::<Blight>()?;
            blight.core_mode(false);
        }

        lua_resources!(state, "../../resources/lua/on_state_created.lua");

        Ok(())
    })();

    if let Err(err) = result {
        output_stack_trace(&writer.raw, &err.to_string());
    }

    state
}

impl LuaScript {
    pub fn on_reset(&mut self) {
        self.exec_lua(&mut || -> LuaResult<()> {
            let table: mlua::Table = self.state.named_registry_value(SCRIPT_RESET_LISTENERS)?;
            for pair in table.pairs::<mlua::Value, mlua::Function>() {
                let (_, cb) = pair?;
                cb.call::<()>(())?;
            }
            Ok(())
        });
    }

    pub fn reset(&mut self, dimensions: (u16, u16)) -> Result<()> {
        let store = self.state.globals().get(Store::LUA_GLOBAL_NAME)?;
        // Pull the existing tab_set ref out of the live Blight userdata so
        // the new Lua state keeps the same introspection target after reset.
        let tab_set = self
            .state
            .globals()
            .get::<AnyUserData>("blight")
            .ok()
            .and_then(|ud| ud.borrow::<Blight>().ok().and_then(|b| b.tab_set_ref()));
        let world_manager = self
            .state
            .globals()
            .get::<AnyUserData>("blight")
            .ok()
            .and_then(|ud| {
                ud.borrow::<Blight>()
                    .ok()
                    .and_then(|b| b.world_manager_ref())
            });
        if let Some(manager) = &world_manager {
            for world in manager.lock().unwrap().worlds.values_mut() {
                world.dialog = None;
            }
        }
        let builder = LuaScriptBuilder {
            writer: self.writer.clone(),
            dimensions,
            tts_enabled: self.tts_enabled,
            reader_mode: self.reader_mode,
            tab_set,
            world_manager,
        };
        let next_id: u32 = self.state.named_registry_value(TIMED_NEXT_ID)?;
        self.state = create_lua_state(builder, store, next_id);
        Ok(())
    }

    pub fn handle_fs_event(&self, event: crate::io::FSEvent) -> Result<()> {
        self.exec_lua(&mut || -> LuaResult<()> {
            let table: mlua::Table = self.state.named_registry_value(FS_LISTENERS)?;
            for pair in table.pairs::<mlua::Value, mlua::Function>() {
                let (_, cb) = pair?;
                let fs_event = FSEvent::from(event.clone());
                debug!("FSEVENT(lua): {:?}", fs_event);
                cb.call::<()>(fs_event)?;
            }
            Ok(())
        });
        Ok(())
    }

    pub fn discard_world_output(&self, world: &str) {
        let ud: AnyUserData = self.state.globals().get("blight").unwrap();
        ud.borrow_mut::<Blight>()
            .unwrap()
            .discard_world_output(world);
    }
    pub fn get_output_lines(&self) -> Vec<Line> {
        let blight_aud: AnyUserData = self
            .state
            .globals()
            .get("blight")
            .expect("blight global not found");
        let mut blight = blight_aud
            .borrow_mut::<Blight>()
            .expect("Could not borrow blight global as mut");
        blight.get_output_lines()
    }

    fn exec_lua<T>(&self, func: &mut dyn FnMut() -> LuaResult<T>) -> Option<T> {
        let result = func();
        if let Err(msg) = &result {
            let backend: Backend = self.state.named_registry_value(BACKEND).unwrap();
            let _ = backend.writer.send(Event::Error(msg.to_string()));
            let _ = backend.writer.send(Event::LuaError(msg.to_string()));
        }
        result.ok()
    }

    pub fn set_prompt_content(&mut self, content: String, pos: usize) {
        self.exec_lua(&mut || -> LuaResult<()> {
            self.state
                .set_named_registry_value(PROMPT_CONTENT, content.clone())?;
            self.state
                .set_named_registry_value(PROMPT_CURSOR_INDEX, pos)?;
            Ok(())
        });
    }

    pub fn set_prompt_mask_content(&mut self, mask: &model::PromptMask) {
        let updated_mask = mask.to_table(&self.state).unwrap();
        self.state
            .set_named_registry_value(PROMPT_MASK_CONTENT, updated_mask)
            .unwrap();
    }

    pub fn on_prompt_update(&self, content: &str) {
        self.exec_lua(&mut || -> LuaResult<()> {
            let table: mlua::Table = self
                .state
                .named_registry_value(PROMPT_INPUT_LISTENER_TABLE)?;
            for pair in table.pairs::<mlua::Value, mlua::Function>() {
                let (_, cb) = pair?;
                cb.call::<()>(content)?;
            }
            Ok(())
        });
    }

    pub fn on_mud_output(&self, line: &mut Line) {
        if !line.flags.bypass_script {
            let world = line.world.clone();
            let mut lline = LuaLine::from(line.clone());
            self.exec_lua(&mut || {
                self.with_world(world.as_deref(), || -> LuaResult<()> {
                    let table: mlua::Table =
                        self.state.named_registry_value(MUD_OUTPUT_LISTENER_TABLE)?;
                    for pair in table.pairs::<mlua::Value, mlua::Function>() {
                        let (_, cb) = pair?;
                        lline = cb.call::<LuaLine>(lline.clone())?;
                    }
                    line.replace_with(&lline.inner);
                    if let Some(replacement) = &lline.replacement {
                        line.set_content(replacement);
                    }
                    Ok(())
                })
            });
        }
    }

    pub fn on_mud_input(&self, line: &mut Line) {
        if !line.flags.bypass_script {
            let world = line.world.clone();
            let mut lline = LuaLine::from(line.clone());
            let res = self.exec_lua(&mut || {
                self.with_world(world.as_deref(), || -> LuaResult<()> {
                    let table: mlua::Table =
                        self.state.named_registry_value(MUD_INPUT_LISTENER_TABLE)?;
                    for pair in table.pairs::<mlua::Value, mlua::Function>() {
                        let (_, cb) = pair?;
                        lline = cb.call::<LuaLine>(lline.clone())?;
                    }
                    line.replace_with(&lline.inner);
                    if let Some(replacement) = &lline.replacement {
                        line.set_content(replacement);
                    }
                    Ok(())
                })
            });
            if res.is_none() {
                line.flags.matched = true;
            }
        }
    }

    pub fn on_quit(&self) {
        self.exec_lua(&mut || -> LuaResult<()> {
            let table: mlua::Table = self
                .state
                .named_registry_value(BLIGHT_ON_QUIT_LISTENER_TABLE)?;
            for pair in table.pairs::<mlua::Value, mlua::Function>() {
                let (_, cb) = pair?;
                cb.call::<()>(())?;
            }
            Ok(())
        });
    }

    pub fn run_timed_function(&mut self, id: u32) {
        self.exec_lua(&mut || -> LuaResult<()> {
            let core_table: mlua::Table =
                self.state.named_registry_value(TIMED_CALLBACK_TABLE_CORE)?;
            match core_table.get(id)? {
                mlua::Value::Function(func) => func.call::<()>(()),
                _ => {
                    let table: mlua::Table =
                        self.state.named_registry_value(TIMED_CALLBACK_TABLE)?;
                    match table.get(id)? {
                        mlua::Value::Function(func) => func.call::<()>(()),
                        _ => Ok(()),
                    }
                }
            }
        });
    }

    pub fn tick(&mut self, millis: u128) {
        self.exec_lua(&mut || -> LuaResult<()> {
            let core_tick_table: mlua::Table = self
                .state
                .named_registry_value(TIMER_TICK_CALLBACK_TABLE_CORE)?;
            let tick_table: mlua::Table =
                self.state.named_registry_value(TIMER_TICK_CALLBACK_TABLE)?;
            let pairs = core_tick_table
                .pairs::<mlua::Integer, mlua::Function>()
                .chain(tick_table.pairs::<mlua::Integer, mlua::Function>());
            for pair in pairs.flatten() {
                pair.1.call::<()>(millis)?;
            }

            Ok(())
        });
    }

    pub fn remove_timed_function(&mut self, id: u32) {
        self.exec_lua(&mut || -> LuaResult<()> {
            let core_table: mlua::Table =
                self.state.named_registry_value(TIMED_CALLBACK_TABLE_CORE)?;
            let table: mlua::Table = self.state.named_registry_value(TIMED_CALLBACK_TABLE)?;
            core_table.set(id, mlua::Nil)?;
            table.set(id, mlua::Nil)
        });
    }

    pub fn forget_world(&self, world: &str) -> Result<()> {
        self.cleanup_world(world)?;
        let ud: AnyUserData = self.state.globals().get(Store::LUA_GLOBAL_NAME)?;
        let prefix = format!("world:{}:{}:", world.len(), world);
        ud.borrow_mut::<Store>()?
            .memory_storage
            .retain(|key, _| !key.starts_with(&prefix));
        self.state
            .load("if history.clear_world then history.clear_world(...) end")
            .call::<()>(world)?;
        Ok(())
    }

    pub fn cleanup_world(&self, world: &str) -> Result<()> {
        let backend: Backend = self.state.named_registry_value(BACKEND)?;
        if let Some(wm) = backend.writer.world_manager.as_ref() {
            if let Some(world) = wm.lock().unwrap().worlds.get_mut(world) {
                world.scope_epoch += 1;
                world.dialog = None;
                world.gauges.clear();
                world.status = Default::default();
            }
        }
        let scope: mlua::Table = self.state.globals().get("_scope")?;
        scope.get::<mlua::Function>("cleanup")?.call::<()>(world)?;
        // Remove invalid callbacks instead of retaining inert closures across reloads.
        for key in [
            MUD_INPUT_LISTENER_TABLE,
            MUD_OUTPUT_LISTENER_TABLE,
            ON_CONNECTION_CALLBACK_TABLE,
            ON_DISCONNECT_CALLBACK_TABLE,
            ON_CONNECTION_FAILED_CALLBACK_TABLE,
            PROTO_ENABLED_LISTENERS_TABLE,
            PROTO_DISABLED_LISTENERS_TABLE,
            PROTO_SUBNEG_LISTENERS_TABLE,
            FS_LISTENERS,
            BLIGHT_ON_DIMENSIONS_CHANGE_LISTENER_TABLE,
            COMPLETION_CALLBACK_TABLE,
            TIMER_TICK_CALLBACK_TABLE,
            PROMPT_INPUT_LISTENER_TABLE,
            BLIGHT_ON_QUIT_LISTENER_TABLE,
            SCRIPT_RESET_LISTENERS,
        ] {
            if let Ok(table) = self.state.named_registry_value::<mlua::Table>(key) {
                let alive: mlua::Function = scope.get("alive")?;
                let callbacks: Vec<mlua::Function> = table
                    .pairs::<mlua::Value, mlua::Function>()
                    .map(|pair| pair.map(|(_, callback)| callback))
                    .collect::<LuaResult<_>>()?;
                table.clear()?;
                for callback in callbacks {
                    if alive.call::<bool>(callback.clone())? {
                        table.raw_push(callback)?;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn load_script(&mut self, path: &str) -> Result<()> {
        info!("Loading: {}", path);
        let file_path = expand_tilde(path);
        let mut file = File::open(file_path.as_ref())?;
        let dir = file_path.rsplit_once('/').unwrap_or(("", "")).0;
        let mut content = String::new();
        file.read_to_string(&mut content)?;
        (|| -> LuaResult<()> {
            let package: mlua::Table = self.state.globals().get("package")?;
            let ppath = package.get::<String>("path")?;
            package.set("path", format!("{dir}/?.lua;{ppath}"))?;
            let result = self.state.load(&content).set_name(path).exec();
            package.set("path", ppath)?;
            result
        })()?;
        Ok(())
    }

    pub fn eval(&mut self, script: &str) -> Result<()> {
        self.exec_lua(&mut || -> LuaResult<()> {
            self.state.load(script).exec()?;
            Ok(())
        });
        Ok(())
    }

    pub fn on_connect(&mut self, info: ConnectionInfo) {
        self.exec_lua(&mut || -> LuaResult<()> {
            self.state.set_named_registry_value(IS_CONNECTED, true)?;
            self.state
                .set_named_registry_value(CONNECTION_ID, info.id)?;
            let table: mlua::Table = self
                .state
                .named_registry_value(ON_CONNECTION_CALLBACK_TABLE)?;
            for pair in table.pairs::<mlua::Value, mlua::Function>() {
                let (_, cb) = pair.unwrap();
                // Pass (host, port, info) for backward compatibility
                cb.call::<()>((info.host.clone(), info.port, info.clone()))?;
            }
            Ok(())
        });
    }

    pub fn on_disconnect(&mut self) {
        self.exec_lua(&mut || -> LuaResult<()> {
            self.state.set_named_registry_value(IS_CONNECTED, false)?;
            let table: mlua::Table = self
                .state
                .named_registry_value(ON_DISCONNECT_CALLBACK_TABLE)?;
            for pair in table.pairs::<mlua::Value, mlua::Function>() {
                let (_, cb) = pair.unwrap();
                cb.call::<()>(())?;
            }
            Ok(())
        });
    }

    pub fn on_connection_failed(&mut self) {
        self.exec_lua(&mut || -> LuaResult<()> {
            self.state.set_named_registry_value(IS_CONNECTED, false)?;
            let table: mlua::Table = self
                .state
                .named_registry_value(ON_CONNECTION_FAILED_CALLBACK_TABLE)?;
            for pair in table.pairs::<mlua::Value, mlua::Function>() {
                let (_, cb) = pair.unwrap();
                cb.call::<()>(())?;
            }
            Ok(())
        });
    }

    pub(crate) fn refresh_naws(&self) {
        self.exec_lua(&mut || {
            if let Some(ui) = self.state.globals().get::<Option<mlua::Table>>("ui")? {
                let status = ui.get::<mlua::Table>("status")?;
                status.get::<mlua::Function>("_resize")?.call::<()>(())?;
            }
            Ok(())
        });
    }

    pub fn set_dimensions(&mut self, dim: (u16, u16)) {
        self.exec_lua(&mut || -> LuaResult<()> {
            let blight_aud: AnyUserData = self.state.globals().get("blight")?;
            {
                let mut blight = blight_aud.borrow_mut::<Blight>()?;
                blight.screen_dimensions = dim;
            }
            let table: mlua::Table = self
                .state
                .named_registry_value(BLIGHT_ON_DIMENSIONS_CHANGE_LISTENER_TABLE)?;
            for pair in table.pairs::<mlua::Value, mlua::Function>() {
                let (_, cb) = pair?;
                cb.call::<()>(dim)?;
            }
            Ok(())
        });
    }

    pub fn set_reader_mode(&mut self, reader_mode: bool) {
        self.reader_mode = reader_mode;
        self.exec_lua(&mut || -> LuaResult<()> {
            let blight_aud: AnyUserData = self.state.globals().get("blight")?;
            let mut blight = blight_aud.borrow_mut::<Blight>()?;
            blight.reader_mode = reader_mode;
            Ok(())
        });
    }

    pub fn set_tts_enabled(&mut self, tts_enabled: bool) {
        {
            self.tts_enabled = tts_enabled;
            self.exec_lua(&mut || -> LuaResult<()> {
                let tts_aud: AnyUserData = self.state.globals().get("tts")?;
                let mut tts = tts_aud.borrow_mut::<Tts>()?;
                tts.enabled = tts_enabled;
                Ok(())
            });
        }
    }

    pub fn with_world<T>(
        &self,
        world: Option<&str>,
        callback: impl FnOnce() -> LuaResult<T>,
    ) -> LuaResult<T> {
        let backend: Backend = self.state.named_registry_value(BACKEND)?;
        backend.writer.with_context(world.map(str::to_string), || {
            let result = callback();
            if let Err(error) = &result {
                backend.writer.send(Event::Error(error.to_string())).ok();
            }
            result
        })
    }

    pub fn capture_display_event(&self, event: Event) -> Event {
        let backend: Backend = self.state.named_registry_value(BACKEND).unwrap();
        if let Some(wm) = &backend.writer.world_manager {
            let worlds = wm.lock().unwrap();
            let world = worlds.get_active_world();
            Event::Owned(
                worlds.active_world.clone(),
                world.id,
                world.scope_epoch,
                Box::new(event),
            )
        } else {
            event
        }
    }

    pub fn displayed_world(&self) -> Option<String> {
        let blight: AnyUserData = self.state.globals().get("blight").ok()?;
        let wm = blight.borrow::<Blight>().ok()?.world_manager_ref()?;
        let name = wm.lock().unwrap().active_world.clone();
        Some(name)
    }

    pub fn set_event_world(&self, world: Option<&str>) {
        let backend: Backend = self.state.named_registry_value(BACKEND).unwrap();
        *backend.writer.context.lock().unwrap() = world.map(str::to_string);
    }

    // Restore callback context even when Lua raises an error, so later sends
    // outside a callback continue to target the active world.
    fn with_protocol_world(
        &self,
        world: &str,
        callback: impl FnOnce() -> LuaResult<()>,
    ) -> LuaResult<()> {
        self.with_world(Some(world), callback)
    }

    pub fn proto_disabled(&mut self, world: &str, proto: u8) {
        self.exec_lua(&mut || {
            self.with_protocol_world(world, || {
                let table: mlua::Table = self
                    .state
                    .named_registry_value(PROTO_DISABLED_LISTENERS_TABLE)?;
                for pair in table.pairs::<mlua::Value, mlua::Function>() {
                    let (_, cb) = pair.unwrap();
                    cb.call::<()>(proto)?;
                }
                Ok(())
            })
        });
    }

    pub fn proto_enabled(&mut self, world: &str, proto: u8) {
        self.exec_lua(&mut || {
            self.with_protocol_world(world, || {
                let table: mlua::Table = self
                    .state
                    .named_registry_value(PROTO_ENABLED_LISTENERS_TABLE)?;
                for pair in table.pairs::<mlua::Value, mlua::Function>() {
                    let (_, cb) = pair.unwrap();
                    cb.call::<()>(proto)?;
                }
                Ok(())
            })
        });
    }

    pub fn proto_subneg(&mut self, world: &str, proto: u8, bytes: &[u8]) {
        self.exec_lua(&mut || {
            self.with_protocol_world(world, || {
                let table: mlua::Table = self
                    .state
                    .named_registry_value(PROTO_SUBNEG_LISTENERS_TABLE)?;
                for pair in table.pairs::<mlua::Value, mlua::Function>() {
                    let (_, cb) = pair.unwrap();
                    cb.call::<()>((proto, bytes.to_vec()))?;
                }
                Ok(())
            })
        });
    }

    pub(crate) fn suggestions(&self, input: &str, world: Option<&str>) -> Vec<Suggestion> {
        self.exec_lua(&mut || {
            self.with_world(world, || {
                let ui: mlua::Table = self.state.globals().get("ui")?;
                let suggest: mlua::Function = ui.get("suggest")?;
                let (items, highlights) =
                    suggest.call::<(Option<Vec<String>>, Option<mlua::Table>)>(input)?;
                items
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|item| !item.is_empty() && !item.contains(char::is_control))
                    .map(|text| {
                        let positions = match &highlights {
                            Some(table) => table.get::<Option<Vec<usize>>>(text.as_str())?,
                            None => None,
                        };
                        Ok(Suggestion {
                            text,
                            highlights: positions.unwrap_or_default(),
                        })
                    })
                    .collect()
            })
        })
        .unwrap_or_default()
    }

    pub(crate) fn suggestion_key(
        &self,
        world: Option<&str>,
        key: &str,
        index: Option<usize>,
        count: usize,
    ) -> Option<(usize, bool)> {
        self.exec_lua(&mut || {
            self.with_world(world, || {
                let ui: mlua::Table = self.state.globals().get("ui")?;
                let callback: mlua::Function = ui.get("suggestion_key")?;
                let (next, accept) = callback.call::<(Option<usize>, Option<bool>)>((
                    key,
                    index.unwrap_or(0) + 1,
                    count,
                    index.is_some(),
                ))?;
                Ok(next.map(|i| (i, accept.unwrap_or(false))))
            })
        })
        .flatten()
    }

    #[cfg(test)]
    pub fn tab_complete(&mut self, input: &str) -> Completions {
        self.tab_complete_in(input, self.displayed_world().as_deref())
    }

    pub(crate) fn tab_complete_in(&self, input: &str, world: Option<&str>) -> Completions {
        self.exec_lua(&mut || {
            self.with_world(world, || -> LuaResult<Completions> {
                let mut completions = Completions::default();
                let cb_table: mlua::Table =
                    self.state.named_registry_value(COMPLETION_CALLBACK_TABLE)?;
                for cb in cb_table.sequence_values::<mlua::Function>() {
                    let cb = cb?;
                    let result = cb.call::<mlua::MultiValue>(input.to_string())?;
                    if !result.is_empty() {
                        let mut it = result.into_iter();
                        if let Some(Value::Table(table)) = it.next() {
                            if let Ok(mut comps) =
                                Vec::<String>::from_lua(Value::Table(table), &self.state)
                            {
                                comps.sort();
                                completions.add_all(&mut comps);
                            }
                        }
                        if let Some(Value::Boolean(lock)) = it.next() {
                            completions.lock(lock);
                        }
                    }
                }
                if completions.iter().next().is_none() {
                    let ui: mlua::Table = self.state.globals().get("ui")?;
                    if let Some(words) = ui.get::<Option<mlua::Function>>("complete_words")? {
                        completions.add_all(&mut words.call::<Vec<String>>(input)?);
                    }
                }
                Ok(completions)
            })
        })
        .unwrap_or_default()
    }

    pub(crate) fn clear_input_handler(&self) {
        self.exec_lua(&mut || self.state.unset_named_registry_value(INPUT_HANDLER));
    }

    pub(crate) fn mcp_active(&self, world: &str) -> bool {
        self.state
            .globals()
            .get::<mlua::Table>("mcp")
            .and_then(|mcp| mcp.get::<mlua::Function>("active"))
            .and_then(|active| active.call::<bool>(world))
            .unwrap_or(false)
    }

    pub(crate) fn handle_mcp(&self, world: &str, line: &str) -> bool {
        self.with_world(Some(world), || {
            self.state
                .globals()
                .get::<mlua::Table>("mcp")?
                .get::<mlua::Function>("_receive")?
                .call::<bool>(line)
        })
        .unwrap_or(false)
    }

    pub(crate) fn browse_help(&self, query: &str) -> LuaResult<()> {
        self.with_world(self.displayed_world().as_deref(), || {
            self.state
                .globals()
                .get::<mlua::Table>("ui")?
                .get::<mlua::Function>("help")?
                .call::<()>(query)
        })
    }

    pub(crate) fn inspect_object(&self, world: &str, reference: &str) {
        let _ = self.with_world(Some(world), || {
            self.state
                .globals()
                .get::<mlua::Table>("ui")?
                .get::<mlua::Function>("inspect")?
                .call::<()>(reference)
        });
    }

    pub(crate) fn review_paste(&self, text: &str) -> bool {
        self.with_world(self.displayed_world().as_deref(), || {
            self.state
                .globals()
                .get::<mlua::Table>("ui")?
                .get::<mlua::Function>("_paste")?
                .call::<bool>(text)
        })
        .unwrap_or(true)
    }

    pub(crate) fn dialog_key(&self, key: &str, data: Option<&str>) {
        let _ = self.with_world(self.displayed_world().as_deref(), || {
            let ui: mlua::Table = self.state.globals().get("ui")?;
            ui.get::<mlua::Function>("_dialog_key")?
                .call::<()>((key, data))
        });
    }

    pub(crate) fn input_key(
        &self,
        key: &str,
        paste: Option<&str>,
    ) -> Option<(
        String,
        Option<usize>,
        Option<Arc<crate::ui::widget::Picker>>,
    )> {
        let result = self
            .with_world(self.displayed_world().as_deref(), || {
                let Some(handler) = self
                    .state
                    .named_registry_value::<Option<mlua::Function>>(INPUT_HANDLER)?
                else {
                    return Ok(None);
                };
                let (text, cursor, picker) = handler.call::<(
                    Option<String>,
                    Option<usize>,
                    Option<crate::ui::widget::Picker>,
                )>((key, paste))?;
                Ok(text.map(|text| (text, cursor, picker.map(Arc::new))))
            })
            .ok()
            .flatten();
        if !matches!(result, Some((_, Some(_), _))) {
            self.clear_input_handler();
        }
        result
    }

    pub fn check_bindings(&mut self, cmd: &str) -> bool {
        let mut response = false;
        debug!("Checking binding: {cmd}");
        let blight: AnyUserData = self.state.globals().get("blight").unwrap();
        blight.borrow_mut::<Blight>().unwrap().in_key_binding = true;
        self.exec_lua(&mut || -> LuaResult<()> {
            let bind_table: mlua::Table = self.state.named_registry_value(COMMAND_BINDING_TABLE)?;
            if let Ok(callback) = bind_table.get::<mlua::Function>(cmd) {
                response = true;
                callback.call::<()>(())
            } else {
                Ok(())
            }
        });
        blight.borrow_mut::<Blight>().unwrap().in_key_binding = false;
        response
    }

    pub fn get_ui_events(&mut self) -> Vec<UiEvent> {
        match (|| -> LuaResult<Vec<UiEvent>> {
            let blight_aud: AnyUserData = self.state.globals().get("blight")?;
            let mut blight = blight_aud.borrow_mut::<Blight>()?;
            let events = blight.get_ui_events();
            Ok(events)
        })() {
            Ok(data) => data,
            Err(msg) => {
                let backend: Backend = self.state.named_registry_value(BACKEND).unwrap();
                let _ = backend.writer.send(Event::Error(msg.to_string()));
                let _ = backend.writer.send(Event::LuaError(msg.to_string()));
                vec![]
            }
        }
    }
}

#[cfg(test)]
mod lua_script_tests {
    use super::ConnectionInfo;
    use super::LuaScript;
    use super::LuaScriptBuilder;
    use super::CONNECTION_ID;
    use crate::event::QuitMethod;
    use crate::lua::constants::{IS_CONNECTED, TIMED_CALLBACK_TABLE};
    use crate::model::Completions;
    use crate::model::{Connection, PromptMask, Regex};
    use crate::{event::Event, lua::regex::Regex as LReg, model::Line, PROJECT_NAME, VERSION};
    use libmudtelnet::bytes::Bytes;
    use mlua::Table;
    use std::{
        collections::BTreeMap,
        sync::mpsc::{channel, Receiver, Sender},
    };

    fn test_trigger(line: &str, lua: &LuaScript) -> bool {
        let mut line = Line::from(line);
        lua.on_mud_output(&mut line);
        line.flags.matched
    }

    fn test_prompt_trigger(line: &str, lua: &LuaScript) -> bool {
        let mut line = Line::from(line);
        line.flags.prompt = true;
        lua.on_mud_output(&mut line);
        line.flags.matched
    }

    fn get_lua() -> (LuaScript, Receiver<Event>) {
        let (writer, reader): (Sender<Event>, Receiver<Event>) = channel();
        let lua = LuaScriptBuilder::new(writer).dimensions((80, 80)).build();
        loop {
            if reader.try_recv().is_err() {
                break;
            }
        }
        (lua, reader)
    }

    #[test]
    fn test_lua_trigger() {
        let create_trigger_lua = r#"
        trigger.add("^test$", {gag=true}, function () end)
        "#;

        let lua = get_lua().0;
        lua.state.load(create_trigger_lua).exec().unwrap();

        assert!(test_trigger("test", &lua));
        assert!(!test_trigger("test test", &lua));
    }

    #[test]
    fn test_lua_counted_trigger() {
        let create_trigger_lua = r#"
        trigger.add("^test$", {count=3}, function () end)
        "#;

        let lua = get_lua().0;
        lua.state.load(create_trigger_lua).exec().unwrap();

        assert!(test_trigger("test", &lua));
        assert!(test_trigger("test", &lua));
        assert!(test_trigger("test", &lua));
        assert!(!test_trigger("test", &lua));
    }

    #[test]
    fn test_lua_prompt_trigger() {
        let create_prompt_trigger_lua = r#"
        trigger.add("^test$", {prompt=true, gag=true}, function () end)
        "#;

        let lua = get_lua().0;
        lua.state.load(create_prompt_trigger_lua).exec().unwrap();

        assert!(test_prompt_trigger("test", &lua));
        assert!(!test_prompt_trigger("test test", &lua));
    }

    #[test]
    fn test_lua_trigger_id_increment() {
        let lua = get_lua().0;
        lua.state
            .load(r#"trigger.add("^test regular$", {}, function () end)"#)
            .exec()
            .unwrap();
        lua.state
            .load(r#"trigger.add("^test regular$", {}, function () end)"#)
            .exec()
            .unwrap();
        let ttrig: u32 = lua
            .state
            .load(r#"return trigger.add("^test$", {}, function () end).id"#)
            .call(())
            .unwrap();
        let ptrig: u32 = lua
            .state
            .load(r#"return trigger.add("^test$", {prompt=true}, function () end).id"#)
            .call(())
            .unwrap();

        assert_ne!(ttrig, ptrig);
    }

    #[test]
    fn test_lua_raw_trigger() {
        let create_trigger_lua = r#"
        trigger.add("^\\x1b\\[31mtest\\x1b\\[0m$", {raw=true}, function () end)
        "#;

        let (lua, _reader) = get_lua();
        lua.state.load(create_trigger_lua).exec().unwrap();

        assert!(test_trigger("\x1b[31mtest\x1b[0m", &lua));
        assert!(!test_trigger("test", &lua));
    }

    #[test]
    fn test_remove_trigger() {
        let lua = get_lua().0;
        let ttrig: u32 = lua
            .state
            .load(r#"return trigger.add("^test$", {}, function () end).id"#)
            .call(())
            .unwrap();
        let ptrig: u32 = lua
            .state
            .load(r#"return trigger.add("^test$", {prompt=true}, function () end).id"#)
            .call(())
            .unwrap();

        assert!(test_trigger("test", &lua));
        assert!(test_prompt_trigger("test", &lua));

        lua.state
            .load(&format!("trigger.remove({})", ttrig))
            .exec()
            .unwrap();

        assert!(test_prompt_trigger("test", &lua));
        assert!(!test_trigger("test", &lua));

        lua.state
            .load(&format!("trigger.remove({})", ptrig))
            .exec()
            .unwrap();

        assert!(!test_trigger("test", &lua));
        assert!(!test_prompt_trigger("test", &lua));
    }

    fn check_alias_match(lua: &LuaScript, mut line: Line) -> bool {
        lua.on_mud_input(&mut line);
        line.flags.matched
    }

    #[test]
    fn test_lua_alias() {
        let create_alias_lua = r#"
        alias.add("^test$", function () end)
        "#;

        let lua = get_lua().0;
        lua.state.load(create_alias_lua).exec().unwrap();

        assert!(check_alias_match(&lua, Line::from("test")));
        assert!(!check_alias_match(&lua, Line::from(" test")));
    }

    #[test]
    fn test_lua_remove_alias() {
        let create_alias_lua = r#"
        return alias.add("^test$", function () end).id
        "#;

        let lua = get_lua().0;
        let index: i32 = lua.state.load(create_alias_lua).call(()).unwrap();

        assert!(check_alias_match(&lua, Line::from("test")));

        let delete_alias = format!("alias.remove({})", index);
        lua.state.load(&delete_alias).exec().unwrap();
        assert!(!check_alias_match(&lua, Line::from("test")));
    }

    #[test]
    fn test_trigger_with_regex_object() {
        let create_trigger_lua = r#"
        local re = regex.new("^test$", {case_insensitive = true})
        trigger.add(re, {gag=true}, function () end)
        "#;

        let lua = get_lua().0;
        lua.state.load(create_trigger_lua).exec().unwrap();

        // Should match lowercase
        assert!(test_trigger("test", &lua));
        // Should match uppercase due to case_insensitive
        assert!(test_trigger("TEST", &lua));
        // Should match mixed case
        assert!(test_trigger("TeSt", &lua));
    }

    #[test]
    fn test_trigger_with_regex_object_returns_trigger() {
        let lua = get_lua().0;
        let id: u32 = lua
            .state
            .load(
                r#"
        local re = regex.new("^test$")
        return trigger.add(re, {}, function () end).id
        "#,
            )
            .call(())
            .unwrap();

        assert!(id > 0);
    }

    #[test]
    fn test_trigger_group_add_with_regex_object() {
        let lua = get_lua().0;
        lua.state
            .load(
                r#"
        local re = regex.new("^hello$", {case_insensitive = true})
        local group = trigger.add_group()
        group:add(re, {}, function () end)
        "#,
            )
            .exec()
            .unwrap();
    }

    #[test]
    fn test_alias_with_regex_object() {
        let create_alias_lua = r#"
        local re = regex.new("^test$", {case_insensitive = true})
        alias.add(re, function () end)
        "#;

        let lua = get_lua().0;
        lua.state.load(create_alias_lua).exec().unwrap();

        // Should match lowercase
        assert!(check_alias_match(&lua, Line::from("test")));
        // Should match uppercase due to case_insensitive
        assert!(check_alias_match(&lua, Line::from("TEST")));
        // Should match mixed case
        assert!(check_alias_match(&lua, Line::from("TeSt")));
    }

    #[test]
    fn test_alias_with_regex_object_returns_alias() {
        let lua = get_lua().0;
        let id: u32 = lua
            .state
            .load(
                r#"
        local re = regex.new("^test$")
        return alias.add(re, function () end).id
        "#,
            )
            .call(())
            .unwrap();

        assert!(id > 0);
    }

    #[test]
    fn test_alias_group_add_with_regex_object() {
        let lua = get_lua().0;
        lua.state
            .load(
                r#"
        local re = regex.new("^hello$", {case_insensitive = true})
        local group = alias.add_group()
        group:add(re, function () end)
        "#,
            )
            .exec()
            .unwrap();
    }

    #[test]
    fn test_trigger_string_still_works() {
        // Verify existing string-based API still works
        let lua = get_lua().0;
        lua.state
            .load(r#"trigger.add("^test$", {}, function () end)"#)
            .exec()
            .unwrap();

        assert!(test_trigger("test", &lua));
        assert!(!test_trigger("TEST", &lua)); // Should NOT match - no case_insensitive
    }

    #[test]
    fn test_alias_string_still_works() {
        // Verify existing string-based API still works
        let lua = get_lua().0;
        lua.state
            .load(r#"alias.add("^test$", function () end)"#)
            .exec()
            .unwrap();

        assert!(check_alias_match(&lua, Line::from("test")));
        assert!(!check_alias_match(&lua, Line::from("TEST"))); // Should NOT match - no case_insensitive
    }

    #[test]
    fn test_dimensions() {
        let mut lua = get_lua().0;
        lua.state
            .load(
                r#"
        width = 0
        height = 0
        blight.on_dimensions_change(function (w, h)
            width = w
            height = h
        end)
        "#,
            )
            .exec()
            .unwrap();
        let dim: (u16, u16) = lua
            .state
            .load("return blight.terminal_dimensions()")
            .call(())
            .unwrap();
        assert_eq!(dim, (80, 80));
        lua.set_dimensions((70, 70));
        let dim: (u16, u16) = lua
            .state
            .load("return blight.terminal_dimensions()")
            .call(())
            .unwrap();
        assert_eq!(dim, (70, 70));
        assert_eq!(lua.state.globals().get::<i16>("width").unwrap(), 70);
        assert_eq!(lua.state.globals().get::<i16>("height").unwrap(), 70);
    }

    #[test]
    fn test_enable_proto() {
        let send_gmcp_lua = r#"
        core.enable_protocol(200)
        "#;

        let (lua, reader) = get_lua();
        lua.state.load(send_gmcp_lua).exec().unwrap();

        assert_eq!(reader.recv(), Ok(Event::EnableProto(200)));
    }

    #[test]
    fn test_proto_send() {
        let send_gmcp_lua = r#"
        core.subneg_send(201, { 255, 250, 86, 255, 240 })
        "#;

        let (lua, reader) = get_lua();
        lua.state.load(send_gmcp_lua).exec().unwrap();

        assert_eq!(
            reader.recv(),
            Ok(Event::ProtoSubnegSend(
                None,
                201,
                Bytes::copy_from_slice(&[255, 250, 86, 255, 240])
            ))
        );
    }

    #[test]
    fn test_version() {
        let lua = get_lua().0;
        let (name, version): (String, String) = lua
            .state
            .load("return blight.version()")
            .call::<(String, String)>(())
            .unwrap();
        assert_eq!(version, VERSION);
        assert_eq!(name, PROJECT_NAME);
    }

    fn assert_event(lua_code: &str, event: Event) {
        let (lua, reader) = get_lua();
        lua.state.load(lua_code).exec().unwrap();

        assert_eq!(reader.recv(), Ok(event));
    }

    fn assert_events(lua_code: &str, events: Vec<Event>) {
        let (lua, reader) = get_lua();
        lua.state.load(lua_code).exec().unwrap();

        for event in events.iter() {
            assert_eq!(reader.recv(), Ok(event.clone()));
        }
    }

    #[test]
    fn test_output() {
        let (lua, _) = get_lua();
        lua.state
            .load("blight.output(\"test\", \"test\")")
            .exec()
            .unwrap();
        assert_eq!(lua.get_output_lines(), vec![Line::from("test test")]);
    }

    #[test]
    fn test_load() {
        assert_event(
            "script.load(\"/some/fancy/path\")",
            Event::LoadScript("/some/fancy/path".to_string()),
        );
    }

    #[test]
    fn test_reset() {
        assert_event("script.reset()", Event::ResetScript);
    }

    #[test]
    fn test_sending() {
        assert_events(
            "mud.send(\"message\")",
            vec![Event::ServerInput(None, Line::from("message"))],
        );
    }

    #[test]
    fn test_conditional_gag() {
        let trigger = r#"
        trigger.add("^Health (\\d+)$", {}, function (matches, line)
            if matches[2] == "100" then
                line:gag(true)
            end
        end)
        "#;

        let (lua, _reader) = get_lua();
        lua.state.load(trigger).exec().unwrap();

        let mut line = Line::from("Health 100");
        lua.on_mud_output(&mut line);
        assert!(line.flags.gag);

        let mut line = Line::from("Health 10");
        lua.on_mud_output(&mut line);
        assert!(!line.flags.gag);
    }

    fn check_color(lua: &LuaScript, output: &str, result: &str) {
        lua.state
            .load(&format!("blight.output({})", output))
            .exec()
            .unwrap();
        assert_eq!(lua.get_output_lines()[0], Line::from(result));
    }

    #[test]
    fn test_color_output() {
        let (lua, _reader) = get_lua();
        check_color(
            &lua,
            "C_RED .. \"COLOR\" .. C_RESET",
            "\x1b[31mCOLOR\x1b[0m",
        );
        check_color(
            &lua,
            "C_GREEN .. \"COLOR\" .. C_RESET",
            "\x1b[32mCOLOR\x1b[0m",
        );
        check_color(
            &lua,
            "C_YELLOW .. \"COLOR\" .. C_RESET",
            "\x1b[33mCOLOR\x1b[0m",
        );
        check_color(
            &lua,
            "C_BLUE .. \"COLOR\" .. C_RESET",
            "\x1b[34mCOLOR\x1b[0m",
        );
        check_color(
            &lua,
            "C_MAGENTA .. \"COLOR\" .. C_RESET",
            "\x1b[35mCOLOR\x1b[0m",
        );
        check_color(
            &lua,
            "C_CYAN .. \"COLOR\" .. C_RESET",
            "\x1b[36mCOLOR\x1b[0m",
        );
        check_color(
            &lua,
            "C_WHITE .. \"COLOR\" .. C_RESET",
            "\x1b[37mCOLOR\x1b[0m",
        );
    }

    #[test]
    fn test_bindings() {
        let lua_code = r#"
        blight.bind("ctrl-a", function ()
            blight.output("ctrl-a")
        end)
        blight.bind("f1", function ()
            blight.output("f1")
        end)
        blight.bind("alt-1", function ()
            blight.output("alt-1")
        end)
        blight.bind("\x1b[1;5A", function ()
            blight.output("ctrl-up")
        end)
        "#;

        let (mut lua, _reader) = get_lua();
        lua.state.load(lua_code).exec().unwrap();

        lua.check_bindings("ctrl-a");
        assert_eq!(lua.get_output_lines(), [Line::from("ctrl-a")]);
        lua.check_bindings("alt-1");
        assert_eq!(lua.get_output_lines(), [Line::from("alt-1")]);
        lua.check_bindings("f1");
        assert_eq!(lua.get_output_lines(), [Line::from("f1")]);
        lua.check_bindings("ctrl-0");
        assert_eq!(lua.get_output_lines(), []);
        lua.check_bindings("\x1b[1;5a");
        assert_eq!(lua.get_output_lines(), [Line::from("ctrl-up")]);
    }

    #[test]
    fn test_on_connect_test() {
        let lua_code = r#"
        mud.on_connect(function (host, port)
            blight.output(host .. ":" .. port .. "-1")
        end)
        mud.on_connect(function (host, port)
            blight.output(host .. ":" .. port .. "-2")
        end)
        mud.on_connect(function (host, port)
            blight.output(host .. ":" .. port .. "-3")
        end)
        "#;

        let (mut lua, _reader) = get_lua();
        lua.state.load(lua_code).exec().unwrap();

        lua.on_connect(ConnectionInfo {
            host: "test".to_string(),
            port: 21,
            tls: false,
            verify_cert: false,
            name: None,
            id: 12,
        });
        assert_eq!(
            lua.get_output_lines(),
            [
                Line::from("test:21-1"),
                Line::from("test:21-2"),
                Line::from("test:21-3"),
            ]
        );
        assert_eq!(
            lua.state
                .named_registry_value::<u32>(CONNECTION_ID)
                .unwrap(),
            12
        );
        lua.reset((100, 100)).unwrap();
        lua.state.load(lua_code).exec().unwrap();
        lua.on_connect(ConnectionInfo {
            host: "server".to_string(),
            port: 1000,
            tls: false,
            verify_cert: false,
            name: None,
            id: 13,
        });
        assert_eq!(
            lua.get_output_lines(),
            [
                Line::from("server:1000-1"),
                Line::from("server:1000-2"),
                Line::from("server:1000-3"),
            ]
        );
        assert_eq!(
            lua.state
                .named_registry_value::<u32>(CONNECTION_ID)
                .unwrap(),
            13
        );
    }

    #[test]
    fn test_on_connect_with_info() {
        let lua_code = r#"
        mud.on_connect(function (host, port, info)
            blight.output(host .. ":" .. port)
            if info.name then
                blight.output("name:" .. info.name)
            end
            if info.tls then
                blight.output("tls:true")
            end
            blight.output("id:" .. info.id)
        end)
        "#;

        let (mut lua, _reader) = get_lua();
        lua.state.load(lua_code).exec().unwrap();

        lua.on_connect(ConnectionInfo {
            host: "test.example.com".to_string(),
            port: 4000,
            tls: true,
            verify_cert: true,
            name: Some("myserver".to_string()),
            id: 42,
        });
        assert_eq!(
            lua.get_output_lines(),
            [
                Line::from("test.example.com:4000"),
                Line::from("name:myserver"),
                Line::from("tls:true"),
                Line::from("id:42"),
            ]
        );
    }

    #[test]
    fn test_on_disconnect_test() {
        let lua_code = r#"
        mud.on_disconnect(function ()
            blight.output("disconnected1")
        end)
        mud.on_disconnect(function ()
            blight.output("disconnected2")
        end)
        mud.on_disconnect(function ()
            blight.output("disconnected3")
        end)
        "#;

        let (mut lua, _reader) = get_lua();
        lua.state.load(lua_code).exec().unwrap();

        lua.on_disconnect();
        assert_eq!(
            lua.get_output_lines(),
            [
                Line::from("disconnected1"),
                Line::from("disconnected2"),
                Line::from("disconnected3"),
            ]
        );
        lua.reset((100, 100)).unwrap();
        lua.state.load(lua_code).exec().unwrap();
        lua.on_disconnect();
        assert_eq!(
            lua.get_output_lines(),
            [
                Line::from("disconnected1"),
                Line::from("disconnected2"),
                Line::from("disconnected3"),
            ]
        );
    }

    #[test]
    fn test_on_connection_failed() {
        let lua_code = r#"
        mud.on_connect_failed(function ()
            blight.output("failed1")
        end)
        mud.on_connect_failed(function ()
            blight.output("failed2")
        end)
        "#;

        let (mut lua, _reader) = get_lua();
        lua.state.load(lua_code).exec().unwrap();

        lua.on_connection_failed();
        assert_eq!(
            lua.get_output_lines(),
            [Line::from("failed1"), Line::from("failed2"),]
        );

        let is_connected: bool = lua.state.named_registry_value(IS_CONNECTED).unwrap();
        assert!(!is_connected);
    }

    #[test]
    fn test_alias_ids() {
        let (lua, _reader) = get_lua();
        let id = lua
            .state
            .load(r#"return alias.add("test", function () end).id"#)
            .call(())
            .unwrap();

        let aliases: BTreeMap<u32, mlua::Table> = lua
            .state
            .load(r#"return alias.get_group():get_aliases()"#)
            .call(())
            .unwrap();

        assert!(aliases.contains_key(&id));

        let alias: &mlua::Table = aliases.get(&id).unwrap();
        assert_eq!(alias.get::<bool>("enabled").unwrap(), true);
        assert_eq!(alias.get::<LReg>("regex").unwrap().to_string(), "test");

        lua.state.load(r#"alias.clear()"#).exec().unwrap();
        let ids: BTreeMap<u32, mlua::Table> = lua
            .state
            .load(r#"return alias.get_group():get_aliases()"#)
            .call(())
            .unwrap();

        assert!(ids.is_empty());
    }

    #[test]
    fn test_trigger_ids() {
        let (lua, _reader) = get_lua();
        let id = lua
            .state
            .load(r#"return trigger.add("test", {}, function () end).id"#)
            .call(())
            .unwrap();

        let triggers: BTreeMap<u32, mlua::Table> = lua
            .state
            .load(r#"return trigger.get_group():get_triggers()"#)
            .call(())
            .unwrap();

        assert!(triggers.contains_key(&id));

        let trigger: &mlua::Table = triggers.get(&id).unwrap();
        assert_eq!(trigger.get::<LReg>("regex").unwrap().to_string(), "test");
        assert_eq!(trigger.get::<bool>("enabled").unwrap(), true);
        assert_eq!(trigger.get::<bool>("gag").unwrap(), false);
        assert_eq!(trigger.get::<bool>("raw").unwrap(), false);
        assert_eq!(trigger.get::<bool>("prompt").unwrap(), false);

        lua.state.load(r#"trigger.clear()"#).exec().unwrap();
        let ids: BTreeMap<u32, mlua::Table> = lua
            .state
            .load(r#"return trigger.get_group():get_triggers()"#)
            .call(())
            .unwrap();

        assert!(ids.is_empty());
    }

    #[test]
    fn world_navigation_commands_and_activity_binding() {
        let (mut lua, reader) = get_lua();
        for (command, expected) in [
            (
                "/connect -f example.com 4000",
                Event::Connect(Connection::new("example.com", 4000, false, false)),
            ),
            (
                "/world -b example.com 4000 tls",
                Event::ConnectBackground(Connection::new("example.com", 4000, true, true)),
            ),
            (
                "/world example.com 4000",
                Event::Connect(Connection::new("example.com", 4000, false, false)),
            ),
            ("/fg a", Event::SwitchWorld("a".into())),
            ("/fg -<", Event::CycleWorld(false)),
            ("/fg ->", Event::CycleWorld(true)),
            ("/fg -n", Event::SwitchWorld(crate::session::CONSOLE.into())),
            ("/bg", Event::SwitchWorld(crate::session::CONSOLE.into())),
        ] {
            let mut line = Line::from(command);
            lua.on_mud_input(&mut line);
            assert!(line.flags.matched, "{command}");
            assert_eq!(reader.try_recv().unwrap(), expected, "{command}");
        }
        assert!(lua.check_bindings("alt-w"));
        assert_eq!(reader.try_recv().unwrap(), Event::NextActivity);
        for command in ["/worldwide", "/fgfoo", "/connectivity", "/switcheroo"] {
            let mut line = Line::from(command);
            lua.on_mud_input(&mut line);
            assert!(!line.flags.matched, "{command}");
        }
    }

    #[test]
    fn confirm_connection_macros() {
        let (lua, reader) = get_lua();
        lua.on_mud_input(&mut Line::from("/connect example.com 4000"));
        assert_eq!(
            reader.recv().unwrap(),
            Event::Connect(Connection::new("example.com", 4000, false, false))
        );
        lua.on_mud_input(&mut Line::from("/connect example.com 4000 true"));
        assert_eq!(
            reader.recv().unwrap(),
            Event::Connect(Connection::new("example.com", 4000, true, true))
        );
        lua.on_mud_input(&mut Line::from("/connect example.com 4000 true true"));
        assert_eq!(
            reader.recv().unwrap(),
            Event::Connect(Connection::new("example.com", 4000, true, true))
        );
        lua.on_mud_input(&mut Line::from("/connect example.com 4000 true false"));
        assert_eq!(
            reader.recv().unwrap(),
            Event::Connect(Connection::new("example.com", 4000, true, false))
        );
        lua.on_mud_input(&mut Line::from("/disconnect"));
        assert_eq!(reader.recv().unwrap(), Event::CloseWorld(None));

        lua.on_mud_input(&mut Line::from("/reconnect"));
        assert_eq!(reader.recv().unwrap(), Event::Reconnect(None));
    }

    #[test]
    fn confirm_logging_macros() {
        let (lua, reader) = get_lua();
        lua.on_mud_input(&mut Line::from("/start_log test"));
        assert_eq!(
            reader.recv().unwrap(),
            Event::StartLogging("test".to_string(), true)
        );
        lua.on_mud_input(&mut Line::from("/stop_log"));
        assert_eq!(reader.recv().unwrap(), Event::StopLogging);
    }

    #[test]
    fn confirm_load_macro() {
        let (lua, reader) = get_lua();
        lua.on_mud_input(&mut Line::from("/load test"));
        assert_eq!(
            reader.recv().unwrap(),
            Event::LoadScript("test".to_string())
        );
    }

    #[test]
    fn confirm_quit_macro() {
        let (lua, reader) = get_lua();
        lua.on_mud_input(&mut Line::from("/quit"));
        assert_eq!(reader.recv().unwrap(), Event::Quit(QuitMethod::Script));
        lua.on_mud_input(&mut Line::from("/q"));
        assert_eq!(reader.recv().unwrap(), Event::Quit(QuitMethod::Script));
    }

    #[test]
    fn confirm_help_macro() {
        let (lua, reader) = get_lua();
        lua.on_mud_input(&mut Line::from("/help test1"));
        assert_eq!(
            reader.recv().unwrap(),
            Event::ShowHelp("test1".to_string(), true)
        );
    }

    #[test]
    fn confirm_search_macros() {
        let (lua, reader) = get_lua();
        lua.on_mud_input(&mut Line::from("/search test1"));
        let re = Regex::new("test1", None).unwrap();
        assert_eq!(reader.recv().unwrap(), Event::FindBackward(re.clone()));
        lua.on_mud_input(&mut Line::from("/s test1"));
        assert_eq!(reader.recv().unwrap(), Event::FindBackward(re));
    }

    #[test]
    fn confirm_tick_callback() {
        let (mut lua, _reader) = get_lua();
        lua.state
            .load(
                r#"
        total_millis = 0
        timer.on_tick(function (millis) total_millis = total_millis + millis end)
        "#,
            )
            .exec()
            .unwrap();
        lua.tick(100);
        assert_eq!(
            lua.state.globals().get::<u128>("total_millis").unwrap(),
            100
        );
        lua.tick(100);
        assert_eq!(
            lua.state.globals().get::<u128>("total_millis").unwrap(),
            200
        );
        lua.tick(100);
        assert_eq!(
            lua.state.globals().get::<u128>("total_millis").unwrap(),
            300
        );
    }

    #[test]
    fn confirm_quit_callback() {
        let (lua, _reader) = get_lua();
        lua.state
            .load(
                r#"
        quit = false
        blight.on_quit(function () quit = true end)
        "#,
            )
            .exec()
            .unwrap();
        assert!(!lua.state.globals().get::<bool>("quit").unwrap());
        lua.on_quit();
        assert!(lua.state.globals().get::<bool>("quit").unwrap());
    }

    #[test]
    fn confirm_timed_function() {
        let (mut lua, _reader) = get_lua();
        lua.state
            .load(
                r#"
        run = false
        id = timer.add(1, 1, function () run = true end)
        "#,
            )
            .exec()
            .unwrap();
        assert!(!lua.state.globals().get::<bool>("run").unwrap());
        let id = lua.state.globals().get::<u32>("id").unwrap();
        lua.run_timed_function(id);
        assert!(lua.state.globals().get::<bool>("run").unwrap());
    }

    #[test]
    fn confirm_remove_timed_function() {
        let (mut lua, _reader) = get_lua();
        lua.state
            .load(
                r#"
        id = timer.add(1, 1, function () run = true end)
        "#,
            )
            .exec()
            .unwrap();
        let id = lua.state.globals().get::<u32>("id").unwrap();
        assert!(lua
            .state
            .named_registry_value::<mlua::Table>(TIMED_CALLBACK_TABLE)
            .unwrap()
            .contains_key(id)
            .unwrap());
        lua.remove_timed_function(id);
        assert!(!lua
            .state
            .named_registry_value::<mlua::Table>(TIMED_CALLBACK_TABLE)
            .unwrap()
            .contains_key(id)
            .unwrap());
    }

    #[test]
    fn protocol_replies_keep_source_world_and_restore_context_after_errors() {
        let (mut lua, reader) = get_lua();
        lua.state
            .load(
                r#"
            local function reply(proto)
                if proto == 222 then
                    core.subneg_send(proto, {42})
                    error("intentional callback failure")
                end
            end
            core.on_protocol_enabled(reply)
            core.on_protocol_disabled(reply)
            core.subneg_recv(reply)
        "#,
            )
            .exec()
            .unwrap();
        lua.proto_enabled("background", 222);
        lua.proto_disabled("background", 222);
        lua.proto_subneg("background", 222, &[]);
        lua.state
            .load("core.subneg_send(222, {43})")
            .exec()
            .unwrap();
        let replies: Vec<_> = reader
            .try_iter()
            .map(|event| match event {
                Event::Scoped(_, inner) | Event::Owned(_, _, _, inner) => *inner,
                event => event,
            })
            .filter(|event| matches!(event, Event::ProtoSubnegSend(..)))
            .collect();
        assert_eq!(
            replies,
            vec![
                Event::ProtoSubnegSend(Some("background".into()), 222, Bytes::from_static(&[42])),
                Event::ProtoSubnegSend(Some("background".into()), 222, Bytes::from_static(&[42])),
                Event::ProtoSubnegSend(Some("background".into()), 222, Bytes::from_static(&[42])),
                Event::ProtoSubnegSend(None, 222, Bytes::from_static(&[43])),
            ]
        );
    }

    #[test]
    fn confirm_proto_enabled() {
        let (mut lua, _reader) = get_lua();
        lua.state
            .load(
                r#"
        subneg = 0
        core.on_protocol_enabled(function (proto) subneg = proto end)
        "#,
            )
            .exec()
            .unwrap();
        lua.proto_enabled("default", 201);
        assert_eq!(lua.state.globals().get::<u32>("subneg").unwrap(), 201);
    }

    #[test]
    fn confirm_proto_subneg() {
        let (mut lua, _reader) = get_lua();
        lua.state
            .load(
                r#"
        subneg = 0
        core.subneg_recv(function (proto, _) subneg = proto end)
        "#,
            )
            .exec()
            .unwrap();
        lua.proto_subneg("default", 201, &[]);
        assert_eq!(lua.state.globals().get::<u32>("subneg").unwrap(), 201);
    }

    #[test]
    fn confirm_completion() {
        let (mut lua, _reader) = get_lua();
        lua.state
            .load(
                r#"
                blight.on_complete(function (input)
                    if input == "bat" then
                        return {"batman"}
                    elseif input == "batm" then
                        return {"batman", "batmobile"}
                    else
                        return nil
                    end
                end)
                "#,
            )
            .exec()
            .unwrap();

        assert_eq!(
            lua.tab_complete(&"bat".to_string()),
            Completions::from(vec!["batman".to_string()])
        );
        assert_eq!(
            lua.tab_complete(&"batm".to_string()),
            Completions::from(vec!["batman".to_string(), "batmobile".to_string()])
        );
        assert_eq!(lua.tab_complete(&"rob".to_string()), Completions::default());
    }

    #[test]
    fn confirm_completion_lock() {
        let (mut lua, _reader) = get_lua();
        lua.state
            .load(
                r#"
                blight.on_complete(function (input)
                    if input == "bat" then
                        return {"batman"}, true
                    elseif input == "batm" then
                        return {"batman", "batmobile"}, false
                    elseif input == "fail" then
                        return true
                    else
                        return {}, true
                    end
                end)
                "#,
            )
            .exec()
            .unwrap();

        let mut result = Completions::from(vec!["batman".to_string()]);
        result.lock(true);
        assert_eq!(lua.tab_complete(&"bat".to_string()), result);
        let result = Completions::from(vec!["batman".to_string(), "batmobile".to_string()]);
        assert_eq!(lua.tab_complete(&"batm".to_string()), result);
        let mut result = Completions::default();
        result.lock(true);
        assert_eq!(lua.tab_complete(&"rob".to_string()), result);
        let result = Completions::default();
        assert_eq!(lua.tab_complete(&"fail".to_string()), result);
    }

    #[test]
    fn on_prompt_update() {
        let (lua, _reader) = get_lua();
        lua.state
            .load(
                r#"
        buf = ""
        prompt.add_prompt_listener(function (data) buf = data end)
        "#,
            )
            .exec()
            .unwrap();

        assert_eq!(lua.state.globals().get::<String>("buf").unwrap(), "");
        lua.on_prompt_update(&"test".to_string());
        assert_eq!(lua.state.globals().get::<String>("buf").unwrap(), "test");
    }

    #[test]
    fn set_prompt_mask_content() {
        let (mut lua, _reader) = get_lua();
        let mask = PromptMask::from(BTreeMap::from([
            (10, "hi".to_string()),
            (20, "bye".to_string()),
        ]));

        lua.set_prompt_mask_content(&mask);
        lua.state.load("mask = prompt_mask.get()").exec().unwrap();
        let result = lua.state.globals().get::<Table>("mask").unwrap();

        assert_eq!(result.get::<String>(11).unwrap(), "hi");
        assert_eq!(result.get::<String>(21).unwrap(), "bye");
    }

    #[test]
    fn test_gmcp_utf8() {
        let (lua, _reader) = get_lua();

        // Load the GMCP resource script, to get a handle on the 'gmcp' Table.
        let gmcp_script = include_str!("../../resources/lua/gmcp.lua");
        let gmcp_module = lua.state.load(gmcp_script).call::<Table>(()).unwrap();

        // Within the GMCP table, get the subnegotiation received handler.
        let handler: mlua::Function = gmcp_module.get("_subneg_recv").unwrap();

        // Put the 'gmcp' table in global scope for our script to use.
        lua.state.globals().set("gmcp", gmcp_module).unwrap();

        // Set up a GCMP receive handler that captures the data received into a global.
        lua.state
            .load(
                r#"
        recv_data = ""
        gmcp.receive('Test', function(data)
            recv_data = data
        end)
        "#,
            )
            .exec()
            .unwrap();

        // Invoke the gmcp module's subnegotiation received handler with a message
        // matching the 'Test' GMCP package, containing a multi-byte character as
        // the payload.
        let gmcp_payload = "👋";
        let gmcp_data = format!("Test {gmcp_payload}").as_bytes().to_vec();
        handler.call::<mlua::Value>((201, gmcp_data)).unwrap();

        // We should find the expected data was received by our 'Test' GMCP package
        // handler (after trimming leading whitespace from splitting off the GMCP package).
        let recv_data: String = lua.state.globals().get("recv_data").unwrap();
        assert_eq!(recv_data.trim_start(), gmcp_payload);
    }
}

#[cfg(test)]
mod multi_world_tests {
    use super::*;
    use crate::session::{Session, SessionBuilder, CONSOLE};
    use std::sync::mpsc::{channel, Receiver};

    include!("play_tests.rs");

    fn session() -> (Session, Receiver<Event>) {
        let (writer, reader) = channel();
        let (timer, _) = channel();
        let session = SessionBuilder::new()
            .main_writer(writer)
            .timer_writer(timer)
            .screen_dimensions((80, 24))
            .build();
        {
            let mut worlds = session.world_manager.lock().unwrap();
            worlds.ensure_world("a", None);
            worlds.ensure_world("b", None);
        }
        reader.try_iter().for_each(drop);
        (session, reader)
    }
    fn eval(script: &LuaScript, world: Option<&str>, code: &str) {
        script
            .with_world(world, || script.state.load(code).exec())
            .unwrap();
    }

    #[test]
    fn nested_foreground_commands_capture_their_destination_and_restore_the_caller() {
        let (session, reader) = session();
        let script = session.lua_script.lock().unwrap();
        session.world_manager.lock().unwrap().active_world = "b".into();
        eval(
            &script,
            Some("a"),
            r#"
            mud.output("local")
            mud.connect("localhost", 4001)
            local ok, err = pcall(blight.with_foreground, function()
                assert(blight.current_world() == 'b')
                mud.send("visible")
                mud.output("visible")
                error("nested failure")
            end)
            assert(not ok and tostring(err):find("nested failure"), tostring(err))
            assert(blight.current_world() == "a")
            mud.send("local")
            mud.input("/connect -f localhost 4002")
        "#,
        );
        session.world_manager.lock().unwrap().active_world = CONSOLE.into();
        let events: Vec<_> = reader
            .try_iter()
            .filter_map(|e| session.unwrap_event(e))
            .collect();
        assert!(matches!(&events[0].0, Event::MudOutput(w, _) if w == "a"));
        assert!(matches!(events[1].0, Event::ConnectBackground(_)));
        assert_eq!(events[2].1.as_deref(), Some("b"));
        assert!(matches!(&events[3].0, Event::MudOutput(w, _) if w == "b"));
        assert_eq!(events[4].1.as_deref(), Some("a"));
        assert_eq!(events[5].1.as_deref(), Some("a"));
    }

    #[test]
    fn progress_updates_follow_the_callback_world_and_announce_threshold_crossings() {
        let (session, reader) = session();
        let script = session.lua_script.lock().unwrap();
        session.world_manager.lock().unwrap().active_world = "b".into();
        eval(
            &script,
            Some("a"),
            r#"
            local hp = ui.progress({label="Health", value=90,
                accessibility={announce_below=25}})
            hp:set(24)
            hp:set(23)
            hp:set(25)
            hp:set(12)
            assert(not pcall(function() hp:set(101) end))
            hp:close()
        "#,
        );
        let mut values = Vec::new();
        for event in reader.try_iter() {
            if let Some((Event::WidgetProgress(label, gauge), origin)) = session.unwrap_event(event)
            {
                assert_eq!(origin.as_deref(), Some("a"));
                assert_eq!(label, "Health");
                values.push(gauge.map(|g| g.value));
            }
        }
        assert_eq!(
            values,
            [Some(90), Some(24), Some(23), Some(25), Some(12), None]
        );
        let lines = script.get_output_lines();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].clean_line().contains("Health low: 24/100"));
        assert!(lines[1].clean_line().contains("Health low: 12/100"));
    }

    #[test]
    fn dialog_events_follow_the_owning_world_and_keep_secrets_out_of_views() {
        let (session, _reader) = session();
        let script = session.lua_script.lock().unwrap();
        eval(
            &script,
            Some("b"),
            r#"
            win = ui.window({title="Profile", children={
                ui.input({id="name",label="Name",value="Zo"}),
                ui.password({id="secret",label="Password",value="swordfish"}),
                ui.checkbox({id="visible",label="Visible"}),
                ui.button({id="save",label="Save"})
            }})
            win:on_change("name", function(value) changed=value end)
            win:on_click("save",function()
                saved=win:values()
                owner=blight.current_world()
                win:close()
            end)
            win:show()
        "#,
        );
        {
            let mut wm = session.world_manager.lock().unwrap();
            assert!(wm.get_active_world().dialog.is_none());
            let view = wm.worlds["b"].dialog.as_ref().unwrap();
            assert!(!format!("{view:?}").contains("swordfish"));
            wm.active_world = "b".into();
        }
        script.dialog_key("ë", None);
        eval(
            &script,
            Some("a"),
            r#"assert(changed=="Zoë"); win:set("secret","new")"#,
        );
        script.dialog_key("tab", None);
        script.dialog_key("tab", None);
        script.dialog_key(" ", None);
        script.dialog_key("select", Some("4"));
        eval(
            &script,
            None,
            r#"assert(owner=="b" and saved.secret=="new" and saved.visible and saved.name=="Zoë")"#,
        );
        assert!(session.world_manager.lock().unwrap().worlds["b"]
            .dialog
            .is_none());
    }

    #[test]
    fn dialog_controls_edit_unicode_and_restore_stacked_windows() {
        let (session, _reader) = session();
        session.world_manager.lock().unwrap().active_world = "a".into();
        let script = session.lua_script.lock().unwrap();
        eval(
            &script,
            Some("a"),
            r#"
            w=ui.window({title="First"})
            w:add(ui.textarea({id="text",label="Text",value="a界"}))
            w:add(ui.choice({id="opt",items={"one","two"}}))
            w:add(ui.spinner({id="n",min=0,max=1}))
            w:add(ui.datum({id="hidden",value=42}))
            w:show()
            second=ui.window({title="Second", children={ui.label("Sure?")}})
            second:on_event(function(e) cancelled=e.type end)
            second:show()
        "#,
        );
        for key in [
            "esc", "left", "enter", "é", "tab", "right", "tab", "right", "right",
        ] {
            script.dialog_key(key, None);
        }
        eval(
            &script,
            Some("a"),
            r#"
            assert(cancelled=="cancel" and w:get("text")=="a\né界")
            assert(w:get("opt")=="two" and w:get("n")==1 and w:get("hidden")==42)
            w:update("opt",{items={"three"},value="three"})
            w:remove("n")
            assert(w:get("opt")=="three" and w:values().n==nil)
        "#,
        );
        script.cleanup_world("a").unwrap();
        assert!(session.world_manager.lock().unwrap().worlds["a"]
            .dialog
            .is_none());
    }

    #[test]
    fn dialog_frame_visibility_and_multiline_paste() {
        let (session, _reader) = session();
        let script = session.lua_script.lock().unwrap();
        eval(
            &script,
            None,
            r#"
            d=ui.window({children={
                ui.frame({id="group",label="Options",children={
                    ui.row({ui.button({id="a"}),ui.button({id="b"})})
                }}),
                ui.textarea({id="bio"})
            }})
            d:show()
            d:update("group",{visible=false})
        "#,
        );
        script.dialog_key("paste", Some("a界\nb"));
        script.dialog_key("up", None);
        script.dialog_key("x", None);
        eval(
            &script,
            None,
            r#"
            assert(d:get("bio")=="ax界\nb")
            d:remove("group")
            assert(not pcall(function() d:focus("a") end))
            d:close()
        "#,
        );
    }

    #[test]
    fn list_focus_and_activation_run_in_the_displayed_world() {
        let (session, _reader) = session();
        let mut script = session.lua_script.lock().unwrap();
        session.world_manager.lock().unwrap().active_world = "b".into();
        eval(
            &script,
            None,
            r#"
            blight.bind("f4", function()
                local list = ui.list({items={"north", "south"}})
                list:on_select(function(item) return blight.current_world() .. " " .. item end)
                list:show()
            end)
        "#,
        );
        script.set_event_world(Some("a"));
        assert!(script.check_bindings("f4"));
        let (_, _, picker) = script.input_key("focus", Some("2")).unwrap();
        assert_eq!(picker.unwrap().selected, Some(1));
        assert_eq!(
            script.input_key("select", Some("2")),
            Some(("b south".into(), None, None))
        );
        assert_eq!(script.input_key("enter", None), None);
    }

    #[test]
    fn recall_filters_foreground_and_global_history_without_changing_context() {
        let (session, _reader) = session();
        let mut script = session.lua_script.lock().unwrap();
        session.world_manager.lock().unwrap().active_world = "b".into();
        for (world, command) in [
            ("b", "look"),
            ("a", "global only"),
            ("b", "hello"),
            ("b", "look"),
            ("b", "hi [Äther]"),
        ] {
            let mut line = Line::from(command);
            line.flags.source = Some("user".into());
            line.world = Some(world.into());
            script.on_mud_input(&mut line);
        }
        script.set_event_world(Some("a"));
        script.set_prompt_content("lo".into(), 2);
        assert!(script.check_bindings("ctrl-r"));
        assert!(
            matches!(&script.get_ui_events()[..], [UiEvent::InputPreview(text, _, Some(picker))] if picker.selected == Some(0) && picker.items == ["look", "hello"] && text.starts_with("[World 1/2] lo → look"))
        );
        let preview = |key| script.input_key(key, None).unwrap().0;
        assert!(preview("up").contains("→ hello"));
        assert!(preview("tab").starts_with("[Global 1/3] lo → look"));
        assert!(preview("ctrl-r").contains("→ hello"));
        assert!(preview("up").contains("→ global only"));
        assert!(preview("tab").starts_with("[World 1/2] lo → look"));
        preview("ctrl-u");
        preview("H");
        preview("[");
        assert!(preview("ä").contains("→ hi [Äther]"));
        assert!(preview("é").contains("No match"));
        assert!(preview("enter").contains("No match"));
        preview("backspace");
        assert_eq!(
            script.input_key("enter", None),
            Some(("hi [Äther]".into(), None, None))
        );
        script
            .state
            .load("assert(blight.current_world() == 'a')")
            .exec()
            .unwrap();
    }

    #[test]
    fn live_suggestions_run_for_the_displayed_world_and_restore_the_event_context() {
        let (session, _reader) = session();
        session.world_manager.lock().unwrap().active_world = "b".into();
        {
            let script = session.lua_script.lock().unwrap();
            eval(
                &script,
                None,
                "ui.suggest = function(input) return {input .. blight.current_world()} end",
            );
            script.set_event_world(Some("a"));
        }
        let mut draft = session.command_buffer.lock().unwrap();
        draft.set("/".into());
        draft.tab_complete();
        assert_eq!(draft.get_buffer(), "/b");
        session
            .lua_script
            .lock()
            .unwrap()
            .state
            .load("assert(blight.current_world() == 'a')")
            .exec()
            .unwrap();
    }

    #[test]
    fn keyboard_completion_uses_display_even_during_a_background_event() {
        let (session, _reader) = session();
        let mut script = session.lua_script.lock().unwrap();
        session.world_manager.lock().unwrap().active_world = "b".into();
        eval(
            &script,
            None,
            "blight.on_complete(function() seen=blight.current_world() end)",
        );
        script.set_event_world(Some("a"));
        script.tab_complete("test");
        assert_eq!(script.state.globals().get::<String>("seen").unwrap(), "b");
        script
            .state
            .load("assert(blight.current_world() == 'a')")
            .exec()
            .unwrap();
    }

    #[test]
    fn untouched_background_editor_cannot_read_or_overwrite_displayed_input() {
        let (session, _reader) = session();
        let mut script = session.lua_script.lock().unwrap();
        session.world_manager.lock().unwrap().active_world = "b".into();
        script.set_prompt_content("visible".into(), 4);
        eval(
            &script,
            Some("a"),
            "assert(prompt.get() == ''); prompt.set('local'); assert(prompt.get() == 'local')",
        );
        eval(
            &script,
            Some("b"),
            "assert(prompt.get() == 'visible'); assert(prompt.get_cursor_pos() == 5)",
        );
    }

    #[test]
    fn global_commands_capture_foreground_and_world_display_settings_are_independent() {
        let (session, reader) = session();
        let script = session.lua_script.lock().unwrap();
        session.world_manager.lock().unwrap().active_world = "b".into();
        eval(
            &script,
            None,
            r#"
            blight.show_tags(true)
            blight.filter_tag_reverse(true)
            blight.history_capacity(5000)
            blight.output("visible")
        "#,
        );
        eval(
            &script,
            Some("a"),
            r#"
            assert(not blight.show_tags())
            assert(not blight.filter_tag_reverse())
            assert(blight.history_capacity() == 32768)
            blight.with_foreground(function()
                assert(blight.show_tags() and blight.filter_tag_reverse())
                assert(blight.history_capacity() == 5000)
            end)
        "#,
        );
        session.world_manager.lock().unwrap().active_world = "a".into();
        assert_eq!(script.get_output_lines()[0].world.as_deref(), Some("b"));
        let events: Vec<_> = reader
            .try_iter()
            .filter_map(|e| session.unwrap_event(e))
            .collect();
        assert_eq!(events.len(), 3);
        assert!(events
            .iter()
            .all(|(_, origin)| origin.as_deref() == Some("b")));
    }

    #[test]
    fn explicit_commands_cannot_reach_a_replacement_with_the_same_name() {
        let (session, reader) = session();
        let script = session.lua_script.lock().unwrap();
        eval(
            &script,
            Some("a"),
            "mud.send_to('b', 'old'); mud.input('old', 'b'); mud.disconnect('b')",
        );
        let queued: Vec<_> = reader.try_iter().collect();
        assert_eq!(queued.len(), 3);
        {
            let mut worlds = session.world_manager.lock().unwrap();
            worlds.worlds.remove("b");
            worlds.order.retain(|name| name != "b");
            worlds.ensure_world("b", None);
        }
        assert!(queued
            .into_iter()
            .all(|event| session.unwrap_event(event).is_none()));
    }

    #[test]
    fn global_timer_uses_foreground_at_execution_while_owned_timer_stays_local() {
        let (session, reader) = session();
        let mut script = session.lua_script.lock().unwrap();
        eval(
            &script,
            Some("a"),
            r#"
            local function run() mud.send(blight.current_world()) end
            local_id = timer.add(1, 1, run)
            global_id = timer.add(1, 1, run, {scope = "global"})
        "#,
        );
        session.world_manager.lock().unwrap().active_world = "b".into();
        for key in ["local_id", "global_id"] {
            let id = script.state.globals().get(key).unwrap();
            script.run_timed_function(id);
        }
        let sends: Vec<_> = reader
            .try_iter()
            .filter_map(|e| session.unwrap_event(e))
            .filter_map(|(e, name)| match e {
                Event::ServerInput(_, line) => Some((name.unwrap(), line.line().to_owned())),
                _ => None,
            })
            .collect();
        assert_eq!(sends, [("a".into(), "a".into()), ("b".into(), "b".into())]);
    }

    #[test]
    fn key_binding_can_edit_a_background_world_without_editing_the_display() {
        let (session, reader) = session();
        let mut script = session.lua_script.lock().unwrap();
        session.world_manager.lock().unwrap().active_world = "b".into();
        eval(
            &script,
            None,
            r#"
            blight.bind("f12", function()
                blight.with_world("a", function() blight.ui("delete_from_start") end)
            end)
        "#,
        );
        assert!(script.check_bindings("f12"));
        assert!(script.get_ui_events().is_empty());
        let (event, target) = session.unwrap_event(reader.try_recv().unwrap()).unwrap();
        assert_eq!(target.as_deref(), Some("a"));
        assert_eq!(event, Event::UiCommand(UiEvent::DeleteFromStart));
    }

    #[test]
    fn aliases_and_triggers_run_in_the_originating_world() {
        let (session, _reader) = session();
        let script = session.lua_script.lock().unwrap();
        eval(&script, None, "hits={}; alias.add('^go$', function() hits[#hits+1]='global' end); trigger.add('^hello$', {}, function() hits[#hits+1]='global-trigger' end)");
        eval(&script, Some("a"), "alias.add('^go$', function() hits[#hits+1]=blight.current_world() end); trigger.add('^hello$', {}, function() hits[#hits+1]='a-trigger' end)");
        for world in ["a", "b"] {
            let mut input = Line::from("go");
            input.world = Some(world.into());
            script.on_mud_input(&mut input);
            assert!(input.flags.matched);
            let mut output = Line::from("hello");
            output.world = Some(world.into());
            script.on_mud_output(&mut output);
        }
        let hits: Vec<String> = script.state.globals().get("hits").unwrap();
        assert_eq!(hits.iter().filter(|hit| *hit == "a").count(), 1);
        assert_eq!(hits.iter().filter(|hit| *hit == "global").count(), 1);
        assert_eq!(
            hits.iter().filter(|hit| *hit == "global-trigger").count(),
            2
        );
        assert_eq!(hits.iter().filter(|hit| *hit == "a-trigger").count(), 1);
    }

    #[test]
    fn timers_and_yielding_tasks_keep_their_world() {
        let (session, reader) = session();
        let mut script = session.lua_script.lock().unwrap();
        eval(&script, Some("a"), "tid=timer.add(1, 1, function() mud.send('timer') end); task=tasks.spawn(function() mud.send('first'); tasks.yield(); mud.send('second') end)");
        session.world_manager.lock().unwrap().active_world = "b".into();
        let timer: u32 = script.state.globals().get("tid").unwrap();
        script.run_timed_function(timer);
        for _ in 0..3 {
            script.tick(100);
        }
        let sends: Vec<_> = reader
            .try_iter()
            .filter_map(|event| session.unwrap_event(event))
            .filter_map(|(event, origin)| match event {
                Event::ServerInput(_, line) => Some((origin, line.line().to_string())),
                _ => None,
            })
            .collect();
        assert_eq!(sends.len(), 3);
        assert!(sends
            .iter()
            .all(|(origin, _)| origin.as_deref() == Some("a")));
        script
            .state
            .load("assert(blight.callback_world() == nil)")
            .exec()
            .unwrap();
    }

    #[test]
    fn reload_removes_only_owned_registrations_and_rejects_old_queued_actions() {
        let (session, reader) = session();
        let script = session.lua_script.lock().unwrap();
        for world in ["a", "b"] {
            eval(&script, Some(world), "alias.add('^owned$', function() mud.send('owned') end); timer.add(1, 0, function() end); blight.bind('f12', function() end); mud.send('queued')");
        }
        let queued: Vec<_> = reader.try_iter().collect();
        script.cleanup_world("a").unwrap();
        let accepted: Vec<_> = queued
            .into_iter()
            .filter_map(|event| session.unwrap_event(event))
            .collect();
        assert!(!accepted
            .iter()
            .any(|(_, origin)| origin.as_deref() == Some("a")));
        assert!(accepted
            .iter()
            .any(|(_, origin)| origin.as_deref() == Some("b")));
        for (world, expected) in [("a", false), ("b", true)] {
            let mut line = Line::from("owned");
            line.world = Some(world.into());
            script.on_mud_input(&mut line);
            assert_eq!(line.flags.matched, expected);
        }
        eval(&script, Some("a"), "alias.add('^owned$', function() end)");
        let mut line = Line::from("owned");
        line.world = Some("a".into());
        script.on_mud_input(&mut line);
        assert!(line.flags.matched);
    }

    #[test]
    fn world_store_isolated_and_shared_store_remains_shared_across_reset() {
        let (session, _reader) = session();
        let mut script = session.lua_script.lock().unwrap();
        eval(
            &script,
            Some("a"),
            "store.world_write('key', 'a'); store.session_write('shared', 'yes')",
        );
        eval(&script, Some("b"), "assert(store.world_read('key') == nil); assert(store.session_read('shared') == 'yes'); store.world_write('key', 'b')");
        script.reset((80, 24)).unwrap();
        eval(
            &script,
            Some("a"),
            "assert(store.world_read('key') == 'a'); assert(store.session_read('shared') == 'yes')",
        );
        script.forget_world("a").unwrap();
        eval(&script, Some("a"), "assert(store.world_read('key') == nil)");
        eval(&script, Some("b"), "assert(store.world_read('key') == 'b')");
    }

    #[test]
    fn gmcp_msdp_mssp_and_ttype_state_isolated() {
        let (session, _reader) = session();
        let mut script = session.lua_script.lock().unwrap();
        eval(
            &script,
            Some("a"),
            "seen=0; gmcp.receive('Test', function(data) seen=json.decode(data).value end)",
        );
        script.proto_subneg("b", 201, br#"Test {"value":2}"#);
        assert_eq!(script.state.globals().get::<i32>("seen").unwrap(), 0);
        script.proto_subneg("a", 201, br#"Test {"value":1}"#);
        assert_eq!(script.state.globals().get::<i32>("seen").unwrap(), 1);
        script.proto_subneg("a", 69, &[1, b'H', b'P', 2, b'1', b'0']);
        eval(&script, Some("a"), "assert(msdp.get('HP') == '10')");
        eval(&script, Some("b"), "assert(msdp.get('HP') == nil)");
        script.proto_subneg("a", 70, &[1, b'N', b'A', b'M', b'E', 2, b'A']);
        eval(&script, Some("a"), "assert(mssp.get().NAME ~= nil)");
        eval(&script, Some("b"), "assert(mssp.get().NAME == nil)");
    }

    #[test]
    fn scoped_keys_override_globals_and_restore_on_cleanup() {
        let (session, _reader) = session();
        let mut script = session.lua_script.lock().unwrap();
        eval(
            &script,
            None,
            "hit=''; blight.bind('f12', function() hit='global' end)",
        );
        eval(
            &script,
            Some("a"),
            "blight.bind('f12', function() hit=blight.current_world() end)",
        );
        for (world, expected) in [("a", "a"), ("b", "global")] {
            session.world_manager.lock().unwrap().active_world = world.into();
            assert!(script.check_bindings("f12"));
            assert_eq!(
                script.state.globals().get::<String>("hit").unwrap(),
                expected
            );
        }
        script.cleanup_world("a").unwrap();
        session.world_manager.lock().unwrap().active_world = "a".into();
        script.check_bindings("f12");
        assert_eq!(
            script.state.globals().get::<String>("hit").unwrap(),
            "global"
        );
    }

    #[test]
    fn completion_callbacks_do_not_leak_between_worlds() {
        let (session, _reader) = session();
        let mut script = session.lua_script.lock().unwrap();
        eval(
            &script,
            Some("a"),
            "blight.on_complete(function() return {'only-a'}, true end)",
        );
        session.world_manager.lock().unwrap().active_world = "b".into();
        let result = script.tab_complete("on");
        assert!(!format!("{:?}", result).contains("only-a"));
    }

    #[test]
    fn scoped_line_listeners_pass_through_other_worlds() {
        let (session, reader) = session();
        let script = session.lua_script.lock().unwrap();
        eval(&script, Some("a"), "hits=0; mud.add_input_listener(function(line) hits=hits+1; return line end); mud.add_output_listener(function(line) hits=hits+1; return line end)");
        for world in ["b", "a"] {
            let mut line = Line::from("test");
            line.world = Some(world.into());
            script.on_mud_input(&mut line);
            let mut line = Line::from("test");
            line.world = Some(world.into());
            script.on_mud_output(&mut line);
        }
        assert_eq!(script.state.globals().get::<i32>("hits").unwrap(), 2);
        assert!(!reader
            .try_iter()
            .filter_map(|e| session.unwrap_event(e))
            .any(|(e, _)| matches!(e, Event::LuaError(_))));
    }

    #[test]
    fn status_layout_and_values_are_scoped_independently() {
        let (session, _reader) = session();
        let script = session.lua_script.lock().unwrap();
        eval(
            &script,
            Some("a"),
            r##"
            assert(blight.status_line == nil and blight.status_height == nil)
            local s = ui.status
            s.layout({rows={{{field="world"},{field="hp"}}}})
            s.set("hp","full",{scope="global"})
            s.set("hp",{text="low",severity="warning",fg="#ff8800"})
            assert(s.describe():find("low"))
            assert(not pcall(s.layout, {rows={{{field="hp", fg="invalid"}}}}))
            s.hide({scope="world"})
            assert(s.get_layout().hidden)
        "##,
        );
        eval(
            &script,
            Some("b"),
            r##"
            assert(not ui.status.get_layout().hidden)
            assert(ui.status.describe():find("full"))
        "##,
        );
        eval(
            &script,
            Some("a"),
            r##"
            ui.status.reset({scope="world"})
            ui.status.clear("hp")
            assert(ui.status.describe():find("full"))
        "##,
        );
    }

    #[test]
    fn pane_naws_uses_each_worlds_output_and_skips_hidden_worlds() {
        let (session, reader) = session();
        let mut script = session.lua_script.lock().unwrap();
        script.proto_enabled("a", 31);
        script.proto_enabled("b", 31);
        reader.try_iter().for_each(drop);
        {
            let mut wm = session.world_manager.lock().unwrap();
            let area = ratatui::layout::Rect::new(0, 0, 80, 22);
            wm.panes
                .split(crate::session::CONSOLE, "a", true, area)
                .unwrap();
            wm.panes.views = wm.panes.geometry(area, "a").0;
        }
        script.refresh_naws();
        script.refresh_naws();
        let packets: Vec<_> = reader
            .try_iter()
            .filter_map(|e| session.unwrap_event(e))
            .filter_map(|(event, origin)| match event {
                Event::ProtoSubnegSend(_, 31, data) => Some((origin.unwrap(), data.to_vec())),
                _ => None,
            })
            .collect();
        assert_eq!(packets, vec![("a".into(), vec![0, 40, 0, 21])]);
        eval(&script,Some("a"),"assert(ui.panes.list()[2].world=='a' and ui.panes.dimensions()==40 and blight.terminal_dimensions()==80)");
    }

    #[test]
    fn resize_updates_naws_for_every_negotiated_world() {
        let (session, reader) = session();
        let mut script = session.lua_script.lock().unwrap();
        eval(
            &script,
            Some("a"),
            "ui.status.layout({rows={{{field=\"world\"}},{{field=\"clock\"}}}},{scope=\"world\"})",
        );
        script.proto_enabled("a", 31);
        script.proto_enabled("b", 31);
        reader.try_iter().for_each(drop);
        script.set_dimensions((120, 44));
        let packets: Vec<_> = reader
            .try_iter()
            .filter_map(|e| session.unwrap_event(e))
            .filter_map(|(e, origin)| match e {
                Event::ProtoSubnegSend(_, 31, data) => Some((origin.unwrap(), data.to_vec())),
                _ => None,
            })
            .collect();
        assert_eq!(packets.len(), 2);
        assert!(packets.contains(&("a".into(), vec![0, 120, 0, 40])));
        assert!(packets.contains(&("b".into(), vec![0, 120, 0, 41])));
        eval(&script, Some("a"), r#"ui.status.hide({scope="world"})"#);
        let changed: Vec<_> = reader
            .try_iter()
            .filter_map(|e| session.unwrap_event(e))
            .filter_map(|(e, origin)| match e {
                Event::ProtoSubnegSend(_, 31, data) => Some((origin.unwrap(), data.to_vec())),
                _ => None,
            })
            .collect();
        assert_eq!(changed, vec![("a".into(), vec![0, 120, 0, 42])]);
    }

    #[test]
    fn reset_does_not_reuse_timer_ids() {
        let (session, _reader) = session();
        let mut script = session.lua_script.lock().unwrap();
        eval(&script, None, "before=timer.add(1,0,function() end)");
        let before: u32 = script.state.globals().get("before").unwrap();
        script.reset((80, 24)).unwrap();
        eval(&script, None, "after=timer.add(1,0,function() end)");
        let after: u32 = script.state.globals().get("after").unwrap();
        assert!(after > before);
    }

    #[test]
    fn queued_global_ui_commands_keep_the_displayed_destination() {
        let (session, reader) = session();
        session.world_manager.lock().unwrap().active_world = "a".into();
        {
            let script = session.lua_script.lock().unwrap();
            eval(&script, None, "blight.ui('step_left')");
        }
        session.world_manager.lock().unwrap().active_world = "b".into();
        let commands: Vec<_> = reader
            .try_iter()
            .filter_map(|event| session.unwrap_event(event))
            .filter_map(|(event, world)| matches!(event, Event::UiCommand(_)).then_some(world))
            .collect();
        assert_eq!(commands, vec![Some("a".into())]);
    }

    #[test]
    fn active_and_current_world_and_console_are_distinct() {
        let (session, _reader) = session();
        let script = session.lua_script.lock().unwrap();
        session.world_manager.lock().unwrap().active_world = "b".into();
        eval(
            &script,
            Some("a"),
            "assert(blight.active_world() == 'b'); assert(blight.current_world() == 'a')",
        );
        eval(&script, Some(CONSOLE), "assert(blight.active_world() == 'b'); assert(blight.current_world() == nil); assert(blight.callback_world() == nil)");
        session.world_manager.lock().unwrap().active_world = CONSOLE.into();
        eval(&script, None, "assert(blight.active_world() == nil); assert(blight.current_world() == nil); assert(#blight.worlds() == 2)");
    }
}
