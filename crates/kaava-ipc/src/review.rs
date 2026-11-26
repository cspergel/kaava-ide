//! The review's messages ([`FEATURE_REVIEW`]; docs/plans/2026-11-27-review-cards-timeline.md, §4):
//! Approve and the review marks (Task 5), in a block of their own. Times are Unix milliseconds.
//! Approve is Kaava's own mark: it never commits, merges or pushes (N16), and runs no git.
//!
//! The messages are [`crate::ClientMsg::ReviewApprove`], [`crate::ClientMsg::WatchReviews`],
//! [`crate::ServerMsg::Reviewed`] and [`crate::ServerMsg::ReviewMark`].

/// In [`crate::ServerMsg::Welcome`]'s `features`: the supervisor understands the review messages
/// (`review_approve`, `watch_reviews`; it sends `reviewed`, `review_mark`).
pub const FEATURE_REVIEW: &str = "review";
