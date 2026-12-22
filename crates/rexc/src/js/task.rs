use super::{abi::Owned, target::Target};
use super::{Call, JsError, ToJs, Value};
use crate::{Error, Result};
use futures_util::{
    future::{AbortHandle, Abortable},
    FutureExt,
};
use std::{future::Future, panic::AssertUnwindSafe};

struct Cancel(AbortHandle);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.abort()
    }
}

/// The promise's end of a task. A task dropped before it answers (an executor that lets go of its tasks) rejects the
/// promise, which would else wait for good and keep its call's memory.
struct Reply(Option<Target>);
impl Reply {
    fn send<F>(mut self, f: F)
    where
        F: for<'a> FnOnce(Call<'a>) -> Result<Value<'a>> + Send + 'static,
    {
        if let Some(target) = self.0.take() {
            target.send(0, f);
        }
    }

    /// The host answered already: it aborted the call.
    fn forget(mut self) {
        self.0 = None;
    }
}
impl Drop for Reply {
    fn drop(&mut self) {
        if let Some(target) = self.0.take() {
            target.send(0, |_| Err(Error::cancelled("the task was dropped before it finished")));
        }
    }
}

impl<'a> Call<'a> {
    pub fn spawn<T, F>(self, future: F) -> Result<Value<'a>>
    where
        T: ToJs + Send + 'static,
        F: Future<Output = Result<T>> + Send + 'static,
    {
        self.spawn_fallible(future)
    }

    #[doc(hidden)]
    pub fn spawn_fallible<T, E, F>(self, future: F) -> Result<Value<'a>>
    where
        T: ToJs + Send + 'static,
        E: JsError + Send + 'static,
        F: Future<Output = std::result::Result<T, E>> + Send + 'static,
    {
        let (abort, registration) = AbortHandle::new_pair();
        let ptr = unsafe { (self.api.start)(self.raw, Owned::new(Cancel(abort))) };
        if let Some(target) = Target::new(self, ptr) {
            let reply = Reply(Some(target));
            super::executor::spawn(Box::pin(async move {
                let result =
                    AssertUnwindSafe(async move { Abortable::new(future, registration).await }).catch_unwind().await;
                match result {
                    Ok(Ok(output)) => {
                        reply.send(move |call| match output {
                            Ok(value) => value.to_js(call),
                            Err(error) => error.raise(call),
                        });
                    }
                    Ok(Err(_)) => reply.forget(),
                    Err(panic) => {
                        let message = crate::panic_message(&*panic);
                        super::target::contained(|| drop(panic));
                        reply.send(move |_| Err(Error::new("ERR_REXC_PANIC", message)));
                    }
                }
            }));
        }
        ().to_js(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::js::abi::{Job, Raw};
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

    /// How often a ticket was posted to, and released.
    #[derive(Default)]
    struct Ticket(AtomicU32, AtomicU32);

    unsafe extern "C" fn post(ticket: Raw, _: u32, job: Job) {
        (*ticket.cast::<Ticket>()).0.fetch_add(1, SeqCst);
        (job.payload.release)(job.payload.data);
    }

    unsafe extern "C" fn release(ticket: Raw) {
        (*ticket.cast::<Ticket>()).1.fetch_add(1, SeqCst);
    }

    #[test]
    fn a_dropped_task_still_answers_its_promise() {
        let answers = |end: fn(Reply)| {
            let ticket = Ticket::default();
            end(Reply(Some(Target::to(std::ptr::from_ref(&ticket).cast_mut().cast(), post, release))));
            (ticket.0.load(SeqCst), ticket.1.load(SeqCst))
        };
        assert_eq!(answers(drop), (1, 1));
        assert_eq!(answers(|reply| reply.send(|call| ().to_js(call))), (1, 1));
        assert_eq!(answers(Reply::forget), (0, 1));
    }
}
