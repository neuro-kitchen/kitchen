//! A lock a browser page's main thread can take, from dsp-kitchen's `platform::lock`.

use std::sync::{Mutex, MutexGuard, TryLockError};

/// Locks `mutex`. On a browser page's main thread a lock may not wait (`Atomics.wait` throws and
/// the page stops), so in a browser it is tried until it is free: shared locks are held for a few
/// instructions. A poisoned lock is taken as it is.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    if cfg!(target_family = "wasm") {
        loop {
            match mutex.try_lock() {
                Ok(guard) => return guard,
                Err(TryLockError::Poisoned(e)) => return e.into_inner(),
                Err(TryLockError::WouldBlock) => std::hint::spin_loop(),
            }
        }
    }
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_lock_is_taken_and_a_poisoned_one_too() {
        let m = std::sync::Arc::new(std::sync::Mutex::new(1));
        *super::lock(&m) += 1;
        let m2 = m.clone();
        let _ = std::thread::spawn(move || {
            let _g = m2.lock().unwrap();
            panic!("poison");
        })
        .join();
        assert_eq!(*super::lock(&m), 2);
    }
}
