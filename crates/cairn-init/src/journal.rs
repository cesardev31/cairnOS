//! Diario persistente del init; sin descriptores heredados por los servicios.
use crate::linux::{bytes, call, close, open};
use core::sync::atomic::{AtomicIsize, Ordering};
static LOG: AtomicIsize = AtomicIsize::new(-1);
pub(crate) fn record(message: &[u8]) {
    bytes(LOG.load(Ordering::Relaxed), message);
}
pub(crate) fn start() -> bool {
    let fd = open(c"/var/log/cairn-init.log", 0x80441, 0o640);
    if fd < 0 {
        return false;
    }
    if call(8, [fd as usize, 0, 2, 0, 0, 0]) > 1024 * 1024 {
        call(77, [fd as usize, 0, 0, 0, 0, 0]);
    }
    LOG.store(fd, Ordering::Relaxed);
    true
}
pub(crate) fn stop() {
    close(LOG.swap(-1, Ordering::Relaxed));
}
