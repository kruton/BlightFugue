use mlua::{Function, Table, UserData};

use crate::event::Event;

use super::{
    backend::Backend,
    constants::{BACKEND, PROMPT_CONTENT, PROMPT_CURSOR_INDEX, PROMPT_INPUT_LISTENER_TABLE},
};

#[derive(Debug, Clone)]
pub struct Prompt {}

pub(super) fn background_draft<T>(
    ctx: &mlua::Lua,
    callback: impl FnOnce(&mut crate::ui::CommandBuffer) -> T,
) -> mlua::Result<Option<T>> {
    let Ok(backend) = ctx.named_registry_value::<Backend>(BACKEND) else {
        return Ok(None);
    };
    let Some(wm) = &backend.writer.world_manager else {
        return Ok(None);
    };
    let world = backend.writer.origin();
    let Some(world) = world else {
        return Ok(None);
    };
    let mut worlds = wm.lock().unwrap();
    if worlds.active_world == world {
        return Ok(None);
    }
    Ok(worlds
        .worlds
        .get_mut(&world)
        .and_then(|w| w.draft.as_mut())
        .map(callback))
}

pub(super) fn prompt_content(ctx: &mlua::Lua) -> mlua::Result<String> {
    if let Some(content) = background_draft(ctx, |draft| draft.get_buffer())? {
        return Ok(content);
    }
    ctx.named_registry_value(PROMPT_CONTENT)
}

impl UserData for Prompt {
    fn add_methods<M: mlua::UserDataMethods<Self>>(methods: &mut M) {
        methods.add_function("set", |ctx, line: String| {
            let backend: Backend = ctx.named_registry_value(BACKEND)?;
            backend
                .writer
                .send(Event::SetPromptInput(line.clone()))
                .unwrap();
            if background_draft(ctx, |draft| draft.set(line.clone()))?.is_none() {
                ctx.set_named_registry_value(PROMPT_CONTENT, line)?;
            }
            Ok(())
        });
        methods.add_function("get", |ctx, ()| -> mlua::Result<String> {
            prompt_content(ctx)
        });
        methods.add_function("get_cursor_pos", |ctx, ()| -> mlua::Result<usize> {
            if let Some(pos) = background_draft(ctx, |draft| draft.get_pos())? {
                return Ok(pos + 1);
            }
            let result = ctx.named_registry_value(PROMPT_CURSOR_INDEX);
            if let Ok(pos) = result {
                Ok(pos + 1)
            } else {
                result
            }
        });
        methods.add_function("set_cursor_pos", |ctx, pos: usize| {
            let pos = if pos > 0 { pos - 1 } else { pos };
            let backend: Backend = ctx.named_registry_value(BACKEND)?;
            background_draft(ctx, |draft| draft.set_pos(pos))?;
            backend.writer.send(Event::SetPromptCursorPos(pos)).unwrap();
            Ok(())
        });
        methods.add_function(
            "add_prompt_listener",
            |ctx, func: Function| -> mlua::Result<()> {
                let table: Table = ctx.named_registry_value(PROMPT_INPUT_LISTENER_TABLE)?;
                table.set(table.raw_len() + 1, func)?;
                Ok(())
            },
        );
    }
}

#[cfg(test)]
mod test_prompt {
    use std::sync::mpsc::{channel, Receiver, Sender};

    use mlua::{Lua, Table};

    use crate::{
        event::Event,
        lua::{
            backend::Backend,
            constants::{
                BACKEND, PROMPT_CONTENT, PROMPT_CURSOR_INDEX, PROMPT_INPUT_LISTENER_TABLE,
            },
        },
    };

    use super::Prompt;

    fn setup_lua() -> (Lua, Receiver<Event>) {
        let (writer, reader): (Sender<Event>, Receiver<Event>) = channel();
        let backend = Backend::new(writer);
        let lua = Lua::new();
        lua.set_named_registry_value(BACKEND, backend).unwrap();
        lua.set_named_registry_value(PROMPT_CONTENT, "".to_string())
            .unwrap();
        lua.set_named_registry_value(PROMPT_CURSOR_INDEX, 0usize)
            .unwrap();
        let listener_table = lua.create_table().unwrap();
        lua.set_named_registry_value(PROMPT_INPUT_LISTENER_TABLE, listener_table)
            .unwrap();
        lua.globals().set("prompt", Prompt {}).unwrap();
        (lua, reader)
    }

    #[test]
    fn test_prompt_set() {
        let (lua, reader) = setup_lua();
        lua.load("prompt.set('hello world')").exec().unwrap();
        assert_eq!(
            reader.recv(),
            Ok(Event::SetPromptInput("hello world".to_string()))
        );
    }

    #[test]
    fn test_prompt_get() {
        let (lua, _reader) = setup_lua();
        lua.set_named_registry_value(PROMPT_CONTENT, "test content".to_string())
            .unwrap();
        let value: String = lua.load("return prompt.get()").call(()).unwrap();
        assert_eq!(value, "test content");
    }

    #[test]
    fn test_prompt_get_cursor_pos() {
        let (lua, _reader) = setup_lua();
        lua.set_named_registry_value(PROMPT_CURSOR_INDEX, 5usize)
            .unwrap();
        let pos: usize = lua.load("return prompt.get_cursor_pos()").call(()).unwrap();
        assert_eq!(pos, 6); // +1 for Lua 1-based indexing
    }

    #[test]
    fn test_prompt_get_cursor_pos_zero() {
        let (lua, _reader) = setup_lua();
        lua.set_named_registry_value(PROMPT_CURSOR_INDEX, 0usize)
            .unwrap();
        let pos: usize = lua.load("return prompt.get_cursor_pos()").call(()).unwrap();
        assert_eq!(pos, 1); // +1 for Lua 1-based indexing
    }

    #[test]
    fn test_prompt_set_cursor_pos() {
        let (lua, reader) = setup_lua();
        lua.load("prompt.set_cursor_pos(5)").exec().unwrap();
        assert_eq!(reader.recv(), Ok(Event::SetPromptCursorPos(4))); // -1 for 0-based indexing
    }

    #[test]
    fn test_prompt_set_cursor_pos_zero() {
        let (lua, reader) = setup_lua();
        lua.load("prompt.set_cursor_pos(0)").exec().unwrap();
        assert_eq!(reader.recv(), Ok(Event::SetPromptCursorPos(0)));
    }

    #[test]
    fn test_prompt_add_listener() {
        let (lua, _reader) = setup_lua();
        lua.load("prompt.add_prompt_listener(function() end)")
            .exec()
            .unwrap();
        let table: Table = lua
            .named_registry_value(PROMPT_INPUT_LISTENER_TABLE)
            .unwrap();
        assert_eq!(table.raw_len(), 1);
    }

    #[test]
    fn test_prompt_add_multiple_listeners() {
        let (lua, _reader) = setup_lua();
        lua.load("prompt.add_prompt_listener(function() end)")
            .exec()
            .unwrap();
        lua.load("prompt.add_prompt_listener(function() end)")
            .exec()
            .unwrap();
        lua.load("prompt.add_prompt_listener(function() end)")
            .exec()
            .unwrap();
        let table: Table = lua
            .named_registry_value(PROMPT_INPUT_LISTENER_TABLE)
            .unwrap();
        assert_eq!(table.raw_len(), 3);
    }
}
