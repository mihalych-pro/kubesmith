//! Backup copies `<name>.bak-<YYYYMMDD-HHMMSS>` next to a file.

use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::{OwnerError, keep_owner};

/// The largest number in the suffix `-N` of a backup name.
pub(super) const MAX_BACKUP_NUMBER: u32 = 100;

/// A date and a time of day in the local time of the user, to the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    year: u16,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
}

impl LocalTime {
    /// Make a time from its parts. Return `None` when a part is out of range.
    /// The year is from 0 to 9999, so that it has four digits.
    pub fn new(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> Option<Self> {
        let valid = year <= 9999
            && (1..=12).contains(&month)
            && day >= 1
            && day <= days_in_month(year, month)
            && hour < 24
            && minute < 60
            && second < 60;
        valid.then_some(Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
        })
    }

    /// Make a local time from `time` and the offset of the local time zone from UTC in seconds.
    /// Return `None` when the result is outside the years 0 to 9999.
    pub fn from_system_time(time: SystemTime, utc_offset_seconds: i32) -> Option<Self> {
        let seconds = unix_seconds(time)?.checked_add(i64::from(utc_offset_seconds))?;
        let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
        let second_of_day = seconds.rem_euclid(86_400);
        Self::new(
            u16::try_from(year).ok()?,
            month,
            day,
            (second_of_day / 3_600) as u8,
            (second_of_day % 3_600 / 60) as u8,
            (second_of_day % 60) as u8,
        )
    }

    /// Return the time as `YYYYMMDD-HHMMSS`.
    fn stamp(&self) -> String {
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

/// Return the number of days in `month` of `year` in the Gregorian calendar.
fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        _ => 0,
    }
}

/// Return the whole seconds from the Unix epoch to `time`, rounded down.
fn unix_seconds(time: SystemTime) -> Option<i64> {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).ok(),
        Err(error) => {
            let before = error.duration();
            let whole = i64::try_from(before.as_secs()).ok()?;
            let partial = i64::from(before.subsec_nanos() > 0);
            Some(-whole - partial)
        }
    }
}

/// Return the year, month and day of the day `days` after 1970-01-01.
/// The algorithm is `civil_from_days` by Howard Hinnant.
fn civil_from_days(days: i64) -> (i64, u8, u8) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_from_march + 2) / 5 + 1) as u8;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    } as u8;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// An error of [`backup`].
#[derive(Debug)]
pub enum BackupError {
    /// The source is not a regular file.
    NotRegularFile { path: PathBuf },
    /// All names up to the suffix `-100` exist. `path` is the name without a suffix.
    NoFreeName { path: PathBuf },
    /// The copy cannot get the owner or the group of the file at `path`. The
    /// backup continues without them only when the file belongs to the user and
    /// the group bits of its mode give no access that other users do not have.
    OwnerNotKept { path: PathBuf },
    /// An IO error on `path`, the source or the backup.
    Io { path: PathBuf, source: io::Error },
}

impl BackupError {
    /// Return the path of the error.
    pub fn path(&self) -> &Path {
        match self {
            Self::NotRegularFile { path }
            | Self::NoFreeName { path }
            | Self::OwnerNotKept { path }
            | Self::Io { path, .. } => path,
        }
    }
}

impl fmt::Display for BackupError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path().display();
        match self {
            Self::NotRegularFile { .. } => write!(formatter, "path {path} is not a regular file"),
            Self::NoFreeName { .. } => write!(
                formatter,
                "backup {path} and its numbered names up to -{MAX_BACKUP_NUMBER} exist"
            ),
            Self::OwnerNotKept { .. } => write!(
                formatter,
                "cannot give the backup of file {path} its owner and group, and without them other users get other access"
            ),
            Self::Io { source, .. } => write!(formatter, "cannot back up through {path}: {source}"),
        }
    }
}

