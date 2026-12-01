use crate::error::Error;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Default)]
pub struct Cancel {
    requested: AtomicBool,
}

impl Cancel {
    pub const fn new() -> Self {
        Cancel {
            requested: AtomicBool::new(false),
        }
    }

    pub fn request(&self) {
        self.requested.store(true, Ordering::Release);
    }

    pub fn is_requested(&self) -> bool {
        self.requested.load(Ordering::Acquire)
    }

    pub fn check(&self) -> Result<(), Error> {
        if self.is_requested() {
            Err(Error::cancelled())
        } else {
            Ok(())
        }
    }
}

pub static NEVER: Cancel = Cancel::new();
