//! AppKit and Game Controller glue. Called by the window's main thread.
use super::input::{Pointer, State};
use minifb::Window;
use std::ffi::c_void;

unsafe extern "C" {
    fn sj_prepare(window: *mut c_void);
    fn sj_active(window: *mut c_void) -> bool;
    fn sj_is_fullscreen(window: *mut c_void) -> bool;
    fn sj_fullscreen(window: *mut c_void, on: bool);
    fn sj_geometry(window: *mut c_void, pixels: bool, out: *mut f64);
    fn sj_read(slot: u32, state: *mut State) -> bool;
    fn sj_shake(slot: u32, heavy: u16, light: u16);
}

pub(super) fn prepare(w: &Window) {
    // SAFETY: minifb owns the live NSWindow throughout the call.
    unsafe { sj_prepare(w.get_window_handle()) }
}

pub(super) fn active(w: &Window) -> bool {
    // SAFETY: minifb owns the live NSWindow throughout the call.
    unsafe { sj_active(w.get_window_handle()) }
}

pub(super) fn is_fullscreen(w: &Window) -> bool {
    // SAFETY: minifb owns the live NSWindow throughout the call.
    unsafe { sj_is_fullscreen(w.get_window_handle()) }
}

pub(super) fn fullscreen(w: &Window, on: bool) {
    // SAFETY: minifb owns the live NSWindow throughout the call.
    unsafe { sj_fullscreen(w.get_window_handle(), on) }
}

// minifb caches the last live resize. Fullscreen and Retina changes can
// change the actual view bounds without a live resize.
fn geometry(w: &Window, pixels: bool) -> [f64; 4] {
    let mut values = [0.; 4];
    // SAFETY: the NSWindow is live and the output has four doubles.
    unsafe { sj_geometry(w.get_window_handle(), pixels, values.as_mut_ptr()) };
    values
}

pub(super) fn pixels(w: &Window) -> (usize, usize) {
    let [width, height, ..] = geometry(w, true);
    (width as usize, height as usize)
}

pub(super) fn pointer(w: &Window) -> Pointer {
    let [width, height, x, y] = geometry(w, false);
    let inside = (0.0..width).contains(&x) && (0.0..height).contains(&y);
    (
        (width as usize, height as usize),
        inside.then_some((x as f32, y as f32)),
    )
}

pub(super) fn read(slot: u32) -> Option<State> {
    let mut state = State::default();
    // SAFETY: State is repr(C) and matches PadState in mac.m.
    unsafe { sj_read(slot, &mut state) }.then_some(state)
}

pub(super) fn shake(slot: u32, [heavy, light]: [u16; 2]) {
    // SAFETY: the native side bounds-checks the controller index.
    unsafe { sj_shake(slot, heavy, light) }
}
