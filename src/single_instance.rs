use windows::core::{w, Owned, PCWSTR, Result};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};

// Stable across program folders, releases and port choices, scoped to this Windows session.
const NAME: PCWSTR = w!(r"Local\Ciallo.Desktop.OpenTodo.7B06BF01");

pub(crate) struct Instance(Owned<HANDLE>);

impl Instance {
    pub(crate) fn claim(open_todo: bool) -> Result<Option<Self>> {
        let first = Self::claim_named(NAME, open_todo)?;
        // Older builds have an island window but do not participate in the named event.
        if first.is_some() && crate::window::island_window_exists() {
            return Ok(None);
        }
        Ok(first)
    }

    fn claim_named(name: PCWSTR, open_todo: bool) -> Result<Option<Self>> {
        // Creation is atomic. A non-inheritable handle keeps the name alive until the
        // host exits, including when it crashes. The event also queues --open-todo
        // while the first instance is still loading and has no HWND to receive it.
        let raw = unsafe { CreateEventW(None, false, open_todo, name)? };
        let existing = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let handle = unsafe { Owned::new(raw) };
        if existing {
            if open_todo {
                unsafe { SetEvent(*handle)? };
            }
            return Ok(None);
        }
        Ok(Some(Self(handle)))
    }

    pub(crate) fn take_open_todo(&self) -> bool {
        unsafe { WaitForSingleObject(*self.0, 0) == WAIT_OBJECT_0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::HSTRING;

    #[test]
    fn one_owner_for_simultaneous_launches_and_relaunch_after_exit() {
        let name = format!(r"Local\Ciallo.test.race.{}", std::process::id());
        let barrier = std::sync::Barrier::new(8);
        let winners = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..8).map(|_| scope.spawn(|| {
                let name = HSTRING::from(name.as_str());
                barrier.wait();
                let lease = Instance::claim_named(PCWSTR(name.as_ptr()), false);
                barrier.wait();
                lease.unwrap().is_some()
            })).collect();
            workers.into_iter().map(|t| usize::from(t.join().unwrap())).sum::<usize>()
        });
        assert_eq!(winners, 1);
        let name = HSTRING::from(name);
        assert!(Instance::claim_named(PCWSTR(name.as_ptr()), false).unwrap().is_some());
    }

    #[test]
    fn todo_requests_survive_startup_and_are_consumed_once() {
        let name = HSTRING::from(format!(r"Local\Ciallo.test.todo.{}", std::process::id()));
        let claim = |todo| Instance::claim_named(PCWSTR(name.as_ptr()), todo).unwrap();
        let owner = claim(false).unwrap();
        assert!(claim(false).is_none());
        assert!(!owner.take_open_todo());
        assert!(claim(true).is_none());
        assert!(owner.take_open_todo());
        assert!(!owner.take_open_todo());
        drop(owner);
        assert!(claim(true).unwrap().take_open_todo());
    }
}
