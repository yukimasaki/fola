// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Rebuildable plugin data only. Never keep unsaved work or live resource handles here.
//! Declare a static Cache<T> with a unique log label. First use registers it for both
//! last-window-close and low-memory events. Use generation + publish for slow reads.
//! For profile-local caches use Instances<T> with a weakly registered Arc per owner.
pub(crate) use arke_core::droppable::Instances;
use parking_lot::{Mutex, MutexGuard};
use std::sync::{
    OnceLock,
    atomic::{AtomicU64, Ordering},
};

pub(crate) struct Cache<T> {
    label: &'static str,
    data: OnceLock<Local<T>>,
}

/// An owner-scoped cache. Register its Arc with Instances::new(label, Local::discard).
#[derive(Default)]
pub(crate) struct Local<T> {
    data: Mutex<T>,
    epoch: AtomicU64,
}

impl<T: Send + Default + 'static> Cache<T> {
    pub(crate) const fn new(label: &'static str) -> Self {
        Self {
            label,
            data: OnceLock::new(),
        }
    }

    fn data(&'static self) -> &'static Local<T> {
        self.data.get_or_init(|| {
            arke_core::droppable::register(self.label, move || self.data().discard());
            Local::default()
        })
    }
    pub(crate) fn lock(&'static self) -> MutexGuard<'static, T> {
        self.data().lock()
    }
    pub(crate) fn generation(&'static self) -> u64 {
        self.data().generation()
    }
    pub(crate) fn publish(&'static self, epoch: u64) -> Option<MutexGuard<'static, T>> {
        self.data().publish(epoch)
    }
}

impl<T: Default> Local<T> {
    pub(crate) fn discard(&self) {
        let old = {
            let mut cache = self.lock();
            self.epoch.fetch_add(1, Ordering::Relaxed);
            std::mem::take(&mut *cache)
        };
        drop(old);
    }
    pub(crate) fn lock(&self) -> MutexGuard<'_, T> {
        self.data.lock()
    }

    pub(crate) fn generation(&self) -> u64 {
        self.epoch.load(Ordering::Relaxed)
    }

    pub(crate) fn publish(&self, epoch: u64) -> Option<MutexGuard<'_, T>> {
        let cache = self.lock();
        (epoch == self.epoch.load(Ordering::Relaxed)).then_some(cache)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_cache_registers_once_and_rejects_late_writes() {
        static DATA: Cache<Vec<u8>> = Cache::new("test plugin cache");
        for _ in 0..2 {
            let epoch = DATA.generation();
            DATA.publish(epoch).unwrap().extend([1, 2, 3]);
            let dropped = arke_core::droppable::drop_all();
            assert_eq!(dropped.iter().filter(|n| **n == DATA.label).count(), 1);
            assert_eq!(DATA.lock().capacity(), 0);
            assert!(DATA.publish(epoch).is_none());
        }
    }
}
