use crate::io::SaveData;
use crate::model::{Connection, Servers as MServers};
use mlua::{IntoLua, UserData, UserDataMethods};

#[cfg(test)]
use mockall::automock;

pub struct Server {
    name: String,
    connection: Connection,
}

impl UserData for Server {
    fn add_methods<T: UserDataMethods<Self>>(methods: &mut T) {
        methods.add_meta_method(
            mlua::MetaMethod::Index,
            |ctx, this, key: String| -> mlua::Result<mlua::Value> {
                match key.as_str() {
                    "name" => Ok(this.name.clone().into_lua(ctx)?),
                    "host" => Ok(this.connection.host.clone().into_lua(ctx)?),
                    "port" => Ok(this.connection.port.into_lua(ctx)?),
                    "tls" => Ok(this.connection.tls.into_lua(ctx)?),
                    "verify_cert" => Ok(this.connection.verify_cert.into_lua(ctx)?),
                    "options" => Ok(options_table(ctx, &this.connection.options)?.into_lua(ctx)?),
                    _ => Err(mlua::Error::external(format!("Invalid index: {key}"))),
                }
            },
        );
    }
}

pub struct Servers();

struct ServerLoader {}

#[cfg_attr(test, automock)]
impl ServerLoader {
    fn get() -> mlua::Result<MServers> {
        if let Ok(servers) = MServers::try_load() {
            Ok(servers)
        } else {
            Err(mlua::Error::external(
                "Unable to read servers.ron from disk".to_string(),
            ))
        }
    }
}

pub(crate) fn parse_options(
    table: mlua::Table,
) -> mlua::Result<crate::model::connection::WorldOptions> {
    let mut options = crate::model::connection::WorldOptions::default();
    options.script = table.get("script")?;
    options.reconnect = table.get::<Option<bool>>("reconnect")?.unwrap_or(false);
    options.codec = table.get("codec")?;
    if let Some(codec) = &options.codec {
        if encoding_rs::Encoding::for_label(codec.as_bytes()).is_none() {
            return Err(mlua::Error::external("Unknown codec"));
        }
    }
    options.protocols = table.get("protocols")?;
    options.notifications = table
        .get::<Option<String>>("notifications")?
        .unwrap_or_else(|| "visual".into());
    if !["visual", "first-activity", "speech"].contains(&options.notifications.as_str()) {
        return Err(mlua::Error::external("Unknown notification policy"));
    }
    if let Some(settings) = table.get::<Option<mlua::Table>>("settings")? {
        for pair in settings.pairs::<String, bool>() {
            let (key, value) = pair?;
            if ![
                "echo_input",
                "last_command",
                "save_history",
                "smart_history",
                "command_search",
                "logging_enabled",
                "log_timestamps",
                "keepalive_enabled",
            ]
            .contains(&key.as_str())
            {
                return Err(mlua::Error::external(format!(
                    "Setting cannot be overridden per world: {key}"
                )));
            }
            options.settings.insert(key, value);
        }
    }
    Ok(options)
}

fn options_table(
    ctx: &mlua::Lua,
    options: &crate::model::connection::WorldOptions,
) -> mlua::Result<mlua::Table> {
    let table = ctx.create_table()?;
    table.set("script", options.script.clone())?;
    table.set("reconnect", options.reconnect)?;
    table.set("codec", options.codec.clone())?;
    table.set("protocols", options.protocols.clone())?;
    table.set("notifications", options.notifications.clone())?;
    let settings = ctx.create_table()?;
    for (key, value) in &options.settings {
        settings.set(key.clone(), *value)?;
    }
    table.set("settings", settings)?;
    Ok(table)
}

