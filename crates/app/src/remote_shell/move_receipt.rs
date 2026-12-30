// Copyright (C) 2026 Flutto contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Proof of which paths were actually transferred. Never recursively delete a
//! source tree based on a fresh listing: it can contain new, uncopied files.
use super::{Entry, EntryKind, HashMap, RemoteError, RemoteUrl, Remotes, SystemTime, TransferSink};
use std::sync::Arc;

#[derive(Clone, Debug)]
struct Original {
    url: RemoteUrl,
    kind: EntryKind,
    size: u64,
    modified: Option<SystemTime>,
    device_object: Option<Arc<String>>,
}

impl Original {
    fn check(&self, now: &Entry) -> Result<(), RemoteError> {
        if self.kind != now.kind
            || self.device_object != now.device_object
            || (self.kind != EntryKind::Dir
                && (self.size != now.size || self.modified != now.modified))
        {
            return Err(RemoteError::Exists);
        }
        if self.kind == EntryKind::File && self.device_object.is_none() && self.modified.is_none() {
            // With neither an ID nor a timestamp, size alone cannot identify the original.
            return Err(RemoteError::Unsupported);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct MoveReceipt {
    // Parents precede their descendants. Files and empty directories are removed in reverse.
    entries: Vec<Original>,
}

impl MoveReceipt {
    pub(super) fn record(&mut self, url: &RemoteUrl, entry: &Entry) {
        self.entries.push(Original {
            url: url.clone(),
            kind: entry.kind,
            size: entry.size,
            modified: entry.modified,
            device_object: entry.device_object.clone(),
        });
    }

    pub(super) fn finish(
        &self,
        remotes: &Remotes,
        sink: &dyn TransferSink,
    ) -> Result<(), super::ShellError> {
        match self.retire(remotes, sink) {
            Ok(()) => Ok(()),
            Err(RemoteError::Exists | RemoteError::Unsupported | RemoteError::Incomplete) => {
                Err(super::ShellError::MoveSourceKept)
            }
            Err(e) => Err(e.into()),
        }
    }

    pub(crate) fn retire(
        &self,
        remotes: &Remotes,
        sink: &dyn TransferSink,
    ) -> Result<(), RemoteError> {
        // Compare each folder listing once. A WPD stat for every child would
        // enumerate its entire parent for each file. No file data is reread.
        if sink.cancelled() {
            return Err(RemoteError::Cancelled);
        }
        let root = self.entries.first().ok_or(RemoteError::Incomplete)?;
        if root.kind == EntryKind::Dir && root.url.scheme.is_dav() {
            // WebDAV DELETE cannot be restricted to an empty collection.
            return Err(RemoteError::Unsupported);
        }
        root.check(&remotes.stat(&root.url)?)?;
        let mut pending: HashMap<_, _> = self.entries.iter().skip(1).map(|o| (&o.url, o)).collect();
        if pending.len() + 1 != self.entries.len() || pending.contains_key(&root.url) {
            return Err(RemoteError::Incomplete);
        }
        for original in &self.entries {
            if sink.cancelled() {
                return Err(RemoteError::Cancelled);
            }
            if original.kind == EntryKind::Dir {
                for child in remotes.list(&original.url)? {
                    let url = original.url.join(&child.name);
                    pending
                        .remove(&url)
                        .ok_or(RemoteError::Exists)?
                        .check(&child)?;
                }
            }
        }
        if !pending.is_empty() {
            return Err(RemoteError::Incomplete);
        }
        for original in self.entries.iter().rev() {
            remotes.remove_moved(
                &original.url,
                original.kind,
                original.size,
                original.modified,
                original.device_object.as_deref().map(String::as_str),
                sink,
            )?;
        }
        Ok(())
    }
}
