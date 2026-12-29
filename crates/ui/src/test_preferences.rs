// Copyright (C) 2026 Isark contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Each GPUI test runs its UI on a separate thread. Keep the same load/swap
//! interface as the production atomics without sharing a process-wide layout.
use std::cell::Cell;
use std::sync::atomic::Ordering;
use std::thread::LocalKey;

/// Test-only counterpart to layout values read by UI code without an App handle.
pub trait LocalPreference<T: Copy> {
    /// Read the current test thread’s preference.
    fn load(&'static self, order: Ordering) -> T;
    /// Write the value for this test only.
    fn store(&'static self, value: T, order: Ordering);
    /// Replace the preference and return its previous value.
    fn swap(&'static self, value: T, order: Ordering) -> T;
}

impl<T: Copy + 'static> LocalPreference<T> for LocalKey<Cell<T>> {
    fn load(&'static self, _: Ordering) -> T {
        self.get()
    }

    fn store(&'static self, value: T, _: Ordering) {
        self.set(value);
    }

    fn swap(&'static self, value: T, _: Ordering) -> T {
        self.replace(value)
    }
}
