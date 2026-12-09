use std::sync::{Mutex, Once};
use std::thread::JoinHandle;

static LIBRARY: Once = Once::new();
static PENDING: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

pub fn library() {
    LIBRARY.call_once(|| {
        ahead(|| {
            let _ = typst::utils::hash128(super::world::library());
        })
    });
}

pub fn ahead(work: impl FnOnce() + Send + 'static) {
    if cfg!(target_family = "wasm") {
        return;
    }
    if let Ok(handle) = std::thread::Builder::new().spawn(work) {
        PENDING.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(handle);
    }
}

pub fn settle() {
    let pending = std::mem::take(&mut *PENDING.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
    for handle in pending {
        let _ = handle.join();
    }
}