impl std::error::Error for BackupError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Copy the file at `path` to `<name>.bak-<YYYYMMDD-HHMMSS>` in the same folder and return the new path.
///
/// `now` gives the time in the name. When the name exists, the copy gets the
/// suffix `-2`, `-3` and so on, so no file is overwritten. The copy has the
/// owner and the permissions of the file (see [`BackupError::OwnerNotKept`]). For a symlink, the copy holds the
/// content of the target and goes next to the link.
pub fn backup(path: &Path, now: LocalTime) -> Result<PathBuf, BackupError> {
    backup_from(path, path, now)
}

/// Copy `source_path` with the backup name of `path`.
pub(super) fn backup_from(
    source_path: &Path,
    path: &Path,
    now: LocalTime,
) -> Result<PathBuf, BackupError> {
    let source_error = |source| BackupError::Io {
        path: path.to_path_buf(),
        source,
    };

    // The check comes before the open, because an open of a pipe waits for a writer.
    if !fs::metadata(source_path).map_err(source_error)?.is_file() {
        return Err(BackupError::NotRegularFile {
            path: path.to_path_buf(),
        });
    }
    let original = File::open(source_path).map_err(source_error)?;
    let metadata = original.metadata().map_err(source_error)?;

    let base = backup_base(path, now);
    let (backup_path, copy) = create_free(&base)?;
    if let Err(error) = fill_copy(&original, &copy, &metadata) {
        drop(copy);
        // The partial copy has no value. A failed removal leaves it for the user.
        let _ = fs::remove_file(&backup_path);
        return Err(match error {
            OwnerError::NotKept => BackupError::OwnerNotKept {
                path: path.to_path_buf(),
            },
            OwnerError::Io(source) => BackupError::Io {
                path: backup_path,
                source,
            },
        });
    }
    Ok(backup_path)
}

/// Resolve the naming parent without following the final file name.
pub(super) fn backup_location(path: &Path) -> Result<PathBuf, BackupError> {
    let io_error = |source| BackupError::Io {
        path: path.to_path_buf(),
        source,
    };
    let name = path.file_name().ok_or_else(|| {
        io_error(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the backup naming path has no file name",
        ))
    })?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok(fs::canonicalize(parent).map_err(io_error)?.join(name))
}

/// Copy the content of `original` to `copy`, give it the owner and the
/// permissions of `metadata`, and flush it to the disk.
fn fill_copy(mut original: &File, mut copy: &File, metadata: &Metadata) -> Result<(), OwnerError> {
    io::copy(&mut original, &mut copy).map_err(OwnerError::Io)?;
    keep_owner(copy, metadata)?;
    copy.set_permissions(metadata.permissions())
        .and_then(|()| copy.sync_all())
        .map_err(OwnerError::Io)
}

/// Return the backup name without a number: `<path>.bak-<stamp>`.
pub(super) fn backup_base(path: &Path, now: LocalTime) -> PathBuf {
    let mut name = OsString::from(path.as_os_str());
    name.push(".bak-");
    name.push(now.stamp());
    PathBuf::from(name)
}

/// Return `base` for the first try and `<base>-<number>` for the next ones.
pub(super) fn numbered(base: &Path, number: u32) -> PathBuf {
    if number == 1 {
        return base.to_path_buf();
    }
    let mut name = OsString::from(base.as_os_str());
    name.push(format!("-{number}"));
    PathBuf::from(name)
}

