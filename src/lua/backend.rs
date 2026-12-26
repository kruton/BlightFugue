use crate::event::Event;
use mlua::{FromLua, UserData};
use std::sync::{
    mpsc::{SendError, Sender},
    Arc, Mutex,
};

/// Captures a callback's destination when an event is queued, rather than when
/// the UI eventually receives it. All Lua modules share this sender's context.
#[derive(Clone)]
pub struct ContextSender {
    pub raw: Sender<Event>,
    pub world_manager: Option<Arc<Mutex<crate::session::WorldManager>>>,
    pub context: Arc<Mutex<Option<String>>>,
}
impl std::fmt::Debug for ContextSender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContextSender").finish_non_exhaustive()
    }
}
impl From<Sender<Event>> for ContextSender {
    fn from(raw: Sender<Event>) -> Self {
        Self {
            raw,
            world_manager: None,
            context: Arc::new(Mutex::new(None)),
        }
    }
}
impl ContextSender {
    pub fn origin(&self) -> Option<String> {
        self.context.lock().unwrap().clone()
    }

    pub fn foreground(&self) -> Option<String> {
        self.world_manager
            .as_ref()
            .map(|wm| wm.lock().unwrap().active_world.clone())
    }

    pub fn current(&self) -> Option<String> {
        self.origin().or_else(|| self.foreground())
    }

    pub fn with_context<T>(&self, world: Option<String>, callback: impl FnOnce() -> T) -> T {
        let previous = std::mem::replace(&mut *self.context.lock().unwrap(), world);
        let result = callback();
        *self.context.lock().unwrap() = previous;
        result
    }

    pub fn connect(
        &self,
        connection: crate::model::Connection,
        background: Option<bool>,
    ) -> mlua::Result<()> {
        let background = background.unwrap_or_else(|| {
            self.origin()
                .is_some_and(|name| self.foreground().is_some_and(|active| name != active))
        });
        self.send(if background {
            Event::ConnectBackground(connection)
        } else {
            Event::Connect(connection)
        })
        .map_err(mlua::Error::external)
    }

    pub fn send(&self, event: Event) -> Result<(), SendError<Event>> {
        let mut world = self.origin();
        if world.is_none()
            && matches!(
                &event,
                Event::ServerInput(None, _)
                    | Event::ServerSend(None, _)
                    | Event::Disconnect(None)
                    | Event::CloseWorld(None)
                    | Event::Reconnect(None)
                    | Event::ProtoSubnegSend(None, _, _)
                    | Event::SetPromptInput(_)
                    | Event::SetPromptCursorPos(_)
                    | Event::SetPromptMask(_)
                    | Event::ClearPromptMask
                    | Event::UiCommand(_)
                    | Event::MudOutput(_, _)
                    | Event::StatusAreaHeight(_)
                    | Event::StatusLine(_, _)
                    | Event::TopLine(_)
                    | Event::SetTopRow(_, _)
                    | Event::ResetTopRow(_)
                    | Event::AddTopRow(_)
                    | Event::RemoveTopRow(_)
                    | Event::AddTag(_)
                    | Event::RemoveTag(_)
                    | Event::ClearTags
                    | Event::ShowTags(_)
                    | Event::SetTagMask(_)
                    | Event::SetHistoryCapacity(_)
                    | Event::TabCommand(_)
                    | Event::StartLogging(_, _)
                    | Event::StopLogging
                    | Event::FindForward(_)
                    | Event::FindBackward(_)
            )
        {
            world = self.foreground();
        }
        // Validate the caller first, then dispatch in the explicit destination's context.
        let target = match &event {
            Event::ServerInput(Some(name), _)
            | Event::ServerSend(Some(name), _)
            | Event::Disconnect(Some(name))
            | Event::CloseWorld(Some(name))
            | Event::Reconnect(Some(name))
            | Event::ReloadWorld(name)
            | Event::SwitchWorld(name) => Some(name),
            _ => None,
        };
        let target = target.and_then(|selector| {
            let worlds = self.world_manager.as_ref()?.lock().unwrap();
            let name = worlds.resolve_world(selector)?;
            let destination = worlds.worlds.get(&name)?;
            Some((name, destination.id, destination.scope_epoch))
        });
        let event = match target {
            Some((name, id, epoch)) if world.as_ref() != Some(&name) => {
                Event::Owned(name, id, epoch, Box::new(event))
            }
            _ => event,
        };
        self.raw.send(match world {
            Some(world) => {
                let ownership = self.world_manager.as_ref().and_then(|wm| {
                    wm.lock()
                        .unwrap()
                        .worlds
                        .get(&world)
                        .map(|w| (w.id, w.scope_epoch))
                });
                if let Some((id, epoch)) = ownership {
                    Event::Owned(world, id, epoch, Box::new(event))
                } else {
                    Event::Scoped(world, Box::new(event))
                }
            }
            None => event,
        })
    }
}
#[derive(Clone, FromLua)]
pub struct Backend {
    pub writer: ContextSender,
}
impl Backend {
    pub fn new(writer: impl Into<ContextSender>) -> Self {
        Self {
            writer: writer.into(),
        }
    }
}
impl UserData for Backend {}
