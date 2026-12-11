// SPDX-License-Identifier: Unlicense

use std::ffi::{CStr, c_char};
use std::io;

// On Linux the SDL3 runtime SONAME is sufficient for linking. Other targets
// use the SDL3 development library's usual linker name.
#[cfg_attr(
    target_os = "linux",
    link(name = "libSDL3.so.0", kind = "dylib", modifiers = "+verbatim")
)]
#[cfg_attr(not(target_os = "linux"), link(name = "SDL3"))]
unsafe extern "C" {
    fn SDL_InitSubSystem(flags: u32) -> bool;
    fn SDL_QuitSubSystem(flags: u32);
    fn SDL_GetError() -> *const c_char;
}

pub(super) struct Subsystem(u32);

impl Subsystem {
    pub(super) fn init(flags: u32, action: &str) -> io::Result<Self> {
        // SAFETY: The frontend initializes SDL on the main thread with SDL_INIT_* flags.
        if !unsafe { SDL_InitSubSystem(flags) } {
            return Err(error(action));
        }
        Ok(Self(flags))
    }
}

impl Drop for Subsystem {
    fn drop(&mut self) {
        // SAFETY: This guard owns one successful initialization, on this thread.
        unsafe { SDL_QuitSubSystem(self.0) };
    }
}

pub(super) fn error(action: &str) -> io::Error {
    // SAFETY: SDL returns a thread-local, NUL-terminated error string.
    let message = unsafe { CStr::from_ptr(SDL_GetError()) }.to_string_lossy();
    io::Error::other(format!("SDL3 could not {action}: {message}"))
}
