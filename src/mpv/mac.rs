//! The video on a Mac. mpv cannot draw into somebody else's window there, so
//! it draws into a layer of ours, under the interface.

// Apple calls OpenGL old, but it is the only thing mpv can paint with here.
#![allow(deprecated)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSCursor, NSView, NSWindowOrderingMode};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use objc2_quartz_core::{CALayer, CAOpenGLLayer, CATransaction};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::{Handle, Rect};

type Gl = *mut c_void;

#[link(name = "OpenGL", kind = "framework")]
extern "C" {
    fn CGLChoosePixelFormat(attributes: *const c_int, format: *mut Gl, count: *mut c_int) -> c_int;
    fn CGLCreateContext(format: Gl, share: Gl, context: *mut Gl) -> c_int;
    fn CGLRetainContext(context: Gl) -> Gl;
    fn CGLReleaseContext(context: Gl);
    fn CGLRetainPixelFormat(format: Gl) -> Gl;
    fn CGLReleasePixelFormat(format: Gl);
    fn CGLSetCurrentContext(context: Gl) -> c_int;
    fn CGLLockContext(context: Gl) -> c_int;
    fn CGLUnlockContext(context: Gl) -> c_int;
    fn CGLFlushDrawable(context: Gl) -> c_int;
    fn glGetIntegerv(name: u32, value: *mut c_int);
    fn glClearColor(r: f32, g: f32, b: f32, a: f32);
    fn glClear(mask: u32);
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    static kCGColorSpaceSRGB: *const c_void;
    fn CGColorSpaceCreateWithName(name: *const c_void) -> *mut c_void;
    fn CGColorSpaceRelease(space: *mut c_void);
}

