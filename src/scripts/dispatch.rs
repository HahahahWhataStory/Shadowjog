//! Lua service dispatch. Services may complete immediately or suspend a task.
use crate::Game;
use crate::Result;
use crate::state::Field;
macro_rules! services {
    ($($name:ident,)+) => {
        #[derive(Clone,Copy,Debug,PartialEq,Eq)]
        pub(crate) enum Service {
            $($name,)+
            // Internal menu actions with no script ID.
            Shortcut, KeywordPrompt,
        }
        impl Service {
            pub(crate) const ALL: [Self;219]=[$(Self::$name,)+];
        }
    };
}
include!("service_names.rs");

pub(crate) const AFTER_CHILD: u16 = 1;
pub(crate) const AFTER_SERVICE: u16 = 2;

/// Clock ticks the original takes to look a service up in its table.
const LOOKUP: u64 = 16;

/// What the task does after a service.
#[derive(PartialEq, Eq)]
pub(crate) enum ServiceFlow {
    Resume,
    Sleep,
}

impl Game<'_> {
    pub(crate) fn service(&mut self, task: u16, id: u8) -> Result<ServiceFlow> {
        let entry = *Service::ALL
            .get(id as usize)
            .ok_or_else(|| format!("bad service {id:02X}"))?;
        if entry == Service::Wait {
            let events = self.get(Field::Argument(0));
            let timeout = self.get(Field::Argument(2));
            self.sleep_task(task, events, timeout);
            return Ok(ServiceFlow::Sleep);
        }
        self.devices.elapse(LOOKUP);
        if !self.actor_service(entry)? {
            self.call_service(entry)?
        }
        Ok(ServiceFlow::Resume)
    }
}
