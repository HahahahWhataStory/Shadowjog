//! Cooperative event scheduler. A blocking child runs before its sleeping parent.
//! Actor handles use even slot numbers, as required by the Lua service API.
use crate::Game;
use crate::Result;
use crate::scripts::dispatch::{AFTER_CHILD, AFTER_SERVICE};
use crate::state::Field;
pub(crate) const TASKS: usize = 48;
const END: u16 = u16::MAX;
impl Game<'_> {
    pub(crate) fn clear_tasks(&mut self) {
        if let Some(scripts) = &mut self.scripts {
            (0..TASKS).for_each(|i| scripts.stop(2 * i as u16))
        }
        self.set(Field::Head(0), END);
        self.set(Field::Current(0), END);
        self.set(Field::FreeTask(0), 0);
        self.set(Field::Prev(0), END);
        for task in (0..96).step_by(2) {
            self.set(
                Field::Next(task),
                if task == 94 { END } else { task as u16 + 2 },
            )
        }
        let time = self.script_memory.clear();
        self.devices.elapse(time);
    }
    pub(crate) fn spawn_script(&mut self, id: u16, parent: Option<u16>) -> Result<u16> {
        let bytes = self.argument_bytes(id)?;
        let task = self.get(Field::FreeTask(0));
        if task >= 96 {
            return Err("no free script tasks".into());
        }
        let arguments: Vec<_> = (0..bytes as u32)
            .step_by(2)
            .map(|i| self.get(Field::Argument(i)))
            .collect();
        let size = self.script_size(id, bytes);
        let time = self
            .script_memory
            .start(task as usize, size, arguments.len() as u64)
            .ok_or_else(|| format!("too many scripts at once, {id:03X} needs {size} bytes"))?;
        self.devices.elapse(time);
        self.scripts
            .as_mut()
            .ok_or("scripts not loaded")?
            .start(task, id, arguments)?;
        let next_free = self.get(Field::Next(task as u32));
        self.set(Field::FreeTask(0), next_free);

        self.set(Field::Status(task as u32), 0);
        self.set(Field::Resume(task as u32), 0);
        let (prev, next) = if let Some(caller) = parent {
            self.set(Field::Status(caller as u32), END);
            self.set(Field::Resume(caller as u32), AFTER_CHILD);
            (self.get(Field::Prev(caller as u32)), caller)
        } else {
            (END, self.get(Field::Head(0)))
        };
        self.set(Field::Prev(task as u32), prev);
        self.set(Field::Next(task as u32), next);
        if prev < 0x8000 {
            self.set(Field::Next(prev as u32), task)
        } else {
            self.set(Field::Head(0), task)
        }
        if next < 0x8000 {
            self.set(Field::Prev(next as u32), task)
        }
        Ok(task)
    }
    fn release_task(&mut self, t: u32) {
        if let Some(scripts) = &mut self.scripts {
            scripts.stop(t as u16)
        }
        let time = self.script_memory.finish(t as usize);
        self.devices.elapse(time);
        let prev = self.get(Field::Prev(t));
        let next = self.get(Field::Next(t));
        if next < 0x8000 {
            self.set(Field::Prev(next as u32), prev)
        }
        if prev < 0x8000 {
            self.set(Field::Next(prev as u32), next)
        } else {
            self.set(Field::Head(0), next)
        }
        let free = self.get(Field::FreeTask(0));
        self.set(Field::Next(t), free);
        self.set(Field::FreeTask(0), t as u16)
    }
    pub(crate) fn sleep_task(&mut self, task: u16, mask: u16, timer: u16) {
        let t = task as u32;
        self.set(Field::Status(t), mask);
        self.set(Field::Timer(t), timer);
        self.set(Field::Events(t), 0);
        self.set(Field::Resume(t), AFTER_SERVICE)
    }
    fn ready(&mut self, t: u32) -> bool {
        let status = self.get(Field::Status(t));
        if status == 0 {
            return true;
        }
        if status & 0x9000 != 0 {
            return false;
        }
        let mut fired = status & 0x6ffe & self.get(Field::Events(t));
        if status & 1 != 0 {
            let time = self.get(Field::Timer(t)).wrapping_sub(1);
            self.set(Field::Timer(t), time);
            if time == 0 {
                fired |= 1
            }
        }
        self.set(Field::Argument(0), fired);
        if fired != 0 {
            self.set(Field::Status(t), 0)
        }
        fired != 0
    }
    fn dispatch_task(&mut self, mut task: u16) -> Result {
        if !self.ready(task as u32) {
            let next = self.get(Field::Next(task as u32));
            self.set(Field::Current(0), next);
            return Ok(());
        }
        loop {
            let continuation = self.get(Field::Resume(task as u32));
            self.lua_script(task, continuation)?;
            let t = task as u32;
            let status = self.get(Field::Status(t));
            if status >= 0x8000 {
                task = self.get(Field::Prev(t));
                self.set(Field::Current(0), task);
                continue;
            }
            let next = self.get(Field::Next(t));
            self.set(Field::Current(0), next);
            if status != 0 {
                break;
            }
            self.release_task(t);
            if next >= 0x8000 || self.get(Field::Status(next as u32)) < 0x8000 {
                break;
            }
            self.set(Field::Status(next as u32), 0);
            task = next;
        }
        Ok(())
    }
    pub(crate) fn run_head(&mut self) -> Result {
        let current = self.get(Field::Current(0));
        let head = self.get(Field::Head(0));
        self.set(Field::Current(0), head);
        if head < 0x8000 {
            self.dispatch_task(head)?
        }
        self.set(Field::Current(0), current);
        Ok(())
    }
    pub(crate) fn tasks(&mut self) -> Result {
        loop {
            let task = self.get(Field::Current(0));
            if task >= 0x8000 {
                break;
            }
            self.dispatch_task(task)?;
        }
        let head = self.get(Field::Head(0));
        self.set(Field::Current(0), head);
        Ok(())
    }
}
