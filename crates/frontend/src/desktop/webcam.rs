// SPDX-License-Identifier: Unlicense

//! SDL camera ownership and frame delivery on the desktop thread.

use std::ffi::CStr;
use std::io;
use std::ptr::{NonNull, null, null_mut};
use std::slice::from_raw_parts;

use egui_sdl3::sdl3::{CameraSubsystem, Sdl, event::Event};
use sdl3_sys::{
    camera::{
        SDL_AcquireCameraFrame, SDL_CAMERA_PERMISSION_STATE_DENIED,
        SDL_CAMERA_PERMISSION_STATE_PENDING, SDL_Camera, SDL_CameraID, SDL_CloseCamera,
        SDL_GetCameraName, SDL_GetCameraPermissionState, SDL_GetCameras, SDL_OpenCamera,
        SDL_ReleaseCameraFrame,
    },
    events::SDL_EVENT_CAMERA_DEVICE_REMOVED,
    pixels::SDL_PIXELFORMAT_RGB24,
    stdinc::SDL_free,
    surface::{
        SDL_ConvertSurface, SDL_DestroySurface, SDL_LockSurface, SDL_Surface, SDL_UnlockSurface,
    },
};
use super_rust_boy_core::GameBoy;

use super::camera::{Frame, resample};
use crate::sdl::error as sdl_error;

pub(super) struct Devices {
    subsystem: CameraSubsystem,
    pub(super) entries: Vec<(u32, String)>,
}

impl Devices {
    pub(super) fn discover(sdl: &Sdl) -> io::Result<Self> {
        let subsystem = sdl.camera().map_err(io::Error::other)?;
        let mut entries = Vec::new();
        for id in camera_ids()? {
            // SAFETY: Camera is initialized and SDL owns the device name.
            let name = unsafe { SDL_GetCameraName(id) };
            if !name.is_null() {
                // SAFETY: SDL returned a non-null NUL-terminated name. Copy
                // it so the picker can safely outlive the device.
                let name = unsafe { CStr::from_ptr(name) }
                    .to_string_lossy()
                    .into_owned();
                entries.push((id.0, name));
            }
        }

        Ok(Self { subsystem, entries })
    }

    pub(super) fn open(&self, id: u32) -> io::Result<Webcam> {
        let name = self
            .entries
            .iter()
            .find_map(|(entry, name)| (*entry == id).then_some(name))
            .ok_or_else(|| io::Error::other("selected webcam is unavailable"))?;
        let id = SDL_CameraID(id);
        // SAFETY: The subsystem is live. A null spec requests the device's
        // native format, preserving its aspect ratio before our center crop.
        let handle = NonNull::new(unsafe { SDL_OpenCamera(id, null()) })
            .ok_or_else(|| sdl_error("open webcam"))?;

        Ok(Webcam {
            handle,
            id,
            name: name.clone(),
            live: false,
            _subsystem: self.subsystem.clone(),
        })
    }
}

fn camera_ids() -> io::Result<Vec<SDL_CameraID>> {
    let mut count = 0;
    // SAFETY: The camera subsystem is initialized by the caller. SDL writes
    // the number of IDs and returns an allocation owned by this call.
    let ids = NonNull::new(unsafe { SDL_GetCameras(&raw mut count) })
        .ok_or_else(|| sdl_error("list webcams"))?;
    let result = usize::try_from(count).map(|count| {
        // SAFETY: SDL reports the number of elements allocated in the list.
        unsafe { from_raw_parts(ids.as_ptr(), count) }.to_vec()
    });

    // SAFETY: SDL requires freeing the list with SDL_free after copying it.
    unsafe { SDL_free(ids.as_ptr().cast()) };

    result.map_err(io::Error::other)
}

pub(super) struct Webcam {
    handle: NonNull<SDL_Camera>,
    id: SDL_CameraID,
    pub(super) name: String,
    pub(super) live: bool,
    _subsystem: CameraSubsystem,
}

impl Webcam {
    pub(super) fn poll(&mut self, gb: &mut GameBoy, device_removed: bool) -> io::Result<bool> {
        if device_removed && !camera_ids()?.contains(&self.id) {
            return Err(io::Error::other("webcam was disconnected"));
        }

        // SAFETY: This object owns the open handle and stays on the SDL thread.
        let permission = unsafe { SDL_GetCameraPermissionState(self.handle.as_ptr()) };
        if permission == SDL_CAMERA_PERMISSION_STATE_DENIED {
            return Err(io::Error::other("webcam permission was denied"));
        }

        if permission == SDL_CAMERA_PERMISSION_STATE_PENDING {
            return Ok(false);
        }

        // SAFETY: SDL returns a frame borrowed from this camera. No timestamp
        // is needed since capture is sampled at the guest's shutter write.
        let Some(surface) =
            NonNull::new(unsafe { SDL_AcquireCameraFrame(self.handle.as_ptr(), null_mut()) })
        else {
            return Ok(false);
        };

        // SAFETY: The frame remains acquired and valid throughout conversion.
        let result = unsafe { camera_frame(surface) };
        // SAFETY: Release this borrowed frame exactly once, including on error.
        unsafe { SDL_ReleaseCameraFrame(self.handle.as_ptr(), surface.as_ptr()) };

        gb.set_camera_frame(&result?);

        Ok(!std::mem::replace(&mut self.live, true))
    }
}

