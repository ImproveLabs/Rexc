use std::ffi::c_void;

use super::{api, Subscription};
use crate::activity::{ActivityChange, ActivityId};
use crate::Result;

/// [`crate::on_activity`] on Android: librexc-core's lifecycle subscription (`rexc_api.activity_subscribe`).
#[cfg_attr(feature = "mock", allow(dead_code))]
pub(crate) fn on_activity<F>(listener: F) -> Result<Subscription>
where
    F: Fn(ActivityChange) + Send + Sync + 'static,
{
    unsafe extern "C" fn call<F: Fn(ActivityChange) + Send + Sync>(ctx: *mut c_void, id: i32, created: i32) {
        let listener = &*(ctx as *const F);
        let change = if created != 0 {
            ActivityChange::Created(ActivityId(id))
        } else {
            ActivityChange::Destroyed(ActivityId(id))
        };
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| listener(change)));
    }
    unsafe extern "C" fn release<F>(ctx: *mut c_void) {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            drop(Box::from_raw(ctx as *mut F));
        }));
    }
    let api = api()?;
    let ctx = Box::into_raw(Box::new(listener)) as *mut c_void;
    let token = unsafe { (api.activity_subscribe)(ctx, call::<F>, release::<F>) };
    Ok(Subscription::from_fn(move || unsafe { (api.activity_unsubscribe)(token) }))
}