extern "C" {
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;
const GL_VIEWPORT: u32 = 0x0BA2;
const GL_DRAW_FRAMEBUFFER_BINDING: u32 = 0x8CA6;
const GL_COLOR_BUFFER_BIT: u32 = 0x4000;

// From mpv/render.h and mpv/render_gl.h.
const API_TYPE: c_int = 1;
const INIT_GL: c_int = 2;
const FBO: c_int = 3;
const FLIP_Y: c_int = 4;
const BLOCK: c_int = 12;
const SKIP: c_int = 13;
const NEW_FRAME: u64 = 1;

#[repr(C)]
struct Param {
    kind: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct GlInit {
    find: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    with: *mut c_void,
}

#[repr(C)]
struct GlTarget {
    fbo: c_int,
    w: c_int,
    h: c_int,
    format: c_int,
}

fn param<T>(kind: c_int, data: &mut T) -> Param {
    Param {
        kind,
        data: (data as *mut T).cast(),
    }
}

fn last() -> Param {
    Param {
        kind: 0,
        data: null_mut(),
    }
}

type Create = unsafe extern "C" fn(*mut Handle, Handle, *mut Param) -> c_int;
type OnUpdate = Option<unsafe extern "C" fn(*mut c_void)>;

/// mpv's painter, and how to use it.
struct Painter {
    h: Handle,
    paint: unsafe extern "C" fn(Handle, *mut Param) -> c_int,
    update: unsafe extern "C" fn(Handle) -> u64,
    listen: unsafe extern "C" fn(Handle, OnUpdate, *mut c_void),
    free: unsafe extern "C" fn(Handle),
}

/// What the video's own thread and the screen both use.
struct Shared {
    context: Gl,
    format: Gl,
    /// Always taken after the lock of the context, never before.
    painter: Mutex<Option<Painter>>,
    /// The screen took the last picture.
    taken: AtomicBool,
    over: AtomicBool,
    news: Mutex<bool>,
    bell: Condvar,
}

// The context is only used under its own lock, the painter under ours.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

impl Shared {
    fn new() -> Option<Arc<Self>> {
        // Accelerated, double buffer, also on the energy saving card, and
        // OpenGL 3.2.
        let wishes = [73, 5, 96, 99, 0x3200, 8, 24, 0];
        let (mut format, mut n, mut context) = (null_mut(), 0, null_mut());
        unsafe {
            if CGLChoosePixelFormat(wishes.as_ptr(), &mut format, &mut n) != 0 || format.is_null() {
                return None;
            }
            if CGLCreateContext(format, null_mut(), &mut context) != 0 {
                CGLReleasePixelFormat(format);
                return None;
            }
        }
        Some(Arc::new(Self {
            context,
            format,
            painter: Mutex::default(),
            taken: AtomicBool::new(false),
            over: AtomicBool::new(false),
            news: Mutex::default(),
            bell: Condvar::new(),
        }))
    }

    fn ring(&self) {
        *self.news.lock().unwrap() = true;
        self.bell.notify_one();
    }

    /// With our context in use, and nobody else in it.
    fn inside<T>(&self, f: impl FnOnce() -> T) -> T {
        unsafe {
            CGLLockContext(self.context);
            CGLSetCurrentContext(self.context);
            let r = f();
            CGLSetCurrentContext(null_mut());
            CGLUnlockContext(self.context);
            r
        }
    }

    /// The context is in use and locked already.
    fn paint(&self) {
        let (mut fbo, mut view) = (0, [0; 4]);
        unsafe {
            glGetIntegerv(GL_DRAW_FRAMEBUFFER_BINDING, &mut fbo);
            glGetIntegerv(GL_VIEWPORT, view.as_mut_ptr());
        }
        match self.painter.lock().unwrap().as_ref() {
            Some(p) => {
                let mut to = GlTarget {
                    fbo,
                    w: view[2],
                    h: view[3],
                    format: 0,
                };
                let (mut flip, mut block) = (1, 0);
                let mut all = [
                    param(FBO, &mut to),
                    param(FLIP_Y, &mut flip),
                    param(BLOCK, &mut block),
                    last(),
                ];
                unsafe { (p.paint)(p.h, all.as_mut_ptr()) };
            }
            None => unsafe {
                glClearColor(0., 0., 0., 1.);
                glClear(GL_COLOR_BUFFER_BIT);
            },
        }
        self.taken.store(true, Ordering::Release);
    }

    /// Nobody can see the picture, but mpv waits until somebody takes it.
    fn pass(&self) {
        self.inside(|| {
            if let Some(p) = self.painter.lock().unwrap().as_ref() {
                let mut to = GlTarget {
                    fbo: 0,
                    w: 16,
                    h: 9,
                    format: 0,
                };
                let (mut skip, mut block) = (1, 0);
                let mut all = [
                    param(FBO, &mut to),
                    param(SKIP, &mut skip),
                    param(BLOCK, &mut block),
                    last(),
                ];
                unsafe { (p.paint)(p.h, all.as_mut_ptr()) };
            }
        });
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        unsafe {
            CGLReleaseContext(self.context);
            CGLReleasePixelFormat(self.format);
        }
    }
}

define_class!(
    // SAFETY: CAOpenGLLayer may be subclassed, and we have no Drop.
    #[unsafe(super(CAOpenGLLayer, CALayer, objc2_foundation::NSObject))]
    #[name = "KinoctaVideoLayer"]
    #[ivars = Arc<Shared>]
    struct Layer;

    impl Layer {
        /// The system copies a layer to animate it.
        #[unsafe(method_id(initWithLayer:))]
        fn copy(this: Allocated<Self>, other: &AnyObject) -> Retained<Self> {
            let from = other.downcast_ref::<Layer>().expect("a layer of ours");
            let this = this.set_ivars(from.ivars().clone());
            unsafe { msg_send![super(this), initWithLayer: other] }
        }

        #[unsafe(method(copyCGLPixelFormatForDisplayMask:))]
        fn format(&self, _: u32) -> *mut c_void {
            unsafe { CGLRetainPixelFormat(self.ivars().format) }
        }

        #[unsafe(method(copyCGLContextForPixelFormat:))]
        fn context(&self, _: *mut c_void) -> *mut c_void {
            unsafe { CGLRetainContext(self.ivars().context) }
        }

        #[unsafe(method(canDrawInCGLContext:pixelFormat:forLayerTime:displayTime:))]
        fn ready(&self, _: *mut c_void, _: *mut c_void, _: f64, _: *const c_void) -> bool {
            true
        }

        #[unsafe(method(drawInCGLContext:pixelFormat:forLayerTime:displayTime:))]
        fn draw(&self, context: *mut c_void, _: *mut c_void, _: f64, _: *const c_void) {
            unsafe {
                CGLLockContext(context);
                CGLSetCurrentContext(context);
                self.ivars().paint();
                // What the original method does at its end.
                CGLFlushDrawable(context);
                CGLUnlockContext(context);
            }
        }
    }
);

/// Goes to the video's thread, which only asks it to draw itself.
struct Drawn(Retained<Layer>);
unsafe impl Send for Drawn {}

type Seen = (Retained<NSView>, Retained<Layer>);

thread_local! {
    /// Views belong to the main thread. Everybody else has only the number.
    static VIEWS: RefCell<HashMap<isize, Seen>> =
        RefCell::default();
}
static SHARED: Mutex<Option<HashMap<isize, Arc<Shared>>>> = Mutex::new(None);

pub struct Pane(isize);

impl Pane {
    pub fn new(window: &gpui_kit::Window) -> Option<Self> {
        static NEXT: AtomicIsize = AtomicIsize::new(1);
        let main = MainThreadMarker::new()?;
        let host = of(window);
        if host == 0 {
            return None;
        }
        let shared = Shared::new()?;
        let layer: Retained<Layer> = {
            let this = Layer::alloc().set_ivars(shared.clone());
            unsafe { msg_send![super(this), init] }
        };
        let start = NSRect::new(NSPoint::new(0., 0.), NSSize::new(16., 9.));
        let view = NSView::initWithFrame(NSView::alloc(main), start);
        layer.setNeedsDisplayOnBoundsChange(true);
        layer.setOpaque(true);
        unsafe {
            // mpv is told to make these colours. Without the name of them, a
            // screen with more colours would show everything too strong.
            let space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
            let _: () = msg_send![&*layer, setColorspace: space.cast::<Space>()];
            CGColorSpaceRelease(space);
        }
        view.setLayer(Some(&layer));
        view.setWantsLayer(true);
        view.setHidden(true);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        VIEWS.with_borrow_mut(|v| v.insert(id, (view, layer)));
        let mut all = SHARED.lock().unwrap();
        all.get_or_insert_default().insert(id, shared);
        adopt(id, host);
        Some(Self(id))
    }

    pub fn id(&self) -> isize {
        self.0
    }

    /// The video engine draws here from now on. Before the first film.
    pub fn connect(&self, library: &libloading::Library, mpv: Handle) -> bool {
        let Some(shared) = shared(self.0) else {
            return false;
        };
        let Some(layer) = VIEWS.with_borrow(|v| Some(Drawn(v.get(&self.0)?.1.clone()))) else {
            return false;
        };
        let painter = shared.inside(|| unsafe { painter(library, mpv) });
        let Some(painter) = painter else {
            return false;
        };
        // Taken back in `disconnect`, before the last owner goes.
        unsafe { (painter.listen)(painter.h, Some(heard), Arc::as_ptr(&shared) as *mut _) };
        *shared.painter.lock().unwrap() = Some(painter);
        std::thread::Builder::new()
            .name("video".into())
            .spawn(move || watch(&shared, layer))
            .is_ok()
    }

    pub fn show(&self, on: bool) {
        VIEWS.with_borrow(|v| {
            if let Some((view, layer)) = v.get(&self.0) {
                view.setHidden(!on);
                if on {
                    layer.setNeedsDisplay();
                }
            }
        });
    }
}

/// So that a colour space can be passed to a method.
#[repr(C)]
struct Space {
    _own: [u8; 0],
}
unsafe impl objc2::RefEncode for Space {
    const ENCODING_REF: objc2::Encoding =
        objc2::Encoding::Pointer(&objc2::Encoding::Struct("CGColorSpace", &[]));
}

fn shared(id: isize) -> Option<Arc<Shared>> {
    SHARED.lock().unwrap().as_ref()?.get(&id).cloned()
}

unsafe extern "C" fn find(_: *mut c_void, name: *const c_char) -> *mut c_void {
    unsafe { dlsym(RTLD_DEFAULT, name) }
}

unsafe fn painter(library: &libloading::Library, mpv: Handle) -> Option<Painter> {
    unsafe {
        let create: Create = *library.get(b"mpv_render_context_create\0").ok()?;
        let mut p = Painter {
            h: null_mut(),
            paint: *library.get(b"mpv_render_context_render\0").ok()?,
            update: *library.get(b"mpv_render_context_update\0").ok()?,
            listen: *library
                .get(b"mpv_render_context_set_update_callback\0")
                .ok()?,
            free: *library.get(b"mpv_render_context_free\0").ok()?,
        };
        let kind: &CStr = c"opengl";
        let mut gl = GlInit {
            find,
            with: null_mut(),
        };
        let mut all = [
            Param {
                kind: API_TYPE,
                data: kind.as_ptr() as *mut _,
            },
            param(INIT_GL, &mut gl),
            last(),
        ];
        (create(&mut p.h, mpv, all.as_mut_ptr()) >= 0).then_some(p)
    }
}

/// mpv has news. It may not be asked anything in here.
unsafe extern "C" fn heard(shared: *mut c_void) {
    unsafe { &*shared.cast::<Shared>() }.ring();
}

/// The video's own thread, so that a busy interface does not stop the film.
fn watch(shared: &Shared, layer: Drawn) {
    let layer = layer;
    loop {
        {
            let mut news = shared.news.lock().unwrap();
            while !*news {
                news = shared.bell.wait(news).unwrap();
            }
            *news = false;
        }
        if shared.over.load(Ordering::Acquire) {
            return;
        }
        let frame = match shared.painter.lock().unwrap().as_ref() {
            Some(p) => (unsafe { (p.update)(p.h) }) & NEW_FRAME != 0,
            None => return,
        };
        if !frame {
            continue;
        }
        shared.taken.store(false, Ordering::Release);
        objc2::rc::autoreleasepool(|_| {
            layer.0.display();
            CATransaction::flush();
        });
        if !shared.taken.load(Ordering::Acquire) {
            shared.pass();
        }
    }
}

/// The view of ours in one of our windows, 0 if it has none.
pub fn of(window: &gpui_kit::Window) -> isize {
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::AppKit(h)) => h.ns_view.as_ptr() as isize,
        _ => 0,
    }
}