pub(super) fn device_removed(event: &Event) -> bool {
    // rust-sdl3 preserves the event type but does not expose the camera ID.
    matches!(event, Event::Unknown { type_, .. } if *type_ == SDL_EVENT_CAMERA_DEVICE_REMOVED.0)
}

impl Drop for Webcam {
    fn drop(&mut self) {
        // SAFETY: This is the sole owner and the subsystem has not dropped.
        unsafe { SDL_CloseCamera(self.handle.as_ptr()) };
    }
}

// The caller keeps the source surface alive and unlocked for the call.
unsafe fn camera_frame(source: NonNull<SDL_Surface>) -> io::Result<Frame> {
    // SAFETY: The caller supplies a live source surface.
    if unsafe { source.as_ref().format } == SDL_PIXELFORMAT_RGB24 {
        // SAFETY: The live surface already uses RGB24.
        return unsafe { rgb_frame(source) };
    }
    // SAFETY: SDL owns the source and returns a new, separately owned surface.
    let rgb = NonNull::new(unsafe { SDL_ConvertSurface(source.as_ptr(), SDL_PIXELFORMAT_RGB24) })
        .ok_or_else(|| sdl_error("convert webcam frame to RGB"))?;
    // SAFETY: The converted RGB24 surface is live until destroyed below.
    let frame = unsafe { rgb_frame(rgb) };
    // SAFETY: The converted surface belongs to this call.
    unsafe { SDL_DestroySurface(rgb.as_ptr()) };
    frame
}

// The caller has a live, unlocked RGB24 surface.
unsafe fn rgb_frame(surface: NonNull<SDL_Surface>) -> io::Result<Frame> {
    // SAFETY: Locking gives access to the surface pixels until unlock.
    if !unsafe { SDL_LockSurface(surface.as_ptr()) } {
        return Err(sdl_error("lock webcam frame"));
    }
    let result = (|| {
        // SAFETY: The surface is live and locked.
        let info = unsafe { surface.as_ref() };
        let width = usize::try_from(info.w).map_err(io::Error::other)?;
        let height = usize::try_from(info.h).map_err(io::Error::other)?;
        let pitch = usize::try_from(info.pitch).map_err(io::Error::other)?;
        let size = pitch
            .checked_mul(height)
            .filter(|&size| isize::try_from(size).is_ok())
            .ok_or_else(|| io::Error::other("invalid webcam frame size"))?;
        let pixels = NonNull::new(info.pixels.cast::<u8>())
            .ok_or_else(|| io::Error::other("webcam frame has no pixels"))?;
        // SAFETY: SDL guarantees pitch bytes per row in the locked buffer.
        let data = unsafe { from_raw_parts(pixels.as_ptr(), size) };

        resample(data, width, height, pitch, 3)
    })();

    // SAFETY: The lock was acquired above and all pixel borrows have ended.
    unsafe { SDL_UnlockSurface(surface.as_ptr()) };

    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use sdl3_sys::{pixels::SDL_PIXELFORMAT_BGR24, surface::SDL_CreateSurfaceFrom};

    #[test]
    fn converts_camera_color_and_ignores_row_padding() {
        let mut data = [[0_u8; 32]; 7];
        for row in &mut data {
            for pixel in row[..24].as_chunks_mut::<3>().0 {
                *pixel = [0, 0, 255]; // BGR red.
            }
            row[24..].fill(255);
        }
        // SAFETY: The backing array is writable and stays live until the
        // borrowed surface is destroyed. Pitch includes the padding bytes.
        let surface = NonNull::new(unsafe {
            SDL_CreateSurfaceFrom(8, 7, SDL_PIXELFORMAT_BGR24, data.as_mut_ptr().cast(), 32)
        })
        .unwrap();
        // SAFETY: The test owns the live, unlocked surface.
        let frame = unsafe { camera_frame(surface) };
        // SAFETY: The surface was allocated by the call above. SDL does not
        // own its pixel storage.
        unsafe { SDL_DestroySurface(surface.as_ptr()) };
        assert!(frame.unwrap().iter().all(|&pixel| pixel == 76));
    }
}
