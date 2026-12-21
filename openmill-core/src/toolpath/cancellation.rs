//! Cooperative cancellation within a synchronous CAM worker. Scope the
//! flag to this thread so separate jobs and ordinary library calls cannot
//! cancel each other. Child threads need their own scope.
use std::cell::RefCell;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

thread_local! {
    static FLAG: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

pub fn with_cancel_flag<T>(flag: Arc<AtomicBool>, work: impl FnOnce() -> T) -> T {
    struct Restore(Option<Arc<AtomicBool>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            FLAG.set(self.0.take());
        }
    }
    let _guard = Restore(FLAG.replace(Some(flag)));
    work()
}

pub(crate) fn checkpoint() -> anyhow::Result<()> {
    let cancelled = FLAG.with_borrow(|slot| {
        slot.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed))
    });
    anyhow::ensure!(!cancelled, "CAM calculation cancelled");
    Ok(())
}
