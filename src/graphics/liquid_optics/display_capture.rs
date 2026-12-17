// Windows SDK ABI for the capture-session filter and the matching frame revision.
// The project's current windows crate predates these two interfaces.
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
};
use windows::core::{
    implement, IInspectable, IInspectable_Vtbl, IUnknownImpl, Interface, Result, RuntimeName, GUID,
    HRESULT,
};
use windows::Graphics::Capture::{Direct3D11CaptureFrame, GraphicsCaptureSession};
use windows::Win32::Foundation::E_BOUNDS;

windows::core::imp::define_interface!(
    DisplayCaptureSession,
    DisplayCaptureSession_Vtbl,
    0xbb91f61b_218a_587d_8580_2701a74c0525
);
#[repr(C)]
pub struct DisplayCaptureSession_Vtbl {
    base: IInspectable_Vtbl,
    set_window_exclusion_list:
        unsafe extern "system" fn(*mut c_void, *mut c_void, *mut u64) -> HRESULT,
    get_window_exclusion_list: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

impl DisplayCaptureSession {
    pub fn for_session(session: &GraphicsCaptureSession) -> Result<Self> {
        session.cast()
    }

    pub fn set_windows(&self, hwnd_ids: &[u64]) -> Result<u64> {
        let windows: WindowIdIterable = ExcludedWindows(Arc::from(hwnd_ids)).into();
        let mut iteration = 0;
        unsafe {
            (self.vtable().set_window_exclusion_list)(
                self.as_raw(),
                windows.as_raw(),
                &mut iteration,
            )
            .ok()?;
        }
        Ok(iteration)
    }
}

windows::core::imp::define_interface!(
    CaptureFrameIteration,
    CaptureFrameIteration_Vtbl,
    0x71616dc8_fea5_5741_a3d8_591acc39a9ee
);
#[repr(C)]
pub struct CaptureFrameIteration_Vtbl {
    base: IInspectable_Vtbl,
    configuration_iteration: unsafe extern "system" fn(*mut c_void, *mut u64) -> HRESULT,
}

pub fn frame_iteration(frame: &Direct3D11CaptureFrame) -> Result<u64> {
    let info: CaptureFrameIteration = frame.cast()?;
    let mut iteration = 0;
    unsafe {
        (info.vtable().configuration_iteration)(info.as_raw(), &mut iteration).ok()?;
    }
    Ok(iteration)
}

// Parameterized WinRT interfaces specialized for Windows.UI.WindowId, which contains a u64.
windows::core::imp::define_interface!(
    WindowIdIterable,
    WindowIdIterable_Vtbl,
    0x745698bf_22ad_5c0d_b0e0_07d35a1c9719
);
windows::core::imp::interface_hierarchy!(WindowIdIterable, windows::core::IUnknown, IInspectable);
impl RuntimeName for WindowIdIterable {
    const NAME: &'static str = "Windows.Foundation.Collections.IIterable`1";
}

#[repr(C)]
pub struct WindowIdIterable_Vtbl {
    base: IInspectable_Vtbl,
    first: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

impl WindowIdIterable_Vtbl {
    pub const fn new<Identity: IterableImpl, const OFFSET: isize>() -> Self {
        unsafe extern "system" fn first<Identity: IterableImpl, const OFFSET: isize>(
            this: *mut c_void,
            out: *mut *mut c_void,
        ) -> HRESULT {
            let instance =
                unsafe { &*((this as *const *const ()).offset(OFFSET) as *const Identity) };
            unsafe {
                out.write(instance.first().into_raw());
            }
            HRESULT(0)
        }
        Self {
            base: IInspectable_Vtbl::new::<Identity, WindowIdIterable, OFFSET>(),
            first: first::<Identity, OFFSET>,
        }
    }

