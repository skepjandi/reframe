//! Folders that the user chose once and that have to open again after a restart. The App Sandbox of macOS
//! forgets them when the app quits, and gives them back for a key (`reframe_access::remember`). The keys are
//! in the settings folder; nothing is written where they are not needed.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const FILE: &str = "folders.json";
/// Recent projects and folders of the library, with room to spare.
const MAX_KEPT: usize = 60;
const MAX_FILE_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    folder: PathBuf,
    /// In hexadecimal.
    key: String,
}

fn load(settings: &Path) -> Vec<Kept> {
    let file = settings.join(FILE);
    let small = fs::metadata(&file).is_ok_and(|meta| meta.len() <= MAX_FILE_BYTES);
    let text = small.then(|| fs::read_to_string(&file).ok()).flatten();
    text.and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn hex(key: &[u8]) -> String {
    key.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn bytes(hex: &str) -> Option<Vec<u8>> {
    let digit = |digit: u8| char::from(digit).to_digit(16);
    let pairs = hex.as_bytes().chunks(2).map(|pair| match pair {
        [high, low] => u8::try_from(digit(*high)? * 16 + digit(*low)?).ok(),
        _ => None,
    });
    pairs.collect()
}

fn put(settings: &Path, folder: &Path, key: &[u8]) -> std::io::Result<()> {
    let mut kept = load(settings);
    kept.retain(|known| known.folder != folder);
    kept.insert(
        0,
        Kept {
            folder: folder.to_owned(),
            key: hex(key),
        },
    );
    kept.truncate(MAX_KEPT);
    fs::create_dir_all(settings)?;
    reframe_access::write(&settings.join(FILE), serde_json::to_string_pretty(&kept)?)
}

/// Keeps the key of a folder that is open now. Without one it has to be chosen again, which is all that is lost.
pub fn keep(settings: &Path, folder: &Path) {
    if let Some(key) = reframe_access::remember(folder) {
        let _ = put(settings, folder, &key);
    }
}

/// Opens the folder with its key, when it needs one and there is one.
pub fn open(settings: &Path, folder: &Path) {
    if !reframe_access::is_sandboxed() || fs::read_dir(folder).is_ok() {
        return;
    }
    let kept = load(settings).into_iter();
    let key = kept
        .filter(|known| known.folder == folder)
        .find_map(|known| bytes(&known.key));
    if let Some(key) = key {
        reframe_access::unlock(&key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_come_back_as_they_were_and_the_newest_stay() {
        let dir = tempfile::tempdir().expect("tempdir");
        let key: Vec<u8> = (0..=255).collect();
        for number in 0..MAX_KEPT + 5 {
            put(dir.path(), Path::new(&format!("/p{number}")), &key).expect("written");
        }
        put(dir.path(), Path::new("/p20"), &[1]).expect("written");
        let kept = load(dir.path());
        assert_eq!(kept.len(), MAX_KEPT);
        assert_eq!(kept[0].folder, Path::new("/p20"));
        assert_eq!(bytes(&kept[0].key), Some(vec![1]));
        assert_eq!(bytes(&kept[1].key), Some(key));
        fs::write(dir.path().join(FILE), "[{").expect("written");
        assert!(load(dir.path()).is_empty());
        assert_eq!(bytes("abc"), None);
        assert_eq!(bytes("zz"), None);
    }

    #[test]
    fn nothing_is_written_outside_of_the_sandbox() {
        let dir = tempfile::tempdir().expect("tempdir");
        keep(dir.path(), dir.path());
        assert!(!dir.path().join(FILE).exists());
    }
}
