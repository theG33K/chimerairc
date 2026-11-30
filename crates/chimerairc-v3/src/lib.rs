//! The bookkeeping behind the IRCv3 features that need memory: labeled replies, message replies and reactions, read
//! markers and metadata. Pure data and text with no windows or terminals in it, so that the Windows program and the
//! terminal program share it.

pub mod ircv3;
pub mod metadata;