    pub fn matches(iid: &GUID) -> bool {
        *iid == WindowIdIterable::IID
    }
}

trait IterableImpl: IUnknownImpl {
    fn first(&self) -> WindowIdIterator;
}

#[implement(WindowIdIterable)]
struct ExcludedWindows(Arc<[u64]>);

impl IterableImpl for ExcludedWindows_Impl {
    fn first(&self) -> WindowIdIterator {
        WindowIds {
            ids: self.0.clone(),
            position: AtomicUsize::new(0),
        }
        .into()
    }
}

windows::core::imp::define_interface!(
    WindowIdIterator,
    WindowIdIterator_Vtbl,
    0xba0a30a1_c082_5671_ac07_7aaa4f269670
);
windows::core::imp::interface_hierarchy!(WindowIdIterator, windows::core::IUnknown, IInspectable);
impl RuntimeName for WindowIdIterator {
    const NAME: &'static str = "Windows.Foundation.Collections.IIterator`1";
}

#[repr(C)]
pub struct WindowIdIterator_Vtbl {
    base: IInspectable_Vtbl,
    current: unsafe extern "system" fn(*mut c_void, *mut u64) -> HRESULT,
    has_current: unsafe extern "system" fn(*mut c_void, *mut bool) -> HRESULT,
    move_next: unsafe extern "system" fn(*mut c_void, *mut bool) -> HRESULT,
    get_many: unsafe extern "system" fn(*mut c_void, u32, *mut u64, *mut u32) -> HRESULT,
}

impl WindowIdIterator_Vtbl {
    pub const fn new<Identity: IteratorImpl, const OFFSET: isize>() -> Self {
        unsafe fn instance<'a, Identity: IteratorImpl, const OFFSET: isize>(
            this: *mut c_void,
        ) -> &'a Identity {
            unsafe { &*((this as *const *const ()).offset(OFFSET) as *const Identity) }
        }
        unsafe extern "system" fn current<Identity: IteratorImpl, const OFFSET: isize>(
            this: *mut c_void,
            out: *mut u64,
        ) -> HRESULT {
            match unsafe { instance::<Identity, OFFSET>(this) }.current() {
                Some(id) => {
                    unsafe {
                        out.write(id);
                    }
                    HRESULT(0)
                }
                None => E_BOUNDS,
            }
        }
        unsafe extern "system" fn has_current<Identity: IteratorImpl, const OFFSET: isize>(
            this: *mut c_void,
            out: *mut bool,
        ) -> HRESULT {
            unsafe {
                out.write(instance::<Identity, OFFSET>(this).current().is_some());
            }
            HRESULT(0)
        }
        unsafe extern "system" fn move_next<Identity: IteratorImpl, const OFFSET: isize>(
            this: *mut c_void,
            out: *mut bool,
        ) -> HRESULT {
            unsafe {
                out.write(instance::<Identity, OFFSET>(this).advance());
            }
            HRESULT(0)
        }
        unsafe extern "system" fn get_many<Identity: IteratorImpl, const OFFSET: isize>(
            this: *mut c_void,
            capacity: u32,
            out: *mut u64,
            actual: *mut u32,
        ) -> HRESULT {
            let iterator = unsafe { instance::<Identity, OFFSET>(this) };
            let mut written = 0;
            while written < capacity {
                let Some(id) = iterator.current() else {
                    break;
                };
                unsafe {
                    out.add(written as usize).write(id);
                }
                written += 1;
                iterator.advance();
            }
            unsafe {
                actual.write(written);
            }
            HRESULT(0)
        }
        Self {
            base: IInspectable_Vtbl::new::<Identity, WindowIdIterator, OFFSET>(),
            current: current::<Identity, OFFSET>,
            has_current: has_current::<Identity, OFFSET>,
            move_next: move_next::<Identity, OFFSET>,
            get_many: get_many::<Identity, OFFSET>,
        }
    }

    pub fn matches(iid: &GUID) -> bool {
        *iid == WindowIdIterator::IID
    }
}

trait IteratorImpl: IUnknownImpl {
    fn current(&self) -> Option<u64>;
    fn advance(&self) -> bool;
}

#[implement(WindowIdIterator)]
struct WindowIds {
    ids: Arc<[u64]>,
    position: AtomicUsize,
}

impl IteratorImpl for WindowIds_Impl {
    fn current(&self) -> Option<u64> {
        self.ids.get(self.position.load(Ordering::Relaxed)).copied()
    }

    fn advance(&self) -> bool {
        let position = self.position.fetch_add(1, Ordering::Relaxed) + 1;
        position < self.ids.len()
    }
}
