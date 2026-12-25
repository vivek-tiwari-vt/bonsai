//! Fault every page of the fixture and hold the mapping for the smaps sample.
use std::{ffi::c_void, fs::File, os::fd::AsRawFd, ptr, thread, time::Duration};

unsafe extern "C" {
    fn mmap(
        addr: *mut c_void,
        len: usize,
        prot: i32,
        flags: i32,
        fd: i32,
        offset: i64,
    ) -> *mut c_void;
}

fn main() {
    let weights = File::open("/models/weights").unwrap();
    let len = weights.metadata().unwrap().len() as usize;
    assert_eq!(len, 4 * 1024 * 1024);
    // SAFETY: immutable fixed-length fixture, Linux PROT_READ and MAP_SHARED.
    let data = unsafe { mmap(ptr::null_mut(), len, 1, 1, weights.as_raw_fd(), 0) };
    assert_ne!(data as isize, -1);
    for offset in (0..len).step_by(4096) {
        // SAFETY: each offset lies inside the mapping for the lifetime of this process.
        unsafe { data.cast::<u8>().add(offset).read_volatile() };
    }
    thread::sleep(Duration::from_secs(5));
}