/// Create the first name from `base` that does not exist, with exclusive create.
fn create_free(base: &Path) -> Result<(PathBuf, File), BackupError> {
    for number in 1..=MAX_BACKUP_NUMBER {
        let candidate = numbered(base, number);
        match open_new(&candidate) {
            Ok(file) => return Ok((candidate, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(source) => {
                return Err(BackupError::Io {
                    path: candidate,
                    source,
                });
            }
        }
    }
    Err(BackupError::NoFreeName {
        path: base.to_path_buf(),
    })
}

/// Create a new file at `path`. On Unix only the owner can read it until the copy gets its permissions.
fn open_new(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const CONFIG: &str = "apiVersion: v1\nkind: Config\n";

    fn time() -> LocalTime {
        LocalTime::new(2026, 12, 8, 14, 30, 5).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn pinned_backup_source_is_independent_of_the_logical_link() {
        let folder = tempfile::tempdir().unwrap();
        let expected = folder.path().join("expected");
        let other = folder.path().join("other");
        let logical = folder.path().join("logical");
        fs::write(&expected, "kind: Config\nusers: []\n").unwrap();
        fs::write(&other, "kind: Config\nclusters: []\n").unwrap();
        std::os::unix::fs::symlink(&other, &logical).unwrap();

        let copy = backup_from(&expected, &logical, time()).unwrap();

        assert_eq!(copy, folder.path().join("logical.bak-20261208-143005"));
        assert_eq!(
            fs::read_to_string(&copy).unwrap(),
            fs::read_to_string(&expected).unwrap()
        );
        assert_ne!(
            fs::read_to_string(&copy).unwrap(),
            fs::read_to_string(&logical).unwrap()
        );
        assert!(fs::symlink_metadata(&copy).unwrap().is_file());
        assert_eq!(fs::read_link(&logical).unwrap(), other);
    }

    #[test]
    fn stamp_has_fixed_width_digits() {
        assert_eq!(time().stamp(), "20261208-143005");
        assert_eq!(
            LocalTime::new(7, 1, 2, 3, 4, 5).unwrap().stamp(),
            "00070102-030405"
        );
    }

    #[test]
    fn new_refuses_parts_out_of_range() {
        assert!(LocalTime::new(2024, 2, 29, 0, 0, 0).is_some());
        assert!(LocalTime::new(2000, 2, 29, 0, 0, 0).is_some());
        assert!(LocalTime::new(1900, 2, 29, 0, 0, 0).is_none());
        assert!(LocalTime::new(2026, 2, 29, 0, 0, 0).is_none());
        assert!(LocalTime::new(2026, 4, 31, 0, 0, 0).is_none());
        assert!(LocalTime::new(2026, 13, 1, 0, 0, 0).is_none());
        assert!(LocalTime::new(2026, 0, 1, 0, 0, 0).is_none());
        assert!(LocalTime::new(2026, 1, 0, 0, 0, 0).is_none());
        assert!(LocalTime::new(2026, 1, 1, 24, 0, 0).is_none());
        assert!(LocalTime::new(2026, 1, 1, 0, 60, 0).is_none());
        assert!(LocalTime::new(2026, 1, 1, 0, 0, 60).is_none());
        assert!(LocalTime::new(10_000, 1, 1, 0, 0, 0).is_none());
    }

    #[test]
    fn system_time_converts_with_the_offset() {
        let at = |seconds| UNIX_EPOCH + Duration::from_secs(seconds);

        assert_eq!(
            LocalTime::from_system_time(UNIX_EPOCH, 0),
            LocalTime::new(1970, 1, 1, 0, 0, 0)
        );
        assert_eq!(
            LocalTime::from_system_time(at(1_796_740_205), 0),
            LocalTime::new(2026, 12, 8, 14, 30, 5)
        );
        assert_eq!(
            LocalTime::from_system_time(at(1_796_740_205), 3 * 3_600),
            LocalTime::new(2026, 12, 8, 17, 30, 5)
        );
        assert_eq!(
            LocalTime::from_system_time(at(1_796_740_205), -15 * 3_600),
            LocalTime::new(2026, 12, 7, 23, 30, 5)
        );
        assert_eq!(
            LocalTime::from_system_time(at(951_868_799), 0),
            LocalTime::new(2000, 2, 29, 23, 59, 59)
        );
    }

    #[test]
    fn time_before_the_epoch_rounds_down() {
        let before = UNIX_EPOCH - Duration::from_millis(500);

        assert_eq!(
            LocalTime::from_system_time(before, 0),
            LocalTime::new(1969, 12, 31, 23, 59, 59)
        );
    }

    #[test]
    fn backup_copies_content_next_to_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::write(&path, CONFIG).unwrap();

        let copy = backup(&path, time()).unwrap();

        assert_eq!(copy, folder.path().join("config.bak-20261208-143005"));
        assert_eq!(fs::read_to_string(&copy).unwrap(), CONFIG);
        assert_eq!(fs::read_to_string(&path).unwrap(), CONFIG);
    }

    #[cfg(unix)]
    #[test]
    fn backup_keeps_the_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::write(&path, CONFIG).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();

        let copy = backup(&path, time()).unwrap();

        let mode = fs::metadata(&copy).unwrap().permissions().mode();
        assert_eq!(mode & 0o7777, 0o640);
    }

    #[test]
    fn backups_in_one_second_get_numbered_names() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::write(&path, "first\n").unwrap();
        let first = backup(&path, time()).unwrap();
        fs::write(&path, "second\n").unwrap();
        let second = backup(&path, time()).unwrap();
        let third = backup(&path, time()).unwrap();

        assert_eq!(second, folder.path().join("config.bak-20261208-143005-2"));
        assert_eq!(third, folder.path().join("config.bak-20261208-143005-3"));
        assert_eq!(fs::read_to_string(&first).unwrap(), "first\n");
        assert_eq!(fs::read_to_string(&second).unwrap(), "second\n");
    }

    #[test]
    fn all_names_taken_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::write(&path, CONFIG).unwrap();
        let base = backup_base(&path, time());
        for number in 1..=MAX_BACKUP_NUMBER {
            fs::write(numbered(&base, number), "").unwrap();
        }

        let error = backup(&path, time()).unwrap_err();

        assert!(
            matches!(&error, BackupError::NoFreeName { path: p } if *p == base),
            "{error:?}"
        );
    }

    #[test]
    fn missing_source_is_an_io_error_with_its_path() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("missing");

        let error = backup(&path, time()).unwrap_err();

        assert!(
            matches!(&error, BackupError::Io { path: p, source } if *p == path && source.kind() == io::ErrorKind::NotFound),
            "{error:?}"
        );
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn refused_owner_change_is_accepted_for_a_backup_when_the_group_gives_no_extra_access() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::write(&path, CONFIG).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let _refused = crate::files::owner_change_hook::refuse();

        let copy = backup(&path, time()).unwrap();

        assert_eq!(fs::read_to_string(&copy).unwrap(), CONFIG);
    }

    #[cfg(unix)]
    #[test]
    fn refused_owner_change_fails_the_backup_and_removes_the_copy() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::write(&path, CONFIG).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let _refused = crate::files::owner_change_hook::refuse();

        let error = backup(&path, time()).unwrap_err();

        assert!(
            matches!(&error, BackupError::OwnerNotKept { path: p } if *p == path),
            "{error:?}"
        );
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
        assert_eq!(fs::read_to_string(&path).unwrap(), CONFIG);
    }

    #[cfg(unix)]
    #[test]
    fn pipe_is_not_backed_up_and_waits_for_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        if !crate::files::make_fifo(&path) {
            eprintln!("skip: the program mkfifo is missing");
            return;
        }

        let error = backup(&path, time()).unwrap_err();

        assert!(
            matches!(&error, BackupError::NotRegularFile { path: p } if *p == path),
            "{error:?}"
        );
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn folder_is_not_backed_up() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config");
        fs::create_dir(&path).unwrap();

        let error = backup(&path, time()).unwrap_err();

        assert!(
            matches!(&error, BackupError::NotRegularFile { path: p } if *p == path),
            "{error:?}"
        );
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn backup_of_a_symlink_copies_the_target_next_to_the_link() {
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("real-config");
        let link = folder.path().join("config");
        fs::write(&target, CONFIG).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();

        let copy = backup(&link, time()).unwrap();

        assert_eq!(copy, folder.path().join("config.bak-20261208-143005"));
        assert!(fs::symlink_metadata(&copy).unwrap().is_file());
        assert_eq!(fs::read_to_string(&copy).unwrap(), CONFIG);
    }
}
