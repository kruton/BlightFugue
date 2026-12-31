use libmudtelnet::bytes::Bytes;
use mlua::{Function, ObjectLike, Table, UserData, UserDataMethods};

use crate::{
    event::Event,
    model::{Connection, Line},
};

use super::{
    backend::Backend,
    constants::{
        BACKEND, MUD_INPUT_LISTENER_TABLE, MUD_OUTPUT_LISTENER_TABLE, ON_CONNECTION_CALLBACK_TABLE,
        ON_CONNECTION_FAILED_CALLBACK_TABLE, ON_DISCONNECT_CALLBACK_TABLE,
    },
};

pub struct Mud {}

impl Mud {
    pub fn new() -> Self {
        Self {}
    }
}

impl UserData for Mud {
    fn add_methods<T: UserDataMethods<Self>>(methods: &mut T) {
        methods.add_function(
            "add_output_listener",
            |ctx, func: Function| -> mlua::Result<()> {
                let table: Table = ctx.named_registry_value(MUD_OUTPUT_LISTENER_TABLE)?;
                table.set(table.raw_len() + 1, func)?;
                Ok(())
            },
        );
        methods.add_function(
            "add_input_listener",
            |ctx, func: Function| -> mlua::Result<()> {
                let table: Table = ctx.named_registry_value(MUD_INPUT_LISTENER_TABLE)?;
                table.set(table.raw_len() + 1, func)?;
                Ok(())
            },
        );
        methods.add_function("output", |ctx, msg: String| {
            let backend: Backend = ctx.named_registry_value(BACKEND)?;
            backend
                .writer
                .send(Event::MudOutput(
                    backend.writer.current().unwrap_or_default(),
                    Line::from(msg),
                ))
                .unwrap();
            Ok(())
        });
        methods.add_function(
            "connect",
            |ctx,
             (host, port, tls, verify, name, options): (
                String,
                u16,
                Option<bool>,
                Option<bool>,
                Option<String>,
                Option<mlua::Table>,
            )| {
                let backend: Backend = ctx.named_registry_value(BACKEND)?;
                let use_tls = tls.unwrap_or(false);
                let verify_cert = if use_tls {
                    verify.unwrap_or(true)
                } else {
                    false
                };
                let background = match &options {
                    Some(table) => table.get("background")?,
                    None => None,
                };
                backend.writer.connect(
                    Connection {
                        options: options
                            .map(super::servers::parse_options)
                            .transpose()?
                            .unwrap_or_default(),
                        host,
                        port,
                        tls: use_tls,
                        verify_cert,
                        name,
                    },
                    background,
                )
            },
        );
        methods.add_function(
            "disconnect",
            |ctx, (world, close): (Option<String>, Option<bool>)| {
                let backend: Backend = ctx.named_registry_value(BACKEND)?;
                let event = if close.unwrap_or(false) {
                    Event::CloseWorld(world)
                } else {
                    Event::Disconnect(world)
                };
                backend.writer.send(event).unwrap();
                Ok(())
            },
        );
        methods.add_function("reconnect", |ctx, world: Option<String>| {
            let backend: Backend = ctx.named_registry_value(BACKEND)?;
            backend.writer.send(Event::Reconnect(world)).unwrap();
            Ok(())
        });
        methods.add_function(
            "send",
            |ctx, (msg, options): (String, Option<mlua::Table>)| {
                let mut line = Line::from(msg);
                line.flags.bypass_script = true;
                line.flags.source = Some("script".to_string());

                let mut target_world: Option<String> = None;
                if let Some(table) = options {
                    line.flags.gag = table.get("gag")?;
                    line.flags.skip_log = table.get("skip_log")?;
                    target_world = table.get("world")?;
                }

                let backend: Backend = ctx.named_registry_value(BACKEND)?;
                backend
                    .writer
                    .send(Event::ServerInput(target_world, line))
                    .unwrap();
                Ok(())
            },
        );
        methods.add_function(
            "send_to",
            |ctx, (world, msg, options): (String, String, Option<mlua::Table>)| {
                let mut line = Line::from(msg);
                line.flags.bypass_script = true;
                line.flags.source = Some("script".to_string());

                if let Some(table) = options {
                    line.flags.gag = table.get("gag")?;
                    line.flags.skip_log = table.get("skip_log")?;
                    line.flags.mcp = table.get("mcp")?;
                }

                let backend: Backend = ctx.named_registry_value(BACKEND)?;
                backend
                    .writer
                    .send(Event::ServerInput(Some(world), line))
                    .unwrap();
                Ok(())
            },
        );
        methods.add_function(
            "send_bytes",
            |ctx, (bytes, world): (Vec<u8>, Option<String>)| {
                let backend: Backend = ctx.named_registry_value(BACKEND)?;
                backend
                    .writer
                    .send(Event::ServerSend(world, Bytes::from(bytes)))
                    .unwrap();
                Ok(())
            },
        );
        methods.add_function("input", |ctx, (line, world): (String, Option<String>)| {
            let mut line = Line::from(line);
            line.flags.source = Some("script".to_string());
            let backend: Backend = ctx.named_registry_value(BACKEND)?;
            backend
                .writer
                .send(Event::ServerInput(world, line))
                .unwrap();
            Ok(())
        });
        methods.add_function("switch_world", |ctx, world: String| {
            let backend: Backend = ctx.named_registry_value(BACKEND)?;
            backend.writer.send(Event::SwitchWorld(world)).unwrap();
            Ok(())
        });
        methods.add_function(
            "active_world",
            |ctx, _: ()| -> mlua::Result<Option<String>> {
                let blight: mlua::AnyUserData = ctx.globals().get("blight")?;
                let func: mlua::Function = blight.get("active_world")?;
                func.call(())
            },
        );
        methods.add_function(
            "current_world",
            |ctx, _: ()| -> mlua::Result<Option<String>> {
                let blight: mlua::AnyUserData = ctx.globals().get("blight")?;
                let func: mlua::Function = blight.get("current_world")?;
                func.call(())
            },
        );
        methods.add_function("worlds", |ctx, _: ()| -> mlua::Result<mlua::Table> {
            let blight: mlua::AnyUserData = ctx.globals().get("blight")?;
            let func: mlua::Function = blight.get("worlds")?;
            func.call(())
        });
        methods.add_function("on_connect", |ctx, callback: mlua::Function| {
            let table: mlua::Table = ctx.named_registry_value(ON_CONNECTION_CALLBACK_TABLE)?;
            table.raw_set(table.raw_len() + 1, callback)?;
            Ok(())
        });
        methods.add_function("on_connect_failed", |ctx, callback: mlua::Function| {
            let table: mlua::Table =
                ctx.named_registry_value(ON_CONNECTION_FAILED_CALLBACK_TABLE)?;
            table.raw_set(table.raw_len() + 1, callback)?;
            Ok(())
        });
        methods.add_function("on_disconnect", |ctx, callback: mlua::Function| {
            let table: mlua::Table = ctx.named_registry_value(ON_DISCONNECT_CALLBACK_TABLE)?;
            table.set(table.raw_len() + 1, callback)?;
            Ok(())
        });
        methods.add_function(
            "is_connected",
            |ctx, world: Option<String>| -> mlua::Result<bool> {
                let blight: mlua::AnyUserData = ctx.globals().get("blight")?;
                let func: mlua::Function = blight.get("is_connected")?;
                func.call(world)
            },
        );
        methods.add_function("add_tag", |ctx, tag: String| {
            let backend: Backend = ctx.named_registry_value(BACKEND)?;
            backend.writer.send(Event::AddTag(tag)).unwrap();
            Ok(())
        });
        methods.add_function("remove_tag", |ctx, tag: String| {
            let backend: Backend = ctx.named_registry_value(BACKEND)?;
            backend.writer.send(Event::RemoveTag(tag)).unwrap();
            Ok(())
        });
        methods.add_function("clear_tags", |ctx, ()| {
            let backend: Backend = ctx.named_registry_value(BACKEND)?;
            backend.writer.send(Event::ClearTags).unwrap();
            Ok(())
        });
    }
}

