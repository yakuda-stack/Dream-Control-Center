pub mod downloads;
pub mod firmware;
pub mod image;
pub mod list;
pub mod report;
pub mod stick;
pub mod vendor;
pub mod web;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub date: String,
    pub url: String,
    pub sha256: String,
    pub notes: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Newer,
    Current,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Offline,
    Refused,
    NotListed,
    Damaged,
    WrongBoard,
    NoImage,
    Disk,
}
