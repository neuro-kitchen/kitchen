//! The threads data work is split over, the same code on every target (from dsp-kitchen's
//! `dspk::view::pool`):
//!
//! - **A desktop or a server**: rayon's own pool.
//! - **A page built with threads** (`+atomics`, cross-origin isolated): a pool of web workers the
//!   page starts once ([`start_browser_pool`], from its own thread). It is used from workers only
//!   (the page's thread may never wait) and once every worker runs; until then, the serial path.
//! - **A page without threads**: one thread, the serial path.
//!
//! Work is written once as rayon code ([`install`], [`run`] with a serial fallback, or [`join`]); [`threads`]
//! says how many it may split into here, now (split no finer than that).
//!
//! Between the threads and a page's main thread, which may never wait on a lock: [`channel`], a
//! queue from workers to the UI thread with no lock on either side, and [`lock()`], which spins
//! instead of waiting in a browser.

pub mod channel;
mod lock;
pub use lock::lock;

#[cfg(all(target_family = "wasm", target_feature = "atomics"))]
mod browser {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// At most this many workers: each holds a stack, and the page draws on others.
    const MAX_WORKERS: usize = 8;

    static POOL: OnceLock<rayon::ThreadPool> = OnceLock::new();
    static READY: AtomicUsize = AtomicUsize::new(0);

    pub fn start_browser_pool() {
        if POOL.get().is_some() {
            return;
        }
        let cores = wasm_thread::available_parallelism().map_or(1, |n| n.get());
        // The page's thread and its drawing keep two cores
        let workers = cores.saturating_sub(2).min(MAX_WORKERS);
        if workers < 2 {
            return;
        }
        // `build`, not `build_global`: that one waits for the workers, which start only after the
        // page's thread returns to the browser
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(workers)
            .thread_name(|i| format!("kitchen-pool-{i}"))
            .start_handler(|_| {
                READY.fetch_add(1, Ordering::Release);
            })
            .spawn_handler(|thread| wasm_thread::Builder::new().spawn(move || thread.run()).map(drop))
            .build();
        match pool {
            Ok(pool) => drop(POOL.set(pool)),
            Err(e) => tracing::warn!("could not start the browser's worker pool: {e}"),
        }
    }

    pub fn pool() -> Option<&'static rayon::ThreadPool> {
        let pool = POOL.get()?;
        let usable = wasm_thread::is_web_worker_thread() && READY.load(Ordering::Acquire) >= pool.current_num_threads();
        usable.then_some(pool)
    }
}

/// Starts the page's worker pool (once, from the page's own thread, at start-up). Elsewhere
/// nothing: rayon starts its own threads, or the build has none.
pub fn start_browser_pool() {
    #[cfg(all(target_family = "wasm", target_feature = "atomics"))]
    browser::start_browser_pool();
}

/// How many threads [`run`] has here, now (1: split nothing).
pub fn threads() -> usize {
    #[cfg(not(target_family = "wasm"))]
    return rayon::current_num_threads();
    #[cfg(all(target_family = "wasm", target_feature = "atomics"))]
    return browser::pool().map_or(1, rayon::ThreadPool::current_num_threads);
    #[cfg(all(target_family = "wasm", not(target_feature = "atomics")))]
    return 1;
}

/// Runs `parallel` (the rayon calls inside it use this target's pool), or `serial` where there is
/// one thread.
pub fn run<R: Send>(parallel: impl FnOnce() -> R + Send, serial: impl FnOnce() -> R) -> R {
    #[cfg(not(target_family = "wasm"))]
    {
        let _ = serial;
        parallel()
    }
    #[cfg(all(target_family = "wasm", target_feature = "atomics"))]
    match browser::pool() {
        Some(pool) => pool.install(parallel),
        None => serial(),
    }
    #[cfg(all(target_family = "wasm", not(target_feature = "atomics")))]
    {
        let _ = parallel;
        serial()
    }
}

/// Runs `f`'s rayon code on this target's pool: rayon's own on a desktop or a server, the page's
/// workers in a browser built with threads (once they run, from a worker); elsewhere on this
/// thread (rayon runs on the calling thread where threads cannot start). For rayon code written
/// once, without a serial copy.
pub fn install<R: Send>(f: impl FnOnce() -> R + Send) -> R {
    #[cfg(all(target_family = "wasm", target_feature = "atomics"))]
    if let Some(pool) = browser::pool() {
        return pool.install(f);
    }
    f()
}

/// [`run`] for work that owns or mutates `state` (a `Vec`, a `&mut [T]`): it goes to whichever of
/// `parallel` and `serial` runs.
pub fn run_on<S: Send, R: Send>(state: S, parallel: impl FnOnce(S) -> R + Send, serial: impl FnOnce(S) -> R) -> R {
    let cell = std::sync::Mutex::new(Some(state));
    let take = || cell.lock().unwrap_or_else(|e| e.into_inner()).take().expect("run once");
    run(|| parallel(take()), || serial(take()))
}

/// `a` and `b`, side by side where there are threads, one after the other where not.
pub fn join<A: Send, B: Send>(a: impl FnOnce() -> A + Send, b: impl FnOnce() -> B + Send) -> (A, B) {
    if threads() < 2 {
        return (a(), b());
    }
    // Moved into the pool's closure; the serial fallback cannot run them again
    let cell = std::sync::Mutex::new(Some((a, b)));
    run(
        || {
            let (a, b) = cell.lock().unwrap_or_else(|e| e.into_inner()).take().expect("run once");
            rayon::join(a, b)
        },
        || {
            let (a, b) = cell.lock().unwrap_or_else(|e| e.into_inner()).take().expect("run once");
            (a(), b())
        },
    )
}

/// Maps `items` with `f`, split over the threads there are (in order).
pub fn map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync + Send) -> Vec<R> {
    use rayon::prelude::*;
    if threads() < 2 || items.len() < 2 {
        return items.iter().map(&f).collect();
    }
    run(|| items.par_iter().map(&f).collect(), || items.iter().map(&f).collect())
}

/// Maps owned `items` with `f`, split over the threads there are (in order; nothing is copied).
pub fn map_into<T: Send, R: Send>(items: Vec<T>, f: impl Fn(T) -> R + Sync + Send) -> Vec<R> {
    use rayon::prelude::*;
    if threads() < 2 || items.len() < 2 {
        return items.into_iter().map(&f).collect();
    }
    run_on(items, |v| v.into_par_iter().map(&f).collect(), |v| v.into_iter().map(&f).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_is_split_and_comes_back_in_order() {
        assert!(threads() >= 1);
        let (a, b) = join(|| 2 + 2, || "four");
        assert_eq!((a, b), (4, "four"));
        let items: Vec<u64> = (0..1000).collect();
        assert_eq!(map(&items, |x| x * 2), items.iter().map(|x| x * 2).collect::<Vec<_>>());
        assert_eq!(map_into(items.clone(), |x| x + 1), items.iter().map(|x| x + 1).collect::<Vec<_>>());
        assert_eq!(run(|| 1, || 2), 1, "a desktop runs the parallel path");
        let sum: u64 = install(|| {
            use rayon::prelude::*;
            items.par_iter().sum()
        });
        assert_eq!(sum, items.iter().sum());
        let mut v = vec![1, 2, 3];
        run_on(
            &mut v[..],
            |s| {
                use rayon::prelude::*;
                s.par_iter_mut().for_each(|x| *x *= 10)
            },
            |s| s.iter_mut().for_each(|x| *x *= 10),
        );
        assert_eq!(v, [10, 20, 30]);
    }
}