#[cfg(test)]
mod test_mud {
    use std::sync::mpsc::{channel, Receiver, Sender};

    use libmudtelnet::bytes::Bytes;
    use mlua::Lua;

    use crate::{
        event::Event,
        lua::constants::MUD_INPUT_LISTENER_TABLE,
        lua::constants::MUD_OUTPUT_LISTENER_TABLE,
        lua::{backend::Backend, constants::BACKEND},
        model::Connection,
        model::Line,
    };

    use super::Mud;

    #[test]
    fn test_output_register() {
        let mud = Mud::new();
        let lua = Lua::new();
        lua.set_named_registry_value(MUD_OUTPUT_LISTENER_TABLE, lua.create_table().unwrap())
            .unwrap();
        lua.globals().set("mud", mud).unwrap();
        lua.load("mud.add_output_listener(function () end)")
            .exec()
            .unwrap();
        let table: mlua::Table = lua.named_registry_value(MUD_OUTPUT_LISTENER_TABLE).unwrap();
        assert_eq!(table.raw_len(), 1);
    }

    #[test]
    fn test_input_register() {
        let mud = Mud::new();
        let lua = Lua::new();
        lua.set_named_registry_value(MUD_INPUT_LISTENER_TABLE, lua.create_table().unwrap())
            .unwrap();
        lua.globals().set("mud", mud).unwrap();
        lua.load("mud.add_input_listener(function () end)")
            .exec()
            .unwrap();
        let table: mlua::Table = lua.named_registry_value(MUD_INPUT_LISTENER_TABLE).unwrap();
        assert_eq!(table.raw_len(), 1);
    }

