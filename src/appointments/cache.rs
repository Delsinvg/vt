use std::fs::{self, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;
use std::process;
use std::time::{Duration, SystemTime};

use crate::config::CalendarSource;

const SECONDS_PER_MINUTE: u64 = 60;
const ONLY_ME_FOLDER: u32 = 0o700;
const ONLY_ME_FILE: u32 = 0o600;

pub struct Cache {
    folder: PathBuf,
    keep_for: Duration,
}

pub struct Kept {
    pub ics: String,
    pub saved: SystemTime,
}

impl Cache {
    pub fn new(folder: PathBuf, minutes: u32) -> Self {
        Self {
            folder,
            keep_for: Duration::from_secs(u64::from(minutes) * SECONDS_PER_MINUTE),
        }
    }

    pub fn last_known(&self, source: &CalendarSource) -> Option<Kept> {
        let file = self.file_for(source);
        Some(Kept {
            ics: fs::read_to_string(&file).ok()?,
            saved: fs::metadata(&file).ok()?.modified().ok()?,
        })
    }

    pub fn is_fresh(&self, kept: &Kept, now: SystemTime) -> bool {
        now.duration_since(kept.saved)
            .is_ok_and(|age| age < self.keep_for)
    }

    pub fn keep(&self, source: &CalendarSource, ics: &str) -> std::io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        fs::set_permissions(&self.folder, fs::Permissions::from_mode(ONLY_ME_FOLDER))?;
        let file = self.file_for(source);
        let unfinished = file.with_extension(format!("{}.part", process::id()));
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(ONLY_ME_FILE)
            .open(&unfinished)?
            .write_all(ics.as_bytes())?;
        fs::rename(unfinished, file)
    }

    fn file_for(&self, source: &CalendarSource) -> PathBuf {
        let name: String = source
            .name
            .chars()
            .map(|character| {
                if character.is_alphanumeric() || character == '-' {
                    character
                } else {
                    '_'
                }
            })
            .collect();
        let mut hasher = DefaultHasher::new();
        source.url.hash(&mut hasher);
        self.folder
            .join(format!("{name}-{:016x}.ics", hasher.finish()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn source(name: &str, url: &str) -> CalendarSource {
        CalendarSource {
            name: name.to_string(),
            url: url.to_string(),
        }
    }

    fn minutes(count: u64) -> Duration {
        Duration::from_secs(count * SECONDS_PER_MINUTE)
    }

    #[test]
    fn knows_nothing_before_it_kept_anything() {
        let directory = TempDir::new().unwrap();
        let cache = Cache::new(directory.path().join("vt"), 15);

        assert!(
            cache
                .last_known(&source("werk", "https://example.com/werk.ics"))
                .is_none()
        );
    }

    #[test]
    fn gives_back_what_it_kept_and_is_fresh_for_the_configured_minutes() {
        let directory = TempDir::new().unwrap();
        let cache = Cache::new(directory.path().join("vt"), 15);
        let werk = source("werk", "https://example.com/werk.ics");

        cache.keep(&werk, "BEGIN:VCALENDAR").unwrap();
        let kept = cache.last_known(&werk).unwrap();

        assert_eq!(kept.ics, "BEGIN:VCALENDAR");
        assert!(cache.is_fresh(&kept, kept.saved + minutes(14)));
        assert!(!cache.is_fresh(&kept, kept.saved + minutes(15)));
    }

    #[test]
    fn says_so_when_it_cannot_keep_a_calendar() {
        let directory = TempDir::new().unwrap();
        let blocked = directory.path().join("not-a-folder");
        fs::write(&blocked, "").unwrap();
        let cache = Cache::new(blocked, 15);

        assert!(
            cache
                .keep(&source("werk", "https://example.com/werk.ics"), "ics")
                .is_err()
        );
    }

    #[test]
    fn is_never_fresh_when_kept_for_zero_minutes() {
        let directory = TempDir::new().unwrap();
        let cache = Cache::new(directory.path().join("vt"), 0);
        let werk = source("werk", "https://example.com/werk.ics");

        cache.keep(&werk, "BEGIN:VCALENDAR").unwrap();
        let kept = cache.last_known(&werk).unwrap();

        assert!(!cache.is_fresh(&kept, kept.saved));
    }

    #[test]
    fn a_new_link_for_the_same_calendar_starts_without_a_cache() {
        let directory = TempDir::new().unwrap();
        let cache = Cache::new(directory.path().join("vt"), 15);

        cache
            .keep(&source("werk", "https://example.com/old.ics"), "old")
            .unwrap();

        assert!(
            cache
                .last_known(&source("werk", "https://example.com/new.ics"))
                .is_none()
        );
    }

    #[test]
    fn only_the_owner_can_read_what_it_keeps() {
        let directory = TempDir::new().unwrap();
        let folder = directory.path().join("vt");
        let cache = Cache::new(folder.clone(), 15);
        let werk = source("werk / privé", "https://example.com/werk.ics");

        cache.keep(&werk, "BEGIN:VCALENDAR").unwrap();

        let file = cache.file_for(&werk);
        assert!(
            file.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("werk___privé-")
        );
        assert!(!file.to_string_lossy().contains("example.com"));
        assert_eq!(
            fs::metadata(&folder).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    }
}
