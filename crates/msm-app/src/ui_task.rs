//! 背景 UI 任務派發與 panic-safe 互斥旗標守衛。

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use slint::ComponentHandle;

use crate::MainWindow;

pub(crate) struct AtomicFlagGuard(pub(crate) &'static AtomicBool);

impl Drop for AtomicFlagGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

type UiTaskCallback = Box<dyn FnOnce(MainWindow, Box<dyn Any>)>;

thread_local! {
    static NEXT_UI_TASK_ID: Cell<u64> = const { Cell::new(1) };
    static ACTIVE_UI_TASKS: Cell<usize> = const { Cell::new(0) };
    static PENDING_UI_CALLBACKS: RefCell<HashMap<u64, UiTaskCallback>> =
        RefCell::new(HashMap::new());
}

struct UiTaskDispatchGuard {
    task_id: u64,
    weak: slint::Weak<MainWindow>,
    dispatched: bool,
}

impl Drop for UiTaskDispatchGuard {
    fn drop(&mut self) {
        if !self.dispatched {
            let task_id = self.task_id;
            let weak = self.weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                PENDING_UI_CALLBACKS.with(|map| {
                    map.borrow_mut().remove(&task_id);
                });
                let remaining = ACTIVE_UI_TASKS.with(|c| {
                    let next = c.get().saturating_sub(1);
                    c.set(next);
                    next
                });
                if remaining == 0
                    && let Some(w) = weak.upgrade()
                {
                    w.set_busy_message("".into());
                    w.set_busy_progress(-1);
                }
            });
        }
    }
}

pub(crate) fn spawn_ui_task<T, W, F>(window: &MainWindow, busy_message: &str, work: W, on_done: F)
where
    T: Send + 'static,
    W: FnOnce() -> T + Send + 'static,
    F: FnOnce(MainWindow, T) + 'static,
{
    window.set_busy_message(busy_message.into());
    ACTIVE_UI_TASKS.with(|c| c.set(c.get().saturating_add(1)));
    let task_id = NEXT_UI_TASK_ID.with(|cell| {
        let id = cell.get();
        cell.set(id.wrapping_add(1).max(1));
        id
    });
    PENDING_UI_CALLBACKS.with(|map| {
        map.borrow_mut().insert(
            task_id,
            Box::new(move |w, boxed| {
                if let Ok(typed) = boxed.downcast::<T>() {
                    on_done(w, *typed);
                }
            }),
        );
    });
    let weak = window.as_weak();
    std::thread::spawn(move || {
        let mut guard = UiTaskDispatchGuard {
            task_id,
            weak: weak.clone(),
            dispatched: false,
        };
        let result = work();
        guard.dispatched = true;
        let _ = slint::invoke_from_event_loop(move || {
            let callback = PENDING_UI_CALLBACKS.with(|map| map.borrow_mut().remove(&task_id));
            let remaining = ACTIVE_UI_TASKS.with(|c| {
                let next = c.get().saturating_sub(1);
                c.set(next);
                next
            });
            let Some(w) = weak.upgrade() else {
                return;
            };
            if remaining == 0 {
                w.set_busy_message("".into());
                w.set_busy_progress(-1);
            }
            if let Some(cb) = callback {
                cb(w, Box::new(result));
            }
        });
    });
}
