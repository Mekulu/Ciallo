//! Interactive host of the thirteen motion assets. Replay retargets the same
//! controls as real input, including a pointer grab during a reversal.
mod ensemble_studies;
mod morph_studies;
mod motion_exposure;
mod motion_workbench;
mod rebound_studies;
mod select_split;
mod study_placement;
mod surface;
mod view;

use super::liquid_motion::{clip_index, CLIPS};
use super::{client_size, pump, Clock, Event, EVENTS};
use motion_workbench::Workbench;
use std::path::{Path, PathBuf};
use surface::{Finish, GlassSurface};
use view::Art;
use windows::{
    core::Result,
    Win32::{
        Foundation::HWND,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

fn verify(surface: &mut GlassSurface, art: &Art, out: &Path) -> Result<()> {
    std::fs::create_dir_all(out)
        .map_err(|e| crate::liquid_optics::pipeline::fail(e.to_string()))?;
    let mut w = Workbench::default();
    for (i, clip) in CLIPS.iter().enumerate() {
        w.select(i);
        w.replay();
        for _ in 0..clip.frame {
            w.tick(1. / 60.);
        }
        // Keep the simulation clock still while sampling optical finishes.
        for (name, finish) in [
            ("liquid", Finish::Liquid),
            ("dark", Finish::Dark),
            ("black", Finish::Black),
        ] {
            w.finish = finish;
            w.render(surface, art)?;
            surface
                .gpu
                .screenshot(&out.join(format!("{:02}-{name}.png", i + 1)))?;
        }
        if !pump() {
            break;
        }
    }
    Ok(())
}

fn release(hwnd: HWND) {
    unsafe {
        if GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
    }
}

pub(super) fn run(hwnd: HWND, output: Option<PathBuf>, reduce: bool) -> Result<()> {
    let mut surface = GlassSurface::new(hwnd, client_size(hwnd).map(|x| x.max(2)))?;
    let art = Art::new();
    if let Some(out) = output {
        let result = verify(&mut surface, &art, &out);
        let _ = unsafe { DestroyWindow(hwnd) };
        return result;
    }

    let mut animations = 1i32;
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut animations as *mut i32).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    let reduced = reduce || animations == 0;
    let clock = Clock::new();
    let mut last = clock.seconds();
    let mut w = Workbench::default();
    if let Some(index) = std::env::args_os()
        .collect::<Vec<_>>()
        .windows(2)
        .find(|pair| pair[0] == "--clip")
        .and_then(|pair| clip_index(pair[1].to_str()?))
    {
        w.select(index);
    }
    let mut active = true;
    let mut suspended = false;
    let mut pointer = [0.; 2];
    while pump() {
        let events = EVENTS.with(|q| std::mem::take(&mut *q.borrow_mut()));
        let mut dirty = active;
        for e in events {
            dirty = true;
            match e {
                Event::Move(p) => {
                    pointer = surface.point(p);
                    w.moved(pointer);
                }
                Event::Down(p) => {
                    pointer = surface.point(p);
                    if w.down(pointer) {
                        unsafe {
                            SetCapture(hwnd);
                        }
                    }
                }
                Event::Up(p) => {
                    pointer = surface.point(p);
                    w.up(pointer, false);
                    release(hwnd);
                }
                Event::Wheel(n) => w.wheel(n),
                Event::Leave => w.leave(),
                Event::Cancel | Event::LostCapture => {
                    if w.held() {
                        w.up(pointer, true);
                    }
                    release(hwnd);
                }
                Event::KeyDown(code, repeat, shift) => {
                    if !repeat || (37..=40).contains(&code) {
                        w.key(code, shift);
                    }
                    if code == 27 {
                        release(hwnd);
                    }
                }
                Event::KeyUp(_) => (),
                Event::Resize => {
                    let size = client_size(hwnd);
                    suspended = size[0] < 2 || size[1] < 2 || unsafe { IsIconic(hwnd).as_bool() };
                    if !suspended {
                        surface.resize(size)?;
                    }
                }
            }
        }
        if !suspended && dirty {
            let now = clock.seconds();
            let elapsed = if active {
                (now - last) as f32
            } else {
                1. / 60.
            };
            last = now;
            active = w.tick(elapsed);
            if reduced && !w.replaying() {
                // Direct manipulation still follows the pointer. Explicit
                // “重播手势” remains available to inspect the full trajectory.
                for _ in 0..24 {
                    if !w.tick(0.1) {
                        break;
                    }
                }
                active = false;
            }
            w.render(&mut surface, &art)?;
        }
        if suspended || !active {
            unsafe {
                MsgWaitForMultipleObjectsEx(None, u32::MAX, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
        }
    }
    Ok(())
}