/// Moves the video into another of our windows, under everything there.
pub fn adopt(id: isize, window: isize) {
    let Some((window, host)) = crate::desk::find(window) else {
        return;
    };
    VIEWS.with_borrow(|v| {
        if let (Some((view, layer)), Some(all)) = (v.get(&id), window.contentView()) {
            all.addSubview_positioned_relativeTo(view, NSWindowOrderingMode::Below, Some(&host));
            layer.setContentsScale(window.backingScaleFactor());
        }
    });
}

/// From the upper left corner of the window, in points.
pub fn arrange(id: isize, (x, y, w, h): Rect) {
    VIEWS.with_borrow(|v| {
        let Some((view, layer)) = v.get(&id) else {
            return;
        };
        let Some(room) = (unsafe { view.superview() }) else {
            return;
        };
        let (w, h) = (w as f64, h as f64);
        let y = match room.isFlipped() {
            true => y as f64,
            false => room.bounds().size.height - y as f64 - h,
        };
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        if let Some(window) = view.window() {
            layer.setContentsScale(window.backingScaleFactor());
        }
        view.setFrame(NSRect::new(NSPoint::new(x as f64, y), NSSize::new(w, h)));
        layer.setNeedsDisplay();
        CATransaction::commit();
    });
}

/// The mouse pointer, hidden while a film fills the screen.
pub fn pointer(on: bool) {
    static HIDDEN: AtomicBool = AtomicBool::new(false);
    // The system counts these calls, so only on a change.
    if HIDDEN.swap(!on, Ordering::Relaxed) == on {
        match on {
            true => NSCursor::unhide(),
            false => NSCursor::hide(),
        }
    }
}

/// From any thread, and before mpv itself stops.
pub fn disconnect(id: isize) {
    let Some(shared) = shared(id) else { return };
    shared.over.store(true, Ordering::Release);
    shared.ring();
    shared.inside(|| {
        let painter = shared.painter.lock().unwrap().take();
        if let Some(p) = painter {
            unsafe {
                (p.listen)(p.h, None, null_mut());
                (p.free)(p.h);
            }
        }
    });
}

/// From any thread: the main thread takes it down.
pub fn close(id: isize) {
    if let Some(all) = SHARED.lock().unwrap().as_mut() {
        all.remove(&id);
    }
    dispatch2::DispatchQueue::main().exec_async(move || {
        if let Some((view, _)) = VIEWS.with_borrow_mut(|v| v.remove(&id)) {
            view.removeFromSuperview();
        }
    });
}
