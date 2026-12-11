use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::UnsafeCell;
use std::ptr;

const GRANULE: usize = 16;
const CLASSES: usize = 64;
const LARGEST: usize = CLASSES * GRANULE;
const CHUNK: usize = 64 * 1024;

struct State {
    free: [*mut u8; CLASSES],
    next: *mut u8,
    end: *mut u8,
}

pub struct Pool(UnsafeCell<State>);

unsafe impl Sync for Pool {}

impl Pool {
    pub const fn new() -> Pool {
        Pool(UnsafeCell::new(State {
            free: [ptr::null_mut(); CLASSES],
            next: ptr::null_mut(),
            end: ptr::null_mut(),
        }))
    }
}

fn pooled(layout: Layout) -> bool {
    layout.size() <= LARGEST && layout.align() <= GRANULE
}

fn class(size: usize) -> usize {
    (size.max(1) - 1) / GRANULE
}

unsafe impl GlobalAlloc for Pool {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if !pooled(layout) {
            return System.alloc(layout);
        }
        let state = &mut *self.0.get();
        let class = class(layout.size());
        let head = state.free[class];
        if !head.is_null() {
            state.free[class] = head.cast::<*mut u8>().read();
            return head;
        }
        let size = (class + 1) * GRANULE;
        if (state.end as usize) - (state.next as usize) < size {
            let chunk = System.alloc(Layout::from_size_align_unchecked(CHUNK, GRANULE));
            if chunk.is_null() {
                return chunk;
            }
            state.next = chunk;
            state.end = chunk.add(CHUNK);
        }
        let block = state.next;
        state.next = block.add(size);
        block
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        if !pooled(layout) {
            return System.dealloc(block, layout);
        }
        let state = &mut *self.0.get();
        let class = class(layout.size());
        block.cast::<*mut u8>().write(state.free[class]);
        state.free[class] = block;
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if !pooled(layout) {
            return System.alloc_zeroed(layout);
        }
        let block = self.alloc(layout);
        if !block.is_null() {
            block.write_bytes(0, layout.size());
        }
        block
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new_layout = Layout::from_size_align_unchecked(new_size, layout.align());
        match (pooled(layout), pooled(new_layout)) {
            (false, false) => System.realloc(block, layout, new_size),
            (true, true) if class(layout.size()) == class(new_size) => block,
            _ => {
                let moved = self.alloc(new_layout);
                if !moved.is_null() {
                    ptr::copy_nonoverlapping(block, moved, layout.size().min(new_size));
                    self.dealloc(block, layout);
                }
                moved
            }
        }
    }
}
