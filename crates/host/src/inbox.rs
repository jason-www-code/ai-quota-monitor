//! 讀取並刪除橋接腳本寫入的收件檔。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// 取出收件檔的內容與修改時間（Unix 秒），並刪除它。沒有檔案或被占用時回傳 `None`。
///
/// 先改名再讀，讀取期間橋接腳本寫入的新資料才不會被一起刪掉。
pub fn take(path: &Path) -> Option<(String, i64)> {
    let reading = reading_path(path);
    fs::rename(path, &reading).ok()?;
    let content = fs::read(&reading);
    let modified = fs::metadata(&reading).and_then(|m| m.modified());
    let _ = fs::remove_file(&reading);
    let seen_at = modified.ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    Some((
        String::from_utf8_lossy(&content.ok()?).into_owned(),
        seen_at,
    ))
}

/// 暫存檔超過這個秒數還在，就是寫到一半被中止的。
const ABANDONED_SECS: i64 = 60;

/// 清掉收件資料夾裡被遺棄的暫存檔。這個資料夾只有本程式與橋接腳本會使用。
pub fn sweep(inbox: &Path, now: i64) {
    let Some(entries) = inbox.parent().and_then(|dir| fs::read_dir(dir).ok()) else {
        return;
    };
    for entry in entries.flatten().filter(|e| e.path() != inbox) {
        let modified = entry.metadata().and_then(|m| m.modified());
        let age = modified
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        if age.is_some_and(|t| now - t.as_secs() as i64 > ABANDONED_SECS) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn reading_path(path: &Path) -> PathBuf {
    path.with_extension("reading")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn returns_content_and_modified_time_then_deletes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("claude.json");
        fs::write(&path, "{\"a\":\"專案\"}").unwrap();
        let when = UNIX_EPOCH + Duration::from_secs(1_798_698_000);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(when)
            .unwrap();

        assert_eq!(
            take(&path),
            Some(("{\"a\":\"專案\"}".into(), 1_798_698_000))
        );
        // 內容含有專案路徑，讀完不能留下任何檔案。
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        assert_eq!(take(&path), None);
    }

    #[test]
    fn missing_file_or_folder_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(take(&dir.path().join("claude.json")), None);
        assert_eq!(
            take(&dir.path().join("no-such-folder").join("claude.json")),
            None
        );
    }

    #[test]
    fn unreadable_text_is_still_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("claude.json");
        fs::write(&path, [0xFF, 0xFE, b'x']).unwrap();
        assert!(take(&path).is_some());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn leftover_from_a_crash_does_not_block() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("claude.json");
        fs::write(&path, "first").unwrap();
        fs::rename(&path, reading_path(&path)).unwrap(); // 上次讀到一半就中斷
        fs::write(&path, "second").unwrap();
        assert_eq!(take(&path).unwrap().0, "second");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn locked_file_is_left_for_next_time() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("claude.json");
        fs::write(&path, "text").unwrap();
        let lock = fs::File::options()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert_eq!(take(&path), None);
        drop(lock);
        assert_eq!(take(&path).unwrap().0, "text");
    }
}
