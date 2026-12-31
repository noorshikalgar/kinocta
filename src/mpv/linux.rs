//! The video on Linux. A video window of its own would lie over our controls
//! there, or needs help from every desktop. So mpv paints out of sight, on a
//! thread of its own, and we draw the picture like any other. That works the
//! same on X11 and on Wayland.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, LazyLock, Mutex};
use std::thread::JoinHandle;

use gpui_kit::{AnyWindowHandle, App, Bounds, Pixels, RenderImage, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::{Handle, Rect};

// From EGL/egl.h and EGL/eglext.h.
const SURFACELESS: u32 = 0x31DD;
const OPENGL_API: u32 = 0x30A2;
const SURFACE_TYPE: i32 = 0x3033;
const RENDERABLE_TYPE: i32 = 0x3040;
const OPENGL_BIT: i32 = 0x0008;
const MAJOR: i32 = 0x3098;
const MINOR: i32 = 0x30FB;
const NONE: i32 = 0x3038;

// From GL/gl.h.
const FRAMEBUFFER: u32 = 0x8D40;
const ATTACHMENT: u32 = 0x8CE0;
const COMPLETE: u32 = 0x8CD5;
const TEXTURE_2D: u32 = 0x0DE1;
const RGBA8: c_int = 0x8058;
const BGRA: u32 = 0x80E1;
const UNSIGNED_BYTE: u32 = 0x1401;
const COLOR_BUFFER_BIT: u32 = 0x4000;
const SCISSOR_TEST: u32 = 0x0C11;
const PACK_ALIGNMENT: u32 = 0x0D05;

// From mpv/render.h and mpv/render_gl.h.
const API_TYPE: c_int = 1;
const INIT_GL: c_int = 2;
const FBO: c_int = 3;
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

type Find = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type OnUpdate = Option<unsafe extern "C" fn(*mut c_void)>;

/// OpenGL without a window. Only for the thread that made it.
struct Gl {
    find: Find,
    gen_framebuffers: unsafe extern "C" fn(c_int, *mut u32),
    bind_framebuffer: unsafe extern "C" fn(u32, u32),
    framebuffer_texture: unsafe extern "C" fn(u32, u32, u32, u32, c_int),
    check_framebuffer: unsafe extern "C" fn(u32) -> u32,
    gen_textures: unsafe extern "C" fn(c_int, *mut u32),
    delete_textures: unsafe extern "C" fn(c_int, *const u32),
    bind_texture: unsafe extern "C" fn(u32, u32),
    #[allow(clippy::type_complexity)]
    tex_image:
        unsafe extern "C" fn(u32, c_int, c_int, c_int, c_int, c_int, u32, u32, *const c_void),
    read_pixels: unsafe extern "C" fn(c_int, c_int, c_int, c_int, u32, u32, *mut c_void),
    pixel_store: unsafe extern "C" fn(u32, c_int),
    color_mask: unsafe extern "C" fn(u8, u8, u8, u8),
    clear_color: unsafe extern "C" fn(f32, f32, f32, f32),
    clear: unsafe extern "C" fn(u32),
    disable: unsafe extern "C" fn(u32),
    leave: Box<dyn Fn()>,
    fbo: u32,
    texture: u32,
    size: (i32, i32),
}

impl Gl {
    // What each function takes stands in `Gl`.
    #[allow(clippy::missing_transmute_annotations)]
    fn new() -> Option<Self> {
        type Ptr = *mut c_void;
        static EGL: LazyLock<Option<libloading::Library>> =
            LazyLock::new(|| unsafe { libloading::Library::new("libEGL.so.1").ok() });
        let egl = EGL.as_ref()?;
        unsafe {
            let find: Find = *egl.get(b"eglGetProcAddress\0").ok()?;
            let display: unsafe extern "C" fn(Ptr) -> Ptr = *egl.get(b"eglGetDisplay\0").ok()?;
            let start: unsafe extern "C" fn(Ptr, *mut i32, *mut i32) -> u32 =
                *egl.get(b"eglInitialize\0").ok()?;
            let api: unsafe extern "C" fn(u32) -> u32 = *egl.get(b"eglBindAPI\0").ok()?;
            let choose: unsafe extern "C" fn(Ptr, *const i32, *mut Ptr, i32, *mut i32) -> u32 =
                *egl.get(b"eglChooseConfig\0").ok()?;
            let create: unsafe extern "C" fn(Ptr, Ptr, Ptr, *const i32) -> Ptr =
                *egl.get(b"eglCreateContext\0").ok()?;
            let enter: unsafe extern "C" fn(Ptr, Ptr, Ptr, Ptr) -> u32 =
                *egl.get(b"eglMakeCurrent\0").ok()?;
            let destroy: unsafe extern "C" fn(Ptr, Ptr) -> u32 =
                *egl.get(b"eglDestroyContext\0").ok()?;

            // Without any window first, then whatever the driver calls usual.
            let special = find(c"eglGetPlatformDisplayEXT".as_ptr());
            let mut all = vec![];
            if !special.is_null() {
                let special: unsafe extern "C" fn(u32, Ptr, *const i32) -> Ptr =
                    std::mem::transmute(special);
                all.push(special(SURFACELESS, null_mut(), null()));
            }
            all.push(display(null_mut()));
            let (d, context) = all.into_iter().find_map(|d| {
                if d.is_null() || start(d, null_mut(), null_mut()) == 0 || api(OPENGL_API) == 0 {
                    return None;
                }
                let wishes = [SURFACE_TYPE, 0, RENDERABLE_TYPE, OPENGL_BIT, NONE];
                let (mut config, mut n) = (null_mut(), 0);
                if choose(d, wishes.as_ptr(), &mut config, 1, &mut n) == 0 || n == 0 {
                    return None;
                }
                let version = [MAJOR, 3, MINOR, 2, NONE];
                let c = create(d, config, null_mut(), version.as_ptr());
                if c.is_null() {
                    return None;
                }
                if enter(d, null_mut(), null_mut(), c) == 0 {
                    destroy(d, c);
                    return None;
                }
                Some((d, c))
            })?;
            let leave = Box::new(move || {
                enter(d, null_mut(), null_mut(), null_mut());
                destroy(d, context);
            });
            macro_rules! gl {
                ($name:literal) => {{
                    let p = find($name.as_ptr());
                    if p.is_null() {
                        leave();
                        return None;
                    }
                    std::mem::transmute(p)
                }};
            }
            let mut this = Self {
                find,
                gen_framebuffers: gl!(c"glGenFramebuffers"),
                bind_framebuffer: gl!(c"glBindFramebuffer"),
                framebuffer_texture: gl!(c"glFramebufferTexture2D"),
                check_framebuffer: gl!(c"glCheckFramebufferStatus"),
                gen_textures: gl!(c"glGenTextures"),
                delete_textures: gl!(c"glDeleteTextures"),
                bind_texture: gl!(c"glBindTexture"),
                tex_image: gl!(c"glTexImage2D"),
                read_pixels: gl!(c"glReadPixels"),
                pixel_store: gl!(c"glPixelStorei"),
                color_mask: gl!(c"glColorMask"),
                clear_color: gl!(c"glClearColor"),
                clear: gl!(c"glClear"),
                disable: gl!(c"glDisable"),
                leave,
                fbo: 0,
                texture: 0,
                size: (0, 0),
            };
            (this.gen_framebuffers)(1, &mut this.fbo);
            Some(this)
        }
    }

    /// Something to paint on, of this size.
    fn canvas(&mut self, size: (i32, i32)) -> bool {
        if self.size == size {
            return true;
        }
        self.size = (0, 0);
        unsafe {
            (self.delete_textures)(1, &self.texture);
            (self.gen_textures)(1, &mut self.texture);
            (self.bind_texture)(TEXTURE_2D, self.texture);
            let (w, h) = size;
            (self.tex_image)(TEXTURE_2D, 0, RGBA8, w, h, 0, BGRA, UNSIGNED_BYTE, null());
            (self.bind_texture)(TEXTURE_2D, 0);
            (self.bind_framebuffer)(FRAMEBUFFER, self.fbo);
            (self.framebuffer_texture)(FRAMEBUFFER, ATTACHMENT, TEXTURE_2D, self.texture, 0);
            let whole = (self.check_framebuffer)(FRAMEBUFFER) == COMPLETE;
            (self.bind_framebuffer)(FRAMEBUFFER, 0);
            if whole {
                self.size = size;
            }
            whole
        }
    }

    /// What is painted, the upper line first.
    fn read(&self) -> Vec<u8> {
        let (w, h) = self.size;
        let mut all = vec![0; w as usize * h as usize * 4];
        unsafe {
            (self.bind_framebuffer)(FRAMEBUFFER, self.fbo);
            // Nothing of the window behind may shine through.
            (self.disable)(SCISSOR_TEST);
            (self.color_mask)(0, 0, 0, 1);
            (self.clear_color)(0., 0., 0., 1.);
            (self.clear)(COLOR_BUFFER_BIT);
            (self.color_mask)(1, 1, 1, 1);
            (self.pixel_store)(PACK_ALIGNMENT, 4);
            (self.read_pixels)(0, 0, w, h, BGRA, UNSIGNED_BYTE, all.as_mut_ptr().cast());
            (self.bind_framebuffer)(FRAMEBUFFER, 0);
        }
        all
    }
}

impl Drop for Gl {
    fn drop(&mut self) {
        (self.leave)();
    }
}

/// mpv's painter, and how to use it.
struct Painter {
    h: Handle,
    paint: unsafe extern "C" fn(Handle, *mut Param) -> c_int,
    update: unsafe extern "C" fn(Handle) -> u64,
    listen: unsafe extern "C" fn(Handle, OnUpdate, *mut c_void),
    free: unsafe extern "C" fn(Handle),
}

unsafe extern "C" fn find(gl: *mut c_void, name: *const c_char) -> *mut c_void {
    unsafe { (*gl.cast::<Find>())(name) }
}

impl Painter {
    unsafe fn new(library: &libloading::Library, mpv: Handle, gl: &mut Gl) -> Option<Self> {
        type Create = unsafe extern "C" fn(*mut Handle, Handle, *mut Param) -> c_int;
        unsafe {
            let create: Create = *library.get(b"mpv_render_context_create\0").ok()?;
            let mut p = Self {
                h: null_mut(),
                paint: *library.get(b"mpv_render_context_render\0").ok()?,
                update: *library.get(b"mpv_render_context_update\0").ok()?,
                listen: *library
                    .get(b"mpv_render_context_set_update_callback\0")
                    .ok()?,
                free: *library.get(b"mpv_render_context_free\0").ok()?,
            };
            let kind: &CStr = c"opengl";
            let mut init = GlInit {
                find,
                with: (&mut gl.find as *mut Find).cast(),
            };
            let mut all = [
                Param {
                    kind: API_TYPE,
                    data: kind.as_ptr() as *mut _,
                },
                param(INIT_GL, &mut init),
                last(),
            ];
            (create(&mut p.h, mpv, all.as_mut_ptr()) >= 0).then_some(p)
        }
    }
}

#[derive(Default)]
struct News {
    /// mpv has something to say.
    heard: bool,
    /// How big the picture is on the screen, in its real dots.
    size: (i32, i32),
    over: bool,
}

/// What the video's own thread and the interface both use.
#[derive(Default)]
struct Shared {
    news: Mutex<News>,
    bell: Condvar,
    picture: Mutex<Option<Arc<RenderImage>>>,
    shown: AtomicBool,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Shared {
    fn tell(&self, f: impl FnOnce(&mut News)) {
        f(&mut self.news.lock().unwrap());
        self.bell.notify_one();
    }
}

static SHARED: Mutex<Option<HashMap<isize, Arc<Shared>>>> = Mutex::new(None);
/// A new picture is there. One message is enough for many.
static FRESH: LazyLock<(async_channel::Sender<()>, async_channel::Receiver<()>)> =
    LazyLock::new(|| async_channel::bounded(1));
/// The window that draws the picture, and where the pointer is hidden.
static HOST: AtomicIsize = AtomicIsize::new(0);
static HIDDEN: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    /// The last picture in each window: it must be thrown away by hand.
    static DRAWN: RefCell<HashMap<AnyWindowHandle, Arc<RenderImage>>> = RefCell::default();
}

fn shared(id: isize) -> Option<Arc<Shared>> {
    SHARED.lock().unwrap().as_ref()?.get(&id).cloned()
}

pub struct Pane(isize);

impl Pane {
    pub fn new(_: &Window) -> Option<Self> {
        static NEXT: AtomicIsize = AtomicIsize::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut all = SHARED.lock().unwrap();
        all.get_or_insert_default().insert(id, Arc::default());
        Some(Self(id))
    }

    pub fn id(&self) -> isize {
        self.0
    }

    /// The video engine draws here from now on. Before the first film.
    pub fn connect(&self, library: &'static libloading::Library, mpv: Handle) -> bool {
        let Some(shared) = shared(self.0) else {
            return false;
        };
        let (mpv, own) = (mpv as usize, shared.clone());
        let (ready, answer) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("video".into())
            .spawn(move || {
                let Some(mut gl) = Gl::new() else { return };
                let p = unsafe { Painter::new(library, mpv as Handle, &mut gl) };
                let Some(p) = p else { return };
                unsafe { (p.listen)(p.h, Some(heard), Arc::as_ptr(&own) as *mut _) };
                let _ = ready.send(());
                watch(&own, &p, &mut gl);
                unsafe {
                    (p.listen)(p.h, None, null_mut());
                    (p.free)(p.h);
                }
            });
        *shared.thread.lock().unwrap() = thread.ok();
        // It fails when the thread ends without a word.
        answer.recv().is_ok()
    }

    pub fn show(&self, on: bool) {
        if let Some(s) = shared(self.0) {
            s.shown.store(on, Ordering::Release);
            let _ = FRESH.0.try_send(());
        }
    }
}

/// mpv has news. It may not be asked anything in here.
unsafe extern "C" fn heard(shared: *mut c_void) {
    unsafe { &*shared.cast::<Shared>() }.tell(|n| n.heard = true);
}

fn watch(shared: &Shared, p: &Painter, gl: &mut Gl) {
    loop {
        let (heard, size) = {
            let mut news = shared.news.lock().unwrap();
            while !news.over && !news.heard && (news.size == gl.size || news.size.0 == 0) {
                news = shared.bell.wait(news).unwrap();
            }
            if news.over {
                return;
            }
            // mpv waits until somebody takes its picture, also when there is
            // no place for it yet.
            let size = match news.size.0 {
                0 => (16, 9),
                _ => news.size,
            };
            (std::mem::take(&mut news.heard), size)
        };
        let new = heard && unsafe { (p.update)(p.h) } & NEW_FRAME != 0;
        if !new && size == gl.size {
            continue;
        }
        if !gl.canvas(size) {
            // Too big for this card. Wait for another size.
            shared.news.lock().unwrap().size = (0, 0);
            continue;
        }
        let mut to = GlTarget {
            fbo: gl.fbo as c_int,
            w: size.0,
            h: size.1,
            format: RGBA8,
        };
        let mut all = [param(FBO, &mut to), last()];
        // Waits for the right moment to show it.
        if unsafe { (p.paint)(p.h, all.as_mut_ptr()) } < 0 {
            continue;
        }
        let (w, h) = (size.0 as u32, size.1 as u32);
        if let Some(i) = image::RgbaImage::from_raw(w, h, gl.read()) {
            let i = Arc::new(RenderImage::new(vec![image::Frame::new(i)]));
            *shared.picture.lock().unwrap() = Some(i);
            let _ = FRESH.0.try_send(());
        }
    }
}

/// Comes back as soon as there is a new picture to draw.
pub async fn fresh() {
    let _ = FRESH.1.recv().await;
}

/// While a window is painted.
pub fn paint(id: Option<isize>, room: Bounds<Pixels>, window: &mut Window) {
    let picture = id
        .and_then(shared)
        .filter(|s| s.shown.load(Ordering::Acquire))
        .and_then(|s| s.picture.lock().unwrap().clone());
    let handle = Window::window_handle(window);
    let old = DRAWN.with_borrow_mut(|d| match &picture {
        Some(p) => d.insert(handle, p.clone()),
        None => d.remove(&handle),
    });
    if let Some(old) = old.filter(|o| picture.as_ref() != Some(o)) {
        let _ = window.drop_image(old);
    }
    if let Some(p) = picture {
        let _ = window.paint_image(room, room, Default::default(), p, 0, false);
    }
}

/// The film is over: its last picture goes too.
pub fn clear(cx: &mut App) {
    for (_, p) in DRAWN.take() {
        cx.drop_image(p, None);
    }
}

/// The system's own number for one of our windows, 0 if it has none.
pub fn of(window: &Window) -> isize {
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Xcb(h)) => h.window.get() as isize,
        Ok(RawWindowHandle::Xlib(h)) => h.window as isize,
        _ => 0,
    }
}

/// The window that draws the picture has it: nothing to move.
pub fn adopt(_: isize, window: isize) {
    HOST.store(window, Ordering::Relaxed);
}

pub fn arrange(id: isize, (_, _, w, h): Rect) {
    if let Some(s) = shared(id) {
        s.tell(|n| n.size = (w.max(1), h.max(1)));
    }
}

/// The mouse pointer, hidden over a film that nobody touches.
pub fn pointer(on: bool) {
    let next = if on { 0 } else { HOST.load(Ordering::Relaxed) };
    // The system counts these calls, so only on a change.
    let last = HIDDEN.swap(next, Ordering::Relaxed);
    if last != next {
        crate::desk::pointer(last, true);
        crate::desk::pointer(next, false);
    }
}

/// From any thread, and before mpv itself stops.
pub fn disconnect(id: isize) {
    let Some(shared) = shared(id) else { return };
    shared.tell(|n| n.over = true);
    let thread = shared.thread.lock().unwrap().take();
    if let Some(t) = thread {
        let _ = t.join();
    }
}

pub fn close(id: isize) {
    if let Some(all) = SHARED.lock().unwrap().as_mut() {
        all.remove(&id);
    }
}
