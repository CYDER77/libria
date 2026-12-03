use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::ports::{DownloadList, DownloadListError, SavedDownload};

/// A list of downloads kept in memory, so use cases can be tested without
/// a database.
///
/// Clones share one list, as two runs of the app share one database file:
/// a test can hand a clone to a worker, drop the worker, and give another
/// clone to the next one.
#[derive(Debug, Clone, Default)]
pub struct FakeDownloadList {
    downloads: Arc<Mutex<Vec<SavedDownload>>>,
}

impl FakeDownloadList {
    /// A list where `downloads` are kept already, as an earlier run of the
    /// app left them.
    pub fn holding(downloads: &[SavedDownload]) -> Self {
        Self {
            downloads: Arc::new(Mutex::new(downloads.to_vec())),
        }
    }

    /// The shared list. A test that panicked while holding it leaves it as
    /// it was, which is still worth reading.
    fn lock(&self) -> MutexGuard<'_, Vec<SavedDownload>> {
        self.downloads
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl DownloadList for FakeDownloadList {
    fn load(&self) -> Result<Vec<SavedDownload>, DownloadListError> {
        Ok(self.lock().clone())
    }

    fn replace(&mut self, downloads: &[SavedDownload]) -> Result<(), DownloadListError> {
        *self.lock() = downloads.to_vec();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    // The rules every list of downloads follows, the SQLite one included.
    mod contract {
        crate::download_list_contract!(crate::fakes::FakeDownloadList::default);
    }
}
