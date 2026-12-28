//! Locks that nobody breaks.

use std::sync::{Mutex, MutexGuard, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// A thread that panicked with the lock leaves a value that is still good:
/// nothing here is changed in more than one step.
pub trait Held<T: ?Sized> {
    fn held(&self) -> MutexGuard<'_, T>;
}

impl<T: ?Sized> Held<T> for Mutex<T> {
    fn held(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The same for a lock with many readers.
pub trait Shared<T: ?Sized> {
    fn seen(&self) -> RwLockReadGuard<'_, T>;
    fn changed(&self) -> RwLockWriteGuard<'_, T>;
}

impl<T: ?Sized> Shared<T> for RwLock<T> {
    fn seen(&self) -> RwLockReadGuard<'_, T> {
        self.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn changed(&self) -> RwLockWriteGuard<'_, T> {
        self.write().unwrap_or_else(PoisonError::into_inner)
    }
}
