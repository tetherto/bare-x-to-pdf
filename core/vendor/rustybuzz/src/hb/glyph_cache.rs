use core::sync::atomic::{AtomicU64, Ordering};

static NEXT_FACE: AtomicU64 = AtomicU64::new(1);

pub(crate) const NOMINAL_GLYPHS: usize = 0;

pub(crate) fn next_face_id() -> u64 {
    NEXT_FACE.fetch_add(1, Ordering::Relaxed)
}

#[cfg(feature = "std")]
mod slots {
    use core::cell::Cell;

    const SLOTS: usize = 2048;

    #[derive(Clone, Copy)]
    struct Slot {
        face: u64,
        table: usize,
        key: u32,
        value: u64,
    }

    const EMPTY: Slot = Slot {
        face: 0,
        table: 0,
        key: 0,
        value: 0,
    };

    std::thread_local! {
        static CACHE: [Cell<Slot>; SLOTS] = const { [const { Cell::new(EMPTY) }; SLOTS] };
    }

    #[inline]
    pub(crate) fn cached(face: u64, table: usize, key: u32, compute: impl FnOnce() -> u64) -> u64 {
        let mixed = (face ^ table as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ u64::from(key).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
        let index = (mixed >> 40) as usize & (SLOTS - 1);
        CACHE.with(|cache| {
            let slot = cache[index].get();
            if slot.face == face && slot.table == table && slot.key == key {
                return slot.value;
            }
            let value = compute();
            cache[index].set(Slot {
                face,
                table,
                key,
                value,
            });
            value
        })
    }
}

#[cfg(feature = "std")]
pub(crate) use slots::cached;

#[cfg(not(feature = "std"))]
#[inline]
pub(crate) fn cached(_face: u64, _table: usize, _key: u32, compute: impl FnOnce() -> u64) -> u64 {
    compute()
}
