//! Times and the validity status that tokens and certificates share.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The default "expires soon" window for certificates: 30 days.
pub const CERTIFICATE_SOON: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// The default "expires soon" window for tokens: 10 minutes.
pub const TOKEN_SOON: Duration = Duration::from_secs(10 * 60);

/// A time in whole seconds since the Unix epoch. A negative value is before the epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UnixTime(pub i64);

impl UnixTime {
    /// Return the signed number of seconds from `now` to this time.
    ///
    /// The value is negative when this time is before `now`. It saturates at the limits of `i64`.
    pub fn seconds_from(self, now: UnixTime) -> i64 {
        self.0.saturating_sub(now.0)
    }
}

impl From<SystemTime> for UnixTime {
    /// Convert a system time. Fractions of a second are dropped toward the epoch.
    fn from(time: SystemTime) -> Self {
        match time.duration_since(UNIX_EPOCH) {
            Ok(after) => UnixTime(i64::try_from(after.as_secs()).unwrap_or(i64::MAX)),
            Err(before) => UnixTime(
                i64::try_from(before.duration().as_secs())
                    .map(i64::wrapping_neg)
                    .unwrap_or(i64::MIN),
            ),
        }
    }
}

/// The validity status of a token or a certificate at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Validity {
    /// The time is before the start of the validity.
    NotYetValid,
    /// The time is inside the validity, and the end is not inside the "expires soon" window.
    Valid,
    /// The time is inside the validity, and the end is inside the "expires soon" window.
    ExpiresSoon,
    /// The time is after the end of the validity.
    Expired,
    /// There is no end of the validity. Only tokens give this status.
    NoExpiry,
}

impl Validity {
    /// Return the status at `now` for a validity from `not_before` to `not_after`.
    ///
    /// The checks apply in this order: not yet valid, expired, expires soon, valid.
    /// The end time itself is still inside the validity, as Go `crypto/x509` compares with "after".
    /// The end is inside the "expires soon" window when it is at most `soon` after `now`.
    /// Without an end, the status is [`Validity::NoExpiry`] unless the start is after `now`.
    pub fn at(
        now: UnixTime,
        soon: Duration,
        not_before: Option<UnixTime>,
        not_after: Option<UnixTime>,
    ) -> Validity {
        if not_before.is_some_and(|start| now < start) {
            return Validity::NotYetValid;
        }
        let Some(end) = not_after else {
            return Validity::NoExpiry;
        };
        if now > end {
            return Validity::Expired;
        }
        let window = i64::try_from(soon.as_secs()).unwrap_or(i64::MAX);
        if end.seconds_from(now) <= window {
            Validity::ExpiresSoon
        } else {
            Validity::Valid
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: UnixTime = UnixTime(1_000);
    const END: UnixTime = UnixTime(10_000);
    const WINDOW: Duration = Duration::from_secs(900);

    fn status(now: i64) -> Validity {
        Validity::at(UnixTime(now), WINDOW, Some(START), Some(END))
    }

    #[test]
    fn before_the_start_is_not_yet_valid() {
        assert_eq!(status(999), Validity::NotYetValid);
    }

    #[test]
    fn the_start_itself_is_valid() {
        assert_eq!(status(1_000), Validity::Valid);
    }

    #[test]
    fn inside_the_validity_and_outside_the_window_is_valid() {
        assert_eq!(status(9_099), Validity::Valid);
    }

    #[test]
    fn the_end_at_the_window_limit_expires_soon() {
        assert_eq!(status(9_100), Validity::ExpiresSoon);
    }

    #[test]
    fn the_end_itself_expires_soon_and_is_not_expired() {
        assert_eq!(status(10_000), Validity::ExpiresSoon);
    }

    #[test]
    fn after_the_end_is_expired() {
        assert_eq!(status(10_001), Validity::Expired);
    }

    #[test]
    fn not_yet_valid_comes_before_expired() {
        let inverted = Validity::at(
            UnixTime(50),
            WINDOW,
            Some(UnixTime(100)),
            Some(UnixTime(10)),
        );
        assert_eq!(inverted, Validity::NotYetValid);
    }

    #[test]
    fn no_end_gives_no_expiry() {
        assert_eq!(
            Validity::at(UnixTime(5), WINDOW, None, None),
            Validity::NoExpiry
        );
        assert_eq!(
            Validity::at(UnixTime(5), WINDOW, Some(UnixTime(1)), None),
            Validity::NoExpiry
        );
    }

    #[test]
    fn no_end_and_a_later_start_is_not_yet_valid() {
        assert_eq!(
            Validity::at(UnixTime(5), WINDOW, Some(UnixTime(6)), None),
            Validity::NotYetValid
        );
    }

    #[test]
    fn a_zero_window_marks_only_the_end_itself() {
        let zero = Duration::ZERO;
        assert_eq!(
            Validity::at(UnixTime(9_999), zero, None, Some(END)),
            Validity::Valid
        );
        assert_eq!(
            Validity::at(UnixTime(10_000), zero, None, Some(END)),
            Validity::ExpiresSoon
        );
    }

    #[test]
    fn a_huge_window_does_not_overflow() {
        let huge = Duration::from_secs(u64::MAX);
        assert_eq!(
            Validity::at(UnixTime(i64::MIN), huge, None, Some(UnixTime(i64::MAX))),
            Validity::ExpiresSoon
        );
    }

    #[test]
    fn seconds_from_is_signed() {
        assert_eq!(
            UnixTime(1_800_000_000).seconds_from(UnixTime(1_800_003_600)),
            -3_600
        );
        assert_eq!(UnixTime(100).seconds_from(UnixTime(40)), 60);
        assert_eq!(UnixTime(i64::MAX).seconds_from(UnixTime(-1)), i64::MAX);
    }

    #[test]
    fn system_time_converts_to_seconds_since_the_epoch() {
        let after = UNIX_EPOCH + Duration::from_millis(1_800_000_000_999);
        assert_eq!(UnixTime::from(after), UnixTime(1_800_000_000));
        let before = UNIX_EPOCH - Duration::from_secs(60);
        assert_eq!(UnixTime::from(before), UnixTime(-60));
        assert_eq!(UnixTime::from(UNIX_EPOCH), UnixTime(0));
    }
}
