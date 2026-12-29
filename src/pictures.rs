//! Artwork: fetched and decoded away from the interface thread, kept in
//! memory only, the oldest dropped first.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use gpui_kit::*;
use smallvec::smallvec;

use crate::api::Client;

/// Enough for a few screens of posters. A poster is under 1 MB decoded.
const KEEP: usize = 260;
/// A small server gets a few questions at a time.
const WORKERS: usize = 5;
/// Waiting pictures beyond this were scrolled past long ago.
const WAITING: usize = 120;

/// A picture that did not come is asked for again after this long.
const AGAIN: Duration = Duration::from_secs(20);

type Queue = Arc<(Mutex<(Vec<String>, bool)>, Condvar)>;

enum Slot {
    Asked,
    /// The picture, and when it came.
    Ready(Arc<RenderImage>, Instant),
    /// The server has none, or it did not come. Asked again after a while.
    None(Instant),
}

pub struct Pictures {
    slots: HashMap<String, (Slot, u64)>,
    clock: u64,
    queue: Queue,
    _arrivals: Task<()>,
}

impl Pictures {
    pub fn new(client: Client, cx: &mut Context<Self>) -> Self {
        let queue: Queue = Arc::default();
        let (tx, rx) = async_channel::unbounded();
        // The test clock allows no threads of our own, not even their end.
        let workers = if cfg!(test) { 0 } else { WORKERS };
        for _ in 0..workers {
            let (queue, client, tx) = (queue.clone(), client.clone(), tx.clone());
            std::thread::spawn(move || loop {
                let path = {
                    let (lock, bell) = &*queue;
                    let mut q = lock.lock().unwrap();
                    loop {
                        if q.1 {
                            return;
                        }
                        // The newest first: that is what is on screen now.
                        if let Some(p) = q.0.pop() {
                            break p;
                        }
                        q = bell.wait(q).unwrap();
                    }
                };
                let picture = client.bytes(&path).ok().and_then(|b| decode(&b));
                if tx.send_blocking((path, picture)).is_err() {
                    return;
                }
            });
        }
        let arrivals = cx.spawn(async move |this, cx| {
            while let Ok(first) = rx.recv().await {
                let r = this.update(cx, |this, cx| {
                    let mut next = Some(first);
                    while let Some((path, picture)) = next {
                        let slot = match picture {
                            Some(p) => Slot::Ready(p, Instant::now()),
                            None => Slot::None(Instant::now()),
                        };
                        this.slots.insert(path, (slot, this.clock));
                        next = rx.try_recv().ok();
                    }
                    this.trim(cx);
                    cx.notify();
                });
                if r.is_err() {
                    return;
                }
            }
        });
        Self {
            slots: HashMap::new(),
            clock: 0,
            queue,
            _arrivals: arrivals,
        }
    }

    /// The picture if it is here. Otherwise asks for it and says so later.
    pub fn get(&mut self, path: &str) -> Option<(Arc<RenderImage>, Instant)> {
        // The test clock allows no threads of our own.
        if cfg!(test) {
            return None;
        }
        self.clock += 1;
        if let Some((slot, used)) = self.slots.get_mut(path) {
            *used = self.clock;
            match slot {
                Slot::Ready(p, since) => return Some((p.clone(), *since)),
                Slot::None(since) if since.elapsed() > AGAIN => {}
                _ => return None,
            }
        }
        self.slots.insert(path.into(), (Slot::Asked, self.clock));
        let (lock, bell) = &*self.queue;
        let mut q = lock.lock().unwrap();
        q.0.push(path.into());
        if q.0.len() > WAITING {
            let old = q.0.remove(0);
            self.slots.remove(&old);
        }
        bell.notify_one();
        None
    }

    /// Asks again for the pictures that did not come.
    pub fn retry(&mut self) {
        self.slots.retain(|_, (s, _)| !matches!(s, Slot::None(_)));
    }

    fn trim(&mut self, cx: &mut App) {
        if self.slots.len() <= KEEP {
            return;
        }
        let mut ages: Vec<u64> = self.slots.values().map(|s| s.1).collect();
        ages.sort_unstable();
        let limit = ages[self.slots.len() - KEEP];
        let old: Vec<String> = self
            .slots
            .iter()
            .filter(|(_, (s, used))| *used < limit && !matches!(s, Slot::Asked))
            .map(|(k, _)| k.clone())
            .collect();
        for k in old {
            if let Some((Slot::Ready(p, _), _)) = self.slots.remove(&k) {
                cx.drop_image(p, None);
            }
        }
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        if let Ok(mut q) = self.queue.0.lock() {
            q.1 = true;
        }
        self.queue.1.notify_all();
    }
}

/// A picture as GPUI wants it: blue first.
pub fn unpack(bytes: &[u8]) -> Option<image::RgbaImage> {
    let mut rgba = image::load_from_memory(bytes).ok()?.into_rgba8();
    for p in rgba.pixels_mut() {
        p.0.swap(0, 2);
    }
    Some(rgba)
}

pub fn ready(picture: image::RgbaImage) -> Arc<RenderImage> {
    let frames: smallvec::SmallVec<[image::Frame; 1]> = smallvec![image::Frame::new(picture)];
    Arc::new(RenderImage::new(frames))
}

fn decode(bytes: &[u8]) -> Option<Arc<RenderImage>> {
    unpack(bytes).map(ready)
}
