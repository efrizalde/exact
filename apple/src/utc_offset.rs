#[cfg(unix)]
pub(super) fn utc_offset(epoch: u64) -> Result<f64, &'static str> {
    const UNAVAILABLE: &str = "the local UTC offset is unavailable; check the device time zone";
    let seconds = libc::time_t::try_from(epoch).map_err(|_| UNAVAILABLE)?;
    let mut local = core::mem::MaybeUninit::<libc::tm>::uninit();
    // SAFETY: localtime_r initializes the record when it returns a non-null pointer.
    unsafe {
        if libc::localtime_r(&seconds, local.as_mut_ptr()).is_null() {
            return Err(UNAVAILABLE);
        }
        Ok(local.assume_init().tm_gmtoff as f64 / 60.)
    }
}

#[cfg(not(unix))]
pub(super) fn utc_offset(_: u64) -> Result<f64, &'static str> {
    Err("local wall time requires an Apple or Unix host")
}
