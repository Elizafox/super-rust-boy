// SPDX-License-Identifier: Unlicense

mod request;

pub(super) use request::{DialogChange, FileDialog};

use std::ffi::{CStr, c_char, c_int, c_void};
use std::io;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::{Mutex, PoisonError};

use crate::sdl::error as sdl_error;

use egui_sdl3::sdl3::video::Window;
use sdl3_sys::dialog::{SDL_DialogFileFilter, SDL_ShowOpenFileDialog, SDL_ShowSaveFileDialog};

// The desktop allows one outstanding dialog across its windows. The callback can run
// on another thread or outlive the window, so it never borrows desktop state.
static RESULT: Mutex<Option<io::Result<Option<PathBuf>>>> = Mutex::new(None);

fn open(window: &Window) {
    // SAFETY: The caller owns the live parent window on the SDL main thread.
    // No borrowed userdata or filter array is passed to this asynchronous API.
    unsafe {
        SDL_ShowOpenFileDialog(
            Some(complete),
            null_mut(),
            window.raw(),
            null(),
            0,
            null(),
            false,
        )
    };
}

fn open_cheats(window: &Window) {
    const FILTERS: &[SDL_DialogFileFilter] = &[SDL_DialogFileFilter {
        name: c"RetroArch cheats".as_ptr(),
        pattern: c"cht".as_ptr(),
    }];
    // SAFETY: The filter array and its strings have static lifetime. The
    // caller owns the live parent window on the SDL main thread.
    unsafe {
        SDL_ShowOpenFileDialog(
            Some(complete),
            null_mut(),
            window.raw(),
            FILTERS.as_ptr(),
            1,
            null(),
            false,
        )
    };
}

fn save(window: &Window, suggested: &'static CStr) {
    // SAFETY: SDL owns the dialog, the parent is live on this thread, and the
    // suggested name has static storage for the asynchronous operation.
    unsafe {
        SDL_ShowSaveFileDialog(
            Some(complete),
            null_mut(),
            window.raw(),
            null(),
            0,
            suggested.as_ptr(),
        );
    }
}

pub(super) fn take_result() -> Option<io::Result<Option<PathBuf>>> {
    RESULT.lock().unwrap_or_else(PoisonError::into_inner).take()
}

unsafe extern "C" fn complete(_: *mut c_void, files: *const *const c_char, _: c_int) {
    let result = if files.is_null() {
        Err(sdl_error("file dialog"))
    } else {
        // SAFETY: A non-null list from SDL contains paths followed by a null
        // terminator and stays live during this callback.
        let path = unsafe { *files };
        if path.is_null() {
            Ok(None)
        } else {
            // SAFETY: SDL owns the NUL-terminated path for this callback.
            unsafe { CStr::from_ptr(path) }
                .to_str()
                .map(|path| Some(PathBuf::from(path)))
                .map_err(io::Error::other)
        }
    };

    *RESULT.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
}

#[cfg(test)]
mod tests;