impl UserData for Servers {
    fn add_methods<T: UserDataMethods<Self>>(methods: &mut T) {
        methods.add_function(
            "add",
            |_,
             (name, host, port, tls, verify, options): (
                String,
                String,
                u16,
                Option<bool>,
                Option<bool>,
                Option<mlua::Table>,
            )|
             -> mlua::Result<()> {
                let mut servers = ServerLoader::get()?;

                #[allow(clippy::map_entry)]
                if servers.contains_key(&name) {
                    Err(mlua::Error::external(format!(
                        "Saved server already exists for {name}"
                    )))
                } else {
                    let connection = Connection {
                        options: options.map(parse_options).transpose()?.unwrap_or_default(),
                        host,
                        port,
                        tls: tls.unwrap_or(false),
                        verify_cert: verify.unwrap_or(tls.unwrap_or(false)),
                        name: None,
                    };
                    servers.insert(name, connection);
                    servers.save();
                    Ok(())
                }
            },
        );
        methods.add_function("set_options", |_, (name, table): (String, mlua::Table)| {
            let mut servers = ServerLoader::get()?;
            let server = servers
                .get_mut(&name)
                .ok_or_else(|| mlua::Error::external(format!("No saved server: {name}")))?;
            server.options = parse_options(table)?;
            servers.save();
            Ok(())
        });
        for (method, reuse) in [("connect", false), ("open_world", true)] {
            methods.add_function(
                method,
                move |ctx, (name, background): (String, Option<bool>)| {
                    let backend: super::backend::Backend =
                        ctx.named_registry_value(super::constants::BACKEND)?;
                    if reuse {
                        let existing = backend.writer.world_manager.as_ref().and_then(|manager| {
                            let worlds = manager.lock().unwrap();
                            let key = worlds.resolve_world(&name)?;
                            worlds.worlds.get(&key)?.definition.clone()
                        });
                        if let Some(connection) = existing {
                            return backend.writer.connect(connection, background);
                        }
                    }
                    let mut connection = ServerLoader::get()?
                        .remove(&name)
                        .ok_or_else(|| mlua::Error::external(format!("No saved server: {name}")))?;
                    connection.name = Some(name);
                    backend.writer.connect(connection, background)
                },
            );
        }
        methods.add_function("remove", |_, name: String| -> mlua::Result<()> {
            let mut servers = ServerLoader::get()?;
            if servers.remove(&name).is_some() {
                servers.save();
                Ok(())
            } else {
                Err(mlua::Error::external(format!(
                    "Saved server does not exist: {name}"
                )))
            }
        });
        methods.add_function("get", |_, name: String| -> mlua::Result<Server> {
            let servers = ServerLoader::get()?;
            if servers.contains_key(&name) {
                if let Some(connection) = servers.get(&name) {
                    Ok(Server {
                        name,
                        connection: connection.clone(),
                    })
                } else {
                    Err(mlua::Error::external(format!(
                        "Failed to read server: {name}"
                    )))
                }
            } else {
                Err(mlua::Error::external(format!(
                    "Saved server does not exist: {name}"
                )))
            }
        });
        methods.add_function("get_all", |_, ()| -> mlua::Result<Vec<Server>> {
            let mut servers: Vec<_> = ServerLoader::get()?
                .into_iter()
                .map(|(name, connection)| Server { name, connection })
                .collect();
            servers.sort_unstable_by(|a, b| a.name.cmp(&b.name));
            Ok(servers)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mlua::Lua;

    fn get_lua() -> Lua {
        let lua = Lua::new();
        lua.globals().set("servers", Servers()).unwrap();
        lua
    }

    #[test]
    fn test_server_index_invalid() {
        let server = Server {
            name: "test_server".to_string(),
            connection: Connection::new("example.com", 4000, false, false),
        };
        let lua = Lua::new();
        lua.globals().set("server", server).unwrap();

        let result: Result<mlua::Value, _> = lua.load("return server.invalid_key").call(());
        assert!(result.is_err());
    }

    #[test]
    fn test_server_index_name() {
        let server = Server {
            name: "test_server".to_string(),
            connection: Connection::new("example.com", 4000, false, false),
        };
        let lua = Lua::new();
        lua.globals().set("server", server).unwrap();

        let name: String = lua.load("return server.name").call(()).unwrap();
        assert_eq!(name, "test_server");
    }

    #[test]
    fn test_server_index_host() {
        let server = Server {
            name: "test_server".to_string(),
            connection: Connection::new("example.com", 4000, false, false),
        };
        let lua = Lua::new();
        lua.globals().set("server", server).unwrap();

        let host: String = lua.load("return server.host").call(()).unwrap();
        assert_eq!(host, "example.com");
    }

    #[test]
    fn test_server_index_port() {
        let server = Server {
            name: "test_server".to_string(),
            connection: Connection::new("example.com", 4000, false, false),
        };
        let lua = Lua::new();
        lua.globals().set("server", server).unwrap();

        let port: u16 = lua.load("return server.port").call(()).unwrap();
        assert_eq!(port, 4000);
    }

    #[test]
    fn test_server_index_tls() {
        let server = Server {
            name: "test_server".to_string(),
            connection: Connection::new("example.com", 4000, true, false),
        };
        let lua = Lua::new();
        lua.globals().set("server", server).unwrap();

        let tls: bool = lua.load("return server.tls").call(()).unwrap();
        assert!(tls);
    }

    #[test]
    fn test_server_index_verify_cert() {
        let server = Server {
            name: "test_server".to_string(),
            connection: Connection::new("example.com", 4000, true, true),
        };
        let lua = Lua::new();
        lua.globals().set("server", server).unwrap();

        let verify: bool = lua.load("return server.verify_cert").call(()).unwrap();
        assert!(verify);
    }

    #[test]
    fn test_servers_get_all() {
        let lua = get_lua();
        // get_all should return a vec (possibly empty if no servers configured)
        let result: Result<Vec<mlua::Value>, _> = lua.load("return servers.get_all()").call(());
        assert!(result.is_ok());
    }
}
