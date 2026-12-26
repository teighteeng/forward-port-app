//! What the user types for a login must not stay in memory after its use. Every library it goes
//! through makes copies of its own, so all memory of this program is overwritten before it is
//! given back, whoever had it.
//!
//! Not covered: memory that a library keeps for its next use. Ours is wiped by hand with
//! [`wipe`]. crossterm never clears its own, in the program with the screen:
//! - Its queue holds the last 128 events, so a typed answer is there letter by letter until so many
//!   other keys have come.
//! - Its buffer holds the last bytes from the terminal, so a pasted answer is there as one text until
//!   as many other bytes come at once. That can be never.

use std::alloc::{GlobalAlloc, Layout, System};
use std::arch::asm;

/// `realloc` stays the default one, which copies and then gives the old place back to us.
pub struct WipingAllocator;

// SAFETY: the memory comes from the allocator of the system and goes back to it as it came.
unsafe impl GlobalAlloc for WipingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the same promise as the caller's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the same promise as the caller's.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, place: *mut u8, layout: Layout) {
        // SAFETY: the caller gives up this place, which has this size.
        unsafe {
            overwrite(place, layout.size());
            System.dealloc(place, layout);
        }
    }
}

/// For memory that stays ours.
pub fn wipe(bytes: &mut [u8]) {
    // SAFETY: a slice can be written from its start to its end.
    unsafe { overwrite(bytes.as_mut_ptr(), bytes.len()) }
}

/// A typed answer is in the memory of the screen, the daemon, the helper and ssh, and a crash must not
/// write that to a file. Every process started here has the same limit.
pub fn forbid_core_files() {
    let none = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: only reads `none`.
    unsafe { libc::setrlimit(libc::RLIMIT_CORE, &none) };
}

/// # Safety
/// So many bytes from `place` on belong to the caller.
unsafe fn overwrite(place: *mut u8, size: usize) {
    // SAFETY: see above. The assembly does nothing, but the compiler has to believe that it reads
    // the zeros. Else it could leave out writing what nobody reads.
    unsafe {
        place.write_bytes(0, size);
        asm!("/* {0} */", in(reg) place, options(nostack, readonly, preserves_flags));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_is_empty_before_it_goes_back() {
        let layout = Layout::array::<u8>(64).unwrap();
        // SAFETY: the bytes are only read while they belong to this test.
        unsafe {
            let place = WipingAllocator.alloc(layout);
            place.write_bytes(b'x', 64);
            overwrite(place, 64);
            assert_eq!(std::slice::from_raw_parts(place, 64), [0; 64]);
            WipingAllocator.dealloc(place, layout);
        }
        let mut bytes = *b"not-a-real-password";
        wipe(&mut bytes);
        assert_eq!(bytes, [0; 19]);
    }
}
