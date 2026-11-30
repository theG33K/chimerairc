//! The lists a person keeps: highlight rules, the ignore list and the buddy list. Pure logic and the line formats of
//! the settings files, with no windows or terminals in it, so that the Windows program and the terminal program share
//! them (and can read each other's lines).

pub mod buddies;
pub mod highlight;
pub mod ignorelist;