    fn assert_event(lua_code: &str, event: Event) {
        let (writer, reader): (Sender<Event>, Receiver<Event>) = channel();
        let backend = Backend::new(writer);
        let mud = Mud::new();
        let lua = Lua::new();
        lua.set_named_registry_value(BACKEND, backend).unwrap();
        lua.globals().set("mud", mud).unwrap();
        lua.load(lua_code).exec().unwrap();

        assert_eq!(reader.recv(), Ok(event));
    }

    #[test]
    fn test_connect() {
        assert_event(
            "mud.connect(\"hostname\", 99)",
            Event::Connect(Connection {
                options: Default::default(),
                host: "hostname".to_string(),
                port: 99,
                tls: false,
                verify_cert: false,
                name: None,
            }),
        );
        assert_event(
            "mud.connect(\"hostname\", 99, false)",
            Event::Connect(Connection {
                options: Default::default(),
                host: "hostname".to_string(),
                port: 99,
                tls: false,
                verify_cert: false,
                name: None,
            }),
        );
        assert_event(
            "mud.connect(\"hostname\", 99, true)",
            Event::Connect(Connection {
                options: Default::default(),
                host: "hostname".to_string(),
                port: 99,
                tls: true,
                verify_cert: true,
                name: None,
            }),
        );
        assert_event(
            "mud.connect(\"hostname\", 99, true, true)",
            Event::Connect(Connection {
                options: Default::default(),
                host: "hostname".to_string(),
                port: 99,
                tls: true,
                verify_cert: true,
                name: None,
            }),
        );
        assert_event(
            "mud.connect(\"hostname\", 99, true, false)",
            Event::Connect(Connection {
                options: Default::default(),
                host: "hostname".to_string(),
                port: 99,
                tls: true,
                verify_cert: false,
                name: None,
            }),
        );
        assert_event(
            "mud.connect(\"hostname\", 99, true, false, \"myserver\")",
            Event::Connect(Connection {
                options: Default::default(),
                host: "hostname".to_string(),
                port: 99,
                tls: true,
                verify_cert: false,
                name: Some("myserver".to_string()),
            }),
        );
    }

    #[test]
    fn test_default_disconnect() {
        assert_event("mud.disconnect()", Event::Disconnect(None));
    }

    #[test]
    fn test_disconnect() {
        let (writer, reader): (Sender<Event>, Receiver<Event>) = channel();
        let backend = Backend::new(writer);
        let mud = Mud::new();
        let lua = Lua::new();
        lua.set_named_registry_value(BACKEND, backend).unwrap();
        lua.globals().set("mud", mud).unwrap();
        lua.load("mud.disconnect()").exec().unwrap();
        assert_eq!(reader.recv().unwrap(), Event::Disconnect(None));
    }

    #[test]
    fn test_send_bytes() {
        assert_event(
            "mud.send_bytes({ 0xff, 0xf1 })",
            Event::ServerSend(None, Bytes::copy_from_slice(&[0xff, 0xf1])),
        );
    }

    #[test]
    fn test_mud_output_command() {
        let lua_code = r#"
        mud.output("test trigger")
        "#;
        assert_event(
            lua_code,
            Event::MudOutput("".to_string(), Line::from("test trigger")),
        );
    }

    #[test]
    fn test_user_input_command() {
        let lua_code = r#"
        mud.input("test line")
        "#;

        assert_event(lua_code, Event::ServerInput(None, Line::from("test line")));
    }
}
