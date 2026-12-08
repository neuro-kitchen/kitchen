//! Opening windows. `gpui_kit::open_window` opens a window on a later turn of the event loop and
//! returns a task; these helpers cover the ways an app or a test waits for it.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::{AnyWindowHandle, App, AsyncApp, Entity, Render, Task, TaskExt as _, Window, WindowOptions};

/// Opens a window whose builder also makes other parts (`P`: a registry, the views a test reads),
/// then runs `finish` with the window, its view and the parts once it is open.
pub fn open<V: Render + 'static, P: 'static, R: 'static>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> (Entity<V>, P) + 'static,
    finish: impl FnOnce(AnyWindowHandle, Entity<V>, P, &mut App) -> R + 'static,
) -> Task<gpui_kit::Result<R>> {
    let parts = Rc::new(RefCell::new(None));
    let opening = gpui_kit::open_window(options, cx, {
        let parts = parts.clone();
        move |window, cx| {
            let (view, p) = build(window, cx);
            *parts.borrow_mut() = Some(p);
            view
        }
    });
    cx.spawn(async move |cx: &mut AsyncApp| {
        let (window, view) = opening.await?;
        let p = parts.borrow_mut().take().expect("the window ran its builder");
        Ok(cx.update(|cx| finish(window, view, p, cx)))
    })
}

/// Opens a window and, once it is open, runs `then` with its handle and view (an app's start:
/// open the files named on the command line, restore the last session). An error is logged.
pub fn open_then<V: Render + 'static>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
    then: impl FnOnce(AnyWindowHandle, Entity<V>, &mut App) + 'static,
) {
    open(options, cx, move |window, cx| (build(window, cx), ()), move |window, view, (), cx| then(window, view, cx))
        .detach_and_log_err(cx);
}

/// The output of a task that has already finished: in a test, an opening window's task after
/// `cx.run_until_parked()`.
///
/// # Panics
///
/// When the task has not finished.
pub fn ready<T: 'static>(task: Task<T>) -> T {
    use std::future::Future as _;
    let mut task = std::pin::pin!(task);
    match task.as_mut().poll(&mut std::task::Context::from_waker(std::task::Waker::noop())) {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("the task has not finished: run the executor first"),
    }
}
