#![allow(unsafe_code)]

use std::io;
use std::path::{Path, PathBuf};

use objc2_foundation::{
    NSData, NSError, NSFileManager, NSFileManagerItemReplacementOptions, NSSearchPathDirectory,
    NSSearchPathDomainMask, NSURL, NSURLBookmarkCreationOptions, NSURLBookmarkResolutionOptions,
};

/// A new folder on the disk of `near`, for a file that will replace it.
pub fn temporary_folder(near: &Path) -> Option<PathBuf> {
    let near = NSURL::from_file_path(near)?;
    let folder = NSFileManager::defaultManager()
        .URLForDirectory_inDomain_appropriateForURL_create_error(
            NSSearchPathDirectory::ItemReplacementDirectory,
            NSSearchPathDomainMask::UserDomainMask,
            Some(&near),
            true,
        );
    folder.ok()?.to_file_path()
}

fn failed(error: &NSError) -> io::Error {
    io::Error::other(error.localizedDescription().to_string())
}

/// Puts `part` in place of `path`, by the way that the sandbox has for it.
pub fn replace(part: &Path, path: &Path) -> io::Result<()> {
    let unusable = || io::Error::from(io::ErrorKind::InvalidFilename);
    let part = NSURL::from_file_path(part).ok_or_else(unusable)?;
    let path = NSURL::from_file_path(path).ok_or_else(unusable)?;
    NSFileManager::defaultManager()
        .replaceItemAtURL_withItemAtURL_backupItemName_options_resultingItemURL_error(
            &path,
            &part,
            None,
            NSFileManagerItemReplacementOptions::empty(),
            None,
        )
        .map_err(|error| failed(&error))
}

/// What opens `folder` again after a restart, to be given to [`unlock`]. `None` when the app is not in the
/// sandbox and so needs nothing, or may not open the folder itself.
pub fn remember(folder: &Path) -> Option<Vec<u8>> {
    if !crate::is_sandboxed() {
        return None;
    }
    let folder = NSURL::from_directory_path(folder)?;
    let bookmark = folder
        .bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
            NSURLBookmarkCreationOptions::WithSecurityScope,
            None,
            None,
        );
    Some(bookmark.ok()?.to_vec())
}

/// Opens the folder that [`remember`] was called for, until the app quits. Whether that worked.
pub fn unlock(kept: &[u8]) -> bool {
    let kept = NSData::with_bytes(kept);
    let options = NSURLBookmarkResolutionOptions::WithSecurityScope
        | NSURLBookmarkResolutionOptions::WithoutUI
        | NSURLBookmarkResolutionOptions::WithoutMounting;
    // SAFETY: the pointer for "is stale" may be null.
    let folder = unsafe {
        NSURL::URLByResolvingBookmarkData_options_relativeToURL_bookmarkDataIsStale_error(
            &kept,
            options,
            None,
            std::ptr::null_mut(),
        )
    };
    // SAFETY: there is no matching stop on purpose. A folder from a dialog stays open until the app quits as well,
    // and jobs may still read this one after its project was closed.
    folder.is_ok_and(|folder| unsafe { folder.startAccessingSecurityScopedResource() })
}
