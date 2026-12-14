//! Per-tenant disk quota policy.
//!
//! The panel records the quota; enforcement belongs to the filesystem's project
//! quota support (XFS `pquota`, ext4 project quotas). No userspace accounting is
//! used, so the kernel refuses writes that would exceed the limit.

use std::fmt;

/// Size of one quota block, in bytes.
pub const BLOCK_BYTES: u64 = 1024;

/// A tenant quota.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quota {
    /// Soft limit in MiB.
    pub megabytes: u64,
    /// Inode limit, or 0 for unlimited.
    pub inodes: u64,
}

impl Quota {
    /// Quota in 1 KiB blocks, the unit used by `quotactl`.
    pub fn blocks(self) -> u64 {
        self.megabytes.saturating_mul((1024 * 1024) / BLOCK_BYTES)
    }
}

/// Quota validation error.
#[derive(Debug, PartialEq, Eq)]
pub enum QuotaError {
    /// The soft limit exceeds the supported maximum.
    TooLarge,
}

impl fmt::Display for QuotaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "quota exceeds the supported maximum"),
        }
    }
}

impl std::error::Error for QuotaError {}

/// Validate a quota, in MiB.
pub fn validate(megabytes: u64) -> Result<Quota, QuotaError> {
    if megabytes > super::hosting::MAX_QUOTA_MB {
        return Err(QuotaError::TooLarge);
    }
    Ok(Quota {
        megabytes,
        inodes: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_kibibytes() {
        assert_eq!(validate(1024).unwrap().blocks(), 1024 * 1024);
        assert_eq!(validate(0).unwrap().blocks(), 0);
    }

    #[test]
    fn huge_quotas_are_rejected() {
        assert_eq!(
            validate(super::super::hosting::MAX_QUOTA_MB + 1),
            Err(QuotaError::TooLarge)
        );
    }
}
