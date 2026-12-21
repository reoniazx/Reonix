//! Opt-in local diagnostics. One JSON object per line, no payload values.
use serde_json::json;
use std::{
    future::Future,
    io::Write,
    pin::Pin,
    sync::{Mutex, TryLockError},
    task::{Context, Poll},
    time::Instant,
};

#[doc(hidden)]
pub use serde_json;
#[doc(hidden)]
pub fn emit(event: serde_json::Value) {
    let _ = writeln!(std::io::stdout().lock(), "{event}");
}

/// Wrap a future before spawning it. Gaps include timer, I/O and scheduler delays.
pub fn task<T>(name: &'static str, future: impl Future<Output = T>) -> impl Future<Output = T> {
    Probe {
        name,
        inner: Box::pin(future),
        start: Instant::now(),
        polls: 0,
        busy: 0,
        longest: 0,
        done: false,
    }
}
struct Probe<F> {
    name: &'static str,
    inner: Pin<Box<F>>,
    start: Instant,
    polls: u64,
    busy: u128,
    longest: u128,
    done: bool,
}
impl<F: Future> Future for Probe<F> {
    type Output = F::Output;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.polls += 1;
        let now = Instant::now();
        let result = self.inner.as_mut().poll(cx);
        let ns = now.elapsed().as_nanos();
        self.busy += ns;
        self.longest = self.longest.max(ns);
        self.done = result.is_ready();
        result
    }
}
impl<F> Drop for Probe<F> {
    fn drop(&mut self) {
        let elapsed = self.start.elapsed().as_nanos();
        emit(
            json!({"kind":"task","name":self.name,"polls":self.polls,"poll_ns":self.busy,
        "max_poll_ns":self.longest,"outside_poll_ns":elapsed.saturating_sub(self.busy),"completed":self.done}),
        );
    }
}

/// Measure an actual failed try_lock separately from uncontended acquisitions.
/// Like Mutex::lock().unwrap(), panics on poison.
pub fn locked<T, R>(name: &str, mutex: &Mutex<T>, op: impl FnOnce(&mut T) -> R) -> R {
    let start = Instant::now();
    let (mut guard, contended) = match mutex.try_lock() {
        Ok(g) => (g, false),
        Err(TryLockError::WouldBlock) => (mutex.lock().unwrap(), true),
        Err(TryLockError::Poisoned(_)) => panic!("poisoned mutex"),
    };
    let acquired = Instant::now();
    let result = op(&mut guard);
    drop(guard);
    let held = acquired.elapsed().as_nanos();
    emit(
        json!({"kind":"lock","name":name,"contended":contended,"acquire_ns":(acquired-start).as_nanos(),"held_ns":held}),
    );
    result
}

/// Pass a reference to an ordinary, unpacked struct and list all fields once.
/// No field contents are serialized. Works with private fields at their definition site.
#[macro_export]
macro_rules! layout {
    ($ty:ty, $value:expr, $($field:tt),+ $(,)?) => {{
        let value:&$ty=$value;
        let fields=[$($crate::serde_json::json!({"field":stringify!($field),
            "offset":std::mem::offset_of!($ty,$field),"bytes":std::mem::size_of_val(&value.$field),
            "align":std::mem::align_of_val(&value.$field)})),+];
        $crate::emit($crate::serde_json::json!({"kind":"layout","name":std::any::type_name::<$ty>(),
            "bytes":std::mem::size_of::<$ty>(),"align":std::mem::align_of::<$ty>(),"fields":fields}));
    }};
}
